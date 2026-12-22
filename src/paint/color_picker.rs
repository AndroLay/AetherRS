//! Fluent Win11 HSV / RGB Color Picker popup for `aetherpaint.exe`.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetCapture, ReleaseCapture, SetCapture, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::wide::{pcw, to_wide_z};

const CLS: &str = "AetherRSPaintColorDlg";

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    (
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn rgb_to_hsv(col: u32) -> (f32, f32, f32) {
    let r = ((col >> 16) & 0xFF) as f32 / 255.0;
    let g = ((col >> 8) & 0xFF) as f32 / 255.0;
    let b = (col & 0xFF) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-5 {
        0.0
    } else if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / d) % 6.0)
    } else if (max - g).abs() < 1e-5 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let h = if h < 0.0 { h + 360.0 } else { h };
    let s = if max < 1e-5 { 0.0 } else { d / max };
    (h, s, max)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    Sv,
    Hue,
}

struct PickerState {
    dark: bool,
    scale: f32,
    h_deg: f32,
    s: f32,
    v: f32,
    drag: DragMode,
    done: bool,
    accepted: bool,
    sv_px: Vec<u32>,
    sv_hue_cached: f32,
    hue_px: Vec<u32>,
}

thread_local! {
    static PICKER: RefCell<Option<PickerState>> = const { RefCell::new(None) };
}

const W_DIP: f32 = 330.0;
const H_DIP: f32 = 304.0;
const SV_RECT: Rect = Rect { left: 16.0, top: 44.0, right: 236.0, bottom: 224.0 };
const HUE_RECT: Rect = Rect { left: 248.0, top: 44.0, right: 274.0, bottom: 224.0 };
const OK_RECT: Rect = Rect { left: 162.0, top: 254.0, right: 234.0, bottom: 286.0 };
const CANCEL_RECT: Rect = Rect { left: 242.0, top: 254.0, right: 314.0, bottom: 286.0 };

impl PickerState {
    fn rebuild_sv(&mut self) {
        if (self.sv_hue_cached - self.h_deg).abs() < 0.1 && !self.sv_px.is_empty() {
            return;
        }
        self.sv_hue_cached = self.h_deg;
        let sw = 180;
        let sh = 150;
        self.sv_px.resize((sw * sh) as usize, 0);
        for y in 0..sh {
            let v = 1.0 - (y as f32 / (sh - 1) as f32);
            for x in 0..sw {
                let s = x as f32 / (sw - 1) as f32;
                let (r, g, b) = hsv_to_rgb(self.h_deg, s, v);
                self.sv_px[(y * sw + x) as usize] = 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            }
        }
    }

    fn current_u32(&self) -> u32 {
        let (r, g, b) = hsv_to_rgb(self.h_deg, self.s, self.v);
        0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    }

    fn paint(&mut self, hdc: HDC) {
        self.rebuild_sv();
        let pw = (W_DIP * self.scale).round() as i32;
        let ph = (H_DIP * self.scale).round() as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            c.set_mica(true);
            c.clear_transparent();
            let bg = if self.dark { rgba(32, 34, 40, 0.94) } else { rgba(248, 249, 252, 0.96) };
            let text = if self.dark { rgba(244, 246, 250, 1.0) } else { rgba(22, 24, 30, 1.0) };
            let sub = if self.dark { rgba(170, 176, 190, 1.0) } else { rgba(96, 102, 114, 1.0) };
            let border = if self.dark { rgba(255, 255, 255, 0.12) } else { rgba(0, 0, 0, 0.12) };
            let (ar, ag, ab) = crate::app_frame::adaptive_accent(self.dark);
            let acc = rgba(ar, ag, ab, 1.0);

            c.fill(Rect { left: 0.0, top: 0.0, right: W_DIP, bottom: H_DIP }, 0.0, bg);
            let f_title = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
            let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
            let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
            c.text("Edit Colors", &f_title, Rect { left: 16.0, top: 12.0, right: 200.0, bottom: 34.0 }, text);

            c.image(&self.sv_px, 180, 150, SV_RECT, false, true);
            c.stroke(SV_RECT, 2.0, border, 1.0);

            c.image(&self.hue_px, 1, 180, HUE_RECT, false, true);
            c.stroke(HUE_RECT, 2.0, border, 1.0);

            // Crosshair in SV box
            let sx = SV_RECT.left + self.s * (SV_RECT.right - SV_RECT.left);
            let sy = SV_RECT.top + (1.0 - self.v) * (SV_RECT.bottom - SV_RECT.top);
            c.circle(sx, sy, 6.0, rgba(255, 255, 255, 0.95));
            c.circle(sx, sy, 4.0, rgba(0, 0, 0, 0.85));

            // Hue indicator
            let hy = HUE_RECT.top + (self.h_deg / 360.0) * (HUE_RECT.bottom - HUE_RECT.top);
            c.fill(Rect { left: HUE_RECT.left - 2.0, top: hy - 2.5, right: HUE_RECT.right + 2.0, bottom: hy + 2.5 }, 2.0, rgba(255, 255, 255, 0.95));

            // Preview tile & RGB/Hex labels
            let (r, g, b) = hsv_to_rgb(self.h_deg, self.s, self.v);
            let prev = Rect { left: 286.0, top: 44.0, right: 316.0, bottom: 100.0 };
            c.fill(prev, 6.0, rgba(r, g, b, 1.0));
            c.stroke(prev, 6.0, border, 1.0);
            c.text(&format!("#{r:02X}{g:02X}{b:02X}"), &f_sub, Rect { left: 16.0, top: 232.0, right: 140.0, bottom: 252.0 }, text);
            c.text(&format!("RGB: {r}, {g}, {b}"), &f_sub, Rect { left: 16.0, top: 256.0, right: 150.0, bottom: 278.0 }, sub);

            // Buttons
            c.fill(OK_RECT, 6.0, acc);
            c.text("OK", &f_btn, OK_RECT, rgba(255, 255, 255, 1.0));
            let cbg = if self.dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.06) };
            c.fill(CANCEL_RECT, 6.0, cbg);
            c.stroke(CANCEL_RECT, 6.0, border, 1.0);
            c.text("Cancel", &f_btn, CANCEL_RECT, text);

            c.blit(hdc);
        });
    }

    fn apply_pt(&mut self, dx: f32, dy: f32) {
        match self.drag {
            DragMode::Sv => {
                self.s = ((dx - SV_RECT.left) / (SV_RECT.right - SV_RECT.left)).clamp(0.0, 1.0);
                self.v = (1.0 - (dy - SV_RECT.top) / (SV_RECT.bottom - SV_RECT.top)).clamp(0.0, 1.0);
            }
            DragMode::Hue => {
                self.h_deg = (((dy - HUE_RECT.top) / (HUE_RECT.bottom - HUE_RECT.top)).clamp(0.0, 1.0)) * 359.9;
            }
            DragMode::None => {}
        }
    }
}

fn in_rect(r: Rect, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

unsafe extern "system" fn picker_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            PICKER.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        st.paint(hdc);
                    }
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut need_cap = false;
            PICKER.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        let (dx, dy) = (x / st.scale, y / st.scale);
                        if in_rect(SV_RECT, dx, dy) {
                            st.drag = DragMode::Sv;
                            st.apply_pt(dx, dy);
                            need_cap = true;
                        } else if in_rect(HUE_RECT, dx, dy) {
                            st.drag = DragMode::Hue;
                            st.apply_pt(dx, dy);
                            need_cap = true;
                        } else if in_rect(OK_RECT, dx, dy) {
                            st.accepted = true;
                            st.done = true;
                        } else if in_rect(CANCEL_RECT, dx, dy) {
                            st.done = true;
                        }
                    }
                }
            });
            if need_cap {
                let _ = SetCapture(h);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
            let changed = PICKER.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        if st.drag != DragMode::None {
                            let (dx, dy) = (x / st.scale, y / st.scale);
                            st.apply_pt(dx, dy);
                            return true;
                        }
                    }
                }
                false
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let mut rel = false;
            PICKER.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        if st.drag != DragMode::None {
                            st.drag = DragMode::None;
                            rel = msg == WM_LBUTTONUP;
                        }
                    }
                }
            });
            if rel && GetCapture() == h {
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 || vk == VK_RETURN.0 {
                PICKER.with(|c| {
                    if let Ok(mut b) = c.try_borrow_mut() {
                        if let Some(st) = b.as_mut() {
                            if vk == VK_RETURN.0 {
                                st.accepted = true;
                            }
                            st.done = true;
                        }
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            PICKER.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        st.done = true;
                    }
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub(crate) fn pick_color(owner: HWND, dark: bool, initial: u32) -> Option<u32> {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let cls = to_wide_z(CLS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(picker_proc),
            hInstance: unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into() },
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
            lpszClassName: pcw(&cls),
            ..Default::default()
        };
        unsafe { let _ = RegisterClassExW(&wc); }
    });

    let scale = unsafe { GetDpiForWindow(owner) }.max(96) as f32 / 96.0;
    let pw = (W_DIP * scale).round() as i32;
    let ph = (H_DIP * scale).round() as i32;
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mut orc = RECT::default();
    let _ = unsafe { GetWindowRect(owner, &mut orc) };
    let x = ((orc.left + orc.right - pw) / 2).max(12);
    let y = ((orc.top + orc.bottom - ph) / 2).max(12);

    let (h_deg, s, v) = rgb_to_hsv(initial);
    let mut hue_px = vec![0u32; 180];
    for i in 0..180 {
        let (r, g, b) = hsv_to_rgb((i as f32 / 180.0) * 360.0, 1.0, 1.0);
        hue_px[i] = 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    }

    PICKER.with(|c| {
        *c.borrow_mut() = Some(PickerState {
            dark,
            scale,
            h_deg,
            s,
            v,
            drag: DragMode::None,
            done: false,
            accepted: false,
            sv_px: Vec::new(),
            sv_hue_cached: -1.0,
            hue_px,
        });
    });

    let cls = to_wide_z(CLS);
    let title = to_wide_z("Edit Colors");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_DLGMODALFRAME,
            pcw(&cls),
            pcw(&title),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            pw + 16,
            ph + 38,
            Some(owner),
            None,
            Some(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into()),
            None,
        )
    }) else {
        PICKER.with(|c| *c.borrow_mut() = None);
        return None;
    };

    unsafe {
        let d = windows::core::BOOL(dark as i32);
        let corner = DWMWCP_ROUND;
        let backdrop = 2i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    let mut msg = MSG::default();
    loop {
        let done = PICKER.with(|c| c.borrow().as_ref().map(|s| s.done).unwrap_or(true));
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

    let out = PICKER.with(|c| {
        c.borrow_mut()
            .take()
            .and_then(|st| st.accepted.then(|| st.current_u32()))
    });
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
        let _ = SetForegroundWindow(owner);
    }
    out
}
