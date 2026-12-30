//! The order of the windows at the bottom: desktop with icons, live wallpaper, shell window. Windows keeps the shell window at
//! the very bottom, so the desktop moves to a window of its own above the wallpaper.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GetShellWindow, GetWindow, HWND_BOTTOM, IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSIZE, SetWindowPos,
};
use aether_shell_rt::prefs::DESK_LAYER;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{FULLSCREEN, SHELL_MODE};
use super::windows::{alive, first_child, hw, next_sibling, st, visible, wallapps_active};

/// True while `wallapps` itself is repositioning `live` / `tops` so `WM_WINDOWPOSCHANGING` allows our exact anchor.
static REORDERING: AtomicBool = AtomicBool::new(false);

/// The desktop windows are being put in order right now.
pub(super) fn reordering() -> bool {
    REORDERING.load(Ordering::Acquire)
}

/// Holds what it was before: moving one window can begin another reordering on the way.
pub(super) struct ReorderGuard(pub(super) bool);

impl Drop for ReorderGuard {
    fn drop(&mut self) {
        REORDERING.store(self.0, Ordering::Release);
    }
}

pub(super) fn begin_reorder() -> ReorderGuard {
    ReorderGuard(REORDERING.swap(true, Ordering::AcqRel))
}

/// Throttle Z-order diagnostic logs to avoid spamming `boot.log`.
static LAST_DIAG_TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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
    if let Some(lp) = super::pills::lowest_visible_widget_pill() {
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
pub(super) fn z_stack_needs_repair(live: HWND, attached: &[isize]) -> bool {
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
        } else if super::pills::is_top_pill_wnd(cur) && unsafe { IsWindowVisible(cur) }.as_bool() {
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
pub(super) fn log_z_diagnostics(tag: &str, live: HWND) {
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
        } else if super::pills::is_top_pill_wnd(cur) {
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
