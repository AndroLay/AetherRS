//! aethershell: the entry point of the shell.

#![windows_subsystem = "windows"]

fn main() {
    aether_core::crash::install_crash_hook("aethershell");
    if std::env::args().any(|a| a.eq_ignore_ascii_case("--safe-mode")) {
        // v3.1 Watchdog Safe Mode contract: session-only runtime override (never mutates permanent
        // registry/settings.ini; external add-ons rejected and default Look forced in memory).
        aether_shell_core::addons::enable_runtime_safe_mode();
        aether_core::log::log("aethershell: started in --safe-mode (session runtime override; external add-ons paused, default Look active)");
    }
    aether_core::profile::settle();
    aether_core::text_edit::install();
    aether_core::lang::start();
    spawn_bg_auto_update();
    std::process::exit(aether_shell::shell::core_c4b::w_win_main());
}

/// Delegates the 12-hour GitHub Releases check to `aethersettings.exe --bg-auto-update` so `aethershell.exe`
/// stays lean and does not link the Settings model or updater client.
fn spawn_bg_auto_update() {
    use std::os::windows::process::CommandExt;
    let _ = std::thread::Builder::new().name("bg-upd".into()).stack_size(128 * 1024).spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(18));
        let enabled = aether_core::ini::IniStore::new()
            .get("shell", "autoupdate")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .map(|n| n != 0)
            .unwrap_or(true);
        if !enabled {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let last = aether_core::reg::get_string(aether_core::reg::OUR_KEY, "LastAutoUpdateCheck")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if now.saturating_sub(last) < 12 * 3600 {
            return;
        }
        let exe = aether_core::log::exe_dir().join("aethersettings.exe");
        if exe.is_file() {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new(exe)
                .arg("--bg-auto-update")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    });
}
