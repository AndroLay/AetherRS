//! How much the battery can still hold, compared to when it was new. Windows only shows this in a report on the command
//! line; the battery tells it to every program that asks.

use std::ffi::c_void;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;

/// GUID_DEVICE_BATTERY
const BATTERIES: GUID = GUID::from_u128(0x72631e54_78A4_11d0_bcf7_00aa00b7b32a);
const QUERY_TAG: u32 = 0x0029_4040;
const QUERY_INFORMATION: u32 = 0x0029_4044;

#[repr(C)]
#[derive(Default)]
struct Query {
    tag: u32,
    level: i32,
    at_rate: i32,
}

/// BATTERY_INFORMATION
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Information {
    capabilities: u32,
    technology: u8,
    reserved: [u8; 3],
    chemistry: [u8; 4],
    designed: u32,
    full: u32,
    alert1: u32,
    alert2: u32,
    bias: u32,
    cycles: u32,
}

/// All batteries of this PC together.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Health {
    /// Percent of what it held when it was new.
    pub percent: u32,
    /// How often it was charged; many batteries do not say.
    pub cycles: Option<u32>,
}

impl Health {
    pub fn text(&self) -> String {
        let what = match self.percent {
            80.. => "Good. It holds nearly as much as when it was new",
            60..=79 => "It holds noticeably less than when it was new",
            _ => "Worn. A new battery would last much longer",
        };
        let what = crate::lang::tr(what);
        match self.cycles {
            Some(n) => format!("{}%, {}. {what}", self.percent, crate::lang::tr("charged {} times").replace("{}", &n.to_string())),
            None => format!("{}%. {what}", self.percent),
        }
    }
}

/// Asked once for each start of Settings. None = no battery, or one that does not say.
pub fn health() -> Option<Health> {
    static KNOWN: std::sync::OnceLock<Option<Health>> = std::sync::OnceLock::new();
    *KNOWN.get_or_init(|| {
        let all: Vec<Information> = read().into_iter().filter(|i| i.designed > 0 && i.full > 0 && i.designed != u32::MAX && i.full != u32::MAX).collect();
        let sum = |f: fn(&Information) -> u32| all.iter().map(|i| u64::from(f(i))).sum::<u64>();
        let designed = sum(|i| i.designed);
        (designed > 0).then(|| Health { percent: (sum(|i| i.full) * 100 / designed).min(100) as u32, cycles: all.iter().map(|i| i.cycles).max().filter(|c| *c > 0) })
    })
}

fn read() -> Vec<Information> {
    let mut out = Vec::new();
    // SAFETY: the list and every handle are closed again; the buffer for the path is as large as Windows said.
    unsafe {
        let Ok(list) = SetupDiGetClassDevsW(Some(&BATTERIES), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else { return out };
        for n in 0..8 {
            let mut d = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(list, None, &BATTERIES, n, &mut d).is_err() {
                break;
            }
            let mut need = 0;
            let _ = SetupDiGetDeviceInterfaceDetailW(list, &d, None, 0, Some(&mut need), None);
            // As u32, so that it is aligned for the structure at its beginning.
            let mut buf = vec![0u32; (need as usize).div_ceil(4) + 1];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if need == 0 || SetupDiGetDeviceInterfaceDetailW(list, &d, Some(detail), need, None, None).is_err() {
                continue;
            }
            let path = PCWSTR((&raw const (*detail).DevicePath).cast());
            // GENERIC_READ | GENERIC_WRITE: the battery only answers who may also write.
            let Ok(h) = CreateFileW(path, 0xC000_0000, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { continue };
            out.extend(ask(h));
            let _ = CloseHandle(h);
        }
        let _ = SetupDiDestroyDeviceInfoList(list);
    }
    out
}

fn ask(h: HANDLE) -> Option<Information> {
    let (mut q, mut i, mut got, wait) = (Query::default(), Information::default(), 0u32, 0u32);
    // SAFETY: plain structures with their sizes, on an open battery.
    unsafe {
        DeviceIoControl(h, QUERY_TAG, Some((&raw const wait).cast::<c_void>()), 4, Some((&raw mut q.tag).cast()), 4, Some(&mut got), None).ok()?;
        if q.tag == 0 {
            return None;
        }
        DeviceIoControl(h, QUERY_INFORMATION, Some((&raw const q).cast()), size_of::<Query>() as u32, Some((&raw mut i).cast()), size_of::<Information>() as u32, Some(&mut got), None).ok()?;
    }
    Some(i)
}
