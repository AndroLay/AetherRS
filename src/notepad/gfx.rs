//! Pembungkus GDI: geometri (R), skala DPI, cache font, kanvas gambar (Canvas),
//! konteks paint (Ctx), dan enum Hit untuk hit-test.
#![allow(dead_code)]

use std::cell::RefCell;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    AlphaBlend, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateRectRgn,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, GetDC, GetStockObject, GetTextExtentPoint32W,
    GetTextFaceW, GetTextMetricsW, PatBlt, Polyline, ReleaseDC, RoundRect, SelectClipRgn,
    SelectObject, SetBkMode, SetDCBrushColor, SetTextColor, TextOutW, AC_SRC_OVER, BLACKNESS,
    BLENDFUNCTION, DC_BRUSH, HDC, HFONT, NULL_BRUSH, NULL_PEN, PATCOPY, TEXTMETRICW,
};

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DrawIconEx, LoadImageW, DI_NORMAL, IMAGE_ICON, LR_SHARED};

use crate::notepad::theme::Theme;
use crate::notepad::win::wide;

thread_local! {
    /// Buffer UTF-16 bersama: dipakai ulang oleh setiap pemanggilan teks agar tidak ada alokasi per gambar.
    static SCRATCH: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

/// Persegi panjang klien: kiri, atas, kanan (eksklusif), bawah (eksklusif).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct R {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl R {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> R {
        R { l, t, r, b }
    }
    pub const fn at(x: i32, y: i32, w: i32, h: i32) -> R {
        R { l: x, t: y, r: x + w, b: y + h }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn inset(&self, dx: i32, dy: i32) -> R {
        R::new(self.l + dx, self.t + dy, self.r - dx, self.b - dy)
    }
    pub fn meets(&self, o: &R) -> bool {
        self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b
    }
    pub fn rc(&self) -> RECT {
        RECT { left: self.l, top: self.t, right: self.r, bottom: self.b }
    }
}

/// Target klik dan hover. Koordinat disimpan di daftar `hits` saat paint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Min,
    Max,
    Close,
    Caption,
    Tab(usize),
    TabClose(usize),
    NewTab,
    Menu(u8),
    Fmt(u8),
    Split,
    Lines,
    Settings,
    /// Tombol tutup dan latar pop-up Settings (klik di luar kartu menutup).
    SettingsClose,
    /// Badan kartu Settings: klik di sini tidak menutup, hanya menahan fokus.
    SettingsBody,
    Editor,
    Divider,
    Preview,
    /// Kotak checkbox di preview; isinya indeks tugas dalam dokumen (urutan kemunculan).
    Task(usize),
    Welcome(u8),
    Recent(usize),
    Nav(u8),
    Ctl(u8),
    Find(u8),
    /// Baris overlay ke-i (indeks tampilan). `usize::MAX` = latar panel.
    Ov(usize),
    /// Tampilan perbandingan (Ctrl+D): 0 Kembalikan, 1 Simpan, 2 Tutup, 9 latar.
    Diff(u8),
}

/// Hit terakhir yang cocok (yang digambar paling atas).
pub fn hit_at(hits: &[(R, Hit)], x: i32, y: i32) -> Option<Hit> {
    hits.iter().rev().find(|(r, _)| r.has(x, y)).map(|(_, h)| *h)
}

/// Piksel dari nilai 96-DPI.
pub fn px(dpi: u32, v: i32) -> i32 {
    (v * dpi as i32 + 48) / 96
}

/// Piksel dari point (1/72 inci), dibulatkan.
pub fn pt(dpi: u32, p: i32) -> i32 {
    (p * dpi as i32 + 36) / 72
}

/// 0xRRGGBB menjadi COLORREF (0x00BBGGRR).
pub fn cr(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

/// Campur dua warna. `t` = bobot warna b (0..=255).
pub fn mix(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| {
        let x = (a >> s) & 0xFF;
        let y = (b >> s) & 0xFF;
        (x * (255 - t) + y * t + 127) / 255
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Luminansi perkiraan 0..=255.
pub fn lum(c: u32) -> u32 {
    (((c >> 16) & 0xFF) * 299 + ((c >> 8) & 0xFF) * 587 + (c & 0xFF) * 114) / 1000
}

/// Mengubah `s` ke UTF-16 di buffer bersama lalu memanggil `f` dengan slice-nya.
/// Tidak boleh dipanggil bersarang (RefCell).
fn with_units<T>(s: &str, f: impl FnOnce(&[u16]) -> T) -> T {
    SCRATCH.with(|b| {
        let mut buf = b.borrow_mut();
        buf.clear();
        buf.extend(s.encode_utf16());
        f(&buf)
    })
}

/// Cache font. Setiap kombinasi (face, tinggi, bobot, miring) dibuat sekali.
pub struct Fonts {
    list: Vec<(String, i32, i32, bool, HFONT)>,
}

impl Fonts {
    pub fn new() -> Fonts {
        Fonts { list: Vec::new() }
    }

    /// `h` dalam piksel; nilai negatif berarti tinggi karakter.
    pub fn get(&mut self, face: &str, h: i32, weight: i32, italic: bool) -> HFONT {
        for (f, fh, fw, fi, hf) in &self.list {
            if *fh == h && *fw == weight && *fi == italic && f == face {
                return *hf;
            }
        }
        let w = wide(face);
        let hf = unsafe {
            CreateFontW(
                h,
                0,
                0,
                0,
                weight,
                italic as u32,
                0,
                0,
                1, // DEFAULT_CHARSET
                0,
                0,
                5, // CLEARTYPE_QUALITY
                0,
                w.as_ptr(),
            )
        };
        self.list.push((face.to_string(), h, weight, italic, hf));
        hf
    }

    pub fn clear(&mut self) {
        for (_, _, _, _, hf) in self.list.drain(..) {
            unsafe {
                DeleteObject(hf);
            }
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Apakah font `name` terpasang. GDI mengganti dengan font lain bila tidak ada.
pub fn has_face(name: &str) -> bool {
    unsafe {
        let dc = GetDC(null_mut());
        let w = wide(name);
        let f = CreateFontW(-16, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w.as_ptr());
        let old = SelectObject(dc, f);
        let mut buf = [0u16; 80];
        let n = GetTextFaceW(dc, buf.len() as i32, buf.as_mut_ptr());
        SelectObject(dc, old);
        DeleteObject(f);
        ReleaseDC(null_mut(), dc);
        let len = (n.max(1) - 1) as usize;
        String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(name)
    }
}

/// Kanvas di atas HDC paint. Kuas dan pena dikembalikan ke DC_BRUSH dan NULL_PEN
/// setelah setiap operasi, sehingga `fill` dan `round` selalu memakai DC brush.
pub struct Canvas {
    pub dc: HDC,
}

impl Canvas {
    pub fn new(dc: HDC) -> Canvas {
        unsafe {
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(NULL_PEN));
            SetBkMode(dc, 1); // TRANSPARENT
        }
        Canvas { dc }
    }

    pub fn fill(&self, r: R, c: u32) {
        if r.w() <= 0 || r.h() <= 0 {
            return;
        }
        unsafe {
            SetDCBrushColor(self.dc, cr(c));
            PatBlt(self.dc, r.l, r.t, r.w(), r.h(), PATCOPY);
        }
    }

    /// Kotak membulat berisi.
    pub fn round(&self, r: R, rad: i32, c: u32) {
        if r.w() <= 0 || r.h() <= 0 {
            return;
        }
        if rad <= 0 {
            return self.fill(r, c);
        }
        unsafe {
            SetDCBrushColor(self.dc, cr(c));
            RoundRect(self.dc, r.l, r.t, r.r, r.b, rad * 2, rad * 2);
        }
    }

    /// Lapisan hitam transparan `alpha` (0..=255) di atas `r`. Dipakai sebagai scrim modal:
    /// sumber 1×1 hitam di-stretch lewat AlphaBlend dengan SourceConstantAlpha.
    pub fn scrim(&self, r: R, alpha: u8) {
        if r.w() <= 0 || r.h() <= 0 || alpha == 0 {
            return;
        }
        unsafe {
            let mem = CreateCompatibleDC(self.dc);
            let bmp = CreateCompatibleBitmap(self.dc, 1, 1);
            let old = SelectObject(mem, bmp);
            PatBlt(mem, 0, 0, 1, 1, BLACKNESS);
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: 0,
            };
            AlphaBlend(self.dc, r.l, r.t, r.w(), r.h(), mem, 0, 0, 1, 1, bf);
            SelectObject(mem, old);
            DeleteObject(bmp);
            DeleteDC(mem);
        }
    }

    /// Garis tepi 1px kotak membulat.
    pub fn round_frame(&self, r: R, rad: i32, c: u32) {
        unsafe {
            let pen = CreatePen(0, 1, cr(c));
            let op = SelectObject(self.dc, pen);
            let ob = SelectObject(self.dc, GetStockObject(NULL_BRUSH));
            RoundRect(self.dc, r.l, r.t, r.r - 1, r.b - 1, rad * 2, rad * 2);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            DeleteObject(pen);
        }
    }

    /// Ikon aplikasi (resource ID 1, sama dengan ikon jendela dan Explorer) digambar persegi di `r`.
    pub fn app_icon(&self, r: R) {
        let s = r.w().min(r.h());
        if s <= 0 {
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            // LR_SHARED: Windows menyimpan cache handle per ukuran, jadi tidak perlu DestroyIcon.
            let icon = LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, s, s, LR_SHARED);
            if !icon.is_null() {
                DrawIconEx(self.dc, r.l, r.t, icon as _, s, s, 0, null_mut(), DI_NORMAL);
            }
        }
    }

    /// Tepi 1px dengan isian fill (empat persegi tipis).
    pub fn frame(&self, r: R, c: u32) {
        self.fill(R::new(r.l, r.t, r.r, r.t + 1), c);
        self.fill(R::new(r.l, r.b - 1, r.r, r.b), c);
        self.fill(R::new(r.l, r.t, r.l + 1, r.b), c);
        self.fill(R::new(r.r - 1, r.t, r.r, r.b), c);
    }

    pub fn circle(&self, cx: i32, cy: i32, rad: i32, c: u32) {
        unsafe {
            SetDCBrushColor(self.dc, cr(c));
            Ellipse(self.dc, cx - rad, cy - rad, cx + rad, cy + rad);
        }
    }

    /// Lingkaran berisi tanpa isian, dengan pena lebar `w`.
    pub fn ring(&self, cx: i32, cy: i32, rad: i32, c: u32, w: i32) {
        unsafe {
            let pen = CreatePen(0, w, cr(c));
            let op = SelectObject(self.dc, pen);
            let ob = SelectObject(self.dc, GetStockObject(NULL_BRUSH));
            Ellipse(self.dc, cx - rad, cy - rad, cx + rad, cy + rad);
            SelectObject(self.dc, ob);
            SelectObject(self.dc, op);
            DeleteObject(pen);
        }
    }

    /// Garis terhubung dengan pena lebar `w`.
    pub fn poly(&self, pts: &[(i32, i32)], c: u32, w: i32) {
        if pts.len() < 2 {
            return;
        }
        let ps: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x, y }).collect();
        unsafe {
            let pen = CreatePen(0, w, cr(c));
            let op = SelectObject(self.dc, pen);
            Polyline(self.dc, ps.as_ptr(), ps.len() as i32);
            SelectObject(self.dc, op);
            DeleteObject(pen);
        }
    }

    pub fn text(&self, font: HFONT, x: i32, y: i32, s: &str, c: u32) {
        if s.is_empty() {
            return;
        }
        with_units(&crate::lang::tr(s), |w| unsafe {
            SelectObject(self.dc, font);
            SetTextColor(self.dc, cr(c));
            TextOutW(self.dc, x, y, w.as_ptr(), w.len() as i32);
        });
    }

    /// Teks di dalam kotak dengan DrawTextW. `flags` berisi DT_* (mis. DT_CENTER | DT_VCENTER | DT_SINGLELINE).
    pub fn text_box(&self, font: HFONT, r: R, s: &str, c: u32, flags: u32) {
        let mut rc = r.rc();
        with_units(&crate::lang::tr(s), |w| unsafe {
            SelectObject(self.dc, font);
            SetTextColor(self.dc, cr(c));
            DrawTextW(self.dc, w.as_ptr(), w.len() as i32, &mut rc, flags);
        });
    }

    /// Lebar teks tanpa tab.
    pub fn width(&self, font: HFONT, s: &str) -> i32 {
        if s.is_empty() {
            return 0;
        }
        let mut sz: SIZE = unsafe { std::mem::zeroed() };
        with_units(&crate::lang::tr(s), |w| unsafe {
            SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut sz);
        });
        sz.cx
    }

    /// Tinggi font dalam piksel (tmHeight).
    pub fn line_h(&self, font: HFONT) -> i32 {
        let mut tm: TEXTMETRICW = unsafe { std::mem::zeroed() };
        unsafe {
            SelectObject(self.dc, font);
            GetTextMetricsW(self.dc, &mut tm);
        }
        tm.tmHeight
    }

    /// Batasi gambar ke `r`. Panggil `unclip` setelah selesai.
    pub fn clip(&self, r: R) {
        unsafe {
            let rg = CreateRectRgn(r.l, r.t, r.r, r.b);
            SelectClipRgn(self.dc, rg);
            DeleteObject(rg);
        }
    }

    pub fn unclip(&self) {
        unsafe {
            SelectClipRgn(self.dc, null_mut());
        }
    }
}

/// Konteks paint: kanvas, tema, DPI, cache font, dan daftar hit hasil layout.
pub struct Ctx<'a> {
    pub cv: Canvas,
    pub th: &'a Theme,
    pub dpi: u32,
    pub fonts: &'a mut Fonts,
    pub hits: Vec<(R, Hit)>,
}

impl<'a> Ctx<'a> {
    pub fn px(&self, v: i32) -> i32 {
        px(self.dpi, v)
    }

    /// Font dengan ukuran dalam pt (dikonversi sesuai DPI).
    pub fn font(&mut self, face: &str, pt_size: i32, weight: i32, italic: bool) -> HFONT {
        let h = -pt(self.dpi, pt_size);
        self.fonts.get(face, h, weight, italic)
    }

    pub fn hit(&mut self, r: R, h: Hit) {
        self.hits.push((r, h));
    }
}
