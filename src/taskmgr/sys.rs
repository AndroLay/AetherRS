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
    /// Commit privat.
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
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: parameter keluaran lokal.
    if unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) }.is_err() {
        return (0, 0);
    }
    (ft(i), ft(k) + ft(u))
}

/// Per prosesor logis: (idle, total) kumulatif, 100 ns.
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
    // SAFETY: keluaran lokal.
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
    // SAFETY: struktur lokal.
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
    gpu_engine: PDH_HCOUNTER,
    gpu_mem: PDH_HCOUNTER,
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
                gpu_engine: add(w!(r"\GPU Engine(*)\Utilization Percentage")),
                gpu_mem: add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
            };
            let _ = PdhCollectQueryData(q);
            Some(p)
        }
    }

    pub fn collect(&self) {
        // SAFETY: kueri valid.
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

    /// Per physical disk (without _Total): (instance name e.g. "0 C:", % active, read B/s, write B/s).
    pub fn disks(&self) -> Vec<(String, f64, f64, f64)> {
        let idle = Self::array(self.disk_idle);
        let rd = Self::array(self.disk_read);
        let wr = Self::array(self.disk_write);
        let mut out: Vec<(String, f64, f64, f64)> = idle
            .into_iter()
            .filter(|(n, _)| n != "_Total")
            .map(|(n, v)| {
                let r = rd.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1);
                let w = wr.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1);
                (n, (100.0 - v).clamp(0.0, 100.0), r, w)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Instans mesin GPU: "pid_1234_luid_0x..._phys_0_eng_0_engtype_3D" → (pid, luid, jenis, %).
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
}

impl Drop for Pdh {
    fn drop(&mut self) {
        // SAFETY: query owned by this struct.
        unsafe {
            let _ = PdhCloseQuery(self.q);
        }
    }
}

/// GPU adapter names (DXGI) with the LUID in PDH format "0x00000000_0x0000d5c2".
pub fn gpu_adapters() -> Vec<(String, String, u64)> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    let mut out = Vec::new();
    // SAFETY: COM DXGI lokal.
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
            out.push((name, luid, d.DedicatedVideoMemory as u64));
        }
    }
    out
}

/// Full exe path of a process (may fail for protected processes).
pub fn image_path(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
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
