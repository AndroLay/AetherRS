//! Perbandingan dengan berkas di disk (Ctrl+D). Kiri = disk (saat dibuka), kanan = buffer.
//! Hit: `Hit::Diff(0)` Kembalikan dari disk, `1` Simpan, `2` Tutup, `9` latar (menelan klik ke editor).
#![allow(dead_code)]

use aether_text::diff::{self, Kind, Row};

use crate::notepad::app::{App, Next, Tab};
use crate::notepad::gfx::{px, Ctx, Hit, R};
use crate::notepad::store;

pub const BTN_REVERT: u8 = 0;
pub const BTN_SAVE: u8 = 1;
pub const BTN_CLOSE: u8 = 2;
pub const BG: u8 = 9;

// DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS; rata kiri / tengah / kanan.
const LEFT_VC: u32 = 4 | 32 | 2048 | 0x8000;
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;
const RIGHT_VC: u32 = 2 | 4 | 32 | 2048;

/// Keadaan tampilan perbandingan. `disk` adalah salinan berkas saat dibuka.
pub struct Diff {
    pub rows: Vec<Row>,
    pub disk: Vec<String>,
    pub changed: usize,
    pub scroll: usize,
    pub note: Option<String>,
}

fn lines_of(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").split('\n').map(str::to_string).collect()
}

/// Hitung baris berdampingan. Kedua kembalian: baris, dan pesan bila diff terlalu besar.
fn rows_for(disk: &[String], buf: &[String]) -> (Vec<Row>, Option<String>) {
    match diff::side_by_side(disk, buf) {
        Some(rows) => (rows, None),
        None => (Vec::new(), Some("The differences are too large to show.".to_string())),
    }
}

/// Tampilan yang hanya berisi pesan (tanpa baris).
fn failed(text: String) -> Diff {
    Diff { rows: Vec::new(), disk: Vec::new(), changed: 0, scroll: 0, note: Some(text) }
}

impl App {
    /// Ctrl+D: buka atau tutup perbandingan dengan berkas di disk.
    pub fn toggle_diff(&mut self) {
        if self.diff.is_some() {
            self.diff = None;
        } else if self.editing() {
            self.diff = Some(self.open_diff());
        }
        self.inval();
    }

    fn open_diff(&self) -> Diff {
        let Some(Tab::Doc(d)) = self.tabs.get(self.active) else {
            return failed(String::new());
        };
        let Some(path) = d.file() else {
            return failed("This note is not saved to a file yet, so there is nothing to compare.".into());
        };
        match store::read_text(path) {
            Ok(text) => {
                let disk = lines_of(&text);
                let (rows, note) = rows_for(&disk, &d.buf.lines);
                let changed = rows.iter().filter(|r| r.kind != Kind::Same).count();
                Diff { rows, disk, changed, scroll: 0, note }
            }
            Err(e) => failed(format!("The file could not be read:\n{e}")),
        }
    }

    /// Hitung ulang baris setelah buffer berubah. Salinan disk tetap dari saat dibuka.
    pub fn refresh_diff(&mut self) {
        let Some(Tab::Doc(d)) = self.tabs.get(self.active) else { return };
        let Some(dv) = self.diff.as_mut() else { return };
        if dv.disk.is_empty() {
            return;
        }
        let (rows, note) = rows_for(&dv.disk, &d.buf.lines);
        dv.changed = rows.iter().filter(|r| r.kind != Kind::Same).count();
        dv.rows = rows;
        dv.note = note;
        dv.scroll = dv.scroll.min(dv.rows.len().saturating_sub(1));
    }

    /// Roda mouse: tiga baris per notch.
    pub fn diff_wheel(&mut self, delta: i32) {
        let step = if delta.abs() >= 120 { (delta / 120 * 3) as i64 } else { delta.signum() as i64 };
        if let Some(dv) = self.diff.as_mut() {
            let max = dv.rows.len().saturating_sub(1) as i64;
            dv.scroll = (dv.scroll as i64 - step).clamp(0, max) as usize;
        }
        self.inval();
    }

    /// Klik di tampilan perbandingan. Simpan menutup tampilan lalu memakai alur Simpan biasa.
    pub fn diff_click(&mut self, k: u8) -> Next {
        match k {
            BTN_CLOSE => self.diff = None,
            BTN_SAVE => {
                self.diff = None;
                return Next::Cmd(1003);
            }
            BTN_REVERT => self.diff_revert(),
            _ => return Next::None,
        }
        self.inval();
        Next::None
    }

    /// Ganti seluruh buffer dengan isi berkas di disk. Lewat `apply`, jadi bisa di-undo.
    fn diff_revert(&mut self) {
        let Some(Tab::Doc(d)) = self.tabs.get(self.active) else { return };
        let Some(path) = d.file() else { return };
        match store::read_text(path) {
            Ok(text) => {
                let text = text.replace("\r\n", "\n");
                self.diff = None;
                self.apply(|b| {
                    b.select_all();
                    b.insert(&text, false);
                });
            }
            Err(e) => {
                if let Some(dv) = self.diff.as_mut() {
                    dv.note = Some(format!("The file could not be read:\n{e}"));
                }
            }
        }
    }

    /// Gambar perbandingan menutupi area konten. `lines` = isi buffer aktif (kolom kanan).
    /// Indeks selalu diambil lewat `get` karena buffer bisa berubah di luar `apply`.
    pub fn diff_paint(dv: &Diff, lines: &[String], cx: &mut Ctx, b: R, face: &str, base: i32, hover: Option<Hit>) {
        let dpi = cx.dpi;
        let th = cx.th;
        let f = cx.font(face, base, 400, false);
        let fs = cx.font(face, base - 1, 400, false);
        let pad = px(dpi, 12);
        let head_h = px(dpi, 44);
        let row_h = px(dpi, 22);
        let gutter = px(dpi, 44);
        let c = th.editor_bg;
        let dark = ((c & 0xFF) + ((c >> 8) & 0xFF) + ((c >> 16) & 0xFF)) / 3 < 128;
        let add_bg = if dark { 0x0024_3D1E } else { 0x00DC_F5DC };
        let del_bg = if dark { 0x0022_224A } else { 0x00D7_D7F8 };
        let mid = b.l + b.w() / 2;
        let head = R::new(b.l, b.t, b.r, b.t + head_h);
        let body = R::new(b.l, head.b, b.r, b.b);

        cx.cv.fill(b, th.editor_bg);
        // Latar didaftarkan dulu agar tombol dan klik lain di atasnya tetap menang.
        cx.hit(b, Hit::Diff(BG));
        cx.cv.fill(head, th.bar);
        cx.cv.fill(R::new(b.l, head.b - 1, b.r, head.b), th.line);
        cx.cv.text_box(f, R::new(b.l + pad, head.t, mid - pad, head.b), "Saved file", th.muted, LEFT_VC);
        let right = format!("Now · {} {}", dv.changed, if dv.changed == 1 { "difference" } else { "differences" });
        cx.cv.text_box(f, R::new(mid + pad, head.t, mid + pad + px(dpi, 260), head.b), &right, th.text, LEFT_VC);

        let bh = head_h - px(dpi, 14);
        let by = head.t + px(dpi, 7);
        let mut x = b.r - pad;
        let buttons = [(BTN_CLOSE, "Close", 84), (BTN_SAVE, "Save", 96), (BTN_REVERT, "Revert to file", 178)];
        for (k, label, w) in buttons {
            let br = R::new(x - px(dpi, w), by, x, by + bh);
            if hover == Some(Hit::Diff(k)) {
                cx.cv.round(br, px(dpi, 6), th.hover);
            }
            cx.cv.text_box(f, br, label, th.text, CENTER_VC);
            cx.hit(br, Hit::Diff(k));
            x = br.l - px(dpi, 6);
        }

        if let Some(n) = &dv.note {
            for (i, line) in n.split('\n').enumerate() {
                let top = body.t + pad + i as i32 * row_h;
                cx.cv.text_box(f, R::new(body.l + pad, top, body.r - pad, top + row_h), line, th.muted, LEFT_VC);
            }
            return;
        }

        cx.cv.fill(R::new(mid, body.t, mid + 1, body.b), th.line);
        cx.cv.clip(body);
        let visible = (body.h() / row_h).max(1) as usize;
        for (i, row) in dv.rows.iter().skip(dv.scroll).take(visible).enumerate() {
            let top = body.t + i as i32 * row_h;
            let lc = R::new(body.l, top, mid, top + row_h);
            let rc = R::new(mid + 1, top, body.r, top + row_h);
            let (l_tint, r_tint) = match row.kind {
                Kind::Same => (None, None),
                Kind::Del => (Some(del_bg), None),
                Kind::Add => (None, Some(add_bg)),
                Kind::Mod => (Some(del_bg), Some(add_bg)),
            };
            if let Some(col) = l_tint {
                cx.cv.fill(lc, col);
            }
            if let Some(col) = r_tint {
                cx.cv.fill(rc, col);
            }
            for (cell, idx, src) in [(lc, row.l, dv.disk.as_slice()), (rc, row.r, lines)] {
                let Some(n) = idx else { continue };
                let num = R::new(cell.l, top, cell.l + gutter - px(dpi, 6), top + row_h);
                cx.cv.text_box(fs, num, &(n + 1).to_string(), th.muted, RIGHT_VC);
                let txt = R::new(cell.l + gutter, top, cell.r - pad / 2, top + row_h);
                cx.cv.text_box(f, txt, src.get(n).map_or("", |s| s.as_str()), th.text, LEFT_VC);
            }
        }
        cx.cv.unclip();
    }
}
