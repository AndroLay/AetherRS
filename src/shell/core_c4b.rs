//! Sumber: aethershell.cpp:4531-5284 (OnTimer s.d. wWinMain). Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime. Pemilik: H04.
use super::prelude::*;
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
// PORT: RegisterShellHookWindow/DeregisterShellHookWindow ada di UI::WindowsAndMessaging (prelude).
use windows::Win32::UI::Shell::{ShellExecuteW, ABN_POSCHANGED};
// Impor tambahan untuk crash_filter dan w_win_main (port wWinMain, C++ 5108-5284).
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

// ---------------------------------------------------------------- OnTimer (C++ 4531-4579)

/// Refresh clock text, timer cadence, pills, desktop widget, notch, and open calendar immediately.
/// Triggered on `WM_TIMECHANGE`, `WM_SETTINGCHANGE` (`intl` / `TimeZoneInformation`), or wake from sleep.
pub fn clock_refresh_now() {
    clock_update();
    arm_clock();
    relayout();
    invalidate_pills(true, true);
    if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() {
        super::calendar::cal_today();
        invalidate_pan();
    }
    notch_invalidate();
}

/// Dispatch WM_TIMER (C++ OnTimer). `id` = nilai T_* (i32).
pub fn on_timer(id: i32) {
    match id {
        T_CLOCK => {
            let prev_len = (TIME_TZ.borrow().len(), DATE_SHORT.borrow().len(), TIME.borrow().len());
            clock_update();
            arm_clock();
            let cur_len = (TIME_TZ.borrow().len(), DATE_SHORT.borrow().len(), TIME.borrow().len());
            if !super::state::CLOCK_SEC.get() || cur_len != prev_len {
                relayout();
            } else {
                // Seconds tick with unchanged string width: repaint clock surfaces with zero relayout cost.
                invalidate_pills(true, false);
            }
            if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() && cur_len.1 != prev_len.1 {
                super::calendar::cal_today();
                invalidate_pan();
            }
            super::nightlight::tick_schedule();
            super::diag_ui::usage_tick();
            if let Some(msg) = super::cal_sync::poll_notch_reminder() {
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
                super::net_watch::on_change(was_net);
            }
            ch = battery_update() || ch;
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
            // Fase 4 Task 7: stopHosts= hanya mode shell; ikut tick 10 dtk ini (tanpa timer baru).
            stop_hosts_tick();
            super::widgets::widgets_on_status_tick();
            // Periodic background iCal sync every 15 minutes (90 x 10s, zero extra timers).
            {
                static CAL_SYNC_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let cn = CAL_SYNC_TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if cn >= 90 {
                    CAL_SYNC_TICKS.store(0, std::sync::atomic::Ordering::Relaxed);
                    super::cal_sync::sync_async();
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
            deactivate_native_start_processes();
        }
        T_PEEK => {
            kill_timer(T_PEEK);
            PEEK.set(false);
            apply_pills(false);
        }
        T_FGPOLL => {
            super::wallapps::side_tick();
            update_foreground(false);
            tray_check();
        }
        T_WALLPAPER => {
            mica_reload_wallpaper_if_changed(false, true);
        }
        T_FSSTART => {
            kill_timer(T_FSSTART);
            // Bring the list of file names up to date in a program of its own. Start's own index opens with the first search.
            let _ = std::thread::Builder::new().name("launch".into()).spawn(crate::pcindex::build_aside);
        }
        T_DIAG => diag_tick(),
        T_MINANIM => min_anim_step(),
        T_QUIET => {
            kill_timer(T_QUIET);
            QUIET.set(false); // akhir masa tenang: baca ulang fokus nyata
            update_foreground(true);
        }
        T_TRAYSYNC => {
            kill_timer(T_TRAYSYNC);
            TRAY_LOST.set(false);
            let _ = unsafe {
                SendNotifyMessageW(HWND_BROADCAST, WM_TASKBARCREATED.get(), WPARAM(0), LPARAM(0))
            };
        }
        T_MEDIA => {
            // Mode event: sekali jalan (baca ulang judul 1,5 detik setelah event); mode polling: tiap 3 detik.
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
            super::net_watch::on_timer();
        }
        T_ALLSCROLL => super::start_draw::all_apps_tick(),
        T_APPIDX_DEBOUNCE => {
            kill_timer(T_APPIDX_DEBOUNCE);
            st_idx_refresh_now();
        }
        T_APPIDX_POLL => st_idx_refresh_now(),
        T_REFRESH => {
            kill_timer(T_REFRESH);
            refresh_windows();
        }
        T_ANIM => anim_step(),
        T_TIP => tip_show(),
        T_SYSW => super::widgets::widgets_on_sample(),
        T_WGSEC => super::widgets::widgets_on_second(),
        T_NL => {
            if PANEL_OPEN.get() == PN_START {
                nl_api_refresh();
            } else {
                kill_timer(T_NL);
            }
        }
        T_NL_ICON => {
            kill_timer(T_NL_ICON);
            if PANEL_OPEN.get() == PN_START && !ST_NL_ICON_TRIED.get() {
                start_nl_icon_load(); // C++ StartNlIconLoad; port di start.rs
                if !PAN.get().0.is_null() {
                    let _ = w12_invalidate(PAN.get(), None, false);
                }
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- tombol Windows (C++ 4581-4703)
// Keputusan pengguna 2026-11-06. Kait keyboard tingkat rendah di thread sendiri, agar input tidak tertahan
// saat thread UI sibuk. Win tunggal dan Ctrl+Esc membuka/menutup Start AetherRS; Win+S membuka Start untuk pencarian.
// Kombinasi Win lainnya dan Ctrl/Shift/Alt+Win tetap ke Windows. Start bawaan ditahan pada pintasan yang dialihkan.

static KB_HOOK: crate::sync::AtomicHandle<HHOOK> = crate::sync::AtomicHandle::null();
static KB_THREAD: crate::sync::AtomicHandle<HANDLE> = crate::sync::AtomicHandle::null();
static KB_TID: crate::sync::AtomicU32Cell = crate::sync::AtomicU32Cell::new(0);
// Status Win; hanya dipakai thread kait (C++ g_winDown, g_winCombo, g_winSearch, g_winSSwallowed, g_ctrlEscPending).
static KB_WIN_DOWN: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_COMBO: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_SEARCH: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_SS_SWALLOWED: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_CTRL_ESC_PENDING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);

/// Pembungkus GetAsyncKeyState (C++ memakai `GetAsyncKeyState(vk) < 0` langsung).
#[inline]
fn ak(vk: u32) -> i16 {
    unsafe { GetAsyncKeyState(vk as i32) }
}

/// C++ KbMaskStartKey (4594-4602). Start OS terbuka saat Win dilepas bila tidak ada tombol lain tercatat;
/// VK 0xE8 (tak terpakai) dikirim sebagai pengganti. Input sintetis ini dilewatkan kait (dwExtraInfo = W12_KBSIG).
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

/// C++ KbHookProc (4604-4694). Berjalan di thread kait (kb_thread).
unsafe extern "system" fn kb_hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k: &KBDLLHOOKSTRUCT = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if k.dwExtraInfo != W12_KBSIG {
            // input sintetis milik shell sendiri dilewatkan (blok di atas)
            let vk = k.vkCode;
            let win = vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32;
            let msg = wp.0 as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;

            // Pulihkan status Win bila pelepasan Win tidak sampai ke kait (mis. Win+L: pelepasan terjadi di
            // desktop kunci). Tanpa ini, angka/panah/huruf pintasan tertelan sampai Win ditekan lagi.
            if KB_WIN_DOWN.get() && !win && ak(VK_LWIN.0 as u32) >= 0 && ak(VK_RWIN.0 as u32) >= 0 {
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
            }

            // Mode game (jendela depan fullscreen, Explorer masih shell): hanya tombol Win dan kombinasinya yang diproses.
            // Tombol lain, termasuk volume dan Ctrl+Esc, langsung diteruskan ke game/Windows tanpa logika shell.
            if GAME_FS.load(std::sync::atomic::Ordering::Relaxed) && !SHELL_MODE.get() && !win && !KB_WIN_DOWN.get() {
                return CallNextHookEx(Some(KB_HOOK.get()), code, wp, lp);
            }

            // Tombol volume: ditelan di sini agar OSD volume bawaan Windows tidak muncul. Perubahan volume
            // dilakukan shell (shell_app_command) dan ditampilkan di notch lewat WM_VOLCHG.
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
                let r = tasks_key(k, wp.0, KB_WIN_DOWN.get());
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
                KB_WIN_SS_SWALLOWED.set(false); // pulihkan bila Windows tidak mengirim pelepasan S sebelumnya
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
                // tekanan baru (bukan ulangan): status direset, termasuk bila pelepasan sebelumnya hilang (mis. Win+L)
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
                    // Pelepasan Win asli ditahan; penggantinya (0xE8 down/up + VK Win up) dikirim di sini.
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
                // Fase 5 Task 5 (ruling 5m): Win+Shift+S di mode shell.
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
                let shift_win = mods == 1 && matches!(vk, 0x4D | 0x25 | 0x27 | 0x52); // Win+Shift+M / Left / Right / R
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

/// C++ KbThread (4696-4703). WM_QUIT dari kb_hook_stop menghentikan loop pesan.
unsafe extern "system" fn kb_thread(_param: *mut c_void) -> u32 {
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), Some(HI.get()), 0).ok();
    KB_HOOK.set(hook.unwrap_or(HHOOK(std::ptr::null_mut())));
    let mut m: MSG = std::mem::zeroed();
    // Windows melepas kait LL diam-diam bila sekali saja melewati LowLevelHooksTimeout (mis. CPU penuh saat game).
    // Akibatnya tombol Win tidak lagi membuka Start. Kait dipasang ulang tiap 20 dtk saat Win tidak ditahan.
    let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(None, 0, 20_000, None);
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        // Jangan pasang ulang kait saat game fullscreen aktif (di luar mode shell) agar tidak memicu stutter/anti-cheat.
        let game_active = GAME_FS.load(std::sync::atomic::Ordering::Relaxed) && !SHELL_MODE.get();
        if m.message == windows::Win32::UI::WindowsAndMessaging::WM_TIMER && !KB_WIN_DOWN.get() && !game_active {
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
    if !KB_HOOK.get().0.is_null() {
        let _ = UnhookWindowsHookEx(KB_HOOK.get());
        KB_HOOK.set(HHOOK(std::ptr::null_mut()));
    }
    0
}

/// C++ KbHookStart (4705-4708): thread kait dinyalakan bila tombol Win dipakai atau mode shell aktif.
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

/// C++ KbHookStop (4710-4717).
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

// ---------------------------------------------------------------- Start native (C++ 4719-4786)

/// C++ DeactivateNativeStartProcesses (4727-4768). Di C, kFreezeNativeStart = false sehingga fungsi keluar
/// pada baris pertama. Port: no-op. Tidak ada NtSuspendProcess / SetProcessWorkingSetSize (deviasi terdokumentasi).
pub fn deactivate_native_start_processes() {}

/// C++ ResumeNativeStartProcesses (4770-4786). g_suspendedNativeCount selalu 0 karena tidak pernah dibekukan: no-op.
pub fn resume_native_start_processes() {}

// ---------------------------------------------------------------- StartFromKey (C++ 4788-4832)

/// Pembungkus InvalidateRect(g_pan, nullptr, FALSE) bila panel ada (lewat w12_invalidate: panel berlapis).
fn invalidate_pan() {
    let p = PAN.get();
    if !p.0.is_null() {
        let _ = w12_invalidate(p, None, false);
    }
}

/// C++ StartFromKey. Buka/tutup Start AetherRS di atas ikon Start dok; fallback: panel di tengah bawah layar.
/// `shortcut` = W12_STARTKEY_TOGGLE atau W12_STARTKEY_SEARCH (ui_logic.rs).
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
            mica_restore_wallpaper();
        }
        let _ = mica_reload_wallpaper_if_changed(false, false); // jika capture game gagal, wallpaper terbaru tetap dipakai
        MICA_FULLSCREEN_SNAPSHOT.set(mica_capture_fullscreen()); // satu sampel sebelum AetherRS muncul di atas game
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
            mica_restore_wallpaper();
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

// ---------------------------------------------------------------- Pemantau wallpaper (C++ 4834-4856)

static WALL_KEY: SyncCell<Cell<HKEY>> = SyncCell::new(Cell::new(HKEY(std::ptr::null_mut())));
static WALL_EV: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));
static WALL_WAIT: SyncCell<Cell<HANDLE>> = SyncCell::new(Cell::new(HANDLE(std::ptr::null_mut())));

/// C++ WallWatchCb: kunci registri berubah, kirim WM_W12_WALLCHG ke jendela utama.
unsafe extern "system" fn wall_watch_cb(_param: *mut c_void, _fired: bool) {
    let m = MSG.get();
    if !m.0.is_null() {
        let _ = PostMessageW(Some(m), WM_W12_WALLCHG, WPARAM(0), LPARAM(0));
    }
}

/// C++ WallWatchStop (4842-4847).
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

/// C++ WallWatchArm (4848-4856): pasang notifikasi sekali jalan untuk HKCU\Control Panel\Desktop.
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

// ---------------------------------------------------------------- Shutdown (C++ 4858-4891)

// ---------------------------------------------------------------- AppCmd (C++ 4893-4929)

/// `FAPPCOMMAND_MASK` (winuser.h), tidak ada di crate windows 0.61.3.
const FAPPCOMMAND_MASK_W12: u32 = 0xF000;

/// Pengganti makro `GET_APPCOMMAND_LPARAM` (`(short)HIWORD(lp) & ~FAPPCOMMAND_MASK`).
pub fn get_appcommand_lparam(lp: LPARAM) -> i32 {
    let hi = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    hi & !(FAPPCOMMAND_MASK_W12 as i32)
}

/// Pengganti makro `GET_DEVICE_LPARAM` (`HIWORD(lp) & FAPPCOMMAND_MASK`).
pub fn get_device_lparam(lp: LPARAM) -> u32 {
    (((lp.0 >> 16) & 0xFFFF) as u32) & FAPPCOMMAND_MASK_W12
}

/// Riwayat lompat lagu (C++ `s_at`, `s_n`) dan batas blokir (C++ `s_blockUntil`).
static APPCMD_AT: SyncCell<RefCell<Vec<Instant>>> = SyncCell::new(RefCell::new(Vec::new()));
static APPCMD_BLOCK: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));

/// Sumber: AppCmdSkipAllowed (C++ 4897-4915). Lebih dari 4 lompat dalam 10 dtk diblokir 60 dtk.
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

/// Sumber: ShellAppCommand (C++ 4917-4929). `true` = perintah ditelan (tidak diteruskan ke app lain).
pub fn shell_app_command(cmd: i32, dev: u32) -> bool {
    let src = if dev == FAPPCOMMAND_MOUSE {
        "appcommand-mouse"
    } else if dev == FAPPCOMMAND_OEM {
        "appcommand-oem"
    } else {
        "appcommand-tombol"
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
        super::qs::qs_toggle_mute();
        true
    } else if c == APPCOMMAND_MEDIA_PREVIOUSTRACK.0 {
        if app_cmd_skip_allowed() {
            media_cmd(0, src);
        } else {
            super::core_c2::media_log(0, "appcommand (diblokir)");
        }
        true
    } else if c == APPCOMMAND_MEDIA_PLAY_PAUSE.0 {
        media_cmd(1, src);
        true
    } else if c == APPCOMMAND_MEDIA_NEXTTRACK.0 {
        if app_cmd_skip_allowed() {
            media_cmd(2, src);
        } else {
            super::core_c2::media_log(2, "appcommand (diblokir)");
        }
        true
    } else {
        false
    }
}

/// Antre tombol volume ke thread UI (dipanggil dari kait keyboard dan roda pada pil volume).
pub fn vol_key_post(cmd: u32) {
    let _ = unsafe { PostMessageW(Some(MSG.get()), WM_W12_VOLKEY, WPARAM(cmd as usize), LPARAM(0)) };
}

/// The volume was scrolled on the taskbar: the next change also opens the icon's pop-up.
static VOL_WHEEL: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Roda mouse di pil volume: satu langkah per notch roda (sama seperti tombol volume, tanpa OSD Windows).
pub fn vol_wheel_post(up: bool) {
    VOL_WHEEL.set(true);
    vol_key_post(if up { APPCOMMAND_VOLUME_UP.0 } else { APPCOMMAND_VOLUME_DOWN.0 });
}

/// Hancurkan jendela bila ada lalu kosongkan handle-nya (pola C: `if (g_x) { DestroyWindow(g_x); g_x = nullptr; }`).
fn destroy_win(cell: &SyncCell<Cell<HWND>>) {
    let h = cell.get();
    if !h.0.is_null() {
        let _ = unsafe { DestroyWindow(h) };
        cell.set(HWND(std::ptr::null_mut()));
    }
}

/// C++ Shutdown. Urutan langkah sama dengan C. Dipanggil dari WM_DESTROY / akhir wWinMain.
pub fn shutdown_app() {
    log("exit: shutdown_app started");
    super::personal::stop();
    QUITTING.set(true);
    kill_timer(T_START_TRIM);
    kb_hook_stop();
    kill_timer(T_CLOCK);
    kill_timer(T_STATUS);
    kill_timer(T_MEDIA);
    kill_timer(T_FGPOLL);
    kill_timer(T_QUIET);
    kill_timer(T_WALLPAPER);
    wall_watch_stop();
    kill_timer(T_FSSTART);
    fs_stop(); // hentikan thread indeks berkas sebelum jendela dilepas (w12filesearch.rs)
    kill_timer(T_SYSW);
    kill_timer(T_NL);
    kill_timer(T_NL_ICON);
    nl_api_close();
    sys_release();
    for cell in [&HK_WEV_FG, &HK_WEV_MIN, &HK_WEV_CLOAK, &HK_WEV_LOC, &HK_WEV_LIFE] {
        let h = cell.get();
        if !h.0.is_null() {
            let _ = unsafe { UnhookWinEvent(h) };
            cell.set(HWINEVENTHOOK(std::ptr::null_mut()));
        }
    }
    let msg = MSG.get();
    if !msg.0.is_null() {
        let _ = unsafe { DeregisterShellHookWindow(msg) };
    }
    app_bar_remove();
    if SHELL_MODE.get() {
        shell_mode_stop(); // aetherboot menjalankan explorer.exe bila AetherRS ditutup pengguna
    } else {
        restore_native_taskbar();
    }
    resume_native_start_processes();
    notch_destroy();
    for p in PILLS.borrow_mut().iter_mut() {
        if !p.h.0.is_null() {
            let _ = unsafe { DestroyWindow(p.h) };
            p.h = HWND(std::ptr::null_mut());
        }
    }
    if !PAN.get().0.is_null() {
        PANEL_OPEN.set(-1); // -1 dulu: WM_ACTIVATE tidak memanggil panel_close
    }
    destroy_win(&PAN);
    destroy_win(&GLOW);
    destroy_win(&TRAY_HOST); // aplikasi kembali ke tray Explorer
    destroy_win(&FLY);
    min_anim_stop();
    destroy_win(&ANIM_WND);
    loop {
        let n = TRAY_ICONS.borrow().len();
        if n == 0 {
            break;
        }
        tray_remove(&mut TRAY_ICONS.borrow_mut(), n - 1);
    }
    volume_detach();
    *DEV_ENUM.borrow_mut() = None;
    let nn = NET_NOTIFY.get();
    if !nn.0.is_null() {
        let _ = unsafe { CancelMibChangeNotify2(nn) };
        NET_NOTIFY.set(HANDLE(std::ptr::null_mut()));
    }
    media_clear(); // juga melepas event sesi per-sesi (media_unhook)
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

// ---------------------------------------------------------------- MsgProc (C++ 4931-5080)

/// HSHELL_FLASH (0x8006) dan HSHELL_RUDEAPPACTIVATED (0x8004): tidak ada di crate windows 0.61.3,
/// jadi C++-nya didefinisikan sendiri (`#define`/literal). Di sini juga lokal.
const HSHELL_FLASH_W12: usize = 0x8006;
const HSHELL_RUDEAPPACTIVATED_W12: usize = 0x8004;

/// Struktur SHELLHOOKINFO milik C++ (wp == HSHELL_GETMINRECT): `hwnd` masukan, `rc` keluaran.
#[repr(C)]
pub struct ShellHookInfo {
    pub hwnd: HWND,
    pub rc: RECT,
}

/// Rect ikon dock untuk jendela `hwnd` (C++ HSHELL_GETMINRECT, 4938-4949).
/// Hanya item aplikasi di pill yang tampil. `NITEMS` membatasi loop seperti `g_nitems`.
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
        return Some(RECT {
            left: p.x + it.x as i32,
            top: p.y,
            right: p.x + (it.x + it.w) as i32,
            bottom: p.y + p.ht,
        });
    }
    None
}

/// String wide NUL-terminated dari LPARAM (WM_SETTINGCHANGE). Kosong bila pointer null.
fn lparam_wstr(lp: LPARAM) -> String {
    let p = lp.0 as usize as *const u16;
    if p.is_null() {
        return String::new();
    }
    // SAFETY: lp untuk WM_SETTINGCHANGE adalah string wide NUL-terminated dari sistem.
    unsafe {
        let mut n = 0usize;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

/// WM_SHELLHOOK selain AppCommand (C++ 4935-4961). Selalu mengembalikan LRESULT.
fn shell_hook_msg(wp: WPARAM, lp: LPARAM) -> LRESULT {
    if wp.0 == 5 /* HSHELL_GETMINRECT */ && lp.0 != 0 {
        let info = lp.0 as usize as *mut ShellHookInfo;
        // SAFETY: lp adalah SHELLHOOKINFO* dari sistem untuk HSHELL_GETMINRECT.
        let hwnd = unsafe { (*info).hwnd };
        return match min_rect_for(hwnd) {
            Some(rc) => {
                unsafe { (*info).rc = rc };
                LRESULT(1)
            }
            None => LRESULT(0),
        };
    }
    if wp.0 == HSHELL_FLASH_W12 {
        let target = lp.0;
        let mut flashed = false;
        for app in APPS.borrow_mut().iter_mut() {
            if !app.fg && app.wins.iter().any(|w| w.0 as isize == target) {
                app.flash = true;
                flashed = true;
            }
        }
        // C++ memanggil InvalidatePills per kecocokan; hasilnya sama dengan sekali di sini.
        // Dipanggil setelah borrow_mut APPS dilepas agar tidak terjadi BorrowMutError.
        if flashed {
            invalidate_pills(true, false);
        }
    } else if [
        HSHELL_WINDOWCREATED as usize,
        HSHELL_WINDOWDESTROYED as usize,
        HSHELL_WINDOWACTIVATED as usize,
        HSHELL_RUDEAPPACTIVATED_W12,
        HSHELL_WINDOWREPLACED as usize, // 13 (C++ literal)
        14,                             // HSHELL_WINDOWREPLACING (C++ literal)
        16,                             // HSHELL_MONITORCHANGED (C++ literal)
    ]
    .contains(&wp.0)
    {
        schedule_refresh();
    }
    LRESULT(0)
}

/// Window procedure utama shell (C++ MsgProc 4931-5080). Pesan terdaftar (WM_SHELLHOOK,
/// WM_TASKBARCREATED) dicek sebelum `match`, seperti di C, karena nilainya dinamis.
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
        if wp.0 == 0x5747 {
            super::widgets::wg_toggle_edit_mode();
            return LRESULT(1);
        }
        if wp.0 == 0x4347 {
            super::cal_sync::sign_in_async(super::cal_sync::CalProvider::Google);
            return LRESULT(1);
        }
        if wp.0 == 0x434D {
            super::cal_sync::sign_in_async(super::cal_sync::CalProvider::Microsoft);
            return LRESULT(1);
        }
        if wp.0 == 0x4358 {
            super::cal_sync::sign_out_all();
            return LRESULT(1);
        }
        settings_reload();
        return LRESULT(1);
    }

    let tbc_msg = WM_TASKBARCREATED.get();
    if tbc_msg != 0 && m == tbc_msg {
        // explorer dimulai ulang (C++ 4962-4974)
        let old = TRAY_WND.get();
        TRAY_WND.set(HWND(std::ptr::null_mut()));
        if !old.0.is_null() && tray_wnd() == old {
            // siaran kita sendiri (sinkron ikon tray): Explorer tidak berganti
            return LRESULT(0);
        }
        AB_REG.set(false);
        TRAY_PID.set(0);
        let host = TRAY_HOST.get();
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
        hide_native_taskbar();
        app_bar_register();
        let _ = unsafe { RegisterShellHookWindow(MSG.get()) };
        DESK_Z_DIRTY.set(true); // desktop baru: widget disisipkan ulang tepat di atasnya
        relayout();
        return LRESULT(0);
    }

    match m {
        WM_APPBAR => {
            if wp.0 == ABN_POSCHANGED as usize {
                app_bar_set_pos();
            }
            return LRESULT(0);
        }
        WM_W12_APPIDX => {
            // indeks aplikasi Start selesai dibangun (start.rs)
            st_idx_install(lp);
            return LRESULT(0);
        }
        WM_W12_STARTNOTIFY => {
            // perubahan folder Start Menu/AppsFolder (start.rs st_idx_register_notify); debounce lalu pindai ulang
            st_idx_notify_changed();
            return LRESULT(0);
        }
        WM_W12_FXHITS => {
            // hasil pencarian berkas; wp = generasi, lp = FsResult* (filesearch.rs)
            if unsafe { fs_accept_hits(wp.0 as i32, lp.0 as usize as *mut FsResult) } {
                ST_HITS_Q.borrow_mut().clear(); // paksa st_search menghitung ulang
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
            unsafe { nl_api_accept_result(wp, lp) };
            if PANEL_OPEN.get() == PN_START {
                invalidate_pan();
            }
            return LRESULT(0);
        }
        WM_W12_RADIO => {
            // status radio Wi-Fi/Bluetooth (qs.rs)
            qs_radio_notify(wp, lp);
            super::widgets::widgets_on_radio();
            return LRESULT(0);
        }
        WM_W12_WLAN => {
            // daftar jaringan Wi-Fi (flyout.rs)
            wifi_wlan_notify(lp.0);
            return LRESULT(0);
        }
        WM_W12_MEDIAEV => {
            // sesi/status/judul media berubah
            media_event();
            invalidate_pills(false, true);
            return LRESULT(0);
        }
        WM_W12_NOTIF => {
            // notifikasi Windows baru -> kartu notch
            super::notif_worker::deliver();
            return LRESULT(0);
        }
        WM_W12_VOLKEY => {
            // tombol volume dari kait keyboard / roda (lihat kb_hook_proc)
            shell_app_command(wp.0 as i32, FAPPCOMMAND_OEM);
            return LRESULT(0);
        }
        WM_W12_LYRIC => {
            // lirik lagu aktif sudah diambil (lyrics.rs): gambar ulang pulau/notch & widget Now Playing
            super::notch::notch_invalidate();
            invalidate_pills(false, true);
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
        WM_W12_OPENREST => {
            super::hotkeys::open_rest_deliver();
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
        WM_TIMER => {
            on_timer(wp.0 as i32);
            return LRESULT(0);
        }
        WM_VOLCHG => {
            let (pv, pm) = (VOL.get(), MUTE.get());
            MUTE.set(wp.0 != 0);
            VOL.set(lp.0 as i32);
            invalidate_pills(true, false);
            if PANEL_OPEN.get() >= 0 {
                invalidate_pan();
            }
            tip_refresh(IT_VOL, VOL_WHEEL.replace(false));
            super::widgets::widgets_on_volume();
            notch_volume(pv, pm); // HUD volume di notch (tambahan OSD Windows)
            return LRESULT(0);
        }
        super::cliphist::WM_CLIPBOARDUPDATE => {
            // Riwayat clipboard (Win+V): simpan teks yang baru disalin (cliphist.rs)
            super::cliphist::ch_on_update();
            return LRESULT(0);
        }
        WM_HOTKEY => {
            // Win+Alt+N: notch; selain itu pintasan mode shell (hotkeys.rs)
            if wp.0 == NT_HOTKEY as usize {
                notch_hotkey();
            } else {
                hotkey_run(wp.0 as i32);
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND => {
            // SC_TASKLIST: tombol Windows yang tidak terlihat kait (jendela admin fokus)
            if SHELL_MODE.get() && ((wp.0 as u32) & 0xFFF0) == SC_TASKLIST {
                hk_task_list();
                return LRESULT(0);
            }
        }
        WM_W12_UWPHOST => {
            super::uwp_host::uwp_host_on_message(wp, lp);
            return LRESULT(0);
        }
        WM_W12_SLIDESHOW => {
            super::slideshow::slideshow_on_message(wp, lp);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA if lp.0 != 0 => {
            // "Open this target" from another AetherRS program (crate::shell_ipc). Handled after the sender
            // returns (posted to ourselves), so a slow ShellExecute never blocks it.
            let cds = &*(lp.0 as usize as *const windows::Win32::System::DataExchange::COPYDATASTRUCT);
            if cds.dwData == crate::shell_ipc::OPEN_TAG && cds.cbData >= 4 && !cds.lpData.is_null() {
                let n = (cds.cbData / 2) as usize;
                let target = from_wide(std::slice::from_raw_parts(cds.lpData as *const u16, n));
                if !target.trim().is_empty() {
                    let raw = Box::into_raw(Box::new(target));
                    if PostMessageW(Some(h), WM_W12_OPEN, WPARAM(0), LPARAM(raw as isize)).is_err() {
                        drop(Box::from_raw(raw));
                    }
                    return LRESULT(1);
                }
            }
            return LRESULT(0);
        }
        WM_W12_OPEN => {
            if lp.0 != 0 {
                // SAFETY: lp comes from Box::into_raw in the WM_COPYDATA handler above.
                let target: String = *Box::from_raw(lp.0 as usize as *mut String);
                log(&format!("open request from another AetherRS program: {}", target.chars().take(80).collect::<String>()));
                match target.trim() {
                    "aether:switch-full-shell" => crate::shell::hotkeys::normal_switch_to_shell(),
                    "aether:switch-explorer" => crate::shell::hotkeys::shell_switch_to_windows(None),
                    _ => shell_open(&target),
                }
            }
            return LRESULT(0);
        }
        WM_W12_NEEDEXP => {
            // DEVIASI: C++ mengirim wchar_t*; Rust mengirim Box<String> mentah (hotkeys.rs:164-169).
            // Penerima WAJIB mengambil alih kepemilikan dengan Box::from_raw.
            if lp.0 != 0 {
                let s: String = *unsafe { Box::from_raw(lp.0 as usize as *mut String) };
                if wp.0 == 1 {
                    crate::shell::hotkeys::hk_temp_explorer(s);
                } else {
                    hk_need_explorer(s);
                }
            }
            return LRESULT(0);
        }
        WM_NETCHG => {
            let was = NET.get();
            if net_update() {
                super::net_watch::on_change(was);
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
        WM_POWERBROADCAST => {
            let ev = wp.0 as u32;
            if ev == PBT_APMRESUMEAUTOMATIC || ev == PBT_APMRESUMESUSPEND {
                hide_native_taskbar();
                deactivate_native_start_processes();
                clock_update();
                arm_clock();
                relayout();
                app_bar_set_pos();
                update_foreground(true);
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
                // kecerahan layar berubah: HUD di notch
                notch_power(lp);
            }
            return LRESULT(1);
        }
        WM_DEVICECHANGE => {
            // volume USB tiba/dilepas (broadcast ke jendela top-level)
            let ev = wp.0 as u32;
            if ev != DBT_DEVICEARRIVAL && ev != DBT_DEVICEREMOVECOMPLETE {
                return LRESULT(1);
            }
            if lp.0 == 0 {
                return LRESULT(1);
            }
            // SAFETY: lp untuk DBT_DEVICEARRIVAL/REMOVECOMPLETE adalah DEV_BROADCAST_HDR* dari sistem.
            let devtype = unsafe { (*(lp.0 as usize as *const DEV_BROADCAST_HDR)).dbch_devicetype };
            if devtype.0 != DBT_DEVTYP_VOLUME.0 {
                return LRESULT(1);
            }
            let had = USB_COUNT.get() > 0;
            usb_refresh(ev == DBT_DEVICEARRIVAL);
            if had != (USB_COUNT.get() > 0) {
                relayout();
            } else {
                invalidate_pills(true, false);
            }
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE => {
            // A mode change can re-create the desktop stack; re-insert the widget pills above it.
            DESK_Z_DIRTY.set(true);
            relayout();
            app_bar_set_pos();
            if MICA_FULLSCREEN_SNAPSHOT.get() {
                mica_restore_wallpaper();
            } else {
                mica_reload_wallpaper_if_changed(true, false);
            }
            update_foreground(true);
            notch_invalidate();
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMECHANGE => {
            // Instant update whenever the user or Windows Settings changes time or time zone.
            clock_refresh_now();
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            // Personalization tidak selalu mengirim SPI_SETDESKWALLPAPER
            let s = lparam_wstr(lp);
            if s.eq_ignore_ascii_case("intl")
                || s.eq_ignore_ascii_case("TimeZoneInformation")
                || (wp.0 == 0 && s.is_empty())
            {
                clock_refresh_now();
            }
            if wp.0 == SPI_SETDESKWALLPAPER.0 as usize || s == "Control Panel\\Desktop" {
                DESK_Z_DIRTY.set(true); // new wallpaper window may sit above the widget pills
                super::slideshow::slideshow_refresh(); // picture chosen or background type changed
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
                    load_theme(); // tema gelap/terang ikut Windows
                } else {
                    load_accent_colors(); // aksen tetap mengikuti Windows walau tema dikunci
                    // Transparency effects is announced the same way; load_theme above already reloads the glass.
                    mica_reload_wallpaper_if_changed(true, false);
                }
                GLOW_DIRTY.set(true);
                invalidate_pills(true, true);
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
        WM_W12_SHELLKEY => {
            shell_key_ex(wp.0 as i32, lp.0 as u32);
            return LRESULT(0);
        }
        WM_W12_TASKMGR => {
            crate::apps::launch_taskmgr(None);
            return LRESULT(0);
        }
        WM_W12_DIAG => {
            diag_start(wp.0 as i32, lp.0 as i32);
            return LRESULT(0);
        }
        WM_W12_WALLCHG => {
            // pasang ulang dulu, lalu muat ulang
            wall_watch_arm();
            super::slideshow::slideshow_refresh();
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
// Crash filter dan helper kelas jendela (port CrashFilter, C++ 5083-5106, dan
// pendaftaran kelas di wWinMain, C++ 5179-5202).
// ---------------------------------------------------------------------------

/// Port `CrashFilter` (C++ 5083-5106): tulis crash.log (append, UTF-8), hentikan proses start
/// native, lalu tampilkan lagi taskbar native agar shell tidak hilang saat crash.
pub unsafe extern "system" fn crash_filter(ep: *const EXCEPTION_POINTERS) -> i32 {
    use std::io::Write as _;
    // Kode dan alamat exception (C++ 5089-5092).
    let (has_rec, code, addr) = if !ep.is_null() && !(*ep).ExceptionRecord.is_null() {
        let rec = (*ep).ExceptionRecord;
        (true, (*rec).ExceptionCode.0 as u32, (*rec).ExceptionAddress as usize)
    } else {
        (false, 0u32, 0usize)
    };
    let base = GetModuleHandleW(PCWSTR::null()).map(|h| h.0 as usize).unwrap_or(0);
    let rva = if has_rec { addr.wrapping_sub(base) } else { 0 };
    // PORT: napps/media memakai -1 bila RefCell sedang dipinjam (C++ membaca g_napps/g_media langsung).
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
    // Sama dengan C++: path = g_dir + "\\crash.log", OPEN_ALWAYS + FILE_APPEND_DATA.
    let path = format!("{}\\crash.log", dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
    crash_recover();
    EXCEPTION_EXECUTE_HANDLER
}

/// Pemulihan bersama untuk CrashFilter dan panic hook: hentikan proses start, kembalikan tray dan jendela Explorer.
unsafe fn crash_recover() {
    resume_native_start_processes();
    let th = TRAY_HOST.get();
    if !th.0.is_null() {
        let _ = DestroyWindow(th);
    }
    let tray = tray_wnd();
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

/// Prosedur jendela default untuk kelas glow (C++ 5198-5199).
pub unsafe extern "system" fn glow_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

/// Daftarkan kelas jendela (pola `pill_class_register`). Gagal diam-diam seperti C++ (`RegisterClassExW` tanpa cek).
pub fn reg_class(name: PCWSTR, proc_: WNDPROC, style: WNDCLASS_STYLES, cursor: bool) {
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = style;
    wc.lpfnWndProc = proc_;
    wc.hInstance = HI.get();
    wc.lpszClassName = name;
    if cursor {
        if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = c;
        }
    }
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// Jendela pesan AetherRSShell yang sudah berjalan (C++ `FindWindowW(L"AetherRSShellMsg", nullptr)`); null bila tidak ada.
pub fn find_msg_window() -> HWND {
    unsafe { FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()) }.unwrap_or(HWND(std::ptr::null_mut()))
}

/// HWND dari hasil pembuatan jendela; null bila gagal (C++ hanya memeriksa nilai null).
fn hwnd_or_null(r: windows::core::Result<HWND>) -> HWND {
    r.unwrap_or(HWND(std::ptr::null_mut()))
}

// ---------------------------------------------------------------------------
// wWinMain (port, C++ 5108-5284).
// ---------------------------------------------------------------------------

/// Titik masuk shell (port `wWinMain`). Kembalian = kode keluar proses:
/// 0 = selesai / perintah diteruskan ke instans lain; 1 = gagal inisialisasi / shell tidak berjalan (diag);
/// 2 = argumen --diag-cycle tidak valid.
pub fn w_win_main() -> i32 {
    // C++ 5110-5111: g_hi dan filter crash.
    let hi = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map(|h| HINSTANCE(h.0))
        .unwrap_or(HINSTANCE(std::ptr::null_mut()));
    HI.set(hi);
    let _ = unsafe { SetUnhandledExceptionFilter(Some(crash_filter)) };
    // Panic Rust tidak lewat UnhandledExceptionFilter (mis. panic di thread utama). Catat baris "shell panic"
    // ke crash.log dengan format yang sama, lalu pulihkan shell seperti CrashFilter. Hook bawaan tetap dipanggil.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write as _;
        let dir = DIR.try_borrow().map(|d| String::clone(&d)).unwrap_or_default();
        // SAFETY: GetLocalTime tidak punya prasyarat selain berjalan di thread proses ini.
        let st = unsafe { GetLocalTime() };
        let msg = format!("{info}").replace('\r', "").replace('\n', " | ");
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} shell panic {}\r\n",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, msg
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{}\\crash.log", dir)) {
            let _ = f.write_all(line.as_bytes());
        }
        // SAFETY: pemulihan memakai handle jendela milik proses ini; dipanggil dari hook panic.
        unsafe { crash_recover() };
        prev_hook(info);
    }));

    // PORT: C++ memakai lpCmdLine. Di sini argumen digabung spasi; tanda kutip asli tidak dipertahankan.
    let cmd_str: String = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<String>>()
        .join(" ");
    let cmd_w = to_wide_z(&cmd_str);
    let has = |flag: &str| cmd_str.contains(flag);

    // C++ 5112-5117: --mode segmented|dock|classic mengganti mode pada instans yang berjalan.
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
    // C++ 5118-5122: --peek.
    if has("--peek") {
        let w = find_msg_window();
        if !w.0.is_null() {
            let _ = unsafe { PostMessageW(Some(w), WM_PEEK, WPARAM(0), LPARAM(0)) };
        }
        return 0;
    }
    // C++ 5123-5130: --exit menunggu hingga jendela pesan tertutup (maks. 50 x 100 ms).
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
    // C++ 5133-5143: --diag-cycle. Kode keluar: 0 terkirim; 1 shell tidak berjalan; 2 argumen tidak valid.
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
    // C++ 5144-5145: instans tunggal.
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
        // PORT: log tambahan (2026-11-14) agar boot.log menunjukkan sebab mode shell tidak aktif.
        log("--shell ignored: Progman (Explorer) is still running after 2500 ms; running without shell mode");
    }

    // C++ 5149-5154: DPI dan folder program.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let dpi = unsafe { GetDpiForSystem() } as i32;
    DPI.set(dpi);
    // PORT: C++ memakai GetModuleFileNameW + PathRemoveFileSpecW; di sini current_exe().parent().
    let dir: String = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
        .unwrap_or_default();
    *INI.borrow_mut() = format!("{}\\settings.ini", dir);
    *APPS_TXT.borrow_mut() = format!("{}\\apps.txt", dir);
    *DIR.borrow_mut() = dir;

    // C++ 5156-5159: WinRT, AUMID (GetApplicationUserModelId dari kernel32).
    let _ = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) };
    if let Ok(k32) = unsafe { GetModuleHandleW(w!("kernel32.dll")) } {
        let f = unsafe {
            GetProcAddress(k32, PCSTR(b"GetApplicationUserModelId\0".as_ptr()))
        };
        let pfn = unsafe { std::mem::transmute::<FARPROC, Option<PfnGetAppUserModelId>>(f) };
        PFN_GET_APP_USER_MODEL_ID.set(pfn);
    }
    // PORT: C++ memuat CreateStreamOverRandomAccessStream lewat LoadLibrary (shcore.dll). Rust mengimpornya
    // langsung (core_c1.rs:109), jadi tidak ada pointer fungsi yang perlu diisi di sini.

    // C++ 5160-5164: kontrol umum dan faktori D2D/DirectWrite/WIC.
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
    // C++ 5165: tanpa faktori atau target, shell berhenti dengan kode 1.
    let have = D2D.borrow().is_some() && DW.borrow().is_some() && WIC.borrow().is_some();
    if !have || !create_target() {
        return 1;
    }

    // C++ 5166-5171: pengaturan, tema, dan format.
    load_settings();
    // Keep the AetherRS apps' file-handler registration in step with settings.ini (no-op when unchanged).
    std::thread::spawn(crate::apps::sync);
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

    // C++ 5175-5204: kelas jendela. Kursor mengikuti C++: kelas Msg tanpa kursor (wc = {}), kelas lain dengan panah.
    // PORT: kelas "AetherRSShellPill" didaftar di create_pill (idempoten), bukan di sini.
    reg_class(w!("AetherRSShellMsg"), Some(msg_proc), WNDCLASS_STYLES(0), false);
    reg_class(w!("AetherRSShellFlyout"), Some(flyout_proc), CS_DBLCLKS, true);
    reg_class(w!("AetherRSShellAnim"), Some(anim_wnd_proc), WNDCLASS_STYLES(0), true);
    reg_class(w!("Shell_TrayWnd"), Some(tray_host_proc), WNDCLASS_STYLES(0), true);
    reg_class(w!("AetherRSShellGlow"), Some(glow_proc), WNDCLASS_STYLES(0), true);
    reg_class(w!("AetherRSShellPanel"), Some(panel_proc), WNDCLASS_STYLES(0), true);

    // C++ 5205-5209: jendela pesan dan filter pesan (agar perintah dari proses biasa tetap diterima).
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
    let _ = crate::log::cleanup_prev_binaries();
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_CLOSE, MSGFLT_ALLOW, None) };
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_SETMODE, MSGFLT_ALLOW, None) };
    let _ = unsafe { ChangeWindowMessageFilterEx(msg_hwnd, WM_PEEK, MSGFLT_ALLOW, None) };

    // C++ 5211-5218: tooltip pelacak (TTF_TRACK) dan lebar maksimum 360 px.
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

    // C++ 5219-5225: pil. Penugasan PILLS[i].h dilakukan di sini (bukan di create_pill), seperti C++.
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

    // C++ 5226-5227: jendela glow (cahaya di belakang dok).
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

    // C++ 5229-5237: ikon catatan, aplikasi, jam, jaringan, baterai, USB, volume, menu.
    NOTE_ICON.borrow_mut().src = icon_from_parsing_name(NOTE_APP, icon_size());
    load_apps();
    // Indeks aplikasi: pemberitahuan folder Start Menu, pemindaian awal, dan pemindaian berkala (start.rs, 2026-11-24).
    st_idx_register_notify();
    st_idx_refresh_now();
    set_timer(T_APPIDX_POLL, APPIDX_POLL_MS);
    set_timer(T_FSSTART, 60_000);
    clock_update();
    net_init();
    net_update();
    battery_update();
    usb_refresh(false);
    volume_attach();
    menu_icons();

    // C++ 5239-5245: shell hook dan hook event jendela (WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS = 0 | 2).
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
    super::personal::reload();
    set_timer(T_START_TRIM, 5000);

    // C++ 5247-5259: mode shell atau taskbar native, dok, flyout, jendela animasi, dan tampilan awal.
    if shell_mode {
        shell_mode_start();
    } else {
        hide_native_taskbar();
    }
    app_bar_register();
    FLY.set(create_flyout());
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
    tray_host_create();
    refresh_windows();
    relayout();
    update_foreground(true);
    notch_create();
    arm_clock();

    // C++ 5260-5267: timer.
    set_timer(T_STATUS, 10000);
    set_timer(T_MEDIA, 3000);
    media_tick();
    super::net_watch::start();
    super::notif_worker::start(MSG.get());
    crate::updates::start_reminder(
        || ini_int("updates", "appnotify", 1) != 0,
        |title, body| {
            super::notif_worker::push(NtNotif {
                app: "Updates".into(),
                title,
                body,
                aumid: crate::updates::REMINDER.into(),
                // SAFETY: only reads the tick counter.
                t: unsafe { windows::Win32::System::SystemInformation::GetTickCount64() },
                ..Default::default()
            })
        },
    );
    super::cal_sync::init_and_sync();
    super::nightlight::init();
    set_timer(T_TRIM, 4000);
    set_timer(T_FGPOLL, 500);
    set_timer(T_WALLPAPER, 15000);
    wall_watch_arm();
    // File search index starts lazily on first Start Search query (`fs_query`) to keep idle RAM & threads lean.

    // C++ 5269-5273: loop pesan.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            let t0 = Instant::now();
            DispatchMessageW(&msg);
            crate::log::note_stall(t0.elapsed(), msg.message, msg.wParam.0);
        }
    }
    log("exit: message loop done");

    // C++ 5274-5282: lepas mutex; bila "Beralih ke Windows biasa", jalankan explorer.exe.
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
