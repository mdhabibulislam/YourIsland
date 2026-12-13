//! System news for the island: USB devices, Wi-Fi and the internet, and
//! screenshots. Each watcher waits for Windows to say something changed (a
//! callback, or a thread blocked on the folder), never polls, and only sends
//! `AppEvent::SystemNews`. Screens and the sound output are told by the app
//! itself, which already hears of them (`WM_DISPLAYCHANGE`, the default
//! audio device).
//!
//! Network names are shown on the island only, never logged.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ACTION_ADDED, FILE_ACTION_RENAMED_NEW_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows::Win32::System::IO::CancelIoEx;
use windows::core::{HSTRING, Result};

use super::Topic;
use super::sources::Debounce;
use crate::events::{AppEvent, EventSender};
use crate::i18n::tr;
use crate::log;

fn tick_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

fn news(tx: &EventSender, topic: Topic, title: &str, detail: String, ok: bool) {
    tx.send(AppEvent::SystemNews { topic, title: title.to_string(), detail, ok });
}

// ------------------------------------------------------------------ USB

/// USB devices (GUID_DEVINTERFACE_USB_DEVICE) that are present.
const USB_DEVICES: &str =
    "System.Devices.InterfaceClassGuid:=\"{A5DCBF10-6530-11D2-901F-00C04FB951ED}\" AND System.Devices.InterfaceEnabled:=System.StructuredQueryType.Boolean#True";

/// USB devices plugged in and pulled out after the start.
pub struct UsbWatch {
    watcher: DeviceWatcher,
}

impl UsbWatch {
    pub fn start(tx: EventSender) -> Result<UsbWatch> {
        let watcher = DeviceInformation::CreateWatcherAqsFilter(&HSTRING::from(USB_DEVICES))?;
        let ready = Arc::new(AtomicBool::new(false));
        let seen: Arc<Mutex<(HashMap<String, String>, Debounce)>> = Arc::default();
        let r = ready.clone();
        watcher.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
            r.store(true, Ordering::Relaxed);
            Ok(())
        }))?;
        let (tx_add, seen_add, ready_add) = (tx.clone(), seen.clone(), ready.clone());
        watcher.Added(&TypedEventHandler::new(move |_, info: windows::core::Ref<DeviceInformation>| {
            let Some(info) = info.as_ref() else { return Ok(()) };
            let name = info.Name().map(|n| n.to_string_lossy()).unwrap_or_default();
            let Ok(mut s) = seen_add.lock() else { return Ok(()) };
            s.0.insert(info.Id().map(|i| i.to_string_lossy()).unwrap_or_default(), name.clone());
            if ready_add.load(Ordering::Relaxed) && s.1.is_news(&name, true, tick_ms()) {
                news(&tx_add, Topic::Usb, tr("USB device connected"), name, true);
            }
            Ok(())
        }))?;
        let (tx_gone, seen_gone) = (tx, seen);
        watcher.Removed(&TypedEventHandler::new(move |_, upd: windows::core::Ref<DeviceInformationUpdate>| {
            let Some(id) = upd.as_ref().and_then(|u| u.Id().ok()) else { return Ok(()) };
            let Ok(mut s) = seen_gone.lock() else { return Ok(()) };
            if let Some(name) = s.0.remove(&id.to_string_lossy())
                && s.1.is_news(&name, false, tick_ms())
            {
                news(&tx_gone, Topic::Usb, tr("USB device removed"), name, true);
            }
            Ok(())
        }))?;
        // Updates must be listened to as well, or Windows stops sending.
        watcher.Updated(&TypedEventHandler::new(|_, _| Ok(())))?;
        watcher.Start()?;
        Ok(UsbWatch { watcher })
    }
}

impl Drop for UsbWatch {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
    }
}

// -------------------------------------------------------------- network

/// The connection as the island cares about it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Link {
    pub online: bool,
    /// The Wi-Fi's name, while on Wi-Fi.
    pub wifi: Option<String>,
}

/// What changed between two looks at the connection: (topic, title, detail, ok).
pub fn link_news(before: &Link, now: &Link) -> Vec<(Topic, &'static str, String, bool)> {
    let mut out = Vec::new();
    match (&before.wifi, &now.wifi) {
        (None, Some(name)) => out.push((Topic::Wifi, tr("Wi-Fi connected"), name.clone(), true)),
        (Some(a), Some(b)) if a != b => out.push((Topic::Wifi, tr("Wi-Fi connected"), b.clone(), true)),
        (Some(name), None) => out.push((Topic::Wifi, tr("Wi-Fi disconnected"), name.clone(), false)),
        _ => {}
    }
    match (before.online, now.online) {
        (true, false) => out.push((Topic::Internet, tr("No internet"), tr("The connection was lost").to_string(), false)),
        (false, true) => out.push((Topic::Internet, tr("Back online"), String::new(), true)),
        _ => {}
    }
    out
}

pub fn link_now() -> Link {
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return Link::default() };
    let online = p.GetNetworkConnectivityLevel().is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess);
    let wifi = p.IsWlanConnectionProfile().unwrap_or(false).then(|| p.ProfileName().map(|n| n.to_string_lossy()).unwrap_or_default());
    Link { online, wifi }
}

/// Windows passes through a few states while a connection changes, so the
/// island looks once things have been still this long.
const SETTLE_MS: u64 = 3000;

/// Wi-Fi and internet news.
pub struct NetWatch {
    token: i64,
    /// Ends the waits of earlier changes once a newer one comes.
    generation: Arc<AtomicU64>,
}

impl NetWatch {
    pub fn start(tx: EventSender) -> Result<NetWatch> {
        let last = Arc::new(Mutex::new(link_now()));
        let generation = Arc::new(AtomicU64::new(0));
        let g = generation.clone();
        let handler = NetworkStatusChangedEventHandler::new(move |_| {
            let mine = g.fetch_add(1, Ordering::Relaxed) + 1;
            let (g, last, tx) = (g.clone(), last.clone(), tx.clone());
            crate::net::spawn("network news", move || {
                std::thread::sleep(std::time::Duration::from_millis(SETTLE_MS));
                // A newer change waits for itself.
                if g.load(Ordering::Relaxed) != mine {
                    return;
                }
                let now = link_now();
                let Ok(mut before) = last.lock() else { return };
                for (topic, title, detail, ok) in link_news(&before, &now) {
                    news(&tx, topic, title, detail, ok);
                }
                *before = now;
            });
            Ok(())
        });
        let token = NetworkInformation::NetworkStatusChanged(&handler)?;
        Ok(NetWatch { token, generation })
    }
}

impl Drop for NetWatch {
    fn drop(&mut self) {
        // Waits still under way end without news.
        self.generation.fetch_add(1, Ordering::Relaxed);
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.token);
    }
}

// ---------------------------------------------------------- screenshots

/// Whether a file is one of PixelPerch's own screenshots, which say so
/// themselves ("Screenshot 2026-12-07 at 03.45.12.png").
pub fn is_own_shot(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Screenshot ") else { return false };
    let b = rest.as_bytes();
    b.len() >= 22 && b[4] == b'-' && b[7] == b'-' && &rest[10..14] == " at " && b[16] == b'.' && b[19] == b'.'
}

fn is_picture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e))
}

/// Screenshots saved to Windows' Screenshots folder (Win+Print Screen,
/// Snipping Tool), on a thread that waits on the folder.
pub struct ShotWatch {
    dir: isize,
    stop: Arc<AtomicBool>,
}

impl ShotWatch {
    pub fn start(folder: PathBuf, tx: EventSender) -> Result<ShotWatch> {
        let dir = unsafe {
            CreateFileW(
                &HSTRING::from(folder.as_os_str()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )?
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (raw, s) = (dir.0 as isize, stop.clone());
        std::thread::Builder::new()
            .name("screenshots".into())
            .spawn(move || watch_folder(HANDLE(raw as *mut _), &s, &tx))
            .map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e.to_string()))?;
        Ok(ShotWatch { dir: raw, stop })
    }
}

fn watch_folder(dir: HANDLE, stop: &AtomicBool, tx: &EventSender) {
    // DWORD-aligned, as Windows asks.
    let mut buf = vec![0u32; 2048];
    loop {
        let mut got = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(dir, buf.as_mut_ptr().cast(), (buf.len() * 4) as u32, false, FILE_NOTIFY_CHANGE_FILE_NAME, Some(&mut got), None, None)
        };
        if stop.load(Ordering::Relaxed) || ok.is_err() {
            break;
        }
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), got as usize) };
        let mut at = 0usize;
        while at + size_of::<FILE_NOTIFY_INFORMATION>() <= bytes.len() {
            // SAFETY: Windows wrote whole records into the buffer.
            let info = unsafe { &*(bytes.as_ptr().add(at).cast::<FILE_NOTIFY_INFORMATION>()) };
            let len = info.FileNameLength as usize / 2;
            let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), len) });
            let added = info.Action == FILE_ACTION_ADDED || info.Action == FILE_ACTION_RENAMED_NEW_NAME;
            if added && is_picture(&name) && !is_own_shot(&name) {
                news(tx, Topic::Screenshot, tr("Screenshot saved"), tr("In your Screenshots folder").to_string(), true);
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            at += info.NextEntryOffset as usize;
        }
    }
}

impl Drop for ShotWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let dir = HANDLE(self.dir as *mut _);
        unsafe {
            let _ = CancelIoEx(dir, None);
            let _ = CloseHandle(dir);
        }
    }
}

/// Logged once when a watcher can't start; what it would show stays off.
pub fn failed(what: &str, e: &windows::core::Error) {
    log::debug(&format!("{what} watch failed: {e}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wifi(name: &str, online: bool) -> Link {
        Link { online, wifi: Some(name.into()) }
    }

    #[test]
    fn joining_wifi_and_getting_online_are_told_apart() {
        let off = Link::default();
        let got = link_news(&off, &wifi("Home", true));
        assert_eq!(got.iter().map(|n| n.0).collect::<Vec<_>>(), [Topic::Wifi, Topic::Internet]);
        assert_eq!(got[0].2, "Home");
    }

    #[test]
    fn losing_the_internet_on_the_same_wifi_says_only_that() {
        let got = link_news(&wifi("Home", true), &wifi("Home", false));
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0, got[0].1, got[0].3), (Topic::Internet, "No internet", false));
    }

    #[test]
    fn nothing_changed_is_no_news() {
        assert!(link_news(&wifi("Home", true), &wifi("Home", true)).is_empty());
        let cable = Link { online: true, wifi: None };
        assert!(link_news(&cable, &cable).is_empty());
    }

    #[test]
    fn our_own_screenshots_are_not_announced_twice() {
        assert!(is_own_shot("Screenshot 2026-12-07 at 03.45.12.png"));
        assert!(!is_own_shot("Screenshot 2026-12-07 034512.png"), "Windows' own");
        assert!(!is_own_shot("Screenshot (12).png"));
        assert!(is_picture("Shot.PNG") && !is_picture("notes.txt"));
    }
}
