//! Settings blocks about what this PC allows: the Island Only setup, the
//! call providers, the test popups and Diagnostics. They read `crate::diag`,
//! which holds states only, never what notifications or calls said.

use super::widgets::{self, INSET, Pointer, WHITE, faint};
use crate::calls::{Provider, ProviderStatus};
use crate::config::{Config, Delivery, Rgba};
use crate::diag::{Access, Diag};
use crate::i18n::{tr, trf};
use crate::layout::RectF;
use crate::popups::Simulation;
use crate::ui::painter::{Painter, TextStyle};

/// Windows' own page for notifications: banners per app, Do not disturb.
pub const NOTIFICATION_SETTINGS: &str = "ms-settings:notifications";
/// Phone Link, to link a phone or answer there.
pub const PHONE_LINK: &str = "ms-phone:";

#[derive(Clone, Debug, PartialEq)]
pub enum StatusHit {
    /// Opens a page of Windows' Settings or an app.
    Open(&'static str),
    /// Shows a test popup on the island.
    Simulate(usize),
    /// Back to Windows' banners: delivery to "mirror", and Windows' page to
    /// turn the banners on again.
    Restore,
}

const AMBER: Rgba = Rgba(0xFF, 0xB0, 0x40, 0xFF);
const GREEN: Rgba = Rgba(0x5A, 0xD8, 0x7A, 0xFF);
const LINE: f32 = 20.0;

fn words(p: &mut Painter, r: RectF, y: f32, s: &str, color: Rgba) {
    let st = TextStyle { size: 12.0, color, ..TextStyle::default() };
    p.text(s, RectF { x: r.x + INSET, y, w: r.w - 2.0 * INSET, h: 18.0 }, &st);
}

fn buttons(p: &mut Painter, ptr: &Pointer, mut x: f32, y: f32, all: &[(&str, StatusHit)], hits: &mut Vec<(RectF, StatusHit)>) {
    for (label, hit) in all {
        let b = widgets::button(p, ptr, x, y, label);
        hits.push((b, hit.clone()));
        x += b.w + 10.0;
    }
}

/// Whether Island Only would hide notifications the island can't show.
pub fn island_unsafe(cfg: &Config, access: Access) -> bool {
    cfg.notifications.delivery() == Delivery::Island && access != Access::Allowed
}

// ------------------------------------------------------------ island setup

pub fn setup_height(cfg: &Config, d: &Diag) -> f32 {
    if island_unsafe(cfg, d.access) { 196.0 } else { 176.0 }
}

/// How Island Only works, the way to Windows' page, and the way back.
pub fn draw_setup(p: &mut Painter, ptr: &Pointer, r: RectF, cfg: &Config, d: &Diag, hits: &mut Vec<(RectF, StatusHit)>) {
    let mut y = r.y + 56.0;
    for line in [
        tr("Windows has no way for an app to hide another app's banners."),
        tr("For Island Only, turn off Banners for those apps in Windows' Settings;"),
        tr("they stay in the notification centre and show here."),
    ] {
        words(p, r, y, line, faint(0xC8));
        y += LINE;
    }
    if island_unsafe(cfg, d.access) {
        words(p, r, y, tr("PixelPerch can't read notifications yet: with banners off they would go unseen."), AMBER);
        y += LINE;
    }
    buttons(
        p,
        ptr,
        r.x + INSET,
        y + 8.0,
        &[(tr("Open Windows notification settings"), StatusHit::Open(NOTIFICATION_SETTINGS)), (tr("Restore Windows notifications"), StatusHit::Restore)],
        hits,
    );
}

// ------------------------------------------------------------------- calls

fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Lines => tr("Windows phone lines"),
        Provider::Notified => tr("Phone Link and call apps"),
        Provider::Simulation => tr("Simulation"),
    }
}

/// What a provider's status says, and its colour.
pub fn status_words(s: Option<&ProviderStatus>) -> (String, Rgba) {
    match s {
        None | Some(ProviderStatus::Off) => (tr("Off").to_string(), faint(0x90)),
        Some(ProviderStatus::Starting) => (tr("Starting…").to_string(), faint(0xC8)),
        Some(ProviderStatus::Ready(caps)) => {
            let can: Vec<&str> = caps.names().into_iter().map(tr).collect();
            (trf("Working: {}", &[&can.join(", ")]), GREEN)
        }
        Some(ProviderStatus::Unavailable(why)) => (trf("Not available: {}", &[why]), AMBER),
    }
}

pub fn calls_height() -> f32 {
    56.0 + 2.0 * (LINE * 2.0 + 6.0) + 3.0 * LINE + 44.0
}

pub fn draw_calls(p: &mut Painter, ptr: &Pointer, r: RectF, d: &Diag, hits: &mut Vec<(RectF, StatusHit)>) {
    let mut y = r.y + 56.0;
    for prov in [Provider::Notified, Provider::Lines] {
        let st = TextStyle { size: 12.5, weight: 600, color: WHITE, ..TextStyle::default() };
        p.text(provider_name(prov), RectF { x: r.x + INSET, y, w: r.w - 2.0 * INSET, h: 18.0 }, &st);
        let (s, c) = status_words(d.providers.iter().find(|(q, _)| *q == prov).map(|(_, s)| s));
        words(p, r, y + LINE, &s, c);
        y += LINE * 2.0 + 6.0;
    }
    for line in [
        tr("Phone Link has no public way for other apps to answer calls. Its calls show here"),
        tr("with who is calling; answer them on Phone Link's own notification, which stays on."),
        tr("Accept and Decline appear only where Windows really carries them out."),
    ] {
        words(p, r, y, line, faint(0xA8));
        y += LINE;
    }
    buttons(p, ptr, r.x + INSET, y + 8.0, &[(tr("Open Phone Link"), StatusHit::Open(PHONE_LINK))], hits);
}

// ---------------------------------------------------------------- simulate

const SIM_W: f32 = 168.0;
const SIM_H: f32 = 30.0;
const SIM_GAP: f32 = 10.0;

fn sims_in_row(w: f32) -> usize {
    ((w - 2.0 * INSET + SIM_GAP) / (SIM_W + SIM_GAP)).max(1.0) as usize
}

pub fn simulate_height(w: f32) -> f32 {
    let rows = Simulation::ALL.len().div_ceil(sims_in_row(w));
    56.0 + LINE + rows as f32 * (SIM_H + SIM_GAP) + 10.0
}

/// One button per test popup. Each shows on the island with a "Simulation"
/// tag; none of them is a real call, notification or device.
pub fn draw_simulate(p: &mut Painter, ptr: &Pointer, r: RectF, hits: &mut Vec<(RectF, StatusHit)>) {
    words(p, r, r.y + 56.0, tr("Shown on the island with a Simulation tag; nothing real happens."), faint(0xA8));
    let per = sims_in_row(r.w);
    for (i, s) in Simulation::ALL.iter().enumerate() {
        let (col, row) = (i % per, i / per);
        let x = r.x + INSET + col as f32 * (SIM_W + SIM_GAP);
        let y = r.y + 56.0 + LINE + 6.0 + row as f32 * (SIM_H + SIM_GAP);
        let b = widgets::button(p, ptr, x, y, s.label());
        hits.push((b, StatusHit::Simulate(s.index())));
    }
}

// ----------------------------------------------------------------- privacy

const PRIVACY: [&str; 5] = [
    k!("Notifications, calls and devices are read on this PC and never sent anywhere."),
    k!("Nothing is counted or reported: PixelPerch has no telemetry."),
    k!("Kept notifications live in memory only and are gone when it quits."),
    k!("Diagnostics hold states, never what a notification or caller said."),
    k!("Windows' lock screen covers the island, so nothing of it shows there."),
];

pub fn privacy_height() -> f32 {
    56.0 + PRIVACY.len() as f32 * LINE + 12.0
}

pub fn draw_privacy(p: &mut Painter, r: RectF) {
    for (i, line) in PRIVACY.iter().enumerate() {
        words(p, r, r.y + 56.0 + i as f32 * LINE, tr(line), faint(0xC8));
    }
}

// ------------------------------------------------------------- diagnostics

fn access_words(a: Access) -> (&'static str, Rgba) {
    match a {
        Access::Off => (tr("Notifications tab is off"), faint(0x90)),
        Access::NoIdentity => (tr("Not set up: open the Notifications tab and click Set up"), AMBER),
        Access::Waiting => (tr("Waiting for Windows"), faint(0xC8)),
        Access::Denied => (tr("Turned off in Windows' privacy settings"), AMBER),
        Access::Allowed => (tr("Allowed"), GREEN),
    }
}

/// The lines Diagnostics shows: (label, value, colour).
pub fn diag_lines(cfg: &Config, d: &Diag, identity: bool) -> Vec<(String, String, Rgba)> {
    let on = |b: bool| if b { (tr("On").to_string(), GREEN) } else { (tr("Off").to_string(), faint(0x90)) };
    let (access, ac) = access_words(d.access);
    let mut out = vec![
        (tr("Package identity").to_string(), if identity { tr("Yes") } else { tr("No") }.to_string(), if identity { GREEN } else { AMBER }),
        (tr("Reading notifications").to_string(), access.to_string(), ac),
        (
            tr("Delivery").to_string(),
            match cfg.notifications.delivery() {
                Delivery::Windows => tr("Windows only"),
                Delivery::Mirror => tr("Mirror"),
                Delivery::Island => tr("Island only"),
            }
            .to_string(),
            if island_unsafe(cfg, d.access) { AMBER } else { WHITE },
        ),
    ];
    for prov in [Provider::Notified, Provider::Lines] {
        let (s, c) = status_words(d.providers.iter().find(|(q, _)| *q == prov).map(|(_, s)| s));
        out.push((provider_name(prov).to_string(), s, c));
    }
    let (b, bc) = on(d.bluetooth);
    out.push((tr("Bluetooth watcher").to_string(), b, bc));
    let (pw, pc) = on(d.power);
    out.push((tr("Charger and battery news").to_string(), pw, pc));
    out
}

pub fn diag_height(cfg: &Config, d: &Diag) -> f32 {
    let notes = d.notes.len().max(1);
    56.0 + diag_lines(cfg, d, false).len() as f32 * LINE + 10.0 + LINE + notes as f32 * LINE + 16.0
}

pub fn draw_diag(p: &mut Painter, r: RectF, cfg: &Config, d: &Diag, identity: bool) {
    let mut y = r.y + 56.0;
    let label = TextStyle { size: 12.0, color: faint(0xA8), ..TextStyle::default() };
    let half = (r.w - 2.0 * INSET) * 0.42;
    for (name, value, colour) in diag_lines(cfg, d, identity) {
        p.text(&name, RectF { x: r.x + INSET, y, w: half - 8.0, h: 18.0 }, &label);
        let st = TextStyle { size: 12.0, color: colour, ..TextStyle::default() };
        p.text(&value, RectF { x: r.x + INSET + half, y, w: r.w - 2.0 * INSET - half, h: 18.0 }, &st);
        y += LINE;
    }
    y += 10.0;
    let head = TextStyle { size: 12.0, weight: 600, color: WHITE, ..TextStyle::default() };
    p.text(tr("Recent problems"), RectF { x: r.x + INSET, y, w: r.w - 2.0 * INSET, h: 18.0 }, &head);
    y += LINE;
    if d.notes.is_empty() {
        words(p, r, y, tr("None"), faint(0x90));
    }
    for n in &d.notes {
        words(p, r, y, n, faint(0xC8));
        y += LINE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::Caps;

    #[test]
    fn island_only_without_access_is_flagged_as_unsafe() {
        let mut cfg = Config::default();
        assert!(!island_unsafe(&cfg, Access::Denied), "both: Windows still shows them");
        cfg.notifications.delivery = Some(Delivery::Island);
        assert!(island_unsafe(&cfg, Access::Denied));
        assert!(island_unsafe(&cfg, Access::NoIdentity));
        assert!(!island_unsafe(&cfg, Access::Allowed));
    }

    #[test]
    fn a_provider_says_what_it_can_do_or_why_not() {
        let (ready, _) = status_words(Some(&ProviderStatus::Ready(Caps::DETECT.with(Caps::OPEN_APP))));
        assert!(ready.starts_with("Working: "), "{ready}");
        let (no, _) = status_words(Some(&ProviderStatus::Unavailable("no phone line".into())));
        assert_eq!(no, "Not available: no phone line");
        assert_eq!(status_words(None).0, "Off");
    }

    #[test]
    fn diagnostics_holds_states_never_content() {
        let d = Diag { access: Access::Allowed, ..Diag::default() };
        let lines = diag_lines(&Config::default(), &d, true);
        assert!(lines.iter().any(|(n, v, _)| n == "Reading notifications" && v == "Allowed"));
        assert!(lines.len() >= 7);
    }
}
