//! Layer 1 (`aether-sensors`): stateless system sensor snapshots (`PowerSnap`, `ClockSnap`).
//!
//! Deliberately isolated as a separate crate (NOT a Cargo feature flag on `aether-shell-core`)
//! so Cargo workspace feature unification never pulls optional WinRT media/sensor dependencies
//! into binaries that do not need them (`aetherwidgets`, `aetherwall`).

use aether_shell_core::{ClockSnap, PowerSnap};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;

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
