//! Opt-in control of optional built-in Windows components for `Settings > Power & system > Save memory` (N1–N5).
//!
//! Principles:
//! - Strictly opt-in and non-destructive: never uninstalls Windows packages or deletes system files, never forces UAC.
//! - Before changing any HKCU policy, records the original Windows value in `HKCU\Software\AetherRS\OrigWinComponents`
//!   so restoring never enables a component that was already off originally (N1).
//! - Combines official HKCU policies (preventing respawn) with `stopHosts` whitelist entries (0 RAM / 0% CPU, N3).
//! - Uninstall restores all modified components silently; temporary Switch to Windows asks once only if modified (N5).

use crate::reg::{self, OUR_KEY};

/// Subkey under HKCU where AetherRS stores original pre-change values for reversible restore.
const ORIG_KEY: &str = r"Software\AetherRS\OrigWinComponents";
const MISSING_SENTINEL: &str = "missing";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WinComp {
    Copilot,
    WidgetsHost,
    PhoneLink,
    Recall,
    BingSearch,
}

pub const ALL_COMPS: [WinComp; 5] = [
    WinComp::Copilot,
    WinComp::WidgetsHost,
    WinComp::PhoneLink,
    WinComp::Recall,
    WinComp::BingSearch,
];

struct PolicySpec {
    key: &'static str,
    val: &'static str,
    off_dword: u32,
    tag: &'static str,
}

struct CompSpec {
    id: &'static str,
    stop_host: Option<&'static str>,
    policies: &'static [PolicySpec],
}

const COPILOT_POLICIES: &[PolicySpec] = &[PolicySpec {
    key: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    val: "ShowCopilotButton",
    off_dword: 0,
    tag: "copilot_btn",
}];

const PHONE_POLICIES: &[PolicySpec] = &[
    PolicySpec {
        key: r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications\Microsoft.YourPhone_8wekyb3d8bbwe",
        val: "Disabled",
        off_dword: 1,
        tag: "phonelink_dis",
    },
    PolicySpec {
        key: r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications\Microsoft.YourPhone_8wekyb3d8bbwe",
        val: "DisabledByUser",
        off_dword: 1,
        tag: "phonelink_user",
    },
];

const RECALL_POLICIES: &[PolicySpec] = &[PolicySpec {
    key: r"Software\Policies\Microsoft\Windows\WindowsAI",
    val: "DisableAIDataAnalysis",
    off_dword: 1,
    tag: "recall_policy",
}];

const BING_POLICIES: &[PolicySpec] = &[
    PolicySpec {
        key: r"Software\Microsoft\Windows\CurrentVersion\Search",
        val: "BingSearchEnabled",
        off_dword: 0,
        tag: "bing_search",
    },
    PolicySpec {
        key: r"Software\Microsoft\Windows\CurrentVersion\Search",
        val: "CortanaConsent",
        off_dword: 0,
        tag: "bing_cortana",
    },
];

fn spec(c: WinComp) -> CompSpec {
    match c {
        WinComp::Copilot => CompSpec { id: "copilot", stop_host: Some("Copilot.exe"), policies: COPILOT_POLICIES },
        WinComp::WidgetsHost => CompSpec { id: "widgets_host", stop_host: Some("WidgetService.exe"), policies: &[] },
        WinComp::PhoneLink => CompSpec { id: "phonelink", stop_host: Some("PhoneExperienceHost.exe"), policies: PHONE_POLICIES },
        WinComp::Recall => CompSpec { id: "recall", stop_host: None, policies: RECALL_POLICIES },
        WinComp::BingSearch => CompSpec { id: "bing_search", stop_host: None, policies: BING_POLICIES },
    }
}

fn ini_stop_has(host: &str) -> bool {
    let raw = aether_core::ini::IniStore::new().get("shell", "stopHosts").unwrap_or_default();
    raw.split([',', ';']).any(|s| s.trim().eq_ignore_ascii_case(host))
}

fn ini_stop_set(host: &str, add: bool) {
    const DEFAULT_STOP_HOSTS: &str =
        "SearchHost.exe,StartMenuExperienceHost.exe,ShellExperienceHost.exe,ShellHost.exe,CrossDeviceResume.exe,AppActions.exe";
    let store = aether_core::ini::IniStore::new();
    let raw = store.get("shell", "stopHosts").unwrap_or_else(|| DEFAULT_STOP_HOSTS.to_string());
    let mut parts: Vec<String> = raw
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(host))
        .map(str::to_string)
        .collect();
    if add {
        parts.push(host.to_string());
    }
    let _ = store.set("shell", "stopHosts", &parts.join(","));
}

/// Snapshot original Windows policy values once before AetherRS modifies a component (N1).
fn snapshot_if_needed(c: WinComp) {
    let sp = spec(c);
    let marker = format!("owned_{}", sp.id);
    if reg::get_string(ORIG_KEY, &marker).is_some() {
        return;
    }
    for p in sp.policies {
        let orig = match reg::get_dword(p.key, p.val) {
            Some(v) => v.to_string(),
            None => MISSING_SENTINEL.to_string(),
        };
        let _ = reg::set_string(ORIG_KEY, p.tag, &orig);
    }
    let _ = reg::set_string(ORIG_KEY, &marker, "1");
}

/// True when AetherRS currently has this optional component turned off.
pub fn is_disabled(c: WinComp) -> bool {
    let sp = spec(c);
    let host_off = sp.stop_host.is_some_and(ini_stop_has);
    if sp.policies.is_empty() {
        return host_off;
    }
    let pol_off = sp.policies.iter().all(|p| reg::get_dword(p.key, p.val) == Some(p.off_dword));
    pol_off || host_off
}

/// Opt-in toggle for an optional Windows component (N2/N3).
/// `disable = true` turns the component off cleanly; `disable = false` restores its original pre-AetherRS state.
/// Returns `false` if Windows denied writing the required policy key (e.g. admin-protected `Policies` key).
pub fn set_disabled(c: WinComp, disable: bool) -> bool {
    let mut ok = true;
    if disable {
        snapshot_if_needed(c);
        let sp = spec(c);
        for p in sp.policies {
            if !reg::set_dword(p.key, p.val, p.off_dword) {
                ok = false;
            }
        }
        if let Some(h) = sp.stop_host {
            ini_stop_set(h, true);
        }
        if !ok && sp.stop_host.is_none() {
            restore(c);
            return false;
        }
    } else {
        restore(c);
    }
    aether_core::app_frame::broadcast_settings_changed();
    ok || spec(c).stop_host.is_some()
}

/// Restore one optional component to its recorded pre-AetherRS state (never turns on what was originally off).
pub fn restore(c: WinComp) {
    let sp = spec(c);
    let marker = format!("owned_{}", sp.id);
    if reg::get_string(ORIG_KEY, &marker).is_some() {
        for p in sp.policies {
            match reg::get_string(ORIG_KEY, p.tag).as_deref() {
                Some(MISSING_SENTINEL) | None => {
                    let _ = reg::delete_value(p.key, p.val);
                }
                Some(num) => {
                    if let Ok(v) = num.parse::<u32>() {
                        let _ = reg::set_dword(p.key, p.val, v);
                    }
                }
            }
            let _ = reg::delete_value(ORIG_KEY, p.tag);
        }
        let _ = reg::delete_value(ORIG_KEY, &marker);
    }
    if let Some(h) = sp.stop_host {
        ini_stop_set(h, false);
    }
}

/// True only if the user explicitly opted in to disable at least one optional Windows component via AetherRS (N5).
pub fn any_modified_by_aether() -> bool {
    ALL_COMPS.iter().any(|&c| {
        let sp = spec(c);
        let owned = reg::get_string(ORIG_KEY, &format!("owned_{}", sp.id)).is_some();
        owned || sp.stop_host.is_some_and(ini_stop_has)
    })
}

/// Silently restore every AetherRS-modified optional Windows component to its recorded original state (N5).
pub fn restore_all_to_original() {
    for c in ALL_COMPS {
        restore(c);
    }
    let _ = reg::delete_value(OUR_KEY, "OrigWinComponents");
}

/// Parse an original-state snapshot string into `Option<u32>` (unit-testable helper).
pub fn parse_snapshot_value(raw: &str) -> Option<u32> {
    if raw == MISSING_SENTINEL {
        None
    } else {
        raw.parse::<u32>().ok()
    }
}

/// Fast non-spawning check for whether a Windows AppX package directory prefix exists under
/// `%LOCALAPPDATA%\Packages`.
fn has_local_appx_prefix(prefix: &str) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let pkg_dir = std::path::PathBuf::from(local).join("Packages");
    let Ok(rd) = std::fs::read_dir(pkg_dir) else {
        return false;
    };
    let low = prefix.to_ascii_lowercase();
    for ent in rd.flatten() {
        if let Some(name) = ent.file_name().to_str() {
            if name.to_ascii_lowercase().starts_with(&low) {
                return true;
            }
        }
    }
    false
}

/// Read Windows OS build number from HKLM without spawning any process.
fn os_build_number() -> u32 {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let sub: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0".encode_utf16().collect();
    let val: Vec<u16> = "CurrentBuildNumber\0".encode_utf16().collect();
    let mut buf = [0u16; 32];
    let mut cb = (buf.len() * 2) as u32;
    // SAFETY: fixed stack buffer; `cb` passes exact byte length.
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut cb),
        )
    }
    .is_ok();
    if !ok {
        return 0;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().parse::<u32>().unwrap_or(0)
}

/// Best-effort, zero-spawn detection of whether an optional Windows component is actually
/// present on this OS build/PC (0.8.0 Batch F).
pub fn is_present_on_os(c: WinComp) -> bool {
    match c {
        WinComp::Copilot => {
            has_local_appx_prefix("Microsoft.Copilot_")
                || has_local_appx_prefix("Microsoft.Windows.Copilot")
                || reg::get_dword(
                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                    "ShowCopilotButton",
                )
                .is_some()
        }
        WinComp::WidgetsHost => {
            has_local_appx_prefix("MicrosoftWindows.Client.WebExperience_")
                || std::env::var_os("SystemRoot").is_some_and(|sr| {
                    std::path::PathBuf::from(sr)
                        .join("SystemApps")
                        .join("MicrosoftWindows.Client.WebExperience_cw5n1h2txyewy")
                        .exists()
                })
        }
        WinComp::PhoneLink => {
            has_local_appx_prefix("Microsoft.YourPhone_")
                || reg::get_dword(
                    r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications\Microsoft.YourPhone_8wekyb3d8bbwe",
                    "Disabled",
                )
                .is_some()
        }
        WinComp::Recall => {
            let build = os_build_number();
            if build < 26100 {
                return false;
            }
            let local_ai = std::env::var_os("LOCALAPPDATA")
                .is_some_and(|l| std::path::PathBuf::from(l).join("CoreAIPlatform.00").exists());
            let sys_ai = std::env::var_os("SystemRoot")
                .is_some_and(|sr| std::path::PathBuf::from(sr).join("System32\\AIXHost.exe").exists());
            local_ai || sys_ai
        }
        WinComp::BingSearch => true,
    }
}

/// Honest, user-facing description note including real OS presence status.
pub fn presence_note(c: WinComp) -> &'static str {
    let present = is_present_on_os(c);
    match (c, present) {
        (WinComp::Copilot, true) => {
            "Detected on this PC. Stops Copilot.exe and sets reversible HKCU policy without uninstalling it"
        }
        (WinComp::Copilot, false) => {
            "Not detected on this PC. Enabling still keeps a reversible HKCU guard if Windows adds Copilot later"
        }
        (WinComp::WidgetsHost, true) => {
            "Detected on this PC. Stops WidgetService.exe while AetherRS runs (reversible)"
        }
        (WinComp::WidgetsHost, false) => {
            "Not detected on this PC. Enabling keeps WidgetService.exe on the stopHosts guard list"
        }
        (WinComp::PhoneLink, true) => {
            "Detected on this PC. Stops PhoneExperienceHost.exe and background launch without uninstalling Phone Link"
        }
        (WinComp::PhoneLink, false) => {
            "Not detected on this PC. Enabling keeps Phone Link background policy disabled if installed later"
        }
        (WinComp::Recall, true) => {
            "Detected on this PC (24H2+ Windows AI). Sets reversible HKCU DisableAIDataAnalysis policy"
        }
        (WinComp::Recall, false) => {
            "Not installed on this PC (requires Windows 11 24H2 Copilot+ PC). Toggle still writes HKCU policy guard"
        }
        (WinComp::BingSearch, _) => {
            "Available on Windows 11. Stops Bing web suggestions and feed queries in Windows Search (reversible HKCU policy)"
        }
    }
}
