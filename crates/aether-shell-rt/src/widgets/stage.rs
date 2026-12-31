//! Edit Desktop: the small live picture of the desktop in the middle, and the window around it.

use crate::bar::{NBOTTOM, PILLS};
use crate::prelude::*;
use crate::win::{HI, reg_class, s, sf};
use super::bar_edit::{bar_edit_move, bar_edit_up};
use super::bar_shelf::SEC_BAR;
use super::board::wg_idx;
use super::moving::{wg_drag, wg_set_edit_mode};
use super::shelf::{shelf_drag_end, shelf_find, shelf_section};
use super::state::WG;
use super::studio_actions::{
    studio_click, studio_drag_begin, studio_held_begin, studio_held_end, studio_held_move, studio_hit_at,
    studio_point_in_panels, studio_scroll_at, studio_style_keep,
};
use super::studio_keys::{studio_key, studio_key_up};
use super::studio_layout::{
    StudioHit, studio_focus_at, studio_repaint, studio_reset_state, studio_select_pill, studio_stage_pose_live,
    studio_step_anims,
};
use super::studio_paint::studio_paint;

const WG_STAGE_CLS: PCWSTR = w!("AetherRSEditStage");
const WM_STAGE_SYNC: u32 = WM_APP + 0x61;
/// How well the part that is not being edited can be seen.
const ST_FAINT: u8 = 105;

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Behind,
    Widget,
    Bar,
}

pub(super) struct Shot {
    src: HWND,
    thumb: isize,
    kind: Shown,
}

/// Left, top, and size (1 = as large as the real desktop) of the picture.
pub(super) type Pose = (f32, f32, f32);

pub(super) struct Stage {
    pub(super) h: HWND,
    pub(super) mon: RECT,
    pub(super) now: Pose,
    pub(super) to: Pose,
    pub(super) shots: Vec<Shot>,
    /// The pill the mouse is on, and whether a button is held down on it.
    pub(super) on: i32,
    pub(super) held: bool,
    pub(super) leaving: bool,
    /// How often windows were put behind it in a row, so that two windows never fight for the first place.
    pub(super) pushed: u8,
}

static ST_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
static ST_PENDING: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

fn stage_boost_set(on: bool) {
    let was = ST_BOOST.get();
    if on && !was {
        ST_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        ST_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

/// The desktop is shown small, and the mouse acts on that picture.
pub fn stage_on() -> bool {
    WG.stage.try_borrow().map_or(true, |s| s.as_ref().is_some_and(|s| !s.leaving))
}

/// How large the desktop is shown now: 1 = as always.
pub(super) fn stage_size() -> f32 {
    WG.stage.try_borrow().ok().and_then(|s| s.as_ref().filter(|s| !s.leaving).map(|s| s.to.2)).unwrap_or(1.0).clamp(0.3, 1.0)
}

/// For the windows on the desktop: while the stage is open they stay behind it, and it is told when they move.
pub fn stage_watch(msg: u32, lp: LPARAM) {
    let st = stage_wnd();
    if st.0.is_null() {
        return;
    }
    if msg == WM_WINDOWPOSCHANGING {
        // SAFETY: the message brings a pointer to its own WINDOWPOS.
        let p = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
        if (p.flags & SWP_NOZORDER).0 == 0 && p.hwndInsertAfter == HWND_TOPMOST {
            p.hwndInsertAfter = st;
        }
    } else if matches!(msg, WM_WINDOWPOSCHANGED | WM_SHOWWINDOW) {
        stage_changed();
    }
}

pub(super) fn stage_wnd() -> HWND {
    WG.stage.try_borrow().ok().and_then(|s| s.as_ref().map(|s| s.h)).unwrap_or_default()
}

/// Where a point of the picture lies on the real desktop.
fn stage_out(p: POINT, mon: &RECT, pose: Pose) -> POINT {
    let k = pose.2.max(0.05);
    POINT { x: mon.left + ((p.x as f32 - pose.0) / k).round() as i32, y: mon.top + ((p.y as f32 - pose.1) / k).round() as i32 }
}

/// The mouse as a widget or the taskbar has to see it. Everything that edits the desktop asks here.
pub fn edit_cursor() -> POINT {
    let mut c = POINT::default();
    // SAFETY: a local value.
    let _ = unsafe { GetCursorPos(&mut c) };
    let s = WG.stage.try_borrow();
    match s.as_ref().ok().and_then(|s| s.as_ref()) {
        Some(s) if !s.leaving && c.x >= s.mon.left && c.x < s.mon.right && c.y >= s.mon.top && c.y < s.mon.bottom => stage_out(c, &s.mon, s.now),
        _ => c,
    }
}

/// `SetCapture` for something that is edited: on the picture the stage keeps the mouse.
pub fn edit_capture(h: HWND) {
    let st = if stage_on() { stage_wnd() } else { HWND::default() };
    // SAFETY: windows of our own on this thread.
    unsafe { SetCapture(if st.0.is_null() { h } else { st }) };
}

/// The live desktop stage using Studio v2's dynamic collapsible layout.
fn stage_pose(mon: &RECT, _shelf: i32) -> Pose {
    studio_stage_pose_live(mon, sf(1.0))
}

/// The shelf has another height, or has just opened.
pub(super) fn stage_make_room(shelf: i32) {
    let h = {
        let mut st = WG.stage.borrow_mut();
        let Some(s) = st.as_mut().filter(|s| !s.leaving) else { return };
        s.to = stage_pose(&s.mon, shelf);
        if !aether_core::anim::is_enabled() {
            s.now = s.to;
        }
        s.h
    };
    ST_CLOCK.start();
    stage_boost_set(true);
    aether_core::anim::beat(h, 1);
}

/// The desktop follows the edge of a panel that is being dragged, without gliding after it.
pub(super) fn stage_follow() {
    if let Some(s) = WG.stage.borrow_mut().as_mut().filter(|s| !s.leaving) {
        s.to = stage_pose(&s.mon, 0);
        s.now = s.to;
    }
    stage_update_thumbs();
    studio_repaint();
}

pub(super) fn stage_show(show: bool) {
    if !show {
        let h = {
            let mut st = WG.stage.borrow_mut();
            let Some(s) = st.as_mut() else { return };
            s.leaving = true;
            s.to = (s.mon.left as f32, s.mon.top as f32, 1.0);
            s.h
        };
        if aether_core::anim::is_enabled() {
            ST_CLOCK.start();
            stage_boost_set(true);
            aether_core::anim::beat(h, 1);
        } else {
            // SAFETY: our own window; WM_NCDESTROY clears the rest.
            stage_boost_set(false);
            let _ = unsafe { DestroyWindow(h) };
        }
        return;
    }
    // Opened again while it was still closing.
    let old = stage_wnd();
    if !old.0.is_null() {
        let _ = unsafe { DestroyWindow(old) };
    }
    let mon = crate::monitors::target_monitor().monitor;
    reg_class(WG_STAGE_CLS, Some(wg_stage_proc), WNDCLASS_STYLES(0), true);
    let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    // SAFETY: a window of our own.
    let h = unsafe {
        CreateWindowExW(style, WG_STAGE_CLS, w!("Edit desktop"), WS_POPUP, mon.left, mon.top, mon.right - mon.left, mon.bottom - mon.top, None, None, Some(HI.get()), None)
    }
    .unwrap_or_default();
    if h.0.is_null() {
        return; // the desktop is edited at its full size then
    }
    let whole = (mon.left as f32, mon.top as f32, 1.0);
    let target = stage_pose(&mon, 0);
    let start_pose = if aether_core::anim::is_enabled() { whole } else { target };
    *WG.stage.borrow_mut() = Some(Stage { h, mon, now: start_pose, to: target, shots: Vec::new(), on: -1, held: false, leaving: false, pushed: 0 });
    studio_reset_state();
    stage_sync();
    let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW) };
    let _ = unsafe { SetForegroundWindow(h) };
    if aether_core::anim::is_enabled() {
        ST_CLOCK.start();
        stage_boost_set(true);
        aether_core::anim::beat(h, 1);
    } else {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

/// Windows that belong to the picture, from back to front.
fn stage_sources(mon: &RECT) -> Vec<(HWND, Shown)> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        (*(lp.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the list outlives the call, which comes back when all windows have been told.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    let desk = unsafe { GetShellWindow() };
    let mut out = Vec::new();
    for h in all.into_iter().rev() {
        let mut rc = RECT::default();
        // SAFETY: plain questions about windows.
        let seen = unsafe { IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut rc).is_ok() };
        if !seen || rc.right <= mon.left || rc.left >= mon.right || rc.bottom <= mon.top || rc.top >= mon.bottom {
            continue;
        }
        if h == desk {
            out.push((h, Shown::Behind));
            continue;
        }
        let mut b = [0u16; 40];
        let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
        match String::from_utf16_lossy(&b[..n]).as_str() {
            "WorkerW" | "Progman" | "AetherRSDesktop" | "AetherRSDeskLayer" => out.push((h, Shown::Behind)),
            "AetherRSShellPill" => {
                let bar = PILLS.borrow().iter().take(NBOTTOM as usize).any(|p| p.h == h);
                out.push((h, if bar { Shown::Bar } else { Shown::Widget }));
            }
            "AetherRSWidgetGuide" => out.push((h, Shown::Widget)),
            "AetherRSShellNotch" | "Shell_TrayWnd" => out.push((h, Shown::Bar)),
            _ => {}
        }
    }
    out
}

/// Something on the desktop moved, came, or went. Many of these end in one new picture.
pub(super) fn stage_changed() {
    let h = stage_wnd();
    if !h.0.is_null() && !ST_PENDING.replace(true) {
        // SAFETY: a message to our own window.
        let _ = unsafe { PostMessageW(Some(h), WM_STAGE_SYNC, WPARAM(0), LPARAM(0)) };
    }
}

/// What is shown small must not lie in front of the stage as well: another style of the taskbar brings new windows, and
/// those come up in front of everything.
fn stage_first(shown: &[(HWND, Shown)]) {
    let h = stage_wnd();
    let mut over = Vec::new();
    // SAFETY: only asks which window lies in front of another one.
    let mut at = unsafe { GetWindow(h, GW_HWNDPREV) }.unwrap_or_default();
    while !at.0.is_null() && over.len() < 200 {
        over.push(at);
        at = unsafe { GetWindow(at, GW_HWNDPREV) }.unwrap_or_default();
    }
    let over: Vec<HWND> = shown.iter().filter(|s| s.1 != Shown::Behind && over.contains(&s.0)).map(|s| s.0).collect();
    let again = {
        let mut st = WG.stage.borrow_mut();
        let Some(s) = st.as_mut() else { return };
        s.pushed = if over.is_empty() { 0 } else { s.pushed.saturating_add(1) };
        s.pushed <= 4
    };
    if again {
        for w in over {
            // SAFETY: our own windows; they hear of it at once, so nothing is borrowed here.
            let _ = unsafe { SetWindowPos(w, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
        }
    }
}

pub(super) fn stage_sync() {
    use windows::Win32::Graphics::Dwm::{DwmRegisterThumbnail, DwmUnregisterThumbnail};
    ST_PENDING.set(false);
    let Some((stage_h, mon, same_order)) = WG.stage.try_borrow().ok().and_then(|st| {
        st.as_ref().map(|s| (s.h, s.mon, s.shots.iter().map(|t| t.src).collect::<Vec<_>>()))
    }) else {
        return;
    };
    let want = stage_sources(&mon);
    stage_first(&want);
    if want.len() != same_order.len() || want.iter().zip(&same_order).any(|(a, b)| a.0 != *b) {
        // Release WG.stage borrow before calling DWM thumbnail APIs so re-entrant Win32 messages never panic.
        let old_shots = if let Ok(mut st) = WG.stage.try_borrow_mut() {
            st.as_mut().map(|s| std::mem::take(&mut s.shots)).unwrap_or_default()
        } else {
            return;
        };
        for t in old_shots {
            let _ = unsafe { DwmUnregisterThumbnail(t.thumb) };
        }
        let mut new_shots = Vec::with_capacity(want.len());
        for (src, kind) in want {
            if let Ok(thumb) = unsafe { DwmRegisterThumbnail(stage_h, src) } {
                new_shots.push(Shot { src, thumb, kind });
            }
        }
        if let Ok(mut st) = WG.stage.try_borrow_mut() {
            if let Some(s) = st.as_mut() {
                if s.h == stage_h {
                    s.shots = new_shots;
                } else {
                    drop(st);
                    for t in new_shots {
                        let _ = unsafe { DwmUnregisterThumbnail(t.thumb) };
                    }
                }
            } else {
                drop(st);
                for t in new_shots {
                    let _ = unsafe { DwmUnregisterThumbnail(t.thumb) };
                }
            }
        }
    }
    stage_update_thumbs();
}

/// Fast per-frame DWM thumbnail position/opacity update with zero `EnumWindows` overhead.
fn stage_update_thumbs() {
    use windows::Win32::Graphics::Dwm::{
        DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
        DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
    };
    let st = WG.stage.borrow();
    let Some(s) = st.as_ref() else { return };
    let bar = WG.shelf.section.get() == SEC_BAR;
    let (ox, oy, k) = (s.now.0 - s.mon.left as f32, s.now.1 - s.mon.top as f32, s.now.2);
    // While it opens and closes everything is there; in between the part that is not edited steps back.
    let part = ((1.0 - k) / (1.0 - s.to.2.min(0.92))).clamp(0.0, 1.0);
    let faint = (255.0 - (255.0 - f32::from(ST_FAINT)) * if s.leaving { 0.0 } else { part }) as u8;
    for t in &s.shots {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(t.src, &mut rc) }.is_err() {
            continue;
        }
        let c = RECT { left: rc.left.max(s.mon.left), top: rc.top.max(s.mon.top), right: rc.right.min(s.mon.right), bottom: rc.bottom.min(s.mon.bottom) };
        let x = |v: i32| (ox + (v - s.mon.left) as f32 * k).round() as i32;
        let y = |v: i32| (oy + (v - s.mon.top) as f32 * k).round() as i32;
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT { left: x(c.left), top: y(c.top), right: x(c.right), bottom: y(c.bottom) },
            rcSource: RECT { left: c.left - rc.left, top: c.top - rc.top, right: c.right - rc.left, bottom: c.bottom - rc.top },
            opacity: match t.kind {
                Shown::Widget if bar => faint,
                Shown::Bar if !bar => faint,
                _ => 255,
            },
            fVisible: (c.right > c.left && c.bottom > c.top).into(),
            ..Default::default()
        };
        let _ = unsafe { DwmUpdateThumbnailProperties(t.thumb, &p) };
    }
}

/// Another section of the shelf: other words above the picture, and the other part steps back.
pub(super) fn stage_retitle() {
    let h = stage_wnd();
    if !h.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
        stage_changed();
    }
}

fn stage_paint(h: HWND) {
    use aether_core::canvas::Canvas;
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    let pose = WG.stage.borrow().as_ref().map(|s| (s.now, s.mon, s.leaving));
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let k = sf(1.0).max(0.5);
    if let Some((now, mon, leaving)) = pose {
        let _ = Canvas::with_cached(rc.right, rc.bottom, k, |c| {
            studio_paint(c, rc.right as f32 / k, rc.bottom as f32 / k, k, now, mon, leaving);
            // Screen readers hear about what can be used.
            c.blit_with(hdc, &WG.studio.borrow().hits);
        });
    }
    let _ = unsafe { EndPaint(h, &ps) };
}

/// The pill under a point of the real desktop. The taskbar lies above the widgets.
fn stage_pill(p: POINT) -> i32 {
    let pills = PILLS.borrow();
    let hit = |i: &usize| {
        let q = &pills[*i];
        q.want && !q.h.0.is_null() && p.x >= q.x && p.x < q.x + q.w && p.y >= q.y && p.y < q.y + q.ht
    };
    let widgets = (NBOTTOM as usize..pills.len()).filter(|i| wg_idx(*i as i32) >= 0);
    (0..(NBOTTOM as usize).min(pills.len())).chain(widgets.rev()).find(hit).map_or(-1, |i| i as i32)
}

/// Hand a mouse message on to a pill, with the point it has on that pill.
fn stage_pass(pi: i32, msg: u32, wp: WPARAM, p: POINT) -> LRESULT {
    let Some(q) = PILLS.borrow().get(pi.max(0) as usize).copied().filter(|q| pi >= 0 && !q.h.0.is_null()) else { return LRESULT(0) };
    let (x, y) = (p.x - q.x, p.y - q.y);
    let at = LPARAM(((y as i16 as u16 as isize) << 16) | x as i16 as u16 as isize);
    // SAFETY: a window of our own, on this thread. Nothing is borrowed here.
    unsafe { SendMessageW(q.h, msg, Some(wp), Some(at)) }
}

unsafe extern "system" fn wg_stage_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let state = || WG.stage.try_borrow().ok().and_then(|g| g.as_ref().map(|s| (s.on, s.held, s.leaving))).unwrap_or((-1, false, true));
    let put = |on: i32, held: bool| {
        if let Ok(mut g) = WG.stage.try_borrow_mut() {
            if let Some(s) = g.as_mut() {
                (s.on, s.held) = (on, held);
            }
        }
    };
    let pt = || POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
    let ctrl = || unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    match msg {
        WM_PAINT => stage_paint(h),
        WM_ERASEBKGND => return LRESULT(1),
        WM_STAGE_SYNC => stage_sync(),
        WM_TIMER => {
            let dt = ST_CLOCK.step();
            let (pose_done, leaving) = {
                let Ok(mut st) = WG.stage.try_borrow_mut() else { return LRESULT(0) };
                let Some(s) = st.as_mut() else { return LRESULT(0) };
                let part = aether_core::anim::part_in(0.22, dt);
                let go = |a: f32, b: f32| a + (b - a) * part;
                let next = (go(s.now.0, s.to.0), go(s.now.1, s.to.1), go(s.now.2, s.to.2));
                let done = (s.to.2 - next.2).abs() < 0.0015 && (s.to.0 - next.0).abs() < 1.0 && (s.to.1 - next.1).abs() < 1.0;
                s.now = if done { s.to } else { next };
                (done, s.leaving)
            };
            let drawer_busy = studio_step_anims(dt, leaving);
            stage_update_thumbs();
            let _ = unsafe { InvalidateRect(Some(h), None, false) };
            if pose_done && !drawer_busy {
                aether_core::anim::beat_end(h, 1);
                stage_boost_set(false);
                if leaving {
                    let _ = unsafe { DestroyWindow(h) };
                }
            }
        }
        WM_MOUSEMOVE => {
            let (on, held, leaving) = state();
            if leaving {
                return LRESULT(0);
            }
            if bar_edit_move() {
                studio_repaint();
                return LRESULT(0);
            }
            if WG.shelf.drag.get() >= 0 {
                wg_drag(WG.shelf.drag.get());
                studio_repaint();
                return LRESULT(0);
            }
            let cp = pt();
            if studio_held_move(cp.x) {
                return LRESULT(0);
            }
            let down_card = WG.studio.borrow().down_card;
            if let Some((card_idx, from)) = down_card {
                if (cp.x - from.x).abs() > s(6.0) || (cp.y - from.y).abs() > s(6.0) {
                    WG.studio.borrow_mut().down_card = None;
                    studio_drag_begin(card_idx);
                    return LRESULT(0);
                }
                return LRESULT(0);
            }
            if !held {
                let hit = studio_hit_at(cp.x, cp.y);
                let hov_changed = if let Ok(mut st) = WG.studio.try_borrow_mut() {
                    if st.hover != hit {
                        st.hover = hit.clone();
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if hov_changed {
                    studio_repaint();
                }
                if hit.is_some() || studio_point_in_panels(cp.x, cp.y) {
                    if on >= 0 {
                        put(-1, false);
                        stage_pass(on, windows::Win32::UI::Controls::WM_MOUSELEAVE, WPARAM(0), POINT::default());
                    }
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = unsafe { TrackMouseEvent(&mut t) };
                    return LRESULT(0);
                }
            }
            let p = edit_cursor();
            if !held {
                let now = stage_pill(p);
                if now != on {
                    put(now, false);
                    stage_pass(on, windows::Win32::UI::Controls::WM_MOUSELEAVE, WPARAM(0), p);
                }
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = unsafe { TrackMouseEvent(&mut t) };
                stage_pass(now, msg, wp, p);
            } else {
                stage_pass(on, msg, wp, p);
                studio_repaint();
            }
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            if WG.studio.try_borrow_mut().ok().and_then(|mut st| st.hover.take()).is_some() {
                studio_repaint();
            }
            let (on, held, _) = state();
            if !held {
                put(-1, false);
                stage_pass(on, msg, WPARAM(0), POINT::default());
            }
        }
        WM_LBUTTONDOWN => {
            if state().2 {
                return LRESULT(0);
            }
            let _ = unsafe { SetForegroundWindow(h) };
            let cp = pt();
            if let Some(hit) = studio_hit_at(cp.x, cp.y) {
                match hit {
                    StudioHit::LeftCard(idx) | StudioHit::BarPart(idx) => {
                        WG.studio.borrow_mut().down_card = Some((idx, cp));
                        unsafe { SetCapture(h) };
                    }
                    other if studio_held_begin(h, &other, cp.x) => {}
                    other => studio_click(h, other),
                }
                return LRESULT(0);
            }
            if studio_point_in_panels(cp.x, cp.y) {
                return LRESULT(0);
            }
            let p = edit_cursor();
            let pi = stage_pill(p);
            let sec = if (0..NBOTTOM).contains(&pi) { Some(SEC_BAR) } else { (pi >= 0 && WG.shelf.section.get() == SEC_BAR).then_some(0) };
            if let Some(sec) = sec.filter(|s| *s != WG.shelf.section.get()) {
                shelf_section(sec);
            }
            if pi >= NBOTTOM {
                studio_select_pill(pi);
            } else if pi >= 0 {
                let q = PILLS.borrow().get(pi as usize).map_or((0, 0), |q| (q.x, q.y));
                studio_focus_at(pi, p.x - q.0, p.y - q.1);
            }
            put(pi, true);
            stage_pass(pi, msg, wp, p);
            if unsafe { GetCapture() } != h {
                put(pi, false);
            }
        }
        WM_LBUTTONUP => {
            if bar_edit_up(true) {
                studio_repaint();
                return LRESULT(0);
            }
            if WG.shelf.drag.get() >= 0 {
                shelf_drag_end(true);
                studio_repaint();
                return LRESULT(0);
            }
            if studio_held_end() {
                let _ = unsafe { ReleaseCapture() };
                return LRESULT(0);
            }
            // Taken out first: the click changes the Studio and would find it borrowed.
            let card = WG.studio.borrow_mut().down_card.take();
            if let Some((idx, _)) = card {
                let _ = unsafe { ReleaseCapture() };
                let hit = if WG.shelf.section.get() == SEC_BAR { StudioHit::BarPart(idx) } else { StudioHit::LeftCard(idx) };
                studio_click(h, hit);
                return LRESULT(0);
            }
            let (on, held, _) = state();
            let p = edit_cursor();
            stage_pass(if held { on } else { stage_pill(p) }, msg, wp, p);
            put(on, false);
            studio_repaint();
        }
        WM_RBUTTONUP => {
            let cp = pt();
            if studio_point_in_panels(cp.x, cp.y) {
                return LRESULT(0);
            }
            let p = edit_cursor();
            let pi = stage_pill(p);
            if pi >= NBOTTOM {
                studio_select_pill(pi);
            }
            stage_pass(pi, msg, wp, p);
        }
        WM_MOUSEWHEEL => {
            let mut scr = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = unsafe { ScreenToClient(h, &mut scr) };
            let delta = -((wp.0 >> 16) as u16 as i16 as f32) / 120.0 * 48.0;
            if studio_scroll_at(scr.x, scr.y, delta) {
                return LRESULT(0);
            }
            let p = edit_cursor();
            stage_pass(stage_pill(p), msg, wp, p);
            studio_repaint();
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp.0 as u32) {
                if WG.studio.borrow().naming.is_some() {
                    if let Some(name) = WG.studio.borrow_mut().naming.as_mut().filter(|n| !ch.is_control() && n.chars().count() < 40) {
                        name.push(ch);
                    }
                    studio_repaint();
                } else if !ch.is_control() && WG.studio.borrow().left_open && WG.shelf.find.borrow().chars().count() < 40 {
                    shelf_find(|f| f.push(ch));
                }
            }
        }
        WM_KEYDOWN => match wp.0 as u16 {
            0x0D if WG.studio.borrow().naming.is_some() => studio_style_keep(),
            0x1B if WG.studio.borrow().naming.is_some() => studio_click(h, StudioHit::StyleNaming(false)),
            0x08 if WG.studio.borrow().naming.is_some() => {
                if let Some(name) = WG.studio.borrow_mut().naming.as_mut() {
                    name.pop();
                }
                studio_repaint();
            }
            0x1B if WG.shelf.drag.get() >= 0 || WG.bar.drag.borrow().is_some() => {
                let _ = unsafe { ReleaseCapture() };
            }
            0x1B if !WG.shelf.find.borrow().is_empty() => shelf_find(String::clear),
            0x1B => wg_set_edit_mode(false),
            0x08 => shelf_find(|f| {
                f.pop();
            }),
            0x2E if WG.shelf.section.get() != SEC_BAR && WG.shelf.find.borrow().is_empty() => {
                studio_click(h, StudioHit::PropRemove);
            }
            0x5A if ctrl() => studio_click(h, StudioHit::Undo),
            0x59 if ctrl() => studio_click(h, StudioHit::Redo),
            key if WG.studio.borrow().naming.is_none() => studio_key(h, key, lp.0 & (1 << 30) != 0),
            _ => {}
        },
        WM_KEYUP => studio_key_up(wp.0 as u16),
        WM_CAPTURECHANGED => {
            studio_held_end();
            bar_edit_up(false);
            if WG.shelf.drag.get() >= 0 {
                shelf_drag_end(false);
            }
            if let Ok(mut st) = WG.studio.try_borrow_mut() {
                st.down_card = None;
            }
            let (on, held, _) = state();
            if held {
                put(on, false);
                stage_pass(on, msg, WPARAM(0), POINT::default());
            }
        }
        WM_SETCURSOR => {
            let (on, held, _) = state();
            let mut scr = POINT::default();
            let _ = unsafe { GetCursorPos(&mut scr) };
            let _ = unsafe { ScreenToClient(h, &mut scr) };
            let over = if held { None } else { studio_hit_at(scr.x, scr.y) };
            if let Some(over) = over {
                if let Ok(c) = unsafe { LoadCursorW(None, if matches!(over, StudioHit::Grip(_)) { IDC_SIZEWE } else { IDC_HAND }) } {
                    unsafe { SetCursor(Some(c)) };
                }
                return LRESULT(1);
            }
            if !held && studio_point_in_panels(scr.x, scr.y) {
                if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
                    unsafe { SetCursor(Some(c)) };
                }
                return LRESULT(1);
            }
            let pi = if held { on } else { stage_pill(edit_cursor()) };
            let pill = PILLS.borrow().get(pi.max(0) as usize).copied().filter(|q| pi >= 0 && !q.h.0.is_null());
            if let Some(q) = pill {
                if unsafe { SendMessageW(q.h, msg, Some(WPARAM(q.h.0 as usize)), Some(lp)) }.0 == 1 {
                    return LRESULT(1);
                }
            }
            if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
                unsafe { SetCursor(Some(c)) };
            }
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE => wg_set_edit_mode(false),
        WM_NCDESTROY => {
            aether_core::anim::beat_end(h, 1);
            let gone = WG.stage.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.h == h)).unwrap_or(false);
            if gone {
                if let Ok(mut g) = WG.stage.try_borrow_mut() {
                    *g = None;
                }
            }
            ST_PENDING.set(false);
        }
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}
