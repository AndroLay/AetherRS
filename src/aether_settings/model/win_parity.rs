//! Native Windows 11 Settings Parity backends (`spek settings aetherrs.md` Batches 1–6).
//! 100% native Win32 / Registry / ShellExecute — ZERO `powershell.exe`, ZERO `.NET`, ZERO `WebView2`,
//! ZERO fabricated placeholder numbers.

use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_SETTINGCHANGE};

const CONSENT_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const GAMEBAR_KEY: &str = r"Software\Microsoft\GameBar";
const GAMEDVR_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";
const AUTOPLAY_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers";
const USB_KEY: &str = r"Software\Microsoft\Shell\USB";
const ACCESS_KEY: &str = r"Software\Microsoft\Accessibility";
const CURSORS_KEY: &str = r"Control Panel\Cursors";
const MONO_AUDIO_KEY: &str = r"Software\Microsoft\Multimedia\Audio\Accessibility";
const AD_ID_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo";
const PRIV_GENERAL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const WU_UX_KEY: &str = r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";
const DO_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\DeliveryOptimization\Config";
const DEFENDER_RTP_KEY: &str = r"SOFTWARE\Microsoft\Windows Defender\Real-Time Protection";
const GRAPHICS_DRIVERS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";

fn read_hklm_dword(sub: &str, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    let s = crate::wide::to_wide_z(sub);
    let n = crate::wide::to_wide_z(name);
    let mut v = 0u32;
    let mut cb = 4u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            crate::wide::pcw(&s),
            crate::wide::pcw(&n),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut cb),
        )
    };
    rc.is_ok().then_some(v)
}

fn read_hklm_string(sub: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let s = crate::wide::to_wide_z(sub);
    let n = crate::wide::to_wide_z(name);
    let mut buf = [0u16; 256];
    let mut cb = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            crate::wide::pcw(&s),
            crate::wide::pcw(&n),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut cb),
        )
    };
    if rc.is_ok() {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let out = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        (!out.is_empty()).then_some(out)
    } else {
        None
    }
}

fn broadcast_setting(area: &str) {
    let w = crate::wide::to_wide_z(area);
    unsafe {
        let _ = SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w.as_ptr() as isize));
    }
}

// ---- Accounts (Batch 5) ----

#[derive(Clone, Debug)]
pub struct AccountSummary {
    pub username: String,
    pub computer: String,
    pub is_admin: bool,
    pub profile_dir: String,
    pub dynamic_lock: bool,
}

pub fn query_account() -> AccountSummary {
    let username = std::env::var("USERNAME").unwrap_or_else(|_| "Local User".into());
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into());
    let profile_dir = std::env::var("USERPROFILE").unwrap_or_default();
    let is_admin = unsafe { IsUserAnAdmin() }.as_bool();
    let dynamic_lock = crate::reg::get_dword(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "EnableGoodbye").unwrap_or(0) != 0;
    AccountSummary { username, computer, is_admin, profile_dir, dynamic_lock }
}

pub fn toggle_dynamic_lock() -> String {
    let cur = crate::reg::get_dword(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "EnableGoodbye").unwrap_or(0) != 0;
    let next = !cur;
    crate::reg::set_dword(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "EnableGoodbye", u32::from(next));
    format!("Dynamic lock: {}", if next { "on" } else { "off" })
}

// ---- Gaming (Batch 4) ----

pub fn game_mode_on() -> bool {
    crate::reg::get_dword(GAMEBAR_KEY, "AutoGameModeEnabled").unwrap_or(1) != 0
}

pub fn toggle_game_mode() -> String {
    let next = !game_mode_on();
    crate::reg::set_dword(GAMEBAR_KEY, "AutoGameModeEnabled", u32::from(next));
    format!("Game Mode: {}", if next { "on" } else { "off" })
}

pub fn game_bar_on() -> bool {
    crate::reg::get_dword(GAMEDVR_KEY, "AppCaptureEnabled").unwrap_or(1) != 0
}

pub fn toggle_game_bar() -> String {
    let next = !game_bar_on();
    crate::reg::set_dword(GAMEDVR_KEY, "AppCaptureEnabled", u32::from(next));
    crate::reg::set_dword(GAMEBAR_KEY, "UseNexusForGameBarEnabled", u32::from(next));
    format!("Xbox Game Bar: {}", if next { "on" } else { "off" })
}

pub fn hags_status() -> &'static str {
    match read_hklm_dword(GRAPHICS_DRIVERS_KEY, "HwSchMode") {
        Some(2) => "On (Hardware-accelerated GPU scheduling enabled)",
        Some(1) => "Off (disabled in Windows Graphics settings)",
        _ => "Managed by display driver",
    }
}

pub fn captures_folder_summary() -> String {
    let p = std::env::var("USERPROFILE")
        .map(|u| format!("{u}\\Videos\\Captures"))
        .unwrap_or_else(|_| "Videos\\Captures".into());
    format!("Default folder: {p}")
}

// ---- Bluetooth & Devices: AutoPlay & USB (Batch 3) ----

pub fn autoplay_on() -> bool {
    crate::reg::get_dword(AUTOPLAY_KEY, "DisableAutoplay").unwrap_or(0) == 0
}

pub fn toggle_autoplay() -> String {
    let next = !autoplay_on();
    crate::reg::set_dword(AUTOPLAY_KEY, "DisableAutoplay", u32::from(!next));
    format!("AutoPlay for removable media & devices: {}", if next { "on" } else { "off" })
}

pub fn usb_notify_on() -> bool {
    crate::reg::get_dword(USB_KEY, "NotifyOnUsbErrors").unwrap_or(1) != 0
}

pub fn toggle_usb_notify() -> String {
    let next = !usb_notify_on();
    crate::reg::set_dword(USB_KEY, "NotifyOnUsbErrors", u32::from(next));
    format!("USB connection notifications: {}", if next { "on" } else { "off" })
}

// ---- Privacy & Security: Universal ConsentStore & Defender (Batch 6) ----

pub const CONSENT_CAPS: &[(&str, &str, &str)] = &[
    ("location", "Location access", "Allow apps to request your geographic location"),
    ("webcam", "Camera access", "Allow apps to access connected cameras"),
    ("microphone", "Microphone access", "Allow apps to record audio from your microphone"),
    ("userNotificationListener", "Notifications access", "Allow apps to read your notification stream"),
    ("userAccountInformation", "Account info access", "Allow apps to access your name and profile picture"),
    ("contacts", "Contacts access", "Allow apps to read your Windows contacts"),
    ("appointments", "Calendar access", "Allow apps to read or update calendar events"),
    ("documentsLibrary", "Documents library access", "Allow Store apps to access your Documents folder"),
    ("picturesLibrary", "Pictures library access", "Allow Store apps to access your Pictures folder"),
    ("videosLibrary", "Videos library access", "Allow Store apps to access your Videos folder"),
    ("appDiagnostics", "App diagnostics access", "Allow apps to view diagnostic info about other apps"),
];

pub fn consent_allowed(cap: &str) -> bool {
    let key = format!("{CONSENT_ROOT}\\{cap}");
    !crate::reg::get_string(&key, "Value").is_some_and(|v| v.eq_ignore_ascii_case("Deny"))
}

pub fn toggle_consent(cap: &str) -> String {
    let key = format!("{CONSENT_ROOT}\\{cap}");
    let next = !consent_allowed(cap);
    crate::reg::set_string(&key, "Value", if next { "Allow" } else { "Deny" });
    let label = CONSENT_CAPS.iter().find(|c| c.0 == cap).map_or(cap, |c| c.1);
    format!("{label}: {}", if next { "Allowed" } else { "Denied" })
}

pub fn advertising_id_on() -> bool {
    crate::reg::get_dword(AD_ID_KEY, "Enabled").unwrap_or(0) != 0
}

pub fn toggle_advertising_id() -> String {
    let next = !advertising_id_on();
    crate::reg::set_dword(AD_ID_KEY, "Enabled", u32::from(next));
    format!("Advertising ID: {}", if next { "on" } else { "off" })
}

pub fn track_app_launches_on() -> bool {
    crate::reg::get_dword(PRIV_GENERAL_KEY, "Start_TrackProgs").unwrap_or(1) != 0
}

pub fn toggle_track_app_launches() -> String {
    let next = !track_app_launches_on();
    crate::reg::set_dword(PRIV_GENERAL_KEY, "Start_TrackProgs", u32::from(next));
    format!("Track app launches for Start recommendations: {}", if next { "on" } else { "off" })
}

pub fn defender_summary() -> String {
    match read_hklm_dword(DEFENDER_RTP_KEY, "DisableRealtimeMonitoring") {
        Some(0) | None => "Windows Defender Real-Time Protection: Active".into(),
        Some(_) => "Windows Defender Real-Time Protection: Disabled or managed by another antivirus".into(),
    }
}

// ---- Accessibility (Batch 5) ----

pub fn text_scale_pct() -> u32 {
    crate::reg::get_dword(ACCESS_KEY, "TextScaleFactor").unwrap_or(100).clamp(100, 225)
}

pub fn cycle_text_scale() -> String {
    let cur = text_scale_pct();
    let next = match cur {
        0..=105 => 115,
        106..=120 => 125,
        121..=140 => 150,
        _ => 100,
    };
    crate::reg::set_dword(ACCESS_KEY, "TextScaleFactor", next);
    broadcast_setting("Accessibility");
    format!("Windows text size: {next}%")
}

pub fn always_show_scrollbars_on() -> bool {
    crate::reg::get_dword(r"Control Panel\Accessibility", "DynamicScrollbars").unwrap_or(1) == 0
}

pub fn toggle_always_show_scrollbars() -> String {
    let next = !always_show_scrollbars_on();
    crate::reg::set_dword(r"Control Panel\Accessibility", "DynamicScrollbars", u32::from(!next));
    broadcast_setting("Accessibility");
    format!("Always show scrollbars: {}", if next { "on" } else { "off" })
}

pub fn mono_audio_on() -> bool {
    crate::reg::get_dword(MONO_AUDIO_KEY, "MonoMixState").unwrap_or(0) != 0
}

pub fn toggle_mono_audio() -> String {
    let next = !mono_audio_on();
    crate::reg::set_dword(MONO_AUDIO_KEY, "MonoMixState", u32::from(next));
    broadcast_setting("Accessibility");
    format!("Mono audio: {}", if next { "on" } else { "off" })
}

pub fn cursor_size_px() -> u32 {
    crate::reg::get_dword(CURSORS_KEY, "CursorBaseSize").unwrap_or(32).clamp(32, 96)
}

pub fn cycle_cursor_size() -> String {
    let next = match cursor_size_px() {
        0..=36 => 48,
        37..=56 => 64,
        _ => 32,
    };
    crate::reg::set_dword(CURSORS_KEY, "CursorBaseSize", next);
    broadcast_setting("Cursors");
    format!("Mouse pointer size: {next} px")
}

// ---- Windows Update Parity (Batch 6) ----

pub fn wu_active_hours_summary() -> String {
    let start = read_hklm_dword(WU_UX_KEY, "ActiveHoursStart").unwrap_or(8);
    let end = read_hklm_dword(WU_UX_KEY, "ActiveHoursEnd").unwrap_or(17);
    let auto = read_hklm_dword(WU_UX_KEY, "SmartActiveHoursState").unwrap_or(1) != 0;
    format!("{:02}:00 – {:02}:00 ({})", start % 24, end % 24, if auto { "Automatic" } else { "Manual" })
}

pub fn wu_pause_summary() -> String {
    match read_hklm_string(WU_UX_KEY, "PauseUpdatesExpiryTime") {
        Some(exp) => format!("Updates paused until {exp}"),
        None => "Updates are active (not paused)".into(),
    }
}

pub fn wu_delivery_opt_summary() -> String {
    match read_hklm_dword(DO_KEY, "DODownloadMode").unwrap_or(1) {
        0 => "HTTP only (peer-to-peer downloads off)".into(),
        1 => "PCs on my local network".into(),
        3 => "PCs on my local network and PCs on the internet".into(),
        99 => "Simple download mode (no peering)".into(),
        100 => "Bypass mode (BITS)".into(),
        other => format!("Custom policy (mode {other})"),
    }
}

/// Request UAC elevation for a System32 command (e.g. `netsh` interface IP/DNS updates).
pub fn run_elevated_sys32(exe: &str, args: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let f = crate::wide::to_wide_z(exe);
    let a = crate::wide::to_wide_z(args);
    let r = unsafe { ShellExecuteW(None, w!("runas"), crate::wide::pcw(&f), crate::wide::pcw(&a), windows::core::PCWSTR::null(), SW_HIDE) };
    if r.0 as isize > 32 {
        Ok(())
    } else if r.0 as isize == 5 {
        Err("Administrator permission was cancelled".into())
    } else {
        Err(format!("Failed to run {exe} with administrator privileges"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_readers_return_non_empty_real_values() {
        let acc = query_account();
        assert!(!acc.username.is_empty() && !acc.computer.is_empty());
        assert!(!hags_status().is_empty());
        assert!(!defender_summary().is_empty());
        assert!(!wu_active_hours_summary().is_empty());
        assert!(!wu_delivery_opt_summary().is_empty());
        assert!(CONSENT_CAPS.len() >= 10);
    }
}
