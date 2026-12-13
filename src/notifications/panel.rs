//! The Notifications tab: what Windows' notification centre holds, grouped
//! by app. Click opens the app, × dismisses (in Windows too).

use std::collections::{HashMap, HashSet};

use super::windows_settings::{self, Allowed};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::System::SystemInformation::GetTickCount64;

use super::listener::{Listener, has_package_identity};
use super::store::{NotifItem, NotifStore, Show, is_muted, listed, muted_with};
use crate::calls::{CallNews, notified};
use crate::clipboard::panel::relative_time;
use crate::config::{NotificationsCfg, PreviewText, Rgba};
use crate::events::AppEvent;
use crate::i18n::tr;
use crate::layout::RectF;
use crate::panels::{Ctx, Panel, PanelId, StripIndicator};
use crate::popups::PopupKind;
use crate::setup::identity::{self, Outcome};
use crate::ui::hit::{Action, HitRegion};
use crate::ui::field::Field;
use crate::ui::painter::{Align, Painter, TextStyle};

const HEAD_H: f32 = 24.0;
const GROUP_H: f32 = 22.0;
const ITEM_H: f32 = 54.0;
const GAP: f32 = 6.0;
const WHEEL_STEP: f32 = 48.0;
const CLEAR_CONFIRM_MS: u64 = 3000;
const DANGER: Rgba = Rgba(0xFF, 0x45, 0x3A, 0xFF);
const GLYPH_BELL: char = '\u{EA8F}';
const GLYPH_CLOSE: char = '\u{E711}';
const GLYPH_DOT: char = '\u{E91F}';
const GLYPH_MUTE: char = '\u{E7ED}';
const GLYPH_STAR: char = '\u{E734}';
const GLYPH_STAR_ON: char = '\u{E735}';
const GLYPH_MORE: char = '\u{E70D}';
const GLYPH_LESS: char = '\u{E70E}';
const GLYPH_SEARCH: char = '\u{E721}';
const GLYPH_READ: char = '\u{E8FB}';
/// A line of an opened notification's text, and how many it shows.
const LINE_H: f32 = 17.0;
const MAX_LINES: usize = 6;
const SEARCH_W: f32 = 130.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotifAction {
    Open(u32),
    Dismiss(u32),
    DismissAll,
    /// Never pop up this item's app again.
    Mute(u32),
    /// Get the identity Windows asks for.
    SetUp,
    /// All, or only the unread ones.
    Show(bool),
    FocusSearch,
    MarkAllRead,
    /// Put this item's app first, or not any more.
    Priority(u32),
    /// Show all of this item's text, or one line again.
    Expand(u32),
    /// Clear every notification of this item's app.
    ClearApp(u32),
}

/// Where the panel stands with Windows.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Access {
    /// The exe has no package identity yet.
    NoIdentity,
    /// It is getting one.
    SettingUp,
    Waiting,
    Denied,
    Allowed,
}

/// Items that should pop up: new since the last list, not muted, and only
/// after the first list (what was already there at start isn't news).
/// `banner`: whether Windows lets the item's app show banners.
pub fn new_popups<'a>(known: &HashSet<u32>, items: &'a [NotifItem], muted: &[String], primed: bool, banner: &dyn Fn(&NotifItem) -> bool) -> Vec<&'a NotifItem> {
    if !primed {
        return Vec::new();
    }
    items.iter().filter(|i| !known.contains(&i.id) && (is_protected(i) || !is_muted(&i.app, muted)) && banner(i)).collect()
}

/// The island's popup for a notification, with as much of its text as
/// `notifications.preview` allows.
pub fn popup_of(i: &NotifItem, cfg: &NotificationsCfg) -> PopupKind {
    let (title, body) = match cfg.preview {
        PreviewText::Full => (i.title.clone(), i.body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()),
        PreviewText::Title => (i.title.clone(), String::new()),
        PreviewText::Hidden => (tr("New notification").to_string(), String::new()),
    };
    let important = is_priority(i, &cfg.priority_apps);
    PopupKind::Notification { app: i.app.clone(), title, body, aumid: i.aumid.clone(), id: i.id, at_ms: i.at_ms, important, more: 0 }
}

/// Windows Security and emergency alerts: never held back by muting, and
/// they get no mute button. Known by their app id, as their names change with
/// the language.
pub fn is_protected(i: &NotifItem) -> bool {
    let id = i.aumid.to_ascii_lowercase();
    ["securityandmaintenance", "sechealthui", "windows.defender", "emergency"].iter().any(|k| id.contains(k))
}

/// Whether the item's app is one the user put first, by name or app id.
pub fn is_priority(i: &NotifItem, apps: &[String]) -> bool {
    apps.iter().any(|a| a.eq_ignore_ascii_case(&i.app) || (!i.aumid.is_empty() && a.eq_ignore_ascii_case(&i.aumid)))
}

/// Notifications by app, as listed.
type Groups<'a> = Vec<(String, Vec<&'a NotifItem>)>;

/// The lines of an item's text it shows opened: up to `MAX_LINES`.
fn body_lines(it: &NotifItem) -> Vec<&str> {
    it.body.lines().map(str::trim).filter(|l| !l.is_empty()).take(MAX_LINES).collect()
}

/// A row's height: one line of text, or all of it when opened.
pub fn item_height(it: &NotifItem, expanded: Option<u32>) -> f32 {
    if expanded == Some(it.id) { ITEM_H + (body_lines(it).len().max(1) - 1) as f32 * LINE_H } else { ITEM_H }
}

/// Total height of the grouped list.
pub fn list_height(groups: &[(String, Vec<&NotifItem>)], expanded: Option<u32>) -> f32 {
    groups.iter().map(|(_, v)| GROUP_H + v.iter().map(|i| item_height(i, expanded) + GAP).sum::<f32>()).sum()
}

/// The sending app's picture in a notification's row (DIP).
const APP_ICON: f32 = 28.0;
/// Shown until the app's picture is ready, or when it has none.
const GLYPH_NOTE: char = '\u{EA8F}';

pub struct NotifPanel {
    store: NotifStore,
    access: Access,
    listener: Option<Listener>,
    primed: bool,
    unread: bool,
    is_open: bool,
    scroll: f32,
    clear_armed: Option<u64>,
    popups: Vec<PopupKind>,
    /// Notifications that announce a call still ringing: id and call key.
    ringing: HashMap<u32, String>,
    /// Seen in the tab or opened.
    read: HashSet<u32>,
    /// What Windows let go by itself, newest first (memory only).
    earlier: Vec<NotifItem>,
    show: Show,
    search: Field,
    expanded: Option<u32>,
    /// `notifications.priority_apps`, for the stars.
    priority: Vec<String>,
}

impl NotifPanel {
    pub fn new(ctx_tx: &crate::events::EventSender) -> Self {
        let identity = has_package_identity();
        if identity {
            crate::ui::app_icons::start(ctx_tx.clone());
        }
        crate::diag::set_access(if identity { crate::diag::Access::Waiting } else { crate::diag::Access::NoIdentity });
        NotifPanel {
            store: NotifStore::default(),
            access: if identity { Access::Waiting } else { Access::NoIdentity },
            listener: identity.then(|| Listener::start(ctx_tx.clone())),
            primed: false,
            unread: false,
            is_open: false,
            scroll: 0.0,
            clear_armed: None,
            popups: Vec::new(),
            ringing: HashMap::new(),
            read: HashSet::new(),
            earlier: Vec::new(),
            show: Show::All,
            search: Field::default(),
            expanded: None,
            priority: Vec::new(),
        }
    }

    fn take_list(&mut self, items: &[NotifItem], ctx: &Ctx) {
        // What was turned off in Windows stays off here too.
        let mut looked: HashMap<String, Allowed> = HashMap::new();
        let mut allowed = |i: &NotifItem| *looked.entry(i.aumid.clone()).or_insert_with(|| windows_settings::for_app(&i.aumid));
        let kept: Vec<NotifItem> = items.iter().filter(|i| allowed(i) != Allowed::Nothing).cloned().collect();
        let n = &ctx.cfg.notifications;
        let delivery = n.delivery();
        self.priority = n.priority_apps.clone();
        let banners: HashSet<u32> = kept.iter().filter(|i| windows_settings::delivers(allowed(i), delivery)).map(|i| i.id).collect();
        let items = &kept[..];
        let known: HashSet<u32> = self.store.items.iter().map(|i| i.id).collect();
        // Calls become call cards, not notification popups.
        let calls = self.take_calls(&known, items, ctx);
        let fresh: Vec<&NotifItem> =
            new_popups(&known, items, &n.muted_apps, self.primed, &|i| banners.contains(&i.id)).into_iter().filter(|i| !calls.contains(&i.id)).collect();
        if ctx.cfg.popups.notifications {
            self.popups.extend(fresh.iter().map(|i| popup_of(i, n)));
        }
        if !fresh.is_empty() && !self.is_open {
            self.unread = true;
        }
        let ids: HashSet<u32> = items.iter().map(|i| i.id).collect();
        self.store.sync_keeping(&ids, &mut self.earlier, n.history);
        for i in items {
            self.store.upsert(i.clone());
        }
        // What was there before PixelPerch started isn't news.
        if !self.primed {
            self.read.extend(ids.iter().copied());
        }
        let alive: HashSet<u32> = ids.iter().chain(self.earlier.iter().map(|i| &i.id)).copied().collect();
        self.read.retain(|id| alive.contains(id));
        self.primed = true;
    }

    /// Where it stands, also for Settings, Diagnostics.
    fn set_access(&mut self, a: Access) {
        self.access = a;
        crate::diag::set_access(match a {
            Access::NoIdentity => crate::diag::Access::NoIdentity,
            Access::SettingUp | Access::Waiting => crate::diag::Access::Waiting,
            Access::Denied => crate::diag::Access::Denied,
            Access::Allowed => crate::diag::Access::Allowed,
        });
    }

    /// Calls that apps announce in notifications. A ringing one goes to the
    /// island's calls as a card, taken away when its notification goes (the
    /// app then says in a notification of its own if it was missed); a
    /// missed one pops up as such. Calls aren't held back by muting an app.
    /// Returns the ids that were calls.
    fn take_calls(&mut self, known: &HashSet<u32>, items: &[NotifItem], ctx: &Ctx) -> HashSet<u32> {
        let ids: HashSet<u32> = items.iter().map(|i| i.id).collect();
        let gone: Vec<u32> = self.ringing.keys().filter(|id| !ids.contains(id)).copied().collect();
        for id in gone {
            if let Some(key) = self.ringing.remove(&id) {
                ctx.tx.send(AppEvent::Call(CallNews::Gone { key }));
            }
        }
        let mut out = HashSet::new();
        let c = &ctx.cfg.calls;
        if !self.primed || !c.enabled {
            return out;
        }
        for i in items.iter().filter(|i| !known.contains(&i.id)) {
            if !(if notified::is_phone_link(&i.aumid) { c.phone_link } else { c.apps }) {
                continue;
            }
            if let Some(call) = notified::call_of(i) {
                self.ringing.insert(i.id, call.key.clone());
                ctx.tx.send(AppEvent::Call(CallNews::Seen { call }));
                out.insert(i.id);
            } else if let Some(call) = notified::missed_of(i) {
                self.popups.push(PopupKind::MissedCall(call));
                out.insert(i.id);
            }
        }
        out
    }

    fn draw_message(&self, p: &mut Painter, r: RectF, title: &str, sub: &str) {
        let theme = p.theme.clone();
        let mid = r.y + r.h / 2.0;
        p.icon(GLYPH_BELL, RectF { y: mid - 46.0, h: 30.0, ..r }, 22.0, theme.subtext);
        let t = TextStyle { size: 14.0, weight: 700, color: theme.text, align: Align::Center, ..TextStyle::default() };
        p.text(title, RectF { y: mid - 10.0, h: 20.0, ..r }, &t);
        let s = TextStyle { size: 12.0, color: theme.subtext, align: Align::Center, ..TextStyle::default() };
        p.text(sub, RectF { y: mid + 12.0, h: 18.0, ..r }, &s);
    }

    fn draw_head(&self, p: &mut Painter, r: RectF, count: usize, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let t = TextStyle { size: 13.0, weight: 700, color: theme.text, ..TextStyle::default() };
        let title = tr("Notifications");
        let tw = p.text_width(title, &t).ceil().min(r.w * 0.3);
        p.text(title, RectF { w: tw + 2.0, ..r }, &t);
        if count == 0 && self.earlier.is_empty() {
            return;
        }
        // All | Unread (n): which ones are listed.
        let unread = self.unread_count();
        let chip = |p: &mut Painter, x: f32, label: &str, on: bool| -> RectF {
            let st = TextStyle { size: 11.5, weight: 600, color: if on { theme.text } else { theme.subtext }, align: Align::Center, ..TextStyle::default() };
            let b = RectF { x, w: p.text_width(label, &st).ceil() + 18.0, ..r };
            if on {
                p.round_rect(b, r.h / 2.0, Rgba(theme.text.0, theme.text.1, theme.text.2, 0x22));
            }
            p.text(label, b, &st);
            b
        };
        let all = chip(p, r.x + tw + 12.0, tr("All"), self.show == Show::All);
        hits.push(HitRegion { rect: all, action: Action::Notif(NotifAction::Show(false)), drag: false });
        let label = if unread > 0 { format!("{} {unread}", tr("Unread")) } else { tr("Unread").to_string() };
        let un = chip(p, all.x + all.w + 2.0, &label, self.show == Show::Unread);
        hits.push(HitRegion { rect: un, action: Action::Notif(NotifAction::Show(true)), drag: false });
        // The search, then mark all read, then Clear all, from the right.
        let read = RectF { x: r.x + r.w - 84.0 - 30.0, w: 26.0, ..r };
        if unread > 0 {
            p.icon(GLYPH_READ, read, 12.0, theme.subtext);
            hits.push(HitRegion { rect: read, action: Action::Notif(NotifAction::MarkAllRead), drag: false });
        }
        let room = read.x - 6.0 - (un.x + un.w + 8.0);
        if room >= 70.0 {
            let w = room.min(SEARCH_W);
            let search = RectF { x: read.x - 6.0 - w, w, ..r };
            p.round_rect(search, r.h / 2.0, Rgba(theme.text.0, theme.text.1, theme.text.2, if self.search.active() { 0x24 } else { 0x14 }));
            p.icon(GLYPH_SEARCH, RectF { x: search.x + 6.0, w: 16.0, ..search }, 10.5, theme.subtext);
            self.search.draw(p, RectF { x: search.x + 24.0, w: search.w - 30.0, ..search }, tr("Search"), 11.5);
            hits.push(HitRegion { rect: search, action: Action::Notif(NotifAction::FocusSearch), drag: false });
        }
        if count == 0 {
            return;
        }
        let armed = self.clear_armed.is_some_and(|t| tick_ms().saturating_sub(t) <= CLEAR_CONFIRM_MS);
        let (label, least, fg, bg) = if armed {
            (tr("Clear all?"), 84.0, DANGER, Rgba(DANGER.0, DANGER.1, DANGER.2, 0x33))
        } else {
            (tr("Clear all"), 72.0, theme.subtext, Rgba(theme.text.0, theme.text.1, theme.text.2, 0x14))
        };
        let st = TextStyle { size: 11.5, weight: 600, color: fg, align: Align::Center, ..TextStyle::default() };
        let w = (p.text_width(label, &st).ceil() + 22.0).max(least);
        let b = RectF { x: r.x + r.w - w, w, ..r };
        p.round_rect(b, r.h / 2.0, bg);
        p.text(label, b, &st);
        hits.push(HitRegion { rect: b, action: Action::Notif(NotifAction::DismissAll), drag: false });
    }

    fn draw_item(&self, p: &mut Painter, r: RectF, it: &NotifItem, now: i64, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        p.round_rect(r, 12.0, Rgba(theme.text.0, theme.text.1, theme.text.2, 0x12));
        hits.push(HitRegion { rect: r, action: Action::Notif(NotifAction::Open(it.id)), drag: false });
        // The app's own picture says who sent it (#24).
        let pic = RectF { x: r.x + 12.0, y: r.y + (r.h - APP_ICON) / 2.0, w: APP_ICON, h: APP_ICON };
        match crate::ui::app_icons::get(&it.aumid) {
            Some(bmp) => p.scaled_image(&bmp, pic),
            None => p.icon(GLYPH_NOTE, pic, 16.0, theme.subtext),
        }
        // Not seen yet: a dot in the accent colour.
        if !self.read.contains(&it.id) {
            p.circle(r.x + 6.0, r.y + 17.0, 3.0, theme.accent);
        }
        let x = pic.x + pic.w + 10.0;
        let w = r.x + r.w - 150.0 - x;
        let title = TextStyle { size: 12.5, weight: 700, color: theme.text, ..TextStyle::default() };
        p.text(&it.title, RectF { x, y: r.y + 8.0, w: r.x + r.w - 94.0 - x, h: 18.0 }, &title);
        let body = TextStyle { size: 12.0, color: theme.subtext, ..TextStyle::default() };
        let lines = body_lines(it);
        let open = self.expanded == Some(it.id);
        for (n, line) in lines.iter().enumerate().take(if open { MAX_LINES } else { 1 }) {
            p.text(line, RectF { x, y: r.y + 28.0 + n as f32 * LINE_H, w: r.x + r.w - 40.0 - x, h: 18.0 }, &body);
        }
        let age = TextStyle { size: 11.0, color: theme.subtext, align: Align::Right, ..TextStyle::default() };
        p.text(&relative_time(now, it.at_ms), RectF { x: r.x + r.w - 94.0, y: r.y + 8.0, w: 30.0, h: 18.0 }, &age);
        // More text than one line: a chevron opens it.
        if it.body.lines().filter(|l| !l.trim().is_empty()).count() > 1 || it.body.chars().count() > 60 {
            let more = RectF { x: x + w + 4.0, y: r.y + 26.0, w: 26.0, h: 22.0 };
            p.icon(if open { GLYPH_LESS } else { GLYPH_MORE }, more, 10.0, theme.subtext);
            hits.push(HitRegion { rect: more, action: Action::Notif(NotifAction::Expand(it.id)), drag: false });
        }
        let first = is_priority(it, &self.priority);
        let star = RectF { x: r.x + r.w - 86.0, y: r.y + 26.0, w: 26.0, h: 22.0 };
        p.icon(if first { GLYPH_STAR_ON } else { GLYPH_STAR }, star, 11.0, if first { theme.accent } else { theme.subtext });
        hits.push(HitRegion { rect: star, action: Action::Notif(NotifAction::Priority(it.id)), drag: false });
        if !is_protected(it) {
            let mute = RectF { x: r.x + r.w - 58.0, y: r.y + 4.0, w: 26.0, h: 26.0 };
            p.icon(GLYPH_MUTE, mute, 11.0, theme.subtext);
            hits.push(HitRegion { rect: mute, action: Action::Notif(NotifAction::Mute(it.id)), drag: false });
        }
        let close = RectF { x: r.x + r.w - 30.0, y: r.y + 4.0, w: 26.0, h: 26.0 };
        p.icon(GLYPH_CLOSE, close, 10.0, theme.subtext);
        hits.push(HitRegion { rect: close, action: Action::Notif(NotifAction::Dismiss(it.id)), drag: false });
    }

    fn unread_count(&self) -> usize {
        self.store.items.iter().filter(|i| !self.read.contains(&i.id)).count()
    }

    /// What the tab lists: Windows' notifications, then those it let go.
    fn groups(&self) -> (Groups<'_>, Groups<'_>) {
        let first = |i: &NotifItem| is_priority(i, &self.priority);
        let now = listed(&self.store.items, &self.read, self.show, &self.search.text, &first);
        let earlier = listed(&self.earlier, &self.read, self.show, &self.search.text, &|_: &NotifItem| false);
        let kept: Vec<&NotifItem> = earlier.into_iter().flat_map(|(_, v)| v).collect();
        let earlier = if kept.is_empty() { Vec::new() } else { vec![(tr("Earlier, kept until PixelPerch quits").to_string(), kept)] };
        (now, earlier)
    }

    /// An item, wherever it is listed.
    fn item(&self, id: u32) -> Option<&NotifItem> {
        self.store.items.iter().chain(self.earlier.iter()).find(|i| i.id == id)
    }
}

impl Panel for NotifPanel {
    fn id(&self) -> PanelId {
        PanelId::Notifications
    }

    fn on_open(&mut self, ctx: &mut Ctx) {
        self.is_open = true;
        self.unread = false;
        self.priority = ctx.cfg.notifications.priority_apps.clone();
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {
        self.is_open = false;
        self.clear_armed = None;
        self.search.release();
        self.expanded = None;
        // Seen in the list: no longer unread.
        self.read.extend(self.store.items.iter().map(|i| i.id));
    }

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        match self.access {
            Access::NoIdentity => {
                self.draw_message(p, RectF { h: area.h - 40.0, ..area }, tr("Notifications need your permission"), tr("Windows asks once; PixelPerch then restarts"));
                let accent = p.theme.accent;
                let ink = Rgba(0x10, 0x10, 0x12, 0xFF);
                let st = TextStyle { size: 12.5, weight: 700, color: ink, align: Align::Center, ..TextStyle::default() };
                let label = tr("Set up");
                let bw = (p.text_width(label, &st).ceil() + 28.0).max(92.0);
                let b = RectF { x: area.x + (area.w - bw) / 2.0, y: area.y + area.h / 2.0 + 24.0, w: bw, h: 30.0 };
                p.round_rect(b, 15.0, accent);
                p.text(label, b, &st);
                hits.push(HitRegion { rect: b, action: Action::Notif(NotifAction::SetUp), drag: false });
                return;
            }
            Access::SettingUp => {
                return self.draw_message(p, area, tr("Setting up"), tr("Say Yes when Windows asks"));
            }
            Access::Denied => {
                return self.draw_message(p, area, tr("Notification access is off"), tr("Allow it in Windows Settings › Privacy & security › Notifications"));
            }
            Access::Waiting | Access::Allowed => {}
        }
        self.draw_head(p, RectF { h: HEAD_H, ..area }, self.store.items.len(), hits);
        let (now_groups, earlier) = self.groups();
        let groups: Vec<(String, Vec<&NotifItem>)> = now_groups.into_iter().chain(earlier).collect();
        let list = RectF { y: area.y + HEAD_H + 8.0, h: area.h - HEAD_H - 8.0, ..area };
        if groups.is_empty() {
            let (title, sub) = if !self.search.text.trim().is_empty() {
                (tr("Nothing matches"), tr("Search looks at the app, title and text"))
            } else if self.show == Show::Unread {
                (tr("Nothing unread"), tr("Everything here has been seen"))
            } else {
                (tr("You're all caught up"), tr("New notifications from your apps show up here"))
            };
            return self.draw_message(p, list, title, sub);
        }
        let scroll = self.scroll.clamp(0.0, (list_height(&groups, self.expanded) - list.h).max(0.0));
        let now = now_unix_ms();
        let theme = p.theme.clone();
        p.push_clip(list);
        let mut y = list.y - scroll;
        for (app, items) in &groups {
            let st = TextStyle { size: 11.5, weight: 600, color: theme.subtext, ..TextStyle::default() };
            p.text(app, RectF { x: list.x + 4.0, y, w: list.w - 40.0, h: GROUP_H }, &st);
            // Clear this app's notifications.
            if let Some(newest) = items.first() {
                let x = RectF { x: list.x + list.w - 26.0, y, w: 24.0, h: GROUP_H };
                p.icon(GLYPH_CLOSE, x, 8.5, theme.subtext);
                hits.push(HitRegion { rect: x, action: Action::Notif(NotifAction::ClearApp(newest.id)), drag: false });
            }
            y += GROUP_H;
            for it in items {
                let h = item_height(it, self.expanded);
                let r = RectF { x: list.x, y, w: list.w, h };
                if r.y + r.h >= list.y && r.y <= list.y + list.h {
                    self.draw_item(p, r, it, now, hits);
                }
                y += h + GAP;
            }
        }
        p.pop_clip();
        drop(groups);
        self.scroll = scroll;
        // Rows scrolled out of view must not take clicks.
        hits.retain(|h| {
            let in_list = matches!(
                h.action,
                Action::Notif(
                    NotifAction::Open(_) | NotifAction::Dismiss(_) | NotifAction::Mute(_) | NotifAction::Priority(_) | NotifAction::Expand(_) | NotifAction::ClearApp(_)
                )
            );
            !in_list || (h.rect.y + h.rect.h > list.y && h.rect.y < list.y + list.h)
        });
    }

    fn on_action(&mut self, a: &Action, ctx: &mut Ctx) -> bool {
        let Action::Notif(a) = a else { return false };
        if !matches!(a, NotifAction::FocusSearch) {
            self.search.let_go();
        }
        match *a {
            NotifAction::Open(id) => {
                self.read.insert(id);
                if let Some(i) = self.item(id) {
                    // Checked and opened as a shell item, never as an
                    // explorer.exe command line.
                    if !i.aumid.is_empty() {
                        crate::taskbar::pins::launch_app(&i.aumid);
                    }
                }
            }
            NotifAction::Dismiss(id) => {
                self.earlier.retain(|i| i.id != id);
                self.store.remove(id);
                if let Some(l) = &self.listener {
                    l.dismiss(id);
                }
            }
            NotifAction::Show(unread) => {
                self.show = if unread { Show::Unread } else { Show::All };
                self.scroll = 0.0;
            }
            NotifAction::FocusSearch => self.search.focus(ctx.hwnd),
            NotifAction::MarkAllRead => {
                self.read.extend(self.store.items.iter().map(|i| i.id));
                self.read.extend(self.earlier.iter().map(|i| i.id));
            }
            NotifAction::Expand(id) => {
                self.expanded = if self.expanded == Some(id) { None } else { Some(id) };
                self.read.insert(id);
            }
            NotifAction::Priority(id) => {
                let Some(it) = self.item(id).cloned() else { return false };
                let list: Vec<String> = if is_priority(&it, &self.priority) {
                    self.priority.iter().filter(|a| !a.eq_ignore_ascii_case(&it.app) && !a.eq_ignore_ascii_case(&it.aumid)).cloned().collect()
                } else {
                    self.priority.iter().cloned().chain(std::iter::once(it.app.clone())).collect()
                };
                match crate::settings::edit::save_key("notifications", "priority_apps", &crate::settings::edit::toml_array(&list)) {
                    Ok(_) => self.priority = list,
                    Err(e) => crate::log::debug(&format!("priority failed: {e}")),
                }
            }
            NotifAction::ClearApp(id) => {
                let Some(app) = self.item(id).map(|i| i.app.clone()) else { return false };
                self.earlier.retain(|i| i.app != app);
                let ids: Vec<u32> = self.store.items.iter().filter(|i| i.app == app).map(|i| i.id).collect();
                for id in ids {
                    self.store.remove(id);
                    if let Some(l) = &self.listener {
                        l.dismiss(id);
                    }
                }
            }
            NotifAction::Mute(id) => {
                let Some(app) = self.item(id).map(|i| i.app.clone()) else { return false };
                let list = muted_with(&ctx.cfg.notifications.muted_apps, &app);
                if let Err(e) = crate::settings::edit::save_key("notifications", "muted_apps", &crate::settings::edit::toml_array(&list)) {
                    crate::log::debug(&format!("mute failed: {e}"));
                }
            }
            NotifAction::SetUp => {
                self.set_access(Access::SettingUp);
                let tx = ctx.tx.clone();
                crate::net::spawn("identity", move || {
                    let exe = std::env::current_exe().unwrap_or_default();
                    tx.send(AppEvent::Identity(identity::register(exe.parent().unwrap_or(&exe), true)));
                });
            }
            NotifAction::DismissAll => {
                let armed = self.clear_armed.is_some_and(|t| tick_ms().saturating_sub(t) <= CLEAR_CONFIRM_MS);
                if !armed {
                    self.clear_armed = Some(tick_ms());
                    return true;
                }
                self.clear_armed = None;
                self.store.clear();
                self.earlier.clear();
                if let Some(l) = &self.listener {
                    l.dismiss_all();
                }
            }
        }
        true
    }

    fn on_char(&mut self, c: char, _ctx: &mut Ctx) -> bool {
        if !self.search.active() {
            return false;
        }
        if c == '\u{1b}' && self.search.text.is_empty() {
            self.search.release();
            return true;
        }
        self.search.type_char(c);
        self.scroll = 0.0;
        true
    }

    fn holds_open(&self) -> bool {
        self.search.has_keyboard()
    }

    fn on_event(&mut self, e: &AppEvent, ctx: &mut Ctx) -> bool {
        match e {
            AppEvent::NotificationAccess(ok) => {
                self.set_access(if *ok { Access::Allowed } else { Access::Denied });
                true
            }
            AppEvent::Identity(how) if *how != Outcome::Done => {
                self.set_access(Access::NoIdentity);
                true
            }
            AppEvent::Notifications(items) if ctx.cfg.notifications.enabled => {
                self.set_access(Access::Allowed);
                self.take_list(items, ctx);
                true
            }
            _ => false,
        }
    }

    fn on_wheel(&mut self, delta: i32) -> bool {
        self.scroll -= delta as f32 / 120.0 * WHEEL_STEP;
        true
    }

    fn on_visibility(&mut self, visible: bool) {
        if let Some(l) = &self.listener {
            l.set_active(visible);
        }
    }

    fn take_popups(&mut self) -> Vec<PopupKind> {
        std::mem::take(&mut self.popups)
    }

    fn strip_indicator(&self) -> Option<StripIndicator> {
        self.unread.then_some(StripIndicator { glyph: GLYPH_DOT, color: DANGER })
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn tick_ms() -> u64 {
    unsafe { GetTickCount64() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: u32, app: &str) -> NotifItem {
        NotifItem { id, aumid: String::new(), app: app.into(), title: "t".into(), body: String::new(), at_ms: id as i64 }
    }

    #[test]
    fn nothing_pops_up_for_the_first_list() {
        let items = [n(1, "Mail")];
        assert!(new_popups(&HashSet::new(), &items, &[], false, &|_| true).is_empty());
    }

    #[test]
    fn only_new_unmuted_items_pop_up() {
        let items = [n(1, "Mail"), n(2, "Mail"), n(3, "Spam")];
        let got = new_popups(&HashSet::from([1]), &items, &["spam".to_string()], true, &|_| true);
        assert_eq!(got.iter().map(|i| i.id).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn security_and_emergency_alerts_pop_up_even_when_muted() {
        let defender = NotifItem { aumid: "Windows.Defender.SecurityCenter".into(), ..n(1, "Windows Security") };
        let alert = NotifItem { aumid: "Windows.SystemToast.EmergencyAlerts".into(), ..n(2, "Alerts") };
        let chat = n(3, "Chat");
        let muted = ["Windows Security", "Alerts", "Chat"].map(String::from);
        let items = [defender, alert, chat];
        let got = new_popups(&HashSet::new(), &items, &muted, true, &|_: &NotifItem| true);
        assert_eq!(got.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 2]);
        assert!(!is_protected(&items[2]));
    }

    #[test]
    fn apps_without_banners_in_windows_do_not_pop_up() {
        let items = [n(1, "Mail"), n(2, "Chat")];
        let got = new_popups(&HashSet::new(), &items, &[], true, &|i: &NotifItem| i.app != "Chat");
        assert_eq!(got.iter().map(|i| i.id).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn list_height_counts_headers_and_rows() {
        let (a, b) = (n(1, "A"), n(2, "A"));
        let g = vec![("A".to_string(), vec![&a, &b])];
        assert_eq!(list_height(&g, None), GROUP_H + 2.0 * (ITEM_H + GAP));
        // An opened item grows by its extra lines of text.
        let long = NotifItem { body: "one\ntwo\nthree".into(), ..n(3, "A") };
        let g = vec![("A".to_string(), vec![&long])];
        assert_eq!(list_height(&g, Some(3)), GROUP_H + ITEM_H + 2.0 * LINE_H + GAP);
        assert_eq!(list_height(&g, Some(9)), GROUP_H + ITEM_H + GAP, "another one opened");
    }

    #[test]
    #[ignore = "a picture for the README"]
    fn picture_notifications() {
        let (tx, _rx) = crate::events::EventSender::new(Default::default());
        let mut panel = NotifPanel::new(&tx);
        panel.access = Access::Allowed;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let item = |id, app: &str, title: &str, body: &str| NotifItem { title: title.into(), body: body.into(), at_ms: now - id as i64 * 240_000, ..n(id, app) };
        panel.store.items = vec![
            item(1, "Mail", "Your tickets for Saturday", "Two seats, row F. Doors open at 19:30."),
            item(2, "Mail", "Book club", "Shall we take the one about the lighthouse next?"),
            item(3, "Calendar", "Dentist", "Tomorrow at 10:15"),
        ];
        crate::ui::painter::shot::tab(PanelId::Notifications, |p, area, hits| panel.draw(p, area, hits));
        // Read and unread, an app put first, a message opened, one kept after Windows let it go.
        panel.read = HashSet::from([2, 4]);
        panel.priority = vec!["Calendar".into()];
        panel.store.items[1].body = "Shall we take the one about the lighthouse next?\nI can bring the copies.\nThursday suits everyone so far.".into();
        panel.expanded = Some(2);
        panel.earlier = vec![item(4, "Photos", "Album ready", "Weekend by the sea, 48 pictures")];
        crate::ui::painter::shot::tab_as("notifications-centre", PanelId::Notifications, |p, area, hits| panel.draw(p, area, hits));
    }
}
