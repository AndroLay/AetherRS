//! Window chrome shared by the AetherRS apps (Photos, Media Player): theme, dark title bar, Mica, themed popup
//! menus, saved window position, and borderless full screen.

use windows::core::{w, BOOL, PCSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawTextW, FillRect, GetPixel, SelectObject, SetBkMode, SetTextColor, DT_END_ELLIPSIS, DT_NOPREFIX,
    DT_SINGLELINE, HDC, HGDIOBJ, TRANSPARENT,
};
use windows::Win32::Graphics::Gdi::{UpdateWindow, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Theme from AetherRS Settings (`[shell] theme`: dark by default, or light, or follow Windows).
/// Every app asks this at startup and when settings change, so the animation preset is picked up here too.
pub fn want_dark() -> bool {
    let st = crate::ini::IniStore::new();
    crate::anim::set_preset_str(&st.get("shell", "animpreset").unwrap_or_default());
    crate::lang::follow(&st.get("shell", "language").unwrap_or_default());
    crate::corners::set_str(&st.get("shell", "corners").unwrap_or_default());
    if let Some(dark) = crate::contrast::dark() {
        return dark;
    }
    match st.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "light" => false,
        "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        _ => true,
    }
}

/// The name of the app in its title bar, in the language of the settings, also when that changes while it is open. The
/// window also hears of a new contrast theme here.
pub fn follow_title(h: HWND, name: &'static str) {
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    static NAME: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> windows::Win32::Foundation::LRESULT {
        // The app reads the settings first.
        // SAFETY: passes on the message Windows gave us.
        let r = unsafe { DefSubclassProc(h, m, wp, lp) };
        if m == WM_SYSCOLORCHANGE {
            // Another contrast theme: everything takes on its colors.
            // SAFETY: a message without a pointer to our own window.
            let _ = unsafe { PostMessageW(Some(h), settings_msg(), WPARAM(0), LPARAM(0)) };
        }
        if m == settings_msg() {
            if let Some(n) = NAME.get() {
                let t = crate::wide::to_wide_z(&crate::lang::tr(n));
                // SAFETY: the window the message is for; the text lives for the call.
                let _ = unsafe { SetWindowTextW(h, crate::wide::pcw(&t)) };
            }
        }
        r
    }
    let _ = NAME.set(name);
    // SAFETY: our own window, on its own thread; the procedure lives as long as the program.
    unsafe {
        let _ = SetWindowSubclass(h, Some(proc), 0xA8, 0);
    }
}

/// Dark or light title bar; `mica` asks DWM for the Mica backdrop behind a transparent client area.
pub fn apply_frame(h: HWND, dark: bool, mica: bool) {
    let d = BOOL(dark as i32);
    let backdrop: i32 = if mica && crate::contrast::now().is_none() { 2 } else { 1 };
    // 0 leaves it to Windows.
    let corner: u32 = if crate::corners::part() == 0 { 1 } else { 0 };
    // SAFETY: DWM attributes with pointers to local values.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
        let _ = DwmSetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const u32 as _, 4);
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

/// Remember the normal window rectangle and maximized state under `HKCU\Software\AetherRS\<key>`.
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
    let mut r = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] };
    // SAFETY: local rect; window owned by this process.
    unsafe {
        let mon = MonitorFromRect(&r, MONITOR_DEFAULTTONULL);
        if mon.0.is_null() {
            return false;
        }
        // Clamp saved size and position into the target monitor's work area (safe across 1280..8K transitions).
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let wa = mi.rcWork;
            let ww = (wa.right - wa.left).max(320);
            let wh = (wa.bottom - wa.top).max(240);
            let w = (r.right - r.left).clamp(320, ww);
            let h_px = (r.bottom - r.top).clamp(240, wh);
            let left = r.left.clamp(wa.left, (wa.right - w).max(wa.left));
            let top = r.top.clamp(wa.top, (wa.bottom - h_px).max(wa.top));
            r = RECT { left, top, right: left + w, bottom: top + h_px };
        }
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if v[4] != 0 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: r,
            ..Default::default()
        };
        show_placed(h, &wp)
    }
}

/// Show a new top-level window already painted, with Windows' normal opening animation. Use instead of
/// `ShowWindow(h, SW_SHOW)` for the first show of an app window.
///
/// The first frame is painted while the window is cloaked and not yet active, then the window is shown for
/// real: Windows plays its opening animation over a finished window, never over a blank one.
pub fn show_first(h: HWND) {
    keep_on_screen(h);
    // SAFETY: h is a window owned by the calling thread.
    unsafe {
        if crate::anim::is_enabled() {
            reveal_hidden(h);
            let _ = ShowWindow(h, SW_SHOW);
            let _ = UpdateWindow(h);
        } else {
            reveal(h, || {
                let _ = ShowWindow(h, SW_SHOW);
            });
        }
    }
}

/// The part of its screen that windows may use.
fn work_area(h: HWND) -> Option<RECT> {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: plain questions about a window's screen; local buffer.
    let ok = unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() };
    (ok && mi.rcWork.right > mi.rcWork.left && mi.rcWork.bottom > mi.rcWork.top).then_some(mi.rcWork)
}

/// Where a window has to go to be on the screen with all its edges. None = it is already.
pub fn inside(r: RECT, wa: RECT) -> Option<RECT> {
    let (w, tall) = ((r.right - r.left).min(wa.right - wa.left), (r.bottom - r.top).min(wa.bottom - wa.top));
    let (left, top) = (r.left.clamp(wa.left, wa.right - w), r.top.clamp(wa.top, wa.bottom - tall));
    let to = RECT { left, top, right: left + w, bottom: top + tall };
    (to != r).then_some(to)
}

/// On a small screen or with large text a window can be larger than its screen: its buttons would be out of reach.
pub fn keep_on_screen(h: HWND) {
    let mut r = RECT::default();
    // SAFETY: h is a window owned by the calling thread; local buffer.
    unsafe {
        if IsZoomed(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return;
        }
        if let Some(to) = work_area(h).and_then(|wa| inside(r, wa)) {
            let _ = SetWindowPos(h, None, to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Paint `h` once while it is invisible (warms up fonts, icons, and layout), leaving it hidden.
fn reveal_hidden(h: HWND) {
    // SAFETY: h is owned by the calling thread; attributes point to local values.
    unsafe {
        let on = BOOL(1);
        if DwmSetWindowAttribute(h, DWMWA_CLOAK, &on as *const BOOL as _, 4).is_err() {
            return;
        }
        let _ = ShowWindow(h, SW_SHOWNA);
        let _ = UpdateWindow(h);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let off = BOOL(0);
        let _ = DwmSetWindowAttribute(h, DWMWA_CLOAK, &off as *const BOOL as _, 4);
    }
}

/// `SetWindowPlacement` for the first show, painted and animated like `show_first`.
pub fn show_placed(h: HWND, wp: &WINDOWPLACEMENT) -> bool {
    // SAFETY: h is a window owned by the calling thread; wp is a valid placement.
    unsafe {
        if crate::anim::is_enabled() && wp.showCmd == SW_SHOWNORMAL.0 as u32 {
            let hidden = WINDOWPLACEMENT { showCmd: SW_HIDE.0 as u32, ..*wp };
            if SetWindowPlacement(h, &hidden).is_ok() {
                show_first(h);
                return true;
            }
        }
        let mut ok = false;
        reveal(h, || ok = SetWindowPlacement(h, wp).is_ok());
        ok
    }
}

/// Cloak `h`, run `show` (ShowWindow / SetWindowPlacement), paint the first frame synchronously, then
/// uncloak. The window appears in one step at its final size, with no blank or white client and no
/// resize jump while it opens.
pub fn reveal(h: HWND, show: impl FnOnce()) {
    // SAFETY: DWM attribute with a pointer to a local value; h is owned by the calling thread.
    unsafe {
        let on = BOOL(1);
        let cloaked = DwmSetWindowAttribute(h, DWMWA_CLOAK, &on as *const BOOL as _, 4).is_ok();
        show();
        let _ = UpdateWindow(h);
        if cloaked {
            let off = BOOL(0);
            let _ = DwmSetWindowAttribute(h, DWMWA_CLOAK, &off as *const BOOL as _, 4);
        }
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

/// In the `lParam` of `settings_msg`: only the color of the wallpaper changed. The shell need not read everything again.
pub const ACCENT_ONLY: isize = 0x4143;

/// Registered message that AetherRS Settings broadcasts after saving settings.ini.
pub fn settings_msg() -> u32 {
    // SAFETY: NUL-terminated literal.
    unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) }
}

/// Non-blocking broadcast notifying all open AetherRS windows and shell surfaces to reload settings.ini.
pub fn broadcast_settings_changed() {
    let msg = settings_msg();
    if msg != 0 {
        // SAFETY: `PostMessageW(HWND_BROADCAST, ...)` is asynchronous and never blocks on hung windows.
        let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)) };
    }
}

/// Load the embedded big and small app icons (resource ID 1) from the current executable.
pub fn load_app_icons() -> (HICON, HICON) {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: only a question to Windows.
    let Ok(inst) = (unsafe { GetModuleHandleW(PCWSTR::null()) }) else {
        return (HICON::default(), HICON::default());
    };
    let load = |cx_metric, cy_metric| -> HICON {
        // SAFETY: only questions to Windows; 1 is the number of our icon.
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

const REG_WALLPAPER_ACCENT: &str = "WallpaperAccent";

/// The accent color chosen in Settings, for every program of AetherRS: bit 24 = own color, `ACCENT_WINDOWS` = the one
/// of Windows, 0 or missing = from the wallpaper.
const REG_ACCENT_CHOICE: &str = "AccentChoice";
const ACCENT_WINDOWS: u32 = 0x0200_0000;

/// Value for `[shell] accent`: "" = wallpaper, "windows", or `RRGGBB`.
pub fn accent_choice(v: &str) -> u32 {
    let v = v.trim().trim_start_matches('#');
    if v.eq_ignore_ascii_case("windows") {
        ACCENT_WINDOWS
    } else if v.len() == 6 {
        u32::from_str_radix(v, 16).map_or(0, |c| 0x0100_0000 | c)
    } else {
        0
    }
}

/// Make the choice known to all programs. true = it is a new one.
pub fn publish_accent_choice(v: &str) -> bool {
    let new = accent_choice(v);
    let old = crate::reg::get_dword(crate::reg::OUR_KEY, REG_ACCENT_CHOICE).unwrap_or(0);
    old != new && crate::reg::set_our_dword(REG_ACCENT_CHOICE, new)
}

pub use aether_theme::{contrast_on_accent, dominant_wallpaper_rgb, harmonize_accent};

/// Persist the desktop wallpaper's dominant accent in `HKCU\Software\AetherRS\WallpaperAccent`
/// (4-byte DWORD, bit 24 = valid) and broadcast `AetherRS.SettingsChanged` when it changes.
pub fn publish_wallpaper_accent(dom: Option<(u8, u8, u8)>) {
    let val = match dom {
        Some((r, g, b)) => 0x0100_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
        None => 0u32,
    };
    let prev = crate::reg::get_dword(crate::reg::OUR_KEY, REG_WALLPAPER_ACCENT).unwrap_or(u32::MAX);
    if prev != val {
        let _ = crate::reg::set_our_dword(REG_WALLPAPER_ACCENT, val);
        let msg = settings_msg();
        if msg != 0 {
            // SAFETY: non-blocking broadcast to top-level windows so all open AetherRS apps repaint live.
            unsafe {
                let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(ACCENT_ONLY));
            }
        }
    }
}

/// Resolve the unified AetherRS accent color (0 extra RAM/CPU — single 4-byte registry read):
/// 1. Dominant desktop wallpaper color published by `aethershell` (`WallpaperAccent`), so switching
///    to a blue/red/purple wallpaper automatically adapts every AetherRS window.
/// 2. Windows `AccentPalette` / `DWM\AccentColor` fallback when monochrome or standalone.
pub fn adaptive_accent(dark: bool) -> (u8, u8, u8) {
    if let Some(c) = crate::contrast::now() {
        let f = |v: f32| (v * 255.0).round() as u8;
        return (f(c.mark.r), f(c.mark.g), f(c.mark.b));
    }
    use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};

    // 0. The user's own choice comes first.
    let choice = crate::reg::get_dword(crate::reg::OUR_KEY, REG_ACCENT_CHOICE).unwrap_or(0);
    if choice & 0xFF00_0000 == 0x0100_0000 {
        return harmonize_accent((choice >> 16) as u8, (choice >> 8) as u8, choice as u8, dark);
    }

    // 1. Live dominant wallpaper accent (unless Windows AutoColorization is explicitly active,
    //    in which case Windows already updates AccentPalette from the wallpaper).
    let win_auto = choice == ACCENT_WINDOWS || crate::reg::get_dword(r"Control Panel\Desktop", "AutoColorization").unwrap_or(0) != 0;
    if !win_auto {
        if let Some(v) = crate::reg::get_dword(crate::reg::OUR_KEY, REG_WALLPAPER_ACCENT) {
            if (v & 0x0100_0000) != 0 {
                let (r, g, b) = (((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8);
                return harmonize_accent(r, g, b, dark);
            }
        }
    }

    // 2. Windows Explorer AccentPalette (exact system accent shade for dark/light mode).
    let mut buf = [0u8; 32];
    let mut n = buf.len() as u32;
    // SAFETY: the names end with a zero, and the size given is the one of our own buffer.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut n),
        )
    }
    .is_ok();
    if ok && n >= 28 {
        let i = if dark { 1 } else { 4 } * 4;
        return (buf[i], buf[i + 1], buf[i + 2]);
    }

    // 3. DWM Colorization fallback.
    let mut c = 0u32;
    let mut opaque = BOOL(0);
    // SAFETY: the output is ours and lives for the call.
    if unsafe { DwmGetColorizationColor(&mut c, &mut opaque) }.is_ok() && c != 0 {
        return harmonize_accent((c >> 16) as u8, (c >> 8) as u8, c as u8, dark);
    }

    // 4. Default Windows accent blue.
    if dark { (96, 205, 255) } else { (0, 95, 184) }
}

/// Pure Win32 native modal single-line text prompt dialog (0 `.NET`, 0 `powershell.exe`, instant popup).
/// Must be called outside any active `RefCell` mutable borrow of owner window state.
pub fn prompt_text(owner: HWND, title: &str, label: &str, initial: &str) -> Option<String> {
    use std::cell::RefCell;
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::Graphics::Gdi::{CreateFontW, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, HBRUSH, OUT_TT_PRECIS, SetBkColor};
    use windows::Win32::UI::Controls::SetWindowTheme;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN};
    use crate::wide::{pcw, to_wide_z};

    const ID_EDIT: usize = 101;
    const ID_OK: usize = 102;
    const ID_CANCEL: usize = 103;
    const EM_SETSEL: u32 = 0x00B1;

    struct PromptState {
        edit: HWND,
        done: bool,
        accepted: bool,
        value: String,
    }

    thread_local! {
        static PROMPT: RefCell<Option<PromptState>> = const { RefCell::new(None) };
        /// Ground and text box of the dialog: color and brush; then the color of the text.
        static LOOK: std::cell::Cell<[(COLORREF, HBRUSH); 2]> = const { std::cell::Cell::new([(COLORREF(0), HBRUSH(std::ptr::null_mut())); 2]) };
        static INK: std::cell::Cell<COLORREF> = const { std::cell::Cell::new(COLORREF(0)) };
    }

    unsafe extern "system" fn prompt_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_ERASEBKGND => {
                let mut r = RECT::default();
                // SAFETY: the DC comes with the message, the brush lives as long as the dialog.
                unsafe {
                    let _ = GetClientRect(h, &mut r);
                    FillRect(HDC(wp.0 as *mut _), &r, LOOK.get()[0].1);
                }
                return LRESULT(1);
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                let (ground, brush) = LOOK.get()[usize::from(msg == WM_CTLCOLOREDIT)];
                let dc = HDC(wp.0 as *mut _);
                // SAFETY: as above.
                unsafe {
                    SetTextColor(dc, INK.get());
                    SetBkColor(dc, ground);
                }
                return LRESULT(brush.0 as isize);
            }
            WM_COMMAND => {
                let id = wp.0 & 0xFFFF;
                if id == ID_OK || id == ID_CANCEL {
                    PROMPT.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            if id == ID_OK && !st.edit.0.is_null() {
                                // SAFETY: no pointers; a window that is gone gives an error.
                                let len = unsafe { GetWindowTextLengthW(st.edit) }.max(0) as usize;
                                let mut buf = vec![0u16; len + 1];
                                // SAFETY: the output is ours and lives for the call.
                                let got = unsafe { GetWindowTextW(st.edit, &mut buf) } as usize;
                                st.value = String::from_utf16_lossy(&buf[..got.min(len)]);
                                st.accepted = true;
                            }
                            st.done = true;
                        }
                    });
                    // SAFETY: no pointers; a window that is gone gives an error.
                    let _ = unsafe { DestroyWindow(h) };
                    return LRESULT(0);
                }
            }
            WM_CLOSE => {
                PROMPT.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.done = true;
                    }
                });
                // SAFETY: no pointers; a window that is gone gives an error.
                let _ = unsafe { DestroyWindow(h) };
                return LRESULT(0);
            }
            _ => {}
        }
        // SAFETY: only passes the message on.
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }

    let cls = to_wide_z("AetherNativePromptDlg");
    // SAFETY: only a question to Windows.
    let hi = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(prompt_proc),
        hInstance: hi.into(),
        // SAFETY: only a question to Windows.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    // SAFETY: the names end with a zero and live for the call.
    unsafe {
        let _ = RegisterClassExW(&wc);
    }

    let dark = want_dark();
    let plain = |c: crate::canvas::Color| COLORREF((c.r * 255.0) as u32 | ((c.g * 255.0) as u32) << 8 | ((c.b * 255.0) as u32) << 16);
    // SAFETY: no pointers; both are given back at the end.
    let brush = |c: COLORREF| (c, unsafe { CreateSolidBrush(c) });
    let (ground, field, ink) = match crate::contrast::now() {
        Some(h) => (plain(h.ground), plain(h.ground), plain(h.ink)),
        None => {
            let t = |lift| plain(crate::canvas::tint(dark, lift));
            (t(0.03), if dark { t(0.09) } else { COLORREF(0x00FF_FFFF) }, if dark { COLORREF(0x00F8_F5F4) } else { COLORREF(0x0026_1816) })
        }
    };
    LOOK.set([brush(ground), brush(field)]);
    INK.set(ink);
    // SAFETY: a question about a window; 0 when it is gone.
    let dpi = match unsafe { GetDpiForWindow(owner) } {
        0 => 96,
        d => d as i32,
    };
    let s = |v: i32| v * dpi / 96;

    let mut orc = RECT::default();
    let (dw, dh) = (s(440), s(168));
    // SAFETY: the output is ours and lives for the call.
    let (dx, dy) = if unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
        (orc.left + (orc.right - orc.left - dw) / 2, orc.top + (orc.bottom - orc.top - dh) / 2)
    } else {
        (300, 260)
    };

    let title_w = to_wide_z(title);
    // SAFETY: the names end with a zero and live for the call.
    let dlg = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            pcw(&cls),
            pcw(&title_w),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            dx,
            dy,
            dw,
            dh,
            Some(owner),
            None,
            Some(hi.into()),
            None,
        )
    }
    .ok()?;

    apply_frame(dlg, dark, false);
    // SAFETY: a constant name; given back below.
    let font = unsafe { CreateFontW(-s(13), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Variable Text")) };

    let lbl_w = to_wide_z(label);
    let init_w = to_wide_z(initial);
    let static_cls = to_wide_z("STATIC");
    let edit_cls = to_wide_z("EDIT");
    let btn_cls = to_wide_z("BUTTON");
    let ok_w = to_wide_z("OK");
    let cancel_w = to_wide_z("Cancel");

    // SAFETY: the names end with a zero and live for the call.
    let edit = unsafe {
        let lbl = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&static_cls),
            pcw(&lbl_w),
            WS_CHILD | WS_VISIBLE,
            s(16),
            s(14),
            s(396),
            s(22),
            Some(dlg),
            None,
            Some(hi.into()),
            None,
        )
        .unwrap_or_default();
        let ed = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&edit_cls),
            pcw(&init_w),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            s(16),
            s(42),
            s(396),
            s(26),
            Some(dlg),
            Some(HMENU(ID_EDIT as *mut _)),
            Some(hi.into()),
            None,
        )
        .unwrap_or_default();
        let ok_b = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&btn_cls),
            pcw(&ok_w),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            s(242),
            s(84),
            s(80),
            s(28),
            Some(dlg),
            Some(HMENU(ID_OK as *mut _)),
            Some(hi.into()),
            None,
        )
        .unwrap_or_default();
        let ca_b = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&btn_cls),
            pcw(&cancel_w),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            s(332),
            s(84),
            s(80),
            s(28),
            Some(dlg),
            Some(HMENU(ID_CANCEL as *mut _)),
            Some(hi.into()),
            None,
        )
        .unwrap_or_default();
        for ch in [lbl, ed, ok_b, ca_b] {
            if !ch.0.is_null() {
                let _ = SetWindowTheme(ch, if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, None);
                let _ = SendMessageW(ch, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            }
        }
        if !ed.0.is_null() {
            let _ = SendMessageW(ed, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        ed
    };

    PROMPT.with(|c| {
        *c.borrow_mut() = Some(PromptState {
            edit,
            done: false,
            accepted: false,
            value: String::new(),
        });
    });

    // SAFETY: no pointers; a window that is gone gives an error.
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = SetFocus(Some(edit));
    }

    let mut msg = MSG::default();
    loop {
        let done = PROMPT.with(|c| c.borrow().as_ref().map_or(true, |s| s.done));
        if done {
            break;
        }
        // SAFETY: the output is ours and lives for the call.
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        if msg.message == WM_KEYDOWN {
            if msg.wParam.0 == VK_RETURN.0 as usize {
                // SAFETY: a message without pointers.
                unsafe {
                    let _ = PostMessageW(Some(dlg), WM_COMMAND, WPARAM(ID_OK), LPARAM(0));
                }
                continue;
            } else if msg.wParam.0 == VK_ESCAPE.0 as usize {
                // SAFETY: a message without pointers.
                unsafe {
                    let _ = PostMessageW(Some(dlg), WM_COMMAND, WPARAM(ID_CANCEL), LPARAM(0));
                }
                continue;
            }
        }
        // SAFETY: the message that was just taken.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // SAFETY: no pointers; a window that is gone gives an error.
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
        // The dialog is gone, nothing uses them any more.
        let _ = DeleteObject(font.into());
        for (_, b) in LOOK.get() {
            let _ = DeleteObject(b.into());
        }
    }

    PROMPT.with(|c| c.borrow_mut().take().filter(|s| s.accepted).map(|s| s.value))
}

/// Handling for a message that arrives while the app's state is already in use by an outer message.
/// Closing still ends the app; painting is left to the outer message's own refresh.
pub fn busy_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: default processing of a message for a window of this thread.
    unsafe {
        match msg {
            WM_DESTROY => {
                PostQuitMessage(0);
                windows::Win32::Foundation::LRESULT(0)
            }
            WM_ERASEBKGND => windows::Win32::Foundation::LRESULT(1),
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

/// Answer to WM_GETMINMAXINFO: the window can't get smaller than its content needs (in DIP), but always fits its screen.
pub fn keep_min_size(h: HWND, lp: LPARAM, w: f32, tall: f32) {
    if lp.0 == 0 {
        return;
    }
    // SAFETY: lp points to the MINMAXINFO of the message being handled.
    unsafe {
        let k = windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96) as f32 / 96.0;
        let mi = &mut *(lp.0 as *mut MINMAXINFO);
        let (most_w, most_h) = work_area(h).map_or((i32::MAX, i32::MAX), |a| (a.right - a.left, a.bottom - a.top));
        mi.ptMinTrackSize.x = ((w * k).round() as i32).min(most_w);
        mi.ptMinTrackSize.y = ((tall * k).round() as i32).min(most_h);
    }
}

/// Draws the hint of an empty text box again, readable: Windows' own is almost invisible on dark fields.
/// `dc` already holds the painted box.
pub fn draw_cue(edit: HWND, dc: HDC) {
    const EM_GETCUEBANNER: u32 = 0x1502;
    const EM_GETRECT: u32 = 0x00B2;
    // SAFETY: messages to our own text box with buffers that outlive the calls; GDI objects are restored.
    unsafe {
        if GetWindowTextLengthW(edit) > 0 {
            return;
        }
        let mut cue = [0u16; 160];
        SendMessageW(edit, EM_GETCUEBANNER, Some(WPARAM(cue.as_mut_ptr() as usize)), Some(LPARAM(cue.len() as isize)));
        let n = cue.iter().position(|&c| c == 0).unwrap_or(cue.len());
        if n == 0 {
            return;
        }
        let (mut all, mut rc) = (RECT::default(), RECT::default());
        let _ = GetClientRect(edit, &mut all);
        SendMessageW(edit, EM_GETRECT, None, Some(LPARAM(&mut rc as *mut RECT as isize)));
        let bg = GetPixel(dc, 0, 0);
        let dark = (bg.0 & 0xFF) + (bg.0 >> 8 & 0xFF) + (bg.0 >> 16 & 0xFF) < 384;
        let br = CreateSolidBrush(bg);
        FillRect(dc, &all, br);
        let _ = DeleteObject(br.into());
        let font = SendMessageW(edit, WM_GETFONT, None, None);
        let old = SelectObject(dc, HGDIOBJ(font.0 as *mut _));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(if dark { 0x00AE_A6A2 } else { 0x006E_6662 }));
        DrawTextW(dc, &mut cue[..n], &mut rc, DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_stay_inside_their_screen() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let wa = r(1920, 0, 2944, 700);
        assert_eq!(inside(r(2000, 50, 2500, 600), wa), None);
        assert_eq!(inside(r(1930, 10, 3330, 960), wa), Some(wa));
        assert_eq!(inside(r(2800, 600, 3000, 800), wa), Some(r(2744, 500, 2944, 700)));
        assert_eq!(inside(r(1800, -40, 2000, 100), wa), Some(r(1920, 0, 2120, 140)));
    }
}
