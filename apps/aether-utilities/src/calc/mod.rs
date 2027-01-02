//! AetherRS Calculator (`aethercalc.exe`).
//! Win11 Mica Calculator with Hamburger NavigationView drawer supporting:
//! Standard, Scientific, Graphing, Programmer, Date Calculation, and all 13 Windows Converters,
//! plus Copy/Paste (Ctrl+C/V + toolbar + context menu) and clickable inline-editable readout.

pub use aether_shell_core::calc::calc_engine as engine;
pub use aether_shell_core::calc::calc_fx as fx;
mod act;
mod edit;
pub mod keys;
mod pads;
mod view;

use std::cell::RefCell;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, HDC, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::canvas::{Canvas, Color, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use act::{copy_text_to_clipboard, read_text_from_clipboard, today_date, BtnAct};
use engine::{CalcEngine, ConvKind, Mode, Op};

const CLASS: &str = "AetherRSCalc";
const TIMER_TOAST: usize = 7;
const WM_FX_DONE: u32 = WM_APP + 0x42;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy)]
struct UnitPicker {
    is_to: bool,
    scroll: f32,
    max_scroll: f32,
}

struct AppState {
    hwnd: HWND,
    eng: CalcEngine,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    nav_open: bool,
    nav_scroll: f32,
    nav_max_scroll: f32,
    unit_picker: Option<UnitPicker>,
    fx: fx::FxState,
    fx_notify: bool,
    hist_open: bool,
    hover: Option<BtnAct>,
    pressed: Option<BtnAct>,
    hits: Vec<(Rect, BtnAct)>,
    display_rect: Rect,
    display_text_left: f32,
    display_text_w: f32,
    graph_rect: Rect,
    graph_hover: Option<(f32, f32)>,
    edit_caret: Option<usize>,
    edit_select_all: bool,
    toast: Option<(String, Instant)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

impl AppState {
    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }
}

/// Characters a graph formula can hold.
fn in_formula(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+-*/^(). ".contains(c)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_FX_DONE => {
            if let Some(res) = fx::take_result() {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.fx.fetching = false;
                        match res {
                            fx::FetchResult::Ok { usd_per_unit, updated, updated_epoch, source } => {
                                st.fx.usd_per_unit = usd_per_unit;
                                st.fx.updated = updated;
                                st.fx.updated_epoch = updated_epoch;
                                st.fx.source = source;
                                st.fx.live = true;
                                st.eng.set_fx_rates(usd_per_unit);
                                if st.fx_notify {
                                    st.show_toast("Rates updated");
                                }
                            }
                            fx::FetchResult::Err => {
                                st.fx.live = false;
                                if st.fx_notify {
                                    let msg = if st.fx.has_saved() {
                                        "Offline \u{2014} using saved rates"
                                    } else {
                                        "Offline \u{2014} using reference rates"
                                    };
                                    st.show_toast(msg);
                                }
                            }
                        }
                        st.fx_notify = false;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => {
            if wp.0 == TIMER_TOAST {
                let _ = KillTimer(Some(h), TIMER_TOAST);
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.toast = None;
                    }
                });
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_SIZE => {
            if wp.0 == 1 {
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            crate::app_frame::keep_min_size(h, lp, 360.0, 520.0);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.nav_open {
                        st.nav_scroll = (st.nav_scroll - delta * 0.45).clamp(0.0, st.nav_max_scroll);
                        let _ = InvalidateRect(Some(h), None, false);
                    } else if let Some(picker) = &mut st.unit_picker {
                        picker.scroll = (picker.scroll - delta * 0.45).clamp(0.0, picker.max_scroll);
                        let _ = InvalidateRect(Some(h), None, false);
                    } else if st.eng.mode == Mode::Graphing {
                        if delta > 0.0 { st.eng.graph_zoom(0.85); } else { st.eng.graph_zoom(1.18); }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    let mut dirty = false;
                    let hit = st.hit_at(dx, dy);
                    if hit != st.hover {
                        st.hover = hit;
                        dirty = true;
                    }
                    if st.eng.mode == Mode::Graphing && !st.nav_open {
                        let gr = st.graph_rect;
                        let inside = dx >= gr.left && dx <= gr.right && dy >= gr.top && dy <= gr.bottom;
                        let next_gh = if inside { Some((dx, dy)) } else { None };
                        if next_gh != st.graph_hover {
                            st.graph_hover = next_gh;
                            dirty = true;
                        }
                    }
                    if dirty {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    let dirty = st.hover.is_some() || st.graph_hover.is_some();
                    st.hover = None;
                    st.graph_hover = None;
                    if dirty {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    st.pressed = st.hit_at(dx, dy);
                    if st.pressed.is_some() {
                        SetCapture(h);
                    } else if st.edit_caret.is_some() {
                        st.clear_edit();
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let _ = ReleaseCapture();
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let prev = st.pressed.take();
                    let dx = px / st.scale;
                    let dy = py / st.scale;
                    if let Some(pact) = prev {
                        if st.hit_at(dx, dy) == Some(pact) {
                            st.run_act(pact, dx);
                        }
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.nav_open && st.unit_picker.is_none() {
                        let dx = px / st.scale;
                        let dy = py / st.scale;
                        let dr = st.display_rect;
                        if dx >= dr.left && dx <= dr.right && dy >= dr.top && dy <= dr.bottom && st.editable_display_mode() {
                            st.edit_caret = Some(st.eng.display.len());
                            st.edit_select_all = true;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut pt = POINT { x: px as i32, y: py as i32 };
            let _ = ClientToScreen(h, &mut pt);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.nav_open && st.unit_picker.is_none() {
                        st.show_display_context_menu();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            let ch = char::from_u32(wp.0 as u32).unwrap_or('\0');
            if ch.is_control() {
                return LRESULT(0);
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.nav_open || st.unit_picker.is_some() {
                        return;
                    }
                    if st.eng.mode == Mode::Graphing {
                        if in_formula(ch) {
                            let s = &mut st.eng.graph_exprs[st.eng.graph_active];
                            if crate::text_edit::typed("graph", s, wp.0 as u16, 64) {
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                        return;
                    }
                    if st.edit_caret.is_some() && matches!(ch, '0'..='9' | '.' | ',') {
                        let norm = if ch == ',' { '.' } else { ch };
                        if st.edit_insert_char(norm) {
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        return;
                    }
                    if let Some(act) = keys::char_action(ch, st.eng.mode) {
                        st.clear_edit();
                        apply_key(st, act);
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    st.clear_edit();
                    match ch {
                        '0'..='9' => st.eng.input_digit(ch),
                        'a'..='f' | 'A'..='F' if st.eng.mode == Mode::Programmer => {
                            st.eng.input_digit(ch.to_ascii_uppercase())
                        }
                        '.' | ',' => st.eng.input_dot(),
                        '+' => st.eng.apply_op(Op::Add),
                        '-' => st.eng.apply_op(Op::Sub),
                        '*' => st.eng.apply_op(Op::Mul),
                        '/' => st.eng.apply_op(Op::Div),
                        '^' => st.eng.apply_op(Op::Pow),
                        '%' => st.eng.unary("pct"),
                        '=' => st.eng.equals(),
                        _ => return,
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let formula = STATE.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut().filter(|st| st.eng.mode == Mode::Graphing && !st.nav_open) else { return false };
                let s = &mut st.eng.graph_exprs[st.eng.graph_active];
                // Ctrl+C without a selection copies the whole formula, below.
                if ctrl && vk == b'C' as u16 && crate::text_edit::view("graph", s).1.is_empty() {
                    return false;
                }
                let used = crate::text_edit::key("graph", s, vk, 64);
                if used {
                    if s.contains(|c| !in_formula(c)) {
                        *s = s.replace('\u{2212}', "-").chars().filter(|c| in_formula(*c)).collect();
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
                used
            });
            if formula {
                return LRESULT(0);
            }
            if ctrl {
                match vk {
                    x if x == b'C' as u16 => {
                        STATE.with(|c| {
                            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                let v = st.eng.copy_value();
                                copy_text_to_clipboard(h, &v);
                                st.show_toast("Copied");
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        });
                        return LRESULT(0);
                    }
                    x if x == b'V' as u16 => {
                        if let Some(s) = read_text_from_clipboard(h) {
                            STATE.with(|c| {
                                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                    if st.eng.paste_str(&s) {
                                        st.clear_edit();
                                        st.show_toast("Pasted");
                                        let _ = InvalidateRect(Some(h), None, false);
                                    }
                                }
                            });
                        }
                        return LRESULT(0);
                    }
                    x if x == b'A' as u16 => {
                        STATE.with(|c| {
                            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                                if st.editable_display_mode() {
                                    st.edit_caret = Some(st.eng.display.len());
                                    st.edit_select_all = true;
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            }
                        });
                        return LRESULT(0);
                    }
                    _ => {}
                }
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.unit_picker.is_some() {
                        match vk {
                            x if x == VK_ESCAPE.0 => {
                                st.unit_picker = None;
                                st.hover = None;
                                st.pressed = None;
                            }
                            x if x == VK_UP.0 || x == VK_DOWN.0 => {
                                let len = st.eng.conv_kind.units().len();
                                if let Some(picker) = &mut st.unit_picker {
                                    let cur = match st.hover {
                                        Some(BtnAct::PickUnit(i)) => i,
                                        _ => if picker.is_to { st.eng.conv_to } else { st.eng.conv_from },
                                    };
                                    let next = if x == VK_UP.0 {
                                        cur.saturating_sub(1)
                                    } else {
                                        (cur + 1).min(len.saturating_sub(1))
                                    };
                                    st.hover = Some(BtnAct::PickUnit(next));
                                    picker.scroll = ((next as f32) * 38.0 - 76.0).clamp(0.0, picker.max_scroll);
                                }
                            }
                            x if x == VK_RETURN.0 => {
                                if let Some(BtnAct::PickUnit(i)) = st.hover {
                                    st.run_act(BtnAct::PickUnit(i), 0.0);
                                } else {
                                    st.unit_picker = None;
                                    st.hover = None;
                                }
                            }
                            _ => {}
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if st.nav_open {
                        let nav_items: Vec<BtnAct> = Mode::all_calc()
                            .iter()
                            .map(|&m| BtnAct::Mode(m))
                            .chain(ConvKind::all().iter().map(|&k| BtnAct::ConvMode(k)))
                            .collect();
                        match vk {
                            x if x == VK_ESCAPE.0 => {
                                st.nav_open = false;
                                st.hover = None;
                                st.pressed = None;
                            }
                            x if x == VK_UP.0 || x == VK_DOWN.0 => {
                                let cur_act = st.hover.filter(|a| nav_items.contains(a)).unwrap_or_else(|| {
                                    if st.eng.mode == Mode::Converter {
                                        BtnAct::ConvMode(st.eng.conv_kind)
                                    } else {
                                        BtnAct::Mode(st.eng.mode)
                                    }
                                });
                                let pos = nav_items.iter().position(|a| *a == cur_act).unwrap_or(0);
                                let next = if x == VK_UP.0 {
                                    pos.saturating_sub(1)
                                } else {
                                    (pos + 1).min(nav_items.len().saturating_sub(1))
                                };
                                st.hover = Some(nav_items[next]);
                                st.nav_scroll = ((next as f32) * 36.0 - 108.0).clamp(0.0, st.nav_max_scroll);
                            }
                            x if x == VK_RETURN.0 => {
                                if let Some(act) = st.hover.filter(|a| nav_items.contains(a)) {
                                    st.run_act(act, 0.0);
                                } else {
                                    st.nav_open = false;
                                    st.hover = None;
                                }
                            }
                            _ => {}
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    if let Some(pos) = st.edit_caret {
                        match vk {
                            x if x == VK_LEFT.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some(pos.saturating_sub(1));
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_RIGHT.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some((pos + 1).min(st.eng.display.len()));
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_HOME.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some(0);
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_END.0 => {
                                st.edit_select_all = false;
                                st.edit_caret = Some(st.eng.display.len());
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_BACK.0 => {
                                st.edit_backspace();
                                while ctrl && st.edit_caret.is_some_and(|p| p > 0) {
                                    let at = st.edit_caret;
                                    st.edit_backspace();
                                    if st.edit_caret == at {
                                        break;
                                    }
                                }
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_DELETE.0 => {
                                st.edit_delete();
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_RETURN.0 => {
                                st.clear_edit();
                                st.eng.equals();
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            x if x == VK_ESCAPE.0 => {
                                st.clear_edit();
                                let _ = InvalidateRect(Some(h), None, false);
                                return;
                            }
                            _ => {}
                        }
                    }
                    let Some(act) = keys::key_action(vk, ctrl, false, st.eng.mode) else {
                        return;
                    };
                    st.clear_edit();
                    apply_key(st, act);
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_SYSKEYDOWN => {
            // Alt+1..5 switch modes; other Alt keys (Alt+F4) go to DefWindowProc.
            let vk = wp.0 as u16;
            let handled = STATE.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else { return false };
                if st.nav_open || st.unit_picker.is_some() {
                    return false;
                }
                match keys::key_action(vk, false, true, st.eng.mode) {
                    Some(act) => {
                        st.clear_edit();
                        apply_key(st, act);
                        let _ = InvalidateRect(Some(h), None, false);
                        true
                    }
                    None => false,
                }
            });
            if handled {
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            save_window(h, "CalcWindow", None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn apply_key(st: &mut AppState, act: keys::KeyAction) {
    use keys::KeyAction;
    match act {
        KeyAction::Op(op) => st.eng.apply_op(op),
        KeyAction::Unary(k) => st.eng.unary(k),
        KeyAction::Mem(m) => st.eng.mem(m),
        KeyAction::Negate => st.eng.negate(),
        KeyAction::Equals => st.eng.equals(),
        KeyAction::Backspace => st.eng.backspace(),
        KeyAction::ClearAll => st.eng.clear_all(),
        KeyAction::ClearEntry => st.eng.clear_entry(),
        KeyAction::Radix(r) => {
            if st.eng.mode == Mode::Programmer {
                st.eng.radix = r;
            }
        }
        KeyAction::ToggleHistory => {
            if matches!(st.eng.mode, Mode::Standard | Mode::Scientific | Mode::Programmer) {
                st.hist_open = !st.hist_open;
            }
        }
        KeyAction::Mode(m) => {
            st.eng.mode = m;
            st.nav_open = false;
            st.hist_open = false;
            if m == Mode::Programmer {
                st.eng.prog_val = st.eng.word_size.mask_signed(st.eng.cur_val() as i64);
            }
        }
    }
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z(&crate::lang::tr("Calculator"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (404.0 * scale).round() as i32,
            (600.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut eng = CalcEngine::new();
    let fx_state = fx::load_cached();
    eng.set_fx_rates(fx_state.usd_per_unit);
    let (ty, tm, td) = today_date();
    eng.set_today(ty, tm, td);
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--mode=scientific") {
            eng.mode = Mode::Scientific;
        } else if a.eq_ignore_ascii_case("--mode=graphing") {
            eng.mode = Mode::Graphing;
        } else if a.eq_ignore_ascii_case("--mode=programmer") {
            eng.mode = Mode::Programmer;
        } else if a.eq_ignore_ascii_case("--mode=date") {
            eng.mode = Mode::DateCalc;
        } else if a.eq_ignore_ascii_case("--mode=converter") {
            eng.mode = Mode::Converter;
        } else if a.eq_ignore_ascii_case("--mode=currency") {
            eng.mode = Mode::Converter;
            eng.conv_kind = ConvKind::Currency;
            eng.conv_from = 0;
            eng.conv_to = 1;
        }
    }

    let auto_fx = eng.mode == Mode::Converter && eng.conv_kind == ConvKind::Currency;
    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            eng,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            nav_open: false,
            nav_scroll: 0.0,
            nav_max_scroll: 0.0,
            unit_picker: None,
            fx: fx_state,
            fx_notify: false,
            hist_open: false,
            hover: None,
            pressed: None,
            hits: Vec::new(),
            display_rect: Rect::default(),
            display_text_left: 0.0,
            display_text_w: 0.0,
            graph_rect: Rect::default(),
            graph_hover: None,
            edit_caret: None,
            edit_select_all: false,
            toast: None,
            tracking: false,
            msg_settings: settings_msg(),
        }));
        if auto_fx {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.maybe_refresh_fx(false);
            }
        }
    });

    crate::app_frame::follow_title(hwnd, "Calculator");
    aether_shell_core::guide::on(hwnd, "calc");
    if !restore_window(hwnd, "CalcWindow") {
        crate::app_frame::show_first(hwnd);
    }
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}
