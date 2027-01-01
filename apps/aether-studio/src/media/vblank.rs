//! Waits for the screen without holding up the window.
//!
//! `WaitForVBlank` can take very long while the screen changes its mode, sleeps, or a full-screen game comes up. So
//! a small thread of its own waits, and the window only listens to an event, next to its messages.

use std::cell::{Cell, RefCell};
use std::sync::mpsc::{channel, Sender};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Dxgi::IDXGIOutput;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT};

/// Longest wait for one picture of the screen; after that the video is asked again anyway.
const LONGEST_MS: u32 = 20;

struct Ask(IDXGIOutput);
// SAFETY: DXGI objects may be used from any thread, and this one is handed over, never shared.
unsafe impl Send for Ask {}

struct Event(HANDLE);
// SAFETY: an event handle belongs to the process, not to a thread.
unsafe impl Send for Event {}
// SAFETY: as above; setting and waiting are atomic.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: made by `Waiter::new` and closed once, by the last owner.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Waiter {
    ask: Sender<Ask>,
    event: std::sync::Arc<Event>,
    /// The thread hasn't answered the last question yet.
    asked: Cell<bool>,
}

impl Waiter {
    fn new() -> Option<Waiter> {
        // SAFETY: an unnamed event that resets itself.
        let event = std::sync::Arc::new(Event(unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.ok()?));
        let (ask, asked) = channel::<Ask>();
        let done = event.clone();
        std::thread::Builder::new()
            .name("vblank".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                while let Ok(Ask(screen)) = asked.recv() {
                    // SAFETY: the output was handed over and the event lives as long as this thread.
                    unsafe {
                        // A screen that can't be asked answers at once; don't turn that into a busy loop.
                        if screen.WaitForVBlank().is_err() {
                            std::thread::sleep(std::time::Duration::from_millis(8));
                        }
                        let _ = SetEvent(done.0);
                    }
                }
            })
            .ok()?;
        Some(Waiter { ask, event, asked: Cell::new(false) })
    }
}

thread_local! {
    static WAITER: RefCell<Option<Waiter>> = const { RefCell::new(None) };
}

/// Wait for the next picture of `screen`, for a message, or for `LONGEST_MS`, whatever comes first.
pub fn wait(screen: Option<IDXGIOutput>) {
    let event = WAITER.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_none() {
            *w = Waiter::new();
        }
        let w = w.as_ref()?;
        if !w.asked.get() {
            w.asked.set(w.ask.send(Ask(screen?)).is_ok());
        }
        Some(w.event.clone())
    });
    let handles: Vec<HANDLE> = event.iter().map(|e| e.0).collect();
    // SAFETY: the event is kept alive by `event` during the wait.
    let hit = unsafe { MsgWaitForMultipleObjectsEx(Some(&handles), LONGEST_MS, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    if !handles.is_empty() && hit == WAIT_OBJECT_0 {
        WAITER.with(|w| {
            if let Some(w) = w.borrow().as_ref() {
                w.asked.set(false);
            }
        });
    }
}
