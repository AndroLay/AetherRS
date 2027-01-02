//! Colors and fonts of Task Manager.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::*;
use crate::canvas::{accent, rgb, Font};

#[derive(Clone, Copy)]
pub(super) struct Pal {
    pub surf: D2D1_COLOR_F,
    pub card: D2D1_COLOR_F,
    pub btn: D2D1_COLOR_F,
    pub hot: D2D1_COLOR_F,
    pub sel: D2D1_COLOR_F,
    pub field: D2D1_COLOR_F,
    pub text: D2D1_COLOR_F,
    pub sub: D2D1_COLOR_F,
    pub faint: D2D1_COLOR_F,
    pub line: D2D1_COLOR_F,
    pub row_line: D2D1_COLOR_F,
    pub card_stroke: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub on_accent: D2D1_COLOR_F,
    pub ok: D2D1_COLOR_F,
    pub warn: D2D1_COLOR_F,
    pub bad: D2D1_COLOR_F,
    pub leaf: D2D1_COLOR_F,
    /// Cell heat color (CPU/Memory/... columns): blended by tiered usage thresholds.
    pub heat: D2D1_COLOR_F,
}

/// Choose high-contrast foreground text (white vs obsidian ink) over an arbitrary accent color
/// using WCAG linearized relative luminance so active pills, checkmarks, and primary buttons
/// stay crisp in both Obsidian violet and bright system accent themes.
fn on_accent_for(c: D2D1_COLOR_F) -> D2D1_COLOR_F {
    let lin = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let lum = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
    if lum > 0.22 { rgb(12, 11, 25) } else { rgb(255, 255, 255) }
}

pub(super) fn palette(dark: bool) -> Pal {
    let a = accent(dark);
    let on_a = on_accent_for(a);
    // Every gray belongs to the accent color.
    let t = |lift: f32| aether_core::canvas::tint(dark, lift);
    if dark {
        Pal {
            surf: t(0.035),
            card: t(0.065),
            btn: t(0.095),
            hot: t(0.085),
            sel: t(0.12),
            field: t(0.06),
            text: rgb(255, 255, 255),
            sub: rgb(198, 198, 198),
            faint: rgb(120, 120, 120),
            line: t(0.11),
            row_line: t(0.075),
            card_stroke: t(0.10),
            accent: a,
            on_accent: on_a,
            ok: rgb(108, 203, 95),
            warn: rgb(245, 176, 65),
            bad: rgb(255, 138, 148),
            leaf: rgb(108, 203, 95),
            heat: a,
        }
    } else {
        Pal {
            surf: t(0.06),
            card: rgb(255, 255, 255),
            btn: rgb(253, 253, 253),
            hot: rgb(240, 240, 240),
            sel: rgb(232, 240, 250),
            field: rgb(255, 255, 255),
            text: rgb(26, 26, 26),
            sub: rgb(96, 96, 96),
            faint: rgb(156, 156, 156),
            line: rgb(229, 229, 229),
            row_line: rgb(237, 237, 237),
            card_stroke: rgb(232, 232, 232),
            accent: a,
            on_accent: on_a,
            ok: rgb(15, 123, 15),
            warn: rgb(194, 108, 0),
            bad: rgb(196, 43, 28),
            leaf: rgb(16, 124, 16),
            heat: a,
        }
    }
}

pub(super) struct Fonts {
    pub title: Font,
    pub h: Font,
    pub body: Font,
    /// Tabular monospace font for right-aligned live numeric columns (CPU %, Memory, Disk, Network, PID).
    pub num: Font,
    pub small: Font,
    pub tiny: Font,
    pub semi: Font,
    /// Group headers in the Processes list ("Apps (3)"): BodyLarge, regular weight.
    pub sec: Font,
    pub big: Font,
    pub kpi: Font,
    pub col_num: Font,
    pub icon: Font,
    pub icon_s: Font,
    pub icon_xs: Font,
    /// Window button glyphs (10 DIP like Windows 11).
    pub cap: Font,
}

pub(super) fn make_fonts(scale: f32) -> Fonts {
    let (ui, disp, ic) = ("Segoe UI Variable Text", "Segoe UI Variable Display", "Segoe Fluent Icons");
    let mono = if aether_core::glyphs::has_cascadia() { "Cascadia Mono" } else { "Consolas" };
    let (n, med, sb) = (FW_NORMAL.0 as i32, FW_MEDIUM.0 as i32, FW_SEMIBOLD.0 as i32);
    Fonts {
        title: Font::new(disp, 15.0, sb, false, scale),
        h: Font::new(disp, 14.0, sb, false, scale),
        body: Font::new(ui, 12.5, n, false, scale),
        num: Font::new(mono, 11.5, n, false, scale),
        small: Font::new(ui, 11.5, n, false, scale),
        tiny: Font::new(ui, 11.0, n, false, scale),
        semi: Font::new(ui, 12.5, sb, false, scale),
        sec: Font::new(ui, 15.5, sb, false, scale),
        big: Font::new(disp, 24.0, sb, false, scale),
        kpi: Font::new(disp, 20.0, med, false, scale),
        col_num: Font::new(disp, 19.0, n, false, scale),
        icon: Font::new(ic, 16.0, n, true, scale),
        icon_s: Font::new(ic, 13.0, n, true, scale),
        icon_xs: Font::new(ic, 9.0, n, true, scale),
        cap: Font::new(ic, 10.0, n, true, scale),
    }
}

pub(super) fn resolve_dark(theme_mode: u8) -> bool {
    if let Some(dark) = aether_core::contrast::dark() {
        return dark;
    }
    match theme_mode {
        1 => false,
        2 => true,
        _ => {
            let st = crate::ini::IniStore::new();
            match st.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
                "light" => false,
                "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
                _ => true,
            }
        }
    }
}
