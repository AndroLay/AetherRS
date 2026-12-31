//! The brightness of a screen with a cable of its own, which keeps the level itself (DDC/CI). Every question takes the
//! screen about 50 ms, so all of this is for the thread of `brightness.rs`.

use std::ffi::c_void;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::PCSTR;
use aether_core::screens::Screen;
use aether_shell_rt::prelude::*;

/// One device of a screen, as Windows writes it: without gaps.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Device {
    handle: HANDLE,
    name: [u16; 128],
}

type Count = unsafe extern "system" fn(HMONITOR, *mut u32) -> i32;
type List = unsafe extern "system" fn(HMONITOR, u32, *mut Device) -> i32;
type Get = unsafe extern "system" fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;
type Set = unsafe extern "system" fn(HANDLE, u32) -> i32;
type Close = unsafe extern "system" fn(HANDLE) -> i32;

/// `dxva2.dll`, only there while the panel is open.
struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: our own reference; `Monitor` keeps it as long as it uses a function of it.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

impl Library {
    /// # Safety
    /// `F` is the type of the function with this name.
    unsafe fn find<F: Copy>(&self, name: PCSTR) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        // SAFETY: a loaded library and a name that ends with a zero; the caller vouches for the type.
        unsafe { GetProcAddress(self.0, name).map(|f| std::mem::transmute_copy::<_, F>(&f)) }
    }
}

pub(super) struct Monitor {
    device: HANDLE,
    get: Get,
    set: Set,
    close: Close,
    low: u32,
    high: u32,
    _library: Library,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: the handle is ours, and the library is still there.
        unsafe { (self.close)(self.device) };
    }
}

impl Monitor {
    /// `None` = this screen doesn't answer: many laptops' own, some adapters, or it is switched off in its menu.
    pub(super) fn open(screen: &Screen) -> Option<Self> {
        // SAFETY: a system library by its name, and functions with the types Windows documents. Sizes are passed as they are.
        unsafe {
            let library = Library(LoadLibraryExW(w!("dxva2.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            let count: Count = library.find(windows::core::s!("GetNumberOfPhysicalMonitorsFromHMONITOR"))?;
            let list: List = library.find(windows::core::s!("GetPhysicalMonitorsFromHMONITOR"))?;
            let get: Get = library.find(windows::core::s!("GetMonitorBrightness"))?;
            let set: Set = library.find(windows::core::s!("SetMonitorBrightness"))?;
            let close: Close = library.find(windows::core::s!("DestroyPhysicalMonitor"))?;
            let at = MonitorFromRect(&screen.monitor, MONITOR_DEFAULTTONULL);
            let mut n = 0u32;
            if count(at, &mut n) == 0 || !(1..=16).contains(&n) {
                return None;
            }
            let mut all = vec![Device { handle: HANDLE::default(), name: [0; 128] }; n as usize];
            if list(at, n, all.as_mut_ptr()) == 0 {
                return None;
            }
            // More than one is a screen that is shown twice. The first one stands for it.
            for other in &all[1..] {
                close(other.handle);
            }
            let mut it = Self { device: all[0].handle, get, set, close, low: 0, high: 100, _library: library };
            it.ask().map(|_| it)
        }
    }

    /// The level and its limits. Screens often miss the first question.
    fn ask(&mut self) -> Option<u32> {
        for _ in 0..3 {
            let (mut low, mut now, mut high) = (0, 0, 0);
            // SAFETY: our handle, and three numbers of our own.
            if unsafe { (self.get)(self.device, &mut low, &mut now, &mut high) } != 0 && high > low {
                (self.low, self.high) = (low, high);
                return Some(now.clamp(low, high));
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        None
    }

    /// 0..100; -1 = no answer.
    pub(super) fn level(&mut self) -> i32 {
        self.ask().map_or(-1, |now| percent(now, self.low, self.high))
    }

    pub(super) fn set(&self, percent: i32) -> bool {
        // SAFETY: our handle, and a level between the limits the screen gave.
        unsafe { (self.set)(self.device, level(percent, self.low, self.high)) != 0 }
    }
}

fn percent(now: u32, low: u32, high: u32) -> i32 {
    ((now - low) as f32 * 100.0 / (high - low) as f32).round() as i32
}

fn level(percent: i32, low: u32, high: u32) -> u32 {
    low + (percent.clamp(0, 100) as f32 * (high - low) as f32 / 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_keep_to_the_limits_of_the_screen() {
        assert_eq!(size_of::<Device>(), size_of::<HANDLE>() + 256);
        for (low, high) in [(0, 100), (0, 255), (10, 90)] {
            assert_eq!((level(-5, low, high), level(100, low, high)), (low, high));
            assert_eq!((percent(low, low, high), percent(high, low, high)), (0, 100));
        }
        for p in 0..=100 {
            assert_eq!(percent(level(p, 0, 255), 0, 255), p);
        }
    }
}
