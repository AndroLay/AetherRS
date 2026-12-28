//! In-place Quick Settings sub-panels styled to match the Ethernet & Wi-Fi flyout (`wifi_draw`):
//! - `SUB_BT`: Bluetooth (Scan, Connect/Disconnect, Unpair, and full inline PIN/Passkey/Confirm auth)
//! - `SUB_AUDIO`: Sound output switcher (`IPolicyConfig`) + Per-App Volume Mixer
//! - `SUB_VPN`: Windows RAS VPN switcher + inline username/password login prompt
//! - `SUB_PROJECT`: Native multi-display topology (`SetDisplayConfig`)
//! - `SUB_DISPLAY`: Monitor resolution, refresh rate & orientation switcher
//! - `SUB_NIGHT`: Native Night Light toggle + live Kelvin color temperature slider
//! - `SUB_ACCESS`: Real Accessibility toggles (Magnifier, Color filters, High contrast, Narrator, Sticky keys, Mono audio)
//! - `SUB_NEARBY`: Nearby sharing mode selector (Off / My devices only / Everyone nearby)
//! - `SUB_DEVICES`: Connected devices & installed printers overview
//!
//! Everything is done in the panel; Windows' own Settings are not opened. The one exception is connecting a wireless
//! display: Windows gives that list to nobody but itself.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::Instant;

use windows::core::{Interface, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1StrokeStyle, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, IAudioSessionControl2, IAudioSessionManager2,
    IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    ERole,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_ESCAPE, VK_RETURN, VK_TAB};
use windows_numerics::Vector2;

use super::prelude::*;
use super::qs_ops::{self, BtAuthKind, DisplaySummary, ProjectMode};
use crate::sync::SyncCell;

pub const SUB_NONE: i32 = 0;
pub const SUB_BT: i32 = 1;
pub const SUB_AUDIO: i32 = 2;
pub const SUB_VPN: i32 = 3;
pub const SUB_PROJECT: i32 = 4;
pub const SUB_DISPLAY: i32 = 5;
pub const SUB_NIGHT: i32 = 6;
pub const SUB_ACCESS: i32 = 7;
pub const SUB_NEARBY: i32 = 8;
pub const SUB_DEVICES: i32 = 9;
// The pages from here on are in qs_more.rs.
pub const SUB_DARK: i32 = 11;
pub const SUB_AIR: i32 = 12;
pub const SUB_HOTSPOT: i32 = 13;
pub const SUB_POWER: i32 = 14;
pub const SUB_PRIVACY: i32 = 15;

pub const SUB_ID_BACK: i32 = 700;
pub const SUB_ID_TOGGLE: i32 = 701;
pub const SUB_ID_SET: i32 = 702;
pub const SUB_ID_BT_SCAN: i32 = 703;
pub const SUB_ID_BT_AUTH_OK: i32 = 704;
pub const SUB_ID_BT_AUTH_CANCEL: i32 = 705;
pub const SUB_ID_NIGHT_SLIDER: i32 = 706;
pub const SUB_ID_CAST_CONNECT: i32 = 707;
pub const SUB_ID_VPN_LOGIN_OK: i32 = 708;
pub const SUB_ID_VPN_LOGIN_CANCEL: i32 = 709;

pub const SUB_ID_BT_BASE: i32 = 710; // 710..724 (15 devices)
pub const SUB_ID_BT_RM_BASE: i32 = 725; // 725..739 (unpair button)
pub const SUB_ID_AUD_DEV_BASE: i32 = 740; // 740..749
pub const SUB_ID_AUD_MUTE_BASE: i32 = 750; // 750..765
pub const SUB_ID_AUD_VOL_BASE: i32 = 770; // 770..785
pub const SUB_ID_VPN_BASE: i32 = 790; // 790..804
pub const SUB_ID_VPN_CRED_BASE: i32 = 805; // 805..819
pub const SUB_ID_PROJ_BASE: i32 = 820; // 820..823
pub const SUB_ID_DISP_HZ_BASE: i32 = 824; // 824..831
pub const SUB_ID_DISP_ORI_BASE: i32 = 832; // 832..835
pub const SUB_ID_ACC_BASE: i32 = 836; // 836..842
pub const SUB_ID_NEARBY_BASE: i32 = 843; // 843..845
pub const SUB_ID_VPN_USER_BOX: i32 = 846;
pub const SUB_ID_VPN_PASS_BOX: i32 = 847;

static ACTIVE_SUB: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(SUB_NONE));
static SUB_SCROLL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// How far the page can be scrolled; known once it was drawn.
static SUB_MOST: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static SUB_SCROLL_CUR: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static SUB_ANIM_T0: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));
static SUB_LAST_TICK: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));
const SUB_ANIM_MS: f32 = 175.0;
static APP_BAR_L: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static APP_BAR_R: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NIGHT_BAR_L: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NIGHT_BAR_R: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));

// Inline text input state (Bluetooth PIN/Passkey & VPN Username/Password)
static BT_PIN_BUF: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static VPN_CRED_TARGET: SyncCell<RefCell<Option<String>>> = SyncCell::new(RefCell::new(None));
static VPN_USER_BUF: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static VPN_PASS_BUF: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static VPN_FOCUS_PASS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

// Cached snapshots for sub-panels
#[derive(Clone)]
struct AudioOutDev {
    id: String,
    name: String,
    is_default: bool,
    glyph: u16,
}

#[derive(Clone)]
struct AppSession {
    pids: Vec<u32>,
    exe_path: String,
    name: String,
    vol: f32,
    muted: bool,
    is_system: bool,
    active: bool,
    peak: f32,
}

static AUD_DEVS: SyncCell<RefCell<Vec<AudioOutDev>>> = SyncCell::new(RefCell::new(Vec::new()));
static AUD_APPS: SyncCell<RefCell<Vec<AppSession>>> = SyncCell::new(RefCell::new(Vec::new()));
static DISP_INFO: SyncCell<RefCell<Option<DisplaySummary>>> = SyncCell::new(RefCell::new(None));
static PROJ_MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static PRINTERS: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

pub fn is_open() -> bool {
    ACTIVE_SUB.get() != SUB_NONE
}

pub fn close() {
    ACTIVE_SUB.set(SUB_NONE);
    SUB_SCROLL.set(0);
    SUB_SCROLL_CUR.set(0.0);
    SUB_ANIM_T0.set(None);
    SUB_LAST_TICK.set(None);
    BT_PIN_BUF.borrow_mut().clear();
    *VPN_CRED_TARGET.borrow_mut() = None;
    VPN_USER_BUF.borrow_mut().clear();
    VPN_PASS_BUF.borrow_mut().clear();
    qs_ops::bt_cancel_auth();
    super::qs_more::closed();
}

/// Back to the beginning of the page: what comes next stands there.
pub(super) fn qs_sub_top() {
    SUB_SCROLL.set(0);
    SUB_SCROLL_CUR.set(0.0);
}

pub fn open(sub: i32) {
    ACTIVE_SUB.set(sub);
    SUB_SCROLL.set(0);
    SUB_SCROLL_CUR.set(0.0);
    SUB_ANIM_T0.set(Some(Instant::now()));
    SUB_LAST_TICK.set(Some(Instant::now()));
    BT_PIN_BUF.borrow_mut().clear();
    *VPN_CRED_TARGET.borrow_mut() = None;
    super::qs_more::opened(sub);
    match sub {
        SUB_BT => {
            qs_ops::bt_refresh_fast();
            // Whoever opens this page looks for a device. But searching makes the sound of a connected headset stutter, so
            // then it waits for the button.
            if super::qs::RAD_BT.get() == 1 && !qs_ops::bt_devices().iter().any(|d| d.connected) {
                qs_ops::bt_start_scan();
            }
        }
        SUB_AUDIO => refresh_audio(),
        SUB_VPN => qs_ops::vpn_refresh(),
        SUB_PROJECT => PROJ_MODE.set(qs_ops::project_current_mode() as i32),
        SUB_DISPLAY => *DISP_INFO.borrow_mut() = Some(qs_ops::display_query()),
        SUB_DEVICES => {
            qs_ops::bt_refresh_fast();
            refresh_audio();
            *PRINTERS.borrow_mut() = qs_ops::list_printers();
        }
        _ => {}
    }
    super::panel::panel_sub_anim_kick();
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

/// The page alone, without asking Windows for anything.
#[cfg(debug_assertions)]
pub fn sample_open(sub: i32) {
    ACTIVE_SUB.set(sub);
    SUB_ANIM_T0.set(None);
    qs_sub_top();
    *DISP_INFO.borrow_mut() = Some(DisplaySummary { width: 1920, height: 1200, hz: 144, orientation: 0, avail_hz: vec![60, 90, 120, 144] });
}

/// Advances sub-panel slide-in & smooth scroll; returns true while animation is still active.
pub fn tick() -> bool {
    if !is_open() {
        return false;
    }
    let now = Instant::now();
    let dt = SUB_LAST_TICK
        .get()
        .map(|p| now.duration_since(p).as_secs_f32())
        .unwrap_or(0.008);
    SUB_LAST_TICK.set(Some(now));

    let mut active = false;
    let dur = aether_core::anim::scale_ms(SUB_ANIM_MS);
    if let Some(t0) = SUB_ANIM_T0.get() {
        if dur > 0.0 && now.duration_since(t0).as_secs_f32() * 1000.0 < dur {
            active = true;
        } else {
            SUB_ANIM_T0.set(None);
        }
    }
    let tgt = SUB_SCROLL.get() as f32;
    let cur = SUB_SCROLL_CUR.get();
    if (tgt - cur).abs() > 0.35 {
        SUB_SCROLL_CUR.set(aether_core::anim::exp_smooth(cur, tgt, 20.0, dt));
        active = true;
    } else if (tgt - cur).abs() > 0.0 {
        SUB_SCROLL_CUR.set(tgt);
    }
    active
}

pub fn is_sub_id(id: i32) -> bool {
    (700..=899).contains(&id)
}

pub fn is_drag_id(id: i32) -> bool {
    id == SUB_ID_NIGHT_SLIDER || (SUB_ID_AUD_VOL_BASE..SUB_ID_AUD_VOL_BASE + 16).contains(&id)
}

pub fn refresh_bt() {
    qs_ops::bt_refresh_fast();
}

/// Live label for the main Bluetooth Quick Settings tile.
pub fn bt_tile_label(bt_on: bool) -> String {
    if !bt_on {
        return "Bluetooth".into();
    }
    let devs = qs_ops::bt_devices();
    let conn: Vec<_> = devs.iter().filter(|d| d.connected).collect();
    match conn.len() {
        0 => "Not connected".into(),
        1 => conn[0].name.clone(),
        n => format!("{n} connected"),
    }
}

pub fn on_wheel(delta: i32) -> bool {
    if !is_open() {
        return false;
    }
    let step = (delta as f32 / WHEEL_DELTA as f32 * sf(48.0)).round() as i32;
    let ns = (SUB_SCROLL.get() - step).clamp(0, SUB_MOST.get());
    SUB_SCROLL.set(ns);
    SUB_LAST_TICK.set(Some(Instant::now()));
    super::panel::panel_sub_anim_kick();
    PAN_HOV.set(-1);
    true
}

/// Handle keyboard input for inline Bluetooth PIN/Passkey & VPN Login fields.
/// These boxes show their cursor at the end only, so keys that would move it are left out.
fn text_key(vk: u16) -> bool {
    !matches!(vk, 0x23..=0x27)
}

pub fn on_key(vk: u16) -> bool {
    if !is_open() {
        return false;
    }
    let sub = ACTIVE_SUB.get();
    if super::qs_more::on_key(sub, vk) {
        return true;
    }
    if sub == SUB_BT {
        if let Some(prompt) = qs_ops::bt_auth_prompt() {
            if vk == VK_ESCAPE.0 {
                BT_PIN_BUF.borrow_mut().clear();
                qs_ops::bt_cancel_auth();
                return true;
            }
            if vk == VK_RETURN.0 {
                let pin = BT_PIN_BUF.borrow().clone();
                BT_PIN_BUF.borrow_mut().clear();
                qs_ops::bt_submit_auth(pin);
                return true;
            }
            if matches!(prompt.kind, BtAuthKind::LegacyPin | BtAuthKind::PasskeyInput) && text_key(vk) {
                let mut b = BT_PIN_BUF.borrow_mut();
                if crate::text_edit::key_secret("bt-pin", &mut b, vk, 16) {
                    if prompt.kind == BtAuthKind::PasskeyInput {
                        b.retain(|c| c.is_ascii_digit());
                    }
                    return true;
                }
            }
        }
    } else if sub == SUB_VPN && VPN_CRED_TARGET.borrow().is_some() {
        if vk == VK_ESCAPE.0 {
            *VPN_CRED_TARGET.borrow_mut() = None;
            return true;
        }
        if vk == VK_TAB.0 {
            VPN_FOCUS_PASS.set(!VPN_FOCUS_PASS.get());
            return true;
        }
        if vk == VK_RETURN.0 {
            if let Some(target) = VPN_CRED_TARGET.borrow_mut().take() {
                let u = VPN_USER_BUF.borrow().clone();
                let p = VPN_PASS_BUF.borrow().clone();
                VPN_PASS_BUF.borrow_mut().clear();
                qs_ops::vpn_toggle(target, false, Some(u), Some(p));
            }
            return true;
        }
        if text_key(vk) {
            let used = if VPN_FOCUS_PASS.get() {
                crate::text_edit::key_secret("vpn-pass", &mut VPN_PASS_BUF.borrow_mut(), vk, 64)
            } else {
                crate::text_edit::key("vpn-user", &mut VPN_USER_BUF.borrow_mut(), vk, 64)
            };
            if used {
                return true;
            }
        }
    }
    if vk == VK_ESCAPE.0 {
        close();
        return true;
    }
    false
}

pub fn on_char(ch: u16) -> bool {
    if !is_open() || ch < 0x20 {
        return false;
    }
    let Some(c) = char::from_u32(ch as u32) else {
        return false;
    };
    if super::qs_more::on_char(ch) {
        return true;
    }
    let sub = ACTIVE_SUB.get();
    if sub == SUB_BT {
        if let Some(prompt) = qs_ops::bt_auth_prompt() {
            if matches!(prompt.kind, BtAuthKind::LegacyPin | BtAuthKind::PasskeyInput) {
                if prompt.kind == BtAuthKind::PasskeyInput && !c.is_ascii_digit() {
                    return true;
                }
                crate::text_edit::typed_secret("bt-pin", &mut BT_PIN_BUF.borrow_mut(), ch, 16);
                return true;
            }
        }
    } else if sub == SUB_VPN && VPN_CRED_TARGET.borrow().is_some() {
        if VPN_FOCUS_PASS.get() {
            crate::text_edit::typed_secret("vpn-pass", &mut VPN_PASS_BUF.borrow_mut(), ch, 64);
        } else {
            crate::text_edit::typed("vpn-user", &mut VPN_USER_BUF.borrow_mut(), ch, 64);
        }
        return true;
    }
    false
}

// ============================================================================
// Core Audio Output Device Switcher (IPolicyConfig) + Per-App Volume Mixer
// ============================================================================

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

/// Where sound can come out: id, name, picture, and whether it is used now. For a thread with COM.
pub fn outputs() -> Vec<(String, String, u16, bool)> {
    let mut out = Vec::new();
    // SAFETY: COM calls on this thread; every interface is released here.
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
        let now = en.GetDefaultAudioEndpoint(eRender, eConsole).ok().as_ref().map(dev_id_str).unwrap_or_default();
        let Ok(all) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
        for d in (0..all.GetCount().unwrap_or(0).min(16)).filter_map(|i| all.Item(i).ok()) {
            let (id, name) = (dev_id_str(&d), dev_friendly_name(&d));
            let (glyph, on) = (audio_glyph_for_name(&name), !id.is_empty() && id == now);
            out.push((id, name, glyph, on));
        }
    }
    out
}

pub fn set_default_audio_output(device_id: &str) -> bool {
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

fn exe_friendly_name(exe_path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let w = to_wide(exe_path);
    let mut handle = 0u32;
    let sz = unsafe { GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), Some(&mut handle)) };
    if sz == 0 || sz > 2 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; sz as usize];
    if unsafe { GetFileVersionInfoW(PCWSTR(w.as_ptr()), Some(0), sz, buf.as_mut_ptr().cast()) }.is_err() {
        return None;
    }
    let mut trans_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut trans_len = 0u32;
    let mut langs: Vec<(u16, u16)> = Vec::new();
    let q_trans = to_wide(r"\VarFileInfo\Translation");
    if unsafe { VerQueryValueW(buf.as_ptr().cast(), PCWSTR(q_trans.as_ptr()), &mut trans_ptr, &mut trans_len) }.as_bool()
        && !trans_ptr.is_null()
        && trans_len >= 4
    {
        let pair = unsafe { std::slice::from_raw_parts(trans_ptr as *const u16, 2) };
        langs.push((pair[0], pair[1]));
    }
    langs.push((0x0409, 0x04B0));
    langs.push((0x0409, 0x04E4));
    for (lang, cp) in langs {
        for field in ["FileDescription", "ProductName"] {
            let sub = to_wide(&format!(r"\StringFileInfo\{lang:04x}{cp:04x}\{field}"));
            let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if unsafe { VerQueryValueW(buf.as_ptr().cast(), PCWSTR(sub.as_ptr()), &mut ptr, &mut len) }.as_bool()
                && !ptr.is_null()
                && len > 1
            {
                let sl = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize) };
                let end = sl.iter().position(|&c| c == 0).unwrap_or(sl.len());
                let s = String::from_utf16_lossy(&sl[..end]).trim().to_string();
                if !s.is_empty()
                    && !s.eq_ignore_ascii_case("application")
                    && !s.contains("Operating System")
                {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn proc_info_for_pid(pid: u32, session_display: &str) -> (String, String) {
    if pid == 0 {
        return ("System Sounds".into(), String::new());
    }
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = windows::Win32::Foundation::CloseHandle(h);
            if ok && len > 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                if let Some(desc) = exe_friendly_name(&full) {
                    return (desc, full);
                }
                if let Some(stem) = std::path::Path::new(&full).file_stem().and_then(|s| s.to_str()) {
                    let clean = match stem.to_ascii_lowercase().as_str() {
                        "msedge" => "Microsoft Edge".into(),
                        "chrome" => "Google Chrome".into(),
                        "brave" => "Brave Browser".into(),
                        "firefox" => "Mozilla Firefox".into(),
                        "zen" => "Zen Browser".into(),
                        "spotify" => "Spotify".into(),
                        "discord" => "Discord".into(),
                        "vlc" => "VLC media player".into(),
                        "aethermedia" => "AetherRS Media Player".into(),
                        "powershell" | "pwsh" => "Windows PowerShell".into(),
                        _ => {
                            let mut chs = stem.chars();
                            if let Some(first) = chs.next() {
                                format!("{}{}", first.to_uppercase(), chs.as_str())
                            } else {
                                stem.to_string()
                            }
                        }
                    };
                    return (clean, full);
                }
            }
        }
    }
    let trimmed = session_display.trim();
    if !trimmed.is_empty() && !trimmed.starts_with('@') {
        (trimmed.to_string(), String::new())
    } else {
        (format!("Background App (PID {pid})"), String::new())
    }
}

pub fn refresh_audio() {
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Media::Audio::{AudioSessionStateActive, AudioSessionStateExpired};
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    let mut devs = Vec::new();
    let mut apps: Vec<AppSession> = Vec::new();
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let def_dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok();
        let def_id = def_dev.as_ref().map(dev_id_str).unwrap_or_default();

        if let Ok(coll) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = coll.GetCount().unwrap_or(0).min(12);
            for i in 0..count {
                if let Ok(d) = coll.Item(i) {
                    let id = dev_id_str(&d);
                    let name = dev_friendly_name(&d);
                    let glyph = audio_glyph_for_name(&name);
                    let is_default = !id.is_empty() && id == def_id;
                    devs.push(AudioOutDev { id, name, is_default, glyph });
                }
            }
        }

        if let Some(dd) = def_dev {
            if let Ok(mgr) = dd.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
                if let Ok(se) = mgr.GetSessionEnumerator() {
                    let count = se.GetCount().unwrap_or(0).min(32);
                    for i in 0..count {
                        let Ok(ctrl) = se.GetSession(i) else { continue };
                        let state = ctrl.GetState().ok();
                        if state == Some(AudioSessionStateExpired) {
                            continue;
                        }
                        let Ok(c2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                        let pid = c2.GetProcessId().unwrap_or(0);
                        // IMPORTANT: `IsSystemSoundsSession()` returns `S_OK` (0) for System Sounds and `S_FALSE` (1)
                        // for regular apps; `.is_ok()` is TRUE for BOTH! Always compare explicitly against `S_OK`.
                        let is_sys = c2.IsSystemSoundsSession() == S_OK || pid == 0;
                        let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                        let vol = sav.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                        let muted = sav.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        let peak = ctrl
                            .cast::<IAudioMeterInformation>()
                            .ok()
                            .and_then(|m| m.GetPeakValue().ok())
                            .unwrap_or(0.0);
                        let active = state == Some(AudioSessionStateActive) || peak > 0.005;

                        let disp_raw = c2
                            .GetDisplayName()
                            .ok()
                            .map(|p| {
                                let s = p.to_string().unwrap_or_default();
                                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                                s
                            })
                            .unwrap_or_default();
                        let (name, exe_path) = if is_sys {
                            ("System Sounds".into(), String::new())
                        } else {
                            proc_info_for_pid(pid, &disp_raw)
                        };

                        // Merge multiple audio sessions belonging to the same executable (e.g. multi-tab browser/game)
                        if let Some(existing) = apps.iter_mut().find(|a| {
                            if is_sys {
                                a.is_system
                            } else if !exe_path.is_empty() && !a.exe_path.is_empty() {
                                a.exe_path.eq_ignore_ascii_case(&exe_path)
                            } else {
                                !a.is_system && a.pids.contains(&pid)
                            }
                        }) {
                            if !existing.pids.contains(&pid) {
                                existing.pids.push(pid);
                            }
                            existing.active |= active;
                            existing.peak = existing.peak.max(peak);
                            if active {
                                existing.vol = vol;
                                existing.muted = muted;
                            }
                        } else {
                            apps.push(AppSession {
                                pids: vec![pid],
                                exe_path,
                                name,
                                vol,
                                muted,
                                is_system: is_sys,
                                active,
                                peak,
                            });
                        }
                    }
                }
            }
        }
    }
    // Sort: active real apps first, then idle real apps alphabetically, with System Sounds clearly separated at bottom.
    apps.sort_by(|a, b| {
        a.is_system
            .cmp(&b.is_system)
            .then_with(|| b.active.cmp(&a.active))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    *AUD_DEVS.borrow_mut() = devs;
    *AUD_APPS.borrow_mut() = apps;
}

fn set_app_session_volume(pids: &[u32], is_system: bool, vol: Option<f32>, toggle_mute: bool) {
    use windows::Win32::Foundation::S_OK;
    unsafe {
        let Ok(en): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(dd) = en.GetDefaultAudioEndpoint(eRender, eConsole) else { return };
        let Ok(mgr) = dd.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return };
        let Ok(se) = mgr.GetSessionEnumerator() else { return };
        let count = se.GetCount().unwrap_or(0).min(32);
        let mut target_mute: Option<bool> = None;
        for i in 0..count {
            if let Ok(ctrl) = se.GetSession(i) {
                if let Ok(c2) = ctrl.cast::<IAudioSessionControl2>() {
                    let pid = c2.GetProcessId().unwrap_or(u32::MAX);
                    let ses_sys = c2.IsSystemSoundsSession() == S_OK || pid == 0;
                    let matches = if is_system { ses_sys } else { !ses_sys && pids.contains(&pid) };
                    if matches {
                        if let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() {
                            if let Some(v) = vol {
                                let _ = sav.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null());
                                if v > 0.0 {
                                    let _ = sav.SetMute(false, std::ptr::null());
                                }
                            }
                            if toggle_mute {
                                let next = *target_mute.get_or_insert_with(|| !sav.GetMute().map(|b| b.as_bool()).unwrap_or(false));
                                let _ = sav.SetMute(next, std::ptr::null());
                            }
                        }
                    }
                }
            }
        }
    }
}

// ============================================================================
// Shared Ethernet & Wi-Fi (`wifi_draw`) Drawing Primitives
// ============================================================================

pub(super) fn draw_card(x0: f32, y0: f32, x1: f32, y1: f32, rad: f32, fill: D2D1_COLOR_F, stroke: D2D1_COLOR_F) {
    fill_rr(x0, y0, x1, y1, rad, fill, 1.0);
    set_color(stroke, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
            rect: rf(x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5),
            radiusX: rad,
            radiusY: rad,
        });
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>) };
    }
}

pub(super) fn draw_toggle(cx: f32, cy: f32, on: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let tw = sf(42.0);
    let th = sf(22.0);
    let x0 = cx - tw * 0.5;
    let y0 = cy - th * 0.5;
    pan_hit(x0 - sf(6.0), y0 - sf(6.0), x0 + tw + sf(6.0), y0 + th + sf(6.0), id);
    let fill = if on { pal.accent } else { pal.chip };
    fill_rr(x0, y0, x0 + tw, y0 + th, th * 0.5, fill, 1.0);
    if !on {
        set_color(pal.line, 1.0);
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT {
                rect: rf(x0 + 0.5, y0 + 0.5, x0 + tw - 0.5, y0 + th - 0.5),
                radiusX: th * 0.5,
                radiusY: th * 0.5,
            });
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    let kr = sf(7.0);
    let kx = if on { x0 + tw - th * 0.5 } else { x0 + th * 0.5 };
    let knob = if on {
        rgba(255, 255, 255, 0.96)
    } else if LIGHT.get() {
        rgba(96, 102, 124, 0.92)
    } else {
        rgba(220, 226, 248, 0.88)
    };
    fill_rr(kx - kr, cy - kr, kx + kr, cy + kr, kr, knob, 1.0);
}

fn draw_slider_track(l: f32, r: f32, cy: f32, frac: f32, dim: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let frac = frac.clamp(0.0, 1.0);
    let bh = sf(4.0);
    let kx = (l + frac * (r - l)).round();
    let fill = if dim { pal.sub2 } else { pal.accent };
    fill_rr(l, cy - bh * 0.5, r, cy + bh * 0.5, bh * 0.5, pal.track, 1.0);
    if kx - l > bh {
        fill_rr(l, cy - bh * 0.5, kx, cy + bh * 0.5, bh * 0.5, fill, 1.0);
    }
    let press = PAN_DOWN.get() == id;
    let hot = press || PAN_HOV.get() == id;
    let ko = sf(8.5);
    let ki = if press { sf(4.0) } else if hot { sf(5.5) } else { sf(4.5) };
    let disc = if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(66, 72, 110, 1.0) };
    fill_rr(kx - ko, cy - ko, kx + ko, cy + ko, ko, disc, 1.0);
    let ring = D2D1_ELLIPSE { point: Vector2 { X: kx, Y: cy }, radiusX: ko - 0.5, radiusY: ko - 0.5 };
    set_color(pal.line, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawEllipse(&ring, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    fill_rr(kx - ki, cy - ki, kx + ki, cy + ki, ki, fill, 1.0);
}

pub(super) fn draw_pill_btn(x0: f32, y0: f32, x1: f32, y1: f32, label: &str, primary: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let rad = sf(9.0);
    if primary {
        fill_rr(x0, y0, x1, y1, rad, pal.accent, 1.0);
        pan_hover(x0, y0, x1, y1, rad, id);
        text(label, TF_SC.borrow().as_ref(), x0, y0, x1, y1, QS_ON_INK, 1.0);
    } else {
        draw_card(x0, y0, x1, y1, rad, pal.chip, pal.line);
        pan_hover(x0, y0, x1, y1, rad, id);
        text(label, TF_SC.borrow().as_ref(), x0, y0, x1, y1, pal.text, 1.0);
    }
}

fn clip_push(r: D2D_RECT_F) {
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
}

fn clip_pop() {
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }
}

// ============================================================================
// Drawing (Ethernet & Wi-Fi visual language across all sub-panels)
// ============================================================================

pub fn draw(w: f32, h: f32) {
    let sub = ACTIVE_SUB.get();
    if sub == SUB_NONE {
        return;
    }
    let pal = *PALETTE.borrow();
    let dur = aether_core::anim::scale_ms(SUB_ANIM_MS);
    let slide_x = if dur > 0.0 {
        if let Some(t0) = SUB_ANIM_T0.get() {
            let p = (Instant::now().duration_since(t0).as_secs_f32() * 1000.0 / dur).clamp(0.0, 1.0);
            let e = if aether_core::anim::is_quality() {
                aether_core::anim::ease_out_back(p, 0.35)
            } else {
                aether_core::anim::ease_out_cubic(p)
            };
            (1.0 - e) * sf(26.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    let lx = sf(16.0) + slide_x;
    let rx = w - sf(16.0) + slide_x;
    let mut y = sf(14.0);

    // ── Header ───────────────────────────────────────────────────────────────
    let hdr_h = sf(44.0);
    let hdr_cy = y + hdr_h * 0.5;
    pan_hover(lx - sf(4.0), hdr_cy - sf(16.0), lx + sf(28.0), hdr_cy + sf(16.0), sf(10.0), SUB_ID_BACK);
    glyph(0xE72B, TF_GLYPH_SM.borrow().as_ref(), lx + sf(12.0), hdr_cy, sf(9.0), pal.glyph, 1.0);

    let (title, subtitle, has_toggle, toggle_on): (&str, String, bool, bool) = match sub {
        SUB_BT => {
            let bt_on = super::qs::RAD_BT.get() == 1;
            let st = if qs_ops::bt_is_scanning() {
                "Looking for devices nearby...".into()
            } else if !bt_on {
                "Bluetooth is turned off".into()
            } else {
                let s = qs_ops::bt_status_text();
                if !s.is_empty() {
                    s
                } else {
                    let c = qs_ops::bt_devices().iter().filter(|d| d.connected).count();
                    if c > 0 { format!("{c} connected") } else { "No device is connected".into() }
                }
            };
            ("Bluetooth", st, true, bt_on)
        }
        SUB_AUDIO => ("Sound & Volume Mixer", "Output devices & app volume".into(), false, false),
        SUB_VPN => {
            let st = qs_ops::vpn_status_text();
            let sub_s = if !st.is_empty() {
                st
            } else if qs_ops::vpn_is_any_connected() {
                "Connected".into()
            } else {
                "Not connected".into()
            };
            ("VPN", sub_s, false, false)
        }
        SUB_PROJECT => ("Project", "Which screens are used".into(), false, false),
        SUB_DISPLAY => {
            let sub_s = DISP_INFO
                .borrow()
                .as_ref()
                .map(|d| format!("{} × {} · {} Hz", d.width, d.height, d.hz))
                .unwrap_or_else(|| "Primary display".into());
            ("Display", sub_s, false, false)
        }
        SUB_NIGHT => {
            let on = super::nightlight::is_on();
            let sub_s = if on {
                format!("On · {}K warm tint", super::nightlight::current_kelvin())
            } else {
                "Off".into()
            };
            ("Night light", sub_s, true, on)
        }
        SUB_ACCESS => ("Accessibility", "Seeing, hearing, and typing".into(), false, false),
        SUB_NEARBY => {
            let lvl = qs_ops::nearby_level();
            let s = match lvl {
                1 => "My devices only",
                2 => "Everyone nearby",
                _ => "Off",
            };
            ("Nearby sharing", s.into(), false, false)
        }
        SUB_DEVICES => ("Devices", "Audio, Bluetooth & printers".into(), false, false),
        _ => {
            let (t, s, on) = super::qs_more::header(sub);
            (t, s, on.is_some(), on.unwrap_or(false))
        }
    };

    // The gear opens the same things in AetherRS Settings, with more room and more to set.
    let gear_r = if sub == SUB_BT {
        rx - sf(86.0)
    } else if has_toggle {
        rx - sf(50.0)
    } else {
        rx
    };
    let title_r = gear_r - sf(36.0);
    pan_hover(gear_r - sf(32.0), hdr_cy - sf(15.0), gear_r, hdr_cy + sf(15.0), sf(10.0), SUB_ID_SET);
    glyph(0xE713, TF_GLYPH_SM.borrow().as_ref(), gear_r - sf(16.0), hdr_cy, sf(9.0), pal.glyph, 1.0);
    text(title, TF_BS.borrow().as_ref(), lx + sf(34.0), y + sf(2.0), title_r, y + sf(23.0), pal.text, 1.0);
    text(&subtitle, TF_SUB.borrow().as_ref(), lx + sf(34.0), y + sf(23.0), title_r, y + sf(42.0), pal.sub, 1.0);

    if sub == SUB_BT {
        // Scan/Discover button beside Bluetooth toggle
        let sx0 = rx - sf(84.0);
        let sx1 = rx - sf(52.0);
        pan_hover(sx0, hdr_cy - sf(15.0), sx1, hdr_cy + sf(15.0), sf(10.0), SUB_ID_BT_SCAN);
        glyph(
            0xE72C,
            TF_GLYPH_SM.borrow().as_ref(),
            (sx0 + sx1) * 0.5,
            hdr_cy,
            sf(9.0),
            if qs_ops::bt_is_scanning() { pal.accent_ink } else { pal.glyph },
            1.0,
        );
    }
    if has_toggle {
        draw_toggle(rx - sf(22.0), hdr_cy, toggle_on, SUB_ID_TOGGLE);
    }

    y += hdr_h + sf(8.0);
    fill_rr(lx, y, rx, y + 1.0, 0.0, pal.sep, 1.0);
    y += sf(12.0);

    let foot_h = sf(10.0);
    let body_top = y;
    let body_bot = h - foot_h;

    // ── Body (clipped & scrollable) ──────────────────────────────────────────
    clip_push(rf(0.0, body_top, w, body_bot));
    let mut cy_pos = body_top - SUB_SCROLL_CUR.get();

    match sub {
        SUB_BT => draw_bt_body(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_AUDIO => draw_audio_body(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_VPN => draw_vpn_body(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_PROJECT => draw_project_body(lx, rx, &mut cy_pos),
        SUB_DISPLAY => draw_display_body(lx, rx, &mut cy_pos),
        SUB_NIGHT => {
            draw_night_body(lx, rx, &mut cy_pos);
            super::qs_more::night_schedule(lx, rx, &mut cy_pos, body_top, body_bot);
        }
        SUB_ACCESS => draw_access_body(lx, rx, &mut cy_pos),
        SUB_NEARBY => draw_nearby_body(lx, rx, &mut cy_pos),
        SUB_DEVICES => draw_devices_body(lx, rx, &mut cy_pos),
        _ => super::qs_more::draw(sub, lx, rx, &mut cy_pos, body_top, body_bot),
    }

    clip_pop();

    let most = (cy_pos + SUB_SCROLL_CUR.get() - body_bot).max(0.0) as i32;
    SUB_MOST.set(most);
    if SUB_SCROLL.get() > most {
        SUB_SCROLL.set(most); // the page has become shorter
        SUB_SCROLL_CUR.set(SUB_SCROLL_CUR.get().min(most as f32));
    }
    if most > 0 {
        let (vh, total) = (body_bot - body_top, body_bot - body_top + most as f32);
        let th = (vh * vh / total).max(sf(28.0));
        let ty = body_top + (vh - th) * (SUB_SCROLL_CUR.get() / most as f32).clamp(0.0, 1.0);
        fill_rr(w - sf(8.0), ty, w - sf(5.0), ty + th, sf(1.5), pal.sub2, 0.8);
    }
}

fn draw_bt_body(lx: f32, rx: f32, y: &mut f32, vt: f32, vb: f32) {
    let pal = *PALETTE.borrow();
    let bt_on = super::qs::RAD_BT.get() == 1;

    // Inline Pairing / Auth Card (PIN / Passkey / Numeric Comparison)
    if let Some(prompt) = qs_ops::bt_auth_prompt() {
        let needs_input = matches!(prompt.kind, BtAuthKind::LegacyPin | BtAuthKind::PasskeyInput);
        let ch = if needs_input { sf(128.0) } else { sf(116.0) };
        let c1 = *y + ch;
        draw_card(lx, *y, rx, c1, sf(12.0), pal.chip, pal.accent);
        text(
            &format!("Pair {}", prompt.device_name),
            TF_BS.borrow().as_ref(),
            lx + sf(14.0),
            *y + sf(10.0),
            rx - sf(14.0),
            *y + sf(30.0),
            pal.text,
            1.0,
        );

        let desc = match prompt.kind {
            BtAuthKind::LegacyPin => "Enter PIN / password for this device:",
            BtAuthKind::PasskeyInput => "Enter numeric passkey for this device:",
            BtAuthKind::NumericCompare => "Confirm this code matches on the device:",
            BtAuthKind::PasskeyDisplay => "Type this passkey on the device:",
        };
        text(desc, TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(30.0), rx - sf(14.0), *y + sf(48.0), pal.sub, 1.0);

        if needs_input {
            let bx0 = lx + sf(14.0);
            let bx1 = rx - sf(14.0);
            let by0 = *y + sf(52.0);
            let by1 = by0 + sf(30.0);
            draw_card(bx0, by0, bx1, by1, sf(8.0), pal.track, pal.accent);
            let pin = BT_PIN_BUF.borrow().clone();
            let shown = if pin.is_empty() { "Type PIN and press Enter...".to_string() } else { format!("{pin}|") };
            text(
                &shown,
                TF_S.borrow().as_ref(),
                bx0 + sf(10.0),
                by0,
                bx1 - sf(10.0),
                by1,
                if pin.is_empty() { pal.sub } else { pal.text },
                1.0,
            );
        } else if let Some(code) = &prompt.code {
            text(
                code,
                TF_T2.borrow().as_ref(),
                lx + sf(14.0),
                *y + sf(50.0),
                rx - sf(14.0),
                *y + sf(78.0),
                pal.accent_ink,
                1.0,
            );
        }

        let btn_y0 = c1 - sf(38.0);
        let btn_y1 = c1 - sf(10.0);
        let mid = (lx + rx) * 0.5;
        if prompt.kind != BtAuthKind::PasskeyDisplay {
            draw_pill_btn(lx + sf(14.0), btn_y0, mid - sf(4.0), btn_y1, "Pair", true, SUB_ID_BT_AUTH_OK);
            draw_pill_btn(mid + sf(4.0), btn_y0, rx - sf(14.0), btn_y1, "Cancel", false, SUB_ID_BT_AUTH_CANCEL);
        } else {
            draw_pill_btn(lx + sf(14.0), btn_y0, rx - sf(14.0), btn_y1, "Cancel", false, SUB_ID_BT_AUTH_CANCEL);
        }
        *y = c1 + sf(12.0);
    }

    if !bt_on {
        draw_card(lx, *y, rx, *y + sf(64.0), sf(12.0), pal.chip, pal.line);
        glyph(0xE702, TF_GLYPH.borrow().as_ref(), lx + sf(26.0), *y + sf(32.0), sf(13.0), pal.sub, 1.0);
        text("Bluetooth is off", TF_BS.borrow().as_ref(), lx + sf(50.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.text, 1.0);
        text("Turn on Bluetooth to connect or pair devices", TF_SUB.borrow().as_ref(), lx + sf(50.0), *y + sf(32.0), rx - sf(14.0), *y + sf(52.0), pal.sub, 1.0);
        return;
    }

    let devs = qs_ops::bt_devices();
    if devs.is_empty() {
        draw_card(lx, *y, rx, *y + sf(66.0), sf(12.0), pal.chip, pal.line);
        text(if qs_ops::bt_is_scanning() { "Looking for devices..." } else { "No Bluetooth devices found" }, TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.text, 1.0);
        text("Put the device in pairing mode. The arrow above looks again", TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(33.0), rx - sf(14.0), *y + sf(54.0), pal.sub, 1.0);
        return;
    }

    let mut group = usize::MAX;
    for (i, d) in devs.iter().take(15).enumerate() {
        let g = if d.connected { 0 } else if d.remembered { 1 } else { 2 };
        if g != group {
            if group != usize::MAX {
                *y += sf(6.0);
            }
            group = g;
            let name = ["Connected", "Paired devices", "New devices nearby"][g];
            text(name, TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
            *y += sf(20.0);
        }
        let id = SUB_ID_BT_BASE + i as i32;
        let rm_id = SUB_ID_BT_RM_BASE + i as i32;
        let row_h = if d.connected { sf(64.0) } else { sf(54.0) };
        let r1 = *y + row_h - sf(6.0);
        let cy = (*y + r1) * 0.5;
        let disc_w = sf(80.0);
        let main_r = if d.connected {
            rx - disc_w - sf(10.0)
        } else if d.remembered {
            rx - sf(34.0)
        } else {
            rx
        };

        if r1 > vt && *y < vb {
            if d.connected {
                draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, pal.accent);
            } else if d.remembered {
                draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.sep);
            } else {
                glyph(0xE710, TF_GLYPH_SM.borrow().as_ref(), rx - sf(18.0), cy, sf(8.5), pal.accent_ink, 1.0);
            }
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct && !d.connected {
                pan_hit(lx, ct, main_r, cb, id);
                if PAN_DOWN.get() == id {
                    fill_rr(lx, *y, main_r, r1, sf(11.0), pal.press, 1.0);
                } else if PAN_HOV.get() == id {
                    fill_rr(lx, *y, main_r, r1, sf(11.0), pal.hover, 1.0);
                }
            }

            glyph(
                d.glyph,
                TF_GLYPH.borrow().as_ref(),
                lx + sf(24.0),
                cy,
                sf(12.0),
                if d.connected { pal.accent_ink } else { pal.glyph },
                1.0,
            );
            let name_top = if d.connected { *y + sf(10.0) } else { *y + sf(6.0) };
            let fmt = if d.connected { TF_BS.borrow() } else { TF_S.borrow() };
            text(crate::lang::keep(&d.name), fmt.as_ref(), lx + sf(48.0), name_top, main_r - sf(6.0), name_top + sf(20.0), pal.text, 1.0);

            if d.connected {
                let green = rgba(52, 211, 153, 1.0);
                fill_rr(lx + sf(48.0), name_top + sf(24.0), lx + sf(54.0), name_top + sf(30.0), sf(3.0), green, 1.0);
                text("Connected", TF_XS.borrow().as_ref(), lx + sf(60.0), name_top + sf(19.0), main_r - sf(6.0), r1 - sf(4.0), green, 1.0);
                // Explicit right-side Disconnect pill button (matching conoth bagian quick settings.jpeg)
                if cb > ct {
                    let dx0 = rx - disc_w - sf(8.0);
                    let dx1 = rx - sf(8.0);
                    let dy0 = cy - sf(14.0);
                    let dy1 = cy + sf(14.0);
                    fill_rr(dx0, dy0, dx1, dy1, sf(8.0), pal.chip_hover, 1.0);
                    stroke_rr(dx0, dy0, dx1, dy1, sf(8.0), pal.sep, 0.9, sf(1.0));
                    pan_hover(dx0, dy0.max(vt), dx1, dy1.min(vb), sf(8.0), id);
                    text("Disconnect", TF_XSC.borrow().as_ref(), dx0, dy0, dx1, dy1, pal.text, 1.0);
                }
            } else {
                let st_s = match (d.remembered, d.le.is_empty()) {
                    (true, true) => "Not connected \u{00B7} Click to connect",
                    (true, false) => "Not connected \u{00B7} Auto-connects when nearby",
                    _ => "Click to pair",
                };
                text(
                    st_s,
                    TF_SUB.borrow().as_ref(),
                    lx + sf(48.0),
                    name_top + sf(19.0),
                    main_r - sf(8.0),
                    r1 - sf(4.0),
                    pal.sub,
                    1.0,
                );
                if d.remembered && cb > ct {
                    pan_hit(main_r, ct, rx, cb, rm_id);
                    if PAN_HOV.get() == rm_id || PAN_DOWN.get() == rm_id {
                        fill_rr(main_r + sf(2.0), cy - sf(14.0), rx - sf(6.0), cy + sf(14.0), sf(8.0), pal.hover, 1.0);
                    }
                    glyph(
                        0xE712, // More / Remove device
                        TF_GLYPH_SM.borrow().as_ref(),
                        (main_r + rx - sf(4.0)) * 0.5,
                        cy,
                        sf(8.5),
                        pal.sub,
                        1.0,
                    );
                }
            }
        }
        *y += row_h;
    }
}

fn draw_audio_body(lx: f32, rx: f32, y: &mut f32, vt: f32, vb: f32) {
    let pal = *PALETTE.borrow();
    text("Output devices", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let devs = AUD_DEVS.borrow();
    let dev_h = sf(44.0);
    for (i, d) in devs.iter().take(6).enumerate() {
        let id = SUB_ID_AUD_DEV_BASE + i as i32;
        let r1 = *y + dev_h - sf(6.0);
        let cy = (*y + r1) * 0.5;
        if r1 > vt && *y < vb {
            if d.is_default {
                draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.line);
                fill_rr(lx + sf(3.0), *y + sf(8.0), lx + sf(6.0), r1 - sf(8.0), sf(2.0), pal.accent, 1.0);
            }
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct {
                pan_hit(lx, ct, rx, cb, id);
                if PAN_DOWN.get() == id {
                    fill_rr(lx, *y, rx, r1, sf(11.0), pal.press, 1.0);
                } else if PAN_HOV.get() == id {
                    fill_rr(lx, *y, rx, r1, sf(11.0), pal.hover, 1.0);
                }
            }
            glyph(d.glyph, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), cy, sf(11.0), if d.is_default { pal.accent_ink } else { pal.glyph }, 1.0);
            let fmt = if d.is_default { TF_BS.borrow() } else { TF_S.borrow() };
            text(crate::lang::keep(&d.name), fmt.as_ref(), lx + sf(44.0), *y, rx - sf(28.0), r1, pal.text, 1.0);
            if d.is_default {
                glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), cy, sf(9.0), pal.accent_ink, 1.0);
            }
        }
        *y += dev_h;
    }

    *y += sf(6.0);
    fill_rr(lx, *y, rx, *y + 1.0, 0.0, pal.sep, 1.0);
    *y += sf(10.0);
    text("App volume mixer", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let apps = AUD_APPS.borrow();
    if apps.is_empty() {
        draw_card(lx, *y, rx, *y + sf(48.0), sf(11.0), pal.chip, pal.line);
        text("No active audio apps", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(48.0), pal.sub, 1.0);
        return;
    }

    let app_h = sf(60.0);
    let bar_l = lx + sf(44.0);
    let bar_r = rx - sf(44.0);
    APP_BAR_L.set(bar_l);
    APP_BAR_R.set(bar_r);

    let mut drew_sys_sep = false;
    for (i, a) in apps.iter().take(12).enumerate() {
        if a.is_system && i > 0 && !drew_sys_sep {
            drew_sys_sep = true;
            *y += sf(2.0);
            fill_rr(lx + sf(6.0), *y, rx - sf(6.0), *y + 1.0, 0.0, pal.sep, 0.7);
            *y += sf(6.0);
        }
        let mute_id = SUB_ID_AUD_MUTE_BASE + i as i32;
        let vol_id = SUB_ID_AUD_VOL_BASE + i as i32;
        let r1 = *y + app_h - sf(6.0);
        if r1 > vt && *y < vb {
            draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, if a.active && !a.is_system { pal.accent } else { pal.line });
            // Draw real application executable icon on the top-left of the card (fallback to speaker glyph for System Sounds)
            let mut drew_ico = false;
            if !a.is_system && !a.exe_path.is_empty() {
                if let Some(src) = super::filesearch::fs_icon(&a.exe_path, 0, s(20.0).max(16)) {
                    if let Some(rt) = RT.borrow().as_ref() {
                        if let Ok(bmp) = unsafe { rt.CreateBitmapFromWicBitmap(&src, None) } {
                            let dst = rf(lx + sf(11.0), *y + sf(6.0), lx + sf(29.0), *y + sf(24.0));
                            unsafe { rt.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None); }
                            drew_ico = true;
                        }
                    }
                }
            }
            if !drew_ico {
                glyph(if a.is_system { 0xE767 } else { 0xE71D }, TF_GLYPH_SM.borrow().as_ref(), lx + sf(20.0), *y + sf(15.0), sf(9.0), if a.active { pal.accent_ink } else { pal.sub }, 1.0);
            }
            // App name + live audio activity badge (Playing vs Idle)
            let badge = if a.is_system {
                "System"
            } else if a.peak > 0.005 || a.active {
                "Playing"
            } else {
                "Idle"
            };
            let badge_c = if a.is_system {
                pal.sub
            } else if a.peak > 0.005 || a.active {
                rgba(46, 204, 113, 1.0)
            } else {
                pal.sub
            };
            text(crate::lang::keep(&a.name), TF_S.borrow().as_ref(), bar_l, *y + sf(5.0), rx - sf(64.0), *y + sf(24.0), pal.text, 1.0);
            text(badge, TF_XS.borrow().as_ref(), rx - sf(58.0), *y + sf(6.0), rx - sf(10.0), *y + sf(22.0), badge_c, 1.0);

            let scy = *y + sf(38.0);
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct {
                pan_hit(lx + sf(6.0), (scy - sf(14.0)).max(vt), lx + sf(34.0), (scy + sf(14.0)).min(vb), mute_id);
                if PAN_HOV.get() == mute_id {
                    fill_rr(lx + sf(6.0), scy - sf(14.0), lx + sf(34.0), scy + sf(14.0), sf(8.0), pal.hover, 1.0);
                }
                pan_hit(bar_l - sf(8.0), (scy - sf(14.0)).max(vt), bar_r + sf(8.0), (scy + sf(14.0)).min(vb), vol_id);
            }
            let mg = if a.muted || a.vol <= 0.001 { 0xE74F } else { 0xE767 };
            glyph(mg, TF_GLYPH_SM.borrow().as_ref(), lx + sf(20.0), scy, sf(9.5), if a.muted { pal.sub } else { pal.glyph }, 1.0);
            draw_slider_track(bar_l, bar_r, scy, a.vol, a.muted, vol_id);
            let pct = format!("{}%", (a.vol * 100.0).round() as i32);
            text(&pct, TF_SUB.borrow().as_ref(), rx - sf(38.0), scy - sf(10.0), rx - sf(8.0), scy + sf(10.0), pal.sub, 1.0);
        }
        *y += app_h;
    }
}

fn draw_vpn_body(lx: f32, rx: f32, y: &mut f32, vt: f32, vb: f32) {
    let pal = *PALETTE.borrow();

    // Optional inline Username / Password login card
    if let Some(target) = VPN_CRED_TARGET.borrow().clone() {
        let ch = sf(154.0);
        let c1 = *y + ch;
        draw_card(lx, *y, rx, c1, sf(12.0), pal.chip, pal.accent);
        text(&format!("Sign in to {target}"), TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(10.0), rx - sf(14.0), *y + sf(30.0), pal.text, 1.0);

        let bx0 = lx + sf(14.0);
        let bx1 = rx - sf(14.0);
        let u0 = *y + sf(34.0);
        let u1 = u0 + sf(28.0);
        let focus_pass = VPN_FOCUS_PASS.get();
        draw_card(bx0, u0, bx1, u1, sf(8.0), pal.track, if !focus_pass { pal.accent } else { pal.line });
        pan_hit(bx0, u0, bx1, u1, SUB_ID_VPN_USER_BOX);
        let u_txt = VPN_USER_BUF.borrow().clone();
        let u_show = if u_txt.is_empty() { "Username".to_string() } else if !focus_pass { format!("{u_txt}|") } else { u_txt.clone() };
        text(&u_show, TF_S.borrow().as_ref(), bx0 + sf(10.0), u0, bx1 - sf(10.0), u1, if u_txt.is_empty() { pal.sub } else { pal.text }, 1.0);

        let p0 = u1 + sf(8.0);
        let p1 = p0 + sf(28.0);
        draw_card(bx0, p0, bx1, p1, sf(8.0), pal.track, if focus_pass { pal.accent } else { pal.line });
        pan_hit(bx0, p0, bx1, p1, SUB_ID_VPN_PASS_BOX);
        let p_len = VPN_PASS_BUF.borrow().chars().count();
        let p_show = if p_len == 0 {
            "Password".to_string()
        } else if focus_pass {
            format!("{}|", "•".repeat(p_len))
        } else {
            "•".repeat(p_len)
        };
        text(&p_show, TF_S.borrow().as_ref(), bx0 + sf(10.0), p0, bx1 - sf(10.0), p1, if p_len == 0 { pal.sub } else { pal.text }, 1.0);

        let by0 = c1 - sf(38.0);
        let by1 = c1 - sf(10.0);
        let mid = (lx + rx) * 0.5;
        draw_pill_btn(lx + sf(14.0), by0, mid - sf(4.0), by1, "Connect", true, SUB_ID_VPN_LOGIN_OK);
        draw_pill_btn(mid + sf(4.0), by0, rx - sf(14.0), by1, "Cancel", false, SUB_ID_VPN_LOGIN_CANCEL);
        *y = c1 + sf(12.0);
    }

    if super::qs_more::vpn_form(lx, rx, y, vt, vb) {
        return;
    }
    let list = qs_ops::vpn_entries();
    if list.is_empty() {
        draw_card(lx, *y, rx, *y + sf(66.0), sf(12.0), pal.chip, pal.line);
        text("No VPN yet", TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.text, 1.0);
        text("Add the one from your work, school, or provider", TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(34.0), rx - sf(14.0), *y + sf(54.0), pal.sub, 1.0);
        *y += sf(72.0);
    }

    for (i, v) in list.iter().take(15).enumerate() {
        let id = SUB_ID_VPN_BASE + i as i32;
        let cred_id = SUB_ID_VPN_CRED_BASE + i as i32;
        let row_h = sf(56.0);
        let r1 = *y + row_h - sf(6.0);
        let cy = (*y + r1) * 0.5;
        let main_r = if !v.connected { rx - sf(76.0) } else { rx };
        if r1 > vt && *y < vb {
            if v.connected {
                draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, pal.line);
            }
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct {
                pan_hit(lx, ct, main_r, cb, id);
                if PAN_HOV.get() == id {
                    fill_rr(lx, *y, main_r, r1, sf(11.0), pal.hover, 1.0);
                }
            }
            glyph(0xE705, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), cy, sf(12.0), if v.connected { pal.accent_ink } else { pal.glyph }, 1.0);
            let fmt = if v.connected { TF_BS.borrow() } else { TF_S.borrow() };
            text(crate::lang::keep(&v.name), fmt.as_ref(), lx + sf(48.0), *y + sf(6.0), main_r - sf(10.0), *y + sf(26.0), pal.text, 1.0);
            text(
                if v.connected { "Connected · Click to disconnect" } else { "Not connected · Click to connect" },
                TF_SUB.borrow().as_ref(),
                lx + sf(48.0),
                *y + sf(26.0),
                main_r - sf(10.0),
                r1 - sf(4.0),
                if v.connected { pal.accent_ink } else { pal.sub },
                1.0,
            );
            if !v.connected && cb > ct {
                let mid = main_r + sf(38.0);
                pan_hit(main_r, ct, mid, cb, cred_id);
                if PAN_HOV.get() == cred_id {
                    fill_rr(main_r + sf(2.0), cy - sf(14.0), mid - sf(2.0), cy + sf(14.0), sf(8.0), pal.hover, 1.0);
                }
                glyph(0xE8D7, TF_GLYPH_SM.borrow().as_ref(), (main_r + mid) * 0.5, cy, sf(9.0), pal.sub, 1.0);
                if super::qs_more::vpn_bin(i, &v.name, mid, rx, ct, cb) {
                    text("Click again to remove", TF_SUB.borrow().as_ref(), lx + sf(48.0), *y + sf(38.0), main_r, r1 + sf(4.0), pal.accent_ink, 1.0);
                }
            }
        }
        *y += row_h;
    }
    super::qs_more::vpn_add_button(lx, rx, y, vt, vb);
}

fn draw_project_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let cur = PROJ_MODE.get();
    let items: [(i32, u16, &str, &str); 4] = [
        (0, 0xE7F4, "PC screen only", "Show display on primary screen only"),
        (1, 0xE7F8, "Duplicate", "Mirror the same screen on both displays"),
        (2, 0xE7F7, "Extend", "Span your desktop across displays"),
        (3, 0xE7F3, "Second screen only", "Show display on external monitor only"),
    ];
    for (idx, ic, title, sub) in items {
        let id = SUB_ID_PROJ_BASE + idx;
        let r1 = *y + sf(58.0);
        let cy = (*y + r1) * 0.5;
        let active = cur == idx;
        draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, if active { pal.accent } else { pal.line });
        if active {
            fill_rr(lx + sf(3.0), *y + sf(10.0), lx + sf(6.0), r1 - sf(10.0), sf(2.0), pal.accent, 1.0);
        }
        pan_hover(lx, *y, rx, r1, sf(12.0), id);
        glyph(ic, TF_GLYPH.borrow().as_ref(), lx + sf(26.0), cy, sf(12.0), if active { pal.accent_ink } else { pal.glyph }, 1.0);
        let fmt = if active { TF_BS.borrow() } else { TF_S.borrow() };
        text(title, fmt.as_ref(), lx + sf(50.0), *y + sf(9.0), rx - sf(28.0), *y + sf(29.0), pal.text, 1.0);
        text(sub, TF_SUB.borrow().as_ref(), lx + sf(50.0), *y + sf(29.0), rx - sf(28.0), r1 - sf(6.0), pal.sub, 1.0);
        if active {
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), cy, sf(9.0), pal.accent_ink, 1.0);
        }
        *y = r1 + sf(8.0);
    }
    draw_cast_body(lx, rx, y);
}

fn draw_display_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let info = DISP_INFO.borrow().clone().unwrap_or(DisplaySummary {
        width: 0,
        height: 0,
        hz: 60,
        orientation: 0,
        avail_hz: vec![60],
    });

    text("Refresh rate", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let hz_list: Vec<u32> = info.avail_hz.iter().copied().take(8).collect();
    let cols = 3usize;
    let gap = sf(8.0);
    let cw = (rx - lx - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = sf(38.0);
    for (i, hz) in hz_list.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let x0 = lx + col as f32 * (cw + gap);
        let y0 = *y + row as f32 * (ch + gap);
        let active = *hz == info.hz;
        let id = SUB_ID_DISP_HZ_BASE + i as i32;
        if active {
            fill_rr(x0, y0, x0 + cw, y0 + ch, sf(10.0), pal.accent, 1.0);
            pan_hover(x0, y0, x0 + cw, y0 + ch, sf(10.0), id);
            text(&format!("{hz} Hz"), TF_SC.borrow().as_ref(), x0, y0, x0 + cw, y0 + ch, QS_ON_INK, 1.0);
        } else {
            draw_card(x0, y0, x0 + cw, y0 + ch, sf(10.0), pal.chip, pal.line);
            pan_hover(x0, y0, x0 + cw, y0 + ch, sf(10.0), id);
            text(&format!("{hz} Hz"), TF_SC.borrow().as_ref(), x0, y0, x0 + cw, y0 + ch, pal.text, 1.0);
        }
    }
    let rows = (hz_list.len().max(1) + cols - 1) / cols;
    *y += rows as f32 * (ch + gap) + sf(8.0);

    text("Display orientation", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);

    let oris = [(0u32, "Landscape"), (1, "Portrait"), (2, "Landscape (flipped)"), (3, "Portrait (flipped)")];
    for (o, label) in oris {
        let id = SUB_ID_DISP_ORI_BASE + o as i32;
        let r1 = *y + sf(40.0);
        let active = info.orientation == o;
        if active {
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.accent);
        } else {
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.line);
        }
        pan_hover(lx, *y, rx, r1, sf(10.0), id);
        let fmt = if active { TF_BS.borrow() } else { TF_S.borrow() };
        text(label, fmt.as_ref(), lx + sf(14.0), *y, rx - sf(28.0), r1, pal.text, 1.0);
        if active {
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), (*y + r1) * 0.5, sf(9.0), pal.accent_ink, 1.0);
        }
        *y = r1 + sf(6.0);
    }
}

fn draw_night_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let on = super::nightlight::is_on();
    let kelvin = super::nightlight::chosen_kelvin().clamp(1500, 6500);
    // Warmth fraction: 0.0 = 6500K (cool), 1.0 = 1500K (warmest)
    let warmth = (6500.0 - kelvin as f32) / (6500.0 - 1500.0);

    let c1 = *y + sf(86.0);
    draw_card(lx, *y, rx, c1, sf(12.0), pal.chip, pal.line);
    text("Color temperature", TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(12.0), rx - sf(70.0), *y + sf(32.0), pal.text, 1.0);
    text(&format!("{kelvin}K"), TF_BS.borrow().as_ref(), rx - sf(70.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.accent_ink, 1.0);

    let bl = lx + sf(16.0);
    let br = rx - sf(16.0);
    NIGHT_BAR_L.set(bl);
    NIGHT_BAR_R.set(br);
    let scy = *y + sf(52.0);
    pan_hit(bl - sf(8.0), scy - sf(14.0), br + sf(8.0), scy + sf(14.0), SUB_ID_NIGHT_SLIDER);
    draw_slider_track(bl, br, scy, warmth, !on, SUB_ID_NIGHT_SLIDER);

    text("Cool (6500K)", TF_SUB.borrow().as_ref(), bl, *y + sf(64.0), (bl + br) * 0.5, c1 - sf(4.0), pal.sub, 1.0);
    text("Warm (1500K)", TF_SUB.borrow().as_ref(), (bl + br) * 0.5, *y + sf(64.0), br, c1 - sf(4.0), pal.sub, 1.0);
    *y = c1 + sf(12.0);

}

fn draw_access_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let items: [(i32, u16, &str, bool); 7] = [
        (0, 0xE71E, "Magnifier", qs_ops::acc_magnifier_on()),
        (1, 0xE790, "Color filters", qs_ops::acc_color_filter_on()),
        (2, 0xE793, "High contrast", qs_ops::acc_high_contrast_on()),
        (3, 0xE720, "Narrator", qs_ops::acc_narrator_on()),
        (4, 0xE765, "Sticky keys", qs_ops::acc_sticky_keys_on()),
        (5, 0xE767, "Mono audio", qs_ops::acc_mono_audio_on()),
        (6, 0xE7F0, "Live captions", qs_ops::live_captions_on()),
    ];
    for (idx, ic, label, on) in items {
        let id = SUB_ID_ACC_BASE + idx;
        let r1 = *y + sf(44.0);
        let cy = (*y + r1) * 0.5;
        draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.line);
        glyph(ic, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), cy, sf(11.0), if on { pal.accent_ink } else { pal.glyph }, 1.0);
        text(label, TF_S.borrow().as_ref(), lx + sf(46.0), *y, rx - sf(64.0), r1, pal.text, 1.0);
        draw_toggle(rx - sf(28.0), cy, on, id);
        *y = r1 + sf(6.0);
    }
}

fn draw_nearby_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    let cur = qs_ops::nearby_level();
    let items = [
        (0u32, "Off", "Disable nearby sharing"),
        (1, "My devices only", "Share with devices signed in with your account"),
        (2, "Everyone nearby", "Share and receive content with anyone nearby"),
    ];
    for (lvl, title, sub) in items {
        let id = SUB_ID_NEARBY_BASE + lvl as i32;
        let r1 = *y + sf(56.0);
        let cy = (*y + r1) * 0.5;
        let active = cur == lvl;
        draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, if active { pal.accent } else { pal.line });
        pan_hover(lx, *y, rx, r1, sf(12.0), id);
        let fmt = if active { TF_BS.borrow() } else { TF_S.borrow() };
        text(title, fmt.as_ref(), lx + sf(14.0), *y + sf(8.0), rx - sf(28.0), *y + sf(28.0), pal.text, 1.0);
        text(sub, TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(28.0), rx - sf(28.0), r1 - sf(6.0), pal.sub, 1.0);
        if active {
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), rx - sf(16.0), cy, sf(9.0), pal.accent_ink, 1.0);
        }
        *y = r1 + sf(8.0);
    }
}

fn draw_devices_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();

    text("Connected Bluetooth", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    let bts: Vec<_> = qs_ops::bt_devices().into_iter().filter(|d| d.connected).collect();
    if bts.is_empty() {
        draw_card(lx, *y, rx, *y + sf(38.0), sf(10.0), pal.chip, pal.line);
        text("No active Bluetooth devices", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(38.0), pal.sub, 1.0);
        *y += sf(46.0);
    } else {
        for d in bts.iter().take(3) {
            let r1 = *y + sf(40.0);
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.line);
            glyph(d.glyph, TF_GLYPH.borrow().as_ref(), lx + sf(22.0), (*y + r1) * 0.5, sf(10.5), pal.accent_ink, 1.0);
            text(crate::lang::keep(&d.name), TF_S.borrow().as_ref(), lx + sf(42.0), *y, rx - sf(12.0), r1, pal.text, 1.0);
            *y = r1 + sf(6.0);
        }
        *y += sf(4.0);
    }

    text("Printers", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    let printers = PRINTERS.borrow();
    if printers.is_empty() {
        draw_card(lx, *y, rx, *y + sf(38.0), sf(10.0), pal.chip, pal.line);
        text("No printers installed", TF_S.borrow().as_ref(), lx + sf(14.0), *y, rx - sf(14.0), *y + sf(38.0), pal.sub, 1.0);
    } else {
        for p in printers.iter().take(5) {
            let r1 = *y + sf(40.0);
            draw_card(lx, *y, rx, r1, sf(10.0), pal.chip, pal.line);
            glyph(0xE749, TF_GLYPH.borrow().as_ref(), lx + sf(22.0), (*y + r1) * 0.5, sf(10.5), pal.glyph, 1.0);
            text(p, TF_S.borrow().as_ref(), lx + sf(42.0), *y, rx - sf(12.0), r1, pal.text, 1.0);
            *y = r1 + sf(6.0);
        }
    }
}

/// Windows lets no other program see or connect wireless displays, so its own window does it.
fn draw_cast_body(lx: f32, rx: f32, y: &mut f32) {
    let pal = *PALETTE.borrow();
    text("Wireless displays", TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
    *y += sf(20.0);
    draw_pill_btn(lx, *y, rx, *y + sf(34.0), "Connect to a wireless display (Windows' window)", false, SUB_ID_CAST_CONNECT);
    *y += sf(42.0);
}

// ============================================================================
// Activation & Slider Drag Handling
// ============================================================================

/// The page of AetherRS Settings that belongs to a page of Quick Settings.
fn settings_page(sub: i32) -> &'static str {
    match sub {
        SUB_AUDIO | SUB_PROJECT | SUB_DISPLAY | SUB_NIGHT => "display",
        SUB_ACCESS => "access",
        SUB_DARK => "appearance",
        SUB_POWER => "system",
        SUB_PRIVACY => "privacy",
        _ => "network",
    }
}

pub fn activate(id: i32) -> bool {
    if !is_open() || !is_sub_id(id) {
        return false;
    }
    let sub = ACTIVE_SUB.get();
    match id {
        SUB_ID_BACK => {
            close();
            if !PAN.get().0.is_null() {
                w12_invalidate(PAN.get(), None, false);
            }
            return true;
        }
        SUB_ID_SET => {
            let page = settings_page(sub);
            super::panel::panel_close();
            super::core_c3b::open_aether_settings(Some(&format!("--page={page}")));
        }
        SUB_ID_TOGGLE => {
            if sub == SUB_BT {
                let on = super::qs::RAD_BT.get() == 1;
                super::qs::rad_start(3, !on);
            } else if sub == SUB_NIGHT {
                let _ = super::nightlight::toggle();
            } else {
                super::qs_more::switch(sub);
            }
            if !PAN.get().0.is_null() {
                w12_invalidate(PAN.get(), None, false);
            }
            return true;
        }
        SUB_ID_BT_SCAN => {
            qs_ops::bt_start_scan();
            return true;
        }
        SUB_ID_BT_AUTH_OK => {
            let pin = BT_PIN_BUF.borrow().clone();
            BT_PIN_BUF.borrow_mut().clear();
            qs_ops::bt_submit_auth(pin);
            return true;
        }
        SUB_ID_BT_AUTH_CANCEL => {
            BT_PIN_BUF.borrow_mut().clear();
            qs_ops::bt_cancel_auth();
            return true;
        }
        SUB_ID_CAST_CONNECT => {
            close();
            pan_uri("ms-settings-connectabledevices:devicediscovery");
            return true;
        }
        SUB_ID_VPN_USER_BOX => {
            VPN_FOCUS_PASS.set(false);
            return true;
        }
        SUB_ID_VPN_PASS_BOX => {
            VPN_FOCUS_PASS.set(true);
            return true;
        }
        SUB_ID_VPN_LOGIN_OK => {
            if let Some(target) = VPN_CRED_TARGET.borrow_mut().take() {
                let u = VPN_USER_BUF.borrow().clone();
                let p = VPN_PASS_BUF.borrow().clone();
                VPN_PASS_BUF.borrow_mut().clear();
                qs_ops::vpn_toggle(target, false, Some(u), Some(p));
            }
            return true;
        }
        SUB_ID_VPN_LOGIN_CANCEL => {
            *VPN_CRED_TARGET.borrow_mut() = None;
            VPN_PASS_BUF.borrow_mut().clear();
            return true;
        }
        851..=899 => {
            super::qs_more::activate(sub, id);
            return true;
        }
        _ => {}
    }

    if (SUB_ID_BT_BASE..SUB_ID_BT_BASE + 15).contains(&id) {
        let idx = (id - SUB_ID_BT_BASE) as usize;
        if let Some(dev) = qs_ops::bt_devices().get(idx).cloned() {
            qs_ops::bt_toggle_or_pair(dev);
        }
        return true;
    }

    if (SUB_ID_BT_RM_BASE..SUB_ID_BT_RM_BASE + 15).contains(&id) {
        let idx = (id - SUB_ID_BT_RM_BASE) as usize;
        if let Some(dev) = qs_ops::bt_devices().get(idx).cloned() {
            qs_ops::bt_unpair(dev);
        }
        return true;
    }

    if (SUB_ID_AUD_DEV_BASE..SUB_ID_AUD_DEV_BASE + 10).contains(&id) {
        let idx = (id - SUB_ID_AUD_DEV_BASE) as usize;
        let dev_id = AUD_DEVS.borrow().get(idx).map(|d| d.id.clone());
        if let Some(did) = dev_id {
            if set_default_audio_output(&did) {
                refresh_audio();
            }
        }
        return true;
    }

    if (SUB_ID_AUD_MUTE_BASE..SUB_ID_AUD_MUTE_BASE + 16).contains(&id) {
        let idx = (id - SUB_ID_AUD_MUTE_BASE) as usize;
        let target = AUD_APPS.borrow().get(idx).map(|a| (a.pids.clone(), a.is_system));
        if let Some((pids, is_sys)) = target {
            set_app_session_volume(&pids, is_sys, None, true);
            refresh_audio();
        }
        return true;
    }

    if (SUB_ID_VPN_BASE..SUB_ID_VPN_BASE + 15).contains(&id) {
        let idx = (id - SUB_ID_VPN_BASE) as usize;
        if let Some(v) = qs_ops::vpn_entries().get(idx).cloned() {
            qs_ops::vpn_toggle(v.name, v.connected, None, None);
        }
        return true;
    }

    if (SUB_ID_VPN_CRED_BASE..SUB_ID_VPN_CRED_BASE + 15).contains(&id) {
        let idx = (id - SUB_ID_VPN_CRED_BASE) as usize;
        if let Some(v) = qs_ops::vpn_entries().get(idx).cloned() {
            *VPN_CRED_TARGET.borrow_mut() = Some(v.name);
            VPN_FOCUS_PASS.set(false);
        }
        return true;
    }

    if (SUB_ID_PROJ_BASE..SUB_ID_PROJ_BASE + 4).contains(&id) {
        let mode = match id - SUB_ID_PROJ_BASE {
            0 => ProjectMode::Internal,
            1 => ProjectMode::Clone,
            2 => ProjectMode::Extend,
            _ => ProjectMode::External,
        };
        if qs_ops::project_apply(mode) {
            PROJ_MODE.set(mode as i32);
        }
        return true;
    }

    if (SUB_ID_DISP_HZ_BASE..SUB_ID_DISP_HZ_BASE + 8).contains(&id) {
        let idx = (id - SUB_ID_DISP_HZ_BASE) as usize;
        let hz = DISP_INFO.borrow().as_ref().and_then(|d| d.avail_hz.get(idx).copied());
        if let Some(h) = hz {
            if qs_ops::display_set_hz(h) {
                *DISP_INFO.borrow_mut() = Some(qs_ops::display_query());
            }
        }
        return true;
    }

    if (SUB_ID_DISP_ORI_BASE..SUB_ID_DISP_ORI_BASE + 4).contains(&id) {
        let ori = (id - SUB_ID_DISP_ORI_BASE) as u32;
        if qs_ops::display_set_orientation(ori) {
            *DISP_INFO.borrow_mut() = Some(qs_ops::display_query());
        }
        return true;
    }

    if (SUB_ID_ACC_BASE..SUB_ID_ACC_BASE + 7).contains(&id) {
        match id - SUB_ID_ACC_BASE {
            0 => qs_ops::acc_toggle_magnifier(),
            1 => qs_ops::acc_toggle_color_filter(),
            2 => qs_ops::acc_toggle_high_contrast(),
            3 => qs_ops::acc_toggle_narrator(),
            4 => qs_ops::acc_toggle_sticky_keys(),
            5 => qs_ops::acc_toggle_mono_audio(),
            _ => drop(qs_ops::toggle_live_captions()),
        }
        return true;
    }

    if (SUB_ID_NEARBY_BASE..SUB_ID_NEARBY_BASE + 3).contains(&id) {
        qs_ops::nearby_set_level((id - SUB_ID_NEARBY_BASE) as u32);
        return true;
    }

    true
}

pub fn drag(lx: f32) -> bool {
    if !is_open() {
        return false;
    }
    let down = PAN_DOWN.get();
    if down == SUB_ID_NIGHT_SLIDER {
        let (l, r) = (NIGHT_BAR_L.get(), NIGHT_BAR_R.get());
        if r > l {
            let warmth = ((lx - l) / (r - l)).clamp(0.0, 1.0);
            let k = (6500.0 - warmth * (6500.0 - 1500.0)).round() as u32;
            super::nightlight::set_kelvin(k);
            if !PAN.get().0.is_null() {
                w12_invalidate(PAN.get(), None, false);
            }
        }
        return true;
    }
    if !(SUB_ID_AUD_VOL_BASE..SUB_ID_AUD_VOL_BASE + 16).contains(&down) {
        return false;
    }
    let idx = (down - SUB_ID_AUD_VOL_BASE) as usize;
    let (l, r) = (APP_BAR_L.get(), APP_BAR_R.get());
    if r <= l {
        return true;
    }
    let f = ((lx - l) / (r - l)).clamp(0.0, 1.0);
    let target = {
        let mut apps = AUD_APPS.borrow_mut();
        if let Some(a) = apps.get_mut(idx) {
            a.vol = f;
            if f > 0.0 {
                a.muted = false;
            }
            Some((a.pids.clone(), a.is_system))
        } else {
            None
        }
    };
    if let Some((pids, is_sys)) = target {
        set_app_session_volume(&pids, is_sys, Some(f), false);
    }
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
    true
}
