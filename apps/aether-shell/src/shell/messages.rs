//! The message window: everything Windows and the shell's own threads say to the shell arrives here and is passed on.

use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use aether_shell_rt::bar::{GLOW_DIRTY, MODE_SEGMENTED, PAN, PANEL_OPEN, PN_CAL, PN_START};
use aether_shell_rt::ids::{
    NT_HOTKEY, T_PEEK, WM_APPBAR, WM_NETCHG, WM_PEEK, WM_SETMODE, WM_VOLCHG, WM_W12_APPIDX, WM_W12_CALSYNC, WM_W12_CLIP,
    WM_W12_DIAG, WM_W12_FXHITS, WM_W12_ICON, WM_W12_ISLAND, WM_W12_LYRIC, WM_W12_MEDIAEV, WM_W12_NEEDEXP,
    WM_W12_NLRESULT, WM_W12_NOTIF, WM_W12_OPEN, WM_W12_OPENREST, WM_W12_PRINTER_UPD, WM_W12_RADIO, WM_W12_SHELLKEY,
    WM_W12_SLIDESHOW, WM_W12_STARTNOTIFY, WM_W12_TASKMGR, WM_W12_TOAST, WM_W12_UWPHOST, WM_W12_VOLKEY,
    WM_W12_WALLCHG, WM_W12_WIDGET_IPC, WM_W12_WLAN, WM_WINKEY,
};
use aether_shell_core::takeover::WM_W12_TAKEOVER;
use aether_shell_rt::media::media_event;
use aether_shell_rt::notch::{notch_hotkey, notch_invalidate};
use aether_shell_rt::prefs::{MODE, ini_int};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{PEEK, SHELL_MODE, WIN_KEY_TICK, WM_AETHER_SETTINGS, WM_SHELLHOOK, WM_TASKBARCREATED};
use aether_shell_rt::theme::load_accent_colors;
use aether_shell_rt::win::{set_timer, w12_invalidate};
use crate::features::windows_compat;
use crate::features::start::{
    FS_ANSWERS, ST_ALL_APPS_MODE, ST_HITS_Q, ST_Q_LEN, accept_files, st_idx_install, st_idx_notify_changed, st_search,
};
use crate::features::wallpaper::settings_watch::wall_watch_arm;
use super::run::shutdown_app;
use super::shell_hook::shell_hook_msg;
use super::shell_mode::takeover_step;
use super::start_key::{invalidate_pan, start_from_key};
use super::timers::{away_changed, clock_refresh_now, on_timer};
use super::volume_keys::{get_appcommand_lparam, get_device_lparam, shell_app_command};

/// The shell's main window procedure. Registered messages (WM_SHELLHOOK, WM_TASKBARCREATED) are checked before the
/// `match`, because their numbers aren't constant.
pub unsafe extern "system" fn msg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let shell_msg = WM_SHELLHOOK.get();
    if shell_msg != 0 && m == shell_msg {
        if SHELL_MODE.get()
            && wp.0 == HSHELL_APPCOMMAND as usize
            && shell_app_command(get_appcommand_lparam(lp), get_device_lparam(lp))
        {
            return LRESULT(1);
        }
        return shell_hook_msg(wp, lp);
    }

    let set_msg = WM_AETHER_SETTINGS.get();
    if set_msg != 0 && m == set_msg {
        return super::settings_reload::message(wp, lp);
    }

    if super::calendar_sync::heard(m, wp) || super::notch::focus_heard(m) {
        return LRESULT(0);
    }

    if m == aether_shell_core::programs::cost::message() {
        return LRESULT(aether_shell_core::programs::cost::answer(wp.0));
    }

    let tbc_msg = WM_TASKBARCREATED.get();
    if tbc_msg != 0 && m == tbc_msg {
        return super::system_changes::explorer_started();
    }

    match m {
        WM_APPBAR => {
            if wp.0 == ABN_POSCHANGED as usize {
                crate::features::dock::room::app_bar_set_pos();
            } else if wp.0 == ABN_FULLSCREENAPP as usize {
                super::foreground::update_foreground(false);
                super::window_events::look_soon();
            }
            return LRESULT(0);
        }
        WM_W12_ICON => {
            super::icon_worker::icon_done(lp);
            return LRESULT(0);
        }
        WM_W12_APPIDX => {
            // Start's index of programs is ready (start.rs)
            st_idx_install(lp);
            return LRESULT(0);
        }
        WM_W12_STARTNOTIFY => {
            // the Start Menu folder or AppsFolder changed (start.rs st_idx_register_notify): wait a little, then scan
            // again
            st_idx_notify_changed();
            return LRESULT(0);
        }
        WM_W12_FXHITS => {
            // files for what is typed in Start
            if FS_ANSWERS.take(h, lp).is_some_and(accept_files) {
                ST_HITS_Q.borrow_mut().clear(); // make st_search work again
                st_search();
                if PANEL_OPEN.get() == PN_START
                    && (ST_Q_LEN.get() > 0 || ST_ALL_APPS_MODE.get())
                {
                    invalidate_pan();
                }
            }
            return LRESULT(0);
        }
        WM_W12_NLRESULT => {
            unsafe { crate::features::nectarlink::accept_result(wp, lp) };
            if PANEL_OPEN.get() == PN_START {
                invalidate_pan();
            }
            return LRESULT(0);
        }
        WM_W12_RADIO => {
            // status radio Wi-Fi/Bluetooth (qs.rs)
            crate::features::quick_settings::radio::arrived(wp, lp);
            super::widgets::widgets_on_radio();
            return LRESULT(0);
        }
        WM_W12_WLAN => {
            // the list of Wi-Fi networks (features/wifi)
            crate::features::wifi::arrived();
            return LRESULT(0);
        }
        WM_W12_MEDIAEV => {
            // the media's session, state or title changed
            media_event();
            crate::features::dock::pills::invalidate_pills(false, true);
            return LRESULT(0);
        }
        WM_W12_NOTIF => {
            // a new Windows notification -> a card in the notch
            super::notifications::deliver();
            return LRESULT(0);
        }
        WM_W12_VOLKEY => {
            // volume keys from the keyboard hook / wheel (see kb_hook_proc)
            shell_app_command(wp.0 as i32, FAPPCOMMAND_OEM);
            return LRESULT(0);
        }
        WM_W12_LYRIC => {
            // the lyrics of this song have arrived (lyrics.rs): draw the notch and the Now Playing widget again
            super::notch::notch_invalidate();
            crate::features::dock::pills::invalidate_pills(false, true);
            return LRESULT(0);
        }
        aether_shell_rt::ids::WM_W12_GLASS => {
            crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, true);
            return LRESULT(0);
        }
        WM_W12_CALSYNC => {
            if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() {
                let _ = w12_invalidate(PAN.get(), None, false);
            }
            super::widgets::widgets_on_calsync();
            super::notch::notch_invalidate();
            return LRESULT(0);
        }
        WM_W12_TAKEOVER => return LRESULT(takeover_step(wp.0)),
        WM_W12_OPENREST => {
            super::open::open_rest_deliver();
            return LRESULT(0);
        }
        WM_W12_WIDGET_IPC => {
            super::widgets::widgets_handle_ipc();
            return LRESULT(0);
        }
        WM_W12_ISLAND => {
            super::island_host::handle_ipc();
            return LRESULT(0);
        }
        // The mouse moved after a rest. Windows wants DefWindowProc to see this message too.
        WM_INPUT => crate::features::snap::hover::snap_hover_wake(),
        WM_TIMER => {
            on_timer(wp.0 as i32);
            return LRESULT(0);
        }
        super::keyboard_hook::WM_CAPSLOCK_OSD => {
            if ini_int("shell", "capslock_osd", 1) != 0 {
                let txt = if wp.0 != 0 { "Caps Lock ON" } else { "Caps Lock OFF" };
                // Always uses the native Fluent keyboard glyph (0xE765), never an application/game logo.
                super::popups::message(txt, 0xE765, false, 1200);
            }
            return LRESULT(0);
        }
        WM_VOLCHG => return super::volume_keys::changed(wp, lp),
        WM_CLIPBOARDUPDATE => {
            crate::features::clipboard::changed();
            return LRESULT(0);
        }
        WM_HOTKEY => {
            // Win+Alt+N: notch; the others are shell mode shortcuts (features/hotkeys)
            if wp.0 == NT_HOTKEY as usize {
                notch_hotkey();
            } else if !crate::features::personal::shortcuts::key_pressed(wp.0 as i32) {
                crate::features::hotkeys::hotkey_run(wp.0 as i32);
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND => {
            // SC_TASKLIST: a Windows key press the hook can't see (an administrator window has the focus)
            if SHELL_MODE.get() && ((wp.0 as u32) & 0xFFF0) == SC_TASKLIST {
                super::start_key::hk_task_list();
                return LRESULT(0);
            }
        }
        WM_W12_UWPHOST => {
            windows_compat::store_host::on_message(wp, lp);
            return LRESULT(0);
        }
        WM_W12_SLIDESHOW => {
            crate::features::wallpaper::slideshow::slideshow_on_message(wp, lp);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA if lp.0 != 0 => {
            // Unauthenticated WM_COPYDATA (OPEN_TAG) is disabled; open requests now require the
            // kernel-authenticated Named Pipe (`\\.\pipe\aether-open`, `GetNamedPipeClientProcessId`).
            return LRESULT(0);
        }
        WM_W12_OPEN => return open_requests(),
        WM_W12_NEEDEXP => {
            for (kind, s) in super::open::explorer::drain_needexp() {
                if kind == 1 {
                    super::open::explorer::hk_temp_explorer(s);
                } else {
                    super::open::explorer::hk_need_explorer(s);
                }
            }
            return LRESULT(0);
        }
        WM_NETCHG => return super::system_changes::network(),
        windows::Win32::UI::WindowsAndMessaging::WM_WTSSESSION_CHANGE => {
            if let Some(away) = super::hooks::on_away(m, wp, lp) {
                away_changed(away);
            }
            return LRESULT(0);
        }
        WM_POWERBROADCAST => return super::system_changes::power(m, wp, lp),
        WM_DEVICECHANGE => return super::system_changes::device(wp, lp),
        WM_W12_TOAST => {
            super::toast::show_waiting_toasts();
            return LRESULT(0);
        }
        WM_W12_CLIP => {
            crate::features::clipboard::arrived();
            return LRESULT(0);
        }
        WM_W12_PRINTER_UPD => {
            if crate::features::printers::on_update(wp) {
                return LRESULT(0);
            }
            crate::features::dock::place::relayout();
            crate::features::dock::pills::invalidate_pills(true, false);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => return super::system_changes::display(),
        windows::Win32::UI::WindowsAndMessaging::WM_TIMECHANGE => {
            // Instant update whenever the user or Windows Settings changes time or time zone.
            clock_refresh_now();
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => return super::system_changes::setting(wp, lp),
        WM_SYSCOLORCHANGE => return super::system_changes::contrast_theme(),
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            load_accent_colors();
            GLOW_DIRTY.set(true);
            crate::features::dock::pills::invalidate_pills(true, true);
            if PANEL_OPEN.get() >= 0 {
                invalidate_pan();
            }
            notch_invalidate();
            return LRESULT(0);
        }
        WM_PEEK => {
            PEEK.set(true);
            crate::features::dock::pills::apply_pills(true);
            set_timer(T_PEEK, 5000);
            return LRESULT(0);
        }
        WM_WINKEY => {
            WIN_KEY_TICK.set(unsafe { GetTickCount64() });
            start_from_key(wp.0 as i32);
            return LRESULT(0);
        }
        WM_W12_SHELLKEY if wp.0 == 0x20 => {
            crate::features::kbd::next(lp.0 == 1);
            return LRESULT(0);
        }
        WM_W12_SHELLKEY => {
            super::shell_key::shell_key_ex(wp.0 as i32, lp.0 as u32);
            return LRESULT(0);
        }
        WM_W12_TASKMGR => {
            aether_shell_core::programs::apps::launch_taskmgr(None);
            return LRESULT(0);
        }
        WM_W12_DIAG => {
            crate::features::diagnosis::start(wp.0 as i32, lp.0 as i32);
            return LRESULT(0);
        }
        WM_W12_WALLCHG => {
            // ask again first, then load again
            wall_watch_arm();
            crate::features::wallpaper::slideshow::slideshow_refresh();
            crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(false, true);
            return LRESULT(0);
        }
        WM_SETMODE => {
            let mode = wp.0 as i32;
            if (MODE_SEGMENTED..=aether_shell_rt::bar::MODE_SPLIT).contains(&mode) && mode != MODE.get() {
                super::settings_reload::set_mode(mode);
            }
            return LRESULT(0);
        }
        WM_QUERYENDSESSION => return LRESULT(1),
        WM_ENDSESSION => {
            if wp.0 != 0 {
                shutdown_app();
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(h) };
            return LRESULT(0);
        }
        WM_DESTROY => {
            shutdown_app();
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Programs of AetherRS ask the shell to open something (`shell_ipc`).
fn open_requests() -> LRESULT {
    for target in aether_shell_core::links::shell_ipc::drain_open_requests() {
        if !aether_shell_core::links::shell_ipc::is_allowed_open_target(&target) {
            continue;
        }
        log(&format!("open request from another AetherRS program: {}", target.chars().take(80).collect::<String>()));
        match target.trim() {
            "aether:switch-full-shell" => super::open::explorer::normal_switch_to_shell(),
            "aether:switch-explorer" => super::open::explorer::shell_leave(),
            t if t.starts_with("aether:windows-for=") => {
                super::open::explorer::hk_temp_explorer(t["aether:windows-for=".len()..].to_string());
            }
            // Settings itself asks for the pages that only Windows has: they are not turned around here.
            _ => super::open::shell_open_with(&target, None),
        }
    }
    return LRESULT(0);
}
