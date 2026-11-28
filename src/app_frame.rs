//! Window chrome shared by the AetherRS apps (Photos, Media Player): theme, dark title bar, Mica, themed popup
//! menus, saved window position, and borderless full screen.

use windows::core::{w, BOOL, PCSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Theme from AetherRS Settings (`[shell] theme`: dark by default, or light, or follow Windows).
pub fn want_dark() -> bool {
    let st = crate::aether_settings::model::Store::new();
    match st.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "light" => false,
        "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        _ => true,
    }
}

/// Dark or light title bar; `mica` asks DWM for the Mica backdrop behind a transparent client area.
pub fn apply_frame(h: HWND, dark: bool, mica: bool) {
    let d = BOOL(dark as i32);
    let backdrop: i32 = if mica { 2 } else { 1 };
    // SAFETY: DWM attributes with pointers to local values.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
    }
}

/// Popup menus follow the app theme (uxtheme SetPreferredAppMode #135, FlushMenuThemes #136).
pub fn menu_theme(dark: bool) {
    // SAFETY: uxtheme is a system DLL; both exports exist since Windows 10 1903 and are checked for null.
    unsafe {
        let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        if let Some(f) = GetProcAddress(ux, PCSTR(135 as *const u8)) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(if dark { 2 } else { 3 });
        }
        if let Some(f) = GetProcAddress(ux, PCSTR(136 as *const u8)) {
            let flush: extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

/// Remember the normal window rectangle and maximized state under `HKCU\Software\Win12Shell\<key>`.
/// `normal` is the placement saved before full screen, if the window is full screen now.
pub fn save_window(h: HWND, key: &str, normal: Option<WINDOWPLACEMENT>) {
    let wp = normal.or_else(|| {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // SAFETY: local struct.
        unsafe { GetWindowPlacement(h, &mut wp) }.ok().map(|_| wp)
    });
    if let Some(wp) = wp {
        let r = wp.rcNormalPosition;
        let max = (wp.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, key, &format!("{},{},{},{},{}", r.left, r.top, r.right, r.bottom, max));
    }
}

/// Put the window back where `save_window` left it. False when nothing usable was saved.
pub fn restore_window(h: HWND, key: &str) -> bool {
    let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, key) else { return false };
    let v: Vec<i32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 5 || v[2] - v[0] < 300 || v[3] - v[1] < 200 {
        return false;
    }
    let r = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] };
    // SAFETY: local rect; window owned by this process.
    unsafe {
        if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).0.is_null() {
            return false;
        }
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if v[4] != 0 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: r,
            ..Default::default()
        };
        SetWindowPlacement(h, &wp).is_ok()
    }
}

/// Window state saved while full screen.
#[derive(Clone, Copy)]
pub struct Saved {
    pub wp: WINDOWPLACEMENT,
    style: isize,
}

/// Cover the window's monitor with no frame. Keep the result to undo it with `leave_full`.
pub fn enter_full(h: HWND) -> Saved {
    // SAFETY: window owned by this thread; local structs.
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(h, &mut wp);
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        SetWindowLongPtrW(h, GWL_STYLE, (style & !(WS_OVERLAPPEDWINDOW.0 as isize)) | WS_POPUP.0 as isize);
        let r = mi.rcMonitor;
        let _ = SetWindowPos(h, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        Saved { wp, style }
    }
}

pub fn leave_full(h: HWND, s: Saved) {
    // SAFETY: window owned by this thread; the saved values came from `enter_full`.
    unsafe {
        SetWindowLongPtrW(h, GWL_STYLE, s.style);
        let _ = SetWindowPlacement(h, &s.wp);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
    }
}

/// Registered message that AetherRS Settings broadcasts after saving settings.ini.
pub fn settings_msg() -> u32 {
    // SAFETY: NUL-terminated literal.
    unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) }
}

/// Load the embedded big and small app icons (resource ID 1) from the current executable.
pub fn load_app_icons() -> (HICON, HICON) {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let Ok(inst) = (unsafe { GetModuleHandleW(PCWSTR::null()) }) else {
        return (HICON::default(), HICON::default());
    };
    let load = |cx_metric, cy_metric| -> HICON {
        unsafe {
            let cx = GetSystemMetrics(cx_metric);
            let cy = GetSystemMetrics(cy_metric);
            LoadImageW(Some(inst.into()), PCWSTR(1 as *const u16), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        }
    };
    (load(SM_CXICON, SM_CYICON), load(SM_CXSMICON, SM_CYSMICON))
}
