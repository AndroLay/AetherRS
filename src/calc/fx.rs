//! Live currency exchange rates for Calculator: native WinHTTP fetch on a worker thread,
//! atomic local cache (`fx-rates.txt`), explicit offline status, last-updated timestamp, and data source.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::wide::{pcw, to_wide_z};

/// ISO 4217 currency codes in the exact order of `ConvKind::Currency.units()`.
pub const CODES: [&str; 12] = [
    "USD", "IDR", "EUR", "GBP", "JPY", "CNY", "SGD", "AUD", "KRW", "MYR", "INR", "CAD",
];

/// Fallback USD-per-1-unit rates used only before any online update has been saved.
pub const REFERENCE_USD_PER_UNIT: [f64; 12] = [
    1.0,
    1.0 / 16200.0,
    1.08,
    1.27,
    1.0 / 154.0,
    1.0 / 7.25,
    0.745,
    0.655,
    1.0 / 1380.0,
    1.0 / 4.45,
    1.0 / 84.0,
    0.72,
];

/// Refresh automatically when the saved cache is older than 1 hour.
const STALE_AFTER_SECS: u64 = 3600;
const MAX_BODY_BYTES: usize = 128 * 1024;

#[derive(Clone, Debug)]
pub struct FxState {
    /// USD per 1 unit of each currency in `CODES`.
    pub usd_per_unit: [f64; 12],
    /// Local timestamp (`YYYY-MM-DD HH:MM`) or feed date when rates were last updated online.
    pub updated: String,
    /// Unix epoch seconds of the last successful online fetch (0 when only reference rates exist).
    pub updated_epoch: u64,
    /// Attribution of the rate provider (e.g. `Frankfurter (ECB)` or `ExchangeRate-API`).
    pub source: String,
    /// True only when rates were verified online during this session; false when offline or using cached/reference data.
    pub live: bool,
    /// True when a worker thread is currently fetching fresh rates.
    pub fetching: bool,
}

impl Default for FxState {
    fn default() -> Self {
        Self {
            usd_per_unit: REFERENCE_USD_PER_UNIT,
            updated: String::new(),
            updated_epoch: 0,
            source: String::new(),
            live: false,
            fetching: false,
        }
    }
}

impl FxState {
    pub fn has_saved(&self) -> bool {
        !self.updated.is_empty()
    }

    pub fn is_stale(&self) -> bool {
        if !self.has_saved() || self.updated_epoch == 0 {
            return true;
        }
        now_epoch().saturating_sub(self.updated_epoch) >= STALE_AFTER_SECS
    }
}

pub enum FetchResult {
    Ok {
        usd_per_unit: [f64; 12],
        updated: String,
        updated_epoch: u64,
        source: String,
    },
    Err,
}

static PENDING: Mutex<Option<FetchResult>> = Mutex::new(None);

fn cache_path() -> PathBuf {
    crate::ini::IniStore::new().path.with_file_name("fx-rates.txt")
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn local_timestamp() -> String {
    // SAFETY: fills a local SYSTEMTIME value.
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
    )
}

/// Load the last saved online rates from disk (never claims live online status until verified).
pub fn load_cached() -> FxState {
    let mut state = FxState::default();
    let Ok(text) = std::fs::read_to_string(cache_path()) else {
        return state;
    };
    let mut any_rate = false;
    for raw in text.lines() {
        let line = raw.trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "updated" => state.updated = v.to_string(),
            "epoch" => state.updated_epoch = v.parse().unwrap_or(0),
            "source" => state.source = v.to_string(),
            code => {
                if let Some(idx) = CODES.iter().position(|&c| c.eq_ignore_ascii_case(code)) {
                    if let Ok(rate) = v.parse::<f64>() {
                        if rate.is_finite() && rate > 0.0 {
                            state.usd_per_unit[idx] = rate;
                            any_rate = true;
                        }
                    }
                }
            }
        }
    }
    if !any_rate {
        state.updated.clear();
        state.updated_epoch = 0;
        state.source.clear();
    }
    state.live = false;
    state
}

fn save_cached(usd_per_unit: &[f64; 12], updated: &str, epoch: u64, source: &str) {
    let mut out = format!("updated={updated}\r\nepoch={epoch}\r\nsource={source}\r\n");
    for (code, rate) in CODES.iter().zip(usd_per_unit.iter()) {
        out.push_str(&format!("{code}={rate:.12}\r\n"));
    }
    let path = cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("txt.tmp.{}", std::process::id()));
    if std::fs::write(&tmp, &out).is_ok() {
        if std::fs::rename(&tmp, &path).is_ok() {
            return;
        }
        let _ = std::fs::remove_file(&tmp);
    }
    let _ = std::fs::write(path, out);
}

/// Start a non-blocking background fetch and post `done_msg` to `hwnd` when finished.
pub fn fetch_async(hwnd: HWND, done_msg: u32) {
    let target = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("calc-fx".into()).spawn(move || {
        let result = fetch_blocking();
        if let Ok(mut slot) = PENDING.lock() {
            *slot = Some(result);
        }
        // SAFETY: posting a custom app message to the calculator window; harmless if already closed.
        unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), done_msg, WPARAM(0), LPARAM(0));
        }
    });
}

/// Take the latest completed background fetch result, if any.
pub fn take_result() -> Option<FetchResult> {
    PENDING.lock().ok().and_then(|mut g| g.take())
}

fn fetch_blocking() -> FetchResult {
    // Primary: Frankfurter (European Central Bank reference rates).
    // Fallback: ExchangeRate-API open USD feed when Frankfurter is unreachable or omits a currency.
    let providers: [(&str, &str, &str); 2] = [
        ("api.frankfurter.dev", "/v1/latest?base=USD", "Frankfurter (ECB)"),
        ("open.er-api.com", "/v6/latest/USD", "ExchangeRate-API"),
    ];
    for (host, path, source) in providers {
        if let Some(body) = https_get(host, path) {
            if let Some(usd_per_unit) = parse_usd_rates(&body) {
                let updated = local_timestamp();
                let updated_epoch = now_epoch();
                save_cached(&usd_per_unit, &updated, updated_epoch, source);
                return FetchResult::Ok {
                    usd_per_unit,
                    updated,
                    updated_epoch,
                    source: source.to_string(),
                };
            }
        }
    }
    FetchResult::Err
}

/// Parse `"rates": { "EUR": 0.92, ... }` (units per 1 USD) into USD-per-1-unit rates for `CODES`.
fn parse_usd_rates(json: &str) -> Option<[f64; 12]> {
    let rates_pos = json.find("\"rates\"")?;
    let brace = json[rates_pos..].find('{')? + rates_pos + 1;
    let end = json[brace..].find('}')? + brace;
    let obj = &json[brace..end];

    let mut out = REFERENCE_USD_PER_UNIT;
    out[0] = 1.0; // USD
    let mut matched = 0usize;
    for (i, &code) in CODES.iter().enumerate().skip(1) {
        if let Some(per_usd) = find_json_number(obj, code) {
            if per_usd.is_finite() && per_usd > 0.0 {
                out[i] = 1.0 / per_usd;
                matched += 1;
            }
        }
    }
    // Require a reasonable number of parsed currencies so malformed/error payloads are rejected.
    (matched >= 8).then_some(out)
}

fn find_json_number(obj: &str, key: &str) -> Option<f64> {
    let pat = format!("\"{key}\"");
    let at = obj.find(&pat)? + pat.len();
    let rest = obj[at..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E'))
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

struct WinHttpHandle(*mut std::ffi::c_void);
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: valid handle returned by WinHttpOpen / Connect / OpenRequest.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn https_get(host: &str, path: &str) -> Option<String> {
    let host_w = to_wide_z(host);
    let path_w = to_wide_z(path);
    // SAFETY: WinHTTP handles are owned by RAII wrappers and closed in reverse creation order.
    unsafe {
        let sess = WinHttpHandle(WinHttpOpen(
            w!("AetherRS-Calc/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if sess.0.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(sess.0, 4000, 4000, 6000, 8000);
        let conn = WinHttpHandle(WinHttpConnect(sess.0, pcw(&host_w), 443, 0));
        if conn.0.is_null() {
            return None;
        }
        let req = WinHttpHandle(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            pcw(&path_w),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return None;
        }
        if WinHttpSendRequest(req.0, None, None, 0, 0, 0).is_err()
            || WinHttpReceiveResponse(req.0, std::ptr::null_mut()).is_err()
        {
            return None;
        }
        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        );
        if status != 200 {
            return None;
        }
        let mut body = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let mut got = 0u32;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got).is_err() || got == 0 {
                break;
            }
            if body.len().saturating_add(got as usize) > MAX_BODY_BYTES {
                break;
            }
            body.extend_from_slice(&buf[..got as usize]);
        }
        (!body.is_empty()).then(|| String::from_utf8(body).ok()).flatten()
    }
}
