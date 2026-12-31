//! Privacy-safe Diagnostic Bundle (`.zip`) and Profile Backup/Restore (`.aetherbackup` ZIP).
//!
//! Uses `aether-zip` + `aether-core::diag::redact_sensitive` + Windows CNG SHA-256.
//! Strictly excludes credentials (`calendar-login.ini`, `cal_accounts.dat`, `calendars.txt`,
//! tokens, passwords, emails, and executable payloads).

use aether_core::few::SortFew;
use std::fs;
use std::path::{Path, PathBuf};

use aether_core::app_frame::settings_msg;
use aether_core::diag::redact_sensitive;
use aether_core::hash::{hash_file, HashAlg};
use aether_core::ini::install_dir;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostMessageW, HWND_BROADCAST, SM_CMONITORS,
};

const SENSITIVE_KEY_WORDS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "email",
    "oauth",
    "cookie",
    "apikey",
    "api_key",
    "credential",
    "refresh",
    "client_id",
    "private",
];

/// Strictly declarative config files allowed inside `.aetherbackup` profile archives.
/// Credentials (`calendar-login.ini`, `cal_accounts.dat`, `calendars.txt`) are NEVER included.
const PROFILE_ALLOWLIST: &[&str] = &[
    "settings.ini",
    "widgets.ini",
    "file-tags.ini",
    "start-links.ini",
];

const MAX_PROFILE_FILE_BYTES: u64 = 2 * 1024 * 1024;

static DOCTOR_HOOK: std::sync::OnceLock<fn() -> Vec<(&'static str, bool, String)>> = std::sync::OnceLock::new();

/// Register the `aether doctor` check provider (wired by CLI/agent so `aether-shell-core` never depends on `agent`).
pub fn set_doctor_hook(f: fn() -> Vec<(&'static str, bool, String)>) {
    let _ = DOCTOR_HOOK.set(f);
}

/// Sanitize an INI file by redacting sensitive keys and user/path/token patterns.
pub fn sanitize_ini_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with('[') {
            out.push_str(&redact_sensitive(line));
            out.push('\n');
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let kl = k.trim().to_ascii_lowercase();
            let is_secret = SENSITIVE_KEY_WORDS.iter().any(|w| kl.contains(w));
            if is_secret {
                out.push_str(k.trim());
                out.push_str("=<REDACTED>\n");
            } else {
                out.push_str(k.trim());
                out.push('=');
                out.push_str(&redact_sensitive(v.trim()));
                out.push('\n');
            }
        } else {
            out.push_str(&redact_sensitive(line));
            out.push('\n');
        }
    }
    out
}

fn desktop_or_temp(file_name: &str) -> PathBuf {
    let desk = aether_core::folders::desktop().filter(|d| d.is_dir());
    desk.unwrap_or_else(std::env::temp_dir).join(file_name)
}

fn timestamp_slug() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime has no preconditions.
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

fn gpu_adapters() -> Vec<String> {
    let mut out = Vec::new();
    let mut idx = 0u32;
    while idx < 16 {
        let mut dd = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: properly sized DISPLAY_DEVICEW.
        let ok = unsafe { EnumDisplayDevicesW(None, idx, &mut dd, 0) }.as_bool();
        if !ok {
            break;
        }
        let end = dd.DeviceString.iter().position(|&c| c == 0).unwrap_or(dd.DeviceString.len());
        let name = String::from_utf16_lossy(&dd.DeviceString[..end]).trim().to_string();
        if !name.is_empty() && !out.iter().any(|x| x == &name) {
            out.push(name);
        }
        idx += 1;
    }
    out
}

/// "Windows 11 Home 25H2 (Build 26200.1)".
pub fn windows_version_summary() -> String {
    use aether_core::wide::{pcw, to_wide_z};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    let sub = to_wide_z(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let read_sz = |name: &str| -> Option<String> {
        let nm = to_wide_z(name);
        let mut buf = [0u16; 256];
        let mut cb = (buf.len() * 2) as u32;
        // SAFETY: properly sized UTF-16 output buffer.
        let rc = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                pcw(&sub),
                pcw(&nm),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut cb),
            )
        };
        if rc != ERROR_SUCCESS || cb < 2 {
            return None;
        }
        let n = (cb as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim_matches('\0').to_string())
    };
    let read_dw = |name: &str| -> Option<u32> {
        let nm = to_wide_z(name);
        let mut v = 0u32;
        let mut cb = std::mem::size_of::<u32>() as u32;
        // SAFETY: properly sized u32 output buffer.
        let rc = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                pcw(&sub),
                pcw(&nm),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut v as *mut u32).cast()),
                Some(&mut cb),
            )
        };
        (rc == ERROR_SUCCESS).then_some(v)
    };
    let product = read_sz("ProductName").unwrap_or_else(|| "Windows".into());
    let display = read_sz("DisplayVersion").unwrap_or_default();
    let build = read_sz("CurrentBuildNumber")
        .or_else(|| read_sz("CurrentBuild"))
        .unwrap_or_default();
    // Windows 11 still calls itself 10 there.
    let product = if build.parse::<u32>().is_ok_and(|b| b >= 22000) { product.replacen("Windows 10", "Windows 11", 1) } else { product };
    let ubr = read_dw("UBR").unwrap_or(0);
    format!("{product} {display} (Build {build}.{ubr})").trim().to_string()
}

fn read_sanitized_log_tail(path: &Path, max_lines: usize) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = raw.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    let mut out = String::new();
    for l in &lines[start..] {
        out.push_str(&redact_sensitive(l));
        out.push('\n');
    }
    Some(out)
}

/// Build a privacy-safe diagnostic `.zip` containing system/DPI/GPU info, binary SHA-256 inventory,
/// sanitized `settings.ini`, and redacted logs (`boot.log`, `crash.log`, `shell.log`).
pub fn export_diagnostic_bundle(out_path: Option<&Path>) -> Result<PathBuf, String> {
    let dir = install_dir();
    let zip_path = out_path
        .map(PathBuf::from)
        .unwrap_or_else(|| desktop_or_temp(&format!("AetherRS-Diag-{}.zip", timestamp_slug())));
    let stage = std::env::temp_dir().join(format!(
        "aether-diag-stage-{}-{}",
        std::process::id(),
        timestamp_slug()
    ));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(stage.join("logs")).map_err(|e| format!("stage dir failed: {e}"))?;

    // 1. system.txt
    // SAFETY: read-only system metric / memory queries.
    let (monitors, dpi, mem_gb, avail_gb) = unsafe {
        let m = GetSystemMetrics(SM_CMONITORS);
        let d = GetDpiForSystem();
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let (tot, av) = if GlobalMemoryStatusEx(&mut ms).is_ok() {
            (
                ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0),
                ms.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0),
            )
        } else {
            (0.0, 0.0)
        };
        (m, d, tot, av)
    };
    let ini = aether_core::ini::IniStore::new();
    let mut sys = String::new();
    sys.push_str("AetherRS Privacy-Safe Diagnostic Bundle\n");
    sys.push_str("=======================================\n");
    sys.push_str("Credentials, tokens, emails, user paths, and calendar-login.ini are excluded.\n\n");
    sys.push_str(&format!("AetherRS Version : {}\n", env!("CARGO_PKG_VERSION")));
    sys.push_str(&format!("Windows          : {}\n", windows_version_summary()));
    sys.push_str(&format!("Monitors / DPI   : {} monitor(s), {} DPI ({}%)\n", monitors, dpi, (dpi * 100) / 96));
    sys.push_str(&format!("Memory           : {:.1} GB total / {:.1} GB available\n", mem_gb, avail_gb));
    sys.push_str(&format!("GPU Adapters     : {}\n", gpu_adapters().join(" | ")));
    sys.push_str(&format!("Config Schema    : v{}\n", ini.schema_version()));
    sys.push_str(&format!("Shell Mode       : {}\n", ini.get_or("shell", "shell_mode", "replace")));
    sys.push_str(&format!("Theme            : {}\n", ini.get_or("shell", "theme", "dark")));
    sys.push_str(&format!("Anim Preset      : {}\n", ini.get_or("shell", "animpreset", "performance")));
    sys.push_str("\nDoctor Checks\n-------------\n");
    for (name, ok, detail) in DOCTOR_HOOK.get().map(|f| f()).unwrap_or_default() {
        sys.push_str(&format!(
            "{}  {name}: {}\n",
            if ok { "OK " } else { "-- " },
            redact_sensitive(&detail)
        ));
    }
    let _ = fs::write(stage.join("system.txt"), sys);

    // 2. binaries.txt (inventory + SHA-256)
    let mut bins = String::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        let mut names: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().starts_with("aether") && n.to_ascii_lowercase().ends_with(".exe"))
            })
            .collect();
        names.sort_few();
        for p in names {
            let fname = p.file_name().unwrap_or_default().to_string_lossy();
            let sz = fs::metadata(&p).map_or(0, |m| m.len());
            let hash = hash_file(HashAlg::Sha256, &p).unwrap_or_else(|_| "hash-error".into());
            bins.push_str(&format!("{fname:<26} {sz:>10} B  {hash}\n"));
        }
    }
    if bins.is_empty() {
        bins.push_str("(no aether*.exe found in install directory)\n");
    }
    let _ = fs::write(stage.join("binaries.txt"), bins);

    // 3. settings-sanitized.ini (never calendar-login.ini or cal_accounts.dat)
    if let Ok(raw) = fs::read_to_string(dir.join("settings.ini")) {
        let _ = fs::write(stage.join("settings-sanitized.ini"), sanitize_ini_text(&raw));
    }

    // 4. Redacted logs
    for (src, dst) in [
        (dir.join("boot.log"), "boot.log"),
        (dir.join("logs").join("crash.log"), "crash.log"),
        (dir.join("crash.log"), "crash-root.log"),
        (dir.join("logs").join("shell.log"), "shell.log"),
    ] {
        if let Some(tail) = read_sanitized_log_tail(&src, 400) {
            let _ = fs::write(stage.join("logs").join(dst), tail);
        }
    }

    // 5. Zip everything with aether-zip
    let mut items = Vec::new();
    if let Ok(rd) = fs::read_dir(&stage) {
        for e in rd.flatten() {
            items.push(e.path());
        }
    }
    if let Some(parent) = zip_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let res = aether_zip::create(&zip_path, &stage, &items, 6, 128, &aether_zip::Progress::default())
        .map_err(|e| format!("failed to pack diagnostic bundle: {e}"));
    let _ = fs::remove_dir_all(&stage);
    res?;
    Ok(zip_path)
}

/// Export AetherRS desktop profile (taskbar, theme, widgets, preferences — strictly zero secrets)
/// to a portable `.aetherbackup` ZIP file.
pub fn export_profile_zip(out_path: Option<&Path>) -> Result<PathBuf, String> {
    export_profile_zip_from(&install_dir(), out_path)
}

pub fn export_profile_zip_from(src_dir: &Path, out_path: Option<&Path>) -> Result<PathBuf, String> {
    let zip_path = out_path
        .map(PathBuf::from)
        .unwrap_or_else(|| desktop_or_temp(&format!("AetherRS-Profile-{}.aetherbackup", timestamp_slug())));
    let stage = std::env::temp_dir().join(format!(
        "aether-prof-exp-{}-{}",
        std::process::id(),
        timestamp_slug()
    ));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| format!("stage dir failed: {e}"))?;

    let mut exported = Vec::new();
    for &name in PROFILE_ALLOWLIST {
        let p = src_dir.join(name);
        if let Ok(raw) = fs::read_to_string(&p) {
            let safe = if name.eq_ignore_ascii_case("settings.ini") {
                sanitize_ini_text(&raw)
            } else {
                raw
            };
            if fs::write(stage.join(name), safe).is_ok() {
                exported.push(name);
            }
        }
    }
    if exported.is_empty() {
        let _ = fs::remove_dir_all(&stage);
        return Err("No AetherRS profile files found to export.".into());
    }
    let manifest = format!(
        "format=aether-profile-v1\nversion={}\nsecrets=excluded\nfiles={}\n",
        env!("CARGO_PKG_VERSION"),
        exported.join(",")
    );
    let _ = fs::write(stage.join("profile-manifest.txt"), manifest);

    let items: Vec<PathBuf> = fs::read_dir(&stage)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .collect();
    if let Some(parent) = zip_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let res = aether_zip::create(&zip_path, &stage, &items, 6, 128, &aether_zip::Progress::default())
        .map_err(|e| format!("failed to write profile backup: {e}"));
    let _ = fs::remove_dir_all(&stage);
    res?;
    Ok(zip_path)
}

/// Safely restore an `.aetherbackup` ZIP profile into AetherRS (strict allowlist, zero executables,
/// automatic pre-restore snapshot, and live `AetherRS.SettingsChanged` broadcast).
pub fn import_profile_zip(zip_path: &Path) -> Result<String, String> {
    let msg = import_profile_zip_into(zip_path, &install_dir())?;
    let m = settings_msg();
    if m != 0 {
        // SAFETY: async broadcast notification to shell and open apps.
        unsafe {
            let _ = PostMessageW(Some(HWND_BROADCAST), m, WPARAM(0), LPARAM(0));
        }
    }
    Ok(msg)
}

pub fn import_profile_zip_into(zip_path: &Path, dst_dir: &Path) -> Result<String, String> {
    if !zip_path.is_file() {
        return Err(format!("Backup file not found: {}", zip_path.display()));
    }
    let stage = std::env::temp_dir().join(format!(
        "aether-prof-imp-{}-{}",
        std::process::id(),
        timestamp_slug()
    ));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| format!("stage dir failed: {e}"))?;

    if let Err(e) = aether_zip::extract(zip_path, &stage, &aether_zip::Progress::default()) {
        let _ = fs::remove_dir_all(&stage);
        return Err(format!("Invalid or corrupted profile backup: {e}"));
    }

    let _ = fs::create_dir_all(dst_dir);
    // Automatic pre-restore safety snapshot of settings.ini
    let cur_ini = dst_dir.join("settings.ini");
    if cur_ini.is_file() {
        if let Err(e) = fs::copy(&cur_ini, dst_dir.join("settings.ini.pre-restore.bak")) {
            let _ = fs::remove_dir_all(&stage);
            return Err(format!("The settings of now could not be kept, so nothing was changed: {e}"));
        }
    }

    let mut restored = 0usize;
    for &name in PROFILE_ALLOWLIST {
        let src = stage.join(name);
        if !src.is_file() {
            continue;
        }
        let sz = fs::metadata(&src).map_or(u64::MAX, |m| m.len());
        if sz > MAX_PROFILE_FILE_BYTES {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&src) {
            let clean = if name.eq_ignore_ascii_case("settings.ini") {
                sanitize_ini_text(&raw)
            } else {
                raw
            };
            if aether_core::save::keep(dst_dir.join(name), clean) {
                restored += 1;
            }
        }
    }
    let _ = fs::remove_dir_all(&stage);
    if restored == 0 {
        return Err("Archive contained no recognized AetherRS profile files.".into());
    }
    Ok(format!(
        "Restored {restored} profile file(s) (previous settings saved to settings.ini.pre-restore.bak)."
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_history_of_settings_knows_every_secret_word() {
        assert!(aether_schema::SENSITIVE_KEY_WORDS.iter().all(|w| aether_core::ini_history::sounds_secret(w)));
    }

    use super::*;

    #[test]
    fn sanitize_ini_strips_secrets_and_tokens() {
        let raw = "[shell]\ntheme=dark\nmode=1\n[calendar]\ngoogle_client_secret=dpapi:deadbeef\nrefresh_token=abc123\nemail=user@example.com\n";
        let clean = sanitize_ini_text(raw);
        assert!(clean.contains("theme=dark"));
        assert!(clean.contains("mode=1"));
        assert!(clean.contains("google_client_secret=<REDACTED>"));
        assert!(clean.contains("refresh_token=<REDACTED>"));
        assert!(clean.contains("email=<REDACTED>"));
        assert!(!clean.contains("deadbeef"));
        assert!(!clean.contains("abc123"));
        assert!(!clean.contains("user@example.com"));
    }

    #[test]
    fn profile_zip_roundtrip_excludes_secrets_and_executables() {
        let root = std::env::temp_dir().join(format!("aether-prof-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        fs::write(src.join("settings.ini"), "[shell]\ntheme=dark\nmode=1\nsecret_token=xyz\n").unwrap();
        fs::write(src.join("widgets.ini"), "[clock]\nx=10\n").unwrap();
        fs::write(src.join("calendar-login.ini"), "google_client_secret=TOPSECRET\n").unwrap();
        fs::write(src.join("evil.exe"), b"MZ").unwrap();

        let archive = root.join("test.aetherbackup");
        export_profile_zip_from(&src, Some(&archive)).unwrap();
        assert!(archive.is_file());

        let msg = import_profile_zip_into(&archive, &dst).unwrap();
        assert!(msg.contains("Restored 2 profile file(s)"));
        let restored_ini = fs::read_to_string(dst.join("settings.ini")).unwrap();
        assert!(restored_ini.contains("theme=dark"));
        assert!(!restored_ini.contains("xyz"));
        assert!(dst.join("widgets.ini").is_file());
        assert!(!dst.join("calendar-login.ini").exists());
        assert!(!dst.join("evil.exe").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
