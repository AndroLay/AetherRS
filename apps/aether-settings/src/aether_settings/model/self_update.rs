//! Looking for a new version of AetherRS, checking it, and starting its setup.


use windows::core::PCWSTR;

use crate::aether_settings::model::store::Store;
use crate::aether_settings::model::sys_actions::open;
use crate::wide::to_wide_z;

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn extract_json_tag_name(body: &str) -> Option<String> {
    let key = "\"tag_name\"";
    let pos = body.find(key)?;
    let rest = &body[pos + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let after = after.strip_prefix('"')?;
    let end = after.find('"')?;
    let tag = after[..end].trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

#[link(name = "urlmon")]
extern "system" {
    fn URLDownloadToFileW(
        caller: *mut std::ffi::c_void,
        sz_url: *const u16,
        sz_filename: *const u16,
        dw_reserved: u32,
        lpfn_cb: *mut std::ffi::c_void,
    ) -> i32;
}

/// One file from the internet to `dst`.
fn fetch(url: &str, dst: &std::path::Path) -> Result<(), String> {
    let _ = std::fs::remove_file(dst);
    let (url_w, dst_w) = (to_wide_z(url), to_wide_z(&dst.to_string_lossy()));
    // SAFETY: NUL-terminated UTF-16 strings live for the duration of the call.
    let hr = unsafe { URLDownloadToFileW(std::ptr::null_mut(), url_w.as_ptr(), dst_w.as_ptr(), 0, std::ptr::null_mut()) };
    if hr != 0 || !dst.is_file() {
        let _ = std::fs::remove_file(dst);
        return Err(format!("Failed to download {url} (0x{hr:08X})"));
    }
    Ok(())
}

/// Does `SHA256SUMS.txt` name this file with exactly this content?
fn is_listed(sums: &str, name: &str, file: &[u8]) -> bool {
    let have: String = crate::cal_oauth::sha256(file).iter().map(|b| format!("{b:02x}")).collect();
    sums.lines().filter_map(|l| l.split_once(char::is_whitespace)).any(|(h, n)| n.trim().trim_start_matches('*') == name && h.trim_start_matches('\u{FEFF}').eq_ignore_ascii_case(&have))
}

/// Download `AetherRS-Setup.exe` for `tag` from GitHub Releases and launch it (silently if `silent == true`).
pub fn download_and_launch_update(tag: &str, silent: bool) -> Result<String, String> {
    let clean_tag = tag.trim().trim_matches('"');
    // The tag becomes part of an address and of a file name.
    if parse_semver(clean_tag).is_none() || !clean_tag.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) {
        return Err("GitHub named a version that is none".into());
    }
    let from = format!("https://github.com/AndroLay/AetherRS/releases/download/{clean_tag}");
    let dst = std::env::temp_dir().join(format!("AetherRS-Update-{clean_tag}.exe"));
    let sums = dst.with_extension("sha256");
    let sig_file = dst.with_extension("sig");
    fetch(&format!("{from}/AetherRS-Setup.exe"), &dst)?;
    let list_bytes = fetch(&format!("{from}/SHA256SUMS.txt"), &sums)
        .and_then(|()| std::fs::read(&sums).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&sums);
    let list = list_bytes
        .as_ref()
        .ok()
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(str::to_string);

    // Optional/enforced Windows CNG ECDSA P-256 signature verification (`SHA256SUMS.sig`) + anti-downgrade.
    let sig_raw = fetch(&format!("{from}/SHA256SUMS.sig"), &sig_file)
        .and_then(|()| std::fs::read_to_string(&sig_file).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&sig_file);
    if let Ok(sig_txt) = sig_raw {
        let env = aether_core::crypto::SigEnvelope::parse(&sig_txt).map_err(|e| {
            let _ = std::fs::remove_file(&dst);
            format!("Invalid release signature envelope for {clean_tag}: {e}")
        })?;
        let ini = crate::ini::IniStore::new();
        let min_ts = ini
            .get("updates", "last_published_at")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if aether_core::crypto::has_embedded_keys() {
            let payload = list_bytes.as_deref().unwrap_or(&[]);
            aether_core::crypto::verify_envelope(&env, payload, min_ts, &[]).map_err(|e| {
                let _ = std::fs::remove_file(&dst);
                format!("Rejected untrusted AetherRS {clean_tag} release signature: {e}")
            })?;
            let _ = ini.set("updates", "last_published_at", &env.published_at.to_string());
        }
    } else if aether_core::crypto::has_embedded_keys() {
        let _ = std::fs::remove_file(&dst);
        return Err(format!("Missing required CNG signature SHA256SUMS.sig for AetherRS {clean_tag}"));
    }

    // Half a file, or one that is not what was released, is never started.
    let file = std::fs::read(&dst).unwrap_or_default();
    let whole = file.len() > 256 * 1024 && list.is_some_and(|l| is_listed(&l, "AetherRS-Setup.exe", &file));
    if !whole {
        let _ = std::fs::remove_file(&dst);
        return Err(format!("The download of AetherRS {clean_tag} doesn't match its checksum"));
    }
    let mut cmd = std::process::Command::new(&dst);
    if silent {
        cmd.arg("--silent");
    }
    cmd.spawn().map_err(|e| format!("Failed to launch installer: {e}"))?;
    Ok(format!("Downloaded & launched AetherRS {clean_tag} updater"))
}

fn fetch_latest_github_tag() -> Option<String> {
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    };

    const MAX_BYTES: usize = 32 * 1024;
    let cur = env!("CARGO_PKG_VERSION");
    let ua = crate::wide::to_wide_z(&format!("AetherRS/{cur}"));
    let host = crate::wide::to_wide_z("api.github.com");
    let path = crate::wide::to_wide_z("/repos/AndroLay/AetherRS/releases/latest");
    let verb = crate::wide::to_wide_z("GET");
    let hdr = crate::wide::to_wide_z("Accept: application/vnd.github+json\r\n");

    let mut body = Vec::with_capacity(4096);
    let ok = unsafe {
        let sess = WinHttpOpen(
            crate::wide::pcw(&ua),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if sess.is_null() {
            false
        } else {
            let _ = WinHttpSetTimeouts(sess, 4000, 4000, 4000, 4000);
            let conn = WinHttpConnect(sess, crate::wide::pcw(&host), 443, 0);
            let mut got = false;
            if !conn.is_null() {
                let req = WinHttpOpenRequest(
                    conn,
                    crate::wide::pcw(&verb),
                    crate::wide::pcw(&path),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                );
                if !req.is_null() {
                    let sent = WinHttpSendRequest(
                        req,
                        Some(&hdr[..hdr.len() - 1]),
                        None,
                        0,
                        0,
                        0,
                    )
                    .is_ok();
                    if sent && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok() {
                        got = true;
                        loop {
                            let mut avail: u32 = 0;
                            if WinHttpQueryDataAvailable(req, &mut avail).is_err() || avail == 0 {
                                break;
                            }
                            let to_read = (avail as usize).min(MAX_BYTES.saturating_sub(body.len()));
                            if to_read == 0 {
                                break;
                            }
                            let start = body.len();
                            body.resize(start + to_read, 0);
                            let mut read: u32 = 0;
                            if WinHttpReadData(req, body[start..].as_mut_ptr() as *mut _, to_read as u32, &mut read).is_err() {
                                body.truncate(start);
                                break;
                            }
                            body.truncate(start + read as usize);
                            if read == 0 || body.len() >= MAX_BYTES {
                                break;
                            }
                        }
                    }
                    let _ = WinHttpCloseHandle(req);
                }
                let _ = WinHttpCloseHandle(conn);
            }
            let _ = WinHttpCloseHandle(sess);
            got
        }
    };
    if !ok || body.is_empty() {
        return None;
    }
    extract_json_tag_name(&String::from_utf8_lossy(&body))
}

/// Synchronous body of the background GitHub Releases auto-update check (also invoked via `aethersettings.exe --bg-auto-update`).
pub fn run_background_auto_update_sync() {
    let st = Store::new();
    let enabled = st
        .get("shell", "autoupdate")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map(|n| n != 0)
        .unwrap_or(true);
    if !enabled {
        return;
    }
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last = crate::reg::get_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if now_secs.saturating_sub(last) < 12 * 3600 {
        return;
    }
    // An update starts the desktop again: not in the middle of a game.
    while crate::file_ops::is_fullscreen_busy() {
        std::thread::sleep(std::time::Duration::from_secs(120));
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck", &now_secs.to_string());
    let Some(latest_tag) = fetch_latest_github_tag() else {
        return;
    };
    if crate::version::is_newer_than_current(&latest_tag) {
        if crate::printers::has_active_print_jobs() {
            crate::log::log("auto-update deferred: active print job in progress");
            return;
        }
        let act = aether_island_sdk::Activity::new("aether:update", "AetherRS", format!("Updating to {latest_tag}..."))
            .subtitle("Downloading latest GitHub Release")
            .transient_ms(6000);
        let _ = aether_island_sdk::send_to_island(&aether_island_sdk::WireMessage::Upsert(act));
        let _ = download_and_launch_update(&latest_tag, true);
    }
}

pub(crate) fn check_aether_updates() -> String {
    let full = crate::version::display_full();
    let Some(latest_tag) = fetch_latest_github_tag() else {
        return format!("Could not reach GitHub Releases (current: v{full}). Check your internet connection.");
    };
    if crate::version::is_newer_than_current(&latest_tag) {
        match download_and_launch_update(&latest_tag, false) {
            Ok(msg) => format!("Update {latest_tag} found (current: v{full}) — {msg}"),
            Err(_) => {
                open("https://github.com/AndroLay/AetherRS/releases/latest");
                format!("Update available: {latest_tag} (installed: v{full}) — opened Releases page")
            }
        }
    } else {
        format!("AetherRS v{full} is up to date (latest release: {latest_tag})")
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;
    use crate::aether_settings::model::processes::{DESKTOP_SHELL_PROCESSES, USER_APP_PROCESSES};

    #[test]
    fn semver_and_tag_parsing() {
        assert_eq!(parse_semver("v0.4.1"), Some((0, 4, 1)));
        assert_eq!(parse_semver("1.0.0-rc1"), Some((1, 0, 0)));
        assert!(parse_semver("v1.0.0").unwrap() > parse_semver("0.4.1").unwrap());
        // An update is only started when GitHub's list of checksums names it.
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(is_listed(&format!("{abc}  AetherRS-Setup.exe\n"), "AetherRS-Setup.exe", b"abc"));
        assert!(!is_listed(&format!("{abc}  AetherRS-Setup.exe\n"), "AetherRS-Setup.exe", b"abd"));
        assert!(!is_listed(&format!("{abc}  other.exe\n"), "AetherRS-Setup.exe", b"abc"));
        assert!(!is_listed("", "AetherRS-Setup.exe", b""));
        let sample = r#"{"url":"https://api.github.com/...","tag_name":"v0.4.1","draft":false}"#;
        assert_eq!(extract_json_tag_name(sample).as_deref(), Some("v0.4.1"));
    }

    #[test]
    fn shell_daemons_and_user_apps_never_overlap() {
        for &shell in DESKTOP_SHELL_PROCESSES {
            assert!(
                !USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(shell)),
                "desktop daemon {shell} must not be in USER_APP_PROCESSES"
            );
        }
        for app in crate::apps::ALL_APPS {
            assert!(
                USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(app.exe)),
                "user app {} missing from USER_APP_PROCESSES",
                app.exe
            );
            assert!(
                !DESKTOP_SHELL_PROCESSES.iter().any(|s| s.eq_ignore_ascii_case(app.exe)),
                "user app {} must NEVER be in DESKTOP_SHELL_PROCESSES",
                app.exe
            );
        }
        for must_keep in ["aetherfiles.exe", "aethertools.exe", "aethersettings.exe", "aethernotepad.exe", "aethercopy.exe", "aetherrecorder.exe"] {
            assert!(USER_APP_PROCESSES.iter().any(|(u, _)| u.eq_ignore_ascii_case(must_keep)));
            assert!(!DESKTOP_SHELL_PROCESSES.iter().any(|s| s.eq_ignore_ascii_case(must_keep)));
        }
    }
}
