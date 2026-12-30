//! Notices that Windows' own wallpaper settings changed (`HKCU\Control Panel\Desktop`).

use std::ffi::c_void;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RegCloseKey, RegNotifyChangeKeyValue,
    RegOpenKeyExW,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, RegisterWaitForSingleObject, UnregisterWait, WT_EXECUTEONLYONCE,
};
use aether_shell_rt::ids::WM_W12_WALLCHG;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;

static WALL_KEY: SyncCell<Cell<HKEY>> = SyncCell::new(Cell::new(HKEY(std::ptr::null_mut())));
static WALL_EV: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));
static WALL_WAIT: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));

/// the registry key changed: send WM_W12_WALLCHG to the main window.
unsafe extern "system" fn wall_watch_cb(_param: *mut c_void, _fired: bool) {
    let m = MSG.get();
    if !m.0.is_null() {
        let _ = PostMessageW(Some(m), WM_W12_WALLCHG, WPARAM(0), LPARAM(0));
    }
}

pub fn wall_watch_stop() {
    let w = WALL_WAIT.get();
    if !w.0.is_null() {
        let _ = unsafe { UnregisterWait(w) };
        WALL_WAIT.set(HANDLE(std::ptr::null_mut()));
    }
    let e = WALL_EV.get();
    if !e.0.is_null() {
        let _ = unsafe { CloseHandle(e) };
        WALL_EV.set(HANDLE(std::ptr::null_mut()));
    }
    let k = WALL_KEY.get();
    if !k.0.is_null() {
        let _ = unsafe { RegCloseKey(k) };
        WALL_KEY.set(HKEY(std::ptr::null_mut()));
    }
}

/// asks for one message about HKCU\Control Panel\Desktop.
pub fn wall_watch_arm() {
    let w = WALL_WAIT.get();
    if !w.0.is_null() {
        let _ = unsafe { UnregisterWait(w) };
        WALL_WAIT.set(HANDLE(std::ptr::null_mut()));
    }
    if WALL_KEY.get().0.is_null() {
        let mut k = HKEY(std::ptr::null_mut());
        let r = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), None, KEY_NOTIFY, &mut k)
        };
        WALL_KEY.set(if r == ERROR_SUCCESS { k } else { HKEY(std::ptr::null_mut()) });
    }
    if WALL_EV.get().0.is_null() {
        let ev = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
        WALL_EV.set(ev.unwrap_or(HANDLE(std::ptr::null_mut())));
    }
    let k = WALL_KEY.get();
    let e = WALL_EV.get();
    if k.0.is_null() || e.0.is_null() {
        return;
    }
    let r = unsafe { RegNotifyChangeKeyValue(k, false, REG_NOTIFY_CHANGE_LAST_SET, Some(e), true) };
    if r != ERROR_SUCCESS {
        return;
    }
    let mut w_new = HANDLE(std::ptr::null_mut());
    let reg = unsafe {
        RegisterWaitForSingleObject(
            &mut w_new,
            e,
            Some(wall_watch_cb),
            None,
            INFINITE,
            WT_EXECUTEONLYONCE,
        )
    };
    if reg.is_ok() {
        WALL_WAIT.set(w_new);
    }
}
