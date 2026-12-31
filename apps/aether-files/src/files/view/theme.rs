//! Dark or light, in the Windows view as well.

use aether_core::contrast;
use std::ffi::c_void;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::Shell::SHGetValueW;
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::core::{BOOL, PCSTR, PCWSTR};

use crate::files::state::FmWin;
use crate::fm_logic::w12_fm_theme_is_dark;
use crate::wide::{pcw, to_wide_z};

/// Helper: read active dark-mode flag from `%LOCALAPPDATA%\AetherRS\settings.ini` (`[shell] theme`)
/// falling back to Windows `AppsUseLightTheme` (which matches ExplorerBrowser / uxtheme).
pub(crate) fn read_fm_dark(st: &crate::ini::IniStore) -> bool {
    if let Some(dark) = contrast::dark() {
        return dark;
    }
    let theme_s = st.get("shell", "theme").unwrap_or_default();
    let theme_arg = if theme_s.is_empty() { None } else { Some(theme_s.as_str()) };
    let mut apps_light: u32 = 1;
    let mut sz: u32 = std::mem::size_of::<u32>() as u32;
    let sub = to_wide_z(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = to_wide_z("AppsUseLightTheme");
    let _ = unsafe {
        SHGetValueW(
            HKEY_CURRENT_USER,
            pcw(&sub),
            pcw(&val),
            None,
            Some(&mut apps_light as *mut u32 as *mut c_void),
            Some(&mut sz as *mut u32),
        )
    };
    w12_fm_theme_is_dark(theme_arg, apps_light != 0)
}

/// Dark/light mode for embedded ExplorerBrowser views via uxtheme.
/// CRITICAL: Never call `SetWindowTheme(..., "DarkMode_Explorer", None)` on `DirectUIHWND` (`UIItemsView`),
/// `SHELLDLL_DefView`, or `ExplorerBrowserControl` — doing so strips Windows 11's native `ItemsView` /
/// `DarkMode_ItemsView` theme class, destroying blue click/arrow selection highlights and turning drag
/// marquee selection black (V37). Only apply `AllowDarkModeForWindow` to the container hierarchy and
/// limit `SetWindowTheme("DarkMode_Explorer")` strictly to `ScrollBar` / `SysListView32` children.
pub(crate) fn apply_view_theme(view_hwnd: HWND, dark: bool) {
    if view_hwnd.0.is_null() {
        return;
    }
    let dll = to_wide_z("uxtheme.dll");
    let ux = unsafe { GetModuleHandleW(pcw(&dll)) }.ok();
    let allow: Option<unsafe extern "system" fn(HWND, BOOL) -> BOOL> = ux.and_then(|m| {
        // SAFETY: function 133 of uxtheme is AllowDarkModeForWindow(HWND, BOOL) since Windows 10 1809.
        unsafe { GetProcAddress(m, PCSTR(133usize as *const u8)) }.map(|f| unsafe { std::mem::transmute(f) })
    });
    if let Some(f) = allow {
        if let Ok(parent) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(view_hwnd) } {
            if !parent.0.is_null() {
                let _ = unsafe { f(parent, BOOL(dark as i32)) };
            }
        }
        let _ = unsafe { f(view_hwnd, BOOL(dark as i32)) };
    }
    struct ChildCtx {
        dark: bool,
        allow: Option<unsafe extern "system" fn(HWND, BOOL) -> BOOL>,
    }
    let ctx = ChildCtx { dark, allow };
    unsafe extern "system" fn enum_children(child: HWND, lp: windows::Win32::Foundation::LPARAM) -> BOOL {
        const LVM_SETBKCOLOR: u32 = 0x1001;
        const LVM_SETTEXTCOLOR: u32 = 0x1024;
        const LVM_SETTEXTBKCOLOR: u32 = 0x1026;
        const WM_THEMECHANGED: u32 = 0x031A;
        const WM_SETTINGCHANGE: u32 = 0x001A;
        let ctx = &*(lp.0 as *const ChildCtx);
        if let Some(f) = ctx.allow {
            let _ = f(child, BOOL(ctx.dark as i32));
        }
        let mut cls_buf = [0u16; 64];
        let n = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(child, &mut cls_buf).max(0) as usize;
        let cls = crate::wide::from_wide(&cls_buf[..n.min(cls_buf.len())]);
        if cls.eq_ignore_ascii_case("ScrollBar") || cls.eq_ignore_ascii_case("SysListView32") {
            let theme_w = to_wide_z(if ctx.dark { "DarkMode_Explorer" } else { "Explorer" });
            let _ = SetWindowTheme(child, pcw(&theme_w), PCWSTR::null());
            if cls.eq_ignore_ascii_case("SysListView32") {
                // Guarantee crisp white text on dark background in dark mode, and crisp dark text on light background in light mode.
                let (bg, fg) = if ctx.dark { (0x0019_1919isize, 0x00F5_F5F7isize) } else { (0x00FF_FFFFisize, 0x001F_1C1Bisize) };
                let (bg, fg) = (contrast::bgr(bg as u32, |c| c.ground) as isize, contrast::bgr(fg as u32, |c| c.ink) as isize);
                let _ = SendMessageW(child, LVM_SETBKCOLOR, None, Some(windows::Win32::Foundation::LPARAM(bg)));
                let _ = SendMessageW(child, LVM_SETTEXTBKCOLOR, None, Some(windows::Win32::Foundation::LPARAM(bg)));
                let _ = SendMessageW(child, LVM_SETTEXTCOLOR, None, Some(windows::Win32::Foundation::LPARAM(fg)));
            }
        } else if cls.eq_ignore_ascii_case("DirectUIHWND") || cls.eq_ignore_ascii_case("SHELLDLL_DefView") {
            // Notify native DirectUI ItemsView of the updated immersive dark/light theme without stripping ItemsView class.
            let imm = to_wide_z("ImmersiveColorSet");
            let _ = SendMessageW(child, WM_SETTINGCHANGE, None, Some(windows::Win32::Foundation::LPARAM(imm.as_ptr() as isize)));
            let _ = SendMessageW(child, WM_THEMECHANGED, None, None);
        }
        BOOL(1)
    }
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::EnumChildWindows(
            Some(view_hwnd),
            Some(enum_children),
            windows::Win32::Foundation::LPARAM(&ctx as *const ChildCtx as isize),
        )
    };
}

pub(crate) fn fm_dark_shell(w: &FmWin) {
    let dll = to_wide_z("uxtheme.dll");
    let ux = match unsafe { LoadLibraryW(pcw(&dll)) } {
        Ok(m) => m,
        Err(_) => return,
    };
    // MAKEINTRESOURCEA(n): ordinal 135 = SetPreferredAppMode, 104 = RefreshImmersiveColorPolicyState,
    // 133 = AllowDarkModeForWindow, 136 = FlushMenuThemes.
    let set_pref = unsafe { GetProcAddress(ux, PCSTR(135usize as *const u8)) };
    let refresh_pol = unsafe { GetProcAddress(ux, PCSTR(104usize as *const u8)) };
    let allow = unsafe { GetProcAddress(ux, PCSTR(133usize as *const u8)) };
    let flush = unsafe { GetProcAddress(ux, PCSTR(136usize as *const u8)) };
    if let Some(f) = set_pref {
        // ForceDark (2) / ForceLight (3) so ExplorerBrowser matches AetherRS even when Windows AppsUseLightTheme differs.
        // SAFETY: function 135 of uxtheme, SetPreferredAppMode; before 1903 it took a BOOL, which is passed alike.
        let f: unsafe extern "system" fn(i32) -> i32 = unsafe { std::mem::transmute(f) };
        let _ = unsafe { f(if w.dark { 2 } else { 3 }) };
    }
    if let Some(f) = refresh_pol {
        // SAFETY: function 104 of uxtheme, RefreshImmersiveColorPolicyState.
        let f: unsafe extern "system" fn() = unsafe { std::mem::transmute(f) };
        unsafe { f() };
    }
    if let Some(f) = allow {
        // SAFETY: function 133 of uxtheme, AllowDarkModeForWindow.
        let f: unsafe extern "system" fn(HWND, BOOL) -> BOOL = unsafe { std::mem::transmute(f) };
        let _ = unsafe { f(w.h, BOOL(w.dark as i32)) };
    }
    if let Some(f) = flush {
        // SAFETY: function 136 of uxtheme, FlushMenuThemes.
        let f: unsafe extern "system" fn() = unsafe { std::mem::transmute(f) };
        unsafe { f() };
    }
    let edit_theme = to_wide_z(if w.dark { "DarkMode_CFD" } else { "" });
    for eh in [w.addr, w.search] {
        if !eh.0.is_null() {
            if let Some(f) = allow {
                // SAFETY: function 133 of uxtheme, AllowDarkModeForWindow.
                let f: unsafe extern "system" fn(HWND, BOOL) -> BOOL = unsafe { std::mem::transmute(f) };
                let _ = unsafe { f(eh, BOOL(w.dark as i32)) };
            }
            let _ = unsafe { SetWindowTheme(eh, pcw(&edit_theme), PCWSTR::null()) };
        }
    }
}
