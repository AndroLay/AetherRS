//! Opening folders, programs and Settings. In shell mode explorer.exe would start the whole Windows shell, so folders go
//! to File Explorer of AetherRS, and other targets are sorted by what can open them.

pub mod explorer;
pub mod packaged;

use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_APPID, AssocQueryStringW, ShellExecuteW};
use aether_shell_rt::ids::WM_W12_OPENREST;
use aether_shell_rt::prefs::{FILES_OWN, ini_int};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DIR, SHELL_MODE};
use aether_shell_rt::win::MSG;
use crate::wide::to_wide_z;

/// Opens `aetherfiles.exe` when `FILES_OWN` is on and the file exists, otherwise `explorer.exe`. An empty `path`
/// means no folder argument.
pub fn open_folder_window(path: &str) {
    let dir = DIR.borrow().clone();
    let args = (!path.is_empty()).then(|| format!("\"{path}\""));
    let own = format!("{dir}\\aetherfiles.exe");
    if FILES_OWN.get() && std::path::Path::new(&own).is_file() {
        start_aside(&own, args, Some(dir));
    } else if !SHELL_MODE.get() {
        // In shell mode explorer.exe would start the whole Windows shell, so nothing opens there.
        start_aside("explorer.exe", args, None);
    }
}

/// Opens AetherRS Settings (aethersettings.exe in the shell's folder), or the taskbar page of Windows Settings when
/// it isn't installed.
pub fn open_aether_settings(page: Option<&str>) {
    let exe = format!("{}\\aethersettings.exe", DIR.borrow());
    if std::path::Path::new(&exe).is_file() {
        start_aside(&exe, page.map(str::to_string), None);
    } else {
        shell_open("ms-settings:taskbar");
    }
}

/// In shell mode a shortcut to a folder opens through `open_folder_window`; everything else through `shell_open`.
pub fn launch_app(launch: &str) {
    if launch.is_empty() {
        return;
    }
    let attr = unsafe { GetFileAttributesW(pcw(&to_wide_z(launch))) };
    if SHELL_MODE.get() && attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
        open_folder_window(launch);
        return;
    }
    shell_open(launch);
}

/// Turn Option<Vec<u16>> into a PCWSTR (NULL when None).
fn opt_pcw(o: &Option<Vec<u16>>) -> PCWSTR {
    match o {
        Some(w) => pcw(w),
        None => PCWSTR::null(),
    }
}

/// ShellExecuteW with optional arguments. A result above 32 means success (INT_PTR).
pub(crate) fn shell_exec(verb: Option<&str>, file: &str, params: Option<&str>, dir: Option<&str>) -> isize {
    let v = verb.map(to_wide_z);
    let f = to_wide_z(file);
    let p = params.map(to_wide_z);
    let d = dir.map(to_wide_z);
    // SAFETY: all wide buffers are NUL-terminated and live until the call finishes.
    unsafe { ShellExecuteW(None, opt_pcw(&v), pcw(&f), opt_pcw(&p), opt_pcw(&d), SW_SHOWNORMAL).0 as isize }
}

/// Shell mode (ShellModeOpen): true when the target is handled (launched or offered a switch).
/// false = a normal ShellExecute.
fn shell_mode_open(target: &str, args: Option<&str>) -> bool {
    if args.is_none() && aether_shell_core::takeover::to_windows::always(target) {
        log("this program always opens with the Windows desktop");
        explorer::hk_temp_explorer(target.trim().trim_matches('"').to_string());
        return true;
    }
    const APPS: &str = "shell:AppsFolder\\";
    // explorer.exe and control.exe called without special arguments would start the Explorer shell in shell mode.
    // Both are redirected to aetherfiles (IExplorerBrowser), which can also host Control Panel. Other arguments
    // (e.g. `explorer /select,...`, `control ncpa.cpl`) are left unchanged.
    let base = target.rsplit(['\\', '/']).next().unwrap_or(target);
    let arg = args.map(str::trim).unwrap_or("");
    if target.eq_ignore_ascii_case("control") || base.eq_ignore_ascii_case("control.exe") {
        if arg.is_empty() {
            // Standalone AetherRS Control Panel app; falls back to Windows' own Control Panel via rundll32
            // (never merged into File Explorer).
            if !aether_shell_core::programs::apps::open_control_panel() {
                let _ = aether_core::pe_info::open_classic_control_panel();
            }
            return true;
        }
    } else if target.eq_ignore_ascii_case("explorer") || base.eq_ignore_ascii_case("explorer.exe") {
        if arg.is_empty() || (!arg.starts_with('/') && !arg.starts_with('-')) {
            open_folder_window(arg.trim_matches('"'));
            return true;
        }
    }
    if target.get(..APPS.len()).map_or(false, |p| p.eq_ignore_ascii_case(APPS)) {
        let aumid = &target[APPS.len()..];
        // Win32 apps in AppsFolder (without '!') work through ShellExecute without Explorer.
        if !aumid.contains('!') {
            return false;
        }
        packaged::hk_launch_packaged(aumid, args.unwrap_or(""), target);
        return true;
    }
    if aether_shell_core::programs::gamebar::is_gamebar_uri(target) {
        packaged::game_bar();
        return true;
    }
    if target.get(..12).map_or(false, |p| p.eq_ignore_ascii_case("ms-settings:")) {
        if target[12..].eq_ignore_ascii_case("windowsdefender") {
            // Activation failure -> hk_launch_job falls back to hk_post_needexp(orig) (switch dialog), like other packaged apps.
            packaged::hk_launch_packaged(packaged::HK_SECHEALTH_AUMID, args.unwrap_or(""), target);
            return true;
        }
        // The real Settings app opens through the UWP host. With the host turned off, pages that have a
        // Win32 equivalent open that instead (no Explorer restart).
        let alt = if ini_int("shell", "uwphost", 1) == 0 { packaged::hk_settings_alt(&target[12..]) } else { None };
        match alt {
            Some((file, alt_args)) => {
                if !aether_shell_core::programs::apps::open_builtin(file, alt_args) {
                    shell_exec(None, file, alt_args, None);
                }
            }
            None => packaged::hk_launch_settings_uri(target),
        }
        return true;
    }
    // Other URIs ("scheme:..."): when the handler is a packaged app, run that app with the URI as the argument.
    let Some(colon) = target.find(':') else {
        return false;
    };
    if !(2..=40).contains(&colon) || args.is_some() {
        return false; // "C:\..." and regular files
    }
    if !target[..colon].chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '+')) {
        return false;
    }
    let scheme = to_wide_z(&target[..colon]);
    let mut n: u32 = 300;
    let mut buf = vec![0u16; 300];
    // SAFETY: scheme is NUL-terminated; buf is 300 long, matching capacity n.
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_APPID,
            pcw(&scheme),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut n,
        )
    };
    if hr.is_err() {
        return false;
    }
    let app_id = packaged::wide_until_nul(&buf);
    if !app_id.contains('!') {
        return false;
    }
    packaged::hk_launch_packaged(&app_id, target, target);
    true
}

static LAST_OPENED_FILE: std::sync::Mutex<(String, u64)> = std::sync::Mutex::new((String::new(), 0));

/// Record a file path that the shell is about to open so `hijack_broken_openwith` can recover it
/// if Windows COM-activates `OpenWith.exe -Embedding` without passing the path on the command line.
fn record_opened_file(path: &str) {
    if let Ok(mut g) = LAST_OPENED_FILE.lock() {
        *g = (path.to_string(), unsafe { windows::Win32::System::SystemInformation::GetTickCount64() });
    }
}

/// Return the most recently opened file path if recorded within `max_age_ms`.
pub fn recent_opened_file(max_age_ms: u64) -> Option<String> {
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let g = LAST_OPENED_FILE.lock().ok()?;
    if !g.0.is_empty() && now.saturating_sub(g.1) <= max_age_ms && std::path::Path::new(&g.0).is_file() {
        Some(g.0.clone())
    } else {
        None
    }
}

/// `ShellOpen(target)` without arguments (used by Rust callers). An empty target is ignored.
pub fn shell_open(target: &str) {
    if let Some(page) = own_page(target).filter(|_| ini_int("shell", "ownsettings", 1) != 0) {
        return open_aether_settings(Some(&format!("--page={page}")));
    }
    match target.split_once(".exe ") {
        Some((exe, args)) if !exe.contains(['\\', '/', ' ']) => shell_open_with(&format!("{exe}.exe"), Some(args.trim())),
        _ => shell_open_with(target, None),
    }
}

/// The page of AetherRS Settings that has what this page of Windows Settings has. `None` = only Windows has it.
fn own_page(target: &str) -> Option<&'static str> {
    let page = target.get(..12).filter(|p| p.eq_ignore_ascii_case("ms-settings:")).and_then(|_| target.get(12..))?;
    Some(match page.to_ascii_lowercase().as_str() {
        "" => "home",
        "display" | "sound" | "apps-volume" => "display",
        "bluetooth" | "network" | "network-status" | "network-wifi" | "network-vpn" | "network-airplanemode" | "network-mobilehotspot" => "network",
        "powersleep" | "batterysaver" | "batterysaver-usagedetails" => "system",
        "personalization" => "personal",
        "personalization-background" => "background",
        "personalization-colors" => "appearance",
        "themes" => "themes",
        "taskbar" => "dock",
        "notifications" => "notch",
        "easeofaccess" => "access",
        "dateandtime" => "time",
        "privacy" | "privacy-webcam" | "privacy-microphone" | "privacy-location" => "privacy",
        "windowsupdate" => "updates",
        _ => return None,
    })
}

/// `ShellOpen(target, args)`: shell mode via shell_mode_open, then a regular ShellExecute.
pub fn shell_open_with(target: &str, args: Option<&str>) {
    if target.is_empty() {
        return;
    }
    if target.eq_ignore_ascii_case("ms-settings:nightlight") {
        crate::shell::nightlight::open_settings();
        return;
    }
    if args.is_none() && crate::shell::starting::again(target) {
        return;
    }
    // Files are looked at and started on a worker: a sleeping disk, a network folder or a slow virus scan must not
    // hold the taskbar. What isn't a plain document comes back through `open_rest_deliver`.
    if args.is_none() && aether_shell_core::programs::apps::is_disk_path(target) {
        let t = target.to_string();
        let msg = MSG.get().0 as isize;
        launch_thread(move || {
            if !open_document(&t) {
                OPEN_REST.lock().unwrap_or_else(|e| e.into_inner()).push(t);
                // SAFETY: posting to our message window; it fails harmlessly while the shell closes.
                let _ = unsafe { PostMessageW(Some(HWND(msg as *mut std::ffi::c_void)), WM_W12_OPENREST, WPARAM(0), LPARAM(0)) };
            }
        });
        return;
    }
    open_rest(target, args);
}

/// Targets a worker handed back: programs, shortcuts, and paths that are not files.
static OPEN_REST: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn open_rest_deliver() {
    let list = std::mem::take(&mut *OPEN_REST.lock().unwrap_or_else(|e| e.into_inner()));
    for t in list {
        open_rest(&t, None);
    }
}

/// Run `f` on its own thread with COM, for calls into the shell that can take long.
pub(crate) fn launch_thread(f: impl FnOnce() + Send + 'static) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    aether_core::background::aside("launch", move || {
        // SAFETY: COM is balanced on this thread.
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
        f();
        if com {
            unsafe { CoUninitialize() };
        }
    });
}

/// Start a program or open a link without holding the taskbar until Windows is done with it.
pub(crate) fn start_aside(file: &str, params: Option<String>, dir: Option<String>) {
    let f = file.to_string();
    launch_thread(move || {
        let r = shell_exec_wait(&f, params.as_deref(), dir.as_deref(), false);
        if r <= 32 {
            log(&format!("{f} could not be started ({r})"));
        }
    });
}

/// Open a document with the user's default, an AetherRS app, or the Open With window. False when `target` is a
/// program, a shortcut, or not a file at all. Runs on a worker thread: no shell state here.
fn open_document(target: &str) -> bool {
    let cleaned = target.trim().trim_matches('"');
    let p = std::path::Path::new(cleaned);
    if !p.is_file() {
        return false;
    }
    record_opened_file(cleaned);
    let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1" | "scr") {
        return false;
    }
    // Route document opening through `aetherfiles.exe --open` (universal 6-source Win32/Office/UWP
    // activator) so `aethershell.exe` stays decoupled from `files::openwith` (3,700+ LOC) while
    // preserving exact document activation, UserChoice, and AetherRS handler routing.
    let fm = crate::log::exe_dir().join("aetherfiles.exe");
    if fm.is_file() && std::process::Command::new(&fm).args(["--open", cleaned]).spawn().is_ok() {
        return true;
    }
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned());
    if shell_exec_wait(cleaned, None, dir.as_deref(), true) > 32 {
        return true;
    }
    open_with_window(cleaned);
    true
}

fn open_with_window(target: &str) {
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    if exe.is_file() {
        let _ = std::process::Command::new(&exe).args(["--openwith", target]).spawn();
    }
}

/// `shell_exec` for a worker thread: Windows finishes the launch before this returns. Above 32 = started.
fn shell_exec_wait(file: &str, params: Option<&str>, dir: Option<&str>, quiet: bool) -> isize {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let f = to_wide_z(file);
    let p = params.map(to_wide_z);
    let d = dir.map(to_wide_z);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: if quiet { SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI } else { SEE_MASK_NOASYNC },
        lpFile: pcw(&f),
        lpParameters: opt_pcw(&p),
        lpDirectory: opt_pcw(&d),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every buffer lives until the call returns.
    match unsafe { ShellExecuteExW(&mut sei) } {
        Ok(()) => 33,
        Err(_) => (sei.hInstApp.0 as isize).min(32),
    }
}

/// Everything `shell_open_with` does for targets that are not documents. UI thread.
fn open_rest(target: &str, args: Option<&str>) {
    // Built-in Windows apps replaced by switched-on AetherRS apps (Task Manager, Disk Cleanup, Notepad, Calculator, Clock).
    if aether_shell_core::programs::apps::open_builtin(target, args) {
        return;
    }
    // The "File Explorer" entry from AppsFolder (Start, search, all apps list) always opens
    // File Explorer, like the dock pin and Win+E. open_folder_window falls back to explorer.exe only outside
    // shell mode when aetherfiles.exe is missing.
    if args.is_none() && target.eq_ignore_ascii_case("shell:AppsFolder\\Microsoft.Windows.Explorer") {
        open_folder_window("");
        return;
    }
    if SHELL_MODE.get() && shell_mode_open(target, args) {
        return;
    }
    if let Some(page) = packaged::settings_page(target) {
        let args = format!("page={page}");
        launch_thread(move || {
            if !packaged::hk_activate_mgr(packaged::HK_SETTINGS_AUMID, &args, false) {
                shell_exec_wait("ms-settings:", None, None, false);
            }
        });
        return;
    }
    let (t, a) = (target.to_string(), args.map(str::to_string));
    launch_thread(move || {
        if a.is_none() && crate::shell::starting::is_program(&t) {
            crate::shell::starting::run(&t);
            return;
        }
        let r = shell_exec_wait(&t, a.as_deref(), None, false);
        // SE_ERR_NOASSOC: AetherRS's own Open With window.
        if r == 31 && a.is_none() && std::path::Path::new(&t).is_file() {
            open_with_window(&t);
        }
    });
}
