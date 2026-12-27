//! What Quick Settings can switch, as rows of Settings: both use the same functions, so they always say the same.

use super::schema::LiveChoiceId;
use crate::shell::{qs_link, qs_ops as q};

/// Switches of this PC that Windows keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
        OptCopilot => crate::win_components::is_disabled(crate::win_components::WinComp::Copilot),
        OptWidgetsHost => crate::win_components::is_disabled(crate::win_components::WinComp::WidgetsHost),
        OptPhoneLink => crate::win_components::is_disabled(crate::win_components::WinComp::PhoneLink),
        OptRecall => crate::win_components::is_disabled(crate::win_components::WinComp::Recall),
        OptBingSearch => crate::win_components::is_disabled(crate::win_components::WinComp::BingSearch),
    }
}

/// What to say when it could not be changed.
pub fn set_pc_switch(s: PcSwitch, on: bool) -> Option<&'static str> {
    if pc_switch(s) == on {
        return None;
    }
    match s {
        Hotspot => qs_link::hotspot_set(on),
        DarkWindows => {
            for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
                crate::reg::set_dword(LOOK, name, u32::from(!on));
            }
            tell_colors();
        }
        EnergySaver => {
            if !q::apply_battery_saver(on) {
                return Some("Energy saver could not be changed");
            }
        }
        Quiet => q::dnd_set(on),
        Magnifier => q::acc_toggle_magnifier(),
        ColorFilter => q::acc_toggle_color_filter(),
        Contrast => q::acc_toggle_high_contrast(),
        Narrator => q::acc_toggle_narrator(),
        StickyKeys => q::acc_toggle_sticky_keys(),
        MonoAudio => q::acc_toggle_mono_audio(),
        Captions => {
            q::toggle_live_captions();
        }
        AutoClock => {
            super::clock::set_automatic(on);
            if pc_switch(s) != on {
                return Some("Not changed: this needs an administrator");
            }
        }
        OptCopilot => {
            crate::win_components::set_disabled(crate::win_components::WinComp::Copilot, on);
        }
        OptWidgetsHost => {
            crate::win_components::set_disabled(crate::win_components::WinComp::WidgetsHost, on);
        }
        OptPhoneLink => {
            crate::win_components::set_disabled(crate::win_components::WinComp::PhoneLink, on);
        }
        OptRecall => {
            if !crate::win_components::set_disabled(crate::win_components::WinComp::Recall, on) {
                return Some("Not changed: Windows Recall policy requires administrator permission");
            }
        }
        OptBingSearch => {
            crate::win_components::set_disabled(crate::win_components::WinComp::BingSearch, on);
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
