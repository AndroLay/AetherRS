//! Lean standalone-safe pill window state, `UpdateLayeredWindow` presenter, and lazy WinHTTP FFI.
//!
//! Extracted from `core_c2` and `flyout` so standalone `aetherisland.exe` and `aetherwidgets.exe`
//! never statically import Taskbar (`core_c2`) or Quick Settings/Flyouts (`flyout`).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HMODULE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use super::state::{MAXITEMS, MAXPILLS, MEMDC};
use crate::sync::SyncCell;

#[derive(Clone, Copy)]
pub struct PanHitRec {
    pub r: D2D_RECT_F,
    pub id: i32,
}

/// `ty`, because `type` is a Rust keyword.
#[derive(Clone, Copy, Default)]
pub struct Item {
    pub ty: i32,
    pub app: i32,
    pub group: i32,
    pub pill: i32,
    pub x: f32,
    pub w: f32,
    pub hov: f32,
    pub dx: f32,
    pub act: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Pill {
    pub h: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub ht: i32,
    pub want: bool,
    pub shown: bool,
    pub topped: bool,
    pub applied: RECT,
}

/// Has `MAXITEMS` entries after `items_ensure()`; `NITEMS` says how many are in use.
pub static ITEMS: SyncCell<RefCell<Vec<Item>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Has `MAXPILLS` entries after `pills_ensure()`.
pub static PILLS: SyncCell<RefCell<Vec<Pill>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Widget pill index currently under drag or highlight (`-1` = none).
pub static WG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Ensures `ITEMS` has `MAXITEMS` entries; calling it again is a no-op.
pub fn items_ensure() {
    let mut v = ITEMS.borrow_mut();
    if v.len() < MAXITEMS as usize {
        v.resize(MAXITEMS as usize, Item::default());
    }
}

/// Ensures `PILLS` has `MAXPILLS` entries; calling it again is a no-op.
pub fn pills_ensure() {
    let mut v = PILLS.borrow_mut();
    if v.len() < MAXPILLS as usize {
        v.resize(MAXPILLS as usize, Pill::default());
    }
}

/// Presents `MEMDC` onto layered window `h` at screen rect `wr` with overall `alpha`.
pub fn layer_present(h: HWND, wr: &RECT, alpha: u8) {
    let src = POINT { x: 0, y: 0 };
    let dst = POINT { x: wr.left, y: wr.top };
    let sz = SIZE {
        cx: wr.right - wr.left,
        cy: wr.bottom - wr.top,
    };
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let _ = UpdateLayeredWindow(
            h,
            None,
            Some(&dst),
            Some(&sz),
            Some(MEMDC.get()),
            Some(&src),
            COLORREF(0),
            Some(&bf),
            ULW_ALPHA,
        );
    }
}

// Lazy-loaded WinHTTP bindings shared by `cal_sync`, `cal_oauth`, `widgets/data`, and `flyout`.
static G_WINHTTP: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpOpen", pub(crate) fn winhttp_open(agent: PCWSTR, access: u32, proxy: PCWSTR, bypass: PCWSTR, flags: u32) -> *mut c_void, std::ptr::null_mut());
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSetTimeouts", pub(crate) fn winhttp_set_timeouts(h: *mut c_void, resolve: i32, connect: i32, send: i32, recv: i32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpConnect", pub(crate) fn winhttp_connect(h: *mut c_void, server: PCWSTR, port: u16, reserved: u32) -> *mut c_void, std::ptr::null_mut());
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpOpenRequest", pub(crate) fn winhttp_open_request(h: *mut c_void, verb: PCWSTR, obj: PCWSTR, version: PCWSTR, referrer: PCWSTR, accept: *const PCWSTR, flags: u32) -> *mut c_void, std::ptr::null_mut());
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSetOption", pub(crate) fn winhttp_set_option(h: *mut c_void, option: u32, buf: *const c_void, len: u32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSendRequest", pub(crate) fn winhttp_send_request(h: *mut c_void, headers: PCWSTR, hlen: u32, opt: *const c_void, optlen: u32, total: u32, ctx: usize) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpReceiveResponse", pub(crate) fn winhttp_receive_response(h: *mut c_void, reserved: *mut c_void) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpQueryHeaders", pub(crate) fn winhttp_query_headers(h: *mut c_void, info: u32, name: PCWSTR, buf: *mut c_void, len: *mut u32, index: *mut u32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpReadData", pub(crate) fn winhttp_read_data(h: *mut c_void, buf: *mut c_void, n: u32, read: *mut u32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpCloseHandle", pub(crate) fn winhttp_close(h: *mut c_void) -> i32, 0);
