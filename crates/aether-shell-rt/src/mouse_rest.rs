//! Checks of the pointer rest while nobody moves it.
//!
//! A check every tenth of a second finds nothing new under a pointer that lies still, and keeps the processor from
//! sleeping. So the checks stop after a while, and Windows says when the mouse moves again: `WM_INPUT` at the message
//! window. It is only asked for while something rests, so movements cost nothing.

use std::sync::atomic::{AtomicU8, Ordering};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices};
use crate::win::MSG;

/// Who rests, one bit each: Windows has one registration for the whole program.
static RESTING: AtomicU8 = AtomicU8::new(0);
pub const SNAP: u8 = 1;
pub const NOTCH: u8 = 2;

/// `who` rests now, or checks by itself again. False when Windows will not tell, so that the checks go on.
pub fn rest(who: u8, on: bool) -> bool {
    let before = RESTING.load(Ordering::Relaxed);
    let after = if on { before | who } else { before & !who };
    if (before == 0) != (after == 0) && !ask(after != 0) {
        return false;
    }
    RESTING.store(after, Ordering::Relaxed);
    true
}

fn ask(on: bool) -> bool {
    let mouse = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { MSG.get() } else { HWND::default() },
    };
    // SAFETY: one complete structure; the window is ours.
    unsafe { RegisterRawInputDevices(&[mouse], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}
