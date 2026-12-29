//! Standalone hosts for **Aether Island** (`aetherisland.exe`) and **Desktop Widgets** (`aetherwidgets.exe`).
//!
//! Designed for Windows 10/11 users who want Aether Island (IPC v2, Privacy HUD, GSMTC media, synced lyrics,
//! notifications, timer) or Desktop Widgets **without replacing Windows Explorer or the Windows taskbar**.
//! - Never hides `Shell_TrayWnd`, never registers an AppBar, never modifies `Winlogon\Shell`.
//! - Automatically defers if full `aethershell.exe` is already running (`AetherRSShellSingleInstance`).
//! - Supports `--exit` for clean headless shutdown.

use windows::core::{w, IUnknown, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::{D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED};
use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::prelude::*;

const ISLAND_CLS: PCWSTR = w!("AetherIslandStandaloneMsg");
const WIDGETS_CLS: PCWSTR = w!("AetherWidgetsStandaloneMsg");

fn full_shell_running() -> bool {
    if let Ok(h) = unsafe { OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, w!("AetherRSShellSingleInstance")) } {
        let _ = unsafe { CloseHandle(h) };
        return true;
    }
    false
}

fn send_exit_to(class: PCWSTR) -> bool {
    if let Ok(h) = unsafe { FindWindowW(class, PCWSTR::null()) } {
        if !h.0.is_null() {
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            return true;
        }
    }
    false
}

fn init_d2d_runtime() -> bool {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let dpi = unsafe { GetDpiForSystem() } as i32;
    DPI.set(dpi.max(96));
    let hi = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    HI.set(hi.into());
    let dir = crate::ini::install_dir().to_string_lossy().into_owned();
    *INI.borrow_mut() = format!("{dir}\\settings.ini");
    *APPS_TXT.borrow_mut() = format!("{dir}\\apps.txt");
    *DIR.borrow_mut() = dir;

    let _ = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) };
    *D2D.borrow_mut() = unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.ok();
    *DW.borrow_mut() = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }.ok();
    *WIC.borrow_mut() = unsafe {
        CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
    }
    .ok();
    let have = D2D.borrow().is_some() && DW.borrow().is_some() && WIC.borrow().is_some();
    have && create_target()
}

unsafe extern "system" fn island_msg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let aether_msg = WM_AETHER_SETTINGS.get();
    if aether_msg != 0 && m == aether_msg {
        load_settings();
        NOTCH_ON.set(true);
        NOTCH_HUD.set(true);
        load_theme();
        create_formats();
        notch_invalidate();
        return LRESULT(0);
    }
    match m {
        WM_W12_ISLAND => {
            super::island_host::handle_ipc();
            LRESULT(0)
        }
        WM_W12_MEDIAEV => {
            media_event();
            LRESULT(0)
        }
        WM_W12_LYRIC => {
            notch_invalidate();
            LRESULT(0)
        }
        WM_W12_NOTIF => {
            super::notif_worker::deliver();
            LRESULT(0)
        }
        WM_W12_CALSYNC => {
            notch_invalidate();
            LRESULT(0)
        }
        WM_VOLCHG => {
            let (pv, pm) = (VOL.get(), MUTE.get());
            MUTE.set(wp.0 != 0);
            VOL.set(lp.0 as i32);
            notch_volume(pv, pm);
            LRESULT(0)
        }
        WM_NETCHG => {
            if net_update() {
                notch_invalidate();
            }
            LRESULT(0)
        }
        WM_TIMECHANGE => {
            clock_update();
            arm_clock();
            notch_invalidate();
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            load_theme();
            clock_update();
            notch_invalidate();
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 as i32 {
                T_CLOCK => {
                    clock_update();
                    arm_clock();
                    if let Some(msg) = super::cal_sync::poll_notch_reminder() {
                        notch_alert(&msg, 0xE787, false, 6000);
                    }
                    notch_invalidate();
                }
                T_STATUS => {
                    if battery_update() || net_update() {
                        notch_invalidate();
                    }
                }
                T_MEDIA => media_tick(),
                T_TRIM => {
                    kill_timer(T_TRIM);
                    unsafe {
                        windows::Win32::System::Com::CoFreeUnusedLibraries();
                        if let Ok(heap) = windows::Win32::System::Memory::GetProcessHeap() {
                            let _ = windows::Win32::System::Memory::HeapCompact(
                                heap,
                                windows::Win32::System::Memory::HEAP_FLAGS(0),
                            );
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            notch_destroy();
            let _ = unsafe { DestroyWindow(h) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

/// Entry point for standalone **`aetherisland.exe`** (works alongside stock Windows Explorer).
pub fn run_standalone_island() -> i32 {
    aether_core::sync::bind_ui_thread();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("--exit")) {
        send_exit_to(ISLAND_CLS);
        return 0;
    }
    #[cfg(debug_assertions)]
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        let light = args.iter().any(|a| a == "--light");
        if !init_d2d_runtime() {
            return 1;
        }
        load_settings();
        THEME_PREF.set(if light { 2 } else { 1 });
        load_theme();
        create_formats();
        clock_update();
        super::notch::notch_preview(args.get(i + 1).map(String::as_str).unwrap_or("."), light);
        return 0;
    }
    if full_shell_running() {
        return 0;
    }
    let mtx = unsafe { CreateMutexW(None, false, w!("AetherRSIslandStandalone")) }.ok();
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    if !init_d2d_runtime() {
        return 1;
    }
    load_settings();
    NOTCH_ON.set(true);
    NOTCH_HUD.set(true);
    load_theme();
    create_formats();
    WM_AETHER_SETTINGS.set(unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) });

    let hi = HI.get();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(island_msg_proc),
        hInstance: hi,
        lpszClassName: ISLAND_CLS,
        ..Default::default()
    };
    unsafe { let _ = RegisterClassExW(&wc); }
    let Ok(msg_hwnd) = (unsafe {
        CreateWindowExW(WS_EX_TOOLWINDOW, ISLAND_CLS, w!("Aether Island"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi), None)
    }) else {
        return 1;
    };
    MSG.set(msg_hwnd);
    clock_update();
    net_init();
    net_update();
    battery_update();
    volume_attach();
    notch_create();
    arm_clock();
    set_timer(T_STATUS, 10_000);
    set_timer(T_MEDIA, 3_000);
    set_timer(T_TRIM, 4_000);
    media_tick();
    super::notif_worker::start(msg_hwnd);
    super::cal_sync::init_and_sync();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == WM_TIMER && !aether_core::anim::beat_taken(msg.hwnd, msg.wParam.0) {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(m) = mtx {
        let _ = unsafe { CloseHandle(m) };
    }
    0
}

unsafe extern "system" fn widgets_msg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let aether_msg = WM_AETHER_SETTINGS.get();
    if aether_msg != 0 && m == aether_msg {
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
        load_settings();
        WIDGETS.set(true);
        load_theme();
        create_formats();
        widgets_on_settings_reload();
        return LRESULT(0);
    }
    match m {
        WM_W12_WIDGET_IPC => {
            widgets_handle_ipc();
            LRESULT(0)
        }
        WM_W12_CALSYNC => {
            widgets_on_calsync();
            LRESULT(0)
        }
        WM_TIMECHANGE => {
            clock_update();
            arm_clock();
            widgets_on_clock_tick();
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            load_theme();
            let mon = super::monitors::target_monitor().monitor;
            widgets_place((mon.right - mon.left).max(640), (mon.bottom - mon.top).max(480));
            widgets_visibility();
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 as i32 {
                T_CLOCK => {
                    clock_update();
                    arm_clock();
                    widgets_on_clock_tick();
                }
                T_STATUS => {
                    let _ = battery_update();
                    let _ = net_update();
                    widgets_on_status_tick();
                }
                T_SYSW => super::widgets::widgets_on_sample(),
                T_WGSEC => super::widgets::widgets_on_second(),
                T_TRIM => {
                    kill_timer(T_TRIM);
                    unsafe {
                        windows::Win32::System::Com::CoFreeUnusedLibraries();
                        if let Ok(heap) = windows::Win32::System::Memory::GetProcessHeap() {
                            let _ = windows::Win32::System::Memory::HeapCompact(
                                heap,
                                windows::Win32::System::Memory::HEAP_FLAGS(0),
                            );
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(h) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

/// Entry point for standalone **`aetherwidgets.exe`** (works alongside stock Windows Explorer).
pub fn run_standalone_widgets() -> i32 {
    aether_core::sync::bind_ui_thread();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.eq_ignore_ascii_case("--exit")) {
        send_exit_to(WIDGETS_CLS);
        return 0;
    }
    #[cfg(debug_assertions)]
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        if !init_d2d_runtime() {
            return 1;
        }
        load_settings();
        let light = args.iter().any(|a| a == "--light");
        THEME_PREF.set(if light { 2 } else { 1 });
        load_theme();
        create_formats();
        if args.iter().any(|a| a == "--taskbar") {
            super::widgets::taskbar_preview(args.get(i + 1).map(String::as_str).unwrap_or("."));
            return 0;
        }
        if args.iter().any(|a| a == "--panel") {
            super::qs_preview::draw_all(args.get(i + 1).map(String::as_str).unwrap_or("."), light);
            return 0;
        }
        super::widgets::widgets_preview(args.get(i + 1).map(String::as_str).unwrap_or("."), light);
        super::overlay::switcher_preview(args.get(i + 1).map(String::as_str).unwrap_or("."), light);
        return 0;
    }
    #[cfg(debug_assertions)]
    if args.iter().any(|a| a == "--selftest-windows") {
        super::overlay::selftest_windows();
        return 0;
    }
    // The self-test runs on a desktop of its own, next to the running shell.
    let memtest = cfg!(debug_assertions) && args.iter().any(|a| a == "--memtest");
    let selftest = memtest || (cfg!(debug_assertions) && args.iter().any(|a| a == "--selftest"));
    if !selftest && full_shell_running() {
        return 0;
    }
    let mtx = unsafe { CreateMutexW(None, false, w!("AetherRSWidgetsStandalone")) }.ok();
    if !selftest && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    if !init_d2d_runtime() {
        return 1;
    }
    load_settings();
    WIDGETS.set(true);
    widgets_load();
    load_theme();
    create_formats();
    WM_AETHER_SETTINGS.set(unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) });

    let hi = HI.get();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(widgets_msg_proc),
        hInstance: hi,
        lpszClassName: WIDGETS_CLS,
        ..Default::default()
    };
    unsafe { let _ = RegisterClassExW(&wc); }
    let Ok(msg_hwnd) = (unsafe {
        CreateWindowExW(WS_EX_TOOLWINDOW, WIDGETS_CLS, w!("Aether Widgets"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hi), None)
    }) else {
        return 1;
    };
    MSG.set(msg_hwnd);
    pills_ensure();
    PILLS.borrow_mut()[P_SYS as usize].h = create_pill(P_SYS);
    PILLS.borrow_mut()[P_CAL as usize].h = create_pill(P_CAL);
    clock_update();
    net_update();
    battery_update();
    #[cfg(debug_assertions)]
    if selftest {
        let pump = |ms: u64| {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            let mut m = MSG::default();
            while std::time::Instant::now() < end {
                while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                    unsafe {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        };
        if memtest {
            let ok = memory_selftest(&pump);
            println!("{}", if ok { "ALL OK" } else { "FAILED" });
            return if ok { 0 } else { 1 };
        }
        let a = super::widgets::widgets_selftest(&pump);
        let b = super::overlay::switcher_selftest(&pump);
        println!("{}", if a && b { "ALL OK" } else { "FAILED" });
        return if a && b { 0 } else { 1 };
    }
    let mon = super::monitors::target_monitor().monitor;
    widgets_place((mon.right - mon.left).max(640), (mon.bottom - mon.top).max(480));
    widgets_visibility();
    widgets_start_ipc();
    arm_clock();
    set_timer(T_STATUS, 10_000);
    set_timer(T_TRIM, 4_000);
    super::cal_sync::init_and_sync();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == WM_TIMER && !aether_core::anim::beat_taken(msg.hwnd, msg.wParam.0) {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(m) = mtx {
        let _ = unsafe { CloseHandle(m) };
    }
    0
}

/// (private KB, GDI objects, USER objects) of this process.
#[cfg(debug_assertions)]
fn footprint() -> (usize, u32, u32) {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS};
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the counters are plain data of the size given; the pseudo handle needs no closing.
    unsafe {
        let me = GetCurrentProcess();
        let _ = GetProcessMemoryInfo(me, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size);
        (m.PrivateUsage / 1024, GetGuiResources(me, GR_GDIOBJECTS), GetGuiResources(me, GR_USEROBJECTS))
    }
}

/// Opens and closes each panel again and again: what is opened must also be given back
/// (`aetherwidgets.exe --memtest`, on a desktop of its own).
#[cfg(debug_assertions)]
fn memory_selftest(pump: &dyn Fn(u64)) -> bool {
    use super::panel::{panel_close, panel_open, panel_proc};
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(panel_proc),
        hInstance: HI.get(),
        lpszClassName: w!("AetherRSShellPanel"),
        ..Default::default()
    };
    unsafe { let _ = RegisterClassExW(&wc); }
    let mut ok = true;
    println!("start: {:?}", footprint());
    for (name, id) in [("Start", PN_START), ("Quick Settings", PN_QS), ("Battery", PN_BATT), ("Calendar", PN_CAL)] {
        let round = |n: usize| {
            for _ in 0..n {
                panel_open(id, 900, 1100);
                pump(170);
                panel_close();
                pump(40);
            }
            crate::log::trim_heaps();
            pump(60);
            footprint()
        };
        let first = round(1);
        let warm = round(8);
        let end = round(24);
        let grew = end.0 as i64 - warm.0 as i64;
        // The drawing engine keeps up to a few MB more or less from round to round; a real leak adds up.
        let good = grew < 4096 && end.1 < warm.1 + 12 && end.2 < warm.2 + 12;
        ok &= good;
        println!("{} {name}: first {first:?}, after 9 {warm:?}, after 33 {end:?}: {grew:+} KB", if good { "ok  " } else { "FAIL" });
    }
    ok
}
