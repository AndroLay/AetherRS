//! HDR of the connected screens, all of them together.

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};

// Questions and changes of `wingdi.h`. Windows 11 24H2 knows HDR apart from wide color; before it, one switch did both.
const GET_COLOR: i32 = 9;
const SET_COLOR: i32 = 10;
const GET_COLOR_2: i32 = 15;
const SET_HDR: i32 = 16;

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO`. The newer one has one number more.
#[repr(C)]
#[derive(Default)]
struct Color {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: i32,
    bits: u32,
}

#[repr(C)]
#[derive(Default)]
struct Color2 {
    color: Color,
    mode: i32,
}

#[repr(C)]
#[derive(Default)]
struct Change {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    on: u32,
}

#[derive(Clone, Copy)]
struct Hdr {
    adapter: LUID,
    id: u32,
    on: bool,
    /// What changes it.
    by: i32,
}

fn header<T>(what: i32, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(what), size: size_of::<T>() as u32, adapterId: adapter, id }
}

/// Asks one screen; `None` = it has no HDR.
fn ask(adapter: LUID, id: u32) -> Option<Hdr> {
    let mut new = Color2 { color: Color { header: header::<Color2>(GET_COLOR_2, adapter, id), ..Default::default() }, mode: 0 };
    // SAFETY: the header is first in the structure and says how large it is.
    if unsafe { DisplayConfigGetDeviceInfo(&raw mut new.color.header) } == ERROR_SUCCESS.0 as i32 {
        let f = new.color.flags;
        return (f & 0x10 != 0).then_some(Hdr { adapter, id, on: f & 0x20 != 0, by: SET_HDR });
    }
    let mut old = Color { header: header::<Color>(GET_COLOR, adapter, id), ..Default::default() };
    // SAFETY: as above.
    let known = unsafe { DisplayConfigGetDeviceInfo(&raw mut old.header) } == ERROR_SUCCESS.0 as i32;
    (known && old.flags & 1 != 0).then_some(Hdr { adapter, id, on: old.flags & 2 != 0, by: SET_COLOR })
}

/// The screens in use that can show HDR.
fn screens() -> Vec<Hdr> {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: plain query with two numbers to fill.
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    // SAFETY: both lists are as long as their numbers say.
    let asked = unsafe { QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None) };
    if asked != ERROR_SUCCESS {
        return Vec::new();
    }
    path.iter().take(paths as usize).filter_map(|p| ask(p.targetInfo.adapterId, p.targetInfo.id)).collect()
}

/// Whether HDR is on somewhere; `None` when no screen in use can show it.
pub fn state() -> Option<bool> {
    let all = screens();
    (!all.is_empty()).then(|| all.iter().any(|s| s.on))
}

/// Switches it on every screen that can show it. False when Windows refused one.
pub fn set(on: bool) -> bool {
    let mut done = true;
    for s in screens().iter().filter(|s| s.on != on) {
        let change = Change { header: header::<Change>(s.by, s.adapter, s.id), on: u32::from(on) };
        // SAFETY: the header is first in the structure and says how large it is.
        done &= unsafe { DisplayConfigSetDeviceInfo(&raw const change.header) } == ERROR_SUCCESS.0 as i32;
    }
    done
}
