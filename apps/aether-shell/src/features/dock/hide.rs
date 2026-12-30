//! Taskbar & Top Bar visibility state machine (`[shell] barhide`, `[shell] topbarhide`):
//! - `0` (**Always Visible**): reserves AppBar space, always topmost, never hides or dodges.
//! - `1` (**Auto Hide**): hides even on an empty desktop; revealed by a 2px edge activation strip, hover, or popups.
//! - `2` (**Dodge Windows**): stays visible on an empty desktop and whenever no visible window on the same monitor
//!   overlaps the bar; smoothly dodges when any normal, maximized, snapped, tiled, or stacked window intersects it.
//! - `3` (**Windows Can Cover**): does not reserve AppBar space, does not dodge or auto-hide; sits beneath normal
//!   windows (`HWND_NOTOPMOST`) until edge activation / popup / shortcut temporarily lifts it to `HWND_TOPMOST`.
//!
//! In `Top bar and dock` mode (`MODE_SPLIT`), Slot 0 drives the Dock (`barhide` / `barhidedelay`) and Slot 1 drives
//! the Top Bar (`topbarhide` / `topbarhidedelay`) completely independently.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint, MonitorFromWindow};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;
use aether_shell_rt::bar::{MODE_SPLIT, NBOTTOM, PANEL_OPEN, PILLS, POP_OPEN, Pill};
use aether_shell_rt::prefs::{
    BAR_EDGE_ACT, BAR_HIDE_DELAY, BAR_HIDE_TOP, BAR_SHOW_DELAY, MODE, TOP_BAR_EDGE_ACT, TOP_BAR_HIDE_DELAY,
    TOP_BAR_SHOW_DELAY,
};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{FULLSCREEN, FULLSCREEN_START_PEEK, QUITTING};
use aether_shell_rt::window_identity::is_our_window;
use crate::features::desktop::window::DESK_INTERIM_CLASS_NAME;
use crate::features::dock::state::DRAG_ON;
use crate::features::panel_area::ids::START_CONTEXT_MENU_OPEN;
use super::hide_edge::{lines_sync, mouse_near};

/// Width of the invisible edge-activation strip in physical pixels.
pub(super) const PX: i32 = 2;
/// How long a hidden/covered taskbar stays raised when a program requests attention.
const ATTENTION: u64 = 4000;
const SLIDE: f32 = 150.0;

const VIS_ALWAYS: i32 = 0;
const VIS_AUTOHIDE: i32 = 1;
const VIS_DODGE: i32 = 2;
const VIS_COVER: i32 = 3;

/// Main taskbar / Dock visibility mode (`0..=3`).
pub static BAR_HIDE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

#[derive(Clone, Copy)]
struct SlotState {
    /// Slide progress: `0.0` = fully in place, `1.0` = fully hidden off-edge.
    at: f32,
    /// Target hidden state (used for `VIS_AUTOHIDE` & `VIS_DODGE`).
    hide: bool,
    /// Temporarily lifted to `HWND_TOPMOST` (used for `VIS_COVER`).
    raised: bool,
    /// Last timestamp (ms) the slot had an active reason to stay visible/raised.
    last: u64,
    /// Attention reveal deadline (ms).
    until: u64,
    /// Timestamp when the pointer first touched this slot's edge strip (for `show_delay > 0`).
    edge_since: u64,
}

impl SlotState {
    const fn new() -> Self {
        Self { at: 0.0, hide: false, raised: false, last: 0, until: 0, edge_since: 0 }
    }
}

/// Slot 0 = main taskbar / Dock; Slot 1 = Top Bar (only active in `MODE_SPLIT`).
static SLOTS: SyncCell<Cell<[SlotState; 2]>> = SyncCell::new(Cell::new([SlotState::new(), SlotState::new()]));
static TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// The running timer and its interval (ms).
static TIMER: SyncCell<Cell<(usize, u32)>> = SyncCell::new(Cell::new((0, 0)));
#[inline]
pub(super) fn is_split_mode() -> bool {
    MODE.get() == MODE_SPLIT
}

#[inline]
fn slot_of_pill(pi: i32) -> usize {
    if is_split_mode() && pi == 2 { 1 } else { 0 }
}

/// Visibility mode (`0..=3`) active for pill `pi`.
#[inline]
fn mode_for_pill(pi: i32) -> i32 {
    if pi < 0 || pi >= NBOTTOM {
        return VIS_ALWAYS;
    }
    if is_split_mode() && pi == 2 {
        BAR_HIDE_TOP.get().clamp(VIS_ALWAYS, VIS_COVER)
    } else {
        BAR_HIDE.get().clamp(VIS_ALWAYS, VIS_COVER)
    }
}

#[inline]
fn mode_for_slot(slot: usize) -> i32 {
    if slot == 1 {
        if is_split_mode() {
            BAR_HIDE_TOP.get().clamp(VIS_ALWAYS, VIS_COVER)
        } else {
            VIS_ALWAYS
        }
    } else {
        BAR_HIDE.get().clamp(VIS_ALWAYS, VIS_COVER)
    }
}

#[inline]
fn delay_for_slot(slot: usize) -> u64 {
    if slot == 1 {
        TOP_BAR_HIDE_DELAY.get().clamp(100, 2000)
    } else {
        BAR_HIDE_DELAY.get().clamp(100, 2000)
    }
}

#[inline]
fn show_delay_for_slot(slot: usize) -> u64 {
    if slot == 1 {
        TOP_BAR_SHOW_DELAY.get().clamp(0, 1000)
    } else {
        BAR_SHOW_DELAY.get().clamp(0, 1000)
    }
}

#[inline]
fn edge_act_for_slot(slot: usize) -> bool {
    if slot == 1 {
        TOP_BAR_EDGE_ACT.get()
    } else {
        BAR_EDGE_ACT.get()
    }
}

/// True when any active taskbar surface uses Auto Hide, Dodge Windows, or Windows Can Cover.
pub fn on() -> bool {
    BAR_HIDE.get() != VIS_ALWAYS || (is_split_mode() && BAR_HIDE_TOP.get() != VIS_ALWAYS)
}

/// True when pill `pi` is in `Windows Can Cover` mode and should currently stay beneath normal windows.
pub fn cover_below(pi: i32) -> bool {
    if pi < 0 || pi >= NBOTTOM || mode_for_pill(pi) != VIS_COVER {
        return false;
    }
    let slot = slot_of_pill(pi);
    !SLOTS.get()[slot].raised
}

/// Screen space kept free for `[bottom, top, left, right]` pixels of taskbar.
/// In `Top bar and dock` mode, top and bottom edges respect their own visibility modes independently.
pub fn space(kept: [i32; 4]) -> [i32; 4] {
    if is_split_mode() {
        let mut out = kept;
        if BAR_HIDE.get() != VIS_ALWAYS {
            out[0] = out[0].min(PX);
        }
        if BAR_HIDE_TOP.get() != VIS_ALWAYS {
            out[1] = out[1].min(PX);
        }
        if BAR_HIDE.get() != VIS_ALWAYS {
            out[2] = out[2].min(PX);
            out[3] = out[3].min(PX);
        }
        out
    } else if BAR_HIDE.get() != VIS_ALWAYS {
        kept.map(|k| k.min(PX))
    } else {
        kept
    }
}

/// Neither fully in place nor completely gone (any slot currently sliding).
pub fn moving() -> bool {
    let st = SLOTS.get();
    st[0].at > 0.0 || (is_split_mode() && st[1].at > 0.0)
}

/// True when pill `pi` has finished sliding off-screen.
pub fn gone(pi: i32) -> bool {
    if pi < 0 || pi >= NBOTTOM {
        return false;
    }
    let m = mode_for_pill(pi);
    if m == VIS_ALWAYS || m == VIS_COVER {
        return false;
    }
    SLOTS.get()[slot_of_pill(pi)].at >= 1.0
}

/// Pixel displacement `(dx, dy)` for pill `pi` during slide-hide animation.
pub fn shift(pi: i32, p: &Pill) -> (i32, i32) {
    if pi < 0 || pi >= NBOTTOM {
        return (0, 0);
    }
    let m = mode_for_pill(pi);
    if m == VIS_ALWAYS || m == VIS_COVER {
        return (0, 0);
    }
    let at = SLOTS.get()[slot_of_pill(pi)].at;
    if at <= 0.0 {
        return (0, 0);
    }
    let mon = crate::shell::monitors::target_monitor().monitor;
    way(crate::features::bar_place::edge_of(pi), [p.x, p.y, p.x + p.w, p.y + p.ht], [mon.left, mon.top, mon.right, mon.bottom], at)
}

/// `edge`: 0 bottom, 1 top, 2 left, 3 right. At `1.0` the part is just outside the screen.
fn way(edge: i32, r: [i32; 4], m: [i32; 4], at: f32) -> (i32, i32) {
    let far = |d: i32| (d.max(0) as f32 * at).round() as i32;
    match edge {
        1 => (0, -far(r[3] - m[1])),
        2 => (-far(r[2] - m[0]), 0),
        3 => (far(m[2] - r[0]), 0),
        _ => (0, far(m[3] - r[1])),
    }
}

/// A program wants attention (or user pressed shortcut): reveal the main taskbar / dock briefly.
pub fn attention() {
    if on() && !FULLSCREEN.get() {
        let now = unsafe { GetTickCount64() };
        let mut st = SLOTS.get();
        st[0].until = now + ATTENTION;
        if is_split_mode() && BAR_HIDE_TOP.get() != VIS_ALWAYS {
            st[1].until = now + ATTENTION;
        }
        SLOTS.set(st);
        think();
    }
}

fn slot_parts(slot: usize) -> Vec<Pill> {
    PILLS
        .borrow()
        .iter()
        .enumerate()
        .take(NBOTTOM as usize)
        .filter(|&(i, p)| p.want && !p.h.0.is_null() && slot_of_pill(i as i32) == slot)
        .map(|(_, &p)| p)
        .collect()
}

fn meets(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// True when any visible, non-minimized, non-cloaked, non-desktop top-level application window
/// on `target_mon` overlaps at least one resting pill rectangle in `parts`.
/// Windows on other monitors are explicitly ignored.
fn any_window_overlaps_on_monitor(parts: &[Pill], target_mon: RECT) -> bool {
    if parts.is_empty() {
        return false;
    }
    struct Probe<'a> {
        parts: &'a [Pill],
        target_mon: RECT,
        hit: bool,
    }
    unsafe extern "system" fn enum_cb(h: HWND, lp: LPARAM) -> BOOL {
        let p = &mut *(lp.0 as *mut Probe<'_>);
        if p.hit {
            return BOOL(0);
        }
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || is_our_window(h) {
            return BOOL(1);
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 && (ex & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
        // Skip cloaked UWP / other-virtual-desktop windows.
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut std::ffi::c_void,
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }
        let mut cls_buf = [0u16; 48];
        let n = GetClassNameW(h, &mut cls_buf).max(0) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..n]);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "ForegroundStaging"
                | "tooltips_class32"
        ) || cls == DESK_INTERIM_CLASS_NAME
        {
            return BOOL(1);
        }
        if crate::features::wallpaper::windows::is_wallpaper_app_window(h) {
            return BOOL(1);
        }
        // Monitor isolation: only windows on the taskbar's own monitor may trigger Dodge.
        let hm = MonitorFromWindow(h, MONITOR_DEFAULTTONULL);
        if hm.0.is_null() {
            return BOOL(1);
        }
        let mut mi = windows::Win32::Graphics::Gdi::MONITORINFO {
            cbSize: size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
            ..Default::default()
        };
        if !windows::Win32::Graphics::Gdi::GetMonitorInfoW(hm, &mut mi).as_bool() || mi.rcMonitor != p.target_mon {
            return BOOL(1);
        }
        let mut wr = RECT::default();
        let dwm_ok = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut wr as *mut RECT as *mut std::ffi::c_void,
            size_of::<RECT>() as u32,
        )
        .is_ok();
        if !dwm_ok && GetWindowRect(h, &mut wr).is_err() {
            return BOOL(1);
        }
        if wr.right <= wr.left || wr.bottom <= wr.top {
            return BOOL(1);
        }
        for pill in p.parts {
            let pr = RECT { left: pill.x, top: pill.y, right: pill.x + pill.w, bottom: pill.y + pill.ht };
            if meets(&pr, &wr) {
                p.hit = true;
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    let mut probe = Probe { parts, target_mon, hit: false };
    // SAFETY: synchronous Win32 EnumWindows; `probe` lives for the entire call.
    let _ = unsafe { EnumWindows(Some(enum_cb), LPARAM(&mut probe as *mut Probe<'_> as isize)) };
    probe.hit
}

/// One of our windows that lies above programs: panels, previews, and the taskbar itself. Not the desktop.
pub(super) fn ours_on_top(h: HWND) -> bool {
    !h.0.is_null()
        && aether_shell_rt::window_identity::is_our_window(h)
        && unsafe { IsWindowVisible(h).as_bool() && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

/// Something of the taskbar is actively in use (panel, menu, tray flyout, drag, edit mode).
fn busy() -> bool {
    if FULLSCREEN_START_PEEK.get()
        || PANEL_OPEN.get() >= 0
        || crate::features::tray::flyout_open()
        || POP_OPEN.get()
        || DRAG_ON.get()
        || START_CONTEXT_MENU_OPEN.get()
        || crate::features::tray::menu_active()
        || crate::shell::widgets::wg_is_edit_mode()
    {
        return true;
    }
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        let menu = GetGUIThreadInfo(GetCurrentThreadId(), &mut g).is_ok()
            && (g.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0)) != 0;
        menu || ours_on_top(GetForegroundWindow())
    }
}

/// The pointer is on the edge strip of this slot.
pub(super) fn edge_touched(slot: usize) {
    let show_ms = show_delay_for_slot(slot);
    if show_ms == 0 {
        wake_slot(slot);
    } else {
        let now = unsafe { GetTickCount64() };
        let mut st = SLOTS.get();
        if st[slot].edge_since == 0 {
            st[slot].edge_since = now;
            SLOTS.set(st);
            timer(50);
        } else if now.saturating_sub(st[slot].edge_since) >= show_ms {
            st[slot].edge_since = 0;
            SLOTS.set(st);
            wake_slot(slot);
        }
    }
}

/// Whether this slot is out of the way, so that a strip on the edge has to bring it back.
pub(super) fn needs_line(slot: usize) -> bool {
    if !edge_act_for_slot(slot) {
        return false;
    }
    let st = SLOTS.get();
    match mode_for_slot(slot) {
        VIS_AUTOHIDE | VIS_DODGE => st[slot].hide,
        VIS_COVER => !st[slot].raised,
        _ => false,
    }
}

pub(super) fn wake_slot(slot: usize) {
    let now = unsafe { GetTickCount64() };
    let mut st = SLOTS.get();
    st[slot].last = now;
    let m = mode_for_slot(slot);
    if m == VIS_COVER {
        if !st[slot].raised {
            st[slot].raised = true;
            SLOTS.set(st);
            lines_sync();
            super::pills::apply_pills(true);
            timer(200);
            return;
        }
        SLOTS.set(st);
    } else {
        SLOTS.set(st);
        if st[slot].hide {
            go_slot(slot, false);
        }
    }
}

fn timer(ms: u32) {
    let (id, old) = TIMER.get();
    if old == ms {
        return;
    }
    unsafe {
        if id != 0 {
            let _ = KillTimer(None, id);
        }
        TIMER.set(if ms == 0 { (0, 0) } else { (SetTimer(None, 0, ms, Some(tick)), ms) });
    }
}

/// Nothing may lie beyond the edge, or the taskbar would slide over the next screen.
fn may_slide(slot: usize) -> bool {
    let m = crate::shell::monitors::target_monitor().monitor;
    let kept = crate::features::bar_place::all_reserved();
    let (x, y) = ((m.left + m.right) / 2, (m.top + m.bottom) / 2);
    let beyond = [(x, m.bottom + 1), (x, m.top - 2), (m.left - 2, y), (m.right + 1, y)];
    (0..4).all(|edge| {
        if kept[edge] == 0 {
            return true;
        }
        let sl = if is_split_mode() && edge == 1 { 1 } else { 0 };
        if sl != slot {
            return true;
        }
        unsafe { MonitorFromPoint(POINT { x: beyond[edge].0, y: beyond[edge].1 }, MONITOR_DEFAULTTONULL) }.0.is_null()
    })
}

fn go_slot(slot: usize, hide: bool) {
    let mut st = SLOTS.get();
    if st[slot].hide == hide {
        return;
    }
    st[slot].hide = hide;
    if !may_slide(slot) {
        st[slot].at = if hide { 1.0 } else { 0.0 };
    }
    SLOTS.set(st);
    if !hide {
        lines_sync();
    }
    TICK.set(unsafe { GetTickCount64() });
    timer(10);
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    if QUITTING.get() {
        return timer(0);
    }
    if TIMER.get().1 != 10 {
        return think();
    }
    let now = GetTickCount64();
    let step = (now.saturating_sub(TICK.replace(now)) as f32 / SLIDE).clamp(0.02, 1.0);
    let mut st = SLOTS.get();
    let mut any_moving = false;
    let mut need_apply = false;
    let slot_count = if is_split_mode() { 2 } else { 1 };
    for sl in 0..slot_count {
        let m = mode_for_slot(sl);
        if m == VIS_ALWAYS || m == VIS_COVER {
            st[sl].at = 0.0;
            st[sl].hide = false;
            continue;
        }
        let to = if st[sl].hide { 1.0 } else { 0.0 };
        let was = st[sl].at;
        let at = if to > was { (was + step).min(1.0) } else { (was - step).max(0.0) };
        st[sl].at = at;
        if was >= 1.0 && at < 1.0 {
            need_apply = true; // pill re-entering from off-screen
        }
        if at != to {
            any_moving = true;
        } else if was != at {
            need_apply = true; // pill reached destination
        }
    }
    SLOTS.set(st);

    if need_apply || !any_moving {
        if !any_moving {
            timer(0);
        }
        super::pills::apply_pills(true);
        lines_sync();
        return;
    }

    for i in 0..NBOTTOM {
        let p = PILLS.borrow()[i as usize];
        if p.h.0.is_null() || !p.shown {
            continue;
        }
        let m = mode_for_pill(i);
        if m == VIS_ALWAYS || m == VIS_COVER {
            continue;
        }
        let (dx, dy) = shift(i, &p);
        let _ = SetWindowPos(p.h, None, p.x + dx, p.y + dy, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
        PILLS.borrow_mut()[i as usize].applied =
            RECT { left: p.x + dx, top: p.y + dy, right: p.x + dx + p.w, bottom: p.y + dy + p.ht };
    }
}

/// Re-evaluate visibility for Main/Dock (Slot 0) and—when in `Top bar and dock` mode—Top Bar (Slot 1).
pub fn think() {
    if !on() {
        let mut st = SLOTS.get();
        let changed = st[0].hide || st[0].at > 0.0 || st[0].raised || st[1].hide || st[1].at > 0.0 || st[1].raised;
        if changed {
            st[0] = SlotState::new();
            st[1] = SlotState::new();
            SLOTS.set(st);
        }
        timer(0);
        lines_sync();
        return;
    }
    if FULLSCREEN.get() && !FULLSCREEN_START_PEEK.get() {
        if TIMER.get().1 != 10 {
            timer(0);
        }
        lines_sync();
        return;
    }

    let now = unsafe { GetTickCount64() };
    let target_mon = crate::shell::monitors::target_monitor().monitor;
    let is_busy = busy();
    let slot_count = if is_split_mode() { 2 } else { 1 };
    let mut need_poll_200 = false;
    let mut cover_z_changed = false;

    for sl in 0..slot_count {
        let m = mode_for_slot(sl);
        let parts = slot_parts(sl);
        let mut st = SLOTS.get();
        if parts.is_empty() || m == VIS_ALWAYS {
            st[sl].hide = false;
            st[sl].at = 0.0;
            st[sl].raised = false;
            SLOTS.set(st);
            continue;
        }
        let near = mouse_near(&parts, sl);
        let attn = now < st[sl].until;
        // Handle pending edge-reveal show delay if pointer is resting on the edge strip.
        if st[sl].edge_since != 0 {
            let show_ms = show_delay_for_slot(sl);
            if near && now.saturating_sub(st[sl].edge_since) >= show_ms {
                st[sl].edge_since = 0;
                SLOTS.set(st);
                wake_slot(sl);
                need_poll_200 = true;
                continue;
            } else if near {
                need_poll_200 = true;
            } else {
                st[sl].edge_since = 0;
                SLOTS.set(st);
            }
        }
        match m {
            VIS_AUTOHIDE => {
                st[sl].raised = false;
                if attn || is_busy || (!st[sl].hide && near) {
                    st[sl].last = now;
                    SLOTS.set(st);
                    go_slot(sl, false);
                    need_poll_200 = true;
                } else {
                    SLOTS.set(st);
                    if now.saturating_sub(st[sl].last) >= delay_for_slot(sl) {
                        go_slot(sl, true);
                    } else {
                        need_poll_200 = true;
                    }
                }
            }
            VIS_DODGE => {
                st[sl].raised = false;
                let obstructed = any_window_overlaps_on_monitor(&parts, target_mon);
                let free = !obstructed;
                if free || attn || is_busy || (!st[sl].hide && near) {
                    st[sl].last = now;
                    SLOTS.set(st);
                    go_slot(sl, false);
                    if !free {
                        need_poll_200 = true;
                    }
                } else {
                    SLOTS.set(st);
                    if now.saturating_sub(st[sl].last) >= delay_for_slot(sl) {
                        go_slot(sl, true);
                    } else {
                        need_poll_200 = true;
                    }
                }
            }
            VIS_COVER => {
                // Never slides off-screen; toggles temporary topmost lift on edge hover / popup / attention.
                st[sl].hide = false;
                st[sl].at = 0.0;
                let want_raised = attn || is_busy || (st[sl].raised && near);
                if want_raised {
                    st[sl].last = now;
                    if !st[sl].raised {
                        st[sl].raised = true;
                        cover_z_changed = true;
                    }
                    need_poll_200 = true;
                } else if st[sl].raised && now.saturating_sub(st[sl].last) >= delay_for_slot(sl) {
                    st[sl].raised = false;
                    cover_z_changed = true;
                } else if st[sl].raised {
                    need_poll_200 = true;
                }
                SLOTS.set(st);
            }
            _ => {}
        }
    }

    if !is_split_mode() {
        let mut st = SLOTS.get();
        st[1] = SlotState::new();
        SLOTS.set(st);
    }

    if TIMER.get().1 != 10 {
        timer(if need_poll_200 { 200 } else { 0 });
        lines_sync();
    }
    if cover_z_changed {
        // Apply updated topmost / non-topmost Z-order cleanly without resizing any app window.
        for i in 0..NBOTTOM {
            let p = PILLS.borrow()[i as usize];
            if p.h.0.is_null() || !p.shown || mode_for_pill(i) != VIS_COVER {
                continue;
            }
            let z = if cover_below(i) { HWND_NOTOPMOST } else { HWND_TOPMOST };
            let _ = unsafe { SetWindowPos(p.h, Some(z), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
            PILLS.borrow_mut()[i as usize].topped = !cover_below(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_leaves_over_its_own_edge() {
        let m = [0, 0, 1920, 1080];
        assert_eq!(way(0, [600, 1010, 1300, 1066], m, 1.0), (0, 70));
        assert_eq!(way(1, [0, 0, 1920, 40], m, 1.0), (0, -40));
        assert_eq!(way(2, [8, 100, 60, 900], m, 0.5), (-30, 0));
        assert_eq!(way(3, [1860, 100, 1912, 900], m, 1.0), (60, 0));
    }

    #[test]
    fn only_two_pixels_stay_reserved() {
        let was = BAR_HIDE.replace(VIS_AUTOHIDE);
        assert_eq!(space([56, 0, 0, 40]), [2, 0, 0, 2]);
        BAR_HIDE.set(VIS_ALWAYS);
        assert_eq!(space([56, 0, 0, 40]), [56, 0, 0, 40]);
        BAR_HIDE.set(was);
    }

    #[test]
    fn split_mode_reserves_top_and_dock_independently() {
        let old_mode = MODE.replace(MODE_SPLIT);
        let old_dock = BAR_HIDE.replace(VIS_AUTOHIDE);
        let old_top = BAR_HIDE_TOP.replace(VIS_ALWAYS);
        // Top Bar = Always Visible (keeps 36px), Dock = Auto Hide (shrinks to 2px).
        assert_eq!(space([56, 36, 0, 0]), [2, 36, 0, 0]);
        // Flip: Top Bar = Windows Can Cover (shrinks to 2px), Dock = Always Visible (keeps 56px).
        BAR_HIDE.set(VIS_ALWAYS);
        BAR_HIDE_TOP.set(VIS_COVER);
        assert_eq!(space([56, 36, 0, 0]), [56, 2, 0, 0]);
        MODE.set(old_mode);
        BAR_HIDE.set(old_dock);
        BAR_HIDE_TOP.set(old_top);
    }
}
