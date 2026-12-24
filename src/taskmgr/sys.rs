//! Raw data collection for Task Manager: process snapshot (NtQuerySystemInformation, one call without
//! opening processes), system and per-core CPU times, memory, performance info, network adapters, and PDH
//! counters for disk and GPU. Everything here only reads; rate calculations live in `model.rs`.

use std::ffi::c_void;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};
use windows::Win32::System::Threading::{
    GetSystemTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

/// x64 SYSTEM_PROCESS_INFORMATION layout (without the trailing thread array).
#[repr(C)]
struct SpiRaw {
    next: u32,
    threads: u32,
    ws_private: i64,
    _hard_faults: u32,
    _threads_hw: u32,
    _cycle: u64,
    create: i64,
    user: i64,
    kernel: i64,
    name_len: u16,
    _name_max: u16,
    _pad0: u32,
    name_buf: *const u16,
    base_prio: i32,
    _pad1: u32,
    pid: usize,
    ppid: usize,
    handles: u32,
    session: u32,
    _key: usize,
    _peak_vsize: usize,
    _vsize: usize,
    _page_faults: u32,
    _pad2: u32,
    _peak_ws: usize,
    ws: usize,
    _qpp_peak: usize,
    _qpp: usize,
    _qnpp_peak: usize,
    _qnpp: usize,
    pagefile: usize,
    _peak_pagefile: usize,
    _private_pages: usize,
    _read_ops: i64,
    _write_ops: i64,
    _other_ops: i64,
    read_bytes: i64,
    write_bytes: i64,
    other_bytes: i64,
}
const _: () = assert!(std::mem::size_of::<SpiRaw>() == 256);

/// One process in the snapshot.
#[derive(Clone, Debug)]
pub struct RawProc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub create: i64,
    /// CPU time (user + kernel), in 100 ns units.
    pub cpu: i64,
    /// Private working set (shown by Task Manager as "Memory").
    pub ws_private: u64,
    pub ws: u64,
    /// Private commit.
    pub commit: u64,
    pub handles: u32,
    pub threads: u32,
    pub session: u32,
    pub base_prio: i32,
    /// Bytes read + written (all file/device I/O, cumulative).
    pub io: u64,
    pub io_other: u64,
}

/// Snapshot of all processes. The buffer is reused between calls.
pub fn processes(buf: &mut Vec<u8>) -> Vec<RawProc> {
    if buf.len() < 512 * 1024 {
        buf.resize(512 * 1024, 0);
    }
    loop {
        let mut need = 0u32;
        // SAFETY: caller-owned buffer with the length passed.
        let st = unsafe { NtQuerySystemInformation(SYSTEM_PROCESS_INFORMATION, buf.as_mut_ptr() as _, buf.len() as u32, &mut need) };
        if st == STATUS_INFO_LENGTH_MISMATCH {
            buf.resize((need as usize).max(buf.len()) + 64 * 1024, 0);
            continue;
        }
        if st < 0 {
            return Vec::new();
        }
        break;
    }
    let mut out = Vec::with_capacity(400);
    let mut off = 0usize;
    loop {
        if off + std::mem::size_of::<SpiRaw>() > buf.len() {
            break;
        }
        // SAFETY: the entry lies inside the buffer just filled by the kernel; read_unaligned to be safe.
        let p: SpiRaw = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off) as *const SpiRaw) };
        let name = if p.name_buf.is_null() || p.name_len == 0 {
            if p.pid == 0 { "System Idle Process".to_string() } else { "System".to_string() }
        } else {
            // SAFETY: the name buffer points into the same kernel-filled buffer; length in bytes.
            let s = unsafe { std::slice::from_raw_parts(p.name_buf, p.name_len as usize / 2) };
            String::from_utf16_lossy(s)
        };
        out.push(RawProc {
            pid: p.pid as u32,
            ppid: p.ppid as u32,
            name,
            create: p.create,
            cpu: p.user + p.kernel,
            ws_private: p.ws_private.max(0) as u64,
            ws: p.ws as u64,
            commit: p.pagefile as u64,
            handles: p.handles,
            threads: p.threads,
            session: p.session,
            base_prio: p.base_prio,
            io: (p.read_bytes + p.write_bytes).max(0) as u64,
            io_other: p.other_bytes.max(0) as u64,
        });
        if p.next == 0 {
            break;
        }
        off += p.next as usize;
    }
    out
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// Cumulative system-wide (idle, kernel+user), 100 ns.
pub fn system_times() -> (u64, u64) {
    let (i, _, tot) = system_times_full();
    (i, tot)
}

/// Cumulative system-wide (idle, active_kernel, total), 100 ns.
pub fn system_times_full() -> (u64, u64, u64) {
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: local output parameters.
    if unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) }.is_err() {
        return (0, 0, 0);
    }
    let iv = ft(i);
    let kv = ft(k);
    let uv = ft(u);
    (iv, kv.saturating_sub(iv), kv + uv)
}

/// Per logical processor: (idle, total) so far, in 100 ns.
pub fn core_times(n: usize) -> Vec<(u64, u64)> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Sppi {
        idle: i64,
        kernel: i64,
        user: i64,
        _dpc: i64,
        _int: i64,
        _int_count: u32,
        _pad: u32,
    }
    let mut v = vec![Sppi::default(); n.max(1)];
    let mut need = 0u32;
    let len = (v.len() * std::mem::size_of::<Sppi>()) as u32;
    // SAFETY: local array with the length passed.
    let st = unsafe { NtQuerySystemInformation(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, v.as_mut_ptr() as _, len, &mut need) };
    if st < 0 {
        return Vec::new();
    }
    // Kernel time already includes idle.
    v.iter().map(|p| (p.idle as u64, (p.kernel + p.user) as u64)).collect()
}

pub fn logical_cpus() -> usize {
    let mut si = SYSTEM_INFO::default();
    // SAFETY: local output.
    unsafe { GetSystemInfo(&mut si) };
    si.dwNumberOfProcessors.max(1) as usize
}

/// Number of physical cores and sockets (GetLogicalProcessorInformation).
pub fn cores_sockets() -> (usize, usize) {
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformation, RelationProcessorCore, RelationProcessorPackage, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
    };
    let mut len = 0u32;
    // SAFETY: the first call only queries the size.
    let _ = unsafe { GetLogicalProcessorInformation(None, &mut len) };
    let n = len as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
    if n == 0 {
        return (0, 0);
    }
    let mut v = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n];
    // SAFETY: array of len bytes.
    if unsafe { GetLogicalProcessorInformation(Some(v.as_mut_ptr()), &mut len) }.is_err() {
        return (0, 0);
    }
    let cores = v.iter().filter(|x| x.Relationship == RelationProcessorCore).count();
    let sockets = v.iter().filter(|x| x.Relationship == RelationProcessorPackage).count();
    (cores, sockets)
}

/// Static CPU cache sizes (bytes) and virtualization status, read once at startup.
#[derive(Clone, Copy, Default)]
pub struct CpuSpec {
    pub l1: u64,
    pub l2: u64,
    pub l3: u64,
    pub virt: bool,
}

pub fn cpu_spec() -> CpuSpec {
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformation, RelationCache, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
    };
    use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED};
    let mut spec = CpuSpec {
        // SAFETY: pure CPU feature query.
        virt: unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED).as_bool() },
        ..Default::default()
    };
    let mut len = 0u32;
    // SAFETY: first call queries buffer size.
    let _ = unsafe { GetLogicalProcessorInformation(None, &mut len) };
    let n = len as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
    if n == 0 {
        return spec;
    }
    let mut v = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n];
    // SAFETY: buffer holds n elements.
    if unsafe { GetLogicalProcessorInformation(Some(v.as_mut_ptr()), &mut len) }.is_err() {
        return spec;
    }
    for info in v.iter().filter(|x| x.Relationship == RelationCache) {
        // SAFETY: Relationship == RelationCache guarantees the Cache union arm is valid.
        let c = unsafe { info.Anonymous.Cache };
        match c.Level {
            1 => spec.l1 += c.Size as u64,
            2 => spec.l2 += c.Size as u64,
            3 => spec.l3 += c.Size as u64,
            _ => {}
        }
    }
    spec
}

/// Static RAM metadata parsed directly from SMBIOS Type 17 (zero WMI overhead).
#[derive(Clone, Copy, Default)]
pub struct MemSpec {
    pub speed_mts: u32,
    pub slots_used: u32,
    pub slots_total: u32,
    pub form_factor: &'static str,
    pub hw_reserved: u64,
}

pub fn mem_spec(total_os_bytes: u64) -> MemSpec {
    use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, FIRMWARE_TABLE_PROVIDER};
    let provider = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    // SAFETY: first call queries required buffer size.
    let sz = unsafe { GetSystemFirmwareTable(provider, 0, None) } as usize;
    if sz < 12 {
        return MemSpec::default();
    }
    let mut buf = vec![0u8; sz];
    // SAFETY: buffer has exact queried size.
    let got = unsafe { GetSystemFirmwareTable(provider, 0, Some(&mut buf)) } as usize;
    if got < 12 {
        return MemSpec::default();
    }
    let mut spec = MemSpec::default();
    let mut installed_bytes = 0u64;
    let mut i = 8usize; // Skip 8-byte RawSMBIOSData header.
    while i + 4 <= got {
        let ty = buf[i];
        let len = buf[i + 1] as usize;
        if len < 4 || i + len > got {
            break;
        }
        if ty == 17 && len >= 0x15 {
            spec.slots_total += 1;
            let sz16 = u16::from_le_bytes([buf[i + 0x0C], buf[i + 0x0D]]);
            if sz16 != 0 && sz16 != 0xFFFF {
                spec.slots_used += 1;
                let mb = if sz16 == 0x7FFF && len >= 0x20 {
                    (u32::from_le_bytes([buf[i + 0x1C], buf[i + 0x1D], buf[i + 0x1E], buf[i + 0x1F]]) & 0x7FFF_FFFF) as u64
                } else if (sz16 & 0x8000) != 0 {
                    ((sz16 & 0x7FFF) as u64) / 1024
                } else {
                    sz16 as u64
                };
                installed_bytes += mb * 1_048_576;
                if spec.form_factor.is_empty() {
                    spec.form_factor = match buf[i + 0x0E] {
                        0x09 => "DIMM",
                        0x0B => "RIMM",
                        0x0D => "SODIMM",
                        0x0F => "FB-DIMM",
                        0x10 => "Row of chips",
                        _ => "",
                    };
                }
                let mut spd = 0u32;
                if len >= 0x22 {
                    let cfg = u16::from_le_bytes([buf[i + 0x20], buf[i + 0x21]]);
                    if cfg != 0 && cfg != 0xFFFF {
                        spd = cfg as u32;
                    }
                }
                if spd == 0 && len >= 0x17 {
                    let rated = u16::from_le_bytes([buf[i + 0x15], buf[i + 0x16]]);
                    if rated != 0 && rated != 0xFFFF {
                        spd = rated as u32;
                    }
                }
                if spd > spec.speed_mts {
                    spec.speed_mts = spd;
                }
            }
        }
        if ty == 127 {
            break;
        }
        // Advance past formatted section and double-NUL terminated string table.
        let mut j = i + len;
        while j + 1 < got && !(buf[j] == 0 && buf[j + 1] == 0) {
            j += 1;
        }
        i = j + 2;
    }
    if installed_bytes > total_os_bytes {
        spec.hw_reserved = installed_bytes - total_os_bytes;
    }
    spec
}

/// Static physical disk metadata queried via Win32 storage IOCTLs (no admin rights required).
#[derive(Clone, Default)]
pub struct DiskSpec {
    pub model: String,
    pub capacity: u64,
    pub formatted: u64,
    pub kind: &'static str,
    pub system_disk: bool,
    pub page_file: bool,
}

pub fn disk_spec(disk_num: u32, letters: &str) -> DiskSpec {
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, GetDiskFreeSpaceExW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
        DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
        STORAGE_PROPERTY_QUERY,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    let mut spec = DiskSpec::default();
    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_uppercase();
    for tok in letters.split_whitespace() {
        let up = tok.to_ascii_uppercase();
        if up == sys_drive {
            spec.system_disk = true;
        }
        let root = crate::wide::to_wide_z(&format!("{up}\\"));
        let mut total = 0u64;
        // SAFETY: local output variable and NUL-terminated path.
        if unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut total), None) }.is_ok() {
            spec.formatted += total;
        }
        if std::path::Path::new(&format!("{up}\\pagefile.sys")).exists() {
            spec.page_file = true;
        }
    }
    spec.capacity = spec.formatted;

    let dev = crate::wide::to_wide_z(&format!(r"\\.\PhysicalDrive{disk_num}"));
    // SAFETY: access=0 opens metadata-only handle without admin privileges; closed before returning.
    unsafe {
        if let Ok(h) = CreateFileW(PCWSTR(dev.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None) {
            let mut q = STORAGE_PROPERTY_QUERY {
                PropertyId: StorageDeviceProperty,
                QueryType: PropertyStandardQuery,
                ..Default::default()
            };
            let mut buf = [0u8; 1024];
            let mut ret = 0u32;
            if DeviceIoControl(
                h,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(&mut q as *mut _ as _),
                std::mem::size_of_val(&q) as u32,
                Some(buf.as_mut_ptr() as _),
                buf.len() as u32,
                Some(&mut ret),
                None,
            )
            .is_ok()
                && ret as usize >= std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>()
            {
                let d = std::ptr::read_unaligned(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR);
                let cstr = |off: u32| -> String {
                    let o = off as usize;
                    if o == 0 || o >= ret as usize {
                        return String::new();
                    }
                    let end = buf[o..ret as usize].iter().position(|&b| b == 0).map_or(ret as usize, |p| o + p);
                    String::from_utf8_lossy(&buf[o..end]).trim().to_string()
                };
                let ven = cstr(d.VendorIdOffset);
                let prod = cstr(d.ProductIdOffset);
                spec.model = if !ven.is_empty() && !prod.to_lowercase().starts_with(&ven.to_lowercase()) {
                    format!("{ven} {prod}").trim().to_string()
                } else {
                    prod
                };
                if d.BusType.0 == 17 {
                    spec.kind = "SSD (NVMe)";
                } else if d.BusType.0 == 7 {
                    spec.kind = "USB";
                }
            }
            if spec.kind.is_empty() {
                let mut q2 = STORAGE_PROPERTY_QUERY {
                    PropertyId: StorageDeviceSeekPenaltyProperty,
                    QueryType: PropertyStandardQuery,
                    ..Default::default()
                };
                let mut sp = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
                let mut ret2 = 0u32;
                if DeviceIoControl(
                    h,
                    IOCTL_STORAGE_QUERY_PROPERTY,
                    Some(&mut q2 as *mut _ as _),
                    std::mem::size_of_val(&q2) as u32,
                    Some(&mut sp as *mut _ as _),
                    std::mem::size_of_val(&sp) as u32,
                    Some(&mut ret2),
                    None,
                )
                .is_ok()
                {
                    spec.kind = if sp.IncursSeekPenalty { "HDD" } else { "SSD" };
                }
            }
            let _ = CloseHandle(h);
        }
    }
    spec
}

/// Network adapter IPv4, IPv6, DNS suffix, and Wi-Fi SSID (queried lazily).
#[derive(Clone, Default)]
pub struct NetExtra {
    pub ipv4: String,
    pub ipv6: String,
    pub dns: String,
    pub ssid: String,
}

pub fn net_extra(alias: &str, wifi: bool) -> NetExtra {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

    let mut ex = NetExtra::default();
    let mut len = 16384u32;
    let mut buf = vec![0u8; len as usize];
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    // SAFETY: GetAdaptersAddresses writes linked structs into our buffer.
    unsafe {
        let mut r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut len);
        if r == 111 /* ERROR_BUFFER_OVERFLOW */ {
            buf.resize(len as usize + 1024, 0);
            r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut len);
        }
        if r == 0 {
            let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                let a = &*cur;
                let fname = a.FriendlyName.to_string().unwrap_or_default();
                if fname.eq_ignore_ascii_case(alias) {
                    ex.dns = a.DnsSuffix.to_string().unwrap_or_default();
                    let mut u = a.FirstUnicastAddress;
                    while !u.is_null() {
                        let ua = &*u;
                        if !ua.Address.lpSockaddr.is_null() {
                            let fam = (*ua.Address.lpSockaddr).sa_family;
                            if fam == AF_INET && ex.ipv4.is_empty() {
                                let sin = &*(ua.Address.lpSockaddr as *const SOCKADDR_IN);
                                let b = sin.sin_addr.S_un.S_un_b;
                                ex.ipv4 = format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                            } else if fam == AF_INET6 && ex.ipv6.is_empty() {
                                let sin6 = &*(ua.Address.lpSockaddr as *const SOCKADDR_IN6);
                                let ip = std::net::Ipv6Addr::from(sin6.sin6_addr.u.Byte);
                                ex.ipv6 = ip.to_string();
                            }
                        }
                        u = ua.Next;
                    }
                    break;
                }
                cur = a.Next;
            }
        }
    }
    if wifi {
        use windows::Win32::NetworkManagement::WiFi::{
            wlan_intf_opcode_current_connection, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
            WlanOpenHandle, WlanQueryInterface, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
        };
        // SAFETY: WLAN handles and buffers are freed before returning.
        unsafe {
            let mut ver = 0u32;
            let mut cli = HANDLE::default();
            if WlanOpenHandle(2, None, &mut ver, &mut cli) == 0 {
                let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
                if WlanEnumInterfaces(cli, None, &mut list) == 0 && !list.is_null() {
                    let n = (*list).dwNumberOfItems as usize;
                    let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
                    for it in items {
                        let mut dsz = 0u32;
                        let mut data: *mut c_void = std::ptr::null_mut();
                        if WlanQueryInterface(cli, &it.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut dsz, &mut data, None) == 0
                            && !data.is_null()
                            && dsz as usize >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>()
                        {
                            let attr = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                            let sl = (attr.wlanAssociationAttributes.dot11Ssid.uSSIDLength as usize).min(32);
                            if sl > 0 {
                                ex.ssid = String::from_utf8_lossy(&attr.wlanAssociationAttributes.dot11Ssid.ucSSID[..sl]).to_string();
                            }
                            WlanFreeMemory(data);
                            if !ex.ssid.is_empty() {
                                break;
                            }
                        }
                    }
                    WlanFreeMemory(list as *const c_void);
                }
                let _ = WlanCloseHandle(cli, None);
            }
        }
    }
    ex
}

fn hklm_string(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut n = (buf.len() * 2) as u32;
    // SAFETY: local buffer, length in bytes.
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) }
        .ok()
        .ok()?;
    let s = String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1)]);
    Some(s.trim().to_string())
}

pub fn cpu_name() -> String {
    hklm_string(w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"), w!("ProcessorNameString")).unwrap_or_else(|| "CPU".into())
}

/// (current MHz, maximum MHz) of processor 0.
pub fn cpu_mhz(n: usize) -> (u32, u32) {
    use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Ppi {
        _num: u32,
        max: u32,
        cur: u32,
        _limit: u32,
        _max_idle: u32,
        _cur_idle: u32,
    }
    let mut v = vec![Ppi::default(); n.max(1)];
    let len = (v.len() * std::mem::size_of::<Ppi>()) as u32;
    // SAFETY: local array with the length passed.
    let st = unsafe { CallNtPowerInformation(ProcessorInformation, None, 0, Some(v.as_mut_ptr() as _), len) };
    if st.0 < 0 {
        return (0, 0);
    }
    let cur = v.iter().map(|p| p.cur).max().unwrap_or(0);
    (cur, v[0].max)
}

pub struct MemInfo {
    pub total: u64,
    pub avail: u64,
    pub commit_used: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub paged: u64,
    pub nonpaged: u64,
    pub processes: u32,
    pub threads: u32,
    pub handles: u32,
}

pub fn memory() -> MemInfo {
    let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: local struct with dwLength set.
    let _ = unsafe { GlobalMemoryStatusEx(&mut ms) };
    let mut pi = PERFORMANCE_INFORMATION { cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
    // SAFETY: a local struct.
    let _ = unsafe { GetPerformanceInfo(&mut pi, pi.cb) };
    let pg = pi.PageSize as u64;
    MemInfo {
        total: ms.ullTotalPhys,
        avail: ms.ullAvailPhys,
        commit_used: pi.CommitTotal as u64 * pg,
        commit_limit: pi.CommitLimit as u64 * pg,
        cached: pi.SystemCache as u64 * pg,
        paged: pi.KernelPaged as u64 * pg,
        nonpaged: pi.KernelNonpaged as u64 * pg,
        processes: pi.ProcessCount,
        threads: pi.ThreadCount,
        handles: pi.HandleCount,
    }
}

pub fn uptime_ms() -> u64 {
    // SAFETY: no parameters.
    unsafe { GetTickCount64() }
}

/// Connected physical network adapters: (alias, description, bytes in, bytes out, speed in bit/s).
pub struct NetIf {
    pub alias: String,
    pub desc: String,
    pub rx: u64,
    pub tx: u64,
    pub speed: u64,
    pub wifi: bool,
}

pub fn net_ifs() -> Vec<NetIf> {
    let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: table allocated by the API and freed with FreeMibTable.
    unsafe {
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            return Vec::new();
        }
        let n = (*t).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), n);
        let mut out: Vec<NetIf> = Vec::new();
        for r in rows {
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            let hardware = flags & 1 != 0;
            let filter = flags & 2 != 0;
            let connector = flags & 4 != 0;
            let wifi = r.Type == 71;
            if !hardware || filter || !connector || r.OperStatus.0 != 1 || !(r.Type == 6 || wifi) {
                continue;
            }
            let s = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())]);
            let alias = s(&r.Alias);
            if out.iter().any(|x| x.alias == alias) {
                continue;
            }
            out.push(NetIf { alias, desc: s(&r.Description), rx: r.InOctets, tx: r.OutOctets, speed: r.ReceiveLinkSpeed, wifi });
        }
        FreeMibTable(t as *const c_void);
        out
    }
}

/// PDH query for physical disks and GPU (wildcard instances).
pub struct Pdh {
    q: PDH_HQUERY,
    disk_idle: PDH_HCOUNTER,
    disk_read: PDH_HCOUNTER,
    disk_write: PDH_HCOUNTER,
    disk_resp: PDH_HCOUNTER,
    gpu_engine: PDH_HCOUNTER,
    gpu_mem: PDH_HCOUNTER,
    gpu_shared: PDH_HCOUNTER,
}

impl Pdh {
    pub fn new() -> Option<Pdh> {
        // SAFETY: the query handle is owned by this struct (closed in Drop).
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let add = |path: PCWSTR| {
                let mut c = PDH_HCOUNTER::default();
                if PdhAddEnglishCounterW(q, path, 0, &mut c) != 0 {
                    return PDH_HCOUNTER::default();
                }
                c
            };
            let p = Pdh {
                q,
                disk_idle: add(w!(r"\PhysicalDisk(*)\% Idle Time")),
                disk_read: add(w!(r"\PhysicalDisk(*)\Disk Read Bytes/sec")),
                disk_write: add(w!(r"\PhysicalDisk(*)\Disk Write Bytes/sec")),
                disk_resp: add(w!(r"\PhysicalDisk(*)\Avg. Disk sec/Transfer")),
                gpu_engine: add(w!(r"\GPU Engine(*)\Utilization Percentage")),
                gpu_mem: add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
                gpu_shared: add(w!(r"\GPU Adapter Memory(*)\Shared Usage")),
            };
            let _ = PdhCollectQueryData(q);
            Some(p)
        }
    }

    pub fn collect(&self) {
        // SAFETY: a valid query.
        unsafe {
            let _ = PdhCollectQueryData(self.q);
        }
    }

    /// (instance name, value) for one wildcard counter.
    fn array(c: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if c.is_invalid() {
            return Vec::new();
        }
        // SAFETY: two steps: query the size, then fill a buffer of that size.
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            let st = PdhGetFormattedCounterArrayW(c, PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000), &mut size, &mut count, None);
            if st != PDH_MORE_DATA || size == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u8; size as usize + 16];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000), &mut size, &mut count, Some(items)) != 0 {
                return Vec::new();
            }
            let items = std::slice::from_raw_parts(items, count as usize);
            items
                .iter()
                .filter(|it| it.FmtValue.CStatus == 0 || it.FmtValue.CStatus == 1)
                .map(|it| (it.szName.to_string().unwrap_or_default(), it.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }

    /// Per physical disk (without _Total): (instance name e.g. "0 C:", % active, read B/s, write B/s, avg resp ms).
    pub fn disks(&self) -> Vec<(String, f64, f64, f64, f64)> {
        let idle = Self::array(self.disk_idle);
        let rd = Self::array(self.disk_read);
        let wr = Self::array(self.disk_write);
        let rs = Self::array(self.disk_resp);
        let mut out: Vec<(String, f64, f64, f64, f64)> = idle
            .into_iter()
            .filter(|(n, _)| n != "_Total")
            .map(|(n, v)| {
                let r = rd.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1);
                let w = wr.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1);
                let ms = rs.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1 * 1000.0);
                (n, (100.0 - v).clamp(0.0, 100.0), r, w, ms)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// A GPU engine instance: "pid_1234_luid_0x..._phys_0_eng_0_engtype_3D" → (pid, luid, kind, %).
    pub fn gpu_engines(&self) -> Vec<(u32, String, String, f64)> {
        Self::array(self.gpu_engine)
            .into_iter()
            .filter_map(|(n, v)| {
                let pid = n.strip_prefix("pid_")?.split('_').next()?.parse().ok()?;
                let luid = n.split("luid_").nth(1)?.split("_phys").next()?.to_string();
                let ty = n.split("engtype_").nth(1).unwrap_or("").to_string();
                Some((pid, luid, ty, v))
            })
            .collect()
    }

    /// Dedicated GPU memory in use per adapter (luid -> bytes).
    pub fn gpu_dedicated(&self) -> Vec<(String, f64)> {
        Self::array(self.gpu_mem)
            .into_iter()
            .filter_map(|(n, v)| Some((n.split("luid_").nth(1)?.split("_phys").next()?.to_string(), v)))
            .collect()
    }

    /// Shared GPU memory in use per adapter (luid -> bytes).
    pub fn gpu_shared(&self) -> Vec<(String, f64)> {
        Self::array(self.gpu_shared)
            .into_iter()
            .filter_map(|(n, v)| Some((n.split("luid_").nth(1)?.split("_phys").next()?.to_string(), v)))
            .collect()
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        // SAFETY: query owned by this struct.
        unsafe {
            let _ = PdhCloseQuery(self.q);
        }
    }
}

/// Static GPU adapter info (DXGI + display driver registry entry, read once).
pub struct GpuAdapterInfo {
    pub name: String,
    pub luid: String,
    pub dedicated_total: u64,
    pub shared_total: u64,
    pub driver_ver: String,
    pub driver_date: String,
}

fn gpu_driver_meta(name: &str, ven: u32, dev: u32) -> (String, String) {
    let needle = format!("ven_{ven:04x}&dev_{dev:04x}");
    let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    for idx in 0..12 {
        let sub = crate::wide::to_wide_z(&format!(r"{base}\{idx:04}"));
        let Some(desc) = hklm_string(PCWSTR(sub.as_ptr()), w!("DriverDesc")) else { continue };
        let mid = hklm_string(PCWSTR(sub.as_ptr()), w!("MatchingDeviceId")).unwrap_or_default().to_ascii_lowercase();
        if desc.eq_ignore_ascii_case(name) || mid.contains(&needle) {
            let ver = hklm_string(PCWSTR(sub.as_ptr()), w!("DriverVersion")).unwrap_or_default();
            let date = hklm_string(PCWSTR(sub.as_ptr()), w!("DriverDate")).unwrap_or_default();
            return (ver, date);
        }
    }
    (String::new(), String::new())
}

/// GPU adapters (DXGI) with LUID in PDH format "0x00000000_0x0000d5c2", dedicated/shared totals, and driver info.
pub fn gpu_adapters() -> Vec<GpuAdapterInfo> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    let mut out = Vec::new();
    // SAFETY: local DXGI COM factory.
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let mut i = 0;
        while let Ok(a) = f.EnumAdapters1(i) {
            i += 1;
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let name = String::from_utf16_lossy(&d.Description[..d.Description.iter().position(|&c| c == 0).unwrap_or(128)]);
            let luid = format!("0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart);
            let (driver_ver, driver_date) = gpu_driver_meta(&name, d.VendorId, d.DeviceId);
            out.push(GpuAdapterInfo {
                name,
                luid,
                dedicated_total: d.DedicatedVideoMemory as u64,
                shared_total: d.SharedSystemMemory as u64,
                driver_ver,
                driver_date,
            });
        }
    }
    out
}

/// Full exe path of a process, also of one that belongs to Windows or to an administrator.
pub fn image_path(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
    opened_path(pid).or_else(|| drive_path(&device_path(pid)?))
}

/// `\Device\HarddiskVolume3\Windows\x.exe`. Windows tells this without opening the process, so it needs no rights.
fn device_path(pid: u32) -> Option<String> {
    #[repr(C)]
    struct Ask {
        pid: usize,
        /// In bytes.
        len: u16,
        most: u16,
        text: *mut u16,
    }
    const SYSTEM_PROCESS_ID_INFORMATION: u32 = 88;
    let mut b = [0u16; 1024];
    let mut a = Ask { pid: pid as usize, len: 0, most: 2046, text: b.as_mut_ptr() };
    let mut n = 0;
    // SAFETY: the struct has the layout Windows expects, and its text buffer is as long as it says.
    let r = unsafe { NtQuerySystemInformation(SYSTEM_PROCESS_ID_INFORMATION, (&raw mut a).cast(), std::mem::size_of::<Ask>() as u32, &mut n) };
    (r == 0 && a.len > 0).then(|| String::from_utf16_lossy(&b[..usize::from(a.len / 2).min(b.len())]))
}

/// The same path with its drive letter.
fn drive_path(device: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
    ('A'..='Z').find_map(|d| {
        let name = crate::wide::to_wide_z(&format!("{d}:"));
        let mut b = [0u16; 512];
        // SAFETY: name ends with NUL; the buffer lives for the call.
        let n = unsafe { QueryDosDeviceW(windows::core::PCWSTR(name.as_ptr()), Some(&mut b)) };
        let end = b[..n as usize].iter().position(|c| *c == 0)?;
        let rest = device.strip_prefix(String::from_utf16_lossy(&b[..end]).as_str()).filter(|r| end > 0 && r.starts_with('\\'))?;
        Some(format!("{d}:{rest}"))
    })
}

fn opened_path(pid: u32) -> Option<String> {
    // SAFETY: the handle is closed before returning; local buffer.
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}
