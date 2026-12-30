//! The room the taskbar keeps free on the screen: an app bar beside Explorer, the work area as the shell.

use windows::Win32::UI::Shell::{ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA};
use aether_shell_rt::ids::WM_APPBAR;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{AB_REG, QUITTING, SHELL_MODE, explorer_up};
use aether_shell_rt::win::{HI, MSG};

fn reserve_h() -> i32 {
    super::hide::space(crate::features::bar_place::main_reserved())[0]
}

/// The last AppBar rectangle that was sent (SETPOS with the same one is skipped, so that ABN_POSCHANGED doesn't go on
/// forever).
static AB_LAST_RC: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// The last `uEdge` registered for `AB_MAIN_WND`. Changing edges (e.g. `ABE_BOTTOM` -> `ABE_TOP` when
/// switching to Side-by-Side Split) re-registers via `ABM_REMOVE` + `ABM_NEW` so Explorer always updates
/// the work area for the new edge cleanly.
static AB_LAST_EDGE: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
/// Reentrancy guard: `SHAppBarMessage(ABM_SETPOS)` synchronously dispatches `ABN_POSCHANGED`.
static AB_IN_SETPOS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Dedicated visible-but-transparent (alpha=0, click-through) AppBar proxy windows so Windows 11's
/// `explorer.exe` AppBar manager always sees `IsWindowVisible(h) == TRUE` and matching `GetWindowRect(h)`
/// for BOTH primary (top/bottom/left/right) and secondary (the dock in Split mode) AppBars.
static AB_MAIN_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static AB_EXTRA_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// The edge `AB_EXTRA_WND` is registered at.
static AB_EXTRA_REG: SyncCell<Cell<Option<u32>>> = SyncCell::new(Cell::new(None));
static AB_EXTRA_LAST_RC: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// Work area recorded right before the last forced AppBar change, so `refit_after_appbar()` compares
/// against the real previous work area instead of `tmon.monitor` (which otherwise remapped centered
/// restored windows unexpectedly on theme switches).
static AB_PENDING_OLD_WORK: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// (start of the time window, number of changes, pause until): guards against a loop over the work area.
static WA_GUARD: SyncCell<Cell<(u64, u32, u64)>> = SyncCell::new(Cell::new((0, 0, 0)));

unsafe extern "system" fn appbar_proxy_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_APPBAR {
        let msg = MSG.get();
        if !msg.0.is_null() {
            let _ = PostMessageW(Some(msg), WM_APPBAR, wp, lp);
        }
        return LRESULT(0);
    }
    DefWindowProcW(h, m, wp, lp)
}

fn app_bar_proxy_create() -> HWND {
    use std::sync::Once;
    use windows::Win32::UI::WindowsAndMessaging::{RegisterClassExW, WNDCLASSEXW};
    static REG: Once = Once::new();
    REG.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(appbar_proxy_proc),
            hInstance: HI.get(),
            lpszClassName: w!("AetherRSAppBarProxy"),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassExW(&wc);
        }
    });
    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("AetherRSAppBarProxy"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default()
}

fn app_bar_main_ensure() -> HWND {
    let cur = AB_MAIN_WND.get();
    if !cur.0.is_null() && unsafe { IsWindow(Some(cur)) }.as_bool() {
        return cur;
    }
    let h = app_bar_proxy_create();
    AB_MAIN_WND.set(h);
    h
}

/// Re-register `AB_MAIN_WND` with Explorer whenever its AppBar edge changes so Windows 11 never leaves
/// stale edge state (e.g. `top=0` after switching from bottom Dock to Split Top+Dock).
fn app_bar_ensure_edge(edge: u32) {
    let h = app_bar_main_ensure();
    if h.0.is_null() {
        return;
    }
    let prev = AB_LAST_EDGE.get();
    if AB_REG.get() && prev != u32::MAX && prev != edge {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        crate::features::explorer_bar::explorer_appbar_msg(ABM_REMOVE, &mut ab);
        ab.uCallbackMessage = WM_APPBAR;
        let ok = crate::features::explorer_bar::explorer_appbar_msg(ABM_NEW, &mut ab) != 0;
        AB_REG.set(ok);
        AB_LAST_RC.set(RECT::default());
        crate::log::log(&format!("AppBar: edge switch {} -> {} ABM_NEW ok={}", prev, edge, ok));
    }
    if AB_REG.get() {
        AB_LAST_EDGE.set(edge);
    }
}

fn app_bar_extra_ensure() -> HWND {
    let cur = AB_EXTRA_WND.get();
    if !cur.0.is_null() && unsafe { IsWindow(Some(cur)) }.as_bool() {
        return cur;
    }
    let h = app_bar_proxy_create();
    AB_EXTRA_WND.set(h);
    h
}

fn app_bar_extra_remove() {
    let h = AB_EXTRA_WND.get();
    if AB_EXTRA_REG.get().is_some() && !h.0.is_null() {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        crate::features::explorer_bar::explorer_appbar_msg(ABM_REMOVE, &mut ab);
    }
    AB_EXTRA_REG.set(None);
    AB_EXTRA_LAST_RC.set(RECT::default());
}

/// Takes the second registration back. True when there was one.
fn app_bar_extra_end() -> bool {
    let was = AB_EXTRA_REG.get().is_some();
    if was {
        app_bar_extra_remove();
    }
    was
}

/// Keeps `reserve` pixels free for the dock at its edge, beside the upper bar. True when something changed.
fn app_bar_extra_set(mon: RECT, edge: u32, reserve: i32, force: bool) -> bool {
    if reserve <= 0 {
        return app_bar_extra_end();
    }
    if AB_EXTRA_REG.get().is_some_and(|e| e != edge) {
        app_bar_extra_remove(); // the same as for the first one: another edge is another registration
    }
    let h = app_bar_extra_ensure();
    if h.0.is_null() {
        return false;
    }
    if AB_EXTRA_REG.get().is_none() {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        if crate::features::explorer_bar::explorer_appbar_msg(ABM_NEW, &mut ab) == 0 {
            return false;
        }
        AB_EXTRA_REG.set(Some(edge));
        AB_EXTRA_LAST_RC.set(RECT::default());
    }
    if force {
        AB_EXTRA_LAST_RC.set(RECT::default());
    }
    let sh = mon.bottom;
    let mut ab = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uEdge: edge,
        rc: match edge {
            ABE_LEFT => RECT { right: mon.left + reserve, ..mon },
            ABE_RIGHT => RECT { left: mon.right - reserve, ..mon },
            _ => RECT { top: sh - reserve, ..mon },
        },
        ..Default::default()
    };
    crate::features::explorer_bar::explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
    let want = match edge {
        ABE_LEFT => RECT { right: ab.rc.left + reserve, ..ab.rc },
        ABE_RIGHT => RECT { left: ab.rc.right - reserve, ..ab.rc },
        _ => {
            let (top, bottom) = crate::ui_logic::w12_appbar_bottom_span(sh, ab.rc.bottom, reserve);
            RECT { top, bottom, ..mon }
        }
    };
    if !unsafe { EqualRect(&AB_EXTRA_LAST_RC.get(), &want) }.as_bool() {
        ab.rc = want;
        crate::features::explorer_bar::explorer_appbar_msg(ABM_SETPOS, &mut ab);
        AB_EXTRA_LAST_RC.set(want);
        crate::log::log(&format!(
            "AppBar extra: SETPOS edge={} x={}..{} y={}..{}",
            edge, want.left, want.right, want.top, want.bottom
        ));
        return true;
    }
    false
}

/// Shell mode: there is no Explorer to manage app bars, so the work area of the main screen is set directly. No
/// broadcast without a change: WM_SETTINGCHANGE causes a new layout.
pub(crate) fn shell_work_area(reserve: bool) {
    shell_work_area_ex(reserve, false);
}

/// Like `shell_work_area`, but when `force == true` (theme switch, settings reload, DPI/display change):
/// resets `WA_GUARD` so intentional AetherRS changes are never blocked for 10 s, and still clamps any
/// non-fullscreen window overlapping the reserved bar region even if `cur == r`.
fn shell_work_area_ex(reserve: bool, force: bool) {
    if force {
        WA_GUARD.set((0, 0, 0));
    }
    super::mirror::work_areas_ex(reserve, force);
    let mon = crate::shell::monitors::target_monitor().monitor;
    let mut r = mon;
    if reserve {
        let [bottom, top, left, right] = super::hide::space(crate::features::bar_place::all_reserved());
        r.top += top;
        r.bottom -= bottom;
        r.left += left;
        r.right -= right;
    }
    let mut cur = RECT::default();
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut cur as *mut RECT as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if got && unsafe { EqualRect(&cur, &r) }.as_bool() {
        if force && reserve {
            let snap = super::fit::snapshot_monitor_windows(mon);
            super::fit::apply_monitor_windows(&snap, cur, r, true);
        }
        return;
    }
    // Loop guard (only for non-forced external bounce-backs): when something else keeps fighting the work area,
    // stop insisting for 10 s. Intentional theme/settings/DPI changes pass `force = true` and bypass this.
    if !force {
        let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let (t0, n, until) = WA_GUARD.get();
        if now < until {
            return;
        }
        let (t0, n) = if now.saturating_sub(t0) > 3000 { (now, 0u32) } else { (t0, n) };
        if n >= 4 {
            WA_GUARD.set((now, 0, now + 10_000));
            crate::log::log("work area: changed by another program again and again, AetherRS leaves it alone for 10 s");
            return;
        }
        WA_GUARD.set((t0, n + 1, 0));
    }
    // Snapshot windows BEFORE the work area changes so we preserve original rects and invisible borders.
    let snap = got.then(|| super::fit::snapshot_monitor_windows(mon));
    let set_ok = unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut std::ffi::c_void),
            SPIF_SENDCHANGE,
        )
    }
    .is_ok();
    if let (Some(snap), true) = (snap, set_ok) {
        super::fit::apply_monitor_windows(&snap, cur, r, force || reserve);
    }
}

/// Sets the app bar's position (honoring external loop-guard).
pub(crate) fn app_bar_set_pos() {
    app_bar_set_pos_ex(false);
}

/// Sets the app bar's position on an intentional theme/settings/mode/DPI/display change (bypasses loop-guard
/// and refits windows cleanly in both Shell mode and Side-by-Side mode).
pub(crate) fn app_bar_set_pos_force() {
    app_bar_set_pos_ex(true);
}

fn app_bar_set_pos_ex(force: bool) {
    if SHELL_MODE.get() && !explorer_up() {
        shell_work_area_ex(true, force);
        return;
    }
    if !AB_REG.get() {
        // Without a registered AppBar the dock is still shown; the work area is reserved through SPI, so that
        // maximized windows don't cover it.
        shell_work_area_ex(true, force);
        return;
    }
    // While Explorer runs, the work area is ONLY set through the AppBar (Explorer overwrites SPI_SETWORKAREA).
    // Guard against synchronous ABN_POSCHANGED reentrancy while updating primary + secondary AppBars.
    if AB_IN_SETPOS.get() {
        return;
    }
    AB_IN_SETPOS.set(true);
    struct InSetPosGuard;
    impl Drop for InSetPosGuard {
        fn drop(&mut self) {
            AB_IN_SETPOS.set(false);
        }
    }
    let _in_setpos = InSetPosGuard;

    // Snapshot windows before ABM_SETPOS so theme/bar changes also refit restored & custom-titlebar windows cleanly.
    let tmon = crate::shell::monitors::target_monitor();
    let mon = tmon.monitor;
    let old_work = tmon.work;
    let snap = force.then(|| super::fit::snapshot_monitor_windows(mon));
    if force {
        AB_LAST_RC.set(RECT::default());
    }
    let main_ab = app_bar_main_ensure();
    if main_ab.0.is_null() {
        shell_work_area_ex(true, force);
        return;
    }
    let [bottom_res, over, left, right] = super::hide::space(crate::features::bar_place::main_reserved());
    let mut updated = false;
    if left + right > 0 && !crate::features::bar_place::bar_on_top() {
        updated |= app_bar_extra_end();
        let edge = if left > 0 { ABE_LEFT } else { ABE_RIGHT };
        app_bar_ensure_edge(edge);
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main_ab,
            uEdge: edge,
            rc: RECT {
                left: if left > 0 { mon.left } else { mon.right - right },
                top: mon.top,
                right: if left > 0 { mon.left + left } else { mon.right },
                bottom: mon.bottom,
            },
            ..Default::default()
        };
        crate::features::explorer_bar::explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
        if left > 0 {
            ab.rc.right = ab.rc.left + left;
        } else {
            ab.rc.left = ab.rc.right - right;
        }
        let rc = ab.rc;
        if rc != AB_LAST_RC.get() {
            crate::features::explorer_bar::explorer_appbar_msg(ABM_SETPOS, &mut ab);
            AB_LAST_RC.set(rc);
            updated = true;
        }
    } else if crate::features::bar_place::bar_on_top() {
        // Reserve the top bar on `AB_MAIN_WND`; when "Top bar and dock" (`MODE_SPLIT`) is active, also
        // reserve the dock via `AB_EXTRA_WND` so BOTH edges stay clear of windows.
        let top_edge = windows::Win32::UI::Shell::ABE_TOP;
        app_bar_ensure_edge(top_edge);
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main_ab,
            uEdge: top_edge,
            rc: RECT { left: mon.left, top: mon.top, right: mon.right, bottom: mon.top + over },
            ..Default::default()
        };
        crate::features::explorer_bar::explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
        ab.rc.bottom = ab.rc.top + over;
        let rc = ab.rc;
        if !unsafe { EqualRect(&AB_LAST_RC.get(), &rc) }.as_bool() {
            crate::features::explorer_bar::explorer_appbar_msg(ABM_SETPOS, &mut ab);
            AB_LAST_RC.set(rc);
            updated = true;
            crate::log::log(&format!(
                "AppBar: SETPOS top={} bottom={} (result {}..{})",
                rc.top, rc.bottom, ab.rc.top, ab.rc.bottom
            ));
        }
        let (edge, reserve) = match (left, right) {
            (1.., _) => (ABE_LEFT, left),
            (_, 1..) => (ABE_RIGHT, right),
            _ => (ABE_BOTTOM, bottom_res),
        };
        updated |= app_bar_extra_set(mon, edge, reserve, force);
    } else {
        updated |= app_bar_extra_end();
        app_bar_ensure_edge(ABE_BOTTOM);
        let sh = mon.bottom;
        let reserve = reserve_h();
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main_ab,
            uEdge: ABE_BOTTOM,
            rc: RECT { left: mon.left, top: sh - reserve, right: mon.right, bottom: sh },
            ..Default::default()
        };
        crate::features::explorer_bar::explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
        let shift = (sh - ab.rc.bottom).max(0);
        let (want_top, want_bottom) = crate::ui_logic::w12_appbar_bottom_span(sh, ab.rc.bottom, reserve);
        let want = RECT { left: mon.left, top: want_top, right: mon.right, bottom: want_bottom };
        let last = AB_LAST_RC.get();
        if !unsafe { EqualRect(&last, &want) }.as_bool() {
            ab.rc = want;
            crate::features::explorer_bar::explorer_appbar_msg(ABM_SETPOS, &mut ab);
            AB_LAST_RC.set(want);
            updated = true;
            crate::log::log(&format!(
                "AppBar: SETPOS top={} bottom={} (Explorer shift={} px, result top={})",
                want.top, want.bottom, shift, ab.rc.top
            ));
        }
    }
    if updated {
        let w = crate::shell::monitors::target_monitor().work;
        crate::log::log(&format!("AppBar: work=[{}..{}] mon=[{}..{}]", w.top, w.bottom, mon.top, mon.bottom));
    }
    if let Some(snap) = snap {
        let new_work = crate::shell::monitors::target_monitor().work;
        if updated || new_work != old_work {
            super::fit::apply_monitor_windows(&snap, old_work, new_work, true);
            AB_PENDING_OLD_WORK.set(old_work);
            // Explorer commits AppBar work-area changes asynchronously on its own thread; schedule a
            // fallback refit pass only when the bar geometry/work area actually changed.
            let msg = MSG.get();
            if !msg.0.is_null() {
                unsafe { SetTimer(Some(msg), aether_shell_rt::ids::T_WA_REFIT as usize, 450, None) };
            }
        } else {
            // Color/glass-only theme switch where work area did not move: only clamp windows that
            // genuinely overlap the reserved bar strip, never disturb unrelated restored windows.
            super::fit::apply_monitor_windows(&snap, old_work, new_work, true);
        }
    }
    super::mirror::work_areas_ex(true, force);
}

/// Follow-up work-area window refit for Side-by-Side AppBar transitions (fired once by `T_WA_REFIT`).
pub fn refit_after_appbar() {
    let msg = MSG.get();
    if !msg.0.is_null() {
        let _ = unsafe { KillTimer(Some(msg), aether_shell_rt::ids::T_WA_REFIT as usize) };
    }
    if QUITTING.get() {
        return;
    }
    let tmon = crate::shell::monitors::target_monitor();
    let prev_work = AB_PENDING_OLD_WORK.replace(RECT::default());
    let old_work = if prev_work.right > prev_work.left && prev_work.bottom > prev_work.top {
        prev_work
    } else {
        tmon.work
    };
    let snap = super::fit::snapshot_monitor_windows(tmon.monitor);
    super::fit::apply_monitor_windows(&snap, old_work, tmon.work, true);
    super::mirror::work_areas_ex(true, true);
}

/// The UWP host's hidden Explorer has left: the AppBar registration with it is gone, and shell mode
/// reserves the work area itself again.
pub fn app_bar_after_explorer() {
    app_bar_extra_remove();
    AB_REG.set(false);
    AB_LAST_RC.set(RECT::default());
    AB_LAST_EDGE.set(u32::MAX);
    WA_GUARD.set((0, 0, 0));
    shell_work_area(true);
}

/// The UWP host's hidden Explorer is ready: register the AetherRS bar with it from scratch.
pub fn app_bar_register_new_explorer() {
    app_bar_extra_remove();
    AB_REG.set(false);
    AB_LAST_RC.set(RECT::default());
    AB_LAST_EDGE.set(u32::MAX);
    app_bar_register();
}

/// Explorer has gone for good: what was arranged with its taskbar is void.
pub fn forget_explorer_taskbar() {
    crate::features::explorer_bar::forget();
    app_bar_extra_remove();
    AB_REG.set(false);
    AB_LAST_RC.set(RECT::default());
    AB_LAST_EDGE.set(u32::MAX);
}

/// Registers the app bar.
pub fn app_bar_register() {
    if SHELL_MODE.get() && !explorer_up() {
        shell_work_area(true);
        return;
    }
    if !AB_REG.get() {
        let h = app_bar_main_ensure();
        if h.0.is_null() {
            shell_work_area(true);
            return;
        }
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            uCallbackMessage: WM_APPBAR,
            ..Default::default()
        };
        let ok = crate::features::explorer_bar::explorer_appbar_msg(ABM_NEW, &mut ab) != 0;
        AB_REG.set(ok);
        AB_LAST_RC.set(RECT::default());
        AB_LAST_EDGE.set(u32::MAX);
        crate::log::log(&format!("AppBar: ABM_NEW ok={}", ok));
    }
    app_bar_set_pos();
}

/// Removes the app bar.
pub fn app_bar_remove() {
    if SHELL_MODE.get() && !explorer_up() {
        shell_work_area(false);
        return;
    }
    app_bar_extra_remove();
    let h = AB_MAIN_WND.get();
    if AB_REG.get() && !h.0.is_null() {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        crate::features::explorer_bar::explorer_appbar_msg(ABM_REMOVE, &mut ab);
        AB_REG.set(false);
        AB_LAST_RC.set(RECT::default());
        AB_LAST_EDGE.set(u32::MAX);
    }
    // The work area may have been reserved through SPI_SETWORKAREA (app_bar_set_pos); give it back at the end.
    shell_work_area(false);
}
