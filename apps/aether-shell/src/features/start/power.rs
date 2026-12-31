//! The power menu: sign out, sleep, restart, shut down, with updates or without.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ACCESS_MASK,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER, SHUTDOWN_REASON,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PCWSTR;
use aether_shell_rt::drawing::{TF_B, TF_GLYPH_MD, TF_SSC, TF_SUB, fill_rr, glyph, stroke_rr, text};
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::mica::surface;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::{pan_hit, pan_hover};
use crate::features::panel_area::ids::{
    PAN_ID_START_DISMISS, PAN_ID_START_NO, PAN_ID_START_OFF, PAN_ID_START_PMENU, PAN_ID_START_RESTART,
    PAN_ID_START_SLEEP, PAN_ID_START_UPD_OFF, PAN_ID_START_UPD_RESTART, PAN_ID_START_WINDOWS, PAN_ID_START_YES,
};
use super::state::START;

/// The power menu.
pub(super) struct PowerState {
    /// Power menu: 0 closed, 1 list, 2 asks before Restart, 3 asks before Shut down.
    pub(super) menu: Cell<i32>,
    pub(super) update_ready: Cell<bool>,
}

impl PowerState {
    pub(super) const fn new() -> Self {
        Self {
            menu: Cell::new(0),
            update_ready: Cell::new(false),
        }
    }
}

/// Runs a command of the power menu.
pub fn start_power_do(what: i32) {
    panel_close();
    if what == 1 {
        type PfnSuspend = unsafe extern "system" fn(u8, u8, u8) -> u8;
        if let Ok(pp) = unsafe { LoadLibraryW(w!("powrprof.dll")) } {
            let proc = unsafe { GetProcAddress(pp, windows::core::PCSTR(b"SetSuspendState\0".as_ptr())) };
            if let Some(p) = proc {
                // SAFETY: the documented type of SetSuspendState.
                let f: PfnSuspend = unsafe { std::mem::transmute(p) };
                unsafe { f(0, 0, 0) };
            }
        }
        return;
    }
    let reason = SHUTDOWN_REASON(
        SHTDN_REASON_MAJOR_OTHER.0 | SHTDN_REASON_MINOR_OTHER.0 | SHTDN_REASON_FLAG_PLANNED.0,
    );
    if what == 4 {
        let _ = unsafe { ExitWindowsEx(EWX_LOGOFF, reason) };
        return;
    }
    let mut tok = HANDLE(std::ptr::null_mut());
    let access = TOKEN_ACCESS_MASK(TOKEN_ADJUST_PRIVILEGES.0 | TOKEN_QUERY.0);
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut tok) }.is_ok() {
        let mut tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: LUID { LowPart: 0, HighPart: 0 },
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        if unsafe { LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut tp.Privileges[0].Luid) }
            .is_ok()
        {
            let _ = unsafe {
                AdjustTokenPrivileges(tok, false, Some(&tp as *const TOKEN_PRIVILEGES), 0, None, None)
            };
        }
        let _ = unsafe { CloseHandle(tok) };
    }
    if what >= 5 && !aether_shell_core::devices::printers::has_active_print_jobs() && aether_core::pe_info::update_initiate_shutdown(what == 5) {
        return;
    }
    let flags = if what == 2 || what == 5 {
        EWX_REBOOT
    } else {
        EXIT_WINDOWS_FLAGS(EWX_SHUTDOWN.0 | EWX_POWEROFF.0)
    };
    let _ = unsafe { ExitWindowsEx(flags, reason) };
}

pub fn power_entries(update: bool) -> Vec<(i32, u16, &'static str)> {
    let mut v = vec![(PAN_ID_START_SLEEP, 0xE708, "Sleep")];
    if update {
        v.push((PAN_ID_START_UPD_RESTART, 0xE777, "Update and restart"));
        v.push((PAN_ID_START_UPD_OFF, 0xE7E8, "Update and shut down"));
    }
    v.push((PAN_ID_START_RESTART, 0xE72C, "Restart"));
    v.push((PAN_ID_START_OFF, 0xE7E8, "Shut down"));
    v
}

pub(super) fn start_power_menu(w: f32, h: f32, m: f32, foot_t: f32) {
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);
    let p = PALETTE.borrow();
    let power = START.power.menu.get();
    let ask = power >= 2;
    let rs = power == 2 || power == 5;
    let upd = power >= 5;
    let mut rows = power_entries(START.power.update_ready.get());
    if aether_shell_core::takeover::to_windows::possible() {
        rows.push((PAN_ID_START_WINDOWS, 0xE7F4, "Switch to Windows"));
    }
    let r = w - m;
    let l = r - sf(220.0);
    let b = foot_t - sf(6.0);
    let t = b - if ask { sf(112.0) } else { sf(14.0) + rows.len() as f32 * sf(42.0) };
    for i in 0..4 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(3.0), r + e, b + e + sf(3.0), sf(14.0) + e, p.shadow, 0.08);
    }
    surface(l, t, r, b, sf(14.0), p.panel);
    stroke_rr(l, t, r, b, sf(14.0), p.sep, 1.0, sf(1.0));
    pan_hit(l, t, r, b, PAN_ID_START_PMENU);
    if !ask {
        for (i, &(id, gl, lb)) in rows.iter().enumerate() {
            let y0 = t + sf(8.0) + i as f32 * sf(42.0);
            let y1 = y0 + sf(40.0);
            pan_hover(l + sf(6.0), y0, r - sf(6.0), y1, sf(10.0), id);
            glyph(gl, TF_GLYPH_MD.borrow().as_ref(), l + sf(28.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
            text(lb, TF_B.borrow().as_ref(), l + sf(48.0), y0, r - sf(12.0), y1, p.text, 1.0);
        }
        return;
    }
    let title = match (upd, rs) {
        (true, true) => "Update and restart?",
        (true, false) => "Update and shut down?",
        (false, true) => "Restart now?",
        (false, false) => "Shut down now?",
    };
    text(title, TF_B.borrow().as_ref(), l + sf(16.0), t + sf(12.0), r - sf(16.0), t + sf(36.0), p.text, 1.0);
    text("Save your work first.", TF_SUB.borrow().as_ref(), l + sf(16.0), t + sf(36.0), r - sf(16.0), t + sf(56.0), p.sub, 1.0);
    let by0 = b - sf(48.0);
    let by1 = b - sf(12.0);
    let mid = (l + r) * 0.5;
    fill_rr(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), p.chip, 1.0);
    pan_hover(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), PAN_ID_START_NO);
    text("Cancel", TF_SSC.borrow().as_ref(), l + sf(12.0), by0, mid - sf(4.0), by1, p.text, 1.0);
    fill_rr(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), p.chip_hover, 1.0);
    pan_hover(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), PAN_ID_START_YES);
    let aksi = if rs { "Restart" } else { "Shut down" };
    text(aksi, TF_SSC.borrow().as_ref(), mid + sf(4.0), by0, r - sf(12.0), by1, p.text, 1.0);
}
