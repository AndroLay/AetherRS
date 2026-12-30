//! Settings > Privacy: the per-user switches of Windows for the camera, the microphone, and the location.
//!
//! Windows keeps them in `CapabilityAccessManager\\ConsentStore\\<name>`, value `Value` = Allow or Deny, and asks there on
//! every access. `NonPackaged` below it is the switch for ordinary desktop programs.

use crate::aether_settings::model::kinds::LiveSwitch;

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const ADS: &str = r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo";

/// Name in the store, and whether it is the switch for desktop programs.
fn entry(sw: LiveSwitch) -> Option<(&'static str, bool)> {
    Some(match sw {
        LiveSwitch::Camera => ("webcam", false),
        LiveSwitch::CameraDesktop => ("webcam", true),
        LiveSwitch::Microphone => ("microphone", false),
        LiveSwitch::MicrophoneDesktop => ("microphone", true),
        LiveSwitch::Location => ("location", false),
        LiveSwitch::LocationDesktop => ("location", true),
        _ => return None,
    })
}

fn key(name: &str, desktop: bool) -> String {
    format!(r"{STORE}\{name}{}", if desktop { r"\NonPackaged" } else { "" })
}

/// Windows treats a missing value as allowed.
pub fn allowed(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim().eq_ignore_ascii_case("Deny"))
}

/// `None` for switches that are not about privacy.
pub fn privacy_state(sw: LiveSwitch) -> Option<bool> {
    if sw == LiveSwitch::AdvertisingId {
        return Some(crate::reg::get_dword(ADS, "Enabled").unwrap_or(1) != 0);
    }
    let (name, desktop) = entry(sw)?;
    let on = |d: bool| allowed(crate::reg::get_string(&key(name, d), "Value").as_deref());
    // The switch for desktop programs does nothing while the main one is off.
    Some(on(false) && (!desktop || on(true)))
}

pub fn set_privacy(sw: LiveSwitch, on: bool) -> Option<String> {
    if sw == LiveSwitch::AdvertisingId {
        crate::reg::set_dword(ADS, "Enabled", u32::from(on));
    } else {
        let (name, desktop) = entry(sw)?;
        let v = if on { "Allow" } else { "Deny" };
        crate::reg::set_string(&key(name, desktop), "Value", v);
        if on && desktop {
            // Allowing desktop programs only works with the main switch on.
            crate::reg::set_string(&key(name, false), "Value", v);
        }
    }
    Some(if privacy_state(sw) != Some(on) {
        "Windows didn't accept the change".into()
    } else if on {
        "Allowed".into()
    } else {
        "Turned off. An app that is using it now may have to be restarted.".into()
    })
}

/// A PC managed by a company can lock a switch for everybody.
pub fn locked(sw: LiveSwitch) -> bool {
    let Some((name, _)) = entry(sw) else { return false };
    let policy = match name {
        "webcam" => "LetAppsAccessCamera",
        "microphone" => "LetAppsAccessMicrophone",
        _ => "LetAppsAccessLocation",
    };
    crate::reg::get_dword_lm(r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", policy).unwrap_or(0) != 0
        || crate::reg::get_string_lm(&key(name, false), "Value").is_some_and(|v| !allowed(Some(&v)))
}
