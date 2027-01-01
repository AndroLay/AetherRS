//! The palettes of Dark Mica, Light Mica and Custom. Every color is 0xRRGGBB.
use crate::notepad::config::{Config, ThemeKind};
use crate::notepad::gfx::{lum, mix};
use aether_core::contrast::{self, Contrast};

/// UI colors. Derived values (current, hover, etc.) are worked out in `Theme::new`.
#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    pub editor_bg: u32,
    pub editor_fg: u32,
    pub current: u32,
    pub title: u32,
    pub tab_on: u32,
    pub tab_off: u32,
    pub bar: u32,
    pub status: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub heading: u32,
    pub code: u32,
    pub code_bg: u32,
    pub link: u32,
    pub pv_bg: u32,
    pub pv_fg: u32,
    pub find_bg: u32,
    pub hit: u32,
    pub hit_cur: u32,
    pub hover: u32,
    pub card: u32,
    pub line: u32,
    pub input: u32,
    pub sel: u32,
}

/// The base palette of dark or light mode.
struct Pal {
    title: u32,
    tab_on: u32,
    tab_off: u32,
    bar: u32,
    status: u32,
    text: u32,
    muted: u32,
    heading: u32,
    code: u32,
    code_bg: u32,
    find_bg: u32,
    hit: u32,
    hit_cur: u32,
}

/// Neutral surfaces, like the other AetherRS apps.
const AETHER_DARK: Pal = Pal {
    title: 0x0C0B19,
    tab_on: 0x1E1B35,
    tab_off: 0x141225,
    bar: 0x110F20,
    status: 0x0C0B19,
    text: 0xF4F2FF,
    muted: 0xB7B1D3,
    heading: 0x7DB7F0,
    code: 0xE9A36B,
    code_bg: 0x1A182D,
    find_bg: 0x1A182D,
    hit: 0x5B4B17,
    hit_cur: 0xA07C1E,
};

const AETHER_LIGHT: Pal = Pal {
    title: 0xEEF3FD,
    tab_on: 0xFFFFFF,
    tab_off: 0xE0E9F9,
    bar: 0xF6F9FE,
    status: 0xEEF3FD,
    text: 0x16181D,
    muted: 0x5C6473,
    heading: 0x1F5FA8,
    code: 0xA5490B,
    code_bg: 0xEDF2FB,
    find_bg: 0xF3F7FE,
    hit: 0xFFE8A3,
    hit_cur: 0xF5B93A,
};

const DARK: Pal = Pal {
    title: 0x1F2330,
    tab_on: 0x2F3034,
    tab_off: 0x252935,
    bar: 0x2A3142,
    status: 0x252A3A,
    text: 0xEDEDED,
    muted: 0x9AA0AC,
    heading: 0x7DB7F0,
    code: 0xE9A36B,
    code_bg: 0x2D2D2D,
    find_bg: 0x2A2F3C,
    hit: 0x5B4B17,
    hit_cur: 0xA07C1E,
};

const LIGHT: Pal = Pal {
    title: 0xDCE9F1,
    tab_on: 0xF1F6FC,
    tab_off: 0xE0E9EE,
    bar: 0xEBF5FE,
    status: 0xEBEDFA,
    text: 0x1E1E1E,
    muted: 0x6B6760,
    heading: 0x1F5FA8,
    code: 0xB5530F,
    code_bg: 0xEFE7D6,
    find_bg: 0xEFF5F5,
    hit: 0xFFE8A3,
    hit_cur: 0xF5B93A,
};

impl Theme {
    /// The colors of a contrast theme of Windows. It goes before what was chosen in Notepad.
    fn contrast(c: &Contrast) -> Theme {
        let [ground, ink, mark] = [c.ground, c.ink, c.mark].map(contrast::hex);
        let [soft, hot, chosen] = [c.soft(0.12), c.soft(0.2), c.chosen()].map(contrast::hex);
        Theme {
            dark: lum(ground) <= 128,
            editor_bg: ground,
            editor_fg: ink,
            current: soft,
            title: ground,
            tab_on: chosen,
            tab_off: ground,
            bar: ground,
            status: ground,
            text: ink,
            muted: ink,
            accent: mark,
            heading: ink,
            code: ink,
            code_bg: soft,
            link: mark,
            pv_bg: ground,
            pv_fg: ink,
            find_bg: ground,
            hit: soft,
            hit_cur: chosen,
            hover: hot,
            card: ground,
            line: ink,
            input: soft,
            sel: chosen,
        }
    }

    /// Builds the palette from the settings. Custom uses the editor and preview colors from the file.
    pub fn new(cfg: &Config) -> Theme {
        if let Some(c) = contrast::dark().and_then(|_| contrast::now()) {
            return Theme::contrast(&c);
        }
        let dark = match cfg.theme {
            ThemeKind::Auto => crate::app_frame::want_dark(),
            ThemeKind::Dark => true,
            ThemeKind::Light => false,
            ThemeKind::Custom => lum(cfg.ed_bg) <= 128,
        };
        let (bg, fg, pbg, pfg) = match cfg.theme {
            ThemeKind::Custom => (cfg.ed_bg, cfg.ed_fg, cfg.pv_bg, cfg.pv_fg),
            ThemeKind::Auto if dark => (0x1C1C1F, 0xEDEDEF, 0x1C1C1F, 0xEDEDEF),
            ThemeKind::Auto => (0xFFFFFF, 0x1A1C20, 0xFFFFFF, 0x1A1C20),
            _ if dark => (0x110F20, 0xEDEDED, 0x110F20, 0xEDEDED),
            _ => (0xFBF5E5, 0x1E1E1E, 0xFBF5E5, 0x1E1E1E),
        };
        let auto = cfg.theme == ThemeKind::Auto;
        let p = match (auto, dark) {
            (true, true) => &AETHER_DARK,
            (true, false) => &AETHER_LIGHT,
            (false, true) => &DARK,
            (false, false) => &LIGHT,
        };
        let accent = if auto {
            let (r, g, b) = crate::app_frame::adaptive_accent(dark);
            (r as u32) << 16 | (g as u32) << 8 | b as u32
        } else {
            cfg.accent
        };
        Theme {
            dark,
            editor_bg: bg,
            editor_fg: fg,
            current: mix(bg, fg, 14),
            title: p.title,
            tab_on: p.tab_on,
            tab_off: p.tab_off,
            bar: p.bar,
            status: p.status,
            text: p.text,
            muted: p.muted,
            accent,
            heading: p.heading,
            code: p.code,
            code_bg: p.code_bg,
            link: p.heading,
            pv_bg: pbg,
            pv_fg: pfg,
            find_bg: p.find_bg,
            hit: p.hit,
            hit_cur: p.hit_cur,
            hover: mix(p.bar, p.text, 30),
            card: mix(bg, fg, 10),
            line: mix(bg, fg, 34),
            input: mix(bg, fg, 18),
            sel: mix(bg, accent, 90),
        }
    }
}
