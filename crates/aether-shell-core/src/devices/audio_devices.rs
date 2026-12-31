//! Where sound comes out and where it is recorded: the devices, which one Windows uses (`IPolicyConfig`), and the level
//! of the microphone. Shared by Quick Settings, AetherRS Settings and the Volume Mixer.

use std::ffi::c_void;

use windows::core::{GUID, HRESULT, Interface, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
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

/// A device that is connected and switched on.
#[derive(Clone, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub glyph: u16,
    /// The one Windows uses.
    pub is_default: bool,
}

/// Speakers and headphones.
pub fn outputs() -> Vec<Device> {
    devices(eRender)
}

/// Microphones and other things to record from.
pub fn inputs() -> Vec<Device> {
    devices(eCapture)
}

fn devices(flow: EDataFlow) -> Vec<Device> {
    let mut out = Vec::new();
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let now = en
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .as_ref()
            .map(dev_id_str)
            .unwrap_or_default();
        let Ok(all) = en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        for d in (0..all.GetCount().unwrap_or(0).min(16)).filter_map(|i| all.Item(i).ok()) {
            let (id, name) = (dev_id_str(&d), dev_friendly_name(&d));
            let glyph = match audio_glyph_for_name(&name) {
                headset @ (0xE7F6 | 0xE702) => headset,
                _ if flow == eCapture => 0xE720,
                other => other,
            };
            let is_default = !id.is_empty() && id == now;
            out.push(Device { id, name, glyph, is_default });
        }
    }
    out
}

/// The microphone Windows uses.
fn microphone() -> Option<IAudioEndpointVolume> {
    // SAFETY: interfaces that end with their variables.
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        en.GetDefaultAudioEndpoint(eCapture, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()
    }
}

/// How loud the microphone records (0 to 1), and whether it is muted. None without a microphone.
pub fn mic_level() -> Option<(f32, bool)> {
    let v = microphone()?;
    // SAFETY: two questions to an interface that is there.
    unsafe { Some((v.GetMasterVolumeLevelScalar().ok()?, v.GetMute().ok()?.as_bool())) }
}

pub fn set_mic_level(level: f32) {
    if let Some(v) = microphone() {
        // SAFETY: no context is given, as Windows allows.
        let _ = unsafe { v.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null()) };
    }
}

pub fn mute_mic(muted: bool) {
    if let Some(v) = microphone() {
        // SAFETY: as above.
        let _ = unsafe { v.SetMute(muted, std::ptr::null()) };
    }
}

/// Makes this speaker or microphone the one Windows uses, also for calls.
pub fn set_default_audio_device(device_id: &str) -> bool {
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

fn dev_friendly_name(dev: &IMMDevice) -> String {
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

fn dev_id_str(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(p) = dev.GetId() else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn audio_glyph_for_name(name: &str) -> u16 {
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
