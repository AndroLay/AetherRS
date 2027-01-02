//! Night Light's own settings window: the switch, the strength, the hours, and the pause for design programs.

use aether_core::uia::{Item, Role};
use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, HDC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetSystemMetrics, IsIconic,
    IsWindow, LoadCursorW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE,
    WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
    WNDCLASSEXW, WS_CLIPCHILDREN, WS_POPUP,
};

use super::state::{strength_to_kelvin, Config};
use crate::app_frame::{adaptive_accent, apply_frame, want_dark};
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide_z};
use aether_core::canvas::{Canvas, Color, Font, Rect};

const DLG_CLASS: &str = "AetherRSNightLightDlg";

/// Copied out for drawing, so nothing is borrowed while a message can arrive.
#[derive(Clone, Copy)]
struct DlgState {
    hwnd: HWND,
    w: f32,
    h: f32,
    scale: f32,
    dark: bool,
    accent: Color,
    hover: i32, // 0 none, 1 close, 2 toggle, 3 slider, 4 sched toggle, 5 start-, 6 start+, 7 end-, 8 end+, 9 reset, 10 done
    dragging_slider: bool,
    tracking: bool,
}

static DLG: SyncCell<RefCell<Option<DlgState>>> = SyncCell::new(RefCell::new(None));

/// The only way to change the window's data. `f` calls nothing that can send a message, and nothing of `super`.
fn with<R>(f: impl FnOnce(&mut DlgState) -> R) -> Option<R> {
    DLG.borrow_mut().as_mut().map(f)
}

fn dlg() -> Option<DlgState> {
    *DLG.borrow()
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

pub fn refresh() {
    let h = dlg().map(|s| s.hwnd).unwrap_or_default();
    if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

impl DlgState {
    fn close_rc(&self) -> Rect { Rect { left: self.w - 40.0, top: 14.0, right: self.w - 14.0, bottom: 40.0 } }
    fn toggle_rc(&self) -> Rect { Rect { left: self.w - 72.0, top: 88.0, right: self.w - 28.0, bottom: 112.0 } }
    fn slider_rc(&self) -> Rect { Rect { left: 32.0, top: 184.0, right: self.w - 32.0, bottom: 208.0 } }
    fn sched_rc(&self) -> Rect { Rect { left: self.w - 72.0, top: 244.0, right: self.w - 28.0, bottom: 268.0 } }
    fn design_rc(&self, schedule: bool) -> Rect {
        let top = if schedule { 338.0 } else { 300.0 };
        Rect { left: self.w - 72.0, top, right: self.w - 28.0, bottom: top + 24.0 }
    }
    fn start_minus_rc(&self) -> Rect { Rect { left: 100.0, top: 282.0, right: 124.0, bottom: 306.0 } }
    fn start_plus_rc(&self) -> Rect { Rect { left: 178.0, top: 282.0, right: 202.0, bottom: 306.0 } }
    fn end_minus_rc(&self) -> Rect { Rect { left: self.w - 134.0, top: 282.0, right: self.w - 110.0, bottom: 306.0 } }
    fn end_plus_rc(&self) -> Rect { Rect { left: self.w - 56.0, top: 282.0, right: self.w - 32.0, bottom: 306.0 } }
    fn reset_rc(&self) -> Rect { Rect { left: 20.0, top: self.h - 52.0, right: 120.0, bottom: self.h - 18.0 } }
    fn done_rc(&self) -> Rect { Rect { left: self.w - 120.0, top: self.h - 52.0, right: self.w - 20.0, bottom: self.h - 18.0 } }

    fn hit(&self, x: f32, y: f32, schedule: bool) -> i32 {
        let inside = |r: Rect| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if inside(self.close_rc()) { return 1; }
        if inside(self.toggle_rc()) { return 2; }
        if inside(self.slider_rc()) { return 3; }
        if inside(self.sched_rc()) { return 4; }
        if inside(self.design_rc(schedule)) { return 11; }
        if schedule {
            if inside(self.start_minus_rc()) { return 5; }
            if inside(self.start_plus_rc()) { return 6; }
            if inside(self.end_minus_rc()) { return 7; }
            if inside(self.end_plus_rc()) { return 8; }
        }
        if inside(self.reset_rc()) { return 9; }
        if inside(self.done_rc()) { return 10; }
        0
    }

    fn slider_val_from_x(&self, x: f32) -> i32 {
        let r = self.slider_rc();
        let t = ((x - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
        (t * 100.0).round() as i32
    }

    fn paint(&self, hdc: HDC, cfg: Config, paused_app: Option<String>) {
        let pw = (self.w * self.scale).round() as i32;
        let ph = (self.h * self.scale).round() as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();

        let dark = self.dark;
        let bg = Color { a: 0.96, ..aether_core::canvas::tint(dark, 0.05) };
        let card = if dark { c_rgba(255, 255, 255, 0.05) } else { c_rgba(255, 255, 255, 0.88) };
        let btn_bg = if dark { c_rgba(255, 255, 255, 0.08) } else { c_rgba(15, 23, 42, 0.06) };
        let btn_hot = if dark { c_rgba(255, 255, 255, 0.14) } else { c_rgba(15, 23, 42, 0.11) };
        let border = if dark { c_rgba(255, 255, 255, 0.10) } else { c_rgba(15, 23, 42, 0.10) };
        let text = if dark { c_rgba(248, 250, 252, 1.0) } else { c_rgba(18, 22, 28, 1.0) };
        let sub = if dark { c_rgba(166, 174, 188, 1.0) } else { c_rgba(92, 102, 118, 1.0) };
        let acc = self.accent;
        let warm = c_rgba(245, 166, 66, 1.0);

        c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: self.h }, 0.0, bg);

        let f_title = Font::new("Segoe UI Variable Display", 17.5, 600, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_lbl = Font::new("Segoe UI Variable Text", 13.5, 600, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 15.0, 400, true, self.scale);
        let f_ico_lg = Font::new("Segoe Fluent Icons", 20.0, 400, true, self.scale);

        let kelvin = strength_to_kelvin(cfg.strength);

        // Header
        let badge = Rect { left: 20.0, top: 16.0, right: 56.0, bottom: 52.0 };
        c.fill(badge, 10.0, if cfg.enabled { c_rgba(245, 166, 66, 0.22) } else { card });
        c.stroke(badge, 10.0, if cfg.enabled { c_rgba(245, 166, 66, 0.55) } else { border }, 1.0);
        c.text("\u{E708}", &f_ico_lg, badge, if cfg.enabled { warm } else { sub });
        c.text("Night light", &f_title, Rect { left: 68.0, top: 15.0, right: self.w - 48.0, bottom: 38.0 }, text);
        c.text("Display warmer colors to help reduce eye strain", &f_sub, Rect { left: 68.0, top: 38.0, right: self.w - 48.0, bottom: 55.0 }, sub);

        let cr = self.close_rc();
        if self.hover == 1 {
            c.fill(cr, 6.0, btn_hot);
        }
        c.text("\u{E8BB}", &f_ico, cr, if self.hover == 1 { text } else { sub });

        // Card 1: On / Off Toggle
        let c1 = Rect { left: 20.0, top: 70.0, right: self.w - 20.0, bottom: 130.0 };
        c.fill(c1, 10.0, card);
        c.stroke(c1, 10.0, border, 1.0);
        c.text("Turn on now", &f_lbl, Rect { left: 34.0, top: 80.0, right: self.w - 90.0, bottom: 100.0 }, text);
        let st_txt = if let Some(app) = paused_app {
            format!("Paused for {app} (accurate colors)")
        } else if cfg.enabled {
            format!("Active \u{00B7} {}K warm tint (alters screen colors)", kelvin)
        } else {
            "Off \u{00B7} 6500K standard daylight".to_string()
        };
        c.text(&st_txt, &f_sub, Rect { left: 34.0, top: 101.0, right: self.w - 90.0, bottom: 120.0 }, sub);
        draw_switch(&c, self.toggle_rc(), cfg.enabled, warm, border, dark);

        // Card 2: Strength / Color Temperature Slider
        let c2 = Rect { left: 20.0, top: 142.0, right: self.w - 20.0, bottom: 222.0 };
        c.fill(c2, 10.0, card);
        c.stroke(c2, 10.0, border, 1.0);
        c.text("Strength", &f_lbl, Rect { left: 34.0, top: 152.0, right: 160.0, bottom: 174.0 }, text);
        let val_txt = format!("{}% \u{00B7} {}K", cfg.strength, kelvin);
        c.text(&val_txt, &f_sub, Rect { left: self.w - 140.0, top: 154.0, right: self.w - 32.0, bottom: 174.0 }, if cfg.enabled { warm } else { sub });

        let sr = self.slider_rc();
        let track_y = (sr.top + sr.bottom) * 0.5;
        let track = Rect { left: sr.left, top: track_y - 3.5, right: sr.right, bottom: track_y + 3.5 };
        c.fill(track, 3.5, if dark { c_rgba(255, 255, 255, 0.14) } else { c_rgba(15, 23, 42, 0.14) });
        let t = (cfg.strength as f32 / 100.0).clamp(0.0, 1.0);
        let thumb_x = sr.left + (sr.right - sr.left) * t;
        c.fill(Rect { left: sr.left, top: track.top, right: thumb_x.max(sr.left + 6.0), bottom: track.bottom }, 3.5, warm);
        let knob = Rect { left: thumb_x - 9.0, top: track_y - 9.0, right: thumb_x + 9.0, bottom: track_y + 9.0 };
        c.fill(knob, 9.0, c_rgba(255, 255, 255, 1.0));
        c.stroke(knob, 9.0, warm, 2.0);

        // Card 3: Schedule
        let c3 = Rect { left: 20.0, top: 234.0, right: self.w - 20.0, bottom: if cfg.schedule { 320.0 } else { 282.0 } };
        c.fill(c3, 10.0, card);
        c.stroke(c3, 10.0, border, 1.0);
        c.text("Schedule night light", &f_lbl, Rect { left: 34.0, top: 244.0, right: self.w - 90.0, bottom: 268.0 }, text);
        draw_switch(&c, self.sched_rc(), cfg.schedule, acc, border, dark);

        if cfg.schedule {
            c.text("Turn on", &f_sub, Rect { left: 34.0, top: 285.0, right: 96.0, bottom: 304.0 }, sub);
            draw_stepper(&c, self.start_minus_rc(), "-", self.hover == 5, btn_bg, btn_hot, text, &f_btn);
            let s_lbl = format!("{:02}:00", cfg.start_hour);
            c.text(&s_lbl, &f_btn, Rect { left: 126.0, top: 282.0, right: 176.0, bottom: 306.0 }, text);
            draw_stepper(&c, self.start_plus_rc(), "+", self.hover == 6, btn_bg, btn_hot, text, &f_btn);

            c.text("Off", &f_sub, Rect { left: self.w - 166.0, top: 285.0, right: self.w - 136.0, bottom: 304.0 }, sub);
            draw_stepper(&c, self.end_minus_rc(), "-", self.hover == 7, btn_bg, btn_hot, text, &f_btn);
            let e_lbl = format!("{:02}:00", cfg.end_hour);
            c.text(&e_lbl, &f_btn, Rect { left: self.w - 108.0, top: 282.0, right: self.w - 58.0, bottom: 306.0 }, text);
            draw_stepper(&c, self.end_plus_rc(), "+", self.hover == 8, btn_bg, btn_hot, text, &f_btn);
        }

        // Card 4: Color accuracy notice & auto-pause for design/print apps
        let c4_top = if cfg.schedule { 328.0 } else { 290.0 };
        let c4 = Rect { left: 20.0, top: c4_top, right: self.w - 20.0, bottom: c4_top + 52.0 };
        c.fill(c4, 10.0, card);
        c.stroke(c4, 10.0, border, 1.0);
        c.text("Pause for design & print apps", &f_lbl, Rect { left: 34.0, top: c4_top + 7.0, right: self.w - 86.0, bottom: c4_top + 26.0 }, text);
        c.text("Night light alters screen colors; auto-pause keeps print colors true", &f_sub, Rect { left: 34.0, top: c4_top + 27.0, right: self.w - 86.0, bottom: c4_top + 46.0 }, sub);
        draw_switch(&c, self.design_rc(cfg.schedule), cfg.pause_design, acc, border, dark);

        // Footer buttons
        let rr = self.reset_rc();
        c.fill(rr, 7.0, if self.hover == 9 { btn_hot } else { btn_bg });
        c.stroke(rr, 7.0, border, 1.0);
        c.text("Reset", &f_btn, rr, text);

        let dr = self.done_rc();
        c.fill(dr, 7.0, if self.hover == 10 { c_rgba((acc.r * 225.0) as u8, (acc.g * 225.0) as u8, (acc.b * 225.0) as u8, 1.0) } else { acc });
        c.text("Done", &f_btn, dr, c_rgba(255, 255, 255, 1.0));

        c.blit_items(hdc, 0.0, || self.places(&cfg));
    }

    /// What can be used now, for screen readers and the keyboard.
    fn places(&self, cfg: &Config) -> Vec<Item> {
        let one = |id, role, r: Rect, name: &str| Item::new(id, role, [r.left, r.top, r.right, r.bottom]).called(name);
        let mut all = vec![
            one(1, Role::Button, self.close_rc(), "Close"),
            one(2, Role::Switch(cfg.enabled), self.toggle_rc(), "Turn on now"),
            one(3, Role::Slider(f64::from(cfg.strength), 0.0, 100.0), self.slider_rc(), "Strength"),
            one(4, Role::Switch(cfg.schedule), self.sched_rc(), "Schedule night light"),
            one(11, Role::Switch(cfg.pause_design), self.design_rc(cfg.schedule), "Pause for design & print apps"),
            one(9, Role::Button, self.reset_rc(), "Reset"),
            one(10, Role::Button, self.done_rc(), "Done"),
        ];
        if cfg.schedule {
            all.extend([
                one(5, Role::Button, self.start_minus_rc(), "Turn on an hour earlier"),
                one(6, Role::Button, self.start_plus_rc(), "Turn on an hour later"),
                one(7, Role::Button, self.end_minus_rc(), "Turn off an hour earlier"),
                one(8, Role::Button, self.end_plus_rc(), "Turn off an hour later"),
            ]);
        }
        all
    }
}

fn draw_switch(c: &Canvas, r: Rect, on: bool, on_col: Color, border: Color, dark: bool) {
    let rad = (r.bottom - r.top) * 0.5;
    if on {
        c.fill(r, rad, on_col);
    } else {
        c.fill(r, rad, if dark { c_rgba(255, 255, 255, 0.12) } else { c_rgba(15, 23, 42, 0.12) });
        c.stroke(r, rad, border, 1.0);
    }
    let kd = (r.bottom - r.top) - 6.0;
    let kx = if on { r.right - kd - 3.0 } else { r.left + 3.0 };
    c.fill(Rect { left: kx, top: r.top + 3.0, right: kx + kd, bottom: r.top + 3.0 + kd }, kd * 0.5, c_rgba(255, 255, 255, 1.0));
}

fn draw_stepper(c: &Canvas, r: Rect, lbl: &str, hot: bool, bg: Color, bg_hot: Color, fg: Color, f: &Font) {
    c.fill(r, 5.0, if hot { bg_hot } else { bg });
    c.text(lbl, f, r, fg);
}

unsafe extern "system" fn dlg_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, rc.left, rc.top, (rc.right - rc.left).max(320), (rc.bottom - rc.top).max(300), SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let mut rc = RECT::default();
            let sized = GetClientRect(h, &mut rc).is_ok();
            with(|st| {
                st.scale = scale;
                if sized {
                    st.w = (rc.right - rc.left).max(320) as f32 / scale;
                    st.h = (rc.bottom - rc.top).max(300) as f32 / scale;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            if let Some(st) = dlg() {
                let (cfg, paused_app) = super::with(|s| (s.cfg, s.paused_for.clone()));
                st.paint(hdc, cfg, paused_app);
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let schedule = super::schedule().0;
            let (mut drag_val, mut changed, mut track) = (None, false, false);
            with(|st| {
                let (x, y) = (px / st.scale, py / st.scale);
                if st.dragging_slider {
                    drag_val = Some(st.slider_val_from_x(x));
                    changed = true;
                } else {
                    track = !st.tracking;
                    st.tracking = true;
                    let nh = st.hit(x, y, schedule);
                    if nh != st.hover {
                        st.hover = nh;
                        changed = true;
                    }
                }
            });
            if track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if let Some(v) = drag_val {
                super::set_strength(v, false);
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let was = with(|st| {
                st.tracking = false;
                std::mem::take(&mut st.hover)
            });
            if was.unwrap_or(0) != 0 {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if with(|st| std::mem::take(&mut st.dragging_slider)) == Some(true) {
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                super::save();
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let (on, start, end) = super::schedule();
            let (hit, slider_v) = with(|st| {
                let (x, y) = (px / st.scale, py / st.scale);
                let id = st.hit(x, y, on);
                if id != 3 {
                    return (id, None);
                }
                st.dragging_slider = true;
                (3, Some(st.slider_val_from_x(x)))
            })
            .unwrap_or((0, None));
            match hit {
                1 | 10 => {
                    let _ = DestroyWindow(h);
                    return LRESULT(0);
                }
                2 => super::set_enabled(!super::is_on()),
                3 => {
                    let _ = SetCapture(h);
                    if let Some(v) = slider_v {
                        super::set_strength(v, true);
                    }
                }
                4 => super::set_schedule(!on, start, end),
                5 => super::set_schedule(on, start - 1, end),
                6 => super::set_schedule(on, start + 1, end),
                7 => super::set_schedule(on, start, end - 1),
                8 => super::set_schedule(on, start, end + 1),
                9 => super::reset(),
                11 => super::flip_pause(),
                _ => {}
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wp.0 == 0x1B /* VK_ESCAPE */ {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            *DLG.borrow_mut() = None;
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Open (or focus) the window.
pub fn open() {
    if let Some(existing) = dlg().map(|s| s.hwnd) {
        if !existing.0.is_null() && unsafe { IsWindow(Some(existing)) }.as_bool() {
            unsafe {
                if IsIconic(existing).as_bool() {
                    let _ = ShowWindow(existing, SW_RESTORE);
                }
                let _ = SetForegroundWindow(existing);
                let _ = InvalidateRect(Some(existing), None, false);
            }
            return;
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(DLG_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(dlg_wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        }
    };

    let mut dx = 0u32;
    let mut dy = 0u32;
    let dpi = if unsafe {
        windows::Win32::UI::HiDpi::GetDpiForMonitor(
            mon,
            windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI,
            &mut dx,
            &mut dy,
        )
    }
    .is_ok()
        && dx >= 96
    {
        dx
    } else {
        unsafe { GetDpiForSystem() }.max(96)
    };
    let scale = dpi as f32 / 96.0;
    let w_dip = 440.0f32;
    let h_dip = 448.0f32;
    let ww = (work.right - work.left).max(320);
    let wh = (work.bottom - work.top).max(300);
    let pw = ((w_dip * scale).round() as i32).min(ww - 24);
    let ph = ((h_dip * scale).round() as i32).min(wh - 24);
    let x = work.left + (ww - pw) / 2;
    let y = work.top + (wh - ph) / 2;

    let title_w = to_wide_z("Night light settings");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            pw,
            ph,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let real_dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let real_scale = real_dpi as f32 / 96.0;
    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let pref = DWMWCP_ROUND;
    let border_col = COLORREF(if dark { 0x0046_4852 } else { 0x00D0_D4DC });
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_col as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
    let (ar, ag, ab) = adaptive_accent(dark);
    let accent = c_rgba(ar, ag, ab, 1.0);

    *DLG.borrow_mut() = Some(DlgState {
        hwnd,
        w: pw as f32 / real_scale,
        h: ph as f32 / real_scale,
        scale: real_scale,
        dark,
        accent,
        hover: 0,
        dragging_slider: false,
        tracking: false,
    });
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
