//! Windows' own phone lines (Windows.ApplicationModel.Calls): a phone that
//! Windows holds as a phone line can be answered, declined, ended and muted
//! from the island with `PhoneCall`.
//!
//! Windows decides who may use these calls. Since Windows 11 22H2 the
//! Bluetooth Hands-Free connection that makes a phone a line is reserved
//! (Phone Link has it), and the calls classes need capabilities Windows
//! grants only to some packages. So this provider asks, and when Windows
//! says no, it reports that in Settings › Diagnostics and stays quiet. It
//! never guesses a state: every card change comes from `Status`, and every
//! button's result from the `PhoneCallOperationStatus` Windows returns.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use windows::ApplicationModel::Calls::{PhoneCall, PhoneCallManager, PhoneCallOperationStatus, PhoneCallStatus, PhoneLine, PhoneLineWatcher};
use windows::Foundation::{EventHandler, TypedEventHandler};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, IInspectable};

use super::{Call, CallCmd, CallNews, CallState, Caps, Provider, ProviderStatus};
use crate::events::{AppEvent, EventSender};
use crate::i18n::tr;
use crate::log;

/// What a phone line's calls can do through `PhoneCall`.
pub const CAPS: Caps = Caps::DETECT.with(Caps::ANSWER).with(Caps::DECLINE).with(Caps::END).with(Caps::MUTE).with(Caps::CALLER_INFO).with(Caps::STATE);

/// While a call is on, its state is read again this often in case Windows
/// misses telling (the change events are the main way).
const LIVE_LOOK_MS: u64 = 2000;

enum Cmd {
    Line(GUID),
    Refresh,
    Do(String, CallCmd),
    Stop,
}

/// Handle to the phone-line thread; dropping it stops the thread.
pub struct Lines {
    cmd: Sender<Cmd>,
}

impl Lines {
    pub fn start(tx: EventSender) -> Lines {
        let (cmd, rx) = channel();
        let own = cmd.clone();
        let spawned = std::thread::Builder::new().name("phone lines".into()).spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            status(&tx, ProviderStatus::Starting);
            if let Err(why) = run(&tx, &rx, own) {
                log::debug(&format!("phone lines: {why}"));
                status(&tx, ProviderStatus::Unavailable(why));
            }
        });
        if let Err(e) = spawned {
            log::debug(&format!("phone lines thread failed to start: {e}"));
        }
        Lines { cmd }
    }

    pub fn command(&self, key: &str, cmd: CallCmd) {
        let _ = self.cmd.send(Cmd::Do(key.to_string(), cmd));
    }
}

impl Drop for Lines {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Stop);
    }
}

fn status(tx: &EventSender, s: ProviderStatus) {
    tx.send(AppEvent::Call(CallNews::Status { provider: Provider::Lines, status: s }));
}

/// The short reason Windows refused, for Diagnostics.
fn refused(e: &windows::core::Error) -> String {
    const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
    const CLASS_NOT_REGISTERED: i32 = 0x8004_0154_u32 as i32;
    const NOT_SUPPORTED: i32 = 0x8007_0032_u32 as i32;
    match e.code().0 {
        E_ACCESSDENIED => tr("Windows doesn't let YourIsland use phone lines").to_string(),
        CLASS_NOT_REGISTERED | NOT_SUPPORTED => tr("This PC has no phone line service").to_string(),
        _ => format!("{} ({:#010X})", tr("Phone lines are not available"), e.code().0),
    }
}

fn run(tx: &EventSender, rx: &Receiver<Cmd>, own: Sender<Cmd>) -> Result<(), String> {
    let store = PhoneCallManager::RequestStoreAsync().and_then(|op| op.join()).map_err(|e| refused(&e))?;
    let watcher: PhoneLineWatcher = store.RequestLineWatcher().map_err(|e| refused(&e))?;
    let found = own.clone();
    watcher
        .LineAdded(&TypedEventHandler::new(move |_, args: windows::core::Ref<windows::ApplicationModel::Calls::PhoneLineWatcherEventArgs>| {
            if let Some(a) = args.as_ref()
                && let Ok(id) = a.LineId()
            {
                let _ = found.send(Cmd::Line(id));
            }
            Ok(())
        }))
        .map_err(|e| refused(&e))?;
    watcher.Start().map_err(|e| refused(&e))?;
    let changed = own.clone();
    let token = PhoneCallManager::CallStateChanged(&EventHandler::<IInspectable>::new(move |_, _| {
        let _ = changed.send(Cmd::Refresh);
        Ok(())
    }))
    .ok();
    let mut lines: Vec<(PhoneLine, String)> = Vec::new();
    let mut calls: HashMap<String, (PhoneCall, i64)> = HashMap::new();
    let mut shown: HashMap<String, Call> = HashMap::new();
    let mut said_ready = false;
    // Lines show up within moments of starting the watcher; none after a
    // few seconds means there is none.
    let mut wait = Some(Duration::from_secs(4));
    loop {
        let next = match wait {
            Some(w) => rx.recv_timeout(w),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Cmd::Line(id)) => match PhoneLine::FromIdAsync(id).and_then(|op| op.join()) {
                Ok(line) => {
                    let name = line.DisplayName().map(|s| s.to_string_lossy()).unwrap_or_default();
                    lines.push((line, name));
                    if !said_ready {
                        status(tx, ProviderStatus::Ready(CAPS));
                        said_ready = true;
                    }
                    let _ = own.send(Cmd::Refresh);
                }
                Err(e) => log::debug(&format!("phone line not opened: {e}")),
            },
            Ok(Cmd::Do(key, cmd)) => {
                let (ok, why) = carry_out(&key, cmd, &calls);
                tx.send(AppEvent::Call(CallNews::Done { key, cmd, ok, why }));
                let _ = own.send(Cmd::Refresh);
            }
            Ok(Cmd::Refresh) | Err(RecvTimeoutError::Timeout) => {
                if lines.is_empty() && !said_ready {
                    status(tx, ProviderStatus::Unavailable(tr("No phone is connected as a phone line").to_string()));
                    said_ready = true;
                }
                look(tx, &lines, &mut calls, &mut shown, &own);
            }
        }
        // Only while a call is on does it look again by itself.
        wait = (!shown.is_empty()).then_some(Duration::from_millis(LIVE_LOOK_MS)).or(if said_ready { None } else { Some(Duration::from_secs(4)) });
    }
    if let Some(t) = token {
        let _ = PhoneCallManager::RemoveCallStateChanged(t);
    }
    for (_, (call, t)) in calls {
        let _ = call.RemoveStatusChanged(t);
    }
    let _ = watcher.Stop();
    Ok(())
}

fn key_of(id: &str) -> String {
    format!("lines:{id}")
}

pub fn state_of(s: PhoneCallStatus) -> CallState {
    match s {
        PhoneCallStatus::Incoming => CallState::Incoming,
        PhoneCallStatus::Talking | PhoneCallStatus::Dialing => CallState::Active,
        PhoneCallStatus::Held => CallState::Held,
        _ => CallState::Ended,
    }
}

/// Reads every line's calls and reports what changed.
fn look(tx: &EventSender, lines: &[(PhoneLine, String)], calls: &mut HashMap<String, (PhoneCall, i64)>, shown: &mut HashMap<String, Call>, own: &Sender<Cmd>) {
    let mut seen: Vec<String> = Vec::new();
    for (line, line_name) in lines {
        let Ok(result) = line.GetAllActivePhoneCallsAsync().and_then(|op| op.join()) else { continue };
        let Ok(list) = result.AllActivePhoneCalls() else { continue };
        for call in list {
            let Ok(id) = call.CallId().map(|s| s.to_string_lossy()) else { continue };
            let key = key_of(&id);
            let state = call.Status().map(state_of).unwrap_or(CallState::Ended);
            let info = call.GetPhoneCallInfo().ok();
            let name = info.as_ref().and_then(|i| i.DisplayName().ok()).map(|s| s.to_string_lossy()).unwrap_or_default();
            let number = info.as_ref().and_then(|i| i.PhoneNumber().ok()).map(|s| s.to_string_lossy()).unwrap_or_default();
            let card = Call {
                key: key.clone(),
                provider: Provider::Lines,
                caller: if name.is_empty() { if number.is_empty() { tr("Unknown caller").to_string() } else { number.clone() } } else { name },
                number,
                source: line_name.clone(),
                open: String::new(),
                state,
                muted: call.IsMuted().unwrap_or(false),
                caps: CAPS,
                since_ms: None,
                note: None,
            };
            if !calls.contains_key(&key) {
                let again = own.clone();
                let token = call
                    .StatusChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = again.send(Cmd::Refresh);
                        Ok(())
                    }))
                    .unwrap_or_default();
                calls.insert(key.clone(), (call.clone(), token));
            }
            if shown.get(&key) != Some(&card) {
                shown.insert(key.clone(), card.clone());
                tx.send(AppEvent::Call(CallNews::Seen { call: card }));
            }
            seen.push(key);
        }
    }
    let gone: Vec<String> = shown.keys().filter(|k| !seen.contains(k)).cloned().collect();
    for key in gone {
        shown.remove(&key);
        if let Some((call, t)) = calls.remove(&key) {
            let _ = call.RemoveStatusChanged(t);
        }
        tx.send(AppEvent::Call(CallNews::Gone { key }));
    }
}

/// Carries out a button press; whether Windows did it, and why not.
fn carry_out(key: &str, cmd: CallCmd, calls: &HashMap<String, (PhoneCall, i64)>) -> (bool, Option<String>) {
    let call = match calls.get(key) {
        Some((c, _)) => c.clone(),
        None => {
            let id = key.trim_start_matches("lines:");
            match PhoneCall::GetFromId(&HSTRING::from(id)) {
                Ok(c) => c,
                Err(_) => return (false, Some(tr("The call has already ended").to_string())),
            }
        }
    };
    let op = match cmd {
        CallCmd::Accept => call.AcceptIncomingAsync(),
        CallCmd::Decline => call.RejectIncomingAsync(),
        CallCmd::End => call.EndAsync(),
        CallCmd::Mute(true) => call.MuteAsync(),
        CallCmd::Mute(false) => call.UnmuteAsync(),
        CallCmd::Open => return (true, None),
    };
    match op.and_then(|o| o.join()) {
        Ok(PhoneCallOperationStatus::Succeeded) => (true, None),
        Ok(s) => (false, Some(operation_words(s).to_string())),
        Err(e) => (false, Some(refused(&e))),
    }
}

fn operation_words(s: PhoneCallOperationStatus) -> &'static str {
    match s.0 {
        2 => tr("The phone didn't answer in time"),
        3 => tr("The connection to the phone was lost"),
        4 => tr("The call can't do that now"),
        _ => tr("That didn't work from here"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_call_states_map_to_the_island_s() {
        assert_eq!(state_of(PhoneCallStatus::Incoming), CallState::Incoming);
        assert_eq!(state_of(PhoneCallStatus::Talking), CallState::Active);
        assert_eq!(state_of(PhoneCallStatus::Held), CallState::Held);
        assert_eq!(state_of(PhoneCallStatus::Ended), CallState::Ended);
        assert_eq!(state_of(PhoneCallStatus::Lost), CallState::Ended);
    }

    #[test]
    fn phone_lines_offer_real_controls_but_no_audio_routing_yet() {
        assert!(CAPS.has(Caps::ANSWER) && CAPS.has(Caps::DECLINE) && CAPS.has(Caps::END) && CAPS.has(Caps::MUTE));
        assert!(!CAPS.has(Caps::AUDIO_ROUTE));
    }
}
