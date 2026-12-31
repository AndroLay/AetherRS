//! The functions of `winhttp.dll`. Windows loads it at the first call, so a program that never goes online never has it.

use std::cell::Cell;
use std::ffi::c_void;

use aether_core::sync::SyncCell;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;

static G_WINHTTP: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpOpen", pub fn winhttp_open(agent: PCWSTR, access: u32, proxy: PCWSTR, bypass: PCWSTR, flags: u32) -> *mut c_void, std::ptr::null_mut());

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSetTimeouts", pub fn winhttp_set_timeouts(h: *mut c_void, resolve: i32, connect: i32, send: i32, recv: i32) -> i32, 0);

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpConnect", pub fn winhttp_connect(h: *mut c_void, server: PCWSTR, port: u16, reserved: u32) -> *mut c_void, std::ptr::null_mut());

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpOpenRequest", pub fn winhttp_open_request(h: *mut c_void, verb: PCWSTR, obj: PCWSTR, version: PCWSTR, referrer: PCWSTR, accept: *const PCWSTR, flags: u32) -> *mut c_void, std::ptr::null_mut());

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSetOption", pub fn winhttp_set_option(h: *mut c_void, option: u32, buf: *const c_void, len: u32) -> i32, 0);

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSendRequest", pub fn winhttp_send_request(h: *mut c_void, headers: PCWSTR, hlen: u32, opt: *const c_void, optlen: u32, total: u32, ctx: usize) -> i32, 0);

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpReceiveResponse", pub fn winhttp_receive_response(h: *mut c_void, reserved: *mut c_void) -> i32, 0);

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpQueryHeaders", pub fn winhttp_query_headers(h: *mut c_void, info: u32, name: PCWSTR, buf: *mut c_void, len: *mut u32, index: *mut u32) -> i32, 0);

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpReadData", pub fn winhttp_read_data(h: *mut c_void, buf: *mut c_void, n: u32, read: *mut u32) -> i32, 0);

aether_core::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpCloseHandle", pub fn winhttp_close(h: *mut c_void) -> i32, 0);
