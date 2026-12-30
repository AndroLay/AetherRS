//! Threads beside the one that draws.
//!
//! [`aside`] is for work that ends by itself. [`Background`] is for work that goes on until its feature is switched off:
//! whoever keeps it owns the thread, and dropping it asks the thread to end. Both go on without the thread when Windows
//! cannot give one, where `std::thread::spawn` would end the program.

use std::sync::Arc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

use crate::log::log;

/// Does `work` on a thread of its own. `false`: there is no thread, and `work` will not be done.
pub fn aside(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    spawn(name, None, Box::new(work))
}

/// Not generic, so the code that starts a thread is in the program once and not once per kind of work.
fn spawn(name: &str, stack: Option<usize>, work: Box<dyn FnOnce() + Send>) -> bool {
    let mut b = std::thread::Builder::new().name(name.into());
    if let Some(bytes) = stack {
        b = b.stack_size(bytes);
    }
    let started = b.spawn(work).is_ok();
    if !started {
        log(&format!("thread {name} could not be started"));
    }
    started
}

struct Event(HANDLE);

// SAFETY: an event may be set and waited for on any thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: created in `Background::start`; the last one who had it is gone.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// What the thread sees of its owner.
#[derive(Clone)]
pub struct Stop(Arc<Event>);

impl Stop {
    /// The owner is gone: publish nothing more and end.
    pub fn asked(&self) -> bool {
        self.wait(0)
    }

    /// Sleeps for `ms`, or shorter when the owner goes. `true`: it is gone.
    pub fn wait(&self, ms: u32) -> bool {
        // SAFETY: the event is open as long as `self`.
        unsafe { WaitForSingleObject(self.handle(), ms) == WAIT_OBJECT_0 }
    }

    /// Signaled when the owner goes, for waiting together with something else. Valid as long as `self`.
    pub fn handle(&self) -> HANDLE {
        self.0 .0
    }
}

/// A thread that runs until this is dropped. Dropping does not wait for its end.
pub struct Background(Stop);

impl Background {
    /// `work` has to look at the [`Stop`] wherever it waits, and before it publishes something.
    pub fn start(name: &str, stack: usize, work: impl FnOnce(Stop) + Send + 'static) -> Option<Self> {
        // SAFETY: an event without a name that stays signaled.
        let stop = Stop(Arc::new(Event(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?)));
        let seen = stop.clone();
        spawn(name, Some(stack), Box::new(move || work(seen))).then_some(Self(stop))
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        // SAFETY: the event is open as long as `self`.
        let _ = unsafe { SetEvent(self.0.handle()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn dropping_the_owner_ends_the_thread() {
        let (tell, told) = channel();
        let owner = Background::start("test", 64 * 1024, move |stop| {
            let before = stop.asked();
            stop.wait(u32::MAX);
            let _ = tell.send((before, stop.asked()));
        });
        assert!(told.recv_timeout(Duration::from_millis(50)).is_err(), "it runs as long as it has an owner");
        drop(owner);
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok((false, true)));
    }

    #[test]
    fn a_new_owner_does_not_wake_an_old_thread_again() {
        let (tell, told) = channel();
        let start = |n: u32| {
            let tell = tell.clone();
            Background::start("test", 64 * 1024, move |stop| {
                stop.wait(u32::MAX);
                let _ = tell.send(n);
            })
        };
        let mut owner = start(1);
        assert!(owner.is_some());
        owner = start(2); // the first one goes here
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(1));
        assert!(told.recv_timeout(Duration::from_millis(50)).is_err());
        drop(owner);
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(2));
    }
}
