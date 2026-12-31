//! Standalone hosts for **Aether Island** (`aetherisland.exe`) and **Desktop Widgets** (`aetherwidgets.exe`).
//!
//! Designed for Windows 10/11 users who want Aether Island (IPC v2, Privacy HUD, GSMTC media, synced lyrics,
//! notifications, timer) or Desktop Widgets **without replacing Windows Explorer or the Windows taskbar**.
//! - Never hides `Shell_TrayWnd`, never registers an AppBar, never modifies `Winlogon\Shell`.
//! - Automatically defers if full `aethershell.exe` is already running (`AetherRSShellSingleInstance`).
//! - Supports `--exit` for clean headless shutdown.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Foundation::D2DERR_RECREATE_TARGET;
use windows::Win32::Graphics::Direct2D::{D2D1CreateFactory, D2D1_FACTORY_TYPE_SINGLE_THREADED, ID2D1Factory};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{IUnknown, PCWSTR, w};
use windows_numerics::Matrix3x2;

// Explicit lean imports ONLY (no `super::prelude::*`!) so `aetherisland.exe` and `aetherwidgets.exe`
// never accidentally link Taskbar, Start Menu, Quick Settings, Overlay, Snap, or Hotkeys.
use crate::battery::battery_update;
use crate::clock::clock_update;
use crate::drawing::{create_formats, create_target, ensure_mem, fill_rr, glyph, rgba};
use crate::win::{kill_timer, set_timer, sf, w12_invalidate};
use crate::settings::load_settings;
use crate::theme::{load_theme, PALETTE};
use crate::media::{media_event, media_tick_shared};
use crate::network::{net_init, net_update};
use crate::volume::volume_attach;
use crate::bar::{layer_present, Pill, PILLS, WG_PILL};

fn wg_scale(pi: i32) -> f32 {
    let k = super::widgets::wg_slot_idx(pi);
    if k < 0 {
        1.0
    } else {
        crate::bar::WG_SCALE.get().get(k as usize).copied().unwrap_or(1.0)
    }
}
use super::hooks;
use crate::session::{APPS_TXT, DIR, INI, WM_AETHER_SETTINGS};
use crate::drawing::{D2D, DW, MEMDC, RT, TF_GLYPH_SM, WIC};
use crate::win::{DPI, HI, MSG};
use crate::theme::LIGHT;
use crate::bar::{MAXPILLS, P_CAL, P_SYS, P_TOP, WG_HOVER};
use crate::volume::{MUTE, VOL};
use crate::prefs::{NOTCH_HUD, NOTCH_ON, WIDGETS};
use crate::ids::{T_CLOCK, T_MEDIA, T_STATUS, T_SYSW, T_TRIM, T_WGSEC, WM_NETCHG, WM_VOLCHG, WM_W12_CALSYNC, WM_W12_ISLAND, WM_W12_LYRIC, WM_W12_MEDIAEV, WM_W12_NOTIF, WM_W12_RENDER, WM_W12_WIDGET_IPC};
#[cfg(debug_assertions)]
use crate::prefs::THEME_PREF;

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
    if super::calendar_sync::heard(m, wp) {
        return LRESULT(0);
    }
    let aether_msg = WM_AETHER_SETTINGS.get();
    if aether_msg != 0 && m == aether_msg {
        load_settings();
        NOTCH_ON.set(true);
        NOTCH_HUD.set(true);
        super::shell_downloads::follow(true);
        load_theme();
        create_formats();
        super::notch::notch_invalidate();
        return LRESULT(0);
    }
    hooks::on_away(m, wp, lp);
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
            super::notifications::deliver();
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
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_DISPLAYCHANGE => {
            if m == WM_DISPLAYCHANGE {
                aether_core::screens::forget();
            }
            load_theme();
            clock_update();
            super::notch::notch_invalidate();
            LRESULT(0)
        }
        WM_INPUT => {
            super::notch::notch_mouse_moved();
            unsafe { DefWindowProcW(h, m, wp, lp) }
        }
        WM_TIMER => {
            match wp.0 as i32 {
                T_CLOCK => {
                    clock_update();
                    hooks::arm_clock();
                    super::calendar_sync::remind();
                    super::notch::notch_invalidate();
                }
                T_STATUS => {
                    if battery_update() || net_update() {
                        super::notch::notch_invalidate();
                    }
                }
                T_MEDIA => {
                    super::notch::notch_mouse_recheck();
                    media_tick_shared();
                }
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
    static CALLS: hooks::Table = hooks::Table {
        shell: hooks::ShellCalls::NONE,
        taskbar: hooks::TaskbarHooks::NONE,
        notch: super::notch::NOTCH_CALLS,
        widgets: hooks::WidgetCalls::NONE,
    };
    hooks::install(&CALLS);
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
    super::away::watch(MSG.get());
    set_timer(T_STATUS, 10_000);
    set_timer(T_MEDIA, 3_000);
    set_timer(T_TRIM, 4_000);
    media_tick_shared();
    super::notifications::start(msg_hwnd);
    super::calendar_sync::init_and_sync();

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
    super::notifications::save_now();
    super::calendar_sync::save_looked();
    drop(_single);
    0
}

/// Lightweight standalone widget pill renderer (used ONLY by `aetherwidgets.exe` so it never links
/// the dock). Draws widget backdrop, scaled Direct2D content, and Edit Mode handles.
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
    super::mica::mica_begin(h, &wr);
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
    // The graphics driver was changed or reset: make everything new and draw once more.
    if unsafe { rt.EndDraw(None, None) }.is_err_and(|e| e.code() == D2DERR_RECREATE_TARGET) {
        create_target();
        w12_invalidate(h, None, false);
        return;
    }
    layer_present(h, &wr, st.window_alpha());
    super::widgets::widget_tell(h, pi);
}

/// Gives every widget its place, shows the ones that are on and hides the others. In the shell the dock does this.
fn standalone_arrange() {
    let mon = super::monitors::target_monitor().monitor;
    super::widgets::widgets_place((mon.right - mon.left).max(640), (mon.bottom - mon.top).max(480));
    for i in P_TOP as usize..MAXPILLS as usize {
        // A copy, so that `PILLS` isn't borrowed while Windows is called.
        let p = PILLS.borrow()[i];
        if p.h.0.is_null() {
            continue;
        }
        if p.want {
            // The bottom of the normal windows is right above the desktop.
            let _ = unsafe { SetWindowPos(p.h, Some(HWND_BOTTOM), p.x, p.y, p.w, p.ht, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
            w12_invalidate(p.h, None, false);
        } else if p.shown {
            let _ = unsafe { ShowWindow(p.h, SW_HIDE) };
        }
        PILLS.borrow_mut()[i].shown = p.want;
    }
    // Both are only for the widgets that show them, and are started once.
    if super::widgets::widgets_want(&["media", "mini"]) {
        media_tick_shared();
    }
    if super::widgets::widgets_want(&["sound"]) && crate::volume::DEV_ENUM.borrow().is_none() {
        volume_attach();
    }
    super::widgets::widgets_visibility();
}

unsafe extern "system" fn standalone_widget_pill_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pi = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as i32;
    let lx = (lp.0 & 0xFFFF) as i16 as i32;
    let ly = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    match m {
        WM_PAINT | WM_W12_RENDER => {
            // A layered window is drawn through `WM_W12_RENDER` (`w12_invalidate`).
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
    if super::calendar_sync::heard(m, wp) {
        return LRESULT(0);
    }
    let aether_msg = WM_AETHER_SETTINGS.get();
    if aether_msg != 0 && m == aether_msg {
        if wp.0 == 0x5747 {
            super::widgets::wg_toggle_edit_mode();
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
        if wp.0 == 0x4358 {
            super::calendar_sync::sign_out_all();
            return LRESULT(1);
        }
        load_settings();
        WIDGETS.set(true);
        load_theme();
        create_formats();
        super::widgets::widgets_on_settings_reload();
        return LRESULT(0);
    }
    hooks::on_away(m, wp, lp);
    match m {
        WM_W12_WIDGET_IPC => {
            super::widgets::widgets_handle_ipc();
            LRESULT(0)
        }
        WM_W12_CALSYNC => {
            super::widgets::widgets_on_calsync();
            LRESULT(0)
        }
        WM_W12_MEDIAEV => {
            media_event();
            super::widgets::widgets_on_media();
            LRESULT(0)
        }
        WM_VOLCHG => {
            MUTE.set(wp.0 != 0);
            VOL.set(lp.0 as i32);
            super::widgets::widgets_on_volume();
            LRESULT(0)
        }
        WM_TIMECHANGE => {
            clock_update();
            hooks::arm_clock();
            super::widgets::widgets_on_clock_tick();
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_DISPLAYCHANGE => {
            if m == WM_DISPLAYCHANGE {
                aether_core::screens::forget();
            }
            load_theme();
            standalone_arrange();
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
                    super::widgets::widgets_cover();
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

/// Another window is in front, or one was moved, minimized or restored: widgets that nobody sees rest. What these events
/// don't tell, such as a window that is maximized with its button, `T_STATUS` notices.
unsafe extern "system" fn windows_changed(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    super::widgets::widgets_cover();
}

/// Entry point for standalone **`aetherwidgets.exe`** (works alongside stock Windows Explorer).
pub fn run_standalone_widgets() -> i32 {
    aether_core::sync::bind_ui_thread();
    static CALLS: hooks::Table = hooks::Table {
        shell: hooks::ShellCalls {
            create_pill: standalone_create_widget_pill,
            render_pill: standalone_render_widget_pill,
            relayout: standalone_arrange,
            ..hooks::ShellCalls::NONE
        },
        taskbar: hooks::TaskbarHooks::NONE,
        notch: hooks::NotchCalls::NONE,
        widgets: super::widgets::WIDGET_CALLS,
    };
    hooks::install(&CALLS);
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
        super::widgets::widgets_preview(args.get(i + 1).map(String::as_str).unwrap_or("."), light);
        return 0;
    }
    // The self-test runs on a desktop of its own, next to the running shell (debug builds only).
    #[cfg(debug_assertions)]
    let selftest = args.iter().any(|a| a == "--selftest");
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
        let a = super::widgets::widgets_selftest(&pump);
        println!("{}", if a { "ALL OK" } else { "FAILED" });
        return if a { 0 } else { 1 };
    }
    standalone_arrange();
    hooks::arm_clock();
    super::away::watch(MSG.get());
    for (first, last) in [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    ] {
        // SAFETY: the function lives as long as the program, and the hook ends with it.
        unsafe { SetWinEventHook(first, last, None, Some(windows_changed), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
    }
    set_timer(T_STATUS, 10_000);
    set_timer(T_TRIM, 4_000);
    super::calendar_sync::init_and_sync();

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
