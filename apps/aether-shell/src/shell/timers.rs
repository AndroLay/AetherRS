//! What the shell's timers do. All of them are timers of the message window (`messages.rs`).

use aether_shell_rt::bar::{IT_BAT, IT_NET, PAN, PANEL_OPEN, PN_BATT, PN_CAL, PN_START};
use aether_shell_rt::battery::{HAS_BAT, battery_update};
use aether_shell_rt::clock::{DATE_SHORT, TIME, TIME_TZ, clock_update};
use aether_shell_rt::drawing::{MEMH, MEMW, release_mem};
use aether_shell_rt::ids::{
    T_ALLSCROLL, T_ANIM, T_APPIDX_DEBOUNCE, T_APPIDX_POLL, T_CLOCK, T_DIAG, T_FGPOLL, T_FOCUS, T_FSSTART, T_MEDIA, T_MEDIA_FAST,
    T_MINANIM, T_NETCHK, T_NL, T_NL_ICON, T_PEEK, T_QUIET, T_REFRESH, T_START_TRIM, T_STATUS, T_SYSW, T_TIP, T_TRAYSYNC,
    T_TRIM, T_WALLPAPER, T_WGAREA, T_WGSEC,
};
use aether_shell_rt::media::{MEDIA_EV, MEDIA_WANT};
use aether_shell_rt::network::{NET, NET_BOTH, net_update};
use aether_shell_rt::notch::notch_invalidate;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{PEEK, QUIET, SHELL_MODE, WM_AETHER_SETTINGS, WM_TASKBARCREATED};
use aether_shell_rt::volume::{MUTE, VOL, volume_attach};
use aether_shell_rt::win::{kill_timer, set_timer, w12_invalidate};
use crate::features::windows_compat;
use crate::features::start::{ST_NL_ICON_TRIED, st_idx_refresh_now, start_nl_icon_load};
use super::hooks::arm_clock;
use super::start_key::invalidate_pan;

/// Refresh clock text, timer cadence, pills, desktop widget, notch, and open calendar immediately.
/// Triggered on `WM_TIMECHANGE`, `WM_SETTINGCHANGE` (`intl` / `TimeZoneInformation`), or wake from sleep.
pub fn clock_refresh_now() {
    clock_update();
    arm_clock();
    crate::features::dock::place::relayout();
    crate::features::dock::pills::invalidate_pills(true, true);
    if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() {
        crate::features::calendar::show_today();
        invalidate_pan();
    }
    notch_invalidate();
}

/// Nobody can see the desktop, or somebody is back: stops and starts what looks at the windows and the mouse.
pub(super) fn away_changed(away: bool) {
    if away {
        kill_timer(T_FGPOLL);
        kill_timer(aether_shell_rt::ids::T_SNAP_HOVER);
        return;
    }
    aether_shell_rt::battery::apply_effective_power_policy(); // T_FGPOLL
    if SHELL_MODE.get() {
        crate::features::snap::hover::snap_hover_wake();
        aether_shell_rt::win::set_timer_loose(aether_shell_rt::ids::T_SNAP_HOVER, 140, 40);
    }
    super::foreground::update_foreground(true);
}

/// Handles WM_TIMER. `id` = a T_* value (i32).
pub fn on_timer(id: i32) {
    match id {
        T_CLOCK => {
            let prev_len = (TIME_TZ.borrow().len(), DATE_SHORT.borrow().len(), TIME.borrow().len());
            clock_update();
            arm_clock();
            let cur_len = (TIME_TZ.borrow().len(), DATE_SHORT.borrow().len(), TIME.borrow().len());
            if !aether_shell_rt::prefs::look_on(crate::bar_fields::Look::ClockSec) || cur_len != prev_len {
                crate::features::dock::place::relayout();
            } else {
                // Seconds tick with unchanged string width: repaint clock surfaces with zero relayout cost.
                crate::features::dock::pills::invalidate_pills(true, false);
            }
            if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() && cur_len.1 != prev_len.1 {
                crate::features::calendar::show_today();
                invalidate_pan();
            }
            super::nightlight::tick_schedule();
            crate::features::quiet::look();
            crate::features::rules::look();
            crate::features::diagnosis::usage_tick();
            super::calendar_sync::remind();
            super::widgets::widgets_on_clock_tick();
            notch_invalidate();
        }
        T_STATUS => {
            let had = HAS_BAT.get();
            let mu = MUTE.get();
            let v = VOL.get();
            let was_net = NET.get();
            let mut ch = net_update();
            if ch {
                crate::features::net_watch::on_change(was_net);
            }
            ch = battery_update() || ch;
            if super::away::memory_got_low() {
                log("memory is running out: giving back what is not needed now");
                set_timer(T_TRIM, 1);
            }
            volume_attach();
            ch = ch || v != VOL.get() || mu != MUTE.get();
            if had != HAS_BAT.get() || (was_net == NET_BOTH) != (NET.get() == NET_BOTH) {
                crate::features::dock::place::relayout();
            } else if ch {
                crate::features::dock::pills::invalidate_pills(true, false);
            }
            if ch {
                crate::features::dock::tooltip::tip_refresh(IT_BAT, false);
                crate::features::dock::tooltip::tip_refresh(IT_NET, false);
            }
            if PANEL_OPEN.get() >= 0 && !PAN.get().0.is_null() && (ch || PANEL_OPEN.get() == PN_BATT) {
                let _ = w12_invalidate(PAN.get(), None, false);
            }
            // stopHosts= only in shell mode; runs along with this 10 s tick (no timer of its own).
            windows_compat::stop_hosts::tick();
            crate::features::kbd::look();
            crate::features::look::day_night::look(false);
            super::widgets::widgets_on_status_tick();
            super::notch::notch_watchdog();
            // Periodic background iCal sync every 15 minutes (90 x 10s, zero extra timers).
            {
                static CAL_SYNC_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let cn = CAL_SYNC_TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if cn >= 90 {
                    CAL_SYNC_TICKS.store(0, std::sync::atomic::Ordering::Relaxed);
                    if !crate::features::game::later(crate::features::game::CALENDAR) {
                        super::calendar_sync::sync_async();
                    }
                }
            }
            // Gentle idle heap/COM cleanup every 60s (6 x 10s) when all panels/flyouts are closed:
            // releases large offscreen scratch DIBs & unused COM DLLs without evicting active working set
            // into Windows Memory Compression.
            if PANEL_OPEN.get() < 0 {
                static IDLE_TRIM_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let n = IDLE_TRIM_TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if n >= 6 {
                    IDLE_TRIM_TICKS.store(0, std::sync::atomic::Ordering::Relaxed);
                    if (MEMW.get() as i64) * (MEMH.get() as i64) > 512 * 512 {
                        release_mem();
                    }
                    unsafe {
                        windows::Win32::System::Com::CoFreeUnusedLibraries();
                        crate::log::trim_heaps();
                    }
                }
            }
        }
        T_TRIM => {
            kill_timer(T_TRIM);
            if PANEL_OPEN.get() < 0 && (MEMW.get() as i64) * (MEMH.get() as i64) > 128 * 128 {
                release_mem();
            }
            if PANEL_OPEN.get() != PN_START {
                crate::features::start::start_trim_icons();
                crate::features::start::fs_icon_free_all();
            }
            unsafe {
                windows::Win32::System::Com::CoFreeUnusedLibraries();
            }
            crate::log::trim_heaps();
        }
        T_START_TRIM => {
            kill_timer(T_START_TRIM);
            let _ = crate::log::cleanup_prev_binaries();
        }
        T_PEEK => {
            kill_timer(T_PEEK);
            PEEK.set(false);
            crate::features::dock::pills::apply_pills(false);
        }
        aether_shell_rt::ids::T_LOOK_ROLLBACK => {
            kill_timer(aether_shell_rt::ids::T_LOOK_ROLLBACK);
            restore_pending_look_rollback();
        }
        aether_shell_rt::ids::T_SNAP_HOVER => {
            crate::features::snap::hover::snap_hover_tick();
        }
        aether_shell_rt::ids::T_LOOK => super::window_events::look_now(),
        aether_shell_rt::ids::T_WA_REFIT => crate::features::dock::room::refit_after_appbar(),
        T_FGPOLL => {
            // Windows tells about changes itself; this is only for what was missed.
            // SAFETY: no parameters.
            super::window_events::watch_place(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
            crate::features::wallpaper::programs::side_tick();
            super::foreground::update_foreground_poll();
            crate::features::snap::hover::snap_hover_recheck();
            super::notch::notch_mouse_recheck();
            crate::features::explorer_bar::keep_windows_bars_hidden();
            crate::features::tray::check();
        }
        T_WALLPAPER => {
            crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(false, true);
        }
        T_FSSTART => {
            kill_timer(T_FSSTART);
            crate::features::game::index_file_names();
        }
        T_DIAG => crate::features::diagnosis::tick(),
        T_MINANIM => crate::features::dock::minimize::min_anim_step(),
        T_QUIET => {
            kill_timer(T_QUIET);
            QUIET.set(false); // end of the quiet time: read the real focus again
            super::foreground::update_foreground(true);
        }
        T_TRAYSYNC => {
            kill_timer(T_TRAYSYNC);
            crate::features::tray::icons_asked_again();
            let _ = unsafe {
                SendNotifyMessageW(HWND_BROADCAST, WM_TASKBARCREATED.get(), WPARAM(0), LPARAM(0))
            };
        }
        T_MEDIA => {
            // With events: runs once (reads the title again 1.5 s after the event); when polling: every 3 s.
            if MEDIA_EV.get() {
                kill_timer(T_MEDIA);
                MEDIA_WANT.set(true);
            }
            crate::features::dock::media::media_tick();
        }
        T_MEDIA_FAST => {
            kill_timer(T_MEDIA_FAST);
            crate::features::dock::media::media_tick();
        }
        T_NETCHK => {
            kill_timer(T_NETCHK);
            crate::features::net_watch::on_timer();
        }
        T_ALLSCROLL => crate::features::start::all_apps_tick(),
        T_APPIDX_DEBOUNCE => {
            kill_timer(T_APPIDX_DEBOUNCE);
            st_idx_refresh_now();
        }
        T_APPIDX_POLL => st_idx_refresh_now(),
        T_REFRESH => {
            kill_timer(T_REFRESH);
            crate::log::timed("window list", crate::features::dock::programs::refresh_windows);
        }
        T_ANIM => crate::features::dock::anim::anim_step(),
        T_TIP => crate::features::dock::tooltip::tip_show(),
        T_SYSW => super::widgets::widgets_on_sample(),
        T_WGSEC => super::widgets::widgets_on_second(),
        T_FOCUS => super::notch::focus_beat(),
        T_WGAREA => super::widgets::widgets_area_changed(),
        T_NL => {
            if PANEL_OPEN.get() == PN_START {
                crate::features::nectarlink::refresh();
            } else {
                kill_timer(T_NL);
            }
        }
        T_NL_ICON => {
            kill_timer(T_NL_ICON);
            if PANEL_OPEN.get() == PN_START && !ST_NL_ICON_TRIED.get() {
                start_nl_icon_load();
                if !PAN.get().0.is_null() {
                    let _ = w12_invalidate(PAN.get(), None, false);
                }
            }
        }
        _ => {}
    }
}

/// Auto-revert unconfirmed Store Look preview after 15 seconds (strictly Look appearance keys only).
fn restore_pending_look_rollback() {
    let store_dir = crate::ini::install_dir().join("store");
    let flag = store_dir.join("pending_look_rollback.flag");
    let snap_path = store_dir.join("last_known_look.ini");
    if !flag.is_file() || !snap_path.is_file() {
        return;
    }
    let _ = std::fs::remove_file(&flag);
    let snap = crate::ini::IniStore::from_path(snap_path);
    let cur = crate::ini::IniStore::new();
    for (sec, key) in aether_schema::look_keys() {
        // Noted without a value = it was not in the file. Left as it is, it would keep the look that was only tried.
        match snap.get(sec, key) {
            Some(v) if !v.is_empty() => drop(cur.set(sec, key, &v)),
            Some(_) => drop(cur.delete(sec, key)),
            None => {}
        }
    }
    let msg = WM_AETHER_SETTINGS.get();
    if msg != 0 {
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_BROADCAST),
                msg,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
    super::popups::message("Reverted to previous look", 0xE7A7, false, 2400);
}
