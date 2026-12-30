//! What Quick Settings can switch, as rows of Settings: both use the same functions, so they always say the same.

use aether_shell_core::{qs_link, qs_ops as q};

/// Switches of this PC that Windows keeps.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PcSwitch {
    Hotspot,
    DarkWindows,
    EnergySaver,
    Quiet,
    Magnifier,
    ColorFilter,
    Contrast,
    Narrator,
    StickyKeys,
    MonoAudio,
    Captions,
    /// The clock is set from the internet (`clock.rs`).
    AutoClock,
    /// Opt-in optional Windows component controls (N1–N5).
    OptCopilot,
    OptWidgetsHost,
    OptPhoneLink,
    OptRecall,
    OptBingSearch,
    /// Consistent On/Off switches for Windows Settings parity controls.
    DynamicLock,
    GameMode,
    GameBar,
    AutoPlay,
    UsbNotify,
    AdId,
    Consent(&'static str),
}
use PcSwitch::*;

const LOOK: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

pub fn pc_switch(s: PcSwitch) -> bool {
    match s {
        Hotspot => qs_link::hotspot().on,
        DarkWindows => crate::reg::get_dword(LOOK, "AppsUseLightTheme") == Some(0),
        EnergySaver => q::battery_saver_on(),
        Quiet => q::dnd_is_on(),
        Magnifier => q::acc_magnifier_on(),
        ColorFilter => q::acc_color_filter_on(),
        Contrast => q::acc_high_contrast_on(),
        Narrator => q::acc_narrator_on(),
        StickyKeys => q::acc_sticky_keys_on(),
        MonoAudio => q::acc_mono_audio_on(),
        Captions => q::live_captions_on(),
        AutoClock => super::clock::automatic(),
        OptCopilot => aether_shell_core::takeover::win_components::is_disabled(aether_shell_core::takeover::win_components::WinComp::Copilot),
        OptWidgetsHost => aether_shell_core::takeover::win_components::is_disabled(aether_shell_core::takeover::win_components::WinComp::WidgetsHost),
        OptPhoneLink => aether_shell_core::takeover::win_components::is_disabled(aether_shell_core::takeover::win_components::WinComp::PhoneLink),
        OptRecall => aether_shell_core::takeover::win_components::is_disabled(aether_shell_core::takeover::win_components::WinComp::Recall),
        OptBingSearch => aether_shell_core::takeover::win_components::is_disabled(aether_shell_core::takeover::win_components::WinComp::BingSearch),
        DynamicLock => super::win_parity::dynamic_lock_on(),
        GameMode => super::win_parity::game_mode_on(),
        GameBar => super::win_parity::game_bar_on(),
        AutoPlay => super::win_parity::autoplay_on(),
        UsbNotify => super::win_parity::usb_notify_on(),
        AdId => super::win_parity::advertising_id_on(),
        Consent(cap) => super::win_parity::consent_allowed(cap),
    }
}

/// Apply a Windows switch and verify the real post-operation state.
/// Returns `Some(reason)` whenever the operation failed or Windows did not adopt the requested state.
pub fn set_pc_switch(s: PcSwitch, on: bool) -> Option<&'static str> {
    if pc_switch(s) == on {
        return None;
    }
    match s {
        Hotspot => {
            qs_link::hotspot_set(on);
            // Hotspot transitions asynchronously via WinRT; do not falsely report error while starting/stopping,
            // wait briefly and re-check if an immediate error happened.
            for _ in 0..8 {
                std::thread::sleep(std::time::Duration::from_millis(80));
                if qs_link::hotspot().on == on {
                    return None;
                }
            }
            if qs_link::hotspot().on != on {
                return Some("Mobile hotspot could not be changed. Verify Wi-Fi/internet adapter support.");
            }
        }
        DarkWindows => {
            for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
                crate::reg::set_dword(LOOK, name, u32::from(!on));
            }
            tell_colors();
            if pc_switch(s) != on {
                return Some("Could not change Windows dark mode.");
            }
        }
        EnergySaver => {
            if !q::apply_battery_saver(on) || pc_switch(s) != on {
                return Some("Energy saver could not be changed");
            }
        }
        Quiet => {
            q::dnd_set(on);
            if pc_switch(s) != on {
                return Some("Could not change Do Not Disturb.");
            }
        }
        Magnifier => {
            if let Err(msg) = q::acc_set_magnifier(on) {
                return Some(msg);
            }
        }
        ColorFilter => {
            if let Err(msg) = q::acc_set_color_filter(on) {
                return Some(msg);
            }
        }
        Contrast => {
            if let Err(msg) = q::acc_set_high_contrast(on) {
                return Some(msg);
            }
        }
        Narrator => {
            if let Err(msg) = q::acc_set_narrator(on) {
                return Some(msg);
            }
        }
        StickyKeys => {
            if let Err(msg) = q::acc_set_sticky_keys(on) {
                return Some(msg);
            }
        }
        MonoAudio => {
            if let Err(msg) = q::acc_set_mono_audio(on) {
                return Some(msg);
            }
        }
        Captions => {
            q::toggle_live_captions();
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_millis(60));
                if pc_switch(s) == on {
                    return None;
                }
            }
            if pc_switch(s) != on {
                return Some("Live captions did not change state. Ensure Windows Live Captions is installed.");
            }
        }
        AutoClock => {
            let msg = super::clock::set_automatic(on);
            if pc_switch(s) != on {
                if msg.contains("cancelled") {
                    return Some("Not changed: administrator permission was cancelled");
                }
                return Some("Not changed: administrator permission is required");
            }
        }
        OptCopilot => {
            if !aether_shell_core::takeover::win_components::set_disabled(aether_shell_core::takeover::win_components::WinComp::Copilot, on) || pc_switch(s) != on {
                return Some("Could not update Windows Copilot background setting.");
            }
        }
        OptWidgetsHost => {
            if !aether_shell_core::takeover::win_components::set_disabled(aether_shell_core::takeover::win_components::WinComp::WidgetsHost, on) || pc_switch(s) != on {
                return Some("Could not update Windows Widgets host setting.");
            }
        }
        OptPhoneLink => {
            if !aether_shell_core::takeover::win_components::set_disabled(aether_shell_core::takeover::win_components::WinComp::PhoneLink, on) || pc_switch(s) != on {
                return Some("Could not update Phone Link background setting.");
            }
        }
        OptRecall => {
            if !aether_shell_core::takeover::win_components::set_disabled(aether_shell_core::takeover::win_components::WinComp::Recall, on) || pc_switch(s) != on {
                return Some("Not changed: Windows Recall policy requires administrator permission");
            }
        }
        OptBingSearch => {
            if !aether_shell_core::takeover::win_components::set_disabled(aether_shell_core::takeover::win_components::WinComp::BingSearch, on) || pc_switch(s) != on {
                return Some("Could not update Windows Search web suggestions policy.");
            }
        }
        DynamicLock => {
            if let Err(msg) = super::win_parity::set_dynamic_lock(on) {
                return Some(msg);
            }
        }
        GameMode => {
            if let Err(msg) = super::win_parity::set_game_mode(on) {
                return Some(msg);
            }
        }
        GameBar => {
            if let Err(msg) = super::win_parity::set_game_bar(on) {
                return Some(msg);
            }
        }
        AutoPlay => {
            if let Err(msg) = super::win_parity::set_autoplay(on) {
                return Some(msg);
            }
        }
        UsbNotify => {
            if let Err(msg) = super::win_parity::set_usb_notify(on) {
                return Some(msg);
            }
        }
        AdId => {
            if let Err(msg) = super::win_parity::set_advertising_id(on) {
                return Some(msg);
            }
        }
        Consent(cap) => {
            if let Err(msg) = super::win_parity::set_consent(cap, on) {
                return Some(msg);
            }
        }
    }
    None
}

/// Programs read the new colors after this message.
fn tell_colors() {
    use windows::core::w;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE};
    // SAFETY: the text is a constant.
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ImmersiveColorSet").as_ptr() as isize)) };
}

/// Choices about the screen and sharing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PcChoice {
    RefreshRate,
    Orientation,
    Project,
    Nearby,
    /// 12 or 24 hours, and the first day of the week.
    Hours,
    FirstDay,
}

pub const TURN_OPTS: &[(&str, &str)] = &[("0", "Landscape"), ("1", "Portrait"), ("2", "Landscape, turned around"), ("3", "Portrait, turned around")];
pub const PROJECT_OPTS: &[(&str, &str)] = &[("0", "This screen only"), ("1", "The same on both"), ("2", "Extend"), ("3", "Second screen only")];
pub const NEARBY_OPTS: &[(&str, &str)] = &[("0", "Off"), ("1", "My devices only"), ("2", "Everyone nearby")];

/// The rates of the main screen. Read once, when the page is made.
pub fn rate_opts() -> &'static [(&'static str, &'static str)] {
    static OPTS: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    OPTS.get_or_init(|| {
        q::display_query()
            .avail_hz
            .iter()
            .map(|hz| {
                let v: &'static str = Box::leak(hz.to_string().into_boxed_str());
                (v, crate::lang::keep(Box::leak(format!("{hz} Hz").into_boxed_str())))
            })
            .collect()
    })
}

fn project_now() -> usize {
    match q::project_current_mode() {
        q::ProjectMode::Internal => 0,
        q::ProjectMode::Clone => 1,
        q::ProjectMode::Extend => 2,
        q::ProjectMode::External => 3,
    }
}

pub fn pc_choice(c: PcChoice) -> usize {
    match c {
        PcChoice::RefreshRate => {
            let now = q::display_query().hz.to_string();
            rate_opts().iter().position(|o| o.0 == now).unwrap_or(0)
        }
        PcChoice::Orientation => q::display_query().orientation.min(3) as usize,
        PcChoice::Project => project_now(),
        PcChoice::Nearby => q::nearby_level().min(2) as usize,
        PcChoice::Hours => super::clock::hours(),
        PcChoice::FirstDay => super::clock::first_day(),
    }
}

pub fn set_pc_choice(c: PcChoice, i: usize) -> String {
    let ok = match c {
        PcChoice::Hours => return super::clock::set_hours(i),
        PcChoice::FirstDay => return super::clock::set_first_day(i),
        PcChoice::RefreshRate => rate_opts().get(i).and_then(|o| o.0.parse().ok()).is_some_and(q::display_set_hz),
        PcChoice::Orientation => q::display_set_orientation(i as u32),
        PcChoice::Project => q::project_apply([q::ProjectMode::Internal, q::ProjectMode::Clone, q::ProjectMode::Extend, q::ProjectMode::External][i.min(3)]),
        PcChoice::Nearby => {
            q::nearby_set_level(i as u32);
            true
        }
    };
    if ok { "Changed".into() } else { "This screen could not be changed".into() }
}
