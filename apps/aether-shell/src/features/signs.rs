//! Signs for what a key has just switched: Caps Lock, Num Lock and Scroll Lock, the touchpad, and airplane mode. Explorer
//! shows those of the last two; without it nobody would. Everything comes from an event, nothing is looked up again and
//! again.

use aether_core::reg_watch::Watch;
use aether_shell_core::quick::switches::{airplane_mode, touchpad_on, AIRPLANE_KEY, TOUCHPAD_KEY};
use aether_shell_rt::prefs::ini_int;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

/// To the message window: `wp` is a lock key (its place in `LOCKS` * 2, + 1 when it goes on) or one of the two below.
pub(crate) const WM_SIGN: u32 = WM_APP + 0x71;
const AIRPLANE: usize = 16;
const TOUCHPAD: usize = 17;

const LOCKS: [VIRTUAL_KEY; 3] = [VK_CAPITAL, VK_NUMLOCK, VK_SCROLL];
const KEYBOARD: u16 = 0xE765;
const PLANE: u16 = 0xE709;
const PAD: u16 = 0xEFA5;

#[derive(Default)]
struct State {
    airplane: Option<Watch>,
    touchpad: Option<Watch>,
    /// As it was last seen: Windows also writes to the key when the value stays the same.
    was_airplane: bool,
    was_touchpad: bool,
}

thread_local! {
    /// Of the keyboard hook's thread: lock keys that are held down, a bit each. Holding one repeats it.
    static HELD: Cell<u8> = const { Cell::new(0) };
    static STATE: RefCell<State> = const { RefCell::new(State { airplane: None, touchpad: None, was_airplane: false, was_touchpad: true }) };
}

/// Every key passes here, on the thread of the keyboard hook. The key itself goes on at once.
pub fn key(vk: u32, down: bool) {
    let Some(i) = LOCKS.iter().position(|k| u32::from(k.0) == vk) else { return };
    let held = HELD.get();
    HELD.set(if down { held | 1 << i } else { held & !(1 << i) });
    if !down || held & 1 << i != 0 || MSG.get().0.is_null() {
        return;
    }
    // SAFETY: GetKeyState takes any key; the message has no pointers.
    unsafe {
        let goes_on = GetKeyState(vk as i32) & 1 == 0;
        let _ = PostMessageW(Some(MSG.get()), WM_SIGN, WPARAM(i * 2 + usize::from(goes_on)), LPARAM(0));
    }
}

/// Listens to airplane mode and the touchpad, when AetherRS is the shell. A PC without one of them has no key for it.
pub fn start() {
    let state = State {
        airplane: Watch::new(HKEY_LOCAL_MACHINE, AIRPLANE_KEY, MSG.get(), WM_SIGN, AIRPLANE),
        touchpad: Watch::new(HKEY_CURRENT_USER, TOUCHPAD_KEY, MSG.get(), WM_SIGN, TOUCHPAD),
        was_airplane: airplane_mode() == Some(true),
        was_touchpad: touchpad_on(),
    };
    if state.was_airplane {
        super::quick_settings::airplane_changed(true);
    }
    STATE.set(state);
}

pub fn stop() {
    drop(STATE.take());
}

/// `WM_SIGN` on the main thread.
pub fn arrived(what: usize) {
    match what {
        AIRPLANE => {
            let on = airplane_mode() == Some(true);
            let changed = STATE.with_borrow_mut(|s| {
                s.airplane.as_ref().is_some_and(Watch::arm) && std::mem::replace(&mut s.was_airplane, on) != on
            });
            if changed {
                super::quick_settings::airplane_changed(on);
                crate::shell::toast::hk_toast(if on { "Airplane mode: On" } else { "Airplane mode: Off" }, PLANE);
            }
        }
        TOUCHPAD => {
            let on = touchpad_on();
            let changed = STATE.with_borrow_mut(|s| {
                s.touchpad.as_ref().is_some_and(Watch::arm) && std::mem::replace(&mut s.was_touchpad, on) != on
            });
            if changed {
                crate::shell::toast::hk_toast(if on { "Touchpad on" } else { "Touchpad off" }, PAD);
            }
        }
        _ => {
            let (setting, normal) = if what / 2 == 0 { ("capslock_osd", 1) } else { ("numlock_osd", 0) };
            if ini_int("shell", setting, normal) == 0 {
                return;
            }
            let text = match what {
                0 => "Caps Lock off",
                1 => "Caps Lock on",
                2 => "Num Lock off",
                3 => "Num Lock on",
                4 => "Scroll Lock off",
                5 => "Scroll Lock on",
                _ => return,
            };
            crate::shell::popups::message(text, KEYBOARD, false, 1200);
        }
    }
}
