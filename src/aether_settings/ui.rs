//! Jendela AetherRS Settings: navigasi + pencarian di kiri, kartu pengaturan berkelompok di kanan,
//! digambar Direct2D/DirectWrite. Perubahan langsung disimpan ke settings.ini lalu shell diminta memuat ulang.

use super::model::{self, Item, Kind, Page, Store};
use crate::wide::{pcw, to_wide_z};
use std::cell::RefCell;
use windows::core::{w, Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::{DwmGetColorizationColor, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, MonitorFromRect, MONITOR_DEFAULTTONULL, PAINTSTRUCT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("AetherRSSettings");
const NAV_W: f32 = 272.0;
const ROW_H: f32 = 68.0;
const HEAD_H: f32 = 44.0;
const RESET_H: f32 = 56.0;
const GAP: f32 = 4.0;
const CONTENT_TOP: f32 = 112.0;
const T_STATUS: usize = 1;
const T_ANIM: usize = 2;
const T_CARET: usize = 3;
const T_ARM: usize = 4;
const COPY_PAGE: usize = 0x5047; // 'PG': --page dari instans kedua
const REG_PAGE: &str = "SettingsPage";
const REG_RECT: &str = "SettingsWindow";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Nav(usize),
    Search,
    Row(usize),
    Opt(usize, usize),
    Reset,
}

/// Satu baris tampilan: subjudul, kartu pengaturan (halaman, item), atau tombol reset halaman.
#[derive(Clone, PartialEq)]
enum Entry {
    Head(String),
    Row(usize, usize),
    Reset,
}

#[derive(Clone, Copy)]
struct Pal {
    bg: D2D1_COLOR_F,
    nav_sel: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    card_hot: D2D1_COLOR_F,
    field: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    sub: D2D1_COLOR_F,
    faint: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    on_accent: D2D1_COLOR_F,
    ok: D2D1_COLOR_F,
    bad: D2D1_COLOR_F,
}

struct Fonts {
    title: IDWriteTextFormat,
    h: IDWriteTextFormat,
    body: IDWriteTextFormat,
    small: IDWriteTextFormat,
    group: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    icon_s: IDWriteTextFormat,
    center: IDWriteTextFormat,
}

struct App {
    h: HWND,
    store: Store,
    pages: Vec<Page>,
    page: usize,
    search: String,
    /// Kotak cari sedang menerima ketikan.
    caret_on: bool,
    /// Fase kedip kursor teks.
    caret_vis: bool,
    entries: Vec<Entry>,
    tops: Vec<f32>,
    total_h: f32,
    scroll: f32,
    scroll_to: f32,
    focus: Option<usize>,
    kb_focus: bool,
    hot: Option<Hit>,
    status: String,
    status_ok: bool,
    reset_armed: bool,
    shell_ok: bool,
    dark: bool,
    scale: f32,
    pal: Pal,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    br: Option<ID2D1SolidColorBrush>,
    fonts: Fonts,
    hits: RefCell<Vec<(Hit, D2D_RECT_F)>>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

fn alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..c }
}

fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Warna aksen seperti Windows 11: Light2 untuk tema gelap, Dark1 untuk tema terang (AccentPalette).
fn accent(dark: bool) -> D2D1_COLOR_F {
    let mut buf = [0u8; 32];
    let mut n = buf.len() as u32;
    // SAFETY: buffer lokal 32 byte, panjang dikirim lewat n.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut n),
        )
    }
    .is_ok();
    if ok && n >= 28 {
        let i = if dark { 1 } else { 4 } * 4;
        return rgb(buf[i], buf[i + 1], buf[i + 2]);
    }
    let mut c = 0u32;
    let mut opaque = BOOL(0);
    // SAFETY: parameter keluaran lokal.
    if unsafe { DwmGetColorizationColor(&mut c, &mut opaque) }.is_ok() && c != 0 {
        return rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    }
    if dark { rgb(96, 205, 255) } else { rgb(0, 95, 184) }
}

fn palette(dark: bool) -> Pal {
    let a = accent(dark);
    if dark {
        Pal {
            bg: rgb(32, 32, 32),
            nav_sel: rgb(45, 45, 45),
            card: rgb(43, 43, 43),
            card_hot: rgb(50, 50, 50),
            field: rgb(29, 29, 29),
            text: rgb(255, 255, 255),
            sub: rgb(200, 200, 200),
            faint: rgb(130, 130, 130),
            line: rgb(70, 70, 70),
            accent: a,
            on_accent: rgb(0, 0, 0),
            ok: rgb(108, 203, 95),
            bad: rgb(255, 153, 164),
        }
    } else {
        Pal {
            bg: rgb(243, 243, 243),
            nav_sel: rgb(234, 234, 234),
            card: rgb(251, 251, 251),
            card_hot: rgb(246, 246, 246),
            field: rgb(255, 255, 255),
            text: rgb(26, 26, 26),
            sub: rgb(96, 96, 96),
            faint: rgb(160, 160, 160),
            line: rgb(222, 222, 222),
            accent: a,
            on_accent: rgb(255, 255, 255),
            ok: rgb(15, 123, 15),
            bad: rgb(196, 43, 28),
        }
    }
}

/// Tema aplikasi mengikuti tema AetherRS (`[shell] theme`).
fn want_dark(store: &Store) -> bool {
    match store.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "light" => false,
        "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        _ => true,
    }
}

fn make_format(dw: &IDWriteFactory, family: &str, size: f32, weight: DWRITE_FONT_WEIGHT, center: bool) -> windows::core::Result<IDWriteTextFormat> {
    let fam = to_wide_z(family);
    let loc = to_wide_z("id-id");
    // SAFETY: string NUL-terminated hidup selama pemanggilan.
    unsafe {
        let f = dw.CreateTextFormat(pcw(&fam), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, pcw(&loc))?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING })?;
        let tr = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        let ell = dw.CreateEllipsisTrimmingSign(&f).ok();
        let _ = f.SetTrimming(&tr, ell.as_ref());
        Ok(f)
    }
}

fn make_fonts(dw: &IDWriteFactory) -> windows::core::Result<Fonts> {
    let ui = "Segoe UI Variable Text";
    Ok(Fonts {
        title: make_format(dw, "Segoe UI Variable Display", 28.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
        h: make_format(dw, "Segoe UI Variable Display", 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
        body: make_format(dw, ui, 14.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
        small: make_format(dw, ui, 12.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
        group: make_format(dw, ui, 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
        icon: make_format(dw, "Segoe Fluent Icons", 16.0, DWRITE_FONT_WEIGHT_NORMAL, true)?,
        icon_s: make_format(dw, "Segoe Fluent Icons", 12.0, DWRITE_FONT_WEIGHT_NORMAL, true)?,
        center: make_format(dw, ui, 13.0, DWRITE_FONT_WEIGHT_NORMAL, true)?,
    })
}

fn apply_frame(h: HWND, dark: bool) {
    let d = BOOL(dark as i32);
    let mica: i32 = 2; // DWMSBT_MAINWINDOW
    // SAFETY: atribut DWM dengan pointer ke nilai lokal.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mica as *const i32 as _, 4);
    }
}

// ---------------------------------------------------------------- keadaan dan alur

impl App {
    fn item(&self, p: usize, i: usize) -> &Item {
        &self.pages[p].items[i]
    }

    fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// Bangun ulang daftar baris untuk halaman aktif atau hasil pencarian.
    fn rebuild(&mut self) {
        let mut out = Vec::new();
        let mut last = String::new();
        if self.searching() {
            for (p, pg) in self.pages.iter().enumerate() {
                for (i, it) in pg.items.iter().enumerate() {
                    if model::matches(pg, it, &self.search) {
                        if last != pg.title {
                            last = pg.title.to_string();
                            out.push(Entry::Head(last.clone()));
                        }
                        out.push(Entry::Row(p, i));
                    }
                }
            }
        } else {
            let pg = &self.pages[self.page];
            for (i, it) in pg.items.iter().enumerate() {
                if !it.group.is_empty() && it.group != last {
                    last = it.group.to_string();
                    out.push(Entry::Head(last.clone()));
                }
                out.push(Entry::Row(self.page, i));
            }
            if pg.items.iter().any(Item::resettable) {
                out.push(Entry::Reset);
            }
        }
        let mut y = 0.0;
        let mut tops = Vec::with_capacity(out.len());
        for e in &out {
            tops.push(y);
            y += match e {
                Entry::Head(_) => HEAD_H,
                Entry::Row(..) => ROW_H + GAP,
                Entry::Reset => RESET_H,
            };
        }
        self.entries = out;
        self.tops = tops;
        self.total_h = y;
        self.focus = None;
        self.reset_armed = false;
        self.scroll = 0.0;
        self.scroll_to = 0.0;
    }

    fn ensure_rt(&mut self) {
        if self.rt.is_some() {
            return;
        }
        let mut rc = RECT::default();
        // SAFETY: handle jendela valid selama App hidup.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        let props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: self.h,
            pixelSize: D2D_SIZE_U { width: rc.right.max(1) as u32, height: rc.bottom.max(1) as u32 },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: properti valid; target dibuat untuk jendela ini.
        unsafe {
            if let Ok(rt) = self.d2d.CreateHwndRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES::default(), &props) {
                rt.SetDpi(96.0 * self.scale, 96.0 * self.scale);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
                self.br = rt.CreateSolidColorBrush(&self.pal.text, None).ok();
                self.rt = Some(rt);
            }
        }
    }

    /// Ukuran klien dalam DIP.
    fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        // SAFETY: handle jendela valid.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        (rc.right as f32 / self.scale, rc.bottom as f32 / self.scale)
    }

    fn view_h(&self) -> f32 {
        (self.size().1 - CONTENT_TOP - 16.0).max(1.0)
    }

    fn max_scroll(&self) -> f32 {
        (self.total_h + 72.0 - self.view_h()).max(0.0)
    }

    fn scroll_by(&mut self, d: f32) {
        self.scroll_to = (self.scroll_to + d).clamp(0.0, self.max_scroll());
        // SAFETY: timer milik jendela ini.
        unsafe {
            let _ = SetTimer(Some(self.h), T_ANIM, 15, None);
        }
    }

    /// Satu langkah animasi gulir. Mengembalikan false bila sudah sampai.
    fn anim_step(&mut self) -> bool {
        let d = self.scroll_to - self.scroll;
        if d.abs() < 0.5 {
            self.scroll = self.scroll_to;
            return false;
        }
        self.scroll += d * 0.3;
        true
    }

    fn set_page(&mut self, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        let changed = i != self.page || self.searching();
        self.page = i;
        self.search.clear();
        self.caret_on = false;
        if changed {
            self.rebuild();
            self.hot = None;
        }
    }

    fn set_status(&mut self, s: String, ok: bool) {
        self.status = s;
        self.status_ok = ok;
        // SAFETY: timer milik jendela ini.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, 4000, None);
        }
    }

    /// Setelah menulis settings.ini: beri tahu shell dan perbarui tema aplikasi bila perlu.
    fn changed(&mut self, what: &str) {
        self.shell_ok = model::notify_shell();
        let msg = if self.shell_ok { format!("{what} · diterapkan") } else { format!("{what} · tersimpan, berlaku saat AetherRS berjalan") };
        self.set_status(msg, true);
        let dark = want_dark(&self.store);
        if dark != self.dark {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark);
            self.br = None;
            self.rt = None;
        }
    }

    /// Alasan baris terkunci, mis. "Hanya berlaku saat Notch aktif".
    fn req_reason(&self, it: &Item) -> String {
        let Some(r) = it.req else { return String::new() };
        let dep = self.pages.iter().flat_map(|p| p.items.iter()).find(|d| d.sec == r.sec && d.key == r.key);
        match dep {
            Some(d) => match &d.kind {
                Kind::Choice { opts, .. } => {
                    let label = opts.iter().find(|(v, _)| *v == r.want).map_or(r.want, |(_, l)| *l);
                    format!("Hanya berlaku saat {}: {}", d.title, label)
                }
                _ => format!("Hanya berlaku saat {} {}", d.title, if r.want == "1" { "aktif" } else { "nonaktif" }),
            },
            None => "Tidak tersedia".into(),
        }
    }

    /// Aktifkan baris entri `e` (sakelar dibalik, aksi dijalankan). `opt` = opsi pilihan yang diklik.
    fn activate(&mut self, e: usize, opt: Option<usize>) {
        let (p, i) = match self.entries.get(e) {
            Some(Entry::Row(p, i)) => (*p, *i),
            Some(Entry::Reset) => return self.reset(),
            _ => return,
        };
        // Ok(Some(teks)) = tersimpan; Ok(None) = tidak berubah; Err((teks, ok)) = status saja.
        let res: Result<Option<String>, (String, bool)> = {
            let it = self.item(p, i);
            let title = it.title;
            if !self.store.req_ok(it) {
                Err((self.req_reason(it), false))
            } else {
                match &it.kind {
                    Kind::Toggle { .. } | Kind::ListMember { .. } => {
                        let on = !self.store.toggle(it);
                        if self.store.set_toggle(it, on) {
                            Ok(Some(format!("{title} {}", if on { "aktif" } else { "nonaktif" })))
                        } else {
                            Err((format!("Gagal menulis {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Choice { opts, .. } => {
                        let cur = self.store.choice(it);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_choice(it, next) {
                            Ok(Some(format!("{title}: {}", opts[next].1)))
                        } else {
                            Err((format!("Gagal menulis {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Action(a) => Err((model::run_action(*a), true)),
                }
            }
        };
        match res {
            Ok(Some(s)) => self.changed(&s),
            Ok(None) => {}
            Err((s, ok)) => self.set_status(s, ok),
        }
    }

    /// Kembalikan halaman ke bawaan: klik pertama meminta konfirmasi, klik kedua (≤ 4 dtk) menjalankan.
    fn reset(&mut self) {
        let pg = &self.pages[self.page];
        let title = pg.title;
        let custom = pg.items.iter().filter(|it| self.store.is_custom(it)).count();
        if custom == 0 {
            self.reset_armed = false;
            self.set_status(format!("{title} sudah memakai pengaturan bawaan"), true);
            return;
        }
        if !self.reset_armed {
            self.reset_armed = true;
            // SAFETY: timer milik jendela ini.
            unsafe {
                let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
            }
            return;
        }
        self.reset_armed = false;
        let n = self.store.reset_page(&self.pages[self.page]);
        self.changed(&format!("{n} pengaturan {title} dikembalikan ke bawaan"));
    }

    fn step_choice(&mut self, e: usize, delta: i32) {
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        if let Kind::Choice { opts, .. } = &self.item(p, i).kind {
            let n = opts.len() as i32;
            let cur = self.store.choice(self.item(p, i)) as i32;
            let next = (cur + delta).clamp(0, n - 1) as usize;
            self.activate(e, Some(next));
        }
    }

    fn focusable(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(..)) | Some(Entry::Reset))
    }

    /// Pindahkan fokus ke entri berikutnya/sebelumnya yang bisa difokus.
    fn move_focus(&mut self, down: bool) {
        let n = self.entries.len();
        if n == 0 {
            return;
        }
        self.caret_on = false;
        let mut e = match self.focus {
            None => if down { 0 } else { n - 1 },
            Some(f) if down => (f + 1).min(n - 1),
            Some(f) => f.saturating_sub(1),
        };
        while !self.focusable(e) {
            if down && e + 1 < n {
                e += 1;
            } else if !down && e > 0 {
                e -= 1;
            } else {
                break;
            }
        }
        if self.focusable(e) {
            self.focus = Some(e);
            self.reveal(e);
        }
    }

    /// Gulir agar entri `e` terlihat.
    fn reveal(&mut self, e: usize) {
        let top = self.tops[e];
        let bottom = top + ROW_H;
        let vh = self.view_h();
        let mut s = self.scroll_to;
        if top < s {
            s = (top - HEAD_H).max(0.0);
        } else if bottom > s + vh {
            s = bottom - vh + 8.0;
        }
        self.scroll_by(s - self.scroll_to);
    }

    fn type_char(&mut self, c: char) {
        self.caret_on = true;
        self.caret_vis = true;
        if self.search.chars().count() < 40 && !(c == ' ' && self.search.is_empty()) {
            self.search.push(c);
            self.rebuild();
        }
    }

    /// Spasi masuk ke kotak cari hanya bila sedang mengetik kueri.
    fn space_types(&self) -> bool {
        self.caret_on && self.searching()
    }

    fn key(&mut self, vk: u16) -> bool {
        // SAFETY: GetKeyState tanpa efek samping.
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let np = self.pages.len();
        self.kb_focus = true;
        match VIRTUAL_KEY(vk) {
            VK_TAB if ctrl => {
                let p = if shift { (self.page + np - 1) % np } else { (self.page + 1) % np };
                self.set_page(p);
            }
            VK_PRIOR if ctrl => self.set_page(self.page.saturating_sub(1)),
            VK_NEXT if ctrl => self.set_page((self.page + 1).min(np - 1)),
            VK_PRIOR => self.scroll_by(-self.view_h() * 0.85),
            VK_NEXT => self.scroll_by(self.view_h() * 0.85),
            VK_DOWN => self.move_focus(true),
            VK_UP => self.move_focus(false),
            VK_TAB => self.move_focus(!shift),
            VK_HOME => {
                self.focus = None;
                self.move_focus(true);
            }
            VK_END => {
                self.focus = None;
                self.move_focus(false);
            }
            VK_LEFT | VK_RIGHT => match self.focus {
                Some(f) if !self.caret_on => self.step_choice(f, if vk == VK_LEFT.0 { -1 } else { 1 }),
                _ => return false,
            },
            VK_SPACE if self.space_types() => return false,
            VK_SPACE | VK_RETURN => match self.focus {
                Some(f) if !self.caret_on => self.activate(f, None),
                _ if self.searching() => self.move_focus(true),
                _ => return false,
            },
            VK_BACK => {
                if self.search.pop().is_none() {
                    return false;
                }
                self.caret_on = true;
                self.rebuild();
            }
            VK_ESCAPE => {
                if self.searching() {
                    self.search.clear();
                    self.caret_on = false;
                    self.rebuild();
                } else if self.caret_on {
                    self.caret_on = false;
                } else {
                    // SAFETY: jendela milik thread ini.
                    unsafe {
                        let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            _ if ctrl && vk == b'F' as u16 => {
                self.search.clear();
                self.rebuild();
                self.caret_on = true;
                self.caret_vis = true;
            }
            _ => return false,
        }
        true
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        // Opsi pilihan didaftarkan setelah barisnya, jadi dicari dari belakang.
        self.hits.borrow().iter().rev().find(|(_, r)| inside(r, x, y)).map(|(h, _)| *h)
    }

    fn click(&mut self, x: f32, y: f32) {
        self.kb_focus = false;
        let h = self.hit(x, y);
        if h != Some(Hit::Search) {
            self.caret_on = false;
        }
        match h {
            Some(Hit::Nav(i)) => self.set_page(i),
            Some(Hit::Search) => {
                self.caret_on = true;
                self.caret_vis = true;
            }
            Some(Hit::Opt(e, o)) => {
                self.focus = Some(e);
                self.activate(e, Some(o));
            }
            Some(Hit::Row(e)) => {
                self.focus = Some(e);
                let is_choice = matches!(self.entries.get(e), Some(Entry::Row(p, i)) if matches!(self.item(*p, *i).kind, Kind::Choice { .. }));
                if !is_choice {
                    self.activate(e, None);
                }
            }
            Some(Hit::Reset) => self.reset(),
            None => {}
        }
    }

    /// Kursor tangan hanya di elemen yang bisa diklik.
    fn hot_clickable(&self) -> bool {
        match self.hot {
            Some(Hit::Row(e)) => matches!(self.entries.get(e), Some(Entry::Row(p, i)) if !matches!(self.item(*p, *i).kind, Kind::Choice { .. }) && self.store.req_ok(self.item(*p, *i))),
            Some(Hit::Search) | None => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- menggambar

impl App {
    fn brush(&self, c: D2D1_COLOR_F) -> Option<(ID2D1HwndRenderTarget, ID2D1Brush)> {
        let (Some(rt), Some(br)) = (&self.rt, &self.br) else { return None };
        // SAFETY: kuas hidup selama target hidup.
        unsafe { br.SetColor(&c) };
        Some((rt.clone(), br.cast().ok()?))
    }

    fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        let Some((rt, b)) = self.brush(c) else { return };
        // SAFETY: dipanggil di antara BeginDraw/EndDraw.
        unsafe {
            if rad > 0.0 {
                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &b);
            } else {
                rt.FillRectangle(&r, &b);
            }
        }
    }

    fn stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, w: f32) {
        let Some((rt, b)) = self.brush(c) else { return };
        // SAFETY: lihat `fill`.
        unsafe { rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &b, w, None) };
    }

    fn circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        let Some((rt, b)) = self.brush(c) else { return };
        let e = D2D1_ELLIPSE { point: windows_numerics::Vector2 { X: cx, Y: cy }, radiusX: rad, radiusY: rad };
        // SAFETY: lihat `fill`.
        unsafe { rt.FillEllipse(&e, &b) };
    }

    fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F, w: f32) {
        let Some((rt, b)) = self.brush(c) else { return };
        // SAFETY: lihat `fill`.
        unsafe {
            rt.DrawLine(windows_numerics::Vector2 { X: x0, Y: y0 }, windows_numerics::Vector2 { X: x1, Y: y1 }, &b, w, None);
        }
    }

    fn text(&self, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let Some((rt, b)) = self.brush(c) else { return };
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: lihat `fill`.
        unsafe { rt.DrawText(&u, f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
    }

    fn text_w(&self, s: &str, f: &IDWriteTextFormat) -> f32 {
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: format dan string valid.
        unsafe {
            if let Ok(l) = self.dw.CreateTextLayout(&u, f, 2000.0, 100.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if l.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace;
                }
            }
        }
        s.chars().count() as f32 * 7.0
    }

    fn push_hit(&self, h: Hit, r: D2D_RECT_F) {
        self.hits.borrow_mut().push((h, r));
    }

    fn paint(&mut self) {
        self.ensure_rt();
        let Some(rt) = self.rt.clone() else { return };
        let (w, h) = self.size();
        let p = self.pal;
        self.hits.borrow_mut().clear();
        // SAFETY: BeginDraw/EndDraw berpasangan pada target yang sama.
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&p.bg));
        }
        self.draw_nav(h);
        self.draw_content(w, h);
        self.draw_status(w, h);
        // SAFETY: lihat BeginDraw di atas.
        if unsafe { rt.EndDraw(None, None) }.is_err() {
            self.rt = None;
            self.br = None;
        }
    }

    fn draw_nav(&self, h: f32) {
        let p = self.pal;
        // Logo kecil: persegi membulat beraksen dengan huruf A.
        self.fill(rf(24.0, 22.0, 46.0, 44.0), 6.0, p.accent);
        self.text("A", &self.fonts.center, rf(24.0, 22.0, 46.0, 44.0), p.on_accent);
        self.text("AetherRS Settings", &self.fonts.h, rf(56.0, 20.0, NAV_W, 46.0), p.text);

        // Kotak cari.
        let sr = rf(16.0, 62.0, NAV_W - 16.0, 96.0);
        let s_hot = self.hot == Some(Hit::Search);
        self.fill(sr, 6.0, p.field);
        self.stroke(sr, 6.0, if s_hot { p.faint } else { p.line }, 1.0);
        if self.caret_on || self.searching() {
            self.line(sr.left + 6.0, sr.bottom - 1.0, sr.right - 6.0, sr.bottom - 1.0, p.accent, 2.0);
        }
        self.text("\u{E721}", &self.fonts.icon_s, rf(sr.right - 34.0, sr.top, sr.right - 8.0, sr.bottom), p.sub);
        let tx = rf(sr.left + 12.0, sr.top, sr.right - 36.0, sr.bottom);
        if self.search.is_empty() {
            self.text("Cari pengaturan", &self.fonts.body, tx, p.faint);
        } else {
            self.text(&self.search, &self.fonts.body, tx, p.text);
        }
        if self.caret_on && self.caret_vis {
            let cx = tx.left + if self.search.is_empty() { 0.0 } else { self.text_w(&self.search, &self.fonts.body) } + 1.0;
            self.line(cx, sr.top + 9.0, cx, sr.bottom - 9.0, p.text, 1.0);
        }
        self.push_hit(Hit::Search, sr);

        // Halaman.
        let mut y = 112.0;
        for (i, pg) in self.pages.iter().enumerate() {
            let r = rf(12.0, y, NAV_W - 12.0, y + 40.0);
            let sel = i == self.page && !self.searching();
            let hot = self.hot == Some(Hit::Nav(i));
            if sel || hot {
                self.fill(r, 6.0, if sel { p.nav_sel } else { alpha(p.nav_sel, 0.6) });
            }
            if sel {
                self.fill(rf(12.0, y + 11.0, 15.0, y + 29.0), 1.5, p.accent);
            }
            self.text(&pg.icon.to_string(), &self.fonts.icon, rf(26.0, y, 52.0, y + 40.0), p.text);
            self.text(pg.title, &self.fonts.body, rf(62.0, y, NAV_W - 20.0, y + 40.0), p.text);
            self.push_hit(Hit::Nav(i), r);
            y += 44.0;
        }

        // Status shell di bawah navigasi.
        let fy = h - 40.0;
        self.circle(30.0, fy + 12.0, 4.0, if self.shell_ok { p.ok } else { p.faint });
        let s = if self.shell_ok { "AetherRS berjalan" } else { "AetherRS tidak berjalan" };
        self.text(s, &self.fonts.small, rf(42.0, fy, NAV_W - 16.0, fy + 24.0), p.sub);
    }

    fn draw_content(&self, w: f32, h: f32) {
        let p = self.pal;
        let x0 = NAV_W + 20.0;
        let x1 = (w - 36.0).max(x0 + 260.0);
        let (title, sub) = if self.searching() {
            let n = self.entries.iter().filter(|e| matches!(e, Entry::Row(..))).count();
            let sub = if n == 0 {
                format!("Tidak ada pengaturan yang cocok dengan \"{}\"", self.search.trim())
            } else {
                format!("{n} pengaturan cocok dengan \"{}\" · Esc untuk kembali", self.search.trim())
            };
            ("Hasil pencarian".to_string(), sub)
        } else {
            let pg = &self.pages[self.page];
            (pg.title.to_string(), pg.subtitle.to_string())
        };
        self.text(&title, &self.fonts.title, rf(x0, 22.0, x1, 62.0), p.text);
        self.text(&sub, &self.fonts.body, rf(x0, 64.0, x1, 88.0), p.sub);

        let Some(rt) = self.rt.clone() else { return };
        let clip = rf(x0 - 4.0, CONTENT_TOP - 6.0, w, h);
        // SAFETY: klip berpasangan push/pop.
        unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED) };
        for (e, entry) in self.entries.iter().enumerate() {
            let y = CONTENT_TOP + self.tops[e] - self.scroll;
            if y > h || y + ROW_H < CONTENT_TOP - 8.0 {
                continue;
            }
            match entry {
                Entry::Head(t) => self.text(t, &self.fonts.group, rf(x0 + 2.0, y + 12.0, x1, y + HEAD_H - 4.0), p.text),
                Entry::Row(pi, ii) => self.draw_row(e, *pi, *ii, x0, x1, y),
                Entry::Reset => self.draw_reset(x0, x1, y),
            }
        }
        // SAFETY: pasangan PushAxisAlignedClip di atas.
        unsafe { rt.PopAxisAlignedClip() };

        // Scrollbar tipis bila isi lebih tinggi dari tampilan.
        let ms = self.max_scroll();
        if ms > 0.0 {
            let vh = self.view_h();
            let track = vh - 8.0;
            let thumb = (track * vh / (vh + ms)).max(32.0);
            let ty = CONTENT_TOP + (track - thumb) * (self.scroll / ms);
            self.fill(rf(w - 14.0, ty, w - 10.0, ty + thumb), 2.0, alpha(p.faint, 0.7));
        }
    }

    fn draw_row(&self, e: usize, pi: usize, ii: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let it = self.item(pi, ii);
        let enabled = self.store.req_ok(it);
        let r = rf(x0, y, x1, y + ROW_H);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) if j == e);
        self.fill(r, 6.0, if hot { p.card_hot } else { p.card });
        self.stroke(rf(x0 + 0.5, y + 0.5, x1 - 0.5, y + ROW_H - 0.5), 6.0, alpha(p.line, 0.6), 1.0);
        if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 - 2.0, y - 2.0, x1 + 2.0, y + ROW_H + 2.0), 8.0, p.text, 2.0);
        }
        self.push_hit(Hit::Row(e), r);

        // Penanda "diubah dari bawaan".
        if enabled && self.store.is_custom(it) {
            self.circle(x0 + 10.0, y + 24.0, 3.0, p.accent);
        }
        let ctrl_w: f32 = match &it.kind {
            Kind::Choice { opts, .. } => opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.center) + 28.0).sum::<f32>() + 8.0,
            Kind::Action(_) => 120.0,
            _ => 130.0,
        };
        let tx1 = (x1 - 24.0 - ctrl_w - 16.0).max(x0 + 140.0);
        let (tc, dc) = if enabled { (p.text, p.sub) } else { (p.faint, p.faint) };
        let desc = if enabled { it.desc.to_string() } else { self.req_reason(it) };
        let ty = if self.searching() { y + 6.0 } else { y + 13.0 };
        self.text(it.title, &self.fonts.body, rf(x0 + 20.0, ty, tx1, ty + 22.0), tc);
        self.text(&desc, &self.fonts.small, rf(x0 + 20.0, ty + 22.0, tx1, ty + 42.0), dc);
        if self.searching() {
            // Lokasi baris pada hasil pencarian.
            let loc = format!("{} › {}", self.pages[pi].title, if it.group.is_empty() { self.pages[pi].subtitle } else { it.group });
            self.text(&loc, &self.fonts.small, rf(x0 + 20.0, ty + 40.0, tx1, ty + 58.0), alpha(p.accent, 0.9));
        }

        let cy = y + ROW_H / 2.0;
        let right = x1 - 20.0;
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => {
                let on = self.store.toggle(it);
                let (tw, th) = (40.0, 20.0);
                let tr = rf(right - tw, cy - th / 2.0, right, cy + th / 2.0);
                let fillc = if enabled { p.accent } else { p.faint };
                if on {
                    self.fill(tr, th / 2.0, fillc);
                    self.circle(tr.right - 10.0, cy, if hot { 7.0 } else { 6.0 }, if enabled { p.on_accent } else { p.bg });
                } else {
                    self.fill(tr, th / 2.0, if hot { p.card_hot } else { p.field });
                    self.stroke(rf(tr.left + 0.5, tr.top + 0.5, tr.right - 0.5, tr.bottom - 0.5), th / 2.0, if enabled { p.sub } else { p.faint }, 1.0);
                    self.circle(tr.left + 10.0, cy, if hot { 6.0 } else { 5.0 }, if enabled { p.sub } else { p.faint });
                }
                let label = if on { "Aktif" } else { "Nonaktif" };
                self.text(label, &self.fonts.body, rf(right - tw - 90.0, cy - 11.0, right - tw - 12.0, cy + 11.0), tc);
            }
            Kind::Choice { opts, .. } => {
                let cur = self.store.choice(it);
                let widths: Vec<f32> = opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.center) + 28.0).collect();
                let total: f32 = widths.iter().sum::<f32>() + 8.0;
                let mut x = right - total;
                let box_r = rf(x, cy - 17.0, right, cy + 17.0);
                self.fill(box_r, 6.0, p.field);
                self.stroke(box_r, 6.0, alpha(p.line, 0.8), 1.0);
                x += 4.0;
                for (o, (_, label)) in opts.iter().enumerate() {
                    let orc = rf(x, cy - 13.0, x + widths[o], cy + 13.0);
                    let sel = o == cur;
                    if sel {
                        self.fill(orc, 4.0, if enabled { p.accent } else { p.faint });
                    } else if enabled && self.hot == Some(Hit::Opt(e, o)) {
                        self.fill(orc, 4.0, p.card_hot);
                    }
                    let c = if sel { if enabled { p.on_accent } else { p.bg } } else { tc };
                    self.text(label, &self.fonts.center, orc, c);
                    if enabled {
                        self.push_hit(Hit::Opt(e, o), orc);
                    }
                    x += widths[o];
                }
            }
            Kind::Action(a) => {
                let (label, glyph) = match a {
                    model::Act::ClearRunHistory => ("Hapus", '\u{E74D}'),
                    _ => ("Buka", '\u{E8A7}'),
                };
                let br = rf(right - 112.0, cy - 16.0, right, cy + 16.0);
                self.fill(br, 6.0, if hot { p.nav_sel } else { p.field });
                self.stroke(br, 6.0, p.line, 1.0);
                self.text(&glyph.to_string(), &self.fonts.icon_s, rf(br.left + 10.0, br.top, br.left + 30.0, br.bottom), p.text);
                self.text(label, &self.fonts.center, rf(br.left + 24.0, br.top, br.right - 6.0, br.bottom), p.text);
            }
        }
    }

    fn draw_reset(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let label = if self.reset_armed { "Klik lagi untuk mengembalikan halaman ini ke bawaan" } else { "Kembalikan halaman ini ke bawaan" };
        let wtxt = self.text_w(label, &self.fonts.body) + 48.0;
        let r = rf(x0, y + 14.0, (x0 + wtxt).min(x1), y + 46.0);
        let hot = self.hot == Some(Hit::Reset);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Reset);
        if hot || self.reset_armed || focused {
            self.fill(r, 6.0, if self.reset_armed { alpha(p.bad, 0.15) } else { p.card_hot });
        }
        if focused {
            self.stroke(r, 6.0, p.text, 2.0);
        }
        let c = if self.reset_armed { p.bad } else { p.accent };
        self.text("\u{E777}", &self.fonts.icon_s, rf(r.left + 8.0, r.top, r.left + 30.0, r.bottom), c);
        self.text(label, &self.fonts.body, rf(r.left + 36.0, r.top, r.right, r.bottom), c);
        self.push_hit(Hit::Reset, r);
    }

    /// Pil status di pojok kanan bawah.
    fn draw_status(&self, w: f32, h: f32) {
        if self.status.is_empty() {
            return;
        }
        let p = self.pal;
        let tw = self.text_w(&self.status, &self.fonts.small).min(w - NAV_W - 120.0);
        let r = rf(w - tw - 76.0, h - 54.0, w - 28.0, h - 18.0);
        self.fill(rf(r.left, r.top + 2.0, r.right, r.bottom + 2.0), 18.0, alpha(rgb(0, 0, 0), 0.18));
        self.fill(r, 18.0, p.card);
        self.stroke(r, 18.0, p.line, 1.0);
        let (glyph, c) = if self.status_ok { ('\u{E73E}', p.ok) } else { ('\u{E7BA}', p.bad) };
        self.text(&glyph.to_string(), &self.fonts.icon_s, rf(r.left + 12.0, r.top, r.left + 34.0, r.bottom), c);
        self.text(&self.status, &self.fonts.small, rf(r.left + 38.0, r.top, r.right - 12.0, r.bottom), p.text);
    }
}

// ---------------------------------------------------------------- jendela

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    // try_borrow_mut: ShellExecute bisa memompa pesan saat App sedang dipinjam; pesan itu dilewati.
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn redraw(h: HWND) {
    // SAFETY: handle jendela valid.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn mouse_xy(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

/// Simpan posisi jendela dan halaman terakhir.
fn save_window(h: HWND, page: &str) {
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: struktur lokal.
    if unsafe { GetWindowPlacement(h, &mut wp) }.is_ok() {
        let r = wp.rcNormalPosition;
        let max = (wp.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_RECT, &format!("{},{},{},{},{}", r.left, r.top, r.right, r.bottom, max));
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_PAGE, page);
}

/// Pulihkan posisi tersimpan bila masih berada di sebuah monitor. Mengembalikan false bila tidak ada.
fn restore_window(h: HWND) -> bool {
    let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, REG_RECT) else { return false };
    let v: Vec<i32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 5 || v[2] - v[0] < 400 || v[3] - v[1] < 300 {
        return false;
    }
    let r = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] };
    // SAFETY: rect lokal; jendela milik proses ini.
    unsafe {
        if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).0.is_null() {
            return false;
        }
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if v[4] != 0 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: r,
            ..Default::default()
        };
        SetWindowPlacement(h, &wp).is_ok()
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            with_app(|a| a.paint());
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            with_app(|a| {
                if let Some(rt) = &a.rt {
                    let w = (lp.0 & 0xFFFF) as u32;
                    let hh = ((lp.0 >> 16) & 0xFFFF) as u32;
                    let _ = rt.Resize(&D2D_SIZE_U { width: w.max(1), height: hh.max(1) });
                }
                let ms = a.max_scroll();
                a.scroll = a.scroll.clamp(0.0, ms);
                a.scroll_to = a.scroll_to.clamp(0.0, ms);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as f32;
            with_app(|a| {
                a.scale = dpi / 96.0;
                a.rt = None;
                a.br = None;
            });
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(h);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let changed = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                let hot = a.hit(x, y);
                let c = hot != a.hot;
                a.hot = hot;
                c
            })
            .unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                redraw(h);
            }
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            with_app(|a| a.hot = None);
            redraw(h);
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let (hand, beam) = with_app(|a| (a.hot_clickable(), a.hot == Some(Hit::Search))).unwrap_or((false, false));
            let cur = if hand { IDC_HAND } else if beam { IDC_IBEAM } else { IDC_ARROW };
            let _ = SetCursor(LoadCursorW(None, cur).ok());
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.click(x, y);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|a| a.scroll_by(-delta / 120.0 * 96.0));
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if with_app(|a| a.key(wp.0 as u16)).unwrap_or(false) {
                redraw(h);
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_CHAR => {
            // Ketik di mana saja untuk mencari (karakter kontrol ditangani WM_KEYDOWN).
            let c = char::from_u32(wp.0 as u32).unwrap_or('\0');
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let space_ok = c != ' ' || with_app(|a| a.space_types()).unwrap_or(false);
            if !c.is_control() && !ctrl && space_ok {
                with_app(|a| a.type_char(c));
                redraw(h);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                T_STATUS => {
                    let _ = KillTimer(Some(h), T_STATUS);
                    with_app(|a| a.status.clear());
                }
                T_ANIM => {
                    if !with_app(|a| a.anim_step()).unwrap_or(false) {
                        let _ = KillTimer(Some(h), T_ANIM);
                    }
                }
                T_CARET => {
                    // Hanya gambar ulang bila kursor teks memang tampil.
                    if !with_app(|a| {
                        a.caret_vis = !a.caret_vis;
                        a.caret_on
                    })
                    .unwrap_or(false)
                    {
                        return LRESULT(0);
                    }
                }
                T_ARM => {
                    let _ = KillTimer(Some(h), T_ARM);
                    with_app(|a| a.reset_armed = false);
                }
                _ => {}
            }
            redraw(h);
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = &*(lp.0 as *const COPYDATASTRUCT);
            if cds.dwData == COPY_PAGE && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                let id = String::from_utf16_lossy(units);
                with_app(|a| {
                    if let Some(i) = a.pages.iter().position(|p| p.id.eq_ignore_ascii_case(id.trim())) {
                        a.set_page(i);
                    }
                });
                redraw(h);
            }
            LRESULT(1)
        }
        WM_SETTINGCHANGE => {
            with_app(|a| {
                a.dark = want_dark(&a.store);
                a.pal = palette(a.dark);
                apply_frame(a.h, a.dark);
                a.rt = None;
                a.br = None;
            });
            redraw(h);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wp.0 & 0xFFFF) != 0;
            with_app(|a| {
                // Kembali ke jendela: baca ulang status shell.
                a.shell_ok = model::shell_running();
                if !active {
                    a.caret_on = false;
                }
            });
            redraw(h);
            DefWindowProcW(h, m, wp, lp)
        }
        WM_GETMINMAXINFO => {
            let mi = &mut *(lp.0 as *mut MINMAXINFO);
            let s = GetDpiForWindow(h).max(96) as i32;
            mi.ptMinTrackSize.x = 800 * s / 96;
            mi.ptMinTrackSize.y = 520 * s / 96;
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(id) = with_app(|a| a.pages[a.page].id) {
                save_window(h, id);
            }
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Kirim `--page` ke instans yang sudah terbuka lalu aktifkan jendelanya.
fn forward_to(prev: HWND, page: Option<&str>) {
    // SAFETY: data COPYDATA hidup selama SendMessageW.
    unsafe {
        if let Some(id) = page {
            let u: Vec<u16> = id.encode_utf16().collect();
            let cds = COPYDATASTRUCT { dwData: COPY_PAGE, cbData: (u.len() * 2) as u32, lpData: u.as_ptr() as _ };
            let _ = SendMessageW(prev, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
        }
        if IsIconic(prev).as_bool() {
            let _ = ShowWindow(prev, SW_RESTORE);
        }
        let _ = SetForegroundWindow(prev);
    }
}

/// Titik masuk. `--page=<id>` membuka halaman tertentu (appearance, dock, notch, input, search, files, system).
pub fn run() -> i32 {
    let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
    // SAFETY: inisialisasi proses dan jendela standar Win32.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if let Ok(prev) = FindWindowW(CLASS, PCWSTR::null()) {
            if !prev.0.is_null() {
                forward_to(prev, want.as_deref());
                return 0;
            }
        }
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        let icon = LoadIconW(Some(hinst.into()), PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(d2d) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) else { return 1 };
        let Ok(dw) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return 1 };
        let Ok(fonts) = make_fonts(&dw) else { return 1 };
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("AetherRS Settings"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return 1;
        };
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let store = Store::new();
        let dark = want_dark(&store);
        let pages = model::pages();
        let wanted = want.or_else(|| crate::reg::get_string(crate::reg::OUR_KEY, REG_PAGE));
        let page = wanted.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(id.trim()))).unwrap_or(0);
        apply_frame(h, dark);
        APP.with(|a| {
            let mut app = App {
                h,
                store,
                pages,
                page,
                search: String::new(),
                caret_on: false,
                caret_vis: true,
                entries: Vec::new(),
                tops: Vec::new(),
                total_h: 0.0,
                scroll: 0.0,
                scroll_to: 0.0,
                focus: None,
                kb_focus: false,
                hot: None,
                status: String::new(),
                status_ok: true,
                reset_armed: false,
                shell_ok: model::shell_running(),
                dark,
                scale,
                pal: palette(dark),
                d2d,
                dw,
                rt: None,
                br: None,
                fonts,
                hits: RefCell::new(Vec::new()),
            };
            app.rebuild();
            *a.borrow_mut() = Some(app);
        });
        let _ = SetTimer(Some(h), T_CARET, 530, None);
        if !restore_window(h) {
            // Ukuran awal 1080x740 DIP di tengah area kerja.
            let (ww, wh) = ((1080.0 * scale) as i32, (740.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            let _ = ShowWindow(h, SW_SHOWNORMAL);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
        0
    }
}
