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

use aether_core::few::SortFew;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Devices::Display::{
    QueryDisplayConfig, SetDisplayConfig, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_TOPOLOGY_CLONE, DISPLAYCONFIG_TOPOLOGY_EXTEND, DISPLAYCONFIG_TOPOLOGY_EXTERNAL,
    DISPLAYCONFIG_TOPOLOGY_ID, DISPLAYCONFIG_TOPOLOGY_INTERNAL, QDC_DATABASE_CURRENT,
    SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL,
    SDC_TOPOLOGY_INTERNAL,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HLOCAL, HWND, LocalFree, LPARAM, SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsExW, CDS_UPDATEREGISTRY, DEVMODEW,
    DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_DISPLAYORIENTATION, DM_PELSWIDTH,
    DM_PELSHEIGHT, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_FLAGS,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Power::{
    PowerGetActiveScheme, PowerReadDCValueIndex, PowerSetActiveScheme, PowerWriteDCValueIndex,
};
use windows::Win32::UI::Accessibility::{
    HCF_HIGHCONTRASTON, HIGHCONTRASTW, SKF_STICKYKEYSON, STICKYKEYS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MessageBoxW, PostMessageW, SendMessageTimeoutW, SystemParametersInfoW,
    HWND_BROADCAST, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_TOPMOST, MB_YESNO,
    SMTO_ABORTIFHUNG, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETHIGHCONTRAST,
    SPI_GETSTICKYKEYS, SPI_SETHIGHCONTRAST, SPI_SETSTICKYKEYS, WM_CLOSE,
    WM_SETTINGCHANGE,
};
use crate::quick::secret::Secret;
use crate::wide::{pcw, to_wide_z};
use crate::reg;

const PWR_SUB_ES: GUID = GUID::from_u128(0xde830923_a562_41af_a086_e3a2c6bad2da);
const PWR_ES_THRESH: GUID = GUID::from_u128(0xe69653ca_cf7f_4f05_aa73_cb833fa90ad4);

static PANEL_REPAINT_HOOK: OnceLock<fn() -> bool> = OnceLock::new();
static DND_FLUSH_HOOK: OnceLock<fn()> = OnceLock::new();

/// Registered by `aethershell.exe` at startup so QS backend updates repaint the live Quick Settings panel.
/// Returns `true` when the Quick Settings panel HWND is currently open.
pub fn set_panel_repaint_hook(hook: fn() -> bool) {
    let _ = PANEL_REPAINT_HOOK.set(hook);
}

/// Registered by `aethershell.exe` at startup to flush Do Not Disturb notification digests when DND turns off.
pub fn set_dnd_flush_hook(hook: fn()) {
    let _ = DND_FLUSH_HOOK.set(hook);
}

fn saver_from_power_cfg() -> u32 {
    let mut sch: *mut GUID = std::ptr::null_mut();
    unsafe {
        if PowerGetActiveScheme(None, &mut sch) != ERROR_SUCCESS || sch.is_null() {
            return 20;
        }
        let mut val: u32 = 20;
        let _ = PowerReadDCValueIndex(None, Some(sch), Some(&PWR_SUB_ES), Some(&PWR_ES_THRESH), &mut val);
        let _ = LocalFree(Some(HLOCAL(sch.cast())));
        val
    }
}

fn saver_set_power_cfg(percent: u32) -> bool {
    let mut sch: *mut GUID = std::ptr::null_mut();
    unsafe {
        if PowerGetActiveScheme(None, &mut sch) != ERROR_SUCCESS || sch.is_null() {
            return false;
        }
        let ok = PowerWriteDCValueIndex(None, sch, Some(&PWR_SUB_ES), Some(&PWR_ES_THRESH), percent.min(100))
            == ERROR_SUCCESS.0
            && PowerSetActiveScheme(None, Some(sch)) == ERROR_SUCCESS;
        let _ = LocalFree(Some(HLOCAL(sch.cast())));
        ok
    }
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A window of another AetherRS program that shows the same devices. It gets `WM_WIFI` when something changed.
static BT_WATCH: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// `HWND::default()` = nobody any more.
pub fn bt_tell(h: HWND) {
    BT_WATCH.store(h.0 as isize, Ordering::SeqCst);
}

pub fn invalidate_panel() {
    let w = BT_WATCH.load(Ordering::SeqCst);
    if w != 0 {
        // SAFETY: a window that is gone makes the call fail.
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(w as *mut _)),
                crate::devices::wifi::WM_WIFI,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
    if let Some(hook) = PANEL_REPAINT_HOOK.get() {
        let _ = hook();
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

// Standard Bluetooth service UUIDs (Audio Sink, Handsfree, Headset, HID/Controllers, Serial Port)
const GUID_AUDIO_SINK: GUID = GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb);
const GUID_HANDSFREE: GUID = GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb);
const GUID_HEADSET: GUID = GUID::from_u128(0x00001108_0000_1000_8000_00805f9b34fb);
const GUID_HID: GUID = GUID::from_u128(0x00001124_0000_1000_8000_00805f9b34fb);
const GUID_SERIAL_PORT: GUID = GUID::from_u128(0x00001101_0000_1000_8000_00805f9b34fb);
const BT_IO_NO_INPUT_NO_OUTPUT: u32 = 3;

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

/// Dynamic lookup for `BluetoothAuthenticateDeviceEx` from `bthprops.cpl` (where Windows 10/11
/// actually exports it — `BluetoothAPIs.dll` does NOT export it, which previously caused Error 127!),
/// with a fallback probe to `BluetoothAPIs.dll`.
pub fn bt_auth_dll_available() -> bool {
    load_bt_authenticate_device_ex().is_some()
}

type BtAuthenticateDeviceExFn =
    unsafe extern "system" fn(HWND, *mut c_void, *mut BtDeviceInfo, *mut c_void, u32) -> u32;

fn load_bt_authenticate_device_ex() -> Option<BtAuthenticateDeviceExFn> {
    static FN_PTR: OnceLock<Option<BtAuthenticateDeviceExFn>> = OnceLock::new();
    *FN_PTR.get_or_init(|| {
        for dll in [w!("bthprops.cpl"), w!("BluetoothAPIs.dll")] {
            // SAFETY: LoadLibraryW + GetProcAddress on standard Windows system DLLs.
            if let Ok(h) = unsafe { windows::Win32::System::LibraryLoader::LoadLibraryW(dll) } {
                if let Some(p) = unsafe {
                    windows::Win32::System::LibraryLoader::GetProcAddress(
                        h,
                        windows::core::s!("BluetoothAuthenticateDeviceEx"),
                    )
                } {
                    return Some(unsafe {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, BtAuthenticateDeviceExFn>(p)
                    });
                }
            }
        }
        None
    })
}

unsafe fn bt_authenticate_device_ex(
    hwnd_parent_in: HWND,
    h_radio_in: *mut c_void,
    pbtdi_inout: *mut BtDeviceInfo,
    pbt_oob_data: *mut c_void,
    auth_requirement: u32,
) -> u32 {
    match load_bt_authenticate_device_ex() {
        Some(func) => func(hwnd_parent_in, h_radio_in, pbtdi_inout, pbt_oob_data, auth_requirement),
        None => 127, // ERROR_PROC_NOT_FOUND
    }
}

/// Human-readable message for common Windows Bluetooth pairing Win32 error codes.
pub fn bt_error_text(code: u32) -> String {
    match code {
        0 => "Paired".into(),
        5 => "Pairing denied — check Bluetooth permissions or put device in pairing mode".into(),
        87 => "Device rejected pairing parameters — put device in pairing mode and try again".into(),
        127 => "Windows Bluetooth pairing API (bthprops.cpl) could not be loaded".into(),
        1167 | 1168 => "Device not reachable — ensure it is powered on and in pairing mode".into(),
        1223 => "Pairing was canceled".into(),
        1244 => "Incorrect PIN/passkey or device refused authentication".into(),
        1460 => "Pairing timed out — device did not respond in time".into(),
        _ => format!("Pairing failed (code {code}) — put the device in pairing mode and try again"),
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
    /// Windows' name for a Low Energy device (qs_link.rs); empty for the others.
    pub le: String,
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
    reply: Option<Result<Secret, ()>>,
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

/// All devices: the connected ones first, then those paired before, then what was only found nearby.
pub fn bt_devices() -> Vec<BtDevice> {
    let mut out = bt_list_lock().lock().map(|g| g.clone()).unwrap_or_default();
    for d in crate::qs_link::le_devices() {
        // Many devices speak both ways and would be listed twice; what is known about them counts together.
        match out.iter_mut().find(|o| o.name.eq_ignore_ascii_case(&d.name)) {
            Some(o) if d.remembered && !o.remembered => *o = d,
            Some(o) => o.connected |= d.connected,
            None => out.push(d),
        }
    }
    out.sort_few_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.remembered.cmp(&a.remembered))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// True when the Quick Settings popup panel is currently open and able to display inline BT auth prompts.
fn qs_panel_is_open() -> bool {
    let w = BT_WATCH.load(Ordering::SeqCst);
    // When BT_WATCH is set, Settings (aethersettings.exe) owns the list, not Quick Settings inline prompt.
    w == 0 && PANEL_REPAINT_HOOK.get().is_some_and(|hook| hook())
}

/// Ask in the Quick Settings panel (or via a native Win32 dialog when pairing from Settings)
/// and wait for the answer; `None` = canceled or timed out.
pub fn bt_ask(device: &str, kind: BtAuthKind, code: Option<String>) -> Option<Secret> {
    if !qs_panel_is_open() {
        let owner = HWND(BT_WATCH.load(Ordering::SeqCst) as *mut c_void);
        return match kind {
            BtAuthKind::NumericCompare => {
                let c = code.unwrap_or_default();
                let title = to_wide_z("Bluetooth Pairing");
                let body = to_wide_z(&format!(
                    "Confirm that the pairing code below matches what is shown on {device}:\n\n{c}\n\nClick Yes to pair."
                ));
                let res = unsafe {
                    MessageBoxW(
                        (!owner.0.is_null()).then_some(owner),
                        pcw(&body),
                        pcw(&title),
                        MB_YESNO | MB_ICONQUESTION | MB_TOPMOST,
                    )
                };
                (res == IDYES).then(Secret::default)
            }
            BtAuthKind::LegacyPin => crate::app_frame::prompt_text(
                owner,
                "Bluetooth Pairing",
                &format!("Enter PIN / password for {device} (common defaults: 0000 or 1234):"),
                "",
            )
            .map(Secret::from),
            BtAuthKind::PasskeyInput => crate::app_frame::prompt_text(
                owner,
                "Bluetooth Pairing",
                &format!("Enter the numeric passkey shown on {device}:"),
                "",
            )
            .map(Secret::from),
            BtAuthKind::PasskeyDisplay => Some(Secret::default()),
        };
    }
    let (lk, cv) = bt_auth_sync();
    let mut g = lk.lock().ok()?;
    g.reply = None;
    g.prompt = Some(BtAuthPrompt { device_name: device.into(), kind, code });
    invalidate_panel();
    let (mut g, _) = cv.wait_timeout_while(g, Duration::from_secs(60), |s| s.reply.is_none()).ok()?;
    g.prompt = None;
    g.reply.take().and_then(|r| r.ok())
}

/// Show the code that has to be typed on the device (e.g. Bluetooth keyboards).
pub fn bt_show_code(device: &str, code: Option<String>) {
    if let Some(ref c) = code {
        set_bt_status(format!("Type passkey {c} on {device}, then press Enter"));
    }
    if !qs_panel_is_open() {
        let dev = device.to_string();
        let c = code.unwrap_or_default();
        let owner_raw = BT_WATCH.load(Ordering::SeqCst);
        aether_core::background::aside("bt-passkey", move || {
            let owner = HWND(owner_raw as *mut c_void);
            let title = to_wide_z("Bluetooth Pairing Passkey");
            let body = to_wide_z(&format!("Type this passkey on {dev} and press Enter:\n\n{c}"));
            unsafe {
                let _ = MessageBoxW(
                    (!owner.0.is_null()).then_some(owner),
                    pcw(&body),
                    pcw(&title),
                    MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
                );
            }
        });
        return;
    }
    if let Ok(mut g) = bt_auth_sync().0.lock() {
        g.prompt = Some(BtAuthPrompt { device_name: device.into(), kind: BtAuthKind::PasskeyDisplay, code });
    }
    invalidate_panel();
}

pub fn bt_is_scanning() -> bool {
    BT_SCANNING.load(Ordering::Relaxed)
}

pub fn bt_status_text() -> String {
    bt_status_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn bt_auth_prompt() -> Option<BtAuthPrompt> {
    bt_auth_sync().0.lock().ok().and_then(|g| g.prompt.clone())
}

pub fn bt_submit_auth(pin_or_passkey: Secret) {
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
                    le: String::new(),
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
    out.sort_few_by(|a, b| {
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
    crate::qs_link::le_refresh();
}

/// Reads the paired devices and the VPN connections beside the caller; the panel is drawn again when they are known.
/// Windows can take a long time for both, most of all the first time.
pub fn refresh_aside() {
    static READING: AtomicBool = AtomicBool::new(false);
    if READING.swap(true, Ordering::SeqCst) {
        return;
    }
    let started = aether_core::background::aside("qs-read", || {
        vpn_refresh();
        invalidate_panel();
        bt_refresh_fast();
        READING.store(false, Ordering::SeqCst);
        invalidate_panel();
    });
    if !started {
        READING.store(false, Ordering::SeqCst);
    }
}

pub fn bt_start_scan() {
    if BT_SCANNING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_bt_status("");
    let started = aether_core::background::aside("qs-bt-scan", || {
        // Both kinds at the same time; Low Energy devices appear in the list as soon as they are heard.
        let le = std::thread::Builder::new().name("qs-le-scan".into()).spawn(|| crate::qs_link::le_search(Duration::from_secs(12)));
        let list = enum_bt_devices(true);
        if let Ok(mut g) = bt_list_lock().lock() {
            *g = list;
        }
        invalidate_panel();
        if let Ok(t) = le {
            let _ = t.join();
        }
        BT_SCANNING.store(false, Ordering::SeqCst);
        invalidate_panel();
    });
    if !started {
        BT_SCANNING.store(false, Ordering::SeqCst);
    }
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
            // "Just Works" SSP (controllers, headsets, mice, speakers with NoInputNoOutput):
            // auto-accept without blocking on a 6-digit dialog the device cannot display.
            let just_works = cp.io_capability == BT_IO_NO_INPUT_NO_OUTPUT
                || (cp.numeric_or_passkey == 0 && cp.auth_requirements == 0);
            let accepted = if just_works {
                true
            } else {
                let code = format!("{:06}", cp.numeric_or_passkey);
                bt_ask(&dev_name, BtAuthKind::NumericCompare, Some(code)).is_some()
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
            bt_show_code(&dev_name, Some(code));
            resp.data[0..4].copy_from_slice(&cp.numeric_or_passkey.to_le_bytes());
            resp.negative_response = 0;
        }
        BT_AUTH_PASSKEY => {
            let entered = bt_ask(&dev_name, BtAuthKind::PasskeyInput, None);
            if let Some(s) = entered.and_then(|v| v.trim().parse::<u32>().ok()) {
                resp.data[0..4].copy_from_slice(&s.to_le_bytes());
                resp.negative_response = 0;
            } else {
                resp.negative_response = 1;
            }
        }
        BT_AUTH_LEGACY => {
            let entered = bt_ask(&dev_name, BtAuthKind::LegacyPin, None);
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
    if !dev.le.is_empty() && dev.remembered {
        // Windows connects these by itself; there is no way to ask for it.
        return set_bt_status(if dev.connected { "It disconnects when it is switched off" } else { "It connects by itself when it is switched on" });
    }
    if BT_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let name = dev.name.clone();
    if !dev.le.is_empty() {
        set_bt_status(format!("Pairing with {name}..."));
        aether_core::background::aside("qs-le-pair", move || {
            let r = crate::qs_link::le_pair(&dev.le, &name);
            if let Ok(mut g) = bt_auth_sync().0.lock() {
                g.prompt = None;
            }
            BT_BUSY.store(false, Ordering::SeqCst);
            bt_refresh_fast();
            set_bt_status(r.map_or_else(|e| e, |()| format!("Paired with {name}")));
        });
        return;
    }
    if !dev.remembered {
        set_bt_status(format!("Pairing with {name}..."));
    } else if dev.connected {
        set_bt_status(format!("Disconnecting {name}..."));
    } else {
        set_bt_status(format!("Connecting to {name}..."));
    }

    aether_core::background::aside("qs-bt-act", move || {
        let mut info = make_bt_info(&dev);
        let msg = if !dev.remembered {
            // Stage 1: Modern WinRT pairing (best for Xbox/DualSense/DualShock/Switch controllers,
            // headsets, keyboards, phones, and PIN/password devices on Windows 10/11).
            let winrt_res = crate::qs_link::classic_pair_by_address(dev.address, &name);
            let mut paired = winrt_res.is_ok();
            let mut last_err = winrt_res.err().unwrap_or_default();

            // Stage 2: Classic Win32 `bthprops.cpl` `BluetoothAuthenticateDeviceEx` fallback
            // (handles Bluetooth 2.0/2.1 legacy PIN devices & inquiry-only devices not yet in PnP).
            if !paired && !last_err.contains("canceled") {
                let mut reg_handle: *mut c_void = std::ptr::null_mut();
                let reg_rc = unsafe {
                    BluetoothRegisterForAuthenticationEx(
                        &info,
                        &mut reg_handle,
                        bt_auth_callback,
                        std::ptr::null_mut(),
                    )
                };
                // Try MITMProtectionNotDefined (0xFF) first, then MITMProtectionNotRequired (0x00)
                // for game controllers / legacy peripherals that reject MITM flags.
                let mut auth_rc = unsafe {
                    bt_authenticate_device_ex(
                        HWND::default(),
                        std::ptr::null_mut(),
                        &mut info,
                        std::ptr::null_mut(),
                        0xFF,
                    )
                };
                if auth_rc != 0 && auth_rc != 1223 {
                    auth_rc = unsafe {
                        bt_authenticate_device_ex(
                            HWND::default(),
                            std::ptr::null_mut(),
                            &mut info,
                            std::ptr::null_mut(),
                            0x00,
                        )
                    };
                }
                if reg_rc == 0 && !reg_handle.is_null() {
                    unsafe {
                        BluetoothUnregisterAuthentication(reg_handle);
                    }
                }
                if auth_rc == 0 {
                    paired = true;
                } else {
                    last_err = bt_error_text(auth_rc);
                }
            }
            // Clear any leftover passkey display prompt
            if let Ok(mut g) = bt_auth_sync().0.lock() {
                g.prompt = None;
            }
            if paired {
                // Enable standard profiles so HID controllers, audio, and serial devices connect immediately
                for guid in [&GUID_HID, &GUID_AUDIO_SINK, &GUID_HANDSFREE, &GUID_HEADSET, &GUID_SERIAL_PORT] {
                    unsafe {
                        BluetoothSetServiceState(std::ptr::null_mut(), &info, guid, BT_SVC_ENABLE);
                    }
                }
                format!("Paired with {name}")
            } else {
                last_err
            }
        } else {
            let flags = if dev.connected { BT_SVC_DISABLE } else { BT_SVC_ENABLE };
            let mut any_ok = false;
            for guid in [&GUID_HID, &GUID_AUDIO_SINK, &GUID_HANDSFREE, &GUID_HEADSET, &GUID_SERIAL_PORT] {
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
    aether_core::background::aside("qs-bt-rm", move || {
        let rc = if dev.le.is_empty() { unsafe { BluetoothRemoveDevice(&dev.address) } } else { u32::from(!crate::qs_link::le_unpair(&dev.le)) };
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
    fn RasSetCredentialsW(phonebook: *const u16, entry: *const u16, cred: *const RasCredentialsW, clear: i32) -> u32;
    fn RasDeleteEntryW(phonebook: *const u16, entry: *const u16) -> u32;
}

#[repr(C)]
struct RasCredentialsW {
    dw_size: u32,
    dw_mask: u32,
    user: [u16; 257],
    password: [u16; 257],
    domain: [u16; 16],
}

/// Windows keeps the name and password with the connection, as when they are typed in its own Settings. They are not
/// given to `rasdial` on its command line, where every other program could read them.
fn vpn_credentials(book: &str, entry: &str, user: &str, password: &str) -> bool {
    let mut c = RasCredentialsW { dw_size: std::mem::size_of::<RasCredentialsW>() as u32, dw_mask: 1 | 2, user: [0; 257], password: [0; 257], domain: [0; 16] };
    c.user.iter_mut().take(256).zip(user.encode_utf16()).for_each(|(a, b)| *a = b);
    c.password.iter_mut().take(256).zip(password.encode_utf16()).for_each(|(a, b)| *a = b);
    let (b, e) = (to_wide_z(book), to_wide_z(entry));
    // SAFETY: the texts and the structure live for the call.
    let rc = unsafe { RasSetCredentialsW(if book.is_empty() { std::ptr::null() } else { b.as_ptr() }, e.as_ptr(), &c, 0) };
    // Nothing of the password stays behind in this process.
    c.password.fill(0);
    std::hint::black_box(&c);
    rc == 0
}

#[derive(Clone)]
pub struct VpnEntry {
    pub name: String,
    pub connected: bool,
    /// The file Windows keeps it in.
    book: String,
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

pub fn vpn_say(s: impl Into<String>) {
    if let Ok(mut g) = vpn_status_lock().lock() {
        *g = s.into();
    }
    invalidate_panel();
}

/// What a new connection needs. `kind` as Windows names them; `key` only for L2TP.
#[derive(Default)]
pub struct VpnNew {
    pub name: String,
    pub server: String,
    pub kind: &'static str,
    pub user: String,
    pub password: Secret,
    pub key: Secret,
}

/// Make a connection for this user. Windows' own command does it, so its Settings know the connection as well.
pub fn vpn_add(new: VpnNew) {
    if VPN_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    vpn_say(format!("Adding {}...", new.name));
    let started = aether_core::background::aside("qs-vpn-add", move || {
        // The texts go along as variables, so nothing in them can be taken for a command.
        const DO: &str = "$ErrorActionPreference='Stop'; $a=@{Name=$env:AE_NAME;ServerAddress=$env:AE_SERVER;TunnelType=$env:AE_KIND;RememberCredential=$true;Force=$true}; if($env:AE_KEY){$a.L2tpPsk=$env:AE_KEY}; try{Add-VpnConnection @a -WarningAction SilentlyContinue}catch{[Console]::Out.Write($_.Exception.Message);exit 1}";
        let out = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-Command", DO])
            .env("AE_NAME", &new.name)
            .env("AE_SERVER", &new.server)
            .env("AE_KIND", new.kind)
            .env("AE_KEY", if new.kind == "L2tp" { &*new.key } else { "" })
            .output();
        vpn_refresh();
        let said = match out {
            Ok(o) if o.status.success() => {
                let book = vpn_entries().into_iter().find(|v| v.name.eq_ignore_ascii_case(&new.name)).map(|v| v.book).unwrap_or_default();
                if new.user.is_empty() || vpn_credentials(&book, &new.name, &new.user, &new.password) {
                    format!("Added {}", new.name)
                } else {
                    "Added, but the user name and password could not be saved".into()
                }
            }
            Ok(o) => {
                let why = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().chars().take(90).collect::<String>();
                if why.is_empty() { "The connection could not be added".into() } else { why }
            }
            Err(_) => "The connection could not be added".into(),
        };
        VPN_BUSY.store(false, Ordering::SeqCst);
        vpn_say(said);
    });
    if !started {
        VPN_BUSY.store(false, Ordering::SeqCst);
    }
}

pub fn vpn_remove(v: &VpnEntry) {
    let (b, e) = (to_wide_z(&v.book), to_wide_z(&v.name));
    // SAFETY: both texts live for the call.
    let rc = unsafe { RasDeleteEntryW(if v.book.is_empty() { std::ptr::null() } else { b.as_ptr() }, e.as_ptr()) };
    vpn_refresh();
    vpn_say(match rc {
        0 => format!("Removed {}", v.name),
        5 => "This connection belongs to all users; only an administrator can remove it".into(),
        _ => format!("{} could not be removed", v.name),
    });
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
                    let n = e.sz_phonebook_path.iter().position(|&ch| ch == 0).unwrap_or(0);
                    entries.push(VpnEntry { name, connected, book: String::from_utf16_lossy(&e.sz_phonebook_path[..n]) });
                }
            }
        }
    }
    entries.sort_few_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    if let Ok(mut g) = vpn_list_lock().lock() {
        *g = entries;
    }
}

pub fn vpn_toggle(name: String, disconnect: bool, user: Option<String>, pass: Option<Secret>) {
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
    aether_core::background::aside("qs-vpn", move || {
        let book = vpn_entries().into_iter().find(|v| v.name == name).map(|v| v.book).unwrap_or_default();
        if let (false, Some(u), Some(p)) = (disconnect, &user, &pass) {
            if !u.is_empty() {
                vpn_credentials(&book, &name, u, p);
            }
        }
        // Connecting can take a minute; the password isn't needed for that any more.
        drop(pass);
        let mut cmd = Command::new("rasdial.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.arg(&name);
        if disconnect {
            cmd.arg("/DISCONNECT");
        } else if !book.is_empty() {
            cmd.arg(format!("/PHONEBOOK:{book}"));
        }
        let out = cmd.output();
        let ok = out.as_ref().is_ok_and(|o| o.status.success());
        // Windows' numbers for "wrong name or password" and "needs one".
        let code = out.ok().and_then(|o| o.status.code()).unwrap_or(0);
        vpn_refresh();
        VPN_BUSY.store(false, Ordering::SeqCst);
        if let Ok(mut g) = vpn_status_lock().lock() {
            *g = if disconnect {
                if ok { format!("Disconnected {name}") } else { format!("Failed to disconnect {name}") }
            } else if ok {
                format!("Connected to {name}")
            } else {
                match code {
                    691 | 703 => "Sign-in needed: use the key symbol beside the connection".to_string(),
                    800 | 809 | 868 => "The server can't be reached. Check its address".to_string(),
                    c => format!("Could not connect (error {c})"),
                }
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
    hz_set.sort_few();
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

fn send_win_key_chord(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
    };
    let mk = |k: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(k),
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                ..Default::default()
            },
        },
    };
    let seq = [mk(VK_LWIN.0, false), mk(vk, false), mk(vk, true), mk(VK_LWIN.0, true)];
    unsafe {
        let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
}

fn shell_open_exe(exe: &str) -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = crate::wide::to_wide_z(exe);
    // SAFETY: `ShellExecuteW` handles `uiAccess="true"` inbox accessibility binaries (Magnify.exe, Narrator.exe)
    // without failing with `ERROR_ELEVATION_REQUIRED (740)` as `CreateProcess` / `Command::new` does.
    let h = unsafe { ShellExecuteW(None, w!("open"), crate::wide::pcw(&wide), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    (h.0 as isize) > 32
}

pub fn acc_magnifier_on() -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    if is_process_running("magnify.exe") {
        return true;
    }
    unsafe { FindWindowW(w!("MagUIClass"), PCWSTR::null()).is_ok_and(|h| !h.0.is_null()) }
}

/// Start or stop Windows Magnifier and verify actual system state before reporting success.
pub fn acc_set_magnifier(on: bool) -> Result<(), &'static str> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
    if acc_magnifier_on() == on {
        return Ok(());
    }
    if on {
        let launched = shell_open_exe("magnify.exe");
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if acc_magnifier_on() {
                return Ok(());
            }
        }
        // Fallback: official Windows shortcut Win + Plus (`VK_OEM_PLUS = 0xBB`).
        send_win_key_chord(0xBB);
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if acc_magnifier_on() {
                return Ok(());
            }
        }
        return Err(if launched {
            "Magnifier did not start. Try again or open Windows Accessibility settings."
        } else {
            "Could not launch Windows Magnifier. Open Windows Accessibility settings to enable it."
        });
    } else {
        // Prefer graceful close on MagUIClass, then official Win + Esc shortcut, then taskkill fallback.
        if let Ok(hwnd) = unsafe { FindWindowW(w!("MagUIClass"), PCWSTR::null()) } {
            if !hwnd.0.is_null() {
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !acc_magnifier_on() {
                return Ok(());
            }
        }
        send_win_key_chord(0x1B); // Win + Esc closes Windows Magnifier cleanly without UAC
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !acc_magnifier_on() {
                return Ok(());
            }
        }
        kill_process_by_name("Magnify.exe");
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if !acc_magnifier_on() {
                return Ok(());
            }
        }
        Err("Could not close Windows Magnifier. Press Win+Esc or close it from its window.")
    }
}

pub fn acc_toggle_magnifier() {
    let _ = acc_set_magnifier(!acc_magnifier_on());
}

/// Send official Windows `Ctrl + Win + Enter` chord cleanly with hardware scan codes,
/// `KEYEVENTF_EXTENDEDKEY` on `VK_LWIN`, and a realistic keydown/keyup hold so Windows's
/// global Accessibility shortcut hook catches it reliably across the UIPI boundary.
fn send_ctrl_win_enter() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_LCONTROL,
        VK_LWIN, VK_RETURN,
    };
    let mk = |vk: VIRTUAL_KEY, ext: bool, up: bool| {
        let mut flags = windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(0);
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    };
    let down = [
        mk(VK_LCONTROL, false, false),
        mk(VK_LWIN, true, false),
        mk(VK_RETURN, false, false),
    ];
    let up = [
        mk(VK_RETURN, false, true),
        mk(VK_LWIN, true, true),
        mk(VK_LCONTROL, false, true),
    ];
    unsafe {
        let _ = SendInput(&down, std::mem::size_of::<INPUT>() as i32);
    }
    std::thread::sleep(std::time::Duration::from_millis(45));
    unsafe {
        let _ = SendInput(&up, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn acc_narrator_on() -> bool {
    is_process_running("narrator.exe")
}

pub fn acc_set_narrator(on: bool) -> Result<(), &'static str> {
    if acc_narrator_on() == on {
        return Ok(());
    }
    if on {
        let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "RunningState", 1);
        let _ = shell_open_exe("narrator.exe");
        for _ in 0..24 {
            std::thread::sleep(std::time::Duration::from_millis(35));
            if acc_narrator_on() {
                return Ok(());
            }
        }
        Err("Could not start Windows Narrator. Try again or open Windows Accessibility settings.")
    } else {
        // 1. Mark RunningState=0 and ensure the official shortcut toggle is enabled so Ctrl+Win+Enter works.
        let prev_hotkey = reg::get_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled");
        if prev_hotkey == Some(0) {
            let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 1);
        }
        let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "RunningState", 0);

        // 2. Official Windows Ctrl+Win+Enter exit chord (works across UIPI for uiAccess="true" Narrator.exe)
        send_ctrl_win_enter();
        for _ in 0..16 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            if !acc_narrator_on() {
                if let Some(0) = prev_hotkey {
                    let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 0);
                }
                return Ok(());
            }
        }
        // 3. Fallback: close known Narrator windows & non-elevated terminate
        for cls in ["NarratorQuickStart", "NarratorMainWindow", "NarratorHelperWindow", "ScreenReader"] {
            let w = crate::wide::to_wide_z(cls);
            if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(w.as_ptr()), PCWSTR::null()) } {
                if !hwnd.0.is_null() {
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
            }
        }
        kill_process_by_name("Narrator.exe");
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            if !acc_narrator_on() {
                if let Some(0) = prev_hotkey {
                    let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 0);
                }
                return Ok(());
            }
        }
        // 4. Final fallback: elevated taskkill via Windows UAC (handles uiAccess="true" when hotkey was ignored)
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::WaitForSingleObject;
        use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
        let verb = crate::wide::to_wide_z("runas");
        let exe = crate::wide::to_wide_z("taskkill.exe");
        let args = crate::wide::to_wide_z("/F /IM Narrator.exe");
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        if unsafe { ShellExecuteExW(&mut sei) }.is_ok() {
            if !sei.hProcess.is_invalid() {
                unsafe {
                    let _ = WaitForSingleObject(sei.hProcess, 3500);
                    let _ = CloseHandle(sei.hProcess);
                }
            }
        }
        if let Some(0) = prev_hotkey {
            let _ = reg::set_dword(r"Software\Microsoft\Narrator\NoRoam", "WinEnterLaunchEnabled", 0);
        }
        for _ in 0..8 {
            if !acc_narrator_on() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        Err("Could not stop Windows Narrator. Approve UAC or press Ctrl+Win+Enter.")
    }
}

pub fn acc_toggle_narrator() {
    let _ = acc_set_narrator(!acc_narrator_on());
}

pub fn acc_color_filter_on() -> bool {
    reg::get_dword(r"Software\Microsoft\ColorFiltering", "Active").unwrap_or(0) != 0
}

pub fn acc_set_color_filter(on: bool) -> Result<(), &'static str> {
    if acc_color_filter_on() == on {
        return Ok(());
    }
    let nv = u32::from(on);
    let _ = reg::set_dword(r"Software\Microsoft\ColorFiltering", "Active", nv);
    let _ = reg::set_dword(r"Software\Microsoft\ColorFiltering", "HotkeyEnabled", 1);
    let w = crate::wide::to_wide_z(r"Software\Microsoft\ColorFiltering");
    let mut res = 0usize;
    let _ = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            Some(&mut res),
        )
    };
    // Trigger AtBroker to refresh DWM color matrix if available
    let _ = shell_open_exe("atbroker.exe");
    if acc_color_filter_on() == on {
        Ok(())
    } else {
        Err("Could not change Color filters in Windows.")
    }
}

pub fn acc_toggle_color_filter() {
    let _ = acc_set_color_filter(!acc_color_filter_on());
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

pub fn acc_set_high_contrast(on: bool) -> Result<(), &'static str> {
    if acc_high_contrast_on() == on {
        return Ok(());
    }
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
        if on {
            hc.dwFlags |= HCF_HIGHCONTRASTON;
        } else {
            hc.dwFlags = windows::Win32::UI::Accessibility::HIGHCONTRASTW_FLAGS(hc.dwFlags.0 & !HCF_HIGHCONTRASTON.0);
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
    if acc_high_contrast_on() == on {
        Ok(())
    } else {
        Err("Could not change High contrast in Windows.")
    }
}

pub fn acc_toggle_high_contrast() {
    let _ = acc_set_high_contrast(!acc_high_contrast_on());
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

pub fn acc_set_sticky_keys(on: bool) -> Result<(), &'static str> {
    if acc_sticky_keys_on() == on {
        return Ok(());
    }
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
        if on {
            sk.dwFlags |= SKF_STICKYKEYSON;
        } else {
            sk.dwFlags = windows::Win32::UI::Accessibility::STICKYKEYS_FLAGS(sk.dwFlags.0 & !SKF_STICKYKEYSON.0);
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
    if acc_sticky_keys_on() == on {
        Ok(())
    } else {
        Err("Could not change Sticky keys in Windows.")
    }
}

pub fn acc_toggle_sticky_keys() {
    let _ = acc_set_sticky_keys(!acc_sticky_keys_on());
}

pub fn acc_mono_audio_on() -> bool {
    reg::get_dword(r"Software\Microsoft\Multimedia\Audio", "AccessibilityMonoMixState").unwrap_or(0) != 0
}

pub fn acc_set_mono_audio(on: bool) -> Result<(), &'static str> {
    if acc_mono_audio_on() == on {
        return Ok(());
    }
    let nv = u32::from(on);
    let _ = reg::set_dword(r"Software\Microsoft\Multimedia\Audio", "AccessibilityMonoMixState", nv);
    let mut res = 0usize;
    let _ = unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 150, Some(&mut res))
    };
    if acc_mono_audio_on() == on {
        Ok(())
    } else {
        Err("Could not change Mono audio in Windows.")
    }
}

pub fn acc_toggle_mono_audio() {
    let _ = acc_set_mono_audio(!acc_mono_audio_on());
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

/// Energy saver as in Windows: always while the PC runs on battery, or again only when the battery is low.
pub fn apply_battery_saver(on: bool) -> bool {
    saver_set_power_cfg(if on { 100 } else { 20 })
}

pub fn battery_saver_on() -> bool {
    saver_from_power_cfg() >= 100
}

pub fn dnd_is_on() -> bool {
    reg::get_dword(r"Software\AetherRS", "DoNotDisturb").unwrap_or(0) != 0
}

pub fn dnd_set(on: bool) {
    reg::set_dword(r"Software\AetherRS", "DoNotDisturb", u32::from(on));
    if !on {
        if let Some(hook) = DND_FLUSH_HOOK.get() {
            hook();
        }
    }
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

/// Made-up devices for the pictures (quick_settings/preview.rs).
#[cfg(debug_assertions)]
pub fn sample() {
    let d = |name: &str, connected, remembered, le: &str| BtDevice { address: 0, cod: 0, name: name.into(), connected, remembered, glyph: bt_glyph_for_class(0, name), le: le.into() };
    if let Ok(mut g) = bt_list_lock().lock() {
        *g = vec![d("Galaxy Buds2", true, true, ""), d("Office speaker", false, true, ""), d("MX Master 3S mouse", false, true, "x"), d("Pixel 9", false, false, ""), d("Heart rate watch", false, false, "y")];
    }
    if let Ok(mut g) = vpn_list_lock().lock() {
        *g = vec![VpnEntry { name: "Campus".into(), connected: true, book: String::new() }, VpnEntry { name: "Work".into(), connected: false, book: String::new() }];
    }
}
