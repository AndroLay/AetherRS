//! The two windows: made when something comes, moved, drawn, and destroyed when it has gone.

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use crate::bar::layer_present;
use crate::drawing::{MEMDC, RT, create_target, ensure_mem};
use crate::ids::WM_W12_RENDER;
use crate::mica::mica_begin;
use crate::notch::NT_BRI_GUID;
use crate::prelude::*;
use crate::win::{HI, MSG, w12_invalidate};
use super::{view, with};
use super::state::*;

const T_MOVE: usize = 1;
const T_END: usize = 2;

pub(super) fn now() -> u64 {
    // SAFETY: no parameters.
    unsafe { GetTickCount64() }
}

/// How long a window takes to come or to go, as the animations of the shell are set.
fn move_ms() -> f32 {
    aether_core::anim::scale_ms(170.0)
}

/// Asks Windows to tell our message window about the brightness, or no longer.
pub(super) fn watch_brightness(want: bool) {
    use windows::Win32::System::Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY};
    static ASKED: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
    // SAFETY: our own message window; every registration is given back once.
    unsafe {
        if want && ASKED.get() == 0 {
            let r = RegisterPowerSettingNotification(HANDLE(MSG.get().0), &NT_BRI_GUID, DEVICE_NOTIFY_WINDOW_HANDLE);
            ASKED.set(r.map_or(0, |r| r.0));
        } else if !want && ASKED.get() != 0 {
            let _ = UnregisterPowerSettingNotification(HPOWERNOTIFY(ASKED.replace(0)));
        }
    }
}

/// Shows `State::what` for so long, or longer when it is there already.
pub(super) fn show_hud(ms: u32) {
    come(Which::Hud, view::hud_rect());
    let h = with(|s| s.hud.h);
    if !h.0.is_null() {
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(h), T_END, ms, None) };
    }
}

fn window(through: bool) -> HWND {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(popup_proc), hInstance: HI.get(), lpszClassName: w!("AetherRSShellPopup"), ..Default::default() };
        // SAFETY: a cursor of Windows, a complete class.
        unsafe {
            wc.hCursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            RegisterClassExW(&wc);
        }
    });
    let pass = if through { WS_EX_TRANSPARENT } else { WINDOW_EX_STYLE(0) };
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | pass;
    // SAFETY: our own class; the mark says that it is drawn through WM_W12_RENDER.
    unsafe {
        let Ok(h) = CreateWindowExW(ex, w!("AetherRSShellPopup"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(HI.get()), None) else { return HWND::default() };
        let _ = SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void)));
        if !through {
            super::keep_private(h);
        }
        h
    }
}

/// Show the window at `r`, or move it there.
fn come(which: Which, r: RECT) {
    let old = with(|s| s.shown(which).h);
    // Made without the data being held: a new window sends messages.
    let h = if old.0.is_null() { window(which == Which::Hud) } else { old };
    if h.0.is_null() {
        return;
    }
    with(|s| {
        let w = s.shown(which);
        w.h = h;
        w.come(now(), move_ms());
    });
    // SAFETY: our own window.
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        SetTimer(Some(h), T_MOVE, 15, None);
    }
    draw(h);
}

pub(super) fn leave(which: Which) {
    let h = with(|s| {
        let w = s.shown(which);
        w.leave(now(), move_ms()).then_some(w.h)
    });
    if let Some(h) = h {
        // SAFETY: a timer of our own window.
        unsafe { SetTimer(Some(h), T_MOVE, 15, None) };
    }
}

fn step(h: HWND) {
    let (which, w) = with(|s| {
        let which = s.which(h);
        (which, *s.shown(which))
    });
    let p = w.part(now(), move_ms());
    draw(h);
    if (p - w.to).abs() > 0.001 {
        return;
    }
    // SAFETY: our own window and timer.
    unsafe {
        let _ = KillTimer(Some(h), T_MOVE);
        if w.to == 0.0 {
            // Gone: it costs nothing until the next time.
            with(|s| *s.shown(which) = Shown::NONE);
            let _ = DestroyWindow(h);
        }
    }
}

pub(super) fn place_cards() {
    let some = with(|s| {
        s.fill(now());
        !s.list.is_empty()
    });
    if !some {
        return leave(Which::Cards);
    }
    come(Which::Cards, view::cards_rect());
    wait();
}

/// One timer for the card that goes next. While the mouse is on them they all stay.
fn wait() {
    let (h, next) = with(|s| (s.cards.h, s.next_end()));
    let Some(next) = next.filter(|_| !h.0.is_null()) else { return };
    // SAFETY: a timer of our own window.
    unsafe {
        match next {
            None => {
                let _ = KillTimer(Some(h), T_END);
            }
            Some(at) => {
                SetTimer(Some(h), T_END, at.saturating_sub(now()).clamp(20, 60_000) as u32, None);
            }
        }
    }
}

fn draw(h: HWND) {
    let (which, p) = with(|s| {
        let which = s.which(h);
        (which, s.shown(which).part(now(), move_ms()))
    });
    let mut wr = RECT::default();
    // SAFETY: our own window.
    let _ = unsafe { GetWindowRect(h, &mut wr) };
    let (w, ht) = (wr.right - wr.left, wr.bottom - wr.top);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if w <= 0 || ht <= 0 {
        return;
    }
    ensure_mem(w, ht);
    let br = RECT { left: 0, top: 0, right: w, bottom: ht };
    // SAFETY: the shared target of the shell; begin and end are paired.
    unsafe {
        if rt.BindDC(MEMDC.get(), &br).is_err() {
            return;
        }
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    mica_begin(h, &wr);
    match which {
        Which::Hud => view::draw_hud(w as f32, ht as f32),
        Which::Cards => view::draw_cards(w as f32),
    }
    // SAFETY: as above.
    if let Err(e) = unsafe { rt.EndDraw(None, None) } {
        if e.code() == windows::Win32::Foundation::D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
        }
        return;
    }
    let (dx, dy) = view::offset(which, p);
    let to = RECT { left: wr.left + dx, top: wr.top + dy, right: wr.right + dx, bottom: wr.bottom + dy };
    layer_present(h, &to, (p.clamp(0.0, 1.0) * 255.0) as u8);
    if p >= 1.0 {
        crate::win::tell(h, || view::places(which, w as f32, ht as f32));
    }
}

unsafe extern "system" fn popup_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        m if m == WM_W12_RENDER => {
            let _ = RemovePropW(h, w!("w12p"));
            draw(h);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_MOVE => {
            step(h);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_END => {
            let _ = KillTimer(Some(h), T_END);
            if with(|s| s.which(h)) == Which::Hud {
                leave(Which::Hud);
            } else {
                with(|s| s.drop_old(now()));
                place_cards();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONUP => {
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let hit = if m == WM_MOUSELEAVE { NO_HIT } else { view::under(lp, rc.right as f32) };
            if m == WM_LBUTTONUP && hit.0 >= 0 {
                let c = with(|s| s.click(hit.0 as usize));
                place_cards();
                match (c, hit.1) {
                    (None, _) | (_, Part::Cross) => {}
                    (Some(c), Part::Open) => {
                        let _ = crate::notifications::open_notification_source(&c.n.app, &c.n.aumid, &c.n.source);
                    }
                    (Some(c), what) => {
                        if let Some(r) = c.n.reminder.as_deref().filter(|_| what == Part::Snooze) {
                            (r.later)(r.what.clone());
                        }
                        crate::notifications::forget_reminder(&c.n.key);
                    }
                }
                return LRESULT(0);
            }
            if with(|s| s.hover(hit, now())) {
                wait();
                draw(h);
            }
            if m == WM_MOUSEMOVE {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Destroys both windows. They are taken out first, because a window that goes sends messages.
pub(super) fn close() {
    for which in [Which::Hud, Which::Cards] {
        let h = with(|s| std::mem::replace(s.shown(which), Shown::NONE)).h;
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}
