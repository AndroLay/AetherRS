//! Notices that Windows' own wallpaper settings changed (`HKCU\Control Panel\Desktop`).

use aether_core::reg_watch::Watch;
use aether_shell_rt::ids::WM_W12_WALLCHG;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

pub fn wall_watch_stop() {
    drop(WATCH.take());
}

/// Asks for one message about it (`WM_W12_WALLCHG`).
pub fn wall_watch_arm() {
    let listening = WATCH.with_borrow(|w| w.as_ref().is_some_and(Watch::arm));
    if !listening {
        WATCH.set(Watch::new(HKEY_CURRENT_USER, "Control Panel\\Desktop", MSG.get(), WM_W12_WALLCHG, 0));
    }
}
