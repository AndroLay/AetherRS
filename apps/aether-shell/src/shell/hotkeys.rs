//! Global shortcuts: their table, and what the ones without a feature of their own do (peek, screenshots, microphone).
use super::prelude::*;
use std::ffi::c_void;
use windows::Win32::Storage::FileSystem::DeleteFileW;
use windows::Win32::System::Com::{CoCreateInstance, IStream, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag2;
use windows::Win32::Graphics::Dwm::{
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES,
    DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::Media::Audio::{eCapture, eCommunications, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmapFrameEncode, IWICImagingFactory,
    WICBitmapEncoderNoCache,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_DIB;

/// Some app window is visible and not minimized (using the same `is_task_window` filter).
fn desk_has_visible_app() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, IsIconic, GW_HWNDNEXT};
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() {
        if is_task_window(w) && !unsafe { IsIconic(w) }.as_bool() {
            return true;
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    false
}

/// ShowDesktopToggle, changed: while some app is still visible (including ones opened after
/// a previous Win+D, e.g. Task Manager), minimize all of them and MERGE them into the restore list. Restore only
/// when no app is visible anymore. Before, one old window that was still minimized made the second press
/// always restore, and new windows were not minimized.
pub fn show_desktop_toggle() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;
    use super::core_c3b::SD_WINS;
    if !desk_has_visible_app() && desk_restore_all() {
        return;
    }
    let earlier: Vec<HWND> = SD_WINS.borrow().to_vec();
    desk_minimize_all(None);
    let mut minimized = SD_WINS.borrow_mut();
    for h in earlier {
        if !minimized.contains(&h) && unsafe { IsWindow(Some(h)) }.as_bool() {
            minimized.push(h);
        }
    }
}

// ---------------------------------------------------------------- dock, cycling through programs, items, calendar

/// Index of the n-th (1-based) dock item of type IT_APP (HkDockItem). None when there is none.
fn hk_dock_item(n: i32) -> Option<usize> {
    let count = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let mut seen = 0;
    for (i, it) in items.iter().take(count).enumerate() {
        if it.ty == IT_APP {
            seen += 1;
            if seen == n {
                return Some(i);
            }
        }
    }
    None
}

/// Win+Shift+n (how 0): new instance. Win+Ctrl+n (how 1): last window, cycling when the app is already active.
/// Win+Alt+n (how 2): app menu (jump list) from the dock pill.
fn hk_dock(n: i32, how: i32) {
    let Some(i) = hk_dock_item(n) else {
        return;
    };
    let (ai, pill_i, item_x, item_w) = {
        let items = ITEMS.borrow();
        let Some(it) = items.get(i) else {
            return;
        };
        (it.app, it.pill, it.x, it.w)
    };
    if ai < 0 || ai >= apps_count() {
        return;
    }
    if how == 0 {
        click_app(ai, true);
        return;
    }
    if how == 1 {
        let wins: Vec<HWND> = match APPS.borrow().get(ai as usize) {
            Some(a) => a.wins.clone(),
            None => return,
        };
        if wins.is_empty() {
            click_app(ai, false);
            return;
        }
        // SAFETY: GetForegroundWindow does not read our memory.
        let fg = unsafe { GetForegroundWindow() };
        let cur = wins.iter().rposition(|&w| w == fg).map_or(-1i64, |c| c as i64);
        let next = if cur < 0 { 0 } else { (cur as usize + 1) % wins.len() };
        quiet_start(1000);
        crate::shell::other_windows::activate_window(wins[next]);
        return;
    }
    if !(0..NBOTTOM).contains(&pill_i) {
        return;
    }
    let pill = {
        let pills = PILLS.borrow();
        match pills.get(pill_i as usize) {
            Some(p) if !p.h.0.is_null() && p.shown => *p,
            _ => return,
        }
    };
    let (mid, side) = ((item_x + item_w / 2.0) as i32, crate::features::bar_place::bar_side());
    let pt = if side == 0 {
        POINT { x: pill.x + mid, y: pill.y }
    } else {
        POINT { x: if side == 1 { pill.x + pill.w } else { pill.x }, y: pill.y + mid }
    };
    app_menu(pill.h, pt, ai);
}

/// Win+T / Win+Shift+T (dir +1 / -1): move between dock apps that have windows, in dock order (HkCycleDock).
fn hk_cycle_dock(dir: i32) {
    // SAFETY: GetForegroundWindow does not read our memory.
    let fg = unsafe { GetForegroundWindow() };
    let count = NITEMS.get().max(0) as usize;
    // Window list per app that has windows, in dock order; cur = position of the active app.
    let mut list: Vec<Vec<HWND>> = Vec::new();
    let mut cur: Option<usize> = None;
    {
        let items = ITEMS.borrow();
        let apps = APPS.borrow();
        for it in items.iter().take(count) {
            if it.ty != IT_APP || it.app < 0 || it.app >= apps_count() {
                continue;
            }
            let Some(a) = apps.get(it.app as usize) else {
                continue;
            };
            if a.wins.is_empty() {
                continue;
            }
            if a.wins.contains(&fg) {
                cur = Some(list.len());
            }
            list.push(a.wins.clone());
        }
    }
    let n = list.len();
    if n == 0 {
        return;
    }
    let next = match cur {
        None => {
            if dir > 0 {
                0
            } else {
                n - 1
            }
        }
        Some(c) => ((c as i64 + dir as i64 + n as i64) % n as i64) as usize,
    };
    quiet_start(1000);
    crate::shell::other_windows::activate_window(list[next][0]);
}

/// Activate the first dock item of type `ty` whose pill is visible (HkItem). true when found and activated.
fn hk_item(ty: i32) -> bool {
    let count = NITEMS.get().max(0) as usize;
    let found = {
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        items.iter().take(count).enumerate().find_map(|(i, it)| {
            let shown = it.pill >= 0 && it.pill < NBOTTOM && pills.get(it.pill as usize).map_or(false, |p| p.shown);
            (it.ty == ty && shown).then_some(i)
        })
    };
    match found {
        Some(i) => {
            activate_item(i as i32, false);
            true
        }
        None => false,
    }
}

/// Win+N / Win+Alt+D: calendar + notifications (PN_CAL), from the dock clock when visible (HkCalendar).
fn hk_calendar() {
    if hk_item(IT_BELL) || hk_item(IT_CLOCK) || hk_item(IT_TCLOCK) {
        return;
    }
    let mut work = RECT::default();
    // SAFETY: work is a RECT that lives for the call; SPI_GETWORKAREA fills the RECT.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    panel_toggle(PN_CAL, work.right - s(170.0), work.bottom);
}

// ---------------------------------------------------------------- Win+, : peek at the desktop

// Topmost window holding a DWM thumbnail of the AetherRS desktop (DESK). Source: g_hkPeekWnd, g_hkPeekTh, g_hkPeekT0.
static HK_PEEK_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static HK_PEEK_TH: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
static HK_PEEK_T0: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static HK_PEEK_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// HkPeekEnd: release the DWM thumbnail then destroy the peek window.
fn hk_peek_end() {
    let th = HK_PEEK_TH.get();
    if th != 0 {
        // SAFETY: th is the DWM thumbnail id created by hk_peek.
        let _ = unsafe { DwmUnregisterThumbnail(th) };
        HK_PEEK_TH.set(0);
    }
    let wnd = HK_PEEK_WND.get();
    if !wnd.0.is_null() {
        // SAFETY: wnd is the peek window created by hk_peek.
        let _ = unsafe { DestroyWindow(wnd) };
        HK_PEEK_WND.set(HWND(std::ptr::null_mut()));
    }
}

/// HkPeekTick (TIMERPROC): close the peek after Win is released, or force close after 20 seconds.
unsafe extern "system" fn hk_peek_tick(h: HWND, _msg: u32, id: usize, _time: u32) {
    // SAFETY: GetAsyncKeyState and GetTickCount have no preconditions.
    let held = unsafe { GetAsyncKeyState(VK_LWIN.0 as i32) } < 0 || unsafe { GetAsyncKeyState(VK_RWIN.0 as i32) } < 0;
    if held && unsafe { GetTickCount64() }.saturating_sub(HK_PEEK_T0.get()) < 20000 {
        return;
    }
    // SAFETY: h and id come from SetTimer in hk_peek.
    let _ = unsafe { KillTimer(Some(h), id) };
    hk_peek_end();
}

/// Peek window procedure: forward to DefWindowProcW (WNDPROC needs the extern "system" ABI).
unsafe extern "system" fn hk_peek_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: arguments are forwarded as is from the system.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// HkPeek (Win+,): topmost window on the cursor's monitor holding a desktop thumbnail (DESK).
fn hk_peek() {
    if !HK_PEEK_WND.get().0.is_null() {
        return;
    }
    let desk = DESK.get();
    if desk.0.is_null() {
        return;
    }
    let hi = HI.get();
    if !HK_PEEK_REG.get() {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(hk_peek_proc);
        wc.hInstance = hi;
        // SAFETY: IDC_ARROW is a system cursor.
        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = cur;
        }
        // SAFETY: BLACK_BRUSH is a stock GDI object (no need to delete).
        wc.hbrBackground = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
        wc.lpszClassName = w!("AetherRSPeek");
        // SAFETY: wc lives for the call.
        HK_PEEK_REG.set(unsafe { RegisterClassExW(&wc) } != 0);
    }
    let mut pt = POINT::default();
    // SAFETY: pt is a POINT that lives for the call.
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    // SAFETY: mi is cbSize long and lives for the call.
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let r = mi.rcWork;
    let (cw, ch) = (r.right - r.left, r.bottom - r.top);
    // SAFETY: the AetherRSPeek class is already registered; top-level window without a parent.
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("AetherRSPeek"),
            w!(""),
            WS_POPUP,
            r.left,
            r.top,
            cw,
            ch,
            None,
            None,
            Some(hi),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    HK_PEEK_WND.set(hwnd);
    // SAFETY: hwnd and desk are valid windows.
    match unsafe { DwmRegisterThumbnail(hwnd, desk) } {
        Ok(th) => HK_PEEK_TH.set(th),
        Err(_) => {
            hk_peek_end();
            return;
        }
    }
    let mut dr = RECT::default();
    // SAFETY: dr lives for the call.
    let _ = unsafe { GetWindowRect(desk, &mut dr) };
    let tp = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: RECT { left: 0, top: 0, right: cw, bottom: ch },
        rcSource: RECT {
            left: r.left - dr.left,
            top: r.top - dr.top,
            right: r.right - dr.left,
            bottom: r.bottom - dr.top,
        },
        opacity: 255,
        fVisible: BOOL(1),
        fSourceClientAreaOnly: BOOL(0),
    };
    // SAFETY: tp lives for the call; the thumbnail id is already valid.
    let _ = unsafe { DwmUpdateThumbnailProperties(HK_PEEK_TH.get(), &tp) };
    // SAFETY: hwnd is the window just created.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    // SAFETY: GetTickCount has no preconditions.
    HK_PEEK_T0.set(unsafe { GetTickCount64() });
    // SAFETY: hwnd is valid; hk_peek_tick is compatible with TIMERPROC.
    let _ = unsafe { SetTimer(Some(hwnd), 1, 50, Some(hk_peek_tick)) };
}

/// Win+Alt+K: mute/unmute the default communications microphone (source HkMicMute, 432–448).
fn hk_mic_mute() {
    let cached = DEV_ENUM.borrow().as_ref().cloned();
    let enumerator = match cached {
        Some(e) => e,
        None => {
            // SAFETY: CLSID MMDeviceEnumerator with INPROC_SERVER and no outer unknown.
            let created: windows::core::Result<IMMDeviceEnumerator> =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_INPROC_SERVER) };
            match created {
                Ok(e) => {
                    *DEV_ENUM.borrow_mut() = Some(e.clone());
                    e
                }
                Err(_) => return,
            }
        }
    };
    // SAFETY: the enumerator lives for the call; the interface drops its borrow before hk_toast.
    let dev = match unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) } {
        Ok(d) => d,
        Err(_) => {
            crate::shell::toast::hk_toast("Microphone not found", 0xE720);
            return;
        }
    };
    // SAFETY: dev lives for the call; Activate returns an interface managed by windows-rs.
    let vol: Option<IAudioEndpointVolume> =
        unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None) }.ok();
    if let Some(v) = vol {
        // SAFETY: v is a valid IAudioEndpointVolume from Activate above.
        if let Ok(muted) = unsafe { v.GetMute() } {
            let m = muted.as_bool();
            // SAFETY: pguideventcontext NULL, same as the source.
            if unsafe { v.SetMute(!m, std::ptr::null()) }.is_ok() {
                if m {
                    crate::shell::toast::hk_toast("Microphone on", 0xE720);
                } else {
                    crate::shell::toast::hk_toast("Microphone muted", 0xEC54);
                }
            }
        }
    }
}

/// Win+PrtScn: write a 32bpp BGRA PNG to `path`; on failure the file is deleted (source HkSavePng, 451–470).
fn hk_save_png(path: &str, bits: &[u8], w: i32, h: i32) -> bool {
    let pw = to_wide_z(path);
    // The shell's WIC factory first; when missing or failing, a new factory (2026-11-19: captures only went to the
    // clipboard with no trace of the cause, so every step is now logged in boot.log).
    let shared = WIC.borrow().as_ref().cloned();
    let mut err = String::from("shell WIC factory missing");
    if let Some(wic) = shared {
        // SAFETY: pw and bits live until the call finishes; wic is used from the UI thread.
        match unsafe { hk_save_png_com(&wic, &pw, bits, w, h) } {
            Ok(()) => return true,
            Err(e) => err = e,
        }
        // SAFETY: pw is NUL-terminated and lives until the call finishes.
        let _ = unsafe { DeleteFileW(pcw(&pw)) };
    }
    // SAFETY: CoCreateInstance on a thread already using COM; the result is managed by windows-rs.
    let fresh: windows::core::Result<IWICImagingFactory> = unsafe {
        windows::Win32::System::Com::CoCreateInstance(
            &windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory,
            None,
            windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
        )
    };
    let res = match fresh {
        // SAFETY: same as above.
        Ok(wic) => unsafe { hk_save_png_com(&wic, &pw, bits, w, h) },
        Err(e) => Err(format!("CoCreateInstance WIC {:08X}", e.code().0)),
    };
    match res {
        Ok(()) => {
            crate::log::log(&format!("capture: saved via a new factory ({err})"));
            true
        }
        Err(e2) => {
            // SAFETY: pw is NUL-terminated and lives until the call finishes.
            let _ = unsafe { DeleteFileW(pcw(&pw)) };
            crate::log::log(&format!("capture: saving PNG to {path} failed: {err}; retry: {e2}"));
            false
        }
    }
}

/// COM part of `hk_save_png`. Err holds the failed WIC step with its HRESULT.
unsafe fn hk_save_png_com(wic: &IWICImagingFactory, path: &[u16], bits: &[u8], w: i32, h: i32) -> Result<(), String> {
    let hr = |step: &str, e: windows::core::Error| format!("{step} {:08X}", e.code().0);
    let st = wic.CreateStream().map_err(|e| hr("CreateStream", e))?;
    st.InitializeFromFilename(pcw(path), GENERIC_WRITE.0).map_err(|e| hr("open file", e))?;
    let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| hr("CreateEncoder", e))?;
    let stream = st.cast::<IStream>().map_err(|e| hr("IStream", e))?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| hr("enc.Initialize", e))?;
    let mut fr: Option<IWICBitmapFrameEncode> = None;
    enc.CreateNewFrame(&mut fr, std::ptr::null_mut()).map_err(|e| hr("CreateNewFrame", e))?;
    let fr = fr.ok_or_else(|| "CreateNewFrame empty".to_string())?;
    fr.Initialize(None::<&IPropertyBag2>).map_err(|e| hr("frame.Initialize", e))?;
    fr.SetSize(w as u32, h as u32).map_err(|e| hr("SetSize", e))?;
    let mut pf = GUID_WICPixelFormat32bppBGRA;
    fr.SetPixelFormat(&mut pf).map_err(|e| hr("SetPixelFormat", e))?;
    if pf != GUID_WICPixelFormat32bppBGRA {
        return Err("pixel format refused".into());
    }
    fr.WritePixels(h as u32, (w * 4) as u32, bits).map_err(|e| hr("WritePixels", e))?;
    fr.Commit().map_err(|e| hr("frame.Commit", e))?;
    enc.Commit().map_err(|e| hr("enc.Commit", e))
}

/// Win+PrtScn: the whole screen to a PNG in Pictures\Screenshots and to the clipboard (CF_DIB) (source HkScreenshot, 472–535).
pub(crate) fn hk_screenshot() {
    // SAFETY: GetSystemMetrics only reads system metrics.
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    hk_shot_rect(x, y, w, h);
}

/// Alt+PrtScn: the active window to a PNG in Pictures\Screenshots and to the clipboard. Bounds use
/// DWMWA_EXTENDED_FRAME_BOUNDS (without the window shadow); when DWM fails, GetWindowRect is used.
fn hk_screenshot_window() {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    // SAFETY: GetForegroundWindow does not read our memory.
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        crate::shell::toast::hk_toast("No active window", 0xE783);
        return;
    }
    let mut rc = RECT::default();
    // SAFETY: rc is a RECT that lives for the call; DWM writes at most size_of::<RECT>() bytes.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
    };
    if !dwm_ok {
        // SAFETY: rc is a RECT that lives for the call; GetWindowRect only writes it.
        if unsafe { GetWindowRect(fg, &mut rc) }.is_err() {
            crate::shell::toast::hk_toast("Window capture failed", 0xE722);
            return;
        }
    }
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        crate::shell::toast::hk_toast("Window capture failed", 0xE722);
        return;
    }
    hk_shot_rect(rc.left, rc.top, w, h);
}

/// Capture one rectangle (virtual screen coordinates) to the clipboard and a PNG. Used by `hk_screenshot` and `hk_screenshot_window`.
fn hk_shot_rect(x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 {
        return;
    }
    // SAFETY: BITMAPINFO is a POD struct; zero is a valid initial value.
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut c_void = std::ptr::null_mut();
    let mut shot = false;
    // SAFETY: sdc and mdc are released before the block ends; bits points to bmp's DIB memory
    // until DeleteObject below.
    let bmp: Option<HBITMAP> = unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateDIBSection(Some(sdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        if let Some(b) = bmp {
            if !bits.is_null() && !mdc.0.is_null() {
                let old = SelectObject(mdc, HGDIOBJ(b.0));
                shot = BitBlt(mdc, 0, 0, w, h, Some(sdc), x, y, ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0)).is_ok();
                let _ = GdiFlush();
                let _ = SelectObject(mdc, old);
            }
        }
        if !mdc.0.is_null() {
            let _ = DeleteDC(mdc);
        }
        let _ = ReleaseDC(None, sdc);
        bmp
    };
    let bmp = match bmp {
        Some(b) if shot => b,
        other => {
            if let Some(b) = other {
                // SAFETY: b is an HBITMAP from CreateDIBSection and is not used again.
                let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
            }
            crate::shell::toast::hk_toast("Screenshot failed", 0xE722);
            return;
        }
    };
    // SAFETY: bits points to a 32bpp DIB buffer of w*h*4 bytes that lives until DeleteObject below.
    let px: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, (w as usize) * 4 * (h as usize)) };
    for pix in px.chunks_exact_mut(4) {
        pix[3] = 255; // BitBlt does not fill alpha
    }
    hk_publish_shot(px, w, h);
    // SAFETY: bmp is an HBITMAP from CreateDIBSection and is not used after this.
    let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
}

/// Shared screenshot part: copy top-down BGRA (alpha 255) to the clipboard, save a PNG in the
/// Screenshots folder, then show a toast. Used by PrtScn (`hk_screenshot`) and the Win+Shift+S
/// area capture (`features/capture`). `px` must be w*h*4 bytes long.
pub fn hk_publish_shot(px: &[u8], w: i32, h: i32) {
    hk_publish_shot_ex(px, w, h, false);
}

/// Like `hk_publish_shot`, optionally opening the saved PNG in AetherRS Snipping Tool when
/// `[apps] snip` is enabled (used by `Win+Shift+S` area capture).
pub fn hk_publish_shot_ex(px: &[u8], w: i32, h: i32, open_snip: bool) {
    let hu = h as usize;
    let row = (w as usize) * 4;

    let mut clip = false;
    // SAFETY: OpenClipboard is paired with CloseClipboard below.
    if unsafe { OpenClipboard(Some(MSG.get())) }.is_ok() {
        let hdr = std::mem::size_of::<BITMAPINFOHEADER>();
        // SAFETY: g comes from GlobalAlloc; dst is used only until GlobalUnlock.
        if let Ok(g) = unsafe { GlobalAlloc(GMEM_MOVEABLE, hdr + row * hu) } {
            let dst = unsafe { GlobalLock(g) } as *mut u8;
            if !dst.is_null() {
                // SAFETY: BITMAPINFOHEADER is a POD struct; zero is a valid initial value.
                let mut bh: BITMAPINFOHEADER = unsafe { std::mem::zeroed() };
                bh.biSize = hdr as u32;
                bh.biWidth = w;
                bh.biHeight = h;
                bh.biPlanes = 1;
                bh.biBitCount = 32;
                bh.biCompression = BI_RGB.0;
                // SAFETY: dst points to block g of size hdr + row*h; source and destination do not overlap.
                unsafe {
                    std::ptr::copy_nonoverlapping(&bh as *const BITMAPINFOHEADER as *const u8, dst, hdr);
                    for r in 0..hu {
                        std::ptr::copy_nonoverlapping(
                            px.as_ptr().add(row * r),
                            dst.add(hdr + row * (hu - 1 - r)),
                            row,
                        );
                    }
                    let _ = GlobalUnlock(g);
                }
                // SAFETY: the clipboard is open; g is handed to the clipboard on success.
                let _ = unsafe { EmptyClipboard() };
                clip = unsafe { SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(g.0))) }.is_ok();
            }
            if !clip {
                // SAFETY: g was not handed to the clipboard, so it is still ours.
                let _ = unsafe { GlobalFree(Some(g)) };
            }
        }
        // SAFETY: the clipboard was opened by OpenClipboard above.
        let _ = unsafe { CloseClipboard() };
    }

    // `[capture] folder` in settings.ini (AetherRS Settings > Screenshots), else the Windows Screenshots folder.
    let custom = super::core_c1::ini_string("capture", "folder", "", 1024);
    let dir = aether_core::pe_info::screenshot_dir(&custom);
    // SAFETY: GetLocalTime has no preconditions.
    let t = unsafe { GetLocalTime() };
    let stamp = format!("{:04}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let mut saved_path = hk_save_shot_in(&dir, &stamp, px, w, h);
    let mut fallback = false;
    if saved_path.is_none() {
        // Windows Security's Controlled folder access blocks unknown apps from writing to Pictures and
        // OneDrive (the open fails with "file not found"). Keep the screenshot in AetherRS's own folder.
        if let Some(fb) = aether_core::pe_info::screenshot_fallback_dir() {
            saved_path = hk_save_shot_in(&fb, &stamp, px, w, h);
            fallback = saved_path.is_some();
        }
    }
    match saved_path {
        Some(ref sp) => {
            let folder = std::path::Path::new(sp)
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Screenshots");
            let msg = if fallback {
                "Folder blocked by Windows Security; saved in AetherRS\\Screenshots".to_string()
            } else {
                format!("Screenshot saved to {folder}")
            };
            crate::shell::toast::hk_toast(&msg, 0xE722);
            if open_snip && crate::apps::enabled(&crate::apps::SNIP) {
                let _ = std::process::Command::new(crate::apps::exe_path(&crate::apps::SNIP)).arg(sp).spawn();
            }
        }
        None if clip => crate::shell::toast::hk_toast("Couldn't save the screenshot; copied to clipboard", 0xE783),
        None => crate::shell::toast::hk_toast("Screenshot failed", 0xE783),
    }
}

/// Save `px` as "Screenshot <stamp>.png" (or "... (n).png" when taken) in `dir`. Returns the path.
fn hk_save_shot_in(dir: &str, stamp: &str, px: &[u8], w: i32, h: i32) -> Option<String> {
    if dir.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    for k in 1..50 {
        let path = if k == 1 {
            format!("{dir}\\Screenshot {stamp}.png")
        } else {
            format!("{dir}\\Screenshot {stamp} ({k}).png")
        };
        if !std::path::Path::new(&path).exists() {
            return hk_save_png(&path, px, w, h).then_some(path);
        }
    }
    None
}

/// Win+Ctrl+C: color filter, only when its shortcut is allowed in Settings.
fn hk_color_filter() {
    // An unreadable value counts as 0, same as `DWORD on = 0` in the source.
    let on = crate::reg::get_dword("Software\\Microsoft\\ColorFiltering", "HotkeyEnabled").unwrap_or(0);
    if on == 0 {
        crate::shell::toast::hk_toast("The color filter shortcut is off in Accessibility settings", 0xE790);
        return;
    }
    let _ = crate::shell::open::shell_exec(None, "atbroker.exe", Some("/colorfiltershortcut"), None);
}

/// A lone Windows key press that did not reach the hook (source HkTaskList, 546–554).
/// Ignored when the hook just handled it (less than 600 ms ago).
pub fn hk_task_list() {
    // SAFETY: GetTickCount has no preconditions.
    let now = unsafe { GetTickCount64() };
    if now.saturating_sub(WIN_KEY_TICK.get()) < 600 {
        return;
    }
    let a = w12_start_shortcut_action(
        true,
        false,
        false,
        WIN_KEY.get(),
        QUITTING.get(),
        !MSG.get().0.is_null(),
    );
    if a != W12_STARTKEY_NONE {
        start_from_key(a as i32);
    }
}

// ---------------------------------------------------------------- shortcut table

const HK_SHELLKEY: i32 = 1;
const HK_START: i32 = 2;
const HK_TASK: i32 = 3;
const HK_MINALL: i32 = 4;
const HK_RESTOREALL: i32 = 5;
const HK_MINOTHERS: i32 = 6;
const HK_PEEK: i32 = 7;
const HK_CYCLE: i32 = 8;
const HK_TRAY: i32 = 9;
const HK_CAL: i32 = 10;
const HK_SNAPMENU: i32 = 11;
const HK_SNAPLAYOUT: i32 = 12;
const HK_OPEN: i32 = 13;
const HK_SHOT: i32 = 14;
const HK_MIC: i32 = 15;
const HK_DOCK: i32 = 16;
const HK_COLOR: i32 = 17;
const HK_INFO: i32 = 18;
const HK_SHOT_WIN: i32 = 19; // Alt+PrtScn: capture the active window
const HK_CLIP: i32 = 20; // Win+V: clipboard history (features/clipboard)
const HK_PASTE_PLAIN: i32 = 28; // Win+Shift+V: paste current clipboard as plain text (C2)
const HK_EMOJI: i32 = 21; // Win+. and Win+;: emoji panel
const HK_TILEALL: i32 = 22; // Win+Alt+T: tile all windows in a grid (snap.rs)
const HK_SHOT_AREA: i32 = 23; // PrtScn: capture overlay (Rectangle / Window / Full screen / Freeform / Record)
const HK_GAMEBAR: i32 = 24; // Win+G: Xbox Game Bar
const HK_GAME_REC: i32 = 25; // Win+Alt+R: Game Bar record or AetherRS Recorder fallback (U4)
const HK_GAME_SHOT: i32 = 26; // Win+Alt+PrtScn: Game Bar screenshot or AetherRS Screenshot fallback (U4)

const HK_ID0: i32 = 0x5700;
const HK_MAXN: usize = 96;
const HK_M_WIN: u32 = MOD_WIN.0;
const HK_M_SHIFT: u32 = MOD_SHIFT.0;
const HK_M_CTRL: u32 = MOD_CONTROL.0;
const HK_M_ALT: u32 = MOD_ALT.0;
const HK_M_NOREPEAT: u32 = MOD_NOREPEAT.0;

/// One shortcut (source struct HkDef). `text` is used by HK_OPEN and HK_INFO; empty when unused.
#[derive(Clone, Copy)]
struct HkDef {
    mods: u32,
    vk: u32,
    act: i32,
    arg: i32,
    arg2: i32,
    text: &'static str,
}

/// Shortcuts with their registration state (source g_hk and g_hkOn).
struct HkSlot {
    def: HkDef,
    on: bool,
}

/// Shell mode shortcut table. Filled by `hotkeys_start`, emptied by `hotkeys_stop`.
static HK_TABLE: SyncCell<RefCell<Vec<HkSlot>>> = SyncCell::new(RefCell::new(Vec::new()));

fn hk_add(t: &mut Vec<HkSlot>, mods: u32, vk: u32, act: i32, arg: i32, arg2: i32, text: &'static str) {
    if t.len() < HK_MAXN {
        t.push(HkSlot {
            def: HkDef {
                mods,
                vk,
                act,
                arg,
                arg2,
                text,
            },
            on: false,
        });
    }
}

/// Fill the table in source order; the index sets the WM_HOTKEY id (HK_ID0 + index). Source HkBuild, 572–624.
fn hk_build() -> Vec<HkSlot> {
    let mut t: Vec<HkSlot> = Vec::with_capacity(HK_MAXN);
    let wm = HK_M_WIN;
    let sm = HK_M_SHIFT;
    let cm = HK_M_CTRL;
    let am = HK_M_ALT;
    // Shortcuts already handled by the hook: registered too so they keep working while an admin window has focus.
    let shell_keys = [
        b'E' as u32,
        b'R' as u32,
        b'I' as u32,
        b'D' as u32,
        b'A' as u32,
        b'X' as u32,
        VK_LEFT.0 as u32,
        VK_RIGHT.0 as u32,
        VK_UP.0 as u32,
        VK_DOWN.0 as u32,
    ];
    for vk in shell_keys {
        hk_add(&mut t, wm, vk, HK_SHELLKEY, vk as i32, 0, "");
    }
    for n in 1..=9u32 {
        let k = b'0' as u32 + n;
        hk_add(&mut t, wm, k, HK_SHELLKEY, k as i32, 0, "");
        hk_add(&mut t, wm | sm, k, HK_DOCK, n as i32, 0, ""); // new instance
        hk_add(&mut t, wm | cm, k, HK_DOCK, n as i32, 1, ""); // last window
        hk_add(&mut t, wm | am, k, HK_DOCK, n as i32, 2, ""); // menu app (jump list)
    }
    hk_add(&mut t, wm | sm, b'S' as u32, HK_SHELLKEY, b'S' as i32, 0, "");
    hk_add(&mut t, wm, b'S' as u32, HK_START, W12_STARTKEY_SEARCH, 0, "");
    hk_add(&mut t, wm, b'Q' as u32, HK_START, W12_STARTKEY_SEARCH, 0, "");
    hk_add(&mut t, wm, VK_TAB.0 as u32, HK_TASK, TK_TASKVIEW, 0, "");
    hk_add(&mut t, wm | cm, b'D' as u32, HK_TASK, TK_DESK_NEW, 0, "");
    hk_add(&mut t, wm | cm, VK_F4.0 as u32, HK_TASK, TK_DESK_CLOSE, 0, "");
    hk_add(&mut t, wm | cm, VK_LEFT.0 as u32, HK_TASK, TK_DESK_GO, -1, "");
    hk_add(&mut t, wm | cm, VK_RIGHT.0 as u32, HK_TASK, TK_DESK_GO, 1, "");
    hk_add(&mut t, wm | cm | sm, VK_LEFT.0 as u32, HK_TASK, TK_MOVE_WIN, -1, "");
    hk_add(&mut t, wm | cm | sm, VK_RIGHT.0 as u32, HK_TASK, TK_MOVE_WIN, 1, "");
    // New shortcuts (they used to do nothing without Explorer).
    hk_add(&mut t, wm, b'M' as u32, HK_MINALL, 0, 0, "");
    hk_add(&mut t, wm | sm, b'M' as u32, HK_RESTOREALL, 0, 0, "");
    hk_add(&mut t, wm, VK_HOME.0 as u32, HK_MINOTHERS, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_COMMA.0 as u32, HK_PEEK, 0, 0, "");
    hk_add(&mut t, wm, b'W' as u32, HK_SHELLKEY, b'D' as i32, 0, ""); // AetherRS widgets live on the desktop: show the desktop
    hk_add(&mut t, wm, b'T' as u32, HK_CYCLE, 1, 0, "");
    hk_add(&mut t, wm | sm, b'T' as u32, HK_CYCLE, -1, 0, "");
    hk_add(&mut t, wm, b'B' as u32, HK_TRAY, 0, 0, "");
    hk_add(&mut t, wm, b'N' as u32, HK_CAL, 0, 0, "");
    hk_add(&mut t, wm | am, b'D' as u32, HK_CAL, 0, 0, "");
    hk_add(&mut t, wm, b'Z' as u32, HK_SNAPMENU, 0, 0, "");
    hk_add(&mut t, wm | am, VK_UP.0 as u32, HK_SNAPLAYOUT, SNL_TOP, 0, "");
    hk_add(&mut t, wm | am, VK_DOWN.0 as u32, HK_SNAPLAYOUT, SNL_BOTTOM, 0, "");
    hk_add(&mut t, wm, VK_PAUSE.0 as u32, HK_OPEN, 0, 0, "ms-settings:about");
    hk_add(&mut t, wm, VK_SNAPSHOT.0 as u32, HK_SHOT, 0, 0, "");
    hk_add(&mut t, wm | am, b'K' as u32, HK_MIC, 0, 0, "");
    hk_add(&mut t, wm | cm, b'O' as u32, HK_OPEN, 0, 0, "osk.exe");
    hk_add(&mut t, wm | cm, b'N' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess-narrator");
    hk_add(&mut t, wm | cm, b'M' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess-magnifier");
    hk_add(&mut t, wm | cm, b'C' as u32, HK_COLOR, 0, 0, "");
    hk_add(&mut t, wm, b'F' as u32, HK_OPEN, 0, 0, "feedback-hub:");
    hk_add(&mut t, wm | cm, b'Q' as u32, HK_OPEN, 0, 0, "ms-quick-assist:");
    // Parts of Explorer/TextInputHost with no replacement yet: say so instead of staying silent.
    hk_add(&mut t, wm, b'V' as u32, HK_CLIP, 0, 0, "");
    hk_add(&mut t, wm | sm, b'V' as u32, HK_PASTE_PLAIN, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_PERIOD.0 as u32, HK_EMOJI, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_1.0 as u32, HK_EMOJI, 0, 0, "");
    hk_add(&mut t, wm, b'H' as u32, HK_INFO, 0, 0, "Voice typing needs regular Windows");
    hk_add(&mut t, wm, b'G' as u32, HK_GAMEBAR, 0, 0, "");
    // Plain PrtScn opens the capture overlay, like Windows 11. Win+PrtScn saves the full screen.
    // Alt+PrtScn: active window. Placed at the end so the indexes (WM_HOTKEY ids) of older shortcuts do not shift.
    hk_add(&mut t, 0, VK_SNAPSHOT.0 as u32, HK_SHOT_AREA, 0, 0, "");
    hk_add(&mut t, am, VK_SNAPSHOT.0 as u32, HK_SHOT_WIN, 0, 0, "");
    hk_add(&mut t, wm | am, b'T' as u32, HK_TILEALL, 0, 0, ""); // tile all windows in a grid
    hk_add(&mut t, wm | sm, b'F' as u32, HK_OPEN, 0, 0, "aethersearch.exe"); // Fast File Search (Win+Shift+F)
    hk_add(&mut t, wm, b'U' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess"); // Accessibility
    hk_add(&mut t, wm, VK_OEM_PLUS.0 as u32, HK_OPEN, 0, 0, "magnify.exe"); // Magnifier (Win+Esc closes it)
    hk_add(&mut t, wm, VK_ADD.0 as u32, HK_OPEN, 0, 0, "magnify.exe");
    hk_add(&mut t, wm, b'0' as u32, HK_SHELLKEY, b'0' as i32, 0, ""); // tenth app
    hk_add(&mut t, wm | am, b'R' as u32, HK_GAME_REC, 0, 0, ""); // Win+Alt+R (U4)
    hk_add(&mut t, wm | am, VK_SNAPSHOT.0 as u32, HK_GAME_SHOT, 0, 0, ""); // Win+Alt+PrtScn (U4)
    t
}

/// Shortcut name for failure messages, e.g. "Win+Ctrl+D" (source HkName, 626–633).
fn hk_name(d: &HkDef) -> String {
    let key = if d.vk >= b'0' as u32 && d.vk <= b'Z' as u32 {
        (d.vk as u8 as char).to_string()
    } else {
        format!("vk{:02X}", d.vk)
    };
    format!(
        "Win{}{}{}+{}",
        if d.mods & HK_M_CTRL != 0 { "+Ctrl" } else { "" },
        if d.mods & HK_M_SHIFT != 0 { "+Shift" } else { "" },
        if d.mods & HK_M_ALT != 0 { "+Alt" } else { "" },
        key
    )
}

/// Register shell mode shortcuts on the MSG message window and log failures (source HotkeysStart, 635–651).
pub fn hotkeys_start() {
    let msg = MSG.get();
    if msg.0.is_null() {
        return;
    }
    crate::features::clipboard::start(msg);
    let mut t = hk_build();
    let mut ok = 0usize;
    let mut taken = String::new();
    for (i, slot) in t.iter_mut().enumerate() {
        let id = HK_ID0 + i as i32;
        // SAFETY: msg is the shell's message window; the id is unique within the HK_ID0 range.
        slot.on = unsafe {
            RegisterHotKey(Some(msg), id, HOT_KEY_MODIFIERS(slot.def.mods | HK_M_NOREPEAT), slot.def.vk)
        }
        .is_ok();
        if slot.on {
            ok += 1;
            continue;
        }
        let nm = hk_name(&slot.def);
        if taken.len() + nm.len() + 2 < 400 {
            if !taken.is_empty() {
                taken.push(' ');
            }
            taken.push_str(&nm);
        }
    }
    let total = t.len();
    let suffix = if taken.is_empty() {
        String::new()
    } else {
        format!(": {}", taken)
    };
    log(&format!(
        "shell mode shortcuts: {} registered, {} held by other processes{}",
        ok,
        total - ok,
        suffix
    ));
    *HK_TABLE.borrow_mut() = t;
}

/// Release all shell mode shortcuts and close the peek window (source HotkeysStop, 653–660).
pub fn hotkeys_stop() {
    let msg = MSG.get();
    if msg.0.is_null() {
        return;
    }
    crate::features::clipboard::stop(msg);
    {
        let mut t = HK_TABLE.borrow_mut();
        for (i, slot) in t.iter_mut().enumerate() {
            if slot.on {
                // SAFETY: the id is the same as registered by hotkeys_start.
                let _ = unsafe { UnregisterHotKey(Some(msg), HK_ID0 + i as i32) };
                slot.on = false;
            }
        }
        t.clear();
    }
    hk_peek_end();
}

/// Run the shortcut action for WM_HOTKEY id `id`. false when the id is not in this table (source HotkeyRun, 663–694).
pub fn hotkey_run(id: i32) -> bool {
    if crate::features::personal::shortcuts::key_pressed(id) {
        return true;
    }
    let i = id - HK_ID0;
    if i < 0 || !SHELL_MODE.get() {
        return false;
    }
    // Copy the definition so the table borrow ends before any action runs.
    let def = {
        let t = HK_TABLE.borrow();
        match t.get(i as usize) {
            Some(slot) => slot.def,
            None => return false,
        }
    };
    run_def(def);
    true
}

/// An action chosen by name (features/personal): the same code as the built-in shortcut.
pub(crate) fn action_run(name: &str) {
    let (act, arg) = match name {
        "start" => (HK_START, 0),
        "desktop" => (HK_SHELLKEY, b'D' as i32),
        "taskview" => (HK_TASK, TK_TASKVIEW),
        "notifications" => (HK_CAL, 0),
        "tile" => (HK_TILEALL, 0),
        "snap" => (HK_SNAPMENU, 0),
        "shot" => (HK_SHOT_AREA, 0),
        "clipboard" => (HK_CLIP, 0),
        "emoji" => (HK_EMOJI, 0),
        "mic" => (HK_MIC, 0),
        _ => return,
    };
    run_def(HkDef { mods: 0, vk: 0, act, arg, arg2: 0, text: "" });
}

fn run_def(def: HkDef) {
    match def.act {
        HK_SHELLKEY => {
            shell_key(def.arg);
        }
        HK_START => {
            // SAFETY: GetTickCount has no preconditions.
            WIN_KEY_TICK.set(unsafe { GetTickCount64() });
            start_from_key(def.arg as i32);
        }
        HK_TASK => {
            let tk = TK_MSG.get();
            if !tk.0.is_null() {
                // SAFETY: tk is the shell's TaskView window; WPARAM/LPARAM only hold numbers.
                let _ = unsafe {
                    PostMessageW(Some(tk), WM_W12_TASK, WPARAM(def.arg as usize), LPARAM(def.arg2 as isize))
                };
            }
        }
        HK_MINALL => {
            desk_minimize_all(None);
        }
        HK_RESTOREALL => {
            desk_restore_all();
        }
        HK_MINOTHERS => {
            // Second Win+Home: restore all windows.
            if !desk_restore_all() {
                // SAFETY: GetForegroundWindow has no preconditions.
                let fg = unsafe { GetForegroundWindow() };
                if !fg.0.is_null() && is_task_window(fg) {
                    desk_minimize_all(Some(fg));
                }
            }
        }
        HK_PEEK => {
            hk_peek();
        }
        HK_CYCLE => {
            hk_cycle_dock(def.arg);
        }
        HK_TRAY => {
            if !crate::features::bar_place::bar_on(crate::bar_plan::Part::Hidden) {
                // The button is not on the taskbar; the icons still are within reach.
                let work = super::monitors::target_monitor().work;
                crate::features::tray::toggle(work.right - s(200.0), work.bottom);
            } else if !hk_item(IT_CHEV) {
                crate::shell::toast::hk_toast("No hidden tray icons", 0xE946);
            }
        }
        HK_CAL => {
            hk_calendar();
        }
        HK_SNAPMENU => {
            crate::features::desktop::menu::desk_menu_close();
            crate::features::snap::place::snap_layout_menu();
        }
        HK_TILEALL => {
            crate::features::snap::place::tile_all_windows();
        }
        HK_SNAPLAYOUT => {
            // SAFETY: GetForegroundWindow has no preconditions.
            let fg = unsafe { GetForegroundWindow() };
            crate::features::snap::place::snap_layout(fg, def.arg);
        }
        HK_OPEN => {
            crate::shell::open::shell_open(def.text);
        }
        HK_SHOT => {
            hk_screenshot();
        }
        HK_SHOT_WIN => {
            hk_screenshot_window();
        }
        HK_SHOT_AREA => {
            crate::features::capture::area::shot_area_start();
        }
        HK_MIC => {
            hk_mic_mute();
        }
        HK_DOCK => {
            hk_dock(def.arg, def.arg2);
        }
        HK_COLOR => {
            hk_color_filter();
        }
        HK_CLIP => {
            crate::features::clipboard::toggle();
        }
        HK_PASTE_PLAIN => {
            crate::features::clipboard::paste_plain();
        }
        HK_EMOJI => {
            crate::features::emoji::emo_toggle();
        }
        HK_INFO => {
            crate::shell::toast::hk_toast(def.text, 0xE946);
        }
        HK_GAMEBAR => crate::shell::open::packaged::game_bar(),
        HK_GAME_REC => {
            if matches!(crate::gamebar::detect(), crate::gamebar::Status::Installed(_)) && crate::gamebar::is_enabled() {
                crate::shell::open::packaged::game_bar();
            } else {
                crate::shell::open::shell_open("aetherrecorder.exe");
                crate::shell::toast::hk_toast("Game Bar unavailable \u{2014} opened AetherRS Sound Recorder", 0xE720);
            }
        }
        HK_GAME_SHOT => {
            if matches!(crate::gamebar::detect(), crate::gamebar::Status::Installed(_)) && crate::gamebar::is_enabled() {
                crate::shell::open::packaged::game_bar();
            } else {
                hk_screenshot_window();
            }
        }
        _ => {}
    }
}
