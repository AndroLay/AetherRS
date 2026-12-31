//! Settings as a pop-up in the middle of the window: navigation on the left, cards on the right. Controls register
//! `Hit::Ctl(id)`, the navigation `Hit::Nav(i)`. Values come from the active `Config`; every change is written to
//! notepad.ini through `config::set` and loaded again.

use windows::Win32::Graphics::Gdi::HFONT;

use crate::notepad::app::{App, Next};
use crate::notepad::config::{self, Config, ThemeKind};
use crate::notepad::gfx::{px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};
use crate::notepad::win;

pub const CTL_THEME: u8 = 1;
/// Dropdown of color presets (fills the Custom mode).
pub const CTL_PRESET: u8 = 2;
/// The five accent swatches use the ids `CTL_ACCENT0 + i`.
pub const CTL_ACCENT0: u8 = 10;
pub const CTL_FONT: u8 = 20;
pub const CTL_SIZE_DN: u8 = 21;
pub const CTL_SIZE_UP: u8 = 22;
pub const CTL_PAD: u8 = 23;
pub const CTL_SPLIT: u8 = 24;
pub const CTL_OPEN: u8 = 25;
pub const CTL_AUTOSAVE: u8 = 26;
pub const CTL_WRAP: u8 = 27;
pub const CTL_NUMBERS: u8 = 28;

/// Labels of the navigation, in the order of `App.nav`.
pub const NAV: [&str; 5] = ["Appearance", "Editor", "Preview", "Shortcuts", "Config File"];
const ACCENTS: [u32; 5] = [0x4CA3FF, 0xA78BFA, 0x34D399, 0xFB923C, 0xF472B6];
/// Color presets for the Custom mode: (name, ed_bg, ed_fg, pv_bg, pv_fg, accent).
const PRESETS: &[(&str, u32, u32, u32, u32, u32)] = &[
    ("Obsidian Dark", 0x1E1E22, 0xDDDDE3, 0x1E1E22, 0xDDDDE3, 0x7C6AF7),
    ("Nord Frost", 0x2E3440, 0xECEFF4, 0x2E3440, 0xE5E9F0, 0x88C0D0),
    ("Paper Light", 0xFBF8F1, 0x2B2B2B, 0xF7F3E8, 0x2B2B2B, 0x2F6FB0),
    ("Solarized Dark", 0x002B36, 0x93A1A1, 0x002B36, 0x93A1A1, 0x268BD2),
    ("Dracula", 0x282A36, 0xF8F8F2, 0x282A36, 0xF8F8F2, 0xBD93F9),
    ("Gruvbox Dark", 0x282828, 0xEBDBB2, 0x282828, 0xEBDBB2, 0xD79921),
    ("Tokyo Night", 0x1A1B26, 0xC0CAF5, 0x1A1B26, 0xC0CAF5, 0x7AA2F7),
    ("Rose Pine Dawn", 0xFAF4ED, 0x575279, 0xFFFAF3, 0x575279, 0xB4637A),
    ("Catppuccin Latte", 0xEFF1F5, 0x4C4F69, 0xEFF1F5, 0x4C4F69, 0x8839EF),
    ("Catppuccin Frappé", 0x303446, 0xC6D0F5, 0x303446, 0xC6D0F5, 0xCA9EE6),
    ("Catppuccin Macchiato", 0x24273A, 0xCAD3F5, 0x24273A, 0xCAD3F5, 0xC6A0F6),
    ("Catppuccin Mocha", 0x1E1E2E, 0xCDD6F4, 0x1E1E2E, 0xCDD6F4, 0xCBA6F7),
    ("One Dark", 0x282C34, 0xABB2BF, 0x282C34, 0xABB2BF, 0x61AFEF),
    ("Monokai", 0x272822, 0xF8F8F2, 0x272822, 0xF8F8F2, 0xA6E22E),
    ("GitHub Dark", 0x0D1117, 0xC9D1D9, 0x0D1117, 0xC9D1D9, 0x58A6FF),
    ("GitHub Light", 0xFFFFFF, 0x24292F, 0xFFFFFF, 0x24292F, 0x0969DA),
    ("Solarized Light", 0xFDF6E3, 0x657B83, 0xFDF6E3, 0x657B83, 0x268BD2),
    ("Gruvbox Light", 0xFBF1C7, 0x3C3836, 0xFBF1C7, 0x3C3836, 0xB57614),
    ("Rose Pine", 0x191724, 0xE0DEF4, 0x191724, 0xE0DEF4, 0xC4A7E7),
    ("Rose Pine Moon", 0x232136, 0xE0DEF4, 0x232136, 0xE0DEF4, 0xC4A7E7),
    ("Ayu Dark", 0x0B0E14, 0xBFBDB6, 0x0B0E14, 0xBFBDB6, 0xE6B450),
    ("Ayu Light", 0xFAFAFA, 0x5C6166, 0xFAFAFA, 0x5C6166, 0xFF9940),
    ("Everforest Dark", 0x2D353B, 0xD3C6AA, 0x2D353B, 0xD3C6AA, 0xA7C080),
    ("Kanagawa", 0x1F1F28, 0xDCD7BA, 0x1F1F28, 0xDCD7BA, 0x7E9CD8),
    ("Night Owl", 0x011627, 0xD6DEEB, 0x011627, 0xD6DEEB, 0x82AAFF),
];

/// Theme families in Settings: name and preset indices (in the order of the variants).
const FAMILIES: &[(&str, &[usize])] = &[
    ("Catppuccin", &[11, 10, 9, 8]),
    ("Rose Pine", &[18, 19, 7]),
    ("Solarized", &[3, 16]),
    ("Gruvbox", &[5, 17]),
    ("GitHub", &[14, 15]),
    ("Ayu", &[20, 21]),
    ("Obsidian Dark", &[0]),
    ("Nord Frost", &[1]),
    ("Paper Light", &[2]),
    ("Dracula", &[4]),
    ("Tokyo Night", &[6]),
    ("One Dark", &[12]),
    ("Monokai", &[13]),
    ("Everforest Dark", &[22]),
    ("Kanagawa", &[23]),
    ("Night Owl", &[24]),
];

/// Themes that are not color presets: like AetherRS, Dark Mica, Light Mica.
const FIXED: usize = 3;
const FAMILY_SLOTS: usize = FIXED + FAMILIES.len();

/// The name of slot `s`.
fn slot_name(s: usize) -> &'static str {
    match s {
        0 => "Like AetherRS",
        1 => "Dark Mica",
        2 => "Light Mica",
        _ => FAMILIES[s - FIXED].0,
    }
}

/// Number of variants in slot `s`. Dark Mica and Light Mica only have one.
fn slot_variants(s: usize) -> usize {
    if s < FIXED {
        1
    } else {
        FAMILIES[s - FIXED].1.len()
    }
}

/// The theme choice (as in `choice_label`) for slot `s` and variant `v`.
fn slot_choice(s: usize, v: usize) -> usize {
    if s < FIXED {
        s
    } else {
        FIXED + FAMILIES[s - FIXED].1[v.min(slot_variants(s) - 1)]
    }
}

/// Slot and variant of theme choice `i`.
fn choice_slot(i: usize) -> (usize, usize) {
    if i < FIXED {
        return (i, 0);
    }
    FAMILIES
        .iter()
        .enumerate()
        .find_map(|(f, (_, m))| m.iter().position(|&k| k == i - FIXED).map(|v| (f + FIXED, v)))
        .unwrap_or((0, 0))
}

/// Name of variant `v` in slot `s` without the family, e.g. "Mocha" from "Catppuccin Mocha".
fn variant_name(s: usize, v: usize) -> &'static str {
    if s < FIXED {
        return slot_name(s);
    }
    let full = PRESETS[slot_choice(s, v) - FIXED].0;
    full.strip_prefix(slot_name(s)).map(str::trim).filter(|x| !x.is_empty()).unwrap_or(full)
}

/// Number of choices in the theme picker: Dark, Light, then every preset.
pub const CHOICES: usize = FIXED + PRESETS.len();

/// Name and description of theme choice `i` (0 Dark, 1 Light, the rest are Custom presets).
pub fn choice_label(i: usize) -> (String, String) {
    match i {
        0 => ("Like AetherRS".into(), "light or dark, your accent color".into()),
        1 => ("Dark Mica".into(), "dark".into()),
        2 => ("Light Mica".into(), "light".into()),
        _ => {
            let p = PRESETS[i - FIXED];
            let tone = if is_dark(p.1) { "dark" } else { "light" };
            (p.0.into(), format!("{tone} · custom"))
        }
    }
}

/// A background counts as dark when its luminance (weights 299/587/114) is <= 128.
fn is_dark(c: u32) -> bool {
    let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    (r * 299 + g * 587 + b * 114) / 1000 <= 128
}

/// Uses preset `k` (index into PRESETS) as the Custom theme and writes it to the file.
pub fn write_preset(app: &mut App, k: usize) {
    // Take the values first; set_cfg loads the Config again.
    let (_, ed_bg, ed_fg, pv_bg, pv_fg, accent) = PRESETS[k];
    app.set_cfg("ui", "theme", config::theme_key(ThemeKind::Custom));
    app.set_cfg("editor", "background", &config::hex(ed_bg));
    app.set_cfg("editor", "foreground", &config::hex(ed_fg));
    app.set_cfg("preview", "background", &config::hex(pv_bg));
    app.set_cfg("preview", "foreground", &config::hex(pv_fg));
    app.set_cfg("ui", "accent", &config::hex(accent));
}

/// Writes theme choice `i` (as in `choice_label`) to the file.
pub fn commit_choice(app: &mut App, i: usize) {
    match i {
        0 => app.set_cfg("ui", "theme", config::theme_key(ThemeKind::Auto)),
        1 => app.set_cfg("ui", "theme", config::theme_key(ThemeKind::Dark)),
        2 => app.set_cfg("ui", "theme", config::theme_key(ThemeKind::Light)),
        _ => write_preset(app, i - FIXED),
    }
}

/// Small colors that show a choice: (editor background, text, accent).
pub fn choice_swatch(i: usize) -> (u32, u32, u32) {
    match i {
        0 => {
            let t = crate::notepad::theme::Theme::new(&Config::default());
            (t.editor_bg, t.editor_fg, t.accent)
        }
        1 => (0x202020, 0xEDEDED, 0x4CA3FF),
        2 => (0xFBF5E5, 0x1E1E1E, 0x4CA3FF),
        _ => {
            let p = PRESETS[i - FIXED];
            (p.1, p.2, p.5)
        }
    }
}

/// The settings `base` with theme choice `i`. Not written to the file; used for the preview.
pub fn choice_cfg(base: &Config, i: usize) -> Config {
    let mut c = base.clone();
    match i {
        0 => c.theme = ThemeKind::Auto,
        1 => c.theme = ThemeKind::Dark,
        2 => c.theme = ThemeKind::Light,
        _ => {
            let (_, ed_bg, ed_fg, pv_bg, pv_fg, accent) = PRESETS[i - FIXED];
            c.theme = ThemeKind::Custom;
            c.ed_bg = ed_bg;
            c.ed_fg = ed_fg;
            c.pv_bg = pv_bg;
            c.pv_fg = pv_fg;
            c.accent = accent;
        }
    }
    c
}

/// Index of the current choice for `c`. Custom colors that match no preset give 0.
pub fn current_choice(c: &Config) -> usize {
    match c.theme {
        ThemeKind::Auto => 0,
        ThemeKind::Dark => 1,
        ThemeKind::Light => 2,
        ThemeKind::Custom => preset_index(c).map_or(0, |k| k + FIXED),
    }
}
const FONTS: [&str; 5] = ["Cascadia Code", "Consolas", "Cascadia Mono", "Lucida Console", "Courier New"];
const KEYS: [(&str, &str); 14] = [
    ("New document", "Ctrl+N"),
    ("Open file", "Ctrl+O"),
    ("Save", "Ctrl+S"),
    ("Save As", "Ctrl+Shift+S"),
    ("Close tab", "Ctrl+W"),
    ("Next tab", "Ctrl+Tab"),
    ("Find", "Ctrl+F"),
    ("Go to line", "Ctrl+G"),
    ("Replace", "Ctrl+H"),
    ("Go to the buttons", "F6"),
    ("Toggle preview", "Ctrl+Shift+M"),
    ("Undo", "Ctrl+Z"),
    ("Redo", "Ctrl+Y"),
    ("Settings", "Ctrl+,"),
];
/// DrawText flags: left, vertically centered, one line, no '&' prefix.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// DrawText flags: right, vertically centered, one line.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// DrawText flags: centered both ways, one line.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Also DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;
/// Height of one row of settings (logical pixels).
const RH: i32 = 60;
pub(super) const PAD_MAX: i32 = 48;

/// One of the accent colors.
pub(super) fn is_accent(id: u8) -> bool {
    (CTL_ACCENT0..CTL_ACCENT0 + ACCENTS.len() as u8).contains(&id)
}
const SIZE_MIN: i32 = 8;
const SIZE_MAX: i32 = 32;

/// A square with side `s`, centered in `r`.
fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// The next theme: Dark -> Light -> Custom -> Dark.
pub fn next_theme(t: &ThemeKind) -> ThemeKind {
    match t {
        ThemeKind::Auto => ThemeKind::Dark,
        ThemeKind::Dark => ThemeKind::Light,
        ThemeKind::Light => ThemeKind::Custom,
        ThemeKind::Custom => ThemeKind::Auto,
    }
}

/// Index of the preset whose colors match the Custom mode now, or None. The accent isn't compared, because it can be
/// changed separately.
fn preset_index(c: &Config) -> Option<usize> {
    if c.theme != ThemeKind::Custom {
        return None;
    }
    PRESETS
        .iter()
        .position(|p| p.1 == c.ed_bg && p.2 == c.ed_fg && p.3 == c.pv_bg && p.4 == c.pv_fg)
}

/// A control of `w` x `h` at the right of row `r`, vertically centered.
fn ctl(cx: &Ctx, r: R, w: i32, h: i32) -> R {
    R::at(r.r - px(cx.dpi, 16) - w, r.t + (r.h() - h) / 2, w, h)
}

/// Rounded text button, highlighted under the pointer.
fn button(cx: &mut Ctx, f: HFONT, r: R, text: &str, id: u8, hover: Option<Hit>) {
    let h = Hit::Ctl(id);
    let th = cx.th;
    let bg = if hover == Some(h) { th.hover } else { th.input };
    cx.cv.round(r, px(cx.dpi, 6), bg);
    cx.cv.text_box(f, r, text, th.text, CENTER_VC);
    cx.hit(r, h);
}

/// Dropdown: value on the left, arrow on the right. A click changes the value (see `settings_click`).
fn dropdown(cx: &mut Ctx, f: HFONT, r: R, text: &str, id: u8, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let th = cx.th;
    let h = Hit::Ctl(id);
    let bg = if hover == Some(h) { th.hover } else { th.input };
    cx.cv.round(r, px(dpi, 6), bg);
    cx.cv.round_frame(r, px(dpi, 6), th.line);
    cx.cv.text_box(f, R::new(r.l + px(dpi, 10), r.t, r.r - px(dpi, 30), r.b), text, th.text, LEFT_VC | ELLIPSIS);
    let arrow = R::new(r.r - px(dpi, 30), r.t, r.r - px(dpi, 8), r.b);
    icons::draw(&cx.cv, Kind::Down, sq(arrow, px(dpi, 10)), th.muted);
    cx.hit(r, h);
}

/// Stepper "- value +" at the right of row `row_r`. The buttons `dn` and `up` change the value.
fn stepper(cx: &mut Ctx, f: HFONT, row_r: R, value: &str, dn: u8, up: u8, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let bw = px(dpi, 28);
    let vw = px(dpi, 64);
    let gap = px(dpi, 6);
    let bh = px(dpi, 28);
    let y = row_r.t + (row_r.h() - bh) / 2;
    let up_r = R::at(row_r.r - px(dpi, 16) - bw, y, bw, bh);
    let val = R::at(up_r.l - gap - vw, y, vw, bh);
    let dn_r = R::at(val.l - gap - bw, y, bw, bh);
    cx.cv.text_box(f, val, value, cx.th.text, CENTER_VC);
    button(cx, f, dn_r, "-", dn, hover);
    button(cx, f, up_r, "+", up, hover);
}

/// On/off switch. All of it is the hit `Hit::Ctl(id)`.
fn toggle(cx: &mut Ctx, r: R, on: bool, id: u8) {
    let dpi = cx.dpi;
    let th = cx.th;
    let tr = R::at(r.r - px(dpi, 16) - px(dpi, 44), r.t + (r.h() - px(dpi, 22)) / 2, px(dpi, 44), px(dpi, 22));
    cx.cv.round(tr, tr.h() / 2, if on { th.accent } else { th.line });
    let d = tr.h() - px(dpi, 6);
    let kx = if on { tr.r - px(dpi, 3) - d / 2 } else { tr.l + px(dpi, 3) + d / 2 };
    cx.cv.circle(kx, tr.t + tr.h() / 2, d / 2, 0xFFFFFF);
    cx.hit(tr, Hit::Ctl(id));
}

/// Slider for 0..=`max` in `r`. All of `r` is the hit `Hit::Ctl(id)`.
fn slider(cx: &mut Ctx, r: R, v: i32, max: i32, id: u8) {
    let dpi = cx.dpi;
    let th = cx.th;
    let mid = r.t + r.h() / 2;
    let track = R::new(r.l, mid - px(dpi, 2), r.r, mid + px(dpi, 2));
    cx.cv.round(track, px(dpi, 2), th.line);
    let t = v.clamp(0, max) as i64;
    let kx = r.l + (r.w() as i64 * t / max.max(1) as i64) as i32;
    cx.cv.round(R::new(track.l, track.t, kx.max(track.l + 1), track.b), px(dpi, 2), th.accent);
    cx.cv.circle(kx, mid, px(dpi, 7), 0xFFFFFF);
    cx.hit(r, Hit::Ctl(id));
}

/// Five accent swatches at the right of row `r`. The one equal to `cur` has a ring.
fn swatches(cx: &mut Ctx, r: R, cur: u32) {
    let dpi = cx.dpi;
    let th = cx.th;
    let d = px(dpi, 20);
    let gap = px(dpi, 10);
    let total = d * 5 + gap * 4;
    let x0 = r.r - px(dpi, 16) - total;
    let cy = r.t + r.h() / 2;
    for (i, c) in ACCENTS.iter().enumerate() {
        let x = x0 + i as i32 * (d + gap);
        if *c == cur {
            cx.cv.ring(x + d / 2, cy, d / 2 + px(dpi, 3), th.text, px(dpi, 2));
        }
        cx.cv.circle(x + d / 2, cy, d / 2, *c);
        let hit = R::at(x - px(dpi, 4), cy - d / 2 - px(dpi, 4), d + px(dpi, 8), d + px(dpi, 8));
        cx.hit(hit, Hit::Ctl(CTL_ACCENT0 + i as u8));
    }
}

/// One control in the list. Its value is kept here, so that it can be drawn and used from the keyboard.
#[derive(Clone)]
pub enum Ctrl {
    /// Dropdown: control id and value text.
    Drop(u8, String),
    /// Stepper: id down, id up, value text.
    Step(u8, u8, String),
    /// Padding slider with its current value.
    Slide(i32),
    /// Switch: id and value.
    Toggle(u8, bool),
    /// Text button: id and label.
    Button(u8, &'static str),
    /// A row of accent swatches with the chosen color.
    Swatch(u32),
    /// A text value on the right that can't be changed.
    Value(String),
    /// Only a description.
    Info,
}

/// One setting. This list is the only source for the page, the search and the "Modified" mark.
#[derive(Clone)]
pub struct Entry {
    pub cat: u8,
    pub title: &'static str,
    pub hint: String,
    /// Different from `Config::default()`.
    pub modified: bool,
    pub ctrl: Ctrl,
    /// Row height in logical px (96 DPI).
    pub h: i32,
}

fn entry(cat: u8, title: &'static str, hint: &str, modified: bool, ctrl: Ctrl) -> Entry {
    // Shortcut rows without a description are lower.
    let h = if hint.is_empty() { 34 } else { RH };
    Entry { cat, title, hint: hint.to_string(), modified, ctrl, h }
}

/// Every setting of `cfg`, in the order of `NAV`.
pub fn entries(cfg: &Config) -> Vec<Entry> {
    let d = Config::default();
    let (s, sv) = choice_slot(current_choice(cfg));
    let mut v = vec![
        entry(0, "Theme", "Like AetherRS, Mica, or a color family", cfg.theme != d.theme, Ctrl::Drop(CTL_THEME, slot_name(s).to_string())),
        entry(0, "Accent color", "Highlights, focus rings, and the preview toggle", cfg.accent != d.accent, Ctrl::Swatch(cfg.accent)),
        entry(1, "Font", "Typeface for the editor pane", cfg.font != d.font, Ctrl::Drop(CTL_FONT, cfg.font.clone())),
        entry(1, "Font size", "Points, 8 to 32", cfg.font_size != d.font_size, Ctrl::Step(CTL_SIZE_DN, CTL_SIZE_UP, format!("{} pt", cfg.font_size))),
        entry(1, "Padding", "Space around the text, 0 to 48 px", cfg.pad != d.pad, Ctrl::Slide(cfg.pad)),
        entry(1, "Word wrap", "Long lines continue on the next row", cfg.wrap != d.wrap, Ctrl::Toggle(CTL_WRAP, cfg.wrap)),
        entry(1, "Line numbers", "In the left margin", cfg.line_numbers != d.line_numbers, Ctrl::Toggle(CTL_NUMBERS, cfg.line_numbers)),
        entry(1, "Save files while typing", "Off: files change only when you save, and unsaved changes come back next time", cfg.autosave_files != d.autosave_files, Ctrl::Toggle(CTL_AUTOSAVE, cfg.autosave_files)),
        entry(2, "Show preview", "Split view with rendered Markdown (Ctrl+Shift+M)", cfg.preview_on != d.preview_on, Ctrl::Toggle(CTL_SPLIT, cfg.preview_on)),
        entry(2, "Split position", "Editor share of the width, 20 to 80%. Drag the divider to change it for this session", cfg.split != d.split, Ctrl::Value(format!("{}% editor", cfg.split))),
    ];
    // Variants only appear when the active family has more than one (e.g. Catppuccin: Mocha, Macchiato, Frappé,
    // Latte).
    if slot_variants(s) > 1 {
        v.insert(1, entry(0, "Variant", "Color scheme inside the family", false, Ctrl::Drop(CTL_PRESET, variant_name(s, sv).to_string())));
    }
    for &(name, key) in KEYS.iter() {
        v.push(entry(3, name, "", false, Ctrl::Value(key.to_string())));
    }
    v.push(entry(4, "Settings file", &config::path().display().to_string(), false, Ctrl::Info));
    v.push(entry(4, "Edit notepad.ini", "Changes apply when the window regains focus", false, Ctrl::Button(CTL_OPEN, "Open notepad.ini")));
    v
}

/// The entries on screen: the active category, or every category while searching.
pub fn visible(all: Vec<Entry>, nav: u8, q: &str) -> Vec<Entry> {
    let q = q.trim().to_lowercase();
    all.into_iter()
        .filter(|e| {
            if q.is_empty() {
                e.cat == nav
            } else {
                e.title.to_lowercase().contains(&q)
                    || e.hint.to_lowercase().contains(&q)
                    || NAV[e.cat as usize].to_lowercase().contains(&q)
            }
        })
        .collect()
}

/// Height of the whole list, with the margins at the top and bottom.
pub fn content_h(items: &[Entry], dpi: u32) -> i32 {
    px(dpi, 12) + items.iter().map(|e| px(dpi, e.h)).sum::<i32>()
}

/// The furthest scroll position for a viewport of height `view`.
pub fn max_scroll(items: &[Entry], view: i32, dpi: u32) -> i32 {
    (content_h(items, dpi) - view).max(0)
}

/// Geometry of the Settings pop-up. Used for drawing and for scrolling.
pub struct Geo {
    pub card: R,
    pub title: R,
    pub search: R,
    pub list: R,
}

pub fn geo(win: R, dpi: u32) -> Geo {
    let p = |v: i32| px(dpi, v);
    let w = (win.w() - p(48)).min(p(760));
    let h = (win.h() - p(48)).min(p(580));
    let card = R::at(win.l + (win.w() - w) / 2, win.t + (win.h() - h) / 2, w, h);
    let area = R::new(card.l + p(1), card.t + p(1), card.r - p(1), card.b - p(1));
    let mx = area.l + p(200) + p(32);
    let mw = (area.r - p(32) - mx).clamp(p(200), p(640));
    Geo {
        card,
        title: R::at(mx, area.t + p(28), mw, p(36)),
        search: R::at(mx, area.t + p(80), mw, p(34)),
        list: R::new(mx, area.t + p(124), mx + mw, area.b - p(20)),
    }
}

/// The state of the Settings view passed to `modal`.
pub struct Panel<'a> {
    pub nav: u8,
    pub q: &'a str,
    pub items: &'a [Entry],
    pub scroll: i32,
    pub sel: usize,
}

/// The Settings pop-up in the middle of `win`. The background outside the card and the × button close it
/// (`Hit::SettingsClose`). The card is registered after the background, so a click inside it (search box, rows,
/// sidebar) doesn't close it.
pub fn modal(cx: &mut Ctx, win: R, st: &Panel, face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    // Registered first: loses to every hit inside the card (the last hit wins).
    cx.hit(win, Hit::SettingsClose);
    let g = geo(win, dpi);
    let card = g.card;
    cx.hit(card, Hit::SettingsBody);
    let rad = p(10);
    cx.cv.round(card, rad, cx.th.card);
    cx.cv.round_frame(card, rad, cx.th.line);
    let close = R::at(card.r - p(40), card.t + p(8), p(32), p(32));
    if hover == Some(Hit::SettingsClose) {
        cx.cv.round(close, p(6), cx.th.hover);
    }
    let f = cx.font(face, base + 4, 400, false);
    cx.cv.text_box(f, close, "×", cx.th.muted, 1 | 4 | 32 | 2048);
    cx.hit(close, Hit::SettingsClose);
    let inner = R::new(card.l + p(1), card.t + p(1), card.r - p(1), card.b - p(1));
    paint(cx, inner, &g, st, face, base, hover);
}

fn paint(cx: &mut Ctx, area: R, g: &Geo, st: &Panel, face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    cx.cv.fill(area, th.editor_bg);
    let navw = p(200);
    cx.cv.fill(R::new(area.l, area.t, area.l + navw, area.b), th.bar);
    cx.cv.fill(R::new(area.l + navw, area.t, area.l + navw + 1, area.b), th.line);
    let f = cx.font(face, base, 400, false);
    let fb = cx.font(face, base, 600, false);
    let fh = cx.font(face, base + 6, 600, false);
    let fs = cx.font(face, base - 1, 400, false);

    for (i, name) in NAV.iter().enumerate() {
        let r = R::at(area.l + p(8), area.t + p(12) + i as i32 * p(38), navw - p(16), p(34));
        let h = Hit::Nav(i as u8);
        let on = i as u8 == st.nav;
        if on {
            cx.cv.round(r, p(6), th.tab_on);
            cx.cv.round(R::at(r.l, r.t + p(8), p(3), r.h() - p(16)), p(2), th.accent);
        } else if hover == Some(h) {
            cx.cv.round(r, p(6), th.hover);
        }
        let (fnt, col) = if on { (fb, th.text) } else { (f, th.muted) };
        cx.cv.text_box(fnt, R::new(r.l + p(14), r.t, r.r - p(6), r.b), name, col, LEFT_VC);
        cx.hit(r, h);
    }

    // Title: the category's name, or "Search results" while searching.
    let searching = !st.q.trim().is_empty();
    let title = if searching { "Search results" } else { NAV.get(st.nav as usize).copied().unwrap_or("") };
    cx.cv.text_box(fh, g.title, title, th.text, LEFT_VC);
    cx.cv.fill(R::new(g.title.l, g.title.b + p(4), g.title.r, g.title.b + p(5)), th.line);

    // Search box. The keyboard always types here.
    let sb = g.search;
    cx.cv.round(sb, p(6), th.editor_bg);
    cx.cv.round_frame(sb, p(6), th.line);
    let tr = R::new(sb.l + p(10), sb.t, sb.r - p(10), sb.b);
    let end = if st.q.is_empty() { 0 } else { cx.cv.width(f, st.q) };
    aether_core::ime::here((tr.l + end).min(tr.r) as f32, (tr.t + p(4)) as f32, (tr.b - p(4)) as f32);
    if st.q.is_empty() {
        cx.cv.text_box(f, tr, "Search settings…", th.muted, LEFT_VC);
    } else {
        cx.cv.text_box(f, tr, st.q, th.text, LEFT_VC);
    }

    // The list: clipped to the viewport; controls are only registered when the whole row is visible.
    let list = g.list;
    cx.cv.round(list, p(10), th.card);
    cx.cv.round_frame(list, p(10), th.line);
    if st.items.is_empty() {
        let msg = format!("No settings match \"{}\"", st.q.trim());
        cx.cv.text_box(f, list, &msg, th.muted, CENTER_VC);
    }
    cx.cv.clip(list);
    let mut top = list.t + p(6) - st.scroll;
    for (i, e) in st.items.iter().enumerate() {
        let rh = p(e.h);
        let r = R::at(list.l, top, list.w(), rh);
        top += rh;
        if r.b <= list.t || r.t >= list.b {
            continue;
        }
        let full = r.t >= list.t && r.b <= list.b;
        if st.sel == i {
            cx.cv.round(R::new(list.l + p(6), r.t + p(1), list.r - p(6), r.b - p(1)), p(6), th.hover);
        }
        if i > 0 {
            cx.cv.fill(R::new(list.l + p(16), r.t, list.r - p(16), r.t + 1), th.line);
        }
        let ctl_w = match &e.ctrl {
            Ctrl::Drop(..) => p(220),
            Ctrl::Step(..) => p(180),
            Ctrl::Slide(_) => p(260),
            Ctrl::Toggle(..) => p(80),
            Ctrl::Button(..) => p(170),
            Ctrl::Swatch(_) => p(180),
            Ctrl::Value(_) => p(220),
            Ctrl::Info => 0,
        };
        let text_w = (r.w() - p(32) - ctl_w).max(p(80));
        let shown = if searching { format!("{} › {}", NAV[e.cat as usize], e.title) } else { e.title.to_string() };
        let cy = if e.hint.is_empty() { r.t + rh / 2 } else { r.t + p(22) };
        if e.modified {
            // A dot in the accent color: this setting differs from the default.
            cx.cv.round(R::at(r.l + p(7), cy - p(3), p(6), p(6)), p(3), th.accent);
        }
        if e.hint.is_empty() {
            cx.cv.text_box(f, R::at(r.l + p(16), r.t, text_w, rh), &shown, th.text, LEFT_VC);
        } else {
            cx.cv.text_box(f, R::at(r.l + p(16), r.t + p(10), text_w, p(24)), &shown, th.text, LEFT_VC);
            cx.cv.text_box(fs, R::at(r.l + p(16), r.t + p(32), text_w, p(20)), &e.hint, th.muted, LEFT_VC | ELLIPSIS);
        }
        if !full {
            continue;
        }
        match &e.ctrl {
            Ctrl::Drop(id, text) => {
                let d = ctl(cx, r, p(180), p(30));
                dropdown(cx, f, d, text, *id, hover);
            }
            Ctrl::Step(dn, up, text) => stepper(cx, f, r, text, *dn, *up, hover),
            Ctrl::Slide(v) => {
                let sl = R::at(r.r - p(16) - p(160), r.t + (r.h() - p(24)) / 2, p(160), p(24));
                cx.cv.text_box(f, R::new(sl.l - p(56), r.t, sl.l - p(8), r.b), &v.to_string(), th.muted, RIGHT_VC);
                slider(cx, sl, *v, PAD_MAX, CTL_PAD);
            }
            Ctrl::Toggle(id, on) => toggle(cx, r, *on, *id),
            Ctrl::Button(id, text) => {
                let b = ctl(cx, r, p(150), p(30));
                button(cx, f, b, text, *id, hover);
            }
            Ctrl::Swatch(c) => swatches(cx, r, *c),
            Ctrl::Value(text) => cx.cv.text_box(f, R::new(r.r - p(16) - p(200), r.t, r.r - p(16), r.b), text, th.muted, RIGHT_VC),
            Ctrl::Info => {}
        }
    }
    cx.cv.unclip();

    // Scroll mark: only when the content is taller than the viewport.
    let content = content_h(st.items, dpi);
    if content > list.h() {
        let max = content - list.h();
        let thumb = (list.h() * list.h() / content).max(p(24));
        let ty = list.t + (list.h() - thumb) * st.scroll.clamp(0, max) / max;
        cx.cv.round(R::at(list.r - p(7), ty, p(4), thumb), p(2), th.line);
    }
}

impl App {
    /// The entries on screen now: the active category, or the search results.
    pub fn settings_items(&self) -> Vec<Entry> {
        visible(entries(&self.cfg), self.nav, &self.settings_q)
    }

    /// The furthest scroll position for the window now.
    fn settings_max(&self, items: &[Entry]) -> i32 {
        let (w, h) = unsafe { win::client_size(self.hwnd) };
        max_scroll(items, geo(R::new(0, 0, w, h), self.dpi).list.h(), self.dpi)
    }

    fn settings_reset_view(&mut self) {
        self.settings_sel = 0;
        self.settings_scroll = 0;
    }

    /// Mouse wheel while Settings is open: scrolls the list, doesn't zoom the editor.
    pub fn settings_wheel(&mut self, delta: i32) {
        let items = self.settings_items();
        let max = self.settings_max(&items);
        let step = px(self.dpi, 40) * delta / 120;
        self.settings_scroll = (self.settings_scroll - step).clamp(0, max);
        self.inval();
    }

    /// Scrolls so that the selected row is inside the viewport.
    fn settings_reveal(&mut self, items: &[Entry]) {
        let dpi = self.dpi;
        let (w, h) = unsafe { win::client_size(self.hwnd) };
        let view = geo(R::new(0, 0, w, h), dpi).list.h();
        let top = px(dpi, 6) + items[..self.settings_sel].iter().map(|e| px(dpi, e.h)).sum::<i32>();
        let bottom = top + px(dpi, items[self.settings_sel].h);
        if top < self.settings_scroll {
            self.settings_scroll = top;
        }
        if bottom > self.settings_scroll + view {
            self.settings_scroll = bottom - view;
        }
        self.settings_scroll = self.settings_scroll.clamp(0, max_scroll(items, view, dpi));
    }

    /// A key while Settings is open. `None` for Ctrl/Alt, so that the normal shortcuts keep working.
    pub fn settings_key(&mut self, vk: u32, ctrl: bool, alt: bool) -> Option<Next> {
        let old = self.settings_q.clone();
        // Arrows and Enter belong to the list; the rest of the text keys work as in other boxes.
        if !matches!(vk, 0x25..=0x28 | 0x0D) && crate::text_edit::key("notepad-settings", &mut self.settings_q, vk as u16, 60) {
            if self.settings_q != old {
                self.settings_reset_view();
            }
            self.inval();
            return Some(Next::None);
        }
        if ctrl || alt {
            return None;
        }
        let items = self.settings_items();
        let n = items.len();
        self.settings_sel = self.settings_sel.min(n.saturating_sub(1));
        match vk {
            0x1B => {
                // Esc: clear the search first, then close.
                if self.settings_q.is_empty() {
                    self.settings_open = false;
                } else {
                    self.settings_q.clear();
                    self.settings_reset_view();
                }
            }
            0x26 | 0x28 if n > 0 => {
                self.settings_sel = if vk == 0x26 { self.settings_sel.saturating_sub(1) } else { (self.settings_sel + 1).min(n - 1) };
                self.settings_reveal(&items);
            }
            0x25 | 0x27 | 0x0D if n > 0 => {
                let act = items[self.settings_sel].ctrl.clone();
                match (vk, act) {
                    (0x25, Ctrl::Step(dn, _, _)) => return Some(self.settings_click(dn)),
                    (0x27, Ctrl::Step(_, up, _)) | (0x0D, Ctrl::Step(_, up, _)) => return Some(self.settings_click(up)),
                    (0x0D, Ctrl::Drop(id, _)) | (0x0D, Ctrl::Toggle(id, _)) | (0x0D, Ctrl::Button(id, _)) => {
                        return Some(self.settings_click(id));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.inval();
        Some(Next::None)
    }

    /// A character typed while Settings is open goes to the search box.
    pub fn settings_type(&mut self, c: u16) {
        if crate::text_edit::typed("notepad-settings", &mut self.settings_q, c, 60) {
            self.settings_reset_view();
            self.inval();
        }
    }

    /// A control in Settings was used. Every change is written to the ini and loaded again.
    pub fn settings_click(&mut self, id: u8) -> Next {
        // Opening a file uses the shell, so the caller does it while `App` is not borrowed.
        if id == CTL_OPEN {
            return Next::OpenConfig;
        }
        match id {
            CTL_THEME => {
                // The next family, starting at its first variant.
                let (s, _) = choice_slot(current_choice(&self.cfg));
                commit_choice(self, slot_choice((s + 1) % FAMILY_SLOTS, 0));
            }
            CTL_FONT => {
                let i = FONTS
                    .iter()
                    .position(|f| *f == self.cfg.font)
                    .map_or(0, |i| (i + 1) % FONTS.len());
                self.set_cfg("editor", "font", FONTS[i]);
            }
            CTL_SIZE_DN | CTL_SIZE_UP => {
                let d = if id == CTL_SIZE_UP { 1 } else { -1 };
                let n = (self.cfg.font_size + d).clamp(SIZE_MIN, SIZE_MAX);
                self.set_cfg("editor", "size", &n.to_string());
            }
            CTL_PRESET => {
                // The next variant of the active family.
                let (s, v) = choice_slot(current_choice(&self.cfg));
                commit_choice(self, slot_choice(s, (v + 1) % slot_variants(s)));
            }
            CTL_SPLIT => self.toggle_preview(),
            CTL_WRAP => self.toggle_wrap(),
            CTL_NUMBERS => self.toggle_numbers(),
            CTL_AUTOSAVE => {
                let v = if self.cfg.autosave_files { "false" } else { "true" };
                self.set_cfg("autosave", "files", v);
            }
            _ if is_accent(id) => {
                let c = ACCENTS[(id - CTL_ACCENT0) as usize];
                self.set_cfg("ui", "accent", &config::hex(c));
            }
            _ => {}
        }
        Next::None
    }

    /// The padding (0..=48) for an x on the slider. Uses the hits registered while painting.
    pub fn pad_at(&self, x: i32) -> Option<i32> {
        let r = self
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::Ctl(CTL_PAD))
            .map(|(r, _)| *r)?;
        Some(((x - r.l) * PAD_MAX / r.w().max(1)).clamp(0, PAD_MAX))
    }
}
