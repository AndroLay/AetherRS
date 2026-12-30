//! A time limit for calls into another process, such as the viewer of a document. Without it a viewer that hangs would
//! hold up the File Explorer window for as long as it hangs.

use std::sync::{Condvar, Mutex, Once};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{CoCancelCall, CoDisableCallCancellation, CoEnableCallCancellation, CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::GetCurrentThreadId;

struct Call {
    thread: u32,
    until: Instant,
    number: u64,
}

struct Calls {
    now: Vec<Call>,
    count: u64,
}

static CALLS: (Mutex<Calls>, Condvar) = (Mutex::new(Calls { now: Vec::new(), count: 0 }), Condvar::new());

/// Runs `work`. After `most` every call to another process in it ends with an error, one after the other, so `work` has
/// to stop at the first one. While such a call waits, messages arrive, and `limited` may be used again.
pub(crate) fn limited<R>(most: Duration, work: impl FnOnce() -> R) -> R {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        let _ = std::thread::Builder::new().name("patience".into()).stack_size(64 * 1024).spawn(watch);
    });
    // SAFETY: belongs to CoDisableCallCancellation below, on the same thread.
    let allowed = unsafe { CoEnableCallCancellation(None) }.is_ok();
    let number = {
        let mut c = CALLS.0.lock().unwrap_or_else(|e| e.into_inner());
        c.count += 1;
        let number = c.count;
        // SAFETY: no preconditions.
        c.now.push(Call { thread: unsafe { GetCurrentThreadId() }, until: Instant::now() + most, number });
        number
    };
    CALLS.1.notify_one();
    let r = work();
    CALLS.0.lock().unwrap_or_else(|e| e.into_inner()).now.retain(|c| c.number != number);
    if allowed {
        // SAFETY: see above.
        let _ = unsafe { CoDisableCallCancellation(None) };
    }
    r
}

/// Sleeps without waking up while there is no call.
fn watch() {
    // SAFETY: this thread lives as long as the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut c = CALLS.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let now = Instant::now();
        for call in c.now.iter_mut().filter(|c| c.until <= now) {
            // The lock is held, so the call that is ended is really one of `limited`.
            // SAFETY: a thread that waits for nothing only makes this fail.
            if unsafe { CoCancelCall(call.thread, 0) }.is_ok() {
                crate::log::log("files: a viewer in another process took too long; the call was ended");
            }
            call.until = now + Duration::from_millis(300);
        }
        let next = c.now.iter().map(|c| c.until).min();
        c = match next {
            Some(t) => CALLS.1.wait_timeout(c, t.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
            None => CALLS.1.wait(c).unwrap_or_else(|e| e.into_inner()),
        };
    }
}
