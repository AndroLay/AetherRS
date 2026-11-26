//! Live wallpaper apps (Wallpaper Engine, Lively, and similar) in full shell mode.
//!
//! These apps send 0x052C to the "Progman" window, then look for a "WorkerW" window to put their wallpaper in:
//! - classic: the top-level window that holds a "SHELLDLL_DefView" child, then the next top-level "WorkerW"
//!   after it in the z-order;
//! - Windows 11 24H2 and later: a "WorkerW" child of Progman (some apps put their own window straight into
//!   Progman instead).
//! On 0x052C AetherRS offers both, all hidden: a "WorkerW" holding an empty "SHELLDLL_DefView" child, an empty
//! top-level "WorkerW" container right below it, and a "WorkerW" child of the AetherRS desktop.
//!
//! Windows keeps the shell window (the AetherRS "Progman") at the very bottom of the z-order, so nothing can go
//! below it, and AetherRS draws the icons on that window. So while an app window is attached, the desktop
//! (icons, see-through wallpaper at alpha 1/255 so clicks still land) moves to an interim window above the
//! container, the same way the UWP host moves it (core_c3b `desk_move_to_new`):
//! interim desktop (icons) > container (live wallpaper) > shell Progman. A child "WorkerW" or a foreign child
//! of Progman that receives an app window becomes a top-level container. When no app window is left, the
//! desktop moves back to the shell window. `[shell] wallpaperapps=0` turns this off.

use super::prelude::*;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetParent, GetShellWindow, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, KillTimer, RegisterClassExW, SetParent, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GW_CHILD, GW_HWNDNEXT, GW_HWNDPREV,
    HWND_BOTTOM, MA_NOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_HIDE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_MOUSEACTIVATE, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// `[shell] wallpaperapps` (core_c1 load_settings).
pub static WALLPAPER_APPS: AtomicBool = AtomicBool::new(true);
/// The desktop sits above a live wallpaper: its wallpaper renders see-through (tasks_ui desk_wall_read).
static ACTIVE: AtomicBool = AtomicBool::new(false);

const WM_SPAWN_WORKER: u32 = 0x052C;
const TIMER_ID: usize = 0x5741;
const POLL_MS: u32 = 1000;

/// Window handles as `isize` (HWND is not Send). UI thread only. The lock is never held across calls that
/// send messages to the desktop window (its WM_WINDOWPOSCHANGING reads this state).
struct State {
    classes: bool,
    logged: bool,
    /// Hidden top-level "WorkerW" holding the "SHELLDLL_DefView" child (classic lookup).
    holder: isize,
    /// Hidden "WorkerW" child of the shell desktop (24H2 lookup).
    child: isize,
    /// Top-level "WorkerW" containers for app windows (hidden while empty).
    tops: Vec<isize>,
    /// Interim desktop window while a live wallpaper shows, and the shell window it stands in for.
    live: isize,
    shell: isize,
}

static ST: Mutex<State> =
    Mutex::new(State { classes: false, logged: false, holder: 0, child: 0, tops: Vec::new(), live: 0, shell: 0 });

fn st() -> std::sync::MutexGuard<'static, State> {
    ST.lock().unwrap_or_else(|e| e.into_inner())
}

fn hw(v: isize) -> HWND {
    HWND(v as *mut std::ffi::c_void)
}

fn alive(v: isize) -> bool {
    // SAFETY: IsWindow accepts any value.
    v != 0 && unsafe { IsWindow(Some(hw(v))) }.as_bool()
}

fn visible(v: isize) -> bool {
    // SAFETY: plain window query.
    v != 0 && unsafe { IsWindowVisible(hw(v)) }.as_bool()
}

fn first_child(h: HWND) -> Option<HWND> {
    // SAFETY: plain window query.
    unsafe { GetWindow(h, GW_CHILD) }.ok().filter(|c| !c.0.is_null())
}

fn next_sibling(h: HWND) -> Option<HWND> {
    // SAFETY: plain window query.
    unsafe { GetWindow(h, GW_HWNDNEXT) }.ok().filter(|c| !c.0.is_null())
}

fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain window query.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// The desktop sits above a live wallpaper now.
pub fn wallapps_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// Desktop window procedure hook. `Some` when the message was 0x052C.
pub fn wallapps_on_message(desk: HWND, m: u32) -> Option<LRESULT> {
    if m != WM_SPAWN_WORKER {
        return None;
    }
    // SAFETY: plain window query.
    if WALLPAPER_APPS.load(Ordering::Relaxed) && SHELL_MODE.get() && unsafe { GetShellWindow() } == desk {
        offer_layers(desk);
    }
    Some(LRESULT(0))
}

/// Shown containers, front first.
fn shown_tops() -> Vec<isize> {
    st().tops.iter().copied().filter(|&w| visible(w)).collect()
}

/// Desktop WM_WINDOWPOSCHANGING: where a desktop window goes in the z-order. `None` = the bottom (normal);
/// `Some(None)` = stay (already right above the live wallpaper); `Some(Some(w))` = right below `w`.
pub fn wallapps_desk_z(desk: HWND) -> Option<Option<HWND>> {
    if st().live != desk.0 as isize {
        return None;
    }
    let w = hw(*shown_tops().first()?);
    // SAFETY: plain window query.
    let above = unsafe { GetWindow(w, GW_HWNDPREV) }.ok().filter(|a| !a.0.is_null())?;
    Some(if above == desk { None } else { Some(above) })
}

/// Desktop WM_WINDOWPOSCHANGED: the shown containers go right below the interim desktop again.
pub fn wallapps_keep_below(desk: HWND) {
    if st().live != desk.0 as isize {
        return;
    }
    for w in shown_tops().into_iter().rev().map(hw) {
        if next_sibling(desk) != Some(w) {
            // SAFETY: our own window; z-order only.
            let _ = unsafe {
                SetWindowPos(w, Some(desk), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER)
            };
        }
    }
}

/// `[shell] wallpaperapps` changed (settings reload).
pub fn wallapps_settings_changed() {
    poll();
}

/// The UWP host is about to lend the shell slot to Explorer (or the shell stops): the desktop goes back to the
/// shell window first. Containers stay; the next poll brings the live wallpaper back when possible.
pub fn wallapps_leave_live() {
    leave_live();
}

unsafe extern "system" fn layer_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn register_classes() {
    for (name, brush) in [(w!("WorkerW"), true), (w!("SHELLDLL_DefView"), false)] {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(layer_proc),
            hInstance: HI.get(),
            lpszClassName: name,
            // SAFETY: stock object, never freed.
            hbrBackground: if brush { HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0) } else { HBRUSH::default() },
            ..Default::default()
        };
        // SAFETY: wc is complete; registering an existing class only fails.
        unsafe { RegisterClassExW(&wc) };
    }
}

fn virt() -> (i32, i32, i32, i32) {
    // SAFETY: metrics queries.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

fn create(
    class: windows::core::PCWSTR,
    ex: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    r: (i32, i32, i32, i32),
    parent: Option<HWND>,
) -> isize {
    // SAFETY: registered class; the parent (when given) is our own window.
    unsafe { CreateWindowExW(ex, class, w!(""), style, r.0, r.1, r.2, r.3, parent, None, Some(HI.get()), None) }
        .map_or(0, |h| h.0 as isize)
}

fn new_container(r: (i32, i32, i32, i32)) -> isize {
    create(w!("WorkerW"), WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP | WS_CLIPCHILDREN, r, None)
}

/// 0x052C: make sure the layers the apps look for exist (all hidden until an app window arrives).
fn offer_layers(progman: HWND) {
    let r = virt();
    let (holder, child, empty_top, first) = {
        let mut s = st();
        if !s.classes {
            register_classes();
            s.classes = true;
        }
        s.tops.retain(|&w| alive(w));
        let empty = s.tops.iter().copied().find(|&w| first_child(hw(w)).is_none());
        let first = !s.logged;
        s.logged = true;
        (s.holder, s.child, empty, first)
    };
    let holder = if alive(holder) {
        holder
    } else {
        let x = create(w!("WorkerW"), WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP, r, None);
        if x != 0 {
            create(w!("SHELLDLL_DefView"), WINDOW_EX_STYLE(0), WS_CHILD, (0, 0, 0, 0), Some(hw(x)));
        }
        x
    };
    let top = empty_top.unwrap_or_else(|| new_container(r));
    if holder != 0 && top != 0 {
        // SAFETY: our own windows; classic lookup = the next WorkerW after the DefView holder.
        let _ = unsafe { SetWindowPos(hw(top), Some(hw(holder)), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
    // SAFETY: plain window query.
    let child = if alive(child) && unsafe { GetParent(hw(child)) }.ok() == Some(progman) {
        child
    } else {
        create(w!("WorkerW"), WINDOW_EX_STYLE(0), WS_CHILD | WS_CLIPCHILDREN, (0, 0, r.2, r.3), Some(progman))
    };
    if child != 0 {
        // SAFETY: bottom of the desktop's children (24H2 layout: under the icon view).
        let _ = unsafe { SetWindowPos(hw(child), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
    {
        let mut s = st();
        s.holder = holder;
        s.child = child;
        if top != 0 && !s.tops.contains(&top) {
            s.tops.push(top);
        }
    }
    if first {
        log("wallpaper apps: a live wallpaper app asked for the desktop layers (0x052C)");
    }
    // SAFETY: callback timer on our message window; replaces a running one.
    unsafe { SetTimer(Some(MSG.get()), TIMER_ID, POLL_MS, Some(poll_tick)) };
}

unsafe extern "system" fn poll_tick(_h: HWND, _m: u32, _id: usize, _t: u32) {
    poll();
}

/// A child "WorkerW" that received an app window becomes a hidden top-level container (same screen area).
fn lift(w: HWND, r: (i32, i32, i32, i32)) {
    // SAFETY: our own window; SetParent(None) makes it top-level, then the style follows (MSDN order).
    unsafe {
        let _ = ShowWindow(w, SW_HIDE);
        let _ = SetParent(w, None);
        SetWindowLongPtrW(w, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN).0 as isize);
        let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize;
        SetWindowLongPtrW(w, GWL_EXSTYLE, ex);
        let _ = SetWindowPos(w, None, r.0, r.1, r.2, r.3, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
    }
}

fn poll() {
    let r = virt();
    let me = std::process::id();
    // SAFETY: plain window query.
    let shell = unsafe { GetShellWindow() };
    let ours = !shell.0.is_null() && window_pid(shell) == me;
    let enabled = WALLPAPER_APPS.load(Ordering::Relaxed)
        && SHELL_MODE.get()
        && ours
        && !super::uwp_host::uwp_host_explorer_up();
    let child = {
        let mut s = st();
        s.tops.retain(|&w| alive(w));
        s.child
    };
    if enabled {
        // 24H2 layout: the child WorkerW received an app window.
        if alive(child) && first_child(hw(child)).is_some() {
            lift(hw(child), r);
            let mut s = st();
            s.child = 0;
            s.tops.push(child);
        }
        // Some apps put their own window straight into Progman: move it into a container.
        let mut c = first_child(shell);
        while let Some(ch) = c {
            c = next_sibling(ch);
            if window_pid(ch) == me {
                continue;
            }
            let empty = st().tops.iter().copied().find(|&w| first_child(hw(w)).is_none());
            let top = empty.unwrap_or_else(|| new_container(r));
            if top != 0 {
                // SAFETY: the app's window keeps its position: the container covers the same screen area.
                unsafe {
                    let _ = SetParent(ch, Some(hw(top)));
                }
                let mut s = st();
                if !s.tops.contains(&top) {
                    s.tops.push(top);
                }
            }
        }
    }
    let (tops, live) = {
        let s = st();
        (s.tops.clone(), s.live)
    };
    let attached: Vec<isize> = tops.iter().copied().filter(|&w| first_child(hw(w)).is_some()).collect();
    let want = enabled && !attached.is_empty();
    // Only from the shell window: during a UWP host hand-over the desktop already sits elsewhere.
    if want && live == 0 && DESK.get() == shell {
        enter_live();
    } else if !want && live != 0 {
        leave_live();
    }
    // Containers with an app window show right below the interim desktop; the rest stay hidden.
    let live = st().live;
    for &w in &tops {
        if live != 0 && attached.contains(&w) {
            if !visible(w) {
                // SAFETY: our own window.
                let _ = unsafe {
                    SetWindowPos(hw(w), Some(hw(live)), r.0, r.1, r.2, r.3, SWP_NOACTIVATE | SWP_SHOWWINDOW)
                };
            }
        } else if visible(w) {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(hw(w), SW_HIDE) };
        }
    }
    if live != 0 {
        wallapps_keep_below(hw(live));
    }
    let idle = {
        let s = st();
        s.tops.is_empty() && !alive(s.child) && s.live == 0
    };
    if idle {
        // SAFETY: KillTimer on our own message window.
        let _ = unsafe { KillTimer(Some(MSG.get()), TIMER_ID) };
    }
}

/// An app window arrived: the desktop moves to an interim window that renders see-through above it.
fn enter_live() {
    ACTIVE.store(true, Ordering::Relaxed);
    match desk_move_to_new(false) {
        Some(shell) => {
            let live = DESK.get();
            let mut s = st();
            s.live = live.0 as isize;
            s.shell = shell.0 as isize;
            drop(s);
            log("wallpaper apps: a live wallpaper is attached; the desktop icons moved above it");
        }
        None => ACTIVE.store(false, Ordering::Relaxed),
    }
}

/// No app window left (or the shell slot is needed): the desktop moves back to the shell window.
fn leave_live() {
    let (live, shell, tops) = {
        let mut s = st();
        let v = (s.live, s.shell, s.tops.clone());
        s.live = 0;
        s.shell = 0;
        v
    };
    if live == 0 {
        return;
    }
    ACTIVE.store(false, Ordering::Relaxed);
    for w in tops {
        if visible(w) {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(hw(w), SW_HIDE) };
        }
    }
    if alive(shell) && DESK.get() == hw(live) {
        desk_move_to(hw(shell));
    }
    if alive(live) && DESK.get() != hw(live) {
        // SAFETY: our own interim desktop window, no longer in use.
        let _ = unsafe { DestroyWindow(hw(live)) };
    }
    log("wallpaper apps: the live wallpaper is gone; the desktop is back on the shell window");
}
