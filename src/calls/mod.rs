//! Calls on the island: incoming, active and missed, from several providers.
//!
//! A provider says what it can really do (`Caps`); the island offers only
//! those buttons. Where a provider can't answer or decline, the card has an
//! Open button for the app that can, never a pretend Accept. A button press
//! goes to the provider, and the card changes only when the provider reports
//! the new state (`CallBook::apply`); an action that isn't confirmed in time
//! says so.
//!
//! Providers:
//! - `lines`: Windows' own phone lines (Windows.ApplicationModel.Calls,
//!   `PhoneCall`). Answers, declines, ends and mutes for real when Windows
//!   gives this app access; reports why not otherwise.
//! - `notified`: calls that Phone Link or chat apps announce with a
//!   notification. Shown with the caller; opened in that app.
//! - `Simulation`: test calls from Settings › Diagnostics, labelled as such.

pub mod lines;
pub mod notified;

use crate::i18n::tr;

/// What a provider can do with its calls.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Caps(u16);

impl Caps {
    pub const DETECT: Caps = Caps(1);
    pub const ANSWER: Caps = Caps(1 << 1);
    pub const DECLINE: Caps = Caps(1 << 2);
    pub const END: Caps = Caps(1 << 3);
    pub const MUTE: Caps = Caps(1 << 4);
    pub const AUDIO_ROUTE: Caps = Caps(1 << 5);
    pub const CALLER_INFO: Caps = Caps(1 << 6);
    pub const STATE: Caps = Caps(1 << 7);
    pub const OPEN_APP: Caps = Caps(1 << 8);

    pub const fn none() -> Caps {
        Caps(0)
    }

    pub const fn with(self, o: Caps) -> Caps {
        Caps(self.0 | o.0)
    }

    pub fn has(self, o: Caps) -> bool {
        self.0 & o.0 == o.0
    }

    /// The names of what it can do, for Settings › Diagnostics.
    pub fn names(self) -> Vec<&'static str> {
        [
            (Caps::DETECT, k!("Incoming calls")),
            (Caps::ANSWER, k!("Answer")),
            (Caps::DECLINE, k!("Decline")),
            (Caps::END, k!("End call")),
            (Caps::MUTE, k!("Mute")),
            (Caps::AUDIO_ROUTE, k!("Audio output")),
            (Caps::CALLER_INFO, k!("Caller")),
            (Caps::STATE, k!("Call state")),
            (Caps::OPEN_APP, k!("Open app")),
        ]
        .into_iter()
        .filter(|(c, _)| self.has(*c))
        .map(|(_, n)| n)
        .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Provider {
    /// Windows.ApplicationModel.Calls phone lines.
    Lines,
    /// A notification from Phone Link or a chat app.
    Notified,
    /// A test call, labelled so.
    Simulation,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Lines => k!("Windows phone line"),
            Provider::Notified => k!("App notification"),
            Provider::Simulation => k!("Simulation"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallState {
    Incoming,
    /// Accept was pressed; waiting for the provider to say it's connected.
    Answering,
    Active,
    Held,
    /// Decline or End was pressed; waiting for the provider.
    Ending,
    Ended,
    Missed,
}

impl CallState {
    pub fn is_ringing(self) -> bool {
        matches!(self, CallState::Incoming | CallState::Answering)
    }

    pub fn is_live(self) -> bool {
        matches!(self, CallState::Active | CallState::Held | CallState::Ending)
    }

    pub fn is_over(self) -> bool {
        matches!(self, CallState::Ended | CallState::Missed)
    }
}

/// One call as the island shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// Unique per provider and call.
    pub key: String,
    pub provider: Provider,
    /// The caller's name, or the number when there is no name.
    pub caller: String,
    pub number: String,
    /// Where it comes from: the phone's or the app's name.
    pub source: String,
    /// What opens the call's own app (an AppUserModelID), if known.
    pub open: String,
    pub state: CallState,
    pub muted: bool,
    pub caps: Caps,
    /// Tick (ms) when it was connected, for the duration.
    pub since_ms: Option<u64>,
    /// Something to say under the name, e.g. that an action failed.
    pub note: Option<String>,
}

impl Call {
    /// "Incoming call", "Answering…", "4:05"...
    pub fn status(&self, now_ms: u64) -> String {
        match self.state {
            CallState::Incoming => tr("Incoming call").to_string(),
            CallState::Answering => tr("Answering…").to_string(),
            CallState::Active => self.since_ms.map(|s| duration_text(now_ms.saturating_sub(s))).unwrap_or_else(|| tr("Connected").to_string()),
            CallState::Held => tr("On hold").to_string(),
            CallState::Ending => tr("Ending…").to_string(),
            CallState::Ended => tr("Call ended").to_string(),
            CallState::Missed => tr("Missed call").to_string(),
        }
    }

    pub fn initials(&self) -> String {
        let letters: String = self.caller.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(2).collect();
        if letters.is_empty() { "?".into() } else { letters.to_uppercase() }
    }
}

/// "0:07", "4:05", "1:02:09".
pub fn duration_text(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// What the user asked of a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CallCmd {
    Accept,
    Decline,
    End,
    Mute(bool),
    /// Open the call's app instead.
    Open,
}

/// What a provider reports about a call.
#[derive(Clone, Debug, PartialEq)]
pub enum CallNews {
    /// A call it sees, in this state (new or changed).
    Seen { call: Call },
    /// The call is gone. `answered`: it was connected at some point, as far
    /// as the provider knows (otherwise it was missed or declined).
    Gone { key: String },
    /// A command was carried out by the provider (or not).
    Done { key: String, cmd: CallCmd, ok: bool, why: Option<String> },
    /// How the provider stands, for Diagnostics.
    Status { provider: Provider, status: ProviderStatus },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProviderStatus {
    Off,
    Starting,
    /// Running, with what it can do now.
    Ready(Caps),
    /// Can't work here; the short reason.
    Unavailable(String),
}

/// What a change means for the island.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Show or update this card.
    Show(Call),
    /// It was missed: a missed-call note replaces the card.
    Missed(Call),
    /// The card goes away.
    Remove(String),
}

/// Calls the island knows about, and the rules for their states.
#[derive(Default)]
pub struct CallBook {
    calls: Vec<Call>,
    /// Commands waiting for confirmation: (key, command, sent at ms).
    pending: Vec<(String, CallCmd, u64)>,
    /// Keys that the user declined here, so their end isn't "missed".
    declined: Vec<String>,
}

/// How long a provider has to confirm an action.
pub const CONFIRM_MS: u64 = 6000;

impl CallBook {
    pub fn get(&self, key: &str) -> Option<&Call> {
        self.calls.iter().find(|c| c.key == key)
    }

    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// The most important call to show: a ringing one first, then a live one.
    pub fn top(&self) -> Option<&Call> {
        self.calls.iter().find(|c| c.state.is_ringing()).or_else(|| self.calls.iter().find(|c| c.state.is_live()))
    }

    /// The user pressed a button: the card shows that it is under way (or,
    /// for Open, nothing changes). Returns the card to show.
    pub fn press(&mut self, key: &str, cmd: CallCmd, now_ms: u64) -> Option<Call> {
        let c = self.calls.iter_mut().find(|c| c.key == key)?;
        let allowed = match cmd {
            CallCmd::Accept => c.caps.has(Caps::ANSWER) && c.state == CallState::Incoming,
            CallCmd::Decline => c.caps.has(Caps::DECLINE) && c.state.is_ringing(),
            CallCmd::End => c.caps.has(Caps::END) && c.state.is_live(),
            CallCmd::Mute(_) => c.caps.has(Caps::MUTE) && c.state.is_live(),
            CallCmd::Open => true,
        };
        if !allowed {
            return None;
        }
        match cmd {
            CallCmd::Accept => c.state = CallState::Answering,
            CallCmd::Decline => {
                c.state = CallState::Ending;
                self.declined.push(key.to_string());
            }
            CallCmd::End => c.state = CallState::Ending,
            CallCmd::Mute(_) | CallCmd::Open => {}
        }
        c.note = None;
        if cmd != CallCmd::Open {
            self.pending.push((key.to_string(), cmd, now_ms));
        }
        Some(c.clone())
    }

    /// Takes a provider's news.
    pub fn apply(&mut self, news: CallNews, now_ms: u64) -> Vec<Change> {
        match news {
            CallNews::Seen { mut call } => {
                match self.calls.iter_mut().find(|c| c.key == call.key) {
                    Some(old) => {
                        // Waiting for Accept to be confirmed: a report that it
                        // still rings doesn't take the waiting away.
                        if old.state == CallState::Answering && call.state == CallState::Incoming {
                            call.state = CallState::Answering;
                        }
                        if old.state == CallState::Ending && (call.state.is_ringing() || call.state.is_live()) && self.pending.iter().any(|p| p.0 == call.key) {
                            call.state = CallState::Ending;
                        }
                        if call.state == CallState::Active && old.since_ms.is_none() {
                            call.since_ms = Some(now_ms);
                        } else if call.since_ms.is_none() {
                            call.since_ms = old.since_ms;
                        }
                        if call.state == CallState::Active {
                            self.pending.retain(|p| !(p.0 == call.key && p.1 == CallCmd::Accept));
                        }
                        if call.note.is_none() {
                            call.note = old.note.clone();
                        }
                        *old = call.clone();
                    }
                    None => {
                        if call.state == CallState::Active && call.since_ms.is_none() {
                            call.since_ms = Some(now_ms);
                        }
                        self.calls.push(call.clone());
                    }
                }
                if call.state.is_over() {
                    return self.finish(&call.key, call.state == CallState::Missed);
                }
                vec![Change::Show(call)]
            }
            CallNews::Gone { key } => {
                let Some(c) = self.get(&key) else { return Vec::new() };
                // Never connected and not declined here: missed (or taken
                // elsewhere, which the provider would have said as Active).
                // An app that announced it in a notification can't say it was
                // answered, but posts its own when it was missed.
                let missed = c.since_ms.is_none() && c.state.is_ringing() && !self.declined.contains(&key) && c.provider != Provider::Notified;
                self.finish(&key, missed)
            }
            CallNews::Done { key, cmd, ok, why } => {
                self.pending.retain(|p| !(p.0 == key && p.1 == cmd));
                let Some(c) = self.calls.iter_mut().find(|c| c.key == key) else { return Vec::new() };
                if ok {
                    if let CallCmd::Mute(m) = cmd {
                        c.muted = m;
                    }
                    return vec![Change::Show(c.clone())];
                }
                // It didn't happen: back to how it was, and say so.
                c.state = match (cmd, c.since_ms) {
                    (CallCmd::Accept | CallCmd::Decline, None) => CallState::Incoming,
                    _ => CallState::Active,
                };
                self.declined.retain(|k| *k != key);
                c.note = Some(why.unwrap_or_else(|| tr("That didn't work from here").to_string()));
                vec![Change::Show(c.clone())]
            }
            CallNews::Status { .. } => Vec::new(),
        }
    }

    /// Actions not confirmed in time: shown as failed.
    pub fn overdue(&mut self, now_ms: u64) -> Vec<Change> {
        let late: Vec<(String, CallCmd)> = self.pending.iter().filter(|p| now_ms.saturating_sub(p.2) >= CONFIRM_MS).map(|p| (p.0.clone(), p.1)).collect();
        let mut out = Vec::new();
        for (key, cmd) in late {
            out.extend(self.apply(CallNews::Done { key, cmd, ok: false, why: Some(tr("No answer from the phone; try it there").to_string()) }, now_ms));
        }
        out
    }

    /// Whether anything waits for confirmation (for a timer).
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    fn finish(&mut self, key: &str, missed: bool) -> Vec<Change> {
        let Some(at) = self.calls.iter().position(|c| c.key == key) else { return Vec::new() };
        let mut c = self.calls.remove(at);
        self.pending.retain(|p| p.0 != key);
        self.declined.retain(|k| k != key);
        if missed {
            c.state = CallState::Missed;
            vec![Change::Remove(key.to_string()), Change::Missed(c)]
        } else {
            vec![Change::Remove(key.to_string())]
        }
    }

    /// Everything ends (the feature was switched off).
    pub fn clear(&mut self) -> Vec<String> {
        self.pending.clear();
        self.declined.clear();
        self.calls.drain(..).map(|c| c.key).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(key: &str, state: CallState, caps: Caps) -> Call {
        Call {
            key: key.into(),
            provider: Provider::Lines,
            caller: "Ada Lovelace".into(),
            number: "+44 20 0000 0000".into(),
            source: "Pixel".into(),
            open: String::new(),
            state,
            muted: false,
            caps,
            since_ms: None,
            note: None,
        }
    }

    const FULL: Caps = Caps::DETECT.with(Caps::ANSWER).with(Caps::DECLINE).with(Caps::END).with(Caps::MUTE).with(Caps::STATE);

    #[test]
    fn accept_waits_for_the_phone_before_the_call_shows_as_connected() {
        let mut b = CallBook::default();
        b.apply(CallNews::Seen { call: call("a", CallState::Incoming, FULL) }, 0);
        assert_eq!(b.press("a", CallCmd::Accept, 10).map(|c| c.state), Some(CallState::Answering));
        // Still ringing as far as the phone knows: stays "Answering…".
        b.apply(CallNews::Seen { call: call("a", CallState::Incoming, FULL) }, 20);
        assert_eq!(b.get("a").map(|c| c.state), Some(CallState::Answering));
        // Confirmed: connected, and the duration counts from now.
        b.apply(CallNews::Seen { call: call("a", CallState::Active, FULL) }, 500);
        let c = b.get("a").unwrap();
        assert_eq!((c.state, c.since_ms), (CallState::Active, Some(500)));
        assert_eq!(c.status(500 + 65_000), "1:05");
        assert!(!b.waiting());
    }

    #[test]
    fn an_action_that_is_not_confirmed_in_time_is_shown_as_failed() {
        let mut b = CallBook::default();
        b.apply(CallNews::Seen { call: call("a", CallState::Incoming, FULL) }, 0);
        b.press("a", CallCmd::Accept, 0);
        assert!(b.overdue(CONFIRM_MS - 1).is_empty());
        let ch = b.overdue(CONFIRM_MS);
        let Change::Show(c) = &ch[0] else { panic!("{ch:?}") };
        assert_eq!(c.state, CallState::Incoming, "back to ringing, not pretend-connected");
        assert!(c.note.is_some());
    }

    #[test]
    fn a_provider_that_cannot_answer_gets_no_accept() {
        let mut b = CallBook::default();
        let only_open = Caps::DETECT.with(Caps::CALLER_INFO).with(Caps::OPEN_APP);
        b.apply(CallNews::Seen { call: call("p", CallState::Incoming, only_open) }, 0);
        assert!(b.press("p", CallCmd::Accept, 0).is_none());
        assert!(b.press("p", CallCmd::Decline, 0).is_none());
        assert_eq!(b.get("p").map(|c| c.state), Some(CallState::Incoming));
        assert!(b.press("p", CallCmd::Open, 0).is_some());
    }

    #[test]
    fn a_ringing_call_that_ends_unanswered_is_missed_but_a_declined_one_is_not() {
        let mut b = CallBook::default();
        b.apply(CallNews::Seen { call: call("m", CallState::Incoming, FULL) }, 0);
        let ch = b.apply(CallNews::Gone { key: "m".into() }, 100);
        assert!(matches!(&ch[..], [Change::Remove(_), Change::Missed(c)] if c.state == CallState::Missed));
        b.apply(CallNews::Seen { call: call("d", CallState::Incoming, FULL) }, 0);
        b.press("d", CallCmd::Decline, 10);
        b.apply(CallNews::Done { key: "d".into(), cmd: CallCmd::Decline, ok: true, why: None }, 20);
        let ch = b.apply(CallNews::Gone { key: "d".into() }, 30);
        assert_eq!(ch, [Change::Remove("d".into())]);
        assert!(b.top().is_none());
    }

    #[test]
    fn a_call_ended_elsewhere_after_talking_just_goes() {
        let mut b = CallBook::default();
        b.apply(CallNews::Seen { call: call("t", CallState::Active, FULL) }, 1000);
        assert_eq!(b.apply(CallNews::Gone { key: "t".into() }, 9000), [Change::Remove("t".into())]);
    }

    #[test]
    fn ringing_comes_before_a_call_on_hold() {
        let mut b = CallBook::default();
        b.apply(CallNews::Seen { call: call("live", CallState::Held, FULL) }, 0);
        b.apply(CallNews::Seen { call: call("new", CallState::Incoming, FULL) }, 5);
        assert_eq!(b.top().map(|c| c.key.as_str()), Some("new"));
    }

    #[test]
    fn mute_changes_only_once_confirmed() {
        let mut b = CallBook::default();
        b.apply(CallNews::Seen { call: call("a", CallState::Active, FULL) }, 0);
        b.press("a", CallCmd::Mute(true), 1);
        assert!(!b.get("a").unwrap().muted);
        b.apply(CallNews::Done { key: "a".into(), cmd: CallCmd::Mute(true), ok: true, why: None }, 2);
        assert!(b.get("a").unwrap().muted);
    }

    #[test]
    fn durations_read_like_a_phone() {
        assert_eq!(duration_text(7_000), "0:07");
        assert_eq!(duration_text(245_000), "4:05");
        assert_eq!(duration_text(3_729_000), "1:02:09");
    }

    #[test]
    fn initials_come_from_the_name() {
        assert_eq!(call("a", CallState::Incoming, FULL).initials(), "AL");
        assert_eq!(Call { caller: String::new(), ..call("a", CallState::Incoming, FULL) }.initials(), "?");
    }
}
