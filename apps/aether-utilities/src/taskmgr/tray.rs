//! The icon beside the clock while Task Manager is minimized to it.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::ui::*;

const TRAY_ID: u32 = 1;

impl App {
    pub fn tray_show(&mut self, on: bool) {
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.app_icon,
            ..Default::default()
        };
        let tip = format!("Task Manager · CPU: {:.0}%", self.m.cpu);
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        // SAFETY: local NOTIFYICONDATAW with valid window and icon handles.
        unsafe {
            if on && !self.tray_added {
                if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                    self.tray_added = true;
                }
            } else if !on && self.tray_added {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                self.tray_added = false;
            }
        }
    }

    pub(super) fn tray_update_tip(&self) {
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_TIP, NIM_MODIFY, NOTIFYICONDATAW};
        let used = self.m.mem.total.saturating_sub(self.m.mem.avail) as f64;
        let mp = 100.0 * used / self.m.mem.total.max(1) as f64;
        let tip = format!("Task Manager · CPU: {:.0}% · Memory: {:.0}%", self.m.cpu, mp);
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: TRAY_ID,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        // SAFETY: local NOTIFYICONDATAW for active tray icon.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

/// The icon beside the clock was clicked: show the window again, or its menu.
pub(super) fn clicked(h: HWND, ev: u32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
            with_app(|a| a.tray_show(false));
            let _ = ShowWindow(h, SW_SHOW);
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
            redraw(h);
        } else if ev == WM_RBUTTONUP {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(h);
            if let Ok(menu) = CreatePopupMenu() {
                let top_on = with_app(|a| a.top).unwrap_or(false);
                for (id, lbl, fl) in [
                    (1usize, "Restore", MENU_ITEM_FLAGS(0)),
                    (2, "Always on top", if top_on { MF_CHECKED } else { MENU_ITEM_FLAGS(0) }),
                    (3, "Exit", MENU_ITEM_FLAGS(0)),
                ] {
                    let t = crate::wide::to_wide_z(lbl);
                    let _ = crate::lang::AppendMenuW(menu, MF_STRING | fl, id, crate::wide::pcw(&t));
                }
                let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
                let _ = DestroyMenu(menu);
                match id {
                    1 => {
                        with_app(|a| a.tray_show(false));
                        let _ = ShowWindow(h, SW_SHOW);
                        let _ = ShowWindow(h, SW_RESTORE);
                        let _ = SetForegroundWindow(h);
                    }
                    2 => {
                        with_app(|a| a.set_top(!a.top));
                    }
                    3 => {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    _ => {}
                }
            }
        }
    }
}
