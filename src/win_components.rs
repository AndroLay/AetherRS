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
    crate::aether_settings::model::notify_shell();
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
