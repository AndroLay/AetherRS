//! Wallpaper programs (Wallpaper Engine, Lively, and similar) in shell mode.
//!
//! These programs send 0x052C to the "Progman" window, then look for a "WorkerW" window to put their wallpaper in:
//! - classic: the top-level window that holds a "SHELLDLL_DefView" child, then the next top-level "WorkerW" after it;
//! - Windows 11 24H2 and later: a "WorkerW" child of Progman (some put their own window straight into Progman instead).
//!
//! On 0x052C AetherRS offers both, all hidden: a "WorkerW" holding an empty "SHELLDLL_DefView" child, an empty top-level
//! "WorkerW" right below it, and a "WorkerW" child of the desktop. While a program's window is in one of them, the desktop
//! (icons, see-through wallpaper at alpha 1/255 so that clicks still land) moves to an interim window above it. When none is
//! left, the desktop moves back to the shell window. `[shell] wallpaperapps=0` turns this off.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWL_EXSTYLE, GWL_STYLE, GetParent, GetShellWindow, GetWindowLongPtrW, HWND_BOTTOM, KillTimer,
    SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_HIDE, SetParent, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WS_CHILD,
    WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK, DESK_Z_DIRTY, SHELL_MODE, WM_TASKBARCREATED, explorer_up};
use aether_shell_rt::win::MSG;
use aether_shell_rt::window_identity::window_class;
use super::choice::picture_first;
use super::programs::{covers_screen, program_name, set_live_at, wallpaper_pids};
use super::stack::{begin_reorder, log_z_diagnostics, wallapps_keep_below, z_stack_needs_repair};
use super::windows::{
    alive, create, first_child, has_live_child, hw, new_container, next_sibling, register_classes, set_active, st, virt,
    visible, window_pid,
};

/// `[shell] wallpaperapps` (read by `aether_shell_rt::settings`).
static WALLPAPER_APPS: AtomicBool = AtomicBool::new(true);
const WM_SPAWN_WORKER: u32 = 0x052C;
pub(super) const TIMER_ID: usize = 0x5741;
const POLL_MS: u32 = 800;
const POLL_LIVE_MS: u32 = 1000;

/// Moves the desktop to a new window above the wallpaper (and returns the old one), and back to a window.
static DESKTOP: std::sync::OnceLock<(fn() -> Option<HWND>, fn(HWND))> = std::sync::OnceLock::new();

/// Said once at the start, before the desktop window exists: the desktop calls this feature, not the other way round.
pub fn use_desktop(to_new: fn() -> Option<HWND>, back_to: fn(HWND)) {
    let _ = DESKTOP.set((to_new, back_to));
}

/// `[shell] wallpaperapps`: wallpaper programs may show their picture behind the icons.
pub fn allowed() -> bool {
    WALLPAPER_APPS.load(Ordering::Relaxed)
}

pub fn set_allowed(on: bool) {
    WALLPAPER_APPS.store(on, Ordering::Relaxed);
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

/// `[shell] wallpaperapps` changed (settings reload).
pub fn wallapps_settings_changed() {
    poll();
}

/// The UWP host is about to lend the shell slot to Explorer (or the shell stops): the desktop goes back to the
/// shell window first. Containers stay; the next poll brings the live wallpaper back when possible.
pub fn wallapps_leave_live() {
    leave_live();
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

pub(super) fn poll() {
    let r = virt();
    let me = std::process::id();
    // SAFETY: plain window query.
    let shell = unsafe { GetShellWindow() };
    let ours = !shell.0.is_null() && window_pid(shell) == me;
    let enabled = WALLPAPER_APPS.load(Ordering::Relaxed)
        && SHELL_MODE.get()
        && ours
        && !explorer_up();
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
        crate::shell::hooks::invalidate_pills(true, true);
        crate::shell::notch::notch_invalidate();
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
            super::pills::pills_to_desk(Some(live_h));
            crate::shell::hooks::apply_pills(false);
            crate::shell::hooks::invalidate_pills(false, true);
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
pub(super) fn enter_live() {
    super::picture::remember_static_wallpaper();
    set_active(true);
    match DESKTOP.get().and_then(|d| (d.0)()) {
        Some(shell) => {
            let live = DESK.get();
            let mut s = st();
            s.live = live.0 as isize;
            s.shell = shell.0 as isize;
            drop(s);
            // Keep desktop widgets cleanly above the live wallpaper layer!
            super::pills::pills_to_desk(Some(live));
            crate::shell::hooks::apply_pills(false);
            crate::shell::hooks::invalidate_pills(true, true);
            log("wallpaper apps: live wallpaper attached under WorkerW overlay (widgets preserved)");
        }
        None => set_active(false),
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
    set_active(false);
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
        if let Some(d) = DESKTOP.get() {
            (d.1)(hw(shell));
        }
        let _ = unsafe { ShowWindow(hw(shell), SW_SHOWNA) };
    }
    if alive(live) && DESK.get() != hw(live) {
        // SAFETY: our own interim desktop window, no longer in use.
        let _ = unsafe { DestroyWindow(hw(live)) };
    }
    // Restore static wallpaper backdrop, Mica tint, and desktop widget Z-order cleanly.
    let _ = crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, true);
    super::pills::pills_to_desk(None);
    crate::shell::hooks::apply_pills(false);
    crate::shell::hooks::invalidate_pills(true, true);
    log("wallpaper apps: live wallpaper stopped; restored static wallpaper & widgets on shell desktop");
}

/// For the log: what is on Explorer's desktop. Written once per Explorer when a wallpaper app runs but nothing was
/// found, because then the glass shows a picture that may not be on the screen.
pub(super) fn log_desktop(progman: HWND) {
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
pub(super) fn uncover(progman: HWND, app: HWND, explorer: u32) {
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

/// The other way round: the user chose a picture after the live wallpaper, so Windows' picture belongs above it. true =
/// the picture shows. Only the order changes; the app keeps running.
pub(super) fn cover(progman: HWND, app: HWND, explorer: u32) -> bool {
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

/// Ask the running wallpaper apps to attach to the desktop again, as Windows does when Explorer restarts.
pub(super) fn nudge_wallpaper_apps() {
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
