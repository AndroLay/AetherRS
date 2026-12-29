//! aethershell: the entry point of the shell.

#![windows_subsystem = "windows"]

fn main() {
    aether_rs::crash::install_crash_hook("aethershell");
    if std::env::args().any(|a| a.eq_ignore_ascii_case("--safe-mode")) {
        let _ = aether_rs::addons::set_safe_mode(true);
        aether_rs::log::log("aethershell: started in --safe-mode (external add-ons paused)");
    }
    aether_rs::profile::settle();
    aether_rs::text_edit::install();
    aether_rs::lang::start();
    spawn_bg_auto_update();
    std::process::exit(aether_rs::shell::core_c4b::w_win_main());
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
        let last = aether_rs::reg::get_string(aether_rs::reg::OUR_KEY, "LastAutoUpdateCheck")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if now.saturating_sub(last) < 12 * 3600 {
            return;
        }
        let exe = aether_rs::log::exe_dir().join("aethersettings.exe");
        if exe.is_file() {
            let _ = std::process::Command::new(exe)
                .arg("--bg-auto-update")
                .creation_flags(0x0800_0000)
                .spawn();
        }
    });
}
