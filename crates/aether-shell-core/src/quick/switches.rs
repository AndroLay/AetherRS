//! Single switches: Do Not Disturb, battery saver, the microphone, nearby sharing.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::Media::Audio::{eCapture, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Power::{
    PowerGetActiveScheme, PowerReadDCValueIndex, PowerSetActiveScheme, PowerWriteDCValueIndex,
};
use windows::core::GUID;

use crate::reg;
use crate::quick::bluetooth::bt_refresh_fast;
use crate::quick::panel::invalidate_panel;
use crate::quick::vpn::vpn_refresh;

const PWR_SUB_ES: GUID = GUID::from_u128(0xde830923_a562_41af_a086_e3a2c6bad2da);
const PWR_ES_THRESH: GUID = GUID::from_u128(0xe69653ca_cf7f_4f05_aa73_cb833fa90ad4);
static DND_FLUSH_HOOK: OnceLock<fn()> = OnceLock::new();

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

/// Where Windows keeps airplane mode, in HKLM. It is the value without a name.
pub const AIRPLANE_KEY: &str = r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState";
/// Whether the touchpad is on, in HKCU.
pub const TOUCHPAD_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status";

/// Airplane mode of Windows itself. None on a PC that doesn't have it.
pub fn airplane_mode() -> Option<bool> {
    reg::get_dword_lm(AIRPLANE_KEY, "").map(|v| v == 1)
}

pub fn touchpad_on() -> bool {
    reg::get_dword(TOUCHPAD_KEY, "Enabled") != Some(0)
}

/// Does the connection to the internet cost money by what is loaded? Asks Windows, so not on a thread that draws.
pub fn network_is_metered() -> bool {
    use windows::Win32::Networking::NetworkListManager::{INetworkCostManager, NetworkListManager, NLM_CONNECTION_COST_FIXED, NLM_CONNECTION_COST_VARIABLE};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    let mut cost = 0u32;
    // SAFETY: the object ends with this function; `cost` lives for the call; no address means "the internet".
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let asked = CoCreateInstance::<_, INetworkCostManager>(&NetworkListManager, None, CLSCTX_ALL).and_then(|m| m.GetCost(&mut cost, std::ptr::null()));
        asked.is_ok() && cost & (NLM_CONNECTION_COST_FIXED.0 | NLM_CONNECTION_COST_VARIABLE.0) as u32 != 0
    }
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
