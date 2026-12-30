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
    HWND_BOTTOM, MA_NOACTIVATE, SWP_FRAMECHANGED, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_HIDE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_MOUSEACTIVATE, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

/// `[shell] wallpaperapps` (core_c1 load_settings).
pub static WALLPAPER_APPS: AtomicBool = AtomicBool::new(true);
/// The desktop sits above a live wallpaper: its wallpaper renders see-through (tasks_ui desk_wall_read).
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// True while `wallapps` itself is repositioning `live` / `tops` so `WM_WINDOWPOSCHANGING` allows our exact anchor.
static REORDERING: AtomicBool = AtomicBool::new(false);
/// Throttle Z-order diagnostic logs to avoid spamming `boot.log`.
static LAST_DIAG_TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Holds what it was before: moving one window can begin another reordering on the way.
struct ReorderGuard(bool);
impl Drop for ReorderGuard {
    fn drop(&mut self) {
        REORDERING.store(self.0, Ordering::Release);
    }
}

fn begin_reorder() -> ReorderGuard {
    ReorderGuard(REORDERING.swap(true, Ordering::AcqRel))
}

/// Desired Z-order action for `desk_proc`'s `WM_WINDOWPOSCHANGING`.
pub enum DeskZ {
    /// Allow caller's explicit `hwndInsertAfter` (used during our own stack reordering).
    Allow,
    /// Keep current Z-order (`SWP_NOZORDER`).
    Keep,
    /// Insert directly after (below) `HWND`.
    After(HWND),
    /// Pin to `HWND_BOTTOM`.
    Bottom,
}

const WM_SPAWN_WORKER: u32 = 0x052C;
const TIMER_ID: usize = 0x5741;
const POLL_MS: u32 = 800;
const POLL_LIVE_MS: u32 = 1000;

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

/// Returns `true` when `container` holds at least one REAL, visible, non-zero-sized live wallpaper child window.
/// Prevents hidden / 0x0 leftover Wallpaper Engine windows from holding `ACTIVE = true` over a black `WorkerW`!
fn has_live_child(container: HWND) -> bool {
    let mut c = first_child(container);
    while let Some(ch) = c {
        c = next_sibling(ch);
        // The window's own flag: `IsWindowVisible` also asks the container, which stays hidden until somebody is in it.
        // SAFETY: plain window queries.
        if unsafe { IsWindow(Some(ch)) }.as_bool()
            && unsafe { GetWindowLongPtrW(ch, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0
            && !unsafe { IsIconic(ch) }.as_bool()
        {
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(ch, &mut rc) }.is_ok()
                && (rc.right - rc.left) >= 64
                && (rc.bottom - rc.top) >= 64
            {
                return true;
            }
        }
    }
    false
}
fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: plain window query.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Returns `true` if `h` belongs to a known live wallpaper process (Wallpaper Engine, Lively, etc.).
pub fn is_wallpaper_app_window(h: HWND) -> bool {
    let pid = window_pid(h);
    pid != 0 && super::core_c4::program_of(h, pid).is_some_and(|n| WALLPAPER_EXES.contains(&n.as_str()))
}

/// A live wallpaper shows behind the desktop: hosted by AetherRS, or by Windows Explorer in side-by-side mode.
pub fn wallapps_active() -> bool {
    ACTIVE.load(Ordering::Relaxed) || SIDE_LIVE.load(Ordering::Relaxed)
}

/// Primary visible top-level `WorkerW` container holding a live wallpaper (used by Task View
/// so desktop thumbnails show the live Wallpaper Engine animation instead of an alpha-1 blank desktop!).
pub fn primary_live_container() -> Option<HWND> {
    if !wallapps_active() {
        return None;
    }
    if !SHELL_MODE.get() {
        // Side by side it is a part of Explorer's desktop.
        // SAFETY: a plain window query.
        return Some(unsafe { GetShellWindow() }).filter(|h| !h.0.is_null());
    }
    shown_tops().into_iter().next().map(hw)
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

/// Returns `true` if `h` is one of `wallapps`'s own managed layers (`holder`, `child`, `live`, or `tops`).
pub fn is_wallapps_layer(h: HWND) -> bool {
    let raw = h.0 as isize;
    if raw == 0 {
        return false;
    }
    let s = st();
    raw == s.holder || raw == s.child || raw == s.live || s.tops.contains(&raw)
}

/// Desktop WM_WINDOWPOSCHANGING: where a desktop window goes in the z-order.
/// When a live wallpaper is active, `live` MUST always sit strictly BELOW all visible desktop widgets
/// and strictly ABOVE the live wallpaper `WorkerW` containers!
pub fn wallapps_desk_z(desk: HWND) -> DeskZ {
    if st().live != desk.0 as isize {
        return DeskZ::Bottom;
    }
    if REORDERING.load(Ordering::Acquire) {
        return DeskZ::Allow;
    }
    if let Some(lp) = super::core_c2::lowest_visible_widget_pill() {
        return DeskZ::After(lp);
    }
    DeskZ::Bottom
}

/// Place `live` directly below `anchor` (the lowest desktop widget pill, or `HWND_TOP`/`HWND_BOTTOM`),
/// every shown live wallpaper container directly below `live`, and `holder` at `HWND_BOTTOM`.
pub fn wallapps_place_below(anchor: HWND) {
    let (live, holder, tops) = {
        let s = st();
        (s.live, s.holder, s.tops.clone())
    };
    if live == 0 || !alive(live) {
        return;
    }
    let _g = begin_reorder();
    let live_h = hw(live);
    let fl = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let _ = unsafe { SetWindowPos(live_h, Some(anchor), 0, 0, 0, 0, fl) };
    let mut prev = live_h;
    for w in tops.into_iter().filter(|&x| visible(x)).map(hw) {
        let _ = unsafe { SetWindowPos(w, Some(prev), 0, 0, 0, 0, fl) };
        prev = w;
    }
    if alive(holder) {
        let _ = unsafe { SetWindowPos(hw(holder), Some(HWND_BOTTOM), 0, 0, 0, 0, fl) };
    }
}

/// Desktop WM_WINDOWPOSCHANGED: the shown containers go right below the interim desktop again.
pub fn wallapps_keep_below(desk: HWND) {
    if st().live != desk.0 as isize {
        return;
    }
    let _g = begin_reorder();
    let mut prev = desk;
    for w in shown_tops().into_iter().map(hw) {
        if next_sibling(prev) != Some(w) {
            // SAFETY: our own window; z-order only.
            let _ = unsafe {
                SetWindowPos(w, Some(prev), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER)
            };
        }
        prev = w;
    }
}

/// Check whether the live Z-order invariant (`all visible widgets > live > all shown tops`) is violated.
fn z_stack_needs_repair(live: HWND, attached: &[isize]) -> bool {
    if live.0.is_null() {
        return false;
    }
    let mut z_live: Option<usize> = None;
    let mut min_z_top: Option<usize> = None;
    let mut max_z_widget: Option<usize> = None;
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut idx = 0usize;
    while !cur.0.is_null() && idx < 512 {
        let raw = cur.0 as isize;
        if cur == live {
            z_live = Some(idx);
        } else if attached.contains(&raw) && unsafe { IsWindowVisible(cur) }.as_bool() {
            min_z_top = Some(min_z_top.map_or(idx, |m| m.min(idx)));
        } else if is_top_pill_wnd(cur) && unsafe { IsWindowVisible(cur) }.as_bool() {
            max_z_widget = Some(max_z_widget.map_or(idx, |m| m.max(idx)));
        }
        cur = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        idx += 1;
    }
    if let (Some(zl), Some(zt)) = (z_live, min_z_top) {
        if zt < zl {
            return true; // Wallpaper Engine container rose above `live`!
        }
    }
    if let Some(zw) = max_z_widget {
        if let Some(zl) = z_live {
            if zw > zl {
                return true; // A visible desktop widget sank below `live`!
            }
        }
        if let Some(zt) = min_z_top {
            if zw > zt {
                return true; // A visible desktop widget sank below Wallpaper Engine!
            }
        }
    }
    false
}

/// Log a compact 1-line Z-order snapshot for live wallpaper + desktop widgets (rate-limited).
fn log_z_diagnostics(tag: &str, live: HWND) {
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let prev = LAST_DIAG_TICK.load(Ordering::Relaxed);
    if tag != "enter_live" && now.saturating_sub(prev) < 5000 {
        return;
    }
    LAST_DIAG_TICK.store(now, Ordering::Relaxed);
    let tops = st().tops.clone();
    let mut z_live: i32 = -1;
    let mut z_tops: Vec<String> = Vec::new();
    let mut z_widgets: Vec<String> = Vec::new();
    let mut cur = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut idx = 0i32;
    while !cur.0.is_null() && idx < 512 {
        let raw = cur.0 as isize;
        if cur == live {
            z_live = idx;
        } else if tops.contains(&raw) {
            let vis = unsafe { IsWindowVisible(cur) }.as_bool();
            let ch_vis = first_child(cur).map_or(false, |c| unsafe { IsWindowVisible(c) }.as_bool());
            z_tops.push(format!("0x{:X}(z={},vis={},ch={})", raw, idx, vis, ch_vis));
        } else if is_top_pill_wnd(cur) {
            let vis = unsafe { IsWindowVisible(cur) }.as_bool();
            let mut rc = RECT::default();
            let _ = unsafe { GetWindowRect(cur, &mut rc) };
            z_widgets.push(format!("0x{:X}(z={},v={},{}x{}@{},{})", raw, idx, vis, rc.right - rc.left, rc.bottom - rc.top, rc.left, rc.top));
        }
        cur = unsafe { GetWindow(cur, GW_HWNDNEXT) }.unwrap_or_default();
        idx += 1;
    }
    log(&format!(
        "wallpaper apps [{}]: live=0x{:X}(z={}) tops=[{}] widgets=[{}] desklayer={} fs={}",
        tag,
        live.0 as isize,
        z_live,
        z_tops.join(","),
        z_widgets.join(","),
        DESK_LAYER.get(),
        FULLSCREEN.get()
    ));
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
    if m == WM_WINDOWPOSCHANGING && !REORDERING.load(Ordering::Acquire) {
        let raw = h.0 as isize;
        let (live, holder, is_top, is_holder) = {
            let s = st();
            (s.live, s.holder, s.tops.contains(&raw), raw == s.holder)
        };
        if is_top || is_holder {
            let p = lp.0 as *mut WINDOWPOS;
            // Never let Wallpaper Engine / Lively raise its WorkerW container above `live` or above desktop widgets!
            let anchor = if is_holder {
                HWND_BOTTOM
            } else if live != 0 && alive(live) {
                hw(live)
            } else if holder != 0 && alive(holder) {
                hw(holder)
            } else {
                HWND_BOTTOM
            };
            unsafe {
                (*p).hwndInsertAfter = anchor;
                (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 & !SWP_NOZORDER.0);
            }
            return LRESULT(0);
        }
    }
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// The one place that registers "WorkerW": a second registration of the name fails without a word, and its windows
/// would get this procedure anyway (desktop.rs `desk_move_to_live_worker` puts its own on the window). CS_DBLCLKS and
/// the arrow are for that desktop.
pub fn register_classes() {
    for (name, brush) in [(w!("WorkerW"), true), (w!("SHELLDLL_DefView"), false)] {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            // SAFETY: a system cursor, never freed.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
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
    {
        let _g = begin_reorder();
        // Place holder strictly at HWND_BOTTOM (never HWND_TOP over widgets!) and `top` right after it
        // so classic `FindWindowEx(NULL, holder, "WorkerW", NULL)` finds `top` while both stay at the bottom.
        if holder != 0 {
            let _ = unsafe {
                SetWindowPos(hw(holder), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER)
            };
        }
        if holder != 0 && top != 0 {
            let _ = unsafe {
                SetWindowPos(hw(top), Some(hw(holder)), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER)
            };
        }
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

/// A child "WorkerW" that received an app window becomes a hidden top-level container (same screen area),
/// placed strictly at `HWND_BOTTOM` so it NEVER buries desktop widgets!
fn lift(w: HWND, r: (i32, i32, i32, i32)) {
    let _g = begin_reorder();
    // SAFETY: our own window; SetParent(None) makes it top-level, then the style follows (MSDN order).
    unsafe {
        let _ = ShowWindow(w, SW_HIDE);
        let _ = SetParent(w, None);
        SetWindowLongPtrW(w, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN).0 as isize);
        let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 as isize;
        SetWindowLongPtrW(w, GWL_EXSTYLE, ex);
        let _ = SetWindowPos(w, Some(HWND_BOTTOM), r.0, r.1, r.2, r.3, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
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
        && !crate::features::windows_compat::store_host::explorer_up();
    let child = {
        let mut s = st();
        s.tops.retain(|&w| alive(w));
        // Prune redundant empty WorkerW containers so restarting live wallpaper never accumulates hidden layers.
        let mut kept_empty = false;
        let mut extra = Vec::new();
        s.tops.retain(|&w| {
            if first_child(hw(w)).is_some() {
                true
            } else if !kept_empty {
                kept_empty = true;
                true
            } else {
                extra.push(w);
                false
            }
        });
        drop(s);
        for w in extra {
            let _ = unsafe { DestroyWindow(hw(w)) };
        }
        st().child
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
    let attached: Vec<isize> = tops.iter().copied().filter(|&w| has_live_child(hw(w))).collect();
    let mut kids: Vec<(isize, RECT)> = Vec::new();
    for &w in &attached {
        let mut c = first_child(hw(w));
        while let Some(ch) = c {
            c = next_sibling(ch);
            if let Some(rc) = covers_screen(ch) {
                kids.push((ch.0 as isize, rc));
            }
        }
    }
    let ids: Vec<isize> = kids.iter().map(|k| k.0).collect();
    let picture = enabled && picture_first(&ids);
    if enabled && set_live_at(kids.iter().map(|k| k.1).collect()) {
        invalidate_pills(true, true);
        super::notch::notch_invalidate();
    }
    let want = enabled && !attached.is_empty() && !picture;
    // Only from the shell window: during a UWP host hand-over the desktop already sits elsewhere.
    if want && live == 0 && DESK.get() == shell {
        enter_live();
    } else if !want && live != 0 {
        leave_live();
    }
    // Containers with an active visible live wallpaper show strictly below the interim desktop;
    // empty/hidden containers stay hidden so their BLACK_BRUSH never bleeds through.
    let live = st().live;
    let mut z_touched = false;
    {
        let _g = begin_reorder();
        for &w in &tops {
            if live != 0 && attached.contains(&w) {
                if !visible(w) {
                    // SAFETY: our own window.
                    let _ = unsafe {
                        SetWindowPos(hw(w), Some(hw(live)), r.0, r.1, r.2, r.3, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER)
                    };
                    z_touched = true;
                }
            } else if visible(w) {
                // SAFETY: our own window.
                let _ = unsafe { ShowWindow(hw(w), SW_HIDE) };
            }
        }
    }
    if live != 0 {
        let live_h = hw(live);
        let needs_repair = z_touched || DESK_Z_DIRTY.get() || z_stack_needs_repair(live_h, &attached);
        if needs_repair {
            // Re-establish the full desktop stack: [Apps] > [Widgets] > [live] > [Wallpaper Engine tops] > [Progman].
            pills_to_desk(Some(live_h));
            apply_pills(false);
            invalidate_pills(false, true);
            log_z_diagnostics(if z_touched { "enter_live" } else { "repair" }, live_h);
        } else {
            wallapps_keep_below(live_h);
        }
    }
    let idle = {
        let s = st();
        s.tops.is_empty() && !alive(s.child) && s.live == 0
    };
    if idle {
        // SAFETY: KillTimer on our own message window.
        let _ = unsafe { KillTimer(Some(MSG.get()), TIMER_ID) };
    } else {
        let interval = if live != 0 { POLL_LIVE_MS } else { POLL_MS };
        unsafe { SetTimer(Some(MSG.get()), TIMER_ID, interval, Some(poll_tick)) };
    }
}

/// An app window arrived: the desktop moves to an interim window that renders see-through above it.
fn enter_live() {
    super::tasks_ui::remember_static_wallpaper();
    ACTIVE.store(true, Ordering::SeqCst);
    match crate::features::desktop::window::desk_move_to_live_worker() {
        Some(shell) => {
            let live = DESK.get();
            let mut s = st();
            s.live = live.0 as isize;
            s.shell = shell.0 as isize;
            drop(s);
            // Keep desktop widgets cleanly above the live wallpaper layer!
            pills_to_desk(Some(live));
            apply_pills(false);
            invalidate_pills(true, true);
            log("wallpaper apps: live wallpaper attached under WorkerW overlay (widgets preserved)");
        }
        None => ACTIVE.store(false, Ordering::SeqCst),
    }
}

/// No app window left (or the shell slot is needed): restore static wallpaper on shell desktop immediately.
fn leave_live() {
    let (live, shell, tops, holder) = {
        let mut s = st();
        let v = (s.live, s.shell, s.tops.clone(), s.holder);
        s.live = 0;
        s.shell = 0;
        v
    };
    if live == 0 {
        return;
    }
    ACTIVE.store(false, Ordering::SeqCst);
    for w in tops {
        if visible(w) {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(hw(w), SW_HIDE) };
        }
    }
    if visible(holder) {
        let _ = unsafe { ShowWindow(hw(holder), SW_HIDE) };
    }
    if alive(shell) && DESK.get() == hw(live) {
        crate::features::desktop::window::desk_move_to(hw(shell));
        let _ = unsafe { ShowWindow(hw(shell), SW_SHOWNA) };
    }
    if alive(live) && DESK.get() != hw(live) {
        // SAFETY: our own interim desktop window, no longer in use.
        let _ = unsafe { DestroyWindow(hw(live)) };
    }
    // Restore static wallpaper backdrop, Mica tint, and desktop widget Z-order cleanly.
    let _ = super::core_c4::mica_reload_wallpaper_if_changed(true, true);
    pills_to_desk(None);
    apply_pills(false);
    invalidate_pills(true, true);
    log("wallpaper apps: live wallpaper stopped; restored static wallpaper & widgets on shell desktop");
}

// ---------------------------------------------------------------- side by side with Windows Explorer
//
// Explorer owns the desktop here, so AetherRS only watches it:
// - a live wallpaper behind Explorer's icons switches the taskbar, notch and widgets to see-through glass
//   (the picture Windows reports is not what is on screen);
// - when AetherRS hands the desktop to Explorer, the wallpaper app loses the window it was drawing in. It attaches
//   again on "TaskbarCreated", but sometimes before Explorer's desktop is ready, and Windows' own picture stays.
//   `SideRescue` decides when to repeat that message, to the wallpaper app only.

/// A live wallpaper is showing on Explorer's desktop.
static SIDE_LIVE: AtomicBool = AtomicBool::new(false);
static SIDE: Mutex<SideRescue> = Mutex::new(SideRescue::new());
static SIDE_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// When to ask a wallpaper app to attach again. Pure state, one per Explorer instance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideRescue {
    explorer: u32,
    since_ms: u64,
    tries: u32,
    /// The wallpaper was seen on this Explorer's desktop: any later absence is the user's or the app's choice.
    seen: bool,
}

impl SideRescue {
    /// Only the first minute of an Explorer instance counts as a hand-over.
    pub const WINDOW_MS: u64 = 60_000;
    pub const MAX_TRIES: u32 = 4;

    pub const fn new() -> Self {
        SideRescue { explorer: 0, since_ms: 0, tries: 0, seen: false }
    }

    /// Still watching a fresh Explorer closely?
    pub fn pending(&self, now_ms: u64) -> bool {
        !self.seen && self.tries < Self::MAX_TRIES && now_ms.saturating_sub(self.since_ms) <= Self::WINDOW_MS
    }

    /// One look at the desktop. `app_running` is only asked while it matters. True = nudge the app now.
    pub fn step(&mut self, now_ms: u64, explorer: u32, live: bool, app_running: impl FnOnce() -> bool) -> bool {
        if explorer != self.explorer {
            *self = SideRescue { explorer, since_ms: now_ms, tries: 0, seen: false };
        }
        if live {
            self.seen = true;
            return false;
        }
        // 4 s, then every 8 s: the app needs time to load its scene after a nudge.
        let due = self.since_ms + 4_000 + self.tries as u64 * 8_000;
        if !self.pending(now_ms) || now_ms < due || !app_running() {
            return false;
        }
        self.tries += 1;
        true
    }
}

impl Default for SideRescue {
    fn default() -> Self {
        Self::new()
    }
}

const WALLPAPER_EXES: [&str; 7] =
    ["aetherwall.exe", "wallpaper32.exe", "wallpaper64.exe", "webwallpaper32.exe", "webwallpaper64.exe", "lively.exe", "livelywpf.exe"];

fn wallpaper_pids() -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed below; the entry has its size set.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut pe).is_ok();
        while more {
            let name = from_wide(&pe.szExeFile).to_ascii_lowercase();
            if WALLPAPER_EXES.contains(&name.as_str()) {
                out.push(pe.th32ProcessID);
            }
            more = Process32NextW(snap, &mut pe).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Does this window cover (nearly) a whole screen? Gives its place.
fn covers_screen(h: HWND) -> Option<RECT> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, IntersectRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let mut rc = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut cut = RECT::default();
    // SAFETY: plain window and monitor queries into our own variables.
    unsafe {
        GetWindowRect(h, &mut rc).ok()?;
        if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() || !IntersectRect(&mut cut, &rc, &mi.rcMonitor).as_bool() {
            return None;
        }
    }
    let area = |r: &RECT| (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
    (area(&cut) * 10 >= area(&mi.rcMonitor) * 7).then_some(rc)
}

/// The live wallpapers on Explorer's desktop. They are known by where they are, not by their name: any window of
/// another program that fills a screen inside Progman, a WorkerW in it (Windows 11 24H2 and later), or a top-level
/// WorkerW (before 24H2). Players such as mpv or a web view belong to programs with all kinds of names.
fn side_wallpapers(progman: HWND, explorer: u32) -> Vec<(HWND, RECT)> {
    fn inside(parent: HWND, explorer: u32, depth: u32, out: &mut Vec<(HWND, RECT)>) {
        let mut c = first_child(parent);
        while let Some(ch) = c {
            c = next_sibling(ch);
            let pid = window_pid(ch);
            if pid == 0 || pid == std::process::id() || !visible(ch.0 as isize) {
                continue;
            }
            if pid == explorer {
                if depth < 3 && window_class(ch) == "WorkerW" {
                    inside(ch, explorer, depth + 1, out);
                }
            } else if let Some(rc) = covers_screen(ch) {
                out.push((ch, rc));
            }
        }
    }
    let mut out = Vec::new();
    inside(progman, explorer, 0, &mut out);
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: plain window query.
        let w = unsafe { FindWindowExW(None, after, w!("WorkerW"), PCWSTR::null()) }.unwrap_or_default();
        if w.0.is_null() {
            break;
        }
        after = Some(w);
        if window_pid(w) == explorer && visible(w.0 as isize) {
            inside(w, explorer, 1, &mut out);
        }
    }
    out
}

fn program_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let (mut b, mut n) = ([0u16; 520], 520u32);
    // SAFETY: the handle is closed again; the buffer has the stated size.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok.then(|| std::path::PathBuf::from(from_wide(&b)))
    }
}

fn program_name(pid: u32) -> String {
    program_path(pid).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| format!("pid {pid}"))
}

/// For the log: what is on Explorer's desktop. Written once per Explorer when a wallpaper app runs but nothing was
/// found, because then the glass shows a picture that may not be on the screen.
fn log_desktop(progman: HWND) {
    fn walk(parent: HWND, depth: usize, out: &mut Vec<String>) {
        let mut c = first_child(parent);
        while let Some(ch) = c {
            c = next_sibling(ch);
            if out.len() >= 24 {
                return;
            }
            let mut r = RECT::default();
            // SAFETY: a plain window query.
            let _ = unsafe { GetWindowRect(ch, &mut r) };
            out.push(format!(
                "{}{} of {} {}x{}{}",
                ">".repeat(depth),
                window_class(ch),
                program_name(window_pid(ch)),
                r.right - r.left,
                r.bottom - r.top,
                if visible(ch.0 as isize) { "" } else { " hidden" }
            ));
            if depth < 3 {
                walk(ch, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(progman, 1, &mut out);
    log(&format!("side by side: a wallpaper app runs, but no live wallpaper was found. {}: {}", window_class(progman), out.join(", ")));
}

/// Explorer's own picture (an empty WorkerW next to the app's window) belongs below the live wallpaper. After a
/// theme or picture change it can come back on top of it.
fn uncover(progman: HWND, app: HWND, explorer: u32) {
    // SAFETY: a plain window query.
    if unsafe { GetParent(app) }.ok() != Some(progman) {
        return; // inside a WorkerW: there the picture is behind it anyway
    }
    let mut c = first_child(progman);
    while let Some(ch) = c {
        if ch == app {
            return; // reached the wallpaper first: nothing covers it
        }
        c = next_sibling(ch);
        if window_pid(ch) == explorer && visible(ch.0 as isize) && window_class(ch) == "WorkerW" && first_child(ch).is_none() {
            // SAFETY: z-order only, among the children of the desktop; async so a busy Explorer can't block us.
            let _ = unsafe {
                SetWindowPos(ch, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)
            };
            log("side by side: Windows' picture was above the live wallpaper; moved below it");
            return;
        }
    }
}

/// Ask the running wallpaper apps to attach to the desktop again, as Windows does when Explorer restarts.
fn nudge_wallpaper_apps() {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: `lp` is the pid list of the caller, alive during EnumWindows.
        let pids = unsafe { &*(lp.0 as *const Vec<u32>) };
        if pids.contains(&window_pid(h)) {
            let _ = unsafe { PostMessageW(Some(h), WM_TASKBARCREATED.get(), WPARAM(0), LPARAM(0)) };
        }
        BOOL(1)
    }
    let pids = wallpaper_pids();
    // SAFETY: `pids` outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&pids as *const Vec<u32> as isize)) };
}

/// The other way round: the user chose a picture after the live wallpaper, so Windows' picture belongs above it. true =
/// the picture shows. Only the order changes; the app keeps running.
fn cover(progman: HWND, app: HWND, explorer: u32) -> bool {
    let mut picture = None;
    let mut c = first_child(progman);
    while let Some(ch) = c {
        c = next_sibling(ch);
        if ch == app {
            if picture.is_some() {
                return true;
            }
        } else if window_pid(ch) == explorer && visible(ch.0 as isize) && window_class(ch) == "WorkerW" && first_child(ch).is_none() {
            picture = Some(ch);
        }
    }
    // SAFETY: as in `uncover`.
    if picture.is_none() || unsafe { GetParent(app) }.ok() != Some(progman) {
        return false;
    }
    unsafe { SetWindowPos(app, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) }.is_ok()
}

// ---------------------------------------------------------------- the last choice wins
//
// A picture chosen in Windows or AetherRS while a live wallpaper shows replaces it on the screen. Something chosen in
// the wallpaper app after that brings the live wallpaper back: it makes a new window or writes its settings.

struct Choice {
    /// Windows' picture as it was last seen: path, size, time.
    picture: Option<(String, u64, u64)>,
    /// A picture was chosen while these windows showed a live wallpaper.
    over: Option<(Vec<isize>, std::time::SystemTime)>,
    /// The windows of the live wallpaper, and since when.
    live: Vec<isize>,
    live_since: u64,
    next_look: u64,
}

static CHOICE: Mutex<Choice> = Mutex::new(Choice { picture: None, over: None, live: Vec::new(), live_since: 0, next_look: 0 });
/// Where live wallpapers are on the screen.
static LIVE_AT: Mutex<Vec<RECT>> = Mutex::new(Vec::new());

fn choice() -> std::sync::MutexGuard<'static, Choice> {
    CHOICE.lock().unwrap_or_else(|e| e.into_inner())
}

fn ticks() -> u64 {
    // SAFETY: a plain query.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Does a live wallpaper show where the window is that is being drawn? The one answer for taskbar, notch, panels and
/// widgets.
pub fn wallapps_live_here() -> bool {
    if !wallapps_active() {
        return false;
    }
    let at = LIVE_AT.lock().unwrap_or_else(|e| e.into_inner());
    let p = super::core_c2::MICA_ORG.get();
    // A little inside the window: shadows reach over the edge of the screen.
    let (x, y) = (p.x + 48, p.y + 24);
    at.is_empty() || at.iter().any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
}

fn windows_picture() -> (String, u64, u64) {
    let path = crate::reg::get_string("Control Panel\\Desktop", "WallPaper").unwrap_or_default();
    let (size, write) = super::core_c2::mica_wallpaper_stamp(&path);
    (path, size, write)
}

/// Windows says that the wallpaper changed. Called before the slideshow looks at it.
pub fn picture_changed() {
    let new = windows_picture();
    let old = choice().picture.replace(new.clone());
    if old.is_none_or(|o| o == new) || !(wallapps_active() || super::livewall_host::running().is_some()) {
        return;
    }
    // Slideshows and Spotlight change by themselves; nobody chose this picture. 1 = color, 0 = picture.
    let kind = crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", "BackgroundType").unwrap_or(0);
    if kind > 1 || super::slideshow::slideshow_current().is_some_and(|p| p.eq_ignore_ascii_case(&new.0)) {
        return;
    }
    // AetherRS's own live wallpaper is switched off: it would go on playing behind the picture where nobody sees it.
    if super::livewall_host::running().is_some() {
        log("wallpaper: a picture was chosen; AetherRS's live wallpaper is switched off");
        ini_write("livewall", "on", "0");
        super::livewall_host::sync();
        return;
    }
    // Wallpaper apps can set a still of their own as Windows' picture, for its colors.
    let low = new.0.to_ascii_lowercase();
    let mut c = choice();
    if low.contains("wallpaper_engine") || low.contains("lively") || ticks().saturating_sub(c.live_since) < 10_000 {
        return;
    }
    c.over = Some((c.live.clone(), std::time::SystemTime::now()));
    drop(c);
    log("wallpaper: a picture was chosen after the live wallpaper; the picture shows now");
    look_now();
}

/// Something was chosen in Settings > Live wallpaper.
pub fn live_chosen() {
    if choice().over.take().is_some() {
        log("wallpaper: a live wallpaper was chosen again");
        look_now();
    }
}

fn look_now() {
    SIDE_NEXT.store(0, Ordering::Relaxed);
    if SHELL_MODE.get() {
        poll();
    } else {
        side_tick();
    }
}

/// Keeps the windows of the live wallpaper and says whether a picture chosen later goes before them.
fn picture_first(now: &[isize]) -> bool {
    let t = ticks();
    let (since, look) = {
        let mut c = choice();
        if !now.is_empty() && now != c.live.as_slice() {
            c.live = now.to_vec();
            c.live_since = t;
        }
        let Some((seen, since)) = &c.over else { return false };
        if now.iter().any(|w| !seen.contains(w)) {
            c.over = None;
            log("wallpaper: the wallpaper app shows something new; the live wallpaper is back");
            return false;
        }
        let since = *since;
        let look = t >= c.next_look;
        if look {
            c.next_look = t + 5_000;
        }
        (since, look)
    };
    if look && app_settings_written().is_some_and(|w| w > since + std::time::Duration::from_secs(2)) {
        choice().over = None;
        log("wallpaper: something was chosen in the wallpaper app; the live wallpaper is back");
        return false;
    }
    true
}

/// When a running wallpaper app last wrote its settings: Wallpaper Engine next to its program, Lively in the user's
/// folder.
fn app_settings_written() -> Option<std::time::SystemTime> {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for pid in wallpaper_pids() {
        let Some(p) = program_path(pid) else { continue };
        let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if matches!(name.as_str(), "wallpaper32.exe" | "wallpaper64.exe") {
            files.push(p.with_file_name("config.json"));
        } else if name.starts_with("lively") {
            if let Some(d) = std::env::var_os("LOCALAPPDATA") {
                files.push(std::path::Path::new(&d).join("Lively Wallpaper").join("WallpaperLayout.json"));
            }
        }
    }
    files.iter().filter_map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).max()
}

fn set_live_at(r: Vec<RECT>) -> bool {
    let mut at = LIVE_AT.lock().unwrap_or_else(|e| e.into_inner());
    let new = *at != r;
    *at = r;
    new
}

/// One log line per Explorer about a wallpaper that was not found.
static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Called every two seconds; looks each time while a hand-over is recent, otherwise every five seconds or so.
pub fn side_tick() {
    if choice().picture.is_none() {
        let p = windows_picture();
        choice().picture = Some(p);
    }
    if SHELL_MODE.get() || !WALLPAPER_APPS.load(Ordering::Relaxed) {
        SIDE_LIVE.store(false, Ordering::Relaxed);
        return;
    }
    let now = ticks();
    if now < SIDE_NEXT.load(Ordering::Relaxed) {
        return;
    }
    // The shell window is Explorer's desktop; a window of the same class can belong to somebody else.
    // SAFETY: plain queries.
    let shell = unsafe { GetShellWindow() };
    let progman = if shell.0.is_null() { unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default() } else { shell };
    let explorer = if progman.0.is_null() { 0 } else { window_pid(progman) };
    let found = if explorer != 0 { side_wallpapers(progman, explorer) } else { Vec::new() };
    let ids: Vec<isize> = found.iter().map(|f| f.0 .0 as isize).collect();
    let picture = picture_first(&ids);
    let mut shown: Vec<RECT> = Vec::new();
    for (app, rc) in &found {
        if !picture {
            uncover(progman, *app, explorer);
        } else if cover(progman, *app, explorer) {
            continue;
        }
        shown.push(*rc);
    }
    let live = !shown.is_empty();
    let there = !found.is_empty();
    let (nudge, pending) = {
        let mut s = SIDE.lock().unwrap_or_else(|e| e.into_inner());
        let ready = explorer != 0;
        let n = ready && s.step(now, explorer, there, || !FULLSCREEN.get() && !wallpaper_pids().is_empty());
        (n, !ready || s.pending(now))
    };
    SIDE_NEXT.store(now + if pending { 1_000 } else { 5_000 }, Ordering::Relaxed);
    if nudge {
        log("side by side: the live wallpaper did not come back after Explorer started; asked it to attach again");
        nudge_wallpaper_apps();
    }
    if !there && !pending && explorer != 0 && TOLD.swap(explorer, Ordering::Relaxed) != explorer && !wallpaper_pids().is_empty() {
        log_desktop(progman);
    }
    let moved = set_live_at(shown);
    let was = SIDE_LIVE.swap(live, Ordering::Relaxed);
    if was != live || (live && moved) {
        if live {
            for (app, rc) in &found {
                log(&format!(
                    "side by side: live wallpaper on Explorer's desktop: {} of {} at {},{} {}x{}",
                    window_class(*app), program_name(window_pid(*app)), rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top
                ));
            }
        } else {
            log("side by side: live wallpaper gone");
            let _ = super::core_c4::mica_reload_wallpaper_if_changed(true, true);
        }
        DESK_Z_DIRTY.set(true);
        invalidate_pills(true, true);
        super::notch::notch_invalidate();
    }
}
