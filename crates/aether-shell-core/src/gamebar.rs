//! Official Xbox Game Bar detection, protocol launch helpers, and per-user registration repair.
//!
//! Windows 10/11 sometimes leaves `Microsoft.XboxGamingOverlay` staged in `WindowsApps` and listed under
//! `HKLM\...\AppxAllUserStore\Applications`, yet unregistered for the current user account. In that state
//! `FindPackagesByPackageFamily` returns nothing, which previously made AetherRS report "Game Bar is not
//! installed" even though the package is already on disk.

use std::path::PathBuf;
use std::sync::Mutex;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::{FindPackagesByPackageFamily, GetPackagePathByFullName};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCSTR_APPID};

/// Official Microsoft Store package family name for Xbox Game Bar.
pub const FAMILY: &str = "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe";
/// Official AUMID for Xbox Game Bar (`App` entry point in `AppxManifest.xml`).
pub const AUMID: &str = "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe!App";
/// Official Microsoft Store product page for Xbox Game Bar.
pub const STORE_URI: &str = "ms-windows-store://pdp/?ProductId=9NZKPSTSNW4P";

const PKG_PREFIX: &str = "Microsoft.XboxGamingOverlay_";

/// Installation and registration state of Xbox Game Bar for the current user.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    /// Registered for this user and ready to activate with this AUMID.
    Installed(String),
    /// Package files are staged on this PC (`AppxAllUserStore`), but not registered for this user account.
    NeedsRegistration(Option<PathBuf>),
    /// Neither registered for this user nor staged in the machine AppX store.
    NotInstalled,
}

const REG_GAMEDVR: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";
const REG_GAMECONFIG: &str = r"System\GameConfigStore";
const REG_GAMEBAR: &str = r"Software\Microsoft\GameBar";

/// True when Windows' Game Bar / GameDVR HKCU keys allow `Win+G` overlay activation.
pub fn is_enabled() -> bool {
    let app_cap = crate::reg::get_dword(REG_GAMEDVR, "AppCaptureEnabled").unwrap_or(1);
    let dvr = crate::reg::get_dword(REG_GAMECONFIG, "GameDVR_Enabled").unwrap_or(1);
    let nexus = crate::reg::get_dword(REG_GAMEBAR, "UseNexusForGameBarEnabled").unwrap_or(1);
    app_cap != 0 && dvr != 0 && nexus != 0
}

/// Enable or disable Xbox Game Bar using official Windows HKCU GameBar/GameDVR keys.
/// Never uninstalls or modifies the Xbox Game Bar AppX package.
pub fn set_enabled(on: bool) -> bool {
    let v: u32 = if on { 1 } else { 0 };
    let ok1 = crate::reg::set_dword(REG_GAMEDVR, "AppCaptureEnabled", v);
    let ok2 = crate::reg::set_dword(REG_GAMECONFIG, "GameDVR_Enabled", v);
    let ok3 = crate::reg::set_dword(REG_GAMEBAR, "UseNexusForGameBarEnabled", v);
    let _ = crate::reg::set_dword(REG_GAMEBAR, "ShowStartupPanel", v);
    ok1 && ok2 && ok3
}

/// Launch Xbox Game Bar overlay via its official protocol (`ms-gamebar:` / `ms-gamingoverlay:`).
/// Returns `Ok(())` only if Game Bar is registered, enabled, and ShellExecute succeeded.
pub fn launch_overlay() -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    match detect() {
        Status::Installed(_) => {}
        Status::NeedsRegistration(_) => {
            return Err("Game Bar is staged on this PC but needs registration repair".into());
        }
        Status::NotInstalled => {
            return Err("Xbox Game Bar is not installed on this PC".into());
        }
    }
    if !is_enabled() {
        return Err("Xbox Game Bar is disabled in Windows settings".into());
    }
    for uri in ["ms-gamebar:", "ms-gamingoverlay:"] {
        let uw = to_wide_z(uri);
        let r = unsafe {
            ShellExecuteW(
                None,
                windows::core::w!("open"),
                PCWSTR(uw.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if r.0 as usize > 32 {
            return Ok(());
        }
    }
    Err("Windows could not activate Xbox Game Bar (ms-gamebar:)".into())
}

#[derive(Default)]
struct State {
    cached: Option<Status>,
    checking: bool,
    repairing: bool,
    done: Option<(String, bool)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    cached: None,
    checking: false,
    repairing: false,
    done: None,
});

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_until_nul(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// True when `target` is an official Game Bar protocol URI (`ms-gamebar:` or `ms-gamingoverlay:`).
pub fn is_gamebar_uri(target: &str) -> bool {
    let t = target.trim();
    t.get(..11).is_some_and(|p| p.eq_ignore_ascii_case("ms-gamebar:"))
        || t.get(..17).is_some_and(|p| p.eq_ignore_ascii_case("ms-gamingoverlay:"))
}

/// Detect Game Bar registration and staged machine packages without modifying the system.
pub fn detect() -> Status {
    if package_installed(FAMILY) {
        return Status::Installed(AUMID.to_string());
    }
    for scheme in ["ms-gamebar", "ms-gamingoverlay"] {
        if let Some(aumid) = protocol_aumid(scheme) {
            return Status::Installed(aumid);
        }
    }
    if let Some(staged) = find_staged_manifest() {
        return Status::NeedsRegistration(staged);
    }
    Status::NotInstalled
}

/// Return the last detected status (falls back to `NotInstalled` while the initial background check runs).
pub fn cached() -> Status {
    let cur = STATE.lock().ok().and_then(|s| s.cached.clone());
    if let Some(st) = cur {
        return st;
    }
    refresh_async();
    Status::NotInstalled
}

/// Refresh cached status on a background thread so UI painting never touches the registry or disk.
pub fn refresh_async() {
    let should_spawn = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if s.checking {
            false
        } else {
            s.checking = true;
            true
        }
    };
    if !should_spawn {
        return;
    }
    let _ = std::thread::Builder::new().name("aether-gamebar-check".into()).spawn(|| {
        let st = detect();
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.cached = Some(st);
        s.checking = false;
    });
}

/// True while a user-initiated per-user Game Bar registration repair is running.
pub fn is_repairing() -> bool {
    STATE.lock().map_or(false, |s| s.repairing)
}

/// Consume the completion message of a background repair, if any.
pub fn take_done() -> Option<(String, bool)> {
    STATE.lock().ok().and_then(|mut s| s.done.take())
}

/// Re-register a staged Xbox Game Bar package for the current user on a background thread.
/// Does nothing if a repair is already running.
pub fn start_repair(manifest: Option<PathBuf>) -> bool {
    {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if s.repairing {
            return false;
        }
        s.repairing = true;
        s.done = None;
    }
    let spawned = std::thread::Builder::new().name("aether-gamebar-repair".into()).spawn(move || {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        // 1) Official per-user registration by package family name (works for bundles and split resources).
        let ps_family = format!(
            "Add-AppxPackage -RegisterByFamilyName -MainPackage '{FAMILY}'"
        );
        let _ = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &ps_family])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let mut st = detect();

        // 2) Fallback for older Windows builds or direct package manifests.
        if !matches!(st, Status::Installed(_)) {
            if let Some(path) = manifest.filter(|p| p.is_file()) {
                let escaped = path.to_string_lossy().replace('\'', "''");
                let ps_reg = format!(
                    "Add-AppxPackage -DisableDevelopmentMode -Register '{escaped}'"
                );
                let _ = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &ps_reg])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
                st = detect();
            }
        }

        // 3) Ensure Windows HKCU Game Bar / GameDVR keys are enabled so Win+G actually opens the overlay.
        if matches!(st, Status::Installed(_)) {
            let _ = set_enabled(true);
        }

        // Verify both package registration AND protocol association truthfully before reporting ready.
        let proto_ok = protocol_aumid("ms-gamebar").is_some() || protocol_aumid("ms-gamingoverlay").is_some();
        let note = match &st {
            Status::Installed(_) if proto_ok => (
                "Xbox Game Bar is registered and enabled — press Win+G".to_string(),
                true,
            ),
            Status::Installed(_) => (
                "Game Bar package registered, but ms-gamebar: protocol is still missing — open Microsoft Store to update Game Bar".to_string(),
                false,
            ),
            _ => ("Could not register Game Bar — get it from Microsoft Store".to_string(), false),
        };
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.cached = Some(st);
        s.repairing = false;
        s.done = Some(note);
    });
    if spawned.is_err() {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.repairing = false;
        return false;
    }
    true
}

fn package_installed(pfn: &str) -> bool {
    const FILTER: u32 = 0x10 | 0x20; // PACKAGE_FILTER_HEAD | PACKAGE_FILTER_DIRECT
    let pw = to_wide_z(pfn);
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: first call queries required buffer sizes; output pointers are None.
    let r = unsafe { FindPackagesByPackageFamily(PCWSTR(pw.as_ptr()), FILTER, &mut count, None, &mut len, None, None) };
    if r != ERROR_INSUFFICIENT_BUFFER || count == 0 || len == 0 {
        return false;
    }
    let mut names: Vec<PWSTR> = vec![PWSTR(std::ptr::null_mut()); count as usize];
    let mut buf: Vec<u16> = vec![0; len as usize];
    let mut props: Vec<u32> = vec![0; count as usize];
    // SAFETY: buffers match count/len returned by the first call.
    let r = unsafe {
        FindPackagesByPackageFamily(
            PCWSTR(pw.as_ptr()),
            FILTER,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut len,
            Some(PWSTR(buf.as_mut_ptr())),
            Some(props.as_mut_ptr()),
        )
    };
    if r != ERROR_SUCCESS || count == 0 {
        return false;
    }
    let mut dir = vec![0u16; 320];
    let mut n = dir.len() as u32;
    // SAFETY: names[0] points into `buf` which outlives this call.
    let r = unsafe { GetPackagePathByFullName(PCWSTR(names[0].0 as *const u16), &mut n, Some(PWSTR(dir.as_mut_ptr()))) };
    r == ERROR_SUCCESS && !wide_until_nul(&dir).is_empty()
}

fn protocol_aumid(scheme: &str) -> Option<String> {
    let sw = to_wide_z(scheme);
    let mut n: u32 = 300;
    let mut buf = vec![0u16; 300];
    // SAFETY: `sw` is NUL-terminated; `buf` holds `n` u16 elements.
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_APPID,
            PCWSTR(sw.as_ptr()),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut n,
        )
    };
    if hr.is_err() {
        return None;
    }
    let aumid = wide_until_nul(&buf);
    aumid.contains('!').then_some(aumid)
}

/// Scan read-only machine AppX store keys for a staged `Microsoft.XboxGamingOverlay_*` package.
/// Returns `Some(Some(manifest_path))` if a concrete `AppxManifest.xml` was located, `Some(None)` if
/// staged in `AppxAllUserStore` without an architecture manifest path, or `None` if not staged.
fn find_staged_manifest() -> Option<Option<PathBuf>> {
    const ROOTS: &[&str] = &[
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Applications",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\InboxApplications",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Staged",
    ];
    let mut found_any = false;
    let mut best_manifest: Option<PathBuf> = None;

    for root in ROOTS {
        let rw = to_wide_z(root);
        let mut hroot = HKEY::default();
        // SAFETY: `rw` is NUL-terminated; `hroot` is closed before continuing.
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(rw.as_ptr()), None, KEY_READ, &mut hroot) }.is_err() {
            continue;
        }
        let mut idx = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut n = name_buf.len() as u32;
            // SAFETY: `hroot` is open; `name_buf` has capacity `n`.
            let rc = unsafe {
                RegEnumKeyExW(hroot, idx, Some(PWSTR(name_buf.as_mut_ptr())), &mut n, None, None, None, None)
            };
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            idx += 1;
            if rc != ERROR_SUCCESS {
                continue;
            }
            let sub = String::from_utf16_lossy(&name_buf[..(n as usize).min(name_buf.len())]);
            if !sub.get(..PKG_PREFIX.len()).is_some_and(|p| p.eq_ignore_ascii_case(PKG_PREFIX)) {
                continue;
            }
            found_any = true;
            if let Some(p) = read_subkey_path(hroot, &sub) {
                if let Some(m) = resolve_arch_manifest(&sub, &p) {
                    best_manifest = Some(m);
                    break;
                }
            }
        }
        // SAFETY: `hroot` was opened above.
        let _ = unsafe { RegCloseKey(hroot) };
        if best_manifest.is_some() {
            break;
        }
    }

    if found_any { Some(best_manifest) } else { None }
}

fn read_subkey_path(parent: HKEY, sub: &str) -> Option<String> {
    let sw = to_wide_z(sub);
    let vw = to_wide_z("Path");
    let mut buf = [0u16; 520];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: `parent` is open; `sw`/`vw` are NUL-terminated; `buf` holds `bytes`.
    let rc = unsafe {
        RegGetValueW(
            parent,
            PCWSTR(sw.as_ptr()),
            PCWSTR(vw.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if rc != ERROR_SUCCESS || bytes < 2 {
        return None;
    }
    let s = wide_until_nul(&buf[..(bytes as usize / 2).min(buf.len())]);
    (!s.is_empty()).then_some(s)
}

/// Convert a staged bundle or package path into the matching architecture's `AppxManifest.xml` when present.
fn resolve_arch_manifest(subkey: &str, reg_path: &str) -> Option<PathBuf> {
    let p = PathBuf::from(reg_path);
    if reg_path.to_ascii_lowercase().ends_with("appxmanifest.xml") && p.is_file() {
        return Some(p);
    }
    // Bundle paths look like:
    //   C:\Program Files\WindowsApps\Microsoft.XboxGamingOverlay_7.326.5041.0_neutral_~_8wekyb3d8bbwe\AppxMetadata\AppxBundleManifest.xml
    // The architecture package sits beside it in `WindowsApps` as:
    //   Microsoft.XboxGamingOverlay_7.326.5041.0_x64__8wekyb3d8bbwe\AppxManifest.xml
    let apps_dir = p.parent()?.parent()?.parent()?;
    let ver = subkey.strip_prefix(PKG_PREFIX)?.split('_').next()?;
    let arches: &[&str] = if cfg!(target_arch = "aarch64") {
        &["arm64", "x64", "x86"]
    } else if cfg!(target_arch = "x86") {
        &["x86"]
    } else {
        &["x64", "x86"]
    };
    for arch in arches {
        let cand = apps_dir
            .join(format!("Microsoft.XboxGamingOverlay_{ver}_{arch}__8wekyb3d8bbwe"))
            .join("AppxManifest.xml");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}
