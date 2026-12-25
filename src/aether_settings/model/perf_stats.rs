//! Live system performance snapshot for Settings > System > Performance.
//! Collected on a background worker thread (never blocks the UI thread) using official Windows APIs:
//! - CPU utilization: `GetSystemTimes` delta
//! - RAM utilization: `GlobalMemoryStatusEx`
//! - GPU adapter & memory: DXGI `CreateDXGIFactory1` / `IDXGIAdapter1::GetDesc1`
//! - Disk capacity: `GetDiskFreeSpaceExW` across fixed drives
//! - Processes & AetherRS consumption: `crate::procs::each` (Toolhelp + ProcessMemoryInfo)
//! - Startup entries: HKCU/HKLM `Run` registry keys + user Startup folder

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Clone, Default)]
pub struct PerfSnapshot {
    pub cpu_text: String,
    pub ram_text: String,
    pub gpu_text: String,
    pub disk_text: String,
    pub procs_text: String,
    pub startup_text: String,
    pub aether_text: String,
}

static SNAP: Mutex<Option<PerfSnapshot>> = Mutex::new(None);
static PREV_CPU: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);
static LAST_RUN: Mutex<Option<Instant>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static VERSION: AtomicU64 = AtomicU64::new(0);

/// Monotonic counter incremented whenever a fresh background sample lands.
pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

/// Read the latest cached performance snapshot without blocking.
pub fn snapshot() -> Option<PerfSnapshot> {
    SNAP.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Trigger an asynchronous refresh if at least 1.8 s have elapsed since the previous sample.
pub fn refresh_async() {
    {
        let last = LAST_RUN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last {
            if t.elapsed() < Duration::from_millis(1800) {
                return;
            }
        }
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("perf-stats".into())
        .spawn(|| {
            let s = collect_once();
            *SNAP.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
            *LAST_RUN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            VERSION.fetch_add(1, Ordering::Relaxed);
            BUSY.store(false, Ordering::Release);
        });
}

fn ft_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn read_cpu_times() -> Option<(u64, u64, u64)> {
    let (mut idle, mut kern, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: valid out pointers to stack structs.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kern), Some(&mut user)) }.ok()?;
    Some((ft_u64(idle), ft_u64(kern), ft_u64(user)))
}

/// Pure CPU utilization calculation from two `GetSystemTimes` samples (`kernel` includes `idle`).
pub fn cpu_percent_from_delta(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> Option<f32> {
    let di = cur.0.saturating_sub(prev.0);
    let dk = cur.1.saturating_sub(prev.1);
    let du = cur.2.saturating_sub(prev.2);
    let total = dk.saturating_add(du);
    if total == 0 {
        return None;
    }
    let busy = dk.saturating_sub(di).saturating_add(du);
    Some(((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32)
}

fn sample_cpu() -> String {
    let mut prev_guard = PREV_CPU.lock().unwrap_or_else(|e| e.into_inner());
    let prev = match *prev_guard {
        Some(p) => p,
        None => {
            let Some(t0) = read_cpu_times() else {
                return "CPU utilization unavailable".into();
            };
            drop(prev_guard);
            std::thread::sleep(Duration::from_millis(120));
            let Some(t1) = read_cpu_times() else {
                return "CPU utilization unavailable".into();
            };
            *PREV_CPU.lock().unwrap_or_else(|e| e.into_inner()) = Some(t1);
            return format_cpu(cpu_percent_from_delta(t0, t1));
        }
    };
    let Some(cur) = read_cpu_times() else {
        return "CPU utilization unavailable".into();
    };
    *prev_guard = Some(cur);
    format_cpu(cpu_percent_from_delta(prev, cur))
}

fn format_cpu(pct: Option<f32>) -> String {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    match pct {
        Some(p) => format!("{p:.1}% active ({cores} logical processors)"),
        None => format!("Sampling\u{2026} ({cores} logical processors)"),
    }
}

fn sample_ram() -> String {
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength initialized to struct size.
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_err() || ms.ullTotalPhys == 0 {
        return "Memory information unavailable".into();
    }
    let total_gb = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
    let used_gb = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys) as f64 / (1024.0 * 1024.0 * 1024.0);
    format!("{used_gb:.1} / {total_gb:.1} GB in use ({}%)", ms.dwMemoryLoad)
}

fn sample_gpu() -> String {
    // SAFETY: DXGI factory enumeration is read-only and thread-safe.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return "Display adapter unavailable".into();
        };
        let mut fallback: Option<String> = None;
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            idx += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
            let vram = desc.DedicatedVideoMemory;
            let shared = desc.SharedSystemMemory;
            let info = if vram >= 64 * 1024 * 1024 {
                format!("{name} \u{2014} {:.1} GB dedicated VRAM", vram as f64 / (1024.0 * 1024.0 * 1024.0))
            } else if shared > 0 {
                format!("{name} \u{2014} {:.1} GB shared memory", shared as f64 / (1024.0 * 1024.0 * 1024.0))
            } else {
                name
            };
            let is_sw = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
            if !is_sw {
                return info;
            }
            if fallback.is_none() {
                fallback = Some(info);
            }
        }
        fallback.unwrap_or_else(|| "No DXGI adapter detected".into())
    }
}

fn sample_disks() -> String {
    // SAFETY: GetLogicalDrives / GetDriveTypeW / GetDiskFreeSpaceExW are read-only queries.
    let mask = unsafe { GetLogicalDrives() };
    let mut parts: Vec<String> = Vec::new();
    for bit in 0..26u32 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root = format!("{letter}:\\");
        let wroot: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        let dtype = unsafe { GetDriveTypeW(PCWSTR(wroot.as_ptr())) };
        // DRIVE_FIXED = 3
        if dtype != 3 {
            continue;
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(PCWSTR(wroot.as_ptr()), Some(&mut avail), Some(&mut total), Some(&mut free)) }.is_ok()
            && total > 0
        {
            let free_gb = avail as f64 / (1024.0 * 1024.0 * 1024.0);
            let total_gb = total as f64 / (1024.0 * 1024.0 * 1024.0);
            let used_pct = (total.saturating_sub(avail) as f64 / total as f64) * 100.0;
            parts.push(format!("{letter}: {used_pct:.0}% used ({free_gb:.1} / {total_gb:.0} GB free)"));
        }
    }
    if parts.is_empty() {
        "No fixed drives detected".into()
    } else {
        parts.join(" \u{00B7} ")
    }
}

fn count_reg_values(root: HKEY, subkey: &str) -> usize {
    let wsub: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let mut hkey = HKEY::default();
    // SAFETY: read-only registry query; closed on success.
    unsafe {
        if RegOpenKeyExW(root, PCWSTR(wsub.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
            return 0;
        }
        let mut values = 0u32;
        let _ = RegQueryInfoKeyW(
            hkey,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        );
        let _ = RegCloseKey(hkey);
        values as usize
    }
}

fn sample_startup() -> String {
    let run_key = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let hkcu = count_reg_values(HKEY_CURRENT_USER, run_key);
    let hklm = count_reg_values(HKEY_LOCAL_MACHINE, run_key);
    let folder_count = std::env::var_os("APPDATA")
        .map(|a| {
            std::path::PathBuf::from(a)
                .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
        })
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| !n.eq_ignore_ascii_case("desktop.ini"))
                })
                .count()
        })
        .unwrap_or(0);
    let total = hkcu + hklm + folder_count;
    format!("{total} sign-in entries ({hkcu} user, {hklm} machine, {folder_count} Startup folder)")
}

fn sample_procs_and_aether() -> (String, String) {
    let mut total_procs = 0usize;
    let mut aether_procs = 0usize;
    let mut aether_bytes = 0u64;
    let mut gov_running = false;
    crate::procs::each(|p| {
        total_procs += 1;
        if p.is("aethergov.exe") {
            gov_running = true;
        }
        if p.name.len() >= 6
            && p.name[..6]
                .iter()
                .zip(b"aether")
                .all(|(&u, &b)| u <= 127 && (u as u8).eq_ignore_ascii_case(&b))
        {
            aether_procs += 1;
            aether_bytes = aether_bytes.saturating_add(p.private);
        }
    });
    let gov_label = if gov_running { "optimizer active" } else { "optimizer idle" };
    let procs_text = format!("{total_procs} running processes ({gov_label})");
    let aether_mb = aether_bytes as f64 / (1024.0 * 1024.0);
    let aether_text = format!("{aether_procs} AetherRS processes using {aether_mb:.1} MB private RAM");
    (procs_text, aether_text)
}

fn collect_once() -> PerfSnapshot {
    let (procs_text, aether_text) = sample_procs_and_aether();
    PerfSnapshot {
        cpu_text: sample_cpu(),
        ram_text: sample_ram(),
        gpu_text: sample_gpu(),
        disk_text: sample_disks(),
        procs_text,
        startup_text: sample_startup(),
        aether_text,
    }
}

#[cfg(test)]
mod tests {
    use super::cpu_percent_from_delta;

    #[test]
    fn cpu_percent_calculates_real_busy_ratio() {
        // 100 kernel ticks (60 idle, 40 busy kernel) + 100 user ticks = 200 total, 140 busy -> 70%
        let p = cpu_percent_from_delta((100, 200, 300), (160, 300, 400)).unwrap();
        assert!((p - 70.0).abs() < 0.05, "got {p}");
        assert_eq!(cpu_percent_from_delta((10, 20, 30), (10, 20, 30)), None);
    }
}
