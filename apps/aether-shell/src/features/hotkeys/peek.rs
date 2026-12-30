//! Win+comma: a look at the desktop while the Windows key is held.

use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DESK;
use aether_shell_rt::win::HI;

// Topmost window holding a DWM thumbnail of the AetherRS desktop (DESK). Source: g_hkPeekWnd, g_hkPeekTh, g_hkPeekT0.
static HK_PEEK_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static HK_PEEK_TH: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
static HK_PEEK_T0: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static HK_PEEK_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// HkPeekEnd: release the DWM thumbnail then destroy the peek window.
pub(super) fn hk_peek_end() {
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
pub(super) fn hk_peek() {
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
