//! Core Audio output device enumeration and default-endpoint switching (`IPolicyConfig`)
//! shared between Quick Settings and AetherRS Settings.

use std::ffi::c_void;

use windows::core::{GUID, HRESULT, Interface, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Variant::VT_LPWSTR;

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(C)]
struct IPolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _unused: [*const c_void; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
}

/// Active audio render endpoints: `(device_id, friendly_name, icon_glyph, is_default)`.
pub fn outputs() -> Vec<(String, String, u16, bool)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let now = en
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .as_ref()
            .map(dev_id_str)
            .unwrap_or_default();
        let Ok(all) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        for d in (0..all.GetCount().unwrap_or(0).min(16)).filter_map(|i| all.Item(i).ok()) {
            let (id, name) = (dev_id_str(&d), dev_friendly_name(&d));
            let (glyph, on) = (audio_glyph_for_name(&name), !id.is_empty() && id == now);
            out.push((id, name, glyph, on));
        }
    }
    out
}

pub fn set_default_audio_output(device_id: &str) -> bool {
    // SAFETY: the interface has no public header; the order of its functions is the one of every Windows since 7.
    unsafe {
        let Ok(unk): windows::core::Result<windows::core::IUnknown> =
            CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)
        else {
            return false;
        };
        let mut ptr: *mut c_void = std::ptr::null_mut();
        if unk.query(&IID_POLICY_CONFIG, &mut ptr).is_err() || ptr.is_null() {
            return false;
        }
        let vtbl = &*(*(ptr as *const *const IPolicyConfigVtbl));
        let wid = crate::wide::to_wide_z(device_id);
        let r1 = (vtbl.set_default_endpoint)(ptr, PCWSTR(wid.as_ptr()), eConsole);
        let _ = (vtbl.set_default_endpoint)(ptr, PCWSTR(wid.as_ptr()), eMultimedia);
        let _ = (vtbl.set_default_endpoint)(ptr, PCWSTR(wid.as_ptr()), eCommunications);
        (vtbl.release)(ptr);
        r1.is_ok()
    }
}

pub fn dev_friendly_name(dev: &IMMDevice) -> String {
    let Ok(ps) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else {
        return "Audio device".into();
    };
    let mut out = String::new();
    if let Ok(mut v) = unsafe { ps.GetValue(&PKEY_Device_FriendlyName) } {
        // SAFETY: the type says that it is a wide text, and it is freed once, after reading.
        unsafe {
            let p = v.Anonymous.Anonymous.Anonymous.pwszVal.0;
            if v.Anonymous.Anonymous.vt.0 == VT_LPWSTR.0 && !p.is_null() {
                let mut len = 0usize;
                while len < 127 && *p.add(len) != 0 {
                    len += 1;
                }
                out = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            }
            let _ = PropVariantClear(&mut v);
        }
    }
    if out.is_empty() { "Audio device".into() } else { out }
}

pub fn dev_id_str(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(p) = dev.GetId() else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

pub fn audio_glyph_for_name(name: &str) -> u16 {
    let low = name.to_ascii_lowercase();
    if low.contains("headphone") || low.contains("headset") || low.contains("earbud") || low.contains("buds") || low.contains("airpod") {
        0xE7F6
    } else if low.contains("hdmi") || low.contains("display") || low.contains("monitor") || low.contains("nvidia") || low.contains("amd") {
        0xE7F4
    } else if low.contains("bluetooth") {
        0xE702
    } else {
        0xE7F5
    }
}
