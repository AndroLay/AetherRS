//! The desktop window of shell mode. It has the class "Progman", so that the code for desktop layers works as it does with
//! Explorer. The wallpaper is painted with PaintDesktop; the window always stays at the bottom.

use std::mem::{size_of, zeroed};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::PCSTR;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK, DESK_Z_DIRTY};
use aether_shell_rt::win::{HI, MSG, trim_soon};
use crate::features::wallpaper::WALL_GEN;

/// `DeskFit()`: stretch the desktop window over the whole virtual screen, at the bottom.
pub fn desk_fit() {
    desk_fit_window(DESK.get());
}

/// Stretch desktop window `d` over the whole virtual screen, at the bottom (desk_fit for any desktop window).
fn desk_fit_window(d: HWND) {
    if d.0.is_null() {
        return;
    }
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let _ = SetWindowPos(d, Some(HWND_BOTTOM), x, y, w, h, SWP_NOACTIVATE);
    }
}

/// Window procedure of AetherRS's desktop window "Progman".
pub unsafe extern "system" fn desk_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 0x052C from live wallpaper apps (Wallpaper Engine, Lively): layers behind the icons.
    if let Some(r) = crate::features::wallpaper::host::wallapps_on_message(h, m) {
        return r;
    }
    // Desktop icons: mouse, keyboard, shell menus, renaming, change messages.
    if let Some(r) = super::input::desk_icons_on_message(h, m, wp, lp) {
        return r;
    }
    match m {
        // The Win key while an administrator window (e.g. Task Manager) is active: the hook isn't called (UIPI), and
        // Windows posts WM_SYSCOMMAND SC_TASKLIST to the shell window, which is this desktop window.
        windows::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND
            if aether_shell_rt::session::SHELL_MODE.get()
                && ((wp.0 as u32) & 0xFFF0) == windows::Win32::UI::WindowsAndMessaging::SC_TASKLIST =>
        {
            crate::shell::start_key::hk_task_list();
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { zeroed() };
            let dc = unsafe { BeginPaint(h, &mut ps) };
            // PaintDesktop is exported by user32.
            let _ = unsafe { windows::Win32::Graphics::Gdi::PaintDesktop(dc) };
            let _ = unsafe { EndPaint(h, &ps) };
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING => {
            // never goes above another window
            let p = lp.0 as *mut WINDOWPOS;
            // With a live wallpaper app the desktop stays strictly below desktop widgets and above Wallpaper Engine.
            match crate::features::wallpaper::stack::wallapps_desk_z(h) {
                crate::features::wallpaper::stack::DeskZ::Allow => return unsafe { DefWindowProcW(h, m, wp, lp) },
                // SAFETY: a WINDOWPOS that lives during WM_WINDOWPOSCHANGING and may be changed.
                crate::features::wallpaper::stack::DeskZ::Keep => unsafe { (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 | SWP_NOZORDER.0) },
                // SAFETY: a WINDOWPOS that lives during WM_WINDOWPOSCHANGING and may be changed.
                crate::features::wallpaper::stack::DeskZ::After(above) => unsafe {
                    (*p).hwndInsertAfter = above;
                    (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 & !SWP_NOZORDER.0);
                },
                // SAFETY: a WINDOWPOS that lives during WM_WINDOWPOSCHANGING and may be changed.
                crate::features::wallpaper::stack::DeskZ::Bottom => unsafe {
                    (*p).hwndInsertAfter = HWND_BOTTOM;
                    (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 & !SWP_NOZORDER.0);
                },
            }
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGED => {
            crate::features::wallpaper::stack::wallapps_keep_below(h);
            super::layer::icons_follow(h);
        }
        WM_SETTINGCHANGE => {
            if wp.0 == SPI_SETDESKWALLPAPER.0 as usize {
                crate::features::wallpaper::picture::desk_wall_load();
                let _ = unsafe { InvalidateRect(Some(h), None, true) };
            } else if wp.0 == SPI_SETWORKAREA.0 as usize {
                // The work area changed (AetherRS's bar): arrange the icons again.
                super::draw::desk_icons_dirty();
                crate::features::snap::tiling::tile_soon();
                crate::features::snap::groups::refit_soon();
            }
        }
        WM_DISPLAYCHANGE => {
            crate::features::snap::tiling::tile_soon();
            crate::features::snap::groups::refit_soon();
            desk_fit();
            super::draw::desk_icons_dirty();
            crate::features::wallpaper::picture::desk_wall_load();
            let _ = unsafe { InvalidateRect(Some(h), None, true) };
        }
        WM_CLOSE => return LRESULT(0), // Alt+F4 on the desktop: the desktop must not close
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Window class of the desktop while it is the shell window ("Progman", like Explorer's desktop).
const DESK_CLASS_SHELL: PCWSTR = w!("Progman");
/// Window class of the interim desktop while the UWP host lends the shell-window slot to a hidden Explorer
/// (windows_compat/store_host.rs). Same window procedure and look; a different class so Explorer still creates its own desktop.
const DESK_CLASS_INTERIM: PCWSTR = w!("AetherRSDesktop");
/// Name of `DESK_CLASS_INTERIM`, for class-name checks ("is this the desktop?").
pub const DESK_INTERIM_CLASS_NAME: &str = "AetherRSDesktop";

/// Register desktop window class `class` (desk_proc). Already registered: ignored (as in C).
fn desk_register(class: PCWSTR) {
    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { zeroed() };
    wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(desk_proc);
    wc.hInstance = HI.get();
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // CS_DBLCLKS: double clicks arrive as WM_LBUTTONDBLCLK (desktop icons, desktop/icons.rs).
    wc.style = CS_DBLCLKS;
    wc.lpszClassName = class;
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// Create and show a desktop window over the virtual screen, at the bottom. `shell_class` true = "Progman"
/// (to become the shell window), false = the interim class. Null on failure.
pub fn desk_create(shell_class: bool) -> HWND {
    let class = if shell_class { DESK_CLASS_SHELL } else { DESK_CLASS_INTERIM };
    desk_register(class);
    let desk = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class,
            w!("Program Manager"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    if !desk.0.is_null() {
        desk_fit_window(desk);
        // SAFETY: desk is the window just created above.
        let _ = unsafe { ShowWindow(desk, SW_SHOWNA) };
    }
    desk
}

/// Make `desk` the shell window (SetShellWindow) and the AetherRS message window the taskman window
/// (SetTaskmanWindow). Neither is in the windows crate, so both come from user32 as in C.
/// true when GetShellWindow returns `desk` afterwards.
pub fn desk_make_shell(desk: HWND) -> bool {
    if let Ok(u) = unsafe { GetModuleHandleW(w!("user32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(u, PCSTR::from_raw(b"SetShellWindow\0".as_ptr())) } {
            if !desk.0.is_null() {
                // SAFETY: user32 SetShellWindow takes one HWND and returns BOOL.
                let set_shell: unsafe extern "system" fn(HWND) -> BOOL = unsafe { std::mem::transmute(f) };
                let _ = unsafe { set_shell(desk) };
            }
        }
        if let Some(f) = unsafe { GetProcAddress(u, PCSTR::from_raw(b"SetTaskmanWindow\0".as_ptr())) } {
            // SAFETY: user32 SetTaskmanWindow takes one HWND and returns BOOL.
            let set_taskman: unsafe extern "system" fn(HWND) -> BOOL = unsafe { std::mem::transmute(f) };
            let _ = unsafe { set_taskman(MSG.get()) };
        }
    }
    // SAFETY: GetShellWindow has no parameters.
    !desk.0.is_null() && unsafe { GetShellWindow() } == desk
}

/// Free the taskman slot (SetTaskmanWindow(NULL)) before a hidden Explorer starts. Explorer cannot claim it
/// while AetherRS holds it, and then its immersive shell never finishes app activation (UWP windows stay
/// cloaked, TWinUI 0x80040900). `desk_make_shell` claims it again on retake.
pub fn release_taskman() {
    if let Ok(u) = unsafe { GetModuleHandleW(w!("user32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(u, PCSTR::from_raw(b"SetTaskmanWindow\0".as_ptr())) } {
            // SAFETY: user32 SetTaskmanWindow takes one HWND and returns BOOL.
            let set_taskman: unsafe extern "system" fn(HWND) -> BOOL = unsafe { std::mem::transmute(f) };
            let _ = unsafe { set_taskman(HWND::default()) };
        }
    }
}

/// Move the AetherRS desktop (icons, wallpaper) to a new desktop window and return the old one (may be null).
/// The caller destroys the old window once the new one shows its wallpaper (desk_wall_apply -> uwp_host), so
/// the desktop never flashes. None when the new window cannot be created (the old one stays in use).
/// The new window has the class name "WorkerW", so that Wallpaper Engine and Lively take it for the desktop and don't
/// pause. The class belongs to `wallpaper/windows.rs`; `desk_proc` is put on the window itself, or no click would arrive.
pub fn desk_move_to_live_worker() -> Option<HWND> {
    crate::features::wallpaper::windows::register_classes();
    let new = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            w!("WorkerW"),
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    if new.0.is_null() {
        return desk_move_to_new(false);
    }
    // SAFETY: our own new window on this thread; desk_proc has the signature of a window procedure.
    unsafe { SetWindowLongPtrW(new, GWLP_WNDPROC, desk_proc as *const () as isize) };
    desk_fit_window(new);
    let _ = unsafe { ShowWindow(new, SW_SHOWNA) };
    let old = DESK.get();
    super::icons::desk_icons_clear();
    DESK.set(new);
    super::icons::desk_icons_reload();
    crate::features::wallpaper::picture::desk_wall_load();
    DESK_Z_DIRTY.set(true);
    Some(old)
}

pub fn desk_move_to_new(shell_class: bool) -> Option<HWND> {
    let new = desk_create(shell_class);
    if new.0.is_null() {
        return None;
    }
    let old = DESK.get();
    // The drop target and change notifications are registered on the old window: release them first.
    super::icons::desk_icons_clear();
    DESK.set(new);
    super::icons::desk_icons_reload();
    crate::features::wallpaper::picture::desk_wall_load();
    DESK_Z_DIRTY.set(true);
    Some(old)
}

/// Move the AetherRS desktop (icons, wallpaper) back to an existing desktop window, e.g. the shell window
/// after a live wallpaper ends (`wallpaper/stack.rs`). The caller destroys the window it leaves.
pub fn desk_move_to(win: HWND) {
    super::icons::desk_icons_clear();
    DESK.set(win);
    super::icons::desk_icons_reload();
    crate::features::wallpaper::picture::desk_wall_load();
    DESK_Z_DIRTY.set(true);
}

/// Puts the background thread's result on the desktop when its generation is still the latest.
/// `painted` is told right after the window shows it, before anything else is drawn.
pub fn desk_wall_apply(wp: WPARAM, b: HBITMAP, painted: fn()) {
    let desk = DESK.get();
    let gen_ok = (wp.0 as u32 as i32) == WALL_GEN.load(std::sync::atomic::Ordering::SeqCst);
    if !b.0.is_null() && gen_ok && !desk.0.is_null() {
        unsafe {
            let mut bm = BITMAP::default();
            GetObjectW(
                HGDIOBJ(b.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut BITMAP as *mut std::ffi::c_void),
            );
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, HGDIOBJ(b.0));
            let dst = POINT {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            };
            let sz = SIZE { cx: bm.bmWidth, cy: bm.bmHeight };
            let src = POINT { x: 0, y: 0 };
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                desk,
                None,
                Some(&dst),
                Some(&sz),
                Some(dc),
                Some(&src),
                COLORREF(0),
                Some(&bf),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            let _ = SetWindowPos(
                desk,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        crate::features::wallpaper::picture::first_shown();
        // Keep desktop widgets strictly above the newly painted desktop & live wallpaper layer!
        if DESK_Z_DIRTY.get() || crate::features::wallpaper::windows::wallapps_active() {
            crate::features::wallpaper::pills::pills_to_desk(Some(desk));
        }
        painted();
        super::layer::cover_end();
        crate::features::glass::wallpaper_shown();
        super::draw::desk_icons_dirty(); // also for a new desktop window
    }
    if !b.0.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(b.0));
        }
    }
    trim_soon();
}
