//! The tray: the icons that programs keep in the notification area, and the small window that shows them.
//! `README.md` in this folder says what it owns and how a message travels through it.

mod effects;
mod flyout;
mod host;
mod kept;
mod state;
mod update;
mod view;

use std::cell::RefCell;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{CS_DBLCLKS, WNDCLASS_STYLES};
use windows::core::w;
use aether_shell_rt::win::reg_class;
use crate::sync::SyncCell;

pub use effects::{check, close_flyout, menu_active, slide_step, toggle};
pub use flyout::create as create_flyout;
pub use host::{close as close_host, create as create_host};

static TRAY: SyncCell<RefCell<state::Tray>> = SyncCell::new(RefCell::new(state::Tray::new()));

/// Read or change the tray's state. `f` calls nothing in Windows that can send a message: this window would answer
/// it while the state is still in use, and the shell would crash.
fn with<R>(f: impl FnOnce(&mut state::Tray) -> R) -> R {
    f(&mut TRAY.borrow_mut())
}

pub fn register_classes() {
    reg_class(w!("AetherRSShellFlyout"), Some(flyout::proc), CS_DBLCLKS, true);
    reg_class(w!("Shell_TrayWnd"), Some(host::proc), WNDCLASS_STYLES(0), true);
}

pub fn flyout_open() -> bool {
    with(|t| t.flyout.open)
}

/// Every program is about to register its icons again, so none is missing any more.
pub fn icons_asked_again() {
    // SAFETY: a plain question.
    let now = unsafe { GetTickCount64() };
    with(|t| (t.lost, t.asked) = (false, now));
}

/// The shell ends: the icons and their pictures go. The windows are closed by then.
pub fn forget_icons() {
    effects::keep_icons();
    let gone = with(|t| {
        t.flyout.open = false;
        t.sweep(|_| false)
    });
    effects::run(gone);
}
