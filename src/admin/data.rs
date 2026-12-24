//! Live data backends for AetherRS System Tools (`aetheradmin.exe`):
//! Services (SCM), Event Viewer (advapi32 Event Log), Registry Editor (RegEnum*),
//! Device Manager (SetupDi*), and Disk Management (Volume/Drive APIs).

use std::ffi::c_void;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceRegistryPropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT, SPDRP_CLASS,
    SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SPDRP_MFG, SP_DEVINFO_DATA,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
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
    out.sort_by(|a, b| a.display.to_ascii_lowercase().cmp(&b.display.to_ascii_lowercase()));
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
    subkeys.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));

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

// ---- Device Manager ----

#[derive(Clone, Debug)]
pub struct DeviceRow {
    pub class: String,
    pub name: String,
    pub mfg: String,
}

fn dev_prop(hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO, data: &SP_DEVINFO_DATA, prop: windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY) -> String {
    let mut buf = vec![0u8; 512];
    let mut req = 0u32;
    let ok = unsafe { SetupDiGetDeviceRegistryPropertyW(hdev, data, prop, None, Some(&mut buf), Some(&mut req)) }.is_ok();
    if !ok {
        return String::new();
    }
    read_wide_z(&buf)
}

pub fn list_devices() -> Vec<DeviceRow> {
    let Ok(hdev) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut idx = 0u32;
    while idx < 1200 {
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
        out.push(DeviceRow {
            class: if class.is_empty() { "Other devices".into() } else { class },
            name,
            mfg,
        });
    }
    let _ = unsafe { SetupDiDestroyDeviceInfoList(hdev) };
    out.sort_by(|a, b| {
        a.class
            .to_ascii_lowercase()
            .cmp(&b.class.to_ascii_lowercase())
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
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
