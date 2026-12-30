//! Asks Windows about the power plan and the battery, and changes them. No state here.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::core::{s, w, GUID};
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL, WIN32_ERROR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use super::state::Modes;

// The powrprof functions are loaded at run time.
type FnGetActive = unsafe extern "system" fn(*mut c_void, *mut *mut GUID) -> u32;
type FnReadDc = unsafe extern "system" fn(*mut c_void, *const GUID, *const GUID, *const GUID, *mut u32) -> u32;
type FnNtInfo = unsafe extern "system" fn(i32, *mut c_void, u32, *mut c_void, u32) -> i32;
type FnOvGet = unsafe extern "system" fn(*mut GUID) -> u32;
type FnOvSet = unsafe extern "system" fn(GUID) -> u32;

struct Calls {
    get_active: Option<FnGetActive>,
    read_dc: Option<FnReadDc>,
    nt_info: Option<FnNtInfo>,
    ov_get: Option<FnOvGet>,
    ov_set: Option<FnOvSet>,
}

/// Loaded when they are needed first.
static CALLS: OnceLock<Calls> = OnceLock::new();

const PWR_OV_EFF: GUID = GUID {
    data1: 0x961cc777,
    data2: 0x2547,
    data3: 0x4f9d,
    data4: [0x81, 0x74, 0x7d, 0x86, 0x18, 0x1b, 0x8a, 0x7a],
};
const PWR_OV_PERF: GUID = GUID {
    data1: 0xded574b5,
    data2: 0x45a0,
    data3: 0x4f42,
    data4: [0x87, 0x37, 0x46, 0x34, 0x5c, 0x09, 0xc2, 0x38],
};
const PWR_OV_BAL: GUID = GUID {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0; 8],
};
const PWR_SCH_BALANCED: GUID = GUID {
    data1: 0x381b4222,
    data2: 0xf694,
    data3: 0x41f0,
    data4: [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e],
};
const PWR_SUB_ES: GUID = GUID {
    data1: 0xde830923,
    data2: 0xa562,
    data3: 0x41af,
    data4: [0xa0, 0x86, 0xe3, 0xa2, 0xc6, 0xba, 0xd2, 0xda],
};
const PWR_ES_THRESH: GUID = GUID {
    data1: 0xe69653ca,
    data2: 0xcf7f,
    data3: 0x4f05,
    data4: [0xaa, 0x73, 0xcb, 0x83, 0x3f, 0xa9, 0x0a, 0xd4],
};

fn calls() -> &'static Calls {
    CALLS.get_or_init(|| {
        let Ok(m) = (unsafe { LoadLibraryW(w!("powrprof.dll")) }) else {
            return Calls { get_active: None, read_dc: None, nt_info: None, ov_get: None, ov_set: None };
        };
        // SAFETY: the types are those of the functions in powrprof.dll, which stays loaded.
        unsafe {
            Calls {
                get_active: GetProcAddress(m, s!("PowerGetActiveScheme")).map(|f| std::mem::transmute::<_, FnGetActive>(f)),
                read_dc: GetProcAddress(m, s!("PowerReadDCValueIndex")).map(|f| std::mem::transmute::<_, FnReadDc>(f)),
                nt_info: GetProcAddress(m, s!("CallNtPowerInformation")).map(|f| std::mem::transmute::<_, FnNtInfo>(f)),
                ov_get: GetProcAddress(m, s!("PowerGetEffectiveOverlayScheme")).map(|f| std::mem::transmute::<_, FnOvGet>(f)),
                ov_set: GetProcAddress(m, s!("PowerSetActiveOverlayScheme")).map(|f| std::mem::transmute::<_, FnOvSet>(f)),
            }
        }
    })
}

/// Reads the active plan, the mode and the saver's level. Called when the battery flyout opens and after a change of
/// mode.
pub fn read() -> Modes {
    let bp = calls();
    let mut m = Modes { mode: -1, custom: true, saver_from: -1 };
    let mut sch: *mut GUID = std::ptr::null_mut();
    if let Some(get_active) = bp.get_active {
        let rc = unsafe { get_active(std::ptr::null_mut(), &mut sch) };
        if WIN32_ERROR(rc) == ERROR_SUCCESS && !sch.is_null() {
            let guid = unsafe { *sch };
            m.custom = guid != PWR_SCH_BALANCED;
            if let Some(read_dc) = bp.read_dc {
                let mut v: u32 = 0;
                let rc2 = unsafe { read_dc(std::ptr::null_mut(), sch, &PWR_SUB_ES, &PWR_ES_THRESH, &mut v) };
                if WIN32_ERROR(rc2) == ERROR_SUCCESS {
                    m.saver_from = v as i32;
                }
            }
            let _ = unsafe { LocalFree(Some(HLOCAL(sch.cast()))) };
        }
    }
    if let Some(ov_get) = bp.ov_get {
        let mut ov = GUID::zeroed();
        if WIN32_ERROR(unsafe { ov_get(&mut ov) }) == ERROR_SUCCESS {
            m.mode = if ov == PWR_OV_EFF {
                0
            } else if ov == PWR_OV_PERF {
                2
            } else {
                1
            };
        }
    }
    m
}

/// Can the mode be changed from here?
pub fn can_set_mode() -> bool {
    calls().ov_set.is_some()
}

/// 0 = efficient, 2 = fast, everything else = balanced.
pub fn set_mode(mode: i32) -> bool {
    let g = match mode {
        0 => PWR_OV_EFF,
        2 => PWR_OV_PERF,
        _ => PWR_OV_BAL,
    };
    calls().ov_set.is_some_and(|set| WIN32_ERROR(unsafe { set(g) }) == ERROR_SUCCESS)
}

/// From which charge on Windows saves energy by itself on battery (percent); 100 = always.
pub fn set_saver_from(percent: u32) -> bool {
    use windows::Win32::System::Power::{PowerGetActiveScheme, PowerSetActiveScheme, PowerWriteDCValueIndex};
    let mut sch: *mut GUID = std::ptr::null_mut();
    // SAFETY: the plan's id is given back after use; the ids are constants.
    unsafe {
        if PowerGetActiveScheme(None, &mut sch) != ERROR_SUCCESS || sch.is_null() {
            return false;
        }
        let ok = PowerWriteDCValueIndex(None, sch, Some(&PWR_SUB_ES), Some(&PWR_ES_THRESH), percent.min(100)) == ERROR_SUCCESS.0 && PowerSetActiveScheme(None, Some(sch)) == ERROR_SUCCESS;
        let _ = LocalFree(Some(HLOCAL(sch.cast())));
        ok
    }
}

/// SYSTEM_BATTERY_STATE (4 BOOLEAN + tag, then 6 DWORD).
#[allow(dead_code)]
#[repr(C)]
#[derive(Default)]
struct SysBatState {
    ac: u8,
    present: u8,
    charging: u8,
    discharging: u8,
    spare: [u8; 3],
    tag: u8,
    max_cap: u32,
    rem_cap: u32,
    rate: u32,
    est: u32,
    a1: u32,
    a2: u32,
}

/// Real hardware charge/discharge wattage string (e.g. `"+45W"` or `"-12W"`) from `SystemBatteryState`.
/// Returns `None` on desktops, VMs, or hardware that reports 0 / unknown rate (never fabricates values).
pub fn watts() -> Option<String> {
    let nt = calls().nt_info?;
    let mut s = SysBatState::default();
    let rc = unsafe {
        nt(
            5,
            std::ptr::null_mut(),
            0,
            (&mut s as *mut SysBatState).cast(),
            std::mem::size_of::<SysBatState>() as u32,
        )
    };
    if rc != 0 || s.present == 0 {
        return None;
    }
    let mw = s.rate as i32;
    if mw == 0 || mw == i32::MIN || mw.unsigned_abs() < 500 || mw.unsigned_abs() > 350_000 {
        return None;
    }
    let w = (mw.abs() as f32 / 1000.0).round() as i32;
    if w <= 0 {
        return None;
    }
    if s.charging != 0 || mw > 0 {
        Some(format!("+{w}W"))
    } else {
        Some(format!("-{w}W"))
    }
}

/// An estimate in minutes: until full (to_full), or how long the battery will last. 0 = unknown.
pub fn estimate(to_full: &mut bool) -> i32 {
    *to_full = false;
    let Some(nt) = calls().nt_info else {
        return 0;
    };
    let mut s = SysBatState::default();
    let rc = unsafe {
        nt(
            5, // SystemBatteryState
            std::ptr::null_mut(),
            0,
            (&mut s as *mut SysBatState).cast(),
            std::mem::size_of::<SysBatState>() as u32,
        )
    };
    if rc != 0 {
        return 0;
    }
    let rate = s.rate as i32;
    if s.charging != 0 && rate > 0 && s.max_cap > s.rem_cap {
        *to_full = true;
        return ((s.max_cap - s.rem_cap) as u64 * 60 / rate as u64) as i32;
    }
    if s.discharging != 0 && s.est != 0xFFFF_FFFF && s.est > 0 {
        return (s.est / 60) as i32;
    }
    0
}
