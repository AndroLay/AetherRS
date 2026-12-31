//! Hears when a value of a registry key changes. Costs no thread of its own and no timer: Windows signals an event, and
//! the wait of the system's thread pool turns that into a message for a window.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
};
use windows::Win32::System::Threading::{
    CreateEventW, RegisterWaitForSingleObject, UnregisterWaitEx, INFINITE, WT_EXECUTEINWAITTHREAD,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::wide::{pcw, to_wide_z};

/// The message a change becomes.
struct Tell {
    window: isize,
    msg: u32,
    wp: usize,
}

/// One key that is listened to, until this is dropped.
pub struct Watch {
    key: HKEY,
    event: HANDLE,
    wait: HANDLE,
    /// Read by `changed` on another thread; lives until the wait has ended.
    _tell: Box<Tell>,
}

unsafe extern "system" fn changed(tell: *mut c_void, _timeout: bool) {
    // SAFETY: `Watch` keeps it until `UnregisterWaitEx` has waited for the last call of this function.
    let t = unsafe { &*tell.cast::<Tell>() };
    // SAFETY: a message without pointers; a window that is gone only gives an error.
    let _ = unsafe { PostMessageW(Some(HWND(t.window as *mut c_void)), t.msg, WPARAM(t.wp), LPARAM(0)) };
}

impl Watch {
    /// Listens to the values directly in this key, and posts `msg` with `wp` to `window` for the next change. `arm` asks
    /// for the one after it. None when the key isn't there.
    pub fn new(root: HKEY, subkey: &str, window: HWND, msg: u32, wp: usize) -> Option<Self> {
        let sub = to_wide_z(subkey);
        let mut key = HKEY::default();
        // SAFETY: the name ends with a zero; `key` lives for the call and is closed in `drop`.
        if unsafe { RegOpenKeyExW(root, pcw(&sub), None, KEY_NOTIFY, &mut key) } != ERROR_SUCCESS {
            return None;
        }
        // SAFETY: an event without a name; closed in `drop`.
        let event = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
        let tell = Box::new(Tell { window: window.0 as isize, msg, wp });
        let mut w = Self { key, event, wait: HANDLE::default(), _tell: tell };
        let context: *const Tell = &*w._tell;
        // SAFETY: the event and `context` stay valid until `drop` has ended the wait.
        let waits = !event.is_invalid()
            && unsafe {
                RegisterWaitForSingleObject(&mut w.wait, event, Some(changed), Some(context.cast()), INFINITE, WT_EXECUTEINWAITTHREAD)
            }
            .is_ok();
        (waits && w.arm()).then_some(w)
    }

    /// Asks for one more message. Call it when the message came, before reading the value, so that no change is missed.
    pub fn arm(&self) -> bool {
        // SAFETY: both handles are open as long as `self` is there.
        unsafe { RegNotifyChangeKeyValue(self.key, false, REG_NOTIFY_CHANGE_LAST_SET, Some(self.event), true) == ERROR_SUCCESS }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: handles of our own. The wait ends first and is waited for, because closing the key signals the event.
        unsafe {
            if !self.wait.is_invalid() {
                let _ = UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE));
            }
            let _ = RegCloseKey(self.key);
            if !self.event.is_invalid() {
                let _ = CloseHandle(self.event);
            }
        }
    }
}
