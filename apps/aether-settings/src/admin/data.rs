//! Live data backends for AetherRS System Tools (`aetheradmin.exe`):
//! Services (SCM), Event Viewer (advapi32 Event Log), Registry Editor (RegEnum*),
//! Device Manager (SetupDi*), and Disk Management (Volume/Drive APIs).

use aether_core::few::SortFew;
use std::ffi::c_void;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDevicePropertyW, SetupDiGetDeviceRegistryPropertyW,
    CM_DEVNODE_STATUS_FLAGS, CM_PROB, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT, DN_STARTED, SPDRP_CLASS,
    SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SPDRP_HARDWAREID, SPDRP_MFG, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DriverDate, DEVPKEY_Device_DriverInfPath, DEVPKEY_Device_DriverProvider,
    DEVPKEY_Device_DriverVersion, DEVPROPTYPE,
};
use windows::Win32::Foundation::{DEVPROPKEY, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ,
    KEY_SET_VALUE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, EnumServicesStatusExW,
    OpenSCManagerW, OpenServiceW, StartServiceW, ENUM_SERVICE_STATUS_PROCESSW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START,
    SERVICE_CHANGE_CONFIG, SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_DISABLED,
    SERVICE_ERROR_NORMAL, SERVICE_NO_CHANGE, SERVICE_RUNNING, SERVICE_START, SERVICE_STATE_ALL,
    SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_WIN32,
};

use crate::wide::{pcw, to_wide_z};

// ---- Services ----

#[derive(Clone, Debug)]
pub struct ServiceRow {
    pub name: String,
    pub display: String,
    pub state: &'static str,
    pub running: bool,
    pub pid: u32,
}

pub fn list_services() -> Vec<ServiceRow> {
    let Ok(scm) = (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }) else {
        return Vec::new();
    };
    let mut needed = 0u32;
    let mut count = 0u32;
    let mut resume = 0u32;
    let _ = unsafe {
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut needed,
            &mut count,
            Some(&mut resume),
            PCWSTR::null(),
        )
    };
    if needed == 0 {
        let _ = unsafe { CloseServiceHandle(scm) };
        return Vec::new();
    }
    let mut buf = vec![0u8; needed as usize + 4096];
    let ok = unsafe {
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            Some(&mut buf),
            &mut needed,
            &mut count,
            Some(&mut resume),
            PCWSTR::null(),
        )
    }
    .is_ok();
    let _ = unsafe { CloseServiceHandle(scm) };
    if !ok {
        return Vec::new();
    }
    let items = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize) };
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        let name = pwstr_to_string(it.lpServiceName);
        let display = pwstr_to_string(it.lpDisplayName);
        let st = it.ServiceStatusProcess.dwCurrentState;
        let state = if st == SERVICE_RUNNING {
            "Running"
        } else if st == SERVICE_STOPPED {
            "Stopped"
        } else {
            "Pending"
        };
        out.push(ServiceRow {
            name,
            display,
            state,
            running: st == SERVICE_RUNNING,
            pid: it.ServiceStatusProcess.dwProcessId,
        });
    }
    out.sort_few_by(|a, b| a.display.to_ascii_lowercase().cmp(&b.display.to_ascii_lowercase()));
    out
}

pub fn control_service(name: &str, start: bool) -> Result<(), String> {
    let Ok(scm) = (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }) else {
        return Err("Could not open Service Control Manager".into());
    };
    let nw = to_wide_z(name);
    let access = if start { SERVICE_START } else { SERVICE_STOP };
    let svc = unsafe { OpenServiceW(scm, pcw(&nw), access) };
    let res = match svc {
        Ok(s) => {
            let r = if start {
                unsafe { StartServiceW(s, None) }.map_err(|_| "Start failed (Administrator privileges required)".to_string())
            } else {
                let mut st = SERVICE_STATUS::default();
                unsafe { ControlService(s, SERVICE_CONTROL_STOP, &mut st) }
                    .map_err(|_| "Stop failed (Administrator privileges required)".to_string())
            };
            let _ = unsafe { CloseServiceHandle(s) };
            r
        }
        Err(_) => Err("Access denied — run as Administrator to control services".into()),
    };
    let _ = unsafe { CloseServiceHandle(scm) };
    res
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StartType {
    Auto,
    Manual,
    Disabled,
}

pub fn set_service_start_type(name: &str, mode: StartType) -> Result<(), String> {
    let Ok(scm) = (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE) }) else {
        return Err("Could not open Service Control Manager".into());
    };
    let nw = to_wide_z(name);
    let st = match mode {
        StartType::Auto => SERVICE_AUTO_START,
        StartType::Manual => SERVICE_DEMAND_START,
        StartType::Disabled => SERVICE_DISABLED,
    };
    let res = match unsafe { OpenServiceW(scm, pcw(&nw), SERVICE_CHANGE_CONFIG) } {
        Ok(s) => {
            let r = unsafe {
                ChangeServiceConfigW(
                    s,
                    windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                    st,
                    windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
            }
            .map_err(|_| "Startup type change failed (Administrator privileges required)".to_string());
            let _ = unsafe { CloseServiceHandle(s) };
            let _ = SERVICE_ERROR_NORMAL;
            r
        }
        Err(_) => Err("Access denied — run as Administrator to change startup type".into()),
    };
    let _ = unsafe { CloseServiceHandle(scm) };
    res
}

fn pwstr_to_string(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    unsafe {
        let mut n = 0usize;
        while *p.0.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n))
    }
}

// ---- Event Viewer (advapi32) ----

#[repr(C)]
struct EventLogRecord {
    length: u32,
    reserved: u32,
    record_number: u32,
    time_generated: u32,
    time_written: u32,
    event_id: u32,
    event_type: u16,
    num_strings: u16,
    event_category: u16,
    reserved_flags: u16,
    closing_record_number: u32,
    string_offset: u32,
    user_sid_length: u32,
    user_sid_offset: u32,
    data_length: u32,
    data_offset: u32,
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenEventLogW(unc: *const u16, source: *const u16) -> *mut c_void;
    fn ReadEventLogW(
        h: *mut c_void,
        flags: u32,
        record_offset: u32,
        buf: *mut u8,
        bytes_to_read: u32,
        bytes_read: *mut u32,
        min_needed: *mut u32,
    ) -> i32;
    fn CloseEventLog(h: *mut c_void) -> i32;
}

#[derive(Clone, Debug)]
pub struct EventRow {
    pub level: &'static str,
    pub event_id: u32,
    pub source: String,
    pub time_str: String,
    pub summary: String,
}

pub fn list_events(channel: &str, max_items: usize) -> Vec<EventRow> {
    let cw = to_wide_z(channel);
    let h = unsafe { OpenEventLogW(std::ptr::null(), cw.as_ptr()) };
    if h.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let flags = 0x0001 | 0x0008; // EVENTLOG_SEQUENTIAL_READ | EVENTLOG_BACKWARDS_READ
    while out.len() < max_items {
        let mut read = 0u32;
        let mut needed = 0u32;
        let ok = unsafe { ReadEventLogW(h, flags, 0, buf.as_mut_ptr(), buf.len() as u32, &mut read, &mut needed) };
        if ok == 0 || read == 0 {
            break;
        }
        let mut off = 0usize;
        while off + std::mem::size_of::<EventLogRecord>() <= read as usize && out.len() < max_items {
            let rec = unsafe { &*(buf.as_ptr().add(off) as *const EventLogRecord) };
            if rec.length == 0 || off + rec.length as usize > read as usize {
                break;
            }
            let level = match rec.event_type {
                0x0001 => "Error",
                0x0002 => "Warning",
                0x0004 => "Info",
                0x0008 => "Audit OK",
                0x0010 => "Audit Fail",
                _ => "Info",
            };
            let src_off = off + std::mem::size_of::<EventLogRecord>();
            let source = read_wide_z(&buf[src_off..off + rec.length as usize]);
            let mut summary = String::new();
            if rec.num_strings > 0 && (rec.string_offset as usize) < rec.length as usize {
                let s_off = off + rec.string_offset as usize;
                summary = read_wide_z(&buf[s_off..off + rec.length as usize]).replace(['\r', '\n'], " ");
            }
            let secs = rec.time_generated as u64;
            let hh = (secs / 3600) % 24;
            let mm = (secs / 60) % 60;
            let ss = secs % 60;
            out.push(EventRow {
                level,
                event_id: rec.event_id & 0xFFFF,
                source,
                time_str: format!("{hh:02}:{mm:02}:{ss:02} UTC"),
                summary,
            });
            off += rec.length as usize;
        }
    }
    unsafe { CloseEventLog(h) };
    out
}

fn read_wide_z(bytes: &[u8]) -> String {
    let mut u16s = Vec::new();
    for ch in bytes.chunks_exact(2) {
        let v = u16::from_le_bytes([ch[0], ch[1]]);
        if v == 0 {
            break;
        }
        u16s.push(v);
    }
    String::from_utf16_lossy(&u16s)
}

// ---- Registry Editor ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegRoot {
    Hkcu,
    Hklm,
    Hkcr,
    Hku,
    Hkcc,
}

impl RegRoot {
    pub fn label(self) -> &'static str {
        match self {
            RegRoot::Hkcu => "HKCU",
            RegRoot::Hklm => "HKLM",
            RegRoot::Hkcr => "HKCR",
            RegRoot::Hku => "HKU",
            RegRoot::Hkcc => "HKCC",
        }
    }
    pub fn hkey(self) -> HKEY {
        match self {
            RegRoot::Hkcu => HKEY_CURRENT_USER,
            RegRoot::Hklm => HKEY_LOCAL_MACHINE,
            RegRoot::Hkcr => HKEY_CLASSES_ROOT,
            RegRoot::Hku => HKEY_USERS,
            RegRoot::Hkcc => windows::Win32::System::Registry::HKEY_CURRENT_CONFIG,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RegValRow {
    pub name: String,
    pub kind: &'static str,
    pub data: String,
}

pub fn list_registry(root: RegRoot, subkey: &str) -> (Vec<String>, Vec<RegValRow>) {
    let mut hk = HKEY::default();
    let sw = to_wide_z(subkey);
    let open = unsafe { RegOpenKeyExW(root.hkey(), pcw(&sw), Some(0), KEY_READ, &mut hk) };
    if open != ERROR_SUCCESS {
        return (Vec::new(), Vec::new());
    }
    let mut subkeys = Vec::new();
    let mut idx = 0u32;
    let mut name_buf = vec![0u16; 512];
    while idx < 500 {
        let mut len = name_buf.len() as u32;
        let r = unsafe {
            RegEnumKeyExW(hk, idx, Some(PWSTR(name_buf.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if r != ERROR_SUCCESS {
            break;
        }
        subkeys.push(String::from_utf16_lossy(&name_buf[..len as usize]));
        idx += 1;
    }
    subkeys.sort_few_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));

    let mut vals = Vec::new();
    let mut vidx = 0u32;
    let mut data_buf = vec![0u8; 4096];
    while vidx < 500 {
        let mut nlen = name_buf.len() as u32;
        let mut dlen = data_buf.len() as u32;
        let mut vtype = 0u32;
        let r = unsafe {
            RegEnumValueW(
                hk,
                vidx,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut nlen,
                None,
                Some(&mut vtype),
                Some(data_buf.as_mut_ptr()),
                Some(&mut dlen),
            )
        };
        if r != ERROR_SUCCESS {
            break;
        }
        let mut name = String::from_utf16_lossy(&name_buf[..nlen as usize]);
        if name.is_empty() {
            name = "(Default)".into();
        }
        let raw = &data_buf[..(dlen as usize).min(data_buf.len())];
        let (kind, data) = match REG_VALUE_TYPE(vtype) {
            REG_SZ => ("REG_SZ", read_wide_z(raw)),
            REG_EXPAND_SZ => ("REG_EXPAND_SZ", read_wide_z(raw)),
            REG_DWORD if raw.len() >= 4 => {
                let v = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                ("REG_DWORD", format!("0x{v:08X} ({v})"))
            }
            REG_QWORD if raw.len() >= 8 => {
                let v = u64::from_le_bytes([raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7]]);
                ("REG_QWORD", format!("0x{v:016X} ({v})"))
            }
            REG_BINARY => {
                let hex: Vec<String> = raw.iter().take(16).map(|b| format!("{b:02X}")).collect();
                ("REG_BINARY", hex.join(" "))
            }
            _ => ("REG_DATA", format!("{} bytes", raw.len())),
        };
        vals.push(RegValRow { name, kind, data });
        vidx += 1;
    }
    let _ = unsafe { RegCloseKey(hk) };
    (subkeys, vals)
}

/// Write an edited `REG_SZ`, `REG_EXPAND_SZ`, or `REG_DWORD` value back to the registry.
pub fn set_registry_value(root: RegRoot, subkey: &str, name: &str, kind: &str, raw_input: &str) -> Result<(), String> {
    let mut hk = HKEY::default();
    let sw = to_wide_z(subkey);
    let open = unsafe { RegOpenKeyExW(root.hkey(), pcw(&sw), Some(0), KEY_SET_VALUE, &mut hk) };
    if open != ERROR_SUCCESS {
        return Err("Access denied opening key for write".into());
    }
    let val_name = if name == "(Default)" { String::new() } else { name.to_string() };
    let vw = to_wide_z(&val_name);
    let res = match kind {
        "REG_DWORD" => {
            let trimmed = raw_input.trim();
            let parsed = if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
                u32::from_str_radix(hex.split_whitespace().next().unwrap_or(hex), 16)
            } else {
                trimmed.parse::<u32>()
            };
            match parsed {
                Ok(v) => {
                    let bytes = v.to_le_bytes();
                    let r = unsafe { RegSetValueExW(hk, pcw(&vw), Some(0), REG_DWORD, Some(&bytes)) };
                    if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("RegSetValueExW failed ({})", r.0)) }
                }
                Err(_) => Err("Enter a decimal number or 0xHEX value for REG_DWORD".into()),
            }
        }
        "REG_SZ" | "REG_EXPAND_SZ" => {
            let vtype = if kind == "REG_EXPAND_SZ" { REG_EXPAND_SZ } else { REG_SZ };
            let wide = to_wide_z(raw_input);
            let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
            let r = unsafe { RegSetValueExW(hk, pcw(&vw), Some(0), vtype, Some(bytes)) };
            if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("RegSetValueExW failed ({})", r.0)) }
        }
        _ => Err(format!("Editing {kind} is not supported")),
    };
    let _ = unsafe { RegCloseKey(hk) };
    res
}

// ---- Device Manager & Installed Drivers ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceState {
    NoDriver = 0,
    Problem = 1,
    Working = 2,
    Disconnected = 3,
}

impl DeviceState {
    pub fn label(self) -> &'static str {
        match self {
            DeviceState::NoDriver => "No driver",
            DeviceState::Problem => "Problem",
            DeviceState::Working => "Working",
            DeviceState::Disconnected => "Not connected",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DeviceRow {
    pub instance_id: String,
    pub class: String,
    pub name: String,
    pub mfg: String,
    pub provider: String,
    pub driver_version: String,
    pub driver_date: String,
    pub inf_name: String,
    pub signature: String,
    pub hardware_id: String,
    pub problem_code: u32,
    pub state: DeviceState,
    pub problem_reason: &'static str,
    pub problem_fix: &'static str,
    pub official_url: Option<&'static str>,
}

/// Plain-language translation of Windows Device Manager problem codes (`CM_PROB_*`).
pub fn problem_explain(code: u32) -> (&'static str, &'static str) {
    match code {
        0 => ("Windows reports no problem with this device.", ""),
        1 => ("This device is not configured correctly (code 1).", "Try Windows Update or reinstall the official driver."),
        3 => ("The driver may be damaged or the PC ran low on memory (code 3).", "Restart the PC or reinstall the driver."),
        10 => ("This device could not start (code 10).", "Unplug and reconnect it, or update the driver from the maker's website."),
        12 => ("Not enough system resources are free for this device (code 12).", "Disconnect unused devices or restart the PC."),
        14 => ("Restart the PC to finish setting up this device (code 14).", "Save your work and restart Windows."),
        18 => ("The driver needs to be reinstalled (code 18).", "Check Windows Update or install the driver from the maker's website."),
        19 => ("The registry configuration for this device is damaged (code 19).", "Roll back or reinstall the driver."),
        21 => ("Windows is removing this device (code 21).", "Wait a moment and refresh, or restart the PC."),
        22 => ("This device is turned off (disabled, code 22).", "Open Windows device properties to enable it again."),
        24 => ("This device is not present or its driver is not working (code 24).", "Check the cable and power, or reinstall the driver."),
        28 => ("No driver is installed for this device (code 28).", "Try: 1) Built-in Windows / IPP driver, 2) Windows Update, 3) Maker's official site, 4) Install from .inf."),
        29 => ("This device is disabled in the PC firmware (BIOS/UEFI, code 29).", "Enable it in BIOS/UEFI settings if needed."),
        31 => ("Windows could not load the drivers required for this device (code 31).", "Update or roll back the driver."),
        32 => ("A driver service for this device was disabled (code 32).", "Reinstall the official driver."),
        37 | 38 => ("Windows could not initialize the driver (code 37/38).", "Restart the PC, then reinstall the driver if it continues."),
        39 => ("The driver file is missing or damaged (code 39).", "Reinstall the driver from Windows Update or the maker's site."),
        41 => ("Windows loaded the driver, but could not find the hardware (code 41).", "Check the cable or reconnect the device."),
        43 => ("Windows stopped this device because it reported a hardware problem (code 43).", "Unplug power/USB for 30 seconds and reconnect; try another port or update the driver."),
        45 => ("This device is currently disconnected (code 45).", "Plug the device back in to use it."),
        47 => ("This device was prepared for safe removal (code 47).", "Unplug and reconnect it when you want to use it again."),
        48 => ("The driver was blocked from starting for compatibility or security (code 48).", "Install the latest signed driver from the maker's official website."),
        52 => ("Windows cannot verify the digital signature of this driver (code 52).", "Download an officially signed driver from the maker's website."),
        54 => ("This device failed after waking from sleep (code 54).", "Reconnect the device or restart the PC."),
        _ => ("Windows reported a device problem.", "Check Windows Update, open device properties, or reinstall the official driver."),
    }
}

fn dev_prop(
    hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    prop: windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY,
) -> String {
    let mut buf = vec![0u8; 512];
    let mut req = 0u32;
    let ok = unsafe { SetupDiGetDeviceRegistryPropertyW(hdev, data, prop, None, Some(&mut buf), Some(&mut req)) }.is_ok();
    if !ok {
        return String::new();
    }
    read_wide_z(&buf)
}

fn dev_pkey_str(
    hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> String {
    let mut ptype = DEVPROPTYPE(0);
    let mut buf = vec![0u8; 512];
    let mut req = 0u32;
    let ok = unsafe { SetupDiGetDevicePropertyW(hdev, data, key, &mut ptype, Some(&mut buf), Some(&mut req), 0) }.is_ok();
    if !ok {
        return String::new();
    }
    read_wide_z(&buf)
}

fn dev_pkey_date(
    hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    data: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> String {
    let mut ptype = DEVPROPTYPE(0);
    let mut buf = [0u8; 16];
    let mut req = 0u32;
    let ok = unsafe { SetupDiGetDevicePropertyW(hdev, data, key, &mut ptype, Some(&mut buf), Some(&mut req), 0) }.is_ok();
    if !ok || req < 8 {
        return String::new();
    }
    let ft = windows::Win32::Foundation::FILETIME {
        dwLowDateTime: u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
        dwHighDateTime: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
    };
    let mut st = windows::Win32::Foundation::SYSTEMTIME::default();
    if unsafe { windows::Win32::System::Time::FileTimeToSystemTime(&ft, &mut st) }.is_ok() && st.wYear >= 1980 {
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
    } else {
        String::new()
    }
}

fn driver_signature_note(inf_name: &str, provider: &str) -> String {
    if inf_name.is_empty() {
        return "No driver package".into();
    }
    let lower = inf_name.to_ascii_lowercase();
    if !lower.starts_with("oem") {
        return "Signed by Microsoft Windows".into();
    }
    if provider.is_empty() {
        "Signed third-party package (Windows Driver Store)".into()
    } else {
        format!("Signed package ({provider})")
    }
}

pub fn list_devices() -> Vec<DeviceRow> {
    list_devices_filtered(false)
}

/// Enumerate devices and installed drivers with real Windows status codes (`CM_Get_DevNode_Status`).
/// Problems and missing-driver devices are always sorted first.
pub fn list_devices_filtered(include_disconnected: bool) -> Vec<DeviceRow> {
    let flags = if include_disconnected { DIGCF_ALLCLASSES } else { DIGCF_PRESENT | DIGCF_ALLCLASSES };
    let Ok(hdev) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, flags) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut idx = 0u32;
    while idx < 2000 {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInfo(hdev, idx, &mut data) }.is_err() {
            break;
        }
        idx += 1;
        let class = dev_prop(hdev, &data, SPDRP_CLASS);
        let friendly = dev_prop(hdev, &data, SPDRP_FRIENDLYNAME);
        let desc = dev_prop(hdev, &data, SPDRP_DEVICEDESC);
        let name = if !friendly.is_empty() { friendly } else { desc };
        if name.is_empty() {
            continue;
        }
        let mfg = dev_prop(hdev, &data, SPDRP_MFG);
        let hardware_id = dev_prop(hdev, &data, SPDRP_HARDWAREID);
        let mut id_buf = [0u16; 260];
        let instance_id = if unsafe { SetupDiGetDeviceInstanceIdW(hdev, &data, Some(&mut id_buf), None) }.is_ok() {
            let end = id_buf.iter().position(|&c| c == 0).unwrap_or(id_buf.len());
            String::from_utf16_lossy(&id_buf[..end])
        } else {
            String::new()
        };
        let provider = dev_pkey_str(hdev, &data, &DEVPKEY_Device_DriverProvider);
        let driver_version = dev_pkey_str(hdev, &data, &DEVPKEY_Device_DriverVersion);
        let driver_date = dev_pkey_date(hdev, &data, &DEVPKEY_Device_DriverDate);
        let inf_name = dev_pkey_str(hdev, &data, &DEVPKEY_Device_DriverInfPath);

        let (mut dev_status, mut prob_raw) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        let cr = unsafe { CM_Get_DevNode_Status(&mut dev_status, &mut prob_raw, data.DevInst, 0) };
        let prob = prob_raw.0;
        let (state, problem_code) = if cr != CR_SUCCESS {
            (DeviceState::Disconnected, 45)
        } else if prob == 28 {
            (DeviceState::NoDriver, 28)
        } else if prob == 45 {
            (DeviceState::Disconnected, 45)
        } else if prob != 0 {
            (DeviceState::Problem, prob)
        } else if (dev_status & DN_STARTED) != CM_DEVNODE_STATUS_FLAGS(0) || !inf_name.is_empty() {
            (DeviceState::Working, 0)
        } else {
            (DeviceState::Working, 0)
        };
        let (problem_reason, problem_fix) = problem_explain(problem_code);
        let signature = if state == DeviceState::NoDriver {
            "Not installed".into()
        } else {
            driver_signature_note(&inf_name, &provider)
        };
        let lookup_key = format!("{mfg} {provider} {name} {hardware_id}");
        let official_url = crate::printers::official_maker_url(&lookup_key);
        out.push(DeviceRow {
            instance_id,
            class: if class.is_empty() { "Other devices".into() } else { class },
            name,
            mfg,
            provider,
            driver_version,
            driver_date,
            inf_name,
            signature,
            hardware_id,
            problem_code,
            state,
            problem_reason,
            problem_fix,
            official_url,
        });
    }
    let _ = unsafe { SetupDiDestroyDeviceInfoList(hdev) };
    // Problems and missing drivers always appear first, then alphabetical by category and name.
    out.sort_few_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then_with(|| a.class.to_ascii_lowercase().cmp(&b.class.to_ascii_lowercase()))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
}

/// Preview metadata parsed from a user-chosen `.inf` driver file before asking Windows to install it.
#[derive(Clone, Debug)]
pub struct InfPreview {
    pub path: std::path::PathBuf,
    pub provider: String,
    pub class: String,
    pub version: String,
    pub catalog: String,
    pub has_catalog: bool,
}

pub fn inspect_inf_file(path: &std::path::Path) -> Result<InfPreview, String> {
    let raw = std::fs::read(path).map_err(|_| "Could not read the selected .inf file".to_string())?;
    let text = if raw.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = raw[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&raw).into_owned()
    };
    let (mut provider, mut class, mut version, mut catalog) = (String::new(), String::new(), String::new(), String::new());
    let mut strings: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut section = String::new();
    for line in text.lines() {
        let l = line.split(';').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        if l.starts_with('[') && l.ends_with(']') {
            section = l[1..l.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim().trim_matches('"').to_string();
        if section == "strings" {
            strings.insert(k.to_ascii_lowercase(), v);
        } else if section == "version" {
            if k.eq_ignore_ascii_case("Provider") {
                provider = v;
            } else if k.eq_ignore_ascii_case("Class") {
                class = v;
            } else if k.eq_ignore_ascii_case("DriverVer") {
                version = v;
            } else if k.eq_ignore_ascii_case("CatalogFile") || (catalog.is_empty() && k.to_ascii_lowercase().starts_with("catalogfile")) {
                catalog = v;
            }
        }
    }
    let resolve = |s: String| -> String {
        if let Some(inner) = s.strip_prefix('%').and_then(|x| x.strip_suffix('%')) {
            strings.get(&inner.to_ascii_lowercase()).cloned().unwrap_or(s)
        } else {
            s
        }
    };
    provider = resolve(provider);
    let has_catalog = !catalog.is_empty() && path.parent().is_some_and(|d| d.join(&catalog).is_file());
    Ok(InfPreview { path: path.to_path_buf(), provider, class, version, catalog, has_catalog })
}

/// Ask Windows (with official UAC elevation) to install a user-chosen `.inf` driver via `pnputil.exe`.
pub fn install_inf_driver_uac(inf_path: &std::path::Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let exe = to_wide_z("pnputil.exe");
    let args = to_wide_z(&format!("/add-driver \"{}\" /install", inf_path.display()));
    let r = unsafe { ShellExecuteW(None, windows::core::w!("runas"), pcw(&exe), pcw(&args), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err("Permission was not given to install the driver".into())
    }
}

/// Back up an installed driver package (`oemXX.inf`) to a folder chosen by the user via `pnputil /export-driver`.
pub fn export_driver_package(inf_name: &str, dest_dir: &std::path::Path) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if inf_name.is_empty() {
        return Err("This device has no separate driver package to export".into());
    }
    let _ = std::fs::create_dir_all(dest_dir);
    let out = std::process::Command::new("pnputil.exe")
        .args(["/export-driver", inf_name, &dest_dir.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| "Could not start pnputil.exe".to_string())?;
    if out.status.success() {
        Ok(format!("Saved driver backup ({inf_name})"))
    } else {
        Err("Could not export this driver package (built-in Windows drivers are already kept by Windows)".into())
    }
}

/// Open Windows' official Device Properties sheet (with Driver Details, Update Driver, and Roll Back Driver).
pub fn open_device_properties(instance_id: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let exe = to_wide_z("rundll32.exe");
    let args = to_wide_z(&format!("devmgr.dll,DeviceProperties_RunDLL /DeviceID {instance_id}"));
    let r = unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&exe), pcw(&args), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err("Could not open Windows device properties".into())
    }
}

/// Safely enable or disable a device via official `pnputil.exe` with UAC elevation.
pub fn set_device_enabled_uac(instance_id: &str, enable: bool) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    if instance_id.trim().is_empty() {
        return Err("This device has no Windows instance ID".into());
    }
    let verb = if enable { "/enable-device" } else { "/disable-device" };
    let exe = to_wide_z("pnputil.exe");
    let args = to_wide_z(&format!("{verb} \"{instance_id}\""));
    let r = unsafe { ShellExecuteW(None, windows::core::w!("runas"), pcw(&exe), pcw(&args), PCWSTR::null(), SW_HIDE) };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err("Permission was not given to change this device".into())
    }
}

// ---- Disk Management ----

#[derive(Clone, Debug)]
pub struct VolumeRow {
    pub root: String,
    pub label: String,
    pub fs: String,
    pub kind: &'static str,
    pub total: u64,
    pub free: u64,
}

pub fn list_volumes() -> Vec<VolumeRow> {
    let mut buf = vec![0u16; 512];
    let n = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < n && buf[i] != 0 {
        let mut end = i;
        while end < n && buf[end] != 0 {
            end += 1;
        }
        let root = String::from_utf16_lossy(&buf[i..end]);
        i = end + 1;
        let rw = to_wide_z(&root);
        let kind = match unsafe { GetDriveTypeW(pcw(&rw)) } {
            2 => "Removable",
            3 => "Fixed Local Disk",
            4 => "Network",
            5 => "Optical (CD/DVD)",
            _ => "Drive",
        };
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        let _ = unsafe { GetDiskFreeSpaceExW(pcw(&rw), Some(&mut avail), Some(&mut total), Some(&mut free)) };
        let mut vol = [0u16; 128];
        let mut fs_b = [0u16; 64];
        let mut label = String::new();
        let mut fs = String::new();
        if unsafe { GetVolumeInformationW(pcw(&rw), Some(&mut vol), None, None, None, Some(&mut fs_b)) }.is_ok() {
            let vn = vol.iter().position(|&c| c == 0).unwrap_or(vol.len());
            let fn_ = fs_b.iter().position(|&c| c == 0).unwrap_or(fs_b.len());
            label = String::from_utf16_lossy(&vol[..vn]);
            fs = String::from_utf16_lossy(&fs_b[..fn_]);
        }
        if label.is_empty() {
            label = "Local Disk".into();
        }
        out.push(VolumeRow { root, label, fs, kind, total, free });
    }
    out
}
