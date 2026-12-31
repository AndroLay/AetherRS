//! The start and the end of the shell, and the loop in between.

use std::time::Instant;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::NetworkManagement::IpHelper::CancelMibChangeNotify2;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};
use windows::Win32::UI::Controls::{ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::core::PCSTR;
use aether_shell_rt::bar::{ANIM_WND, FLY, GLOW, NOTE_APP, PAN, PANEL_OPEN, PILLS};
use aether_shell_rt::battery::battery_update;
use aether_shell_rt::clock::clock_update;
use aether_shell_rt::drawing::{D2D, DW, WIC, create_formats, create_target};
use aether_shell_rt::icons::{icon_from_parsing_name, icon_size};
use aether_shell_rt::ids::{
    T_APPIDX_DEBOUNCE, T_APPIDX_POLL, T_CLOCK, T_FGPOLL, T_FSSTART, T_MEDIA, T_MEDIA_FAST, T_NL, T_NL_ICON, T_QUIET, T_START_TRIM,
    T_STATUS, T_SYSW, T_TRIM, T_WALLPAPER,
};
use aether_shell_rt::network::{NET_NOTIFY, net_init, net_update};
use aether_shell_rt::notch::{notch_create, notch_destroy};
use aether_shell_rt::prefs::{MODE, NOTCH_HUD, NOTCH_ON, WIDGETS};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{NOTE_ICON, load_apps};
use aether_shell_rt::session::{
    APPS_TXT, DIR, EXPLORER_ON_EXIT, INI, QUITTING, SHELL_MODE, WM_AETHER_SETTINGS, WM_SHELLHOOK, WM_TASKBARCREATED,
};
use aether_shell_rt::settings::{load_settings, save_settings};
use aether_shell_rt::sys_metrics::sys_release;
use aether_shell_rt::theme::load_theme;
use aether_shell_rt::volume::{DEV_ENUM, volume_attach, volume_detach};
use aether_shell_rt::widgets::widgets_load;
use aether_shell_rt::win::{DPI, HI, MSG, kill_timer, set_timer};
use aether_shell_rt::window_identity::{PFN_GET_APP_USER_MODEL_ID, PfnGetAppUserModelId};
use crate::features::start::{APPIDX_POLL_MS, st_idx_register_notify};
use crate::features::wallpaper::settings_watch::{wall_watch_arm, wall_watch_stop};
use super::hooks::arm_clock;
use super::own_windows::destroy_win;
use super::settings_helper::{open_setup_if_new, spawn_bg_app_update_reminder};

/// What woke the shell, for a recording (`aether_core::trace`): the kind of window, the message, the timer.
fn trace_line(m: &MSG, took: std::time::Duration) -> String {
    let mut b = [0u16; 64];
    // SAFETY: b is an output buffer; a window that is gone gives no name.
    let n = unsafe { GetClassNameW(m.hwnd, &mut b) }.max(0) as usize;
    let timer = if m.message == WM_TIMER { m.wParam.0 } else { 0 };
    format!("wake;class={};msg={:#x};timer={timer};us={}", String::from_utf16_lossy(&b[..n]), m.message, took.as_micros())
}

/// Shuts the shell down, from WM_DESTROY or at the end of the main function. The order of the steps matters.
pub fn shutdown_app() {
    log("exit: shutdown_app started");
    crate::features::personal::stop();
    crate::features::look::icon_pack::stop();
    QUITTING.set(true);
    super::nightlight::end();
    kill_timer(T_START_TRIM);
    super::keyboard_hook::kb_hook_stop();
    crate::features::signs::stop();
    kill_timer(T_CLOCK);
    kill_timer(T_STATUS);
    kill_timer(T_MEDIA);
    kill_timer(T_FGPOLL);
    kill_timer(aether_shell_rt::ids::T_SNAP_HOVER);
    crate::features::snap::hover::snap_flyout_hide();
    kill_timer(T_QUIET);
    kill_timer(T_WALLPAPER);
    wall_watch_stop();
    kill_timer(T_FSSTART);
    crate::features::start::stop_file_search();
    kill_timer(T_SYSW);
    kill_timer(T_NL);
    kill_timer(T_NL_ICON);
    crate::features::nectarlink::close();
    sys_release();
    super::window_events::stop();
    crate::features::printers::stop();
    let msg = MSG.get();
    if !msg.0.is_null() {
        let _ = unsafe { DeregisterShellHookWindow(msg) };
    }
    crate::features::dock::room::app_bar_remove();
    if SHELL_MODE.get() {
        aether_shell_core::takeover::handlers::give_back();
        super::shell_mode::stop(); // aetherboot starts explorer.exe when the user closed AetherRS
    } else {
        crate::features::explorer_bar::restore_native_taskbar();
    }
    super::notifications::save_now();
    super::calendar_sync::save_looked();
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
    crate::features::dock::minimize::min_anim_stop();
    destroy_win(&ANIM_WND);
    crate::features::tray::forget_icons();
    volume_detach();
    *DEV_ENUM.borrow_mut() = None;
    let nn = NET_NOTIFY.get();
    if !nn.0.is_null() {
        let _ = unsafe { CancelMibChangeNotify2(nn) };
        NET_NOTIFY.set(HANDLE(std::ptr::null_mut()));
    }
    crate::features::dock::media::media_clear(); // also removes the events of each session (media_unhook)
    log("exit: shutdown_app done");
}

/// The shell's entry point. The exit code: 0 = done, or the command was passed to a running instance; 1 = it couldn't
/// start, or no shell is running (diag); 2 = invalid --diag-cycle arguments.
pub fn w_win_main() -> i32 {
    super::calls::install();
    // instance handle and crash filter.
    let hi = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map(|h| HINSTANCE(h.0))
        .unwrap_or(HINSTANCE(std::ptr::null_mut()));
    HI.set(hi);
    super::crash::watch();

    let (cmd_str, cmd_mode) = match super::command_line::read() {
        Ok(c) => c,
        Err(code) => return code,
    };
    let has = |flag: &str| cmd_str.contains(flag);
    // only one instance.
    let mtx = unsafe { CreateMutexW(None, false, w!("AetherRSShellSingleInstance")) }.ok();
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    let shell_mode = super::shell_mode::free_to_start(has("--shell"));
    SHELL_MODE.set(shell_mode);

    prepare_process();
    // without the factories or a target the shell ends with code 1.
    if !start_graphics() {
        return 1;
    }

    // settings, theme and formats.
    crate::features::look::trial::finish_old(); // before the settings are read
    open_setup_if_new();
    crate::envs::refresh();
    crate::features::dock::per_screen::follow();
    load_settings();
    // Keep the AetherRS apps' file-handler registration in step with settings.ini (no-op when unchanged).
    aether_core::background::aside("handlers", move || {
        aether_shell_core::programs::apps::sync();
        aether_shell_core::takeover::handlers::sync(shell_mode);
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

    super::own_windows::register_classes();
    let Some(msg_hwnd) = super::own_windows::make_message_window(hi) else { return 1 };
    super::own_windows::make_tooltip(hi, msg_hwnd);
    super::own_windows::make_pills();
    super::own_windows::make_glow(hi);

    // note icon, programs, clock, network, battery, USB, volume, menus.
    NOTE_ICON.borrow_mut().src = icon_from_parsing_name(NOTE_APP, icon_size());
    load_apps();
    // Index of programs: Start Menu folder messages, initial scan deferred 150 ms after taskbar paints.
    st_idx_register_notify();
    crate::features::start::watch_programs();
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
    crate::features::dock::menus::menu_icons();

    // SAFETY: our own window; the shell hook messages come to `msg_proc`.
    let _ = unsafe { RegisterShellHookWindow(msg_hwnd) };
    super::window_events::start();
    super::keyboard_hook::kb_hook_start();
    crate::features::personal::reload();
    crate::features::look::icon_pack::reload();
    set_timer(T_START_TRIM, 5000);

    // shell mode or the Windows taskbar, dock, flyout, animation window, and the first view.
    if shell_mode {
        super::shell_mode::start();
    } else {
        crate::features::explorer_bar::hide_native_taskbar();
    }
    crate::features::dock::room::app_bar_register();
    FLY.set(crate::features::tray::create_flyout());
    super::own_windows::make_anim_window(hi);
    crate::features::tray::create_host();
    crate::features::dock::programs::refresh_windows();
    crate::features::dock::place::relayout();
    super::foreground::update_foreground(true);
    // Attach location-change hook to the initial foreground window immediately so fullscreen transitions
    // before the user switches windows don't wait for the first T_FGPOLL tick.
    super::window_events::watch_place(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() });
    notch_create();
    super::popups::reload();
    arm_clock();
    super::away::watch(MSG.get());

    start_timers();
    message_loop();
    log("exit: message loop done");

    // release the mutex; after "Switch to normal Windows" start explorer.exe.
    if let Some(m) = mtx {
        let _ = unsafe { CloseHandle(m) };
    }
    explorer_after_exit();
    log("exit: wWinMain done");
    0
}

/// Sharp on every screen, the program folder, and WinRT.
fn prepare_process() {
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
        // SAFETY: the documented type of GetApplicationUserModelId; no address becomes None.
        let pfn = unsafe { std::mem::transmute::<FARPROC, Option<PfnGetAppUserModelId>>(f) };
        PFN_GET_APP_USER_MODEL_ID.set(pfn);
    }
}

/// Common controls and the Direct2D, DirectWrite and WIC factories. False: there is nothing to draw with.
fn start_graphics() -> bool {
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
    let have = D2D.borrow().is_some() && DW.borrow().is_some() && WIC.borrow().is_some();
    have && create_target()
}

/// Reads the song that plays while something on the screen can show it. Also after a change of the settings.
pub fn follow_song() {
    if NOTCH_ON.get() || WIDGETS.get() || super::widgets::bar_live(crate::bar_plan::Part::Music) {
        set_timer(T_MEDIA, 3000);
        crate::features::dock::media::media_tick();
    } else {
        kill_timer(T_MEDIA);
        kill_timer(T_MEDIA_FAST);
    }
}

/// Everything that runs by itself from now on.
fn start_timers() {
    // timers (coalesced via SetCoalescableTimer to keep 5-min idle CPU <= 0.25%).
    aether_shell_rt::win::set_timer_loose(T_STATUS, 15_000, 3_000);
    follow_song();
    crate::features::net_watch::start();
    // The notch only decides where these are shown. Without it they come as cards.
    super::notifications::start(MSG.get());
    spawn_bg_app_update_reminder();
    super::calendar_sync::init_and_sync();
    if !NOTCH_ON.get() {
        super::notch::notch_shortcut();
        super::notch::focus_beat();
    }
    super::nightlight::init();
    crate::features::wallpaper::live::sync();
    set_timer(T_TRIM, 4000);
    aether_shell_rt::win::set_timer_loose(T_FGPOLL, 2_000, 500);
    if SHELL_MODE.get() {
        aether_shell_rt::win::set_timer_loose(aether_shell_rt::ids::T_SNAP_HOVER, 140, 40);
    }
    aether_shell_rt::win::set_timer_loose(T_WALLPAPER, 60_000, 10_000);
    wall_watch_arm();
}

/// Passes messages on until the shell ends.
fn message_loop() {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // A frame for an animation that is over already
        if msg.message == WM_TIMER && !aether_core::anim::beat_taken(msg.hwnd, msg.wParam.0) {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let cost = aether_shell_core::programs::cost::begin(|| super::parts::part_of(&msg));
            let t0 = Instant::now();
            DispatchMessageW(&msg);
            let took = t0.elapsed();
            aether_shell_core::programs::cost::end(cost);
            crate::log::note_stall(took, msg.hwnd, msg.message, msg.wParam.0);
            aether_core::trace::event(|| trace_line(&msg, took));
        }
    }
}

/// After "Switch to normal Windows": Explorer again.
fn explorer_after_exit() {
    if EXPLORER_ON_EXIT.get() && unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
        let mut buf = [0u16; 260];
        let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
        let mut path = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        path.push_str("\\explorer.exe");
        let _ = unsafe {
            ShellExecuteW(None, w!("open"), pcw(&to_wide_z(&path)), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
        };
    }
}
