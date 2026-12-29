//! Standalone hosts for **Aether Island** (`aetherisland.exe`) and **Desktop Widgets** (`aetherwidgets.exe`).
//!
//! Designed for Windows 10/11 users who want Aether Island (IPC v2, Privacy HUD, GSMTC media, synced lyrics,
//! notifications, timer) or Desktop Widgets **without replacing Windows Explorer or the Windows taskbar**.
//! - Never hides `Shell_TrayWnd`, never registers an AppBar, never modifies `Winlogon\Shell`.
//! - Automatically defers if full `aethershell.exe` is already running (`AetherRSShellSingleInstance`).
//! - Supports `--exit` for clean headless shutdown.

use windows::core::{w, IUnknown, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{D2D1CreateFactory, ID2D1Factory, D2D1_FACTORY_TYPE_SINGLE_THREADED};
use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Matrix3x2;

// Explicit lean imports ONLY (no `super::prelude::*`!) so `aetherisland.exe` and `aetherwidgets.exe`
// never accidentally link Taskbar, Start Menu, Quick Settings, Overlay, Snap, or Hotkeys.
use super::core_c1::{
    battery_update, clock_update, create_formats, create_target, ensure_mem, fill_rr, glyph,
    kill_timer, load_settings, load_theme, media_event, media_tick_shared, net_init, net_update,
    rgba, set_timer, sf, volume_attach, PALETTE,
};
use super::pill_state::{layer_present, Pill, PILLS, WG_PILL};

fn wg_scale(pi: i32) -> f32 {
    let k = super::widgets::wg_slot_idx(pi);
    if k < 0 {
        1.0
    } else {
        super::state::WG_SCALE.get().get(k as usize).copied().unwrap_or(1.0)
    }
}
use super::hooks;
use super::state::{
    APPS_TXT, D2D, DIR, DPI, DW, HI, INI, LIGHT, MAXPILLS, MEMDC, MSG, MUTE, NOTCH_HUD, NOTCH_ON,
    P_CAL, P_SYS, RT, TF_GLYPH_SM, T_CLOCK, T_MEDIA, T_STATUS, T_SYSW, T_TRIM, T_WGSEC, VOL,
    WG_HOVER, WIC, WIDGETS, WM_AETHER_SETTINGS, WM_NETCHG, WM_VOLCHG, WM_W12_CALSYNC,
    WM_W12_ISLAND, WM_W12_LYRIC, WM_W12_MEDIAEV, WM_W12_NOTIF, WM_W12_WIDGET_IPC,
};
#[cfg(debug_assertions)]
use super::state::{PN_BATT, PN_CAL, PN_QS, PN_START, THEME_PREF};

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
        super::notch::notch_invalidate();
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
            super::notch::notch_invalidate();
            LRESULT(0)
        }
        WM_W12_NOTIF => {
            super::notif_worker::deliver();
            LRESULT(0)
        }
        WM_W12_CALSYNC => {
            super::notch::notch_invalidate();
            LRESULT(0)
        }
        WM_VOLCHG => {
            let (pv, pm) = (VOL.get(), MUTE.get());
            MUTE.set(wp.0 != 0);
            VOL.set(lp.0 as i32);
            super::notch::notch_volume(pv, pm);
            LRESULT(0)
        }
        WM_NETCHG => {
            if net_update() {
                super::notch::notch_invalidate();
            }
            LRESULT(0)
        }
        WM_TIMECHANGE => {
            clock_update();
            hooks::arm_clock();
            super::notch::notch_invalidate();
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            load_theme();
            clock_update();
            super::notch::notch_invalidate();
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 as i32 {
                T_CLOCK => {
                    clock_update();
                    hooks::arm_clock();
                    if let Some(msg) = super::cal_sync::poll_notch_reminder() {
                        super::notch::notch_alert(&msg, 0xE787, false, 6000);
                    }
                    super::notch::notch_invalidate();
                }
                T_STATUS => {
                    if battery_update() || net_update() {
                        super::notch::notch_invalidate();
                    }
                }
                T_MEDIA => media_tick_shared(),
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
            super::notch::notch_destroy();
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
    super::notch::register_island_hooks();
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
    let Some(_single) = aether_core::instance::SingleInstance::acquire("AetherRSIslandStandalone") else {
        return 0;
    };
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
    super::notch::notch_create();
    hooks::arm_clock();
    set_timer(T_STATUS, 10_000);
    set_timer(T_MEDIA, 3_000);
    set_timer(T_TRIM, 4_000);
    media_tick_shared();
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
    drop(_single);
    0
}

/// Lightweight standalone widget pill renderer (used ONLY by `aetherwidgets.exe` so it never links
/// `core_c2`/`core_c4` Taskbar code). Draws widget backdrop, scaled Direct2D content, and Edit Mode handles.
fn standalone_render_widget_pill(h: HWND, pi: i32) {
    unsafe { let _ = RemovePropW(h, w!("w12p")); }
    let mut wr = RECT::default();
    unsafe { let _ = GetWindowRect(h, &mut wr); }
    let (w, ht) = (wr.right - wr.left, wr.bottom - wr.top);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if w <= 0 || ht <= 0 || !unsafe { IsWindowVisible(h) }.as_bool() {
        return;
    }
    ensure_mem(w, ht);
    let brc = RECT { left: 0, top: 0, right: w, bottom: ht };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    let (fw, fh) = (w as f32, ht as f32);
    let ws = wg_scale(pi);
    let st = super::widgets::wg_style(pi);
    let rad = sf(st.corners.radius_dips()) * ws;
    let pal = *PALETTE.borrow();
    super::widgets::widget_draw_backdrop(pi, fw, fh, rad, WG_HOVER.get() == pi || WG_PILL.get() == pi);
    let sc = Matrix3x2 { M11: ws, M12: 0.0, M21: 0.0, M22: ws, M31: 0.0, M32: 0.0 };
    let id = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    unsafe { rt.SetTransform(&sc) };
    super::widgets::widget_draw(pi, fw / ws, fh / ws);
    unsafe { rt.SetTransform(&id) };
    if super::widgets::wg_is_edit_mode() {
        let gx = fw - sf(9.0);
        let gy = fh - sf(9.0);
        for k in 0..3 {
            for j in 0..=k {
                let dx = gx - (k - j) as f32 * sf(4.5);
                let dy = gy - j as f32 * sf(4.5);
                fill_rr(dx - sf(1.4), dy - sf(1.4), dx + sf(1.4), dy + sf(1.4), sf(1.4), pal.accent, 0.95);
            }
        }
        for (r, g) in super::widgets::wg_tool_rects(fw).iter().zip([0xE713u16, 0xE8C8, 0xE711]) {
            let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
            fill_rr(
                r.left,
                r.top,
                r.right,
                r.bottom,
                (r.right - r.left) * 0.5,
                if LIGHT.get() { rgba(255, 255, 255, 0.94) } else { rgba(44, 46, 56, 0.94) },
                1.0,
            );
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(7.5), pal.text, 1.0);
        }
    }
    let _ = unsafe { rt.EndDraw(None, None) };
    layer_present(h, &wr, 255);
}

unsafe extern "system" fn standalone_widget_pill_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pi = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as i32;
    let lx = (lp.0 & 0xFFFF) as i16 as i32;
    let ly = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    match m {
        WM_PAINT => {
            let _ = unsafe { windows::Win32::Graphics::Gdi::ValidateRect(Some(h), None) };
            standalone_render_widget_pill(h, pi);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            super::widgets::wg_down(h, pi, lx, ly);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if WG_PILL.get() == pi {
                super::widgets::wg_drag(pi);
            } else if WG_HOVER.get() != pi {
                WG_HOVER.set(pi);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
                standalone_render_widget_pill(h, pi);
            }
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            if WG_HOVER.get() == pi {
                WG_HOVER.set(-1);
                standalone_render_widget_pill(h, pi);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if WG_PILL.get() == pi {
                let moved = super::widgets::wg_up();
                standalone_render_widget_pill(h, pi);
                let mut rc = RECT::default();
                let _ = unsafe { GetClientRect(h, &mut rc) };
                let sc = wg_scale(pi);
                if !moved && lx >= rc.left && lx < rc.right && ly >= rc.top && ly < rc.bottom {
                    super::widgets::widget_click(pi, (lx as f32 / sc) as i32, (ly as f32 / sc) as i32);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if WG_PILL.get() == pi {
                let _ = super::widgets::wg_up();
                standalone_render_widget_pill(h, pi);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let mut pt = POINT::default();
            let _ = unsafe { GetCursorPos(&mut pt) };
            super::widgets::wg_menu(h, pi, pt);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

fn standalone_create_widget_pill(idx: i32) -> HWND {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(standalone_widget_pill_proc),
            hInstance: HI.get(),
            lpszClassName: w!("AetherRSStandaloneWidget"),
            ..Default::default()
        };
        unsafe { let _ = RegisterClassExW(&wc); }
    });
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let Ok(h) = (unsafe {
        CreateWindowExW(ex, w!("AetherRSStandaloneWidget"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(HI.get()), None)
    }) else {
        return HWND(std::ptr::null_mut());
    };
    unsafe {
        SetWindowLongPtrW(h, GWLP_USERDATA, idx as isize);
        let _ = SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void)));
    }
    h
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
        super::widgets::widgets_on_settings_reload();
        return LRESULT(0);
    }
    match m {
        WM_W12_WIDGET_IPC => {
            super::widgets::widgets_handle_ipc();
            LRESULT(0)
        }
        WM_W12_CALSYNC => {
            super::widgets::widgets_on_calsync();
            LRESULT(0)
        }
        WM_TIMECHANGE => {
            clock_update();
            hooks::arm_clock();
            super::widgets::widgets_on_clock_tick();
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            load_theme();
            let mon = super::monitors::target_monitor().monitor;
            super::widgets::widgets_place((mon.right - mon.left).max(640), (mon.bottom - mon.top).max(480));
            super::widgets::widgets_visibility();
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 as i32 {
                T_CLOCK => {
                    clock_update();
                    hooks::arm_clock();
                    super::widgets::widgets_on_clock_tick();
                }
                T_STATUS => {
                    let _ = battery_update();
                    let _ = net_update();
                    super::widgets::widgets_on_status_tick();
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
    super::widgets::register_widgets_hooks();
    hooks::H_CREATE_PILL.set(standalone_create_widget_pill);
    hooks::H_RENDER_PILL.set(standalone_render_widget_pill);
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
    // The self-test runs on a desktop of its own, next to the running shell (debug builds only).
    #[cfg(debug_assertions)]
    let memtest = args.iter().any(|a| a == "--memtest");
    #[cfg(debug_assertions)]
    let selftest = memtest || args.iter().any(|a| a == "--selftest");
    #[cfg(not(debug_assertions))]
    let selftest = false;
    if !selftest && full_shell_running() {
        return 0;
    }
    let _single = if selftest {
        None
    } else {
        match aether_core::instance::SingleInstance::acquire("AetherRSWidgetsStandalone") {
            Some(g) => Some(g),
            None => return 0,
        }
    };
    if !init_d2d_runtime() {
        return 1;
    }
    load_settings();
    WIDGETS.set(true);
    super::widgets::widgets_load();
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
    {
        let mut v = PILLS.borrow_mut();
        if v.len() < MAXPILLS as usize {
            v.resize(MAXPILLS as usize, Pill::default());
        }
    }
    PILLS.borrow_mut()[P_SYS as usize].h = standalone_create_widget_pill(P_SYS);
    PILLS.borrow_mut()[P_CAL as usize].h = standalone_create_widget_pill(P_CAL);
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
    super::widgets::widgets_place((mon.right - mon.left).max(640), (mon.bottom - mon.top).max(480));
    super::widgets::widgets_visibility();
    super::widgets::widgets_start_ipc();
    hooks::arm_clock();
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
    drop(_single);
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
