//! Unified AetherRS window caption buttons (Minimize, Maximize/Restore, Close).
//!
//! Matches AetherRS Settings visual metrics (`46x38` DIP per button, `#C42B3C` close hover,
//! crisp `10` DIP pixel-snapped vector geometry) with ZERO font dependency — never renders
//! missing-glyph tofu boxes (`□□□`) on any Windows build or DPI scale.
//!
//! Usable both by `aether-ui::run_window` apps (`DrawCtx`) and by any standalone Direct2D app
//! (`ID2D1RenderTarget` + `ID2D1SolidColorBrush`) such as Media Player, Photos, or Settings.

use windows::Win32::Graphics::Direct2D::{
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ROUNDED_RECT,
};
use windows_numerics::Vector2;

use crate::layout::Rect;
use crate::render::{Color, DrawCtx};
use crate::theme::ThemeTokens;

/// Standard AetherRS caption button width in DIP (matches AetherRS Settings).
pub const CAPTION_BTN_W: f32 = 46.0;
/// Standard AetherRS borderless title strip height in DIP (matches AetherRS Settings).
pub const CAPTION_TITLE_H: f32 = 38.0;
/// Total reserved width on the top-right for all 3 caption buttons (`138.0` DIP).
pub const CAPTION_STRIP_W: f32 = CAPTION_BTN_W * 3.0;
/// Semantic hover accent colors: `-` amber-orange (`#FEBC2E`), `[]` emerald green (`#28C840`)
/// over a classic translucent Windows hover highlight box, while `x` uses the classic Windows red
/// hover box (`#C42B1C`) with white glyph.
pub const MIN_HOVER_RGB: (u8, u8, u8) = (254, 188, 46);
pub const MAX_HOVER_RGB: (u8, u8, u8) = (40, 200, 64);
pub const CLOSE_HOVER_RGB: (u8, u8, u8) = (196, 43, 28);

impl CaptionButton {
    /// Hover accent color for each caption button (`-` amber-orange, `[]` green, `x` Windows red).
    pub const fn hover_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Min => MIN_HOVER_RGB,
            Self::Max => MAX_HOVER_RGB,
            Self::Close => CLOSE_HOVER_RGB,
        }
    }
}

/// Which caption button is hovered, pressed, or hit-tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionButton {
    Min,
    Max,
    Close,
}

/// Top-right rectangles for Minimize, Maximize/Restore, and Close.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionRects {
    pub min: Rect,
    pub max: Rect,
    pub close: Rect,
}

impl CaptionRects {
    /// Compute the 3 caption button rectangles at the top-right of a window of `width`.
    /// Pass `scale = 1.0` for DIP coordinates (`aether-ui::window`) or `scale = dpi / 96.0`
    /// for physical-pixel Direct2D apps (`aethermedia`, `aetherphotos`, etc.).
    pub fn top_right(width: f32, top: f32, height: f32, scale: f32) -> Self {
        let bw = CAPTION_BTN_W * scale;
        let bh = height.max(1.0);
        let close = Rect::new(width - bw, top, bw, bh);
        let max = Rect::new(close.x - bw, top, bw, bh);
        let min = Rect::new(max.x - bw, top, bw, bh);
        Self { min, max, close }
    }

    /// Hit-test `(x, y)` against the 3 caption buttons.
    pub fn hit(&self, x: f32, y: f32) -> Option<CaptionButton> {
        if self.close.contains(x, y) {
            Some(CaptionButton::Close)
        } else if self.max.contains(x, y) {
            Some(CaptionButton::Max)
        } else if self.min.contains(x, y) {
            Some(CaptionButton::Min)
        } else {
            None
        }
    }
}

/// Visual options for direct `ID2D1RenderTarget` caption button rendering.
#[derive(Clone, Copy, Debug)]
pub struct D2DCaptionStyle {
    /// Coordinate scale (`1.0` if render target is in DIP, `dpi / 96.0` if in physical pixels).
    pub scale: f32,
    pub maximized: bool,
    pub hot: Option<CaptionButton>,
    pub active: bool,
    pub opacity: f32,
    pub hover_bg: Color,
    pub fg: Color,
    pub fg_inactive: Color,
}

impl D2DCaptionStyle {
    pub fn from_theme(
        theme: &ThemeTokens,
        scale: f32,
        maximized: bool,
        hot: Option<CaptionButton>,
        active: bool,
        opacity: f32,
    ) -> Self {
        Self {
            scale,
            maximized,
            hot,
            active,
            opacity,
            hover_bg: theme.pill_hover,
            fg: theme.text_primary,
            fg_inactive: theme.text_muted,
        }
    }
}

/// Render unified vector caption buttons on an `aether-ui` [`DrawCtx`] (DIP).
/// Close (`x`) uses classic Windows red hover box + white glyph; Minimize (`-`) turns amber-orange
/// and Maximize/Restore (`[]`) turns green over a subtle translucent Windows white hover box.
pub fn draw_caption_buttons(
    dc: &DrawCtx,
    rects: CaptionRects,
    theme: &ThemeTokens,
    maximized: bool,
    hot: Option<CaptionButton>,
    active: bool,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let base_fg = if active { theme.text_secondary } else { theme.text_muted };
    let soft_bg = if theme.dark {
        Color::rgba(255, 255, 255, 0.10)
    } else {
        Color::rgba(0, 0, 0, 0.06)
    };
    let draw_btn = |r: Rect, btn: CaptionButton| {
        let is_hot = hot == Some(btn);
        let fg = if is_hot && btn == CaptionButton::Close {
            let (cr, cg, cb) = CLOSE_HOVER_RGB;
            dc.fill_rect(r, Color::rgb(cr, cg, cb).with_alpha(op));
            Color::rgb(255, 255, 255).with_alpha(op)
        } else if is_hot {
            dc.fill_rect(r, soft_bg.with_alpha(soft_bg.a * op));
            let (cr, cg, cb) = btn.hover_rgb();
            Color::rgb(cr, cg, cb).with_alpha(op)
        } else {
            base_fg.with_alpha(op)
        };
        draw_glyph_dip(dc, r, btn, maximized, fg, is_hot);
    };
    draw_btn(rects.min, CaptionButton::Min);
    draw_btn(rects.max, CaptionButton::Max);
    draw_btn(rects.close, CaptionButton::Close);
}

fn draw_glyph_dip(dc: &DrawCtx, r: Rect, btn: CaptionButton, maximized: bool, fg: Color, hot: bool) {
    // Crisp 10x10 DIP Windows 11 / AetherRS vector geometry; slightly bolder on hover for clear feedback.
    let g = 10.0_f32;
    let cx = r.center_x();
    let cy = r.center_y();
    let x0 = (cx - g * 0.5).round();
    let y0 = (cy - g * 0.5).round();
    let stroke = if hot { 1.5_f32 } else { 1.15_f32 };
    match btn {
        CaptionButton::Min => {
            let y = cy.round() + 0.5;
            dc.draw_line(x0, y, x0 + g, y, fg, stroke);
        }
        CaptionButton::Max if !maximized => {
            dc.stroke_rounded(Rect::new(x0 + 0.5, y0 + 0.5, g - 1.0, g - 1.0), 1.6, fg, stroke);
        }
        CaptionButton::Max => {
            // Overlapping restore squares (front 7x7, back top-right edge).
            dc.stroke_rounded(Rect::new(x0 + 0.5, y0 + 2.5, 7.0, 7.0), 1.2, fg, stroke);
            dc.draw_line(x0 + 2.5, y0 + 0.5, x0 + 9.5, y0 + 0.5, fg, stroke);
            dc.draw_line(x0 + 9.5, y0 + 0.5, x0 + 9.5, y0 + 7.5, fg, stroke);
        }
        CaptionButton::Close => {
            dc.draw_line(x0 + 0.5, y0 + 0.5, x0 + g - 0.5, y0 + g - 0.5, fg, stroke);
            dc.draw_line(x0 + g - 0.5, y0 + 0.5, x0 + 0.5, y0 + g - 0.5, fg, stroke);
        }
    }
}

/// Render unified vector caption buttons directly onto any Direct2D `ID2D1RenderTarget`
/// (e.g. Media Player's `ID2D1DeviceContext` or Photos/Settings D2D render targets).
///
/// Highlights only the hovered symbol (`-` amber-orange, `[]` green, `x` red) with a tight subtle pill halo.
/// Must be called between `BeginDraw` and `EndDraw`. Zero allocations, zero font lookups.
pub fn draw_caption_buttons_d2d(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rects: CaptionRects,
    style: D2DCaptionStyle,
) {
    let op = style.opacity.clamp(0.0, 1.0);
    if op <= 0.01 {
        return;
    }
    let s = style.scale.max(0.5);
    let base_fg = if style.active { style.fg } else { style.fg_inactive };
    let g = (10.0 * s).round();

    for (btn, r) in [
        (CaptionButton::Min, rects.min),
        (CaptionButton::Max, rects.max),
        (CaptionButton::Close, rects.close),
    ] {
        let is_hot = style.hot == Some(btn);
        let stroke = (if is_hot { 1.5 } else { 1.15 } * s).clamp(1.0, 2.8);
        // SAFETY: caller guarantees `rt` and `brush` are valid inside BeginDraw..EndDraw.
        unsafe {
            let fg = if is_hot && btn == CaptionButton::Close {
                let (cr, cg, cb) = CLOSE_HOVER_RGB;
                let bg = Color::rgb(cr, cg, cb).with_alpha(op).to_d2d();
                brush.SetColor(&bg);
                rt.FillRectangle(&r.to_d2d(), brush);
                Color::rgb(255, 255, 255).with_alpha(op).to_d2d()
            } else if is_hot {
                let soft_a = style.hover_bg.a.clamp(0.06, 0.14) * op;
                let bg = Color { a: soft_a, ..style.hover_bg }.to_d2d();
                brush.SetColor(&bg);
                rt.FillRectangle(&r.to_d2d(), brush);
                let (cr, cg, cb) = btn.hover_rgb();
                Color::rgb(cr, cg, cb).with_alpha(op).to_d2d()
            } else {
                base_fg.with_alpha(op).to_d2d()
            };
            brush.SetColor(&fg);

            let x0 = (r.center_x() - g * 0.5).round();
            let y0 = (r.center_y() - g * 0.5).round();
            match btn {
                CaptionButton::Min => {
                    let y = r.center_y().round() + 0.5;
                    rt.DrawLine(Vector2 { X: x0, Y: y }, Vector2 { X: x0 + g, Y: y }, brush, stroke, None);
                }
                CaptionButton::Max if !style.maximized => {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: Rect::new(x0 + 0.5, y0 + 0.5, (g - 1.0).max(2.0), (g - 1.0).max(2.0)).to_d2d(),
                        radiusX: 1.6 * s,
                        radiusY: 1.6 * s,
                    };
                    rt.DrawRoundedRectangle(&rr, brush, stroke, None);
                }
                CaptionButton::Max => {
                    let off = (2.0 * s).round().max(2.0);
                    let front = (g - off - 0.5).max(3.0);
                    let rr = D2D1_ROUNDED_RECT {
                        rect: Rect::new(x0 + 0.5, y0 + off + 0.5, front, front).to_d2d(),
                        radiusX: 1.2 * s,
                        radiusY: 1.2 * s,
                    };
                    rt.DrawRoundedRectangle(&rr, brush, stroke, None);
                    rt.DrawLine(
                        Vector2 { X: x0 + off + 0.5, Y: y0 + 0.5 },
                        Vector2 { X: x0 + g - 0.5, Y: y0 + 0.5 },
                        brush,
                        stroke,
                        None,
                    );
                    rt.DrawLine(
                        Vector2 { X: x0 + g - 0.5, Y: y0 + 0.5 },
                        Vector2 { X: x0 + g - 0.5, Y: y0 + g - off - 0.5 },
                        brush,
                        stroke,
                        None,
                    );
                }
                CaptionButton::Close => {
                    rt.DrawLine(
                        Vector2 { X: x0 + 0.5, Y: y0 + 0.5 },
                        Vector2 { X: x0 + g - 0.5, Y: y0 + g - 0.5 },
                        brush,
                        stroke,
                        None,
                    );
                    rt.DrawLine(
                        Vector2 { X: x0 + g - 0.5, Y: y0 + 0.5 },
                        Vector2 { X: x0 + 0.5, Y: y0 + g - 0.5 },
                        brush,
                        stroke,
                        None,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::UiSurface;

    #[test]
    fn caption_rects_and_vector_draw_cleanly_at_hidpi() {
        let r100 = CaptionRects::top_right(1000.0, 0.0, CAPTION_TITLE_H, 1.0);
        assert_eq!(r100.close.w, 46.0);
        assert_eq!(r100.min.x, 1000.0 - 138.0);
        assert_eq!(r100.hit(990.0, 18.0), Some(CaptionButton::Close));
        assert_eq!(r100.hit(940.0, 18.0), Some(CaptionButton::Max));
        assert_eq!(r100.hit(890.0, 18.0), Some(CaptionButton::Min));
        assert_eq!(r100.hit(800.0, 18.0), None);

        let r150 = CaptionRects::top_right(1500.0, 0.0, CAPTION_TITLE_H * 1.5, 1.5);
        assert_eq!(r150.close.w, 69.0);
        assert_eq!(r150.hit(1480.0, 20.0), Some(CaptionButton::Close));

        let surf = UiSurface::create_memory_target(400, 80, 1.5).expect("memory D2D target");
        let theme = ThemeTokens::from_mode_and_accent(true, (124, 116, 248));
        surf.ctx.begin_frame();
        let rects = CaptionRects::top_right(266.0, 0.0, CAPTION_TITLE_H, 1.0);
        draw_caption_buttons(&surf.ctx, rects, &theme, false, Some(CaptionButton::Close), true, 1.0);
        draw_caption_buttons(&surf.ctx, rects, &theme, true, Some(CaptionButton::Max), true, 1.0);
        assert!(surf.ctx.end_frame().is_ok());
    }
}
