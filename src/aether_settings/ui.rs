//! Jendela AetherRS Settings: navigasi kiri, kartu pengaturan di kanan, digambar Direct2D/DirectWrite.
//! Perubahan langsung disimpan ke settings.ini lalu shell diminta memuat ulang (tanpa tombol Simpan).

use super::model::{self, Item, Kind, Page, Store};
use crate::wide::{pcw, to_wide_z};
use std::cell::RefCell;
use windows::core::{w, Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::{DwmGetColorizationColor, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("AetherRSSettings");
const NAV_W: f32 = 264.0;
const ROW_H: f32 = 70.0;
const ROW_GAP: f32 = 4.0;
const T_STATUS: usize = 1;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Nav(usize),
    Row(usize),
    Opt(usize, usize),
}

#[derive(Clone, Copy)]
struct Pal {
    bg: D2D1_COLOR_F,
    nav_sel: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    card_hot: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    sub: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    on_accent: D2D1_COLOR_F,
}

struct Fonts {
    title: IDWriteTextFormat,
    h: IDWriteTextFormat,
    body: IDWriteTextFormat,
    small: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    center: IDWriteTextFormat,
}

struct App {
    h: HWND,
    store: Store,
    pages: Vec<Page>,
    page: usize,
    scroll: f32,
    focus: Option<usize>,
    kb_focus: bool,
    hot: Option<Hit>,
    status: String,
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

fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn accent() -> D2D1_COLOR_F {
    let mut c = 0u32;
    let mut opaque = BOOL(0);
    // SAFETY: parameter keluaran lokal.
    if unsafe { DwmGetColorizationColor(&mut c, &mut opaque) }.is_ok() && c != 0 {
        return rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    }
    rgb(0, 120, 212)
}

fn palette(dark: bool) -> Pal {
    let a = accent();
    if dark {
        Pal {
            bg: rgb(28, 28, 32),
            nav_sel: rgb(48, 48, 54),
            card: rgb(40, 40, 46),
            card_hot: rgb(50, 50, 57),
            text: rgb(242, 242, 245),
            sub: rgb(170, 170, 180),
            line: rgb(80, 80, 90),
            accent: a,
            on_accent: rgb(255, 255, 255),
        }
    } else {
        Pal {
            bg: rgb(243, 243, 246),
            nav_sel: rgb(228, 228, 234),
            card: rgb(255, 255, 255),
            card_hot: rgb(249, 249, 251),
            text: rgb(26, 26, 32),
            sub: rgb(96, 96, 108),
            line: rgb(200, 200, 208),
            accent: a,
            on_accent: rgb(255, 255, 255),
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
        h: make_format(dw, ui, 14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
        body: make_format(dw, ui, 14.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
        small: make_format(dw, ui, 12.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
        icon: make_format(dw, "Segoe Fluent Icons", 16.0, DWRITE_FONT_WEIGHT_NORMAL, true)?,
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

impl App {
    fn page(&self) -> &Page {
        &self.pages[self.page]
    }

    fn ensure_rt(&mut self) {
        if self.rt.is_some() {
            return;
        }
        let mut rc = RECT::default();
        // SAFETY: handle jendela valid selama App hidup.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.h, &mut rc);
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

    fn content_top(&self) -> f32 {
        108.0
    }

    fn rows_height(&self) -> f32 {
        self.page().items.len() as f32 * (ROW_H + ROW_GAP)
    }

    fn max_scroll(&self) -> f32 {
        let (_, h) = self.size();
        (self.content_top() + self.rows_height() + 56.0 - h).max(0.0)
    }

    fn set_page(&mut self, i: usize) {
        if i < self.pages.len() && i != self.page {
            self.page = i;
            self.scroll = 0.0;
            self.focus = None;
            self.hot = None;
        }
    }

    fn set_status(&mut self, s: String) {
        self.status = s;
        // SAFETY: timer milik jendela ini.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, 4000, None);
        }
    }

    /// Setelah menulis settings.ini: beri tahu shell dan perbarui tema aplikasi bila perlu.
    fn changed(&mut self, what: &str) {
        self.shell_ok = model::notify_shell();
        let msg = if self.shell_ok {
            format!("{what} — tersimpan dan diterapkan")
        } else {
            format!("{what} — tersimpan; diterapkan saat AetherRS berjalan")
        };
        self.set_status(msg);
        let dark = want_dark(&self.store);
        if dark != self.dark {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark);
        }
    }

    /// Aktifkan baris `i` (sakelar dibalik, aksi dijalankan). `opt` = opsi pilihan yang diklik.
    fn activate(&mut self, i: usize, opt: Option<usize>) {
        // Ok(Some(teks)) = tersimpan (beri tahu shell); Ok(None) = tidak berubah; Err(teks) = status saja.
        let res: Result<Option<String>, String> = {
            let it: &Item = &self.pages[self.page].items[i];
            let title = it.title;
            match &it.kind {
                Kind::Toggle { .. } | Kind::ListMember { .. } => {
                    let on = !self.store.toggle(it);
                    if self.store.set_toggle(it, on) {
                        Ok(Some(format!("{title}: {}", if on { "aktif" } else { "nonaktif" })))
                    } else {
                        Err(format!("Gagal menulis {}", self.store.ini.display()))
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
                        Err(format!("Gagal menulis {}", self.store.ini.display()))
                    }
                }
                Kind::Action(a) => Err(model::run_action(*a)),
            }
        };
        match res {
            Ok(Some(s)) => self.changed(&s),
            Ok(None) => {}
            Err(s) => self.set_status(s),
        }
    }

    fn step_choice(&mut self, i: usize, delta: i32) {
        let it = &self.pages[self.page].items[i];
        if let Kind::Choice { opts, .. } = &it.kind {
            let n = opts.len() as i32;
            let cur = self.store.choice(it) as i32;
            let next = (cur + delta).clamp(0, n - 1) as usize;
            self.activate(i, Some(next));
        }
    }

    /// Gulir agar baris fokus terlihat.
    fn reveal(&mut self, i: usize) {
        let (_, h) = self.size();
        let top = self.content_top() + i as f32 * (ROW_H + ROW_GAP);
        if top - self.scroll < self.content_top() {
            self.scroll = top - self.content_top();
        } else if top + ROW_H - self.scroll > h - 48.0 {
            self.scroll = top + ROW_H - (h - 48.0);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn key(&mut self, vk: u16) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let n = self.page().items.len();
        let np = self.pages.len();
        self.kb_focus = true;
        match VIRTUAL_KEY(vk) {
            VK_TAB if ctrl => {
                let p = if shift { (self.page + np - 1) % np } else { (self.page + 1) % np };
                self.set_page(p);
            }
            VK_PRIOR => self.set_page(self.page.saturating_sub(1)),
            VK_NEXT => self.set_page((self.page + 1).min(np - 1)),
            VK_DOWN | VK_TAB if !shift || vk == VK_DOWN.0 => {
                let f = self.focus.map_or(0, |f| (f + 1).min(n - 1));
                self.focus = Some(f);
                self.reveal(f);
            }
            VK_UP | VK_TAB => {
                let f = self.focus.map_or(0, |f| f.saturating_sub(1));
                self.focus = Some(f);
                self.reveal(f);
            }
            VK_HOME => {
                self.focus = Some(0);
                self.reveal(0);
            }
            VK_END => {
                self.focus = Some(n - 1);
                self.reveal(n - 1);
            }
            VK_LEFT | VK_RIGHT => match self.focus {
                Some(f) => self.step_choice(f, if vk == VK_LEFT.0 { -1 } else { 1 }),
                None => return false,
            },
            VK_SPACE | VK_RETURN => match self.focus {
                Some(f) => self.activate(f, None),
                None => return false,
            },
            VK_ESCAPE => unsafe {
                let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            _ => return false,
        }
        true
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        // Opsi pilihan dicek dulu karena berada di dalam baris.
        self.hits.borrow().iter().rev().find(|(_, r)| inside(r, x, y)).map(|(h, _)| *h)
    }

    fn click(&mut self, x: f32, y: f32) {
        self.kb_focus = false;
        match self.hit(x, y) {
            Some(Hit::Nav(i)) => self.set_page(i),
            Some(Hit::Opt(i, o)) => {
                self.focus = Some(i);
                self.activate(i, Some(o));
            }
            Some(Hit::Row(i)) => {
                self.focus = Some(i);
                if !matches!(self.page().items[i].kind, Kind::Choice { .. }) {
                    self.activate(i, None);
                }
            }
            None => {}
        }
    }
}

// ---------------------------------------------------------------- menggambar

impl App {
    fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        let (Some(rt), Some(br)) = (&self.rt, &self.br) else { return };
        // SAFETY: target dan kuas hidup; dipanggil di antara BeginDraw/EndDraw.
        unsafe {
            br.SetColor(&c);
            let b: &ID2D1Brush = &br.cast().unwrap();
            if rad > 0.0 {
                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, b);
            } else {
                rt.FillRectangle(&r, b);
            }
        }
    }

    fn stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, w: f32) {
        let (Some(rt), Some(br)) = (&self.rt, &self.br) else { return };
        // SAFETY: lihat `fill`.
        unsafe {
            br.SetColor(&c);
            let b: ID2D1Brush = br.cast().unwrap();
            rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &b, w, None);
        }
    }

    fn circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        let (Some(rt), Some(br)) = (&self.rt, &self.br) else { return };
        // SAFETY: lihat `fill`.
        unsafe {
            br.SetColor(&c);
            let b: ID2D1Brush = br.cast().unwrap();
            let e = D2D1_ELLIPSE { point: windows_numerics::Vector2 { X: cx, Y: cy }, radiusX: rad, radiusY: rad };
            rt.FillEllipse(&e, &b);
        }
    }

    fn text(&self, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        let (Some(rt), Some(br)) = (&self.rt, &self.br) else { return };
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: lihat `fill`.
        unsafe {
            br.SetColor(&c);
            let b: ID2D1Brush = br.cast().unwrap();
            rt.DrawText(&u, f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    fn text_w(&self, s: &str, f: &IDWriteTextFormat) -> f32 {
        let u: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: format dan string valid.
        unsafe {
            match self.dw.CreateTextLayout(&u, f, 1000.0, 100.0) {
                Ok(l) => {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    if l.GetMetrics(&mut m).is_ok() {
                        return m.widthIncludingTrailingWhitespace;
                    }
                    s.len() as f32 * 7.0
                }
                Err(_) => s.len() as f32 * 7.0,
            }
        }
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

        // Navigasi kiri.
        self.text("AetherRS Settings", &self.fonts.h, rf(24.0, 16.0, NAV_W, 44.0), p.text);
        self.text("Pengaturan shell AetherRS", &self.fonts.small, rf(24.0, 40.0, NAV_W, 60.0), p.sub);
        let mut y = 76.0;
        for i in 0..self.pages.len() {
            let r = rf(12.0, y, NAV_W - 12.0, y + 40.0);
            let sel = i == self.page;
            let hot = self.hot == Some(Hit::Nav(i));
            if sel || hot {
                self.fill(r, 6.0, if sel { p.nav_sel } else { p.card_hot });
            }
            if sel {
                self.fill(rf(12.0, y + 12.0, 15.0, y + 28.0), 1.5, p.accent);
            }
            let pg = &self.pages[i];
            self.text(&pg.icon.to_string(), &self.fonts.icon, rf(24.0, y, 52.0, y + 40.0), p.text);
            self.text(pg.title, &self.fonts.body, rf(60.0, y, NAV_W - 20.0, y + 40.0), p.text);
            self.hits.borrow_mut().push((Hit::Nav(i), r));
            y += 44.0;
        }

        // Isi halaman.
        let x0 = NAV_W + 16.0;
        let x1 = (w - 28.0).max(x0 + 200.0);
        let pg_title = self.page().title;
        let pg_sub = self.page().subtitle;
        self.text(pg_title, &self.fonts.title, rf(x0, 20.0, x1, 60.0), p.text);
        self.text(pg_sub, &self.fonts.body, rf(x0, 62.0, x1, 86.0), p.sub);

        let top = self.content_top();
        // SAFETY: klip berpasangan push/pop.
        unsafe {
            rt.PushAxisAlignedClip(&rf(x0 - 4.0, top - 4.0, w, h - 40.0), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let n = self.page().items.len();
        for i in 0..n {
            let ry = top + i as f32 * (ROW_H + ROW_GAP) - self.scroll;
            if ry + ROW_H < top - 4.0 || ry > h - 40.0 {
                continue;
            }
            self.draw_row(i, x0, x1, ry);
        }
        // SAFETY: pasangan PushAxisAlignedClip di atas.
        unsafe {
            rt.PopAxisAlignedClip();
        }

        // Bilah status.
        let st = if self.status.is_empty() {
            if self.shell_ok { String::new() } else { "AetherRS tidak berjalan: perubahan diterapkan saat shell dimulai".into() }
        } else {
            format!("\u{2713}  {}", self.status)
        };
        if !st.is_empty() {
            self.text(&st, &self.fonts.small, rf(x0, h - 34.0, x1, h - 10.0), p.sub);
        }

        // SAFETY: lihat BeginDraw di atas.
        unsafe {
            if rt.EndDraw(None, None).is_err() {
                self.rt = None;
                self.br = None;
            }
        }
    }

    fn draw_row(&mut self, i: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let r = rf(x0, y, x1, y + ROW_H);
        let hot = matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) if j == i);
        self.fill(r, 8.0, if hot { p.card_hot } else { p.card });
        if self.kb_focus && self.focus == Some(i) {
            self.stroke(rf(x0 + 1.0, y + 1.0, x1 - 1.0, y + ROW_H - 1.0), 8.0, p.text, 2.0);
        }
        self.hits.borrow_mut().push((Hit::Row(i), r));
        let it = &self.pages[self.page].items[i];
        let (title, desc) = (it.title, it.desc);
        let ctrl_w: f32 = match &it.kind {
            Kind::Choice { opts, .. } => opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.center) + 28.0).sum::<f32>() + 8.0,
            Kind::Action(_) => 120.0,
            _ => 130.0,
        };
        let tx1 = (x1 - 24.0 - ctrl_w - 16.0).max(x0 + 120.0);
        self.text(title, &self.fonts.body, rf(x0 + 20.0, y + 12.0, tx1, y + 36.0), p.text);
        self.text(desc, &self.fonts.small, rf(x0 + 20.0, y + 36.0, tx1, y + 58.0), p.sub);
        let cy = y + ROW_H / 2.0;
        let right = x1 - 20.0;
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => {
                let on = self.store.toggle(it);
                let (tw, th) = (40.0, 20.0);
                let tr = rf(right - tw, cy - th / 2.0, right, cy + th / 2.0);
                if on {
                    self.fill(tr, th / 2.0, p.accent);
                    self.circle(tr.right - 10.0, cy, 6.0, p.on_accent);
                } else {
                    self.stroke(rf(tr.left + 0.5, tr.top + 0.5, tr.right - 0.5, tr.bottom - 0.5), th / 2.0, p.sub, 1.0);
                    self.circle(tr.left + 10.0, cy, 5.0, p.sub);
                }
                let label = if on { "Aktif" } else { "Nonaktif" };
                self.text(label, &self.fonts.small, rf(right - tw - 80.0, cy - 10.0, right - tw - 10.0, cy + 10.0), p.sub);
            }
            Kind::Choice { opts, .. } => {
                let cur = self.store.choice(it);
                let widths: Vec<f32> = opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.center) + 28.0).collect();
                let total: f32 = widths.iter().sum::<f32>() + 8.0;
                let mut x = right - total;
                self.fill(rf(x, cy - 17.0, right, cy + 17.0), 6.0, p.bg);
                x += 4.0;
                for (o, (_, label)) in opts.iter().enumerate() {
                    let orc = rf(x, cy - 13.0, x + widths[o], cy + 13.0);
                    let sel = o == cur;
                    if sel {
                        self.fill(orc, 4.0, p.accent);
                    } else if self.hot == Some(Hit::Opt(i, o)) {
                        self.fill(orc, 4.0, p.card_hot);
                    }
                    self.text(label, &self.fonts.center, orc, if sel { p.on_accent } else { p.text });
                    self.hits.borrow_mut().push((Hit::Opt(i, o), orc));
                    x += widths[o];
                }
            }
            Kind::Action(a) => {
                let label = match a {
                    model::Act::ClearRunHistory => "Hapus",
                    _ => "Buka",
                };
                let br = rf(right - 110.0, cy - 16.0, right, cy + 16.0);
                self.fill(br, 6.0, if hot { p.nav_sel } else { p.bg });
                self.stroke(br, 6.0, p.line, 1.0);
                self.text(label, &self.fonts.center, br, p.text);
            }
        }
    }
}

// ---------------------------------------------------------------- jendela

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    // try_borrow_mut: ShellExecute/MessageBox bisa memompa pesan saat App sedang dipinjam; pesan itu dilewati.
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
                a.scroll = a.scroll.clamp(0.0, a.max_scroll());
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
            let hand = with_app(|a| a.hot.is_some()).unwrap_or(false);
            let _ = SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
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
            with_app(|a| a.scroll = (a.scroll - delta / 120.0 * 64.0).clamp(0.0, a.max_scroll()));
            redraw(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if with_app(|a| a.key(wp.0 as u16)).unwrap_or(false) {
                redraw(h);
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_TIMER if wp.0 == T_STATUS => {
            let _ = KillTimer(Some(h), T_STATUS);
            with_app(|a| a.status.clear());
            redraw(h);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            with_app(|a| {
                let dark = want_dark(&a.store);
                a.dark = dark;
                a.pal = palette(dark);
                apply_frame(a.h, dark);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // Kembali ke jendela: baca ulang status shell (mungkin baru dijalankan).
            with_app(|a| {
                if a.status.is_empty() {
                    a.shell_ok = shell_running();
                }
            });
            redraw(h);
            DefWindowProcW(h, m, wp, lp)
        }
        WM_GETMINMAXINFO => {
            let mi = &mut *(lp.0 as *mut MINMAXINFO);
            let s = GetDpiForWindow(h).max(96) as i32;
            mi.ptMinTrackSize.x = 760 * s / 96;
            mi.ptMinTrackSize.y = 480 * s / 96;
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn shell_running() -> bool {
    // SAFETY: hanya mencari jendela berdasarkan nama kelas.
    unsafe {
        FindWindowExW(Some(HWND_MESSAGE), None, w!("Win12ShellMsg"), PCWSTR::null()).is_ok_and(|h| !h.0.is_null())
            || FindWindowW(w!("Win12ShellMsg"), PCWSTR::null()).is_ok_and(|h| !h.0.is_null())
    }
}

/// Titik masuk. `--page=<id>` membuka halaman tertentu (mis. dock, notch, files).
pub fn run() -> i32 {
    // SAFETY: inisialisasi proses dan jendela standar Win32.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Satu instans: aktifkan jendela yang sudah terbuka.
        if let Ok(prev) = FindWindowW(CLASS, PCWSTR::null()) {
            if !prev.0.is_null() {
                let _ = ShowWindow(prev, SW_RESTORE);
                let _ = SetForegroundWindow(prev);
                return 0;
            }
        }
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(d2d) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) else { return 1 };
        let Ok(dw) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return 1 };
        let Ok(fonts) = make_fonts(&dw) else { return 1 };
        let h = match CreateWindowExW(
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
        ) {
            Ok(h) => h,
            Err(_) => return 1,
        };
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let store = Store::new();
        let dark = want_dark(&store);
        let pages = model::pages();
        let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
        let page = want.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(&id))).unwrap_or(0);
        apply_frame(h, dark);
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                h,
                store,
                pages,
                page,
                scroll: 0.0,
                focus: None,
                kb_focus: false,
                hot: None,
                status: String::new(),
                shell_ok: shell_running(),
                dark,
                scale,
                pal: palette(dark),
                d2d,
                dw,
                rt: None,
                br: None,
                fonts,
                hits: RefCell::new(Vec::new()),
            })
        });
        // Ukuran awal 1040x720 DIP, di tengah area kerja.
        let (ww, wh) = ((1040.0 * scale) as i32, (720.0 * scale) as i32);
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
        let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
        0
    }
}
