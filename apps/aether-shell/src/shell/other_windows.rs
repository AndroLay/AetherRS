//! Windows of other programs: going to one, closing, minimizing and hiding it. Windows refuses this for programs that
//! run as administrator, and then the person is told instead of nothing happening.

use aether_shell_rt::prelude::*;

/// Ask a window to close. False = Windows did not deliver it.
pub fn close(h: HWND) -> bool {
    post(h, WM_CLOSE, 0)
}

/// Like the X in the title bar.
pub fn close_by_menu(h: HWND) -> bool {
    post(h, WM_SYSCOMMAND, SC_CLOSE as usize)
}

/// `ShowWindowAsync` for a click of the person.
pub fn show(h: HWND, cmd: SHOW_WINDOW_CMD) -> bool {
    // SAFETY: a window that is gone only gives false.
    let ok = unsafe { ShowWindowAsync(h, cmd) }.as_bool();
    if !ok {
        refused(h);
    }
    ok
}

/// The window's own menu (Restore, Move, Size, Close) at a place on the screen. The window shows it itself, so it also has
/// what the program added to it.
pub fn system_menu(h: HWND, at: POINT) {
    /// What the taskbar of Windows sends for it; it has no name in the documentation.
    const WM_POPUPSYSTEMMENU: u32 = 0x0313;
    // SAFETY: only questions and requests about a window; one that is gone makes them fail.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // A menu closes by a click beside it only when its window may come to the front.
        let _ = AllowSetForegroundWindow(pid);
        if !IsIconic(h).as_bool() {
            let _ = SetForegroundWindow(h);
        }
        let place = LPARAM(((at.y as u16 as isize) << 16) | at.x as u16 as isize);
        if PostMessageW(Some(h), WM_POPUPSYSTEMMENU, WPARAM(0), place).is_err() {
            refused(h);
        }
    }
}

fn post(h: HWND, msg: u32, wp: usize) -> bool {
    // SAFETY: a message without pointers; a window that is gone gives an error.
    let ok = unsafe { PostMessageW(Some(h), msg, WPARAM(wp), LPARAM(0)) }.is_ok();
    if !ok {
        refused(h);
    }
    ok
}

fn refused(h: HWND) {
    // SAFETY: IsWindow takes any handle.
    if !unsafe { IsWindow(Some(h)) }.as_bool() {
        return;
    }
    log("window: Windows refused a command to a window of another program");
    crate::shell::toast::hk_toast("Windows does not allow this: the app runs as administrator", 0xE7BA);
}

/// Windows that were maximized when they were minimized from the dock. They come back with `SW_MAXIMIZE` instead of
/// their normal size. An entry goes away when `activate_window` restores the window or on `EVENT_SYSTEM_MINIMIZEEND`.
static DOCK_MIN_ZOOMED: SyncCell<RefCell<Vec<HWND>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Minimizes a window from the dock. A maximized one is remembered first, so that it comes back maximized.
pub fn minimize_dock_window(h: HWND) {
    if !show(h, SW_MINIMIZE) {
        return;
    }
    unsafe {
        if IsZoomed(h).as_bool() {
            let mut v = DOCK_MIN_ZOOMED.borrow_mut();
            v.retain(|&w| w != h && IsWindow(Some(w)).as_bool());
            if v.len() >= 32 {
                v.remove(0);
            }
            v.push(h);
        }
    }
}

/// Drops the note that `h` was maximized; true when there was one.
pub fn take_dock_zoomed(h: HWND) -> bool {
    let mut v = DOCK_MIN_ZOOMED.borrow_mut();
    let before = v.len();
    v.retain(|&w| w != h);
    v.len() != before
}

/// Restores a minimized window and gives it the focus.
pub fn activate_window(h: HWND) {
    unsafe {
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let has_wp = GetWindowPlacement(h, &mut wp).is_ok();
        let restore_max = take_dock_zoomed(h)
            || (has_wp && (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0);
        if IsIconic(h).as_bool() {
            // Keep it maximized when it was, no matter if it was minimized from the dock, its title bar or with
            // Win+D.
            let cmd = if restore_max { SW_SHOWMAXIMIZED } else { SW_RESTORE };
            let _ = ShowWindowAsync(h, cmd);
            let _ = SetForegroundWindow(h);
            raise_async(h);
            if !restore_max && GetForegroundWindow() != h {
                SwitchToThisWindow(h, true);
            }
            return;
        }
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            if IsZoomed(h).as_bool() {
                raise_async(h);
                let _ = SetForegroundWindow(h);
            } else {
                SwitchToThisWindow(h, true);
            }
        }
    }
}

/// BringWindowToTop for another app's window without waiting for that app.
fn raise_async(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    // SAFETY: only changes the z-order; a dead window just fails.
    let _ = unsafe {
        SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)
    };
}

/// The window's class name. Empty on failure.
pub(crate) fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Read lowercase executable basename for a top-level window (resolving UWP CoreWindow child if hosted).
pub(crate) unsafe fn window_exe_basename(h: HWND) -> Option<String> {
    let mut pid: u32 = 0;
    let cls = class_of(h);
    if cls == "ApplicationFrameWindow" {
        let core = to_wide_z("Windows.UI.Core.CoreWindow");
        if let Ok(c) = FindWindowExW(Some(h), None, pcw(&core), PCWSTR::null()) {
            if !c.0.is_null() {
                GetWindowThreadProcessId(c, Some(&mut pid as *mut u32));
            }
        }
    }
    if pid == 0 {
        GetWindowThreadProcessId(h, Some(&mut pid as *mut u32));
    }
    if pid == 0 {
        return None;
    }
    program_of(h, pid)
}

/// File name in small letters of the program a window belongs to. The same few windows are asked about all the time, and
/// the answer never changes as long as the window is there: it is kept by window and process. No answer is only kept for a
/// moment: a program that is just starting can be asked a little later.
pub(crate) fn program_of(h: HWND, pid: u32) -> Option<String> {
    use std::collections::HashMap;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    static KNOWN: std::sync::Mutex<Option<HashMap<(isize, u32), (Option<String>, std::time::Instant)>>> = std::sync::Mutex::new(None);
    const MOST: usize = 256;
    let key = (h.0 as isize, pid);
    if let Some((n, at)) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|k| k.get(&key)) {
        if n.is_some() || at.elapsed().as_secs() < 2 {
            return n.clone();
        }
    }
    // SAFETY: the handle is closed again; the buffer has the stated size.
    let name = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().and_then(|hp| {
            let mut buf = [0u16; MAX_PATH as usize];
            let mut n = MAX_PATH;
            let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
            let _ = CloseHandle(hp);
            let full = from_wide(&buf[..if ok { n as usize } else { 0 }]);
            full.rsplit(['\\', '/']).next().filter(|b| !b.is_empty()).map(str::to_ascii_lowercase)
        })
    };
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let k = k.get_or_insert_with(HashMap::new);
    if k.len() >= MOST {
        k.clear(); // windows that are long gone; the rest is asked again once
    }
    k.insert(key, (name.clone(), std::time::Instant::now()));
    name
}
