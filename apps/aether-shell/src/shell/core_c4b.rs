//! The shell's timers, the Windows key, messages, start and end.
use crate::features::windows_compat;
use super::prelude::*;
use super::hooks::arm_clock;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::Win32::System::SystemServices::{
    APPCOMMAND_MEDIA_NEXTTRACK, APPCOMMAND_MEDIA_PLAY_PAUSE, APPCOMMAND_MEDIA_PREVIOUSTRACK,
    APPCOMMAND_VOLUME_DOWN, APPCOMMAND_VOLUME_MUTE, APPCOMMAND_VOLUME_UP,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, CreateThread, RegisterWaitForSingleObject, Sleep, UnregisterWait,
    WaitForSingleObject, INFINITE, THREAD_CREATION_FLAGS, WT_EXECUTEONLYONCE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_NOTIFY,
    REG_NOTIFY_CHANGE_LAST_SET,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::NetworkManagement::IpHelper::CancelMibChangeNotify2;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64, GetWindowsDirectoryW};
use windows::Win32::UI::Shell::{ShellExecuteW, ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::System::Diagnostics::Debug::{
    SetUnhandledExceptionFilter, EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, TOOLTIPS_CLASSW, TTF_ABSOLUTE,
    TTF_TRACK, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::core::PCSTR;

// ---------------------------------------------------------------- OnTimer

/// Refresh clock text, timer cadence, pills, desktop widget, notch, and open calendar immediately.
/// Triggered on `WM_TIMECHANGE`, `WM_SETTINGCHANGE` (`intl` / `TimeZoneInformation`), or wake from sleep.
pub fn clock_refresh_now() {
    clock_update();
    arm_clock();
    relayout();
    invalidate_pills(true, true);
    if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() {
        crate::features::calendar::show_today();
        invalidate_pan();
    }
    notch_invalidate();
}

/// Nobody can see the desktop, or somebody is back: stops and starts what looks at the windows and the mouse.
fn away_changed(away: bool) {
    if away {
        kill_timer(T_FGPOLL);
        kill_timer(super::state::T_SNAP_HOVER);
        return;
    }
    super::core_c1::apply_effective_power_policy(); // T_FGPOLL
    if SHELL_MODE.get() {
        crate::features::snap::hover::snap_hover_wake();
        super::core_c1::set_timer_loose(super::state::T_SNAP_HOVER, 140, 40);
    }
    update_foreground(true);
}

/// Handles WM_TIMER. `id` = a T_* value (i32).
pub fn on_timer(id: i32) {
    match id {
        T_CLOCK => {
            let prev_len = (TIME_TZ.borrow().len(), DATE_SHORT.borrow().len(), TIME.borrow().len());
            clock_update();
            arm_clock();
            let cur_len = (TIME_TZ.borrow().len(), DATE_SHORT.borrow().len(), TIME.borrow().len());
            if !super::state::look_on(crate::bar_fields::Look::ClockSec) || cur_len != prev_len {
                relayout();
            } else {
                // Seconds tick with unchanged string width: repaint clock surfaces with zero relayout cost.
                invalidate_pills(true, false);
            }
            if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() && cur_len.1 != prev_len.1 {
                crate::features::calendar::show_today();
                invalidate_pan();
            }
            super::nightlight::tick_schedule();
            crate::features::quiet::look();
            crate::features::diagnosis::usage_tick();
            if let Some(msg) = super::calendar_sync::poll_notch_reminder() {
                super::notch::notch_alert(&msg, 0xE787, false, 6000);
            }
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
                relayout();
            } else if ch {
                invalidate_pills(true, false);
            }
            if ch {
                tip_refresh(IT_BAT, false);
                tip_refresh(IT_NET, false);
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
                super::start::start_trim_icons();
                super::filesearch::fs_icon_free_all();
            }
            unsafe {
                windows::Win32::System::Com::CoFreeUnusedLibraries();
            }
            crate::log::trim_heaps();
            deactivate_native_start_processes();
        }
        T_START_TRIM => {
            kill_timer(T_START_TRIM);
            let _ = crate::log::cleanup_prev_binaries();
            deactivate_native_start_processes();
        }
        T_PEEK => {
            kill_timer(T_PEEK);
            PEEK.set(false);
            apply_pills(false);
        }
        super::state::T_LOOK_ROLLBACK => {
            kill_timer(super::state::T_LOOK_ROLLBACK);
            restore_pending_look_rollback();
        }
        super::state::T_SNAP_HOVER => {
            crate::features::snap::hover::snap_hover_tick();
        }
        super::state::T_LOOK => super::core_c4::look_now(),
        super::state::T_WA_REFIT => super::core_c3::refit_after_appbar(),
        T_FGPOLL => {
            // Windows tells about changes itself; this is only for what was missed.
            // SAFETY: no parameters.
            super::core_c4::watch_place(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
            crate::features::wallpaper::programs::side_tick();
            update_foreground_poll();
            crate::features::snap::hover::snap_hover_recheck();
            crate::features::explorer_bar::keep_windows_bars_hidden();
            crate::features::tray::check();
        }
        T_WALLPAPER => {
            mica_reload_wallpaper_if_changed(false, true);
        }
        T_FSSTART => {
            kill_timer(T_FSSTART);
            crate::features::game::index_file_names();
        }
        T_DIAG => crate::features::diagnosis::tick(),
        T_MINANIM => min_anim_step(),
        T_QUIET => {
            kill_timer(T_QUIET);
            QUIET.set(false); // end of the quiet time: read the real focus again
            update_foreground(true);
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
            media_tick();
        }
        T_MEDIA_FAST => {
            kill_timer(T_MEDIA_FAST);
            media_tick();
        }
        T_NETCHK => {
            kill_timer(T_NETCHK);
            crate::features::net_watch::on_timer();
        }
        T_ALLSCROLL => super::start_draw::all_apps_tick(),
        T_APPIDX_DEBOUNCE => {
            kill_timer(T_APPIDX_DEBOUNCE);
            st_idx_refresh_now();
        }
        T_APPIDX_POLL => st_idx_refresh_now(),
        T_REFRESH => {
            kill_timer(T_REFRESH);
            crate::log::timed("window list", refresh_windows);
        }
        T_ANIM => anim_step(),
        T_TIP => tip_show(),
        T_SYSW => super::widgets::widgets_on_sample(),
        T_WGSEC => super::widgets::widgets_on_second(),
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

// ---------------------------------------------------------------- Windows key
// A low-level keyboard hook on its own thread, so that input isn't held up while the UI thread is busy. Win alone and
// Ctrl+Esc open or close AetherRS's Start; Win+S opens it for searching. Other Win combinations and
// Ctrl/Shift/Alt+Win go to Windows. The Windows Start menu is held back for the shortcuts that are taken over.

static KB_HOOK: crate::sync::AtomicHandle<HHOOK> = crate::sync::AtomicHandle::null();
static KB_THREAD: crate::sync::AtomicHandle<HANDLE> = crate::sync::AtomicHandle::null();
static KB_TID: crate::sync::AtomicU32Cell = crate::sync::AtomicU32Cell::new(0);
// The state of the Win key; only used by the hook's thread.
static KB_WIN_DOWN: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_COMBO: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_SEARCH: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_SS_SWALLOWED: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_CTRL_ESC_PENDING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);

/// Is the key down now?
#[inline]
fn ak(vk: u32) -> i16 {
    unsafe { GetAsyncKeyState(vk as i32) }
}

/// Windows opens its Start when Win is released and no other key was seen; the unused VK 0xE8 is sent to prevent
/// that. The hook lets this input pass (dwExtraInfo = W12_KBSIG).
/// A window is moved with a key held (`altdrag`): neither the menu of that window nor Start opens when it goes up.
pub(crate) fn drag_began() {
    if KB_WIN_DOWN.get() {
        KB_WIN_COMBO.set(true);
        KB_WIN_SEARCH.set(false);
    }
    kb_mask_start_key();
}

fn kb_mask_start_key() {
    let mut inp: [INPUT; 2] = unsafe { std::mem::zeroed() };
    for i in inp.iter_mut() {
        i.r#type = INPUT_KEYBOARD;
        i.Anonymous.ki.dwExtraInfo = W12_KBSIG;
    }
    inp[0].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
    inp[1].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
    inp[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    unsafe { SendInput(&inp, std::mem::size_of::<INPUT>() as i32) };
}

/// Posted by kb_hook_proc on Caps Lock keydown to show a native Fluent keyboard indicator (`71-23`).
const WM_CAPSLOCK_OSD: u32 = WM_APP + 0x71;

/// Runs on the hook's thread (kb_thread).
unsafe extern "system" fn kb_hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k: &KBDLLHOOKSTRUCT = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if k.dwExtraInfo != W12_KBSIG {
            // the shell's own input passes (see above)
            let vk = k.vkCode;
            let win = vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32;
            let msg = wp.0 as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;

            crate::features::altdrag::key(vk, down);

            // Native Caps Lock OSD (always passes the key through immediately; never uses a game icon, `71-23`).
            if vk == VK_CAPITAL.0 as u32 && down && !MSG.get().0.is_null() {
                let will_be_on = (GetKeyState(VK_CAPITAL.0 as i32) & 1) == 0;
                let _ = PostMessageW(Some(MSG.get()), WM_CAPSLOCK_OSD, WPARAM(usize::from(will_be_on)), LPARAM(0));
            }

            // Correct the Win state when its release never reached the hook (e.g. Win+L: it happens on the lock
            // screen). Without this, digits, arrows and shortcut letters are swallowed until Win is pressed again.
            if KB_WIN_DOWN.get() && !win && ak(VK_LWIN.0 as u32) >= 0 && ak(VK_RWIN.0 as u32) >= 0 {
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
            }

            // Game mode (a full-screen window while Explorer is the shell): only the Win key and its combinations are
            // handled. Every other key, also volume and Ctrl+Esc, goes straight to the game or Windows.
            if GAME_FS.load(std::sync::atomic::Ordering::Relaxed) && !SHELL_MODE.get() && !win && !KB_WIN_DOWN.get() {
                return CallNextHookEx(Some(KB_HOOK.get()), code, wp, lp);
            }

            // Volume keys: swallowed here, so that Windows' own volume display doesn't appear. The shell changes the
            // volume (shell_app_command) and shows it in the notch through WM_VOLCHG.
            if matches!(vk, 0xAD | 0xAE | 0xAF) && !MSG.get().0.is_null() {
                if down {
                    let cmd = match vk {
                        0xAF => APPCOMMAND_VOLUME_UP.0,
                        0xAE => APPCOMMAND_VOLUME_DOWN.0,
                        _ => APPCOMMAND_VOLUME_MUTE.0,
                    };
                    vol_key_post(cmd);
                }
                return LRESULT(1);
            }

            // Ctrl+Shift+Esc: route to AetherRS Task Manager when Task Manager is set to "AetherRS only".
            if vk == 0x1B
                && down
                && ak(0x11) < 0
                && ak(0x10) < 0
                && ak(0x12) >= 0
                && crate::apps::replaces_windows(&crate::apps::TASKMGR)
            {
                let _ = std::thread::spawn(|| crate::apps::launch_taskmgr(None));
                return LRESULT(1);
            }

            if SHELL_MODE.get() {
                let r = crate::features::switcher::window::tasks_key(k, wp.0, KB_WIN_DOWN.get());
                if r == 2 {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                }
                if r != 0 {
                    if KB_WIN_DOWN.get() {
                        kb_mask_start_key();
                    }
                    return LRESULT(1);
                }
            }

            if !win && vk == 'S' as u32 && KB_WIN_SS_SWALLOWED.get() {
                if !down {
                    KB_WIN_SS_SWALLOWED.set(false);
                    return LRESULT(1);
                }
                if KB_WIN_DOWN.get() || ak('S' as u32) < 0 {
                    return LRESULT(1);
                }
                KB_WIN_SS_SWALLOWED.set(false); // correct it when Windows never sent the earlier release of S
            }

            if !win && vk == VK_ESCAPE.0 as u32 {
                if down {
                    // Ctrl+Shift+Esc -> AetherRS Task Manager when `[apps] taskmgr` is enabled.
                    let ctrl_shift_esc = !KB_WIN_DOWN.get()
                        && ak(VK_CONTROL.0 as u32) < 0
                        && ak(VK_SHIFT.0 as u32) < 0
                        && ak(VK_MENU.0 as u32) >= 0;
                    if ctrl_shift_esc && !QUITTING.get() && !MSG.get().0.is_null() && crate::apps::enabled(&crate::apps::TASKMGR) {
                        let _ = PostMessageW(Some(MSG.get()), WM_W12_TASKMGR, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                    let ctrl_esc = !KB_WIN_DOWN.get()
                        && ak(VK_CONTROL.0 as u32) < 0
                        && ak(VK_SHIFT.0 as u32) >= 0
                        && ak(VK_MENU.0 as u32) >= 0;
                    let action = crate::ui_logic::w12_start_shortcut_action(
                        false,
                        false,
                        ctrl_esc,
                        WIN_KEY.get(),
                        QUITTING.get(),
                        !MSG.get().0.is_null(),
                    );
                    if action == W12_STARTKEY_TOGGLE {
                        KB_CTRL_ESC_PENDING.set(true);
                        return LRESULT(1);
                    }
                    KB_CTRL_ESC_PENDING.set(false);
                } else if KB_CTRL_ESC_PENDING.get() {
                    KB_CTRL_ESC_PENDING.set(false);
                    let action = crate::ui_logic::w12_start_shortcut_action(
                        false,
                        false,
                        true,
                        WIN_KEY.get(),
                        QUITTING.get(),
                        !MSG.get().0.is_null(),
                    );
                    if action != W12_STARTKEY_NONE {
                        let _ = PostMessageW(Some(MSG.get()), WM_WINKEY, WPARAM(action as usize), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }

            if win && down {
                // a new press (not a repeat): reset the state, also when the last release got lost (e.g. Win+L)
                if !KB_WIN_DOWN.get() || ak(vk) >= 0 {
                    KB_WIN_DOWN.set(true);
                    KB_WIN_COMBO.set(
                        ak(VK_CONTROL.0 as u32) < 0 || ak(VK_SHIFT.0 as u32) < 0 || ak(VK_MENU.0 as u32) < 0,
                    );
                    KB_WIN_SEARCH.set(false);
                    if ak('S' as u32) >= 0 {
                        KB_WIN_SS_SWALLOWED.set(false);
                    }
                }
            } else if win {
                let action = crate::ui_logic::w12_start_shortcut_action(
                    KB_WIN_DOWN.get() && !KB_WIN_COMBO.get() && !KB_WIN_SEARCH.get(),
                    KB_WIN_SEARCH.get() && !KB_WIN_COMBO.get(),
                    false,
                    WIN_KEY.get(),
                    QUITTING.get(),
                    !MSG.get().0.is_null(),
                );
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
                if action != W12_STARTKEY_NONE {
                    // The real release of Win is held back; its replacement (0xE8 down/up + VK Win up) is sent here.
                    let mut inp: [INPUT; 3] = std::mem::zeroed();
                    for i in inp.iter_mut() {
                        i.r#type = INPUT_KEYBOARD;
                        i.Anonymous.ki.dwExtraInfo = W12_KBSIG;
                    }
                    inp[0].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
                    inp[1].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
                    inp[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
                    inp[2].Anonymous.ki.wVk = VIRTUAL_KEY(k.vkCode as u16);
                    inp[2].Anonymous.ki.dwFlags = KEYBD_EVENT_FLAGS(KEYEVENTF_KEYUP.0 | KEYEVENTF_EXTENDEDKEY.0);
                    SendInput(&inp, std::mem::size_of::<INPUT>() as i32);
                    let _ = PostMessageW(Some(MSG.get()), WM_WINKEY, WPARAM(action as usize), LPARAM(0));
                    return LRESULT(1);
                }
            } else if KB_WIN_DOWN.get() && down {
                if vk == 'S' as u32
                    && !KB_WIN_COMBO.get()
                    && ak(VK_CONTROL.0 as u32) >= 0
                    && ak(VK_SHIFT.0 as u32) >= 0
                    && ak(VK_MENU.0 as u32) >= 0
                {
                    KB_WIN_SEARCH.set(true);
                    KB_WIN_SS_SWALLOWED.set(true);
                    return LRESULT(1);
                }
                // Win+Shift+S in shell mode.
                let sh_down = ak(VK_SHIFT.0 as u32) < 0;
                let ct_down = ak(VK_CONTROL.0 as u32) < 0;
                let al_down = ak(VK_MENU.0 as u32) < 0;
                let mods: usize = (usize::from(sh_down)) | (usize::from(ct_down) << 1) | (usize::from(al_down) << 2);

                if SHELL_MODE.get() && vk == 'S' as u32 && mods == 1 {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                    KB_WIN_SS_SWALLOWED.set(true);
                    kb_mask_start_key();
                    let _ = PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM('S' as usize), LPARAM(1));
                    return LRESULT(1);
                }
                // Intercept all supported Win+<key> combos reliably in shell mode (never intercept Win+L lock screen).
                let bare_win = mods == 0
                    && (matches!(
                        vk,
                        0x45 | 0x52 | 0x49 | 0x44 | 0x4D | 0x41 | 0x4E | 0x58 | 0x56 | 0xBE | 0xBA
                        | 0x5A | 0x50 | 0x4B | 0x57 | 0x24 | 0x13 | 0x2C
                    ) // E R I D M A N X V . ; Z P K W Home Pause PrtScn
                        || ('1' as u32..='9' as u32).contains(&vk)
                        || (VK_LEFT.0 as u32..=VK_DOWN.0 as u32).contains(&vk));
                let space = vk == 0x20 && crate::features::kbd::SEVERAL.load(std::sync::atomic::Ordering::Relaxed);
                let bare_win = bare_win || mods == 0 && space;
                let shift_win = mods == 1 && (space || matches!(vk, 0x4D | 0x25 | 0x27 | 0x52)); // Win+Shift+M / Left / Right / R
                let ctrl_win = mods == 2 && matches!(vk, 0x4C | 0x43 | 0x4F); // Win+Ctrl+L / C / O
                let alt_win = mods == 4 && matches!(vk, 0x54 | 0x44); // Win+Alt+T / D
                if SHELL_MODE.get() && (bare_win || shift_win || ctrl_win || alt_win) {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                    kb_mask_start_key();
                    let _ = PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM(vk as usize), LPARAM(mods as isize));
                    return LRESULT(1);
                }
                KB_WIN_COMBO.set(true);
                KB_WIN_SEARCH.set(false);
            }
        }
    }
    CallNextHookEx(Some(KB_HOOK.get()), code, wp, lp)
}

/// WM_QUIT from kb_hook_stop ends the message loop.
unsafe extern "system" fn kb_thread(_param: *mut c_void) -> u32 {
    // Run at HIGHEST priority so 100% CPU spikes (builds, games, video export) never starve
    // kb_hook_proc past Windows's 300 ms LowLevelHooksTimeout and cause silent hook removal.
    let _ = windows::Win32::System::Threading::SetThreadPriority(
        windows::Win32::System::Threading::GetCurrentThread(),
        windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST,
    );
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), Some(HI.get()), 0).ok();
    KB_HOOK.set(hook.unwrap_or(HHOOK(std::ptr::null_mut())));
    let mut m: MSG = std::mem::zeroed();
    // Windows silently removes a low-level hook that exceeds LowLevelHooksTimeout once (e.g. heavy CPU load).
    // Check every 30 s (instead of 5 s) to minimize idle kernel wake-ups while keeping recovery automatic.
    let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(None, 0, 30_000, None);
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let game_active = GAME_FS.load(std::sync::atomic::Ordering::Relaxed) && !SHELL_MODE.get();
        if m.message == windows::Win32::UI::WindowsAndMessaging::WM_TIMER && !game_active {
            if KB_WIN_DOWN.get() && ak(VK_LWIN.0 as u32) >= 0 && ak(VK_RWIN.0 as u32) >= 0 {
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
            }
            if !KB_WIN_DOWN.get() {
                let old = KB_HOOK.get();
                if !old.0.is_null() {
                    let _ = UnhookWindowsHookEx(old);
                }
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), Some(HI.get()), 0).ok();
                KB_HOOK.set(hook.unwrap_or(HHOOK(std::ptr::null_mut())));
                if hook.is_none() {
                    crate::log::log("keyboard hook: reinstalling failed");
                }
            }
        }
    }
    if !KB_HOOK.get().0.is_null() {
        let _ = UnhookWindowsHookEx(KB_HOOK.get());
        KB_HOOK.set(HHOOK(std::ptr::null_mut()));
    }
    0
}

/// `WM_W12_TAKEOVER`: from running beside Explorer to being the desktop, without closing the taskbar.
fn takeover_step(step: usize) -> isize {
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
            super::core_c3::forget_explorer_taskbar();
            SHELL_MODE.set(true);
            NOTCH_HUD.set(true);
            super::shell_mode::start();
            kb_hook_start();
            app_bar_register();
            refresh_windows();
            relayout();
            std::thread::spawn(|| crate::handlers::sync(true));
            log("takeover: AetherRS is the desktop now, the taskbar stayed open");
        }
        3 => {
            crate::features::desktop::layer::cover_end();
            crate::features::explorer_bar::hide_native_taskbar();
            app_bar_register();
        }
        _ => return 0,
    }
    1
}

/// the hook's thread starts when the Win key is used or in shell mode.
pub fn kb_hook_start() {
    if (WIN_KEY.get() || SHELL_MODE.get()) && KB_THREAD.get().0.is_null() {
        let mut tid: u32 = 0;
        let th = unsafe {
            CreateThread(
                None,
                0,
                Some(kb_thread),
                None,
                THREAD_CREATION_FLAGS(0),
                Some(&mut tid as *mut u32),
            )
        };
        if let Ok(h) = th {
            KB_THREAD.set(h);
            KB_TID.set(tid);
        }
    }
}

pub fn kb_hook_stop() {
    let th = KB_THREAD.get();
    if th.0.is_null() {
        return;
    }
    unsafe {
        let _ = PostThreadMessageW(KB_TID.get(), WM_QUIT, WPARAM(0), LPARAM(0));
        WaitForSingleObject(th, 1000);
        let _ = CloseHandle(th);
    }
    KB_THREAD.set(HANDLE(std::ptr::null_mut()));
}

// ---------------------------------------------------------------- Start native

/// Does nothing: AetherRS doesn't suspend the Windows Start processes.
pub fn deactivate_native_start_processes() {}

/// Does nothing, because nothing is suspended.
pub fn resume_native_start_processes() {}

// ---------------------------------------------------------------- StartFromKey

/// Redraws the panel when there is one.
fn invalidate_pan() {
    let p = PAN.get();
    if !p.0.is_null() {
        let _ = w12_invalidate(p, None, false);
    }
}

/// Opens or closes AetherRS's Start above the dock's Start icon, or at the bottom center of the screen. `shortcut` =
/// W12_STARTKEY_TOGGLE or W12_STARTKEY_SEARCH (ui_logic.rs).
pub fn start_from_key(shortcut: i32) {
    let search = shortcut == W12_STARTKEY_SEARCH;
    if PANEL_OPEN.get() == PN_START {
        if !search {
            panel_close();
            return;
        }
        start_reset();
        invalidate_pan();
        return;
    }
    if FULLSCREEN.get() {
        if MICA_FULLSCREEN_SNAPSHOT.get() {
            crate::features::glass::mica_restore_wallpaper();
        }
        let _ = mica_reload_wallpaper_if_changed(false, false); // when the game can't be captured, the current wallpaper is used
        MICA_FULLSCREEN_SNAPSHOT.set(crate::features::glass::mica_capture_fullscreen()); // one sample before AetherRS appears above a game
        FULLSCREEN_START_PEEK.set(true);
        apply_pills(true);
    }
    let start_idx = ITEMS.borrow().iter().position(|it| it.ty == IT_START);
    if let Some(i) = start_idx {
        activate_item(i as i32, false);
        if search && PANEL_OPEN.get() == PN_START {
            start_reset();
            invalidate_pan();
        }
        if FULLSCREEN_START_PEEK.get() && PANEL_OPEN.get() != PN_START {
            FULLSCREEN_START_PEEK.set(false);
            crate::features::glass::mica_restore_wallpaper();
            apply_pills(false);
        }
        return;
    }
    let (left, right, bottom) = {
        let mut work: RECT = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok();
        if ok {
            (work.left, work.right, work.bottom)
        } else {
            let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            (0, w, h)
        }
    };
    panel_toggle(PN_START, (left + right) / 2, bottom);
    if search && PANEL_OPEN.get() == PN_START {
        start_reset();
        invalidate_pan();
    }
}

// ---------------------------------------------------------------- watching the wallpaper

static WALL_KEY: SyncCell<Cell<HKEY>> = SyncCell::new(Cell::new(HKEY(std::ptr::null_mut())));
static WALL_EV: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));
static WALL_WAIT: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));

/// the registry key changed: send WM_W12_WALLCHG to the main window.
unsafe extern "system" fn wall_watch_cb(_param: *mut c_void, _fired: bool) {
    let m = MSG.get();
    if !m.0.is_null() {
        let _ = PostMessageW(Some(m), WM_W12_WALLCHG, WPARAM(0), LPARAM(0));
    }
}

fn wall_watch_stop() {
    let w = WALL_WAIT.get();
    if !w.0.is_null() {
        let _ = unsafe { UnregisterWait(w) };
        WALL_WAIT.set(HANDLE(std::ptr::null_mut()));
    }
    let e = WALL_EV.get();
    if !e.0.is_null() {
        let _ = unsafe { CloseHandle(e) };
        WALL_EV.set(HANDLE(std::ptr::null_mut()));
    }
    let k = WALL_KEY.get();
    if !k.0.is_null() {
        let _ = unsafe { RegCloseKey(k) };
        WALL_KEY.set(HKEY(std::ptr::null_mut()));
    }
}

/// asks for one message about HKCU\Control Panel\Desktop.
pub fn wall_watch_arm() {
    let w = WALL_WAIT.get();
    if !w.0.is_null() {
        let _ = unsafe { UnregisterWait(w) };
        WALL_WAIT.set(HANDLE(std::ptr::null_mut()));
    }
    if WALL_KEY.get().0.is_null() {
        let mut k = HKEY(std::ptr::null_mut());
        let r = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\Desktop"), None, KEY_NOTIFY, &mut k)
        };
        WALL_KEY.set(if r == ERROR_SUCCESS { k } else { HKEY(std::ptr::null_mut()) });
    }
    if WALL_EV.get().0.is_null() {
        let ev = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
        WALL_EV.set(ev.unwrap_or(HANDLE(std::ptr::null_mut())));
    }
    let k = WALL_KEY.get();
    let e = WALL_EV.get();
    if k.0.is_null() || e.0.is_null() {
        return;
    }
    let r = unsafe { RegNotifyChangeKeyValue(k, false, REG_NOTIFY_CHANGE_LAST_SET, Some(e), true) };
    if r != ERROR_SUCCESS {
        return;
    }
    let mut w_new = HANDLE(std::ptr::null_mut());
    let reg = unsafe {
        RegisterWaitForSingleObject(
            &mut w_new,
            e,
            Some(wall_watch_cb),
            None,
            INFINITE,
            WT_EXECUTEONLYONCE,
        )
    };
    if reg.is_ok() {
        WALL_WAIT.set(w_new);
    }
}

// ---------------------------------------------------------------- Shutdown

// ---------------------------------------------------------------- AppCmd

/// `FAPPCOMMAND_MASK` (winuser.h), missing in windows 0.61.3.
const FAPPCOMMAND_MASK_W12: u32 = 0xF000;

/// `(short)HIWORD(lp) & ~FAPPCOMMAND_MASK`.
pub fn get_appcommand_lparam(lp: LPARAM) -> i32 {
    let hi = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    hi & !(FAPPCOMMAND_MASK_W12 as i32)
}

/// `HIWORD(lp) & FAPPCOMMAND_MASK`.
pub fn get_device_lparam(lp: LPARAM) -> u32 {
    (((lp.0 >> 16) & 0xFFFF) as u32) & FAPPCOMMAND_MASK_W12
}

/// When songs were skipped, and until when skipping is blocked.
static APPCMD_AT: SyncCell<RefCell<Vec<Instant>>> = SyncCell::new(RefCell::new(Vec::new()));
static APPCMD_BLOCK: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));

/// More than 4 skips within 10 s are blocked for 60 s.
fn app_cmd_skip_allowed() -> bool {
    let now = Instant::now();
    if let Some(until) = APPCMD_BLOCK.get() {
        if now < until {
            return false;
        }
        APPCMD_BLOCK.set(None);
    }
    let mut at = APPCMD_AT.borrow_mut();
    at.retain(|t| now.duration_since(*t) < Duration::from_millis(10_000));
    if at.len() >= 4 {
        APPCMD_BLOCK.set(Some(now + Duration::from_secs(60)));
        at.clear();
        crate::log::log("media: more than 4 track skips from APPCOMMAND in 10 s, blocked for 60 s");
        return false;
    }
    at.push(now);
    true
}

/// `true` = the command is swallowed (not passed on to other programs).
pub fn shell_app_command(cmd: i32, dev: u32) -> bool {
    let src = if dev == FAPPCOMMAND_MOUSE {
        "appcommand-mouse"
    } else if dev == FAPPCOMMAND_OEM {
        "appcommand-oem"
    } else {
        "appcommand-key"
    };
    let c = cmd as u32;
    if c == APPCOMMAND_VOLUME_UP.0 {
        let ep = EP_VOL.borrow().as_ref().cloned();
        if let Some(ep) = ep {
            let _ = unsafe { ep.VolumeStepUp(std::ptr::null()) };
        }
        true
    } else if c == APPCOMMAND_VOLUME_DOWN.0 {
        let ep = EP_VOL.borrow().as_ref().cloned();
        if let Some(ep) = ep {
            let _ = unsafe { ep.VolumeStepDown(std::ptr::null()) };
        }
        true
    } else if c == APPCOMMAND_VOLUME_MUTE.0 {
        crate::features::quick_settings::toggle_mute();
        true
    } else if c == APPCOMMAND_MEDIA_PREVIOUSTRACK.0 {
        if app_cmd_skip_allowed() {
            media_cmd(0, src);
        } else {
            super::shell_gfx_base::media_log(0, "appcommand (diblokir)");
        }
        true
    } else if c == APPCOMMAND_MEDIA_PLAY_PAUSE.0 {
        media_cmd(1, src);
        true
    } else if c == APPCOMMAND_MEDIA_NEXTTRACK.0 {
        if app_cmd_skip_allowed() {
            media_cmd(2, src);
        } else {
            super::shell_gfx_base::media_log(2, "appcommand (diblokir)");
        }
        true
    } else {
        false
    }
}

/// Queues a volume key for the UI thread (from the keyboard hook and the wheel on the volume pill).
pub fn vol_key_post(cmd: u32) {
    let _ = unsafe { PostMessageW(Some(MSG.get()), WM_W12_VOLKEY, WPARAM(cmd as usize), LPARAM(0)) };
}

/// The volume was scrolled on the taskbar: the next change also opens the icon's pop-up.
static VOL_WHEEL: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Mouse wheel on the volume pill: one step per notch (the same as the volume keys, without Windows' own display).
pub fn vol_wheel_post(up: bool) {
    VOL_WHEEL.set(true);
    vol_key_post(if up { APPCOMMAND_VOLUME_UP.0 } else { APPCOMMAND_VOLUME_DOWN.0 });
}

/// What woke the shell, for a recording (`aether_core::trace`): the kind of window, the message, the timer.
fn trace_line(m: &MSG, took: std::time::Duration) -> String {
    let mut b = [0u16; 64];
    // SAFETY: b is an output buffer; a window that is gone gives no name.
    let n = unsafe { GetClassNameW(m.hwnd, &mut b) }.max(0) as usize;
    let timer = if m.message == WM_TIMER { m.wParam.0 } else { 0 };
    format!("wake;class={};msg={:#x};timer={timer};us={}", String::from_utf16_lossy(&b[..n]), m.message, took.as_micros())
}

/// Destroys a window when there is one and clears its handle.
fn destroy_win(cell: &SyncCell<Cell<HWND>>) {
    let h = cell.get();
    if !h.0.is_null() {
        let _ = unsafe { DestroyWindow(h) };
        cell.set(HWND(std::ptr::null_mut()));
    }
}

/// Shuts the shell down, from WM_DESTROY or at the end of the main function. The order of the steps matters.
pub fn shutdown_app() {
    log("exit: shutdown_app started");
    crate::features::personal::stop();
    crate::features::look::icon_pack::stop();
    QUITTING.set(true);
    super::nightlight::end();
    kill_timer(T_START_TRIM);
    kb_hook_stop();
    kill_timer(T_CLOCK);
    kill_timer(T_STATUS);
    kill_timer(T_MEDIA);
    kill_timer(T_FGPOLL);
    kill_timer(super::state::T_SNAP_HOVER);
    crate::features::snap::hover::snap_flyout_hide();
    kill_timer(T_QUIET);
    kill_timer(T_WALLPAPER);
    wall_watch_stop();
    kill_timer(T_FSSTART);
    fs_stop(); // stop the file index's threads before the windows go
    kill_timer(T_SYSW);
    kill_timer(T_NL);
    kill_timer(T_NL_ICON);
    crate::features::nectarlink::close();
    sys_release();
    super::core_c4::watch_place_end();
    for cell in [&HK_WEV_FG, &HK_WEV_MIN, &HK_WEV_CLOAK, &HK_WEV_LOC, &HK_WEV_LIFE] {
        let h = cell.get();
        if !h.0.is_null() {
            let _ = unsafe { UnhookWinEvent(h) };
            cell.set(HWINEVENTHOOK(std::ptr::null_mut()));
        }
    }
    crate::features::printers::stop();
    let msg = MSG.get();
    if !msg.0.is_null() {
        let _ = unsafe { DeregisterShellHookWindow(msg) };
    }
    app_bar_remove();
    if SHELL_MODE.get() {
        crate::handlers::give_back();
        super::shell_mode::stop(); // aetherboot starts explorer.exe when the user closed AetherRS
    } else {
        crate::features::explorer_bar::restore_native_taskbar();
    }
    resume_native_start_processes();
    super::notifications::save_now();
    notch_destroy();
    super::popups::end();
    // Taken out first: a window that goes sends messages, and their handlers look at PILLS.
    let pills: Vec<HWND> = PILLS.borrow_mut().iter_mut().map(|p| std::mem::take(&mut p.h)).collect();
    for h in pills.into_iter().filter(|h| !h.0.is_null()) {
        // SAFETY: a window of this thread, no longer in PILLS.
        let _ = unsafe { DestroyWindow(h) };
    }
    if !PAN.get().0.is_null() {
        PANEL_OPEN.set(-1); // -1 first: WM_ACTIVATE then doesn't call panel_close
    }
    destroy_win(&PAN);
    destroy_win(&GLOW);
    crate::features::tray::close_host(); // the programs go back to Explorer's tray
    destroy_win(&FLY);
    min_anim_stop();
    destroy_win(&ANIM_WND);
    crate::features::tray::forget_icons();
    volume_detach();
    *DEV_ENUM.borrow_mut() = None;
    let nn = NET_NOTIFY.get();
    if !nn.0.is_null() {
        let _ = unsafe { CancelMibChangeNotify2(nn) };
        NET_NOTIFY.set(HANDLE(std::ptr::null_mut()));
    }
    media_clear(); // also removes the events of each session (media_unhook)
    if MGR_HOOKED.get() {
        if let Some(m) = MGR.borrow().as_ref() {
            let _ = m.RemoveCurrentSessionChanged(TOK_SESSION.get());
        }
        MGR_HOOKED.set(false);
    }
    *OP_MGR.borrow_mut() = None;
    *MGR.borrow_mut() = None;
    log("exit: shutdown_app done");
}

// ---------------------------------------------------------------- MsgProc

/// HSHELL_FLASH (0x8006) and HSHELL_RUDEAPPACTIVATED (0x8004) are missing in windows 0.61.3.
const HSHELL_FLASH_W12: usize = 0x8006;
const HSHELL_RUDEAPPACTIVATED_W12: usize = 0x8004;

/// SHELLHOOKINFO (wp == HSHELL_GETMINRECT): `hwnd` is the input, `rc` the output.
#[repr(C)]
pub struct ShellHookInfo {
    pub hwnd: HWND,
    pub rc: RECT,
}

/// The rectangle of the dock icon of window `hwnd` (HSHELL_GETMINRECT). Only program items in a visible pill.
fn min_rect_for(hwnd: HWND) -> Option<RECT> {
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let pills = PILLS.borrow();
    let apps = APPS.borrow();
    for it in items.iter().take(n) {
        if it.ty != IT_APP || it.pill < 0 || it.pill >= NBOTTOM {
            continue;
        }
        let Some(p) = pills.get(it.pill as usize) else {
            continue;
        };
        if !p.shown {
            continue;
        }
        let Some(app) = apps.get(it.app as usize) else {
            continue;
        };
        if !app.wins.contains(&hwnd) {
            continue;
        }
        return Some(crate::features::bar_place::item_rect(it, p));
    }
    None
}

/// A wide string from LPARAM (WM_SETTINGCHANGE). Empty for a null pointer.
pub fn lparam_wstr(lp: LPARAM) -> String {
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

/// WM_SHELLHOOK, except AppCommand. Always gives an LRESULT.
fn shell_hook_msg(wp: WPARAM, lp: LPARAM) -> LRESULT {
    if wp.0 == 5 /* HSHELL_GETMINRECT */ && lp.0 != 0 {
        let info = lp.0 as usize as *mut ShellHookInfo;
        // SAFETY: for HSHELL_GETMINRECT lp is a SHELLHOOKINFO* from the system.
        let hwnd = unsafe { (*info).hwnd };
        return match min_rect_for(hwnd) {
            Some(rc) => {
                unsafe { (*info).rc = rc };
                LRESULT(1)
            }
            None => LRESULT(0),
        };
    }
    if wp.0 == 8 /* HSHELL_LANGUAGE */ {
        crate::features::kbd::look();
    }
    if wp.0 == HSHELL_FLASH_W12 {
        let target = lp.0;
        let mut flashed = false;
        let mut known = false;
        for app in APPS.borrow_mut().iter_mut() {
            if app.wins.iter().any(|w| w.0 as isize == target) {
                known = true;
                app.flash |= !app.fg;
                flashed |= !app.fg;
            }
        }
        // A window without a button asks for attention: Windows' question for administrator rights does when it can't
        // come to the front. It gets its button now, and its next flash marks it.
        let h = HWND(target as *mut c_void);
        if !known && is_task_window(h) {
            if aether_core::proc::is_admin_question(h) {
                log("taskbar: the question for administrator rights is waiting behind other windows");
                super::barhide::attention();
            }
            schedule_refresh();
        }
        // Called after the borrow_mut of APPS ended, to avoid a BorrowMutError.
        if flashed {
            super::barhide::attention();
            invalidate_pills(true, false);
        }
    } else if wp.0 == HSHELL_RUDEAPPACTIVATED_W12 {
        // Windows kernel fullscreen signal (browsers, HTML5 video, games): update dock immediately
        // instead of waiting for the 4s T_FGPOLL fallback, plus a 60ms settle check for animated transitions.
        update_foreground(false);
        super::core_c4::look_soon();
        schedule_refresh();
    } else if [
        HSHELL_WINDOWCREATED as usize,
        HSHELL_WINDOWDESTROYED as usize,
        HSHELL_WINDOWACTIVATED as usize,
        HSHELL_WINDOWREPLACED as usize, // 13
        14,                             // HSHELL_WINDOWREPLACING
        16,                             // HSHELL_MONITORCHANGED
    ]
    .contains(&wp.0)
    {
        if wp.0 == HSHELL_WINDOWACTIVATED as usize {
            super::core_c4::look_soon();
        }
        schedule_refresh();
    }
    LRESULT(0)
}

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
        if lp.0 == crate::app_frame::ACCENT_ONLY {
            // The colors are loaded already. Everything again took up to two seconds, whenever a hidden Explorer started.
            GLOW_DIRTY.set(true);
            apply_wallpaper_surface_tint();
            invalidate_pills(true, true);
            super::notch::notch_invalidate();
            return LRESULT(1);
        }
        if wp.0 == 0x5242 {
            // Store live Look preview started: arm 15-second auto-rollback timer in Shell.
            set_timer(super::state::T_LOOK_ROLLBACK, 15_000);
            super::popups::message("Previewing look — reverts in 15s unless kept", 0xE790, false, 3000);
            // Fall through so normal settings reload applies the previewed look immediately.
        }
        if wp.0 == 0x4B50 {
            // User confirmed Keep on Look preview: disarm 15-second rollback timer.
            kill_timer(super::state::T_LOOK_ROLLBACK);
            let pending = crate::ini::install_dir().join("store").join("pending_look_rollback.flag");
            let _ = std::fs::remove_file(pending);
            return LRESULT(1);
        }
        if wp.0 == 0x5747 {
            super::widgets::wg_toggle_edit_mode();
            return LRESULT(1);
        }
        if wp.0 == 0x5749 {
            super::nightlight::open_settings();
            return LRESULT(1);
        }
        if wp.0 == 0x5748 {
            super::widgets::wg_edit_taskbar();
            return LRESULT(1);
        }
        if wp.0 == 0x4347 {
            super::calendar_sync::sign_in_async(super::calendar_sync::CalProvider::Google);
            return LRESULT(1);
        }
        if wp.0 == 0x434D {
            super::calendar_sync::sign_in_async(super::calendar_sync::CalProvider::Microsoft);
            return LRESULT(1);
        }
        if wp.0 == 0x4E50 {
            super::notch::notch_ensure();
            super::notch::notch_hotkey();
            return LRESULT(1);
        }
        if wp.0 == 0x4E45 {
            super::notch::notch_ensure();
            super::notch::notch_enter_edit();
            return LRESULT(1);
        }
        if wp.0 == 0x4358 {
            super::calendar_sync::sign_out_all();
            return LRESULT(1);
        }
        if wp.0 == 0x4359 {
            super::calendar_sync::sync_async();
            return LRESULT(1);
        }
        if let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, "SpaceSaid") {
            crate::reg::delete_value(crate::reg::OUR_KEY, "SpaceSaid");
            if !s.is_empty() {
                crate::shell::toast::hk_toast(&s, 0xE7C4);
            }
        }
        if !settings_reload() {
            return LRESULT(1);
        }
        let ring2_on = NOTCH_ON.get() || WIDGETS.get();
        if ring2_on {
            set_timer(T_MEDIA, 3000);
            media_tick();
            super::calendar_sync::init_and_sync();
        } else {
            kill_timer(T_MEDIA);
            kill_timer(T_MEDIA_FAST);
        }
        if NOTCH_ON.get() {
            super::notifications::start(MSG.get());
        }
        crate::features::look::trial::begin();
        super::island_host::drop_switched_off();
        super::widgets::widgets_drop_switched_off();
        let desktop = SHELL_MODE.get();
        std::thread::spawn(move || crate::handlers::sync(desktop));
        return LRESULT(1);
    }

    let tbc_msg = WM_TASKBARCREATED.get();
    if tbc_msg != 0 && m == tbc_msg {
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
        app_bar_register();
        let _ = unsafe { RegisterShellHookWindow(MSG.get()) };
        DESK_Z_DIRTY.set(true); // a new desktop: put the widgets right above it again
        relayout();
        return LRESULT(0);
    }

    match m {
        WM_APPBAR => {
            if wp.0 == ABN_POSCHANGED as usize {
                app_bar_set_pos();
            } else if wp.0 == ABN_FULLSCREENAPP as usize {
                update_foreground(false);
                super::core_c4::look_soon();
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
            // file search results; wp = generation
            if FS_ANSWERS.take(h, lp).is_some_and(|r| fs_accept_hits(wp.0 as i32, r)) {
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
            invalidate_pills(false, true);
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
            invalidate_pills(false, true);
            return LRESULT(0);
        }
        super::state::WM_W12_GLASS => {
            mica_reload_wallpaper_if_changed(true, true);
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
            crate::shell::open::open_rest_deliver();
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
        WM_CAPSLOCK_OSD => {
            if ini_int("shell", "capslock_osd", 1) != 0 {
                let txt = if wp.0 != 0 { "Caps Lock ON" } else { "Caps Lock OFF" };
                // Always uses the native Fluent keyboard glyph (0xE765), never an application/game logo.
                super::popups::message(txt, 0xE765, false, 1200);
            }
            return LRESULT(0);
        }
        WM_VOLCHG => {
            let (pv, pm) = (VOL.get(), MUTE.get());
            let new_mute = wp.0 != 0;
            let new_vol = lp.0 as i32;
            MUTE.set(new_mute);
            VOL.set(new_vol);
            invalidate_pills(true, false);
            if PANEL_OPEN.get() >= 0 {
                invalidate_pan();
            }
            tip_refresh(IT_VOL, VOL_WHEEL.replace(false));
            super::widgets::widgets_on_volume();
            notch_volume(pv, pm); // the volume shown in the notch (or popup HUD when notch is off)
            if pv >= 0 && (new_vol != pv || (pm && !new_mute)) && !new_mute && new_vol > 0 && !super::qs_ops::dnd_is_on() {
                if ini_int("shell", "volsound", 1) != 0 {
                    let theme = ini_string("shell", "sounds", "windows", 16);
                    let sv = ini_int("shell", "soundvol", 60).clamp(0, 100) as u32;
                    crate::tones::play_volume_tick(new_vol, new_mute, &theme, sv);
                }
            }
            return LRESULT(0);
        }
        WM_CLIPBOARDUPDATE => {
            crate::features::clipboard::changed();
            return LRESULT(0);
        }
        WM_HOTKEY => {
            // Win+Alt+N: notch; the others are shell mode shortcuts (hotkeys.rs)
            if wp.0 == NT_HOTKEY as usize {
                notch_hotkey();
            } else {
                hotkey_run(wp.0 as i32);
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND => {
            // SC_TASKLIST: a Windows key press the hook can't see (an administrator window has the focus)
            if SHELL_MODE.get() && ((wp.0 as u32) & 0xFFF0) == SC_TASKLIST {
                hk_task_list();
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
        WM_W12_OPEN => {
            for target in crate::shell_ipc::drain_open_requests() {
                if !crate::shell_ipc::is_allowed_open_target(&target) {
                    continue;
                }
                log(&format!("open request from another AetherRS program: {}", target.chars().take(80).collect::<String>()));
                match target.trim() {
                    "aether:switch-full-shell" => crate::shell::open::explorer::normal_switch_to_shell(),
                    "aether:switch-explorer" => crate::shell::open::explorer::shell_leave(),
                    t if t.starts_with("aether:windows-for=") => {
                        crate::shell::open::explorer::hk_temp_explorer(t["aether:windows-for=".len()..].to_string());
                    }
                    // Settings itself asks for the pages that only Windows has: they are not turned around here.
                    _ => crate::shell::open::shell_open_with(&target, None),
                }
            }
            return LRESULT(0);
        }
        WM_W12_NEEDEXP => {
            for (kind, s) in crate::shell::open::explorer::drain_needexp() {
                if kind == 1 {
                    crate::shell::open::explorer::hk_temp_explorer(s);
                } else {
                    crate::shell::open::explorer::hk_need_explorer(s);
                }
            }
            return LRESULT(0);
        }
        WM_NETCHG => {
            let was = NET.get();
            if net_update() {
                crate::features::net_watch::on_change(was);
                if (was == NET_BOTH) != (NET.get() == NET_BOTH) {
                    relayout();
                } else {
                    invalidate_pills(true, false);
                }
                if PANEL_OPEN.get() >= 0 {
                    invalidate_pan();
                }
            }
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_WTSSESSION_CHANGE => {
            if let Some(away) = super::hooks::on_away(m, wp, lp) {
                away_changed(away);
            }
            return LRESULT(0);
        }
        WM_POWERBROADCAST => {
            let ev = wp.0 as u32;
            if let Some(away) = super::hooks::on_away(m, wp, lp) {
                away_changed(away);
            }
            if ev == PBT_APMRESUMEAUTOMATIC || ev == PBT_APMRESUMESUSPEND {
                crate::features::explorer_bar::hide_native_taskbar();
                deactivate_native_start_processes();
                clock_update();
                arm_clock();
                relayout();
                app_bar_set_pos_force();
                update_foreground(true);
                super::nightlight::reapply();
                super::notch::notch_ensure();
            } else if ev == PBT_APMPOWERSTATUSCHANGE {
                let had = HAS_BAT.get();
                if battery_update() {
                    if had != HAS_BAT.get() {
                        relayout();
                    } else {
                        invalidate_pills(true, false);
                    }
                }
            } else if ev == PBT_POWERSETTINGCHANGE {
                // the screen's brightness changed: show it in the notch
                notch_power(lp);
            }
            return LRESULT(1);
        }
        WM_DEVICECHANGE => {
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
            if !super::qs_ops::dnd_is_on() {
                use std::sync::atomic::{AtomicU64, Ordering};
                static LAST_DEV_SND: AtomicU64 = AtomicU64::new(0);
                let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
                if now.saturating_sub(LAST_DEV_SND.load(Ordering::Relaxed)) >= 4000 {
                    LAST_DEV_SND.store(now, Ordering::Relaxed);
                    let theme = ini_string("shell", "sounds", "windows", 16);
                    let sv = ini_int("shell", "soundvol", 60).clamp(0, 100) as u32;
                    crate::tones::play_event(&theme, if ev == DBT_DEVICEARRIVAL { "in" } else { "out" }, sv);
                }
            }
            if had != (USB_COUNT.get() > 0) {
                relayout();
            } else {
                invalidate_pills(true, false);
            }
            return LRESULT(1);
        }
        WM_W12_TOAST => {
            crate::shell::toast::show_waiting_toasts();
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
            relayout();
            invalidate_pills(true, false);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            // A mode change can re-create the desktop stack; re-insert the widget pills above it.
            DESK_Z_DIRTY.set(true);
            crate::features::desktop::minimized::sweep_minimized_stubs();
            super::nightlight::reapply();
            relayout();
            app_bar_set_pos_force();
            if MICA_FULLSCREEN_SNAPSHOT.get() {
                crate::features::glass::mica_restore_wallpaper();
            } else {
                mica_reload_wallpaper_if_changed(true, false);
            }
            update_foreground(true);
            super::notch::notch_ensure();
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMECHANGE => {
            // Instant update whenever the user or Windows Settings changes time or time zone.
            clock_refresh_now();
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            // Re-assert ARW_HIDE and sweep any minimized stubs thrown to bottom-left after theme/SPI changes.
            crate::features::desktop::minimized::sweep_minimized_stubs();
            // Personalization doesn't always send SPI_SETDESKWALLPAPER
            let s = lparam_wstr(lp);
            if wp.0 == SPI_SETWORKAREA.0 as usize && (!SHELL_MODE.get() || explorer_up()) {
                // Explorer commits AppBar work-area changes asynchronously; refit maximized & restored
                // windows right after Explorer broadcasts SPI_SETWORKAREA.
                let msg = MSG.get();
                if !msg.0.is_null() {
                    unsafe { SetTimer(Some(msg), super::state::T_WA_REFIT as usize, 120, None) };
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
                mica_reload_wallpaper_if_changed(true, true);
                load_accent_colors();
                GLOW_DIRTY.set(true);
                invalidate_pills(true, true);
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
                    mica_reload_wallpaper_if_changed(true, false);
                }
                crate::features::quick_settings::note_dark(!windows_uses_light());
                GLOW_DIRTY.set(true);
                invalidate_pills(true, true);
                if PANEL_OPEN.get() >= 0 {
                    invalidate_pan(); // an open panel kept its old colors until the mouse moved
                }
                notch_invalidate();
            }
            return LRESULT(0);
        }
        WM_DWMCOLORIZATIONCOLORCHANGED => {
            load_accent_colors();
            GLOW_DIRTY.set(true);
            invalidate_pills(true, true);
            if PANEL_OPEN.get() >= 0 {
                invalidate_pan();
            }
            notch_invalidate();
            return LRESULT(0);
        }
        WM_PEEK => {
            PEEK.set(true);
            apply_pills(true);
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
            shell_key_ex(wp.0 as i32, lp.0 as u32);
            return LRESULT(0);
        }
        WM_W12_TASKMGR => {
            crate::apps::launch_taskmgr(None);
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
            mica_reload_wallpaper_if_changed(false, true);
            return LRESULT(0);
        }
        WM_SETMODE => {
            let mode = wp.0 as i32;
            if (MODE_SEGMENTED..=super::state::MODE_SPLIT).contains(&mode) && mode != MODE.get() {
                set_mode(mode);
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

// ---------------------------------------------------------------------------
// Crash filter and helpers for window classes.
// ---------------------------------------------------------------------------

/// writes crash.log (append, UTF-8), then shows the Windows taskbar again, so that a crash doesn't leave the user
/// without one.
pub unsafe extern "system" fn crash_filter(ep: *const EXCEPTION_POINTERS) -> i32 {
    use std::io::Write as _;
    // The exception's code and address.
    let (has_rec, code, addr) = if !ep.is_null() && !(*ep).ExceptionRecord.is_null() {
        let rec = (*ep).ExceptionRecord;
        (true, (*rec).ExceptionCode.0 as u32, (*rec).ExceptionAddress as usize)
    } else {
        (false, 0u32, 0usize)
    };
    let base = GetModuleHandleW(PCWSTR::null()).map(|h| h.0 as usize).unwrap_or(0);
    let rva = if has_rec { addr.wrapping_sub(base) } else { 0 };
    // napps/media are -1 when their RefCell is borrowed at this moment.
    let napps: i64 = APPS.try_borrow().map(|a| a.len() as i64).unwrap_or(-1);
    let media: i64 = MEDIA.try_borrow().map(|m| if m.has { 1 } else { 0 }).unwrap_or(-1);
    let nitems = NITEMS.get();
    let dir = DIR.try_borrow().map(|d| String::clone(&d)).unwrap_or_default();
    let st = GetLocalTime();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} shell crash code=0x{:08X} rva=0x{:X} napps={} nitems={} media={}\r\n",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond,
        code, rva, napps, nitems, media
    );
    // crash.log in the program folder, appended.
    let path = format!("{}\\crash.log", dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
    crash_recover();
    EXCEPTION_EXECUTE_HANDLER
}

/// What the crash filter and the panic hook share: give the tray and Explorer's windows back.
unsafe fn crash_recover() {
    resume_native_start_processes();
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

/// Default window procedure of the glow class.
pub unsafe extern "system" fn glow_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

// `reg_class` now lives in `super::shell_gfx_base` (re-exported via prelude).

/// The message window of an AetherRS that is already running; null when there is none.
pub fn find_msg_window() -> HWND {
    unsafe { FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()) }.unwrap_or(HWND(std::ptr::null_mut()))
}

/// The HWND of a window that was just made; null on failure.
fn hwnd_or_null(r: windows::core::Result<HWND>) -> HWND {
    r.unwrap_or(HWND(std::ptr::null_mut()))
}

// ---------------------------------------------------------------------------
// The entry point.
// ---------------------------------------------------------------------------

/// What the parts in `aether-shell-rt` call in the full shell.
static SHELL_CALLS: super::hooks::Table = super::hooks::Table {
    shell: super::hooks::ShellCalls {
        shell_open: crate::shell::open::shell_open,
        activate_window: crate::shell::other_windows::activate_window,
        relayout: super::core_c2::relayout,
        create_pill: super::core_c4::create_pill,
        render_pill: super::core_c2::render_pill,
        reserved: crate::features::bar_place::reserved,
        reserved_sides: crate::features::bar_place::reserved_sides,
        bar_h: crate::features::bar_place::bar_h,
        mica_load: super::core_c2::mica_load,
        media_apply: super::core_c2::media_apply,
        panel_toggle: panel_toggle,
        hk_toast: crate::shell::toast::hk_toast,
        wallapps_live_here: crate::features::wallpaper::programs::wallapps_live_here,
        action_run: super::hotkeys::action_run,
        app_menu: super::core_c3b::app_menu,
        winx_menu: crate::features::winx::menu,
        rad_bt_get: crate::features::quick_settings::radio::bluetooth,
        rad_start: crate::features::quick_settings::radio::start,
        toggle_dark: || {
            crate::features::quick_settings::note_dark(super::theme_fade::dark_now().0);
            crate::features::quick_settings::toggle_dark();
        },
        bar_hide_get: || super::barhide::BAR_HIDE.get(),
        bar_hide_set: |v| super::barhide::BAR_HIDE.set(v),
        kbd_shown: crate::features::kbd::shown,
        balloon_click: windows_compat::taskbar_api::balloon_click,
        printer_click: crate::features::printers::on_notif_click,
        button_hidden: windows_compat::taskbar_api::button_hidden,
        all_progress: windows_compat::taskbar_api::all_progress,
        program_path: windows_compat::taskbar_api::program_path,
        app_name_of: windows_compat::taskbar_api::app_name_of,
        reload_icons: super::icon_worker::reload_icons_full,
        power_saver_set: windows_compat::store_watch::set_power_saver,
        wall_flags_set: |sync, apps| {
            crate::features::wallpaper::slideshow::set_wall_sync(sync);
            crate::features::wallpaper::host::set_allowed(apps);
        },
        pack_icon: crate::features::look::icon_pack::icon,
        pack_frame_fallback: crate::features::look::icon_pack::frame_fallback,
        desk_menu_close: crate::features::desktop::menu::desk_menu_close,
        slideshow_current: crate::features::wallpaper::slideshow::slideshow_current,
        bat_hist_note: crate::features::power::note,
        invalidate_pills: super::core_c2::invalidate_pills,
        apply_pills: super::core_c2::apply_pills,
        refresh_windows: super::core_c2::refresh_windows,
        explorer_changed: |up| if up { super::core_c3::app_bar_register_new_explorer() } else { super::core_c3::app_bar_after_explorer() },
        main_menu: super::core_c3b::main_menu,
        track_menu: crate::shell::menu::track_menu,
        bar_live: super::widgets::bar_live,
    },
    taskbar: super::hooks::TaskbarHooks {
        bar_on: crate::features::bar_place::bar_on,
        tray_w: crate::features::bar_place::tray_w,
        along: crate::features::bar_place::along,
        side_of: crate::features::bar_place::side_of,
        bar_side: crate::features::bar_place::bar_side,
        second_edge: crate::features::bar_place::second_edge,
        bar_part: super::core_c2::bar_part,
        hit_item: super::core_c4::hit_item,
        app_bar_set_pos: super::core_c3::app_bar_set_pos,
        set_mode: super::core_c3b::set_mode,
        start_anim: super::core_c2::start_anim,
        tip_hide: super::core_c3::tip_hide,
        draw_net: super::core_c2::draw_net,
        draw_task_view: super::core_c2::draw_task_view,
        bar_rect: crate::features::bar_place::pill_bar_rect,
        draw_part: super::core_c2::draw_part_alone,
    },
    notch: super::notch::NOTCH_CALLS,
    widgets: super::widgets::WIDGET_CALLS,
};

/// The shell's entry point. The exit code: 0 = done, or the command was passed to a running instance; 1 = it couldn't
/// start, or no shell is running (diag); 2 = invalid --diag-cycle arguments.
pub fn w_win_main() -> i32 {
    super::hooks::install(&SHELL_CALLS);
    crate::addons::set_notify_hook(|app, title, body, t| {
        crate::shell::notifications::push(crate::shell::prelude::NtNotif {
            app: app.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            t,
            ..Default::default()
        });
    });
    crate::printers::set_bt_devices_hook(|| {
        crate::shell::qs_ops::bt_devices()
            .into_iter()
            .map(|d| crate::printers::BtDeviceLite {
                name: d.name,
                address: d.address,
                cod: d.cod,
                connected: d.connected,
                remembered: d.remembered,
            })
            .collect()
    });
    aether_shell_core::qs_ops::set_panel_repaint_hook(|| {
        let h = PAN.get();
        if !h.0.is_null() {
            w12_invalidate(h, None, false);
            true
        } else {
            false
        }
    });
    aether_shell_core::qs_ops::set_dnd_flush_hook(super::popups::flush_dnd_digest);
    // instance handle and crash filter.
    let hi = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map(|h| HINSTANCE(h.0))
        .unwrap_or(HINSTANCE(std::ptr::null_mut()));
    HI.set(hi);
    let _ = unsafe { SetUnhandledExceptionFilter(Some(crash_filter)) };
    // A Rust panic doesn't reach UnhandledExceptionFilter. Write "shell panic" to crash.log in the same form, then
    // recover like the crash filter. The default hook still runs.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write as _;
        let dir = DIR.try_borrow().map(|d| String::clone(&d)).unwrap_or_default();
        // SAFETY: GetLocalTime has no conditions.
        let st = unsafe { GetLocalTime() };
        let msg = format!("{info}").replace('\r', "").replace('\n', " | ");
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} shell panic {}\r\n",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, msg
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{}\\crash.log", dir)) {
            let _ = f.write_all(line.as_bytes());
        }
        // SAFETY: recovery uses window handles of this process; called from the panic hook.
        unsafe { crash_recover() };
        prev_hook(info);
    }));

    // The arguments are joined with spaces; the original quotes are not kept.
    let cmd_str: String = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<String>>()
        .join(" ");
    let cmd_w = to_wide_z(&cmd_str);
    let has = |flag: &str| cmd_str.contains(flag);

    // --mode segmented|dock|classic changes the mode of the running instance.
    let mut cmd_mode: i32 = -1;
    if has("--mode") {
        cmd_mode = if has("dock") {
            MODE_DOCK
        } else if has("classic") {
            MODE_CLASSIC
        } else if has("split") {
            super::state::MODE_SPLIT
        } else {
            MODE_SEGMENTED
        };
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_SETMODE, WPARAM(cmd_mode as usize), LPARAM(0)) };
            return 0;
        }
    }
    // --open <target>: the running shell opens target the way Start does (in shell mode, Windows apps open
    // through the UWP host). Exit code 0 = handed over, 1 = the shell is not running.
    if let Some(i) = cmd_str.find("--open ") {
        let target = cmd_str[i + 7..].trim().trim_matches('"').to_string();
        return if crate::shell_ipc::ask_shell_open(&target) { 0 } else { 1 };
    }
    // --peek.
    if has("--peek") {
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_PEEK, WPARAM(0), LPARAM(0)) };
        }
        return 0;
    }
    // --exit waits until the message window is gone (at most 50 x 100 ms).
    if has("--exit") {
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            for _ in 0..50 {
                if !unsafe { IsWindow(Some(w)) }.as_bool() {
                    break;
                }
                unsafe { Sleep(100) };
            }
        }
        return 0;
    }
    // --diag-cycle. Exit code: 0 sent; 1 no shell is running; 2 invalid arguments.
    {
        let (mut dc, mut dn) = (0i32, 0i32);
        let parsed = w12_diag_parse_cmd(Some(&cmd_w[..]), &mut dc, &mut dn);
        if parsed < 0 {
            return 2;
        }
        if parsed > 0 {
            let w = find_msg_window();
            if w.0.is_null() {
                return 1;
            }
            let _ = unsafe {
                PostMessageW(Some(w), WM_W12_DIAG, WPARAM(dc as isize as usize), LPARAM(dn as isize))
            };
            return 0;
        }
    }
    // only one instance.
    let mtx = unsafe { CreateMutexW(None, false, w!("AetherRSShellSingleInstance")) }.ok();
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    // --shell: wait up to 2.5 s for an exiting Explorer's `Progman` to disappear before falling back
    // to non-shell mode (prevents the race where Explorer exits 100 ms later, leaving the desktop
    // without either Explorer or AetherRS shell mode / Alt+Tab / Win+D).
    let mut progman_absent =
        unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.map_or(true, |h| h.0.is_null());
    if has("--shell") && !progman_absent {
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
    let shell_mode = has("--shell") && progman_absent;
    SHELL_MODE.set(shell_mode);
    if has("--shell") && !progman_absent {
        // Tells boot.log why shell mode is not active.
        log("--shell ignored: Progman (Explorer) is still running after 2500 ms; running without shell mode");
    }

    // DPI and program folder.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let dpi = unsafe { GetDpiForSystem() } as i32;
    DPI.set(dpi);
    // the program folder
    let dir: String = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
        .unwrap_or_default();
    *INI.borrow_mut() = format!("{}\\settings.ini", dir);
    *APPS_TXT.borrow_mut() = format!("{}\\apps.txt", dir);
    *DIR.borrow_mut() = dir;

    // WinRT and AUMID.
    let _ = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) };
    if let Ok(k32) = unsafe { GetModuleHandleW(w!("kernel32.dll")) } {
        let f = unsafe {
            GetProcAddress(k32, PCSTR(b"GetApplicationUserModelId\0".as_ptr()))
        };
        let pfn = unsafe { std::mem::transmute::<FARPROC, Option<PfnGetAppUserModelId>>(f) };
        PFN_GET_APP_USER_MODEL_ID.set(pfn);
    }

    // common controls and the Direct2D/DirectWrite/WIC factories.
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_WIN95_CLASSES,
    };
    let _ = unsafe { InitCommonControlsEx(&icc) };
    *D2D.borrow_mut() =
        unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.ok();
    *DW.borrow_mut() = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }.ok();
    *WIC.borrow_mut() = unsafe {
        CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
    }
    .ok();
    // without the factories or a target the shell ends with code 1.
    let have = D2D.borrow().is_some() && DW.borrow().is_some() && WIC.borrow().is_some();
    if !have || !create_target() {
        return 1;
    }

    // settings, theme and formats.
    crate::features::look::trial::finish_old(); // before the settings are read
    open_setup_if_new();
    crate::envs::refresh();
    load_settings();
    // Keep the AetherRS apps' file-handler registration in step with settings.ini (no-op when unchanged).
    std::thread::spawn(move || {
        crate::apps::sync();
        crate::handlers::sync(shell_mode);
    });
    if shell_mode {
        NOTCH_HUD.set(true);
    }
    if cmd_mode >= 0 {
        MODE.set(cmd_mode);
        save_settings();
    }
    widgets_load();
    load_theme();
    create_formats();
    WM_SHELLHOOK.set(unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) });
    WM_TASKBARCREATED.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    WM_AETHER_SETTINGS.set(unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) });

    // window classes. The message window has no cursor, the others have the arrow. "AetherRSShellPill" is registered
    // in create_pill.
    reg_class(w!("AetherRSShellMsg"), Some(msg_proc), WNDCLASS_STYLES(0), false);
    crate::features::tray::register_classes();
    crate::features::clipboard::register_class();
    crate::features::taskbar_preview::register_class();
    reg_class(w!("AetherRSShellAnim"), Some(anim_wnd_proc), WNDCLASS_STYLES(0), true);
    reg_class(w!("AetherRSShellGlow"), Some(glow_proc), WNDCLASS_STYLES(0), true);
    crate::features::panel::register_class();

    // the message window and its message filter (so that commands from a normal process are still accepted).
    let msg_hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("AetherRSShellMsg"),
            w!("AetherRS"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hi),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return 1,
    };
    MSG.set(msg_hwnd);
    aether_core::sync::bind_ui_thread();
    aether_core::trace::start();
    // Start kernel-authenticated Named Pipe for open requests (`\\.\pipe\aether-open`).
    crate::shell_ipc::start_open_pipe_server(msg_hwnd, WM_W12_OPEN);
    // Old `.prev` cleanup is deferred to T_START_TRIM (5 s post-boot) so logon paint stays instant.
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_CLOSE, MSGFLT_ALLOW, None) };
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_SETMODE, MSGFLT_ALLOW, None) };
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_PEEK, MSGFLT_ALLOW, None) };
    if WM_AETHER_SETTINGS.get() != 0 {
        let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_AETHER_SETTINGS.get(), MSGFLT_ALLOW, None) };
    }

    // tracking tooltip (TTF_TRACK), at most 360 px wide.
    let tip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WINDOW_STYLE(WS_POPUP.0 | TTS_NOPREFIX | TTS_ALWAYSTIP),
            0,
            0,
            0,
            0,
            Some(msg_hwnd),
            None,
            Some(hi),
            None,
        )
    }
    .ok();
    if let Some(tip_hwnd) = tip {
        TIP.set(tip_hwnd);
        let mut empty = [0u16; 1];
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE,
            hwnd: msg_hwnd,
            uId: 1,
            lpszText: PWSTR(empty.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(tip_hwnd, TTM_ADDTOOLW, None, Some(LPARAM(&ti as *const TTTOOLINFOW as isize)));
            SendMessageW(tip_hwnd, TTM_SETMAXTIPWIDTH, None, Some(LPARAM(s(360.0) as isize)));
        }
    }

    // the pills. PILLS[i].h is set here, not in create_pill.
    pills_ensure();
    let set_pill = |idx: i32| {
        let h = create_pill(idx);
        PILLS.borrow_mut()[idx as usize].h = h;
    };
    for i in 0..NBOTTOM {
        set_pill(i);
    }
    if !NOTCH_ON.get() {
        set_pill(P_CLOCK);
        set_pill(P_MEDIA);
    }
    set_pill(P_SYS);
    set_pill(P_CAL);

    // the glow window (light behind the dock).
    GLOW.set(hwnd_or_null(unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("AetherRSShellGlow"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hi),
            None,
        )
    }));

    // note icon, programs, clock, network, battery, USB, volume, menus.
    NOTE_ICON.borrow_mut().src = icon_from_parsing_name(NOTE_APP, icon_size());
    load_apps();
    // Index of programs: Start Menu folder messages, initial scan deferred 150 ms after taskbar paints.
    st_idx_register_notify();
    super::app_watch::start();
    set_timer(T_APPIDX_DEBOUNCE, 150);
    set_timer(T_APPIDX_POLL, APPIDX_POLL_MS);
    set_timer(T_FSSTART, 60_000);
    clock_update();
    net_init();
    net_update();
    battery_update();
    crate::features::usb::refresh(false);
    crate::features::printers::start(msg_hwnd);
    volume_attach();
    menu_icons();

    // shell hook and window events (WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS = 0 | 2).
    let _ = unsafe { RegisterShellHookWindow(msg_hwnd) };
    let fl: u32 = 0x0002;
    let hook = |lo: u32, hi_ev: u32| unsafe {
        SetWinEventHook(lo, hi_ev, None, Some(win_event_proc), 0, 0, fl)
    };
    HK_WEV_FG.set(hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND));
    HK_WEV_MIN.set(hook(22, 23)); // EVENT_SYSTEM_MINIMIZESTART..MINIMIZEEND
    HK_WEV_CLOAK.set(hook(0x8017, 0x8018)); // EVENT_OBJECT_CLOAKED..UNCLOAKED
    HK_WEV_LOC.set(hook(0x000A, EVENT_SYSTEM_MOVESIZEEND)); // EVENT_SYSTEM_MOVESIZESTART..MOVESIZEEND
    HK_WEV_LIFE.set(hook(0x8001, 0x8002)); // EVENT_OBJECT_DESTROY..SHOW
    kb_hook_start();
    crate::features::personal::reload();
    crate::features::look::icon_pack::reload();
    set_timer(T_START_TRIM, 5000);

    // shell mode or the Windows taskbar, dock, flyout, animation window, and the first view.
    if shell_mode {
        super::shell_mode::start();
    } else {
        crate::features::explorer_bar::hide_native_taskbar();
    }
    app_bar_register();
    FLY.set(crate::features::tray::create_flyout());
    ANIM_WND.set(hwnd_or_null(unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("AetherRSShellAnim"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hi),
            None,
        )
    }));
    crate::features::tray::create_host();
    refresh_windows();
    relayout();
    update_foreground(true);
    // Attach location-change hook to the initial foreground window immediately so fullscreen transitions
    // before the user switches windows don't wait for the first T_FGPOLL tick.
    super::core_c4::watch_place(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
    notch_create();
    super::popups::reload();
    arm_clock();
    super::away::watch(MSG.get());

    // timers (coalesced via SetCoalescableTimer to keep 5-min idle CPU <= 0.25% and Ring 2 off = 0 overhead).
    let ring2_on = NOTCH_ON.get() || WIDGETS.get();
    super::core_c1::set_timer_loose(T_STATUS, 15_000, 3_000);
    if ring2_on {
        set_timer(T_MEDIA, 3000);
        media_tick();
    }
    crate::features::net_watch::start();
    if NOTCH_ON.get() {
        super::notifications::start(MSG.get());
    }
    spawn_bg_app_update_reminder();
    if ring2_on {
        super::calendar_sync::init_and_sync();
    }
    super::nightlight::init();
    crate::features::wallpaper::live::sync();
    set_timer(T_TRIM, 4000);
    super::core_c1::set_timer_loose(T_FGPOLL, 2_000, 500);
    if SHELL_MODE.get() {
        super::core_c1::set_timer_loose(super::state::T_SNAP_HOVER, 140, 40);
    }
    super::core_c1::set_timer_loose(T_WALLPAPER, 60_000, 10_000);
    wall_watch_arm();
    // File search index starts lazily on first Start Search query (`fs_query`) to keep idle RAM & threads lean.

    // message loop.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // A frame for an animation that is over already
        if msg.message == WM_TIMER && !aether_core::anim::beat_taken(msg.hwnd, msg.wParam.0) {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let t0 = Instant::now();
            DispatchMessageW(&msg);
            let took = t0.elapsed();
            crate::log::note_stall(took, msg.hwnd, msg.message, msg.wParam.0);
            aether_core::trace::event(|| trace_line(&msg, took));
        }
    }
    log("exit: message loop done");

    // release the mutex; after "Switch to normal Windows" start explorer.exe.
    if let Some(m) = mtx {
        let _ = unsafe { CloseHandle(m) };
    }
    if EXPLORER_ON_EXIT.get() && unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
        let mut buf = [0u16; 260];
        let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
        let mut path = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        path.push_str("\\explorer.exe");
        let _ = unsafe {
            ShellExecuteW(None, w!("open"), pcw(&to_wide_z(&path)), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
        };
    }
    log("exit: wWinMain done");
    0
}

/// Opens the first-run Setup page once after initial installation without linking `aether_settings::model`.
fn open_setup_if_new() {
    if crate::reg::our_dword("SetupPending") == 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("first-setup".into()).stack_size(128 * 1024).spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        while unsafe { FindWindowW(w!("AetherRSSetup"), PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null()) {
            std::thread::sleep(Duration::from_secs(2));
        }
        if crate::reg::our_dword("SetupPending") != 0 {
            let exe = crate::log::exe_dir().join("aethersettings.exe");
            if exe.is_file() {
                let _ = std::process::Command::new(exe).arg("--page=setup").spawn();
            }
        }
    });
}

/// Runs the daily app-update reminder via `aethersettings.exe --bg-app-updates` so `aethershell.exe`
/// does not link the Windows Package Manager / winget client.
fn spawn_bg_app_update_reminder() {
    use std::os::windows::process::CommandExt;
    let _ = std::thread::Builder::new().name("app-reminder".into()).stack_size(192 * 1024).spawn(|| {
        std::thread::sleep(Duration::from_secs(5 * 60));
        loop {
            let enabled = aether_core::ini::IniStore::new()
                .get("updates", "appnotify")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .map(|n| n != 0)
                .unwrap_or(true);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let last = crate::reg::get_string(crate::reg::OUR_KEY, "LastAppUpdateCheck")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if enabled && aether_core::pe_info::update_reminder_due(now, last) {
                let exe = crate::log::exe_dir().join("aethersettings.exe");
                if exe.is_file()
                    && std::process::Command::new(exe)
                        .arg("--bg-app-updates")
                        .creation_flags(0x0800_0000)
                        .status()
                        .is_ok()
                {
                    if let Some(raw) = crate::reg::get_string(crate::reg::OUR_KEY, "PendingAppUpdateNotice") {
                        crate::reg::delete_value(crate::reg::OUR_KEY, "PendingAppUpdateNotice");
                        if let Some((title, body)) = raw.split_once('\t') {
                            if !title.is_empty() {
                                super::notifications::push(NtNotif {
                                    app: "Updates".into(),
                                    title: title.into(),
                                    body: body.into(),
                                    aumid: aether_core::pe_info::UPDATE_REMINDER_AUMID.into(),
                                    // SAFETY: only reads the tick counter.
                                    t: unsafe { GetTickCount64() },
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}
