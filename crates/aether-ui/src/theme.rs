//! Live adaptive theme tokens sourced from `aether-theme` and `settings.ini`.
//!
//! Eliminates hardcoded cyan highlights and disconnected black title bars permanently:
//! every `aether-ui` app draws the exact same deep indigo-Mica surface and live accent
//! as `aethersettings.exe`.

use aether_core::app_frame::want_dark;
use aether_core::contrast::{self, Contrast};
use aether_core::ini::IniStore;
use aether_theme::{contrast_on_accent, harmonize_accent};
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;

use crate::render::Color;

/// Complete visual token set for one frame (Dark or Light + live system/wallpaper accent).
#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    pub dark: bool,
    pub accent_rgb: (u8, u8, u8),
    /// Window backdrop top-left & bottom-right gradient (deep indigo-Mica aesthetic).
    pub bg_top: Color,
    pub bg_bottom: Color,
    pub sidebar_bg: Color,
    pub sidebar_border: Color,
    pub card_bg: Color,
    pub card_hover: Color,
    pub card_border: Color,
    pub input_bg: Color,
    pub input_border: Color,
    pub glass_bg: Color,
    pub glass_border: Color,
    pub pill_bg: Color,
    pub pill_hover: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub accent_ink: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
    pub scrim_dark: Color,
    pub focus_ring: Color,
    pub radius_card: f32,
    pub radius_control: f32,
    pub radius_pill: f32,
}

impl ThemeTokens {
    /// Load live dark/light mode and adaptive accent from `settings.ini` + Windows DWM.
    pub fn load_live() -> Self {
        let dark = want_dark();
        if let Some(c) = contrast::now() {
            return Self::from_contrast(dark, &c);
        }
        let accent_rgb = resolve_accent_rgb(dark);
        Self::from_mode_and_accent(dark, accent_rgb)
    }

    /// The live colors for a window that has chosen dark or light itself. A contrast theme decides for everybody.
    pub fn for_mode(dark: bool) -> Self {
        let live = Self::load_live();
        if live.dark == dark || contrast::now().is_some() {
            live
        } else {
            Self::from_mode_and_accent(dark, live.accent_rgb)
        }
    }

    /// The colors of a contrast theme of Windows: no veils, and a line around everything that stands out.
    pub fn from_contrast(dark: bool, c: &Contrast) -> Self {
        let own = |c: aether_core::canvas::Color| Color { r: c.r, g: c.g, b: c.b, a: c.a };
        let (ground, ink, mark) = (own(c.ground), own(c.ink), own(c.mark));
        let (hover, sign) = (own(c.soft(0.2)), |r, g, b| own(c.readable(aether_core::canvas::rgb(r, g, b))));
        let m = contrast::hex(c.mark);
        let usual = Self::from_mode_and_accent(dark, ((m >> 16) as u8, (m >> 8) as u8, m as u8));
        Self {
            accent_rgb: ((m >> 16) as u8, (m >> 8) as u8, m as u8),
            bg_top: ground,
            bg_bottom: ground,
            sidebar_bg: ground,
            sidebar_border: ink,
            card_bg: ground,
            card_hover: hover,
            card_border: ink,
            input_bg: ground,
            input_border: ink,
            glass_bg: ground,
            glass_border: ink,
            pill_bg: own(c.soft(0.12)),
            pill_hover: hover,
            text_primary: ink,
            text_secondary: ink,
            text_muted: own(c.faint),
            accent: mark,
            accent_hover: mark,
            accent_soft: own(c.chosen()),
            accent_ink: own(c.on_mark),
            danger: sign(239, 98, 108),
            success: sign(74, 212, 146),
            warning: sign(245, 190, 74),
            focus_ring: mark,
            ..usual
        }
    }

    /// Construct a deterministic token set for any dark/light mode and base RGB accent.
    pub fn from_mode_and_accent(dark: bool, raw_rgb: (u8, u8, u8)) -> Self {
        let (ar, ag, ab) = harmonize_accent(raw_rgb.0, raw_rgb.1, raw_rgb.2, dark);
        let (ir, ig, ib) = contrast_on_accent(ar, ag, ab);
        let accent = Color::rgb(ar, ag, ab);
        let accent_hover = Color::rgb(
            ar.saturating_add(if dark { 18 } else { 0 })
                .saturating_sub(if dark { 0 } else { 14 }),
            ag.saturating_add(if dark { 18 } else { 0 })
                .saturating_sub(if dark { 0 } else { 14 }),
            ab.saturating_add(if dark { 18 } else { 0 })
                .saturating_sub(if dark { 0 } else { 14 }),
        );
        let accent_soft = Color::rgba(ar, ag, ab, if dark { 0.20 } else { 0.14 });
        let accent_ink = Color::rgb(ir, ig, ib);

        let corner_scale = match aether_core::corners::part() {
            0 => 0.0,
            1 => 0.7,
            _ => 1.0,
        };

        if dark {
            Self {
                dark: true,
                accent_rgb: (ar, ag, ab),
                bg_top: Color::rgb(19, 16, 37),
                bg_bottom: Color::rgb(12, 11, 25),
                sidebar_bg: Color::rgba(18, 16, 34, 0.94),
                sidebar_border: Color::rgba(255, 255, 255, 0.07),
                card_bg: Color::rgba(35, 32, 58, 0.72),
                card_hover: Color::rgba(46, 42, 76, 0.86),
                card_border: Color::rgba(255, 255, 255, 0.09),
                input_bg: Color::rgba(15, 13, 30, 0.74),
                input_border: Color::rgba(255, 255, 255, 0.11),
                glass_bg: Color::rgba(26, 23, 46, 0.92),
                glass_border: Color::rgba(255, 255, 255, 0.14),
                pill_bg: Color::rgba(255, 255, 255, 0.07),
                pill_hover: Color::rgba(255, 255, 255, 0.13),
                text_primary: Color::rgb(244, 242, 255),
                text_secondary: Color::rgb(183, 177, 211),
                text_muted: Color::rgb(131, 125, 163),
                accent,
                accent_hover,
                accent_soft,
                accent_ink,
                danger: Color::rgb(239, 98, 108),
                success: Color::rgb(74, 212, 146),
                warning: Color::rgb(245, 190, 74),
                scrim_dark: Color::rgba(6, 7, 14, 0.76),
                focus_ring: Color::rgba(ar, ag, ab, 0.90),
                radius_card: 12.0 * corner_scale,
                radius_control: 8.0 * corner_scale,
                radius_pill: 999.0,
            }
        } else {
            Self {
                dark: false,
                accent_rgb: (ar, ag, ab),
                bg_top: Color::rgb(229, 237, 253),
                bg_bottom: Color::rgb(238, 243, 253),
                sidebar_bg: Color::rgba(255, 255, 255, 0.65),
                sidebar_border: Color::rgba(20, 24, 46, 0.08),
                card_bg: Color::rgba(255, 255, 255, 0.86),
                card_hover: Color::rgba(255, 255, 255, 0.98),
                card_border: Color::rgba(20, 24, 46, 0.10),
                input_bg: Color::rgba(255, 255, 255, 0.92),
                input_border: Color::rgba(20, 24, 46, 0.14),
                glass_bg: Color::rgba(252, 252, 255, 0.95),
                glass_border: Color::rgba(20, 24, 46, 0.14),
                pill_bg: Color::rgba(20, 24, 46, 0.06),
                pill_hover: Color::rgba(20, 24, 46, 0.11),
                text_primary: Color::rgb(22, 24, 38),
                text_secondary: Color::rgb(74, 79, 104),
                text_muted: Color::rgb(116, 122, 148),
                accent,
                accent_hover,
                accent_soft,
                accent_ink,
                danger: Color::rgb(206, 52, 66),
                success: Color::rgb(26, 148, 92),
                warning: Color::rgb(198, 134, 16),
                scrim_dark: Color::rgba(10, 12, 22, 0.72),
                focus_ring: Color::rgba(ar, ag, ab, 0.88),
                radius_card: 12.0 * corner_scale,
                radius_control: 8.0 * corner_scale,
                radius_pill: 999.0,
            }
        }
    }
}

fn resolve_accent_rgb(dark: bool) -> (u8, u8, u8) {
    let ini = IniStore::new();
    if let Some(hex) = ini.get("shell", "accent") {
        if let Some(rgb) = parse_hex_rgb(&hex) {
            return rgb;
        }
    }
    let mut argb = 0u32;
    let mut opaque = windows::core::BOOL(0);
    // SAFETY: local out-parameters.
    if unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.is_ok() {
        let r = ((argb >> 16) & 0xFF) as u8;
        let g = ((argb >> 8) & 0xFF) as u8;
        let b = (argb & 0xFF) as u8;
        // Guard against purely gray/black DWM colorization; default to signature indigo-violet.
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if max.saturating_sub(min) >= 24 {
            return (r, g, b);
        }
    }
    if dark {
        (124, 116, 248) // Signature AetherRS indigo-violet
    } else {
        (91, 82, 214)
    }
}

/// Parse `#RRGGBB` or `RRGGBB` hex string into `(r, g, b)`.
pub fn parse_hex_rgb(raw: &str) -> Option<(u8, u8, u8)> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(s.get(0..2)?, 16).ok()?;
    let g = u8::from_str_radix(s.get(2..4)?, 16).ok()?;
    let b = u8::from_str_radix(s.get(4..6)?, 16).ok()?;
    Some((r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing_and_tokens() {
        assert_eq!(parse_hex_rgb("#8B5CF6"), Some((139, 92, 246)));
        assert_eq!(parse_hex_rgb("invalid"), None);
        let dark = ThemeTokens::from_mode_and_accent(true, (124, 116, 248));
        let light = ThemeTokens::from_mode_and_accent(false, (124, 116, 248));
        assert!(dark.dark && !light.dark);
        assert!(dark.text_primary.r > 0.9 && light.text_primary.r < 0.2);
    }
}
