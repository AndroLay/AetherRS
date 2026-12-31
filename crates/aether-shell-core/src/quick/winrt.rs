//! Waiting for an answer of WinRT, and work that must not hold up a window.

use std::time::{Duration, Instant};

use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::Interface;

fn async_status<T: Interface>(op: &T) -> i32 {
    use std::ffi::c_void;
    use windows::core::{IUnknown, GUID, HRESULT};
    type QueryFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    type StatusFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
    const IID_IASYNCINFO: GUID = GUID::from_u128(0x00000036_0000_0000_c000_000000000046);
    let mut info: *mut c_void = std::ptr::null_mut();
    // SAFETY: places in the function tables of IUnknown and IAsyncInfo, which never change.
    unsafe {
        let vtbl = *(op.as_raw() as *const *const *const c_void);
        let query: QueryFn = std::mem::transmute(*vtbl.add(0));
        if query(op.as_raw(), &IID_IASYNCINFO, &mut info).is_err() || info.is_null() {
            return 3;
        }
        let info = IUnknown::from_raw(info);
        let ivtbl = *(info.as_raw() as *const *const *const c_void);
        let get_status: StatusFn = std::mem::transmute(*ivtbl.add(7));
        let mut status: i32 = 3;
        let _ = get_status(info.as_raw(), &mut status);
        status
    }
}

/// Windows' newer interfaces need this once per thread.
pub(crate) struct Ready;

impl Ready {
    pub(crate) fn new() -> Option<Self> {
        // SAFETY: balanced by `drop` on the same thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok().then_some(Self)
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe { RoUninitialize() };
    }
}

pub(crate) fn wait<T: Interface>(op: &T, most: Duration) -> bool {
    let from = Instant::now();
    loop {
        match async_status(op) {
            1 => return true,
            s if s >= 2 => return false,
            _ if from.elapsed() > most => return false,
            _ => std::thread::sleep(Duration::from_millis(15)),
        }
    }
}

pub(crate) fn beside(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    aether_core::background::aside(name, work)
}
