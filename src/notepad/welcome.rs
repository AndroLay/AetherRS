//! Layar sambutan untuk Untitled yang belum pernah diketik: logo dan judul sebaris, lalu dua kartu
//! berdampingan (Quick Start dan Recent Files). Bila jendela sempit, kartu ditumpuk.
//! Setiap baris mendaftarkan hit-nya sendiri (`Hit::Welcome` atau `Hit::Recent`).
#![allow(dead_code)]

use std::path::PathBuf;

use crate::notepad::gfx::{px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

/// Jumlah maksimal berkas terbaru yang ditampilkan di layar sambutan.
pub const MAX_SHOWN: usize = 5;

/// Flag DrawText: rata kiri, tengah vertikal, satu baris, tanpa awalan '&'.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// Flag DrawText: rata tengah, tengah vertikal, satu baris.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Tambahan flag DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;

/// Gambar layar sambutan di dalam `area`. `base` adalah ukuran font dasar dalam pt.
pub fn paint(cx: &mut Ctx, area: R, recent: &[PathBuf], face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let row_h = p(46);
    let rows = recent.len().clamp(1, MAX_SHOWN).max(3) as i32;
    let card_h = p(64) + rows * row_h + p(12);
    let gap = p(24);
    let side = area.w() >= p(820);
    let card_w = if side { p(380) } else { (area.w() - p(48)).clamp(p(240), p(440)) };
    let cards_h = if side { card_h } else { card_h * 2 + gap };
    let head_h = p(64) + p(18) + p(28) + p(48);
    let mut y = area.t + ((area.h() - head_h - cards_h) / 2).max(p(16));

    // Logo dan judul sebaris.
    let f_title = cx.font(face, base + 18, 600, false);
    let title_w = cx.cv.width(f_title, "Notepad");
    let logo = p(56);
    let lx = area.l + (area.w() - logo - p(18) - title_w) / 2;
    let tile = R::at(lx, y + (p(64) - logo) / 2, logo, logo);
    cx.cv.app_icon(tile);
    cx.cv.text_box(f_title, R::at(tile.r + p(18), y, title_w + p(8), p(64)), "Notepad", th.text, LEFT_VC);
    y += p(64) + p(18);
    let f_sub = cx.font(face, base + 3, 400, false);
    cx.cv.text_box(f_sub, R::at(area.l, y, area.w(), p(28)), "A modern, lightweight markdown editor.", th.muted, CENTER_VC);
    y += p(28) + p(48);

    let (r1, r2) = if side {
        let l = area.l + (area.w() - card_w * 2 - gap) / 2;
        (R::at(l, y, card_w, card_h), R::at(l + card_w + gap, y, card_w, card_h))
    } else {
        let l = area.l + (area.w() - card_w) / 2;
        (R::at(l, y, card_w, card_h), R::at(l, y + card_h + gap, card_w, card_h))
    };

    let f_head = cx.font(face, base + 5, 600, false);
    let f_row = cx.font(face, base + 2, 400, false);

    // Kartu Quick Start.
    card_bg(cx, r1);
    cx.cv.text_box(f_head, R::at(r1.l + p(24), r1.t + p(14), card_w - p(48), p(40)), "Quick Start", th.text, LEFT_VC);
    let keys = [
        (Kind::Doc, "New Document (Ctrl+N)"),
        (Kind::Folder, "Open File (Ctrl+O)"),
        (Kind::Split, "Toggle Split Preview (Ctrl+Shift+M)"),
    ];
    let mut ry = r1.t + p(64);
    for (i, (kind, label)) in keys.iter().enumerate() {
        let h = Hit::Welcome(i as u8);
        row(cx, R::at(r1.l + p(10), ry, card_w - p(20), row_h), *kind, label, f_row, hover == Some(h));
        cx.hit(R::at(r1.l + p(10), ry, card_w - p(20), row_h), h);
        ry += row_h;
    }

    // Kartu Recent Files.
    card_bg(cx, r2);
    cx.cv.text_box(f_head, R::at(r2.l + p(24), r2.t + p(14), card_w - p(48), p(40)), "Recent Files", th.text, LEFT_VC);
    let mut ry = r2.t + p(64);
    if recent.is_empty() {
        cx.cv.text_box(f_row, R::at(r2.l + p(24), ry, card_w - p(48), row_h), "No recent files yet.", th.muted, LEFT_VC);
    }
    for (i, path) in recent.iter().take(MAX_SHOWN).enumerate() {
        let h = Hit::Recent(i);
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let r = R::at(r2.l + p(10), ry, card_w - p(20), row_h);
        row(cx, r, Kind::Doc, &name, f_row, hover == Some(h));
        cx.hit(r, h);
        ry += row_h;
    }
}

/// Satu baris kartu: ikon, label, dan sorotan saat disorot kursor.
fn row(cx: &mut Ctx, r: R, kind: Kind, label: &str, font: windows_sys::Win32::Graphics::Gdi::HFONT, hot: bool) {
    let p = |v: i32| px(cx.dpi, v);
    if hot {
        cx.cv.round(r, p(6), cx.th.hover);
    }
    let ic = R::at(r.l + p(14), r.t + (r.h() - p(20)) / 2, p(20), p(20));
    icons::draw(&cx.cv, kind, ic, cx.th.muted);
    cx.cv.text_box(font, R::new(ic.r + p(16), r.t, r.r - p(10), r.b), label, cx.th.text, LEFT_VC | ELLIPSIS);
}

/// Latar kartu: isi `card` dan garis tepi tipis.
fn card_bg(cx: &Ctx, r: R) {
    let rad = px(cx.dpi, 10);
    cx.cv.round(r, rad, cx.th.card);
    cx.cv.round_frame(r, rad, cx.th.line);
}
