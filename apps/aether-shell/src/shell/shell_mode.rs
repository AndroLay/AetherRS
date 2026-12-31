//! AetherRS as the shell of Windows: starts the desktop and what Explorer would otherwise do, and ends it again.

use aether_shell_rt::prefs::{NOTCH_HUD, ini_int};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK, SHELL_MODE};
use crate::features::{crash_watch, wallpaper, windows_compat};
use crate::features::desktop::{icons, minimized, window};

/// `ShellModeStart()`: the "Progman" window becomes the shell, then tasks and shortcuts start.
/// Called once from `run` (`--shell`).
pub fn start() {
    wallpaper::host::use_desktop(window::desk_move_to_live_worker, window::desk_move_to);
    // A previous UWP host session that did not finish (crash, deploy) left Explorer's taskbar settings changed.
    windows_compat::store_host::recover();
    let desk = window::desk_create(true);
    DESK.set(desk);
    window::desk_make_shell(desk);
    // Catch any bare UWP splash frame left exposed after Explorer released the shell window.
    aether_shell_core::takeover::uwp_cleanup::sweep_bare_uwp_splash_frames();
    minimized::arrange_hide_minimized();
    // Explorer runs Windows' background slideshow; without it AetherRS runs it for its own desktop.
    wallpaper::slideshow::slideshow_start();
    crate::features::dock::room::shell_work_area(true);
    // Desktop icons after the work area is set: the layout uses SPI_GETWORKAREA (desktop/icons.rs).
    icons::desk_icons_reload();
    crate::features::switcher::window::tasks_start();
    crate::features::hotkeys::hotkeys_start(); // Win shortcuts that Explorer normally handles, also while an admin window has focus
    crate::features::signs::start();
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

/// The reverse of [`start`]. Called from `run` on exit.
pub fn stop() {
    minimized::restore_minimized_metrics();
    wallpaper::host::wallapps_leave_live(); // the desktop goes back to the shell window, destroyed below
    windows_compat::store_host::on_exit();
    windows_compat::desktop::withdraw();
    windows_compat::immersive::withdraw();
    crate::features::hotkeys::hotkeys_stop();
    crate::features::switcher::window::tasks_stop();
    icons::desk_icons_clear();
    let desk = DESK.get();
    if !desk.0.is_null() {
        // SAFETY: desk is our own window.
        let _ = unsafe { DestroyWindow(desk) };
        DESK.set(HWND::default());
    }
}

/// `WM_W12_TAKEOVER`: from running beside Explorer to being the desktop, without closing the taskbar.
pub(super) fn takeover_step(step: usize) -> isize {
    if SHELL_MODE.get() {
        return 0;
    }
    match step {
        1 => {
            crate::features::desktop::layer::cover_begin();
            crate::features::explorer_bar::give_auto_hide_back(crate::features::explorer_bar::tray_wnd());
        }
        2 => {
            // SAFETY: a plain question to Windows. While Explorer's desktop is there, this must not begin.
            if unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null()) {
                log("takeover: Explorer's desktop is still there; staying beside it");
                return 0;
            }
            crate::features::dock::room::forget_explorer_taskbar();
            SHELL_MODE.set(true);
            NOTCH_HUD.set(true);
            super::shell_mode::start();
            super::keyboard_hook::kb_hook_start();
            crate::features::dock::room::app_bar_register();
            crate::features::dock::programs::refresh_windows();
            crate::features::dock::place::relayout();
            aether_core::background::aside("handlers", || aether_shell_core::takeover::handlers::sync(true));
            log("takeover: AetherRS is the desktop now, the taskbar stayed open");
        }
        3 => {
            crate::features::desktop::layer::cover_end();
            crate::features::explorer_bar::hide_native_taskbar();
            crate::features::dock::room::app_bar_register();
        }
        _ => return 0,
    }
    1
}

/// `--shell` (`wanted`) while Explorer is gone: AetherRS is the shell.
pub(super) fn free_to_start(wanted: bool) -> bool {
    // --shell: wait up to 2.5 s for an exiting Explorer's `Progman` to disappear before falling back
    // to non-shell mode (prevents the race where Explorer exits 100 ms later, leaving the desktop
    // without either Explorer or AetherRS shell mode / Alt+Tab / Win+D).
    let mut progman_absent =
        unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.map_or(true, |h| h.0.is_null());
    if wanted && !progman_absent {
        for attempt in 1..=50 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            progman_absent = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }
                .map_or(true, |h| h.0.is_null());
            if progman_absent {
                log(&format!(
                    "--shell: Progman (Explorer) exited after {} ms; entering shell mode",
                    attempt * 50
                ));
                break;
            }
        }
    }
    if wanted && !progman_absent {
        // Tells boot.log why shell mode is not active.
        log("--shell ignored: Progman (Explorer) is still running after 2500 ms; running without shell mode");
    }
    wanted && progman_absent
}
