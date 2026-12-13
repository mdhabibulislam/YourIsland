//! Configuration: types, defaults, parsing and live-reload holder.
//!
//! The config file is `<exe dir>\data\config.toml`. Every key is optional;
//! an empty file means "all defaults". Unknown keys are errors so typos are
//! reported instead of silently ignored.

pub mod watch;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Deserializer};

use crate::wallpaper::sources::Section;
use crate::window::hotkeys::Hotkey;

/// An RGBA colour, written in the config as `"#RRGGBB"` or `"#RRGGBBAA"`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub fn parse(s: &str) -> Option<Rgba> {
        let hex = s.strip_prefix('#')?;
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        match hex.len() {
            6 => Some(Rgba(byte(0)?, byte(2)?, byte(4)?, 0xFF)),
            8 => Some(Rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgba::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid colour {s:?}, expected \"#RRGGBB\" or \"#RRGGBBAA\""))
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FollowMode {
    #[default]
    Follow,
    Primary,
    Fixed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Floating,
    /// Flush with the top edge, with curved shoulders (like a laptop notch).
    #[default]
    Hanging,
}

/// What the closed island shows while nothing is going on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Idle {
    /// A small pill with the time and the day.
    #[default]
    Clock,
    /// Only the thin line at the top edge.
    Line,
    /// The empty pill.
    Pill,
}

/// What the collapsed island does when a maximized window is under it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Dodge {
    /// Shrink to a thin line at the top edge; grows back on hover.
    #[default]
    Slim,
    /// Stay as the normal pill.
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    #[default]
    Glass,
    Solid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Cpu,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    pub start_with_windows: bool,
    /// Look for new versions on GitHub.
    pub updates: bool,
    /// The tray (notification area) icon. Off: the commands it offers stay on
    /// the dock's right-click menu.
    pub show_tray_icon: bool,
    pub follow: FollowMode,
    pub fixed_monitor: Option<String>,
    /// The words' language: `system` (Windows' own), or `en`, `pt-BR`,
    /// `zh-CN`, `es`, `fr`, `de`, `hi`, `ja`, `ko`, `ru`, `vi`, `tr`. Anything else
    /// follows Windows too.
    pub language: String,
}

impl Default for General {
    fn default() -> Self {
        Self { start_with_windows: true, updates: true, show_tray_icon: true, follow: FollowMode::Follow, fixed_monitor: None, language: crate::i18n::SYSTEM.to_string() }
    }
}

/// Island geometry. All sizes are in DIPs (scaled by monitor DPI at runtime).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IslandCfg {
    pub shape: Shape,
    pub collapsed_w: f32,
    pub collapsed_h: f32,
    pub expanded_w: f32,
    pub expanded_h: f32,
    pub radius_collapsed: f32,
    pub radius_expanded: f32,
    /// Gap from the top edge; ignored when `shape = "hanging"`.
    pub top_offset: f32,
    pub collapse_delay_ms: u32,
    /// How long the pointer must rest on the closed island before it opens.
    pub hover_delay_ms: u32,
    pub hide_in_fullscreen: bool,
    pub dodge: Dodge,
    pub idle: Idle,
    pub slim_w: f32,
    pub slim_h: f32,
    /// The closed island in its theme's colour, solid: what is behind it
    /// doesn't show through (the music's colour still does).
    pub solid: bool,
    /// The closed island stays a thin line while music plays too.
    pub music_line: bool,
    /// Windows keeps a strip at the top free for the island, so maximised
    /// and snapped windows stop below it (#28).
    pub reserve: bool,
    /// Where along the top edge it sits.
    pub position: Position,
    /// With `position` left or right: the gap to that side (DIP).
    pub side_offset: f32,
    /// How fast it grows, shrinks and fades. Windows' "Animation effects"
    /// off makes every animation instant, whatever this says.
    pub speed: BarSpeed,
}

/// Where along the top edge the island sits.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    #[default]
    Center,
    Left,
    Right,
}

impl Position {
    pub fn name(self) -> &'static str {
        match self {
            Position::Center => "center",
            Position::Left => "left",
            Position::Right => "right",
        }
    }
}

impl Default for IslandCfg {
    fn default() -> Self {
        Self {
            shape: Shape::Hanging,
            collapsed_w: 200.0,
            collapsed_h: 34.0,
            expanded_w: 560.0,
            expanded_h: 260.0,
            radius_collapsed: 17.0,
            radius_expanded: 28.0,
            top_offset: 8.0,
            collapse_delay_ms: 350,
            hover_delay_ms: 250,
            hide_in_fullscreen: true,
            dodge: Dodge::Slim,
            idle: Idle::Clock,
            slim_w: 120.0,
            slim_h: 6.0,
            solid: false,
            music_line: false,
            reserve: false,
            position: Position::Center,
            side_offset: 24.0,
            speed: BarSpeed::Normal,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub backdrop: Backdrop,
    pub tint: Rgba,
    pub text: Rgba,
    pub subtext: Rgba,
    pub accent: Rgba,
    /// Icons' colour; none: the text's.
    pub icon: Option<Rgba>,
    /// A line around the island; transparent: none.
    pub border: Rgba,
    /// The line's thickness (DIP, 0..=4).
    pub border_width: f32,
    /// The tint fades into this colour across the island; none: one colour.
    pub gradient: Option<Rgba>,
    /// Which way the gradient runs, in degrees: 0 left to right, 90 top to bottom.
    pub gradient_angle: f32,
    /// The whole island's opacity (0.3..=1).
    pub opacity: f32,
}

const ACCENT: Rgba = Rgba(0x2B, 0xE4, 0xEA, 0xFF);
const WHITE: Rgba = Rgba(0xFF, 0xFF, 0xFF, 0xFF);
const WHITE_DIM: Rgba = Rgba(0xFF, 0xFF, 0xFF, 0x99);
const INK: Rgba = Rgba(0x1C, 0x1C, 0x1E, 0xFF);
const INK_DIM: Rgba = Rgba(0x1C, 0x1C, 0x1E, 0x99);

impl Default for Theme {
    /// A dark glass theme; user themes fill missing fields from this.
    fn default() -> Self {
        Self {
            backdrop: Backdrop::Glass,
            tint: Rgba(0x1C, 0x1C, 0x1E, 0x80),
            text: WHITE,
            subtext: WHITE_DIM,
            accent: ACCENT,
            icon: None,
            border: Rgba(0, 0, 0, 0),
            border_width: 1.0,
            gradient: None,
            gradient_angle: 90.0,
            opacity: 1.0,
        }
    }
}

impl Theme {
    pub fn icon_colour(&self) -> Rgba {
        self.icon.unwrap_or(self.text)
    }

    pub fn opacity(&self) -> f32 {
        if self.opacity.is_finite() { self.opacity.clamp(0.3, 1.0) } else { 1.0 }
    }

    pub fn border_px(&self, scale: f32) -> f32 {
        if self.border.3 == 0 { 0.0 } else { (self.border_width.clamp(0.0, 4.0) * scale).max(0.0) }
    }

    /// A theme whose island is `bg`, solid, with text that stays readable on it.
    pub fn solid_colour(bg: Rgba, accent: Rgba) -> Theme {
        let text = readable_on(bg);
        let subtext = Rgba(text.0, text.1, text.2, 0xA6);
        Theme { backdrop: Backdrop::Solid, tint: Rgba(bg.0, bg.1, bg.2, 0xFF), text, subtext, accent, ..Theme::default() }
    }
}

/// Relative luminance (WCAG) of an sRGB colour.
pub fn luminance(c: Rgba) -> f32 {
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.040_45 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// WCAG contrast ratio between two colours (1..=21).
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// White text where it reads well enough (it looks most at home on the
/// island), near-black where it wouldn't.
pub fn readable_on(bg: Rgba) -> Rgba {
    if contrast(WHITE, bg) >= 4.0 || contrast(WHITE, bg) >= contrast(INK, bg) { WHITE } else { INK }
}

impl Rgba {
    pub fn hex(self) -> String {
        if self.3 == 0xFF { format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2) } else { format!("#{:02X}{:02X}{:02X}{:02X}", self.0, self.1, self.2, self.3) }
    }

    /// Accepts "#RGB", "RRGGBB", "rgb(1, 2, 3)" and "1,2,3" too, as people paste them.
    pub fn parse_loose(s: &str) -> Option<Rgba> {
        let t = s.trim();
        if let Some(c) = Rgba::parse(t) {
            return Some(c);
        }
        let bare = t.trim_start_matches('#');
        if bare.len() == 3 && bare.chars().all(|c| c.is_ascii_hexdigit()) {
            let d: Vec<u8> = bare.chars().map(|c| c.to_digit(16).unwrap_or(0) as u8 * 17).collect();
            return Some(Rgba(d[0], d[1], d[2], 0xFF));
        }
        if (bare.len() == 6 || bare.len() == 8)
            && let Some(c) = Rgba::parse(&format!("#{bare}"))
        {
            return Some(c);
        }
        let inner = t.trim_start_matches("rgba").trim_start_matches("rgb").trim_matches(|c| c == '(' || c == ')' || c == ' ');
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let n: Vec<u8> = parts[..3].iter().filter_map(|p| p.parse::<u8>().ok()).collect();
            if n.len() == 3 {
                return Some(Rgba(n[0], n[1], n[2], 0xFF));
            }
        }
        None
    }
}

/// Every tab, in the usual order.
pub const PANELS: [&str; 14] = [
    "music", "search", "ai", "calendar", "notes", "widgets", "wallpapers", "tools", "shelf", "taskmgr", "screentime", "clipboard", "notifications", "controls",
];

/// Which tabs there were when `panels` was written.
pub const PANELS_VERSION: u32 = 1;

/// Tabs that came later, and with which version.
const LATER_PANELS: [(&str, u32); 3] = [("notes", 1), ("shelf", 1), ("screentime", 1)];

/// `list` with the tab `name` after the one it usually comes after (or the
/// next one before that which is there).
pub fn with_panel(list: &[String], name: &str) -> Vec<String> {
    let mut out: Vec<String> = list.iter().filter(|p| p.as_str() != name).cloned().collect();
    let before = PANELS.iter().position(|p| *p == name).unwrap_or(PANELS.len());
    let at = PANELS[..before].iter().rev().find_map(|b| out.iter().position(|p| p == b)).map_or(0, |i| i + 1);
    out.insert(at, name.to_string());
    out
}

/// The theme whose colours come from the desktop's picture.
pub const WALLPAPER_THEME: &str = "wallpaper";

/// Those colours, once the picture has been looked at.
static FROM_WALLPAPER: Mutex<Option<Theme>> = Mutex::new(None);

/// Keeps them for every config read from now on; whether they are new.
pub fn set_wallpaper_theme(t: Theme) -> bool {
    let mut kept = FROM_WALLPAPER.lock().unwrap_or_else(|e| e.into_inner());
    let new = kept.as_ref() != Some(&t);
    *kept = Some(t);
    new
}

fn wallpaper_theme() -> Theme {
    FROM_WALLPAPER.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// In the order Settings shows them.
fn builtin_themes() -> [(&'static str, Theme); 18] {
    let solid = |tint| Theme { backdrop: Backdrop::Solid, tint, ..Theme::default() };
    let glass = |(r, g, b), accent| Theme { tint: Rgba(r, g, b, 0xB8), accent, ..Theme::default() };
    let colour = |hex: u32, accent| Theme::solid_colour(Rgba((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 0xFF), accent);
    [
        (WALLPAPER_THEME, wallpaper_theme()),
        ("glass", Theme::default()),
        // "Original black": the island as Apple's, a hole in the screen.
        ("black", solid(Rgba(0x00, 0x00, 0x00, 0xFF))),
        ("midnight", colour(0x101014, Rgba(0x8E, 0xA8, 0xFF, 0xFF))),
        ("graphite", solid(Rgba(0x24, 0x24, 0x28, 0xFF))),
        ("ocean-blue", colour(0x007AFF, Rgba(0xFF, 0xFF, 0xFF, 0xFF))),
        ("emerald", colour(0x10B981, Rgba(0x06, 0x3D, 0x2C, 0xFF))),
        ("lavender", colour(0x8B5CF6, Rgba(0xFF, 0xFF, 0xFF, 0xFF))),
        ("crimson", colour(0xE11D48, Rgba(0xFF, 0xE4, 0xE9, 0xFF))),
        // Blurred, a shade lighter than the glass, with a faint edge.
        (
            "frosted",
            Theme { tint: Rgba(0x3A, 0x3C, 0x42, 0x8C), border: Rgba(0xFF, 0xFF, 0xFF, 0x33), accent: Rgba(0xE8, 0xF1, 0xFF, 0xFF), ..Theme::default() },
        ),
        // Inspired by "liquid glass": clear, a soft light from the top, a bright rim.
        (
            "liquid",
            Theme {
                tint: Rgba(0x26, 0x28, 0x2E, 0x55),
                gradient: Some(Rgba(0x0E, 0x0F, 0x12, 0x9E)),
                gradient_angle: 90.0,
                border: Rgba(0xFF, 0xFF, 0xFF, 0x59),
                accent: Rgba(0xFF, 0xFF, 0xFF, 0xFF),
                ..Theme::default()
            },
        ),
        // Glass in greys only: no colour at all.
        ("mono", Theme { tint: Rgba(0x1C, 0x1C, 0x1E, 0xB8), accent: Rgba(0xE5, 0xE5, 0xEA, 0xFF), ..Theme::default() }),
        (
            "light",
            Theme {
                backdrop: Backdrop::Glass,
                tint: Rgba(0xF2, 0xF2, 0xF7, 0xB3),
                text: INK,
                subtext: INK_DIM,
                accent: ACCENT,
                ..Theme::default()
            },
        ),
        ("ocean", glass((0x0B, 0x25, 0x3B), Rgba(0x66, 0xCC, 0xFF, 0xFF))),
        ("forest", glass((0x0F, 0x29, 0x1C), Rgba(0x83, 0xE3, 0xA2, 0xFF))),
        ("sunset", glass((0x35, 0x18, 0x14), Rgba(0xFF, 0xA5, 0x6E, 0xFF))),
        ("rose", glass((0x34, 0x13, 0x28), Rgba(0xFF, 0x98, 0xC8, 0xFF))),
        ("violet", glass((0x22, 0x18, 0x3A), Rgba(0xBE, 0xA6, 0xFF, 0xFF))),
    ]
}

/// Whether `name` is one of the built-in themes (which "Restore" brings back).
pub fn is_builtin_theme(name: &str) -> bool {
    builtin_themes().iter().any(|(n, _)| *n == name)
}

/// A built-in theme as it comes.
pub fn builtin_theme(name: &str) -> Option<Theme> {
    builtin_themes().into_iter().find(|(n, _)| *n == name).map(|(_, t)| t)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PopupsCfg {
    pub volume: bool,
    pub mic: bool,
    pub caps_lock: bool,
    pub brightness: bool,
    pub bluetooth: bool,
    pub notifications: bool,
    pub duration_ms: u32,
    /// USB devices plugged in or removed.
    pub usb: bool,
    /// Screens connected or disconnected.
    pub displays: bool,
    /// Wi-Fi joined or left, the internet lost or back.
    pub network: bool,
    /// The sound output changed (headphones, speakers).
    pub audio_output: bool,
    /// A screenshot was saved to the Screenshots folder.
    pub screenshots: bool,
}

impl Default for PopupsCfg {
    fn default() -> Self {
        Self {
            volume: true,
            mic: true,
            caps_lock: true,
            brightness: true,
            bluetooth: true,
            notifications: true,
            duration_ms: 1500,
            usb: true,
            displays: true,
            network: true,
            audio_output: true,
            screenshots: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct MusicCfg {
    /// Synced lyrics from LRCLIB. The only network feature; off by default.
    pub lyrics: bool,
    /// The island takes on the music's colour while it plays.
    pub tint: bool,
    /// The player the island follows when several have music: its
    /// AppUserModelID as Windows' media controls give it; "" = the one
    /// playing (#27).
    pub player: String,
    /// The buttons under the record show only the app icons, no names.
    pub icons_only: bool,
}

/// The AI tab (#27): which of the well-known assistants it shows, and the
/// user's own, apps on this PC or websites.
#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AiCfg {
    /// Built-in assistants left out, by their id (`crate::ai::Link::id`).
    pub hidden: Vec<String>,
    /// Added ones, after the built-in ones.
    pub apps: Vec<AiApp>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AiApp {
    pub name: String,
    /// What opens: `https://…`, a program's path or `shell:AppsFolder\<id>`.
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CalendarCfg {
    /// A note on the island shortly before a followed calendar's events.
    pub notes: bool,
}

impl Default for CalendarCfg {
    fn default() -> Self {
        Self { notes: true }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipboardCfg {
    pub enabled: bool,
    pub max_items: usize,
    /// Also keep copies from password managers (masked, encrypted on disk).
    pub capture_private: bool,
    /// Clicking a card also pastes it into the app you were typing in.
    pub paste_on_click: bool,
    /// Programs (file names) whose copies aren't kept (#22).
    pub skip_apps: Vec<String>,
}

impl Default for ClipboardCfg {
    fn default() -> Self {
        Self { enabled: true, max_items: 200, capture_private: !crate::store::STORE, paste_on_click: true, skip_apps: Vec::new() }
    }
}

/// Where new notifications show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Delivery {
    /// Windows' own banners only: the island lists them but doesn't pop up.
    Windows,
    /// Both: Windows' banner and the island's popup.
    #[default]
    Mirror,
    /// The island's popup; Windows' banners are off for the apps it shows
    /// (by the person, or by PixelPerch when asked), never the centre's history.
    Island,
}

impl Delivery {
    pub fn name(self) -> &'static str {
        match self {
            Delivery::Windows => "windows",
            Delivery::Mirror => "mirror",
            Delivery::Island => "island",
        }
    }
}

/// How much of a notification the island shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PreviewText {
    /// Title and message.
    #[default]
    Full,
    /// The sender or title only.
    Title,
    /// Only the app: "New notification".
    Hidden,
}

impl PreviewText {
    pub fn name(self) -> &'static str {
        match self {
            PreviewText::Full => "full",
            PreviewText::Title => "title",
            PreviewText::Hidden => "hidden",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationsCfg {
    pub enabled: bool,
    pub muted_apps: Vec<String>,
    /// Pops up also for apps whose banners are off in Windows, so they
    /// show only on the island (#24). Older name of `delivery = "island"`.
    pub without_banners: bool,
    /// Where new notifications show; when it isn't set, `without_banners`
    /// decides (`island` or `mirror`).
    // Not the struct's default (always set): missing means "ask `without_banners`".
    #[serde(default)]
    pub delivery: Option<Delivery>,
    /// How long a notification stays on the island (ms).
    pub popup_ms: u32,
    pub preview: PreviewText,
    /// Apps whose notifications come before others (by name or app id).
    pub priority_apps: Vec<String>,
    /// How many notifications the tab keeps after Windows has let them go
    /// (in memory only; 0 = none).
    pub history: usize,
}

impl Default for NotificationsCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            muted_apps: Vec::new(),
            without_banners: false,
            delivery: Some(Delivery::Mirror),
            popup_ms: 5000,
            preview: PreviewText::Full,
            priority_apps: Vec::new(),
            history: 50,
        }
    }
}

impl NotificationsCfg {
    /// The delivery mode in effect, reading the older key when the new one
    /// isn't there.
    pub fn delivery(&self) -> Delivery {
        self.delivery.unwrap_or(if self.without_banners { Delivery::Island } else { Delivery::Mirror })
    }

    /// How long one shows, kept to something readable.
    pub fn popup_ms(&self) -> u64 {
        self.popup_ms.clamp(2000, 15_000) as u64
    }
}

/// Battery and charger news on the island.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BatteryCfg {
    /// Charger plugged in or pulled out.
    pub charger: bool,
    /// Fully charged.
    pub full: bool,
    /// Reached 80 % while charging (a kind level for the battery).
    pub at_80: bool,
    /// Low battery, at this percentage (0 = off).
    pub low: u8,
    /// Critical battery, at this percentage (0 = off).
    pub critical: u8,
    /// Battery saver switched on or off.
    pub saver: bool,
}

impl Default for BatteryCfg {
    fn default() -> Self {
        Self { charger: true, full: true, at_80: false, low: 20, critical: 10, saver: true }
    }
}

/// Phone and app calls on the island.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CallsCfg {
    pub enabled: bool,
    /// Calls that Phone Link announces (shown, opened in Phone Link).
    pub phone_link: bool,
    /// Calls on Windows' own phone lines (Windows.ApplicationModel.Calls),
    /// answered and ended from the island where Windows allows it.
    pub windows_lines: bool,
    /// Calls announced by chat apps' notifications (Teams, WhatsApp...).
    pub apps: bool,
    /// The ringing pulse around an incoming call.
    pub ring_animation: bool,
}

impl Default for CallsCfg {
    fn default() -> Self {
        Self { enabled: true, phone_link: true, windows_lines: true, apps: true, ring_animation: true }
    }
}

/// Which monitors get a taskbar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarMonitors {
    #[default]
    All,
    Primary,
}

/// Which screen edge the taskbar sits on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarEdge {
    /// The same edge as Windows' own taskbar.
    #[default]
    Auto,
    Bottom,
    Top,
    Left,
    Right,
}

/// When the dock tucks itself into its edge. (It always makes way for a
/// fullscreen app.)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarHide {
    /// Never: maximised windows stop beside it.
    Off,
    /// While a window is maximised, or snapped under the dock.
    #[default]
    Maximized,
    /// Always, until the pointer calls it.
    Always,
}

/// What a click on the dock's battery opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BatteryOpens {
    /// The island's quick controls.
    #[default]
    Island,
    /// Windows' own quick settings.
    Windows,
}

/// How long the dock is (#21).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarWidth {
    /// As long as what is on it.
    #[default]
    Fit,
    /// The screen's whole edge, flat, like Windows' taskbar.
    Full,
    /// Full while a window on its screen is maximised; fitted otherwise.
    Maximized,
}

/// When the dock has a quick settings button (#33).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum QuickButton {
    /// In the battery's place, on PCs without one.
    #[default]
    Auto,
    Always,
    Never,
}

impl QuickButton {
    pub fn shows(self, has_battery: bool) -> bool {
        match self {
            QuickButton::Auto => !has_battery,
            QuickButton::Always => true,
            QuickButton::Never => false,
        }
    }
}

/// The Start button's colours (#21).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StartLogo {
    /// In the accent colour, like the rest of PixelPerch.
    #[default]
    Accent,
    /// Windows' own blue.
    Windows,
}

/// How fast the dock moves: its springs, fades and growing icons.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarSpeed {
    Calm,
    #[default]
    Normal,
    Quick,
}

impl BarSpeed {
    /// How long its animations take next to the usual ones.
    pub fn pace(self) -> f32 {
        match self {
            BarSpeed::Calm => 1.5,
            BarSpeed::Normal => 1.0,
            BarSpeed::Quick => 0.6,
        }
    }
}

/// Which running apps each screen's dock shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarApps {
    #[default]
    All,
    /// Only those with a window on that screen (and the pinned ones).
    Screen,
}

/// How the dock meets its screen edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BarShape {
    /// Hangs flush from the edge with curved shoulders, like the island's notch.
    #[default]
    Notch,
    /// A rounded pill floating `gap` away from the edge.
    Island,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaskbarCfg {
    /// Replace Windows' taskbar with ours (hides Windows' while on).
    pub enabled: bool,
    /// Draw our bars over Windows' taskbar without hiding it or taking over
    /// its jobs: for checking the look only.
    pub preview: bool,
    pub monitors: BarMonitors,
    pub shape: BarShape,
    pub edge: BarEdge,
    /// Off: the dock stays, and maximised windows stop beside it.
    pub autohide: bool,
    /// With `autohide` off: maximised windows fill the screen, and the dock
    /// floats over them.
    pub under: bool,
    /// When it hides, with `autohide` on.
    pub hide: BarHide,
    pub apps: BarApps,
    /// Unread notifications counted on the app icons.
    pub badges: bool,
    /// Icons grow under the pointer.
    pub zoom: bool,
    /// How fast it moves.
    pub speed: BarSpeed,
    /// A thin strip at the end that shows the desktop.
    pub desktop: bool,
    /// The short line on that strip; it lights up under the pointer either way.
    pub desktop_line: bool,
    /// The button for Windows' search, after Start.
    pub search: bool,
    /// The microphone's button; a click opens its settings.
    pub mic: bool,
    /// The network's button; a click shows its speed.
    pub network: bool,
    /// The quick settings button; a click does what the battery's does.
    pub quick: QuickButton,
    /// What a click on the battery opens.
    pub battery: BatteryOpens,
    /// The keyboard language, when there is more than one (#21).
    pub language: bool,
    /// The Start button's colours.
    pub start_logo: StartLogo,
    /// Fitted to its contents, or the screen's whole width (#21).
    pub width: BarWidth,
    /// The time and date on the dock too (the notch shows them when idle).
    pub clock: bool,
    /// The mouse wheel over the dock turns the volume.
    pub wheel_volume: bool,
    /// Dock thickness in DIPs (32..=72): its height, or its width on a side edge.
    pub height: f32,
    /// Gap between the dock and the screen edge in DIPs (0..=24).
    pub gap: f32,
    /// The app icons' size in percent (100..=150).
    pub icons: f32,
    /// Pinned apps: paths or `shell:AppsFolder\<id>`. Absent until imported
    /// once from Windows' own pins.
    pub pinned: Option<Vec<String>>,
    /// Windows' own pins as the dock last saw them, so only pins made there
    /// since are added to the dock (#30).
    pub windows_pins: Option<Vec<String>>,
    /// The tray icons on the dock in the order they were dragged into (#34).
    pub tray_order: Vec<String>,
}

impl Default for TaskbarCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            preview: false,
            monitors: BarMonitors::All,
            shape: BarShape::Notch,
            edge: BarEdge::Auto,
            autohide: true,
            under: false,
            hide: BarHide::Maximized,
            apps: BarApps::All,
            badges: true,
            zoom: true,
            speed: BarSpeed::Normal,
            desktop: false,
            desktop_line: true,
            search: true,
            mic: true,
            network: true,
            quick: QuickButton::Auto,
            battery: BatteryOpens::Island,
            language: true,
            start_logo: StartLogo::Accent,
            width: BarWidth::Fit,
            clock: false,
            wheel_volume: false,
            height: 48.0,
            gap: 8.0,
            icons: 100.0,
            pinned: None,
            windows_pins: None,
            tray_order: Vec::new(),
        }
    }
}

impl TaskbarCfg {
    /// Whether maximised windows stop beside the dock: it stays, and isn't
    /// floated over them.
    pub fn keeps_room(&self) -> bool {
        self.hiding() == BarHide::Off && !self.under
    }

    pub fn hiding(&self) -> BarHide {
        if self.autohide { self.hide } else { BarHide::Off }
    }

    pub fn height_dip(&self) -> f32 {
        self.height.clamp(32.0, 72.0)
    }

    /// How much larger than usual the app icons are drawn (1..=1.5).
    pub fn icon_scale(&self) -> f32 {
        self.icons.clamp(100.0, 150.0) / 100.0
    }

    /// The space between the dock and its edge: none for a notch.
    pub fn gap_dip(&self) -> f32 {
        match self.shape {
            BarShape::Notch => 0.0,
            BarShape::Island => self.gap.clamp(0.0, 24.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TaskMgrCfg {
    pub rows: usize,
    pub sort: SortBy,
}

impl Default for TaskMgrCfg {
    fn default() -> Self {
        Self { rows: 8, sort: SortBy::Cpu }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TempUnit {
    /// As they do where the weather is.
    #[default]
    Auto,
    Celsius,
    Fahrenheit,
}

impl TempUnit {
    pub fn name(self) -> &'static str {
        match self {
            TempUnit::Auto => "auto",
            TempUnit::Celsius => "celsius",
            TempUnit::Fahrenheit => "fahrenheit",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct WidgetsCfg {
    /// The town whose weather to show; none is asked for while empty.
    pub place: String,
    pub units: TempUnit,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct WallpapersCfg {
    /// Put a new picture on the desktop every day by itself.
    pub daily: bool,
    /// The section of the Wallpapers tab it comes from.
    pub from: Section,
}

impl WallpapersCfg {
    /// Where a new picture comes from every day, if that is on.
    pub fn section(&self) -> Option<Section> {
        self.daily.then_some(self.from)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PreviewCfg {
    /// Space on a file in Explorer shows what is in it.
    pub enabled: bool,
}

impl Default for PreviewCfg {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SearchCfg {
    /// Opens the Search tab from any app.
    pub key: Hotkey,
}

impl Default for SearchCfg {
    fn default() -> Self {
        Self { key: Hotkey::parse("alt+space").unwrap_or_default() }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenshotsCfg {
    /// Takes one from any app.
    pub key: Hotkey,
    /// Each one goes on the clipboard too, ready to paste.
    pub copy: bool,
}

impl Default for ScreenshotsCfg {
    fn default() -> Self {
        Self { key: Hotkey::parse("ctrl+printscreen").unwrap_or_default(), copy: true }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub general: General,
    pub island: IslandCfg,
    pub theme: String,
    pub themes: BTreeMap<String, Theme>,
    pub panels: Vec<String>,
    /// `PANELS_VERSION` when `panels` was written: tabs that came later are
    /// added to it, those left out on purpose aren't.
    pub panels_version: u32,
    pub popups: PopupsCfg,
    pub music: MusicCfg,
    pub calendar: CalendarCfg,
    pub clipboard: ClipboardCfg,
    pub notifications: NotificationsCfg,
    pub taskmgr: TaskMgrCfg,
    pub taskbar: TaskbarCfg,
    pub widgets: WidgetsCfg,
    pub wallpapers: WallpapersCfg,
    pub search: SearchCfg,
    pub preview: PreviewCfg,
    pub screenshots: ScreenshotsCfg,
    pub ai: AiCfg,
    pub battery: BatteryCfg,
    pub calls: CallsCfg,
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Self {
            general: General::default(),
            island: IslandCfg::default(),
            theme: "glass".into(),
            themes: BTreeMap::new(),
            panels: PANELS.map(String::from).to_vec(),
            panels_version: 0,
            popups: PopupsCfg::default(),
            music: MusicCfg::default(),
            calendar: CalendarCfg::default(),
            clipboard: ClipboardCfg::default(),
            notifications: NotificationsCfg::default(),
            taskmgr: TaskMgrCfg::default(),
            taskbar: TaskbarCfg::default(),
            widgets: WidgetsCfg::default(),
            wallpapers: WallpapersCfg::default(),
            search: SearchCfg::default(),
            preview: PreviewCfg::default(),
            screenshots: ScreenshotsCfg::default(),
            ai: AiCfg::default(),
            battery: BatteryCfg::default(),
            calls: CallsCfg::default(),
        };
        c.add_builtin_themes();
        c
    }
}

impl Config {
    /// Adds built-in themes that the user hasn't overridden.
    fn add_builtin_themes(&mut self) {
        for (name, theme) in builtin_themes() {
            self.themes.entry(name.to_string()).or_insert(theme);
        }
    }

    /// Every theme's name: the built-in ones, then the user's own.
    pub fn theme_names(&self) -> Vec<&str> {
        let built_in = builtin_themes().map(|(n, _)| n);
        let own = self.themes.keys().map(String::as_str).filter(|n| !built_in.contains(n));
        built_in.into_iter().chain(own).collect()
    }

    /// Adds the tabs that are newer than the user's list of them.
    fn add_later_panels(&mut self) {
        if self.panels.is_empty() {
            return;
        }
        for (name, since) in LATER_PANELS {
            if since > self.panels_version && !self.panels.iter().any(|p| p.eq_ignore_ascii_case(name)) {
                self.panels = with_panel(&self.panels, name);
            }
        }
    }

    /// The selected theme, or `glass` when the name is unknown.
    pub fn active_theme(&self) -> &Theme {
        self.themes
            .get(&self.theme)
            .or_else(|| self.themes.get("glass"))
            // `add_builtin_themes` always inserts "glass", so this cannot fail.
            .expect("built-in glass theme is always present")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConfigError {
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(l) => write!(f, "config.toml line {l}: {}", self.message),
            None => write!(f, "config.toml: {}", self.message),
        }
    }
}

/// Parses config text. Missing keys take defaults; built-in themes are always present.
pub fn parse(text: &str) -> Result<Config, ConfigError> {
    let mut cfg: Config = toml::from_str(text).map_err(|e| ConfigError {
        line: e.span().map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1),
        message: e.message().to_string(),
    })?;
    cfg.add_builtin_themes();
    cfg.add_later_panels();
    // An older file says it with `without_banners`; from here on `delivery` does.
    cfg.notifications.delivery = Some(cfg.notifications.delivery());
    Ok(cfg)
}

/// `<dir of current exe>\data`, created if missing. Never under %APPDATA%,
/// except for the copy from the Store, which has its own folder there.
pub fn data_dir() -> PathBuf {
    // Windows made that one; after an uninstall it must not come back.
    if let Some(dir) = crate::store::folder() {
        return dir;
    }
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("data")));
    let dir = beside.unwrap_or_else(|| PathBuf::from("data"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

/// Holds the live config; a failed reload keeps the last good one.
pub struct ConfigHolder {
    pub current: Config,
}

impl ConfigHolder {
    pub fn reload(&mut self, text: &str) -> Result<(), ConfigError> {
        self.current = parse(text)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_defaults_off_48_all_monitors_not_imported() {
        let t = Config::default().taskbar;
        assert!(!t.enabled && !t.preview);
        assert_eq!((t.monitors, t.edge, t.height, t.pinned.clone()), (BarMonitors::All, BarEdge::Auto, 48.0, None));
    }

    #[test]
    fn an_island_dock_gap_defaults_to_8_and_is_clamped() {
        let island = TaskbarCfg { shape: BarShape::Island, ..TaskbarCfg::default() };
        assert_eq!(island.gap_dip(), 8.0);
        assert_eq!(TaskbarCfg { gap: 99.0, ..island }.gap_dip(), 24.0);
    }

    #[test]
    fn the_dock_hangs_flush_from_its_edge_by_default() {
        let t = TaskbarCfg::default();
        assert_eq!((t.shape, t.gap_dip()), (BarShape::Notch, 0.0));
        assert_eq!(parse("[taskbar]\nshape = \"island\"\n").unwrap().taskbar.shape, BarShape::Island);
    }

    #[test]
    fn the_dock_hides_over_maximised_windows_by_default() {
        assert_eq!(TaskbarCfg::default().hiding(), BarHide::Maximized);
        let hiding = |text: &str| parse(text).unwrap().taskbar.hiding();
        assert_eq!(hiding("[taskbar]\nhide = \"always\"\n"), BarHide::Always);
        assert_eq!(hiding("[taskbar]\nautohide = false\nhide = \"always\"\n"), BarHide::Off);
    }

    #[test]
    fn edge_parses_and_defaults_to_auto() {
        assert_eq!(TaskbarCfg::default().edge, BarEdge::Auto);
        assert_eq!(parse("[taskbar]\nedge = \"left\"\n").unwrap().taskbar.edge, BarEdge::Left);
    }

    #[test]
    fn the_dock_fits_its_apps_until_chosen_otherwise() {
        assert_eq!(TaskbarCfg::default().width, BarWidth::Fit);
        for (text, w) in [("fit", BarWidth::Fit), ("full", BarWidth::Full), ("maximized", BarWidth::Maximized)] {
            assert_eq!(parse(&format!("[taskbar]\nwidth = \"{text}\"\n")).unwrap().taskbar.width, w);
        }
    }

    #[test]
    fn the_keyboard_language_shows_and_start_keeps_the_accent_until_chosen() {
        let t = TaskbarCfg::default();
        assert!(t.language);
        assert_eq!(t.start_logo, StartLogo::Accent);
        let c = parse("[taskbar]\nlanguage = false\nstart_logo = \"windows\"\n").unwrap();
        assert!(!c.taskbar.language);
        assert_eq!(c.taskbar.start_logo, StartLogo::Windows);
    }

    #[test]
    fn the_music_colour_on_the_island_is_off_until_chosen() {
        assert!(!MusicCfg::default().tint);
        assert!(parse("[music]
tint = true
").unwrap().music.tint);
    }

    #[test]
    fn the_docks_speed_and_show_desktop_are_read() {
        let d = TaskbarCfg::default();
        assert_eq!((d.speed, d.desktop), (BarSpeed::Normal, false));
        let c = parse("[taskbar]
speed = \"calm\"
desktop = true
").unwrap();
        assert_eq!((c.taskbar.speed, c.taskbar.desktop), (BarSpeed::Calm, true));
        assert_eq!(parse("[taskbar]
speed = \"quick\"
").unwrap().taskbar.speed, BarSpeed::Quick);
        assert!(BarSpeed::Calm.pace() > BarSpeed::Normal.pace() && BarSpeed::Normal.pace() > BarSpeed::Quick.pace());
        assert_eq!(BarSpeed::Normal.pace(), 1.0);
    }

    #[test]
    fn the_quick_settings_button_takes_the_place_of_a_missing_battery_unless_told() {
        let t = parse("").unwrap().taskbar;
        assert_eq!(t.quick, QuickButton::Auto);
        assert_eq!((QuickButton::Auto.shows(true), QuickButton::Auto.shows(false)), (false, true));
        assert_eq!((QuickButton::Always.shows(true), QuickButton::Never.shows(false)), (true, false));
        let always = parse("[taskbar]\nquick = \"always\"\n").unwrap().taskbar;
        assert_eq!(always.quick, QuickButton::Always);
    }

    #[test]
    fn taskbar_section_parses() {
        let c = parse("[taskbar]\nenabled = true\nmonitors = \"primary\"\ngap = 4\nheight = 100\npinned = ['C:\\x.exe']\n").unwrap();
        assert!(c.taskbar.enabled);
        assert_eq!((c.taskbar.monitors, c.taskbar.gap), (BarMonitors::Primary, 4.0));
        assert_eq!(c.taskbar.height_dip(), 72.0);
        assert_eq!(c.taskbar.pinned, Some(vec!["C:\\x.exe".to_string()]));
    }

    #[test]
    fn the_new_dock_and_island_options_default_to_todays_look() {
        let d = parse("").unwrap();
        assert!(d.taskbar.desktop_line, "Show desktop keeps its line");
        assert!(!d.taskbar.under, "maximised windows stop beside a dock that stays");
        assert!(!d.taskbar.wheel_volume, "the wheel over the dock does nothing");
        assert!(!d.island.music_line, "music shows on the closed island");
        let c = parse("[taskbar]\ndesktop_line = false\nunder = true\nwheel_volume = true\n[island]\nmusic_line = true").unwrap();
        assert!(!c.taskbar.desktop_line && c.taskbar.under && c.taskbar.wheel_volume && c.island.music_line);
    }

    #[test]
    fn only_a_dock_that_stays_and_is_not_floated_over_keeps_room() {
        let room = |toml: &str| parse(toml).unwrap().taskbar.keeps_room();
        assert!(!room(""), "auto-hide gives windows the whole screen");
        assert!(room("[taskbar]\nautohide = false"));
        assert!(!room("[taskbar]\nautohide = false\nunder = true"));
    }

    #[test]
    fn the_battery_opens_the_island_unless_windows_is_chosen() {
        assert_eq!(parse("").unwrap().taskbar.battery, BatteryOpens::Island);
        assert_eq!(parse("[taskbar]\nbattery = \"windows\"").unwrap().taskbar.battery, BatteryOpens::Windows);
    }

    #[test]
    fn the_tray_icon_shows_until_it_is_turned_off() {
        assert!(parse("").unwrap().general.show_tray_icon);
        assert!(!parse("[general]\nshow_tray_icon = false\n").unwrap().general.show_tray_icon);
    }

    #[test]
    fn the_language_follows_windows_unless_chosen() {
        assert_eq!(parse("").unwrap().general.language, "system");
        assert_eq!(parse("[general]\nlanguage = \"pt-BR\"").unwrap().general.language, "pt-BR");
        // A language we don't have isn't an error: it follows Windows.
        let odd = parse("[general]\nlanguage = \"tlh\"").expect("unknown language still loads");
        assert_eq!(crate::i18n::resolve(&odd.general.language, "ja-JP"), crate::i18n::Lang::Ja);
        assert!(parse("[general]\nlanguage = 3").is_err());
    }

    #[test]
    fn empty_text_gives_defaults() {
        let c = parse("").unwrap();
        assert_eq!(c.panels, PANELS);
        assert_eq!(c.theme, "glass");
        assert!(!c.music.lyrics);
        assert_eq!(c.clipboard.max_items, 200);
        assert_eq!(c.island.collapsed_w, 200.0);
        assert_eq!(c.island.shape, Shape::Hanging);
    }

    #[test]
    fn new_tabs_join_an_older_list_once() {
        let panels = |text: &str| parse(text).unwrap().panels;
        assert_eq!(panels("panels = [\"controls\", \"calendar\", \"clipboard\"]"), ["controls", "calendar", "notes", "shelf", "screentime", "clipboard"]);
        assert_eq!(panels("panels = [\"music\", \"tools\"]"), ["music", "notes", "tools", "shelf", "screentime"]);
        assert_eq!(panels("panels = [\"music\", \"tools\"]\npanels_version = 1"), ["music", "tools"]);
    }

    #[test]
    fn user_theme_overrides_builtin_and_builtins_remain() {
        let c = parse("[themes.black]\nbackdrop=\"solid\"\ntint=\"#101010\"").unwrap();
        assert_eq!(c.themes["black"].tint, Rgba(0x10, 0x10, 0x10, 0xFF));
        assert!(c.themes.contains_key("glass"));
    }

    #[test]
    fn themes_are_listed_built_in_ones_first() {
        let c = parse("[themes.aqua]\ntint=\"#101010\"").unwrap();
        let names = c.theme_names();
        assert_eq!((names[0], names[1], *names.last().unwrap()), ("wallpaper", "glass", "aqua"));
        assert_eq!(names.len(), c.themes.len());
        assert_eq!(parse("theme = \"ocean\"").unwrap().active_theme().accent, Rgba(0x66, 0xCC, 0xFF, 0xFF));
    }

    #[test]
    fn unknown_key_is_error_with_line() {
        let e = parse("theme = \"glass\"\ntheem = \"x\"").unwrap_err();
        assert_eq!(e.line, Some(2));
    }

    #[test]
    fn bad_color_is_error() {
        assert!(parse("[themes.x]\ntint=\"blue\"").is_err());
    }

    #[test]
    fn reload_keeps_last_good_on_error() {
        let mut h = ConfigHolder { current: parse("theme=\"black\"").unwrap() };
        assert!(h.reload("theme = ").is_err());
        assert_eq!(h.current.theme, "black");
    }

    #[test]
    fn island_defaults_include_hover_dwell_and_slim_dodge() {
        let i = parse("").unwrap().island;
        assert_eq!(i.hover_delay_ms, 250);
        assert_eq!(i.dodge, Dodge::Slim);
        assert_eq!((i.slim_w, i.slim_h), (120.0, 6.0));
        assert_eq!(parse("[island]
dodge = \"off\"").unwrap().island.dodge, Dodge::Off);
    }

    #[test]
    fn parse_accepts_utf8_bom_from_editors() {
        assert_eq!(parse("\u{FEFF}theme = \"black\"").unwrap().theme, "black");
    }

    #[test]
    fn unknown_theme_name_falls_back_to_glass() {
        let c = parse("theme=\"nope\"").unwrap();
        assert_eq!(c.active_theme().backdrop, Backdrop::Glass);
    }

    #[test]
    fn an_older_config_keeps_working_and_its_banner_switch_becomes_island_only() {
        // Written by 1.2.8: none of the new keys.
        let old = parse("theme = \"black\"\n[notifications]\nwithout_banners = true\nmuted_apps = [\"Mail\"]\n").unwrap();
        assert_eq!(old.notifications.delivery(), Delivery::Island);
        assert_eq!(old.notifications.muted_apps, ["Mail"]);
        assert_eq!(parse("").unwrap().notifications.delivery(), Delivery::Mirror, "as before: both");
        // The new key wins once it is written.
        let c = parse("[notifications]\nwithout_banners = true\ndelivery = \"windows\"\n").unwrap();
        assert_eq!(c.notifications.delivery(), Delivery::Windows);
    }

    #[test]
    fn notifications_stay_about_five_seconds_and_never_flash_by() {
        let n = parse("").unwrap().notifications;
        assert_eq!(n.popup_ms(), 5000);
        assert_eq!(parse("[notifications]\npopup_ms = 100").unwrap().notifications.popup_ms(), 2000);
        assert_eq!(parse("[notifications]\npopup_ms = 99999").unwrap().notifications.popup_ms(), 15_000);
        assert_eq!(n.preview, PreviewText::Full);
        assert_eq!(parse("[notifications]\npreview = \"hidden\"").unwrap().notifications.preview, PreviewText::Hidden);
    }

    #[test]
    fn battery_and_call_news_default_on_and_can_be_turned_off() {
        let c = parse("").unwrap();
        assert!(c.battery.charger && c.battery.full && !c.battery.at_80);
        assert_eq!((c.battery.low, c.battery.critical), (20, 10));
        assert!(c.calls.enabled && c.calls.phone_link && c.calls.windows_lines);
        let off = parse("[battery]\ncharger = false\nlow = 0\n[calls]\nenabled = false\n").unwrap();
        assert!(!off.battery.charger && off.battery.low == 0 && !off.calls.enabled);
        assert!(c.popups.usb && c.popups.network && c.popups.displays && c.popups.audio_output && c.popups.screenshots);
    }

    #[test]
    fn the_island_sits_in_the_middle_at_normal_speed_until_moved() {
        let i = parse("").unwrap().island;
        assert_eq!((i.position, i.speed), (Position::Center, BarSpeed::Normal));
        let c = parse("[island]\nposition = \"right\"\nside_offset = 40\nspeed = \"quick\"").unwrap();
        assert_eq!((c.island.position, c.island.side_offset, c.island.speed), (Position::Right, 40.0, BarSpeed::Quick));
    }

    #[test]
    fn a_theme_written_before_borders_and_gradients_still_reads() {
        let c = parse("[themes.mine]\nbackdrop = \"solid\"\ntint = \"#202020\"\naccent = \"#FF0000\"").unwrap();
        let t = &c.themes["mine"];
        assert_eq!((t.border.3, t.gradient, t.opacity()), (0, None, 1.0));
        assert_eq!(t.border_px(2.0), 0.0, "no line without a colour");
        let g = parse("[themes.g]\ngradient = \"#000000\"\nborder = \"#FFFFFF40\"\nborder_width = 9\nopacity = 0.1").unwrap();
        let t = &g.themes["g"];
        assert_eq!(t.gradient, Some(Rgba(0, 0, 0, 0xFF)));
        assert_eq!((t.border_px(1.0), t.opacity()), (4.0, 0.3), "kept within bounds");
    }

    #[test]
    fn the_requested_presets_are_there_with_their_colours() {
        let c = parse("").unwrap();
        for name in ["black", "midnight", "graphite", "ocean-blue", "emerald", "lavender", "crimson", "frosted", "liquid", "wallpaper"] {
            assert!(c.themes.contains_key(name), "{name}");
            assert!(is_builtin_theme(name));
        }
        assert_eq!(c.themes["black"].tint, Rgba(0, 0, 0, 0xFF));
        assert_eq!(c.themes["midnight"].tint, Rgba(0x10, 0x10, 0x14, 0xFF));
        assert_eq!(c.themes["graphite"].tint, Rgba(0x24, 0x24, 0x28, 0xFF));
        assert_eq!(c.themes["ocean-blue"].tint, Rgba(0x00, 0x7A, 0xFF, 0xFF));
        assert_eq!(c.themes["emerald"].tint, Rgba(0x10, 0xB9, 0x81, 0xFF));
        assert_eq!(c.themes["lavender"].tint, Rgba(0x8B, 0x5C, 0xF6, 0xFF));
        assert_eq!(c.themes["crimson"].tint, Rgba(0xE1, 0x1D, 0x48, 0xFF));
        assert!(!is_builtin_theme("mine"));
    }

    #[test]
    fn coloured_themes_keep_their_text_readable() {
        let c = parse("").unwrap();
        for name in ["black", "midnight", "ocean-blue", "emerald", "lavender", "crimson"] {
            let t = &c.themes[name];
            assert!(contrast(t.text, t.tint) >= 4.0, "{name}: {}", contrast(t.text, t.tint));
        }
        assert_eq!(readable_on(Rgba(0x10, 0xB9, 0x81, 0xFF)), INK, "dark text on emerald");
        assert_eq!(readable_on(Rgba(0, 0, 0, 0xFF)), WHITE);
    }

    #[test]
    fn colours_are_read_as_people_paste_them() {
        assert_eq!(Rgba::parse_loose("#0A84FF"), Some(Rgba(0x0A, 0x84, 0xFF, 0xFF)));
        assert_eq!(Rgba::parse_loose("0a84ff"), Some(Rgba(0x0A, 0x84, 0xFF, 0xFF)));
        assert_eq!(Rgba::parse_loose("#fff"), Some(Rgba(0xFF, 0xFF, 0xFF, 0xFF)));
        assert_eq!(Rgba::parse_loose("rgb(16, 185, 129)"), Some(Rgba(16, 185, 129, 0xFF)));
        assert_eq!(Rgba::parse_loose(" 1,2,3 "), Some(Rgba(1, 2, 3, 0xFF)));
        assert_eq!(Rgba::parse_loose("blue"), None);
        assert_eq!(Rgba(0x10, 0xB9, 0x81, 0xFF).hex(), "#10B981");
        assert_eq!(Rgba(1, 2, 3, 4).hex(), "#01020304");
    }
}
