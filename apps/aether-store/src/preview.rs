//! Realistic miniature Desktop, Explorer, and Notch previews for Store v2 cards & detail slides.

use aether_ui::dock_picture::{dock_picture, DockLook};
use aether_ui::{Color, DrawCtx, FontSpec, Rect, TextAlign, ThemeTokens};

use crate::catalog::{StoreNav, StorePack};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreviewSlide {
    Desktop,
    Explorer,
    Notch,
}

impl PreviewSlide {
    pub const ALL: [PreviewSlide; 3] = [Self::Desktop, Self::Explorer, Self::Notch];

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Explorer => "Explorer",
            Self::Notch => "Notch",
        }
    }
}

/// Render a crisp, realistic miniature scene of `pack` inside `r` with optional dark bottom scrim.
pub fn draw_pack_preview(
    dc: &DrawCtx,
    pack: &StorePack,
    slide: PreviewSlide,
    r: Rect,
    radius: f32,
    label_scrim: Option<&str>,
) {
    let (ar, ag, ab) = pack.accent;
    let accent = Color::rgb(ar, ag, ab);
    let (sky_top, sky_bot, sea_col, hill_col) = if pack.dark_preview {
        (
            Color::rgb(20, 26, 52),
            Color::rgb(42, 40, 88),
            Color::rgb(18, 28, 48),
            Color::rgb(26, 36, 58),
        )
    } else {
        (
            Color::rgb(138, 186, 242),
            Color::rgb(206, 224, 248),
            Color::rgb(68, 128, 188),
            Color::rgb(62, 114, 96),
        )
    };

    dc.clipped(r, || {
        // Wallpaper sky + subtle accent aurora wash + horizon mountain/water band
        dc.fill_gradient_v(r, radius, sky_top, sky_bot);
        dc.fill_gradient_h(
            Rect::new(r.x, r.y, r.w, r.h * 0.55),
            0.0,
            accent.with_alpha(if pack.dark_preview { 0.24 } else { 0.14 }),
            Color::TRANSPARENT,
        );
        let horizon = r.y + r.h * 0.62;
        dc.fill_rect(Rect::new(r.x, horizon, r.w, r.bottom() - horizon), sea_col);
        dc.fill_rounded(
            Rect::new(r.x - r.w * 0.08, horizon - r.h * 0.16, r.w * 0.58, r.h * 0.34),
            r.h * 0.17,
            hill_col,
        );
        dc.fill_rounded(
            Rect::new(r.x + r.w * 0.45, horizon - r.h * 0.11, r.w * 0.65, r.h * 0.28),
            r.h * 0.14,
            hill_col.with_alpha(0.88),
        );

        match slide {
            PreviewSlide::Desktop if pack.nav == StoreNav::DockStyles => draw_dock_scene(dc, pack, r, accent),
            PreviewSlide::Desktop => draw_desktop_scene(dc, pack, r, accent),
            PreviewSlide::Explorer => draw_explorer_scene(dc, pack, r, accent),
            PreviewSlide::Notch => draw_notch_scene(dc, pack, r, accent),
        }

        if let Some(lbl) = label_scrim {
            // Legible dark bottom scrim (`rgba(0,0,0,0.0)` -> `rgba(0,0,0,0.74)`) over any wallpaper.
            let scrim_h = (r.h * 0.44).max(20.0);
            let scrim = Rect::new(r.x, r.bottom() - scrim_h, r.w, scrim_h);
            dc.fill_gradient_v(scrim, 0.0, Color::rgba(0, 0, 0, 0.0), Color::rgba(0, 0, 0, 0.76));
            dc.draw_text(
                lbl,
                Rect::new(r.x + 6.0, r.bottom() - 20.0, r.w - 12.0, 18.0),
                FontSpec::caption().aligned(TextAlign::Center),
                Color::rgb(248, 250, 255),
            );
        }
    });
}

/// The dock with the settings of this package.
fn draw_dock_scene(dc: &DrawCtx, pack: &StorePack, r: Rect, accent: Color) {
    use aether_core::canvas::{Color as Ink, Rect as Area};
    use aether_schema::bar_fields::field;
    let value = |key: &str| {
        let own = pack.apply_ini.iter().find(|i| i.1 == key).map(|i| i.2.as_str());
        field(key).map_or(0, |f| own.map_or(f.usual, |v| f.read(v)))
    };
    let area = Area { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
    let accent = Ink { r: accent.r, g: accent.g, b: accent.b, a: 1.0 };
    dock_picture(dc, area, &DockLook::read(value), accent, pack.dark_preview, 1.0);
}

fn draw_desktop_scene(dc: &DrawCtx, pack: &StorePack, r: Rect, accent: Color) {
    let glass = if pack.dark_preview {
        Color::rgba(16, 18, 30, 0.78)
    } else {
        Color::rgba(252, 253, 255, 0.78)
    };
    let border = Color::rgba(255, 255, 255, if pack.dark_preview { 0.16 } else { 0.42 });
    let value = |key: &str| pack.apply_ini.iter().find(|i| i.1 == key).map_or("", |i| i.2.as_str());
    let (classic, top_bar) = (value("mode") == "2", value("mode") == "3");
    if top_bar {
        dc.fill_rect(Rect::new(r.x, r.y, r.w, (r.h * 0.06).clamp(5.0, 11.0)), glass);
    }

    // The notch as a pill
    let nw = (r.w * 0.22).clamp(26.0, 74.0);
    let nh = (r.h * 0.075).clamp(6.0, 14.0);
    if value("notch") != "0" {
        let y = if top_bar { 0.0 } else { 5.0 };
        dc.fill_rounded(Rect::new(r.center_x() - nw * 0.5, r.y + y, nw, nh), nh * 0.5, Color::rgba(10, 12, 20, 0.90));
    }

    // Mini Flip Clock widget on top-right
    let cw = (r.w * 0.21).clamp(24.0, 68.0);
    let ch = (r.h * 0.21).clamp(16.0, 44.0);
    let clock = Rect::new(r.right() - cw - r.w * 0.06, r.y + r.h * 0.14, cw, ch);
    dc.fill_rounded(clock, 6.0, glass);
    dc.stroke_rounded(clock, 6.0, border, 1.0);
    dc.draw_text(
        "09:41",
        clock,
        FontSpec::caption().aligned(TextAlign::Center),
        if pack.dark_preview { Color::rgb(242, 245, 255) } else { Color::rgb(24, 28, 42) },
    );

    // Floating dock at bottom center or at a side below the top bar, or a taskbar from edge to edge
    let side = if top_bar { value("dockside") } else { "" };
    let stands = matches!(side, "1" | "2");
    let dw = if stands { r.h * 0.80 } else { (r.w * 0.56).clamp(64.0, 210.0) };
    let dh = (r.h * 0.14).clamp(12.0, 26.0);
    let dock = if classic {
        Rect::new(r.x, r.bottom() - dh, r.w, dh)
    } else if stands {
        let x = if side == "1" { r.x + 7.0 } else { r.right() - dh - 7.0 };
        Rect::new(x, r.y + r.h * 0.13, dh, dw)
    } else {
        Rect::new(r.center_x() - dw * 0.5, r.bottom() - dh - 7.0, dw, dh)
    };
    let round = if classic { 0.0 } else { dh * 0.42 };
    dc.fill_rounded(dock, round, glass);
    dc.stroke_rounded(dock, round, border, 1.0);

    let icons = [
        accent,
        Color::rgb(56, 189, 248),
        Color::rgb(250, 204, 21),
        Color::rgb(74, 222, 128),
        Color::rgb(244, 114, 182),
        Color::rgb(168, 85, 247),
    ];
    let tile = (dh * 0.66).clamp(7.0, 16.0).min(if stands { dw / 8.5 } else { 16.0 });
    let gap = (tile * 0.36).max(if stands { 1.0 } else { 3.0 });
    let total = icons.len() as f32 * tile + (icons.len() - 1) as f32 * gap;
    let mut x = if stands { dock.center_y() } else { dock.center_x() } - total * 0.5;
    for (idx, ic) in icons.into_iter().enumerate() {
        let lift = if !stands && (idx == 2 || idx == 3) { 2.0 } else { 0.0 };
        let t = tile + lift;
        let at = if stands { Rect::new(dock.center_x() - t * 0.5, x, t, t) } else { Rect::new(x, dock.center_y() - t * 0.5 - lift * 0.5, t, t) };
        dc.fill_rounded(at, t * 0.26, ic);
        x += tile + gap;
    }
}

fn draw_explorer_scene(dc: &DrawCtx, pack: &StorePack, r: Rect, accent: Color) {
    let win = Rect::new(r.x + r.w * 0.10, r.y + r.h * 0.12, r.w * 0.80, r.h * 0.74);
    let bg = if pack.dark_preview { Color::rgba(20, 22, 34, 0.94) } else { Color::rgba(248, 250, 255, 0.95) };
    let sb = if pack.dark_preview { Color::rgba(28, 30, 48, 0.92) } else { Color::rgba(235, 239, 248, 0.95) };
    dc.fill_rounded(win, 7.0, bg);
    dc.stroke_rounded(win, 7.0, Color::rgba(255, 255, 255, 0.18), 1.0);
    dc.fill_rounded(Rect::new(win.x, win.y, win.w * 0.26, win.h), 7.0, sb);
    dc.fill_rounded(Rect::new(win.x + 6.0, win.y + 14.0, win.w * 0.20, 6.0), 3.0, accent);
    for i in 0..3 {
        let bx = win.x + win.w * 0.32 + i as f32 * (win.w * 0.21);
        dc.fill_rounded(
            Rect::new(bx, win.y + 18.0, win.w * 0.16, win.h * 0.26),
            4.0,
            accent.with_alpha(0.32 + i as f32 * 0.14),
        );
    }
}

fn draw_notch_scene(dc: &DrawCtx, _pack: &StorePack, r: Rect, accent: Color) {
    let pill_w = (r.w * 0.68).clamp(48.0, 220.0);
    let pill_h = (r.h * 0.34).clamp(22.0, 62.0);
    let pill = Rect::new(r.center_x() - pill_w * 0.5, r.y + r.h * 0.18, pill_w, pill_h);
    dc.fill_rounded(pill, pill_h * 0.45, Color::rgba(12, 14, 24, 0.94));
    dc.stroke_rounded(pill, pill_h * 0.45, accent.with_alpha(0.55), 1.2);
    let art = (pill_h * 0.62).max(10.0);
    dc.fill_rounded(Rect::new(pill.x + 8.0, pill.center_y() - art * 0.5, art, art), 4.0, accent);
    for i in 0..5 {
        let bh = art * (0.35 + ((i * 37) % 60) as f32 / 100.0);
        let bx = pill.right() - 12.0 - i as f32 * 5.0;
        dc.fill_rounded(Rect::new(bx, pill.center_y() - bh * 0.5, 2.5, bh), 1.2, accent);
    }
}

/// Draw 6-8 rounded palette color chips for the `What's Included` detail card.
pub fn draw_palette_swatches(dc: &DrawCtx, theme: &ThemeTokens, start_x: f32, y: f32, colors: &[(u8, u8, u8)]) {
    let chip = 24.0;
    let gap = 8.0;
    for (i, &(r, g, b)) in colors.iter().take(8).enumerate() {
        let rect = Rect::new(start_x + i as f32 * (chip + gap), y, chip, chip);
        dc.fill_rounded(rect, 6.0, Color::rgb(r, g, b));
        dc.stroke_rounded(rect, 6.0, theme.card_border, 1.0);
    }
}
