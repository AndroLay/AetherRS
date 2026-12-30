//! Popup menus of the shell: they close with a click elsewhere, even when Windows gave the menu no focus.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DESK;
use aether_shell_rt::win::HI;

static MENU_OWNER_HWND: AtomicIsize = AtomicIsize::new(0);
static MENU_MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Pure helper: whether screen point `(px, py)` lies inside rectangle `[l, r) x [t, b)`.
pub fn point_in_rect_bounds(px: i32, py: i32, l: i32, t: i32, r: i32, b: i32) -> bool {
    px >= l && px < r && py >= t && py < b
}

/// Whether `pt` is inside any currently visible Win32 popup menu window (`#32768`, including submenus).
fn pt_in_popup_menu(pt: POINT) -> bool {
    unsafe {
        let mut after: Option<HWND> = None;
        let cls = w!("#32768");
        for _ in 0..16 {
            let h = FindWindowExW(None, after, cls, PCWSTR::null()).unwrap_or_default();
            if h.0.is_null() {
                break;
            }
            after = Some(h);
            if !IsWindowVisible(h).as_bool() {
                continue;
            }
            let mut rc = RECT::default();
            if GetWindowRect(h, &mut rc).is_ok()
                && point_in_rect_bounds(pt.x, pt.y, rc.left, rc.top, rc.right, rc.bottom)
            {
                return true;
            }
        }
        false
    }
}

/// Short-lived mouse hook active ONLY while `TrackPopupMenuEx` is open: guarantees clicking outside
/// the menu dismisses it immediately even if UIPI/foreground-lock blocked `SetForegroundWindow`.
unsafe extern "system" fn menu_mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wp.0 as u32;
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            let ms = &*(lp.0 as *const MSLLHOOKSTRUCT);
            if !pt_in_popup_menu(ms.pt) {
                let raw = MENU_OWNER_HWND.load(Ordering::Relaxed);
                if raw != 0 {
                    let owner = HWND(raw as *mut c_void);
                    let _ = PostMessageW(Some(owner), WM_CANCELMODE, WPARAM(0), LPARAM(0));
                    let _ = EndMenu();
                    let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
    let hk = MENU_MOUSE_HOOK.load(Ordering::Relaxed);
    CallNextHookEx(Some(HHOOK(hk as *mut c_void)), code, wp, lp)
}

/// Reliably pick a visible owner, temporarily clear `WS_EX_NOACTIVATE`, activate foreground across
/// thread boundaries, and run `TrackPopupMenuEx` with guaranteed click-outside dismissal.
pub fn track_menu_ex(m: HMENU, owner: HWND, pt: POINT, fl: u32) -> i32 {
    // SAFETY: `m` is a valid HMENU from CreatePopupMenu; `owner` is a shell-owned HWND.
    unsafe {
        if MENU_OWNER_HWND.load(Ordering::Relaxed) != 0 {
            let _ = EndMenu();
            return 0;
        }

        // Prefer a visible window so SetForegroundWindow succeeds cleanly (MSG is hidden).
        let mut real_owner = owner;
        if real_owner.0.is_null() || !IsWindowVisible(real_owner).as_bool() {
            let start_o = crate::features::winx::start_button();
            if !start_o.0.is_null() && IsWindowVisible(start_o).as_bool() {
                real_owner = start_o;
            } else {
                let desk = DESK.get();
                if !desk.0.is_null() && IsWindowVisible(desk).as_bool() {
                    real_owner = desk;
                }
            }
        }

        // RAII guard ensures the global WH_MOUSE_LL hook and WS_EX_NOACTIVATE style are ALWAYS
        // restored even on early return or panic unwind.
        struct MenuHookGuard {
            owner: HWND,
            orig_ex: isize,
            had_noact: bool,
            hook: Option<HHOOK>,
        }
        impl Drop for MenuHookGuard {
            fn drop(&mut self) {
                unsafe {
                    if let Some(h) = self.hook {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    MENU_MOUSE_HOOK.store(0, Ordering::Relaxed);
                    MENU_OWNER_HWND.store(0, Ordering::Relaxed);
                    let _ = PostMessageW(Some(self.owner), WM_NULL, WPARAM(0), LPARAM(0));
                    if self.had_noact {
                        SetWindowLongPtrW(self.owner, GWL_EXSTYLE, self.orig_ex);
                    }
                    if crate::features::wallpaper::pills::is_top_pill_wnd(self.owner) {
                        crate::features::wallpaper::pills::pills_to_desk(None);
                    }
                }
            }
        }

        // Dock pills have WS_EX_NOACTIVATE; temporarily remove it so Win32 allows foreground focus
        // and native outside-click / Esc dismissal of TrackPopupMenuEx.
        let orig_ex = GetWindowLongPtrW(real_owner, GWL_EXSTYLE);
        let had_noact = (orig_ex & (WS_EX_NOACTIVATE.0 as isize)) != 0;
        if had_noact {
            SetWindowLongPtrW(real_owner, GWL_EXSTYLE, orig_ex & !(WS_EX_NOACTIVATE.0 as isize));
        }

        let mut guard = MenuHookGuard {
            owner: real_owner,
            orig_ex,
            had_noact,
            hook: None,
        };

        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        // Joining the input of the foreground app makes activation wait for that app, so a frozen one would freeze
        // the shell. Only join when Windows refuses the plain way, and never with an app that is hung.
        let _ = SetForegroundWindow(real_owner);
        let refused = GetForegroundWindow() != real_owner
            && !windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(fg).as_bool();
        let attached =
            refused && fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(fg_tid, cur_tid, true).as_bool();
        let _ = BringWindowToTop(real_owner);
        let _ = SetForegroundWindow(real_owner);
        let _ = SetActiveWindow(real_owner);
        if attached {
            let _ = AttachThreadInput(fg_tid, cur_tid, false);
        }

        MENU_OWNER_HWND.store(real_owner.0 as isize, Ordering::Relaxed);
        let hk = SetWindowsHookExW(WH_MOUSE_LL, Some(menu_mouse_hook), Some(HI.get()), 0).ok();
        if let Some(h) = hk {
            MENU_MOUSE_HOOK.store(h.0 as isize, Ordering::Relaxed);
            guard.hook = Some(h);
        }

        let cmd = TrackPopupMenuEx(m, fl, pt.x, pt.y, real_owner, None).0;
        drop(guard);
        cmd
    }
}

/// Shows a popup menu and gives the chosen command (0 when cancelled). `from_top` aligns it with the top (true) or
/// bottom (false).
pub fn track_menu(m: HMENU, owner: HWND, pt: POINT, from_top: bool) -> i32 {
    let align = if from_top { TPM_TOPALIGN.0 } else { TPM_BOTTOMALIGN.0 };
    let fl = TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0 | TPM_NONOTIFY.0 | TPM_LEFTALIGN.0 | align;
    crate::log::timed("menu", || track_menu_ex(m, owner, pt, fl))
}
