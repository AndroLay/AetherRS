//! The radios of the PC, Wi-Fi and Bluetooth, through `Windows.Devices.Radios`. Every call is on an MTA thread; async calls
//! are polled briefly. The result comes as WM_W12_RADIO to the main window. The notch and the widgets read it too, as
//! `RAD_WIFI` and `RAD_PEND_*` of the runtime crate.

use std::sync::atomic::Ordering;
use windows::Devices::Radios::{Radio, RadioState};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::Interface;
use aether_shell_rt::bar::{PAN, PANEL_OPEN, PN_QS, PN_WIFI};
use aether_shell_rt::ids::WM_W12_RADIO;
use aether_shell_rt::media::async_status;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{RAD_BUSY, RAD_PEND_KIND, RAD_PEND_ON, RAD_WIFI};
use aether_shell_rt::win::{MSG, w12_invalidate};
use super::with;

/// Bluetooth: 1 = on, 0 = off, -1 = not read yet or not there.
pub fn bluetooth() -> i32 {
    with(|s| s.bluetooth)
}

/// Waits for an async operation, at most about 6 seconds; `true` on success.
fn rad_wait<T: Interface>(op: &T) -> bool {
    for _ in 0..300 {
        let st = async_status(op);
        if st == 1 {
            return true;
        }
        if st >= 2 {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

/// The radio worker: asks for access when needed, changes the radio `kind`, then reads the state.
fn rad_work(kind: i32, on: bool, wifi: &mut i32, bt: &mut i32) {
    if kind != 0 {
        if let Ok(op) = Radio::RequestAccessAsync() {
            rad_wait(&op);
        }
    }
    let Ok(op) = Radio::GetRadiosAsync() else {
        return;
    };
    if !rad_wait(&op) {
        return;
    }
    let Ok(radios) = op.GetResults() else {
        return;
    };
    let n = radios.Size().unwrap_or(0);
    for i in 0..n {
        let Ok(r) = radios.GetAt(i) else {
            continue;
        };
        let k = r.Kind().map(|k| k.0).unwrap_or(0);
        if k == kind || (kind == 99 && (k == 1 || k == 3)) {
            if let Ok(so) = r.SetStateAsync(RadioState(if on { 1 } else { 2 })) {
                rad_wait(&so);
            }
        }
        let rs = r.State().map(|v| v.0).unwrap_or(0);
        if k == 1 {
            *wifi = if *wifi == 1 || rs == 1 { 1 } else { 0 };
        } else if k == 3 {
            *bt = if *bt == 1 || rs == 1 { 1 } else { 0 };
        }
    }
}

/// The radio worker's result (Wi-Fi, Bluetooth) goes to the main window; +1, so that -1 (unknown) fits into WPARAM.
fn rad_thread(kind: i32, on: bool) {
    let mut wifi = -1;
    let mut bt = -1;
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
        rad_work(kind, on, &mut wifi, &mut bt);
        unsafe { RoUninitialize() };
    }
    let posted = unsafe {
        PostMessageW(
            Some(MSG.get()),
            WM_W12_RADIO,
            WPARAM((wifi + 1) as usize),
            LPARAM((bt + 1) as isize),
        )
    };
    if posted.is_err() {
        RAD_BUSY.store(0, Ordering::SeqCst);
    }
}

/// Starts the radio worker: `kind` 0 only reads, 1 Wi-Fi, 3 Bluetooth. `false` while the worker is busy.
pub fn start(kind: i32, on: bool) -> bool {
    if RAD_BUSY.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return false;
    }
    let spawned = std::thread::Builder::new()
        .name("w12-radio".into())
        .spawn(move || rad_thread(kind, on))
        .is_ok();
    if !spawned {
        RAD_BUSY.store(0, Ordering::SeqCst);
        return false;
    }
    if kind != 0 {
        RAD_PEND_KIND.set(kind);
        RAD_PEND_ON.set(on as i32);
    }
    true
}

/// A notch message when a radio changed. Only when the old and new state are known (0 = off, 1 = on, -1 = unknown). A
/// failed reading looks like off, so a wrong message is possible.
fn radio_toast(was: i32, now: i32, name: &str, glyph: u16) {
    if (was == 0 || was == 1) && (now == 0 || now == 1) && was != now {
        let text = format!("{name}: {}", if now == 1 { "On" } else { "Off" });
        crate::shell::toast::hk_toast(&text, glyph);
    }
}

/// The radio worker's result (WM_W12_RADIO), from the window procedure.
pub fn arrived(wp: WPARAM, lp: LPARAM) {
    let was = RAD_WIFI.get();
    let bt_now = lp.0 as i32 - 1;
    let bt_was = with(|s| std::mem::replace(&mut s.bluetooth, bt_now));
    RAD_WIFI.set(wp.0 as i32 - 1);
    RAD_PEND_KIND.set(0);
    RAD_BUSY.store(0, Ordering::SeqCst);
    crate::features::wifi::radio_changed(was);
    radio_toast(was, RAD_WIFI.get(), "Wi-Fi", 0xE701);
    radio_toast(bt_was, bt_now, "Bluetooth", 0xE702);
    let open = PANEL_OPEN.get();
    if (open == PN_QS || open == PN_WIFI) && !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}
