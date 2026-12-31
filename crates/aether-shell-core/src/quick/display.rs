//! Which screens show the desktop, how often they draw, and which way up.


use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_TOPOLOGY_CLONE, DISPLAYCONFIG_TOPOLOGY_EXTEND,
    DISPLAYCONFIG_TOPOLOGY_EXTERNAL, DISPLAYCONFIG_TOPOLOGY_ID, DISPLAYCONFIG_TOPOLOGY_INTERNAL, QDC_DATABASE_CURRENT,
    QueryDisplayConfig, SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL,
    SDC_TOPOLOGY_INTERNAL, SetDisplayConfig,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Gdi::{
    CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY,
    DM_DISPLAYORIENTATION, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS,
    EnumDisplaySettingsExW,
};
use windows::core::PCWSTR;

use aether_core::few::SortFew;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProjectMode {
    Internal = 0,
    Clone = 1,
    Extend = 2,
    External = 3,
}

pub fn project_current_mode() -> ProjectMode {
    let mut path_count: u32 = 0;
    let mut mode_count: u32 = 0;
    let rc = unsafe {
        windows::Win32::Devices::Display::GetDisplayConfigBufferSizes(
            QDC_DATABASE_CURRENT,
            &mut path_count,
            &mut mode_count,
        )
    };
    if rc != ERROR_SUCCESS || path_count == 0 {
        return ProjectMode::Internal;
    }
    let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = (0..path_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = (0..mode_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut topo = DISPLAYCONFIG_TOPOLOGY_ID::default();
    let rc = unsafe {
        QueryDisplayConfig(
            QDC_DATABASE_CURRENT,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            Some(&mut topo),
        )
    };
    if rc != ERROR_SUCCESS {
        return ProjectMode::Internal;
    }
    if topo == DISPLAYCONFIG_TOPOLOGY_CLONE {
        ProjectMode::Clone
    } else if topo == DISPLAYCONFIG_TOPOLOGY_EXTEND {
        ProjectMode::Extend
    } else if topo == DISPLAYCONFIG_TOPOLOGY_EXTERNAL {
        ProjectMode::External
    } else if topo == DISPLAYCONFIG_TOPOLOGY_INTERNAL {
        ProjectMode::Internal
    } else {
        ProjectMode::Internal
    }
}

pub fn project_apply(mode: ProjectMode) -> bool {
    let flag = match mode {
        ProjectMode::Internal => SDC_TOPOLOGY_INTERNAL,
        ProjectMode::Clone => SDC_TOPOLOGY_CLONE,
        ProjectMode::Extend => SDC_TOPOLOGY_EXTEND,
        ProjectMode::External => SDC_TOPOLOGY_EXTERNAL,
    };
    let rc = unsafe { SetDisplayConfig(None, None, SDC_APPLY | flag) };
    rc == 0
}

#[derive(Clone)]
pub struct DisplaySummary {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub orientation: u32, // 0=Landscape, 1=Portrait, 2=Landscape(flip), 3=Portrait(flip)
    pub avail_hz: Vec<u32>,
}

pub fn display_query() -> DisplaySummary {
    let mut cur: DEVMODEW = unsafe { std::mem::zeroed() };
    cur.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe {
        EnumDisplaySettingsExW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut cur, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            .as_bool()
    };
    if !ok {
        return DisplaySummary {
            width: 0,
            height: 0,
            hz: 60,
            orientation: 0,
            avail_hz: vec![60],
        };
    }
    let w = cur.dmPelsWidth;
    let h = cur.dmPelsHeight;
    let hz = cur.dmDisplayFrequency;
    let orientation = unsafe { cur.Anonymous1.Anonymous2.dmDisplayOrientation.0 };

    let mut hz_set: Vec<u32> = Vec::new();
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    for i in 0..512u32 {
        let got = unsafe {
            EnumDisplaySettingsExW(
                PCWSTR::null(),
                windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(i),
                &mut dm,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
            .as_bool()
        };
        if !got {
            break;
        }
        if dm.dmPelsWidth == w && dm.dmPelsHeight == h && dm.dmDisplayFrequency >= 30 {
            if !hz_set.contains(&dm.dmDisplayFrequency) {
                hz_set.push(dm.dmDisplayFrequency);
            }
        }
    }
    hz_set.sort_few();
    hz_set.reverse();
    if hz_set.is_empty() && hz > 0 {
        hz_set.push(hz);
    }
    DisplaySummary { width: w, height: h, hz, orientation, avail_hz: hz_set }
}

pub fn display_set_hz(new_hz: u32) -> bool {
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe {
        EnumDisplaySettingsExW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            .as_bool()
    };
    if !ok {
        return false;
    }
    dm.dmDisplayFrequency = new_hz;
    dm.dmFields = DM_DISPLAYFREQUENCY;
    unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(&dm), None, CDS_UPDATEREGISTRY, None) == DISP_CHANGE_SUCCESSFUL }
}

pub fn display_set_orientation(orient: u32) -> bool {
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe {
        EnumDisplaySettingsExW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            .as_bool()
    };
    if !ok {
        return false;
    }
    let cur_o = unsafe { dm.Anonymous1.Anonymous2.dmDisplayOrientation.0 };
    if (cur_o % 2) != (orient % 2) {
        std::mem::swap(&mut dm.dmPelsWidth, &mut dm.dmPelsHeight);
    }
    dm.Anonymous1.Anonymous2.dmDisplayOrientation =
        windows::Win32::Graphics::Gdi::DEVMODE_DISPLAY_ORIENTATION(orient);
    dm.dmFields = DM_DISPLAYORIENTATION | DM_PELSWIDTH | DM_PELSHEIGHT;
    unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(&dm), None, CDS_UPDATEREGISTRY, None) == DISP_CHANGE_SUCCESSFUL }
}
