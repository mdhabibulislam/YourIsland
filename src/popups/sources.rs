//! Where popups come from. Each source only sends `AppEvent`s; the app
//! decides whether to show them (`popups.*` flags) and how.
//!
//! - Volume / mic: `IAudioEndpointVolumeCallback` on the default render and
//!   capture endpoints, re-bound when the default device changes.
//! - Caps lock: raw keyboard input (`RIDEV_INPUTSINK`) delivered as `WM_INPUT`.
//! - Brightness: `GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS` power notifications.
//! - Bluetooth: `DeviceWatcher`s on connected Classic and LE devices; a device
//!   leaving that list has disconnected.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE,
    RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE, RI_KEY_BREAK};
use windows::core::{HSTRING, IInspectable, Interface, PCWSTR, Result, implement};

use crate::events::{AppEvent, EventSender};
use crate::log;
use crate::popups::DeviceKind;

// ---------------------------------------------------------------- audio

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    tx: EventSender,
    capture: bool,
    /// Last mute state seen (-1 = unknown) so the mic reports changes only.
    last_muted: AtomicI8,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: the audio service passes a valid pointer for the call.
        let Some(d) = (unsafe { data.as_ref() }) else { return Ok(()) };
        let muted = d.bMuted.as_bool();
        if self.capture {
            let prev = self.last_muted.swap(muted as i8, Ordering::Relaxed);
            if prev != muted as i8 {
                self.tx.send(AppEvent::MicMuted(muted));
            }
        } else {
            self.tx.send(AppEvent::Volume { level: d.fMasterVolume, muted });
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceCallback {
    tx: EventSender,
}

impl IMMNotificationClient_Impl for DeviceCallback_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        // Fires once per role; one is enough. Re-binding happens on the UI
        // thread (registering from inside this callback is not allowed).
        if role == eConsole {
            self.tx.send(AppEvent::AudioDeviceChanged);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Bound {
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Drop for Bound {
    fn drop(&mut self) {
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

/// Volume and mic-mute watcher for the default devices.
pub struct AudioWatch {
    tx: EventSender,
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    render: Option<Bound>,
    capture: Option<Bound>,
}

impl AudioWatch {
    pub fn new(tx: EventSender) -> Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = DeviceCallback { tx: tx.clone() }.into();
            enumerator.RegisterEndpointNotificationCallback(&client)?;
            let mut w = AudioWatch { tx, enumerator, client, render: None, capture: None };
            w.rebind();
            Ok(w)
        }
    }

    /// The name of Windows' default sound output ("Headphones (WH-1000XM4)").
    pub fn output_name(&self) -> Option<String> {
        let device = unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
        crate::controls::audio::friendly_name(&device)
    }

    /// (Re)binds to the current default render and capture endpoints.
    pub fn rebind(&mut self) {
        self.render = self.bind(eRender, false);
        self.capture = self.bind(eCapture, true);
    }

    fn bind(&self, flow: EDataFlow, capture: bool) -> Option<Bound> {
        unsafe {
            let device = self.enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            let muted = endpoint.GetMute().map(|m| m.as_bool() as i8).unwrap_or(-1);
            let callback: IAudioEndpointVolumeCallback =
                VolumeCallback { tx: self.tx.clone(), capture, last_muted: AtomicI8::new(muted) }.into();
            if let Err(e) = endpoint.RegisterControlChangeNotify(&callback) {
                log::debug(&format!("volume notify failed: {e}"));
                return None;
            }
            Some(Bound { endpoint, callback })
        }
    }
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        self.render = None;
        self.capture = None;
        unsafe {
            let _ = self.enumerator.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

// ------------------------------------------------------------ caps lock

/// Asks for keyboard raw input even while another app has focus.
pub fn register_caps_lock(hwnd: HWND) -> Result<()> {
    let dev = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
    unsafe { RegisterRawInputDevices(&[dev], size_of::<RAWINPUTDEVICE>() as u32) }
}

/// Stops raw keyboard input (caps lock popups turned off).
pub fn unregister_caps_lock() {
    let dev = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_REMOVE, hwndTarget: HWND::default() };
    unsafe {
        let _ = RegisterRawInputDevices(&[dev], size_of::<RAWINPUTDEVICE>() as u32);
    }
}

/// From `WM_INPUT`: on a Caps Lock key release, the new caps lock state.
pub fn caps_lock_from_raw_input(lparam: LPARAM) -> Option<bool> {
    unsafe {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let got = GetRawInputData(
            HRAWINPUT(lparam.0 as *mut _),
            RID_INPUT,
            Some(&mut raw as *mut _ as *mut _),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if got == u32::MAX || raw.header.dwType != RIM_TYPEKEYBOARD.0 {
            return None;
        }
        let kb = raw.data.keyboard;
        if kb.VKey != VK_CAPITAL.0 || (kb.Flags as u32 & RI_KEY_BREAK) == 0 {
            return None;
        }
        Some(GetKeyState(VK_CAPITAL.0 as i32) & 1 == 1)
    }
}

// ----------------------------------------------------------- brightness

/// Registers for brightness changes; Windows sends the current value once
/// right away, which the caller should ignore.
pub fn register_brightness(hwnd: HWND) -> Option<HPOWERNOTIFY> {
    unsafe {
        RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
        .ok()
    }
}

pub fn unregister_brightness(h: HPOWERNOTIFY) {
    unsafe {
        let _ = UnregisterPowerSettingNotification(h);
    }
}

/// From `WM_POWERBROADCAST`: the new brightness percentage, if that's what it is.
pub fn brightness_from_broadcast(wparam: WPARAM, lparam: LPARAM) -> Option<u8> {
    if wparam.0 as u32 != PBT_POWERSETTINGCHANGE {
        return None;
    }
    // SAFETY: for PBT_POWERSETTINGCHANGE, lparam points at a POWERBROADCAST_SETTING.
    let s = unsafe { (lparam.0 as *const POWERBROADCAST_SETTING).as_ref()? };
    if s.PowerSetting != GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS || s.DataLength < 4 {
        return None;
    }
    let v = unsafe { std::ptr::read_unaligned(s.Data.as_ptr() as *const u32) };
    Some(v.min(100) as u8)
}

// ------------------------------------------------------------ bluetooth

/// `DEVPKEY_Bluetooth_Battery`, when the device exposes it.
const BATTERY_KEY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
/// What kind of device it is: Classic devices give their class, LE devices
/// their appearance. Only for the icon.
const KIND_KEYS: [&str; 4] = [
    "System.Devices.Aep.Bluetooth.Cod.Major",
    "System.Devices.Aep.Bluetooth.Cod.Minor",
    "System.Devices.Aep.Bluetooth.Le.Appearance.Category",
    "System.Devices.Aep.Bluetooth.Le.Appearance.Subcategory",
];
/// The same news about the same device within this time is one event (a
/// device that speaks Classic and LE is seen by both watchers).
const SAME_NEWS_MS: u64 = 3000;

/// Keeps one device's connection news from arriving twice.
#[derive(Default)]
pub struct Debounce {
    last: HashMap<String, (bool, u64)>,
}

impl Debounce {
    /// Whether "`name` is now `connected`" at `now_ms` is news.
    pub fn is_news(&mut self, name: &str, connected: bool, now_ms: u64) -> bool {
        let fresh = !matches!(self.last.get(name), Some(&(c, at)) if c == connected && now_ms.saturating_sub(at) < SAME_NEWS_MS);
        self.last.insert(name.to_string(), (connected, now_ms));
        fresh
    }
}

/// A device seen connected: its name and kind, by device id.
type Seen = Arc<Mutex<(HashMap<String, (String, DeviceKind)>, Debounce)>>;

/// Watches Bluetooth devices connecting and disconnecting (Classic and LE).
/// Devices that are only paired or found nearby are never reported.
pub struct BluetoothWatch {
    watchers: Vec<DeviceWatcher>,
}

impl BluetoothWatch {
    pub fn new(tx: EventSender) -> Result<Self> {
        let selectors = [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?,
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?,
        ];
        let seen: Seen = Arc::default();
        let mut watchers = Vec::new();
        for sel in selectors {
            let w = watcher(&sel)?;
            // Devices already connected at startup arrive before
            // EnumerationCompleted; only later arrivals are "just connected".
            let ready = Arc::new(AtomicBool::new(false));
            let r = ready.clone();
            w.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
                r.store(true, Ordering::Relaxed);
                Ok(())
            }))?;
            let (tx_add, seen_add, ready_add) = (tx.clone(), seen.clone(), ready.clone());
            w.Added(&TypedEventHandler::new(move |_, info: windows::core::Ref<DeviceInformation>| {
                let Some(info) = info.as_ref() else { return Ok(()) };
                let name = info.Name().map(|n| n.to_string_lossy()).unwrap_or_default();
                if name.is_empty() {
                    return Ok(());
                }
                let kind = read_kind(info);
                let Ok(mut s) = seen_add.lock() else { return Ok(()) };
                s.0.insert(info.Id().map(|i| i.to_string_lossy()).unwrap_or_default(), (name.clone(), kind));
                if ready_add.load(Ordering::Relaxed) && s.1.is_news(&name, true, tick_ms()) {
                    tx_add.send(AppEvent::Bluetooth { name, battery: read_battery(info), connected: true, kind });
                }
                Ok(())
            }))?;
            let (tx_gone, seen_gone) = (tx.clone(), seen.clone());
            w.Removed(&TypedEventHandler::new(move |_, upd: windows::core::Ref<DeviceInformationUpdate>| {
                let Some(id) = upd.as_ref().and_then(|u| u.Id().ok()) else { return Ok(()) };
                let Ok(mut s) = seen_gone.lock() else { return Ok(()) };
                if let Some((name, kind)) = s.0.remove(&id.to_string_lossy())
                    && s.1.is_news(&name, false, tick_ms())
                {
                    tx_gone.send(AppEvent::Bluetooth { name, battery: None, connected: false, kind });
                }
                Ok(())
            }))?;
            w.Start()?;
            watchers.push(w);
        }
        Ok(BluetoothWatch { watchers })
    }
}

/// A watcher that also reads the battery and kind; without the kind if this
/// Windows doesn't know those properties.
fn watcher(sel: &HSTRING) -> Result<DeviceWatcher> {
    let with_kind: IIterable<HSTRING> = std::iter::once(BATTERY_KEY).chain(KIND_KEYS).map(HSTRING::from).collect::<Vec<_>>().into();
    DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(sel, &with_kind).or_else(|e| {
        log::debug(&format!("bluetooth kinds unavailable: {e}"));
        let battery: IIterable<HSTRING> = vec![HSTRING::from(BATTERY_KEY)].into();
        DeviceInformation::CreateWatcherAqsFilterAndAdditionalProperties(sel, &battery)
    })
}

fn tick_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

fn number(info: &DeviceInformation, key: &str) -> Option<u32> {
    let v: IInspectable = info.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?;
    if let Ok(r) = v.cast::<IReference<u32>>() {
        return r.Value().ok();
    }
    if let Ok(r) = v.cast::<IReference<u16>>() {
        return r.Value().ok().map(u32::from);
    }
    v.cast::<IReference<u8>>().ok()?.Value().ok().map(u32::from)
}

fn read_kind(info: &DeviceInformation) -> DeviceKind {
    if let Some(major) = number(info, KIND_KEYS[0]) {
        return DeviceKind::from_class(major, number(info, KIND_KEYS[1]).unwrap_or(0));
    }
    match number(info, KIND_KEYS[2]) {
        Some(cat) => DeviceKind::from_appearance(cat, number(info, KIND_KEYS[3]).unwrap_or(0)),
        None => DeviceKind::Other,
    }
}

fn read_battery(info: &DeviceInformation) -> Option<u8> {
    let v: IInspectable = info.Properties().ok()?.Lookup(&HSTRING::from(BATTERY_KEY)).ok()?;
    let r: IReference<u8> = v.cast().ok()?;
    r.Value().ok().filter(|b| *b <= 100)
}

impl Drop for BluetoothWatch {
    fn drop(&mut self) {
        for w in &self.watchers {
            let _ = w.Stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_seen_by_both_watchers_is_announced_once() {
        let mut d = Debounce::default();
        assert!(d.is_news("Buds", true, 0));
        assert!(!d.is_news("Buds", true, 800), "the LE watcher saw it too");
        assert!(d.is_news("Buds", false, 900), "disconnecting is news");
        assert!(d.is_news("Buds", true, 10_000), "connecting again later is news");
        assert!(d.is_news("Mouse", true, 10_000));
    }
}
