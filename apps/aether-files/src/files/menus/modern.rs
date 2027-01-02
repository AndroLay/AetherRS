//! The menu of our own drawing, with a row of buttons and one level below.

use aether_core::contrast;
use aether_core::uia::{Item, Role};
use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, MONITORINFO,
    PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR};

use aether_core::canvas::{Canvas, Color, Font, Rect};
use crate::files::archive;
use crate::wide::{pcw, to_wide_z};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModAction {
    None,
    Cut,
    Copy,
    Paste,
    Rename,
    BatchRename,
    Delete,
    Open,
    OpenWith,
    OpenWithApp(usize),
    QuickLook,
    TagFile,
    /// The ways to compress, in a small menu of their own.
    Compress,
    CompressAs(archive::Kind),
    Extract,
    ExtractTo,
    /// Open a disk image as a drive.
    Mount,
    /// Take the note "from the internet" off.
    Unblock,
    OpenNewTab,
    OpenTerminal,
    CopyPath,
    CopyPathMore,
    CopyPathAs(crate::files::commands::CopyPathKind),
    CheckLocks,
    Checksum,
    FolderSize,
    Properties,
    NewFolder,
    NewTextFile,
    Refresh,
    TogglePreview,
    ShowMore,
}

#[derive(Clone)]
pub(crate) struct ModRow {
    pub(crate) action: ModAction,
    pub(crate) glyph: &'static str,
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
    pub(crate) sep: bool,
    pub(crate) has_submenu: bool,
}

pub(crate) struct SubMenuItem {
    pub(crate) label: String,
    pub(crate) icon: Option<HICON>,
    pub(crate) action: ModAction,
    pub(crate) sep: bool,
}

#[derive(Clone)]
pub(crate) struct QuickBtn {
    pub(crate) action: ModAction,
    pub(crate) glyph: &'static str,
    pub(crate) label: &'static str,
}

struct ModMenuState {
    dark: bool,
    scale: f32,
    w_dip: f32,
    h_dip: f32,
    wa: RECT,
    hwnd: HWND,
    quick: Vec<QuickBtn>,
    rows: Vec<ModRow>,
    hov_q: i32,
    hov_r: i32,
    chosen: ModAction,
    done: bool,
    tracking: bool,
    cv: Option<Canvas>,
    // Cascading side flyout (e.g. "Open with >")
    sub_items: Vec<SubMenuItem>,
    sub_hwnd: HWND,
    sub_w_dip: f32,
    sub_h_dip: f32,
    sub_hov: i32,
    sub_tracking: bool,
    sub_parent_row: i32,
    sub_cv: Option<Canvas>,
}

thread_local! {
    static MOD_MENU: RefCell<Option<ModMenuState>> = const { RefCell::new(None) };
}

const MOD_CLS: &str = "AetherRSFilesCtxMenu";
const MOD_SUB_CLS: &str = "AetherRSFilesCtxSub";
const SUB_OPEN_TIMER: usize = 1;
const SUB_CLOSE_TIMER: usize = 2;

fn ensure_mod_class() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let cls = to_wide_z(MOD_CLS);
        let hinst: windows::Win32::Foundation::HINSTANCE =
            unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into() };
        let cur = unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(mod_menu_proc),
            hInstance: hinst,
            hCursor: cur,
            lpszClassName: pcw(&cls),
            ..Default::default()
        };
        let sub_cls = to_wide_z(MOD_SUB_CLS);
        let swc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(mod_sub_proc),
            hInstance: hinst,
            hCursor: cur,
            lpszClassName: pcw(&sub_cls),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassExW(&wc);
            let _ = RegisterClassExW(&swc);
        }
    });
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn draw_mod_icon(c: &Canvas, action: ModAction, glyph: &str, f_ic: &Font, cx: f32, cy: f32, dark: bool, acc: Color, text: Color) {
    let blue = if dark { c_rgba(96, 205, 255, 1.0) } else { c_rgba(0, 103, 192, 1.0) };
    let purple = if dark { c_rgba(197, 138, 249, 1.0) } else { c_rgba(124, 58, 237, 1.0) };
    let teal = if dark { c_rgba(78, 212, 196, 1.0) } else { c_rgba(15, 118, 110, 1.0) };
    match action {
        ModAction::NewFolder => {
            // A yellow folder (matching desktop/menu.rs)
            let hw = 8.0;
            let hh = 6.5;
            c.fill(Rect { left: cx - hw, top: cy - hh, right: cx - 1.0, bottom: cy - hh + 3.5 }, 1.8, c_rgba(226, 165, 36, 1.0));
            c.fill(Rect { left: cx - hw, top: cy - hh + 2.0, right: cx + hw, bottom: cy + hh }, 2.5, c_rgba(248, 200, 68, 1.0));
            c.fill(Rect { left: cx - hw + 1.0, top: cy - hh + 3.2, right: cx + hw - 1.0, bottom: cy - hh + 4.4 }, 0.6, c_rgba(255, 232, 148, 0.85));
        }
        ModAction::OpenTerminal => {
            // A small terminal (matching desktop/menu.rs)
            let hw = 8.5;
            let hh = 7.0;
            let r = Rect { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh };
            c.fill(r, 3.0, c_rgba(28, 30, 36, 1.0));
            c.stroke(r, 3.0, c_rgba(255, 255, 255, 0.22), 1.0);
            let f_sm = Font::new("Segoe Fluent Icons", 9.5, 400, true, c.scale);
            c.text("\u{E756}", &f_sm, Rect { left: r.left, top: r.top + 0.5, right: r.right, bottom: r.bottom }, c_rgba(242, 246, 255, 1.0));
        }
        _ => {
            let col = match action {
                ModAction::Open | ModAction::OpenNewTab | ModAction::NewTextFile => blue,
                ModAction::OpenWith | ModAction::TogglePreview => acc,
                ModAction::Properties | ModAction::CheckLocks | ModAction::Checksum | ModAction::FolderSize => purple,
                ModAction::CopyPath | ModAction::CopyPathMore | ModAction::CopyPathAs(_) => teal,
                _ => text,
            };
            c.text(glyph, f_ic, Rect { left: cx - 12.0, top: cy - 12.0, right: cx + 12.0, bottom: cy + 12.0 }, col);
        }
    }
}

impl ModMenuState {
    pub(crate) fn row_y0(&self) -> f32 {
        if self.quick.is_empty() { 6.0 } else { 58.0 }
    }

    pub(crate) fn hit_test(&self, xd: f32, yd: f32) -> (i32, i32) {
        if !self.quick.is_empty() && yd >= 6.0 && yd <= 48.0 {
            let n = self.quick.len() as f32;
            let pad = 7.0;
            let bw = (self.w_dip - pad * 2.0) / n;
            let idx = ((xd - pad) / bw).floor() as i32;
            if idx >= 0 && (idx as usize) < self.quick.len() {
                return (idx, -1);
            }
        }
        let mut y = self.row_y0();
        for (i, r) in self.rows.iter().enumerate() {
            let rh = if r.sep { 9.0 } else { 34.0 };
            if !r.sep && yd >= y && yd < y + rh && xd >= 5.0 && xd <= self.w_dip - 5.0 {
                return (-1, i as i32);
            }
            y += rh;
        }
        (-1, -1)
    }

    pub(crate) fn move_hover(&mut self, dir: i32) {
        let valid: Vec<i32> = self.rows.iter().enumerate().filter(|(_, r)| !r.sep).map(|(i, _)| i as i32).collect();
        if valid.is_empty() {
            return;
        }
        self.hov_q = -1;
        let cur_pos = valid.iter().position(|&v| v == self.hov_r);
        let next = match cur_pos {
            Some(p) if dir > 0 => (p + 1) % valid.len(),
            Some(p) => (p + valid.len() - 1) % valid.len(),
            None if dir > 0 => 0,
            None => valid.len() - 1,
        };
        self.hov_r = valid[next];
    }

    pub(crate) fn paint(&mut self, hdc: windows::Win32::Graphics::Gdi::HDC) {
        let pw = (self.w_dip * self.scale).round() as i32;
        let ph = (self.h_dip * self.scale).round() as i32;
        if pw <= 0 || ph <= 0 {
            return;
        }
        let row_y0 = self.row_y0();
        let rebuild = match self.cv.as_ref() {
            Some(cv) => cv.w != pw || cv.h != ph || (cv.scale - self.scale).abs() > 0.001,
            None => true,
        };
        if rebuild {
            self.cv = Canvas::new(pw, ph, self.scale);
        }
        let Some(c) = self.cv.as_ref() else { return };
        c.set_mica(true);
        c.set_clip(None);
        c.clear_transparent();

        let (ar, ag, ab) = crate::app_frame::adaptive_accent(self.dark);
        let acc = c_rgba(ar, ag, ab, 1.0);
        let (veil, hov, text, sub, sep_c, sheen, del_col) = if self.dark {
            (
                crate::files::chrome::surface(true, 0.05),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(246, 248, 252, 0.98),
                c_rgba(166, 174, 192, 0.90),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(255, 255, 255, 0.12),
                c_rgba(248, 113, 113, 1.0),
            )
        } else {
            (
                crate::files::chrome::surface(false, 0.09),
                c_rgba(15, 23, 42, 0.065),
                c_rgba(20, 24, 34, 0.97),
                c_rgba(95, 104, 122, 0.92),
                c_rgba(15, 23, 42, 0.09),
                c_rgba(255, 255, 255, 0.86),
                c_rgba(220, 38, 38, 1.0),
            )
        };
        let full = Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: self.h_dip };
        c.fill(full, 0.0, veil);
        // Ultra-subtle adaptive wallpaper accent tint + 1px top specular highlight (matching desktop/menu.rs)
        c.fill(full, 0.0, Color { r: acc.r, g: acc.g, b: acc.b, a: if self.dark { 0.035 } else { 0.024 } });
        c.fill(Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: 1.0 }, 0.0, sheen);

        let f_ic = Font::new("Segoe Fluent Icons", 14.5, 400, true, self.scale);
        let f_txt = Font::new("Segoe UI Variable Text", 13.0, 400, false, self.scale);
        let f_sc = Font::new("Segoe UI Variable Text", 11.0, 400, false, self.scale);
        let f_q = Font::new("Segoe UI Variable Text", 10.0, 400, true, self.scale);

        if !self.quick.is_empty() {
            let n = self.quick.len() as f32;
            let pad = 7.0;
            let gap = 3.0;
            let bw = (self.w_dip - pad * 2.0 - gap * (n - 1.0)) / n;
            for (i, q) in self.quick.iter().enumerate() {
                let x0 = pad + i as f32 * (bw + gap);
                let r = Rect { left: x0, top: 6.0, right: x0 + bw, bottom: 48.0 };
                let is_hot = self.hov_q == i as i32;
                let is_del = q.action == ModAction::Delete;
                if is_hot {
                    let hbg = if is_del {
                        c_rgba(239, 68, 68, if self.dark { 0.22 } else { 0.14 })
                    } else {
                        hov
                    };
                    c.fill(r, 7.0, hbg);
                }
                let ic_col = if is_hot && is_del { del_col } else { text };
                let lb_col = if is_hot && is_del { del_col } else { sub };
                c.text(q.glyph, &f_ic, Rect { left: r.left, top: r.top + 3.0, right: r.right, bottom: r.top + 24.0 }, ic_col);
                c.text(q.label, &f_q, Rect { left: r.left, top: r.top + 24.0, right: r.right, bottom: r.bottom - 2.0 }, lb_col);
            }
            c.fill(Rect { left: 10.0, top: 53.0, right: self.w_dip - 10.0, bottom: 54.0 }, 0.0, sep_c);
        }

        let mut y = row_y0;
        for (i, r) in self.rows.iter().enumerate() {
            if r.sep {
                c.fill(Rect { left: 12.0, top: y + 4.0, right: self.w_dip - 12.0, bottom: y + 5.0 }, 0.0, sep_c);
                y += 9.0;
                continue;
            }
            let rr = Rect { left: 5.0, top: y + 1.0, right: self.w_dip - 5.0, bottom: y + 33.0 };
            if self.hov_r == i as i32 {
                c.fill(rr, 6.0, hov);
                // Fluent 2 left accent focus pill indicator (3x14 DIP, matching desktop/menu.rs)
                let py = y + (34.0 - 14.0) * 0.5;
                c.fill(Rect { left: 7.0, top: py, right: 10.0, bottom: py + 14.0 }, 1.5, Color { a: 0.94, ..acc });
            }
            draw_mod_icon(c, r.action, r.glyph, &f_ic, 24.0, y + 17.0, self.dark, acc, text);
            let right_lim = if r.has_submenu {
                self.w_dip - 30.0
            } else if r.shortcut.is_empty() {
                self.w_dip - 14.0
            } else {
                self.w_dip - 78.0
            };
            c.text(r.label, &f_txt, Rect { left: 43.0, top: rr.top, right: right_lim, bottom: rr.bottom }, text);
            if r.has_submenu {
                let f_chev = Font::new("Segoe Fluent Icons", 10.5, 400, true, self.scale);
                c.text("\u{E76C}", &f_chev, Rect { left: self.w_dip - 28.0, top: rr.top, right: self.w_dip - 10.0, bottom: rr.bottom }, sub);
            } else if !r.shortcut.is_empty() {
                c.text(r.shortcut, &f_sc, Rect { left: self.w_dip - 76.0, top: rr.top, right: self.w_dip - 14.0, bottom: rr.bottom }, sub);
            }
            y += 34.0;
        }
        c.blit_items(hdc, 0.0, || self.places());
    }

    /// The icons in the top row and the lines below them, for screen readers and the Tab key.
    fn places(&self) -> Vec<Item> {
        let n = self.quick.len() as f32;
        let bw = (self.w_dip - 14.0 - 3.0 * (n - 1.0)) / n.max(1.0);
        let quick = self.quick.iter().enumerate().map(|(i, q)| {
            let x0 = 7.0 + i as f32 * (bw + 3.0);
            (1 + i as i32, [x0, 6.0, x0 + bw, 48.0], q.label, self.hov_q == i as i32)
        });
        let rows = self.rows.iter().enumerate().filter(|(_, r)| !r.sep).map(|(i, r)| {
            let y = self.row_top_dip(i);
            (100 + i as i32, [5.0, y + 1.0, self.w_dip - 5.0, y + 33.0], r.label, self.hov_r == i as i32)
        });
        quick.chain(rows).map(|(id, at, name, focused)| Item { focused, ..Item::new(id, Role::Button, at).named(name) }).collect()
    }

    pub(crate) fn row_top_dip(&self, idx: usize) -> f32 {
        let mut y = self.row_y0();
        for (i, r) in self.rows.iter().enumerate() {
            if i == idx {
                return y;
            }
            y += if r.sep { 9.0 } else { 34.0 };
        }
        y
    }

    pub(crate) fn sub_hit_test(&self, xd: f32, yd: f32) -> i32 {
        let mut y = 6.0f32;
        for (i, it) in self.sub_items.iter().enumerate() {
            let rh = if it.sep { 9.0 } else { 34.0 };
            if !it.sep && yd >= y && yd < y + rh && xd >= 5.0 && xd <= self.sub_w_dip - 5.0 {
                return i as i32;
            }
            y += rh;
        }
        -1
    }

    pub(crate) fn paint_sub(&mut self, hdc: windows::Win32::Graphics::Gdi::HDC) {
        let pw = (self.sub_w_dip * self.scale).round() as i32;
        let ph = (self.sub_h_dip * self.scale).round() as i32;
        if pw <= 0 || ph <= 0 {
            return;
        }
        let rebuild = match self.sub_cv.as_ref() {
            Some(cv) => cv.w != pw || cv.h != ph || (cv.scale - self.scale).abs() > 0.001,
            None => true,
        };
        if rebuild {
            self.sub_cv = Canvas::new(pw, ph, self.scale);
        }
        let Some(c) = self.sub_cv.as_ref() else { return };
        c.set_mica(true);
        c.set_clip(None);
        c.clear_transparent();

        let (ar, ag, ab) = crate::app_frame::adaptive_accent(self.dark);
        let acc = c_rgba(ar, ag, ab, 1.0);
        let (veil, hov, text, sep_c, sheen) = if self.dark {
            (
                crate::files::chrome::surface(true, 0.05),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(246, 248, 252, 0.98),
                c_rgba(255, 255, 255, 0.09),
                c_rgba(255, 255, 255, 0.12),
            )
        } else {
            (
                crate::files::chrome::surface(false, 0.09),
                c_rgba(15, 23, 42, 0.065),
                c_rgba(20, 24, 34, 0.97),
                c_rgba(15, 23, 42, 0.09),
                c_rgba(255, 255, 255, 0.86),
            )
        };
        let full = Rect { left: 0.0, top: 0.0, right: self.sub_w_dip, bottom: self.sub_h_dip };
        c.fill(full, 0.0, veil);
        c.fill(full, 0.0, Color { r: acc.r, g: acc.g, b: acc.b, a: if self.dark { 0.035 } else { 0.024 } });
        c.fill(Rect { left: 0.0, top: 0.0, right: self.sub_w_dip, bottom: 1.0 }, 0.0, sheen);

        let f_ic = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);
        let f_txt = Font::new("Segoe UI Variable Text", 13.0, 400, false, self.scale);

        let mut y = 6.0f32;
        for (i, it) in self.sub_items.iter().enumerate() {
            if it.sep {
                c.fill(Rect { left: 12.0, top: y + 4.0, right: self.sub_w_dip - 12.0, bottom: y + 5.0 }, 0.0, sep_c);
                y += 9.0;
                continue;
            }
            let rr = Rect { left: 5.0, top: y + 1.0, right: self.sub_w_dip - 5.0, bottom: y + 33.0 };
            if self.sub_hov == i as i32 {
                c.fill(rr, 6.0, hov);
                let py = y + (34.0 - 14.0) * 0.5;
                c.fill(Rect { left: 7.0, top: py, right: 10.0, bottom: py + 14.0 }, 1.5, Color { a: 0.94, ..acc });
            }
            if let Some(ic) = it.icon {
                c.icon(ic, 16.0, y + 9.0, 16.0);
            } else {
                let glyph = if it.action == ModAction::OpenWith { "\u{E7AC}" } else { "\u{E74C}" };
                c.text(glyph, &f_ic, Rect { left: 12.0, top: rr.top, right: 36.0, bottom: rr.bottom }, acc);
            }
            c.text(&it.label, &f_txt, Rect { left: 40.0, top: rr.top, right: self.sub_w_dip - 12.0, bottom: rr.bottom }, text);
            y += 34.0;
        }
        c.blit_items(hdc, 0.0, || {
            let mut y = 6.0;
            let mut all = Vec::new();
            for (i, it) in self.sub_items.iter().enumerate() {
                if !it.sep {
                    let at = [5.0, y + 1.0, self.sub_w_dip - 5.0, y + 33.0];
                    all.push(Item { focused: self.sub_hov == i as i32, ..Item::new(1 + i as i32, Role::Button, at) });
                }
                y += if it.sep { 9.0 } else { 34.0 };
            }
            all
        });
    }

    pub(crate) fn close_sub(&mut self) {
        if !self.sub_hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.sub_hwnd, SW_HIDE);
            }
        }
        self.sub_hov = -1;
        self.sub_parent_row = -1;
        self.sub_tracking = false;
    }

    pub(crate) fn open_sub_for_row(&mut self, row_idx: i32) {
        if self.sub_items.is_empty() || row_idx < 0 || (row_idx as usize) >= self.rows.len() {
            return;
        }
        if !self.rows[row_idx as usize].has_submenu {
            return;
        }
        let mut prc = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut prc) }.is_err() {
            return;
        }
        let pw = (self.sub_w_dip * self.scale).round() as i32;
        let ph = (self.sub_h_dip * self.scale).round() as i32;
        let row_y = (self.row_top_dip(row_idx as usize) * self.scale).round() as i32;
        let mut sx = prc.right - (4.0 * self.scale).round() as i32;
        if sx + pw > self.wa.right - 6 {
            sx = (prc.left - pw + (4.0 * self.scale).round() as i32).max(self.wa.left + 6);
        }
        let mut sy = prc.top + row_y - (6.0 * self.scale).round() as i32;
        if sy + ph > self.wa.bottom - 6 {
            sy = (self.wa.bottom - 6 - ph).max(self.wa.top + 6);
        }
        if sy < self.wa.top + 6 {
            sy = self.wa.top + 6;
        }

        if self.sub_hwnd.0.is_null() {
            let cls = to_wide_z(MOD_SUB_CLS);
            if let Ok(sh) = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    pcw(&cls),
                    PCWSTR::null(),
                    WS_POPUP,
                    sx,
                    sy,
                    pw,
                    ph,
                    Some(self.hwnd),
                    None,
                    Some(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into()),
                    None,
                )
            } {
                unsafe {
                    let d = BOOL(self.dark as i32);
                    let corner = DWMWCP_ROUND;
                    let backdrop: i32 = 1;
                    let bcol = contrast::bgr(if self.dark { 0x0046_423E } else { 0x00D6_D2CE }, |c| c.ink);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
                    let _ = DwmSetWindowAttribute(sh, DWMWA_BORDER_COLOR, &bcol as *const u32 as _, 4);
                    let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                    let _ = DwmExtendFrameIntoClientArea(sh, &m);
                }
                self.sub_hwnd = sh;
            }
        }
        if !self.sub_hwnd.0.is_null() {
            self.sub_parent_row = row_idx;
            self.sub_hov = -1;
            unsafe {
                let _ = SetWindowPos(
                    self.sub_hwnd,
                    Some(HWND_TOPMOST),
                    sx,
                    sy,
                    pw,
                    ph,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(self.sub_hwnd), None, false);
            }
        }
    }

    pub(crate) fn sub_visible(&self) -> bool {
        !self.sub_hwnd.0.is_null() && unsafe { IsWindowVisible(self.sub_hwnd) }.as_bool()
    }
}

unsafe extern "system" fn mod_sub_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "menus::modern::mod_sub_proc",
        || unsafe { mod_sub_proc_inner(h, m, wp, lp) },
        || unsafe { DefWindowProcW(h, m, wp, lp) },
    )
}

unsafe fn mod_sub_proc_inner(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint_sub(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut changed = false;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let _ = KillTimer(Some(st.hwnd), SUB_CLOSE_TIMER);
                    if !st.sub_tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        st.sub_tracking = true;
                    }
                    // Keep the parent "Open with" row highlighted while cursor is inside its flyout.
                    if st.sub_parent_row >= 0 && st.hov_r != st.sub_parent_row {
                        st.hov_r = st.sub_parent_row;
                        let _ = InvalidateRect(Some(st.hwnd), None, false);
                    }
                    let nh = st.sub_hit_test(x / st.scale, y / st.scale);
                    if nh != st.sub_hov {
                        st.sub_hov = nh;
                        changed = true;
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.sub_tracking = false;
                    st.sub_hov = -1;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let hit = st.sub_hit_test(x / st.scale, y / st.scale);
                    if hit >= 0 && (hit as usize) < st.sub_items.len() {
                        st.chosen = st.sub_items[hit as usize].action;
                        st.done = true;
                    }
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

unsafe extern "system" fn mod_menu_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "menus::modern::mod_menu_proc",
        || unsafe { mod_menu_proc_inner(h, m, wp, lp) },
        || unsafe { DefWindowProcW(h, m, wp, lp) },
    )
}

unsafe fn mod_menu_proc_inner(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_TIMER => {
            let id = wp.0;
            let _ = KillTimer(Some(h), id);
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if id == SUB_OPEN_TIMER {
                        if st.hov_r >= 0 && st.rows.get(st.hov_r as usize).is_some_and(|r| r.has_submenu) {
                            st.open_sub_for_row(st.hov_r);
                        }
                    } else if id == SUB_CLOSE_TIMER {
                        if !st.sub_tracking && !(st.hov_r >= 0 && st.rows.get(st.hov_r as usize).is_some_and(|r| r.has_submenu)) {
                            st.close_sub();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) == WA_INACTIVE as usize {
                let other = HWND(lp.0 as *mut c_void);
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if other != st.sub_hwnd && other != st.hwnd {
                            st.done = true;
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP};
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() {
                            st.close_sub();
                        } else {
                            st.done = true;
                        }
                    }
                });
            } else if vk == VK_RIGHT.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.hov_r >= 0 && st.rows.get(st.hov_r as usize).is_some_and(|r| r.has_submenu) {
                            st.open_sub_for_row(st.hov_r);
                            if !st.sub_items.is_empty() {
                                st.sub_hov = 0;
                                let _ = InvalidateRect(Some(st.sub_hwnd), None, false);
                            }
                        }
                    }
                });
            } else if vk == VK_LEFT.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() {
                            st.close_sub();
                        }
                    }
                });
            } else if vk == VK_DOWN.0 || vk == VK_UP.0 {
                let dir = if vk == VK_DOWN.0 { 1 } else { -1 };
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() && st.sub_hov >= 0 {
                            let valid: Vec<i32> = st.sub_items.iter().enumerate().filter(|(_, r)| !r.sep).map(|(i, _)| i as i32).collect();
                            if !valid.is_empty() {
                                let cur = valid.iter().position(|&v| v == st.sub_hov);
                                let next = match cur {
                                    Some(p) if dir > 0 => (p + 1) % valid.len(),
                                    Some(p) => (p + valid.len() - 1) % valid.len(),
                                    None => 0,
                                };
                                st.sub_hov = valid[next];
                                let _ = InvalidateRect(Some(st.sub_hwnd), None, false);
                            }
                        } else {
                            st.move_hover(dir);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
            } else if vk == VK_RETURN.0 {
                MOD_MENU.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.sub_visible() && st.sub_hov >= 0 && (st.sub_hov as usize) < st.sub_items.len() {
                            st.chosen = st.sub_items[st.sub_hov as usize].action;
                            st.done = true;
                        } else if st.hov_r >= 0 {
                            st.chosen = st.rows[st.hov_r as usize].action;
                            st.done = true;
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut changed = false;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        st.tracking = true;
                    }
                    let (hq, hr) = st.hit_test(x / st.scale, y / st.scale);
                    if hq != st.hov_q || hr != st.hov_r {
                        st.hov_q = hq;
                        st.hov_r = hr;
                        changed = true;
                        let on_sub_row = hr >= 0 && st.rows.get(hr as usize).is_some_and(|r| r.has_submenu);
                        if on_sub_row {
                            let _ = KillTimer(Some(h), SUB_CLOSE_TIMER);
                            if !st.sub_visible() {
                                SetTimer(Some(h), SUB_OPEN_TIMER, 110, None);
                            }
                        } else {
                            let _ = KillTimer(Some(h), SUB_OPEN_TIMER);
                            if st.sub_visible() {
                                SetTimer(Some(h), SUB_CLOSE_TIMER, 110, None);
                            }
                        }
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    let _ = KillTimer(Some(h), SUB_OPEN_TIMER);
                    // Preserve hover highlight on the parent row while the side flyout is open.
                    if st.sub_visible() && st.sub_parent_row >= 0 {
                        st.hov_q = -1;
                        st.hov_r = st.sub_parent_row;
                    } else {
                        st.hov_q = -1;
                        st.hov_r = -1;
                    }
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            MOD_MENU.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let (hq, hr) = st.hit_test(x / st.scale, y / st.scale);
                    if hq >= 0 {
                        st.chosen = st.quick[hq as usize].action;
                    } else if hr >= 0 {
                        st.chosen = st.rows[hr as usize].action;
                    }
                    st.done = true;
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

pub(crate) fn run_modern_popup(owner: HWND, pt: POINT, dark: bool, quick: Vec<QuickBtn>, rows: Vec<ModRow>) -> ModAction {
    run_modern_popup_with_sub(owner, pt, dark, quick, rows, Vec::new())
}

pub(crate) fn run_modern_popup_with_sub(
    owner: HWND,
    pt: POINT,
    dark: bool,
    quick: Vec<QuickBtn>,
    rows: Vec<ModRow>,
    sub_items: Vec<SubMenuItem>,
) -> ModAction {
    ensure_mod_class();
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as f32;
    let scale = dpi / 96.0;
    let w_dip = 272.0f32;
    let body_h: f32 = rows.iter().map(|r| if r.sep { 9.0 } else { 34.0 }).sum();
    let h_dip = (if quick.is_empty() { 6.0 } else { 58.0 }) + body_h + 6.0;
    let pw = (w_dip * scale).round() as i32;
    let ph = (h_dip * scale).round() as i32;

    let sub_w_dip = 248.0f32;
    let sub_body_h: f32 = sub_items.iter().map(|r| if r.sep { 9.0 } else { 34.0 }).sum();
    let sub_h_dip = (sub_body_h + 12.0).max(46.0);

    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let wa = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
    };
    let mut x = pt.x;
    let mut y = pt.y;
    if x + pw > wa.right - 6 {
        x = (pt.x - pw).max(wa.left + 6);
    }
    if y + ph > wa.bottom - 6 {
        y = (pt.y - ph).max(wa.top + 6);
    }

    MOD_MENU.with(|c| {
        *c.borrow_mut() = Some(ModMenuState {
            dark,
            scale,
            w_dip,
            h_dip,
            wa,
            hwnd: HWND::default(),
            quick,
            rows,
            hov_q: -1,
            hov_r: -1,
            chosen: ModAction::None,
            done: false,
            tracking: false,
            cv: None,
            sub_items,
            sub_hwnd: HWND::default(),
            sub_w_dip,
            sub_h_dip,
            sub_hov: -1,
            sub_tracking: false,
            sub_parent_row: -1,
            sub_cv: None,
        });
    });

    let cls = to_wide_z(MOD_CLS);
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            pcw(&cls),
            PCWSTR::null(),
            WS_POPUP,
            x,
            y,
            pw,
            ph,
            Some(owner),
            None,
            Some(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into()),
            None,
        )
    }) else {
        if let Some(st) = MOD_MENU.with(|c| c.borrow_mut().take()) {
            for it in st.sub_items {
                if let Some(ic) = it.icon {
                    let _ = unsafe { DestroyIcon(ic) };
                }
            }
        }
        return ModAction::None;
    };
    MOD_MENU.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            st.hwnd = hwnd;
        }
    });

    unsafe {
        let d = BOOL(dark as i32);
        let corner = DWMWCP_ROUND;
        // DWMSBT_NONE: an opaque, pixel-exact surface like the desktop menu. A translucent veil over
        // DWM acrylic made text and icons look soft (blurred content bled through every pixel).
        let backdrop: i32 = 1;
        let bcol = contrast::bgr(if dark { 0x0046_423E } else { 0x00D6_D2CE }, |c| c.ink);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &bcol as *const u32 as _, 4);
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    let mut msg = MSG::default();
    loop {
        let done = MOD_MENU.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.done).unwrap_or(true));
        if done {
            break;
        }
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let state_opt = MOD_MENU.with(|c| c.borrow_mut().take());
    let mut chosen = ModAction::None;
    if let Some(st) = state_opt {
        chosen = st.chosen;
        if !st.sub_hwnd.0.is_null() {
            let _ = unsafe { DestroyWindow(st.sub_hwnd) };
        }
        for it in st.sub_items {
            if let Some(ic) = it.icon {
                let _ = unsafe { DestroyIcon(ic) };
            }
        }
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), SUB_OPEN_TIMER);
        let _ = KillTimer(Some(hwnd), SUB_CLOSE_TIMER);
        let _ = DestroyWindow(hwnd);
    }
    chosen
}
