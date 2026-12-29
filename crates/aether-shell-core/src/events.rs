//! Synchronous deterministic non-blocking `AetherEvent` dispatcher (v3.1 contract).
//!
//! - Modules register `(name, is_active_fn, on_event_fn)` once at startup.
//! - Inactive modules (`!(is_active_fn)()`) are NEVER invoked.
//! - Nested/re-entrant `dispatch()` calls (e.g., from a Win32 `WndProc` side-effect) are queued on
//!   a thread-local FIFO buffer and drained deterministically in order after the current event
//!   finishes, preventing borrow-reentrancy panics.
//! - Handlers MUST NOT perform blocking disk/network I/O on the UI thread.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Mutex;

pub use aether_schema::events::AetherEvent;

#[derive(Clone, Copy)]
struct Subscriber {
    name: &'static str,
    active: fn() -> bool,
    handler: fn(&AetherEvent),
}

static SUBSCRIBERS: Mutex<Vec<Subscriber>> = Mutex::new(Vec::new());

thread_local! {
    static DISPATCHING: Cell<bool> = const { Cell::new(false) };
    static PENDING: RefCell<VecDeque<AetherEvent>> = const { RefCell::new(VecDeque::new()) };
}

/// Register a deterministic subscriber. Duplicate registrations with the same `name` replace the
/// existing entry so startup re-init stays idempotent.
pub fn register(name: &'static str, active: fn() -> bool, handler: fn(&AetherEvent)) {
    let mut g = SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = g.iter_mut().find(|s| s.name == name) {
        slot.active = active;
        slot.handler = handler;
    } else {
        g.push(Subscriber { name, active, handler });
    }
}

/// Dispatch `event` synchronously to every currently active subscriber.
/// Re-entrant calls on the same thread enqueue safely and drain in FIFO order.
pub fn dispatch(event: AetherEvent) {
    let already_in = DISPATCHING.with(|d| {
        if d.get() {
            true
        } else {
            d.set(true);
            false
        }
    });
    if already_in {
        PENDING.with(|q| {
            let mut q = q.borrow_mut();
            if q.len() < 64 {
                q.push_back(event);
            }
        });
        return;
    }

    dispatch_one(&event);
    loop {
        let next = PENDING.with(|q| q.borrow_mut().pop_front());
        match next {
            Some(ev) => dispatch_one(&ev),
            None => break,
        }
    }
    DISPATCHING.with(|d| d.set(false));
}

fn dispatch_one(event: &AetherEvent) {
    // Snapshot subscriber list before calling handlers so handlers can safely register or remain lock-free.
    let subs: Vec<Subscriber> = SUBSCRIBERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    for s in subs {
        if (s.active)() {
            (s.handler)(event);
        }
    }
}
