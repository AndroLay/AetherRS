//! The calendar in the panel: the notifications, the month, the events of a day and the focus timer.
//! `README.md` in this folder says what it owns and how a click travels through it.

mod effects;
mod notifications;
mod state;
mod update;
mod view;

use std::cell::RefCell;

use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

use crate::features::panel_area::{self, Ask};
use crate::shell::core_c1::{sf, w12_invalidate};
use crate::shell::state::PAN;
use crate::sync::SyncCell;

pub use state::{ID_NEXT, ID_PREV, ID_TODAY};
pub use view::{draw, is_today, measure};

static CALENDAR: SyncCell<RefCell<state::State>> = SyncCell::new(RefCell::new(state::State::new()));

/// Read or change the state. `f` calls nothing in Windows and nothing of another feature: a message that arrives
/// meanwhile would find the state still in use, and the shell would crash.
fn with<R>(f: impl FnOnce(&mut state::State) -> R) -> R {
    f(&mut CALENDAR.borrow_mut())
}

/// Shows today: when the calendar opens, and when the date or the clock changed.
pub fn show_today() {
    let t = unsafe { GetLocalTime() };
    with(|s| s.show_day(t.wYear as i32, t.wMonth as i32, t.wDay as i32));
}

/// The calendar closes. The next time it starts afresh.
pub fn reset() {
    with(|s| *s = state::State::new());
}

pub fn wheel(delta: i32) {
    let line = sf(48.0);
    with(|s| s.wheel(delta, line));
}

pub fn activate(id: i32) {
    if id == ID_TODAY {
        show_today();
        return redraw();
    }
    let (now, double_ms) = unsafe { (GetTickCount64(), GetDoubleClickTime().max(350) as u64) };
    let (effect, after) = with(|s| s.click(id, now, double_ms));
    let done = effect.is_none_or(effects::run);
    match after {
        update::After::Resize => panel_area::ask(Ask::Resize),
        update::After::Draw => redraw(),
        update::After::Nothing if !done => redraw(),
        update::After::Nothing => {}
    }
}

fn redraw() {
    let pan = PAN.get();
    if !pan.0.is_null() {
        w12_invalidate(pan, None, false);
    }
}
