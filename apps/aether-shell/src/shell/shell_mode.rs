//! AetherRS as the shell of Windows: starts the desktop and what Explorer would otherwise do, and ends it again.

use super::prelude::*;
use crate::features::desktop::{icons, minimized, window};
use crate::features::{crash_watch, wallpaper, windows_compat};

/// `ShellModeStart()`: the "Progman" window becomes the shell, then tasks and shortcuts start.
/// Called once from core_c4b (`shell_mode` at startup).
pub fn start() {
    wallpaper::host::use_desktop(window::desk_move_to_live_worker, window::desk_move_to);
    // A previous UWP host session that did not finish (crash, deploy) left Explorer's taskbar settings changed.
    windows_compat::store_host::recover();
    let desk = window::desk_create(true);
    DESK.set(desk);
    window::desk_make_shell(desk);
    // Catch any bare UWP splash frame left exposed after Explorer released the shell window.
    crate::uwp_cleanup::sweep_bare_uwp_splash_frames();
    minimized::arrange_hide_minimized();
    // Explorer runs Windows' background slideshow; without it AetherRS runs it for its own desktop.
    wallpaper::slideshow::slideshow_start();
    crate::features::dock::room::shell_work_area(true);
    // Desktop icons after the work area is set: the layout uses SPI_GETWORKAREA (desktop/icons.rs).
    icons::desk_icons_reload();
    crate::features::switcher::window::tasks_start();
    hotkeys_start(); // Win shortcuts that Explorer normally handles, also while an admin window has focus
    // SAFETY: GetShellWindow has no parameters.
    if unsafe { GetShellWindow() } != desk {
        // Without this line a SetShellWindow failure is invisible from outside.
        log("shell: GetShellWindow is not the AetherRS desktop window (SetShellWindow failed)");
        // Another shell window is still there, for example the one of the AetherRS that has just been replaced.
        windows_compat::store_host::claim_shell_window_later();
    } else {
        windows_compat::desktop::publish(desk);
        if ini_int("shell", "uwphost", 1) != 0 {
            windows_compat::immersive::publish();
        }
    }
    windows_compat::store_watch::start();
    crash_watch::start();
}

/// The reverse of [`start`]. Called from core_c4b on exit.
pub fn stop() {
    minimized::restore_minimized_metrics();
    wallpaper::host::wallapps_leave_live(); // the desktop goes back to the shell window, destroyed below
    windows_compat::store_host::on_exit();
    windows_compat::desktop::withdraw();
    windows_compat::immersive::withdraw();
    hotkeys_stop();
    crate::features::switcher::window::tasks_stop();
    icons::desk_icons_clear();
    let desk = DESK.get();
    if !desk.0.is_null() {
        // SAFETY: desk is our own window.
        let _ = unsafe { DestroyWindow(desk) };
        DESK.set(HWND::default());
    }
}
