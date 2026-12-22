//! System control actions: power plans, display metrics, master audio mute, wireless radios, and shell open.

use crate::wide::{pcw, to_wide_z};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
pub fn parse_active_power_plan(raw: &str) -> Option<String> {
    let start = raw.find('(')?;
    let end = raw[start + 1..].find(')')?;
    let name = raw[start + 1..start + 1 + end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

pub(super) fn query_power_status() -> String {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut sps = SYSTEM_POWER_STATUS::default();
    let bat = if unsafe { GetSystemPowerStatus(&mut sps) }.is_ok() {
        if sps.BatteryFlag == 128 || sps.BatteryLifePercent == 255 {
            "AC power (desktop / no battery)".to_string()
        } else {
            let ac = if sps.ACLineStatus == 1 { "charging / plugged in" } else { "on battery" };
            format!("{}% ({ac})", sps.BatteryLifePercent)
        }
    } else {
        "Power status unavailable".to_string()
    };

    let plan = std::process::Command::new("powercfg")
        .args(["/getactivescheme"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .and_then(|o| parse_active_power_plan(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_else(|| "Unknown".into());

    format!("Power: {bat} | Plan: {plan}")
}

pub(super) fn set_power_plan(plan: &str) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (guid, label) = match plan {
        "high" => ("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", "High performance"),
        "saver" => ("a1841308-3541-4fab-bc81-f71556f20b4a", "Power saver"),
        _ => ("381b4222-f694-41f0-9685-ff5bb260df2e", "Balanced"),
    };
    let run = |args: &[&str]| std::process::Command::new("powercfg").args(args).creation_flags(CREATE_NO_WINDOW).output();
    let activate = |g: &str| run(&["/setactive", g]).is_ok_and(|o| o.status.success());
    // Some PCs have this plan under another ID, so look it up by name when the standard ID fails.
    let ok = activate(guid)
        || run(&["/list"]).ok().is_some_and(|o| {
            let list = String::from_utf8_lossy(&o.stdout).into_owned();
            list.lines()
                .find(|l| l.contains(&format!("({label})")))
                .and_then(|l| l.split_whitespace().find(|w| w.len() == 36 && w.matches('-').count() == 4))
                .is_some_and(|g| activate(g))
        });
    if ok {
        format!("Power mode: {label}")
    } else {
        format!("This PC doesn't offer {label}")
    }
}

pub(super) fn query_display_info() -> String {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool();
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let pct = (dpi * 100) / 96;
    if ok {
        format!("Primary display: {}x{} @ {} Hz ({pct}% DPI)", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency)
    } else {
        format!("Display DPI scaling: {pct}%")
    }
}

pub(super) fn toggle_master_mute() -> String {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return "Audio endpoint enumerator unavailable".into();
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return "No default audio output device".into();
        };
        let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return "Audio volume control unavailable".into();
        };
        let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let next = !muted;
        let _ = vol.SetMute(next, std::ptr::null());
        let pct = (vol.GetMasterVolumeLevelScalar().unwrap_or(0.0) * 100.0).round() as i32;
        if next {
            format!("Audio muted (level {pct}%)")
        } else {
            format!("Audio unmuted (level {pct}%)")
        }
    }
}

pub(super) fn toggle_radio(kind: &str) -> String {
    use windows::Devices::Radios::{Radio, RadioKind, RadioState};
    let want = if kind == "wifi" { RadioKind::WiFi } else { RadioKind::Bluetooth };
    let Ok(op) = Radio::GetRadiosAsync() else {
        return format!("Could not query {kind} radios");
    };
    let Ok(list) = op.get() else {
        return format!("Could not read {kind} radio list");
    };
    let n = list.Size().unwrap_or(0);
    for i in 0..n {
        if let Ok(r) = list.GetAt(i) {
            if r.Kind().ok() == Some(want) {
                let on = r.State().ok() == Some(RadioState::On);
                let next = if on { RadioState::Off } else { RadioState::On };
                if let Ok(set_op) = r.SetStateAsync(next) {
                    let _ = set_op.get();
                    let lbl = if kind == "wifi" { "Wi-Fi" } else { "Bluetooth" };
                    return format!("{lbl} turned {}", if on { "off" } else { "on" });
                }
            }
        }
    }
    format!("No {kind} radio adapter found")
}

pub(super) fn open(target: &str) {
    let f = to_wide_z(target);
    // SAFETY: NUL-terminated strings live for the duration of the call.
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None::<HWND>,
            w!("open"),
            pcw(&f),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

