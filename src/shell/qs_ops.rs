//! Native Win32/COM/FFI backend operations for Quick Settings & its in-place sub-panels:
//! - Bluetooth: instant list, async inquiry scan, connect/disconnect, unpair, and full
//!   in-place authentication (Legacy PIN, Passkey, Numeric Comparison, Passkey Notification)
//!   via `BluetoothAPIs.dll`.
//! - VPN: enumerate profiles & active connections via `rasapi32.dll`, async connect/disconnect
//!   (including username/password login via `rasdial.exe`).
//! - Project: native multi-display topology switcher via `SetDisplayConfig`.
//! - Display: active monitor resolution, refresh rate switcher, orientation switcher via GDI.
//! - Accessibility: real toggles for Magnifier, Narrator, Color Filters, High Contrast,
//!   Sticky Keys, and Mono Audio.
//! - Devices: live summary of Bluetooth, Audio, and installed Printers (`winspool.drv`).
//! - Mobile Hotspot, Battery Saver, Microphone endpoint mute, Live Captions, and Do Not Disturb.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::Display::{
    QueryDisplayConfig, SetDisplayConfig, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_TOPOLOGY_CLONE, DISPLAYCONFIG_TOPOLOGY_EXTEND, DISPLAYCONFIG_TOPOLOGY_EXTERNAL,
    DISPLAYCONFIG_TOPOLOGY_ID, DISPLAYCONFIG_TOPOLOGY_INTERNAL, QDC_DATABASE_CURRENT,
    SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL,
    SDC_TOPOLOGY_INTERNAL,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsExW, CDS_UPDATEREGISTRY, DEVMODEW,
    DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_DISPLAYORIENTATION, DM_PELSWIDTH,
    DM_PELSHEIGHT, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Accessibility::{
    HCF_HIGHCONTRASTON, HIGHCONTRASTW, SKF_STICKYKEYSON, STICKYKEYS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, SystemParametersInfoW, HWND_BROADCAST, SMTO_ABORTIFHUNG,
    SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETHIGHCONTRAST, SPI_GETSTICKYKEYS,
    SPI_SETHIGHCONTRAST, SPI_SETSTICKYKEYS, WM_SETTINGCHANGE,
};

use super::prelude::*;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn invalidate_panel() {
    let h = PAN.get();
    if !h.0.is_null() {
        w12_invalidate(h, None, false);
    }
}

// ============================================================================
// Bluetooth: Scan, Connect/Disconnect, Unpair, and Full Inline Auth/PIN/Passkey
// ============================================================================

#[repr(C)]
struct BtSearchParams {
    dw_size: u32,
    f_return_authenticated: i32,
    f_return_remembered: i32,
    f_return_unknown: i32,
    f_return_connected: i32,
    f_issue_inquiry: i32,
    c_timeout_multiplier: u8,
    _pad: [u8; 3],
    h_radio: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BtDeviceInfo {
    pub dw_size: u32,
    pub _pad0: u32,
    pub address: u64,
    pub ul_class_of_device: u32,
    pub f_connected: i32,
    pub f_remembered: i32,
    pub f_authenticated: i32,
    pub st_last_seen: SYSTEMTIME,
    pub st_last_used: SYSTEMTIME,
    pub sz_name: [u16; 248],
}

#[repr(C)]
struct BtAuthCallbackParams {
    device_info: BtDeviceInfo,
    auth_method: u32,
    io_capability: u32,
    auth_requirements: u32,
    numeric_or_passkey: u32,
}

#[repr(C)]
struct BtAuthResponse {
    bth_address_remote: u64,
    auth_method: u32,
    data: [u8; 32],
    negative_response: u8,
    _pad: [u8; 3],
}

const BT_AUTH_LEGACY: u32 = 1;
const BT_AUTH_OOB: u32 = 2;
const BT_AUTH_NUMERIC_COMP: u32 = 3;
const BT_AUTH_PASSKEY_NOTIF: u32 = 4;
const BT_AUTH_PASSKEY: u32 = 5;

const BT_SVC_DISABLE: u32 = 0x00;
const BT_SVC_ENABLE: u32 = 0x01;

// Standard Bluetooth service UUIDs (Audio Sink, Handsfree, HID)
const GUID_AUDIO_SINK: GUID = GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb);
const GUID_HANDSFREE: GUID = GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb);
const GUID_HEADSET: GUID = GUID::from_u128(0x00001108_0000_1000_8000_00805f9b34fb);
const GUID_HID: GUID = GUID::from_u128(0x00001124_0000_1000_8000_00805f9b34fb);

type BtAuthCallbackEx = unsafe extern "system" fn(*mut c_void, *mut BtAuthCallbackParams) -> i32;

#[link(name = "BluetoothAPIs")]
extern "system" {
    fn BluetoothFindFirstDevice(pbtsp: *const BtSearchParams, pbtdi: *mut BtDeviceInfo) -> *mut c_void;
    fn BluetoothFindNextDevice(hfind: *mut c_void, pbtdi: *mut BtDeviceInfo) -> i32;
    fn BluetoothFindDeviceClose(hfind: *mut c_void) -> i32;
    fn BluetoothRegisterForAuthenticationEx(
        pbtdi_in: *const BtDeviceInfo,
        ph_reg_handle_out: *mut *mut c_void,
        pfn_callback_in: BtAuthCallbackEx,
        pv_param: *mut c_void,
    ) -> u32;
    fn BluetoothUnregisterAuthentication(h_reg_handle: *mut c_void) -> i32;
    fn BluetoothSendAuthenticationResponseEx(
        h_radio_in: *mut c_void,
        pauth_response: *const BtAuthResponse,
    ) -> u32;
    fn BluetoothSetServiceState(
        h_radio: *mut c_void,
        pbtdi: *const BtDeviceInfo,
        p_guid_service: *const GUID,
        dw_service_flags: u32,
    ) -> u32;
    fn BluetoothRemoveDevice(p_address: *const u64) -> u32;
}

/// Dynamic lookup for `BluetoothAuthenticateDeviceEx` from `BluetoothAPIs.dll`
/// (absent from MinGW-w64's static import lib, always present in Windows `BluetoothAPIs.dll`).
unsafe fn bt_authenticate_device_ex(
    hwnd_parent_in: HWND,
    h_radio_in: *mut c_void,
    pbtdi_inout: *mut BtDeviceInfo,
    pbt_oob_data: *mut c_void,
    auth_requirement: u32,
) -> u32 {
    type FnType = unsafe extern "system" fn(HWND, *mut c_void, *mut BtDeviceInfo, *mut c_void, u32) -> u32;
    static FN_PTR: OnceLock<Option<FnType>> = OnceLock::new();
    let f = *FN_PTR.get_or_init(|| {
        let h = windows::Win32::System::LibraryLoader::LoadLibraryW(w!("BluetoothAPIs.dll")).ok()?;
        let p = windows::Win32::System::LibraryLoader::GetProcAddress(h, windows::core::s!("BluetoothAuthenticateDeviceEx"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, FnType>(p))
    });
    match f {
        Some(func) => func(hwnd_parent_in, h_radio_in, pbtdi_inout, pbt_oob_data, auth_requirement),
        None => 127, // ERROR_PROC_NOT_FOUND
    }
}

#[derive(Clone)]
pub struct BtDevice {
    pub address: u64,
    pub cod: u32,
    pub name: String,
    pub connected: bool,
    pub remembered: bool,
    pub glyph: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtAuthKind {
    LegacyPin,
    PasskeyInput,
    NumericCompare,
    PasskeyDisplay,
}

#[derive(Clone)]
pub struct BtAuthPrompt {
    pub device_name: String,
    pub kind: BtAuthKind,
    pub code: Option<String>,
}

struct BtAuthSync {
    prompt: Option<BtAuthPrompt>,
    reply: Option<Result<String, ()>>,
}

static BT_AUTH_SYNC: OnceLock<(Mutex<BtAuthSync>, Condvar)> = OnceLock::new();
static BT_LIST: OnceLock<Mutex<Vec<BtDevice>>> = OnceLock::new();
static BT_STATUS: OnceLock<Mutex<String>> = OnceLock::new();
static BT_SCANNING: AtomicBool = AtomicBool::new(false);
static BT_BUSY: AtomicBool = AtomicBool::new(false);

fn bt_auth_sync() -> &'static (Mutex<BtAuthSync>, Condvar) {
    BT_AUTH_SYNC.get_or_init(|| {
        (
            Mutex::new(BtAuthSync { prompt: None, reply: None }),
            Condvar::new(),
        )
    })
}

fn bt_list_lock() -> &'static Mutex<Vec<BtDevice>> {
    BT_LIST.get_or_init(|| Mutex::new(Vec::new()))
}

fn bt_status_lock() -> &'static Mutex<String> {
    BT_STATUS.get_or_init(|| Mutex::new(String::new()))
}

pub fn bt_devices() -> Vec<BtDevice> {
    bt_list_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn bt_is_scanning() -> bool {
    BT_SCANNING.load(Ordering::Relaxed)
}

pub fn bt_is_busy() -> bool {
    BT_BUSY.load(Ordering::Relaxed)
}

pub fn bt_status_text() -> String {
    bt_status_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn bt_auth_prompt() -> Option<BtAuthPrompt> {
    bt_auth_sync().0.lock().ok().and_then(|g| g.prompt.clone())
}

pub fn bt_submit_auth(pin_or_passkey: String) {
    let (lk, cv) = bt_auth_sync();
    if let Ok(mut g) = lk.lock() {
        g.reply = Some(Ok(pin_or_passkey));
        g.prompt = None;
        cv.notify_all();
    }
    invalidate_panel();
}

pub fn bt_cancel_auth() {
    let (lk, cv) = bt_auth_sync();
    if let Ok(mut g) = lk.lock() {
        g.reply = Some(Err(()));
        g.prompt = None;
        cv.notify_all();
    }
    invalidate_panel();
}

fn set_bt_status(msg: impl Into<String>) {
    if let Ok(mut g) = bt_status_lock().lock() {
        *g = msg.into();
    }
    invalidate_panel();
}

pub fn bt_glyph_for_class(cod: u32, name: &str) -> u16 {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    let low = name.to_ascii_lowercase();
    if low.contains("buds")
        || low.contains("airpod")
        || low.contains("headphone")
        || low.contains("headset")
        || low.contains("earbud")
        || low.contains("speaker")
        || major == 4
    {
        return 0xE7F6;
    }
    if major == 2 || low.contains("phone") || low.contains("galaxy") || low.contains("iphone") || low.contains("pixel") {
        return 0xE8EA;
    }
    if major == 5 {
        if minor & 0x20 != 0 || low.contains("mouse") {
            return 0xE962;
        }
        if minor & 0x10 != 0 || low.contains("keyboard") {
            return 0xE765;
        }
        if low.contains("xbox") || low.contains("controller") || low.contains("dualsense") {
            return 0xE7FC;
        }
    }
    if major == 1 {
        return 0xE7F4;
    }
    0xE702
}

fn enum_bt_devices(issue_inquiry: bool) -> Vec<BtDevice> {
    let mut out = Vec::new();
    let params = BtSearchParams {
        dw_size: std::mem::size_of::<BtSearchParams>() as u32,
        f_return_authenticated: 1,
        f_return_remembered: 1,
        f_return_unknown: if issue_inquiry { 1 } else { 0 },
        f_return_connected: 1,
        f_issue_inquiry: if issue_inquiry { 1 } else { 0 },
        c_timeout_multiplier: if issue_inquiry { 3 } else { 1 },
        _pad: [0; 3],
        h_radio: std::ptr::null_mut(),
    };
    let mut info: BtDeviceInfo = unsafe { std::mem::zeroed() };
    info.dw_size = std::mem::size_of::<BtDeviceInfo>() as u32;
    let h = unsafe { BluetoothFindFirstDevice(&params, &mut info) };
    if !h.is_null() {
        for _ in 0..48 {
            let n = info.sz_name.iter().position(|&c| c == 0).unwrap_or(0);
            let mut name = String::from_utf16_lossy(&info.sz_name[..n]).trim().to_string();
            if name.is_empty() && issue_inquiry {
                let a = info.address.to_le_bytes();
                name = format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", a[5], a[4], a[3], a[2], a[1], a[0]);
            }
            if !name.is_empty() {
                let connected = info.f_connected != 0;
                let remembered = info.f_remembered != 0 || info.f_authenticated != 0;
                let glyph = bt_glyph_for_class(info.ul_class_of_device, &name);
                out.push(BtDevice {
                    address: info.address,
                    cod: info.ul_class_of_device,
                    name,
                    connected,
                    remembered,
                    glyph,
                });
            }
            if unsafe { BluetoothFindNextDevice(h, &mut info) } == 0 {
                break;
            }
        }
        unsafe {
            BluetoothFindDeviceClose(h);
        }
    }
    out.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.remembered.cmp(&a.remembered))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
}

pub fn bt_refresh_fast() {
    let list = enum_bt_devices(false);
    if let Ok(mut g) = bt_list_lock().lock() {
        *g = list;
    }
}

pub fn bt_start_scan() {
    if BT_SCANNING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_bt_status("Scanning for nearby devices...");
    let _ = std::thread::Builder::new().name("qs-bt-scan".into()).spawn(|| {
        let list = enum_bt_devices(true);
        let n = list.len();
        if let Ok(mut g) = bt_list_lock().lock() {
            *g = list;
        }
        BT_SCANNING.store(false, Ordering::SeqCst);
        set_bt_status(if n == 0 {
            "No Bluetooth devices found".to_string()
        } else {
            format!("Found {n} device{}", if n == 1 { "" } else { "s" })
        });
    });
}

fn make_bt_info(dev: &BtDevice) -> BtDeviceInfo {
    let mut info: BtDeviceInfo = unsafe { std::mem::zeroed() };
    info.dw_size = std::mem::size_of::<BtDeviceInfo>() as u32;
    info.address = dev.address;
    info.ul_class_of_device = dev.cod;
    info.f_connected = i32::from(dev.connected);
    info.f_remembered = i32::from(dev.remembered);
    info.f_authenticated = i32::from(dev.remembered);
    for (i, ch) in dev.name.encode_utf16().take(247).enumerate() {
        info.sz_name[i] = ch;
    }
    info
}

unsafe extern "system" fn bt_auth_callback(_param: *mut c_void, p: *mut BtAuthCallbackParams) -> i32 {
    if p.is_null() {
        return 0;
    }
    let cp = &*p;
    let n = cp.device_info.sz_name.iter().position(|&c| c == 0).unwrap_or(0);
    let dev_name = String::from_utf16_lossy(&cp.device_info.sz_name[..n]).trim().to_string();
    let dev_name = if dev_name.is_empty() { "Bluetooth device".to_string() } else { dev_name };

    let mut resp = BtAuthResponse {
        bth_address_remote: cp.device_info.address,
        auth_method: cp.auth_method,
        data: [0u8; 32],
        negative_response: 0,
        _pad: [0; 3],
    };

    match cp.auth_method {
        BT_AUTH_NUMERIC_COMP => {
            let code = format!("{:06}", cp.numeric_or_passkey);
            let (lk, cv) = bt_auth_sync();
            let accepted = if let Ok(mut g) = lk.lock() {
                g.reply = None;
                g.prompt = Some(BtAuthPrompt {
                    device_name: dev_name,
                    kind: BtAuthKind::NumericCompare,
                    code: Some(code),
                });
                invalidate_panel();
                let res = cv.wait_timeout_while(g, Duration::from_secs(60), |s| s.reply.is_none());
                match res {
                    Ok((mut guard, _)) => {
                        guard.prompt = None;
                        matches!(guard.reply.take(), Some(Ok(_)))
                    }
                    Err(_) => false,
                }
            } else {
                false
            };
            if accepted {
                resp.data[0..4].copy_from_slice(&cp.numeric_or_passkey.to_le_bytes());
                resp.negative_response = 0;
            } else {
                resp.negative_response = 1;
            }
        }
        BT_AUTH_PASSKEY_NOTIF => {
            let code = format!("{:06}", cp.numeric_or_passkey);
            let (lk, _cv) = bt_auth_sync();
            if let Ok(mut g) = lk.lock() {
                g.prompt = Some(BtAuthPrompt {
                    device_name: dev_name,
                    kind: BtAuthKind::PasskeyDisplay,
                    code: Some(code),
                });
            }
            invalidate_panel();
            resp.data[0..4].copy_from_slice(&cp.numeric_or_passkey.to_le_bytes());
            resp.negative_response = 0;
        }
        BT_AUTH_PASSKEY => {
            let (lk, cv) = bt_auth_sync();
            let entered = if let Ok(mut g) = lk.lock() {
                g.reply = None;
                g.prompt = Some(BtAuthPrompt {
                    device_name: dev_name,
                    kind: BtAuthKind::PasskeyInput,
                    code: None,
                });
                invalidate_panel();
                let res = cv.wait_timeout_while(g, Duration::from_secs(60), |s| s.reply.is_none());
                match res {
                    Ok((mut guard, _)) => {
                        guard.prompt = None;
                        guard.reply.take().and_then(|r| r.ok())
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            if let Some(s) = entered.and_then(|v| v.trim().parse::<u32>().ok()) {
                resp.data[0..4].copy_from_slice(&s.to_le_bytes());
                resp.negative_response = 0;
            } else {
                resp.negative_response = 1;
            }
        }
        BT_AUTH_LEGACY => {
            let (lk, cv) = bt_auth_sync();
            let entered = if let Ok(mut g) = lk.lock() {
                g.reply = None;
                g.prompt = Some(BtAuthPrompt {
                    device_name: dev_name,
                    kind: BtAuthKind::LegacyPin,
                    code: None,
                });
                invalidate_panel();
                let res = cv.wait_timeout_while(g, Duration::from_secs(60), |s| s.reply.is_none());
                match res {
                    Ok((mut guard, _)) => {
                        guard.prompt = None;
                        guard.reply.take().and_then(|r| r.ok())
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            if let Some(pin) = entered {
                let bytes = pin.as_bytes();
                let len = bytes.len().min(16);
                resp.data[..len].copy_from_slice(&bytes[..len]);
                resp.data[16] = len as u8;
                resp.negative_response = 0;
            } else {
                resp.negative_response = 1;
            }
        }
        BT_AUTH_OOB | _ => {
            resp.negative_response = 0;
        }
    }

    let _ = BluetoothSendAuthenticationResponseEx(std::ptr::null_mut(), &resp);
    1
}

pub fn bt_toggle_or_pair(dev: BtDevice) {
    if BT_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let name = dev.name.clone();
    if !dev.remembered {
        set_bt_status(format!("Pairing with {name}..."));
    } else if dev.connected {
        set_bt_status(format!("Disconnecting {name}..."));
    } else {
        set_bt_status(format!("Connecting to {name}..."));
    }

    let _ = std::thread::Builder::new().name("qs-bt-act".into()).spawn(move || {
        let mut info = make_bt_info(&dev);
        let msg = if !dev.remembered {
            // Pair with inline authentication callback (PIN / Passkey / Numeric Compare / Just Works)
            let mut reg_handle: *mut c_void = std::ptr::null_mut();
            let reg_rc = unsafe {
                BluetoothRegisterForAuthenticationEx(
                    &info,
                    &mut reg_handle,
                    bt_auth_callback,
                    std::ptr::null_mut(),
                )
            };
            // MITMProtectionNotDefined = 0xFF lets Windows negotiate the device's required auth method
            let auth_rc = unsafe {
                bt_authenticate_device_ex(
                    HWND::default(),
                    std::ptr::null_mut(),
                    &mut info,
                    std::ptr::null_mut(),
                    0xFF,
                )
            };
            if reg_rc == 0 && !reg_handle.is_null() {
                unsafe {
                    BluetoothUnregisterAuthentication(reg_handle);
                }
            }
            // Clear any leftover passkey display prompt
            if let Ok(mut g) = bt_auth_sync().0.lock() {
                g.prompt = None;
            }
            if auth_rc == 0 {
                // Enable standard profiles so audio/HID connects right after pairing
                for guid in [&GUID_AUDIO_SINK, &GUID_HANDSFREE, &GUID_HEADSET, &GUID_HID] {
                    unsafe {
                        BluetoothSetServiceState(std::ptr::null_mut(), &info, guid, BT_SVC_ENABLE);
                    }
                }
                format!("Paired with {name}")
            } else {
                format!("Pairing failed (code {auth_rc})")
            }
        } else {
            let flags = if dev.connected { BT_SVC_DISABLE } else { BT_SVC_ENABLE };
            let mut any_ok = false;
            for guid in [&GUID_AUDIO_SINK, &GUID_HANDSFREE, &GUID_HEADSET, &GUID_HID] {
                let rc = unsafe { BluetoothSetServiceState(std::ptr::null_mut(), &info, guid, flags) };
                if rc == 0 {
                    any_ok = true;
                }
            }
            if dev.connected {
                if any_ok {
                    format!("Disconnected {name}")
                } else {
                    format!("Disconnect requested for {name}")
                }
            } else if any_ok {
                format!("Connected to {name}")
            } else {
                format!("Could not connect to {name} — ensure it is powered on")
            }
        };

        std::thread::sleep(Duration::from_millis(350));
        bt_refresh_fast();
        BT_BUSY.store(false, Ordering::SeqCst);
        set_bt_status(msg);
    });
}

pub fn bt_unpair(dev: BtDevice) {
    if BT_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let name = dev.name.clone();
    set_bt_status(format!("Removing {name}..."));
    let _ = std::thread::Builder::new().name("qs-bt-rm".into()).spawn(move || {
        let rc = unsafe { BluetoothRemoveDevice(&dev.address) };
        std::thread::sleep(Duration::from_millis(250));
        bt_refresh_fast();
        BT_BUSY.store(false, Ordering::SeqCst);
        set_bt_status(if rc == 0 {
            format!("Removed {name}")
        } else {
            format!("Failed to remove {name} (code {rc})")
        });
    });
}

// ============================================================================
// VPN: RAS profile enumeration + async Connect / Disconnect (with login)
// ============================================================================

#[repr(C)]
struct RasEntryNameW {
    dw_size: u32,
    sz_entry_name: [u16; 257],
    dw_flags: u32,
    sz_phonebook_path: [u16; 261],
}

#[repr(C)]
struct RasConnW {
    dw_size: u32,
    hrasconn: *mut c_void,
    sz_entry_name: [u16; 257],
    sz_device_type: [u16; 17],
    sz_device_name: [u16; 129],
    sz_phonebook: [u16; 260],
    dw_sub_entry: u32,
    guid_entry: GUID,
    dw_flags: u32,
    luid: u64,
    guid_correlation_id: GUID,
}

#[link(name = "rasapi32")]
extern "system" {
    fn RasEnumEntriesW(
        reserved: *const u16,
        phonebook: *const u16,
        entries: *mut RasEntryNameW,
        cb: *mut u32,
        entries_count: *mut u32,
    ) -> u32;
    fn RasEnumConnectionsW(
        conns: *mut RasConnW,
        cb: *mut u32,
        conns_count: *mut u32,
    ) -> u32;
}

#[derive(Clone)]
pub struct VpnEntry {
    pub name: String,
    pub connected: bool,
}

static VPN_LIST: OnceLock<Mutex<Vec<VpnEntry>>> = OnceLock::new();
static VPN_STATUS: OnceLock<Mutex<String>> = OnceLock::new();
static VPN_BUSY: AtomicBool = AtomicBool::new(false);

fn vpn_list_lock() -> &'static Mutex<Vec<VpnEntry>> {
    VPN_LIST.get_or_init(|| Mutex::new(Vec::new()))
}

fn vpn_status_lock() -> &'static Mutex<String> {
    VPN_STATUS.get_or_init(|| Mutex::new(String::new()))
}

pub fn vpn_entries() -> Vec<VpnEntry> {
    vpn_list_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn vpn_status_text() -> String {
    vpn_status_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn vpn_is_any_connected() -> bool {
    vpn_entries().iter().any(|v| v.connected)
}

pub fn vpn_refresh() {
    let mut connected_names: Vec<String> = Vec::new();
    unsafe {
        let mut conns: [RasConnW; 16] = std::mem::zeroed();
        for c in &mut conns {
            c.dw_size = std::mem::size_of::<RasConnW>() as u32;
        }
        let mut cb = std::mem::size_of_val(&conns) as u32;
        let mut count: u32 = 0;
        if RasEnumConnectionsW(conns.as_mut_ptr(), &mut cb, &mut count) == 0 {
            for c in conns.iter().take((count as usize).min(16)) {
                let n = c.sz_entry_name.iter().position(|&ch| ch == 0).unwrap_or(0);
                let s = String::from_utf16_lossy(&c.sz_entry_name[..n]).trim().to_string();
                if !s.is_empty() {
                    connected_names.push(s);
                }
            }
        }
    }

    let mut entries = Vec::new();
    unsafe {
        let mut buf: [RasEntryNameW; 24] = std::mem::zeroed();
        for e in &mut buf {
            e.dw_size = std::mem::size_of::<RasEntryNameW>() as u32;
        }
        let mut cb = std::mem::size_of_val(&buf) as u32;
        let mut count: u32 = 0;
        if RasEnumEntriesW(std::ptr::null(), std::ptr::null(), buf.as_mut_ptr(), &mut cb, &mut count) == 0 {
            for e in buf.iter().take((count as usize).min(24)) {
                let n = e.sz_entry_name.iter().position(|&ch| ch == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&e.sz_entry_name[..n]).trim().to_string();
                if !name.is_empty() {
                    let connected = connected_names.iter().any(|c| c.eq_ignore_ascii_case(&name));
                    entries.push(VpnEntry { name, connected });
                }
            }
        }
    }
    entries.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    if let Ok(mut g) = vpn_list_lock().lock() {
        *g = entries;
    }
}

pub fn vpn_toggle(name: String, disconnect: bool, user: Option<String>, pass: Option<String>) {
    if VPN_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(mut g) = vpn_status_lock().lock() {
        *g = if disconnect {
            format!("Disconnecting {name}...")
        } else {
            format!("Connecting to {name}...")
        };
    }
    invalidate_panel();
    let _ = std::thread::Builder::new().name("qs-vpn".into()).spawn(move || {
        let mut cmd = Command::new("rasdial.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.arg(&name);
        if disconnect {
            cmd.arg("/DISCONNECT");
        } else if let (Some(u), Some(p)) = (user, pass) {
            if !u.is_empty() {
                cmd.arg(u);
                cmd.arg(p);
            }
        }
        let ok = cmd.output().map(|o| o.status.success()).unwrap_or(false);
        vpn_refresh();
        VPN_BUSY.store(false, Ordering::SeqCst);
        if let Ok(mut g) = vpn_status_lock().lock() {
            *g = if disconnect {
                if ok { format!("Disconnected {name}") } else { format!("Failed to disconnect {name}") }
            } else if ok {
                format!("Connected to {name}")
            } else {
                format!("Failed to connect — credentials may be required")
            };
        }
        invalidate_panel();
    });
}

// ============================================================================
// Project: Native Multi-Display Topology (PC only / Duplicate / Extend / Second)
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProjectMode {
    Internal = 0,
    Clone = 1,
    Extend = 2,
    External = 3,
}

pub fn project_current_mode() -> ProjectMode {
    let mut path_count: u32 = 0;
    let mut mode_count: u32 = 0;
    let rc = unsafe {
        windows::Win32::Devices::Display::GetDisplayConfigBufferSizes(
            QDC_DATABASE_CURRENT,
            &mut path_count,
            &mut mode_count,
        )
    };
    if rc != ERROR_SUCCESS || path_count == 0 {
        return ProjectMode::Internal;
    }
    let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = (0..path_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = (0..mode_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut topo = DISPLAYCONFIG_TOPOLOGY_ID::default();
    let rc = unsafe {
        QueryDisplayConfig(
            QDC_DATABASE_CURRENT,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            Some(&mut topo),
        )
    };
    if rc != ERROR_SUCCESS {
        return ProjectMode::Internal;
    }
    if topo == DISPLAYCONFIG_TOPOLOGY_CLONE {
        ProjectMode::Clone
    } else if topo == DISPLAYCONFIG_TOPOLOGY_EXTEND {
        ProjectMode::Extend
    } else if topo == DISPLAYCONFIG_TOPOLOGY_EXTERNAL {
        ProjectMode::External
    } else if topo == DISPLAYCONFIG_TOPOLOGY_INTERNAL {
        ProjectMode::Internal
    } else {
        ProjectMode::Internal
    }
}

pub fn project_apply(mode: ProjectMode) -> bool {
    let flag = match mode {
        ProjectMode::Internal => SDC_TOPOLOGY_INTERNAL,
        ProjectMode::Clone => SDC_TOPOLOGY_CLONE,
        ProjectMode::Extend => SDC_TOPOLOGY_EXTEND,
        ProjectMode::External => SDC_TOPOLOGY_EXTERNAL,
    };
    let rc = unsafe { SetDisplayConfig(None, None, SDC_APPLY | flag) };
    rc == 0
}

// ============================================================================
// Display: Resolution, Refresh Rate & Orientation Switcher
// ============================================================================

#[derive(Clone)]
pub struct DisplaySummary {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub orientation: u32, // 0=Landscape, 1=Portrait, 2=Landscape(flip), 3=Portrait(flip)
    pub avail_hz: Vec<u32>,
}

pub fn display_query() -> DisplaySummary {
    let mut cur: DEVMODEW = unsafe { std::mem::zeroed() };
    cur.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe {
        EnumDisplaySettingsExW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut cur, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            .as_bool()
    };
    if !ok {
        return DisplaySummary {
            width: 0,
            height: 0,
            hz: 60,
            orientation: 0,
            avail_hz: vec![60],
        };
    }
    let w = cur.dmPelsWidth;
    let h = cur.dmPelsHeight;
    let hz = cur.dmDisplayFrequency;
    let orientation = unsafe { cur.Anonymous1.Anonymous2.dmDisplayOrientation.0 };

    let mut hz_set: Vec<u32> = Vec::new();
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    for i in 0..512u32 {
        let got = unsafe {
            EnumDisplaySettingsExW(
                PCWSTR::null(),
                windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(i),
                &mut dm,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
            .as_bool()
        };
        if !got {
            break;
        }
        if dm.dmPelsWidth == w && dm.dmPelsHeight == h && dm.dmDisplayFrequency >= 30 {
            if !hz_set.contains(&dm.dmDisplayFrequency) {
                hz_set.push(dm.dmDisplayFrequency);
            }
        }
    }
    hz_set.sort_unstable();
    hz_set.reverse();
    if hz_set.is_empty() && hz > 0 {
        hz_set.push(hz);
    }
    DisplaySummary { width: w, height: h, hz, orientation, avail_hz: hz_set }
}

pub fn display_set_hz(new_hz: u32) -> bool {
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe {
        EnumDisplaySettingsExW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            .as_bool()
    };
    if !ok {
        return false;
    }
    dm.dmDisplayFrequency = new_hz;
    dm.dmFields = DM_DISPLAYFREQUENCY;
    unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(&dm), None, CDS_UPDATEREGISTRY, None) == DISP_CHANGE_SUCCESSFUL }
}

pub fn display_set_orientation(orient: u32) -> bool {
    let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe {
        EnumDisplaySettingsExW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm, ENUM_DISPLAY_SETTINGS_FLAGS(0))
            .as_bool()
    };
    if !ok {
        return false;
    }
    let cur_o = unsafe { dm.Anonymous1.Anonymous2.dmDisplayOrientation.0 };
    if (cur_o % 2) != (orient % 2) {
        std::mem::swap(&mut dm.dmPelsWidth, &mut dm.dmPelsHeight);
    }
    dm.Anonymous1.Anonymous2.dmDisplayOrientation =
        windows::Win32::Graphics::Gdi::DEVMODE_DISPLAY_ORIENTATION(orient);
    dm.dmFields = DM_DISPLAYORIENTATION | DM_PELSWIDTH | DM_PELSHEIGHT;
    unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(&dm), None, CDS_UPDATEREGISTRY, None) == DISP_CHANGE_SUCCESSFUL }
}

// ============================================================================
// Accessibility Toggles (Real Win32 / Registry / Process)
// ============================================================================

fn is_process_running(exe_lower: &str) -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = false;
    if unsafe { Process32FirstW(snap, &mut pe) }.is_ok() {
        loop {
            let n = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let s = String::from_utf16_lossy(&pe.szExeFile[..n]);
            if s.eq_ignore_ascii_case(exe_lower) {
                found = true;
                break;
            }
            if unsafe { Process32NextW(snap, &mut pe) }.is_err() {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snap) };
    found
}

fn kill_process_by_name(exe_name: &str) {
    let _ = Command::new("taskkill.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/IM", exe_name, "/F"])
        .spawn();
}

pub fn acc_magnifier_on() -> bool {
    is_process_running("magnify.exe")
}

pub fn acc_toggle_magnifier() {
    if acc_magnifier_on() {
        kill_process_by_name("Magnify.exe");
    } else {
        let _ = Command::new("Magnify.exe").spawn();
    }
}

pub fn acc_narrator_on() -> bool {
    is_process_running("narrator.exe")
}

pub fn acc_toggle_narrator() {
    if acc_narrator_on() {
        kill_process_by_name("Narrator.exe");
    } else {
        let _ = Command::new("Narrator.exe").spawn();
    }
}

pub fn acc_color_filter_on() -> bool {
    reg::get_dword(r"Software\Microsoft\ColorFiltering", "Active").unwrap_or(0) != 0
}

pub fn acc_toggle_color_filter() {
    let nv: u32 = if acc_color_filter_on() { 0 } else { 1 };
    reg::set_dword(r"Software\Microsoft\ColorFiltering", "Active", nv);
    let mut res = 0usize;
    let _ = unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 150, Some(&mut res))
    };
}

pub fn acc_high_contrast_on() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    ok && (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
}

pub fn acc_toggle_high_contrast() {
    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    if unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    } {
        if (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0 {
            hc.dwFlags = windows::Win32::UI::Accessibility::HIGHCONTRASTW_FLAGS(hc.dwFlags.0 & !HCF_HIGHCONTRASTON.0);
        } else {
            hc.dwFlags |= HCF_HIGHCONTRASTON;
        }
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETHIGHCONTRAST,
                hc.cbSize,
                Some(&mut hc as *mut _ as *mut c_void),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
    }
}

pub fn acc_sticky_keys_on() -> bool {
    let mut sk = STICKYKEYS {
        cbSize: std::mem::size_of::<STICKYKEYS>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            sk.cbSize,
            Some(&mut sk as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    ok && (sk.dwFlags & SKF_STICKYKEYSON).0 != 0
}

pub fn acc_toggle_sticky_keys() {
    let mut sk = STICKYKEYS {
        cbSize: std::mem::size_of::<STICKYKEYS>() as u32,
        ..Default::default()
    };
    if unsafe {
        SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            sk.cbSize,
            Some(&mut sk as *mut _ as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    } {
        if (sk.dwFlags & SKF_STICKYKEYSON).0 != 0 {
            sk.dwFlags = windows::Win32::UI::Accessibility::STICKYKEYS_FLAGS(sk.dwFlags.0 & !SKF_STICKYKEYSON.0);
        } else {
            sk.dwFlags |= SKF_STICKYKEYSON;
        }
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETSTICKYKEYS,
                sk.cbSize,
                Some(&mut sk as *mut _ as *mut c_void),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
    }
}

pub fn acc_mono_audio_on() -> bool {
    reg::get_dword(r"Software\Microsoft\Multimedia\Audio", "AccessibilityMonoMixState").unwrap_or(0) != 0
}

pub fn acc_toggle_mono_audio() {
    let nv: u32 = if acc_mono_audio_on() { 0 } else { 1 };
    reg::set_dword(r"Software\Microsoft\Multimedia\Audio", "AccessibilityMonoMixState", nv);
}

// ============================================================================
// Printers & Connected Devices (winspool.drv)
// ============================================================================

#[repr(C)]
struct PrinterInfo4W {
    p_printer_name: *const u16,
    p_server_name: *const u16,
    attributes: u32,
}

#[link(name = "winspool")]
extern "system" {
    fn EnumPrintersW(
        flags: u32,
        name: *const u16,
        level: u32,
        p_printer_enum: *mut u8,
        cb_buf: u32,
        pcb_needed: *mut u32,
        pc_returned: *mut u32,
    ) -> i32;
}

pub fn list_printers() -> Vec<String> {
    let flags = 0x0000_0002 | 0x0000_0004; // PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS
    let mut needed: u32 = 0;
    let mut returned: u32 = 0;
    unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, std::ptr::null_mut(), 0, &mut needed, &mut returned);
    }
    if needed == 0 || needed > 262_144 {
        return Vec::new();
    }
    let mut buf = vec![0u8; needed as usize];
    let ok = unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, buf.as_mut_ptr(), needed, &mut needed, &mut returned)
    };
    if ok == 0 || returned == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let ptr = buf.as_ptr() as *const PrinterInfo4W;
    for i in 0..(returned as usize).min(16) {
        let info = unsafe { &*ptr.add(i) };
        if !info.p_printer_name.is_null() {
            let mut len = 0usize;
            unsafe {
                while len < 128 && *info.p_printer_name.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(info.p_printer_name, len));
                if !s.is_empty() {
                    out.push(s);
                }
            }
        }
    }
    out
}

// ============================================================================
// Real Toggles: Live Captions, Mic Endpoint Mute, Battery Saver, Hotspot, DND
// ============================================================================

pub fn live_captions_on() -> bool {
    is_process_running("livecaptions.exe")
}

pub fn toggle_live_captions() -> bool {
    if live_captions_on() {
        kill_process_by_name("LiveCaptions.exe");
        false
    } else {
        let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let path = format!(r"{sys}\System32\LiveCaptions.exe");
        if std::path::Path::new(&path).exists() {
            let _ = Command::new(&path).spawn();
            true
        } else {
            false
        }
    }
}

/// Mute/unmute the real default microphone capture endpoint alongside privacy ConsentStore.
pub fn set_mic_endpoint_mute(muted: bool) {
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eCapture, eConsole) else {
            return;
        };
        let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return;
        };
        let _ = vol.SetMute(muted, std::ptr::null());
    }
}

/// Apply real Windows power scheme (Power Saver vs Balanced) asynchronously.
pub fn apply_battery_saver(on: bool) {
    let guid = if on {
        "a1841308-3541-4fab-bc81-f71556f20b4a" // Power Saver
    } else {
        "381b4222-f694-41f0-9685-ff5bb260df2e" // Balanced
    };
    let _ = std::thread::Builder::new().name("qs-pwr".into()).spawn(move || {
        let _ = Command::new("powercfg.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/setactive", guid])
            .output();
    });
}

static HOTSPOT_ON: AtomicBool = AtomicBool::new(false);

pub fn hotspot_is_on() -> bool {
    HOTSPOT_ON.load(Ordering::Relaxed)
}

pub fn hotspot_refresh_async() {
    let _ = std::thread::Builder::new().name("qs-hs-q".into()).spawn(|| {
        let script = r#"$p=[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]::GetInternetConnectionProfile();if($p){$m=[Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime]::CreateFromConnectionProfile($p);$m.TetheringOperationalState.ToString()}"#;
        if let Ok(out) = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout);
            HOTSPOT_ON.store(s.trim().eq_ignore_ascii_case("On"), Ordering::Relaxed);
            invalidate_panel();
        }
    });
}

pub fn hotspot_toggle_async(turn_on: bool) {
    HOTSPOT_ON.store(turn_on, Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("qs-hs-t".into()).spawn(move || {
        let op = if turn_on { "StartTetheringAsync()" } else { "StopTetheringAsync()" };
        let script = format!(
            r#"Add-Type -AssemblyName System.Runtime.WindowsRuntime;$p=[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]::GetInternetConnectionProfile();if($p){{$m=[Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager,Windows.Networking.NetworkOperators,ContentType=WindowsRuntime]::CreateFromConnectionProfile($p);$t=$m.{op};while($t.Status -eq 0){{Start-Sleep -Milliseconds 100}};$m.TetheringOperationalState.ToString()}}"#
        );
        if let Ok(out) = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout);
            if !s.trim().is_empty() {
                HOTSPOT_ON.store(s.trim().eq_ignore_ascii_case("On"), Ordering::Relaxed);
                invalidate_panel();
            }
        }
    });
}

pub fn dnd_is_on() -> bool {
    reg::get_dword(r"Software\AetherRS", "DoNotDisturb").unwrap_or(0) != 0
}

pub fn dnd_set(on: bool) {
    reg::set_dword(r"Software\AetherRS", "DoNotDisturb", u32::from(on));
}

pub fn nearby_level() -> u32 {
    reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\CDP", "NearShareChannelUserAuthzPolicy").unwrap_or(0)
}

pub fn nearby_set_level(level: u32) {
    reg::set_dword(
        r"Software\Microsoft\Windows\CurrentVersion\CDP",
        "NearShareChannelUserAuthzPolicy",
        level.min(2),
    );
}
