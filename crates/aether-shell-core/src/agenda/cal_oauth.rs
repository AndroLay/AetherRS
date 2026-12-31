//! Local OAuth 2.0 + PKCE (RFC 7636) calendar authentication and API sync for
//! Google Calendar (Calendar API v3) and Microsoft Outlook / 365 (Microsoft Graph API).
//!
//! Security & privacy design:
//! - 100% local loopback redirect (`http://127.0.0.1:<ephemeral_port>/callback`), zero cloud relay.
//! - PKCE `S256` challenge + CSPRNG `state` via `BCryptGenRandom`.
//! - Access & refresh tokens encrypted at rest using Windows DPAPI (`CryptProtectData`),
//!   scoped to the current Windows user account (`cal_accounts.dat`).
//! - Zero external crates: uses WinHTTP, `crypt32.dll`, `bcrypt.dll`, and pure-Rust SHA-256/Base64URL.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use std::cell::Cell;
use aether_ical::{CalDate, CalEvent};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HMODULE;

use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide_z};

static G_WINHTTP: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpOpen", fn winhttp_open(agent: PCWSTR, access: u32, proxy: PCWSTR, bypass: PCWSTR, flags: u32) -> *mut c_void, std::ptr::null_mut());
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSetTimeouts", fn winhttp_set_timeouts(h: *mut c_void, resolve: i32, connect: i32, send: i32, recv: i32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpConnect", fn winhttp_connect(h: *mut c_void, server: PCWSTR, port: u16, reserved: u32) -> *mut c_void, std::ptr::null_mut());
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpOpenRequest", fn winhttp_open_request(h: *mut c_void, verb: PCWSTR, obj: PCWSTR, version: PCWSTR, referrer: PCWSTR, accept: *const PCWSTR, flags: u32) -> *mut c_void, std::ptr::null_mut());
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpSendRequest", fn winhttp_send_request(h: *mut c_void, headers: PCWSTR, hlen: u32, opt: *const c_void, optlen: u32, total: u32, ctx: usize) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpReceiveResponse", fn winhttp_receive_response(h: *mut c_void, reserved: *mut c_void) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpQueryHeaders", fn winhttp_query_headers(h: *mut c_void, info: u32, name: PCWSTR, buf: *mut c_void, len: *mut u32, index: *mut u32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpReadData", fn winhttp_read_data(h: *mut c_void, buf: *mut c_void, n: u32, read: *mut u32) -> i32, 0);
crate::w12_lazy!(G_WINHTTP, "winhttp.dll", "WinHttpCloseHandle", fn winhttp_close(h: *mut c_void) -> i32, 0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalProvider {
    Google,
    Microsoft,
    ICloud,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectedProviders {
    pub google: bool,
    pub outlook: bool,
    pub icloud: bool,
    pub other: bool,
}

impl ConnectedProviders {
    pub fn any(self) -> bool {
        self.google || self.outlook || self.icloud || self.other
    }
}

impl CalProvider {
    pub fn id(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Microsoft => "microsoft",
            Self::ICloud => "icloud",
            Self::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::Microsoft => "Outlook",
            Self::ICloud => "iCloud",
            Self::Other => "Other",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "google" => Some(Self::Google),
            "microsoft" | "outlook" => Some(Self::Microsoft),
            "icloud" | "apple" => Some(Self::ICloud),
            "other" | "ical" | "caldav" => Some(Self::Other),
            _ => None,
        }
    }
}

pub fn classify_feed_provider(url: &str) -> CalProvider {
    let low = url.to_ascii_lowercase();
    if low.contains("google.com") || low.contains("googleusercontent.com") {
        CalProvider::Google
    } else if low.contains("outlook.live.com")
        || low.contains("outlook.office365.com")
        || low.contains("outlook.office.com")
        || low.contains("office365.com")
    {
        CalProvider::Microsoft
    } else if low.contains("icloud.com") || low.contains("me.com") || low.contains("apple.com") {
        CalProvider::ICloud
    } else {
        CalProvider::Other
    }
}

#[derive(Clone, Debug)]
pub struct OAuthAccount {
    pub provider: CalProvider,
    pub email: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, Default)]
pub struct OAuthClientCfg {
    pub google_client_id: String,
    pub google_client_secret: String,
    pub ms_client_id: String,
}

/// AetherRS as Google knows it. With it, signing in with the own Google account is all there is to do. Google calls the
/// second one a secret, but in a program that everybody has it isn't one; what protects the sign-in is PKCE.
/// They are given when AetherRS is built, and `calendar-login.ini` goes before them.
const GOOGLE_CLIENT: (Option<&str>, Option<&str>) = (option_env!("AETHER_GOOGLE_CLIENT_ID"), option_env!("AETHER_GOOGLE_CLIENT_SECRET"));

pub const OAUTH_CONFIG_TEMPLATE: &str = "\
# AetherRS Calendar Sign-in (Google Calendar & Microsoft Outlook / 365)\r\n\
# Fill in your OAuth Desktop Client ID below, save, then click 'Sign in' in Notch, Taskbar, or Settings.\r\n\
# Tokens are stored locally and encrypted with Windows DPAPI (zero third-party server).\r\n\
#\r\n\
# 1) Google Calendar (Google Cloud Console -> APIs & Services -> Credentials -> Create OAuth client ID -> Desktop app):\r\n\
#    Enable 'Google Calendar API' in the same project. Add your Gmail under OAuth consent screen -> Test users.\r\n\
google_client_id=\r\n\
google_client_secret=\r\n\
#\r\n\
# 2) Microsoft Outlook / 365 (Microsoft Entra / Azure Portal -> App registrations -> New registration):\r\n\
#    Supported account types: Personal Microsoft accounts & Work/School.\r\n\
#    Authentication -> Add platform -> Mobile and desktop applications -> http://localhost\r\n\
#    API permissions -> Microsoft Graph -> Delegated -> Calendars.Read, User.Read, offline_access\r\n\
ms_client_id=\r\n";

pub fn oauth_config_path(dir: &Path) -> PathBuf {
    dir.join("calendar-login.ini")
}

pub fn accounts_dat_path(dir: &Path) -> PathBuf {
    dir.join("cal_accounts.dat")
}

pub fn ensure_oauth_config_file(dir: &Path) -> PathBuf {
    let p = oauth_config_path(dir);
    if !p.is_file() {
        aether_core::save::keep(&p, OAUTH_CONFIG_TEMPLATE);
    }
    p
}

const DPAPI_SECRET_PREFIX: &str = "dpapi:";

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if (b.len() & 1) != 0 {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks_exact(2) {
        out.push((val(pair[0])? << 4) | val(pair[1])?);
    }
    Some(out)
}

pub fn load_client_cfg(dir: &Path) -> OAuthClientCfg {
    let mut cfg = OAuthClientCfg::default();
    let mut plaintext_in_login_ini = false;
    // Read from calendar-login.ini first, then fallback to [calendar] in settings.ini.
    for path in [oauth_config_path(dir), dir.join("settings.ini")] {
        let Ok(txt) = std::fs::read_to_string(&path) else {
            continue;
        };
        let is_settings = path.file_name().and_then(|s| s.to_str()) == Some("settings.ini");
        let mut in_cal = !is_settings;
        for raw in txt.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                if is_settings {
                    in_cal = line[1..line.len() - 1].trim().eq_ignore_ascii_case("calendar");
                }
                continue;
            }
            if !in_cal {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim().trim_matches('"').to_string();
            if v.is_empty() {
                continue;
            }
            match k.as_str() {
                "google_client_id" if cfg.google_client_id.is_empty() => cfg.google_client_id = v,
                "google_client_secret" if cfg.google_client_secret.is_empty() => {
                    if let Some(hex) = v.strip_prefix(DPAPI_SECRET_PREFIX) {
                        if let Some(plain) = hex_decode(hex)
                            .and_then(|cipher| dpapi_unprotect(&cipher))
                            .and_then(|raw| String::from_utf8(raw).ok())
                        {
                            cfg.google_client_secret = plain;
                        }
                    } else {
                        cfg.google_client_secret = v;
                        if !is_settings {
                            plaintext_in_login_ini = true;
                        }
                    }
                }
                "ms_client_id" | "microsoft_client_id" | "outlook_client_id" if cfg.ms_client_id.is_empty() => {
                    cfg.ms_client_id = v
                }
                _ => {}
            }
        }
    }
    if plaintext_in_login_ini && !cfg.google_client_secret.is_empty() {
        save_client_cfg(dir, &cfg);
    }
    if let ("", (Some(id), secret)) = (cfg.google_client_id.as_str(), (GOOGLE_CLIENT.0.filter(|i| !i.is_empty()), GOOGLE_CLIENT.1)) {
        (cfg.google_client_id, cfg.google_client_secret) = (id.trim().into(), secret.unwrap_or("").trim().into());
    }
    cfg
}

// ---------------------------------------------------------------- Windows DPAPI (crypt32.dll)

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: PCWSTR,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *const c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *const c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(hmem: *mut c_void) -> *mut c_void;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(h_alg: *mut c_void, pb_buf: *mut u8, cb_buf: u32, dw_flags: u32) -> i32;
}

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
const DPAPI_ENTROPY: &[u8] = b"AetherRS.CalendarOAuth.v1";

fn dpapi_protect(plain: &[u8]) -> Option<Vec<u8>> {
    let mut in_buf = plain.to_vec();
    let mut ent_buf = DPAPI_ENTROPY.to_vec();
    let blob_in = DataBlob {
        cb_data: in_buf.len() as u32,
        pb_data: in_buf.as_mut_ptr(),
    };
    let blob_ent = DataBlob {
        cb_data: ent_buf.len() as u32,
        pb_data: ent_buf.as_mut_ptr(),
    };
    let mut blob_out = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &blob_in,
            w!("AetherRS Calendar"),
            &blob_ent,
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut blob_out,
        )
    };
    if ok == 0 || blob_out.pb_data.is_null() {
        return None;
    }
    // SAFETY: Windows filled the blob and says how long it is.
    let res = unsafe { std::slice::from_raw_parts(blob_out.pb_data, blob_out.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(blob_out.pb_data as *mut c_void);
    }
    Some(res)
}

fn dpapi_unprotect(cipher: &[u8]) -> Option<Vec<u8>> {
    let mut in_buf = cipher.to_vec();
    let mut ent_buf = DPAPI_ENTROPY.to_vec();
    let blob_in = DataBlob {
        cb_data: in_buf.len() as u32,
        pb_data: in_buf.as_mut_ptr(),
    };
    let blob_ent = DataBlob {
        cb_data: ent_buf.len() as u32,
        pb_data: ent_buf.as_mut_ptr(),
    };
    let mut blob_out = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &blob_in,
            std::ptr::null_mut(),
            &blob_ent,
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut blob_out,
        )
    };
    if ok == 0 || blob_out.pb_data.is_null() {
        return None;
    }
    // SAFETY: Windows filled the blob and says how long it is.
    let res = unsafe { std::slice::from_raw_parts(blob_out.pb_data, blob_out.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(blob_out.pb_data as *mut c_void);
    }
    Some(res)
}

pub fn load_accounts(dir: &Path) -> Vec<OAuthAccount> {
    let Ok(cipher) = std::fs::read(accounts_dat_path(dir)) else {
        return Vec::new();
    };
    let Some(plain) = dpapi_unprotect(&cipher) else {
        return Vec::new();
    };
    let Ok(txt) = String::from_utf8(plain) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in txt.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 5 {
            continue;
        }
        let Some(provider) = CalProvider::from_id(parts[0]) else {
            continue;
        };
        let email = parts[1].to_string();
        let access_token = parts[2].to_string();
        let refresh_token = parts[3].to_string();
        let expires_at = parts[4].parse::<u64>().unwrap_or(0);
        if !access_token.is_empty() || !refresh_token.is_empty() {
            out.push(OAuthAccount {
                provider,
                email,
                access_token,
                refresh_token,
                expires_at,
            });
        }
    }
    out
}

pub fn save_accounts(dir: &Path, accounts: &[OAuthAccount]) -> bool {
    let p = accounts_dat_path(dir);
    if accounts.is_empty() {
        let _ = std::fs::remove_file(&p);
        return true;
    }
    let mut buf = String::new();
    for a in accounts {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        buf.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            a.provider.id(),
            clean(&a.email),
            clean(&a.access_token),
            clean(&a.refresh_token),
            a.expires_at
        ));
    }
    let Some(cipher) = dpapi_protect(buf.as_bytes()) else {
        return false;
    };
    aether_core::save::keep(&p, cipher)
}

/// Held while the list of accounts is read, changed and written.
static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Keeps a renewed token. An account that was signed out meanwhile stays signed out.
fn keep_renewed(dir: &Path, acct: &OAuthAccount) {
    let _one = CHANGING.lock();
    let mut list = load_accounts(dir);
    if let Some(slot) = list.iter_mut().find(|a| a.provider == acct.provider && a.email == acct.email) {
        *slot = acct.clone();
        let _ = save_accounts(dir, &list);
    }
}

pub fn upsert_account(dir: &Path, acct: OAuthAccount) -> Vec<OAuthAccount> {
    let _one = CHANGING.lock();
    let mut list = load_accounts(dir);
    if let Some(slot) = list.iter_mut().find(|a| a.provider == acct.provider) {
        *slot = acct;
    } else {
        list.push(acct);
    }
    let _ = save_accounts(dir, &list);
    list
}

pub fn remove_account(dir: &Path, provider: Option<CalProvider>) -> Vec<OAuthAccount> {
    let _one = CHANGING.lock();
    let mut list = load_accounts(dir);
    match provider {
        Some(p) => list.retain(|a| a.provider != p),
        None => list.clear(),
    }
    let _ = save_accounts(dir, &list);
    list
}

// ---------------------------------------------------------------- Crypto & Encoding (Pure Rust)

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_bytes(len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    let st = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if st != 0 {
        // Emergency fallback entropy from monotonic/system clock if BCrypt fails.
        let mut x = now_unix() ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for b in &mut buf {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xFF) as u8;
        }
    }
    buf
}

fn base64url_encode(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4 + 2) / 3);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TBL[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TBL[(n & 63) as usize] as char);
        }
    }
    out
}

pub fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

// ---------------------------------------------------------------- WinHTTP HTTPS Helper

fn winhttp_request(method: &str, url: &str, headers: &str, body_opt: Option<&[u8]>) -> Option<String> {
    request(method, url, headers, body_opt).map(|r| r.1).filter(|b| !b.is_empty())
}

/// The status of the answer, and what it says.
fn request(method: &str, url: &str, headers: &str, body_opt: Option<&[u8]>) -> Option<(u32, String)> {
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const MAX_RESP_BYTES: usize = 2 * 1024 * 1024;

    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => match p.parse::<u16>() {
            Ok(port) => (h, port),
            Err(_) => (authority, if secure { 443 } else { 80 }),
        },
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }

    unsafe {
        let h_sess = winhttp_open(
            w!("AetherRS/0.3"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_sess.is_null() {
            return None;
        }
        let _ = winhttp_set_timeouts(h_sess, 6000, 6000, 10000, 15000);
        let host_w = to_wide_z(host);
        let h_conn = winhttp_connect(h_sess, pcw(&host_w), port, 0);
        if h_conn.is_null() {
            winhttp_close(h_sess);
            return None;
        }
        let meth_w = to_wide_z(method);
        let path_w = to_wide_z(path);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let h_req = winhttp_open_request(
            h_conn,
            pcw(&meth_w),
            pcw(&path_w),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            winhttp_close(h_conn);
            winhttp_close(h_sess);
            return None;
        }
        let hdr_w = if headers.is_empty() { Vec::new() } else { to_wide_z(headers) };
        let (hdr_ptr, hdr_len) = if hdr_w.is_empty() {
            (PCWSTR::null(), 0u32)
        } else {
            (pcw(&hdr_w), (hdr_w.len() - 1) as u32)
        };
        let (opt_ptr, opt_len) = match body_opt {
            Some(b) if !b.is_empty() => (b.as_ptr() as *const c_void, b.len() as u32),
            _ => (std::ptr::null(), 0u32),
        };
        let mut resp = Vec::new();
        let ok = winhttp_send_request(h_req, hdr_ptr, hdr_len, opt_ptr, opt_len, opt_len, 0) != 0
            && winhttp_receive_response(h_req, std::ptr::null_mut()) != 0;
        let mut status = 0u32;
        if ok {
            // WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER
            let mut len = 4u32;
            winhttp_query_headers(h_req, 19 | 0x2000_0000, PCWSTR::null(), (&mut status as *mut u32).cast(), &mut len, std::ptr::null_mut());
            let mut buf = [0u8; 8192];
            loop {
                let mut got = 0u32;
                if winhttp_read_data(h_req, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) == 0
                    || got == 0
                {
                    break;
                }
                if resp.len().saturating_add(got as usize) > MAX_RESP_BYTES {
                    break;
                }
                resp.extend_from_slice(&buf[..got as usize]);
            }
        }
        winhttp_close(h_req);
        winhttp_close(h_conn);
        winhttp_close(h_sess);
        if !ok {
            return None;
        }
        String::from_utf8(resp).ok().map(|b| (status, b))
    }
}

// ---------------------------------------------------------------- Minimal Safe JSON Helpers

fn json_unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('n') => out.push(' '),
            Some('r') => {}
            Some('t') => out.push(' '),
            Some('u') => {
                let hex: String = it.by_ref().take(4).collect();
                if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                    if let Some(ch) = char::from_u32(cp) {
                        out.push(ch);
                    }
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

/// Extract a JSON string value by key at the top level of `obj` (handles nested braces/strings cleanly).
fn json_get_str(obj: &str, key: &str) -> Option<String> {
    let bytes = obj.as_bytes();
    let needle = format!("\"{}\"", key);
    let mut i = 0usize;
    let mut depth = 0i32;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                if depth == 1 && &obj[start..i] == needle {
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b':' {
                        i += 1;
                        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                            i += 1;
                        }
                        if i < bytes.len() && bytes[i] == b'"' {
                            let vs = i + 1;
                            i += 1;
                            while i < bytes.len() {
                                if bytes[i] == b'\\' {
                                    i += 2;
                                    continue;
                                }
                                if bytes[i] == b'"' {
                                    return Some(json_unescape(&obj[vs..i]));
                                }
                                i += 1;
                            }
                        }
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn json_get_u64(obj: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{}\"", key);
    let pos = obj.find(&needle)?;
    let rest = &obj[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val = rest[colon + 1..].trim_start();
    let digits: String = val.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn json_get_bool(obj: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{}\"", key);
    let pos = obj.find(&needle)?;
    let rest = &obj[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val = rest[colon + 1..].trim_start();
    if val.starts_with("true") {
        Some(true)
    } else if val.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Extract a nested JSON object `{...}` for a top-level key of `obj`.
fn json_get_obj<'a>(obj: &'a str, key: &str) -> Option<&'a str> {
    let bytes = obj.as_bytes();
    let needle = format!("\"{}\"", key);
    let mut i = 0usize;
    let mut depth = 0i32;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                if depth == 1 && &obj[start..i] == needle {
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b':' {
                        i += 1;
                        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                            i += 1;
                        }
                        if i < bytes.len() && bytes[i] == b'{' {
                            let os = i;
                            let mut d = 0i32;
                            let mut in_str = false;
                            let mut esc = false;
                            while i < bytes.len() {
                                let b = bytes[i];
                                if in_str {
                                    if esc {
                                        esc = false;
                                    } else if b == b'\\' {
                                        esc = true;
                                    } else if b == b'"' {
                                        in_str = false;
                                    }
                                } else {
                                    match b {
                                        b'"' => in_str = true,
                                        b'{' => d += 1,
                                        b'}' => {
                                            d -= 1;
                                            if d == 0 {
                                                return Some(&obj[os..=i]);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                i += 1;
                            }
                        }
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Extract top-level `{...}` elements inside an array field (e.g. `"items"` or `"value"`).
fn json_array_objects<'a>(root: &'a str, array_key: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let needle = format!("\"{}\"", array_key);
    let Some(kp) = root.find(&needle) else {
        return out;
    };
    let rest = &root[kp + needle.len()..];
    let Some(br) = rest.find('[') else {
        return out;
    };
    let slice = &rest[br + 1..];
    let bytes = slice.as_bytes();
    let mut i = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut depth = 0i32;
    let mut obj_start = None;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'{' => {
                    if depth == 0 {
                        obj_start = Some(i);
                    }
                    depth += 1;
                }
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        if let Some(s) = obj_start.take() {
                            out.push(&slice[s..=i]);
                        }
                    }
                }
                b']' if depth == 0 => break,
                _ => {}
            }
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------- OAuth 2.0 + PKCE Interactive Flow

pub enum SignInResult {
    Ok(OAuthAccount),
    IcsConnected(String),
    Err(String),
}

fn save_client_cfg(dir: &Path, cfg: &OAuthClientCfg) {
    let p = oauth_config_path(dir);
    let _ = std::fs::create_dir_all(dir);
    let raw_secret = cfg.google_client_secret.trim();
    let encoded_secret = if raw_secret.is_empty() {
        String::new()
    } else if let Some(cipher) = dpapi_protect(raw_secret.as_bytes()) {
        format!("{DPAPI_SECRET_PREFIX}{}", hex_encode(&cipher))
    } else {
        crate::log::log("calendar oauth: DPAPI failed protecting google_client_secret; refusing plaintext write");
        String::new()
    };
    let content = format!(
        "# AetherRS Calendar Sign-in (Google Calendar & Microsoft Outlook / 365)\r\n\
         google_client_id={}\r\n\
         google_client_secret={}\r\n\
         ms_client_id={}\r\n",
        cfg.google_client_id.trim(),
        encoded_secret,
        cfg.ms_client_id.trim(),
    );
    aether_core::save::keep(&p, content);
}

fn append_ics_feed(dir: &Path, raw_url: &str) -> Result<String, &'static str> {
    let url = raw_url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("webcal://")) {
        return Err("URL must start with https:// or webcal://");
    }
    let feeds_path = dir.join("calendars.txt");
    let _ = std::fs::create_dir_all(dir);
    aether_core::ini::change_text(&feeds_path, |old| {
        if old.lines().any(|l| l.trim().eq_ignore_ascii_case(url)) {
            return None;
        }
        let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\r\n" };
        Some(format!("{old}{gap}{url}\r\n"))
    })
    .map_err(|e| {
        crate::log::log(&format!("calendar: the address was not saved: {e}"));
        "The address could not be saved. Please try again."
    })?;
    Ok(url.to_string())
}

fn build_auth_url(provider: CalProvider, client_id: &str, redirect_uri: &str, challenge: &str, state: &str) -> String {
    match provider {
        CalProvider::Google => format!(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&code_challenge={}&code_challenge_method=S256&state={}",
            url_encode(client_id),
            url_encode(redirect_uri),
            url_encode("https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/userinfo.email"),
            url_encode(challenge),
            url_encode(state),
        ),
        CalProvider::Microsoft => format!(
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id={}&redirect_uri={}&response_type=code&response_mode=query&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
            url_encode(client_id),
            url_encode(redirect_uri),
            url_encode("offline_access User.Read Calendars.Read"),
            url_encode(challenge),
            url_encode(state),
        ),
        CalProvider::ICloud | CalProvider::Other => String::new(),
    }
}

fn parse_form_pairs(body: &str) -> Vec<(String, String)> {
    body.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((url_decode(k), url_decode(v)))
        })
        .collect()
}

fn form_val(pairs: &[(String, String)], key: &str) -> String {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default()
}

fn send_html(stream: &mut std::net::TcpStream, status: &str, html: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn send_redirect(stream: &mut std::net::TcpStream, location: &str) {
    let resp = format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn render_status_page(title: &str, msg: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>{title}</title>\
        <style>body{{font-family:'Segoe UI',sans-serif;background:#0f1320;color:#eef2ff;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;padding:24px;box-sizing:border-box;}}\
        .card{{background:#191f33;border:1px solid #2e3859;border-radius:18px;padding:28px 34px;text-align:center;max-width:440px;box-shadow:0 20px 50px rgba(0,0,0,.45);}}\
        h2{{margin:0 0 10px;font-size:20px;}}p{{margin:0;color:#b4bdd8;font-size:14px;line-height:1.5;}}</style></head>\
        <body><div class='card'><h2>{title}</h2><p>{msg}</p></div></body></html>"
    )
}

fn render_connect_page(provider: CalProvider, state: &str, err_msg: Option<&str>) -> String {
    let err_banner = match err_msg {
        Some(e) => format!("<div class='err'>{e}</div>"),
        None => String::new(),
    };
    let (pname, cal_url, cal_hint, placeholder, extra_links, oauth_section) = match provider {
        CalProvider::Google => (
            "Google Calendar",
            "https://calendar.google.com/calendar/u/0/r/settings",
            "Open Google Calendar Settings &rarr; select your calendar &rarr; Integrate calendar &rarr; copy <b>Secret address in iCal format</b>.",
            "https://calendar.google.com/calendar/ical/.../basic.ics",
            "",
            format!(
                "<div class='card'>\
                 <h2>Option 2: Direct OAuth 2.0 Sign-in</h2>\
                 <p class='hint'>Google Cloud Console &rarr; Enable <b>Google Calendar API</b> &rarr; Create OAuth Client ID (<b>Desktop app</b>).</p>\
                 <form method='POST' action='/save-oauth'>\
                   <input type='hidden' name='state' value='{state}'>\
                   <label>OAuth Desktop Client ID</label>\
                   <input name='client_id' type='text' required placeholder='Paste your Google Client ID' autocomplete='off'>\
                   <label>Client Secret (optional for Desktop app)</label>\
                   <input name='client_secret' type='password' placeholder='GOCSPX-...' autocomplete='off'>\
                   <div class='row'>\
                     <a class='btn ghost' href='https://console.cloud.google.com/apis/credentials' target='_blank' rel='noopener'>Open Google Console &#8599;</a>\
                     <button class='primary' type='submit'>Save &amp; Sign in Now</button>\
                   </div>\
                 </form>\
                 </div>"
            ),
        ),
        CalProvider::Microsoft => (
            "Microsoft Outlook",
            "https://outlook.live.com/calendar/0/options/calendar/SharedCalendars",
            "Open Outlook Settings &rarr; Shared calendars &rarr; Publish a calendar &rarr; copy the <b>ICS link</b>.",
            "https://outlook.live.com/owa/calendar/.../calendar.ics",
            "",
            format!(
                "<div class='card'>\
                 <h2>Option 2: Direct OAuth 2.0 Sign-in</h2>\
                 <p class='hint'>Microsoft Entra &rarr; New registration (Personal + Work) &rarr; Platform: <b>Mobile &amp; desktop</b> (<code>http://localhost</code>).</p>\
                 <form method='POST' action='/save-oauth'>\
                   <input type='hidden' name='state' value='{state}'>\
                   <label>OAuth Desktop Client ID</label>\
                   <input name='client_id' type='text' required placeholder='Paste your Application (client) ID' autocomplete='off'>\
                   <div class='row'>\
                     <a class='btn ghost' href='https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/CreateApplicationBlade' target='_blank' rel='noopener'>Open Microsoft Entra &#8599;</a>\
                     <button class='primary' type='submit'>Save &amp; Sign in Now</button>\
                   </div>\
                 </form>\
                 </div>"
            ),
        ),
        CalProvider::ICloud => (
            "Apple iCloud Calendar",
            "https://www.icloud.com/calendar/",
            "Open iCloud Calendar &rarr; click the share icon beside your calendar &rarr; enable <b>Public Calendar</b> &rarr; copy the <b>webcal://</b> link.",
            "webcal://p01-caldav.icloud.com/published/2/...",
            "",
            String::new(),
        ),
        CalProvider::Other => (
            "Other Calendar Apps",
            "https://calendar.proton.me/",
            "Connect any calendar supporting iCal / Webcal (<code>.ics</code>): <b>Proton Calendar</b>, <b>Fastmail</b>, <b>Yahoo</b>, <b>Nextcloud</b>, <b>Notion Calendar</b>, or university/work feeds.",
            "https://... or webcal://... (.ics URL)",
            "<div class='row' style='margin-top:0;margin-bottom:12px;'>\
              <a class='btn ghost' href='https://calendar.proton.me/' target='_blank' rel='noopener'>Proton &#8599;</a>\
              <a class='btn ghost' href='https://calendar.yahoo.com/' target='_blank' rel='noopener'>Yahoo &#8599;</a>\
              <a class='btn ghost' href='https://app.fastmail.com/calendar/' target='_blank' rel='noopener'>Fastmail &#8599;</a>\
              <a class='btn ghost' href='https://calendar.notion.so/' target='_blank' rel='noopener'>Notion &#8599;</a>\
              <a class='btn ghost' href='https://www.icloud.com/calendar/' target='_blank' rel='noopener'>iCloud &#8599;</a>\
            </div>",
            String::new(),
        ),
    };
    let open_btn = if matches!(provider, CalProvider::Other) {
        String::new()
    } else {
        format!("<a class='btn ghost' href='{cal_url}' target='_blank' rel='noopener'>Open {pname} &#8599;</a>")
    };
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>Connect {pname} &middot; AetherRS</title>\
        <style>\
        body{{font-family:'Segoe UI',sans-serif;background:#0f1320;color:#eef2ff;margin:0;padding:32px 16px;display:flex;justify-content:center;}}\
        .wrap{{width:100%;max-width:560px;}}\
        h1{{margin:0 0 6px;font-size:22px;font-weight:600;}}\
        .sub{{margin:0 0 20px;color:#9aa6c8;font-size:13.5px;}}\
        .card{{background:#191f33;border:1px solid #2b3554;border-radius:16px;padding:20px 22px;margin-bottom:14px;}}\
        .card h2{{margin:0 0 6px;font-size:16px;display:flex;align-items:center;gap:8px;}}\
        .badge{{font-size:11px;background:#274472;color:#99c8ff;padding:2px 8px;border-radius:999px;font-weight:600;}}\
        .hint{{margin:0 0 12px;color:#b4bdd8;font-size:13px;line-height:1.5;}}\
        label{{display:block;font-size:12px;color:#9aa6c8;margin:10px 0 4px;}}\
        input{{width:100%;box-sizing:border-box;padding:10px 12px;border-radius:10px;border:1px solid #354166;background:#101524;color:#eef2ff;font-size:13px;outline:none;}}\
        input:focus{{border-color:#5b9dff;}}\
        .row{{display:flex;gap:8px;margin-top:12px;flex-wrap:wrap;}}\
        button,a.btn{{display:inline-flex;align-items:center;justify-content:center;padding:9px 14px;border-radius:10px;font-size:13px;font-weight:600;text-decoration:none;cursor:pointer;border:none;}}\
        .primary{{background:#3b82f6;color:#fff;}}.primary:hover{{background:#2563eb;}}\
        .ghost{{background:#232c47;color:#dbe4ff;border:1px solid #344166;}}.ghost:hover{{background:#2b3656;}}\
        .err{{background:#3b1822;border:1px solid #8f2d46;color:#ffb4c4;padding:10px 14px;border-radius:10px;margin-bottom:14px;font-size:13px;}}\
        code{{background:#101524;padding:1px 5px;border-radius:5px;color:#99c8ff;}}\
        </style></head><body><div class='wrap'>\
        <h1>Connect {pname}</h1>\
        <p class='sub'>Runs 100% locally on your PC (<code>127.0.0.1</code>) &middot; syncs directly to Notch &amp; Taskbar Calendar.</p>\
        {err_banner}\
        <div class='card'>\
          <h2>Quick Connect <span class='badge'>Instant Sync</span></h2>\
          <p class='hint'>{cal_hint}</p>\
          {extra_links}\
          <form method='POST' action='/save-ics'>\
            <input type='hidden' name='state' value='{state}'>\
            <label>Calendar iCal / Webcal URL</label>\
            <input name='ics_url' type='text' required placeholder='{placeholder}'>\
            <div class='row'>\
              {open_btn}\
              <button class='primary' type='submit'>Connect Calendar</button>\
            </div>\
          </form>\
        </div>\
        {oauth_section}\
        </div></body></html>"
    )
}

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    for _ in 0..8 {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if data.len() >= 16384 {
                    break;
                }
                let s = String::from_utf8_lossy(&data);
                if let Some(hdr_end) = s.find("\r\n\r\n") {
                    let hdrs = &s[..hdr_end];
                    let content_len = hdrs
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                v.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if data.len() >= hdr_end + 4 + content_len {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&data).to_string()
}

pub fn run_browser_signin<F: Fn() -> bool>(dir: &Path, provider: CalProvider, cancelled: F) -> SignInResult {
    let mut cfg = load_client_cfg(dir);
    let (mut client_id, mut client_secret) = match provider {
        CalProvider::Google => (cfg.google_client_id.clone(), cfg.google_client_secret.clone()),
        CalProvider::Microsoft => (cfg.ms_client_id.clone(), String::new()),
        CalProvider::ICloud | CalProvider::Other => (String::new(), String::new()),
    };

    let listener = match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))) {
        Ok(l) => l,
        Err(e) => return SignInResult::Err(format!("Local callback error: {e}")),
    };
    let port = match listener.local_addr() {
        Ok(a) => a.port(),
        Err(e) => return SignInResult::Err(format!("Local port error: {e}")),
    };
    let _ = listener.set_nonblocking(true);

    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let verifier = base64url_encode(&random_bytes(32));
    let challenge = base64url_encode(&sha256(verifier.as_bytes()));
    let state = base64url_encode(&random_bytes(16));

    // ALWAYS open directly in the user's browser — never dump the user into Notepad.
    let initial_url = if client_id.is_empty() {
        format!("http://127.0.0.1:{port}/connect?state={}", url_encode(&state))
    } else {
        build_auth_url(provider, &client_id, &redirect_uri, &challenge, &state)
    };
    let wu = to_wide_z(&initial_url);
    let _ = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            w!("open"),
            pcw(&wu),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };

    // Wait up to 4 minutes for local connect form submission and/or OAuth redirect callback.
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut code_opt: Option<String> = None;
    let mut err_opt: Option<String> = None;

    while Instant::now() < deadline && !cancelled() {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let req = read_http_request(&mut stream);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("");
                let path = target.split('?').next().unwrap_or(target);
                let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
                let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");

                if method == "GET" && path == "/connect" {
                    let html = render_connect_page(provider, &state, None);
                    send_html(&mut stream, "200 OK", &html);
                    continue;
                }

                if method == "POST" && path == "/save-ics" {
                    let pairs = parse_form_pairs(body);
                    if form_val(&pairs, "state") != state {
                        let html = render_connect_page(provider, &state, Some("Invalid session state. Please retry."));
                        send_html(&mut stream, "400 Bad Request", &html);
                        continue;
                    }
                    let ics_url = form_val(&pairs, "ics_url");
                    match append_ics_feed(dir, &ics_url) {
                        Ok(saved) => {
                            let html = render_status_page(
                                "Calendar Connected!",
                                "Your calendar is now syncing to AetherRS Notch &amp; Taskbar. You can close this tab.",
                            );
                            send_html(&mut stream, "200 OK", &html);
                            return SignInResult::IcsConnected(saved);
                        }
                        Err(e) => {
                            let html = render_connect_page(provider, &state, Some(e));
                            send_html(&mut stream, "400 Bad Request", &html);
                            continue;
                        }
                    }
                }

                if method == "POST" && path == "/save-oauth" {
                    let pairs = parse_form_pairs(body);
                    if form_val(&pairs, "state") != state {
                        let html = render_connect_page(provider, &state, Some("Invalid session state. Please retry."));
                        send_html(&mut stream, "400 Bad Request", &html);
                        continue;
                    }
                    let cid = form_val(&pairs, "client_id");
                    let csec = form_val(&pairs, "client_secret");
                    if cid.is_empty() {
                        let html = render_connect_page(provider, &state, Some("Please paste a valid OAuth Client ID."));
                        send_html(&mut stream, "400 Bad Request", &html);
                        continue;
                    }
                    match provider {
                        CalProvider::Google => {
                            cfg.google_client_id = cid.clone();
                            cfg.google_client_secret = csec.clone();
                        }
                        CalProvider::Microsoft => {
                            cfg.ms_client_id = cid.clone();
                        }
                        CalProvider::ICloud | CalProvider::Other => {}
                    }
                    save_client_cfg(dir, &cfg);
                    client_id = cid;
                    client_secret = csec;
                    let auth_url = build_auth_url(provider, &client_id, &redirect_uri, &challenge, &state);
                    send_redirect(&mut stream, &auth_url);
                    continue;
                }

                if method == "GET" && path == "/callback" {
                    let pairs = parse_form_pairs(query);
                    let got_code = form_val(&pairs, "code");
                    let got_state = form_val(&pairs, "state");
                    let got_err = form_val(&pairs, "error");
                    let (ok_html, body_msg) = if !got_err.is_empty() {
                        err_opt = Some(format!("Sign-in cancelled ({got_err})"));
                        (false, "Sign-in was cancelled. You may close this tab.")
                    } else if got_state != state || got_code.is_empty() {
                        err_opt = Some("OAuth state mismatch".to_string());
                        (false, "Invalid sign-in response. Please retry from AetherRS.")
                    } else {
                        code_opt = Some(got_code);
                        (true, "Signed in to AetherRS Calendar! You can close this browser tab.")
                    };
                    let title = if ok_html { "Connected to AetherRS" } else { "AetherRS Sign-in" };
                    let html = render_status_page(title, body_msg);
                    send_html(&mut stream, "200 OK", &html);
                    break;
                }

                // Ignore favicon.ico or stray browser probes cleanly
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(_) => break,
        }
    }

    if let Some(e) = err_opt {
        return SignInResult::Err(e);
    }
    let Some(code) = code_opt else {
        return SignInResult::Err("Sign-in timed out".to_string());
    };

    // Exchange authorization code for tokens
    let token_url = match provider {
        CalProvider::Google => "https://oauth2.googleapis.com/token",
        CalProvider::Microsoft => "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        CalProvider::ICloud | CalProvider::Other => return SignInResult::Err("Unsupported OAuth provider".into()),
    };
    let mut form = format!(
        "grant_type=authorization_code&client_id={}&code={}&redirect_uri={}&code_verifier={}",
        url_encode(&client_id),
        url_encode(&code),
        url_encode(&redirect_uri),
        url_encode(&verifier),
    );
    if provider == CalProvider::Google && !client_secret.is_empty() {
        form.push_str(&format!("&client_secret={}", url_encode(&client_secret)));
    }
    if provider == CalProvider::Microsoft {
        form.push_str(&format!("&scope={}", url_encode("offline_access User.Read Calendars.Read")));
    }

    let Some(tok_json) = winhttp_request(
        "POST",
        token_url,
        "Content-Type: application/x-www-form-urlencoded\r\nAccept: application/json\r\n",
        Some(form.as_bytes()),
    ) else {
        return SignInResult::Err("Token exchange network error".to_string());
    };

    let Some(access_token) = json_get_str(&tok_json, "access_token") else {
        let err = json_get_str(&tok_json, "error_description")
            .or_else(|| json_get_str(&tok_json, "error"))
            .unwrap_or_else(|| "Token exchange rejected".to_string());
        return SignInResult::Err(err);
    };
    let refresh_token = json_get_str(&tok_json, "refresh_token").unwrap_or_default();
    let expires_in = json_get_u64(&tok_json, "expires_in").unwrap_or(3600);
    let expires_at = now_unix().saturating_add(expires_in);
    let email = fetch_user_email(provider, &access_token).unwrap_or_else(|| provider.label().to_string());

    let acct = OAuthAccount {
        provider,
        email,
        access_token,
        refresh_token,
        expires_at,
    };
    let _ = upsert_account(dir, acct.clone());
    SignInResult::Ok(acct)
}

fn fetch_user_email(provider: CalProvider, token: &str) -> Option<String> {
    let hdr = format!("Authorization: Bearer {token}\r\nAccept: application/json\r\n");
    match provider {
        CalProvider::Google => {
            let body = winhttp_request("GET", "https://www.googleapis.com/oauth2/v2/userinfo", &hdr, None)?;
            json_get_str(&body, "email")
        }
        CalProvider::Microsoft => {
            let body = winhttp_request("GET", "https://graph.microsoft.com/v1.0/me?$select=mail,userPrincipalName", &hdr, None)?;
            json_get_str(&body, "mail").filter(|s| !s.is_empty()).or_else(|| json_get_str(&body, "userPrincipalName"))
        }
        CalProvider::ICloud | CalProvider::Other => None,
    }
}

fn ensure_fresh_token(dir: &Path, acct: &mut OAuthAccount) -> bool {
    if !acct.access_token.is_empty() && acct.expires_at > now_unix().saturating_add(90) {
        return true;
    }
    if acct.refresh_token.is_empty() {
        return !acct.access_token.is_empty();
    }
    let cfg = load_client_cfg(dir);
    let (client_id, client_secret, url) = match acct.provider {
        CalProvider::Google => (cfg.google_client_id, cfg.google_client_secret, "https://oauth2.googleapis.com/token"),
        CalProvider::Microsoft => (
            cfg.ms_client_id,
            String::new(),
            "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        ),
        CalProvider::ICloud | CalProvider::Other => return false,
    };
    if client_id.is_empty() {
        return !acct.access_token.is_empty();
    }
    let mut form = format!(
        "grant_type=refresh_token&client_id={}&refresh_token={}",
        url_encode(&client_id),
        url_encode(&acct.refresh_token),
    );
    if acct.provider == CalProvider::Google && !client_secret.is_empty() {
        form.push_str(&format!("&client_secret={}", url_encode(&client_secret)));
    }
    if acct.provider == CalProvider::Microsoft {
        form.push_str(&format!("&scope={}", url_encode("offline_access User.Read Calendars.Read")));
    }
    let Some(resp) = winhttp_request(
        "POST",
        url,
        "Content-Type: application/x-www-form-urlencoded\r\nAccept: application/json\r\n",
        Some(form.as_bytes()),
    ) else {
        return !acct.access_token.is_empty();
    };
    let Some(new_access) = json_get_str(&resp, "access_token") else {
        return false;
    };
    acct.access_token = new_access;
    if let Some(rt) = json_get_str(&resp, "refresh_token") {
        if !rt.is_empty() {
            acct.refresh_token = rt;
        }
    }
    let expires_in = json_get_u64(&resp, "expires_in").unwrap_or(3600);
    acct.expires_at = now_unix().saturating_add(expires_in);
    keep_renewed(dir, acct);
    true
}

// ---------------------------------------------------------------- ISO-8601 Date/Time & API Event Parsers

/// The times are in the time zone of this PC already; summer time was taken into account by the one who wrote them.
const AS_WRITTEN: i32 = i32::MIN;

/// Parse ISO-8601 date-time (`2026-12-02T14:30:00Z`, `2026-12-02T14:30:00+08:00`, or
/// `2026-12-02T14:30:00.0000000` assuming UTC when `assume_utc == true`) into local `(CalDate, minutes)`.
fn parse_iso_datetime(s: &str, local_off_min: i32, assume_utc: bool) -> Option<(CalDate, u16)> {
    let s = s.trim();
    if s.len() < 16 {
        return None;
    }
    let y: i32 = s.get(0..4)?.parse().ok()?;
    let mo: u8 = s.get(5..7)?.parse().ok()?;
    let d: u8 = s.get(8..10)?.parse().ok()?;
    let hh: i32 = s.get(11..13)?.parse().ok()?;
    let mm: i32 = s.get(14..16)?.parse().ok()?;
    let tail = s.get(16..)?;

    let src_off_min: Option<i32> = if tail.ends_with('Z') || tail.ends_with('z') {
        Some(0)
    } else if let Some(idx) = tail.rfind(['+', '-']) {
        let sign = if tail.as_bytes()[idx] == b'-' { -1 } else { 1 };
        let tz = &tail[idx + 1..];
        let (th, tm) = if let Some((a, b)) = tz.split_once(':') {
            (a.parse::<i32>().ok()?, b.parse::<i32>().ok()?)
        } else if tz.len() >= 4 {
            (tz.get(0..2)?.parse::<i32>().ok()?, tz.get(2..4)?.parse::<i32>().ok()?)
        } else {
            (0, 0)
        };
        Some(sign * (th * 60 + tm))
    } else if assume_utc {
        Some(0)
    } else {
        None
    };

    let mut total_min = hh * 60 + mm;
    if let Some(src_off) = src_off_min.filter(|_| local_off_min != AS_WRITTEN) {
        total_min += local_off_min - src_off;
    }
    let mut day_shift = 0i64;
    while total_min < 0 {
        total_min += 1440;
        day_shift -= 1;
    }
    while total_min >= 1440 {
        total_min -= 1440;
        day_shift += 1;
    }
    let date = CalDate::new(y, mo, d).add_days(day_shift);
    Some((date, total_min as u16))
}

fn parse_iso_date(s: &str) -> Option<CalDate> {
    let s = s.trim();
    if s.len() < 10 {
        return None;
    }
    let y: i32 = s.get(0..4)?.parse().ok()?;
    let mo: u8 = s.get(5..7)?.parse().ok()?;
    let d: u8 = s.get(8..10)?.parse().ok()?;
    Some(CalDate::new(y, mo, d))
}

fn extract_meeting_url_from_text(s: &str) -> Option<String> {
    for tok in s.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')')) {
        let low = tok.to_ascii_lowercase();
        if low.starts_with("https://meet.google.com/")
            || low.starts_with("https://teams.microsoft.com/")
            || low.starts_with("https://teams.live.com/")
            || low.contains(".zoom.us/j/")
            || low.starts_with("https://zoom.us/j/")
            || low.contains(".webex.com/")
        {
            return Some(tok.trim_end_matches(['.', ',', ';']).to_string());
        }
    }
    None
}

/// An event over many days is shown on this many of them.
const LONGEST: usize = 62;

pub fn parse_google_events_json(body: &str, local_off_min: i32) -> Vec<CalEvent> {
    let mut out = Vec::new();
    for item in json_array_objects(body, "items") {
        if json_get_str(item, "status").as_deref() == Some("cancelled") {
            continue;
        }
        let uid = json_get_str(item, "id").unwrap_or_default();
        let title = json_get_str(item, "summary")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "(No title)".to_string());
        let location = json_get_str(item, "location").unwrap_or_default();
        let desc = json_get_str(item, "description").unwrap_or_default();
        let mut meeting_url = json_get_str(item, "hangoutLink").filter(|u| u.starts_with("https://"));
        if meeting_url.is_none() {
            if let Some(conf) = json_get_obj(item, "conferenceData") {
                for ep in json_array_objects(conf, "entryPoints") {
                    if let Some(uri) = json_get_str(ep, "uri") {
                        if uri.starts_with("https://") {
                            meeting_url = Some(uri);
                            break;
                        }
                    }
                }
            }
        }
        if meeting_url.is_none() {
            meeting_url = extract_meeting_url_from_text(&location).or_else(|| extract_meeting_url_from_text(&desc));
        }

        let Some(start_obj) = json_get_obj(item, "start") else {
            continue;
        };
        let end_obj = json_get_obj(item, "end");
        if let Some(sd) = json_get_str(start_obj, "date") {
            if let Some(first) = parse_iso_date(&sd) {
                // The end is the day after the last one.
                let end = end_obj.and_then(|e| json_get_str(e, "date")).and_then(|d| parse_iso_date(&d)).unwrap_or(first.add_days(1));
                let mut date = first;
                for part in 0..LONGEST {
                    out.push(CalEvent {
                        uid: format!("gcal:{uid}"),
                        title: title.clone(),
                        date,
                        start_min: 0,
                        end_min: 1440,
                        all_day: true,
                        part: part as u16,
                        location: location.clone(),
                        meeting_url: meeting_url.clone(),
                    });
                    date = date.add_days(1);
                    if date >= end {
                        break;
                    }
                }
            }
        } else if let Some(sdt) = json_get_str(start_obj, "dateTime") {
            if let Some((date, start_min)) = parse_iso_datetime(&sdt, local_off_min, false) {
                let end = end_obj.and_then(|eo| json_get_str(eo, "dateTime")).and_then(|edt| parse_iso_datetime(&edt, local_off_min, false));
                let (last, end_min) = end.unwrap_or((date, (start_min + 30).min(1440)));
                let (mut day, mut from) = (date, start_min);
                for part in 0..LONGEST {
                    out.push(CalEvent {
                        uid: format!("gcal:{uid}"),
                        title: title.clone(),
                        date: day,
                        start_min: from,
                        end_min: if last > day { 1440 } else { end_min.max(from) },
                        all_day: false,
                        part: part as u16,
                        location: location.clone(),
                        meeting_url: meeting_url.clone(),
                    });
                    (day, from) = (day.add_days(1), 0);
                    // One that ends at midnight is over then.
                    if day > last || (day == last && end_min == 0) {
                        break;
                    }
                }
            }
        }
    }
    out
}

pub fn parse_microsoft_events_json(body: &str, local_off_min: i32) -> Vec<CalEvent> {
    let mut out = Vec::new();
    for item in json_array_objects(body, "value") {
        let uid = json_get_str(item, "id").unwrap_or_default();
        let title = json_get_str(item, "subject")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "(No title)".to_string());
        let all_day = json_get_bool(item, "isAllDay").unwrap_or(false);
        let location = json_get_obj(item, "location")
            .and_then(|lo| json_get_str(lo, "displayName"))
            .unwrap_or_default();
        let preview = json_get_str(item, "bodyPreview").unwrap_or_default();
        let mut meeting_url = json_get_obj(item, "onlineMeeting")
            .and_then(|om| json_get_str(om, "joinUrl"))
            .filter(|u| u.starts_with("https://"))
            .or_else(|| json_get_str(item, "onlineMeetingUrl").filter(|u| u.starts_with("https://")));
        if meeting_url.is_none() {
            meeting_url = extract_meeting_url_from_text(&location).or_else(|| extract_meeting_url_from_text(&preview));
        }

        let Some(start_obj) = json_get_obj(item, "start") else {
            continue;
        };
        let Some(sdt) = json_get_str(start_obj, "dateTime") else {
            continue;
        };
        if all_day {
            if let Some(date) = parse_iso_date(&sdt) {
                out.push(CalEvent {
                    uid: format!("mscal:{uid}"),
                    title,
                    date,
                    start_min: 0,
                    end_min: 1440,
                    all_day: true,
                    part: 0,
                    location,
                    meeting_url,
                });
            }
            continue;
        }
        if let Some((date, start_min)) = parse_iso_datetime(&sdt, local_off_min, true) {
            let end_min = json_get_obj(item, "end")
                .and_then(|eo| json_get_str(eo, "dateTime"))
                .and_then(|edt| parse_iso_datetime(&edt, local_off_min, true))
                .map(|(ed, em)| if ed > date { 1440 } else { em.max(start_min) })
                .unwrap_or_else(|| (start_min + 30).min(1440));
            out.push(CalEvent {
                uid: format!("mscal:{uid}"),
                title,
                date,
                start_min,
                end_min,
                all_day: false,
                part: 0,
                location,
                meeting_url,
            });
        }
    }
    out
}

pub fn fetch_all_oauth_events(dir: &Path, win_a: CalDate, win_b: CalDate, local_off_min: i32) -> (Vec<CalEvent>, Vec<String>, bool) {
    let mut accounts = load_accounts(dir);
    let mut all = true;
    let zone = time_zone();
    let mut events = Vec::new();
    let mut labels = Vec::new();
    let tmin = format!("{:04}-{:02}-{:02}T00:00:00Z", win_a.year, win_a.month, win_a.day);
    let tmax = format!("{:04}-{:02}-{:02}T23:59:59Z", win_b.year, win_b.month, win_b.day);

    for acct in &mut accounts {
        labels.push(if acct.email.is_empty() {
            acct.provider.label().to_string()
        } else {
            acct.email.clone()
        });
        if !ensure_fresh_token(dir, acct) {
            all = false;
            continue;
        }
        match acct.provider {
            CalProvider::Google => {
                let url = format!(
                    "https://www.googleapis.com/calendar/v3/calendars/primary/events?singleEvents=true&orderBy=startTime&maxResults=2500&timeMin={}&timeMax={}{}",
                    url_encode(&tmin),
                    url_encode(&tmax),
                    zone.as_deref().map_or(String::new(), |z| format!("&timeZone={}", url_encode(z))),
                );
                let hdr = format!("Authorization: Bearer {}\r\nAccept: application/json\r\n", acct.access_token);
                match request("GET", &url, &hdr, None) {
                    Some((200, body)) => events.extend(parse_google_events_json(&body, if zone.is_some() { AS_WRITTEN } else { local_off_min })),
                    _ => all = false,
                }
            }
            CalProvider::Microsoft => {
                let url = format!(
                    "https://graph.microsoft.com/v1.0/me/calendarView?startDateTime={}&endDateTime={}&$top=120&$select=id,subject,start,end,isAllDay,location,onlineMeeting,onlineMeetingUrl,bodyPreview",
                    url_encode(&tmin),
                    url_encode(&tmax),
                );
                let hdr = format!(
                    "Authorization: Bearer {}\r\nAccept: application/json\r\nPrefer: outlook.timezone=\"UTC\"\r\n",
                    acct.access_token
                );
                match request("GET", &url, &hdr, None) {
                    Some((200, body)) => events.extend(parse_microsoft_events_json(&body, local_off_min)),
                    _ => all = false,
                }
            }
            CalProvider::ICloud | CalProvider::Other => {}
        }
    }
    (events, labels, all)
}

// ---------------------------------------------------------------- Making, changing and deleting events (Google)

/// The time zone of this PC the way calendars name it, for example "Asia/Jakarta".
fn time_zone() -> Option<String> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    type Ask = unsafe extern "C" fn(*mut u16, i32, *mut i32) -> i32;
    // SAFETY: icu.dll is a part of Windows since 10 1903; the function has this shape, and the buffer has the length given.
    unsafe {
        let h = LoadLibraryExW(w!("icu.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let f: Ask = std::mem::transmute(GetProcAddress(h, windows::core::s!("ucal_getDefaultTimeZone"))?);
        let (mut b, mut e) = ([0u16; 80], 0);
        let n = f(b.as_mut_ptr(), b.len() as i32, &mut e);
        let s = String::from_utf16(b.get(..usize::try_from(n).ok()?)?).ok()?;
        (e <= 0 && s.contains('/')).then_some(s)
    }
}

/// What was typed for an event.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub title: String,
    pub place: String,
    pub date: (i32, u8, u8),
    pub all_day: bool,
    pub start_min: u16,
    pub end_min: u16,
    /// Nothing, or "DAILY", "WEEKLY", "MONTHLY", "YEARLY".
    pub repeat: Option<&'static str>,
}

fn json_text(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            '\n' => o += "\\n",
            c if (c as u32) < 32 => o.push(' '),
            c => o.push(c),
        }
    }
    o + "\""
}

/// The event as Google wants it. `times` = the times are new, too; otherwise they stay as they are.
pub fn event_json(d: &Draft, zone: Option<&str>, times: bool) -> String {
    let mut o = format!("{{\"summary\":{},\"location\":{}", json_text(&d.title), json_text(&d.place));
    if times {
        let day = CalDate::new(d.date.0, d.date.1, d.date.2);
        let text = |d: CalDate| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
        if d.all_day {
            o += &format!(",\"start\":{{\"date\":\"{}\",\"dateTime\":null}},\"end\":{{\"date\":\"{}\",\"dateTime\":null}}", text(day), text(day.add_days(1)));
        } else {
            let zone = json_text(zone.unwrap_or("UTC"));
            // An end before the start is on the next day.
            let last = if d.end_min <= d.start_min { day.add_days(1) } else { day };
            let at = |d: CalDate, m: u16| {
                let (d, m) = if m >= 1440 { (d.add_days(1), m - 1440) } else { (d, m) };
                format!("{{\"dateTime\":\"{}T{:02}:{:02}:00\",\"date\":null,\"timeZone\":{zone}}}", text(d), m / 60, m % 60)
            };
            o += &format!(",\"start\":{},\"end\":{}", at(day, d.start_min), at(last, d.end_min));
        }
    }
    if let Some(r) = d.repeat {
        o += &format!(",\"recurrence\":[\"RRULE:FREQ={r}\"]");
    }
    o + "}"
}

fn google(dir: &Path, method: &str, id: &str, body: Option<&str>) -> Result<(), &'static str> {
    const NO_NET: &str = "Google could not be reached. Nothing was changed.";
    let mut accounts = load_accounts(dir);
    let a = accounts.iter_mut().find(|a| a.provider == CalProvider::Google).ok_or("Sign in with Google first")?;
    if !ensure_fresh_token(dir, a) {
        return Err("Google asks you to sign in again");
    }
    let head = format!("Authorization: Bearer {}\r\nContent-Type: application/json; charset=utf-8\r\nAccept: application/json\r\n", a.access_token);
    let slash = if id.is_empty() { "" } else { "/" };
    let url = format!("https://www.googleapis.com/calendar/v3/calendars/primary/events{slash}{}", url_encode(id));
    match request(method, &url, &head, body.map(str::as_bytes)).ok_or(NO_NET)?.0 {
        200..=299 => Ok(()),
        // Signed in when AetherRS could only read, or the right was taken back.
        401 | 403 => Err("AetherRS may not change this calendar. Sign in with Google again and allow it."),
        404 | 410 if method == "DELETE" => Ok(()),
        404 | 410 => Err("This event is not there any more"),
        _ => Err("Google did not accept this event"),
    }
}

/// A new event, or with the number of one, a change. In a series only this one changes.
pub fn save_event(dir: &Path, id: Option<&str>, d: &Draft, times: bool) -> Result<(), &'static str> {
    let zone = time_zone();
    if times && !d.all_day && zone.is_none() {
        return Err("The time zone of this PC is not known to Google");
    }
    google(dir, if id.is_some() { "PATCH" } else { "POST" }, id.unwrap_or(""), Some(&event_json(d, zone.as_deref(), times)))
}

/// The number of the whole series, when this event is one of many.
pub fn series_of(id: &str) -> Option<&str> {
    let (base, at) = id.rsplit_once('_')?;
    (at.len() >= 8 && at.as_bytes()[..8].iter().all(u8::is_ascii_digit)).then_some(base)
}

pub fn delete_event(dir: &Path, id: &str) -> Result<(), &'static str> {
    google(dir, "DELETE", id, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_written_the_way_google_reads_them() {
        let mut d = Draft { title: "Say \"hi\"".into(), date: (2026, 12, 31), start_min: 23 * 60, end_min: 30, repeat: Some("WEEKLY"), ..Default::default() };
        let j = event_json(&d, Some("Asia/Jakarta"), true);
        assert!(j.contains(r#""summary":"Say \"hi\"""#) && j.contains("2026-12-31T23:00:00") && j.contains("2027-01-01T00:30:00") && j.contains("RRULE:FREQ=WEEKLY"), "{j}");
        (d.all_day, d.repeat) = (true, None);
        assert!(event_json(&d, None, true).contains(r#""end":{"date":"2027-01-01""#));
        assert!(!event_json(&d, None, false).contains("start"));
        assert_eq!(series_of("abc123_20261224T100000Z"), Some("abc123"));
        assert_eq!(series_of("abc123"), None);
        assert!(time_zone().is_some_and(|z| z.contains('/')));
    }

    #[test]
    fn long_events_are_on_every_day() {
        let j = r#"{"items":[{"id":"a","summary":"Trip","start":{"date":"2026-12-30"},"end":{"date":"2027-01-02"}},
            {"id":"b","summary":"Night","start":{"dateTime":"2026-12-24T22:00:00+07:00"},"end":{"dateTime":"2026-12-25T02:00:00+07:00"}}]}"#;
        let e = parse_google_events_json(j, AS_WRITTEN);
        assert_eq!(e.iter().filter(|e| e.uid == "gcal:a").count(), 3);
        let n: Vec<_> = e.iter().filter(|e| e.uid == "gcal:b").map(|e| (e.date.day, e.start_min, e.end_min)).collect();
        assert_eq!(n, [(24, 1320, 1440), (25, 0, 120)]);
    }

    #[test]
    fn sha256_and_pkce_s256_vector() {
        // RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let digest = sha256(verifier.as_bytes());
        let challenge = base64url_encode(&digest);
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn dpapi_roundtrip_works() {
        let secret = b"google\tuser@example.com\taccess123\trefresh456\t1900000000\n";
        let enc = dpapi_protect(secret).expect("DPAPI protect");
        assert_ne!(enc, secret);
        let dec = dpapi_unprotect(&enc).expect("DPAPI unprotect");
        assert_eq!(dec, secret);
    }

    #[test]
    fn a_renewed_token_does_not_bring_a_signed_out_account_back() {
        let dir = std::env::temp_dir().join(format!("aether-cal-renew-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut a = OAuthAccount {
            provider: CalProvider::Google,
            email: "a@example.com".into(),
            access_token: "old".into(),
            refresh_token: "r".into(),
            expires_at: 1,
        };
        upsert_account(&dir, a.clone());
        a.access_token = "new".into();
        keep_renewed(&dir, &a);
        assert_eq!(load_accounts(&dir)[0].access_token, "new");
        remove_account(&dir, None);
        keep_renewed(&dir, &a);
        assert!(load_accounts(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn client_secret_uses_dpapi_and_migrates_plaintext() {
        let dir = std::env::temp_dir().join(format!("aether_cal_dpapi_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = OAuthClientCfg {
            google_client_id: "123.apps.googleusercontent.com".into(),
            google_client_secret: "GOCSPX-super-secret-value".into(),
            ms_client_id: "ms-client-id".into(),
        };
        save_client_cfg(&dir, &cfg);
        let on_disk = std::fs::read_to_string(oauth_config_path(&dir)).unwrap();
        assert!(!on_disk.contains("GOCSPX-super-secret-value"), "secret must not be stored plaintext");
        assert!(on_disk.contains("google_client_secret=dpapi:"), "secret must use dpapi: prefix");
        let loaded = load_client_cfg(&dir);
        assert_eq!(loaded.google_client_secret, "GOCSPX-super-secret-value");

        std::fs::write(
            oauth_config_path(&dir),
            "google_client_id=123\r\ngoogle_client_secret=GOCSPX-legacy-plain\r\nms_client_id=\r\n",
        )
        .unwrap();
        let migrated = load_client_cfg(&dir);
        assert_eq!(migrated.google_client_secret, "GOCSPX-legacy-plain");
        let after = std::fs::read_to_string(oauth_config_path(&dir)).unwrap();
        assert!(!after.contains("GOCSPX-legacy-plain"));
        assert!(after.contains("google_client_secret=dpapi:"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_google_calendar_json_events() {
        let json = r#"{
            "items": [
                {
                    "id": "evt1",
                    "summary": "Product Standup",
                    "hangoutLink": "https://meet.google.com/abc-defg-hij",
                    "start": { "dateTime": "2026-12-02T02:30:00Z" },
                    "end": { "dateTime": "2026-12-02T03:00:00Z" }
                },
                {
                    "id": "evt2",
                    "summary": "Release Day",
                    "start": { "date": "2026-12-03" },
                    "end": { "date": "2026-12-04" }
                }
            ]
        }"#;
        let evs = parse_google_events_json(json, 480); // UTC+8
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].title, "Product Standup");
        assert_eq!(evs[0].date, CalDate::new(2026, 12, 2));
        assert_eq!(evs[0].start_min, 10 * 60 + 30);
        assert_eq!(evs[0].end_min, 11 * 60);
        assert_eq!(evs[0].meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert!(evs[1].all_day);
        assert_eq!(evs[1].date, CalDate::new(2026, 12, 3));
    }

    #[test]
    fn parses_microsoft_graph_json_events() {
        let json = r#"{
            "value": [
                {
                    "id": "ms1",
                    "subject": "Architecture Sync",
                    "isAllDay": false,
                    "start": { "dateTime": "2026-12-02T06:00:00.0000000", "timeZone": "UTC" },
                    "end": { "dateTime": "2026-12-02T07:00:00.0000000", "timeZone": "UTC" },
                    "location": { "displayName": "Room A" },
                    "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/meetup-join/xyz" }
                }
            ]
        }"#;
        let evs = parse_microsoft_events_json(json, 480); // UTC+8
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].title, "Architecture Sync");
        assert_eq!(evs[0].start_min, 14 * 60);
        assert_eq!(evs[0].end_min, 15 * 60);
        assert_eq!(evs[0].location, "Room A");
        assert_eq!(
            evs[0].meeting_url.as_deref(),
            Some("https://teams.microsoft.com/l/meetup-join/xyz")
        );
    }
}
