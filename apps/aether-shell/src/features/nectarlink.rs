//! NectarLink: only reads /v1/devices over loopback; the token is neither stored nor logged.
use std::ffi::c_void;
use std::io::Read;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use aether_shell_rt::ids::WM_W12_NLRESULT;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use crate::nl_json::{NlJsonApiToken, NlJsonDeviceList, nl_json_parse_api_token, nl_json_parse_devices};

/// The port of NectarLink's local API.
const PORT: u16 = 53320;
/// Capacity of the answer; at most 32768 bytes are read.
const BODY_CAP: usize = 32769;

// WinHTTP constants, as in winhttp.h.
const WH_ACCESS_NO_PROXY: u32 = 1;
const WH_OPTION_REDIRECT_POLICY: u32 = 88;
const WH_REDIRECT_POLICY_NEVER: u32 = 0;
/// WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER
const WH_QUERY_STATUS_NUMBER: u32 = 19 | 0x2000_0000;

use aether_shell_rt::winhttp::{winhttp_close, winhttp_connect, winhttp_open, winhttp_open_request, winhttp_query_headers, winhttp_read_data, winhttp_receive_response, winhttp_send_request, winhttp_set_option, winhttp_set_timeouts};

// One more call than `aether_shell_rt::winhttp` offers.
static G_WINHTTP: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpQueryDataAvailable", fn winhttp_query_data_available(h: *mut c_void, avail: *mut u32) -> i32, 0);

// The state of the last read.
const IDLE: i32 = 0;
const LOADING: i32 = 1;
const READY: i32 = 2;
const NO_TOKEN: i32 = 3;
const AUTH: i32 = 4;
const ERROR: i32 = 5;
const BAD_DATA: i32 = 6;

static STATE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(IDLE));
/// The NectarLink devices. `None` = cleared.
static DEVICES: SyncCell<RefCell<Option<NlJsonDeviceList>>> = SyncCell::new(RefCell::new(None));

// Marks read by the reader thread and the UI thread, so they are atomic.
static OPEN: AtomicI32 = AtomicI32::new(0);
static BUSY: AtomicI32 = AtomicI32::new(0);
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The result of a read. Made on the reader thread; the UI owns it after it arrived through LPARAM.
struct ReadResult {
    state: i32,
    devices: NlJsonDeviceList,
}

/// A WinHTTP handle. Dropping it calls `winhttp_close`.
struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let _ = unsafe { winhttp_close(self.0) };
        }
    }
}

fn c_bytes(buf: &[u8]) -> &[u8] {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    &buf[..end]
}

/// The phone that NectarLink knows best.
pub struct Phone {
    pub has_android: bool,
    pub online: bool,
    pub name: Option<String>,
    pub link: String,
    pub has_battery: bool,
    pub battery: i32,
    pub charging: bool,
}

/// What Start shows about the phone.
pub fn phone() -> Phone {
    let g = crate::features::nectarlink::DEVICES.borrow();
    match g.as_ref() {
        Some(d) => Phone {
            has_android: STATE.get() == READY && d.has_android,
            online: d.primary.online,
            name: std::str::from_utf8(c_bytes(&d.primary.name)).ok().map(|x| x.to_string()),
            link: String::from_utf8_lossy(c_bytes(&d.primary.link)).into_owned(),
            has_battery: d.primary.has_battery,
            battery: d.primary.battery_level,
            charging: d.primary.charging,
        },
        None => Phone {
            has_android: false,
            online: false,
            name: None,
            link: String::new(),
            has_battery: false,
            battery: 0,
            charging: false,
        },
    }
}

/// Writes zeros with `write_volatile`, so that the compiler doesn't remove them.
fn wipe<T: Default + Copy>(buf: &mut [T]) {
    for item in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(item, T::default()) };
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
}

/// Clears the old devices.
fn clear_devices() {
    let old = DEVICES.borrow_mut().take();
    if let Some(mut devices) = old {
        wipe(std::slice::from_mut(&mut devices));
    }
}

/// reads `%LOCALAPPDATA%\Nectarlink\api-token.json` (1..=4096 bytes), parses it, and checks that the port is 53320.
fn read_token(out: &mut NlJsonApiToken) -> bool {
    wipe(std::slice::from_mut(&mut *out));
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
    let ok = read_ok && nl_json_parse_api_token(&json, &mut *out) && out.port == PORT;
    wipe(&mut json);
    if !ok {
        wipe(std::slice::from_mut(&mut *out));
    }
    ok
}

/// Reads the answer. `Err` holds the result code: ERROR when WinHTTP fails, BAD_DATA when it is larger
/// than the buffer.
fn read_body(request: *mut c_void, body: &mut [u8]) -> Result<usize, i32> {
    let mut total: usize = 0;
    loop {
        let mut available: u32 = 0;
        if unsafe { winhttp_query_data_available(request, &mut available) } == 0 {
            return Err(ERROR);
        }
        if available == 0 {
            break;
        }
        if available as usize > body.len() - 1 - total {
            return Err(BAD_DATA);
        }
        let mut read: u32 = 0;
        let read_ok = unsafe {
            winhttp_read_data(request, body[total..].as_mut_ptr() as *mut c_void, available, &mut read)
        };
        if read_ok == 0 {
            return Err(ERROR);
        }
        if read == 0 {
            break;
        }
        total += read as usize;
    }
    Ok(total)
}

/// GET /v1/devices from 127.0.0.1 with a Bearer header and without redirects.
fn http_get(token: &NlJsonApiToken, devices: &mut NlJsonDeviceList) -> i32 {
    let agent = to_wide_z("AetherRS/0.1");
    let session = WinHttpHandle(unsafe {
        winhttp_open(pcw(&agent), WH_ACCESS_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
    });
    if session.0.is_null() {
        return ERROR;
    }
    unsafe { winhttp_set_timeouts(session.0, 400, 400, 700, 700) };
    let host = to_wide_z("127.0.0.1");
    let connect = WinHttpHandle(unsafe { winhttp_connect(session.0, pcw(&host), PORT, 0) });
    if connect.0.is_null() {
        return ERROR;
    }
    let verb = to_wide_z("GET");
    let object = to_wide_z("/v1/devices");
    let request = WinHttpHandle(unsafe {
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
        return ERROR;
    }
    let redirect: u32 = WH_REDIRECT_POLICY_NEVER;
    let set_ok = unsafe {
        winhttp_set_option(
            request.0,
            WH_OPTION_REDIRECT_POLICY,
            &redirect as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if set_ok == 0 {
        return ERROR;
    }

    // The header: "Authorization: Bearer " + a token of 64 characters + the line end, with a NUL.
    let mut headers: Vec<u16> = "Authorization: Bearer ".encode_utf16().collect();
    headers.extend(token.token[..64].iter().map(|&b| b as u16));
    headers.extend("\r\nAccept: application/json\r\n".encode_utf16());
    headers.push(0);
    let sent = unsafe {
        winhttp_send_request(request.0, pcw(&headers), u32::MAX, std::ptr::null(), 0, 0, 0)
    };
    wipe(&mut headers);
    if sent == 0 || unsafe { winhttp_receive_response(request.0, std::ptr::null_mut()) } == 0 {
        return ERROR;
    }

    let mut status: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let query_ok = unsafe {
        winhttp_query_headers(
            request.0,
            WH_QUERY_STATUS_NUMBER,
            PCWSTR::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_size,
            std::ptr::null_mut(),
        )
    };
    if query_ok == 0 {
        return ERROR;
    }
    if status == 401 || status == 403 {
        return AUTH;
    }
    if status != 200 {
        return ERROR;
    }

    let mut body = vec![0u8; BODY_CAP];
    let result = match read_body(request.0, &mut body) {
        Ok(total) => {
            if total > 0 && nl_json_parse_devices(&body[..total], devices) {
                READY
            } else {
                BAD_DATA
            }
        }
        Err(code) => code,
    };
    wipe(&mut body);
    result
}

/// reads the token, does the GET, and gives a status code. The token is wiped from memory afterwards.
fn fetch(devices: &mut NlJsonDeviceList) -> i32 {
    let mut token = NlJsonApiToken::default();
    if !read_token(&mut token) {
        return NO_TOKEN;
    }
    let result = http_get(&token, devices);
    wipe(std::slice::from_mut(&mut token));
    result
}

static RES_QUEUE: aether_core::sync::MsgQueue<(u32, ReadResult)> =
    aether_core::sync::MsgQueue::new();

/// works on a background thread and sends the result to the shell's window (MSG) with `WM_W12_NLRESULT` (`LPARAM(0)`).
fn thread(generation: u32, hwnd: isize) {
    let mut devices = NlJsonDeviceList::default();
    let state = fetch(&mut devices);
    let res = ReadResult { state, devices };
    if hwnd == 0 {
        let mut r = res;
        wipe(std::slice::from_mut(&mut r.devices));
        BUSY.store(0, Ordering::SeqCst);
        return;
    }
    if let Err((_, mut unsent)) = RES_QUEUE.post_raw(hwnd, WM_W12_NLRESULT, generation as usize, (generation, res)) {
        wipe(std::slice::from_mut(&mut unsent.devices));
        BUSY.store(0, Ordering::SeqCst);
    }
}

/// starts one background read when the panel is open and none is running.
pub fn refresh() {
    if OPEN.load(Ordering::SeqCst) == 0 {
        return;
    }
    if BUSY
        .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let generation = GENERATION.load(Ordering::SeqCst);
    let hwnd = MSG.get().0 as isize;
    // The thread runs on its own.
    let spawned = aether_core::background::aside("nectarlink", move || thread(generation, hwnd));
    if !spawned {
        BUSY.store(0, Ordering::SeqCst);
    }
}

/// the panel opened. The state becomes LOADING and a read starts (without waiting for the network).
pub fn open() {
    OPEN.store(1, Ordering::SeqCst);
    GENERATION.fetch_add(1, Ordering::SeqCst);
    clear_devices();
    STATE.set(LOADING);
    refresh();
}

/// the panel closed. A result still on its way is ignored, because the generation changed.
pub fn close() {
    OPEN.store(0, Ordering::SeqCst);
    GENERATION.fetch_add(1, Ordering::SeqCst);
    STATE.set(IDLE);
    clear_devices();
}

/// called by the window procedure (UI thread) on `WM_W12_NLRESULT` (zero raw pointers in `LPARAM`).
pub unsafe fn accept_result(_generation: WPARAM, _value: LPARAM) {
    BUSY.store(0, Ordering::SeqCst);
    for (gen, mut result) in RES_QUEUE.drain() {
        let current = GENERATION.load(Ordering::SeqCst);
        if OPEN.load(Ordering::SeqCst) != 0 && current == gen {
            STATE.set(result.state);
            clear_devices(); // wipe the old result before it is replaced
            *DEVICES.borrow_mut() = Some(result.devices);
        } else {
            wipe(std::slice::from_mut(&mut result.devices));
        }
    }
}
