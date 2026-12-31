//! After a crash: how the taskbar stood goes into the line of `crash.log`, and the tray and the Windows taskbar go back to
//! the user.

use std::fmt::Write;

use aether_core::crash::{also, Also};
use aether_shell_rt::bar::NITEMS;
use aether_shell_rt::media::MEDIA;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;

/// -1 = that part was being changed at this moment.
fn note(line: &mut dyn Write) {
    let apps: i64 = APPS.try_borrow().map_or(-1, |a| a.len() as i64);
    let media: i64 = MEDIA.try_borrow().map_or(-1, |m| i64::from(m.has));
    let _ = write!(line, " napps={apps} nitems={} media={media}", NITEMS.get());
}

/// Gives the tray and the taskbars of Windows back.
unsafe fn crash_recover() {
    crate::features::tray::close_host();
    let tray = crate::features::explorer_bar::tray_wnd();
    if !tray.0.is_null() {
        let _ = EnableWindow(tray, true);
        let _ = ShowWindowAsync(tray, SW_SHOWNA);
    }
    let mut after: Option<HWND> = None;
    while let Ok(s) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
        if s.0.is_null() {
            break;
        }
        let _ = EnableWindow(s, true);
        let _ = ShowWindowAsync(s, SW_SHOWNA);
        after = Some(s);
    }
}

/// From now on the user gets the tray back after a crash. `main` has already said that crashes are written down.
pub(super) fn watch() {
    // SAFETY: it only asks for windows and shows them; it is called once, when the shell ends.
    also(Also { note, after: || unsafe { crash_recover() } });
}
