//! Settings › Appearance › Colours: changing the island's look. Built-in
//! themes are never changed: the first change copies the one in use to a
//! theme of the person's own ("custom"), which is then changed and chosen.
//! Every change is one write of that theme's keys, applied at once.

use super::widgets::{self, INSET, Pointer, R_CONTROL, WHITE, faint};
use crate::config::{Backdrop, Config, Rgba, Theme, is_builtin_theme};
use crate::i18n::{tr, trf};
use crate::layout::RectF;
use crate::ui::painter::{Painter, TextStyle};

/// The name of the copy a built-in theme becomes when it is changed.
pub const CUSTOM: &str = "custom";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Tint,
    Text,
    Accent,
    Icon,
    Border,
    Gradient,
}

impl Part {
    pub const ALL: [Part; 6] = [Part::Tint, Part::Text, Part::Accent, Part::Icon, Part::Border, Part::Gradient];

    fn label(self) -> &'static str {
        match self {
            Part::Tint => tr("Island"),
            Part::Text => tr("Text"),
            Part::Accent => tr("Accent"),
            Part::Icon => tr("Icons"),
            Part::Border => tr("Border"),
            Part::Gradient => tr("Gradient to"),
        }
    }

    /// The colour now; none for an optional one that is off.
    pub fn get(self, t: &Theme) -> Option<Rgba> {
        match self {
            Part::Tint => Some(t.tint),
            Part::Text => Some(t.text),
            Part::Accent => Some(t.accent),
            Part::Icon => t.icon,
            Part::Border => (t.border.3 > 0).then_some(t.border),
            Part::Gradient => t.gradient,
        }
    }

    /// Whether it can be switched off (the icons then follow the text).
    fn optional(self) -> bool {
        matches!(self, Part::Icon | Part::Border | Part::Gradient)
    }
}

/// Settings with a − and a + button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    /// How much of the desktop shows through the island's tint.
    SeeThrough,
    Opacity,
    BorderWidth,
    GradientAngle,
}

impl Knob {
    pub const ALL: [Knob; 4] = [Knob::SeeThrough, Knob::Opacity, Knob::BorderWidth, Knob::GradientAngle];

    fn label(self) -> &'static str {
        match self {
            Knob::SeeThrough => tr("See-through"),
            Knob::Opacity => tr("Opacity"),
            Knob::BorderWidth => tr("Border width"),
            Knob::GradientAngle => tr("Gradient angle"),
        }
    }

    pub fn value_text(self, t: &Theme) -> String {
        match self {
            Knob::SeeThrough => format!("{}%", see_through(t)),
            Knob::Opacity => format!("{}%", (t.opacity() * 100.0).round() as i32),
            Knob::BorderWidth => format!("{:.1}", t.border_width.clamp(0.0, 4.0)),
            Knob::GradientAngle => format!("{}°", t.gradient_angle.rem_euclid(360.0).round() as i32),
        }
    }
}

/// How see-through the tint is, in percent (its alpha turned around).
pub fn see_through(t: &Theme) -> i32 {
    100 - (f32::from(t.tint.3) * 100.0 / 255.0).round() as i32
}

#[derive(Clone, Debug, PartialEq)]
pub enum EditHit {
    Pick(Part, Rgba),
    /// A colour from the clipboard: "#1E90FF", "30,144,255", "rgb(…)".
    Paste(Part),
    Off(Part),
    Step(Knob, i32),
    Backdrop(Backdrop),
    /// The theme in use as text on the clipboard, to share or keep.
    Export,
    /// A theme from the clipboard, in the form Export writes.
    Import,
    /// The theme in use, under the name on the clipboard.
    Rename,
    /// The person's own theme in use goes; the glass comes back.
    Delete,
    /// A built-in theme changed by hand in config.toml as it came.
    Restore,
}

/// Colours to pick from with one click.
pub const PALETTE: [Rgba; 12] = [
    Rgba(0x00, 0x00, 0x00, 0xFF),
    Rgba(0x10, 0x10, 0x14, 0xFF),
    Rgba(0x24, 0x24, 0x28, 0xFF),
    Rgba(0xFF, 0xFF, 0xFF, 0xFF),
    Rgba(0x00, 0x7A, 0xFF, 0xFF),
    Rgba(0x2B, 0xE4, 0xEA, 0xFF),
    Rgba(0x10, 0xB9, 0x81, 0xFF),
    Rgba(0x8B, 0x5C, 0xF6, 0xFF),
    Rgba(0xE1, 0x1D, 0x48, 0xFF),
    Rgba(0xFF, 0x9F, 0x0A, 0xFF),
    Rgba(0xFF, 0xD6, 0x0A, 0xFF),
    Rgba(0xF2, 0xF2, 0xF7, 0xFF),
];

/// `t` with `part` in colour `c`. The tint keeps how see-through it was, a
/// new border shows, and other colours are solid.
pub fn with_colour(t: &Theme, part: Part, c: Rgba) -> Theme {
    let mut t = t.clone();
    let solid = Rgba(c.0, c.1, c.2, 0xFF);
    match part {
        Part::Tint => t.tint = Rgba(c.0, c.1, c.2, if c.3 == 0xFF { t.tint.3 } else { c.3 }),
        Part::Text => {
            t.text = solid;
            t.subtext = Rgba(c.0, c.1, c.2, 0x99);
        }
        Part::Accent => t.accent = solid,
        Part::Icon => t.icon = Some(solid),
        Part::Border => t.border = Rgba(c.0, c.1, c.2, if t.border.3 > 0 { t.border.3 } else { 0x66 }),
        Part::Gradient => t.gradient = Some(Rgba(c.0, c.1, c.2, if c.3 == 0xFF { t.tint.3 } else { c.3 })),
    }
    t
}

pub fn without(t: &Theme, part: Part) -> Theme {
    let mut t = t.clone();
    match part {
        Part::Icon => t.icon = None,
        Part::Border => t.border = Rgba(0, 0, 0, 0),
        Part::Gradient => t.gradient = None,
        _ => {}
    }
    t
}

/// `t` with `knob` moved `steps` steps, kept within its bounds.
pub fn stepped(t: &Theme, knob: Knob, steps: i32) -> Theme {
    let mut t = t.clone();
    let s = steps as f32;
    match knob {
        Knob::SeeThrough => {
            let pct = (see_through(&t) + 10 * steps).clamp(0, 90);
            t.tint.3 = ((100 - pct) as f32 * 255.0 / 100.0).round() as u8;
        }
        Knob::Opacity => t.opacity = (((t.opacity() + 0.05 * s) * 100.0).round() / 100.0).clamp(0.3, 1.0),
        Knob::BorderWidth => t.border_width = (t.border_width.clamp(0.0, 4.0) + 0.5 * s).clamp(0.0, 4.0),
        Knob::GradientAngle => t.gradient_angle = (t.gradient_angle + 15.0 * s).rem_euclid(360.0),
    }
    t
}

/// A theme's keys as TOML values, all of them, so the theme reads the same
/// whatever the defaults later become.
pub fn theme_keys(t: &Theme) -> Vec<(&'static str, String)> {
    let q = |c: Rgba| format!("\"{}\"", c.hex());
    let mut out = vec![
        ("backdrop", if t.backdrop == Backdrop::Solid { "\"solid\"" } else { "\"glass\"" }.to_string()),
        ("tint", q(t.tint)),
        ("text", q(t.text)),
        ("subtext", q(t.subtext)),
        ("accent", q(t.accent)),
        ("border", q(t.border)),
        ("border_width", format!("{:.1}", t.border_width.clamp(0.0, 4.0))),
        ("gradient_angle", format!("{:.1}", t.gradient_angle)),
        ("opacity", format!("{:.2}", t.opacity())),
    ];
    if let Some(c) = t.icon {
        out.push(("icon", q(c)));
    }
    if let Some(c) = t.gradient {
        out.push(("gradient", q(c)));
    }
    out
}

/// The theme as a block of TOML: the form Export writes and Import reads.
pub fn export_text(name: &str, t: &Theme) -> String {
    let mut s = format!("[themes.{name}]\n");
    for (k, v) in theme_keys(t) {
        s.push_str(&format!("{k} = {v}\n"));
    }
    s
}

/// A theme name people can type in config.toml: lower case, a-z, 0-9, - and _.
pub fn clean_name(s: &str) -> Option<String> {
    let out: String = s
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c.to_ascii_lowercase() })
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    let out = out.trim_matches('-').to_string();
    (!out.is_empty()).then_some(out)
}

/// `base`, or `base-2`, `base-3`... whichever no theme has yet.
pub fn free_name(cfg: &Config, base: &str) -> String {
    let taken = |n: &str| cfg.themes.contains_key(n) || is_builtin_theme(n);
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base}-{i}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
}

/// Reads a theme someone exported: its name (made free if taken) and theme.
pub fn import(cfg: &Config, text: &str) -> Option<(String, Theme)> {
    let parsed = crate::config::parse(text).ok()?;
    let header = text.lines().map(str::trim).find_map(|l| l.strip_prefix("[themes.")?.strip_suffix(']'))?;
    let name = header.trim_matches('"');
    let theme = parsed.themes.get(name)?.clone();
    let wanted = clean_name(name)?;
    Some((free_name(cfg, &wanted), theme))
}

/// The theme a change goes to: the one in use if it is the person's own,
/// else a new copy of the built-in one (and its name).
pub fn target(cfg: &Config) -> (String, bool) {
    if is_builtin_theme(&cfg.theme) || !cfg.themes.contains_key(&cfg.theme) { (free_name(cfg, CUSTOM), true) } else { (cfg.theme.clone(), false) }
}

/// A built-in theme someone changed in config.toml, so Restore has a use.
pub fn restorable(cfg: &Config) -> bool {
    // The wallpaper theme follows the wallpaper by itself.
    cfg.theme != crate::config::WALLPAPER_THEME && crate::config::builtin_theme(&cfg.theme).is_some_and(|b| cfg.themes.get(&cfg.theme) != Some(&b))
}

// ----------------------------------------------------------------- drawing

const LINE_H: f32 = 34.0;
const SW: f32 = 20.0;
const SW_STEP: f32 = 26.0;
const LABEL_W: f32 = 110.0;
const HEX_W: f32 = 96.0;

pub fn height(w: f32) -> f32 {
    56.0 + (Part::ALL.len() + Knob::ALL.len() + 1) as f32 * LINE_H + 8.0 + buttons_rows(w) as f32 * 40.0 + 30.0
}

fn buttons_rows(w: f32) -> usize {
    if w < 620.0 { 2 } else { 1 }
}

fn label(p: &mut Painter, x: f32, cy: f32, s: &str) {
    let st = TextStyle { size: 12.5, color: faint(0xD0), ..TextStyle::default() };
    p.text(s, RectF { x, y: cy - 9.0, w: LABEL_W - 8.0, h: 18.0 }, &st);
}

fn small_button(p: &mut Painter, ptr: &Pointer, r: RectF, s: &str) {
    let look = ptr.look(r);
    p.round_rect(r, R_CONTROL, widgets::lit(0x10, look));
    p.round_rect_stroke(r, R_CONTROL, 1.0, faint(0x18));
    let st = TextStyle { size: 12.0, weight: 600, color: WHITE, align: crate::ui::painter::Align::Center, ..TextStyle::default() };
    p.text(s, r, &st);
}

/// The editor: a line per colour, the knobs, glass or solid, and the theme's
/// buttons. `t` is the theme in use.
pub fn draw(p: &mut Painter, ptr: &Pointer, r: RectF, cfg: &Config, said: Option<&str>, hits: &mut Vec<(RectF, EditHit)>) {
    let t = cfg.active_theme();
    let x0 = r.x + INSET;
    let mut cy = r.y + 56.0 + LINE_H / 2.0;
    let mono = TextStyle { size: 12.0, color: faint(0xC8), mono: true, ..TextStyle::default() };
    let room = r.x + r.w - INSET;
    for part in Part::ALL {
        label(p, x0, cy, part.label());
        let mut x = x0 + LABEL_W;
        let now = part.get(t);
        let swatch = RectF { x, y: cy - SW / 2.0, w: SW, h: SW };
        match now {
            Some(c) => {
                p.round_rect(swatch, 5.0, Rgba(c.0, c.1, c.2, 0xFF));
                p.round_rect_stroke(swatch, 5.0, 1.0, faint(0x40));
            }
            None => p.round_rect_stroke(swatch, 5.0, 1.0, faint(0x40)),
        }
        let words = now.map_or_else(|| tr("Off").to_string(), Rgba::hex);
        p.text(&words, RectF { x: x + SW + 8.0, y: cy - 9.0, w: HEX_W - SW - 8.0, h: 18.0 }, &mono);
        x += HEX_W + 6.0;
        // As many palette colours as fit before the buttons.
        let buttons_w = if part.optional() { 2.0 * 62.0 + 6.0 } else { 62.0 };
        let fit = (((room - buttons_w - 8.0 - x) / SW_STEP).floor().max(0.0) as usize).min(PALETTE.len());
        for c in PALETTE.iter().take(fit) {
            let s = RectF { x, y: cy - SW / 2.0, w: SW, h: SW };
            if ptr.look(s) != widgets::Look::Idle {
                p.round_rect_stroke(RectF { x: s.x - 2.5, y: s.y - 2.5, w: s.w + 5.0, h: s.h + 5.0 }, 7.0, 1.5, faint(0x90));
            }
            p.round_rect(s, 5.0, *c);
            p.round_rect_stroke(s, 5.0, 1.0, faint(0x26));
            hits.push((s, EditHit::Pick(part, *c)));
            x += SW_STEP;
        }
        let mut bx = room - buttons_w;
        let paste = RectF { x: bx, y: cy - 13.0, w: 62.0, h: 26.0 };
        small_button(p, ptr, paste, tr("Paste"));
        hits.push((paste, EditHit::Paste(part)));
        bx += 68.0;
        if part.optional() {
            let off = RectF { x: bx, y: cy - 13.0, w: 62.0, h: 26.0 };
            small_button(p, ptr, off, tr("Off"));
            hits.push((off, EditHit::Off(part)));
        }
        cy += LINE_H;
    }
    for knob in Knob::ALL {
        label(p, x0, cy, knob.label());
        let minus = RectF { x: x0 + LABEL_W, y: cy - 13.0, w: 30.0, h: 26.0 };
        small_button(p, ptr, minus, "−");
        hits.push((minus, EditHit::Step(knob, -1)));
        let st = TextStyle { size: 12.5, color: WHITE, align: crate::ui::painter::Align::Center, ..TextStyle::default() };
        p.text(&knob.value_text(t), RectF { x: minus.x + 34.0, y: cy - 9.0, w: 56.0, h: 18.0 }, &st);
        let plus = RectF { x: minus.x + 94.0, ..minus };
        small_button(p, ptr, plus, "+");
        hits.push((plus, EditHit::Step(knob, 1)));
        cy += LINE_H;
    }
    label(p, x0, cy, tr("Background"));
    let labels = [tr("Glass (blur)"), tr("Solid")];
    let chosen = Some(usize::from(t.backdrop == Backdrop::Solid));
    let segs = widgets::segments(p, ptr, x0 + LABEL_W, cy, &labels, chosen);
    for (s, b) in segs.into_iter().zip([Backdrop::Glass, Backdrop::Solid]) {
        hits.push((s, EditHit::Backdrop(b)));
    }
    cy += LINE_H / 2.0 + 10.0;
    let mut row: Vec<(&str, EditHit)> = vec![(tr("Export"), EditHit::Export), (tr("Import"), EditHit::Import)];
    let own = !is_builtin_theme(&cfg.theme) && cfg.themes.contains_key(&cfg.theme);
    if own {
        row.push((tr("Rename to the copied name"), EditHit::Rename));
        row.push((tr("Delete"), EditHit::Delete));
    }
    if restorable(cfg) {
        row.push((tr("Restore original"), EditHit::Restore));
    }
    let mut x = x0;
    let mut y = cy;
    for (label, hit) in row {
        let w = p.text_width(label, &TextStyle { size: 12.0, weight: 600, ..TextStyle::default() }).ceil() + 32.0;
        if x + w > room {
            x = x0;
            y += 40.0;
        }
        let b = widgets::button(p, ptr, x, y, label);
        hits.push((b, hit));
        x += b.w + 10.0;
    }
    let note = match said {
        Some(s) => s.to_string(),
        None if own => trf("Changes go to your theme \"{}\"", &[&cfg.theme]),
        None => tr("Changes go to a copy of this theme, \"custom\"").to_string(),
    };
    let st = TextStyle { size: 11.5, color: faint(0x88), ..TextStyle::default() };
    p.text(&note, RectF { x: x0, y: y + 38.0, w: r.w - 2.0 * INSET, h: 18.0 }, &st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_in_theme_is_never_changed_but_copied_first() {
        let cfg = Config::default();
        assert_eq!(target(&cfg), ("custom".to_string(), true));
        let mine = crate::config::parse("theme = \"custom\"\n[themes.custom]\ntint = \"#101010\"").unwrap();
        assert_eq!(target(&mine), ("custom".to_string(), false));
        let again = crate::config::parse("theme = \"black\"\n[themes.custom]\ntint = \"#101010\"").unwrap();
        assert_eq!(target(&again).0, "custom-2", "another copy, the first one kept");
    }

    #[test]
    fn a_colour_keeps_how_see_through_the_island_is() {
        let t = Theme::default();
        let blue = with_colour(&t, Part::Tint, Rgba(0, 0x7A, 0xFF, 0xFF));
        assert_eq!(blue.tint, Rgba(0, 0x7A, 0xFF, t.tint.3));
        let border = with_colour(&t, Part::Border, Rgba(0xFF, 0xFF, 0xFF, 0xFF));
        assert!(border.border.3 > 0, "a picked border shows");
        assert_eq!(without(&border, Part::Border).border.3, 0);
        let text = with_colour(&t, Part::Text, Rgba(0x10, 0x10, 0x10, 0xFF));
        assert_eq!(text.subtext, Rgba(0x10, 0x10, 0x10, 0x99), "the dimmer text follows");
    }

    #[test]
    fn knobs_stay_within_their_bounds() {
        let t = Theme::default();
        let clear = stepped(&t, Knob::SeeThrough, 99);
        assert_eq!(see_through(&clear), 90, "never invisible");
        assert_eq!(stepped(&t, Knob::Opacity, -99).opacity(), 0.3);
        assert_eq!(stepped(&t, Knob::BorderWidth, 99).border_width, 4.0);
        assert_eq!(stepped(&t, Knob::GradientAngle, -1).gradient_angle, 75.0);
        assert_eq!(stepped(&t, Knob::GradientAngle, 20).gradient_angle, 30.0, "around the circle");
    }

    #[test]
    fn an_exported_theme_imports_as_it_was() {
        let t = with_colour(&stepped(&Theme::default(), Knob::Opacity, -2), Part::Gradient, Rgba(0x8B, 0x5C, 0xF6, 0xFF));
        let text = export_text("night", &t);
        let cfg = Config::default();
        let (name, back) = import(&cfg, &text).expect("reads");
        assert_eq!(name, "night");
        assert_eq!(back, t);
        // Writing the keys gives a config that loads to the same theme.
        let mut file = String::new();
        for (k, v) in theme_keys(&t) {
            file = crate::settings::edit::set_value(&file, "themes.night", k, &v);
        }
        assert_eq!(crate::config::parse(&file).unwrap().themes["night"], t);
    }

    #[test]
    fn an_import_never_overwrites_a_theme() {
        let text = export_text("black", &Theme::default());
        assert_eq!(import(&Config::default(), &text).unwrap().0, "black-2");
        assert!(import(&Config::default(), "not a theme").is_none());
    }

    #[test]
    fn names_are_kept_to_what_config_toml_takes() {
        assert_eq!(clean_name("  My Night Theme! ").as_deref(), Some("my-night-theme"));
        assert_eq!(clean_name("***"), None);
    }
}
