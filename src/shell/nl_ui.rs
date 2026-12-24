//! NectarLink: only reads /v1/devices over loopback; the token is neither stored nor logged.
use super::prelude::*;
use std::ffi::c_void;
use std::io::Read;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

/// The port of NectarLink's local API.
const NL_API_PORT: u16 = 53320;
/// Capacity of the answer; at most 32768 bytes are read.
const NL_API_BODY_CAP: usize = 32769;

// WinHTTP constants, as in winhttp.h.
const NL_WH_ACCESS_NO_PROXY: u32 = 1;
const NL_WH_OPTION_REDIRECT_POLICY: u32 = 88;
const NL_WH_REDIRECT_POLICY_NEVER: u32 = 0;
/// WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER
const NL_WH_QUERY_STATUS_NUMBER: u32 = 19 | 0x2000_0000;

// Calls that flyout.rs doesn't have. They share its `G_WINHTTP`.
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpQueryDataAvailable", fn winhttp_query_data_available(h: *mut c_void, avail: *mut u32) -> i32, 0);

/// The NectarLink devices. `None` = cleared.
pub static NL_DEVICES: SyncCell<RefCell<Option<NlJsonDeviceList>>> = SyncCell::new(RefCell::new(None));

// Marks read by the reader thread and the UI thread, so they are atomic.
static NL_API_OPEN: AtomicI32 = AtomicI32::new(0);
static NL_API_BUSY: AtomicI32 = AtomicI32::new(0);
static NL_API_GENERATION: AtomicU32 = AtomicU32::new(0);

/// The result of a read. Made on the reader thread; the UI owns it after it arrived through LPARAM.
struct NlApiResult {
    state: i32,
    devices: NlJsonDeviceList,
}

/// A WinHTTP handle. Dropping it calls `winhttp_close`.
struct NlWinHttpHandle(*mut c_void);

impl Drop for NlWinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let _ = unsafe { winhttp_close(self.0) };
        }
    }
}

/// Writes zeros with `write_volatile`, so that the compiler doesn't remove them.
fn nl_api_wipe<T: Default + Copy>(buf: &mut [T]) {
    for item in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(item, T::default()) };
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
}

/// Clears the old devices.
fn nl_api_clear_devices() {
    let old = NL_DEVICES.borrow_mut().take();
    if let Some(mut devices) = old {
        nl_api_wipe(std::slice::from_mut(&mut devices));
    }
}

/// reads `%LOCALAPPDATA%\Nectarlink\api-token.json` (1..=4096 bytes), parses it, and checks that the port is 53320.
fn nl_api_read_token(out: &mut NlJsonApiToken) -> bool {
    nl_api_wipe(std::slice::from_mut(&mut *out));
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let path = std::path::PathBuf::from(local)
        .join("Nectarlink")
        .join("api-token.json");
    let Ok(mut file) = std::fs::File::open(&path) else {
        return false;
    };
    let size = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => return false,
    };
    if size == 0 || size > 4096 {
        return false;
    }
    let mut json = vec![0u8; size as usize];
    let read_ok = file.read_exact(&mut json).is_ok();
    let ok = read_ok && nl_json_parse_api_token(&json, &mut *out) && out.port == NL_API_PORT;
    nl_api_wipe(&mut json);
    if !ok {
        nl_api_wipe(std::slice::from_mut(&mut *out));
    }
    ok
}

/// Reads the answer. `Err` holds the result code: NL_API_ERROR when WinHTTP fails, NL_API_BAD_DATA when it is larger
/// than the buffer.
fn nl_api_read_body(request: *mut c_void, body: &mut [u8]) -> Result<usize, i32> {
    let mut total: usize = 0;
    loop {
        let mut available: u32 = 0;
        if unsafe { winhttp_query_data_available(request, &mut available) } == 0 {
            return Err(NL_API_ERROR);
        }
        if available == 0 {
            break;
        }
        if available as usize > body.len() - 1 - total {
            return Err(NL_API_BAD_DATA);
        }
        let mut read: u32 = 0;
        let read_ok = unsafe {
            winhttp_read_data(request, body[total..].as_mut_ptr() as *mut c_void, available, &mut read)
        };
        if read_ok == 0 {
            return Err(NL_API_ERROR);
        }
        if read == 0 {
            break;
        }
        total += read as usize;
    }
    Ok(total)
}

/// GET /v1/devices from 127.0.0.1 with a Bearer header and without redirects.
fn nl_api_http_get(token: &NlJsonApiToken, devices: &mut NlJsonDeviceList) -> i32 {
    let agent = to_wide_z("AetherRS/0.1");
    let session = NlWinHttpHandle(unsafe {
        winhttp_open(pcw(&agent), NL_WH_ACCESS_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
    });
    if session.0.is_null() {
        return NL_API_ERROR;
    }
    unsafe { winhttp_set_timeouts(session.0, 400, 400, 700, 700) };
    let host = to_wide_z("127.0.0.1");
    let connect = NlWinHttpHandle(unsafe { winhttp_connect(session.0, pcw(&host), NL_API_PORT, 0) });
    if connect.0.is_null() {
        return NL_API_ERROR;
    }
    let verb = to_wide_z("GET");
    let object = to_wide_z("/v1/devices");
    let request = NlWinHttpHandle(unsafe {
        winhttp_open_request(
            connect.0,
            pcw(&verb),
            pcw(&object),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            0,
        )
    });
    if request.0.is_null() {
        return NL_API_ERROR;
    }
    let redirect: u32 = NL_WH_REDIRECT_POLICY_NEVER;
    let set_ok = unsafe {
        winhttp_set_option(
            request.0,
            NL_WH_OPTION_REDIRECT_POLICY,
            &redirect as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if set_ok == 0 {
        return NL_API_ERROR;
    }

    // The header: "Authorization: Bearer " + a token of 64 characters + the line end, with a NUL.
    let mut headers: Vec<u16> = "Authorization: Bearer ".encode_utf16().collect();
    headers.extend(token.token[..64].iter().map(|&b| b as u16));
    headers.extend("\r\nAccept: application/json\r\n".encode_utf16());
    headers.push(0);
    let sent = unsafe {
        winhttp_send_request(request.0, pcw(&headers), u32::MAX, std::ptr::null(), 0, 0, 0)
    };
    nl_api_wipe(&mut headers);
    if sent == 0 || unsafe { winhttp_receive_response(request.0, std::ptr::null_mut()) } == 0 {
        return NL_API_ERROR;
    }

    let mut status: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let query_ok = unsafe {
        winhttp_query_headers(
            request.0,
            NL_WH_QUERY_STATUS_NUMBER,
            PCWSTR::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_size,
            std::ptr::null_mut(),
        )
    };
    if query_ok == 0 {
        return NL_API_ERROR;
    }
    if status == 401 || status == 403 {
        return NL_API_AUTH;
    }
    if status != 200 {
        return NL_API_ERROR;
    }

    let mut body = vec![0u8; NL_API_BODY_CAP];
    let result = match nl_api_read_body(request.0, &mut body) {
        Ok(total) => {
            if total > 0 && nl_json_parse_devices(&body[..total], devices) {
                NL_API_READY
            } else {
                NL_API_BAD_DATA
            }
        }
        Err(code) => code,
    };
    nl_api_wipe(&mut body);
    result
}

/// reads the token, does the GET, and gives a status code. The token is wiped from memory afterwards.
fn nl_api_fetch(devices: &mut NlJsonDeviceList) -> i32 {
    let mut token = NlJsonApiToken::default();
    if !nl_api_read_token(&mut token) {
        return NL_API_NO_TOKEN;
    }
    let result = nl_api_http_get(&token, devices);
    nl_api_wipe(std::slice::from_mut(&mut token));
    result
}

/// sends the result to the shell's window; the UI owns `raw` when it succeeds.
fn nl_api_post(hwnd: isize, generation: u32, raw: *mut NlApiResult) -> bool {
    unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut c_void)),
            WM_W12_NLRESULT,
            WPARAM(generation as usize),
            LPARAM(raw as isize),
        )
    }
    .is_ok()
}

/// Frees an `NlApiResult` the UI never received.
fn nl_api_free_result(raw: *mut NlApiResult) {
    let mut result = unsafe { Box::from_raw(raw) };
    nl_api_wipe(std::slice::from_mut(&mut result.devices));
}

/// works on a background thread and sends the result to the shell's window (MSG) with WM_W12_NLRESULT. `hwnd` is
/// taken on the UI thread at the start.
fn nl_api_thread(generation: u32, hwnd: isize) {
    let mut devices = NlJsonDeviceList::default();
    let state = nl_api_fetch(&mut devices);
    let raw = Box::into_raw(Box::new(NlApiResult { state, devices }));
    let posted = hwnd != 0 && nl_api_post(hwnd, generation, raw);
    if !posted {
        nl_api_free_result(raw);
        NL_API_BUSY.store(0, Ordering::SeqCst);
    }
}

/// starts one background read when the panel is open and none is running.
pub fn nl_api_refresh() {
    if NL_API_OPEN.load(Ordering::SeqCst) == 0 {
        return;
    }
    if NL_API_BUSY
        .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let generation = NL_API_GENERATION.load(Ordering::SeqCst);
    let hwnd = MSG.get().0 as isize;
    // The thread runs on its own.
    let spawned = std::thread::Builder::new().spawn(move || nl_api_thread(generation, hwnd));
    if spawned.is_err() {
        NL_API_BUSY.store(0, Ordering::SeqCst);
    }
}

/// the panel opened. The state becomes LOADING and a read starts (without waiting for the network).
pub fn nl_api_open() {
    NL_API_OPEN.store(1, Ordering::SeqCst);
    NL_API_GENERATION.fetch_add(1, Ordering::SeqCst);
    nl_api_clear_devices();
    NL_API_STATE.set(NL_API_LOADING);
    nl_api_refresh();
}

/// the panel closed. A result still on its way is ignored, because the generation changed.
pub fn nl_api_close() {
    NL_API_OPEN.store(0, Ordering::SeqCst);
    NL_API_GENERATION.fetch_add(1, Ordering::SeqCst);
    NL_API_STATE.set(NL_API_IDLE);
    nl_api_clear_devices();
}

/// called by the window procedure (UI thread) on WM_W12_NLRESULT. `value` is the `*mut NlApiResult` from
/// `nl_api_thread`. Safety: may only be received once, and only from there.
pub unsafe fn nl_api_accept_result(generation: WPARAM, value: LPARAM) {
    NL_API_BUSY.store(0, Ordering::SeqCst);
    if value.0 == 0 {
        return;
    }
    let mut result = unsafe { Box::from_raw(value.0 as *mut NlApiResult) };
    let current = NL_API_GENERATION.load(Ordering::SeqCst);
    if NL_API_OPEN.load(Ordering::SeqCst) != 0 && current == generation.0 as u32 {
        NL_API_STATE.set(result.state);
        nl_api_clear_devices(); // wipe the old result before it is replaced
        *NL_DEVICES.borrow_mut() = Some(result.devices);
    }
    nl_api_wipe(std::slice::from_mut(&mut result.devices));
}
