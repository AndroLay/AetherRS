//! Tells Windows' own tracing (ETW) what the program is doing, to find out why it wakes up or stutters. While nobody
//! records, an event costs one look at a flag. `scripts/trace-wakeups.ps1` records and counts them.
//!
//! Events never hold titles, file names or anything typed: a recording may be attached to a public issue.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use windows::core::{GUID, HSTRING};
use windows::Win32::System::Diagnostics::Etw::{
    EventRegister, EventWriteString, ENABLECALLBACK_ENABLED_STATE, EVENT_CONTROL_CODE_DISABLE_PROVIDER,
    EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_FILTER_DESCRIPTOR, REGHANDLE,
};

/// "AetherRS" for a recorder. The script names the same number.
pub const PROVIDER: GUID = GUID::from_u128(0x6f0c2a7e_52d1_4b3b_9c1e_a37e85d2f014);

static WHERE: AtomicU64 = AtomicU64::new(0);
static ON: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn switched(
    _source: *const GUID,
    state: ENABLECALLBACK_ENABLED_STATE,
    _level: u8,
    _any: u64,
    _all: u64,
    _filter: *const EVENT_FILTER_DESCRIPTOR,
    _context: *mut core::ffi::c_void,
) {
    if state == EVENT_CONTROL_CODE_ENABLE_PROVIDER {
        ON.store(true, Ordering::Relaxed);
    } else if state == EVENT_CONTROL_CODE_DISABLE_PROVIDER {
        ON.store(false, Ordering::Relaxed);
    }
}

/// Once, when the program starts. Windows takes it back when the program ends.
pub fn start() {
    let mut h = REGHANDLE::default();
    // SAFETY: the callback only sets a flag and lives as long as the program; h is an output parameter.
    if unsafe { EventRegister(&PROVIDER, Some(switched), None, &mut h) } == 0 {
        WHERE.store(h.0 as u64, Ordering::Relaxed);
    }
}

/// Is somebody recording?
#[inline]
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// `line` is only made while somebody records.
#[inline]
pub fn event(line: impl FnOnce() -> String) {
    if on() {
        write(&line());
    }
}

fn write(line: &str) {
    // SAFETY: the handle comes from `start`; with 0 the call fails and does nothing.
    unsafe { EventWriteString(REGHANDLE(WHERE.load(Ordering::Relaxed) as _), 4, 0, &HSTRING::from(line)) };
}

/// Run `work` and, while somebody records, tell what it was and how long it took.
#[inline]
pub fn timed<R>(what: impl FnOnce() -> String, work: impl FnOnce() -> R) -> R {
    if !on() {
        return work();
    }
    // Named first: the work may close the window that the name is taken from.
    let what = what();
    let began = Instant::now();
    let r = work();
    write(&format!("{what};us={}", began.elapsed().as_micros()));
    r
}
