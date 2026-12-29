//! Layer 1 (`aether-sensors`): stateless system sensor snapshots (`PowerSnap`, `ClockSnap`, `NetIfSnap`).
//!
//! Deliberately isolated as a separate crate (NOT a Cargo feature flag on `aether-shell-core`)
//! so Cargo workspace feature unification never pulls optional WinRT media/sensor dependencies
//! into binaries that do not need them (`aetherwidgets`, `aetherwall`).

use std::ffi::c_void;

use aether_shell_core::{ClockSnap, PowerSnap};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Stateless snapshot of one active physical network interface (Ethernet or Wi-Fi).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetIfSnap {
    pub alias: String,
    pub desc: String,
    pub rx: u64,
    pub tx: u64,
    pub speed: u64,
    pub wifi: bool,
}

/// Sample active physical Ethernet/Wi-Fi interfaces via `GetIfTable2` (shared by Widgets & Task Manager).
pub fn sample_net_ifs() -> Vec<NetIfSnap> {
    let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: table allocated by `GetIfTable2` and freed with `FreeMibTable`.
    unsafe {
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            return Vec::new();
        }
        let n = (*t).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), n);
        let mut out = Vec::new();
        for r in rows {
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            let hardware = flags & 1 != 0;
            let filter = flags & 2 != 0;
            let connector = flags & 4 != 0;
            let wifi = r.Type == 71;
            if !hardware || filter || !connector || r.OperStatus.0 != 1 || !(r.Type == 6 || wifi) {
                continue;
            }
            let s = |w: &[u16]| {
                String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())])
            };
            let alias = s(&r.Alias);
            if out.iter().any(|x: &NetIfSnap| x.alias == alias) {
                continue;
            }
            out.push(NetIfSnap {
                alias,
                desc: s(&r.Description),
                rx: r.InOctets,
                tx: r.OutOctets,
                speed: r.ReceiveLinkSpeed,
                wifi,
            });
        }
        FreeMibTable(t as *const c_void);
        out
    }
}

/// Sum `(rx_bytes, tx_bytes)` across all active physical interfaces without pulling Task Manager.
pub fn sample_net_totals() -> (u64, u64) {
    sample_net_ifs()
        .iter()
        .fold((0u64, 0u64), |a, i| (a.0.wrapping_add(i.rx), a.1.wrapping_add(i.tx)))
}

/// Sample current Windows power / battery status in a single syscall (zero allocations).
pub fn sample_power() -> PowerSnap {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: local POD struct written by kernel32 `GetSystemPowerStatus`.
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return PowerSnap::default();
    }
    let has_battery = (s.BatteryFlag & 128) == 0 && s.BatteryFlag != 255;
    let on_ac = s.ACLineStatus == 1;
    let battery_saver = (s.SystemStatusFlag & 1) != 0;
    let percent = if s.BatteryLifePercent <= 100 { s.BatteryLifePercent } else { 100 };
    PowerSnap {
        has_battery,
        on_ac,
        battery_saver,
        percent,
    }
}

/// Sample current local wall-clock time via `GetLocalTime`.
pub fn sample_clock() -> ClockSnap {
    // SAFETY: `GetLocalTime` returns a POD `SYSTEMTIME` value.
    let st = unsafe { GetLocalTime() };
    ClockSnap {
        year: st.wYear,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        weekday: st.wDayOfWeek as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
    }
}
