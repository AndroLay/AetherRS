//! Win32 helpers on top of `windows`: wide strings, clipboard, popup menus, DWM attributes (Mica, rounded corners,
//! dark theme) and reading coordinates.

use std::ffi::{c_void, CString};
use std::path::PathBuf;
use std::ptr::null;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetClientRect, SetForegroundWindow,
    TrackPopupMenu, MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
};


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
    let p = GlobalLock(h) as *const u8;
    let out = if p.is_null() { Vec::new() } else { files_in(std::slice::from_raw_parts(p, GlobalSize(h))) };
    let _ = GlobalUnlock(h);
    let _ = GlobalFree(Some(h));
    out
}

/// The names in a DROPFILES block: pFiles (u32 offset), pt (2 x i32), fNC (i32), fWide (i32), then the names, each with a
/// zero behind it. Another program made it, so nothing is read beyond its end.
fn files_in(b: &[u8]) -> Vec<PathBuf> {
    let number = |at: usize| b.get(at..at + 4).map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]));
    let (Some(from), Some(wide)) = (number(0), number(16)) else { return Vec::new() };
    let names = b.get(from as usize..).unwrap_or_default();
    if wide != 0 {
        let units: Vec<u16> = names.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        units.split(|&u| u == 0).take_while(|n| !n.is_empty()).map(|n| PathBuf::from(String::from_utf16_lossy(n))).collect()
    } else {
        names.split(|&u| u == 0).take_while(|n| !n.is_empty()).map(|n| PathBuf::from(String::from_utf8_lossy(n).into_owned())).collect()
    }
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
    aether_core::clipboard::set_text(owner.as_hwnd(), text)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_names_end_with_the_block() {
        let block = |wide: u8, names: &[u8]| [&[20, 0, 0, 0][..], &[0; 12], &[wide, 0, 0, 0], names].concat();
        let two = [PathBuf::from("a"), PathBuf::from("bc")];
        assert_eq!(files_in(&block(0, b"a\0bc\0\0rest")), two);
        assert_eq!(files_in(&block(1, b"a\0\0\0b\0c\0\0\0\0\0x\0")), two);
        // No zeros at the end, a place behind the end, and too short.
        assert_eq!(files_in(&block(1, b"a\0\0\0b\0c\0")), two);
        assert!(files_in(&[&[200, 0, 0, 0][..], &[1; 16]].concat()).is_empty());
        assert!(files_in(&[20, 0, 0]).is_empty());
    }
}
