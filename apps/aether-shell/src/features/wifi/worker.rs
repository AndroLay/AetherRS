//! The thread `w12-wlan`: carries out one command, sends what it found and ends.

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_BSS_TYPE, L2_NOTIFICATION_DATA, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST,
    WLAN_NOTIFICATION_SOURCE_ACM, wlan_connection_mode_profile, wlan_interface_state_connected,
    wlan_notification_acm_connection_attempt_fail, wlan_notification_acm_connection_complete,
    wlan_notification_acm_disconnected, wlan_notification_acm_scan_complete, wlan_notification_acm_scan_fail,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForSingleObject};
use aether_shell_rt::ids::WM_W12_WLAN;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use crate::wide::{pcw, to_wide_z};
use super::state::{Cmd, Found, Request};
use super::wlan::*;

/// Shared with the notification callback; read across threads.
struct Context {
    ev: HANDLE,
    want1: AtomicU32,
    want2: AtomicU32,
}

/// WLAN callback: the ACM code we wait for wakes the worker.
unsafe extern "system" fn on_event(d: *mut L2_NOTIFICATION_DATA, ctx: *mut c_void) {
    if ctx.is_null() || d.is_null() {
        return;
    }
    // SAFETY: the worker takes the callback away before its Context goes.
    let cx = unsafe { &*(ctx as *const Context) };
    // SAFETY: Windows gives a structure that lives during the call; not null (checked above).
    let (src, code) = unsafe { ((*d).NotificationSource.0, (*d).NotificationCode) };
    if src == WLAN_NOTIFICATION_SOURCE_ACM.0
        && (code == cx.want1.load(Ordering::SeqCst) || code == cx.want2.load(Ordering::SeqCst))
    {
        let _ = unsafe { SetEvent(cx.ev) };
    }
}

/// Clears the ACM signal on the event.
fn reset_ev(ev: HANDLE) {
    if !ev.0.is_null() {
        let _ = unsafe { ResetEvent(ev) };
    }
}

/// 1 while the worker runs. The worker takes it back itself when nobody can receive its result any more.
static BUSY: AtomicI32 = AtomicI32::new(0);
static RESULTS: aether_core::sync::MsgQueue<Found> = aether_core::sync::MsgQueue::new();

/// Sends the worker's result to the UI with `WM_W12_WLAN` via safe `MsgQueue` (`LPARAM(0)`).
fn send(h: HANDLE, g: Option<&GUID>, err: WIN32_ERROR, fin: bool) {
    let mut r = Found::new(err, fin);
    if err == ERROR_SUCCESS {
        if let Some(g) = g {
            read(h, g, &mut r);
        }
    }
    if RESULTS.post(MSG.get(), WM_W12_WLAN, 0, r).is_ok() {
        return;
    }
    if fin {
        BUSY.store(0, Ordering::SeqCst); // the UI won't get the final result: release the mark here
    }
}

/// The WLAN worker's body.
fn work(q: Request) {
    let ev = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap_or(HANDLE(std::ptr::null_mut()));
    let cx = Context {
        ev,
        want1: AtomicU32::new(0xFFFF),
        want2: AtomicU32::new(0xFFFF),
    };
    let mut h = HANDLE(std::ptr::null_mut());
    let mut ver: u32 = 0;
    let mut err = WIN32_ERROR(unsafe { wlan_open_handle(2, std::ptr::null(), &mut ver, &mut h) });
    let mut g = GUID::zeroed();
    let mut have = false;
    if err == ERROR_SUCCESS {
        let mut il: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let e = unsafe { wlan_enum_interfaces(h, std::ptr::null(), &mut il) };
        if WIN32_ERROR(e) == ERROR_SUCCESS && !il.is_null() {
            // SAFETY: Windows' own list, with the number of entries it says; it is freed once.
            unsafe {
                let n = (*il).dwNumberOfItems as usize;
                let items = std::slice::from_raw_parts(
                    std::ptr::addr_of!((*il).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>(),
                    n,
                );
                // prefer the connected adapter
                for it in items {
                    if !have || it.isState.0 == wlan_interface_state_connected.0 {
                        g = it.InterfaceGuid;
                        have = true;
                    }
                }
                wlan_free_memory(il as *const c_void);
            }
        }
        if !have {
            err = ERROR_NOT_FOUND;
        }
    }
    if have && !cx.ev.0.is_null() {
        unsafe {
            wlan_register_notification(
                h,
                WLAN_NOTIFICATION_SOURCE_ACM.0,
                BOOL(1),
                Some(on_event),
                (&cx as *const Context).cast(),
                std::ptr::null(),
                std::ptr::null_mut(),
            );
        }
    }

    let cmd = q.cmd;
    if have && cmd == Cmd::Connect {
        // a saved profile: Windows uses the password it has
        let prof = to_wide_z(&q.prof);
        let cp = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: pcw(&prof),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: DOT11_BSS_TYPE(q.bss),
            dwFlags: 0,
        };
        cx.want1
            .store(wlan_notification_acm_connection_complete.0 as u32, Ordering::SeqCst);
        cx.want2
            .store(wlan_notification_acm_connection_attempt_fail.0 as u32, Ordering::SeqCst);
        reset_ev(cx.ev);
        let rc = unsafe { wlan_connect(h, &g, &cp, std::ptr::null()) };
        if WIN32_ERROR(rc) == ERROR_SUCCESS && !cx.ev.0.is_null() {
            let _ = unsafe { WaitForSingleObject(cx.ev, 12000) };
        }
    } else if have && cmd == Cmd::Disconnect {
        let code = wlan_notification_acm_disconnected.0 as u32;
        cx.want1.store(code, Ordering::SeqCst);
        cx.want2.store(code, Ordering::SeqCst);
        reset_ev(cx.ev);
        let rc = unsafe { wlan_disconnect(h, &g, std::ptr::null()) };
        if WIN32_ERROR(rc) == ERROR_SUCCESS && !cx.ev.0.is_null() {
            let _ = unsafe { WaitForSingleObject(cx.ev, 4000) };
        }
    } else if have {
        // scan: show the cache first, then the new scan (at most about 5 seconds)
        send(h, Some(&g), ERROR_SUCCESS, false);
        cx.want1
            .store(wlan_notification_acm_scan_complete.0 as u32, Ordering::SeqCst);
        cx.want2
            .store(wlan_notification_acm_scan_fail.0 as u32, Ordering::SeqCst);
        reset_ev(cx.ev);
        let rc = unsafe { wlan_scan(h, &g, std::ptr::null(), std::ptr::null(), std::ptr::null()) };
        if WIN32_ERROR(rc) == ERROR_SUCCESS && !cx.ev.0.is_null() {
            let _ = unsafe { WaitForSingleObject(cx.ev, 5000) };
        }
    }

    // waits for a running callback; after WlanCloseHandle the event can be closed
    send(
        h,
        if have { Some(&g) } else { None },
        if have { ERROR_SUCCESS } else { err },
        true,
    );
    if !h.0.is_null() {
        unsafe { wlan_close_handle(h, std::ptr::null()) };
    }
    if !cx.ev.0.is_null() {
        let _ = unsafe { CloseHandle(cx.ev) };
    }
}

pub(super) fn busy() -> bool {
    BUSY.load(Ordering::SeqCst) != 0
}

/// Starts the thread. `false`: there is none, so nothing will arrive.
pub(super) fn start(q: Request) -> bool {
    BUSY.store(1, Ordering::SeqCst);
    let started = aether_core::background::aside("w12-wlan", move || work(q));
    if !started {
        BUSY.store(0, Ordering::SeqCst);
    }
    started
}

/// The newest result, from `WM_W12_WLAN`. With the last one of a command the worker is free again.
pub(super) fn take() -> Option<Found> {
    let r = RESULTS.drain().into_iter().last()?;
    if r.fin {
        BUSY.store(0, Ordering::SeqCst);
    }
    Some(r)
}
