//! Folders, recent files, the Recycle Bin and pictures.

use crate::widget_logic as wl;
use crate::drawing::{RT, RT_GEN, TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_SM, d2d_bitmap_bgra, fill_rr, glyph, rf, rgba};
use crate::prelude::*;
use crate::win::sf;
use super::backdrop::wg_rrect;
use super::feeds::{Feed, extra, feed_want};
use super::kit::{Al, BLUE, Cx, GREEN, ORANGE, RED, REG, SEMI, TEAL, VIOLET, col, disc, hue};

pub(super) fn x_folders(c: &mut Cx) {
    const F: [(&str, u16, u32); 8] = [
        ("Downloads", 0xE896, GREEN),
        ("Documents", 0xE8A5, BLUE),
        ("Pictures", 0xE8B9, TEAL),
        ("Desktop", 0xE7F4, VIOLET),
        ("Music", 0xE8D6, RED),
        ("Videos", 0xE8B2, ORANGE),
        ("This PC", 0xE977, BLUE),
        ("Recycle Bin", 0xE74D, 0x8E8E93),
    ];
    let cw = (c.wd() - 20.0) / 4.0;
    for (i, (name, g, tint)) in F.iter().enumerate() {
        let cx = 10.0 + cw * ((i % 4) as f32 + 0.5);
        let y = 13.0 + (i / 4) as f32 * 66.0;
        let q = 18.0;
        fill_rr(sf(cx - q), sf(y), sf(cx + q), sf(y + q * 2.0), sf(10.0), col(*tint), 1.0);
        glyph(*g, TF_GLYPH.borrow().as_ref(), sf(cx), sf(y + q), sf(11.0), col(0xFFFFFF), 1.0);
        c.t(name, 10.0, REG, Al::C, [cx - cw / 2.0, y + 38.0, cx + cw / 2.0, y + 54.0], c.pal.text);
        c.hit(rf(sf(cx - cw / 2.0), sf(y - 3.0), sf(cx + cw / 2.0), sf(y + 56.0)), format!("wx:folder:{name}"));
    }
}

fn file_tint(name: &str) -> (u32, u16) {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" => (TEAL, 0xE8B9),
        "mp4" | "mkv" | "mov" | "avi" | "webm" => (VIOLET, 0xE8B2),
        "mp3" | "flac" | "wav" | "m4a" | "ogg" => (RED, 0xE8D6),
        "pdf" => (RED, 0xEA90),
        "xls" | "xlsx" | "csv" => (GREEN, 0xE80A),
        "ppt" | "pptx" => (ORANGE, 0xE786),
        "zip" | "rar" | "7z" => (0x8E8E93, 0xE7B8),
        _ => (BLUE, 0xE8A5),
    }
}

pub(super) fn x_recent(c: &mut Cx) {
    feed_want(Feed::Recents);
    let list = if c.preview {
        ["Budget 2027.xlsx", "Harbour walk.jpg", "Meeting notes.docx", "Trip plan.pdf"].map(|s| (s.to_string(), String::new())).to_vec()
    } else {
        extra().recents.clone()
    };
    let rows = (((c.h / sf(1.0)) - 36.0) / 27.0).floor().max(1.0) as usize;
    let r = c.wd() - 14.0;
    c.t("Recent files", 12.0, SEMI, Al::L, [16.0, 10.0, r, 27.0], c.pal.text);
    if list.is_empty() {
        c.t("Files you open will show up here", 11.5, REG, Al::L, [16.0, 60.0, r, 80.0], c.pal.sub);
    }
    for (i, (name, _)) in list.iter().take(rows).enumerate() {
        let y = 32.0 + i as f32 * 27.0;
        let (tint, g) = file_tint(name);
        fill_rr(sf(16.0), sf(y + 1.0), sf(38.0), sf(y + 23.0), sf(6.0), col(tint), 1.0);
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(27.0), sf(y + 12.0), sf(9.0), col(0xFFFFFF), 1.0);
        c.t(name, 12.0, REG, Al::L, [46.0, y, r, y + 24.0], c.pal.text);
        c.hit(rf(sf(10.0), sf(y - 1.0), sf(r), sf(y + 25.0)), format!("wx:recent:{i}"));
    }
}

pub(super) fn x_bin(c: &mut Cx) {
    feed_want(Feed::Bin);
    let bin = extra().bin;
    let r = c.wd() - 14.0;
    let (n, bytes) = bin.unwrap_or((0, 0));
    disc(sf(31.0), sf(31.0), sf(16.0), hue(if n > 0 { ORANGE } else { 0x8E8E93 }));
    glyph(0xE74D, TF_GLYPH.borrow().as_ref(), sf(31.0), sf(31.0), sf(11.0), col(0xFFFFFF), 1.0);
    let main = if n == 0 { "Empty".to_string() } else { wl::size_text(bytes) };
    c.t(&main, 21.0, SEMI, Al::L, [15.0, 60.0, r, 88.0], c.pal.text);
    let sub = match n {
        0 => "Nothing to clean up".to_string(),
        1 => "1 item".into(),
        _ => format!("{n} items"),
    };
    c.t(&sub, 11.0, REG, Al::L, [15.0, 87.0, r, 103.0], c.pal.sub);
    c.t("Recycle Bin", 11.5, SEMI, Al::L, [15.0, 114.0, r, 132.0], c.pal.sub);
    c.bg = Some("wx:folder:Recycle Bin".into());
}

/// Fill the card with a picture, rounded like the card.
pub(super) fn cover_card(c: &Cx, bmp: &ID2D1Bitmap) {
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    // SAFETY: drawing inside BeginDraw/EndDraw; the brush keeps the bitmap alive.
    unsafe {
        let sz = bmp.GetSize();
        let src = wl::cover(sz.width, sz.height, c.w, c.h);
        let k = c.w / (src[2] - src[0]).max(0.01);
        let m = windows_numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: -src[0] * k, M32: -src[1] * k };
        let Ok(br) = rt.CreateBitmapBrush(bmp, None, None) else { return };
        br.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
        br.SetTransform(&m);
        rt.FillRoundedRectangle(&wg_rrect(0.0, 0.0, c.w, c.h, c.rad), &br);
    }
}

pub(super) fn x_photo(c: &mut Cx) {
    feed_want(Feed::Photo);
    static BMP: SyncCell<RefCell<Option<(u32, i32, ID2D1Bitmap)>>> = SyncCell::new(RefCell::new(None));
    let gen = RT_GEN.get();
    let (serial, none, path) = {
        let e = extra();
        (e.photo.serial, e.photo_none, e.photo.path.clone())
    };
    let fresh = BMP.borrow().as_ref().is_some_and(|b| b.0 == serial && b.1 == gen);
    if serial > 0 && !fresh {
        let rt = RT.borrow().as_ref().cloned();
        let e = extra();
        let made = rt.and_then(|rt| d2d_bitmap_bgra(&rt, e.photo.w, e.photo.h, &e.photo.px, e.photo.w * 4));
        drop(e);
        *BMP.borrow_mut() = made.map(|b| (serial, gen, b));
    }
    let bmp = BMP.borrow().as_ref().map(|b| b.2.clone());
    match bmp {
        Some(b) => {
            cover_card(c, &b);
            // Next picture: a quiet button in the corner.
            let (x, y) = (c.w - sf(24.0), c.h - sf(24.0));
            disc(x, y, sf(12.0), rgba(0, 0, 0, 0.38));
            glyph(0xE72A, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(8.0), col(0xFFFFFF), 1.0);
            c.hit(rf(x - sf(18.0), y - sf(18.0), c.w, c.h), "wx:photo_next");
            c.bg = Some(format!("wx:open:{path}"));
        }
        None => {
            c.flood(col(0x5AC8FA), col(0x2C6BE0));
            glyph(0xE8B9, TF_GLYPH_LG.borrow().as_ref(), c.w / 2.0, c.h / 2.0 - sf(10.0), sf(26.0), col(0xFFFFFF), 1.0);
            let mid = c.wd() / 2.0;
            let y = c.h / sf(1.0) / 2.0 + 22.0;
            c.t(if none { "No pictures found" } else { "Photos" }, 12.0, SEMI, Al::C, [mid - 90.0, y, mid + 90.0, y + 20.0], col(0xFFFFFF));
            c.bg = Some("wx:folder:Pictures".into());
        }
    }
}
