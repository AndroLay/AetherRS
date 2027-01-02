//! Settings as a pop-up in the middle of the window: navigation on the left, cards on the right. Controls register
//! `Hit::Ctl(id)`, the navigation `Hit::Nav(i)`. Values come from the active `Config`; every change is written to
//! notepad.ini through `config::set` and loaded again.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Gdi::{
    EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, FIXED_PITCH, HFONT, LOGFONTW, TEXTMETRICW,
};

use crate::notepad::app::{App, Next};
use crate::notepad::config::{self, Config, ThemeKind};
use crate::notepad::gfx::{mix, px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};
use crate::notepad::overlay;
use crate::notepad::win;

pub const CTL_THEME: u8 = 1;
/// Dropdown of color presets (opens searchable theme picker).
pub const CTL_PRESET: u8 = 2;
/// Eight accent swatches use ids `CTL_ACCENT0 + i`.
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
pub const CTL_UI_FONT: u8 = 29;
pub const CTL_UI_SIZE_DN: u8 = 30;
pub const CTL_UI_SIZE_UP: u8 = 31;
pub const CTL_COMPACT: u8 = 32;
pub const CTL_STATUS_BAR: u8 = 33;
pub const CTL_FULL_WIDTH: u8 = 34;
pub const CTL_OVERSCROLL: u8 = 35;
pub const CTL_HANGING: u8 = 36;
pub const CTL_SMART_EDIT: u8 = 37;
pub const CTL_LIVE_MD: u8 = 38;
pub const CTL_SPLIT_DN: u8 = 39;
pub const CTL_SPLIT_UP: u8 = 40;
pub const CTL_AUTOSAVE_DN: u8 = 41;
pub const CTL_AUTOSAVE_UP: u8 = 42;
pub const CTL_RESET: u8 = 43;

/// Labels of the navigation, in the order of `App.nav`.
pub const NAV: [&str; 5] = ["Appearance", "Editor", "Preview", "Shortcuts", "Config File"];

/// Eight curated crisp accent swatches.
const ACCENTS: [u32; 8] = [
    0x4CA3FF, // Sky Blue
    0xA78BFA, // Violet
    0x34D399, // Emerald
    0x2DD4BF, // Teal
    0xFB923C, // Amber Orange
    0xF472B6, // Rose Pink
    0xFACC15, // Gold
    0xF87171, // Coral Red
];

/// Color presets for the Custom mode: (name, ed_bg, ed_fg, pv_bg, pv_fg, accent).
/// Existing AetherRS system themes (Auto, Dark Mica, Light Mica) remain completely untouched.
const PRESETS: &[(&str, u32, u32, u32, u32, u32)] = &[
    ("Obsidian Dark", 0x1E1E22, 0xDDDDE3, 0x1E1E22, 0xDDDDE3, 0x7C6AF7),
    ("Nord Frost", 0x2E3440, 0xECEFF4, 0x2E3440, 0xE5E9F0, 0x88C0D0),
    ("Nord Snow", 0xECEFF4, 0x2E3440, 0xE5E9F0, 0x2E3440, 0x5E81AC),
    ("Paper Light", 0xFBF8F1, 0x2B2B2B, 0xF7F3E8, 0x2B2B2B, 0x2F6FB0),
    ("Sepia Paper", 0xF4ECD8, 0x3D3226, 0xEFE5CE, 0x3D3226, 0x9A5B25),
    ("Solarized Dark", 0x002B36, 0x93A1A1, 0x002B36, 0x93A1A1, 0x268BD2),
    ("Solarized Light", 0xFDF6E3, 0x657B83, 0xFDF6E3, 0x657B83, 0x268BD2),
    ("Solarized Osaka", 0x00141A, 0x9EAEB0, 0x00141A, 0x9EAEB0, 0x2AA198),
    ("Dracula", 0x282A36, 0xF8F8F2, 0x282A36, 0xF8F8F2, 0xBD93F9),
    ("Dracula Soft", 0x2B2D3A, 0xE6E6F2, 0x2B2D3A, 0xE6E6F2, 0xC6A0F6),
    ("Gruvbox Dark", 0x282828, 0xEBDBB2, 0x282828, 0xEBDBB2, 0xD79921),
    ("Gruvbox Light", 0xFBF1C7, 0x3C3836, 0xFBF1C7, 0x3C3836, 0xB57614),
    ("Tokyo Night", 0x1A1B26, 0xC0CAF5, 0x1A1B26, 0xC0CAF5, 0x7AA2F7),
    ("Tokyo Night Storm", 0x24283B, 0xC0CAF5, 0x24283B, 0xC0CAF5, 0x7DCFFF),
    ("Tokyo Night Day", 0xE1E2E7, 0x3760BF, 0xE1E2E7, 0x3760BF, 0x2E7DE9),
    ("Catppuccin Mocha", 0x1E1E2E, 0xCDD6F4, 0x1E1E2E, 0xCDD6F4, 0xCBA6F7),
    ("Catppuccin Macchiato", 0x24273A, 0xCAD3F5, 0x24273A, 0xCAD3F5, 0xC6A0F6),
    ("Catppuccin Frappé", 0x303446, 0xC6D0F5, 0x303446, 0xC6D0F5, 0xCA9EE6),
    ("Catppuccin Latte", 0xEFF1F5, 0x4C4F69, 0xEFF1F5, 0x4C4F69, 0x8839EF),
    ("Rose Pine", 0x191724, 0xE0DEF4, 0x191724, 0xE0DEF4, 0xC4A7E7),
    ("Rose Pine Moon", 0x232136, 0xE0DEF4, 0x232136, 0xE0DEF4, 0xEA9A97),
    ("Rose Pine Dawn", 0xFAF4ED, 0x575279, 0xFFFAF3, 0x575279, 0xB4637A),
    ("One Dark", 0x282C34, 0xABB2BF, 0x282C34, 0xABB2BF, 0x61AFEF),
    ("One Light", 0xFAFAFA, 0x383A42, 0xF5F5F5, 0x383A42, 0x4078F2),
    ("Monokai", 0x272822, 0xF8F8F2, 0x272822, 0xF8F8F2, 0xA6E22E),
    ("Monokai Pro", 0x2D2A2E, 0xFCFCFA, 0x2D2A2E, 0xFCFCFA, 0xFFD866),
    ("GitHub Dark", 0x0D1117, 0xC9D1D9, 0x0D1117, 0xC9D1D9, 0x58A6FF),
    ("GitHub Dark Dimmed", 0x22272E, 0xADBAC7, 0x22272E, 0xADBAC7, 0x539BF5),
    ("GitHub Light", 0xFFFFFF, 0x24292F, 0xFFFFFF, 0x24292F, 0x0969DA),
    ("Ayu Dark", 0x0B0E14, 0xBFBDB6, 0x0B0E14, 0xBFBDB6, 0xE6B450),
    ("Ayu Mirage", 0x1F2430, 0xCCCAC2, 0x1F2430, 0xCCCAC2, 0xFFCC66),
    ("Ayu Light", 0xFAFAFA, 0x5C6166, 0xFAFAFA, 0x5C6166, 0xFF9940),
    ("Everforest Dark", 0x2D353B, 0xD3C6AA, 0x2D353B, 0xD3C6AA, 0xA7C080),
    ("Everforest Light", 0xFDF6E3, 0x5C6A72, 0xF4F0D9, 0x5C6A72, 0x8DA101),
    ("Kanagawa Wave", 0x1F1F28, 0xDCD7BA, 0x1F1F28, 0xDCD7BA, 0x7E9CD8),
    ("Kanagawa Lotus", 0xF2ECBC, 0x545464, 0xEAE4B5, 0x545464, 0x4D699B),
    ("Night Owl", 0x011627, 0xD6DEEB, 0x011627, 0xD6DEEB, 0x82AAFF),
    ("Material Ocean", 0x0F111A, 0x8F93A2, 0x0F111A, 0x8F93A2, 0x84FFFF),
    ("Material Palenight", 0x292D3E, 0xA6ACCD, 0x292D3E, 0xA6ACCD, 0xC792EA),
    ("SynthWave '84", 0x262335, 0xFFFFFF, 0x262335, 0xFFFFFF, 0xFF7EDB),
    ("Cobalt2", 0x193549, 0xFFFFFF, 0x193549, 0xFFFFFF, 0xFFC600),
    ("Poimandres", 0x1B1E28, 0xE4F0FB, 0x1B1E28, 0xE4F0FB, 0x5DE4C7),
    ("Vesper", 0x101010, 0xD4D4D4, 0x101010, 0xD4D4D4, 0xFFC799),
    ("Horizon Dark", 0x1C1E26, 0xD5D8DA, 0x1C1E26, 0xD5D8DA, 0xE95678),
    ("Quiet Light", 0xF5F5F5, 0x333333, 0xEFEFEF, 0x333333, 0x7A3E9D),
];

/// Themes that are not color presets: like AetherRS, Dark Mica, Light Mica.
const FIXED: usize = 3;

/// Number of choices in the theme picker: Like AetherRS, Dark Mica, Light Mica, then every preset.
pub const CHOICES: usize = FIXED + PRESETS.len();

/// Name and description of theme choice `i`.
pub fn choice_label(i: usize) -> (String, String) {
    match i {
        0 => ("Like AetherRS".into(), "auto · system accent".into()),
        1 => ("Dark Mica".into(), "dark · built-in".into()),
        2 => ("Light Mica".into(), "light · built-in".into()),
        _ => {
            let p = PRESETS[i - FIXED];
            let tone = if is_dark(p.1) { "dark" } else { "light" };
            (p.0.into(), tone.into())
        }
    }
}

/// Current active theme display name for Settings dropdown.
pub fn current_theme_name(c: &Config) -> String {
    match c.theme {
        ThemeKind::Auto => "Like AetherRS".into(),
        ThemeKind::Dark => "Dark Mica".into(),
        ThemeKind::Light => "Light Mica".into(),
        ThemeKind::Custom => preset_index(c)
            .map(|k| PRESETS[k].0.to_string())
            .unwrap_or_else(|| "Custom".into()),
    }
}

/// A background counts as dark when its luminance (weights 299/587/114) is <= 128.
fn is_dark(c: u32) -> bool {
    let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    (r * 299 + g * 587 + b * 114) / 1000 <= 128
}

/// Uses preset `k` (index into PRESETS) as the Custom theme and writes it to the file.
pub fn write_preset(app: &mut App, k: usize) {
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
        1 => (0x110F20, 0xEDEDED, 0x4CA3FF),
        2 => (0xFBF5E5, 0x1E1E1E, 0x4CA3FF),
        _ => {
            let p = PRESETS[i - FIXED];
            (p.1, p.2, p.5)
        }
    }
}

/// The settings `base` with theme choice `i`. Not written to the file; used for live preview.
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

/// Curated coding/editor fonts shown at the top of the editor font picker when installed.
const CURATED_EDITOR_FONTS: &[&str] = &[
    "Cascadia Code",
    "Cascadia Mono",
    "JetBrains Mono",
    "Fira Code",
    "Consolas",
    "IBM Plex Mono",
    "Source Code Pro",
    "Hack",
    "Victor Mono",
    "Inconsolata",
    "Roboto Mono",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
    "Iosevka",
    "Maple Mono",
    "Geist Mono",
    "MesloLGS NF",
    "Courier New",
    "Lucida Console",
];

/// Curated UI fonts shown at the top of the UI font picker when installed.
const CURATED_UI_FONTS: &[&str] = &[
    "Segoe UI Variable Text",
    "Segoe UI Variable Display",
    "Segoe UI",
    "Inter",
    "Aptos",
    "Bahnschrift",
    "Calibri",
    "Roboto",
    "Open Sans",
    "Noto Sans",
    "Verdana",
    "Tahoma",
    "Arial",
    "Georgia",
    "Cambria",
    "Cascadia Code",
    "Consolas",
];

struct SystemFonts {
    /// (name, is_mono)
    all: Vec<(String, bool)>,
}

fn load_system_fonts() -> &'static SystemFonts {
    static CACHE: OnceLock<SystemFonts> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut mono = BTreeSet::<String>::new();
        let mut prop = BTreeSet::<String>::new();

        unsafe extern "system" fn cb(
            lf: *const LOGFONTW,
            _tm: *const TEXTMETRICW,
            _ft: u32,
            lp: LPARAM,
        ) -> i32 {
            let (mono_set, prop_set) = &mut *(lp.0 as *mut (&mut BTreeSet<String>, &mut BTreeSet<String>));
            let face = &(*lf).lfFaceName;
            let len = face.iter().position(|&c| c == 0).unwrap_or(face.len());
            if len == 0 {
                return 1;
            }
            let name = String::from_utf16_lossy(&face[..len]);
            if name.starts_with('@') || name.is_empty() {
                return 1;
            }
            let is_fixed = ((*lf).lfPitchAndFamily & 0x03) == FIXED_PITCH.0;
            if is_fixed {
                mono_set.insert(name);
            } else {
                prop_set.insert(name);
            }
            1
        }

        unsafe {
            let dc = GetDC(None);
            if !dc.0.is_null() {
                let mut lf = LOGFONTW::default();
                lf.lfCharSet = DEFAULT_CHARSET;
                let mut pair = (&mut mono, &mut prop);
                let ptr = &mut pair as *mut (&mut BTreeSet<String>, &mut BTreeSet<String>);
                let _ = EnumFontFamiliesExW(dc, &lf, Some(cb), LPARAM(ptr as isize), 0);
                ReleaseDC(None, dc);
            }
        }

        let mut all = Vec::with_capacity(mono.len() + prop.len());
        for m in &mono {
            all.push((m.clone(), true));
        }
        for p in &prop {
            if !mono.contains(p) {
                all.push((p.clone(), false));
            }
        }
        if all.is_empty() {
            for &f in CURATED_EDITOR_FONTS.iter().take(6) {
                all.push((f.to_string(), true));
            }
            all.push(("Segoe UI".to_string(), false));
        }
        SystemFonts { all }
    })
}

/// Ordered list of (font_name, hint) for the Editor font picker: curated monospace first, then all mono, then all system fonts.
pub fn editor_fonts() -> Vec<(String, String)> {
    let sys = load_system_fonts();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::<String>::new();
    let has_name = |want: &str| sys.all.iter().find(|(n, _)| n.eq_ignore_ascii_case(want));
    for &c in CURATED_EDITOR_FONTS {
        if let Some((real, is_m)) = has_name(c) {
            if seen.insert(real.to_ascii_lowercase()) {
                out.push((real.clone(), if *is_m { "mono · recommended" } else { "recommended" }.into()));
            }
        }
    }
    for (name, is_m) in &sys.all {
        if *is_m && seen.insert(name.to_ascii_lowercase()) {
            out.push((name.clone(), "monospace".into()));
        }
    }
    for (name, is_m) in &sys.all {
        if !*is_m && seen.insert(name.to_ascii_lowercase()) {
            out.push((name.clone(), "system".into()));
        }
    }
    out
}

/// Ordered list of (font_name, hint) for the UI font picker: curated UI fonts first, then all installed system fonts.
pub fn ui_fonts() -> Vec<(String, String)> {
    let sys = load_system_fonts();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::<String>::new();
    let has_name = |want: &str| sys.all.iter().find(|(n, _)| n.eq_ignore_ascii_case(want));
    for &c in CURATED_UI_FONTS {
        if let Some((real, _)) = has_name(c) {
            if seen.insert(real.to_ascii_lowercase()) {
                out.push((real.clone(), "recommended".into()));
            }
        }
    }
    for (name, is_m) in &sys.all {
        if seen.insert(name.to_ascii_lowercase()) {
            out.push((name.clone(), if *is_m { "monospace" } else { "system" }.into()));
        }
    }
    out
}

const KEYS: [(&str, &str); 22] = [
    ("New document", "Ctrl+N"),
    ("Open file", "Ctrl+O"),
    ("Save", "Ctrl+S"),
    ("Save As", "Ctrl+Shift+S"),
    ("Close tab", "Ctrl+W"),
    ("Next tab", "Ctrl+Tab"),
    ("Find", "Ctrl+F"),
    ("Replace", "Ctrl+H"),
    ("Go to line", "Ctrl+G"),
    ("Bold", "Ctrl+B"),
    ("Italic", "Ctrl+I"),
    ("Inline code", "Ctrl+E"),
    ("Checklist", "Ctrl+Shift+L"),
    ("Strikethrough", "Ctrl+Shift+X"),
    ("Toggle preview", "Ctrl+Shift+M"),
    ("Focus mode", "Ctrl+Shift+F"),
    ("Choose theme", "Ctrl+T"),
    ("Command palette", "Ctrl+K"),
    ("Quick switcher", "Ctrl+P"),
    ("Zoom in / out / reset", "Ctrl+= / - / 0"),
    ("Undo / Redo", "Ctrl+Z / Ctrl+Y"),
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
const UI_SIZE_MIN: i32 = 7;
const UI_SIZE_MAX: i32 = 16;

/// A square with side `s`, centered in `r`.
fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// The next theme: Auto -> Dark -> Light -> Custom -> Auto.
pub fn next_theme(t: &ThemeKind) -> ThemeKind {
    match t {
        ThemeKind::Auto => ThemeKind::Dark,
        ThemeKind::Dark => ThemeKind::Light,
        ThemeKind::Light => ThemeKind::Custom,
        ThemeKind::Custom => ThemeKind::Auto,
    }
}

/// Index of the preset whose colors match the Custom mode now, or None.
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
    cx.cv.round_frame(r, px(cx.dpi, 6), th.line);
    cx.cv.text_box(f, r, text, th.text, CENTER_VC);
    cx.hit(r, h);
}

/// Searchable picker trigger: shows current value + crisp search/chevron cue.
fn dropdown(cx: &mut Ctx, f: HFONT, r: R, text: &str, id: u8, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let th = cx.th;
    let h = Hit::Ctl(id);
    let hot = hover == Some(h);
    let bg = if hot { th.hover } else { th.input };
    cx.cv.round(r, px(dpi, 6), bg);
    cx.cv.round_frame(r, px(dpi, 6), if hot { th.accent } else { th.line });
    cx.cv.text_box(f, R::new(r.l + px(dpi, 10), r.t, r.r - px(dpi, 30), r.b), text, th.text, LEFT_VC | ELLIPSIS);
    let arrow = R::new(r.r - px(dpi, 28), r.t, r.r - px(dpi, 6), r.b);
    icons::draw(&cx.cv, Kind::Down, sq(arrow, px(dpi, 10)), if hot { th.accent } else { th.muted });
    cx.hit(r, h);
}

/// Stepper "- value +" at the right of row `row_r`. The buttons `dn` and `up` change the value.
fn stepper(cx: &mut Ctx, f: HFONT, row_r: R, value: &str, dn: u8, up: u8, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let bw = px(dpi, 28);
    let vw = px(dpi, 70);
    let gap = px(dpi, 6);
    let bh = px(dpi, 28);
    let y = row_r.t + (row_r.h() - bh) / 2;
    let up_r = R::at(row_r.r - px(dpi, 16) - bw, y, bw, bh);
    let val = R::at(up_r.l - gap - vw, y, vw, bh);
    let dn_r = R::at(val.l - gap - bw, y, bw, bh);
    cx.cv.text_box(f, val, value, cx.th.text, CENTER_VC);
    button(cx, f, dn_r, "\u{2212}", dn, hover);
    button(cx, f, up_r, "+", up, hover);
}

/// Crisp anti-aliased on/off switch. All of it is the hit `Hit::Ctl(id)`.
fn toggle(cx: &mut Ctx, r: R, on: bool, id: u8) {
    let dpi = cx.dpi;
    let th = cx.th;
    let tr = R::at(r.r - px(dpi, 16) - px(dpi, 44), r.t + (r.h() - px(dpi, 22)) / 2, px(dpi, 44), px(dpi, 22));
    let track_col = if on { th.accent } else { mix(th.card, th.line, 210) };
    cx.cv.round_aa(tr, tr.h() as f32 * 0.5, track_col, 255);
    let rad = (tr.h() as f32 - px(dpi, 6) as f32) * 0.5;
    let cy = (tr.t + tr.b) as f32 * 0.5;
    let kx = if on {
        tr.r as f32 - px(dpi, 3) as f32 - rad
    } else {
        tr.l as f32 + px(dpi, 3) as f32 + rad
    };
    cx.cv.circle_aa(kx, cy, rad, 0xFFFFFF, 255);
    cx.hit(tr, Hit::Ctl(id));
}

/// Crisp anti-aliased slider for 0..=`max` in `r`. All of `r` is the hit `Hit::Ctl(id)`.
fn slider(cx: &mut Ctx, r: R, v: i32, max: i32, id: u8, hot: bool) {
    let dpi = cx.dpi;
    let th = cx.th;
    let mid = (r.t + r.b) as f32 * 0.5;
    let th_h = px(dpi, 5).max(4);
    let track = R::new(r.l, (mid - th_h as f32 * 0.5).round() as i32, r.r, (mid + th_h as f32 * 0.5).round() as i32);
    cx.cv.round_aa(track, th_h as f32 * 0.5, mix(th.card, th.line, 210), 255);
    let t = v.clamp(0, max) as f32 / max.max(1) as f32;
    let kx = r.l as f32 + r.w() as f32 * t;
    let filled = R::new(track.l, track.t, (kx.round() as i32).max(track.l + th_h), track.b);
    cx.cv.round_aa(filled, th_h as f32 * 0.5, th.accent, 255);
    let knob_r = px(dpi, if hot { 8 } else { 7 }) as f32;
    // Crisp white knob with sharp accent ring so it reads razor-clean on both dark and light themes.
    cx.cv.circle_aa(kx, mid, knob_r + px(dpi, 1) as f32, th.accent, 255);
    cx.cv.circle_aa(kx, mid, (knob_r - px(dpi, 1) as f32).max(3.0), 0xFFFFFF, 255);
    cx.hit(r, Hit::Ctl(id));
}

/// Eight crisp anti-aliased accent swatches at the right of row `r`. Active swatch gets an outer AA ring.
fn swatches(cx: &mut Ctx, r: R, cur: u32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let th = cx.th;
    let d = px(dpi, 20);
    let gap = px(dpi, 8);
    let n = ACCENTS.len() as i32;
    let total = d * n + gap * (n - 1);
    let x0 = r.r - px(dpi, 16) - total;
    let cy = (r.t + r.b) as f32 * 0.5;
    let rad = d as f32 * 0.5;
    for (i, c) in ACCENTS.iter().enumerate() {
        let id = CTL_ACCENT0 + i as u8;
        let x = x0 + i as i32 * (d + gap);
        let cxp = x as f32 + rad;
        let hot = hover == Some(Hit::Ctl(id));
        if *c == cur {
            cx.cv.ring_aa(cxp, cy, rad + px(dpi, 2) as f32 + 0.5, px(dpi, 2) as f32, th.text, 255);
        } else if hot {
            cx.cv.ring_aa(cxp, cy, rad + px(dpi, 2) as f32, px(dpi, 1) as f32 + 0.4, th.muted, 210);
        }
        cx.cv.circle_aa(cxp, cy, rad, *c, 255);
        let hit = R::at(x - px(dpi, 3), r.t + (r.h() - d) / 2 - px(dpi, 3), d + px(dpi, 6), d + px(dpi, 6));
        cx.hit(hit, Hit::Ctl(id));
    }
}

/// One control in the list. Its value is kept here, so that it can be drawn and used from the keyboard.
#[derive(Clone)]
pub enum Ctrl {
    /// Searchable picker dropdown: control id and value text.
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
    let h = if hint.is_empty() { 34 } else { RH };
    Entry { cat, title, hint: hint.to_string(), modified, ctrl, h }
}

/// Every setting of `cfg`, in the order of `NAV`.
pub fn entries(cfg: &Config) -> Vec<Entry> {
    let d = Config::default();
    let theme_name = current_theme_name(cfg);
    let theme_mod = cfg.theme != d.theme || (cfg.theme == ThemeKind::Custom && (cfg.ed_bg != d.ed_bg || cfg.ed_fg != d.ed_fg));
    let mut v = vec![
        // Appearance (cat 0)
        entry(0, "Theme", "Search & scroll 45+ dark and light color themes with live preview", theme_mod, Ctrl::Drop(CTL_THEME, theme_name)),
        entry(0, "Accent color", "Highlights, active tab edge, and focus rings", cfg.accent != d.accent, Ctrl::Swatch(cfg.accent)),
        entry(0, "UI font", "Search & scroll all installed system fonts for menus and tabs", cfg.ui_font != d.ui_font, Ctrl::Drop(CTL_UI_FONT, cfg.ui_font.clone())),
        entry(0, "UI font size", "Interface text size, 7 to 16 pt", cfg.ui_size != d.ui_size, Ctrl::Step(CTL_UI_SIZE_DN, CTL_UI_SIZE_UP, format!("{} pt", cfg.ui_size))),
        entry(0, "Compact title bar", "Merge menus and format buttons into the tab strip", cfg.compact_chrome != d.compact_chrome, Ctrl::Toggle(CTL_COMPACT, cfg.compact_chrome)),
        entry(0, "Show status bar", "Word count, selection stats, zoom, encoding, and syntax switcher", cfg.show_status != d.show_status, Ctrl::Toggle(CTL_STATUS_BAR, cfg.show_status)),

        // Editor (cat 1)
        entry(1, "Editor font", "Search & scroll coding and system fonts with live preview", cfg.font != d.font, Ctrl::Drop(CTL_FONT, cfg.font.clone())),
        entry(1, "Font size", "Points, 8 to 32", cfg.font_size != d.font_size, Ctrl::Step(CTL_SIZE_DN, CTL_SIZE_UP, format!("{} pt", cfg.font_size))),
        entry(1, "Padding", "Inner breathing room around the text, 0 to 48 px", cfg.pad != d.pad, Ctrl::Slide(cfg.pad)),
        entry(1, "Full width column", "Off: centered reading column. On: full window width for logs/CSV/JSON", cfg.full_width != d.full_width, Ctrl::Toggle(CTL_FULL_WIDTH, cfg.full_width)),
        entry(1, "Word wrap", "Long lines continue on the next row", cfg.wrap != d.wrap, Ctrl::Toggle(CTL_WRAP, cfg.wrap)),
        entry(1, "Hanging indent on lists", "Align wrapped list continuation lines under the item text", cfg.hanging_indent != d.hanging_indent, Ctrl::Toggle(CTL_HANGING, cfg.hanging_indent)),
        entry(1, "Line numbers", "Display line numbers in the left gutter", cfg.line_numbers != d.line_numbers, Ctrl::Toggle(CTL_NUMBERS, cfg.line_numbers)),
        entry(1, "Overscroll bottom padding", "Allow scrolling the last line up into the middle (~40% extra space)", cfg.overscroll != d.overscroll, Ctrl::Toggle(CTL_OVERSCROLL, cfg.overscroll)),
        entry(1, "Smart list & auto-wrap", "Continue lists on Enter and wrap selection with *, `, (, [, \"", cfg.smart_edit != d.smart_edit, Ctrl::Toggle(CTL_SMART_EDIT, cfg.smart_edit)),
        entry(1, "Live Markdown styling", "Highlight headings, inline code pills, bold, italic, and links", cfg.live_md != d.live_md, Ctrl::Toggle(CTL_LIVE_MD, cfg.live_md)),
        entry(1, "Save files while typing", "Off: keep drafts safely and only write to disk on Save", cfg.autosave_files != d.autosave_files, Ctrl::Toggle(CTL_AUTOSAVE, cfg.autosave_files)),
        entry(1, "Autosave delay", "Idle pause before saving drafts (500 to 10000 ms)", cfg.autosave_ms != d.autosave_ms, Ctrl::Step(CTL_AUTOSAVE_DN, CTL_AUTOSAVE_UP, format!("{} ms", cfg.autosave_ms))),

        // Preview (cat 2)
        entry(2, "Show preview on start", "Open in Split view with rendered Markdown (Ctrl+Shift+M)", cfg.preview_on != d.preview_on, Ctrl::Toggle(CTL_SPLIT, cfg.preview_on)),
        entry(2, "Split position", "Editor width share in Split view, 20 to 80%", cfg.split != d.split, Ctrl::Step(CTL_SPLIT_DN, CTL_SPLIT_UP, format!("{}%", cfg.split))),
        entry(2, "Live Markdown in editor", "Style headings, code pills, and formatting while writing", cfg.live_md != d.live_md, Ctrl::Toggle(CTL_LIVE_MD, cfg.live_md)),
    ];
    for &(name, key) in KEYS.iter() {
        v.push(entry(3, name, "", false, Ctrl::Value(key.to_string())));
    }
    v.push(entry(4, "Settings file", &config::path().display().to_string(), false, Ctrl::Info));
    v.push(entry(4, "Edit notepad.ini", "Open the raw configuration file in your default editor", false, Ctrl::Button(CTL_OPEN, "Open notepad.ini")));
    v.push(entry(4, "Reset to defaults", "Restore all Notepad appearance and editor settings", false, Ctrl::Button(CTL_RESET, "Reset defaults")));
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
    let w = (win.w() - p(40)).min(p(840)).max(p(460));
    let h = (win.h() - p(40)).min(p(620)).max(p(320));
    let card = R::at(win.l + (win.w() - w) / 2, win.t + (win.h() - h) / 2, w, h);
    let area = R::new(card.l + p(1), card.t + p(1), card.r - p(1), card.b - p(1));
    let navw = p(196);
    let mx = area.l + navw + p(28);
    let mw = (area.r - p(28) - mx).clamp(p(220), p(680));
    Geo {
        card,
        title: R::at(mx, area.t + p(24), mw, p(34)),
        search: R::at(mx, area.t + p(72), mw, p(34)),
        list: R::new(mx, area.t + p(118), mx + mw, area.b - p(20)),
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

/// The Settings pop-up in the middle of `win`.
pub fn modal(cx: &mut Ctx, win: R, st: &Panel, face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    cx.hit(win, Hit::SettingsClose);
    let g = geo(win, dpi);
    let card = g.card;
    cx.hit(card, Hit::SettingsBody);
    let rad = p(12);
    cx.cv.round(card, rad, cx.th.card);
    cx.cv.round_frame(card, rad, cx.th.line);
    let inner = R::new(card.l + p(1), card.t + p(1), card.r - p(1), card.b - p(1));
    paint(cx, inner, &g, st, face, base, hover);

    // Close button drawn on top right of card so it always wins hit-testing cleanly.
    let close = R::at(card.r - p(40), card.t + p(10), p(30), p(30));
    if hover == Some(Hit::SettingsClose) {
        cx.cv.round(close, p(6), cx.th.hover);
    }
    icons::draw(&cx.cv, Kind::Close, sq(close, p(11)), if hover == Some(Hit::SettingsClose) { cx.th.text } else { cx.th.muted });
    cx.hit(close, Hit::SettingsClose);
}

fn paint(cx: &mut Ctx, area: R, g: &Geo, st: &Panel, face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    cx.cv.fill(area, th.editor_bg);
    let navw = p(196);
    cx.cv.fill(R::new(area.l, area.t, area.l + navw, area.b), th.bar);
    cx.cv.fill(R::new(area.l + navw, area.t, area.l + navw + 1, area.b), th.line);

    let f = cx.font(face, base, 400, false);
    let fb = cx.font(face, base, 600, false);
    let fh = cx.font(face, base + 5, 700, false);
    let fs = cx.font(face, (base - 1).max(7), 400, false);

    // Sidebar Settings header with bold Gear badge.
    let hdr = R::at(area.l + p(14), area.t + p(16), navw - p(28), p(30));
    icons::draw(&cx.cv, Kind::Gear, sq(R::at(hdr.l, hdr.t, p(22), hdr.h()), p(18)), th.accent);
    cx.cv.text_box(fb, R::new(hdr.l + p(28), hdr.t, hdr.r, hdr.b), "Settings", th.text, LEFT_VC);
    cx.cv.fill(R::new(area.l + p(14), hdr.b + p(8), area.l + navw - p(14), hdr.b + p(9)), mix(th.bar, th.line, 180));

    let nav_y0 = hdr.b + p(18);
    for (i, name) in NAV.iter().enumerate() {
        let r = R::at(area.l + p(10), nav_y0 + i as i32 * p(38), navw - p(20), p(34));
        let h = Hit::Nav(i as u8);
        let on = i as u8 == st.nav && st.q.trim().is_empty();
        if on {
            cx.cv.round(r, p(7), th.tab_on);
            cx.cv.round_aa(R::at(r.l + p(2), r.t + p(7), p(3), r.h() - p(14)), 1.5, th.accent, 255);
        } else if hover == Some(h) {
            cx.cv.round(r, p(7), th.hover);
        }
        let (fnt, col) = if on { (fb, th.text) } else { (f, th.muted) };
        cx.cv.text_box(fnt, R::new(r.l + p(14), r.t, r.r - p(6), r.b), name, col, LEFT_VC);
        cx.hit(r, h);
    }

    // Category title
    let searching = !st.q.trim().is_empty();
    let title = if searching { "Search results" } else { NAV.get(st.nav as usize).copied().unwrap_or("") };
    cx.cv.text_box(fh, g.title, title, th.text, LEFT_VC);
    cx.cv.fill(R::new(g.title.l, g.title.b + p(4), g.title.r, g.title.b + p(5)), mix(th.editor_bg, th.line, 180));

    // Search box with crisp Search icon
    let sb = g.search;
    cx.cv.round(sb, p(7), th.input);
    cx.cv.round_frame(sb, p(7), if searching { th.accent } else { th.line });
    icons::draw(&cx.cv, Kind::Search, sq(R::at(sb.l + p(6), sb.t, p(24), sb.h()), p(14)), if searching { th.accent } else { th.muted });
    let tr = R::new(sb.l + p(32), sb.t, sb.r - p(12), sb.b);
    let end = if st.q.is_empty() { 0 } else { cx.cv.width(f, st.q) };
    aether_core::ime::here((tr.l + end).min(tr.r) as f32, (tr.t + p(4)) as f32, (tr.b - p(4)) as f32);
    if st.q.is_empty() {
        cx.cv.text_box(f, tr, "Search settings…", th.muted, LEFT_VC);
    } else {
        cx.cv.text_box(f, tr, st.q, th.text, LEFT_VC);
    }

    // Scrollable list container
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
            cx.cv.round(R::new(list.l + p(6), r.t + p(1), list.r - p(10), r.b - p(1)), p(6), th.hover);
        }
        if i > 0 {
            cx.cv.fill(R::new(list.l + p(16), r.t, list.r - p(16), r.t + 1), mix(th.card, th.line, 180));
        }
        let ctl_w = match &e.ctrl {
            Ctrl::Drop(..) => p(228),
            Ctrl::Step(..) => p(186),
            Ctrl::Slide(_) => p(248),
            Ctrl::Toggle(..) => p(76),
            Ctrl::Button(..) => p(168),
            Ctrl::Swatch(_) => p(248),
            Ctrl::Value(_) => p(200),
            Ctrl::Info => 0,
        };
        let text_w = (r.w() - p(34) - ctl_w).max(p(80));
        let shown = if searching { format!("{} › {}", NAV[e.cat as usize], e.title) } else { e.title.to_string() };
        let cy = if e.hint.is_empty() { r.t + rh / 2 } else { r.t + p(22) };
        if e.modified {
            cx.cv.circle_aa(r.l as f32 + p(10) as f32, cy as f32, p(3) as f32, th.accent, 255);
        }
        if e.hint.is_empty() {
            cx.cv.text_box(f, R::at(r.l + p(18), r.t, text_w, rh), &shown, th.text, LEFT_VC);
        } else {
            cx.cv.text_box(fb, R::at(r.l + p(18), r.t + p(10), text_w, p(22)), &shown, th.text, LEFT_VC);
            cx.cv.text_box(fs, R::at(r.l + p(18), r.t + p(33), text_w, p(20)), &e.hint, th.muted, LEFT_VC | ELLIPSIS);
        }
        if !full {
            continue;
        }
        match &e.ctrl {
            Ctrl::Drop(id, text) => {
                let d = ctl(cx, r, p(206), p(30));
                dropdown(cx, f, d, text, *id, hover);
            }
            Ctrl::Step(dn, up, text) => stepper(cx, f, r, text, *dn, *up, hover),
            Ctrl::Slide(v) => {
                let sl = R::at(r.r - p(16) - p(164), r.t + (r.h() - p(24)) / 2, p(164), p(24));
                let val_txt = format!("{v} px");
                cx.cv.text_box(fs, R::new(sl.l - p(54), r.t, sl.l - p(10), r.b), &val_txt, th.muted, RIGHT_VC);
                slider(cx, sl, *v, PAD_MAX, CTL_PAD, hover == Some(Hit::Ctl(CTL_PAD)));
            }
            Ctrl::Toggle(id, on) => toggle(cx, r, *on, *id),
            Ctrl::Button(id, text) => {
                let b = ctl(cx, r, p(148), p(30));
                button(cx, f, b, text, *id, hover);
            }
            Ctrl::Swatch(c) => swatches(cx, r, *c, hover),
            Ctrl::Value(text) => cx.cv.text_box(f, R::new(r.r - p(16) - p(190), r.t, r.r - p(16), r.b), text, th.muted, RIGHT_VC),
            Ctrl::Info => {}
        }
    }
    cx.cv.unclip();

    // Crisp anti-aliased scroll thumb inside list when overflowing
    let content = content_h(st.items, dpi);
    if content > list.h() {
        let max = content - list.h();
        let track_h = (list.h() - p(12)).max(1);
        let thumb = (track_h * list.h() / content).max(p(28));
        let ty = list.t + p(6) + (track_h - thumb) * st.scroll.clamp(0, max) / max;
        cx.cv.round_aa(R::at(list.r - p(7), ty, p(4), thumb), p(2) as f32, mix(th.card, th.text, 95), 220);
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
        let step = px(self.dpi, 48) * delta / 120;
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
        if id == CTL_OPEN {
            return Next::OpenConfig;
        }
        match id {
            CTL_THEME | CTL_PRESET => self.open_overlay(overlay::Kind::Theme),
            CTL_FONT => self.open_overlay(overlay::Kind::Font),
            CTL_UI_FONT => self.open_overlay(overlay::Kind::UiFont),
            CTL_SIZE_DN | CTL_SIZE_UP => {
                let d = if id == CTL_SIZE_UP { 1 } else { -1 };
                let n = (self.cfg.font_size + d).clamp(SIZE_MIN, SIZE_MAX);
                self.set_cfg("editor", "size", &n.to_string());
            }
            CTL_UI_SIZE_DN | CTL_UI_SIZE_UP => {
                let d = if id == CTL_UI_SIZE_UP { 1 } else { -1 };
                let n = (self.cfg.ui_size + d).clamp(UI_SIZE_MIN, UI_SIZE_MAX);
                self.set_cfg("ui", "size", &n.to_string());
            }
            CTL_COMPACT => {
                let v = if self.cfg.compact_chrome { "false" } else { "true" };
                self.set_cfg("ui", "compact_chrome", v);
            }
            CTL_STATUS_BAR => {
                let v = if self.cfg.show_status { "false" } else { "true" };
                self.set_cfg("ui", "show_status", v);
            }
            CTL_FULL_WIDTH => self.toggle_full_width(),
            CTL_OVERSCROLL => {
                let v = if self.cfg.overscroll { "false" } else { "true" };
                self.set_cfg("editor", "overscroll", v);
            }
            CTL_HANGING => {
                let v = if self.cfg.hanging_indent { "false" } else { "true" };
                self.set_cfg("editor", "hanging_indent", v);
            }
            CTL_SMART_EDIT => {
                let v = if self.cfg.smart_edit { "false" } else { "true" };
                self.set_cfg("editor", "smart_edit", v);
            }
            CTL_LIVE_MD => {
                let v = if self.cfg.live_md { "false" } else { "true" };
                self.set_cfg("editor", "live_md", v);
            }
            CTL_SPLIT => {
                let on = !self.cfg.preview_on;
                self.set_cfg("preview", "on_start", if on { "true" } else { "false" });
                self.toggle_preview();
            }
            CTL_SPLIT_DN | CTL_SPLIT_UP => {
                let d = if id == CTL_SPLIT_UP { 5 } else { -5 };
                let n = (self.cfg.split + d).clamp(20, 80);
                self.cfg.split = n;
                self.set_cfg("preview", "split", &n.to_string());
                self.pcache = None;
                self.relayout();
                self.inval();
            }
            CTL_AUTOSAVE_DN | CTL_AUTOSAVE_UP => {
                let cur = self.cfg.autosave_ms as i32;
                let d = if id == CTL_AUTOSAVE_UP { 500 } else { -500 };
                let n = (cur + d).clamp(500, 10000);
                self.set_cfg("autosave", "delay_ms", &n.to_string());
            }
            CTL_WRAP => self.toggle_wrap(),
            CTL_NUMBERS => self.toggle_numbers(),
            CTL_AUTOSAVE => {
                let v = if self.cfg.autosave_files { "false" } else { "true" };
                self.set_cfg("autosave", "files", v);
            }
            CTL_RESET => {
                let def = Config::default();
                config::set("ui", "theme", config::theme_key(def.theme));
                config::set("ui", "accent", &config::hex(def.accent));
                config::set("ui", "font", &def.ui_font);
                config::set("ui", "size", &def.ui_size.to_string());
                config::set("ui", "show_status", if def.show_status { "true" } else { "false" });
                config::set("ui", "compact_chrome", if def.compact_chrome { "true" } else { "false" });
                config::set("editor", "font", &def.font);
                config::set("editor", "size", &def.font_size.to_string());
                config::set("editor", "padding", &def.pad.to_string());
                config::set("editor", "line_numbers", if def.line_numbers { "true" } else { "false" });
                config::set("editor", "wrap", if def.wrap { "true" } else { "false" });
                config::set("editor", "full_width", if def.full_width { "true" } else { "false" });
                config::set("editor", "overscroll", if def.overscroll { "true" } else { "false" });
                config::set("editor", "hanging_indent", if def.hanging_indent { "true" } else { "false" });
                config::set("editor", "smart_edit", if def.smart_edit { "true" } else { "false" });
                config::set("editor", "live_md", if def.live_md { "true" } else { "false" });
                config::set("preview", "on_start", if def.preview_on { "true" } else { "false" });
                config::set("preview", "split", &def.split.to_string());
                config::set("autosave", "delay_ms", &def.autosave_ms.to_string());
                config::set("autosave", "files", if def.autosave_files { "true" } else { "false" });
                self.cfg.split = def.split;
                self.reload();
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
