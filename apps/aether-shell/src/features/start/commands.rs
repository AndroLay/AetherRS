//! Commands that can be typed: those of AetherRS, and programs and places.

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::core::PCWSTR;
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::win::MSG;
use super::pan_uri;
use super::results::START_MAXQ;
use super::run_mode::run_history_push;

/// Built-in Command Palette actions triggered with `>` in Start Search (`C3`).
/// Zero extra daemon — reuses the existing Start Search overlay and `ST_HIT_CMD` pipeline.
pub(super) struct PaletteCmd {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) keywords: &'static str,
}

pub(super) const PALETTE_CMDS: &[PaletteCmd] = &[
    PaletteCmd { id: "theme-dark", label: "> Theme: Switch to Dark mode", keywords: "theme dark night mode appearance" },
    PaletteCmd { id: "theme-light", label: "> Theme: Switch to Light mode", keywords: "theme light day mode appearance" },
    PaletteCmd { id: "theme-system", label: "> Theme: Follow Windows system", keywords: "theme system auto mode" },
    PaletteCmd { id: "settings", label: "> Open AetherRS Settings", keywords: "settings preferences config" },
    PaletteCmd { id: "settings-net", label: "> Network & Wi-Fi Diagnostics", keywords: "network wifi internet diagnostics" },
    PaletteCmd { id: "settings-apps", label: "> Open Installed Apps & Default Apps", keywords: "apps default installed uninstall" },
    PaletteCmd { id: "settings-updates", label: "> Check for AetherRS Updates", keywords: "updates version upgrade" },
    PaletteCmd { id: "clipboard", label: "> Open Clipboard History (Win+V)", keywords: "clipboard history paste pin" },
    PaletteCmd { id: "files", label: "> Open Aether File Explorer", keywords: "files explorer folder" },
    PaletteCmd { id: "taskmgr", label: "> Open Aether Task Manager", keywords: "task manager cpu ram processes" },
    PaletteCmd { id: "cleanup", label: "> Open Disk Cleanup & Storage Map", keywords: "cleanup disk storage space" },
    PaletteCmd { id: "wake", label: "> Sleep & Wake Diagnostics (powercfg)", keywords: "wake sleep powercfg awake battery" },
    PaletteCmd { id: "awake-60", label: "> Keep Awake for 1 hour (Temporary Override)", keywords: "awake caffeinate keep sleep override prevent" },
    PaletteCmd { id: "awake-off", label: "> Keep Awake: Turn Off (Normal Sleep)", keywords: "awake off normal sleep restore" },
    PaletteCmd { id: "lock", label: "> Lock PC", keywords: "lock screen workstation" },
    PaletteCmd { id: "reload", label: "> Reload AetherRS Shell Configuration", keywords: "reload refresh restart config shell" },
];

/// The thread that keeps the PC awake waits on the other end. Dropping this lets it end at once.
static AWAKE: std::sync::Mutex<Option<aether_core::line::Sender<()>>> = std::sync::Mutex::new(None);

/// Keep the PC and the screen on for `mins` minutes; 0 = back to normal.
fn set_keep_awake_minutes(mins: u32) {
    use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
    let mut now = AWAKE.lock().unwrap_or_else(|e| e.into_inner());
    *now = None;
    if mins == 0 {
        return crate::shell::popups::message("Keep Awake off \u{2014} normal sleep restored", 0xE708, false, 2400);
    }
    let (tx, rx) = aether_core::line::channel::<()>();
    // The wish belongs to the thread that makes it, so the same one has to take it back.
    let started = aether_core::background::aside("keep-awake", move || {
        // SAFETY: a wish of this thread; it ends with the second call.
        if unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) }.0 == 0 {
            log("keep awake: Windows refused");
        }
        let _ = rx.recv_timeout(std::time::Duration::from_secs(u64::from(mins) * 60));
        // SAFETY: see above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        log("keep awake: over, the PC may sleep again");
    });
    if !started {
        return crate::shell::popups::message("Keep Awake could not be turned on", 0xE7BA, true, 4000);
    }
    *now = Some(tx);
    crate::shell::popups::message(&format!("Keep Awake active for {mins} min"), 0xE706, false, 2800);
}

pub(super) fn run_palette_cmd(id: &str) {
    aether_core::diag::record_action("palette", id);
    panel_close();
    match id {
        "theme-dark" | "theme-light" | "theme-system" => {
            let val = match id { "theme-dark" => "dark", "theme-light" => "light", _ => "system" };
            let store = aether_core::ini::IniStore::new();
            let _ = store.set("shell", "theme", val);
            aether_core::app_frame::broadcast_settings_changed();
        }
        "settings" => { pan_uri("aethersettings.exe"); }
        "settings-net" => { pan_uri("aethersettings.exe --page=network"); }
        "settings-apps" => { pan_uri("aethersettings.exe --page=apps"); }
        "settings-updates" => { pan_uri("aethersettings.exe --page=updates"); }
        "clipboard" => { crate::features::clipboard::toggle(); }
        "files" => { pan_uri("aetherfiles.exe"); }
        "taskmgr" => { pan_uri("aethertaskmgr.exe"); }
        "cleanup" => { pan_uri("aethercleanup.exe"); }
        "wake" => {
            aether_shell_rt::hooks::panel_close();
            let ours = aether_core::ini::install_dir().join("aether.exe");
            crate::shell::open::start_aside("cmd.exe", Some(format!("/k \"\"{}\" wake\"", ours.display())), None);
        }
        "awake-60" => { set_keep_awake_minutes(60); }
        "awake-off" => { set_keep_awake_minutes(0); }
        "lock" => {
            // SAFETY: standard Win32 LockWorkStation call.
            unsafe { let _ = windows::Win32::System::Shutdown::LockWorkStation(); }
        }
        "reload" => { aether_core::app_frame::broadcast_settings_changed(); }
        _ => {}
    }
}

/// A file or folder on a disk of this PC, typed as a whole.
pub(super) fn place_typed(text: &str) -> Option<std::path::PathBuf> {
    let t = text.trim().trim_matches('"');
    let b = t.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let root = to_wide_z(&t[..3]);
    // A disk of another PC can take seconds to answer, and this runs while somebody types.
    // SAFETY: the text ends with a zero and lives for the call.
    let near = unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(pcw(&root)) } != 4;
    Some(std::path::PathBuf::from(t)).filter(|p| near && p.exists())
}

/// Background-populated cache of executable names found on `%PATH%` (lowercased, with & without
/// `.exe`/`.cmd`/`.bat`/`.msc` extension). Keeps `is_command()` 100% O(1) in-RAM on the UI thread with
/// ZERO synchronous disk `stat` calls while the user types rapidly in the Start Menu search bar.
static PATH_EXE_SET: std::sync::OnceLock<std::sync::Mutex<Option<std::collections::HashSet<String>>>> =
    std::sync::OnceLock::new();

static PATH_EXE_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn build_path_exe_set() -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::with_capacity(512);
    let folders: Vec<std::path::PathBuf> = crate::envs::split(&std::env::var("PATH").unwrap_or_default())
        .into_iter()
        .filter(|f| !f.starts_with("\\\\"))
        .map(Into::into)
        .collect();
    for dir in folders {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let fname = ent.file_name();
            let Some(s) = fname.to_str() else { continue };
            let low = s.to_ascii_lowercase();
            for ext in [".exe", ".cmd", ".bat", ".msc"] {
                if let Some(stem) = low.strip_suffix(ext) {
                    set.insert(low.clone());
                    if !stem.is_empty() {
                        set.insert(stem.to_string());
                    }
                    break;
                }
            }
        }
    }
    set
}

fn ensure_path_exe_cache_bg() {
    if PATH_EXE_STARTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    #[cfg(test)]
    {
        let set = build_path_exe_set();
        let lock = PATH_EXE_SET.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut g) = lock.lock() {
            *g = Some(set);
        }
        return;
    }
    #[cfg(not(test))]
    aether_core::background::aside("aether-path-cache", || {
        let set = build_path_exe_set();
        let lock = PATH_EXE_SET.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut g) = lock.lock() {
            *g = Some(set);
        }
    });
}

/// Instant fallback while the one-time background `%PATH%` index warms up (~15 ms on first open).
const BUILTIN_COMMON_CMDS: &[&str] = &[
    "cmd", "cmd.exe", "powershell", "powershell.exe", "pwsh", "wt", "ipconfig", "regedit",
    "notepad", "mspaint", "calc", "explorer", "taskmgr", "control", "mstsc", "msconfig",
    "services.msc", "eventvwr", "dxdiag", "ping", "tracert", "netstat", "whoami", "winver",
    "cleanmgr", "charmap", "diskmgmt.msc", "devmgmt.msc", "appwiz.cpl",
];

/// "cmd", "ipconfig /all", or `C:\Tools\some app.exe`: something Windows can start, though no app has this name.
/// Strictly zero blocking `PATH` disk scans on the UI thread while typing.
pub(super) fn is_command(text: &str) -> bool {
    let t = text.trim();
    let (name, more) = t.split_once(' ').map_or((t, ""), |(a, b)| (a, b.trim()));
    // "find a recipe" is a question for the web, not for find.exe.
    let words = !more.is_empty() && !more.starts_with(['/', '-']) && !more.contains('\\');
    if words || name.len() < 2 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return place_typed(t).is_some();
    }
    ensure_path_exe_cache_bg();
    let low = name.to_ascii_lowercase();
    let lock = PATH_EXE_SET.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = lock.try_lock() {
        if let Some(set) = g.as_ref() {
            return set.contains(&low);
        }
    }
    BUILTIN_COMMON_CMDS.contains(&low.as_str())
}

/// Ctrl+Shift is held: what is opened now should run as administrator.
pub(super) fn admin_keys() -> bool {
    // SAFETY: GetKeyState only reads the state of a modifier key.
    unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_SHIFT.0 as i32) < 0 }
}

/// Runs the command of a `Run:` query. Ctrl+Shift runs it as administrator.
pub(super) fn st_run_command(rest: &str) {
    let units: Vec<u16> = rest.encode_utf16().collect();
    let max = START_MAXQ as usize;
    let quote = b'"' as u16;
    let space = b' ' as u16;
    let mut p = 0usize;
    let mut file: Vec<u16> = Vec::new();
    if units.first() == Some(&quote) {
        p = 1;
        while p < units.len() && units[p] != quote && file.len() < max {
            file.push(units[p]);
            p += 1;
        }
        if p < units.len() && units[p] == quote {
            p += 1;
        }
    } else {
        while p < units.len() && units[p] != space && file.len() < max {
            file.push(units[p]);
            p += 1;
        }
    }
    while p < units.len() && units[p] == space {
        p += 1;
    }
    let mut args: Vec<u16> = units[p..].iter().take(max).copied().collect();
    if file.is_empty() {
        return;
    }
    file.push(0);
    if !args.is_empty() {
        args.push(0);
    }
    let admin = admin_keys();
    run_history_push(rest);
    // Every string is copied before the panel closes.
    panel_close();
    if admin || SHELL_MODE.get() {
        let target = String::from_utf16_lossy(&file[..file.len() - 1]);
        let arg_s = (!args.is_empty()).then(|| String::from_utf16_lossy(&args[..args.len() - 1]));
        if admin {
            crate::shell::elevate::file(&target, arg_s.as_deref().unwrap_or(""));
        } else {
            // Shell mode uses the native way (ActivateForProtocol/ActivateApplication), which needs no Explorer. When
            // it doesn't apply, shell_open_with falls back to a normal ShellExecute.
            crate::shell::open::shell_open_with(&target, arg_s.as_deref());
        }
        return;
    }
    let args_pw = if args.is_empty() { PCWSTR::null() } else { pcw(&args) };
    // SAFETY: ShellExecuteW gets strings with NUL that live during the call.
    unsafe {
        let _ = ShellExecuteW(
            Some(MSG.get()),
            w!("open"),
            pcw(&file),
            args_pw,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod typed_commands {
    use super::{is_command};

    #[test]
    fn programs_and_places_are_offered_but_questions_are_not() {
        for yes in ["cmd", "ipconfig /all", "regedit", r"C:\Windows", r"C:\Windows\System32\cmd.exe"] {
            assert!(is_command(yes), "{yes}");
        }
        for no in ["find a recipe", "c", "", r"\\server\share", r"C:\there is no such folder", "surely-no-program"] {
            assert!(!is_command(no), "{no}");
        }
    }
}
