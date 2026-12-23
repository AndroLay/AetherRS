//! Pill format mengambang di atas seleksi di editor: B, I, H, </>.
//! Muncul bila ada seleksi multi-karakter. Diletakkan di atas awal seleksi; bila tidak muat, di bawahnya.
//! Hit: `Hit::Fmt(k)` dengan k sama seperti tombol bilah perintah (0 tebal, 1 miring, 2 judul, 3 kode).
#![allow(dead_code)]

use crate::notepad::gfx::{px, Ctx, Hit, R};

/// Flag DrawText: tengah, tengah vertikal, satu baris.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;

/// Label tombol dan gaya hurufnya: (teks, tebal, miring).
const BTNS: [(&str, bool, bool); 7] = [
    ("B", true, false),
    ("I", false, true),
    ("H", false, false),
    ("</>", false, false),
    ("[]", false, false),
    ("~~", false, false),
    ("\u{2022}", false, false),
];

/// Gambar pill. `anchor` = garis vertikal kecil di awal seleksi (x, atas baris, bawah baris).
/// `bounds` = area editor; pill tidak keluar dari area ini.
pub fn paint(cx: &mut Ctx, bounds: R, anchor: R, face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let bw = px(dpi, 30);
    let h = px(dpi, 28);
    let pad = px(dpi, 4);
    let gap = px(dpi, 6);
    let w = bw * BTNS.len() as i32 + pad * 2;

    // Di atas seleksi bila muat; jika tidak, di bawahnya.
    let mut top = anchor.t - h - gap;
    if top < bounds.t + gap {
        top = anchor.b + gap;
    }
    if top + h > bounds.b {
        return;
    }
    let mut left = anchor.l.max(bounds.l + gap);
    if left + w > bounds.r - gap {
        left = bounds.r - gap - w;
    }
    let r = R::new(left, top, left + w, top + h);

    let th = cx.th;
    cx.cv.round(r, px(dpi, 8), th.find_bg);
    cx.cv.round_frame(r, px(dpi, 8), th.line);

    for (i, (label, bold, italic)) in BTNS.iter().enumerate() {
        let k = i as u8;
        let br = R::new(left + pad + bw * i as i32, top + pad, left + pad + bw * (i as i32 + 1), top + h - pad);
        if hover == Some(Hit::Fmt(k)) {
            cx.cv.round(br, px(dpi, 6), th.hover);
        }
        let weight = if *bold { 700 } else { 400 };
        let f = cx.font(face, base, weight, *italic);
        cx.cv.text_box(f, br, label, th.text, CENTER_VC);
        cx.hit(br, Hit::Fmt(k));
    }
}
