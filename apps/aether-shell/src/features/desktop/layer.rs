//! Two pictures above the desktop window.
//!
//! - **Icons.** The desktop window shows its wallpaper as one finished picture (`UpdateLayeredWindow`), and Windows
//!   ignores everything a program paints into such a window afterwards. So the icons have a window of their own right
//!   above it, only as large as they need. The mouse goes through it to the desktop.
//! - **Cover.** While AetherRS takes the desktop over from Explorer, there is nothing behind the windows until the
//!   wallpaper has been read. A picture of Explorer's desktop fills that time.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GdiFlush, HBITMAP, HDC, HGDIOBJ, SelectObject, SetViewportOrgEx,
};
use windows::core::{PCWSTR, w};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::DESK;
use aether_shell_rt::win::{HI, reg_class};

#[link(name = "user32")]
unsafe extern "system" {
    // The windows crate has it only with a part that nothing else here needs.
    fn PrintWindow(h: HWND, dc: HDC, flags: u32) -> i32;
}

/// A picture in memory with an alpha value for each pixel.
struct Sheet {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    px: *mut u32,
    w: i32,
    h: i32,
}

impl Sheet {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 64 << 20 {
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        // SAFETY: the description lives for the call; everything made here is released in Drop.
        unsafe {
            let bmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            Some(Self { dc, bmp, old, px: bits.cast(), w, h })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: Windows made w * h pixels of four bytes; they live as long as the picture, and GDI has finished.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize)
        }
    }

    fn show(&self, h: HWND, x: i32, y: i32) {
        let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
        let (at, size, from) = (POINT { x, y }, SIZE { cx: self.w, cy: self.h }, POINT::default());
        // SAFETY: our own window and picture; every pointer lives for the call.
        let _ = unsafe { UpdateLayeredWindow(h, None, Some(&at), Some(&size), Some(self.dc), Some(&from), COLORREF(0), Some(&bf), ULW_ALPHA) };
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: made in `new`, released once and in this order.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The same drawing on black and on white tells color and transparency of each pixel, also for text, which GDI draws
/// without any transparency of its own. `black` becomes the result.
pub fn transparency(black: &mut [u32], white: &[u32]) {
    for (b, w) in black.iter_mut().zip(white) {
        let c = |v: u32, s: u32| (v >> s) & 0xFF;
        let seen = |s: u32| 255 - c(*w, s).saturating_sub(c(*b, s)).min(255);
        let a = (seen(0) + seen(8) + seen(16) + 1) / 3;
        // Colors can't be stronger than what covers the ground.
        let k = |s: u32| c(*b, s).min(a) << s;
        *b = if a == 0 { 0 } else { a << 24 | k(16) | k(8) | k(0) };
    }
}

static ICONS: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static COVER: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// The cover goes by itself if the wallpaper never comes.
const COVER_MS: u32 = 8_000;

unsafe extern "system" fn layer_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            for c in [&ICONS, &COVER] {
                if c.get() == h {
                    c.set(HWND::default());
                }
            }
            DefWindowProcW(h, m, wp, lp)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn layer(owner: Option<HWND>) -> HWND {
    reg_class(w!("AetherRSDeskLayer"), Some(layer_proc), WNDCLASS_STYLES(0), true);
    let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // SAFETY: plain window creation on the UI thread.
    unsafe { CreateWindowExW(ex, w!("AetherRSDeskLayer"), PCWSTR::null(), WS_POPUP, 0, 0, 1, 1, owner, None, Some(HI.get()), None) }.unwrap_or_default()
}

/// Puts `h` right above `below`, if it is not there already.
fn right_above(h: HWND, below: HWND) {
    // SAFETY: plain questions and a move without activating anything.
    unsafe {
        let over = GetWindow(below, GW_HWNDPREV).unwrap_or_default();
        if over != h {
            let after = if over.0.is_null() { HWND_TOP } else { over };
            let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW);
        }
    }
}

/// Draws the icons anew. `area` = the part of the desktop window they take, nothing = there are none.
pub fn icons_show(desk: HWND, area: Option<RECT>, draw: impl Fn(HDC)) {
    let mut h = ICONS.get();
    let Some(r) = area.filter(|r| r.right > r.left && r.bottom > r.top && !desk.0.is_null()) else {
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(h) };
        }
        return;
    };
    // The desktop window is sometimes replaced by another one.
    // SAFETY: a plain question to Windows.
    if !h.0.is_null() && unsafe { GetWindow(h, GW_OWNER) }.unwrap_or_default() != desk {
        let _ = unsafe { DestroyWindow(h) };
        h = HWND::default();
    }
    if h.0.is_null() {
        h = layer(Some(desk));
        ICONS.set(h);
    }
    let Some((mut black, mut white)) = Sheet::new(r.right - r.left, r.bottom - r.top).zip(Sheet::new(r.right - r.left, r.bottom - r.top)) else { return };
    white.pixels().fill(0x00FF_FFFF);
    for s in [&black, &white] {
        // SAFETY: our own drawing context.
        let _ = unsafe { SetViewportOrgEx(s.dc, -r.left, -r.top, None) };
        draw(s.dc);
        let _ = unsafe { SetViewportOrgEx(s.dc, 0, 0, None) };
    }
    transparency(black.pixels(), white.pixels());
    let mut at = RECT::default();
    // SAFETY: `at` lives for the call.
    let _ = unsafe { GetWindowRect(desk, &mut at) };
    black.show(h, at.left + r.left, at.top + r.top);
    right_above(h, desk);
}

/// The desktop window was moved in the order of the windows: the icons follow it.
pub fn icons_follow(desk: HWND) {
    let h = ICONS.get();
    if !h.0.is_null() && desk == DESK.get() {
        right_above(h, desk);
    }
}

/// Keeps a picture of Explorer's desktop on the screen, right above the real one.
pub fn cover_begin() {
    cover_end();
    // SAFETY: plain questions; Explorer draws its own window into our picture.
    unsafe {
        let Ok(old) = FindWindowW(w!("Progman"), PCWSTR::null()) else { return };
        let mut r = RECT::default();
        let _ = GetWindowRect(old, &mut r);
        let Some(mut s) = Sheet::new(r.right - r.left, r.bottom - r.top) else { return };
        if PrintWindow(old, s.dc, PW_RENDERFULLCONTENT) == 0 {
            return;
        }
        let px = s.pixels();
        // Nothing but black is no picture.
        if px.iter().step_by(97).all(|p| p & 0x00FF_FFFF == 0) {
            return;
        }
        px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
        let h = layer(None);
        if h.0.is_null() {
            return;
        }
        COVER.set(h);
        s.show(h, r.left, r.top);
        right_above(h, old);
        SetTimer(Some(h), 1, COVER_MS, None);
    }
}

/// The wallpaper is there.
pub fn cover_end() {
    let h = COVER.get();
    if !h.0.is_null() {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(h) };
    }
}
