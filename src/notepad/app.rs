//! Keadaan aplikasi: tab, konfigurasi, pencarian, geometri, dan cache. Logika per area ada di
//! modul lain: tabs (tab dan berkas), ops (perintah edit), input (keyboard dan mouse),
//! paint (penggambaran), flow (dialog dan alur), wnd (window procedure).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;

use crate::notepad::chrome::{self, Geo};
use crate::notepad::config::{self, Config};
use crate::notepad::doc::Doc;
use aether_text::find::Find;
use crate::notepad::gfx::{px, Fonts, Hit, R};
use crate::notepad::preview::{Layout, Widths};
use crate::notepad::recent;
use crate::notepad::store::Origin;
use crate::notepad::theme::Theme;
use crate::notepad::win::{self, wide};

/// Timer autosave: debounce setelah ketikan.
pub const TIMER_AUTOSAVE: usize = 1;
/// Timer kedip karet.
pub const TIMER_CARET: usize = 2;
/// Interval kedip karet (ms).
pub const CARET_MS: u32 = 530;

/// Aksi yang ditunda sampai `App` tidak sedang dipinjam. Dialog dan menu memompa pesan sendiri.
pub enum Next {
    None,
    /// Perintah menu atau tombol (ID 1001..1018).
    Cmd(u32),
    /// Menu popup di bawah tombol menu `k`.
    Menu(u8),
    /// Tutup tab (dengan prompt bila perlu).
    CloseTab(usize),
    /// Buka berkas (daftar terbaru).
    Open(PathBuf),
    /// Buka notepad.ini di aplikasi default.
    OpenConfig,
    /// Perintah sistem lewat WM_SYSCOMMAND (minimize, maximize, restore, close).
    Sys(u32),
}

pub enum Tab {
    Doc(Doc),
}

/// Mode tampilan dokumen. Tombol mode di bilah perintah berputar: Edit → Preview → Split → Edit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Hanya editor.
    Edit,
    /// Hanya hasil render (baca).
    Preview,
    /// Editor dan preview berdampingan, preview diperbarui langsung saat mengetik.
    Split,
}

/// Timer preview tertunda untuk dokumen besar.
pub const TIMER_PREVIEW: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    None,
    Select,
    Divider,
    Pad,
}

/// Cache layout preview. Kunci: versi buffer, lebar pane, generasi gaya.
pub struct PCache {
    pub key: (u64, i32, u64),
    pub layout: Layout,
}

pub struct App {
    pub hwnd: HWND,
    /// Folder data (sesi, cadangan Untitled, notepad.ini).
    pub dir: PathBuf,
    pub cfg: Config,
    pub th: Theme,
    pub fonts: Fonts,
    pub widths: Widths,
    pub pcache: Option<PCache>,
    /// Naik setiap font atau gaya berubah; masuk kunci `pcache`.
    pub gen: u64,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub find: Find,
    /// Keyboard sedang di pill pencarian.
    pub pill_focus: bool,
    pub recent: Vec<PathBuf>,
    pub geo: Geo,
    /// Hit dari paint terakhir.
    pub hits: Vec<(R, Hit)>,
    pub hover: Option<Hit>,
    pub drag: Drag,
    /// Bagian Settings yang dipilih.
    pub nav: u8,
    /// Pop-up Settings sedang tampil (bukan tab).
    pub settings_open: bool,
    /// Kotak pencarian Settings. Kosong = tampilkan kategori aktif.
    pub settings_q: String,
    /// Gulir daftar Settings dalam px fisik.
    pub settings_scroll: i32,
    /// Indeks baris terpilih (untuk keyboard) dalam daftar yang tampil.
    pub settings_sel: usize,
    pub dpi: u32,
    pub caret_on: bool,
    /// Paint berikutnya menggeser scroll agar karet terlihat.
    pub follow: bool,
    pub tracking: bool,
    /// Dialog atau popup sedang terbuka: input ditolak.
    pub modal: bool,
    /// Surrogate tinggi UTF-16 yang menunggu pasangannya (WM_CHAR).
    pub pending: u16,
    /// Judul jendela terakhir yang dipasang.
    pub last_title: String,
    pub view: View,
    /// Mode fokus: kolom editor dipusatkan dan dibatasi lebarnya (hanya mode Edit).
    pub focus: bool,
    /// Overlay mengambang (slash, palet, pengalih, ekspor). Paling banyak satu.
    pub overlay: Option<crate::notepad::overlay::Overlay>,
    /// Perbandingan dengan berkas di disk (Ctrl+D). None = tertutup.
    pub diff: Option<crate::notepad::diffview::Diff>,
    /// Waktu layout preview terakhir (untuk membatasi frekuensi pada dokumen besar).
    pub pv_last: std::time::Instant,
    /// Zoom isi editor dan preview dalam persen (100 = normal). Hanya untuk sesi ini.
    pub zoom: u32,
}

/// Batas dan langkah zoom (persen).
pub const ZOOM_MIN: u32 = 30;
pub const ZOOM_MAX: u32 = 500;
pub const ZOOM_STEP: u32 = 10;

impl App {
    pub fn new(cfg: Config, dir: PathBuf) -> App {
        let th = Theme::new(&cfg);
        let view = if cfg.preview_on { View::Split } else { View::Edit };
        App {
            view,
            pv_last: std::time::Instant::now(),
            focus: false,
            overlay: None,
            diff: None,
            zoom: 100,
            hwnd: null_mut(),
            dir,
            th,
            cfg,
            fonts: Fonts::new(),
            widths: Widths::new(),
            pcache: None,
            gen: 0,
            tabs: Vec::new(),
            active: 0,
            find: {
                let o = crate::reg::our_dword("NotepadFind");
                Find { case: o & 1 != 0, word: o & 2 != 0, ..Find::default() }
            },
            pill_focus: false,
            recent: recent::load(),
            geo: Geo::default(),
            hits: Vec::new(),
            hover: None,
            drag: Drag::None,
            nav: 0,
            settings_open: false,
            settings_q: String::new(),
            settings_scroll: 0,
            settings_sel: 0,
            dpi: 96,
            caret_on: true,
            follow: true,
            tracking: false,
            modal: false,
            pending: 0,
            last_title: String::new(),
        }
    }

    /// Ganti DPI. Font dan cache dibuat ulang.
    pub fn set_dpi(&mut self, dpi: u32) {
        if dpi != self.dpi && dpi > 0 {
            self.dpi = dpi;
            self.clear_caches();
            self.relayout();
            self.inval();
        }
    }

    /// DPI efektif untuk isi dokumen (editor dan preview): DPI layar dikali zoom.
    /// Font dibuat ulang pada ukuran piksel ini, jadi teks tetap tajam di semua level zoom.
    pub fn zdpi(&self) -> u32 {
        (self.dpi * self.zoom / 100).max(1)
    }

    /// Ctrl+Plus/Minus/0 dan Ctrl+roda mouse. `step` = +1, -1, atau 0 (reset ke 100%).
    pub fn zoom_by(&mut self, step: i32) {
        let z = if step == 0 {
            100
        } else {
            // Bulatkan ke kelipatan langkah agar 100% selalu bisa dicapai lagi.
            let base = (self.zoom / ZOOM_STEP) as i32 + step;
            (base.max(0) as u32 * ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX)
        };
        if z != self.zoom {
            self.zoom = z;
            self.clear_caches();
            self.follow = true;
            self.inval();
        }
    }

    /// Hapus cache yang bergantung pada font, DPI, atau gaya.
    fn clear_caches(&mut self) {
        self.fonts.clear();
        self.widths.clear();
        self.pcache = None;
        self.gen += 1;
    }

    /// Pakai konfigurasi baru. Tidak melakukan apa-apa bila sama.
    pub fn apply_cfg(&mut self, cfg: Config) {
        if cfg == self.cfg {
            return;
        }
        self.cfg = cfg;
        self.th = Theme::new(&self.cfg);
        self.clear_caches();
        if !self.hwnd.is_null() {
            unsafe { win::frame_style(self.hwnd, self.th.dark) };
        }
        self.relayout();
        self.inval();
    }

    /// Tulis satu nilai ke notepad.ini lalu muat ulang (dipakai halaman Settings).
    pub fn set_cfg(&mut self, section: &str, key: &str, value: &str) {
        config::set(section, key, value);
        self.reload();
    }

    /// Baca ulang notepad.ini. Preview dan lebar pane mengikuti keadaan sesi.
    pub fn reload(&mut self) {
        let mut cfg = config::load();
        cfg.preview_on = self.cfg.preview_on;
        cfg.split = self.cfg.split;
        self.apply_cfg(cfg);
    }

    /// AetherRS changed its theme or accent color.
    pub fn restyle_auto(&mut self) {
        if self.cfg.theme == config::ThemeKind::Auto {
            self.th = Theme::new(&self.cfg);
            self.gen += 1;
            self.pcache = None;
            unsafe { win::frame_style(self.hwnd, self.th.dark) };
            self.inval();
        }
    }

    /// Hitung ulang geometri dari ukuran klien dan keadaan tampilan.
    pub fn relayout(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        let (w, h) = unsafe { win::client_size(self.hwnd) };
        let doc = self.is_editor();
        let split = doc && self.view == View::Split;
        self.geo = chrome::layout(w, h, self.dpi, true, self.cfg.show_status, split, self.cfg.split, self.cfg.compact_chrome);
        if doc && self.view == View::Preview {
            self.geo.preview = self.geo.content;
            self.geo.editor = R::default();
        }
        // Mode fokus: kolom editor dibatasi lebarnya dan dipusatkan.
        if doc && self.focus && self.view == View::Edit {
            let ed = self.geo.editor;
            let fw = px(self.dpi, 680).min(ed.w());
            if fw > 0 && fw < ed.w() {
                let l = ed.l + (ed.w() - fw) / 2;
                self.geo.editor = R::new(l, ed.t, l + fw, ed.b);
            }
        }
    }

    /// Ctrl+Shift+F: mode fokus on/off.
    pub fn toggle_focus(&mut self) {
        self.focus = !self.focus;
        self.relayout();
        self.inval();
    }

    /// Tombol mode dan Ctrl+Shift+M: Edit → Preview → Split → Edit.
    pub fn toggle_preview(&mut self) {
        self.set_view(match self.view {
            View::Edit => View::Preview,
            View::Preview => View::Split,
            View::Split => View::Edit,
        });
    }

    /// Tombol nomor baris dan menu View: nyalakan atau matikan gutter nomor baris.
    pub fn toggle_numbers(&mut self) {
        let v = if self.cfg.line_numbers { "false" } else { "true" };
        self.set_cfg("editor", "line_numbers", v);
    }

    /// Menu View: ganti antara bungkus baris (wrap) dan geser horizontal sampai batas.
    pub fn toggle_wrap(&mut self) {
        let v = if self.cfg.wrap { "false" } else { "true" };
        self.set_cfg("editor", "wrap", v);
        // Baris visual berubah total, jadi segmen awal dikembalikan ke baris pertama.
        if let Some(d) = self.doc_mut() {
            d.top_seg = 0;
        }
    }

    pub fn set_view(&mut self, v: View) {
        self.view = v;
        self.cfg.preview_on = v == View::Split;
        if v == View::Preview {
            self.find.close();
            self.pill_focus = false;
        }
        self.follow = true;
        self.relayout();
        self.inval();
    }

    /// Editor tampil dan menerima ketikan (bukan sambutan, bukan mode Preview).
    pub fn editing(&self) -> bool {
        self.is_editor() && self.view != View::Preview
    }

    pub fn is_doc(&self) -> bool {
        matches!(self.tabs.get(self.active), Some(Tab::Doc(_)))
    }

    /// Tab aktif adalah Untitled kosong yang belum diketik: tampil layar sambutan.
    pub fn is_welcome(&self) -> bool {
        matches!(self.tabs.get(self.active), Some(Tab::Doc(d)) if pristine(d))
    }

    /// Tab aktif adalah dokumen yang editornya tampil.
    pub fn is_editor(&self) -> bool {
        self.is_doc() && !self.is_welcome()
    }

    pub fn doc(&self) -> Option<&Doc> {
        match self.tabs.get(self.active) {
            Some(Tab::Doc(d)) => Some(d),
            _ => None,
        }
    }

    pub fn doc_at(&self, i: usize) -> Option<&Doc> {
        match self.tabs.get(i) {
            Some(Tab::Doc(d)) => Some(d),
            _ => None,
        }
    }

    pub fn doc_mut(&mut self) -> Option<&mut Doc> {
        match self.tabs.get_mut(self.active) {
            Some(Tab::Doc(d)) => Some(d),
            _ => None,
        }
    }

    /// Indeks tab yang membuka berkas `path` (tanpa membedakan huruf besar/kecil).
    pub fn tab_index(&self, path: &Path) -> Option<usize> {
        let want = fold(path);
        self.tabs.iter().position(|t| match t {
            Tab::Doc(d) => d.file().is_some_and(|f| fold(f) == want),
        })
    }

    /// Label tab. Berkas yang belum tersimpan diberi penanda " •".
    pub fn labels(&self) -> Vec<String> {
        self.tabs
            .iter()
            .map(|t| match t {
                Tab::Doc(d) if d.file().is_some() && d.dirty() => format!("{} •", d.title()),
                Tab::Doc(d) => d.title(),
            })
            .collect()
    }

    /// Judul jendela untuk tab aktif.
    pub fn title_text(&self) -> String {
        match self.tabs.get(self.active) {
            Some(Tab::Doc(d)) => format!("{} - Notepad", d.title()),
            None => "Notepad".to_string(),
        }
    }

    /// Simpan hit di bawah kursor. Area konten tidak disorot agar gerak mouse tidak memicu gambar ulang.
    pub fn set_hover(&mut self, h: Option<Hit>) {
        let h = match h {
            Some(Hit::Caption | Hit::Editor | Hit::Preview | Hit::Divider) => None,
            Some(Hit::Find(6 | 7)) => None,
            x => x,
        };
        if h != self.hover {
            self.hover = h;
            self.inval();
        }
    }

    /// Gambar ulang seluruh jendela.
    pub fn inval(&self) {
        if !self.hwnd.is_null() {
            unsafe { InvalidateRect(self.hwnd, null(), 0) };
        }
    }

    /// Gambar ulang satu persegi klien.
    pub fn inval_rect(&self, r: R) {
        if !self.hwnd.is_null() {
            let rc = r.rc();
            unsafe { InvalidateRect(self.hwnd, &rc, 0) };
        }
    }

    /// Titik klien di bawah tombol menu `k`, untuk popup.
    pub fn menu_anchor(&self, k: u8) -> (i32, i32) {
        let r = self
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::Menu(k))
            .map(|(r, _)| *r)
            .unwrap_or_default();
        (r.l, r.b)
    }
}

/// Kotak pesan berjudul "Notepad". Mengembalikan kode tombol (IDYES = 6, IDNO = 7).
pub fn message(owner: HWND, text: &str, flags: u32) -> i32 {
    unsafe { MessageBoxW(owner, wide(text).as_ptr(), wide("Notepad").as_ptr(), flags) }
}

/// Untitled kosong yang belum diketik: tampil sebagai layar sambutan dan tidak disimpan.
pub fn pristine(d: &Doc) -> bool {
    matches!(d.origin, Origin::Untitled(_)) && d.buf.is_empty() && !d.typed
}

/// Doc yang masuk sesi: berkas, atau Untitled yang berisi teks.
pub fn kept(d: &Doc) -> bool {
    match d.origin {
        Origin::File(_) => true,
        Origin::Untitled(_) => !d.buf.is_empty(),
    }
}

/// Kunci perbandingan path. Windows tidak membedakan huruf besar dan kecil.
pub fn fold(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Path absolut, untuk sesi dan daftar terbaru.
pub fn norm(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}
