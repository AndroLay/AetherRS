//! Screen capture overlay (PrtScn, Win+Shift+S, Win+Shift+R) without Windows' Snipping Tool.
//!
//! The virtual screen is captured first, so the overlay never appears in the result. The overlay shows
//! that frozen copy dimmed, with a floating toolbar to pick the mode: Rectangle (drag), Window (click
//! the highlighted window), Full screen, or Freeform (draw any shape), or to switch to Record, which
//! hands the chosen area to the screen recorder (`recorder.rs`). Esc or right-click cancels.
//!
//! Painting is double-buffered (one off-screen bitmap per update), so dragging never flashes, and
//! everything runs per-monitor DPI aware, so captures keep the screen's real pixels.

use std::ffi::c_void;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::HI;
use crate::features::capture::screen::hk_publish_shot_ex;
use super::picture::{crop, mask_outside, sa_capture, sa_del, sa_dib, sa_dim};
use super::toolbar::{
    B_CLOSE, B_FREE, B_FULL, B_RECORD, B_RECT, B_WINDOW, paint_toolbar, tb_hit, tb_paint_rect, toolbar_rect,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Rect,
    Window,
    Full,
    Free,
}

pub(super) struct Shot {
    pub(super) hwnd: HWND,
    /// Virtual screen origin and size (physical pixels).
    pub(super) vx: i32,
    pub(super) vy: i32,
    pub(super) vw: i32,
    pub(super) vh: i32,
    pub(super) bright: HBITMAP,
    pub(super) bright_bits: *mut u8,
    pub(super) dim: HBITMAP,
    pub(super) dim_bits: *mut u8,
    /// Visible top-level windows in client coordinates, topmost first.
    pub(super) wins: Vec<RECT>,
    /// Monitors in client coordinates (Window mode falls back to the monitor under the cursor).
    pub(super) mons: Vec<RECT>,
    pub(super) drag: Option<(i32, i32)>,
    pub(super) cur: (i32, i32),
    pub(super) path: Vec<(i32, i32)>,
    pub(super) drawing: bool,
    pub(super) hover_win: Option<RECT>,
    /// Toolbar rectangle in client pixels, and the DPI scale of its monitor.
    pub(super) tb: RECT,
    pub(super) scale: f32,
    pub(super) hover_btn: i32,
    pub(super) record: bool,
}

thread_local! {
    static SHOT: RefCell<Option<Shot>> = const { RefCell::new(None) };
    /// The last mode used, remembered between captures like Windows does.
    static LAST_MODE: Cell<Mode> = const { Cell::new(Mode::Rect) };
}

static SA_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// What a mouse or key event asks for, run after the state borrow is released.
enum Act {
    None,
    Close,
    Snip { l: i32, t: i32, r: i32, b: i32, free: Option<Vec<(i32, i32)>> },
    Record(RECT),
}

/// PrtScn / Win+Shift+S: open the overlay in screenshot mode. Does nothing when already open.
pub fn shot_area_start() {
    start(false);
}

/// Win+Shift+R: open the overlay in record mode.
pub fn shot_area_start_record() {
    start(true);
}

pub(super) fn start(record: bool) {
    if SHOT.with(|s| s.borrow().is_some()) || super::recorder::is_active() {
        return;
    }
    // Work in physical pixels for the capture, window bounds and the overlay itself; the window keeps
    // this DPI mode after the thread's mode is restored.
    // SAFETY: thread DPI context is restored before returning.
    let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let made = open_overlay(record);
    unsafe {
        let _ = SetThreadDpiAwarenessContext(prev);
    }
    if !made {
        crate::shell::toast::hk_toast("Screen capture failed", 0xE783);
    }
}

fn open_overlay(record: bool) -> bool {
    // SAFETY: GetSystemMetrics only reads system metrics.
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if vw <= 0 || vh <= 0 || !sa_register() {
        return false;
    }
    // Capture before the overlay exists.
    let Some((bright, bright_bits)) = sa_dib(vw, vh) else { return false };
    if !sa_capture(bright, vx, vy, vw, vh) {
        sa_del(bright);
        return false;
    }
    let n = (vw as usize) * (vh as usize) * 4;
    // SAFETY: bright_bits points to the vw*vh 32bpp DIB created above.
    let px = unsafe { std::slice::from_raw_parts_mut(bright_bits, n) };
    for p in px.chunks_exact_mut(4) {
        p[3] = 255; // BitBlt leaves alpha at 0
    }
    let Some((dim, dim_bits)) = sa_dib(vw, vh) else {
        sa_del(bright);
        return false;
    };
    sa_dim(bright_bits, dim_bits, n);

    let wins = list_windows(vx, vy, vw, vh);
    let mons = list_monitors(vx, vy);
    let (tb, scale) = toolbar_rect(vx, vy);

    let hi = HI.get();
    // SAFETY: the AetherRSShotArea class is registered; top-level window without a parent.
    let made = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("AetherRSShotArea"),
            w!("Screen capture"),
            WS_POPUP,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            Some(hi),
            None,
        )
    };
    let Ok(hwnd) = made else {
        sa_del(bright);
        sa_del(dim);
        return false;
    };
    let mode = LAST_MODE.with(|m| m.get());
    let mut cursor = POINT::default();
    // SAFETY: plain output parameter.
    let _ = unsafe { GetCursorPos(&mut cursor) };
    let cur = (cursor.x - vx, cursor.y - vy);
    SHOT.with(|s| {
        *s.borrow_mut() = Some(Shot {
            hwnd,
            vx,
            vy,
            vw,
            vh,
            bright,
            bright_bits,
            dim,
            dim_bits,
            wins,
            mons,
            drag: None,
            cur,
            path: Vec::new(),
            drawing: false,
            hover_win: None,
            tb,
            scale,
            hover_btn: -1,
            record,
        });
    });
    if mode == Mode::Window {
        update_hover_window(cur);
    }
    // SAFETY: hwnd was just created; paint it before showing so the first frame is complete.
    unsafe {
        aether_core::motion::popup_show(hwnd, true, 0);
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    true
}

/// Register the overlay window class once.
fn sa_register() -> bool {
    if SA_REG.get() {
        return true;
    }
    // SAFETY: WNDCLASSEXW is POD; zero is a valid starting value.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(sa_proc);
    wc.hInstance = HI.get();
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_CROSS) } {
        wc.hCursor = cur;
    }
    wc.lpszClassName = w!("AetherRSShotArea");
    // SAFETY: wc lives for the call.
    let ok = unsafe { RegisterClassExW(&wc) } != 0;
    SA_REG.set(ok);
    ok
}

pub(super) fn mode() -> Mode {
    LAST_MODE.with(|m| m.get())
}

fn with_shot<R>(f: impl FnOnce(&mut Shot) -> R) -> Option<R> {
    SHOT.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

unsafe extern "system" fn sa_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            sa_paint(h);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let over_tb = with_shot(|s| s.hover_btn >= 0).unwrap_or(false);
            let id = if over_tb { IDC_ARROW } else { IDC_CROSS };
            if let Ok(c) = unsafe { LoadCursorW(None, id) } {
                unsafe { SetCursor(Some(c)) };
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            on_move(h, sa_pt(lp));
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let act = on_down(h, sa_pt(lp));
            run(h, act);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let act = on_up(h, sa_pt(lp));
            run(h, act);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            run(h, Act::Close);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            key(h, VIRTUAL_KEY(wp.0 as u16));
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(s) = SHOT.with(|s| s.borrow_mut().take()) {
                sa_del(s.bright);
                sa_del(s.dim);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

/// Without a mouse: the arrows move the pointer, Enter or Space sets the first corner and then the second one, and
/// chooses the window or screen below the pointer. Tab goes through the toolbar.
fn key(h: HWND, k: VIRTUAL_KEY) {
    if k == VK_ESCAPE {
        return run(h, Act::Close);
    }
    let Some((vx, vy, scale, begun)) = with_shot(|s| (s.vx, s.vy, s.scale, s.drag.is_some() || s.drawing)) else { return };
    let mut at = POINT::default();
    // SAFETY: plain questions; `at` lives for the call.
    let held = unsafe {
        let _ = GetCursorPos(&mut at);
        |k: VIRTUAL_KEY| GetKeyState(k.0.into()) < 0
    };
    let step = if held(VK_CONTROL) { 1 } else { (if held(VK_SHIFT) { 80.0 } else { 16.0 } * scale) as i32 };
    let (dx, dy) = match k {
        VK_LEFT => (-step, 0),
        VK_RIGHT => (step, 0),
        VK_UP => (0, -step),
        VK_DOWN => (0, step),
        VK_RETURN | VK_SPACE => {
            let p = (at.x - vx, at.y - vy);
            let act = if begun { on_up(h, p) } else { on_down(h, p) };
            return run(h, act);
        }
        _ => return,
    };
    // SAFETY: the mouse message for it comes by itself.
    let _ = unsafe { SetCursorPos(at.x + dx, at.y + dy) };
}

fn on_move(h: HWND, p: (i32, i32)) {
    let md = mode();
    with_shot(|s| {
        let btn = tb_hit(s, p);
        if btn != s.hover_btn {
            s.hover_btn = btn;
            invalidate(h, Some(tb_paint_rect(s)));
        }
        match md {
            Mode::Rect if s.drag.is_some() => {
                let old = sel_rect(s);
                s.cur = p;
                invalidate_union(h, old, sel_rect(s));
            }
            Mode::Free if s.drawing => {
                let last = *s.path.last().unwrap_or(&p);
                if (p.0 - last.0).abs() + (p.1 - last.1).abs() >= 2 {
                    s.path.push(p);
                    let r = RECT {
                        left: p.0.min(last.0) - 4,
                        top: p.1.min(last.1) - 4,
                        right: p.0.max(last.0) + 4,
                        bottom: p.1.max(last.1) + 4,
                    };
                    invalidate(h, Some(r));
                }
            }
            _ => s.cur = p,
        }
    });
    if md == Mode::Window {
        update_hover_window(p);
    }
}

fn on_down(h: HWND, p: (i32, i32)) -> Act {
    let btn = with_shot(|s| tb_hit(s, p)).unwrap_or(-1);
    if btn >= 0 {
        return press_button(h, btn);
    }
    let md = mode();
    with_shot(|s| match md {
        Mode::Rect => {
            s.drag = Some(p);
            s.cur = p;
            let _ = unsafe { SetCapture(h) };
            Act::None
        }
        Mode::Free if !s.record => {
            s.path.clear();
            s.path.push(p);
            s.drawing = true;
            let _ = unsafe { SetCapture(h) };
            Act::None
        }
        Mode::Free => {
            // Recording needs a rectangle: freeform behaves like Rectangle in record mode.
            s.drag = Some(p);
            s.cur = p;
            let _ = unsafe { SetCapture(h) };
            Act::None
        }
        Mode::Window => match s.hover_win {
            Some(r) if s.record => Act::Record(r),
            Some(r) => Act::Snip { l: r.left, t: r.top, r: r.right, b: r.bottom, free: None },
            None => Act::None,
        },
        Mode::Full => full_act(s),
    })
    .unwrap_or(Act::None)
}

fn on_up(h: HWND, p: (i32, i32)) -> Act {
    with_shot(|s| {
        if let Some(_d) = s.drag {
            s.cur = p;
            let sel = sel_rect(s);
            s.drag = None;
            let _ = unsafe { ReleaseCapture() };
            return match sel {
                Some(r) if r.right - r.left >= 4 && r.bottom - r.top >= 4 => {
                    if s.record {
                        Act::Record(r)
                    } else {
                        Act::Snip { l: r.left, t: r.top, r: r.right, b: r.bottom, free: None }
                    }
                }
                // A click without a drag keeps the overlay open, like Windows.
                Some(r) => {
                    invalidate(h, Some(inflate(r, 4)));
                    Act::None
                }
                None => Act::None,
            };
        }
        if s.drawing {
            s.drawing = false;
            let _ = unsafe { ReleaseCapture() };
            let pts = std::mem::take(&mut s.path);
            let Some(bb) = bounds(&pts) else { return Act::None };
            if pts.len() < 3 || bb.right - bb.left < 4 || bb.bottom - bb.top < 4 {
                invalidate(h, Some(inflate(bb, 4)));
                return Act::None;
            }
            return Act::Snip { l: bb.left, t: bb.top, r: bb.right, b: bb.bottom, free: Some(pts) };
        }
        Act::None
    })
    .unwrap_or(Act::None)
}

/// Full screen: every monitor in screenshot mode; the monitor under the cursor when recording.
fn full_act(s: &Shot) -> Act {
    if s.record {
        let r = s
            .mons
            .iter()
            .copied()
            .find(|m| pt_in(*m, s.cur))
            .unwrap_or(RECT { left: 0, top: 0, right: s.vw, bottom: s.vh });
        Act::Record(r)
    } else {
        Act::Snip { l: 0, t: 0, r: s.vw, b: s.vh, free: None }
    }
}

fn press_button(h: HWND, btn: i32) -> Act {
    let new_mode = match btn {
        B_RECT => Some(Mode::Rect),
        B_WINDOW => Some(Mode::Window),
        B_FULL => Some(Mode::Full),
        B_FREE => Some(Mode::Free),
        _ => None,
    };
    if let Some(md) = new_mode {
        LAST_MODE.with(|m| m.set(md));
        if md == Mode::Full {
            // Full screen captures right away, like Windows.
            return with_shot(|s| full_act(s)).unwrap_or(Act::None);
        }
        let cur = with_shot(|s| {
            s.drag = None;
            s.path.clear();
            s.drawing = false;
            s.hover_win = None;
            s.cur
        });
        if md == Mode::Window {
            if let Some(c) = cur {
                update_hover_window(c);
            }
        }
        invalidate(h, None);
        return Act::None;
    }
    match btn {
        B_RECORD => {
            with_shot(|s| s.record = !s.record);
            invalidate(h, None);
            Act::None
        }
        B_CLOSE => Act::Close,
        _ => Act::None,
    }
}

/// Run an action with the state borrow released: closing destroys the window (WM_DESTROY takes the
/// state), and publishing shows a toast and touches the clipboard.
fn run(h: HWND, act: Act) {
    match act {
        Act::None => {}
        Act::Close => close(h),
        Act::Snip { l, t, r, b, free } => {
            let shot = with_shot(|s| {
                let (l, t, r, b) = (l.max(0), t.max(0), r.min(s.vw), b.min(s.vh));
                (r > l && b > t).then(|| (crop(s, l, t, r, b), l, t, r, b))
            })
            .flatten();
            close(h);
            if let Some((mut px, l, t, r, b)) = shot {
                if let Some(pts) = free {
                    mask_outside(&mut px, r - l, b - t, &pts, l, t);
                }
                hk_publish_shot_ex(&px, r - l, b - t, true);
            }
        }
        Act::Record(area) => {
            let screen = with_shot(|s| RECT {
                left: area.left.max(0) + s.vx,
                top: area.top.max(0) + s.vy,
                right: area.right.min(s.vw) + s.vx,
                bottom: area.bottom.min(s.vh) + s.vy,
            });
            close(h);
            if let Some(r) = screen {
                super::recorder::start(r);
            }
        }
    }
}

fn close(h: HWND) {
    let _ = unsafe { ReleaseCapture() };
    // SAFETY: h is the live overlay window; WM_DESTROY frees the bitmaps.
    let _ = unsafe { DestroyWindow(h) };
}

fn sel_rect(s: &Shot) -> Option<RECT> {
    let d = s.drag?;
    let c = s.cur;
    Some(RECT { left: d.0.min(c.0), top: d.1.min(c.1), right: d.0.max(c.0), bottom: d.1.max(c.1) })
}

pub(super) fn pt_in(r: RECT, p: (i32, i32)) -> bool {
    p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom
}

fn inflate(r: RECT, d: i32) -> RECT {
    RECT { left: r.left - d, top: r.top - d, right: r.right + d, bottom: r.bottom + d }
}

fn bounds(pts: &[(i32, i32)]) -> Option<RECT> {
    let first = pts.first()?;
    let mut r = RECT { left: first.0, top: first.1, right: first.0, bottom: first.1 };
    for p in pts {
        r.left = r.left.min(p.0);
        r.top = r.top.min(p.1);
        r.right = r.right.max(p.0 + 1);
        r.bottom = r.bottom.max(p.1 + 1);
    }
    Some(r)
}

fn sa_pt(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as u16 as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32)
}

fn invalidate(h: HWND, r: Option<RECT>) {
    let p = r.as_ref().map(|r| r as *const RECT);
    // SAFETY: h is the overlay window; r lives for the call.
    let _ = unsafe { InvalidateRect(Some(h), p, false) };
}

fn invalidate_union(h: HWND, a: Option<RECT>, b: Option<RECT>) {
    let u = match (a, b) {
        (Some(a), Some(b)) => Some(RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        }),
        (x, y) => x.or(y),
    };
    if let Some(r) = u {
        invalidate(h, Some(inflate(r, 4)));
    }
}

/// Window mode: highlight the topmost window under `p` (or the monitor when over the desktop).
fn update_hover_window(p: (i32, i32)) {
    with_shot(|s| {
        if s.hover_btn >= 0 {
            return;
        }
        let hit = s.wins.iter().copied().find(|r| pt_in(*r, p)).or_else(|| s.mons.iter().copied().find(|r| pt_in(*r, p)));
        let same = match (hit, s.hover_win) {
            (Some(a), Some(b)) => a == b,
            (None, None) => true,
            _ => false,
        };
        if !same {
            let old = s.hover_win;
            s.hover_win = hit;
            invalidate_union(s.hwnd, old, hit);
        }
    });
}

/// Visible top-level windows (topmost first) in client coordinates, using DWM's visible frame bounds.
fn list_windows(vx: i32, vy: i32, vw: i32, vh: i32) -> Vec<RECT> {
    unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: `lp` is the Vec of the caller, alive for the whole enumeration.
        let out = unsafe { &mut *(lp.0 as *mut Vec<RECT>) };
        unsafe {
            if !IsWindowVisible(w).as_bool() || IsIconic(w).as_bool() {
                return BOOL(1);
            }
            let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TRANSPARENT.0 != 0 {
                return BOOL(1);
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
            if cloaked != 0 {
                return BOOL(1);
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, 16).is_err() {
                let _ = GetWindowRect(w, &mut r);
            }
            if r.right - r.left >= 40 && r.bottom - r.top >= 24 {
                out.push(r);
            }
        }
        BOOL(1)
    }
    let mut raw: Vec<RECT> = Vec::new();
    // SAFETY: raw outlives EnumWindows, which calls cb synchronously.
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(&mut raw as *mut Vec<RECT> as isize)) };
    raw.into_iter()
        .map(|r| RECT {
            left: (r.left - vx).max(0),
            top: (r.top - vy).max(0),
            right: (r.right - vx).min(vw),
            bottom: (r.bottom - vy).min(vh),
        })
        .filter(|r| r.right - r.left >= 40 && r.bottom - r.top >= 24)
        .collect()
}

fn list_monitors(vx: i32, vy: i32) -> Vec<RECT> {
    unsafe extern "system" fn cb(_m: HMONITOR, _dc: HDC, r: *mut RECT, lp: LPARAM) -> BOOL {
        // SAFETY: `lp` is the Vec of the caller, alive for the whole enumeration.
        let out = unsafe { &mut *(lp.0 as *mut Vec<RECT>) };
        if !r.is_null() {
            out.push(unsafe { *r });
        }
        BOOL(1)
    }
    let mut v: Vec<RECT> = Vec::new();
    // SAFETY: v outlives the synchronous enumeration.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut Vec<RECT> as isize)) };
    v.into_iter()
        .map(|r| RECT { left: r.left - vx, top: r.top - vy, right: r.right - vx, bottom: r.bottom - vy })
        .collect()
}

/// Double-buffered paint of the update region: dimmed screen, the bright selection or highlighted
/// window, the freeform outline, and the toolbar, composed off-screen and copied in one step.
fn sa_paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: BeginPaint/EndPaint pair; every GDI object created here is released before EndPaint.
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    let rc = ps.rcPaint;
    let (pw, ph) = (rc.right - rc.left, rc.bottom - rc.top);
    if pw > 0 && ph > 0 {
        SHOT.with(|cell| {
            let Ok(b) = cell.try_borrow() else { return };
            let Some(s) = b.as_ref() else { return };
            unsafe {
                let mem = CreateCompatibleDC(Some(hdc));
                let bmp = CreateCompatibleBitmap(hdc, pw, ph);
                let old_bmp = SelectObject(mem, HGDIOBJ(bmp.0));
                let _ = SetViewportOrgEx(mem, -rc.left, -rc.top, None);
                let src = CreateCompatibleDC(Some(hdc));
                let old_src = SelectObject(src, HGDIOBJ(s.dim.0));
                let _ = BitBlt(mem, rc.left, rc.top, pw, ph, Some(src), rc.left, rc.top, SRCCOPY);

                let md = mode();
                let bright = match md {
                    Mode::Rect | Mode::Free if s.drag.is_some() => sel_rect(s),
                    Mode::Window => s.hover_win,
                    _ => None,
                };
                if let Some(r) = bright {
                    let _ = SelectObject(src, HGDIOBJ(s.bright.0));
                    let _ = BitBlt(mem, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(src), r.left, r.top, SRCCOPY);
                    frame(mem, r, if s.record { 0x001C_2BC4 } else { 0x00FF_FFFF });
                    if md != Mode::Window {
                        size_label(mem, s, r);
                    }
                }
                if md == Mode::Free && s.path.len() > 1 {
                    let pen = CreatePen(PS_SOLID, (2.0 * s.scale).round() as i32, COLORREF(0x00FF_FFFF));
                    let old_pen = SelectObject(mem, HGDIOBJ(pen.0));
                    let pts: Vec<POINT> = s.path.iter().map(|p| POINT { x: p.0, y: p.1 }).collect();
                    let _ = Polyline(mem, &pts);
                    let _ = SelectObject(mem, old_pen);
                    let _ = DeleteObject(HGDIOBJ(pen.0));
                }
                let _ = SelectObject(src, old_src);
                let _ = DeleteDC(src);

                let tp = tb_paint_rect(s);
                if tp.right > rc.left && tp.left < rc.right && tp.bottom > rc.top && tp.top < rc.bottom {
                    paint_toolbar(s, mem);
                }

                let _ = SetViewportOrgEx(mem, 0, 0, None);
                let _ = BitBlt(hdc, rc.left, rc.top, pw, ph, Some(mem), 0, 0, SRCCOPY);
                let _ = SelectObject(mem, old_bmp);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                let _ = DeleteDC(mem);
            }
        });
    }
    let _ = unsafe { EndPaint(h, &ps) };
}

/// 2-pixel selection outline in `color` (BGR).
pub(super) fn frame(dc: HDC, r: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        let _ = FrameRect(dc, &r, brush);
        let _ = FrameRect(dc, &inflate(r, 1), brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// "W × H" pill under the selection while dragging.
fn size_label(dc: HDC, s: &Shot, r: RECT) {
    let text: Vec<u16> = format!("{} \u{00D7} {}", r.right - r.left, r.bottom - r.top).encode_utf16().collect();
    let fh = (12.0 * s.scale).round() as i32;
    unsafe {
        let font = CreateFontW(-fh, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &text, &mut sz);
        let pad = (6.0 * s.scale) as i32;
        let (w, hh) = (sz.cx + pad * 2, sz.cy + pad);
        let mut x = r.left;
        let mut y = r.bottom + pad;
        if y + hh > s.vh {
            y = r.bottom - hh - pad;
        }
        x = x.clamp(0, (s.vw - w).max(0));
        let bg = CreateSolidBrush(COLORREF(0x0024_2424));
        let box_rc = RECT { left: x, top: y, right: x + w, bottom: y + hh };
        let _ = FillRect(dc, &box_rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut tr = box_rc;
        let mut t = text.clone();
        let _ = DrawTextW(dc, &mut t, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        let _ = SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}
