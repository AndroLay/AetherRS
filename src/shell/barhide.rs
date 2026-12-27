//! The taskbar hides itself (`[shell] barhide`): 1 always, 2 while the active window is in its way.
//!
//! While it is hidden, a line of two pixels at the edge of the screen, too faint to be seen, notices the mouse. So nothing
//! runs until the mouse gets there. Windows leaves those two pixels free, so a maximized window neither covers the line
//! nor looks like full screen.

use super::prelude::*;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Width of the line at the edge.
const PX: i32 = 2;
/// How long the taskbar stays after the last reason for it, in ms.
const STAYS: u64 = 500;
/// How long it comes out for a program that wants attention.
const ATTENTION: u64 = 4000;
const SLIDE: f32 = 150.0;

pub static BAR_HIDE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// 0 = in its place, 1 = gone, and where it is going to.
static AT: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static HIDE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static LAST: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static UNTIL: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static TICK: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// The running timer and its interval.
static TIMER: SyncCell<Cell<(usize, u32)>> = SyncCell::new(Cell::new((0, 0)));
static LINES: SyncCell<RefCell<Vec<HWND>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Where they are.
static LINES_AT: SyncCell<RefCell<Vec<RECT>>> = SyncCell::new(RefCell::new(Vec::new()));

pub fn on() -> bool {
    BAR_HIDE.get() != 0
}

/// Screen space kept free for `kept` pixels of taskbar.
pub fn space(kept: [i32; 4]) -> [i32; 4] {
    if on() { kept.map(|k| k.min(PX)) } else { kept }
}

/// Neither in its place nor gone.
pub fn moving() -> bool {
    AT.get() > 0.0
}

pub fn gone(pi: i32) -> bool {
    pi < NBOTTOM && AT.get() >= 1.0
}

/// How far a part of the taskbar is from its place.
pub fn shift(pi: i32, p: &Pill) -> (i32, i32) {
    if pi >= NBOTTOM || AT.get() <= 0.0 {
        return (0, 0);
    }
    let m = super::monitors::target_monitor().monitor;
    way(super::core_c2::edge_of(pi), [p.x, p.y, p.x + p.w, p.y + p.ht], [m.left, m.top, m.right, m.bottom], AT.get())
}

/// `edge`: 0 bottom, 1 top, 2 left, 3 right. At 1 the part is just outside the screen.
fn way(edge: i32, r: [i32; 4], m: [i32; 4], at: f32) -> (i32, i32) {
    let far = |d: i32| (d.max(0) as f32 * at).round() as i32;
    match edge {
        1 => (0, -far(r[3] - m[1])),
        2 => (-far(r[2] - m[0]), 0),
        3 => (far(m[2] - r[0]), 0),
        _ => (0, far(m[3] - r[1])),
    }
}

/// A program wants attention: the taskbar comes out for a moment.
pub fn attention() {
    if on() && !FULLSCREEN.get() {
        // SAFETY: no parameters.
        UNTIL.set(unsafe { GetTickCount64() } + ATTENTION);
        think();
    }
}

fn parts() -> Vec<Pill> {
    PILLS.borrow().iter().take(NBOTTOM as usize).filter(|p| p.want && !p.h.0.is_null()).copied().collect()
}

fn meets(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// One of our windows that lies above programs: panels, previews, and the taskbar itself. Not the desktop. A panel that
/// was closed can still have the focus, but isn't visible.
fn ours_on_top(h: HWND) -> bool {
    // SAFETY: only reads; a window that is gone gives 0.
    !h.0.is_null() && super::core_c1::is_our_window(h) && unsafe { IsWindowVisible(h).as_bool() && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

/// Something of the taskbar is in use.
fn busy() -> bool {
    if FULLSCREEN_START_PEEK.get() || PANEL_OPEN.get() >= 0 || FLY_OPEN.get() || POP_OPEN.get() || DRAG_ON.get() || START_CONTEXT_MENU_OPEN.get() || super::widgets::wg_is_edit_mode() {
        return true;
    }
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: g has its size set; the rest only reads.
    unsafe {
        let menu = GetGUIThreadInfo(GetCurrentThreadId(), &mut g).is_ok() && (g.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0)) != 0;
        menu || ours_on_top(GetForegroundWindow())
    }
}

/// The mouse is on the taskbar, between it and the edge, or on something that belongs to it.
fn mouse_near(parts: &[Pill]) -> bool {
    let mut pt = POINT::default();
    // SAFETY: pt lives for the call.
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return false;
    }
    let gap = s(super::state::MARGIN_B as f32) + s(4.0);
    let inside = |r: &RECT| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
    parts.iter().any(|p| inside(&RECT { left: p.x - gap, top: p.y - gap, right: p.x + p.w + gap, bottom: p.y + p.ht + gap }))
        || lines_wanted().iter().any(inside)
        // SAFETY: only asks which window is there.
        || ours_on_top(unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) })
}

/// The places of the lines: at each edge with a taskbar, on each screen that has one.
fn lines_wanted() -> Vec<RECT> {
    let kept = super::core_c2::all_reserved();
    let main = super::monitors::target_monitor().monitor;
    let mut screens = vec![main];
    if super::state::ALL_SCREENS.get() {
        screens.extend(super::monitors::enumerate_monitors().iter().map(|m| m.monitor).filter(|m| *m != main));
    }
    screens
        .iter()
        .flat_map(|m| {
            let all = [
                RECT { top: m.bottom - PX, ..*m },
                RECT { bottom: m.top + PX, ..*m },
                RECT { right: m.left + PX, ..*m },
                RECT { left: m.right - PX, ..*m },
            ];
            (0..4).filter(|i| kept[*i] > 0).map(move |i| all[i]).collect::<Vec<_>>()
        })
        .collect()
}

/// Lightweight OLE drop target on the hidden edge strip: reveals an auto-hidden taskbar as soon as
/// the user drags files or objects to the screen edge without any background polling (U3).
#[windows::core::implement(windows::Win32::System::Ole::IDropTarget)]
struct EdgeDropTarget;

impl windows::Win32::System::Ole::IDropTarget_Impl for EdgeDropTarget_Impl {
    fn DragEnter(
        &self,
        _: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        _: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        if HIDE.get() {
            // SAFETY: GetTickCount64 has no preconditions.
            LAST.set(unsafe { GetTickCount64() });
            go(false);
        }
        if !pdweffect.is_null() {
            // SAFETY: caller provides valid writable pointer per IDropTarget contract.
            unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        _: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        if HIDE.get() {
            LAST.set(unsafe { GetTickCount64() });
            go(false);
        }
        if !pdweffect.is_null() {
            unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        _: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        _: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        if !pdweffect.is_null() {
            unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
        }
        Ok(())
    }
}

unsafe extern "system" fn line_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if HIDE.get() {
                LAST.set(GetTickCount64());
                go(false);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// The lines are there exactly while the taskbar isn't.
fn lines(show: bool) {
    let want = if show { lines_wanted() } else { Vec::new() };
    if *LINES_AT.borrow() == want {
        return; // asked twice a second
    }
    LINES_AT.borrow_mut().clone_from(&want);
    let mut l = std::mem::take(&mut *LINES.borrow_mut());
    for h in l.drain(want.len().min(l.len())..) {
        // SAFETY: our own window; revoke drop target before destroying.
        unsafe {
            let _ = windows::Win32::System::Ole::RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
    }
    for (i, r) in want.iter().enumerate() {
        // SAFETY: plain window calls on the UI thread.
        unsafe {
            if i >= l.len() {
                super::core_c4b::reg_class(w!("AetherRSBarLine"), Some(line_proc), WNDCLASS_STYLES(0), true);
                let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let Ok(h) = CreateWindowExW(ex, w!("AetherRSBarLine"), PCWSTR::null(), WS_POPUP, r.left, r.top, PX, PX, None, None, Some(HI.get()), None) else { break };
                // Alpha 1: not visible, but the mouse still finds it.
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA);
                let dt: windows::Win32::System::Ole::IDropTarget = EdgeDropTarget.into();
                let _ = windows::Win32::System::Ole::RegisterDragDrop(h, &dt);
                l.push(h);
            }
            let _ = SetWindowPos(l[i], Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
    *LINES.borrow_mut() = l;
    super::personal::corners_up();
}

fn timer(ms: u32) {
    let (id, old) = TIMER.get();
    if old == ms {
        return;
    }
    // SAFETY: a timer of this thread, ended by its own number.
    unsafe {
        if id != 0 {
            let _ = KillTimer(None, id);
        }
        TIMER.set(if ms == 0 { (0, 0) } else { (SetTimer(None, 0, ms, Some(tick)), ms) });
    }
}

/// Nothing may lie beyond the edge, or the taskbar would slide over the next screen.
fn may_slide() -> bool {
    let m = super::monitors::target_monitor().monitor;
    let kept = super::core_c2::all_reserved();
    let (x, y) = ((m.left + m.right) / 2, (m.top + m.bottom) / 2);
    let beyond = [(x, m.bottom + 1), (x, m.top - 2), (m.left - 2, y), (m.right + 1, y)];
    // SAFETY: only asks which screen is there.
    (0..4).all(|i| kept[i] == 0 || unsafe { MonitorFromPoint(POINT { x: beyond[i].0, y: beyond[i].1 }, MONITOR_DEFAULTTONULL) }.0.is_null())
}

fn go(hide: bool) {
    if HIDE.replace(hide) == hide {
        return;
    }
    if !hide {
        lines(false);
    }
    // SAFETY: no parameters.
    TICK.set(unsafe { GetTickCount64() });
    if !may_slide() {
        AT.set(if hide { 1.0 } else { 0.0 });
    }
    timer(10);
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    if QUITTING.get() {
        return timer(0);
    }
    let to = if HIDE.get() { 1.0 } else { 0.0 };
    if TIMER.get().1 != 10 {
        return think();
    }
    let now = GetTickCount64();
    let step = (now.saturating_sub(TICK.replace(now)) as f32 / SLIDE).clamp(0.02, 1.0);
    let was = AT.get();
    let at = if to > was { (was + step).min(1.0) } else { (was - step).max(0.0) };
    AT.set(at);
    if at == to {
        timer(0);
        super::core_c2::apply_pills(true); // shows or hides the windows; asks think() what comes next
        lines(HIDE.get() && !FULLSCREEN.get());
        return;
    }
    if was >= 1.0 {
        super::core_c2::apply_pills(true); // they come back, still outside
        return;
    }
    for i in 0..NBOTTOM {
        let p = PILLS.borrow()[i as usize];
        if p.h.0.is_null() || !p.shown {
            continue;
        }
        let (dx, dy) = shift(i, &p);
        let _ = SetWindowPos(p.h, None, p.x + dx, p.y + dy, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
        PILLS.borrow_mut()[i as usize].applied = RECT { left: p.x + dx, top: p.y + dy, right: p.x + dx + p.w, bottom: p.y + dy + p.ht };
    }
}

/// Should the taskbar be there? Asked whenever it is put in its place, and while it is out.
pub fn think() {
    let parts = if on() { parts() } else { Vec::new() };
    if parts.is_empty() {
        if HIDE.replace(false) || moving() {
            AT.set(0.0);
        }
        timer(0);
        return lines(false);
    }
    if FULLSCREEN.get() && !FULLSCREEN_START_PEEK.get() {
        if TIMER.get().1 != 10 {
            timer(0);
        }
        return lines(false);
    }
    // SAFETY: no parameters.
    let now = unsafe { GetTickCount64() };
    let fg = FG_RECT.get();
    let app = super::core_c3b::LAST_APP.get();
    // SAFETY: only asks about a window; one that is gone is not visible.
    let there = FG_VALID.get() && unsafe { IsWindowVisible(app).as_bool() && !IsIconic(app).as_bool() };
    let free = BAR_HIDE.get() == 2 && !(there && parts.iter().any(|p| meets(&RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht }, &fg)));
    // The mouse only counts while the taskbar is out: it comes out at the edge, not somewhere near it.
    if free || now < UNTIL.get() || busy() || !HIDE.get() && mouse_near(&parts) {
        LAST.set(now);
        go(false);
    } else if now.saturating_sub(LAST.get()) >= STAYS {
        go(true);
    }
    if TIMER.get().1 != 10 {
        timer(if HIDE.get() || free { 0 } else { 200 });
        lines(HIDE.get());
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
        let was = BAR_HIDE.replace(1);
        assert_eq!(space([56, 0, 0, 40]), [2, 0, 0, 2]);
        BAR_HIDE.set(0);
        assert_eq!(space([56, 0, 0, 40]), [56, 0, 0, 40]);
        BAR_HIDE.set(was);
    }
}
