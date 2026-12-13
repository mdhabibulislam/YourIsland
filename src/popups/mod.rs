//! Short popups (volume, mic, caps lock, brightness, Bluetooth, battery,
//! system news, errors, notifications and calls), one at a time and in order
//! of importance: an incoming call comes before a nearly empty battery, which
//! comes before a notification, and so on. One that is pushed aside comes
//! back afterwards with the time it had left, so nothing is lost. Levels and
//! single words show in a small pill, the rest at `SizeClass::Popup`, and an
//! incoming call or a notification with text at `SizeClass::Card`.

pub mod osd;
pub mod power;
pub mod sources;
pub mod system;
pub mod volume_keys;

use std::mem::{Discriminant, discriminant};

use crate::calls::{Call, CallCmd, CallState, Caps};
use crate::config::Rgba;
use crate::i18n::{tr, trf};
use crate::layout::{RectF, SizeClass};
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};

/// What a Bluetooth device is, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DeviceKind {
    Headphones,
    Speaker,
    Mouse,
    Keyboard,
    Controller,
    Phone,
    Watch,
    Computer,
    #[default]
    Other,
}

impl DeviceKind {
    /// From the major and minor parts of a Bluetooth "class of device"
    /// (Bluetooth Assigned Numbers, Baseband).
    pub fn from_class(major: u32, minor: u32) -> DeviceKind {
        match major {
            1 => DeviceKind::Computer,
            2 => DeviceKind::Phone,
            // Audio/video: headsets, hands-free, headphones; loudspeakers.
            4 => match minor {
                1 | 2 | 6 => DeviceKind::Headphones,
                5 | 7 | 8 | 10 => DeviceKind::Speaker,
                _ => DeviceKind::Other,
            },
            // Peripherals: the upper two bits say keyboard or pointer, the
            // rest joystick or gamepad.
            5 => match (minor >> 4 & 3, minor & 0xF) {
                (_, 1 | 2) => DeviceKind::Controller,
                (1 | 3, _) => DeviceKind::Keyboard,
                (2, _) => DeviceKind::Mouse,
                _ => DeviceKind::Other,
            },
            7 => DeviceKind::Watch,
            _ => DeviceKind::Other,
        }
    }

    /// From a Bluetooth LE appearance's category and subcategory.
    pub fn from_appearance(category: u32, sub: u32) -> DeviceKind {
        match category {
            1 => DeviceKind::Phone,
            2 => DeviceKind::Computer,
            3 => DeviceKind::Watch,
            // Human interface devices.
            15 => match sub {
                1 => DeviceKind::Keyboard,
                2 => DeviceKind::Mouse,
                3 | 4 => DeviceKind::Controller,
                _ => DeviceKind::Other,
            },
            // Audio sink; wearable audio (earbuds, headsets, headphones).
            33 => DeviceKind::Speaker,
            37 => DeviceKind::Headphones,
            _ => DeviceKind::Other,
        }
    }

    pub fn glyph(self) -> char {
        match self {
            DeviceKind::Headphones => '\u{E7F6}',
            DeviceKind::Speaker => '\u{E7F5}',
            DeviceKind::Mouse => '\u{E962}',
            DeviceKind::Keyboard => '\u{E765}',
            DeviceKind::Controller => '\u{E7FC}',
            DeviceKind::Phone => '\u{E8EA}',
            DeviceKind::Computer => '\u{E7F8}',
            DeviceKind::Watch | DeviceKind::Other => '\u{E702}',
        }
    }
}

/// What happened to the power.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    Plugged,
    Unplugged,
    Full,
    Eighty,
    Low,
    Critical,
    SaverOn,
    SaverOff,
}

/// A piece of system news, for its icon and so that a newer one on the same
/// topic replaces an older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Usb,
    Display,
    Wifi,
    Internet,
    AudioOutput,
    Screenshot,
}

impl Topic {
    fn glyph(self, ok: bool) -> char {
        match (self, ok) {
            (Topic::Usb, _) => '\u{E88E}',
            (Topic::Display, _) => '\u{E7F4}',
            (Topic::Wifi, true) => '\u{E701}',
            (Topic::Wifi, false) => '\u{EB5E}',
            (Topic::Internet, true) => '\u{E774}',
            (Topic::Internet, false) => '\u{E7BA}',
            (Topic::AudioOutput, _) => '\u{E7F5}',
            (Topic::Screenshot, _) => '\u{E722}',
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PopupKind {
    Volume { level: f32, muted: bool },
    Mic(bool),
    Caps(bool),
    Brightness(u8),
    Bluetooth { name: String, battery: Option<u8>, connected: bool, kind: DeviceKind },
    Error(String),
    /// The Widgets tab's timer ran out.
    Timer { minutes: u32 },
    /// A reminder from the Calendar tab.
    Reminder { what: String, when: String },
    /// `aumid`: the app it came from, opened by a click (empty: unknown).
    /// `at_ms`: when it came (Unix ms). `more`: how many others of the same
    /// app came while it waited or showed.
    Notification { app: String, title: String, body: String, aumid: String, id: u32, at_ms: i64, important: bool, more: u32 },
    /// Something the Tools tab has done (or couldn't do).
    Note { glyph: char, title: String, detail: String },
    /// The charger or battery. `minutes`: time to full or left, only when
    /// Windows gives it.
    Power { event: PowerEvent, percent: Option<u8>, minutes: Option<u32> },
    /// USB, screens, network, sound output, screenshots. `ok`: good news.
    System { topic: Topic, title: String, detail: String, ok: bool },
    /// A call that rings or is going on: shown until it ends. `compact`: a
    /// call going on for a while, in the small pill.
    Call { call: Call, compact: bool },
    MissedCall(Call),
    /// A test from Settings, Diagnostics: drawn as the real one with a
    /// "Simulation" tag, so it is never taken for a working integration.
    Simulated(Box<PopupKind>),
}

/// What a click on a popup's button does.
#[derive(Clone, Debug, PartialEq)]
pub enum PopupAction {
    Call(String, CallCmd),
    /// The small pill of a call: show its buttons again.
    CallDetails,
}

/// The test popups Settings, Diagnostics offers. Each shows with a
/// "Simulation" tag; a simulated call goes through the same steps as a real
/// one, answered by a stand-in provider that says it is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Simulation {
    Call,
    Notification,
    Plugged,
    Unplugged,
    LowBattery,
    Bluetooth,
    Usb,
    MissedCall,
}

impl Simulation {
    pub const ALL: [Simulation; 8] = [
        Simulation::Call,
        Simulation::Notification,
        Simulation::Plugged,
        Simulation::Unplugged,
        Simulation::LowBattery,
        Simulation::Bluetooth,
        Simulation::Usb,
        Simulation::MissedCall,
    ];

    pub fn from_index(i: usize) -> Option<Simulation> {
        Self::ALL.get(i).copied()
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn label(self) -> &'static str {
        match self {
            Simulation::Call => tr("Incoming call"),
            Simulation::Notification => tr("Notification"),
            Simulation::Plugged => tr("Charger connected"),
            Simulation::Unplugged => tr("Charger disconnected"),
            Simulation::LowBattery => tr("Battery low"),
            Simulation::Bluetooth => tr("Bluetooth device"),
            Simulation::Usb => tr("USB device"),
            Simulation::MissedCall => tr("Missed call"),
        }
    }

    /// A made-up call for the stand-in provider.
    pub fn call(key: &str) -> Call {
        Call {
            key: key.to_string(),
            provider: crate::calls::Provider::Simulation,
            caller: tr("Test caller").to_string(),
            number: String::new(),
            source: tr("Simulation").to_string(),
            open: String::new(),
            state: CallState::Incoming,
            muted: false,
            caps: Caps::DETECT.with(Caps::ANSWER).with(Caps::DECLINE).with(Caps::END).with(Caps::MUTE).with(Caps::STATE),
            since_ms: None,
            note: None,
        }
    }

    /// The popup it shows, tagged; `None` for the call, which goes through
    /// the calls instead.
    pub fn popup(self, now_unix_ms: i64) -> Option<PopupKind> {
        let k = match self {
            Simulation::Call => return None,
            Simulation::Notification => PopupKind::Notification {
                app: tr("Simulation").to_string(),
                title: tr("Test notification").to_string(),
                body: tr("This is how a notification looks on the island").to_string(),
                aumid: String::new(),
                id: 0,
                at_ms: now_unix_ms,
                important: false,
                more: 0,
            },
            Simulation::Plugged => PopupKind::Power { event: PowerEvent::Plugged, percent: Some(64), minutes: None },
            Simulation::Unplugged => PopupKind::Power { event: PowerEvent::Unplugged, percent: Some(64), minutes: None },
            Simulation::LowBattery => PopupKind::Power { event: PowerEvent::Low, percent: Some(18), minutes: None },
            Simulation::Bluetooth => PopupKind::Bluetooth { name: tr("Test device").to_string(), battery: Some(80), connected: true, kind: DeviceKind::Headphones },
            Simulation::Usb => PopupKind::System { topic: Topic::Usb, title: tr("USB device connected").to_string(), detail: tr("Test device").to_string(), ok: true },
            Simulation::MissedCall => PopupKind::MissedCall(Call { state: CallState::Missed, ..Self::call("sim:missed") }),
        };
        Some(PopupKind::Simulated(Box::new(k)))
    }
}

/// How important a popup is: a higher one goes first and pushes a lower one
/// aside. The numbers are those of the design brief; the island's resting
/// music is 30, below every popup.
pub mod priority {
    pub const INCOMING_CALL: u8 = 100;
    pub const CRITICAL_BATTERY: u8 = 95;
    /// Volume, brightness, mic and Caps Lock answer the user's own key at
    /// once, even during a call; never over a ringing call or empty battery.
    pub const LEVEL: u8 = 92;
    pub const ACTIVE_CALL: u8 = 90;
    pub const IMPORTANT: u8 = 80;
    pub const STANDARD: u8 = 60;
    pub const CONNECTION: u8 = 50;
    pub const CHARGING: u8 = 40;
}

/// How long the kinds whose time can be set stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Times {
    /// `popups.duration_ms`: levels and words.
    pub level: u64,
    /// `notifications.popup_ms`.
    pub notification: u64,
}

impl Default for Times {
    fn default() -> Self {
        Times { level: 1500, notification: 5000 }
    }
}

const ERROR_MS: u64 = 5000;
const TIMER_MS: u64 = 8000;
const REMINDER_MS: u64 = 12_000;
const LONG_MS: u64 = 3000;
const POWER_MS: u64 = 3500;
const LOW_MS: u64 = 6000;
const CRITICAL_MS: u64 = 8000;
const MISSED_MS: u64 = 8000;
/// A popup pushed aside comes back for at least this long.
pub const MIN_RESUME_MS: u64 = 1500;
/// Popups that wait beyond this many lose the least important.
const MAX_WAITING: usize = 24;

/// What makes two popups "the same", so the newer replaces the older.
#[derive(PartialEq)]
enum Slot<'a> {
    Kind(Discriminant<PopupKind>),
    Whole(&'a PopupKind),
    Notification(&'a str),
    Device(&'a str),
    Topic(Topic),
    Power(u8),
    Call(&'a str),
    Missed(&'a str),
}

impl PopupKind {
    /// How long this kind shows; `None`: until it is taken away.
    fn duration(&self, t: Times) -> Option<u64> {
        Some(match self {
            PopupKind::Simulated(k) => return k.duration(t),
            PopupKind::Error(_) => ERROR_MS,
            PopupKind::Timer { .. } => TIMER_MS,
            PopupKind::Reminder { .. } => REMINDER_MS,
            PopupKind::Notification { .. } => t.notification,
            PopupKind::Bluetooth { .. } | PopupKind::Note { .. } | PopupKind::System { .. } => LONG_MS,
            PopupKind::Power { event: PowerEvent::Critical, .. } => CRITICAL_MS,
            PopupKind::Power { event: PowerEvent::Low, .. } => LOW_MS,
            PopupKind::Power { .. } => POWER_MS,
            PopupKind::MissedCall(_) => MISSED_MS,
            PopupKind::Call { call, .. } if call.state.is_ringing() || call.state.is_live() => return None,
            PopupKind::Call { .. } => LONG_MS,
            PopupKind::Volume { .. } | PopupKind::Mic(_) | PopupKind::Caps(_) | PopupKind::Brightness(_) => t.level,
        })
    }

    pub fn priority(&self) -> u8 {
        use priority::*;
        match self {
            PopupKind::Simulated(k) => k.priority(),
            PopupKind::Call { call, .. } if call.state.is_ringing() => INCOMING_CALL,
            PopupKind::Call { .. } => ACTIVE_CALL,
            PopupKind::Power { event: PowerEvent::Critical, .. } => CRITICAL_BATTERY,
            PopupKind::Volume { .. } | PopupKind::Mic(_) | PopupKind::Caps(_) | PopupKind::Brightness(_) => LEVEL,
            PopupKind::Power { event: PowerEvent::Low, .. } | PopupKind::MissedCall(_) | PopupKind::Error(_) => IMPORTANT,
            PopupKind::Notification { important: true, .. } | PopupKind::Reminder { .. } | PopupKind::Timer { .. } => IMPORTANT,
            PopupKind::Notification { .. } | PopupKind::Note { .. } => STANDARD,
            PopupKind::Bluetooth { .. } | PopupKind::System { .. } => CONNECTION,
            PopupKind::Power { .. } => CHARGING,
        }
    }

    /// Only worth showing at once: a level that waited would be out of date.
    fn transient(&self) -> bool {
        match self {
            PopupKind::Simulated(k) => k.transient(),
            _ => self.size() == SizeClass::Level && !self.is_call_card(),
        }
    }

    /// A call that rings or goes on (simulated or not).
    pub fn is_call_card(&self) -> bool {
        match self {
            PopupKind::Simulated(k) => k.is_call_card(),
            k => matches!(k, PopupKind::Call { .. }),
        }
    }

    fn slot(&self) -> Slot<'_> {
        match self {
            PopupKind::Simulated(k) => k.slot(),
            // Two reminders both show.
            PopupKind::Reminder { .. } => Slot::Whole(self),
            PopupKind::Notification { aumid, .. } if !aumid.is_empty() => Slot::Notification(aumid),
            PopupKind::Bluetooth { name, .. } => Slot::Device(name),
            PopupKind::System { topic, .. } => Slot::Topic(*topic),
            // An alert, the charger and energy saver each keep their own news.
            PopupKind::Power { event, .. } => Slot::Power(match event {
                PowerEvent::Low | PowerEvent::Critical => 0,
                PowerEvent::SaverOn | PowerEvent::SaverOff => 1,
                _ => 2,
            }),
            PopupKind::Call { call, .. } => Slot::Call(&call.key),
            PopupKind::MissedCall(call) => Slot::Missed(&call.key),
            _ => Slot::Kind(discriminant(self)),
        }
    }

    /// `self` replaces `old`: a later notification of the same app counts
    /// the earlier ones (an update of the same one doesn't).
    fn replacing(mut self, old: &PopupKind) -> PopupKind {
        if let (PopupKind::Notification { id, more, .. }, PopupKind::Notification { id: old_id, more: old_more, .. }) = (&mut self, old) {
            *more = if id == old_id { *old_more } else { old_more + 1 };
        }
        self
    }

    /// The island's size for it.
    pub fn size(&self) -> SizeClass {
        match self {
            PopupKind::Simulated(k) => k.size(),
            PopupKind::Volume { .. } | PopupKind::Brightness(_) | PopupKind::Mic(_) | PopupKind::Caps(_) => SizeClass::Level,
            PopupKind::Call { compact: true, call } if call.state.is_live() => SizeClass::Level,
            PopupKind::Call { call, .. } if call.state.is_ringing() => SizeClass::Card,
            PopupKind::Notification { body, .. } if !body.is_empty() => SizeClass::Card,
            _ => SizeClass::Popup,
        }
    }

    /// Windows has a popup of its own for it.
    pub fn doubles_windows(&self) -> bool {
        matches!(self, PopupKind::Volume { .. } | PopupKind::Brightness(_))
    }

    /// Waits until it can be seen, when the island is hidden or open.
    pub fn can_wait(&self) -> bool {
        match self {
            PopupKind::Simulated(k) => k.can_wait(),
            k => matches!(k, PopupKind::Reminder { .. } | PopupKind::MissedCall(_) | PopupKind::Call { .. }),
        }
    }

    /// Stays until it is taken away (a call that rings or goes on).
    pub fn sticky(&self) -> bool {
        self.duration(Times::default()).is_none()
    }

    /// The call it is about, if any.
    pub fn call_key(&self) -> Option<&str> {
        match self {
            PopupKind::Call { call, .. } | PopupKind::MissedCall(call) => Some(&call.key),
            PopupKind::Simulated(k) => k.call_key(),
            _ => None,
        }
    }
}

struct Entry {
    kind: PopupKind,
    prio: u8,
    /// Order of arrival, among equals.
    seq: u64,
    /// Time it still has; `None`: until taken away.
    left: Option<u64>,
}

/// One popup at a time, the most important first; among equals, in order of
/// arrival. A popup of the same kind replaces the showing one (or a waiting
/// one) and restarts its time. A more important one pushes the showing one
/// back into the queue with the time it had left. A waiting popup's time
/// starts when the one before it ends. While held (the pointer is on it), the
/// showing popup's time stands still.
#[derive(Default)]
pub struct PopupQueue {
    showing: Option<(Entry, Option<u64>)>,
    waiting: Vec<Entry>,
    seq: u64,
    held: Option<u64>,
}

impl PopupQueue {
    /// Adds a popup. False when it was dropped: a level that can't show now.
    pub fn push(&mut self, k: PopupKind, now_ms: u64, t: Times) -> bool {
        let prio = k.priority();
        let left = k.duration(t);
        if let Some((cur, deadline)) = &mut self.showing
            && cur.kind.slot() == k.slot()
        {
            cur.kind = k.replacing(&cur.kind);
            cur.prio = prio;
            *deadline = left.map(|l| now_ms + l);
            // A call answered is less important than one ringing: what
            // waits may come first now.
            self.make_way(now_ms);
            return true;
        }
        if let Some(w) = self.waiting.iter_mut().find(|w| w.kind.slot() == k.slot()) {
            w.kind = k.replacing(&w.kind);
            w.prio = prio;
            w.left = left;
            return true;
        }
        self.seq += 1;
        let entry = Entry { kind: k, prio, seq: self.seq, left };
        let Some((cur, _)) = &self.showing else {
            self.showing = Some((entry, left.map(|l| now_ms + l)));
            return true;
        };
        if prio > cur.prio {
            self.put_back(now_ms);
            self.showing = Some((entry, left.map(|l| now_ms + l)));
            return true;
        }
        if entry.kind.transient() && cur.prio > prio {
            return false;
        }
        self.waiting.push(entry);
        self.trim();
        true
    }

    /// The showing popup goes back into the queue with the time it had left
    /// (a level is dropped: it would be out of date).
    fn put_back(&mut self, now_ms: u64) {
        let held = self.held.take();
        let Some((mut cur, deadline)) = self.showing.take() else { return };
        if cur.kind.transient() {
            return;
        }
        // Held, its time stood still since then.
        let now = held.unwrap_or(now_ms);
        cur.left = deadline.map(|d| d.saturating_sub(now).max(MIN_RESUME_MS));
        self.waiting.push(cur);
    }

    /// A waiting popup more important than the showing one takes its place.
    fn make_way(&mut self, now_ms: u64) {
        let Some((cur, _)) = &self.showing else { return };
        let Some(best) = self.best() else { return };
        if self.waiting[best].prio > cur.prio {
            self.put_back(now_ms);
            self.showing = self.next(now_ms);
        }
    }

    /// The waiting popup to show next.
    fn best(&self) -> Option<usize> {
        (0..self.waiting.len()).max_by(|&a, &b| {
            let (a, b) = (&self.waiting[a], &self.waiting[b]);
            a.prio.cmp(&b.prio).then(b.seq.cmp(&a.seq))
        })
    }

    /// Takes the next waiting popup, starting at `start_ms`.
    fn next(&mut self, start_ms: u64) -> Option<(Entry, Option<u64>)> {
        let e = self.waiting.remove(self.best()?);
        let deadline = e.left.map(|l| start_ms + l);
        Some((e, deadline))
    }

    /// Too many waiting: the least important (and oldest of those) goes,
    /// never a call or one that must be seen. A notification is still in
    /// the Notifications tab.
    fn trim(&mut self) {
        while self.waiting.len() > MAX_WAITING {
            let Some(at) = (0..self.waiting.len())
                .filter(|&i| !self.waiting[i].kind.can_wait())
                .min_by(|&a, &b| self.waiting[a].prio.cmp(&self.waiting[b].prio).then(self.waiting[a].seq.cmp(&self.waiting[b].seq)))
            else {
                return;
            };
            self.waiting.remove(at);
        }
    }

    /// The popup to show at `now_ms`, advancing past expired ones.
    pub fn current(&mut self, now_ms: u64) -> Option<&PopupKind> {
        while let Some((_, Some(deadline))) = self.showing {
            if now_ms < deadline || self.held.is_some() {
                break;
            }
            self.showing = self.next(deadline);
        }
        self.showing.as_ref().map(|(e, _)| &e.kind)
    }

    /// The popup showing now, as it is (without advancing).
    pub fn showing(&self) -> Option<&PopupKind> {
        self.showing.as_ref().map(|(e, _)| &e.kind)
    }

    /// When the showing popup ends (for arming a one-shot timer); none while
    /// held or for a call.
    pub fn deadline(&self) -> Option<u64> {
        if self.held.is_some() {
            return None;
        }
        self.showing.as_ref().and_then(|(_, d)| *d)
    }

    /// The pointer is on the popup (or has left it): its time stands still
    /// meanwhile and goes on afterwards.
    pub fn hold(&mut self, on: bool, now_ms: u64) {
        match (on, self.held) {
            (true, None) if self.showing.is_some() => self.held = Some(now_ms),
            (false, Some(since)) => {
                self.held = None;
                if let Some((_, Some(d))) = &mut self.showing {
                    *d += now_ms.saturating_sub(since);
                }
            }
            _ => {}
        }
    }

    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    /// Takes away the popups `gone` picks (a call that ended); the next one
    /// starts now. True when the showing one went.
    pub fn remove(&mut self, gone: impl Fn(&PopupKind) -> bool, now_ms: u64) -> bool {
        self.waiting.retain(|e| !gone(&e.kind));
        if self.showing.as_ref().is_some_and(|(e, _)| gone(&e.kind)) {
            self.held = None;
            self.showing = self.next(now_ms);
            return true;
        }
        false
    }

    /// Empties it; calls, and those that hadn't shown yet and must be seen,
    /// come back.
    pub fn clear(&mut self) -> Vec<PopupKind> {
        self.held = None;
        let mut back: Vec<PopupKind> = self.showing.take().map(|(e, _)| e.kind).filter(PopupKind::is_call_card).into_iter().collect();
        let mut rest: Vec<Entry> = std::mem::take(&mut self.waiting);
        rest.sort_by_key(|e| e.seq);
        back.extend(rest.into_iter().map(|e| e.kind).filter(PopupKind::can_wait));
        back
    }
}

/// What a popup shows: an icon, a title, a detail line and optionally a level bar.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupContent {
    pub glyph: char,
    pub title: String,
    pub detail: String,
    /// 0..=1 for level popups (volume, brightness).
    pub level: Option<f32>,
    /// Muted: its level bar is dimmed.
    pub muted: bool,
}

fn on_off(b: bool) -> String {
    if b { tr("On").into() } else { tr("Off").into() }
}

/// "45 min", "1 h 20 min".
pub fn minutes_text(min: u32) -> String {
    match (min / 60, min % 60) {
        (0, m) => trf("{} min", &[&m]),
        (h, 0) => trf("{} h", &[&h]),
        (h, m) => trf("{} h {} min", &[&h, &m]),
    }
}

/// The power popup's title and detail.
fn power_text(event: PowerEvent, percent: Option<u8>, minutes: Option<u32>) -> (String, String) {
    let pct = percent.map(|p| format!("{p}%"));
    let with = |what: String| match &pct {
        Some(p) if what.is_empty() => p.clone(),
        Some(p) => format!("{p} · {what}"),
        None => what,
    };
    match event {
        PowerEvent::Plugged => {
            let title = if percent == Some(100) { tr("Power connected") } else { tr("Charging") };
            (title.into(), with(minutes.map(|m| trf("{} until full", &[&minutes_text(m)])).unwrap_or_default()))
        }
        PowerEvent::Unplugged => (tr("On battery").into(), with(minutes.map(|m| trf("{} left", &[&minutes_text(m)])).unwrap_or_default())),
        PowerEvent::Full => (tr("Fully charged").into(), tr("You can unplug the charger").into()),
        PowerEvent::Eighty => (tr("Battery at 80%").into(), tr("Unplugging now is kind to the battery").into()),
        PowerEvent::Low => (tr("Battery low").into(), with(tr("Plug in soon").into())),
        PowerEvent::Critical => (tr("Battery very low").into(), with(tr("Plug in now").into())),
        PowerEvent::SaverOn => (tr("Energy saver").into(), with(tr("On").into())),
        PowerEvent::SaverOff => (tr("Energy saver").into(), with(tr("Off").into())),
    }
}

pub fn popup_content(k: &PopupKind) -> PopupContent {
    let (glyph, title, detail, level) = match k {
        PopupKind::Simulated(inner) => return popup_content(inner),
        PopupKind::Volume { level, muted } => {
            let glyph = match (*muted, *level) {
                (true, _) => '\u{E74F}',
                (_, l) if l < 0.01 => '\u{E992}',
                (_, l) if l < 0.34 => '\u{E993}',
                (_, l) if l < 0.67 => '\u{E994}',
                _ => '\u{E995}',
            };
            let detail = if *muted { tr("Muted").into() } else { format!("{}%", (level * 100.0).round() as u32) };
            (glyph, tr("Volume").into(), detail, Some(*level))
        }
        PopupKind::Mic(muted) => {
            let glyph = if *muted { '\u{EC54}' } else { '\u{E720}' };
            (glyph, tr("Microphone").into(), if *muted { tr("Muted").into() } else { tr("On").into() }, None)
        }
        PopupKind::Caps(on) => ('\u{E765}', tr("Caps Lock").into(), on_off(*on), None),
        PopupKind::Brightness(b) => ('\u{E706}', tr("Brightness").into(), format!("{b}%"), Some(*b as f32 / 100.0)),
        PopupKind::Bluetooth { name, battery, connected, kind } => {
            let word = if *connected { tr("Connected") } else { tr("Disconnected") };
            let detail = match battery {
                Some(b) if *connected => format!("{word} · {b}%"),
                _ => word.into(),
            };
            (kind.glyph(), name.clone(), detail, None)
        }
        PopupKind::Error(msg) => ('\u{E783}', tr("Settings error").into(), msg.clone(), None),
        PopupKind::Timer { minutes } => ('\u{E916}', tr("Time's up").into(), trf("Your {} minute timer", &[minutes]), None),
        PopupKind::Reminder { what, when } => ('\u{E787}', what.clone(), when.clone(), None),
        PopupKind::Notification { app, title, .. } => ('\u{EA8F}', app.clone(), title.clone(), None),
        PopupKind::Note { glyph, title, detail } => (*glyph, title.clone(), detail.clone(), None),
        PopupKind::Power { event, percent, minutes } => {
            let (title, detail) = power_text(*event, *percent, *minutes);
            let charging = matches!(event, PowerEvent::Plugged | PowerEvent::Full | PowerEvent::Eighty);
            let glyph = crate::controls::panel::battery_glyph(percent.unwrap_or(50), charging);
            (glyph, title, detail, percent.map(|p| p as f32 / 100.0))
        }
        PopupKind::System { topic, title, detail, ok } => (topic.glyph(*ok), title.clone(), detail.clone(), None),
        PopupKind::Call { call, .. } => ('\u{E717}', call.caller.clone(), call.state_line(), None),
        PopupKind::MissedCall(call) => {
            let detail = if call.source.is_empty() { tr("Missed call").to_string() } else { format!("{} · {}", tr("Missed call"), call.source) };
            ('\u{E717}', call.caller.clone(), detail, None)
        }
    };
    let muted = matches!(k, PopupKind::Volume { muted: true, .. });
    PopupContent { glyph, title, detail, level, muted }
}

impl Call {
    /// Under the caller's name: the number or where it comes from.
    fn state_line(&self) -> String {
        match (self.number.is_empty() || self.number == self.caller, self.source.is_empty()) {
            (false, false) => format!("{} · {}", self.number, self.source),
            (false, true) => self.number.clone(),
            (true, false) => self.source.clone(),
            (true, true) => String::new(),
        }
    }
}

pub const GREEN: Rgba = Rgba(0x30, 0xD1, 0x58, 0xFF);
pub const RED: Rgba = Rgba(0xFF, 0x45, 0x3A, 0xFF);
const AMBER: Rgba = Rgba(0xFF, 0x9F, 0x0A, 0xFF);

/// The colour that says what the popup is about.
fn tone(k: &PopupKind, accent: Rgba) -> Rgba {
    match k {
        PopupKind::Simulated(k) => tone(k, accent),
        PopupKind::Error(_) => Rgba(0xFF, 0x6B, 0x6B, 0xFF),
        PopupKind::Power { event: PowerEvent::Critical, .. } | PopupKind::MissedCall(_) => RED,
        PopupKind::Power { event: PowerEvent::Low | PowerEvent::SaverOn, .. } => AMBER,
        PopupKind::Power { event: PowerEvent::Unplugged | PowerEvent::SaverOff, .. } => accent,
        PopupKind::Power { .. } | PopupKind::Call { .. } => GREEN,
        PopupKind::System { ok: false, .. } => AMBER,
        PopupKind::Bluetooth { connected: false, .. } => Rgba(0x9A, 0x9A, 0xA0, 0xFF),
        _ => accent,
    }
}

/// The small pill: an icon, then a bar and its number, or a name and a word.
fn draw_small(p: &mut Painter, r: RectF, c: &PopupContent, icon_color: Rgba) {
    let theme = p.theme.clone();
    let icon = RectF { x: r.x + 12.0, y: r.y, w: 20.0, h: r.h };
    p.icon(c.glyph, icon, 15.0, icon_color);
    let word = TextStyle { size: 12.5, weight: 600, color: theme.text, align: Align::Right, mono: true, ..TextStyle::default() };
    let (left, right) = (icon.x + icon.w + 10.0, r.x + r.w - 16.0);
    // Room for the word, however long it is in this language.
    let word_w = (p.text_width(&c.detail, &word).ceil() + 2.0).clamp(46.0, (right - left) / 2.0);
    p.text(&c.detail, RectF { x: right - word_w, y: r.y, w: word_w, h: r.h }, &word);
    let rest = RectF { x: left, y: r.y, w: right - word_w - 8.0 - left, h: r.h };
    match c.level {
        Some(level) => {
            let color = if c.muted { theme.subtext } else { theme.accent };
            p.progress(RectF { y: r.y + (r.h - 5.0) / 2.0, h: 5.0, ..rest }, level, color);
        }
        None => p.text(&c.title, rest, &TextStyle { align: Align::Left, mono: false, ..word }),
    }
}

/// A round button with a glyph; clickable unless `busy`.
fn round_button(p: &mut Painter, r: RectF, glyph: char, back: Rgba, fore: Rgba, action: Option<PopupAction>, hits: &mut Vec<HitRegion>) {
    let busy = action.is_none();
    let back = if busy { Rgba(back.0, back.1, back.2, back.3 / 3) } else { back };
    p.circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0, back);
    p.icon(glyph, r, r.w * 0.42, fore);
    if let Some(a) = action {
        hits.push(HitRegion { rect: r, action: Action::Popup(a), drag: false });
    }
}

/// The caller's initials in a circle (no photos are given to us).
/// How far the ringing waves spread from the caller's picture, and how long one takes.
const RING_GROW: f32 = 10.0;
const RING_PERIOD_MS: u64 = 1400;

/// Two waves half a period apart: how far each has spread (0..1) and its
/// alpha, fading as it grows.
pub fn ring_waves(now_ms: u64) -> [(f32, u8); 2] {
    let wave = |offset: u64| {
        let t = ((now_ms + offset) % RING_PERIOD_MS) as f32 / RING_PERIOD_MS as f32;
        (t, ((1.0 - t) * 150.0) as u8)
    };
    [wave(0), wave(RING_PERIOD_MS / 2)]
}

/// Whether a ringing call card is showing, which then ripples.
pub fn rings(k: &PopupKind) -> bool {
    match k {
        PopupKind::Simulated(inner) => rings(inner),
        PopupKind::Call { call, .. } => call.state.is_ringing(),
        _ => false,
    }
}

fn avatar(p: &mut Painter, r: RectF, call: &Call, color: Rgba) {
    p.circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0, Rgba(color.0, color.1, color.2, 0x38));
    let st = TextStyle { size: r.w * 0.36, weight: 600, color, align: Align::Center, ..TextStyle::default() };
    p.text(&call.initials(), r, &st);
}

/// The buttons a call card offers, right to left, for what its provider can
/// really do. Busy (waiting for the provider): shown dimmed, not clickable.
fn call_buttons(call: &Call) -> Vec<(char, Rgba, Option<PopupAction>)> {
    let key = call.key.clone();
    let act = |cmd: CallCmd| Some(PopupAction::Call(key.clone(), cmd));
    let busy = matches!(call.state, CallState::Answering | CallState::Ending);
    let mut out = Vec::new();
    let grey = Rgba(0x3A, 0x3A, 0x3E, 0xFF);
    if call.state.is_ringing() {
        if call.caps.has(Caps::ANSWER) {
            out.push(('\u{E717}', GREEN, if busy { None } else { act(CallCmd::Accept) }));
        }
        if call.caps.has(Caps::DECLINE) {
            out.push(('\u{E778}', RED, if busy { None } else { act(CallCmd::Decline) }));
        }
    } else if call.state.is_live() {
        if call.caps.has(Caps::END) {
            out.push(('\u{E778}', RED, if busy { None } else { act(CallCmd::End) }));
        }
        if call.caps.has(Caps::MUTE) {
            let glyph = if call.muted { '\u{EC54}' } else { '\u{E720}' };
            out.push((glyph, grey, if busy { None } else { act(CallCmd::Mute(!call.muted)) }));
        }
    }
    // Nothing it can do itself: the call's own app can.
    if out.is_empty() && call.caps.has(Caps::OPEN_APP) && !call.open.is_empty() {
        out.push(('\u{E8A7}', grey, act(CallCmd::Open)));
    }
    out
}

fn draw_call(p: &mut Painter, r: RectF, call: &Call, now_ms: u64, pulse: bool, hits: &mut Vec<HitRegion>) {
    let theme = p.theme.clone();
    let ringing = call.state.is_ringing();
    let (av, btn) = if ringing { (48.0, 44.0) } else { (36.0, 36.0) };
    if ringing && pulse {
        let (cx, cy) = (r.x + 14.0 + av / 2.0, r.y + r.h / 2.0);
        for (grow, alpha) in ring_waves(now_ms) {
            let rad = av / 2.0 + 2.0 + grow * RING_GROW;
            p.round_rect_stroke(RectF { x: cx - rad, y: cy - rad, w: 2.0 * rad, h: 2.0 * rad }, rad, 2.0, Rgba(GREEN.0, GREEN.1, GREEN.2, alpha));
        }
    }
    avatar(p, RectF { x: r.x + 14.0, y: r.y + (r.h - av) / 2.0, w: av, h: av }, call, GREEN);
    let buttons = call_buttons(call);
    let mut x = r.x + r.w - 14.0 - btn;
    for (glyph, back, action) in buttons.iter() {
        let fore = Rgba(0xFF, 0xFF, 0xFF, 0xFF);
        round_button(p, RectF { x, y: r.y + (r.h - btn) / 2.0, w: btn, h: btn }, *glyph, *back, fore, action.clone(), hits);
        x -= btn + 12.0;
    }
    let text_x = r.x + 14.0 + av + 12.0;
    let text_w = (x + btn - 4.0 - text_x).max(40.0);
    let name = TextStyle { size: if ringing { 15.0 } else { 13.5 }, weight: 600, color: theme.text, ..TextStyle::default() };
    let sub = TextStyle { size: 12.0, weight: 400, color: theme.subtext, ..TextStyle::default() };
    let status = call.note.clone().unwrap_or_else(|| call.status(now_ms));
    let status_st = TextStyle { color: if call.note.is_some() { AMBER } else if ringing { GREEN } else { theme.subtext }, mono: !ringing, ..sub };
    if ringing {
        p.text(&call.caller, RectF { x: text_x, y: r.y + 12.0, w: text_w, h: 22.0 }, &name);
        p.text(&call.state_line(), RectF { x: text_x, y: r.y + 34.0, w: text_w, h: 18.0 }, &sub);
        p.text(&status, RectF { x: text_x, y: r.y + 53.0, w: text_w, h: 18.0 }, &status_st);
    } else {
        p.text(&call.caller, RectF { x: text_x, y: r.y + 10.0, w: text_w, h: 20.0 }, &name);
        p.text(&status, RectF { x: text_x, y: r.y + 30.0, w: text_w, h: 18.0 }, &status_st);
    }
}

/// A call going on, small: a green phone, the name and the time; a click
/// shows the buttons again.
fn draw_call_pill(p: &mut Painter, r: RectF, call: &Call, now_ms: u64, hits: &mut Vec<HitRegion>) {
    let c = PopupContent { glyph: '\u{E717}', title: call.caller.clone(), detail: call.status(now_ms), level: None, muted: false };
    draw_small(p, r, &c, GREEN);
    hits.push(HitRegion { rect: r, action: Action::Popup(PopupAction::CallDetails), drag: false });
}

/// A battery drawn as a shape, filled to `percent`.
fn battery_shape(p: &mut Painter, r: RectF, percent: Option<u8>, fill: Rgba, line: Rgba) {
    let body = RectF { w: r.w - 3.0, ..r };
    p.round_rect_stroke(body, 5.0, 1.5, line);
    p.round_rect(RectF { x: r.x + r.w - 2.5, y: r.y + r.h * 0.33, w: 2.5, h: r.h * 0.34 }, 1.0, line);
    let f = percent.unwrap_or(0).min(100) as f32 / 100.0;
    if f > 0.0 {
        let inner = RectF { x: body.x + 3.0, y: body.y + 3.0, w: ((body.w - 6.0) * f).max(3.0), h: body.h - 6.0 };
        p.round_rect(inner, 2.5, fill);
    }
}

fn draw_notification(p: &mut Painter, r: RectF, k: &PopupKind) {
    let PopupKind::Notification { app, title, body, aumid, at_ms, more, .. } = k else { return };
    let theme = p.theme.clone();
    let tile = RectF { x: r.x + 14.0, y: r.y + 14.0, w: 36.0, h: 36.0 };
    match crate::ui::app_icons::get(aumid) {
        Some(bmp) => p.scaled_image(&bmp, RectF { x: tile.x + 2.0, y: tile.y + 2.0, w: 32.0, h: 32.0 }),
        None => {
            let a = theme.accent;
            p.round_rect(tile, 10.0, Rgba(a.0, a.1, a.2, 0x2E));
            p.icon('\u{EA8F}', tile, 17.0, theme.icon_colour());
        }
    }
    let x = tile.x + tile.w + 12.0;
    let right = r.x + r.w - 16.0;
    let small = TextStyle { size: 11.5, weight: 600, color: theme.subtext, ..TextStyle::default() };
    let when = crate::clipboard::panel::relative_time(now_unix_ms(), *at_ms);
    let when_st = TextStyle { align: Align::Right, weight: 400, ..small };
    let when_w = p.text_width(&when, &when_st).ceil() + 2.0;
    p.text(&when, RectF { x: right - when_w, y: r.y + 10.0, w: when_w, h: 16.0 }, &when_st);
    let head = if *more > 0 { format!("{app} · +{more}") } else { app.clone() };
    p.text(&head, RectF { x, y: r.y + 10.0, w: right - when_w - 8.0 - x, h: 16.0 }, &small);
    let title_st = TextStyle { size: 13.5, weight: 600, color: theme.text, ..TextStyle::default() };
    let body_st = TextStyle { size: 12.5, weight: 400, color: theme.subtext, ..TextStyle::default() };
    if body.is_empty() {
        p.text(title, RectF { x, y: r.y + 28.0, w: right - x, h: 20.0 }, &title_st);
    } else {
        p.text(title, RectF { x, y: r.y + 28.0, w: right - x, h: 20.0 }, &title_st);
        p.text(body, RectF { x, y: r.y + 50.0, w: right - x, h: 18.0 }, &body_st);
    }
}

/// The "Simulation" tag on a test popup: a small amber pill at the bottom
/// edge, where no popup draws text.
fn simulation_tag(p: &mut Painter, r: RectF) {
    let st = TextStyle { size: 9.5, weight: 600, color: Rgba(0x1A, 0x12, 0x00, 0xFF), align: Align::Center, ..TextStyle::default() };
    let label = tr("Simulation");
    let w = p.text_width(label, &st).ceil() + 14.0;
    let pill = RectF { x: r.x + (r.w - w) / 2.0, y: r.y + r.h - 13.0, w, h: 12.0 };
    p.round_rect(pill, 6.0, AMBER);
    p.text(label, pill, &st);
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Draws a popup filling `r` (the island at the popup's size); its buttons
/// go into `hits`.
/// `pulse`: a ringing call ripples around its picture (calls.ring_animation,
/// and only while Windows plays animations).
pub fn draw(p: &mut Painter, r: RectF, k: &PopupKind, now_ms: u64, pulse: bool, hits: &mut Vec<HitRegion>) {
    let theme = p.theme.clone();
    match k {
        PopupKind::Simulated(inner) => {
            draw(p, r, inner, now_ms, pulse, hits);
            return simulation_tag(p, r);
        }
        PopupKind::Call { call, compact: true } if call.state.is_live() => return draw_call_pill(p, r, call, now_ms, hits),
        PopupKind::Call { call, .. } => return draw_call(p, r, call, now_ms, pulse, hits),
        PopupKind::Notification { .. } => return draw_notification(p, r, k),
        _ => {}
    }
    let c = popup_content(k);
    let accent = tone(k, theme.accent);
    if k.size() == SizeClass::Level {
        return draw_small(p, r, &c, theme.icon_colour());
    }
    let tile = RectF { x: r.x + 12.0, y: r.y + (r.h - 40.0) / 2.0, w: 40.0, h: 40.0 };
    if let PopupKind::Power { percent, .. } = k {
        battery_shape(p, RectF { x: tile.x, y: tile.y + 11.0, w: 40.0, h: 18.0 }, *percent, accent, theme.subtext);
        if matches!(k, PopupKind::Power { event: PowerEvent::Plugged, .. }) {
            p.icon('\u{E945}', RectF { x: tile.x, y: tile.y + 11.0, w: 37.0, h: 18.0 }, 10.0, theme.text);
        }
    } else {
        p.round_rect(tile, 12.0, Rgba(accent.0, accent.1, accent.2, 0x2E));
        p.icon(c.glyph, tile, 18.0, accent);
    }
    let text_x = tile.x + tile.w + 12.0;
    let mut text_w = r.x + r.w - 16.0 - text_x;
    // The battery's number, large, on the right.
    if let PopupKind::Power { percent: Some(pct), .. } = k {
        let big = TextStyle { size: 20.0, weight: 600, color: accent, align: Align::Right, mono: true, ..TextStyle::default() };
        let s = format!("{pct}%");
        let w = p.text_width(&s, &big).ceil() + 2.0;
        p.text(&s, RectF { x: r.x + r.w - 16.0 - w, y: r.y, w, h: r.h }, &big);
        text_w -= w + 8.0;
    }
    let title = TextStyle { size: 13.0, weight: 600, color: theme.text, ..TextStyle::default() };
    let sub = TextStyle { size: 12.0, weight: 400, color: theme.subtext, ..TextStyle::default() };
    p.text(&c.title, RectF { x: text_x, y: r.y + 10.0, w: text_w, h: 20.0 }, &title);
    p.text(&c.detail, RectF { x: text_x, y: r.y + 30.0, w: text_w, h: 18.0 }, &sub);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::Provider;

    const T: Times = Times { level: 1500, notification: 5000 };
    fn t(level: u64) -> Times {
        Times { level, ..T }
    }

    #[test]
    fn ringing_waves_grow_and_fade_and_take_turns() {
        let [(a, alpha_a), (b, _)] = ring_waves(0);
        assert_eq!((a, alpha_a), (0.0, 150), "a wave starts at the picture, strongest");
        assert!((b - 0.5).abs() < 1e-6, "the other is half way");
        let [(later, alpha_later), _] = ring_waves(RING_PERIOD_MS * 3 / 4);
        assert!(later > a && alpha_later < alpha_a, "it spreads and fades");
        assert_eq!(ring_waves(RING_PERIOD_MS), ring_waves(0), "and starts again");
        assert!(rings(&call("k", CallState::Incoming)));
        assert!(rings(&PopupKind::Simulated(Box::new(call("k", CallState::Incoming)))));
        assert!(!rings(&call("k", CallState::Active)), "only while it rings");
    }

    #[test]
    #[ignore = "a picture for the README"]
    fn picture_island_popups() {
        let island = crate::config::IslandCfg::default();
        let shots: Vec<(&str, PopupKind)> = vec![
            ("popup-call", PopupKind::Simulated(Box::new(call("k", CallState::Incoming)))),
            ("popup-charger", PopupKind::Power { event: PowerEvent::Plugged, percent: Some(64), minutes: None }),
            ("popup-bluetooth", Simulation::Bluetooth.popup(0).expect("a popup")),
            ("popup-usb", Simulation::Usb.popup(0).expect("a popup")),
            ("popup-notification", Simulation::Notification.popup(0).expect("a popup")),
        ];
        for (name, k) in shots {
            let (w, h) = crate::layout::island_size_dip(&island, k.size());
            crate::ui::painter::shot::take(name, w.round() as u32, h.round() as u32, |p| {
                let mut hits = Vec::new();
                draw(p, RectF { x: 0.0, y: 0.0, w, h }, &k, 350, true, &mut hits);
            });
        }
    }

    fn notice(aumid: &str, id: u32, important: bool) -> PopupKind {
        PopupKind::Notification { app: "Chat".into(), title: "Hi".into(), body: String::new(), aumid: aumid.into(), id, at_ms: 0, important, more: 0 }
    }

    fn call(key: &str, state: CallState) -> PopupKind {
        let call = Call {
            key: key.into(),
            provider: Provider::Simulation,
            caller: "Test caller".into(),
            number: String::new(),
            source: "Simulation".into(),
            open: String::new(),
            state,
            muted: false,
            caps: Caps::DETECT.with(Caps::ANSWER).with(Caps::DECLINE).with(Caps::END).with(Caps::MUTE),
            since_ms: None,
            note: None,
        };
        PopupKind::Call { call, compact: false }
    }

    fn bt(name: &str, connected: bool) -> PopupKind {
        PopupKind::Bluetooth { name: name.into(), battery: Some(80), connected, kind: DeviceKind::Headphones }
    }

    #[test]
    fn volume_content_shows_percent_and_mute_glyph() {
        let c = popup_content(&PopupKind::Volume { level: 0.42, muted: false });
        assert_eq!((c.title.as_str(), c.detail.as_str(), c.level), ("Volume", "42%", Some(0.42)));
        let m = popup_content(&PopupKind::Volume { level: 0.42, muted: true });
        assert_eq!((m.glyph, m.detail.as_str()), ('\u{E74F}', "Muted"));
    }

    #[test]
    fn bluetooth_content_shows_battery_when_known() {
        let c = popup_content(&bt("Buds", true));
        assert_eq!((c.title.as_str(), c.detail.as_str(), c.level), ("Buds", "Connected · 80%", None));
        let n = popup_content(&PopupKind::Bluetooth { name: "Mouse".into(), battery: None, connected: true, kind: DeviceKind::Mouse });
        assert_eq!((n.detail.as_str(), n.glyph), ("Connected", '\u{E962}'));
        // Gone: no battery is claimed for it.
        assert_eq!(popup_content(&bt("Buds", false)).detail, "Disconnected");
    }

    #[test]
    fn devices_are_told_apart_by_their_class() {
        assert_eq!(DeviceKind::from_class(4, 6), DeviceKind::Headphones);
        assert_eq!(DeviceKind::from_class(4, 1), DeviceKind::Headphones);
        assert_eq!(DeviceKind::from_class(4, 5), DeviceKind::Speaker);
        assert_eq!(DeviceKind::from_class(5, 0b10_0000), DeviceKind::Mouse);
        assert_eq!(DeviceKind::from_class(5, 0b01_0000), DeviceKind::Keyboard);
        assert_eq!(DeviceKind::from_class(5, 0b00_0010), DeviceKind::Controller);
        assert_eq!(DeviceKind::from_class(2, 3), DeviceKind::Phone);
        assert_eq!(DeviceKind::from_class(0, 0), DeviceKind::Other);
        // LE devices say it with their appearance instead.
        assert_eq!(DeviceKind::from_appearance(37, 1), DeviceKind::Headphones);
        assert_eq!(DeviceKind::from_appearance(15, 2), DeviceKind::Mouse);
        assert_eq!(DeviceKind::from_appearance(15, 4), DeviceKind::Controller);
        assert_eq!(DeviceKind::from_appearance(999, 0), DeviceKind::Other);
    }

    #[test]
    fn caps_and_mic_content() {
        assert_eq!(popup_content(&PopupKind::Caps(true)).detail, "On");
        assert_eq!(popup_content(&PopupKind::Mic(true)).glyph, '\u{EC54}');
        assert_eq!(popup_content(&PopupKind::Brightness(70)).level, Some(0.7));
    }

    #[test]
    fn power_news_says_only_what_windows_gave() {
        let plug = popup_content(&PopupKind::Power { event: PowerEvent::Plugged, percent: Some(64), minutes: None });
        assert_eq!((plug.title.as_str(), plug.detail.as_str()), ("Charging", "64%"));
        let timed = popup_content(&PopupKind::Power { event: PowerEvent::Unplugged, percent: Some(64), minutes: Some(195) });
        assert_eq!((timed.title.as_str(), timed.detail.as_str()), ("On battery", "64% · 3 h 15 min left"));
        let full = popup_content(&PopupKind::Power { event: PowerEvent::Plugged, percent: Some(100), minutes: None });
        assert_eq!(full.title, "Power connected", "nothing is charging at 100%");
        let unknown = popup_content(&PopupKind::Power { event: PowerEvent::Unplugged, percent: None, minutes: None });
        assert_eq!(unknown.detail, "", "no number is made up");
    }

    #[test]
    fn minutes_read_as_hours_and_minutes() {
        assert_eq!(minutes_text(45), "45 min");
        assert_eq!(minutes_text(60), "1 h");
        assert_eq!(minutes_text(80), "1 h 20 min");
    }

    #[test]
    fn same_kind_replaces_and_extends() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Volume { level: 0.2, muted: false }, 0, t(1500));
        q.push(PopupKind::Volume { level: 0.4, muted: false }, 1000, t(1500));
        assert_eq!(q.current(2400), Some(&PopupKind::Volume { level: 0.4, muted: false }));
        assert_eq!(q.current(2600), None);
    }

    #[test]
    fn different_kind_queues_fifo() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Caps(true), 0, t(1500));
        q.push(PopupKind::Mic(true), 100, t(1500));
        assert_eq!(q.current(200), Some(&PopupKind::Caps(true)));
        assert_eq!(q.current(1600), Some(&PopupKind::Mic(true)));
        assert_eq!(q.current(3200), None);
    }

    #[test]
    fn two_reminders_for_the_same_time_both_show() {
        let r = |what: &str| PopupKind::Reminder { what: what.into(), when: "Today, 18:00".into() };
        let mut q = PopupQueue::default();
        q.push(r("a"), 0, t(1000));
        q.push(r("b"), 0, t(1000));
        q.push(r("c"), 0, t(1000));
        assert_eq!(q.current(REMINDER_MS - 1), Some(&r("a")));
        assert_eq!(q.current(REMINDER_MS + 1), Some(&r("b")));
        assert_eq!(q.current(2 * REMINDER_MS + 1), Some(&r("c")));
    }

    #[test]
    fn opening_the_island_keeps_the_reminders_not_shown_yet() {
        let r = |what: &str| PopupKind::Reminder { what: what.into(), when: "Today, 18:00".into() };
        let mut q = PopupQueue::default();
        q.push(r("seen"), 0, t(1000));
        q.push(PopupKind::Timer { minutes: 5 }, 0, t(1000));
        q.push(r("next"), 0, t(1000));
        assert_eq!(q.clear(), [r("next")]);
        assert_eq!(q.current(0), None);
    }

    #[test]
    fn expired_popup_advances() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Brightness(50), 0, t(1000));
        q.push(PopupKind::Caps(false), 0, t(1000));
        assert_eq!(q.current(1001), Some(&PopupKind::Caps(false)));
        assert!(q.deadline().is_some());
    }

    #[test]
    fn error_uses_5000ms() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Error("bad".into()), 0, t(1500));
        assert!(q.current(4999).is_some());
        assert!(q.current(5001).is_none());
    }

    #[test]
    fn bluetooth_uses_3000ms_and_notifications_their_own_time() {
        let mut q = PopupQueue::default();
        q.push(bt("Buds", true), 0, t(1500));
        assert!(q.current(2999).is_some());
        assert!(q.current(3001).is_none());
        q.push(notice("app", 1, false), 10_000, Times { level: 1500, notification: 7000 });
        assert!(q.current(16_999).is_some());
        assert!(q.current(17_001).is_none());
    }

    #[test]
    fn same_kind_waiting_in_queue_is_updated_in_place() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Caps(true), 0, t(1000));
        q.push(PopupKind::Volume { level: 0.1, muted: false }, 0, t(1000));
        q.push(PopupKind::Volume { level: 0.9, muted: false }, 10, t(1000));
        assert_eq!(q.current(1001), Some(&PopupKind::Volume { level: 0.9, muted: false }));
    }

    #[test]
    fn an_incoming_call_pushes_a_notification_aside_and_it_comes_back_with_its_time() {
        let mut q = PopupQueue::default();
        q.push(notice("chat", 1, false), 0, T);
        q.push(call("c1", CallState::Incoming), 2000, T);
        assert!(matches!(q.current(2000), Some(PopupKind::Call { .. })));
        assert_eq!(q.deadline(), None, "a ringing call stays until it is taken away");
        assert!(matches!(q.current(60_000), Some(PopupKind::Call { .. })));
        assert!(q.remove(|k| k.call_key() == Some("c1"), 60_000));
        // It had 3 s left when the call came.
        assert!(matches!(q.current(60_000), Some(PopupKind::Notification { .. })));
        assert_eq!(q.deadline(), Some(63_000));
    }

    #[test]
    fn a_popup_pushed_aside_near_its_end_still_comes_back_long_enough_to_read() {
        let mut q = PopupQueue::default();
        q.push(notice("chat", 1, false), 0, T);
        q.push(call("c1", CallState::Incoming), 4900, T);
        q.remove(|k| k.call_key().is_some(), 10_000);
        assert_eq!(q.deadline(), Some(10_000 + MIN_RESUME_MS));
    }

    #[test]
    fn events_wait_in_order_of_priority_then_arrival() {
        let mut q = PopupQueue::default();
        q.push(bt("Buds", true), 0, T);
        q.push(PopupKind::Power { event: PowerEvent::Plugged, percent: Some(50), minutes: None }, 10, T);
        q.push(notice("a", 1, false), 20, T);
        q.push(notice("b", 1, true), 30, T);
        q.push(PopupKind::System { topic: Topic::Usb, title: "USB".into(), detail: String::new(), ok: true }, 40, T);
        let mut order = Vec::new();
        let mut now = 0;
        while let Some(k) = q.current(now).cloned() {
            if order.last() != Some(&k) {
                order.push(k);
            }
            now += 100;
        }
        let names: Vec<u8> = order.iter().map(PopupKind::priority).collect();
        assert_eq!(names, [80, 60, 50, 50, 40], "most important first; Bluetooth, pushed aside, before the later USB news");
    }

    #[test]
    fn a_critical_battery_comes_before_an_active_call_but_not_a_ringing_one() {
        let mut q = PopupQueue::default();
        q.push(call("c1", CallState::Incoming), 0, T);
        let critical = PopupKind::Power { event: PowerEvent::Critical, percent: Some(9), minutes: None };
        q.push(critical.clone(), 100, T);
        assert!(matches!(q.current(200), Some(PopupKind::Call { .. })));
        // Answered: the call is less important than an empty battery now.
        q.push(call("c1", CallState::Active), 300, T);
        assert_eq!(q.current(300), Some(&critical));
        // Afterwards the call is back, still without an end.
        assert!(matches!(q.current(300 + CRITICAL_MS), Some(PopupKind::Call { .. })));
        assert_eq!(q.deadline(), None);
    }

    #[test]
    fn a_volume_change_shows_over_a_call_but_never_waits_behind_a_ringing_one() {
        let mut q = PopupQueue::default();
        q.push(call("c1", CallState::Active), 0, T);
        assert!(q.push(PopupKind::Volume { level: 0.5, muted: false }, 10, T));
        assert!(matches!(q.current(20), Some(PopupKind::Volume { .. })));
        assert!(matches!(q.current(10 + 1500), Some(PopupKind::Call { .. })), "the call comes back");
        q.push(call("c2", CallState::Incoming), 2000, T);
        assert!(!q.push(PopupKind::Volume { level: 0.6, muted: false }, 2100, T), "out of date by the time it could show");
        q.remove(|k| k.call_key() == Some("c2"), 3000);
        assert!(matches!(q.current(3000), Some(PopupKind::Call { .. })));
    }

    #[test]
    fn a_level_pushed_aside_is_dropped_not_shown_late() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Volume { level: 0.5, muted: false }, 0, T);
        q.push(call("c1", CallState::Incoming), 100, T);
        q.remove(|k| k.call_key().is_some(), 200);
        assert_eq!(q.current(200), None);
    }

    #[test]
    fn notifications_of_one_app_are_counted_not_queued_one_by_one() {
        let mut q = PopupQueue::default();
        q.push(notice("chat", 1, false), 0, T);
        q.push(notice("chat", 2, false), 100, T);
        q.push(notice("chat", 3, false), 200, T);
        // The same one updated isn't counted again.
        q.push(notice("chat", 3, false), 300, T);
        assert!(matches!(q.current(400), Some(PopupKind::Notification { id: 3, more: 2, .. })));
        assert_eq!(q.current(300 + 5001), None, "one popup, its time restarted by the last");
    }

    #[test]
    fn a_device_that_connects_and_disconnects_shows_its_latest_state_once() {
        let mut q = PopupQueue::default();
        q.push(notice("chat", 1, false), 0, T);
        q.push(bt("Buds", true), 10, T);
        q.push(bt("Buds", false), 20, T);
        q.push(bt("Mouse", true), 30, T);
        assert!(matches!(q.current(5001), Some(PopupKind::Bluetooth { connected: false, .. })));
        assert!(matches!(q.current(5001 + 3000), Some(PopupKind::Bluetooth { name, .. }) if name == "Mouse"));
    }

    #[test]
    fn holding_a_popup_stops_its_time_until_the_pointer_leaves() {
        let mut q = PopupQueue::default();
        q.push(notice("chat", 1, false), 0, T);
        q.hold(true, 1000);
        assert_eq!(q.deadline(), None);
        assert!(q.current(20_000).is_some(), "still there while held");
        q.hold(false, 20_000);
        assert_eq!(q.deadline(), Some(24_000), "the 4 s it had left");
        assert!(q.current(23_999).is_some());
        assert!(q.current(24_001).is_none());
    }

    #[test]
    fn a_held_popup_pushed_aside_keeps_the_time_it_had_when_held() {
        let mut q = PopupQueue::default();
        q.push(notice("chat", 1, false), 0, T);
        q.hold(true, 1000);
        q.push(call("c1", CallState::Incoming), 30_000, T);
        assert!(!q.held(), "the call isn't held by the pointer that was on the notification");
        q.remove(|k| k.call_key().is_some(), 40_000);
        assert_eq!(q.deadline(), Some(44_000));
    }

    #[test]
    fn opening_the_island_keeps_calls_and_missed_calls() {
        let mut q = PopupQueue::default();
        q.push(call("c1", CallState::Active), 0, T);
        q.push(notice("chat", 1, false), 10, T);
        let missed = match call("c0", CallState::Missed) {
            PopupKind::Call { call, .. } => PopupKind::MissedCall(call),
            _ => unreachable!(),
        };
        q.push(missed.clone(), 20, T);
        let back = q.clear();
        assert_eq!(back.len(), 2);
        assert!(matches!(back[0], PopupKind::Call { .. }));
        assert_eq!(back[1], missed);
    }

    #[test]
    fn a_flood_of_events_is_bounded_but_never_loses_a_call() {
        let mut q = PopupQueue::default();
        q.push(call("c1", CallState::Incoming), 0, T);
        q.push(call("c2", CallState::Incoming), 0, T);
        for i in 0..100 {
            q.push(notice(&format!("app{i}"), i, false), i as u64, T);
        }
        assert!(q.waiting.len() <= MAX_WAITING);
        assert!(q.waiting.iter().any(|e| e.kind.call_key() == Some("c2")));
    }

    #[test]
    fn calls_and_notifications_with_text_take_the_large_card() {
        assert_eq!(call("c", CallState::Incoming).size(), SizeClass::Card);
        assert_eq!(call("c", CallState::Active).size(), SizeClass::Popup);
        let PopupKind::Call { call: c, .. } = call("c", CallState::Active) else { unreachable!() };
        assert_eq!(PopupKind::Call { call: c, compact: true }.size(), SizeClass::Level);
        assert_eq!(notice("a", 1, false).size(), SizeClass::Popup);
        let PopupKind::Notification { app, title, aumid, id, at_ms, important, more, .. } = notice("a", 1, false) else { unreachable!() };
        let with_body = PopupKind::Notification { app, title, body: "See you".into(), aumid, id, at_ms, important, more };
        assert_eq!(with_body.size(), SizeClass::Card);
    }

    #[test]
    fn a_simulation_behaves_like_the_real_popup_it_stands_for() {
        let sim = PopupKind::Simulated(Box::new(call("sim:1", CallState::Incoming)));
        assert_eq!(sim.priority(), priority::INCOMING_CALL);
        assert_eq!(sim.size(), SizeClass::Card);
        assert!(sim.sticky() && sim.is_call_card() && sim.can_wait());
        assert_eq!(sim.call_key(), Some("sim:1"));
        let mut q = PopupQueue::default();
        q.push(sim, 0, T);
        assert!(q.remove(|k| k.call_key() == Some("sim:1"), 100));
        let PopupKind::Call { call: c, .. } = call("sim:1", CallState::Active) else { unreachable!() };
        let pill = PopupKind::Simulated(Box::new(PopupKind::Call { call: c, compact: true }));
        assert!(!pill.transient(), "a call's small pill isn't a level to drop");
    }

    #[test]
    fn a_call_card_offers_only_what_its_provider_can_do() {
        let PopupKind::Call { call: mut c, .. } = call("k", CallState::Incoming) else { unreachable!() };
        let glyphs = |c: &Call| call_buttons(c).iter().map(|b| (b.0, b.2.is_some())).collect::<Vec<_>>();
        assert_eq!(glyphs(&c), [('\u{E717}', true), ('\u{E778}', true)]);
        c.state = CallState::Answering;
        assert_eq!(glyphs(&c), [('\u{E717}', false), ('\u{E778}', false)], "busy: shown but not clickable");
        // A call only seen in a notification: open its app, nothing more.
        c.state = CallState::Incoming;
        c.caps = Caps::DETECT.with(Caps::OPEN_APP);
        c.open = "Microsoft.YourPhone_8wekyb3d8bbwe!App".into();
        assert_eq!(glyphs(&c), [('\u{E8A7}', true)]);
        c.open.clear();
        assert!(glyphs(&c).is_empty(), "no button that can't work");
    }
}
