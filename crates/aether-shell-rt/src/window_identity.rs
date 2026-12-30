//! Which program a window belongs to.

use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use crate::paths::{MAX_PATH, copy_wide, lower};
use crate::prelude::*;
use crate::session::DIR;

/// loaded at run time; filled in by init.
pub type PfnGetAppUserModelId = unsafe extern "system" fn(HANDLE, *mut u32, PWSTR) -> i32;

pub static PFN_GET_APP_USER_MODEL_ID: SyncCell<Cell<Option<PfnGetAppUserModelId>>> =
    SyncCell::new(Cell::new(None));

/// What identifies a window: AUMID and exe name (lower case), from `resolve_window`.
#[derive(Clone, Debug)]
pub struct WinInfo {
    pub h: HWND,
    pub aumid: String,
    pub exe: String,
    pub seen: bool,
    pub retry: bool,
}

/// Cache of window identities, at most `MAXWC` entries.
pub static WC: SyncCell<RefCell<Vec<WinInfo>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Windows of this process.
pub fn is_our_window(h: HWND) -> bool {
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    pid == unsafe { GetCurrentProcessId() }
}

/// Skins of Rainmeter lie on the desktop like widgets. One can be as large as the screen and even have the focus, and is
/// still no program in full screen.
pub fn is_desktop_skin(class: &str) -> bool {
    class == "RainmeterMeterWindow"
}

/// Windows that belong on the taskbar.
pub fn is_task_window(h: HWND) -> bool {
    aether_core::proc::is_task_window(h) && !crate::hooks::button_hidden(h)
}

/// The window's class name (at most 63 characters).
pub fn window_class(h: HWND) -> String {
    let mut cls = [0u16; 64];
    unsafe { GetClassNameW(h, &mut cls) };
    from_wide(&cls)
}

/// The window's AUMID from its `IPropertyStore`. The crate's `PROPVARIANT` calls `PropVariantClear` when it is
/// dropped.
pub fn property_store_aumid(ps: &IPropertyStore) -> String {
    let Ok(pv) = (unsafe { ps.GetValue(&PK_AUMID) }) else {
        return String::new();
    };
    let s = pv.to_string();
    if s.is_empty() {
        String::new()
    } else {
        copy_wide(&s, 256)
    }
}

/// Fills in AUMID and exe of window `w`. `retry` = a UWP window that has no CoreWindow yet.
pub(super) fn resolve_window(w: &mut WinInfo) {
    w.aumid.clear();
    w.exe.clear();
    w.retry = false;
    let mut aumid = String::new();
    if let Ok(ps) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(w.h) } {
        aumid = property_store_aumid(&ps);
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(w.h, Some(&mut pid as *mut u32)) };
    if window_class(w.h) == "ApplicationFrameWindow" {
        // UWP: the real process owns the child window CoreWindow.
        let core = to_wide_z("Windows.UI.Core.CoreWindow");
        match unsafe { FindWindowExW(Some(w.h), None, pcw(&core), PCWSTR::null()) } {
            Ok(c) if !c.0.is_null() => {
                unsafe { GetWindowThreadProcessId(c, Some(&mut pid as *mut u32)) };
            }
            _ => w.retry = true,
        }
    }
    let mut exe = String::new();
    if let Ok(hproc) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        let mut buf = [0u16; MAX_PATH];
        let mut n = MAX_PATH as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(hproc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
        };
        if ok.is_ok() {
            exe = from_wide(&buf);
        }
        if aumid.is_empty() {
            if let Some(get_aumid) = PFN_GET_APP_USER_MODEL_ID.get() {
                let mut len: u32 = 256;
                let mut ab = [0u16; 256];
                if unsafe { get_aumid(hproc, &mut len, PWSTR(ab.as_mut_ptr())) } == 0 {
                    aumid = from_wide(&ab);
                }
            }
        }
        let _ = unsafe { CloseHandle(hproc) };
    }
    // The system's process keeps its path to itself; the button still needs a name and an icon.
    if exe.is_empty() && aether_core::proc::is_admin_question(w.h) {
        exe = format!("{}\\System32\\consent.exe", std::env::var("SystemRoot").unwrap_or_default());
    }
    w.aumid = aumid;
    w.exe = lower(&exe);
    // A deploy renames a running aetherfiles to "aetherfiles-before-deploy-*.exe"; its windows still belong to the
    // File Explorer icon.
    let dir = lower(&DIR.borrow());
    if let Some(name) = w.exe.strip_prefix(&format!("{}\\", dir)) {
        if name.starts_with("aetherfiles") && name.ends_with(".exe") && name != "aetherfiles.exe" {
            w.exe = format!("{}\\aetherfiles.exe", dir);
        }
    }
    if !w.aumid.is_empty() {
        w.retry = false;
    }
}

/// The identity of window `h` from the cache `WC`; a new entry is made when needed. Gives a copy, so `WC` is not
/// borrowed while Win32 is called.
pub fn window_identity(h: HWND) -> Option<WinInfo> {
    let found = WC.borrow().iter().position(|w| w.h == h);
    if let Some(i) = found {
        let mut info = {
            let mut list = WC.borrow_mut();
            list[i].seen = true;
            list[i].clone()
        };
        if info.retry {
            resolve_window(&mut info);
            if let Some(slot) = WC.borrow_mut().get_mut(i) {
                *slot = info.clone();
            }
        }
        return Some(info);
    }
    if WC.borrow().len() >= MAXWC as usize {
        return None;
    }
    let mut info = WinInfo {
        h,
        aumid: String::new(),
        exe: String::new(),
        seen: true,
        retry: false,
    };
    resolve_window(&mut info);
    WC.borrow_mut().push(info.clone());
    Some(info)
}

pub const PK_AUMID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

pub const MAXWC: i32 = 512;
