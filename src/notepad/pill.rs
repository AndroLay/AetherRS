//! Pill pencarian mengambang di pojok kanan atas pane editor (Ctrl+F, Ctrl+H).
//! Baris 1: label "Find", kolom kueri, hitungan, panah atas/bawah, toggle ganti, tutup.
//! Baris 2 (mode ganti): label "With", kolom ganti, tombol "Replace" dan "All".
//! Hit: 0 atas, 1 bawah, 2 toggle ganti, 3 tutup, 4 ganti satu, 5 ganti semua,
//! 6 kolom kueri (dan latar pill), 7 kolom ganti.
#![allow(dead_code)]

use windows_sys::Win32::Graphics::Gdi::HFONT;

use aether_text::find::Find;
use crate::notepad::gfx::{px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

/// Flag DrawText: kiri, tengah vertikal, satu baris, tanpa awalan '&'.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// Flag DrawText: kanan, tengah vertikal, satu baris.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// Flag DrawText: tengah, tengah vertikal, satu baris.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Tambahan flag DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;
/// Lebar pill yang diinginkan (piksel logis, sebelum DPI).
const WIDTH: i32 = 520;

/// Persegi luar pill di pojok kanan atas `editor`. `replace` menambah baris kedua.
pub fn rect(editor: R, dpi: u32, replace: bool) -> R {
    let p = |v: i32| px(dpi, v);
    let w = (editor.w() - p(24)).min(p(WIDTH)).max(p(180));
    let x = editor.r - w - p(16);
    let y = editor.t + p(12);
    let rows = if replace { 2 } else { 1 };
    let gap = if replace { p(6) } else { 0 };
    let h = p(8) * 2 + p(32) * rows + gap;
    R::at(x, y, w, h)
}

/// Persegi berpusat di `r` dengan sisi `s`.
fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// Tombol ikon persegi dengan tepi kanan `right` di baris `y`. Mengembalikan persegi tombol.
fn icon_btn(cx: &mut Ctx, right: i32, y: i32, size: i32, k: u8, kind: Kind, hover: Option<Hit>) -> R {
    let dpi = cx.dpi;
    let b = R::at(right - size, y, size, size);
    let h = Hit::Find(k);
    if hover == Some(h) {
        cx.cv.round(b, px(dpi, 6), cx.th.hover);
    }
    icons::draw(&cx.cv, kind, sq(b, px(dpi, 12)), cx.th.text);
    cx.hit(b, h);
    b
}

/// Tombol teks (Replace, All) di `r` dengan sorotan saat kursor di atasnya.
fn text_btn(cx: &mut Ctx, f: HFONT, r: R, label: &str, k: u8, hover: Option<Hit>) {
    let h = Hit::Find(k);
    if hover == Some(h) {
        cx.cv.round(r, px(cx.dpi, 6), cx.th.hover);
    }
    cx.cv.text_box(f, r, label, cx.th.text, CENTER_VC);
    cx.hit(r, h);
}

/// Kolom isian: latar membulat, tepi aksen bila fokus, teks, dan karet bila `caret`.
fn field(cx: &mut Ctx, f: HFONT, r: R, id: &'static str, text: &str, on: bool, caret: bool) {
    let dpi = cx.dpi;
    let th = cx.th;
    cx.cv.round(r, px(dpi, 6), th.input);
    if on {
        cx.cv.round_frame(r, px(dpi, 6), th.accent);
    }
    let inner = R::new(r.l + px(dpi, 8), r.t, r.r - px(dpi, 8), r.b);
    let x_of = |cx: &Ctx, at: usize| (inner.l + cx.cv.width(f, &text[..at])).min(inner.r - px(dpi, 2));
    let (at, sel) = if on { crate::text_edit::view(id, text) } else { (0, 0..0) };
    if !sel.is_empty() {
        let (a, b) = (x_of(cx, sel.start), x_of(cx, sel.end));
        cx.cv.fill(R::new(a, r.t + px(dpi, 5), b, r.b - px(dpi, 5)), th.sel);
    }
    cx.cv.text_box(f, inner, text, th.text, LEFT_VC | ELLIPSIS);
    if on && caret && sel.is_empty() {
        let x = x_of(cx, at);
        cx.cv.fill(R::at(x, r.t + px(dpi, 6), px(dpi, 2), r.h() - px(dpi, 12)), th.accent);
    }
}

/// Gambar pill. `focus` = pill sedang menerima ketikan; `caret` = karet kedip sedang tampil.
/// Pemanggil menggambar pill paling akhir agar menimpa editor.
pub fn paint(
    cx: &mut Ctx,
    editor: R,
    find: &Find,
    face: &str,
    base: i32,
    hover: Option<Hit>,
    focus: bool,
    caret: bool,
) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let r = rect(editor, dpi, find.replace);
    cx.cv.round(r, p(10), th.find_bg);
    cx.cv.round_frame(r, p(10), th.line);
    // Latar pill mendaftar dulu; tombol dan kolom di bawah mendaftar belakangan (menang).
    cx.hit(r, Hit::Find(6));

    let f = cx.font(face, base, 400, false);
    let fs = cx.font(face, base - 1, 400, false);
    let bh = p(32);
    let bs = p(28);
    let gap = p(2);
    let y1 = r.t + p(8);

    // Baris 1, dari kanan: tutup, toggle ganti, bawah, atas.
    let close = icon_btn(cx, r.r - p(8), y1, bs, 3, Kind::Close, hover);
    let tog_kind = if find.replace { Kind::Down } else { Kind::Right };
    let tog = icon_btn(cx, close.l - gap, y1, bs, 2, tog_kind, hover);
    let down = icon_btn(cx, tog.l - gap, y1, bs, 1, Kind::Down, hover);
    let up = icon_btn(cx, down.l - gap, y1, bs, 0, Kind::Up, hover);

    // Match case and whole word: a filled button is on.
    let mut left = up.l - gap;
    for (k, label, on) in [(9u8, "W", find.word), (8, "Aa", find.case)] {
        let b = R::at(left - bs, y1, bs, bs);
        if on {
            cx.cv.round(b, p(6), th.accent);
        } else if hover == Some(Hit::Find(k)) {
            cx.cv.round(b, p(6), th.hover);
        }
        let dark_text = crate::notepad::gfx::lum(th.accent) > 140;
        cx.cv.text_box(fs, b, label, if !on { th.muted } else if dark_text { 0x101010 } else { 0xFFFFFF }, CENTER_VC);
        cx.hit(b, Hit::Find(k));
        left = b.l - gap;
    }

    let count = cx.cv.width(fs, "0 of 0");
    let up = R::new(left, y1, left, y1 + bs);
    let cl = R::new(up.l - p(8) - count.max(p(64)), y1, up.l - p(8), y1 + bh);
    cx.cv.text_box(fs, cl, &find.count_label(), th.muted, RIGHT_VC);

    let lbl_w = p(40);
    let lx = r.l + p(12);
    cx.cv.text_box(f, R::new(lx, y1, lx + lbl_w, y1 + bh), "Find", th.muted, LEFT_VC);
    let qin = R::new(lx + lbl_w + p(2), y1 + p(2), cl.l - p(8), y1 + bh - p(2));
    field(cx, f, qin, "notepad-find", &find.query, focus && !find.focus_repl, caret);
    cx.hit(qin, Hit::Find(6));

    if find.replace {
        let y2 = y1 + bh + p(6);
        cx.cv.text_box(f, R::new(lx, y2, lx + lbl_w, y2 + bh), "With", th.muted, LEFT_VC);
        let all = R::new(r.r - p(8) - p(44), y2, r.r - p(8), y2 + bh);
        let rep = R::new(all.l - gap - p(76), y2, all.l - gap, y2 + bh);
        let rin = R::new(qin.l, y2 + p(2), rep.l - p(8), y2 + bh - p(2));
        field(cx, f, rin, "notepad-with", &find.repl, focus && find.focus_repl, caret);
        cx.hit(rin, Hit::Find(7));
        text_btn(cx, f, rep, "Replace", 4, hover);
        text_btn(cx, f, all, "All", 5, hover);
    }
}
