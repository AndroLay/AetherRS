//! What an agent may read about this PC (`tools.*`): services, warnings and errors in the event log, devices, and drives.

use aether_core::few::SortFew;
use std::ffi::c_void;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceRegistryPropertyW, CM_DEVNODE_STATUS_FLAGS, CM_PROB, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT,
    SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SPDRP_MFG, SP_DEVINFO_DATA,
};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW,
    OpenSCManagerW, ENUM_SERVICE_STATUS_PROCESSW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_RUNNING, SERVICE_STATE_ALL,
    SERVICE_STOPPED, SERVICE_WIN32,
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
    // SAFETY: Windows wrote `count` entries at the start of `buf`; the texts they point to lie behind them.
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

fn pwstr_to_string(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: Windows' texts have a zero at their end.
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
            // SAFETY: the record's head lies inside what was read (checked above), and records begin at multiples of
            // four.
            let rec = unsafe { &*(buf.as_ptr().add(off) as *const EventLogRecord) };
            if (rec.length as usize) < std::mem::size_of::<EventLogRecord>() || off + rec.length as usize > read as usize {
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

// ---- Devices ----

#[derive(Clone, Debug)]
pub struct DeviceRow {
    pub class: String,
    pub name: String,
    pub mfg: String,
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

/// The devices that are connected. Those without a driver come first, then those with a problem.
pub fn list_devices() -> Vec<DeviceRow> {
    // SAFETY: a list of our own, freed below.
    let Ok(hdev) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for idx in 0..2000 {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        // SAFETY: fills a local.
        if unsafe { SetupDiEnumDeviceInfo(hdev, idx, &mut data) }.is_err() {
            break;
        }
        let friendly = dev_prop(hdev, &data, SPDRP_FRIENDLYNAME);
        let name = if friendly.is_empty() { dev_prop(hdev, &data, SPDRP_DEVICEDESC) } else { friendly };
        if name.is_empty() {
            continue;
        }
        let class = dev_prop(hdev, &data, SPDRP_CLASS);
        let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        // SAFETY: fills two locals.
        let known = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, data.DevInst, 0) } == CR_SUCCESS;
        let order = match problem.0 {
            _ if !known => 3,
            28 => 0,
            0 => 2,
            45 => 3,
            _ => 1,
        };
        let class = if class.is_empty() { "Other devices".into() } else { class };
        out.push((order, DeviceRow { class, name, mfg: dev_prop(hdev, &data, SPDRP_MFG) }));
    }
    // SAFETY: the list from above.
    let _ = unsafe { SetupDiDestroyDeviceInfoList(hdev) };
    out.sort_few_by(|(a, x), (b, y)| {
        a.cmp(b)
            .then_with(|| x.class.to_ascii_lowercase().cmp(&y.class.to_ascii_lowercase()))
            .then_with(|| x.name.to_ascii_lowercase().cmp(&y.name.to_ascii_lowercase()))
    });
    out.into_iter().map(|(_, d)| d).collect()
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
