//! Store v2 pack previews:
//! 1. Real community screenshots (PNG/JPEG/WebP/BMP) loaded from extracted `.aetherpack` files or
//!    on-demand disk cache (`%LOCALAPPDATA%\AetherRS\store\previews\`, bounded 40 MB LRU).
//! 2. Rich procedural Direct2D scenes (`Desktop`, `Explorer`, `Notch`) used for built-in packs and
//!    as instant zero-latency fallbacks while community screenshots download or when offline.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use aether_http::{https_get_url, GetResult};
use aether_pack::manifest::is_valid_pack_id;
use aether_ui::dock_picture::{dock_picture, DockLook};
use aether_ui::{Color, DrawCtx, FontSpec, Rect, TextAlign, ThemeTokens};

use crate::catalog::{store_root, StoreNav, StorePack};

const MAX_PREVIEW_BYTES: usize = 3 * 1024 * 1024;
const PREVIEW_CACHE_MAX_BYTES: u64 = 40 * 1024 * 1024;
const PREVIEW_CACHE_TARGET_BYTES: u64 = 30 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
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

    pub fn cache_name(self) -> &'static str {
        match self {
            Self::Desktop => "desktop.img",
            Self::Explorer => "explorer.img",
            Self::Notch => "notch.img",
        }
    }
}

fn preview_cache_root() -> PathBuf {
    store_root().join("previews")
}

fn preview_cache_path(pack_id: &str, slide: PreviewSlide) -> Option<PathBuf> {
    if !is_valid_pack_id(pack_id) {
        return None;
    }
    Some(preview_cache_root().join(pack_id).join(slide.cache_name()))
}

/// Resolve a ready-to-render local screenshot path for `(pack, slide)` (bundled or already cached).
pub fn resolve_cached_preview(pack: &StorePack, slide: PreviewSlide) -> Option<PathBuf> {
    let src = pack.previews.for_slide(slide)?;
    if src.starts_with("https://") {
        let cached = preview_cache_path(&pack.id, slide)?;
        cached.is_file().then_some(cached)
    } else {
        let p = PathBuf::from(src);
        p.is_file().then_some(p)
    }
}

/// Return the remote HTTPS preview URL if `(pack, slide)` has one that is not yet cached on disk.
pub fn pending_remote_preview(pack: &StorePack, slide: PreviewSlide) -> Option<String> {
    let src = pack.previews.for_slide(slide)?;
    if !(src.starts_with("https://raw.githubusercontent.com/AndroLay/")
        || src.starts_with("https://github.com/AndroLay/"))
    {
        return None;
    }
    let cached = preview_cache_path(&pack.id, slide)?;
    if cached.is_file() {
        return None;
    }
    Some(src.to_string())
}

fn looks_like_image(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    let png = bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let webp = &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
    let bmp = bytes.starts_with(b"BM");
    png || jpeg || webp || bmp
}

/// Download a community preview screenshot on a background worker, verify its image header,
/// write it atomically to `%LOCALAPPDATA%\AetherRS\store\previews\`, and enforce the 40 MB cache cap.
pub fn fetch_preview_image(pack_id: &str, slide: PreviewSlide, url: &str) -> bool {
    if !(url.starts_with("https://raw.githubusercontent.com/AndroLay/")
        || url.starts_with("https://github.com/AndroLay/"))
    {
        return false;
    }
    let Some(dest) = preview_cache_path(pack_id, slide) else {
        return false;
    };
    if dest.is_file() {
        return true;
    }
    let ua = concat!("AetherRS-Store/", env!("CARGO_PKG_VERSION"));
    let Ok(GetResult::Ok { body, .. }) = https_get_url(ua, url, None, MAX_PREVIEW_BYTES) else {
        return false;
    };
    if !looks_like_image(&body) {
        return false;
    }
    if let Some(parent) = dest.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let tmp = dest.with_extension("tmp");
    if fs::write(&tmp, &body).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, &dest).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    prune_preview_cache(&preview_cache_root());
    true
}

fn prune_preview_cache(root: &Path) {
    let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    let Ok(packs) = fs::read_dir(root) else { return };
    for pack_dir in packs.flatten() {
        let Ok(files) = fs::read_dir(pack_dir.path()) else { continue };
        for file in files.flatten() {
            let Ok(meta) = file.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let len = meta.len();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(len);
            entries.push((file.path(), len, modified));
        }
    }
    if total <= PREVIEW_CACHE_MAX_BYTES {
        return;
    }
    entries.sort_by_key(|e| e.2);
    for (path, len, _) in entries {
        if total <= PREVIEW_CACHE_TARGET_BYTES {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Render a pack preview inside `r`: uses real cached PNG/JPEG/WebP screenshot when available,
/// falling back seamlessly to a theme-matched procedural Direct2D scene.
pub fn draw_pack_preview(
    dc: &DrawCtx,
    pack: &StorePack,
    slide: PreviewSlide,
    r: Rect,
    radius: f32,
    label_scrim: Option<&str>,
) {
    let rendered_photo = resolve_cached_preview(pack, slide)
        .is_some_and(|path| dc.draw_image_cover(&path, r, radius));

    if !rendered_photo {
        let (ar, ag, ab) = pack.accent;
        let accent = Color::rgb(ar, ag, ab);
        dc.clipped(r, || {
            draw_wallpaper(dc, pack, r, radius, accent);
            match slide {
                PreviewSlide::Desktop if pack.nav == StoreNav::DockStyles => draw_dock_scene(dc, pack, r, accent),
                PreviewSlide::Desktop => draw_desktop_scene(dc, pack, r, accent),
                PreviewSlide::Explorer => draw_explorer_scene(dc, pack, r, accent),
                PreviewSlide::Notch => draw_notch_scene(dc, pack, r, accent),
            }
        });
    }

    if let Some(lbl) = label_scrim {
        dc.clipped(r, || {
            let scrim_h = (r.h * 0.44).max(20.0);
            let scrim = Rect::new(r.x, r.bottom() - scrim_h, r.w, scrim_h);
            dc.fill_gradient_v(scrim, 0.0, Color::rgba(0, 0, 0, 0.0), Color::rgba(0, 0, 0, 0.76));
            dc.draw_text(
                lbl,
                Rect::new(r.x + 6.0, r.bottom() - 20.0, r.w - 12.0, 18.0),
                FontSpec::caption().aligned(TextAlign::Center),
                Color::rgb(248, 250, 255),
            );
        });
    }
}

fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> Color {
    let ch = |x: u8, y: u8| ((f32::from(x) * (1.0 - t) + f32::from(y) * t).round().clamp(0.0, 255.0)) as u8;
    Color::rgb(ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

/// Layered atmospheric wallpaper tinted by each pack's palette & accent color.
fn draw_wallpaper(dc: &DrawCtx, pack: &StorePack, r: Rect, radius: f32, accent: Color) {
    let pal = pack_palette(pack);
    let base_rgb = pal[0].1;
    let surf_rgb = pal[1].1;
    let acc_rgb = pal[3].1;
    let comp_rgb = (
        acc_rgb.2.saturating_add(24),
        acc_rgb.0.saturating_add(16),
        acc_rgb.1.saturating_add(36),
    );

    let (sky_top, sky_bot, sea_top, sea_bot, ridge_far, ridge_near) = if pack.dark_preview {
        (
            mix_rgb(base_rgb, acc_rgb, 0.14),
            mix_rgb(surf_rgb, acc_rgb, 0.28),
            mix_rgb(base_rgb, (14, 24, 42), 0.55),
            mix_rgb(base_rgb, (8, 12, 22), 0.72),
            mix_rgb(surf_rgb, acc_rgb, 0.22),
            mix_rgb(base_rgb, acc_rgb, 0.10),
        )
    } else {
        (
            mix_rgb((124, 174, 238), acc_rgb, 0.24),
            mix_rgb((222, 234, 252), acc_rgb, 0.12),
            mix_rgb((72, 128, 188), acc_rgb, 0.22),
            mix_rgb((52, 96, 152), acc_rgb, 0.18),
            mix_rgb((118, 148, 194), acc_rgb, 0.18),
            mix_rgb((66, 102, 128), acc_rgb, 0.16),
        )
    };

    dc.fill_gradient_v(r, radius, sky_top, sky_bot);

    // Dual soft aurora glow orbs
    let orb1_r = (r.w * 0.34).max(26.0);
    dc.fill_circle(
        r.x + r.w * 0.24,
        r.y + r.h * 0.26,
        orb1_r,
        accent.with_alpha(if pack.dark_preview { 0.20 } else { 0.15 }),
    );
    let orb2_r = (r.w * 0.28).max(22.0);
    dc.fill_circle(
        r.x + r.w * 0.78,
        r.y + r.h * 0.34,
        orb2_r,
        Color::rgb(comp_rgb.0, comp_rgb.1, comp_rgb.2)
            .with_alpha(if pack.dark_preview { 0.14 } else { 0.11 }),
    );

    // Horizon glow ribbon
    let horizon = r.y + r.h * 0.62;
    dc.fill_gradient_v(
        Rect::new(r.x, horizon - r.h * 0.18, r.w, r.h * 0.18),
        0.0,
        Color::TRANSPARENT,
        accent.with_alpha(if pack.dark_preview { 0.16 } else { 0.12 }),
    );

    // Layered distant & near mountain ridges
    dc.fill_rounded(
        Rect::new(r.x - r.w * 0.10, horizon - r.h * 0.16, r.w * 0.62, r.h * 0.34),
        r.h * 0.18,
        ridge_far.with_alpha(0.82),
    );
    dc.fill_rounded(
        Rect::new(r.x + r.w * 0.38, horizon - r.h * 0.19, r.w * 0.74, r.h * 0.38),
        r.h * 0.20,
        ridge_far.with_alpha(0.72),
    );
    dc.fill_rounded(
        Rect::new(r.x + r.w * 0.12, horizon - r.h * 0.10, r.w * 0.56, r.h * 0.26),
        r.h * 0.14,
        ridge_near.with_alpha(0.92),
    );

    // Water/foreground plane + subtle accent reflection line
    let water = Rect::new(r.x, horizon, r.w, r.bottom() - horizon);
    dc.fill_gradient_v(water, 0.0, sea_top, sea_bot);
    dc.fill_gradient_h(
        Rect::new(r.x + r.w * 0.18, horizon + 1.0, r.w * 0.64, (r.h * 0.015).clamp(1.0, 2.0)),
        0.0,
        Color::TRANSPARENT,
        accent.with_alpha(if pack.dark_preview { 0.34 } else { 0.26 }),
    );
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
    let full = r.w >= 165.0;
    let glass = if pack.dark_preview {
        Color::rgba(15, 18, 30, 0.80)
    } else {
        Color::rgba(250, 252, 255, 0.84)
    };
    let border = Color::rgba(255, 255, 255, if pack.dark_preview { 0.18 } else { 0.52 });
    let sheen = Color::rgba(255, 255, 255, if pack.dark_preview { 0.24 } else { 0.65 });
    let ink = if pack.dark_preview { Color::rgb(242, 245, 255) } else { Color::rgb(24, 28, 42) };
    let muted = if pack.dark_preview { Color::rgba(205, 214, 236, 0.65) } else { Color::rgba(46, 56, 78, 0.62) };

    let value = |key: &str| pack.apply_ini.iter().find(|i| i.1 == key).map_or("", |i| i.2.as_str());
    let (classic, top_bar) = (value("mode") == "2", value("mode") == "3");
    if top_bar {
        let bar_h = (r.h * 0.075).clamp(6.0, 14.0);
        dc.fill_rect(Rect::new(r.x, r.y, r.w, bar_h), glass);
        dc.fill_rect(Rect::new(r.x, r.y + bar_h - 1.0, r.w, 1.0), border);
        if full {
            dc.fill_circle(r.x + 10.0, r.y + bar_h * 0.5, 2.2, accent);
            dc.fill_rounded(Rect::new(r.right() - 28.0, r.y + bar_h * 0.34, 18.0, 3.0), 1.5, muted);
        }
    }

    // Dynamic Notch pill at top center
    let nw = (r.w * 0.24).clamp(24.0, 78.0);
    let nh = (r.h * 0.08).clamp(6.0, 14.0);
    if value("notch") != "0" {
        let ny = if top_bar { 0.0 } else { (r.h * 0.032).clamp(3.0, 6.0) };
        let notch = Rect::new(r.center_x() - nw * 0.5, r.y + ny, nw, nh);
        dc.fill_rounded(notch, nh * 0.5, Color::rgba(9, 11, 18, 0.94));
        dc.stroke_rounded(notch, nh * 0.5, Color::rgba(255, 255, 255, 0.14), 0.8);
        if full {
            dc.fill_circle(notch.x + nh * 0.52, notch.center_y(), (nh * 0.20).max(1.8), accent);
            dc.fill_rounded(
                Rect::new(notch.center_x() - nw * 0.14, notch.center_y() - 1.3, nw * 0.32, 2.6),
                1.3,
                Color::rgba(235, 240, 255, 0.45),
            );
            dc.fill_circle(notch.right() - nh * 0.52, notch.center_y(), (nh * 0.16).max(1.5), Color::rgb(74, 222, 128));
        }
    }

    // Mini Flip Clock widget (top-right)
    let cw = if full { (r.w * 0.25).clamp(56.0, 82.0) } else { (r.w * 0.24).clamp(20.0, 34.0) };
    let ch = if full { (r.h * 0.25).clamp(28.0, 48.0) } else { (r.h * 0.22).clamp(11.0, 20.0) };
    let clock = Rect::new(r.right() - cw - r.w * 0.055, r.y + r.h * 0.15, cw, ch);
    let clock_rad = if full { 7.0 } else { 3.5 };
    dc.fill_rounded(clock, clock_rad, glass);
    dc.stroke_rounded(clock, clock_rad, border, 1.0);
    if full {
        // Specular top sheen + flip split line
        dc.fill_rect(Rect::new(clock.x + 6.0, clock.y + 0.8, clock.w - 12.0, 1.0), sheen);
        dc.fill_rect(
            Rect::new(clock.x + 5.0, clock.y + clock.h * 0.44, clock.w - 10.0, 1.0),
            Color::rgba(0, 0, 0, if pack.dark_preview { 0.35 } else { 0.12 }),
        );
        let time_spec = FontSpec {
            size_tenths: if ch >= 38.0 { 135 } else { 115 },
            weight: 700,
            align: TextAlign::Center,
            wrap: false,
            vcenter: true,
        };
        let date_spec = FontSpec {
            size_tenths: 82,
            weight: 600,
            align: TextAlign::Center,
            wrap: false,
            vcenter: true,
        };
        dc.draw_text("09:41", Rect::new(clock.x, clock.y + 2.0, clock.w, clock.h * 0.62), time_spec, ink);
        dc.draw_text("FRI · 02", Rect::new(clock.x, clock.y + clock.h * 0.58, clock.w, clock.h * 0.36), date_spec, muted);
    } else {
        let bar_h = (clock.h * 0.30).clamp(2.5, 4.0);
        let bar_w = (clock.w * 0.28).max(4.0);
        let cy = clock.center_y() - bar_h * 0.5;
        dc.fill_rounded(Rect::new(clock.center_x() - bar_w - 2.0, cy, bar_w, bar_h), 1.5, ink.with_alpha(0.85));
        dc.fill_rounded(Rect::new(clock.center_x() + 2.0, cy, bar_w, bar_h), 1.5, ink.with_alpha(0.85));
    }

    // Secondary mini desktop widget (top-left, shown on full previews for authentic AetherRS feel)
    if full && !classic && r.h >= 112.0 {
        let ww = (r.w * 0.31).clamp(76.0, 108.0);
        let wh = (r.h * 0.22).clamp(28.0, 42.0);
        let wcard = Rect::new(r.x + r.w * 0.055, r.y + r.h * 0.16, ww, wh);
        dc.fill_rounded(wcard, 7.0, glass);
        dc.stroke_rounded(wcard, 7.0, border, 1.0);
        dc.fill_rect(Rect::new(wcard.x + 6.0, wcard.y + 0.8, wcard.w - 12.0, 1.0), sheen);
        let art = (wh - 10.0).clamp(16.0, 26.0);
        let art_r = Rect::new(wcard.x + 5.0, wcard.center_y() - art * 0.5, art, art);
        dc.fill_gradient_v(art_r, 4.5, accent, accent.with_alpha(0.45));
        let tx = art_r.right() + 6.0;
        let tw = (wcard.right() - tx - 7.0).max(20.0);
        dc.fill_rounded(Rect::new(tx, art_r.y + 2.0, tw * 0.78, 3.5), 1.7, ink.with_alpha(0.85));
        dc.fill_rounded(Rect::new(tx, art_r.y + 8.5, tw * 0.52, 2.8), 1.4, muted);
        let prog_y = art_r.bottom() - 4.0;
        dc.fill_rounded(Rect::new(tx, prog_y, tw, 2.5), 1.2, muted.with_alpha(0.35));
        dc.fill_rounded(Rect::new(tx, prog_y, tw * 0.62, 2.5), 1.2, accent);
    }

    // Floating dock at bottom center or side below top bar, or full-width classic taskbar
    let side = if top_bar { value("dockside") } else { "" };
    let stands = matches!(side, "1" | "2");
    let dw = if stands { r.h * 0.78 } else { (r.w * 0.58).clamp(58.0, 224.0) };
    let dh = (r.h * 0.145).clamp(12.0, 27.0);
    let dock = if classic {
        Rect::new(r.x, r.bottom() - dh, r.w, dh)
    } else if stands {
        let x = if side == "1" { r.x + 7.0 } else { r.right() - dh - 7.0 };
        Rect::new(x, r.y + r.h * 0.14, dh, dw)
    } else {
        Rect::new(r.center_x() - dw * 0.5, r.bottom() - dh - (r.h * 0.045).clamp(4.0, 8.0), dw, dh)
    };
    let round = if classic { 0.0 } else { dh * 0.42 };
    dc.fill_rounded(dock, round, glass);
    dc.stroke_rounded(dock, round, border, 1.0);
    if !classic && !stands && full {
        dc.fill_rect(Rect::new(dock.x + round, dock.y + 0.8, (dock.w - round * 2.0).max(0.0), 1.0), sheen);
    }

    let icons = [
        accent,
        Color::rgb(56, 189, 248),
        Color::rgb(250, 204, 21),
        Color::rgb(74, 222, 128),
        Color::rgb(244, 114, 182),
        Color::rgb(168, 85, 247),
    ];
    let tile = (dh * 0.62).clamp(6.5, 16.0).min(if stands { dw / 8.5 } else { 16.0 });
    let gap = (tile * 0.38).max(if stands { 1.5 } else { 3.0 });
    let sep_extra = if !stands && full { 6.0 } else { 0.0 };
    let total = icons.len() as f32 * tile + (icons.len() - 1) as f32 * gap + sep_extra;
    let mut pos = if stands { dock.center_y() } else { dock.center_x() } - total * 0.5;
    for (idx, ic) in icons.into_iter().enumerate() {
        if !stands && full && idx == icons.len() - 1 {
            // Subtle dock divider before trailing utility icon
            dc.fill_rect(
                Rect::new(pos - 1.0, dock.center_y() - tile * 0.36, 1.0, tile * 0.72),
                border,
            );
            pos += sep_extra;
        }
        let lift = if !stands && full && (idx == 2 || idx == 3) { 2.0 } else { 0.0 };
        let t = tile + lift;
        let at = if stands {
            Rect::new(dock.center_x() - t * 0.5, pos, t, t)
        } else {
            Rect::new(pos, dock.center_y() - t * 0.5 - lift * 0.45 - if full { 1.0 } else { 0.0 }, t, t)
        };
        dc.fill_rounded(at, t * 0.28, ic);
        if full {
            // Inner soft icon glyph highlight
            dc.fill_rounded(
                Rect::new(at.x + t * 0.18, at.y + t * 0.16, t * 0.64, t * 0.28),
                t * 0.14,
                Color::rgba(255, 255, 255, 0.32),
            );
            // Active app indicator dot under running apps
            if !stands && (idx == 0 || idx == 2) {
                dc.fill_circle(at.center_x(), dock.bottom() - 2.3, 1.25, ink.with_alpha(0.85));
            }
        }
        pos += tile + gap;
    }
}

fn draw_explorer_scene(dc: &DrawCtx, pack: &StorePack, r: Rect, accent: Color) {
    let full = r.w >= 165.0;
    let pal = pack_palette(pack);
    let win = Rect::new(r.x + r.w * 0.08, r.y + r.h * 0.10, r.w * 0.84, r.h * 0.80);
    let bg = if pack.dark_preview {
        mix_rgb(pal[0].1, (16, 18, 28), 0.35).with_alpha(0.95)
    } else {
        Color::rgba(248, 250, 255, 0.96)
    };
    let sb = if pack.dark_preview {
        mix_rgb(pal[1].1, (24, 27, 42), 0.35).with_alpha(0.94)
    } else {
        Color::rgba(236, 240, 248, 0.96)
    };
    let card_col = if pack.dark_preview {
        mix_rgb(pal[2].1, (32, 36, 54), 0.35).with_alpha(0.88)
    } else {
        Color::rgba(255, 255, 255, 0.92)
    };
    let border = Color::rgba(255, 255, 255, if pack.dark_preview { 0.16 } else { 0.55 });
    let muted = if pack.dark_preview { Color::rgba(205, 214, 236, 0.34) } else { Color::rgba(46, 56, 78, 0.28) };

    // Soft window drop frame
    dc.fill_rounded(
        Rect::new(win.x - 1.0, win.y + 2.0, win.w + 2.0, win.h + 2.0),
        8.0,
        Color::rgba(0, 0, 0, 0.26),
    );
    dc.fill_rounded(win, 7.0, bg);
    dc.stroke_rounded(win, 7.0, border, 1.0);

    // Sidebar
    let sb_w = win.w * 0.26;
    dc.fill_rounded(Rect::new(win.x, win.y, sb_w, win.h), 7.0, sb);
    dc.fill_rect(Rect::new(win.x + sb_w - 1.0, win.y, 1.0, win.h), border.with_alpha(0.10));

    // Titlebar + tabs + window buttons
    let top_h = (win.h * 0.16).clamp(8.0, 20.0);
    dc.fill_rect(Rect::new(win.x + sb_w, win.y + top_h, win.w - sb_w, 1.0), border.with_alpha(0.10));
    if full {
        // Active tab pill + secondary tab
        dc.fill_rounded(
            Rect::new(win.x + sb_w + 8.0, win.y + 4.0, win.w * 0.22, top_h - 6.0),
            4.0,
            card_col,
        );
        dc.fill_rounded(
            Rect::new(win.x + sb_w + 14.0, win.y + top_h * 0.5 - 1.5, win.w * 0.12, 3.0),
            1.5,
            muted.with_alpha(0.70),
        );
        dc.fill_rounded(
            Rect::new(win.x + sb_w + win.w * 0.24 + 8.0, win.y + top_h * 0.5 - 1.5, win.w * 0.10, 3.0),
            1.5,
            muted.with_alpha(0.40),
        );
        // Window control dots (min/max/close)
        for (idx, col) in [(0, muted), (1, muted), (2, Color::rgba(248, 113, 113, 0.85))] {
            dc.fill_circle(win.right() - 28.0 + idx as f32 * 9.0, win.y + top_h * 0.5, 2.2, col);
        }
    }

    // Sidebar navigation items (2nd item highlighted in accent)
    let item_count = if full { 4 } else { 3 };
    let item_h = (win.h * 0.10).clamp(5.0, 12.0);
    for i in 0..item_count {
        let iy = win.y + top_h + 6.0 + i as f32 * (item_h + 4.0);
        let ir = Rect::new(win.x + 5.0, iy, sb_w - 10.0, item_h);
        if i == 1 {
            dc.fill_rounded(ir, 3.5, accent.with_alpha(0.24));
            dc.fill_rounded(Rect::new(ir.x + 1.0, ir.y + 2.0, 2.0, ir.h - 4.0), 1.0, accent);
            dc.fill_rounded(Rect::new(ir.x + 6.0, ir.center_y() - 1.5, (ir.w - 12.0) * 0.72, 3.0), 1.5, accent);
        } else {
            dc.fill_rounded(Rect::new(ir.x + 6.0, ir.center_y() - 1.5, (ir.w - 12.0) * (0.58 + (i % 2) as f32 * 0.18), 2.8), 1.4, muted);
        }
    }

    // Toolbar + address bar (full preview)
    let content_x = win.x + sb_w + (if full { 10.0 } else { 5.0 });
    let content_w = win.right() - content_x - (if full { 10.0 } else { 5.0 });
    let mut grid_y = win.y + top_h + (if full { 8.0 } else { 5.0 });
    if full {
        let bar_h = 13.0;
        dc.fill_rounded(Rect::new(content_x, grid_y, content_w * 0.66, bar_h), 4.0, card_col);
        dc.fill_rounded(Rect::new(content_x + 6.0, grid_y + bar_h * 0.5 - 1.3, content_w * 0.34, 2.6), 1.3, muted);
        dc.fill_rounded(Rect::new(content_x + content_w * 0.70, grid_y, content_w * 0.30, bar_h), 4.0, card_col);
        grid_y += bar_h + 8.0;
    }

    // File / folder cards grid (3 cols × 2 rows on full, 3×1 on tiny thumb)
    let cols = 3usize;
    let rows = if full { 2usize } else { 1usize };
    let gap = if full { 7.0 } else { 4.0 };
    let cw = (content_w - gap * (cols - 1) as f32) / cols as f32;
    let ch = ((win.bottom() - grid_y - (if full { 10.0 } else { 6.0 }) - gap * (rows - 1) as f32) / rows as f32).max(14.0);
    for row in 0..rows {
        for col in 0..cols {
            let idx = row * cols + col;
            let cx = content_x + col as f32 * (cw + gap);
            let cy = grid_y + row as f32 * (ch + gap);
            let cell = Rect::new(cx, cy, cw, ch);
            dc.fill_rounded(cell, 4.5, card_col);
            if idx == 0 {
                dc.stroke_rounded(cell, 4.5, accent.with_alpha(0.65), 1.0);
            }
            // Mini folder icon inside card
            let fw = (cw * 0.44).clamp(8.0, 22.0);
            let fh = (ch * 0.42).clamp(6.0, 15.0);
            let fx = cell.center_x() - fw * 0.5;
            let fy = cell.y + ch * 0.18;
            let tone = if idx % 3 == 0 {
                accent.with_alpha(0.75)
            } else if idx % 3 == 1 {
                Color::rgba(56, 189, 248, 0.72)
            } else {
                Color::rgba(168, 85, 247, 0.68)
            };
            dc.fill_rounded(Rect::new(fx, fy - fh * 0.16, fw * 0.46, fh * 0.30), 1.5, tone);
            dc.fill_rounded(Rect::new(fx, fy, fw, fh), 2.5, tone);
            if full {
                dc.fill_rounded(
                    Rect::new(cell.x + cw * 0.20, cell.bottom() - 7.0, cw * 0.60, 2.6),
                    1.3,
                    muted.with_alpha(0.65),
                );
            }
        }
    }
}

fn draw_notch_scene(dc: &DrawCtx, pack: &StorePack, r: Rect, accent: Color) {
    let full = r.w >= 165.0;
    // Expanded Dynamic Island / Notch anchored cleanly near the top edge
    let pill_w = (r.w * 0.72).clamp(52.0, 248.0);
    let pill_h = (r.h * 0.36).clamp(22.0, 66.0);
    let top_gap = (r.h * 0.06).clamp(3.0, 10.0);
    let pill = Rect::new(r.center_x() - pill_w * 0.5, r.y + top_gap, pill_w, pill_h);
    let rad = (pill_h * 0.44).clamp(9.0, 22.0);

    // Subtle ambient shadow behind the notch
    dc.fill_rounded(
        Rect::new(pill.x - 1.5, pill.y + 2.5, pill.w + 3.0, pill.h + 2.0),
        rad + 1.0,
        Color::rgba(0, 0, 0, 0.34),
    );
    dc.fill_rounded(pill, rad, Color::rgba(10, 12, 20, 0.95));
    dc.stroke_rounded(pill, rad, accent.with_alpha(0.55), 1.2);
    if full {
        dc.fill_rect(
            Rect::new(pill.x + rad, pill.y + 0.8, (pill.w - rad * 2.0).max(0.0), 1.0),
            Color::rgba(255, 255, 255, 0.22),
        );
    }

    // Album cover with accent gradient + glossy top highlight
    let pad = (pill_h * 0.18).clamp(4.0, 11.0);
    let art = (pill_h - pad * 2.0).max(11.0);
    let art_r = Rect::new(pill.x + pad, pill.center_y() - art * 0.5, art, art);
    let comp = Color::rgb(
        pack.accent.2.saturating_add(30),
        pack.accent.0.saturating_add(20),
        pack.accent.1.saturating_add(40),
    );
    dc.fill_gradient_v(art_r, (art * 0.22).clamp(3.0, 8.0), accent, comp);
    if full {
        dc.fill_rounded(
            Rect::new(art_r.x + 3.0, art_r.y + 3.0, art_r.w - 6.0, art_r.h * 0.32),
            3.0,
            Color::rgba(255, 255, 255, 0.24),
        );
    }

    // Center track metadata + progress bar
    let wave_w = if full { 44.0 } else { 24.0 };
    let text_x = art_r.right() + (if full { 10.0 } else { 6.0 });
    let text_w = (pill.right() - pad - wave_w - text_x).max(12.0);
    if full {
        let title_spec = FontSpec { size_tenths: 105, weight: 600, align: TextAlign::Left, wrap: false, vcenter: true };
        let sub_spec = FontSpec { size_tenths: 86, weight: 400, align: TextAlign::Left, wrap: false, vcenter: true };
        dc.draw_text("Midnight Glass", Rect::new(text_x, art_r.y, text_w, 14.0), title_spec, Color::rgb(245, 247, 255));
        dc.draw_text("Aether Audio", Rect::new(text_x, art_r.y + 13.0, text_w, 12.0), sub_spec, Color::rgba(196, 206, 232, 0.70));
        let py = art_r.bottom() - 4.0;
        dc.fill_rounded(Rect::new(text_x, py, text_w, 2.8), 1.4, Color::rgba(255, 255, 255, 0.16));
        dc.fill_rounded(Rect::new(text_x, py, text_w * 0.58, 2.8), 1.4, accent);
    } else {
        dc.fill_rounded(Rect::new(text_x, art_r.y + 2.0, text_w * 0.85, 2.5), 1.2, Color::rgba(240, 244, 255, 0.80));
        dc.fill_rounded(Rect::new(text_x, art_r.bottom() - 4.0, text_w * 0.60, 2.0), 1.0, accent);
    }

    // 6-bar equalizer waveform on the right
    let bars: [f32; 6] = [0.36, 0.78, 0.54, 0.94, 0.66, 0.42];
    let step = if full { 5.5 } else { 3.5 };
    let bw = if full { 2.8 } else { 2.0 };
    for (i, &frac) in bars.iter().enumerate() {
        let bh = (art * 0.76 * frac).max(3.5);
        let bx = pill.right() - pad - (bars.len() - 1 - i) as f32 * step - bw;
        dc.fill_rounded(
            Rect::new(bx, pill.center_y() - bh * 0.5, bw, bh),
            bw * 0.5,
            accent.with_alpha(0.65 + frac * 0.35),
        );
    }

    // Subtle distant dock silhouette at bottom so the screen framing feels authentic
    let dw = (r.w * 0.42).clamp(36.0, 148.0);
    let dh = (r.h * 0.09).clamp(6.0, 15.0);
    let dock = Rect::new(r.center_x() - dw * 0.5, r.bottom() - dh - (r.h * 0.05).clamp(3.0, 8.0), dw, dh);
    dc.fill_rounded(dock, dh * 0.45, Color::rgba(14, 16, 26, 0.52));
    dc.stroke_rounded(dock, dh * 0.45, Color::rgba(255, 255, 255, 0.12), 0.8);
}

/// Build a complete 5-swatch palette (`Base`, `Surface`, `Card`, `Accent`, `Text`) for any pack.
pub fn pack_palette(pack: &StorePack) -> [(&'static str, (u8, u8, u8)); 5] {
    let (ar, ag, ab) = pack.accent;
    let mix = |base: u8, tint: u8, t: f32| -> u8 {
        ((f32::from(base) * (1.0 - t) + f32::from(tint) * t).round().clamp(0.0, 255.0)) as u8
    };
    let (mut base, mut surface, mut card, accent, mut text) = if pack.dark_preview {
        (
            (mix(11, ar, 0.06), mix(13, ag, 0.06), mix(20, ab, 0.08)),
            (mix(19, ar, 0.09), mix(22, ag, 0.09), mix(33, ab, 0.11)),
            (mix(28, ar, 0.12), mix(32, ag, 0.12), mix(46, ab, 0.15)),
            pack.accent,
            (238, 241, 248),
        )
    } else {
        (
            (mix(243, ar, 0.05), mix(245, ag, 0.05), mix(250, ab, 0.06)),
            (mix(252, ar, 0.03), mix(253, ag, 0.03), mix(255, ab, 0.04)),
            (mix(233, ar, 0.08), mix(237, ag, 0.08), mix(246, ab, 0.10)),
            pack.accent,
            (22, 26, 38),
        )
    };

    let mut accent_out = accent;
    match pack.palette.as_slice() {
        [] => {}
        [c0] => accent_out = *c0,
        [c0, c1] => {
            base = *c0;
            accent_out = *c1;
        }
        [c0, c1, c2] => {
            base = *c0;
            surface = *c1;
            accent_out = *c2;
        }
        [c0, c1, c2, c3] => {
            base = *c0;
            surface = *c1;
            card = *c2;
            accent_out = *c3;
        }
        [c0, c1, c2, c3, c4, ..] => {
            base = *c0;
            surface = *c1;
            card = *c2;
            accent_out = *c3;
            text = *c4;
        }
    }

    [
        ("Base", base),
        ("Surface", surface),
        ("Card", card),
        ("Accent", accent_out),
        ("Text", text),
    ]
}

/// Draw 5 labeled rounded palette swatches with role name and `#RRGGBB` hex hint.
pub fn draw_labeled_palette(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    area: Rect,
    swatches: &[(&str, (u8, u8, u8))],
) {
    if swatches.is_empty() {
        return;
    }
    let gap = 8.0;
    let count = swatches.len() as f32;
    let slot_w = ((area.w - gap * (count - 1.0)) / count).clamp(44.0, 82.0);
    let chip_h = 26.0;
    let hex_spec = FontSpec {
        size_tenths: 95,
        weight: 400,
        align: TextAlign::Left,
        wrap: false,
        vcenter: true,
    };
    for (i, &(role, (r, g, b))) in swatches.iter().enumerate() {
        let x = area.x + i as f32 * (slot_w + gap);
        let chip = Rect::new(x, area.y, slot_w, chip_h);
        dc.fill_rounded(chip, 6.0, Color::rgb(r, g, b));
        dc.stroke_rounded(chip, 6.0, theme.card_border, 1.0);
        dc.draw_text(
            role,
            Rect::new(x, chip.bottom() + 4.0, slot_w, 14.0),
            FontSpec::caption(),
            theme.text_secondary,
        );
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        dc.draw_text(
            &hex,
            Rect::new(x, chip.bottom() + 18.0, slot_w, 13.0),
            hex_spec,
            theme.text_muted,
        );
    }
}
