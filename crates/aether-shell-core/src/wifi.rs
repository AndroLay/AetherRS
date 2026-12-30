//! Joining Wi-Fi networks from AetherRS Settings, including new ones with a password.
//!
//! Windows keeps a network as a small XML profile. For a new network this module writes one, connects, and removes it
//! again when the password was wrong, so a typing mistake leaves nothing behind. Networks of companies and schools
//! (a user name or a certificate) are left to Windows' own dialog.
//!
//! The password goes to Windows only. It is not logged or stored, and it is overwritten in memory after use.

use aether_core::few::SortFew;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;

use crate::sync::SyncCell;
use crate::wide::{from_wide, pcw, to_wide_z};
use windows::core::{BOOL, GUID, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

static DLL: SyncCell<Cell<HMODULE>> = SyncCell::new(Cell::new(HMODULE(std::ptr::null_mut())));
const NO: u32 = 50; // ERROR_NOT_SUPPORTED: a Windows without the Wi-Fi service

crate::w12_lazy!(DLL, "wlanapi.dll", "WlanOpenHandle", fn wl_open(ver: u32, r: *const c_void, got: *mut u32, h: *mut HANDLE) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanCloseHandle", fn wl_close(h: HANDLE, r: *const c_void) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanEnumInterfaces", fn wl_adapters(h: HANDLE, r: *const c_void, l: *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanGetAvailableNetworkList", fn wl_networks(h: HANDLE, g: *const GUID, f: u32, r: *const c_void, l: *mut *mut WLAN_AVAILABLE_NETWORK_LIST) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanRegisterNotification", fn wl_listen(h: HANDLE, src: u32, dup: BOOL, cb: WLAN_NOTIFICATION_CALLBACK, ctx: *const c_void, r: *const c_void, prev: *mut u32) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanConnect", fn wl_connect(h: HANDLE, g: *const GUID, p: *const WLAN_CONNECTION_PARAMETERS, r: *const c_void) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanScan", fn wl_scan(h: HANDLE, g: *const GUID, s: *const DOT11_SSID, raw: *const c_void, r: *const c_void) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanSetProfile", fn wl_set_profile(h: HANDLE, g: *const GUID, f: u32, xml: PCWSTR, sec: PCWSTR, over: BOOL, r: *const c_void, why: *mut u32) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanDeleteProfile", fn wl_del_profile(h: HANDLE, g: *const GUID, name: PCWSTR, r: *const c_void) -> u32, NO);
crate::w12_lazy!(DLL, "wlanapi.dll", "WlanDisconnect", fn wl_disconnect(h: HANDLE, g: *const GUID, r: *const c_void) -> u32, NO);
crate::w12_lazy_void!(DLL, "wlanapi.dll", "WlanFreeMemory", fn wl_free(p: *const c_void));

/// How a network is protected, as far as joining it matters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lock {
    Open,
    /// Encrypted without a password ("Enhanced Open").
    OpenEncrypted,
    /// One password for everybody: WPA2 or WPA3.
    Password { wpa3: bool },
    /// User name, certificate, or something old: Windows' own dialog knows how.
    Other,
}

/// From the numbers Windows reports (`DOT11_AUTH_ALGORITHM`).
pub fn lock_of(secured: bool, auth: i32) -> Lock {
    match auth {
        10 => Lock::OpenEncrypted,
        _ if !secured => Lock::Open,
        7 => Lock::Password { wpa3: false },
        9 => Lock::Password { wpa3: true },
        _ => Lock::Other,
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Net {
    /// Shown name.
    pub name: String,
    pub ssid: Vec<u8>,
    pub signal: u32,
    pub lock: Lock,
    /// Name of the saved profile; "" = new network.
    pub profile: String,
    pub connected: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Connected(String),
    WrongPassword(String),
    Failed(String),
}

#[derive(Default)]
struct Shared {
    nets: Vec<Net>,
    /// Why the list is empty.
    trouble: Option<&'static str>,
    outcome: Option<Outcome>,
    joining: Option<String>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { nets: Vec::new(), trouble: None, outcome: None, joining: None });
static BUSY: AtomicBool = AtomicBool::new(false);
static WND: AtomicIsize = AtomicIsize::new(0);
/// Posted to the window when the list or the outcome is new.
pub const WM_WIFI: u32 = WM_APP + 0x7A;

fn shared<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    f(&mut SHARED.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn networks() -> Vec<Net> {
    shared(|s| s.nets.clone())
}

pub fn trouble() -> Option<&'static str> {
    shared(|s| s.trouble)
}

pub fn joining() -> Option<String> {
    shared(|s| s.joining.clone())
}

/// The result of the last attempt, once.
pub fn take_outcome() -> Option<Outcome> {
    shared(|s| s.outcome.take())
}

fn tell() {
    let h = WND.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: a window that is gone makes the call fail.
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_WIFI, WPARAM(0), LPARAM(0)) };
    }
}

/// Networks are being looked for now.
pub fn looking() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Something short in the background, and the list again a moment later.
fn act(h: HWND, f: impl FnOnce(&Wlan) + Send + 'static) {
    WND.store(h.0 as isize, Ordering::SeqCst);
    let _ = std::thread::Builder::new().name("wifi-act".into()).spawn(move || {
        if let Ok(w) = open() {
            f(&w);
            std::thread::sleep(Duration::from_millis(700));
            if let Ok(v) = read(&w) {
                shared(|s| s.nets = v);
            }
        }
        tell();
    });
}

/// Leave the network in use. Windows does not join it again by itself until somebody asks for it.
pub fn leave(h: HWND) {
    // SAFETY: the handle is open for the call.
    act(h, |w| unsafe {
        wl_disconnect(w.h, &w.g, std::ptr::null());
    });
}

/// Windows forgets the network and its password.
pub fn forget(h: HWND, net: Net) {
    act(h, move |w| {
        let name = to_wide_z(&net.profile);
        // SAFETY: the name lives for the call.
        unsafe { wl_del_profile(w.h, &w.g, pcw(&name), std::ptr::null()) };
    });
}

/// 8 to 63 characters, or the 64 digits of the key itself.
pub fn password_fits(p: &str) -> bool {
    let n = p.len();
    (8..=63).contains(&n) && p.bytes().all(|b| (32..127).contains(&b)) || n == 64 && p.bytes().all(|b| b.is_ascii_hexdigit())
}

fn xml_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 32 => {}
            c => o.push(c),
        }
    }
    o
}

/// The profile Windows wants for a new network. `None` when the kind of protection is not ours to handle.
pub fn profile_xml(net: &Net, password: &str) -> Option<String> {
    let (auth, cipher, key) = match net.lock {
        Lock::Open => ("open", "none", false),
        Lock::OpenEncrypted => ("OWE", "AES", false),
        Lock::Password { wpa3: false } => ("WPA2PSK", "AES", true),
        Lock::Password { wpa3: true } => ("WPA3SAE", "AES", true),
        Lock::Other => return None,
    };
    let secret = if key {
        let kind = if password.len() == 64 { "networkKey" } else { "passPhrase" };
        format!("<sharedKey><keyType>{kind}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>", xml_text(password))
    } else {
        String::new()
    };
    let hex: String = net.ssid.iter().map(|b| format!("{b:02X}")).collect();
    let name = xml_text(&net.name);
    // The PC never joins an open network by itself: anybody can put one up with the same name.
    let mode = if net.lock == Lock::Open { "manual" } else { "auto" };
    Some(format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name>\
         <SSIDConfig><SSID><hex>{hex}</hex><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType>\
         <connectionMode>{mode}</connectionMode><MSM><security><authEncryption><authentication>{auth}</authentication>\
         <encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>{secret}</security></MSM></WLANProfile>"
    ))
}

/// Did it fail because of the password? A wrong one shows up as an exchange of keys that never succeeds.
pub fn is_password_reason(code: u32) -> bool {
    matches!(
        code,
        WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED
            | WLAN_REASON_CODE_MSMSEC_KEY_START_TIMEOUT
            | WLAN_REASON_CODE_MSMSEC_KEY_SUCCESS_TIMEOUT
            | WLAN_REASON_CODE_MSMSEC_PROFILE_KEY_LENGTH
            | WLAN_REASON_CODE_MSMSEC_PROFILE_PSK_LENGTH
            | WLAN_REASON_CODE_MSMSEC_PROFILE_PASSPHRASE_CHAR
            | WLAN_REASON_CODE_MSMSEC_PROFILE_KEYMATERIAL_CHAR
    )
}

struct Wlan {
    h: HANDLE,
    g: GUID,
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // SAFETY: opened in `open`; closing also ends the notifications, after a running callback has returned.
        unsafe { wl_close(self.h, std::ptr::null()) };
    }
}

fn open() -> Result<Wlan, &'static str> {
    let mut h = HANDLE::default();
    let mut v = 0u32;
    // SAFETY: out pointers live for the calls; the list is freed once.
    unsafe {
        if wl_open(2, std::ptr::null(), &mut v, &mut h) != 0 {
            return Err("Wi-Fi isn't available on this PC");
        }
        let mut w = Wlan { h, g: GUID::zeroed() };
        let mut l = std::ptr::null_mut();
        if wl_adapters(h, std::ptr::null(), &mut l) != 0 || l.is_null() {
            return Err("Wi-Fi isn't available on this PC");
        }
        let all = std::slice::from_raw_parts(std::ptr::addr_of!((*l).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>(), (*l).dwNumberOfItems as usize);
        let best = all.iter().find(|i| i.isState == wlan_interface_state_connected).or(all.first()).map(|i| i.InterfaceGuid);
        wl_free(l.cast());
        w.g = best.ok_or("No Wi-Fi adapter was found")?;
        Ok(w)
    }
}

fn read(w: &Wlan) -> Result<Vec<Net>, &'static str> {
    let mut l = std::ptr::null_mut();
    // SAFETY: the list is only read while it is alive, and freed once.
    unsafe {
        match wl_networks(w.h, &w.g, 0, std::ptr::null(), &mut l) {
            0 if !l.is_null() => {}
            5 => return Err("Windows only shows networks when location is allowed. See Privacy."),
            _ => return Err("Turn on Wi-Fi to see networks"),
        }
        let all = std::slice::from_raw_parts(std::ptr::addr_of!((*l).Network).cast::<WLAN_AVAILABLE_NETWORK>(), (*l).dwNumberOfItems as usize);
        let mut out: Vec<Net> = Vec::new();
        for a in all {
            let n = (a.dot11Ssid.uSSIDLength as usize).min(32);
            if n == 0 {
                continue; // a hidden network
            }
            let ssid = a.dot11Ssid.ucSSID[..n].to_vec();
            let net = Net {
                name: String::from_utf8_lossy(&ssid).into_owned(),
                signal: a.wlanSignalQuality,
                lock: lock_of(a.bSecurityEnabled.as_bool(), a.dot11DefaultAuthAlgorithm.0),
                profile: if a.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 { from_wide(&a.strProfileName) } else { String::new() },
                connected: a.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                ssid,
            };
            merge(&mut out, net);
        }
        wl_free(l.cast());
        out.sort_few_by_key(|n| (!n.connected, n.profile.is_empty(), std::cmp::Reverse(n.signal)));
        Ok(out)
    }
}

/// Windows lists a network once per profile and once more without one: one row for each name.
pub fn merge(all: &mut Vec<Net>, n: Net) {
    match all.iter_mut().find(|x| x.ssid == n.ssid) {
        Some(x) => {
            x.signal = x.signal.max(n.signal);
            x.connected |= n.connected;
            if x.profile.is_empty() {
                x.profile = n.profile;
            }
        }
        None => all.push(n),
    }
}

/// (what happened, reason code)
type Event = (u32, u32);

unsafe extern "system" fn on_event(d: *mut L2_NOTIFICATION_DATA, ctx: *mut c_void) {
    if d.is_null() || ctx.is_null() {
        return;
    }
    // SAFETY: ctx is the sender in `with_events`, alive until the handle is closed; the data has the type Windows
    // documents for these codes, and its size is checked.
    unsafe {
        let d = &*d;
        let reason = if d.dwDataSize as usize >= std::mem::size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>() && !d.pData.is_null() {
            (*d.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>()).wlanReasonCode
        } else {
            0
        };
        let _ = (*ctx.cast::<Sender<Event>>()).send((d.NotificationCode, reason));
    }
}

/// Look for networks in the background; the window gets `WM_WIFI` for the known ones and again after a fresh scan.
pub fn look(h: HWND) {
    WND.store(h.0 as isize, Ordering::SeqCst);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let work = || {
        let show = |r: Result<Vec<Net>, &'static str>| {
            shared(|s| match r {
                Ok(v) => (s.nets, s.trouble) = (v, None),
                Err(t) => (s.nets, s.trouble) = (Vec::new(), Some(t)),
            });
            tell();
        };
        match open() {
            Ok(w) => {
                show(read(&w));
                let (tx, rx) = channel::<Event>();
                // SAFETY: tx outlives the handle: `w` is dropped first (explicitly below).
                unsafe {
                    wl_listen(w.h, WLAN_NOTIFICATION_SOURCE_ACM.0, BOOL(1), Some(on_event), (&raw const tx).cast(), std::ptr::null(), std::ptr::null_mut());
                    if wl_scan(w.h, &w.g, std::ptr::null(), std::ptr::null(), std::ptr::null()) == 0 {
                        wait(&rx, Duration::from_secs(5), |e| e.0 == wlan_notification_acm_scan_complete.0 as u32 || e.0 == wlan_notification_acm_scan_fail.0 as u32);
                    }
                }
                show(read(&w));
                drop(w);
                drop(tx);
            }
            Err(t) => show(Err(t)),
        }
        BUSY.store(false, Ordering::SeqCst);
    };
    if std::thread::Builder::new().name("wifi-look".into()).spawn(work).is_err() {
        BUSY.store(false, Ordering::SeqCst);
    }
}

fn wait(rx: &std::sync::mpsc::Receiver<Event>, most: Duration, done: impl Fn(&Event) -> bool) -> Option<Event> {
    let end = std::time::Instant::now() + most;
    loop {
        let left = end.checked_duration_since(std::time::Instant::now())?;
        match rx.recv_timeout(left) {
            Ok(e) if done(&e) => return Some(e),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

/// Connect in the background; `WM_WIFI` says when `take_outcome` has the answer. `password` is only used for a new
/// network.
pub fn join(h: HWND, net: Net, password: String) {
    WND.store(h.0 as isize, Ordering::SeqCst);
    let busy = shared(|s| s.joining.replace(net.name.clone()).is_some());
    if busy {
        return;
    }
    let work = move || {
        let mut password = password;
        let r = connect(&net, &password);
        // SAFETY: zeros are valid UTF-8 and the length stays.
        unsafe { password.as_bytes_mut().fill(0) };
        std::hint::black_box(&password);
        let list = open().and_then(|w| read(&w));
        shared(|s| {
            s.outcome = Some(r);
            s.joining = None;
            if let Ok(v) = list {
                s.nets = v;
            }
        });
        tell();
    };
    if std::thread::Builder::new().name("wifi-join".into()).spawn(work).is_err() {
        shared(|s| s.joining = None);
    }
}

fn connect(net: &Net, password: &str) -> Outcome {
    let name = net.name.clone();
    let Ok(w) = open() else { return Outcome::Failed(name) };
    let fresh = net.profile.is_empty();
    let profile = if fresh { to_wide_z(&net.name) } else { to_wide_z(&net.profile) };
    let (tx, rx) = channel::<Event>();
    // SAFETY: every buffer lives for its call; tx outlives the handle (dropped last, below).
    let r = unsafe {
        if fresh {
            let Some(mut xml) = profile_xml(net, password).map(|x| to_wide_z(&x)) else { return Outcome::Failed(name) };
            let mut why = 0u32;
            // For all users, as Windows does; a PC that forbids it still allows a profile for this user.
            let mut e = 1;
            for flags in [0, WLAN_PROFILE_USER] {
                e = wl_set_profile(w.h, &w.g, flags, pcw(&xml), PCWSTR::null(), BOOL(0), std::ptr::null(), &mut why);
                if e != 5 {
                    break;
                }
            }
            xml.fill(0);
            std::hint::black_box(&xml);
            if e != 0 {
                return if is_password_reason(why) { Outcome::WrongPassword(name) } else { Outcome::Failed(name) };
            }
        }
        wl_listen(w.h, WLAN_NOTIFICATION_SOURCE_ACM.0, BOOL(1), Some(on_event), (&raw const tx).cast(), std::ptr::null(), std::ptr::null_mut());
        let p = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: pcw(&profile),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_infrastructure,
            dwFlags: 0,
        };
        if wl_connect(w.h, &w.g, &p, std::ptr::null()) != 0 {
            Outcome::Failed(name)
        } else {
            let end = wait(&rx, Duration::from_secs(25), |e| {
                e.0 == wlan_notification_acm_connection_complete.0 as u32 || e.0 == wlan_notification_acm_connection_attempt_fail.0 as u32
            });
            match end {
                Some((c, 0)) if c == wlan_notification_acm_connection_complete.0 as u32 => Outcome::Connected(name),
                Some((_, why)) if is_password_reason(why) => Outcome::WrongPassword(name),
                _ => Outcome::Failed(name),
            }
        }
    };
    if fresh && !matches!(r, Outcome::Connected(_)) {
        // SAFETY: the profile was made above, so nothing the user had is lost.
        unsafe { wl_del_profile(w.h, &w.g, pcw(&profile), std::ptr::null()) };
    }
    drop(w);
    drop(tx);
    r
}
