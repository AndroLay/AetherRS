//! Light or dark, the accent color, and all colors that follow from them.

use crate::contrast;
use crate::reg;
use crate::drawing::rgba;
use crate::prefs::{GLASS, Glass, THEME_PREF};
use crate::prelude::*;
use crate::ui_logic::{W12Rgb8, w12_tint_surface};

/// Surfaces take a little of the wallpaper's color.
pub static WALLPAPER_TINT: SyncCell<Cell<W12Rgb8>> =
    SyncCell::new(Cell::new(W12Rgb8 { r: 0, g: 120, b: 212 }));

/// The theme's base colors for veil and panel.
pub static THEME_VEIL_BASE: SyncCell<Cell<D2D1_COLOR_F>> = SyncCell::new(Cell::new(ZERO_COLOR));
pub static THEME_PANEL_BASE: SyncCell<Cell<D2D1_COLOR_F>> = SyncCell::new(Cell::new(ZERO_COLOR));
pub(super) const ZERO_COLOR: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

/// The palette: 22 colors. Don't keep `PALETTE` borrowed while calling Win32 or anything else that touches it.
#[derive(Clone, Copy)]
pub struct Palette {
    pub text: D2D1_COLOR_F,
    pub sub: D2D1_COLOR_F,
    pub sub2: D2D1_COLOR_F,
    pub glyph: D2D1_COLOR_F,
    pub veil: D2D1_COLOR_F,
    pub panel: D2D1_COLOR_F,
    pub hover: D2D1_COLOR_F,
    pub press: D2D1_COLOR_F,
    pub active: D2D1_COLOR_F,
    pub sep: D2D1_COLOR_F,
    pub line: D2D1_COLOR_F,
    pub dot: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub flash: D2D1_COLOR_F,
    pub chip: D2D1_COLOR_F,
    pub chip_hover: D2D1_COLOR_F,
    pub track: D2D1_COLOR_F,
    pub accent_ink: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub accent_line: D2D1_COLOR_F,
    pub glow: D2D1_COLOR_F,
    pub shadow: D2D1_COLOR_F,
}

impl Palette {
    pub const ZERO: Palette = Palette {
        text: ZERO_COLOR,
        sub: ZERO_COLOR,
        sub2: ZERO_COLOR,
        glyph: ZERO_COLOR,
        veil: ZERO_COLOR,
        panel: ZERO_COLOR,
        hover: ZERO_COLOR,
        press: ZERO_COLOR,
        active: ZERO_COLOR,
        sep: ZERO_COLOR,
        line: ZERO_COLOR,
        dot: ZERO_COLOR,
        accent: ZERO_COLOR,
        flash: ZERO_COLOR,
        chip: ZERO_COLOR,
        chip_hover: ZERO_COLOR,
        track: ZERO_COLOR,
        accent_ink: ZERO_COLOR,
        accent_soft: ZERO_COLOR,
        accent_line: ZERO_COLOR,
        glow: ZERO_COLOR,
        shadow: ZERO_COLOR,
    };
}

/// The palette in use.
pub static PALETTE: SyncCell<RefCell<Palette>> = SyncCell::new(RefCell::new(Palette::ZERO));

/// Mica glass (unless a full-screen picture is used), palette, then accent.
pub fn load_theme() {
    contrast::load();
    if !MICA_FULLSCREEN_SNAPSHOT.get() {
        GLASS_OK.set(crate::hooks::mica_load());
    }
    let light = match contrast::now() {
        Some(h) => !h.is_dark(),
        None => THEME_PREF.get() == 2 || (THEME_PREF.get() == 0 && windows_uses_light()),
    };
    LIGHT.set(light);
    {
        let mut p = PALETTE.borrow_mut();
        if light {
            let text = rgba(23, 24, 42, 1.0);
            p.text = text;
            p.glyph = text;
            p.sub = rgba(23, 24, 42, 0.70);
            p.sub2 = rgba(23, 24, 42, 0.54);
            p.veil = rgba(251, 250, 254, 0.88);
            p.panel = rgba(252, 251, 255, 0.95);
            p.hover = rgba(40, 24, 96, 0.08);
            p.press = rgba(40, 24, 96, 0.05);
            p.active = rgba(40, 24, 96, 0.06);
            p.sep = rgba(40, 24, 96, 0.12);
            p.line = rgba(40, 24, 96, 0.10);
            p.chip = rgba(40, 24, 96, 0.05);
            p.chip_hover = rgba(40, 24, 96, 0.09);
            p.track = rgba(40, 24, 96, 0.13);
            p.shadow = rgba(72, 40, 140, 0.16);
        } else {
            let text = rgba(242, 243, 250, 1.0);
            p.text = text;
            p.glyph = text;
            p.sub = rgba(232, 235, 250, 0.72);
            p.sub2 = rgba(232, 235, 250, 0.54);
            p.veil = rgba(18, 22, 50, 0.86);
            p.panel = rgba(21, 26, 58, 0.95);
            p.hover = rgba(255, 255, 255, 0.11);
            p.press = rgba(255, 255, 255, 0.07);
            p.active = rgba(255, 255, 255, 0.08);
            p.sep = rgba(255, 255, 255, 0.12);
            p.line = rgba(255, 255, 255, 0.09);
            p.chip = rgba(255, 255, 255, 0.06);
            p.chip_hover = rgba(255, 255, 255, 0.11);
            p.track = rgba(255, 255, 255, 0.14);
            p.shadow = rgba(2, 4, 20, 0.46);
        }
        if let Some(h) = contrast::now() {
            let part = |a: f32| D2D1_COLOR_F { a, ..h.ink };
            (p.text, p.glyph, p.sub, p.sub2) = (h.ink, h.ink, h.ink, h.ink);
            (p.veil, p.panel) = (h.ground, h.ground);
            (p.sep, p.line, p.track) = (h.ink, h.ink, h.faint);
            // Seen as lines: around what can be pressed, and in the color of the mark below the pointer.
            (p.chip, p.active) = (part(0.10), part(0.10));
            (p.hover, p.press, p.chip_hover) = (D2D1_COLOR_F { a: 0.2, ..h.mark }, part(0.10), D2D1_COLOR_F { a: 0.2, ..h.mark });
            p.shadow = ZERO_COLOR;
        }
        let veil = p.veil;
        let panel = p.panel;
        THEME_VEIL_BASE.set(veil);
        THEME_PANEL_BASE.set(panel);
    }
    apply_wallpaper_surface_tint();
    load_accent_colors();
}

/// 1 when the registry can't be read.
pub fn windows_uses_light() -> bool {
    reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "SystemUsesLightTheme",
    )
    .unwrap_or(1)
        != 0
}

/// Windows "Transparency effects" (Settings > Personalization > Colors). On when unreadable.
pub fn windows_transparency() -> bool {
    reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    )
    .unwrap_or(1)
        != 0
}

/// Glass on the dock and panels: `[shell] glass` and Windows' Transparency effects (off = solid, as in Windows). None in a
/// contrast theme.
pub fn glass_wanted() -> bool {
    contrast::now().is_none() && GLASS.get() != Glass::Off && windows_transparency()
}

/// Linear interpolation, alpha 1.0.
pub fn accent_tint(base: D2D1_COLOR_F, target: D2D1_COLOR_F, amount: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: base.r + (target.r - base.r) * amount,
        g: base.g + (target.g - base.g) * amount,
        b: base.b + (target.b - base.b) * amount,
        a: 1.0,
    }
}

/// The colours for what stands directly on the wallpaper, without a card: `bright` is the wallpaper there, `light` the
/// theme. At night nothing is pure white, so that it doesn't dazzle.
pub fn on_wallpaper(mut p: Palette, bright: bool, light: bool) -> Palette {
    if contrast::now().is_some() {
        return p;
    }
    let ink = match (bright, light) {
        (false, true) => rgba(255, 255, 255, 0.96),
        (false, false) => rgba(232, 236, 242, 0.92),
        (true, true) => rgba(20, 24, 31, 0.94),
        (true, false) => rgba(24, 29, 38, 0.90),
    };
    let part = |a: f32| D2D1_COLOR_F { a: ink.a * a, ..ink };
    let (second, track) = if light { (0.68, 0.22) } else { (0.62, 0.18) };
    (p.text, p.glyph) = (ink, ink);
    (p.sub, p.sub2) = (part(second), part(second * 0.78));
    (p.track, p.line, p.sep) = (part(track), part(track * 0.8), part(track * 0.8));
    (p.chip, p.chip_hover) = (part(0.10), part(0.18));
    (p.hover, p.press, p.active) = (part(0.12), part(0.08), part(0.09));
    let accent = p.accent;
    accents_into(&mut p, accent, bright);
    p
}

/// `c` with this part of its saturation taken away; its brightness stays.
pub fn calmer(c: D2D1_COLOR_F, part: f32) -> D2D1_COLOR_F {
    let grey = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    let mix = |v: f32| v + (grey - v) * part;
    D2D1_COLOR_F { r: mix(c.r), g: mix(c.g), b: mix(c.b), a: c.a }
}

/// The accent color and the shades made from it.
pub fn load_accent_colors() {
    let light = LIGHT.get();
    let (ar, ag, ab) = crate::app_frame::adaptive_accent(!light);
    let accent = rgba(ar as i32, ag as i32, ab as i32, 1.0);
    accents_into(&mut PALETTE.borrow_mut(), accent, light);
}

/// One accent color and the shades made from it.
pub fn accents_into(p: &mut Palette, accent: D2D1_COLOR_F, light: bool) {
    if let Some(h) = contrast::now() {
        (p.accent, p.accent_ink, p.accent_line, p.flash, p.dot) = (h.mark, h.mark, h.mark, h.mark, h.mark);
        (p.accent_soft, p.glow) = (D2D1_COLOR_F { a: 0.2, ..h.mark }, ZERO_COLOR);
        return;
    }
    let luminance = 0.2126 * accent.r + 0.7152 * accent.g + 0.0722 * accent.b;
    let shade = if light {
        if luminance > 0.52 { 0.38 } else { 0.12 }
    } else if luminance < 0.45 {
        0.36
    } else {
        0.12
    };
    let target = if light {
        rgba(0, 0, 0, 1.0)
    } else {
        rgba(255, 255, 255, 1.0)
    };
    let accent_ink = accent_tint(accent, target, shade);
    p.accent = accent;
    p.accent_ink = accent_ink;
    p.accent_soft = D2D1_COLOR_F { a: if light { 0.10 } else { 0.20 }, ..accent };
    p.accent_line = D2D1_COLOR_F { a: if light { 0.45 } else { 0.55 }, ..accent_ink };
    p.glow = D2D1_COLOR_F { a: if light { 0.16 } else { 0.30 }, ..accent };
    p.flash = D2D1_COLOR_F { a: 0.55, ..accent };
    p.dot = accent_ink;
}

/// rounded and clamped to 0–255.
pub fn color_channel8(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Keeps the alpha of `base`.
pub fn wallpaper_tinted_surface(base: D2D1_COLOR_F, amount: u8) -> D2D1_COLOR_F {
    let surface = W12Rgb8 {
        r: color_channel8(base.r),
        g: color_channel8(base.g),
        b: color_channel8(base.b),
    };
    let rgb = w12_tint_surface(surface, WALLPAPER_TINT.get(), amount);
    D2D1_COLOR_F {
        r: rgb.r as f32 / 255.0,
        g: rgb.g as f32 / 255.0,
        b: rgb.b as f32 / 255.0,
        a: base.a,
    }
}

/// Tints the surfaces with the wallpaper's color.
pub fn apply_wallpaper_surface_tint() {
    if contrast::now().is_some() {
        return;
    }
    let light = LIGHT.get();
    let glass = GLASS_OK.get();
    let clear = glass && !light && GLASS.get() == Glass::Light;
    let (veil, panel) = if clear {
        (wallpaper_tinted_surface(rgba(46, 54, 66, 1.0), 40), wallpaper_tinted_surface(rgba(36, 42, 54, 1.0), 40))
    } else {
        (
            wallpaper_tinted_surface(THEME_VEIL_BASE.get(), if light { 28 } else { 72 }),
            wallpaper_tinted_surface(THEME_PANEL_BASE.get(), if light { 22 } else { 56 }),
        )
    };
    let mut p = PALETTE.borrow_mut();
    p.veil = veil;
    p.panel = panel;
    if glass {
        p.veil.a = if light { 0.70 } else if clear { 0.52 } else { 0.66 };
        p.panel.a = if light { 0.82 } else { 0.80 };
    }
}

pub static LIGHT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static GLASS_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static MICA_FULLSCREEN_SNAPSHOT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
