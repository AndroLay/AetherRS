//! Shared CPU, RAM, GPU, and thermal sensor sampling for Notch & Desktop Widgets.
//!
//! Extracted from `widgets/state_ipc.rs` so `aetherisland.exe` can display System Monitor
//! cards without statically importing `widgets/` or Desktop Studio.

use std::cell::Cell;
use std::ffi::c_void;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::PCWSTR;
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide_z};

const PDH_MORE_DATA: u32 = 0x8000_07D2;

pub static CPU: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
/// The notch or a widget already asks for new numbers.
pub static SYS_TIMER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static RAM: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static GPU: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static CPU_IDLE: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static CPU_TOTAL: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
pub static PDH_Q: SyncCell<Cell<*mut c_void>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
pub static PDH_GPU: SyncCell<Cell<*mut c_void>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
static PDH_TEMP: SyncCell<Cell<*mut c_void>> = SyncCell::new(Cell::new(std::ptr::null_mut()));
/// How warm the PC is, in degrees Celsius; below 0 = not known.
pub static TEMP: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
/// Some PCs report one number that never changes; it is only shown once it has moved.
static TEMP_FIRST: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(-1.0));
pub static PDH_FAILED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static S_GPU_TICK: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));

fn ft_u(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | (f.dwLowDateTime as u64)
}

fn memory_now() -> Option<MEMORYSTATUSEX> {
    let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the structure is owned here and says how large it is.
    unsafe { GlobalMemoryStatusEx(&mut ms) }.ok().map(|_| ms)
}

/// Memory in use, and all there is, in bytes.
pub fn memory_bytes() -> Option<(u64, u64)> {
    memory_now().map(|ms| (ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys), ms.ullTotalPhys))
}

pub(crate) fn sys_sample() {
    let mut fi = FILETIME::default();
    let mut fk = FILETIME::default();
    let mut fu = FILETIME::default();
    let got = unsafe {
        GetSystemTimes(
            Some(&mut fi as *mut FILETIME),
            Some(&mut fk as *mut FILETIME),
            Some(&mut fu as *mut FILETIME),
        )
    };
    if got.is_ok() {
        let idle = ft_u(fi);
        let total = ft_u(fk).wrapping_add(ft_u(fu));
        let prev_total = CPU_TOTAL.get();
        if prev_total != 0 && total > prev_total {
            let di = idle.wrapping_sub(CPU_IDLE.get()) as f64;
            let dt = total.wrapping_sub(prev_total) as f64;
            let v = 100.0 * (1.0 - di / dt);
            CPU.set(v.clamp(0.0, 100.0) as f32);
        }
        CPU_IDLE.set(idle);
        CPU_TOTAL.set(total);
    }

    if let Some(ms) = memory_now() {
        RAM.set(ms.dwMemoryLoad as f32);
    }

    if PDH_FAILED.get() {
        return;
    }
    if PDH_Q.get().is_null() {
        let mut q = PDH_HQUERY(std::ptr::null_mut());
        let mut c = PDH_HCOUNTER(std::ptr::null_mut());
        let path = to_wide_z(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        let open_ok = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) } == 0;
        let add_ok = open_ok && unsafe { PdhAddEnglishCounterW(q, pcw(&path), 0, &mut c) } == 0;
        if !add_ok {
            PDH_FAILED.set(true);
            if !q.0.is_null() {
                let _ = unsafe { PdhCloseQuery(q) };
            }
            return;
        }
        PDH_Q.set(q.0);
        PDH_GPU.set(c.0);
        let mut t = PDH_HCOUNTER(std::ptr::null_mut());
        let zones = to_wide_z(r"\Thermal Zone Information(*)\Temperature");
        PDH_TEMP.set(
            if unsafe { PdhAddEnglishCounterW(q, pcw(&zones), 0, &mut t) } == 0 {
                t.0
            } else {
                std::ptr::null_mut()
            },
        );
        let _ = unsafe { PdhCollectQueryData(q) };
        return;
    }

    let tick = S_GPU_TICK.get();
    S_GPU_TICK.set(tick.wrapping_add(1));
    if (tick & 1) != 0 {
        return;
    }
    let q = PDH_HQUERY(PDH_Q.get());
    let c = PDH_HCOUNTER(PDH_GPU.get());
    let _ = unsafe { PdhCollectQueryData(q) };
    if !PDH_TEMP.get().is_null() {
        let warm = pdh_values(PDH_HCOUNTER(PDH_TEMP.get()))
            .into_iter()
            .fold(0.0, f64::max)
            - 273.15;
        if (5.0..=125.0).contains(&warm) {
            let warm = warm as f32;
            if TEMP_FIRST.get() < 0.0 {
                TEMP_FIRST.set(warm);
            }
            if TEMP.get() >= 0.0 || (warm - TEMP_FIRST.get()).abs() > 0.5 {
                TEMP.set(warm);
            }
        }
    }
    if let Some(sum) = Some(pdh_values(c))
        .filter(|v| !v.is_empty())
        .map(|v| v.iter().sum::<f64>())
    {
        GPU.set(sum.min(100.0) as f32);
    }
}

fn pdh_values(c: PDH_HCOUNTER) -> Vec<f64> {
    let mut buf_size: u32 = 0;
    let mut item_count: u32 = 0;
    let st = unsafe {
        PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut buf_size, &mut item_count, None)
    };
    if st != PDH_MORE_DATA || buf_size == 0 {
        return Vec::new();
    }
    let mut buf: Vec<u64> = vec![0u64; (buf_size as usize).div_ceil(8)];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let st = unsafe {
        PdhGetFormattedCounterArrayW(
            c,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            Some(items),
        )
    };
    if st != 0 {
        return Vec::new();
    }
    // SAFETY: Windows filled `item_count` entries at the start of `buf`.
    let list = unsafe { std::slice::from_raw_parts(items, item_count as usize) };
    // SAFETY: requested PDH_FMT_DOUBLE.
    list.iter()
        .filter(|i| i.FmtValue.CStatus == 0)
        .map(|i| unsafe { i.FmtValue.Anonymous.doubleValue })
        .collect()
}

pub fn sys_release() {
    let q = PDH_Q.get();
    if !q.is_null() {
        let _ = unsafe { PdhCloseQuery(PDH_HQUERY(q)) };
    }
    PDH_Q.set(std::ptr::null_mut());
    PDH_TEMP.set(std::ptr::null_mut());
    CPU_TOTAL.set(0);
}
