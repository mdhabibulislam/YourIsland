//! Calls that apps announce with a notification: Phone Link for a phone's
//! calls, and chat apps (Teams, WhatsApp, Discord...) for theirs.
//!
//! What this can and can't do, plainly:
//! - Windows lets another app read a notification's text, never press its
//!   buttons, and Phone Link has no public way to answer. So these cards
//!   show who calls and open the app; Accept and Decline stay on the app's
//!   own notification. YourIsland never turns banners off itself, so that
//!   notification shows unless the person turned Phone Link's banners off.
//! - The text tells a call from a message. Words differ by language and app
//!   version; the list below covers the common ones, and anything it misses
//!   simply shows as an ordinary notification.

use super::{Call, CallState, Caps, Provider};
use crate::notifications::store::NotifItem;

/// Phone Link's package family; all its notifications start with this.
pub const PHONE_LINK: &str = "Microsoft.YourPhone_8wekyb3d8bbwe";

/// What these cards can do.
pub const CAPS: Caps = Caps::DETECT.with(Caps::CALLER_INFO).with(Caps::OPEN_APP);

/// Words that announce a ringing call, lower case.
const RINGING: &[&str] = &[
    "incoming call",
    "incoming voice call",
    "incoming video call",
    "incoming audio call",
    "is calling",
    "calling you",
    "wants to call",
    "voice call from",
    "video call from",
    "eingehender anruf",
    "ruft an",
    "llamada entrante",
    "te está llamando",
    "appel entrant",
    "vous appelle",
    "chamada recebida",
    "chamada de voz",
    "está ligando",
    "chiamata in arrivo",
    "входящий вызов",
    "входящий звонок",
    "gelen arama",
    "cuộc gọi đến",
    "来电",
    "着信",
    "수신 전화",
    "इनकमिंग कॉल",
];

/// Words that say a call was missed, lower case.
const MISSED: &[&str] = &[
    "missed call",
    "missed voice call",
    "missed video call",
    "verpasster anruf",
    "llamada perdida",
    "appel manqué",
    "chamada perdida",
    "chiamata persa",
    "пропущенный вызов",
    "пропущенный звонок",
    "cevapsız arama",
    "cuộc gọi nhỡ",
    "未接来电",
    "不在着信",
    "부재중 전화",
    "मिस्ड कॉल",
];

/// Apps whose call notifications are recognised, by a piece of their app id.
const CALL_APPS: &[(&str, &str)] = &[
    (PHONE_LINK, "Phone Link"),
    ("MSTeams", "Microsoft Teams"),
    ("Teams", "Microsoft Teams"),
    ("WhatsApp", "WhatsApp"),
    ("Discord", "Discord"),
    ("Telegram", "Telegram"),
    ("Messenger", "Messenger"),
    ("Skype", "Skype"),
    ("Signal", "Signal"),
    ("Zoom", "Zoom"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Ringing,
    Missed,
}

/// Whether this app id belongs to an app whose calls are recognised.
pub fn call_app(aumid: &str) -> Option<&'static str> {
    let lower = aumid.to_ascii_lowercase();
    CALL_APPS.iter().find(|(part, _)| lower.contains(&part.to_ascii_lowercase())).map(|(_, name)| *name)
}

pub fn is_phone_link(aumid: &str) -> bool {
    aumid.to_ascii_lowercase().starts_with(&PHONE_LINK.to_ascii_lowercase())
}

/// What a notification says about a call, if anything.
pub fn classify(item: &NotifItem) -> Option<Kind> {
    call_app(&item.aumid)?;
    let text = format!("{}\n{}", item.title, item.body).to_lowercase();
    if MISSED.iter().any(|w| text.contains(w)) {
        Some(Kind::Missed)
    } else if RINGING.iter().any(|w| text.contains(w)) {
        Some(Kind::Ringing)
    } else {
        None
    }
}

/// The caller's name from the notification: the line that isn't the
/// "Incoming call" words (Phone Link puts the name first, some apps second).
pub fn caller(item: &NotifItem) -> String {
    let is_words = |l: &str| {
        let l = l.to_lowercase();
        RINGING.iter().chain(MISSED).any(|w| l.contains(w)) && l.split_whitespace().count() <= 4
    };
    let lines = std::iter::once(item.title.as_str()).chain(item.body.lines());
    lines.map(str::trim).find(|l| !l.is_empty() && !is_words(l)).unwrap_or(item.title.as_str()).to_string()
}

/// The key a notification's call goes by.
pub fn key(item: &NotifItem) -> String {
    format!("notified:{}:{}", item.aumid, item.id)
}

/// The card for a notification that announces a ringing call.
pub fn call_of(item: &NotifItem) -> Option<Call> {
    (classify(item)? == Kind::Ringing).then(|| card(item, CallState::Incoming))
}

/// The note for a notification that says a call was missed.
pub fn missed_of(item: &NotifItem) -> Option<Call> {
    (classify(item)? == Kind::Missed).then(|| card(item, CallState::Missed))
}

fn card(item: &NotifItem, state: CallState) -> Call {
    let name = caller(item);
    let number = if name.chars().filter(|c| c.is_ascii_digit()).count() >= 6 { name.clone() } else { String::new() };
    Call {
        key: key(item),
        provider: Provider::Notified,
        caller: name,
        number,
        source: call_app(&item.aumid).unwrap_or("").to_string(),
        open: item.aumid.clone(),
        state,
        muted: false,
        caps: CAPS,
        since_ms: None,
        note: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(aumid: &str, title: &str, body: &str) -> NotifItem {
        NotifItem { id: 7, aumid: aumid.into(), app: "App".into(), title: title.into(), body: body.into(), at_ms: 0 }
    }

    #[test]
    fn phone_link_calls_are_told_from_its_messages() {
        let pl = "Microsoft.YourPhone_8wekyb3d8bbwe!App";
        assert_eq!(classify(&n(pl, "Ada Lovelace", "Incoming call")), Some(Kind::Ringing));
        assert_eq!(classify(&n(pl, "Ada Lovelace", "Are we still on for lunch?")), None);
        assert_eq!(classify(&n(pl, "Missed call", "Ada Lovelace")), Some(Kind::Missed));
        assert!(is_phone_link(pl) && is_phone_link("microsoft.yourphone_8wekyb3d8bbwe!YourPhoneNotifications_x"));
    }

    #[test]
    fn other_languages_are_recognised_too() {
        let pl = "Microsoft.YourPhone_8wekyb3d8bbwe!App";
        assert_eq!(classify(&n(pl, "Ada", "Eingehender Anruf")), Some(Kind::Ringing));
        assert_eq!(classify(&n(pl, "Ada", "Llamada entrante")), Some(Kind::Ringing));
        assert_eq!(classify(&n(pl, "Appel manqué", "Ada")), Some(Kind::Missed));
    }

    #[test]
    fn only_apps_that_make_calls_count() {
        assert_eq!(classify(&n("Microsoft.Office.OUTLOOK.EXE.15", "Incoming call", "from the bank")), None, "an email about a call");
        assert_eq!(classify(&n("MSTeams_8wekyb3d8bbwe!MSTeams", "Grace Hopper", "is calling you")), Some(Kind::Ringing));
        assert_eq!(call_app("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"), Some("WhatsApp"));
    }

    #[test]
    fn the_caller_is_the_line_that_is_not_the_announcement() {
        let pl = "Microsoft.YourPhone_8wekyb3d8bbwe!App";
        assert_eq!(caller(&n(pl, "Incoming call", "Ada Lovelace")), "Ada Lovelace");
        assert_eq!(caller(&n(pl, "Ada Lovelace", "Incoming call")), "Ada Lovelace");
        // A name that contains the words is still a name when it is long.
        assert_eq!(caller(&n("MSTeams!x", "Grace Hopper", "is calling you")), "Grace Hopper");
    }

    #[test]
    fn a_call_card_offers_open_only() {
        let c = call_of(&n("Microsoft.YourPhone_8wekyb3d8bbwe!App", "+1 555 0100 200", "Incoming call")).unwrap();
        assert_eq!((c.state, c.provider), (CallState::Incoming, Provider::Notified));
        assert!(c.caps.has(Caps::OPEN_APP) && !c.caps.has(Caps::ANSWER) && !c.caps.has(Caps::DECLINE));
        assert_eq!(c.number, "+1 555 0100 200");
        assert_eq!(c.source, "Phone Link");
        assert!(call_of(&n("Microsoft.YourPhone_8wekyb3d8bbwe!App", "Missed call", "Ada")).is_none());
    }
}
