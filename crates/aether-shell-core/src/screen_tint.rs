//! The colour of the screens through the gamma ramp of each monitor. A ramp stays after the process that set it, so whoever
//! outlives the shell can take Night Light off the screens.

use std::ffi::c_void;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

#[link(name = "gdi32")]
extern "system" {
    fn SetDeviceGammaRamp(hdc: *mut c_void, lp_ramp: *const c_void) -> i32;
}

struct RampApplyCtx {
    ramp: [[u16; 256]; 3],
    ok_count: i32,
    fail_count: i32,
}

unsafe extern "system" fn mon_enum_cb(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> BOOL {
    let ctx = &mut *(data.0 as *mut RampApplyCtx);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
        let dc = CreateDCW(PCWSTR::null(), PCWSTR(mi.szDevice.as_ptr()), PCWSTR::null(), None);
        if !dc.0.is_null() {
            let ok = SetDeviceGammaRamp(dc.0, ctx.ramp.as_ptr() as *const c_void) != 0;
            let _ = DeleteDC(dc);
            if ok {
                ctx.ok_count += 1;
            } else {
                ctx.fail_count += 1;
            }
        }
    }
    BOOL(1)
}

/// Tints every monitor; 1.0 leaves a colour as it is. Gives how many accepted it and how many refused.
pub fn set(r: f32, g: f32, b: f32) -> (i32, i32) {
    let mut ramp = [[0u16; 256]; 3];
    for i in 0..256 {
        let base = (i as f32) * 256.0;
        ramp[0][i] = (base * r).round().clamp(0.0, 65535.0) as u16;
        ramp[1][i] = (base * g).round().clamp(0.0, 65535.0) as u16;
        ramp[2][i] = (base * b).round().clamp(0.0, 65535.0) as u16;
    }
    let mut ctx = RampApplyCtx { ramp, ok_count: 0, fail_count: 0 };
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_enum_cb), LPARAM(&mut ctx as *mut RampApplyCtx as isize));
    }
    (ctx.ok_count, ctx.fail_count)
}

/// For the programs that stay when the shell has crashed or is removed: true colours again, if Night Light may have been on.
/// The settings stay as they are. The magnifier's effect needs nothing: Windows ends it with the shell.
pub fn neutral_after_shell() {
    let st = crate::ini::IniStore::new();
    let set_to_1 = |k: &str| st.get("nightlight", k).is_some_and(|v| v.trim() == "1");
    if set_to_1("enabled") || set_to_1("schedule") {
        set(1.0, 1.0, 1.0);
    }
}
