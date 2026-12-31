//! Starting with Windows, and starting the shell from here.

use std::path::Path;


use crate::aether_settings::model::kinds::ModuleMode;
use crate::aether_settings::model::processes::{
    explorer_taskbar_ready, invalidate_shell_cache, is_explorer_shell, is_process_running, stop_desktop_shell_only,
};
use crate::aether_settings::model::store::{install_dir, shell_running, Store};

pub(crate) fn start_aether_side_by_side(dir: &Path) -> String {
    let shell_exe = dir.join("aethershell.exe");
    if !shell_exe.is_file() {
        return format!("aethershell.exe not found in {}", dir.display());
    }
    aether_shell_core::takeover::to_windows::came_back(true);
    sync_startup_if_enabled();

    // If currently in Full Shell mode (Explorer stopped), restore Windows Explorer AND wait for
    // aetherboot.exe to finish exiting cleanly BEFORE clearing StopRequested or starting aethershell.
    // Otherwise aetherboot can treat the quick shell exit as a failed start and take over again.
    if !explorer_taskbar_ready() || is_process_running("aetherboot.exe") {
        let (_stopped, explorer_ok) = stop_desktop_shell_only(dir, false);
        if !explorer_ok {
            return "Could not bring back the Windows desktop for Side by Side mode".into();
        }
    }

    if shell_running() || is_process_running("aethershell.exe") {
        invalidate_shell_cache();
        return "AetherRS is already running Side by Side with Windows Explorer".into();
    }
    match std::process::Command::new(&shell_exe).current_dir(dir).spawn() {
        Ok(_) => {
            invalidate_shell_cache();
            "AetherRS started Side by Side with Windows Explorer".into()
        }
        Err(_) => "AetherRS could not be started".into(),
    }
}

pub(crate) const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub(crate) const RUN_VAL: &str = "AetherRS";

/// Pure helper: build the per-user `HKCU\...\Run\AetherRS` startup command line.
pub fn startup_command_for(dir: &Path, full_shell: bool) -> String {
    if full_shell {
        format!("\"{}\" --switch --login", dir.join("aetherboot.exe").display())
    } else {
        format!("\"{}\"", dir.join("aethershell.exe").display())
    }
}

/// Sync the existing `Run\AetherRS` startup entry when the user changes Shell mode.
pub fn sync_startup_if_enabled() {
    if crate::reg::get_string(RUN_KEY, RUN_VAL).is_some() {
        let dir = install_dir();
        let _ = set_startup_enabled(true, &dir);
    }
}

pub(crate) fn startup_enabled() -> bool {
    crate::reg::get_string(RUN_KEY, RUN_VAL).is_some_and(|v| !v.trim().is_empty())
        || crate::reg::get_string(RUN_KEY, "AetherRSTriggers").is_some_and(|v| !v.trim().is_empty())
}

pub(crate) fn set_startup_enabled(enable: bool, dir: &Path) -> String {
    if !enable {
        aether_shell_core::takeover::logon_task::remove(); // without the Run entry it would do nothing anyway
        crate::reg::delete_value(RUN_KEY, "AetherRSTriggers");
        if crate::reg::delete_value(RUN_KEY, RUN_VAL) {
            return "AetherRS no longer starts when you sign in".into();
        }
        return "AetherRS does not start when you sign in".into();
    }
    let store = Store::new();
    if store.get("shell", "shell_mode").is_some_and(|v| v.trim().eq_ignore_ascii_case("appsonly")) {
        crate::reg::delete_value(RUN_KEY, RUN_VAL);
        aether_shell_core::takeover::logon_task::remove();
        aether_shell_core::takeover::apps_triggers::sync(dir, true);
        return "Apps-only triggers start when you sign in".into();
    }
    let full = ModuleMode::from_ini(store.get("shell", "shell_mode").as_deref()) == ModuleMode::Replace;
    let exe = dir.join(if full { "aetherboot.exe" } else { "aethershell.exe" });
    if !exe.is_file() {
        return format!("{} not found in {}", exe.file_name().and_then(|n| n.to_str()).unwrap_or("AetherRS"), dir.display());
    }
    let cmd = startup_command_for(dir, full);
    if crate::reg::set_string(RUN_KEY, RUN_VAL, &cmd) {
        if let Err(e) = aether_shell_core::takeover::logon_task::create(dir) {
            crate::log::log(&format!("sign-in task: {e}; AetherRS starts with the other startup programs"));
        }
        if full {
            "AetherRS starts when you sign in".into()
        } else {
            "AetherRS starts beside Windows when you sign in".into()
        }
    } else {
        "The start with Windows could not be changed".into()
    }
}

pub(crate) fn start_aether_shell(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if (shell_running() || is_process_running("aethershell.exe")) && !is_explorer_shell() {
        return "AetherRS is running already".into();
    }
    aether_shell_core::takeover::to_windows::came_back(true);
    sync_startup_if_enabled();

    // Seed lightweight Windows background host trimming on first run (honors explicit user edits).
    let store = Store::new();
    if store.get("shell", "stopHosts").is_none() {
        let _ = store.set("shell", "stopHosts", Some(DEFAULT_STOP_HOSTS));
    }
    let _ = crate::reg::delete_value(crate::reg::OUR_KEY, "StopRequested");

    // Start background Resource Governor if configured and not already running.
    let gov_exe = dir.join("aethergov.exe");
    let gov_cfg = crate::gov_logic::GovernorConfig::load_from_ini(&dir.join("settings.ini"));
    if gov_exe.is_file()
        && gov_cfg.profile != crate::gov_logic::GovernorProfile::Off
        && !is_process_running("aethergov.exe")
    {
        let started = std::process::Command::new(&gov_exe).args(["run", "--hidden"]).current_dir(dir).creation_flags(CREATE_NO_WINDOW).spawn();
        aether_core::save::noted("aethergov.exe", started);
    }

    // Prefer aetherboot.exe in Full Shell mode so Explorer and redundant Windows background hosts
    // are replaced cleanly for maximum RAM savings.
    let boot_exe = dir.join("aetherboot.exe");
    if boot_exe.is_file() {
        let arg = if is_explorer_shell() { "--switch" } else { "--no-startup" };
        return match std::process::Command::new(&boot_exe).arg(arg).current_dir(dir).spawn() {
            Ok(_) => "AetherRS is taking over the desktop…".into(),
            Err(_) => "AetherRS could not be started".into(),
        };
    }

    let shell_exe = dir.join("aethershell.exe");
    if !shell_exe.is_file() {
        return format!("aethershell.exe not found in {}", dir.display());
    }
    match std::process::Command::new(&shell_exe).current_dir(dir).spawn() {
        Ok(_) => "AetherRS started".into(),
        Err(_) => "AetherRS could not be started".into(),
    }
}

pub(crate) const DEFAULT_STOP_HOSTS: &str =
    "SearchHost.exe,StartMenuExperienceHost.exe,ShellExperienceHost.exe,ShellHost.exe,CrossDeviceResume.exe,AppActions.exe";
