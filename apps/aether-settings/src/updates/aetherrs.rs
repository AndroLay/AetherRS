//! A new version of AetherRS: looking for it, checking what was downloaded, and starting its setup.
//! Whether a setup may be started is decided by `may_start` alone, which downloads nothing and changes nothing.


use windows::core::PCWSTR;

use crate::os::open;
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
    let have: String = aether_shell_core::agenda::cal_oauth::sha256(file).iter().map(|b| format!("{b:02x}")).collect();
    sums.lines().filter_map(|l| l.split_once(char::is_whitespace)).any(|(h, n)| n.trim().trim_start_matches('*') == name && h.trim_start_matches('\u{FEFF}').eq_ignore_ascii_case(&have))
}

/// What was downloaded for one version. `None`: it could not be downloaded.
pub struct Release<'a> {
    pub setup: &'a [u8],
    /// `SHA256SUMS.txt`.
    pub sums: Option<&'a [u8]>,
    /// `SHA256SUMS.sig`.
    pub signature: Option<&'a str>,
}

/// May the setup of version `tag` be started? It must be named in the list of checksums, and once this program knows a
/// key for releases, the list must be signed with it and not be older than `newest_seen`.
/// Returns the time in a signature that was checked, to be remembered as `newest_seen`. `more_keys` is for tests.
pub fn may_start(tag: &str, r: &Release, newest_seen: u64, more_keys: &[(&str, [u8; 64])]) -> Result<Option<u64>, String> {
    use aether_core::crypto;
    let must_be_signed = crypto::has_embedded_keys() || !more_keys.is_empty();
    let mut signed_at = None;
    if let Some(text) = r.signature {
        let env = crypto::SigEnvelope::parse(text).map_err(|e| format!("Invalid release signature envelope for {tag}: {e}"))?;
        if must_be_signed {
            crypto::verify_envelope(&env, r.sums.unwrap_or(&[]), newest_seen, more_keys)
                .map_err(|e| format!("Rejected untrusted AetherRS {tag} release signature: {e}"))?;
            signed_at = Some(env.published_at);
        }
    } else if must_be_signed {
        return Err(format!("Missing required CNG signature SHA256SUMS.sig for AetherRS {tag}"));
    }
    // Half a file, or one that is not what was released, is never started.
    let list = r.sums.and_then(|b| std::str::from_utf8(b).ok());
    if r.setup.len() <= LEAST_SETUP || !list.is_some_and(|l| is_listed(l, "AetherRS-Setup.exe", r.setup)) {
        return Err(format!("The download of AetherRS {tag} doesn't match its checksum"));
    }
    Ok(signed_at)
}

/// No setup of ours is this small; an error page is.
const LEAST_SETUP: usize = 256 * 1024;

/// The tag becomes part of an address and of a file name.
fn is_version(tag: &str) -> bool {
    parse_semver(tag).is_some() && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
}

/// Download `AetherRS-Setup.exe` for `tag` from GitHub Releases and launch it (silently if `silent == true`).
pub fn download_and_launch_update(tag: &str, silent: bool) -> Result<String, String> {
    let tag = tag.trim().trim_matches('"');
    if !is_version(tag) {
        return Err("GitHub named a version that is none".into());
    }
    let from = format!("https://github.com/AndroLay/AetherRS/releases/download/{tag}");
    let dst = std::env::temp_dir().join(format!("AetherRS-Update-{tag}.exe"));
    fetch(&format!("{from}/AetherRS-Setup.exe"), &dst)?;
    let small = |name: &str, end: &str| {
        let to = dst.with_extension(end);
        let got = fetch(&format!("{from}/{name}"), &to).ok().and_then(|()| std::fs::read(&to).ok());
        let _ = std::fs::remove_file(&to);
        got
    };
    let sums = small("SHA256SUMS.txt", "sha256");
    let signature = small("SHA256SUMS.sig", "sig").and_then(|b| String::from_utf8(b).ok());
    let setup = std::fs::read(&dst).unwrap_or_default();

    let ini = crate::ini::IniStore::new();
    let newest_seen = ini.get("updates", "last_published_at").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let release = Release { setup: &setup, sums: sums.as_deref(), signature: signature.as_deref() };
    let signed_at = may_start(tag, &release, newest_seen, &[]).inspect_err(|_| {
        let _ = std::fs::remove_file(&dst);
    })?;
    if let Some(at) = signed_at {
        let _ = ini.set("updates", "last_published_at", &at.to_string());
    }
    let mut cmd = aether_core::start::Command::new(&dst);
    if silent {
        cmd.arg("--silent");
    }
    cmd.spawn().map_err(|e| format!("Failed to launch installer: {e}"))?;
    Ok(format!("Downloaded & launched AetherRS {tag} updater"))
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

/// Is it time to look again? Twice a day.
fn is_due(now: u64, last: u64) -> bool {
    now.saturating_sub(last) >= 12 * 3600
}

/// Looks for a new version and installs it, without asking (`aethersettings.exe --bg-auto-update`). Returns when it is done.
pub fn update_in_background() {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let last = crate::reg::get_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if !is_due(now_secs, last) {
        return;
    }
    // An update starts the desktop again: not in the middle of a game.
    while aether_shell_core::files::file_ops::is_fullscreen_busy() {
        std::thread::sleep(std::time::Duration::from_secs(120));
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, "LastAutoUpdateCheck", &now_secs.to_string());
    let Some(latest_tag) = fetch_latest_github_tag() else {
        return;
    };
    if crate::version::is_newer_than_current(&latest_tag) {
        if aether_shell_core::devices::printers::has_active_print_jobs() {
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

/// The button in Settings: looks, and starts the setup of a new version.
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
    use aether_core::crypto;

    /// A setup of the usual size and the list that names it.
    fn released() -> (Vec<u8>, String) {
        let setup = vec![7u8; LEAST_SETUP + 1];
        let sum: String = aether_shell_core::agenda::cal_oauth::sha256(&setup).iter().map(|b| format!("{b:02x}")).collect();
        (setup, format!("{sum}  AetherRS-Setup.exe\n"))
    }

    #[test]
    fn only_what_the_list_names_is_started() {
        let (setup, sums) = released();
        let ask = |setup: &[u8], sums: Option<&str>| may_start("v0.8.0", &Release { setup, sums: sums.map(str::as_bytes), signature: None }, 0, &[]);
        if crypto::has_embedded_keys() {
            return; // Then nothing is started without a signature; see the next test.
        }
        assert_eq!(ask(&setup, Some(&sums)), Ok(None));
        let mut other = setup.clone();
        other[9] = 8;
        assert!(ask(&other, Some(&sums)).is_err(), "another content");
        assert!(ask(&setup[..LEAST_SETUP], Some(&sums)).is_err(), "half a file");
        assert!(ask(&setup, None).is_err(), "no list");
        assert!(ask(b"", Some("")).is_err());
    }

    #[test]
    fn with_a_key_only_a_signed_and_newer_release_is_started() {
        let (setup, sums) = released();
        let key = crypto::generate_p256_keypair().unwrap();
        let text = crypto::sign_envelope("test", 1000, &key.priv_blob_b64, sums.as_bytes()).unwrap().format();
        let keys = [("test", crypto::decode_hex_64(&key.pub_xy_hex).unwrap())];
        let ask = |sums: &str, signature: Option<&str>, seen: u64| {
            may_start("v0.8.0", &Release { setup: &setup, sums: Some(sums.as_bytes()), signature }, seen, &keys)
        };
        assert_eq!(ask(&sums, Some(&text), 1000), Ok(Some(1000)));
        assert!(ask(&sums, Some(&text), 1001).is_err(), "older than one that was seen");
        assert!(ask(&sums, None, 0).is_err(), "no signature");
        assert!(ask(&sums, Some("nothing"), 0).is_err(), "no real signature");
        assert!(ask(&format!("{sums} "), Some(&text), 0).is_err(), "the list was changed after it was signed");
    }

    #[test]
    fn versions_and_times() {
        for ok in ["v0.8.0", "1.0.0-rc1", "0.8.0+b12"] {
            assert!(is_version(ok), "{ok}");
        }
        for bad in ["", "latest", "v0.8.0/../x", "0.8 0", "0.8.0\\x"] {
            assert!(!is_version(bad), "{bad}");
        }
        assert!(is_due(12 * 3600, 0) && !is_due(12 * 3600, 60));
    }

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
}
