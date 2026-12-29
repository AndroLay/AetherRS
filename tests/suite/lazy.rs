//! Tests of `w12_lazy!` and `w12_lazy_void!`. They only read this process's PID and the thread's last error.

use std::cell::Cell;

use windows::Win32::Foundation::{GetLastError, HMODULE};
use windows::Win32::System::Threading::GetCurrentProcessId;

use aether_rs::sync::SyncCell;
use aether_rs::{w12_lazy, w12_lazy_void};

// One DLL slot per wrapper.
static G_HK32: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
static G_HMISSING: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
static G_HK32MISS: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
static G_HK32VOID: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));

w12_lazy!(G_HK32, "kernel32.dll", "GetCurrentProcessId", fn get_current_process_id_l() -> u32, 0);
w12_lazy!(G_HMISSING, "w12_no_such_xyz.dll", "W12MissingDllFn", fn w12_missing_dll_fn_l() -> u32, 77);
w12_lazy!(G_HK32MISS, "kernel32.dll", "W12NoSuchExport", fn w12_no_such_export_l() -> u32, 99);
w12_lazy_void!(G_HK32VOID, "kernel32.dll", "SetLastError", fn set_last_error_l(code: u32));

#[test]
fn lazy_functions_work() {
    let mut failed = 0u32;
    macro_rules! check {
        ($c:expr) => {
            if !($c) {
                eprintln!("FAIL line {}: {}", line!(), stringify!($c));
                failed += 1;
            }
        };
    }

    // not loaded before the first call
    check!(G_HK32.get().0.is_null());
    // the first call loads the DLL
    check!(unsafe { get_current_process_id_l() } == unsafe { GetCurrentProcessId() });
    check!(!G_HK32.get().0.is_null());
    // the second call uses the pointer it has
    check!(unsafe { get_current_process_id_l() } == unsafe { GetCurrentProcessId() });

    // no such DLL: the failure value
    check!(unsafe { w12_missing_dll_fn_l() } == 77);
    check!(G_HMISSING.get().0.is_null());
    // no such function: the failure value
    check!(unsafe { w12_no_such_export_l() } == 99);
    check!(!G_HK32MISS.get().0.is_null()); // its DLL is loaded anyway

    // the void variant passes its argument on
    unsafe { set_last_error_l(1234) };
    check!(unsafe { GetLastError() }.0 == 1234);

    assert_eq!(failed, 0, "{failed} failed");
}
