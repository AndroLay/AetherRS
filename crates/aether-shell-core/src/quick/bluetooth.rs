//! Bluetooth devices: the list, connecting, pairing and removing.

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, SYSTEMTIME};
use windows::core::{GUID, w};

use aether_core::few::SortFew;
use crate::quick::bt_ask::{
    bt_ask, bt_auth_sync, bt_glyph_for_class, bt_scanning, bt_show_code, BtAuthKind, BtDevice, set_bt_status,
};
use crate::quick::panel::invalidate_panel;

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
                    // SAFETY: the type is the documented one of this function.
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

static BT_LIST: OnceLock<Mutex<Vec<BtDevice>>> = OnceLock::new();
static BT_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) fn bt_list_lock() -> &'static Mutex<Vec<BtDevice>> {
    BT_LIST.get_or_init(|| Mutex::new(Vec::new()))
}

/// All devices: the connected ones first, then those paired before, then what was only found nearby.
pub fn bt_devices() -> Vec<BtDevice> {
    let mut out = bt_list_lock().lock().map(|g| g.clone()).unwrap_or_default();
    for d in crate::quick::bt_le::le_devices() {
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
    crate::quick::bt_le::le_refresh();
}

pub fn bt_start_scan() {
    if bt_scanning(true) {
        return;
    }
    set_bt_status("");
    let started = aether_core::background::aside("qs-bt-scan", || {
        // Both kinds at the same time; Low Energy devices appear in the list as soon as they are heard.
        let le = std::thread::Builder::new().name("qs-le-scan".into()).spawn(|| crate::quick::bt_le::le_search(Duration::from_secs(12)));
        let list = enum_bt_devices(true);
        if let Ok(mut g) = bt_list_lock().lock() {
            *g = list;
        }
        invalidate_panel();
        if let Ok(t) = le {
            let _ = t.join();
        }
        bt_scanning(false);
        invalidate_panel();
    });
    if !started {
        bt_scanning(false);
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
            let r = crate::quick::bt_le::le_pair(&dev.le, &name);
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
            let winrt_res = crate::quick::bt_le::classic_pair_by_address(dev.address, &name);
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
        let rc = if dev.le.is_empty() { unsafe { BluetoothRemoveDevice(&dev.address) } } else { u32::from(!crate::quick::bt_le::le_unpair(&dev.le)) };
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
