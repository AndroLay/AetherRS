fn stop_all_aether_safely(dir: &Path) -> String {
    let (stopped, explorer_ok) = stop_desktop_shell_only(dir, true);
    crate::to_windows::leave_shortcuts();
    let desk = if explorer_ok {
        "The Windows desktop is back"
    } else {
        "started Windows Explorer"
    };
    if stopped == 0 {
        format!("{desk} · AetherRS desktop was off already")
    } else {
        format!("{desk} · AetherRS desktop is off (open apps stayed open)")
    }
}

pub(crate) fn is_process_running(exe_name: &str) -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

fn is_explorer_shell() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    unsafe {
        let sw = GetShellWindow();
        if sw.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(sw, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(hp);
        if !ok {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case("explorer.exe"))
    }
}

fn set_governor_running(enable: bool, dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    if !enable {
        let _ = terminate_by_name("aethergov.exe");
        let _ = std::process::Command::new(&gov).arg("restore").current_dir(dir).creation_flags(CREATE_NO_WINDOW).output();
        return "The background app optimizer is off".into();
    }
    let store = Store::new();
    if store.get("governor", "profile").is_some_and(|v| v.trim().eq_ignore_ascii_case("off")) {
        let _ = store.set("governor", "profile", Some("balanced"));
    }
    if is_process_running("aethergov.exe") {
        return "The background app optimizer is on already".into();
    }
    match std::process::Command::new(&gov)
        .args(["run", "--hidden"])
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(_) => "The background app optimizer is on".into(),
        Err(_) => "The background app optimizer could not be started".into(),
    }
}

fn gov_apply_now(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    match std::process::Command::new(&gov).arg("apply").current_dir(dir).creation_flags(CREATE_NO_WINDOW).output() {
        Ok(o) => {
            let line = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("Memory was freed").trim().to_string();
            if line.is_empty() { "Memory was freed".into() } else { line }
        }
        Err(_) => "Memory could not be freed".into(),
    }
}

fn gov_restore_now(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    let ok = std::process::Command::new(&gov).arg("restore").current_dir(dir).creation_flags(CREATE_NO_WINDOW).status().is_ok_and(|s| s.success());
    if ok {
        "All apps run at normal speed again".into()
    } else {
        "The normal speed could not be brought back".into()
    }
}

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
    let have: String = crate::shell::cal_oauth::sha256(file).iter().map(|b| format!("{b:02x}")).collect();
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

/// Non-blocking background auto-updater spawned at `aethershell` / `apps_triggers` startup.
/// Respects `[shell] autoupdate` (default `1`) and checks GitHub Releases at most once every 12 hours.
pub fn spawn_background_auto_update() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(18));
        run_background_auto_update_sync();
    });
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
    while crate::shell::game::playing() {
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

/// Headless background helper commands run by `aethersettings.exe` on behalf of `aethershell.exe`,
/// keeping the Settings schema, theme engine, workspace manager, and update client out of `aethershell.exe`.
pub fn run_bg_command() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first()?.as_str();
    match first {
        "--bg-auto-update" => {
            run_background_auto_update_sync();
            Some(0)
        }
        "--bg-setup-if-new" => {
            super::setup::open_if_new();
            Some(0)
        }
        "--bg-app-updates" => {
            if let Some((title, body)) = crate::updates::check_reminder_once() {
                let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
                crate::reg::set_string(
                    crate::reg::OUR_KEY,
                    "PendingAppUpdateNotice",
                    &format!("{}\t{}", clean(&title), clean(&body)),
                );
            }
            Some(0)
        }
        "--bg-theme" => {
            let name = args.get(1).map(String::as_str).unwrap_or("");
            let ok = !name.is_empty() && super::themes::use_named(&Store::new(), name);
            Some(if ok { 0 } else { 1 })
        }
        "--bg-theme-back" => {
            let ok = super::themes::go_back(&Store::new());
            Some(if ok { 0 } else { 1 })
        }
        "--bg-space" | "--bg-space-next" => {
            let store = Store::new();
            let r = if first == "--bg-space" {
                let name = args.get(1).map(String::as_str).unwrap_or("");
                super::spaces::go(&store, name)
            } else {
                super::spaces::next(&store).unwrap_or_else(|| Err("Add workspaces in Settings first".into()))
            };
            let msg = r.unwrap_or_else(|e| e);
            if !msg.is_empty() {
                crate::reg::set_string(crate::reg::OUR_KEY, "SpaceSaid", &msg);
            }
            notify_shell();
            Some(0)
        }
        _ => None,
    }
}

fn check_aether_updates() -> String {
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

fn backup_file_path() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Desktop").join("AetherRS-Backup.aether"))
        .unwrap_or_else(|| install_dir().join("AetherRS-Backup.aether"))
}

const BACKUP_FILES: &[&str] = &[
    "settings.ini",
    "widgets.ini",
    "file-tags.ini",
    "start-links.ini",
    "files-session.txt",
];

/// The apps of this PC as `updates::bundle` writes them. Never a file of AetherRS.
const APP_LIST: &str = "apps.txt";
/// Before the name of a theme, and of a theme with icons; the second is written in base64.
const THEME: &str = "themes/";
const PACK: &str = "packs/";
/// How a workspace looks. The programs it opens stay out: a file must not bring something that is started later.
const SPACE: &str = "workspaces/";
/// Themes with pictures can be large; what does not fit is left out, and said.
const MOST_THEMES: usize = 60 << 20;

/// Strip user profile paths, user name, and computer name from a diagnostic log line (U1).
pub fn sanitize_diag_line(line: &str, user: &str, computer: &str, profile: &str) -> String {
    let mut s = line.to_string();
    if !profile.is_empty() {
        s = replace_ci(&s, profile, "<USERPROFILE>");
    }
    if !user.is_empty() && user.len() >= 2 {
        s = replace_ci(&s, &format!("\\{user}\\"), "\\<USER>\\");
        s = replace_ci(&s, &format!("/{user}/"), "/<USER>/");
    }
    if !computer.is_empty() && computer.len() >= 2 {
        s = replace_ci(&s, computer, "<PC>");
    }
    aether_core::diag::redact_sensitive(&s)
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let low_h = haystack.to_ascii_lowercase();
    let low_n = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while let Some(pos) = low_h[i..].find(&low_n) {
        out.push_str(&haystack[i..i + pos]);
        out.push_str(replacement);
        i += pos + needle.len();
    }
    out.push_str(&haystack[i..]);
    out
}

fn process_memory_line(exe_name: &str) -> String {
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: read-only process snapshot and memory counter query.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return format!("{exe_name}: unavailable");
        };
        if snap == INVALID_HANDLE_VALUE {
            return format!("{exe_name}: unavailable");
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Vec::new();
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let n = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..n]);
                if name.eq_ignore_ascii_case(exe_name) {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                            ..Default::default()
                        };
                        if K32GetProcessMemoryInfo(h, (&raw mut pmc).cast(), pmc.cb).as_bool() {
                            found.push(format!(
                                "pid={} private={:.1}MB workingSet={:.1}MB",
                                pe.th32ProcessID,
                                pmc.PrivateUsage as f64 / (1024.0 * 1024.0),
                                pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)
                            ));
                        }
                        let _ = CloseHandle(h);
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        if found.is_empty() {
            format!("{exe_name}: not running")
        } else {
            format!("{exe_name}: {}", found.join("; "))
        }
    }
}

fn export_diag_report(dir: &Path) -> String {
    if let Ok(zip) = crate::diag_bundle::export_diagnostic_bundle(None) {
        return format!(
            "Saved privacy-safe diagnostic bundle to Desktop: {}",
            zip.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    let user = std::env::var("USERNAME").unwrap_or_default();
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let store = Store::new();
    let mode = store.get("shell", "mode").unwrap_or_else(|| "aether".into());
    let stop_hosts = store.get("shell", "stopHosts").unwrap_or_default();
    let theme = store.get("shell", "theme").unwrap_or_default();
    let lang = store.get("shell", "lang").unwrap_or_default();
    let ver = crate::version::display_full();
    // SAFETY: GetSystemMetrics has no preconditions.
    let monitors = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CMONITORS)
    };
    let mut report = String::new();
    report.push_str("AetherRS Privacy-Safe Diagnostic Report\n");
    report.push_str("=======================================\n");
    report.push_str("Note: Personal names, user profile paths, and computer name are redacted.\n");
    report.push_str("Nothing is sent automatically; review before sharing.\n\n");
    report.push_str(&format!("Version: {ver}\n"));
    report.push_str(&format!("Shell mode: {mode}\n"));
    report.push_str(&format!("Theme: {theme} | Language: {lang}\n"));
    report.push_str(&format!("Monitors: {monitors}\n"));
    let (sh_run, exp_run, _, _) = live_status_signature();
    report.push_str(&format!("Shell running: {sh_run} | Explorer running: {exp_run}\n"));
    report.push_str(&format!("Windows Widgets policy: {:?}\n", crate::win_widgets_policy::state()));
    report.push_str(&format!("Game Bar enabled: {}\n", crate::gamebar::is_enabled()));
    report.push_str(&format!("stopHosts: {stop_hosts}\n\n"));
    report.push_str("Memory snapshot (U2)\n--------------------\n");
    report.push_str(&format!("{}\n", process_memory_line("aethershell.exe")));
    report.push_str(&format!("{}\n", process_memory_line("aethersettings.exe")));
    report.push_str(&format!("{}\n\n", process_memory_line("aetherfiles.exe")));
    report.push_str("Recent boot.log (last 80 sanitized lines)\n-----------------------------------------\n");
    if let Ok(raw) = std::fs::read_to_string(dir.join("boot.log")) {
        let lines: Vec<&str> = raw.lines().collect();
        let start = lines.len().saturating_sub(80);
        for l in &lines[start..] {
            report.push_str(&sanitize_diag_line(l, &user, &computer, &profile));
            report.push('\n');
        }
    } else {
        report.push_str("(no boot.log found)\n");
    }
    let out = backup_file_path().parent().unwrap_or(dir).join("AetherRS-diagnostic.txt");
    match std::fs::write(&out, report) {
        Ok(()) => format!("Saved privacy-safe report to Desktop: {}", out.file_name().unwrap_or_default().to_string_lossy()),
        Err(e) => format!("Could not save diagnostic report: {e}"),
    }
}

/// Path inside the user's Desktop folder for exports/presets.
pub fn backup_file_path_desktop(file_name: &str) -> PathBuf {
    backup_file_path().parent().unwrap_or_else(|| Path::new(".")).join(file_name)
}

/// First without the list of apps, so that there is a file even when the window is closed; then again with it.
fn export_aether_backup(dir: PathBuf) -> String {
    let (bundle, count, left_out) = bundle_of(&dir);
    if count == 0 {
        return "No configuration files found to export.".into();
    }
    let out = backup_file_path();
    if let Err(e) = std::fs::write(&out, &bundle) {
        return format!("Failed to write backup: {e}");
    }
    crate::updates::bundle::beside(move || {
        let Some(apps) = crate::updates::bundle::written() else {
            return ("Your settings and themes are saved. The list of your apps could not be read".into(), false);
        };
        let mut all = bundle;
        add_part(&mut all, APP_LIST, &apps);
        let new = out.with_extension("aether.new");
        if std::fs::write(&new, all).and_then(|()| std::fs::rename(&new, &out)).is_err() {
            return ("Your settings and themes are saved. The list of your apps could not be written".into(), false);
        }
        match left_out {
            0 => ("Saved on the desktop: your settings, themes, and the list of your apps".into(), true),
            n => (format!("Saved on the desktop. Themes too large for the file: {n}"), true),
        }
    });
    "Saving. Your apps are listed too, that takes a moment".into()
}

fn add_part(bundle: &mut String, name: &str, text: &str) {
    bundle.push_str(&format!("===FILE:{name}:{}===\n", text.len()));
    bundle.push_str(text);
    if !text.ends_with('\n') {
        bundle.push('\n');
    }
}

/// The backup without the apps, how many parts it has, and how many themes were left out.
fn bundle_of(dir: &Path) -> (String, usize, usize) {
    let mut bundle = String::from("AETHER_BACKUP_V1\n");
    let (mut count, mut left_out, mut room) = (0, 0, MOST_THEMES);
    for name in BACKUP_FILES {
        if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
            add_part(&mut bundle, name, &text);
            count += 1;
        }
    }
    let start_pic_path = dir.join(super::start_pic::FILE);
    if let Ok(meta) = std::fs::metadata(&start_pic_path) {
        if meta.len() > 0 && meta.len() <= 2 * 1024 * 1024 {
            if let Ok(bytes) = std::fs::read(&start_pic_path) {
                let b64 = super::win_bg::base64_encode(&bytes);
                add_part(&mut bundle, "start-button.png.b64", &b64);
                count += 1;
            }
        }
    }
    let themes = super::themes::folder();
    for (sub, before, ends) in [(themes.clone(), THEME, super::themes::EXTENSION), (super::spaces::folder(), SPACE, super::themes::EXTENSION), (themes.join(".packs"), PACK, crate::themepack::EXTENSION)] {
        for e in std::fs::read_dir(sub).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let own = p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ends)) && part_ok(&format!("{before}{name}"));
            if !own {
                continue;
            }
            let size = e.metadata().map_or(0, |m| m.len() as usize);
            if size > room {
                left_out += 1;
                continue;
            }
            let text = if before == PACK { std::fs::read(&p).ok().map(|b| super::win_bg::base64_encode(&b)) } else { std::fs::read_to_string(&p).ok() };
            if let Some(t) = text {
                room -= size;
                add_part(&mut bundle, &format!("{before}{name}"), &t);
                count += 1;
            }
        }
    }
    (bundle, count, left_out)
}

/// A part a backup may have. A theme is only a name, never a way to another folder.
fn part_ok(name: &str) -> bool {
    let theme = |n: &str, ends: &str| {
        let stem = n.len().checked_sub(ends.len() + 1).filter(|&at| n.is_char_boundary(at) && n[at..].eq_ignore_ascii_case(&format!(".{ends}"))).map(|at| &n[..at]);
        stem.is_some_and(|s| !s.is_empty() && super::themes::file_name(s) == s)
    };
    BACKUP_FILES.contains(&name)
        || name == APP_LIST
        || name == "start-button.png.b64"
        || name.strip_prefix(THEME).is_some_and(|n| theme(n, super::themes::EXTENSION))
        || name.strip_prefix(SPACE).is_some_and(|n| theme(n, super::themes::EXTENSION))
        || name.strip_prefix(PACK).is_some_and(|n| theme(n, crate::themepack::EXTENSION))
}

/// The list of apps in the backup at `p`.
pub fn apps_in_backup(p: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(p).ok()?;
    read_backup(&raw)?.into_iter().find(|f| f.0 == APP_LIST).map(|f| f.1.to_string())
}

/// The backup on the desktop, or the one the user points at.
pub fn choose_backup(owner: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    let usual = backup_file_path();
    if usual.is_file() { Some(usual) } else { crate::tools::img::open_file_dialog(owner, "AetherRS backup", "*.aether") }
}

/// The files in a backup. Nothing is given back when any part of it is not as it should be.
fn read_backup(raw: &str) -> Option<Vec<(&str, &str)>> {
    let mut rest = raw.strip_prefix("AETHER_BACKUP_V1\n")?;
    let mut out = Vec::new();
    while !rest.trim().is_empty() {
        let (head, body) = rest.split_once("===\n")?;
        let (name, len) = head.strip_prefix("===FILE:")?.rsplit_once(':')?;
        let text = body.get(..len.parse().ok()?)?;
        if !part_ok(name) || text.contains('\0') || out.iter().any(|(n, _)| *n == name) {
            return None;
        }
        out.push((name, text));
        rest = &body[text.len()..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    (!out.is_empty()).then_some(out)
}

/// Themes of a backup come beside those that are here; one with the same name stays as it is.
fn bring_themes(all: &[(&str, &str)]) {
    let to = super::themes::folder();
    for (name, text) in all {
        let place = name.strip_prefix(THEME).map(|n| (&to, n));
        let spaces = super::spaces::folder();
        if let Some((dir, n)) = place.or_else(|| name.strip_prefix(SPACE).map(|n| (&spaces, n))) {
            let p = dir.join(n);
            if !p.exists() && super::themes::read(text).is_some() {
                let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&p, text));
            }
        } else if let Some(n) = name.strip_prefix(PACK) {
            let own = to.join(Path::new(n).file_stem().unwrap_or_default());
            let kept = to.join(".packs").join(n);
            let bytes = crate::shell::slideshow::base64_decode(text.as_bytes()).filter(|_| !own.exists());
            // Read and checked like a pack somebody gives away.
            if let Some((b, pack)) = bytes.and_then(|b| crate::themepack::read(&b).ok().map(|p| (b, p))) {
                let _ = std::fs::create_dir_all(to.join(".packs")).and_then(|()| std::fs::write(&kept, &b));
                let _ = crate::themepack::install(&pack, &own);
            }
        }
    }
}

fn import_aether_backup(dir: &Path) -> String {
    let Some(src) = choose_backup(windows::Win32::Foundation::HWND::default()) else { return String::new() };
    let Ok(raw) = std::fs::read_to_string(&src) else {
        return format!("Backup file not found at {}", src.display());
    };
    let Some(all) = read_backup(&raw) else { return "This backup is damaged. Nothing was changed.".into() };
    let files: Vec<_> = all.iter().copied().filter(|f| BACKUP_FILES.contains(&f.0)).collect();
    // What is there now is kept, and comes back when something can't be written.
    let kept = dir.join("backup").join("settings-before-restore");
    let _ = std::fs::remove_dir_all(&kept);
    if std::fs::create_dir_all(&kept).is_err() {
        return "The settings of today could not be saved first. Nothing was changed.".into();
    }
    for (name, _) in &files {
        let now = dir.join(name);
        if now.exists() && std::fs::copy(&now, kept.join(name)).is_err() {
            return "The settings of today could not be saved first. Nothing was changed.".into();
        }
    }
    let put = |name: &str, text: &str| {
        let new = dir.join(format!("{name}.new"));
        std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, dir.join(name)))
    };
    for (i, (name, text)) in files.iter().enumerate() {
        if put(name, text).is_err() {
            for (n, _) in &files[..i] {
                if std::fs::copy(kept.join(n), dir.join(n)).is_err() {
                    let _ = std::fs::remove_file(dir.join(n));
                }
            }
            return "The settings could not be written. Everything is as it was.".into();
        }
    }
    bring_themes(&all);
    if let Some((_, b64)) = all.iter().find(|f| f.0 == "start-button.png.b64") {
        if let Some(bytes) = crate::shell::slideshow::base64_decode(b64.as_bytes()) {
            const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
            if bytes.len() <= 2 * 1024 * 1024 && bytes.starts_with(PNG_MAGIC) {
                let dst = dir.join(super::start_pic::FILE);
                let tmp = dst.with_extension("new");
                if std::fs::write(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, &dst)).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        }
    }
    let more = all.iter().find(|f| f.0 == APP_LIST).is_some_and(|f| !crate::updates::bundle::take_over(f.1).is_empty());
    notify_shell();
    if more {
        return "Restored. The apps of your old PC are under Set up AetherRS".into();
    }
    format!("Restored {} config files from {} (reloaded)", files.len(), src.display())
}

#[cfg(test)]
mod backup_tests {
    #[test]
    fn a_damaged_backup_changes_nothing() {
        let good = "AETHER_BACKUP_V1\n===FILE:settings.ini:9===\ntheme=\u{e9}\n\n===FILE:widgets.ini:2===\nab\n";
        assert_eq!(super::read_backup(good).unwrap(), [("settings.ini", "theme=\u{e9}\n"), ("widgets.ini", "ab")]);
        for bad in ["", "AETHER_BACKUP_V1\n", "AETHER_BACKUP_V1\n===FILE:settings.ini:900===\nab\n", "AETHER_BACKUP_V1\n===FILE:..\\x.exe:2===\nab\n", "AETHER_BACKUP_V1\n===FILE:settings.ini:7===\ntheme=\u{e9}\n"] {
            assert!(super::read_backup(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_theme_in_a_backup_stays_in_its_folder() {
        for ok in ["apps.txt", "themes/Paper.aethertheme", "packs/My look.aetherpack"] {
            assert!(super::part_ok(ok), "{ok}");
        }
        for bad in ["themes/../x.aethertheme", "themes/a\\b.aethertheme", "themes/.aethertheme", "packs/x.exe", "x.aethertheme", "themes/a.aethertheme/b"] {
            assert!(!super::part_ok(bad), "{bad}");
        }
        for b in [&b""[..], b"a", b"ab", b"abc", b"abcd"] {
            assert_eq!(crate::shell::slideshow::base64_decode(super::super::win_bg::base64_encode(b).as_bytes()).unwrap(), b);
        }
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn semver_and_tag_parsing() {
        assert_eq!(parse_semver("v0.4.1"), Some((0, 4, 1)));
        assert_eq!(parse_semver("1.0.0-rc1"), Some((1, 0, 0)));
        assert!(parse_semver("v1.0.0").unwrap() > parse_semver("0.4.1").unwrap());
        // An update is only started when GitHub's list of checksums names it.
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(super::is_listed(&format!("{abc}  AetherRS-Setup.exe\n"), "AetherRS-Setup.exe", b"abc"));
        assert!(!super::is_listed(&format!("{abc}  AetherRS-Setup.exe\n"), "AetherRS-Setup.exe", b"abd"));
        assert!(!super::is_listed(&format!("{abc}  other.exe\n"), "AetherRS-Setup.exe", b"abc"));
        assert!(!super::is_listed("", "AetherRS-Setup.exe", b""));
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


