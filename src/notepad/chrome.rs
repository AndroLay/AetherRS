//! Bilah judul (ikon, tab, tombol jendela), bilah perintah berikon, dan bilah status.
//! `layout` membagi jendela klien menjadi area. Setiap bagian mendaftarkan hit-nya sendiri.
#![allow(dead_code)]

use windows_sys::Win32::Graphics::Gdi::HFONT;

use crate::notepad::gfx::{mix, px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

/// Flag DrawText: kiri, tengah vertikal, satu baris, tanpa awalan '&'.
const LEFT_VC: u32 = 4 | 32 | 2048;
/// Flag DrawText: tengah, tengah vertikal, satu baris.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
/// Flag DrawText: kanan, tengah vertikal, satu baris.
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;
/// Flag DT_END_ELLIPSIS.
const ELLIPSIS: u32 = 32768;
/// Warna tombol tutup jendela saat disorot.
const CLOSE_HOT: u32 = 0xC42B1C;

/// Area utama jendela. Dihitung ulang setiap paint dan setiap ukuran berubah.
#[derive(Clone, Copy, Debug, Default)]
pub struct Geo {
    pub title: R,
    pub cmd: R,
    pub content: R,
    pub status: R,
    /// Pane editor. Bila preview mati, ini kolom teks yang dipusatkan.
    pub editor: R,
    /// Pane preview. Kosong bila preview mati.
    pub preview: R,
    /// Pemisah 1 px antara editor dan preview. Kosong bila preview mati.
    pub divider: R,
}

/// Hitung area jendela untuk klien `w` x `h`. `bars` = bilah perintah tampil (tidak di Settings).
/// `split` = persen lebar editor saat preview tampil (20..=80).
/// `compact` = bilah judul 38 px yang memuat menu dan format; bilah perintah terpisah dihilangkan.
pub fn layout(w: i32, h: i32, dpi: u32, bars: bool, status: bool, preview: bool, split: i32, compact: bool) -> Geo {
    let p = |v: i32| px(dpi, v);
    // Mode klasik: bilah tab lebih tinggi agar tab terlihat jelas, bilah menu di bawahnya lebih pendek.
    let tb = if compact { p(38) } else { p(44) };
    let cb = if bars && !compact { p(30) } else { 0 };
    let sb = if bars && status { p(24) } else { 0 };
    let content = R::new(0, tb + cb, w, (h - sb).max(tb + cb));
    let (editor, pv, div) = if preview {
        let sx = content.l + content.w() * split.clamp(20, 80) / 100;
        (
            R::new(content.l, content.t, sx, content.b),
            R::new(sx + 1, content.t, content.r, content.b),
            R::new(sx, content.t, sx + 1, content.b),
        )
    } else {
        let cw = content.w().min(p(980));
        let l = content.l + (content.w() - cw) / 2;
        (R::new(l, content.t, l + cw, content.b), R::default(), R::default())
    };
    Geo {
        title: R::new(0, 0, w, tb),
        cmd: R::new(0, tb, w, tb + cb),
        content,
        status: R::new(0, h - sb, w, h),
        editor,
        preview: pv,
        divider: div,
    }
}

/// Persegi bujursangkar berpusat di `r` dengan sisi `s`.
fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// Latar membulat untuk tombol yang sedang disorot.
fn hover_fill(cx: &Ctx, r: R, on: bool, c: u32) {
    if on {
        cx.cv.round(r, px(cx.dpi, 6), c);
    }
}

/// Bilah judul: ikon, nama aplikasi, tab, tombol "+", dan tombol jendela.
/// `tabs` berisi label setiap tab (sudah termasuk penanda belum tersimpan). `active` = indeks tab aktif.
/// `cmd` = `Some(mode)` bila grup perintah (menu, format, mode) ditampilkan inline di bilah ini (mode compact).
pub fn paint_title(
    cx: &mut Ctx,
    t: R,
    face: &str,
    mono: &str,
    base: i32,
    tabs: &[String],
    active: usize,
    hover: Option<Hit>,
    zoomed: bool,
    cmd: Option<u8>,
    numbers: bool,
) {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    cx.cv.fill(t, th.title);
    cx.hit(t, Hit::Caption);

    let logo = R::at(p(12), (t.h() - p(20)) / 2, p(20), p(20));
    cx.cv.app_icon(logo);
    let f_name = cx.font(face, base, 600, false);
    let name_w = cx.cv.width(f_name, "Notepad");
    cx.cv.text_box(f_name, R::new(p(40), t.t, p(40) + name_w + p(8), t.b), "Notepad", th.text, LEFT_VC);

    let cap = p(46);
    let mut tx0 = p(128);
    if let Some(mode) = cmd {
        let x0 = p(40) + name_w + p(16);
        let end = paint_cmd(cx, t, x0, face, mono, base, mode, hover, true, numbers);
        tx0 = end + p(12);
    }
    let tx1 = t.r - cap * 3 - p(40);
    let n = tabs.len().max(1) as i32;
    let tw = ((tx1 - tx0) / n).clamp(p(64), p(180));
    let f_tab = cx.font(face, base, 400, false);
    let mut x = tx0;
    for (i, label) in tabs.iter().enumerate() {
        let r = R::at(x, p(6), tw - p(2), t.h() - p(6));
        let on = i == active;
        let fill = if on {
            th.tab_on
        } else if hover == Some(Hit::Tab(i)) {
            th.hover
        } else {
            th.tab_off
        };
        // Sudut bawah dibuat tegak agar menyatu dengan bilah perintah di bawahnya.
        cx.cv.round(r, p(8), fill);
        cx.cv.fill(R::new(r.l, r.b - p(8), r.r, r.b), fill);
        cx.hit(r, Hit::Tab(i));
        let fg = if on { th.text } else { th.muted };
        cx.cv.text_box(f_tab, R::new(r.l + p(12), r.t, r.r - p(28), r.b), label, fg, LEFT_VC | ELLIPSIS);
        let xb = sq(R::at(r.r - p(24), r.t, p(24), r.h()), p(10));
        if hover == Some(Hit::TabClose(i)) {
            cx.cv.round(sq(xb, p(18)), p(4), th.hover);
        }
        icons::draw(&cx.cv, Kind::Close, xb, fg);
        cx.hit(R::at(r.r - p(26), r.t, p(26), r.h()), Hit::TabClose(i));
        x += tw;
    }

    let plus = R::new(x + p(4), p(8), x + p(40), t.h() - p(8));
    hover_fill(cx, plus, hover == Some(Hit::NewTab), th.hover);
    icons::draw(&cx.cv, Kind::Plus, sq(plus, p(12)), th.text);
    cx.hit(plus, Hit::NewTab);

    let mn = R::new(t.r - cap * 3, t.t, t.r - cap * 2, t.b);
    let mx = R::new(t.r - cap * 2, t.t, t.r - cap, t.b);
    let cl = R::new(t.r - cap, t.t, t.r, t.b);
    if hover == Some(Hit::Min) {
        cx.cv.fill(mn, th.hover);
    }
    if hover == Some(Hit::Max) {
        cx.cv.fill(mx, th.hover);
    }
    let hot = hover == Some(Hit::Close);
    if hot {
        cx.cv.fill(cl, CLOSE_HOT);
    }
    let ic = p(10);
    icons::draw(&cx.cv, Kind::Min, sq(mn, ic), th.text);
    icons::draw(&cx.cv, if zoomed { Kind::Restore } else { Kind::Max }, sq(mx, ic), th.text);
    icons::draw(&cx.cv, Kind::Close, sq(cl, ic), if hot { 0xFFFFFF } else { th.text });
    cx.hit(mn, Hit::Min);
    cx.hit(mx, Hit::Max);
    cx.hit(cl, Hit::Close);
}

/// Grup perintah: menu berikon (File, Edit, View), tombol format, tombol mode, dan gear.
/// Latar tidak digambar di sini; pemanggil yang mengisinya. `r` menentukan tinggi dan posisi vertikal.
/// Mulai dari `x0`. `inline_gear` = gear diletakkan tepat setelah tombol mode (mode compact).
/// Bila tidak inline, gear di tepi kanan `r`. Mengembalikan koordinat x kanan dari elemen terakhir.
/// `mono` = font untuk tombol `</>`.
/// `mode`: 0 editor, 1 preview, 2 split. Tombol mode menampilkan mode aktif; klik berpindah ke berikutnya.
pub fn paint_cmd(
    cx: &mut Ctx,
    r: R,
    x0: i32,
    face: &str,
    mono: &str,
    base: i32,
    mode: u8,
    hover: Option<Hit>,
    inline_gear: bool,
    numbers: bool,
) -> i32 {
    let dpi = cx.dpi;
    let p = |v: i32| px(dpi, v);
    let th = cx.th;
    let f = cx.font(face, base, 400, false);
    let by = r.t + p(4);
    let bh = r.h() - p(8);

    let items = ["File", "Edit", "View", "Insert"];
    let mut x = x0;
    for (i, label) in items.iter().enumerate() {
        let b = R::at(x, by, p(20) + cx.cv.width(f, label), bh);
        hover_fill(cx, b, hover == Some(Hit::Menu(i as u8)), th.hover);
        cx.cv.text_box(f, b, label, th.text, CENTER_VC);
        cx.hit(b, Hit::Menu(i as u8));
        x = b.r + p(2);
    }

    x += p(8);
    cx.cv.fill(R::at(x, r.t + p(9), 1, r.h() - p(18)), th.line);
    x += p(9);
    let f_b = cx.font(face, base, 700, false);
    let f_i = cx.font(face, base, 400, true);
    let f_h = cx.font(face, base, 600, false);
    let f_c = cx.font(mono, base - 1, 400, false);
    let fmts: [(&str, HFONT); 7] = [("B", f_b), ("I", f_i), ("H", f_h), ("</>", f_c), ("[]", f_c), ("~~", f_c), ("\u{2022}", f_b)];
    for (i, (label, font)) in fmts.iter().enumerate() {
        let b = R::at(x, by, p(32), bh);
        hover_fill(cx, b, hover == Some(Hit::Fmt(i as u8)), th.hover);
        cx.cv.text_box(*font, b, label, th.text, CENTER_VC);
        cx.hit(b, Hit::Fmt(i as u8));
        x = b.r + p(2);
    }

    // Tombol mode tampilan: ikon dan label mode aktif, tepat setelah tombol format.
    x += p(6);
    cx.cv.fill(R::at(x, r.t + p(9), 1, r.h() - p(18)), th.line);
    x += p(8);
    let (kind, label) = match mode {
        1 => (Kind::Eye, "Preview"),
        2 => (Kind::Split, "Split View"),
        _ => (Kind::Pencil, "Editor"),
    };
    let on = mode != 0;
    let split = R::at(x, by, p(40) + cx.cv.width(f, label), bh);
    if on {
        cx.cv.round(split, p(6), mix(th.bar, th.accent, 80));
    } else {
        hover_fill(cx, split, hover == Some(Hit::Split), th.hover);
    }
    let fg = if on { th.accent } else { th.text };
    icons::draw(&cx.cv, kind, sq(R::at(split.l + p(8), by, p(18), bh), p(16)), fg);
    cx.cv.text_box(f, R::new(split.l + p(32), by, split.r, by + bh), label, fg, LEFT_VC);
    cx.hit(split, Hit::Split);
    // Tombol nomor baris: ikon saja, berwarna aksen saat nomor baris aktif.
    let lines = R::at(split.r + p(4), by, p(32), bh);
    hover_fill(cx, lines, hover == Some(Hit::Lines), th.hover);
    let lc = if numbers { th.accent } else { th.muted };
    icons::draw(&cx.cv, Kind::Lines, sq(R::at(lines.l + p(8), by, p(18), bh), p(16)), lc);
    cx.hit(lines, Hit::Lines);
    let gear = if inline_gear {
        R::at(lines.r + p(4), by, p(32), bh)
    } else {
        R::new(r.r - p(44), by, r.r - p(8), by + bh)
    };
    hover_fill(cx, gear, hover == Some(Hit::Settings), th.hover);
    icons::draw(&cx.cv, Kind::Gear, sq(gear, p(16)), th.muted);
    cx.hit(gear, Hit::Settings);
    if inline_gear {
        gear.r
    } else {
        split.r
    }
}

/// Bilah status: teks rata kanan.
pub fn paint_status(cx: &mut Ctx, r: R, face: &str, base: i32, text: &str) {
    let th = cx.th;
    cx.cv.fill(r, th.status);
    let f = cx.font(face, base - 1, 400, false);
    cx.cv.text_box(f, R::new(r.l, r.t, r.r - px(cx.dpi, 14), r.b), text, th.muted, RIGHT_VC);
}

/// Jumlah kata dalam seluruh dokumen: deretan karakter non-spasi dipisah spasi.
pub fn word_count(lines: &[String]) -> usize {
    lines.iter().map(|l| l.split_whitespace().count()).sum()
}

/// Status bar: `N words · Ln Y, Col Z · 100% · UTF-8 · CRLF · Markdown`. `ln` and `col` start at 0.
pub fn status_text(words: usize, ln: usize, col: usize, d: &crate::notepad::doc::Doc, zoom: u32) -> String {
    format!(
        "{} {} \u{b7} Ln {}, Col {} \u{b7} {}% \u{b7} {} \u{b7} {} \u{b7} {}",
        words,
        if words == 1 { "word" } else { "words" },
        ln + 1,
        col + 1,
        zoom,
        d.enc.label(),
        d.eol.label(),
        if d.is_markdown() { "Markdown" } else { "Text" }
    )
}
