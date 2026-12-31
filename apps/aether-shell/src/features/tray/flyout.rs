//! The window with the icons: pointer, keys, clicks, and the wait while a program shows its icon's menu.

use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use aether_shell_rt::bar::FLY;
use aether_shell_rt::ids::WM_W12_RENDER;
use aether_shell_rt::mica::mica_moved;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::{HI, w12_invalidate};
use crate::shell::hooks::tb;
use super::{view, with};
use super::effects::{close_flyout, run, window_of};
use super::update::click_messages;

/// Looks whether the user went somewhere else while a program's menu is open.
const T_MENU: usize = 7;

/// Makes the window, hidden.
pub fn create() -> HWND {
    // SAFETY: the class is registered by `register_classes`.
    unsafe {
        let made = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("AetherRSShellFlyout"),
            w!(""),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(HI.get()),
            None,
        );
        let Ok(h) = made else { return HWND::default() };
        let _ = SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut _)));
        h
    }
}

fn point(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as u16 as i16 as i32, (lp.0 >> 16 & 0xFFFF) as u16 as i16 as i32)
}

pub(super) unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_WINDOWPOSCHANGED => mica_moved(h, lp),
        WM_NCCALCSIZE if wp.0 != 0 => return LRESULT(0),
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp),
        WM_GETMINMAXINFO => {
            // SAFETY: Windows passes a MINMAXINFO with this message.
            (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 1, y: 1 };
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            view::render(h);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            // a click outside closes it
            if (wp.0 & 0xFFFF) as u32 != WA_INACTIVE {
                run(with(|t| t.stop_hold()));
            } else if with(|t| t.flyout.hold == 0) {
                close_flyout();
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_MENU => {
            if went_elsewhere() {
                close_flyout();
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            key(h, VIRTUAL_KEY(wp.0 as u16));
            return LRESULT(0);
        }
        // Shift+F10 comes with this one.
        WM_SYSKEYDOWN if wp.0 == VK_F10.0 as usize => {
            key(h, VK_APPS);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            pointer_moved(h, lp);
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|t| {
                t.flyout.tracking = false;
                t.hover(None);
            });
            (tb().tip_hide)();
            let _ = w12_invalidate(h, None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_LBUTTONDBLCLK => {
            clicked(m, lp);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

fn pointer_moved(h: HWND, lp: LPARAM) {
    if !with(|t| std::mem::replace(&mut t.flyout.tracking, true)) {
        let mut t = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            dwHoverTime: 0,
        };
        // SAFETY: asks for one WM_MOUSELEAVE for our own window.
        let _ = unsafe { TrackMouseEvent(&mut t) };
    }
    let (x, y) = point(lp);
    let Some(cell) = with(|t| {
        let k = t.flyout.grid.hit(x, y);
        t.hover(k).then_some(k)
    }) else {
        return;
    };
    let _ = w12_invalidate(h, None, false);
    match cell {
        Some(k) => view::show_tip(k),
        None => (tb().tip_hide)(),
    }
}

/// The arrows go through the icons, Enter is a click, and the menu key a right click.
fn key(h: HWND, k: VIRTUAL_KEY) {
    if k == VK_ESCAPE {
        return close_flyout();
    }
    let click = match k {
        VK_RETURN | VK_SPACE => WM_LBUTTONUP,
        VK_APPS => WM_RBUTTONUP,
        _ => {
            if let Some(k) = with(|t| t.step(k)) {
                let _ = w12_invalidate(h, None, false);
                view::show_tip(k);
            }
            return;
        }
    };
    let at = with(|t| t.flyout.hot.map(|k| (t.flyout.grid.corner(k), t.flyout.grid.cell / 2)));
    if let Some(((x, y), half)) = at {
        clicked(click, crate::shell::points::make_lparam(x + half, y + half));
    }
}

/// Pass a click on to the icon's program.
fn clicked(mouse: u32, lp: LPARAM) {
    let (x, y) = point(lp);
    let Some(k) = with(|t| t.flyout.grid.hit(x, y)) else { return };
    (tb().tip_hide)();
    let found = with(|t| t.in_cell(k).map(|i| (window_of(i.hwnd), i.callback, i.uid, i.version, t.flyout.center(k))));
    let Some((hwnd, callback, uid, version, (x, y))) = found else { return };
    let mut pid = 0;
    // SAFETY: pid is an output parameter; a window that is gone gives 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return; // the program ended; `check` takes the icon away
    }
    if mouse == WM_RBUTTONUP {
        keep_open_for_menu(pid);
    } else {
        run(with(|t| t.stop_hold()));
    }
    if callback == 0 {
        return;
    }
    // SAFETY: messages without pointers. The program's window or menu may come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(pid);
        for (w, l) in click_messages(version, uid, mouse, POINT { x, y }) {
            let _ = PostMessageW(Some(hwnd), callback, WPARAM(w), LPARAM(l));
        }
    }
}

/// A program shows its icon's menu: the flyout loses the focus but stays, until a click somewhere else.
fn keep_open_for_menu(pid: u32) {
    // SAFETY: questions, and a timer for our own window.
    let front = unsafe {
        // Forget the presses up to now.
        for k in [VK_LBUTTON, VK_RBUTTON, VK_ESCAPE] {
            GetAsyncKeyState(k.0 as i32);
        }
        SetTimer(Some(FLY.get()), T_MENU, 30, None);
        GetForegroundWindow().0 as isize
    };
    with(|t| (t.flyout.hold, t.flyout.hold_front) = (pid, front));
}

pub(super) fn stop_watching_menu() {
    // SAFETY: our own timer.
    let _ = unsafe { KillTimer(Some(FLY.get()), T_MENU) };
}

/// Is a classic menu (`#32768`) of any program open?
pub(super) fn classic_menu_open() -> bool {
    // SAFETY: only looks for a window.
    unsafe { FindWindowW(w!("#32768"), PCWSTR::null()).is_ok_and(|m| IsWindowVisible(m).as_bool()) }
}

fn is_menu(h: HWND) -> bool {
    let mut b = [0u16; 16];
    // SAFETY: b is an output buffer.
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n]) == "#32768"
}

fn process_of(h: HWND) -> u32 {
    let mut p = 0;
    // SAFETY: p is an output parameter.
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}

/// While a program's menu is open: did the user go somewhere else?
fn went_elsewhere() -> bool {
    let (pid, front_then) = with(|t| (t.flyout.hold, t.flyout.hold_front));
    if pid == 0 {
        return false;
    }
    let fly = FLY.get();
    // SAFETY: reads key states, the pointer and facts about windows; nothing is changed.
    unsafe {
        let pressed = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) != 0;
        // All are always asked, so that no press is left over for the next time.
        let (left, right, esc) = (pressed(VK_LBUTTON), pressed(VK_RBUTTON), pressed(VK_ESCAPE));
        if left || right {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let at = GetAncestor(WindowFromPoint(pt), GA_ROOT);
            // The taskbar takes no focus and decides on its own (the arrow closes the flyout).
            let bar = process_of(at) == std::process::id() && GetWindowLongPtrW(at, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0;
            if at != fly && !bar && !is_menu(at) && process_of(at) != pid {
                return true;
            }
        }
        if esc && !classic_menu_open() {
            return true;
        }
        // A choice in the menu opened a real window: make room for it.
        let front = GetForegroundWindow();
        let changed = !front.is_invalid() && front != fly && front.0 as isize != front_then;
        changed && IsWindowVisible(front).as_bool() && GetWindowLongPtrW(front, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0
    }
}
