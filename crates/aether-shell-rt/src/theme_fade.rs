//! Changing between light and dark. Every program repaints when it hears of it, one after the other, which looks like
//! flicker. So a picture of the screen is laid over everything first and fades away once the others are done. The colors
//! themselves are Windows' own setting: its Settings and all programs see the same.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MonitorFromWindow, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetForegroundWindow, GetShellWindow, GetWindowRect, HWND_TOPMOST, MSG as Msg,
    PM_REMOVE, PeekMessageW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ULW_ALPHA,
    UpdateLayeredWindow,
};
use crate::prelude::*;
use crate::win::is_layered_ours;

const COLORS: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const FADE_MS: f32 = 260.0;
/// So long the programs get to repaint before the picture begins to fade.
const REPAINT: Duration = Duration::from_millis(140);

static RUNNING: AtomicBool = AtomicBool::new(false);

/// (programs are dark, Windows itself is dark)
pub fn dark_now() -> (bool, bool) {
    let dark = |n: &str| reg::get_dword(COLORS, n) == Some(0);
    (dark("AppsUseLightTheme"), dark("SystemUsesLightTheme"))
}

/// Use dark or light colors for programs and for Windows itself.
pub fn set_dark(apps: bool, system: bool) -> bool {
    if dark_now() == (apps, system) {
        return true;
    }
    let ms = aether_core::anim::scale_ms(FADE_MS);
    let covered = ms > 0.0 && !RUNNING.swap(true, Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let (told, heard) = std::sync::mpsc::channel::<()>();
    if covered {
        let started = std::thread::Builder::new().name("theme-fade".into()).stack_size(256 * 1024).spawn(move || {
            let cover = if game_in_front() { None } else { Cover::new() };
            let _ = tx.send(true);
            if let Some(c) = cover {
                // The longest wait is for programs that hardly answer.
                let from = Instant::now();
                while heard.try_recv().is_err() && from.elapsed() < Duration::from_millis(900) {
                    c.idle();
                }
                c.fade(ms);
            }
            RUNNING.store(false, Ordering::SeqCst);
        });
        if started.is_err() {
            RUNNING.store(false, Ordering::SeqCst);
        } else {
            let _ = rx.recv_timeout(Duration::from_millis(250));
        }
    }
    let ok = reg::set_dword(COLORS, "AppsUseLightTheme", u32::from(!apps)) && reg::set_dword(COLORS, "SystemUsesLightTheme", u32::from(!system));
    // Telling every window can take a while when one of them hangs; the taskbar must not wait for that.
    let _ = std::thread::Builder::new().name("theme-tell".into()).stack_size(128 * 1024).spawn(move || {
        tell("ImmersiveColorSet");
        std::thread::sleep(REPAINT);
        let _ = told.send(());
    });
    ok
}

/// Windows' "Transparency effects".
pub fn transparency() -> bool {
    reg::get_dword(COLORS, "EnableTransparency").unwrap_or(1) != 0
}

pub fn set_transparency(on: bool) {
    if reg::set_dword(COLORS, "EnableTransparency", u32::from(on)) {
        let _ = std::thread::Builder::new().name("theme-tell".into()).stack_size(128 * 1024).spawn(|| tell("ImmersiveColorSet"));
    }
}

fn tell(what: &str) {
    let name = to_wide_z(what);
    let mut res = 0usize;
    // SAFETY: the text lives until every window has answered or was given up on.
    let _ = unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(name.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, Some(&mut res)) };
}

/// A window that fills its screen: laying something over a game would take it out of its fast mode.
fn game_in_front() -> bool {
    // SAFETY: plain questions about the window in front.
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() || h == GetShellWindow() || is_layered_ours(h) {
            return false;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(h, &mut class).max(0) as usize;
        if matches!(String::from_utf16_lossy(&class[..n]).as_str(), "Progman" | "WorkerW" | "AetherRSDesktop") {
            return false;
        }
        let (mut r, mut m) = (RECT::default(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
        GetWindowRect(h, &mut r).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() && r == m.rcMonitor
    }
}

/// The picture that lies over all screens. Belongs to the thread that made it.
struct Cover {
    hwnd: HWND,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Cover {
    fn new() -> Option<Self> {
        // SAFETY: every object made here is given back in `drop`, or right here when a later step fails.
        unsafe {
            let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            let screen = GetDC(None);
            if screen.0.is_null() || w <= 0 || h <= 0 {
                return None;
            }
            let dc = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
                return None;
            };
            let mut me = Self { hwnd: HWND::default(), dc, bmp, old: SelectObject(dc, HGDIOBJ(bmp.0)) };
            let ok = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY).is_ok();
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            if ok {
                me.hwnd = CreateWindowExW(ex, w!("STATIC"), PCWSTR::null(), WS_POPUP, x, y, w, h, None, None, None, None).unwrap_or_default();
            }
            let shown = !me.hwnd.0.is_null() && {
                let (at, size, from) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT::default());
                UpdateLayeredWindow(me.hwnd, Some(screen), Some(&at), Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend(255)), ULW_ALPHA).is_ok()
            };
            ReleaseDC(None, screen);
            if !shown {
                return None; // `drop` gives back what there is
            }
            let _ = SetWindowPos(me.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            Some(me)
        }
    }

    /// A short wait in which the window still answers.
    fn idle(&self) {
        let mut m = Msg::default();
        // SAFETY: messages of this thread's own window.
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }

    fn fade(&self, ms: f32) {
        let t0 = Instant::now();
        loop {
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / ms).min(1.0);
            let left = 1.0 - p * p * (3.0 - 2.0 * p);
            // SAFETY: only the opacity changes; the picture stays.
            let _ = unsafe { UpdateLayeredWindow(self.hwnd, None, None, None, None, None, COLORREF(0), Some(&blend((left * 255.0) as u8)), ULW_ALPHA) };
            if p >= 1.0 {
                return;
            }
            self.idle();
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        // SAFETY: made in `new`, given back once.
        unsafe {
            if !self.hwnd.0.is_null() {
                let _ = DestroyWindow(self.hwnd);
            }
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The same opacity for the whole picture; what is in its fourth byte does not count.
fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 0 }
}
