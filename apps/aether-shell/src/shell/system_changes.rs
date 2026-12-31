//! Something about the PC changed: network, power, devices, screens, Windows' settings, or Explorer started again.

use aether_shell_rt::bar::{GLOW_DIRTY, PANEL_OPEN};
use aether_shell_rt::battery::{HAS_BAT, battery_update};
use aether_shell_rt::clock::clock_update;
use aether_shell_rt::network::{NET, NET_BOTH, net_update};
use aether_shell_rt::notch::{notch_invalidate, notch_power};
use aether_shell_rt::prefs::{THEME_PREF, ini_int, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{AB_REG, DESK_Z_DIRTY, SHELL_MODE, TRAY_PID, TRAY_WND, USB_COUNT, explorer_up};
use aether_shell_rt::theme::{MICA_FULLSCREEN_SNAPSHOT, load_accent_colors, load_theme, windows_uses_light};
use aether_shell_rt::ids::T_WGAREA;
use aether_shell_rt::win::{MSG, set_timer};
use super::hooks::arm_clock;
use super::start_key::invalidate_pan;
use super::timers::{away_changed, clock_refresh_now};

/// The network came or went.
pub(super) fn network() -> LRESULT {
    let was = NET.get();
    if net_update() {
        crate::features::net_watch::on_change(was);
        crate::features::rules::network();
        if (was == NET_BOTH) != (NET.get() == NET_BOTH) {
            crate::features::dock::place::relayout();
        } else {
            crate::features::dock::pills::invalidate_pills(true, false);
        }
        if PANEL_OPEN.get() >= 0 {
            invalidate_pan();
        }
    }
    return LRESULT(0);
}

/// Sleep, waking up, mains or battery, and the brightness.
pub(super) fn power(m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ev = wp.0 as u32;
    if let Some(away) = super::hooks::on_away(m, wp, lp) {
        away_changed(away);
    }
    if ev == PBT_APMRESUMEAUTOMATIC || ev == PBT_APMRESUMESUSPEND {
        crate::features::explorer_bar::hide_native_taskbar();
        clock_update();
        arm_clock();
        crate::features::dock::place::relayout();
        crate::features::dock::room::app_bar_set_pos_force();
        super::foreground::update_foreground(true);
        super::nightlight::reapply();
        super::notch::notch_ensure();
    } else if ev == PBT_APMPOWERSTATUSCHANGE {
        let had = HAS_BAT.get();
        if battery_update() {
            if had != HAS_BAT.get() {
                crate::features::dock::place::relayout();
            } else {
                crate::features::dock::pills::invalidate_pills(true, false);
            }
            crate::features::rules::look();
        }
    } else if ev == PBT_POWERSETTINGCHANGE {
        // the screen's brightness changed: show it in the notch
        notch_power(lp);
    }
    return LRESULT(1);
}

/// A USB volume, printer or other device arrived or left (sent to every top-level window).
pub(super) fn device(wp: WPARAM, lp: LPARAM) -> LRESULT {
    // a USB volume, printer, or device arrived or left (broadcast to top-level windows)
    let ev = wp.0 as u32;
    crate::features::printers::on_device_change(ev, lp);
    if ev != DBT_DEVICEARRIVAL && ev != DBT_DEVICEREMOVECOMPLETE {
        return LRESULT(1);
    }
    if lp.0 == 0 {
        return LRESULT(1);
    }
    // SAFETY: for DBT_DEVICEARRIVAL/REMOVECOMPLETE lp is a DEV_BROADCAST_HDR* from the system.
    let devtype = unsafe { (*(lp.0 as usize as *const DEV_BROADCAST_HDR)).dbch_devicetype };
    if devtype.0 != DBT_DEVTYP_VOLUME.0 {
        return LRESULT(1);
    }
    let had = USB_COUNT.get() > 0;
    crate::features::usb::refresh(ev == DBT_DEVICEARRIVAL);
    if !aether_shell_core::quick::switches::dnd_is_on() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static LAST_DEV_SND: AtomicU64 = AtomicU64::new(0);
        let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        if now.saturating_sub(LAST_DEV_SND.load(Ordering::Relaxed)) >= 4000 {
            LAST_DEV_SND.store(now, Ordering::Relaxed);
            let theme = ini_string("shell", "sounds", "windows", 16);
            let sv = ini_int("shell", "soundvol", 60).clamp(0, 100) as u32;
            aether_shell_core::media::tones::play_event(&theme, if ev == DBT_DEVICEARRIVAL { "in" } else { "out" }, sv);
        }
    }
    if had != (USB_COUNT.get() > 0) {
        crate::features::dock::place::relayout();
    } else {
        crate::features::dock::pills::invalidate_pills(true, false);
    }
    return LRESULT(1);
}

/// Another resolution or another screen.
pub(super) fn display() -> LRESULT {
    aether_core::screens::forget();
    if crate::features::dock::per_screen::follow() {
        super::settings_reload::settings_reload();
    }
    // A mode change can re-create the desktop stack; re-insert the widget pills above it.
    DESK_Z_DIRTY.set(true);
    crate::features::desktop::minimized::sweep_minimized_stubs();
    super::nightlight::reapply();
    crate::features::dock::place::relayout();
    crate::features::dock::room::app_bar_set_pos_force();
    if MICA_FULLSCREEN_SNAPSHOT.get() {
        crate::features::glass::mica_restore_wallpaper();
    } else {
        crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, false);
    }
    super::foreground::update_foreground(true);
    super::notch::notch_ensure();
    return LRESULT(0);
}

/// `WM_SETTINGCHANGE`: wallpaper, colors, clock format, environment, work area.
pub(super) fn setting(wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Re-assert ARW_HIDE and sweep any minimized stubs thrown to bottom-left after theme/SPI changes.
    crate::features::desktop::minimized::sweep_minimized_stubs();
    // Personalization doesn't always send SPI_SETDESKWALLPAPER
    let s = lparam_wstr(lp);
    if wp.0 == SPI_SETWORKAREA.0 as usize {
        // Not right now: this message can arrive in the middle of setting that area.
        set_timer(T_WGAREA, 100);
    }
    if wp.0 == SPI_SETWORKAREA.0 as usize && (!SHELL_MODE.get() || explorer_up()) {
        // Explorer commits AppBar work-area changes asynchronously; refit maximized & restored
        // windows right after Explorer broadcasts SPI_SETWORKAREA.
        let msg = MSG.get();
        if !msg.0.is_null() {
            unsafe { SetTimer(Some(msg), aether_shell_rt::ids::T_WA_REFIT as usize, 120, None) };
        }
    }
    if wp.0 == SPI_SETCURSORS.0 as usize {
        crate::features::look::icon_pack::pointers_again();
    }
    if s == "Environment" {
        crate::envs::refresh();
    }
    if s.eq_ignore_ascii_case("intl")
        || s.eq_ignore_ascii_case("TimeZoneInformation")
        || (wp.0 == 0 && s.is_empty())
    {
        clock_refresh_now();
    }
    if wp.0 == SPI_SETDESKWALLPAPER.0 as usize || s == "Control Panel\\Desktop" {
        DESK_Z_DIRTY.set(true); // new wallpaper window may sit above the widget pills
        crate::features::wallpaper::choice::picture_changed();
        crate::features::wallpaper::slideshow::slideshow_refresh(); // picture chosen or background type changed
        crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, true);
        load_accent_colors();
        GLOW_DIRTY.set(true);
        crate::features::dock::pills::invalidate_pills(true, true);
        if PANEL_OPEN.get() >= 0 {
            invalidate_pan();
        }
        notch_invalidate();
    }
    if s == "ImmersiveColorSet" {
        if THEME_PREF.get() == 0 {
            load_theme(); // the dark/light theme follows Windows
        } else {
            load_accent_colors(); // the accent still follows Windows when the theme is fixed
            // Transparency effects is announced the same way; load_theme above already reloads the glass.
            crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, false);
        }
        crate::features::quick_settings::note_dark(!windows_uses_light());
        colors_again();
    }
    if wp.0 == SPI_SETHIGHCONTRAST.0 as usize {
        return contrast_theme();
    }
    return LRESULT(0);
}

/// Draws everything in the new colors.
fn colors_again() {
    GLOW_DIRTY.set(true);
    crate::features::dock::pills::invalidate_pills(true, true);
    if PANEL_OPEN.get() >= 0 {
        invalidate_pan(); // an open panel kept its old colors until the mouse moved
    }
    notch_invalidate();
}

/// A contrast theme came, went, or has other colors. `WM_SYSCOLORCHANGE` also comes with every new accent color; then
/// there is nothing to do here.
pub(super) fn contrast_theme() -> LRESULT {
    if aether_shell_rt::contrast::changed() {
        load_theme();
        crate::features::dock::menus::menu_icons();
        crate::features::desktop::draw::desk_icons_dirty();
        colors_again();
    }
    LRESULT(0)
}

/// `TaskbarCreated`: Explorer started again, or it is our own broadcast.
pub(super) fn explorer_started() -> LRESULT {
    // explorer was started again
    let old = TRAY_WND.get();
    TRAY_WND.set(HWND(std::ptr::null_mut()));
    if !old.0.is_null() && crate::features::explorer_bar::tray_wnd() == old {
        // our own broadcast (for the tray icons): Explorer didn't change
        return LRESULT(0);
    }
    AB_REG.set(false);
    TRAY_PID.set(0);
    let host = crate::features::explorer_bar::our_host();
    if !host.0.is_null() {
        let _ = unsafe {
            SetWindowPos(
                host,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }
    crate::features::explorer_bar::hide_native_taskbar();
    crate::features::dock::room::app_bar_register();
    let _ = unsafe { RegisterShellHookWindow(MSG.get()) };
    DESK_Z_DIRTY.set(true); // a new desktop: put the widgets right above it again
    crate::features::dock::place::relayout();
    return LRESULT(0);
}

/// A wide string from LPARAM (WM_SETTINGCHANGE). Empty for a null pointer.
fn lparam_wstr(lp: LPARAM) -> String {
    let p = lp.0 as usize as *const u16;
    if p.is_null() {
        return String::new();
    }
    // SAFETY: lp of WM_SETTINGCHANGE is a wide string with NUL from the system.
    unsafe {
        let mut n = 0usize;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}
