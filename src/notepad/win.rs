//! Win32 helpers on top of `windows`: wide strings, clipboard, popup menus, DWM attributes (Mica, rounded corners,
//! dark theme) and reading coordinates.
#![allow(dead_code)]

use std::ffi::{c_void, CString};
use std::path::PathBuf;
use std::ptr::null;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetClientRect, SendMessageW, SetForegroundWindow,
    TrackPopupMenu, MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
};

const CF_UNICODETEXT: u32 = 13;

/// Accepts either `HWND` or a raw `*mut c_void` handle (for callers outside `notepad`).
pub trait AsHwnd {
    fn as_hwnd(self) -> HWND;
}

impl AsHwnd for HWND {
    fn as_hwnd(self) -> HWND {
        self
    }
}

impl AsHwnd for *mut c_void {
    fn as_hwnd(self) -> HWND {
        HWND(self)
    }
}

/// One item of a popup menu: a command (id, text; "\t" separates the shortcut) or a separator.
pub enum Item<'a> {
    Cmd(u32, &'a str),
    Sep,
}

/// A UTF-16 string with a final NUL for Win32 calls.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The address of `name` in `dll`, loaded only when needed; 0 on failure. A static import from shell32 or comdlg32
/// would load that DLL at the start, and its set-up takes private memory even when it is hardly used.
pub unsafe fn proc_addr(dll: &str, name: &str) -> usize {
    let w = wide(dll);
    let Ok(m) = LoadLibraryExW(PCWSTR(w.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
        return 0;
    };
    let Ok(n) = CString::new(name) else { return 0 };
    GetProcAddress(m, PCSTR(n.as_ptr() as *const u8)).map_or(0, |f| f as usize)
}

/// ShellExecuteW with the verb "open" (shell32 is loaded on the call).
pub unsafe fn shell_open(hwnd: HWND, file: &str) {
    type F = unsafe extern "system" fn(*mut c_void, *const u16, *const u16, *const u16, *const u16, i32) -> isize;
    let a = proc_addr("shell32.dll", "ShellExecuteW");
    if a == 0 {
        return;
    }
    let f = std::mem::transmute::<usize, F>(a);
    let verb = wide("open");
    let path = wide(file);
    f(hwnd.0, verb.as_ptr(), path.as_ptr(), null(), null(), 1);
}

/// The paths of an HDROP from WM_DROPFILES. Read straight from the DROPFILES struct, so DragQueryFileW (shell32)
/// isn't needed. The handle is freed here, like DragFinish does.
pub unsafe fn drop_paths(h: usize) -> Vec<PathBuf> {
    let h = HGLOBAL(h as *mut c_void);
    let mut out = Vec::new();
    let p = GlobalLock(h) as *const u8;
    if p.is_null() {
        let _ = GlobalFree(Some(h));
        return out;
    }
    // DROPFILES: pFiles (u32 offset), pt (2 x i32), fNC (i32), fWide (i32).
    let off = std::ptr::read_unaligned(p as *const u32) as usize;
    let is_wide = std::ptr::read_unaligned(p.add(16) as *const i32) != 0;
    let base = p.add(off);
    if is_wide {
        let mut s = base as *const u16;
        loop {
            let mut n = 0usize;
            while *s.add(n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            out.push(PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(s, n))));
            s = s.add(n + 1);
        }
    } else {
        let mut s = base;
        loop {
            let mut n = 0usize;
            while *s.add(n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            out.push(PathBuf::from(String::from_utf8_lossy(std::slice::from_raw_parts(s, n)).into_owned()));
            s = s.add(n + 1);
        }
    }
    let _ = GlobalUnlock(h);
    let _ = GlobalFree(Some(h));
    out
}

/// Sends a message to a window and waits for the answer.
pub unsafe fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    SendMessageW(hwnd, msg, Some(WPARAM(w)), Some(LPARAM(l))).0
}

/// Client coordinates from lParam (signed 16 bits).
pub fn xy(l: isize) -> (i32, i32) {
    ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32)
}

/// Size of the window's client area.
pub unsafe fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rc: RECT = std::mem::zeroed();
    let _ = GetClientRect(hwnd, &mut rc);
    (rc.right - rc.left, rc.bottom - rc.top)
}

/// Is this virtual key down?
pub unsafe fn key_down(vk: i32) -> bool {
    (GetKeyState(vk) as u16 & 0x8000) != 0
}

/// Shows a popup menu at (x, y) in client coordinates. Gives the chosen id (0 when cancelled).
pub unsafe fn popup(owner: HWND, x: i32, y: i32, items: &[Item]) -> u32 {
    let Ok(menu) = CreatePopupMenu() else {
        return 0;
    };
    let mut texts: Vec<Vec<u16>> = Vec::new();
    for it in items {
        match it {
            Item::Cmd(id, text) => {
                // The shortcut after the tab stays as it is.
                let (name, keys) = text.split_once('\t').map_or((&**text, ""), |(a, b)| (a, b));
                let name = crate::lang::tr(name);
                texts.push(wide(&if keys.is_empty() { name.into_owned() } else { format!("{name}\t{keys}") }));
                let p = texts.last().map_or(PCWSTR::null(), |t| PCWSTR(t.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, *id as usize, p);
            }
            Item::Sep => {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
        }
    }
    let mut pt = POINT { x, y };
    let _ = ClientToScreen(owner, &mut pt);
    let _ = SetForegroundWindow(owner);
    let flags = TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN;
    let id = TrackPopupMenu(menu, flags, pt.x, pt.y, Some(0), owner, None).0 as u32;
    let _ = DestroyMenu(menu);
    id
}

/// DWM attributes of the window: dark theme, rounded corners and Mica. The client area is drawn completely, so Mica
/// is only the ground below it; the attribute is set anyway.
pub unsafe fn frame_style(hwnd: HWND, dark: bool) {
    let set = |attr: DWMWINDOWATTRIBUTE, v: i32| {
        let _ = DwmSetWindowAttribute(hwnd, attr, &v as *const i32 as *const c_void, 4);
    };
    set(DWMWINDOWATTRIBUTE(20), dark as i32); // DWMWA_USE_IMMERSIVE_DARK_MODE
    set(DWMWINDOWATTRIBUTE(33), 2); // DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND
    set(DWMWINDOWATTRIBUTE(38), 2); // DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_MAINWINDOW (Mica)
    // Only 1 px at the bottom: shadow and corners stay, but DWM doesn't draw the system's caption buttons over ours,
    // and black pixels don't become transparent.
    let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 1 };
    let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
}

/// Copies text to the clipboard as CF_UNICODETEXT.
pub unsafe fn clip_set(owner: impl AsHwnd, text: &str) -> bool {
    let owner = owner.as_hwnd();
    let owner_opt = (!owner.0.is_null()).then_some(owner);
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    if OpenClipboard(owner_opt).is_err() {
        return false;
    }
    let _ = EmptyClipboard();
    if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) {
        let dst = GlobalLock(mem) as *mut u16;
        if !dst.is_null() {
            std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
            let _ = GlobalUnlock(mem);
            if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(mem.0))).is_err() {
                let _ = GlobalFree(Some(mem));
            }
        } else {
            let _ = GlobalFree(Some(mem));
        }
    }
    let _ = CloseClipboard();
    true
}

/// Takes CF_UNICODETEXT from the clipboard.
pub unsafe fn clip_get(owner: HWND) -> Option<String> {
    let owner_opt = (!owner.0.is_null()).then_some(owner);
    if OpenClipboard(owner_opt).is_err() {
        return None;
    }
    let mut out = None;
    if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
        let hg = HGLOBAL(h.0);
        let p = GlobalLock(hg) as *const u16;
        if !p.is_null() {
            let mut n = 0usize;
            while *p.add(n) != 0 {
                n += 1;
            }
            out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
            let _ = GlobalUnlock(hg);
        }
    }
    let _ = CloseClipboard();
    out
}
