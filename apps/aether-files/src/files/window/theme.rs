//! What a window makes at its start, and its colors when Windows changes them.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HGDIOBJ, InvalidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, CW_USEDEFAULT, SendMessageW, SetTimer, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use crate::files::chrome;
use crate::files::nav::refresh::fm_refresh_chrome;
use crate::files::state::{FM_TIMER_SEL, FM_TOOL_ID, FmWin};
use crate::files::view::theme::{fm_dark_shell, read_fm_dark};
use crate::files::win::fm_rgb;
use crate::fm_logic::w12_fm_palette_for;

/// Refresh File Explorer dark/light theme and wallpaper-adaptive accent live (on wallpaper or settings changes).
pub(crate) fn fm_refresh_theme(w: &mut FmWin) {
    let st = crate::ini::IniStore::new();
    aether_core::anim::set_preset_str(&st.get("shell", "animpreset").unwrap_or_default());
    aether_core::corners::set_str(&st.get("shell", "corners").unwrap_or_default());
    let lang_changed = crate::lang::start();
    let prev_dark = w.dark;
    w.dark = read_fm_dark(&st);
    chrome::DARK.store(w.dark, std::sync::atomic::Ordering::Relaxed);
    w.pal = w12_fm_palette_for(w.dark);
    if !w.edit_brush.0.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(w.edit_brush.0)) };
    }
    w.edit_brush = unsafe { CreateSolidBrush(fm_rgb(chrome::box_color(w.dark))) };
    fm_dark_shell(w);
    if !w.term.0.is_null() {
        crate::files::term::term_set_dark(w.term, w.dark);
    }
    let (r, g, b) = crate::app_frame::adaptive_accent(w.dark);
    w.accent = COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16));
    crate::files::places::sidebar::set_theme(w.sidebar, w.dark, w.accent);
    crate::files::details::set_theme(w.details_pane, w.dark, w.accent);
    crate::files::search::results::set_theme(w.h, w.dark, w.accent);
    crate::files::places::this_pc::set_theme(w.h, w.dark, w.accent);
    let dark_attr = BOOL(w.dark as i32);
    let corner: u32 = if aether_core::corners::part() == 0 { 1 } else { 0 };
    let cap = chrome::caption_color(w.dark);
    let cap_ref = fm_rgb(cap);
    unsafe {
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_attr as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_CAPTION_COLOR,
            &cap_ref as *const COLORREF as *const c_void,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
    if w.dark != prev_dark {
        crate::files::nav::tabs::fm_recreate_views_for_theme(w);
        let _ = unsafe { InvalidateRect(Some(w.h), None, true) };
    }
    if lang_changed {
        fm_refresh_chrome(w);
    }
}

/// Theme, colors, Mica, edit brush, a single-tool tooltip, and the selection status timer.
/// Called from WM_CREATE after the address box is created.
pub(crate) fn fm_init_bar(w: &mut FmWin) {
    let st = crate::ini::IniStore::new();
    w.dark = read_fm_dark(&st);
    chrome::DARK.store(w.dark, std::sync::atomic::Ordering::Relaxed);
    w.pal = w12_fm_palette_for(w.dark);
    if !w.term.0.is_null() {
        crate::files::term::term_set_dark(w.term, w.dark);
    }

    // Adaptive accent harmonized with desktop wallpaper / Windows accent (same palette engine as Taskbar & Settings).
    let (r, g, b) = crate::app_frame::adaptive_accent(w.dark);
    w.accent = COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16));

    // DWM attribute failures are ignored, same as C.
    let dark_attr = BOOL(w.dark as i32);
    // Without Mica: the tab row is drawn in a solid color; the window button area uses the same title bar color.
    let backdrop: i32 = 1; // DWMSBT_NONE
    let cap = chrome::caption_color(w.dark);
    let cap_ref = fm_rgb(cap);
    unsafe {
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_attr as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_CAPTION_COLOR,
            &cap_ref as *const COLORREF as *const c_void,
            std::mem::size_of::<COLORREF>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            w.h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }

    if !w.edit_brush.0.is_null() {
        let _ = unsafe { DeleteObject(HGDIOBJ(w.edit_brush.0)) };
    }
    w.edit_brush = unsafe { CreateSolidBrush(fm_rgb(chrome::box_color(w.dark))) };
    fm_dark_shell(w);

    // One tooltip tool for the whole bar. The text is set by fm_update_tip when the cursor moves.
    let hinst = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok().map(|m| HINSTANCE(m.0));
    w.tip = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            Some(w.h),
            None,
            hinst,
            None,
        )
    }
    .unwrap_or_default();
    if !w.tip.0.is_null() {
        let mut empty_text = [0u16; 1];
        let ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: w.h,
            uId: FM_TOOL_ID,
            rect: RECT {
                left: 0,
                top: 0,
                right: 32767,
                bottom: 32767,
            },
            lpszText: PWSTR(empty_text.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(w.tip, TTM_ADDTOOLW, None, Some(LPARAM(&ti as *const TTTOOLINFOW as isize)));
        }
    }

    w.sidebar = crate::files::places::sidebar::create(w.h, w.dark, w.accent);
    crate::files::places::drop::register(w.h, false);
    w.details_pane = crate::files::details::create(w.h, w.dark, w.accent);

    unsafe {
        SetTimer(Some(w.h), FM_TIMER_SEL, 300, None);
    }
}
