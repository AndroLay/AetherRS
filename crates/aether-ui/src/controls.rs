//! Reusable higher-level form & chrome controls with per-app immutable `ControlStyle` overrides.
//!
//! Every control inherits `ThemeTokens` by default, while allowing any individual app to override
//! corner radius, accent color, surface fill, or density cleanly via a lightweight `ControlStyle`
//! value — zero global state, zero cross-app leakage, zero heap allocation.

use crate::icons::IconId;
use crate::layout::Rect;
use crate::render::{Color, DrawCtx, FontSpec, TextAlign};
use crate::theme::ThemeTokens;

/// Immutable per-call style override layered over `ThemeTokens`.
/// Changing any field in one app never mutates global theme state or impacts sibling apps.
#[derive(Clone, Copy, Debug, Default)]
pub struct ControlStyle {
    pub accent: Option<Color>,
    pub surface: Option<Color>,
    pub surface_hover: Option<Color>,
    pub border: Option<Color>,
    pub radius: Option<f32>,
    pub dense: bool,
}

impl ControlStyle {
    pub const DEFAULT: Self = Self {
        accent: None,
        surface: None,
        surface_hover: None,
        border: None,
        radius: None,
        dense: false,
    };

    #[inline]
    pub const fn with_accent(mut self, c: Color) -> Self {
        self.accent = Some(c);
        self
    }

    #[inline]
    pub const fn with_radius(mut self, rad: f32) -> Self {
        self.radius = Some(rad);
        self
    }

    #[inline]
    pub const fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    #[inline]
    fn accent_of(&self, t: &ThemeTokens) -> Color {
        self.accent.unwrap_or(t.accent)
    }

    #[inline]
    fn surface_of(&self, t: &ThemeTokens) -> Color {
        self.surface.unwrap_or(t.card_bg)
    }

    #[inline]
    fn surface_hover_of(&self, t: &ThemeTokens) -> Color {
        self.surface_hover.unwrap_or(t.card_hover)
    }

    #[inline]
    fn border_of(&self, t: &ThemeTokens) -> Color {
        self.border.unwrap_or(t.card_border)
    }

    #[inline]
    fn radius_of(&self, t: &ThemeTokens) -> f32 {
        self.radius.unwrap_or(t.radius_control)
    }
}

/// Semantic tone for inline status badges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeTone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// Draw a Windows 11-style pill toggle switch (`checked` right, unchecked left).
pub fn draw_toggle(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    style: &ControlStyle,
    r: Rect,
    checked: bool,
    hovered: bool,
    focused: bool,
) {
    let h = r.h.clamp(18.0, 26.0);
    let w = (h * 1.95).min(r.w);
    let track = Rect::new(r.x, r.center_y() - h * 0.5, w, h);
    let rad = h * 0.5;
    let accent = style.accent_of(theme);

    if checked {
        let bg = if hovered { accent.with_alpha(0.88) } else { accent };
        dc.fill_rounded(track, rad, bg);
    } else {
        let bg = if hovered { style.surface_hover_of(theme) } else { theme.input_bg };
        dc.fill_rounded(track, rad, bg);
        dc.stroke_rounded(track, rad, style.border_of(theme), 1.1);
    }

    if focused {
        dc.stroke_rounded(
            Rect::new(track.x - 2.0, track.y - 2.0, track.w + 4.0, track.h + 4.0),
            rad + 2.0,
            theme.focus_ring,
            1.8,
        );
    }

    let knob_d = if hovered { h - 6.0 } else { h - 7.5 };
    let pad = (h - knob_d) * 0.5;
    let kx = if checked { track.right() - pad - knob_d } else { track.x + pad };
    let knob = Rect::new(kx, track.y + pad, knob_d, knob_d);
    let knob_col = if checked { theme.accent_ink } else { theme.text_secondary };
    dc.fill_rounded(knob, knob_d * 0.5, knob_col);
}

/// Draw a compact status badge pill.
pub fn draw_badge(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    style: &ControlStyle,
    r: Rect,
    label: &str,
    tone: BadgeTone,
) {
    let (bg, fg) = match tone {
        BadgeTone::Neutral => (theme.pill_bg, theme.text_secondary),
        BadgeTone::Accent => (theme.accent_soft, style.accent_of(theme)),
        BadgeTone::Success => (theme.success.with_alpha(0.16), theme.success),
        BadgeTone::Warning => (theme.warning.with_alpha(0.18), theme.warning),
        BadgeTone::Danger => (Color::rgba(239, 68, 68, 0.18), theme.danger),
    };
    dc.fill_rounded(r, r.h * 0.5, bg);
    dc.draw_text(label, r, FontSpec::small().aligned(TextAlign::Center), fg);
}

/// Draw a consistent section heading with optional quiet subtitle.
pub fn draw_section_header(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    style: &ControlStyle,
    r: Rect,
    title: &str,
    subtitle: Option<&str>,
) {
    let title_h = if style.dense { 20.0 } else { 24.0 };
    dc.draw_text(
        title,
        Rect::new(r.x, r.y, r.w, title_h),
        FontSpec::heading(),
        theme.text_primary,
    );
    if let Some(sub) = subtitle {
        dc.draw_text(
            sub,
            Rect::new(r.x, r.y + title_h + 2.0, r.w, (r.h - title_h - 2.0).max(16.0)),
            FontSpec::small(),
            theme.text_muted,
        );
    }
}

/// Draw a standard interactive list / settings row with leading icon, title, optional subtitle,
/// and optional right-aligned trailing text.
#[allow(clippy::too_many_arguments)]
pub fn draw_list_row(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    style: &ControlStyle,
    r: Rect,
    icon: Option<IconId>,
    title: &str,
    subtitle: Option<&str>,
    trailing: Option<&str>,
    selected: bool,
    hovered: bool,
) {
    let rad = style.radius_of(theme);
    let bg = if selected {
        theme.accent_soft
    } else if hovered {
        style.surface_hover_of(theme)
    } else {
        style.surface_of(theme)
    };
    let border = if selected { style.accent_of(theme) } else { style.border_of(theme) };
    dc.fill_rounded(r, rad, bg);
    dc.stroke_rounded(r, rad, border, if selected { 1.4 } else { 1.0 });

    let pad_x = if style.dense { 10.0 } else { 14.0 };
    let mut tx = r.x + pad_x;
    if let Some(ic) = icon {
        let isz = 16.0;
        let ic_col = if selected { style.accent_of(theme) } else { theme.text_secondary };
        dc.draw_icon(ic, Rect::new(tx, r.center_y() - isz * 0.5, isz, isz), ic_col);
        tx += isz + 10.0;
    }

    let trailing_w = if trailing.is_some() { 96.0 } else { pad_x };
    let text_w = (r.right() - tx - trailing_w).max(24.0);
    if let Some(sub) = subtitle {
        let mid = r.center_y();
        dc.draw_text(
            title,
            Rect::new(tx, r.y + 4.0, text_w, (mid - r.y - 2.0).max(16.0)),
            FontSpec::body_semi(),
            theme.text_primary,
        );
        dc.draw_text(
            sub,
            Rect::new(tx, mid, text_w, (r.bottom() - mid - 4.0).max(14.0)),
            FontSpec::small(),
            theme.text_muted,
        );
    } else {
        dc.draw_text(
            title,
            Rect::new(tx, r.y, text_w, r.h),
            FontSpec::body_semi(),
            theme.text_primary,
        );
    }

    if let Some(tr) = trailing {
        dc.draw_text(
            tr,
            Rect::new(r.right() - trailing_w, r.y, trailing_w - pad_x, r.h),
            FontSpec::small().aligned(TextAlign::Right),
            theme.text_secondary,
        );
    }
}

/// Draw a consistent dropdown selector trigger with chevron glyph.
#[allow(clippy::too_many_arguments)]
pub fn draw_dropdown_trigger(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    style: &ControlStyle,
    r: Rect,
    current_label: &str,
    open: bool,
    hovered: bool,
    focused: bool,
) {
    let rad = style.radius_of(theme);
    let bg = if open || hovered { style.surface_hover_of(theme) } else { theme.input_bg };
    let border = if open || focused { style.accent_of(theme) } else { theme.input_border };
    dc.fill_rounded(r, rad, bg);
    dc.stroke_rounded(r, rad, border, if open || focused { 1.5 } else { 1.0 });
    dc.draw_text(
        current_label,
        Rect::new(r.x + 10.0, r.y, (r.w - 30.0).max(12.0), r.h),
        FontSpec::body(),
        theme.text_primary,
    );
    let cx = r.right() - 14.0;
    let cy = r.center_y();
    let dy = if open { -2.5 } else { 2.5 };
    dc.draw_line(cx - 4.0, cy - dy * 0.5, cx, cy + dy * 0.5, theme.text_secondary, 1.4);
    dc.draw_line(cx, cy + dy * 0.5, cx + 4.0, cy - dy * 0.5, theme.text_secondary, 1.4);
}

/// Draw a consistent modal / floating dialog card frame with title header divider.
pub fn draw_dialog_frame(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    style: &ControlStyle,
    r: Rect,
    title: &str,
) {
    let rad = style.radius.unwrap_or(theme.radius_card + 2.0);
    dc.fill_rounded(
        Rect::new(r.x - 4.0, r.y + 3.0, r.w + 8.0, r.h + 8.0),
        rad + 3.0,
        Color::rgba(0, 0, 0, 0.28),
    );
    dc.fill_rounded(r, rad, style.surface.unwrap_or(theme.glass_bg));
    dc.stroke_rounded(r, rad, style.border_of(theme), 1.1);
    dc.draw_text(
        title,
        Rect::new(r.x + 16.0, r.y + 10.0, (r.w - 32.0).max(24.0), 26.0),
        FontSpec::heading(),
        theme.text_primary,
    );
    dc.draw_line(r.x + 12.0, r.y + 42.0, r.right() - 12.0, r.y + 42.0, theme.sidebar_border, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::UiSurface;

    #[test]
    fn controls_render_cleanly_with_style_override_on_memory_target() {
        let surf = UiSurface::create_memory_target(480, 320, 1.5).expect("memory target");
        let theme = ThemeTokens::from_mode_and_accent(true, (99, 102, 241));
        let custom = ControlStyle::DEFAULT.with_accent(Color::rgb(40, 200, 64)).with_radius(10.0).dense();
        let dc = &surf.ctx;

        dc.begin_frame();
        draw_dialog_frame(dc, &theme, &custom, Rect::new(12.0, 12.0, 456.0, 296.0), "Preferences");
        draw_section_header(dc, &theme, &custom, Rect::new(28.0, 64.0, 300.0, 44.0), "Appearance", Some("Isolated per-app override"));
        draw_list_row(
            dc,
            &theme,
            &custom,
            Rect::new(28.0, 114.0, 424.0, 52.0),
            Some(IconId::Palette),
            "Live Glass",
            Some("Zero cross-app coupling"),
            Some("Active"),
            true,
            false,
        );
        draw_toggle(dc, &theme, &custom, Rect::new(28.0, 178.0, 48.0, 24.0), true, true, true);
        draw_badge(dc, &theme, &custom, Rect::new(92.0, 178.0, 72.0, 22.0), "Healthy", BadgeTone::Success);
        draw_dropdown_trigger(dc, &theme, &custom, Rect::new(180.0, 176.0, 160.0, 28.0), "Standard", false, true, false);
        assert!(dc.end_frame().is_ok());
    }
}
