//! Pack installation, safe apply, 1-click rollback snapshot, and Shell/Explorer integration.

use std::fs;
use std::path::{Path, PathBuf};
use aether_core::start::Command;

use aether_core::app_frame::settings_msg;
use aether_core::diag::redact_sensitive;
use aether_core::hash::{hash_file, HashAlg};
use aether_core::ini::{install_dir, IniStore};
use aether_core::wide::{pcw, to_wide_z};
use aether_pack::{extract_validated_pack, PackCategory, ValidationLimits};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, PostMessageW, HWND_BROADCAST, SW_SHOWNORMAL,
};

use crate::catalog::{community_dir, store_root, RevokedList, StoreNav, StorePack};

use aether_schema::{dock_style, is_look_key, is_sensitive_key, look_keys, PROFILE_FILES};

/// One line that says what using this pack changes, counted from what is in it.
pub fn describe_pack_changes(pack: &StorePack) -> String {
    if !pack.apply_ini.is_empty() {
        format!("Changes {} appearance settings \u{b7} Reversible anytime", pack.apply_ini.len())
    } else if pack.widget_id.is_some() {
        "Adds one widget to the desktop \u{b7} Reversible anytime".into()
    } else {
        "There is nothing in this pack that can be used here yet.".into()
    }
}

fn sanitize_ini(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') || t.starts_with('[') {
            out.push_str(&redact_sensitive(line));
            out.push('\n');
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if is_sensitive_key(k) {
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

const BACKUP: &str = "AetherRS-Setup-Backup";

fn backup_dir() -> PathBuf {
    aether_core::folders::desktop().filter(|d| d.is_dir()).unwrap_or_else(store_root)
}

/// A name that no backup has yet: an older one is never written over.
fn new_backup() -> PathBuf {
    let dir = backup_dir();
    let name = |n: usize| if n == 1 { format!("{BACKUP}.aetherbackup") } else { format!("{BACKUP} ({n}).aetherbackup") };
    (1..).map(|n| dir.join(name(n))).find(|p| !p.exists()).unwrap_or_default()
}

fn newest_backup() -> Option<PathBuf> {
    let ours = |p: &PathBuf| {
        let named = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(BACKUP));
        named && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("aetherbackup"))
    };
    let all = fs::read_dir(backup_dir()).ok()?.flatten().map(|e| e.path()).filter(ours);
    all.max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// Puts the settings of the taskbar, the look and the widgets into a file on the desktop. Nothing secret is in it.
pub fn export_setup_backup() -> Result<String, String> {
    let src = install_dir();
    let out_zip = new_backup();
    let seq = next_tmp_seq();
    let stage = std::env::temp_dir().join(format!("aether-store-bkp-exp-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| format!("The backup could not be written: {e}"))?;
    let mut count = 0usize;
    for &name in PROFILE_FILES {
        if let Ok(raw) = fs::read_to_string(src.join(name)) {
            let data = if name == "settings.ini" { sanitize_ini(&raw) } else { raw };
            if fs::write(stage.join(name), data).is_ok() {
                count += 1;
            }
        }
    }
    if count == 0 {
        let _ = fs::remove_dir_all(&stage);
        return Err("There are no settings to back up yet.".into());
    }
    let items: Vec<PathBuf> = fs::read_dir(&stage)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .collect();
    let res = aether_zip::create(&out_zip, &stage, &items, 6, 128, &aether_zip::Progress::default())
        .map_err(|e| format!("The backup could not be written: {e}"));
    let _ = fs::remove_dir_all(&stage);
    res?;
    Ok(format!(
        "Your setup is in '{}' on the desktop.",
        out_zip.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// Takes back the newest backup on the desktop: only files that belong to a setup, and the settings of now are kept.
pub fn restore_setup_backup() -> Result<String, String> {
    let Some(zip_path) = newest_backup() else {
        return Err("There is no backup of your setup on the desktop.".into());
    };
    let seq = next_tmp_seq();
    let stage = std::env::temp_dir().join(format!("aether-store-bkp-imp-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    // Validate backup archive bounds before extracting to disk.
    let entries = aether_zip::list_entries(&zip_path)
        .map_err(|e| format!("The backup could not be read: {e}"))?;
    if entries.len() > 64 {
        return Err("This backup contains too many files and was skipped for safety.".into());
    }
    let mut total_bytes: u64 = 0;
    for ent in &entries {
        if ent.name.contains("..") || ent.name.starts_with(['/', '\\']) || ent.name.contains(':') {
            return Err("This backup contains an unsafe file path.".into());
        }
        total_bytes = total_bytes.saturating_add(ent.size);
        if total_bytes > 16 * 1024 * 1024 {
            return Err("This backup is unexpectedly large and was skipped for safety.".into());
        }
    }
    fs::create_dir_all(&stage).map_err(|e| format!("The backup could not be read: {e}"))?;
    if let Err(e) = aether_zip::extract(&zip_path, &stage, &aether_zip::Progress::default()) {
        let _ = fs::remove_dir_all(&stage);
        return Err(format!("The backup could not be read: {e}"));
    }
    let dst = install_dir();
    let _ = fs::create_dir_all(&dst);
    let cur_ini = dst.join("settings.ini");
    if cur_ini.is_file() {
        if let Err(e) = fs::copy(&cur_ini, dst.join("settings.ini.pre-restore.bak")) {
            let _ = fs::remove_dir_all(&stage);
            return Err(format!("The settings of now could not be kept, so nothing was changed: {e}"));
        }
    }
    let mut restored = 0usize;
    for &name in PROFILE_FILES {
        let p = stage.join(name);
        if p.is_file() && fs::metadata(&p).is_ok_and(|m| m.len() <= 2 * 1024 * 1024) {
            if let Ok(raw) = fs::read_to_string(&p) {
                let data = if name == "settings.ini" { sanitize_ini(&raw) } else { raw };
                if aether_core::save::keep(dst.join(name), data) {
                    restored += 1;
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&stage);
    if restored == 0 {
        return Err("There is no setup in this backup.".into());
    }
    notify_shell_reload(false);
    Ok(format!("Your setup from '{}' is back.", zip_path.file_name().unwrap_or_default().to_string_lossy()))
}

pub fn pack_dir(pack: &StorePack) -> PathBuf {
    store_root().join(pack.nav.folder()).join(&pack.id)
}

/// Where it can be: what comes from a file or the internet, and the note that a pack was used.
fn dirs(pack: &StorePack) -> [PathBuf; 2] {
    [community_dir().join(&pack.id), pack_dir(pack)]
}

pub fn is_installed(pack: &StorePack) -> bool {
    dirs(pack).iter().any(|d| d.join("manifest.toml").is_file() || d.join("manifest.json").is_file())
}

/// Takes a pack off this PC. The look stays as it is.
pub fn remove_pack(pack: &StorePack) -> String {
    if pack.is_builtin || !aether_pack::manifest::is_valid_pack_id(&pack.id) {
        return "This pack belongs to AetherRS and stays.".into();
    }
    let failed = dirs(pack).iter().filter(|d| d.is_dir()).find_map(|d| fs::remove_dir_all(d).err());
    match failed {
        None => format!("'{}' was removed. Your look stays as it is.", pack.name),
        Some(e) => format!("'{}' could not be removed: {e}", pack.name),
    }
}

/// The ids of the packs that were kept for later.
pub fn saved_packs() -> Vec<String> {
    let text = fs::read_to_string(store_root().join("saved.txt")).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

pub fn keep_saved(ids: &[String]) {
    aether_core::save::keep(store_root().join("saved.txt"), ids.join("\n"));
}

pub fn rollback_path() -> PathBuf {
    store_root().join("last_known_look.ini")
}

fn pending_rollback_flag() -> PathBuf {
    store_root().join("pending_look_rollback.flag")
}

/// Set while the look to go back to is the one Settings keeps ("Previous look"), with the widgets.
fn kept_by_settings() -> PathBuf {
    store_root().join("look_kept_by_settings.flag")
}

/// Runs Settings without a window and waits for it.
fn settings(args: &[&str]) -> Option<i32> {
    let exe = aether_core::log::exe_dir().join("aethersettings.exe");
    Command::new(exe).args(args).creation_flags(0x0800_0000).status().ok()?.code()
}

/// A whole look that comes with AetherRS is used by Settings, which has the complete list: nothing of the look before is
/// left, the widgets change with it, and the shell asks whether to keep it. None = this is something else.
pub fn try_whole_look(pack: &StorePack, is_preview: bool, revoked: &RevokedList) -> Option<String> {
    let whole = pack.is_builtin && pack.apply_ini.iter().any(|i| i.1 == "theme");
    if !whole || revoked.is_revoked(&pack.id, None) {
        return None;
    }
    match settings(&["--bg-look", &pack.name])? {
        0 => {}
        1 => return Some("The look of now could not be kept, so nothing was changed".into()),
        _ => return None,
    }
    if !is_preview {
        note_installed(pack);
    }
    let _ = fs::remove_file(rollback_path());
    let _ = fs::remove_file(pending_rollback_flag());
    aether_core::save::keep(kept_by_settings(), b"1");
    notify_shell_reload(false);
    Some(format!("'{}' is on. Say in the question on your screen whether to keep it.", pack.name))
}

/// Snapshot current active shell Look appearance before applying any new pack (1-click + 15s Shell rollback).
pub fn save_rollback_snapshot() {
    let _ = fs::remove_file(kept_by_settings());
    let cur = IniStore::new();
    let snap = IniStore::from_path(rollback_path());
    for (sec, key) in look_keys() {
        let val = cur.get(sec, key).unwrap_or_default();
        let _ = snap.set(sec, key, &val);
    }
}

/// Restore the previously snapshotted Look in 1 click, disarm Shell timer, and reload live.
pub fn revert_previous_look() -> Result<String, String> {
    let path = rollback_path();
    if kept_by_settings().is_file() {
        if settings(&["--bg-theme-back"]) != Some(0) {
            return Err("Could not go back. Use \"Restore previous look\" in Settings > Themes.".into());
        }
        let _ = fs::remove_file(kept_by_settings());
        notify_shell_reload(false);
        return Ok("The look before is back.".into());
    }
    if !path.is_file() {
        return Err("There is no look to go back to yet.".into());
    }
    let _ = fs::remove_file(pending_rollback_flag());
    let snap = IniStore::from_path(path);
    let cur = IniStore::new();
    for (sec, key) in look_keys() {
        match snap.get(sec, key) {
            Some(v) if !v.is_empty() => drop(cur.set(sec, key, &v)),
            Some(_) => drop(cur.delete(sec, key)), // it was not in the file then
            None => {}
        }
    }
    notify_shell_code(0x4B50);
    notify_shell_reload(false);
    Ok("The look before is back.".into())
}

/// Download a remote `.aetherpack` from the allowlisted catalog origin, verify SHA-256 + revocation
/// + declarative `aether-pack` limits, and install atomically.
pub fn download_and_install_remote_pack(
    url: &str,
    expected_sha256: Option<&str>,
    revoked: &RevokedList,
) -> Result<String, String> {
    if !(url.starts_with("https://github.com/AndroLay/")
        || url.starts_with("https://raw.githubusercontent.com/AndroLay/"))
    {
        return Err("This pack comes from an address that is not allowed.".into());
    }
    let ua = concat!("AetherRS-Store/", env!("CARGO_PKG_VERSION"));
    let body = match aether_http::https_get_url(ua, url, None, 16 * 1024 * 1024)? {
        aether_http::GetResult::Ok { body, .. } if !body.is_empty() => body,
        aether_http::GetResult::HttpStatus(c) => return Err(format!("The pack could not be downloaded (error {c}).")),
        _ => return Err("The pack could not be downloaded.".into()),
    };
    let seq = next_tmp_seq();
    let tmp = std::env::temp_dir().join(format!("aether-pack-dl-{}-{seq}.aetherpack", std::process::id()));
    fs::write(&tmp, &body).map_err(|e| format!("The pack could not be saved: {e}"))?;
    if let Some(exp) = expected_sha256 {
        let got = hash_file(HashAlg::Sha256, &tmp).unwrap_or_default();
        if !got.eq_ignore_ascii_case(exp) {
            let _ = fs::remove_file(&tmp);
            return Err("The pack is not the one from the list, so it was not installed.".into());
        }
    }
    let res = install_local_aetherpack(&tmp, revoked);
    let _ = fs::remove_file(&tmp);
    res
}

fn toml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn next_tmp_seq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Install a declarative `.aetherpack` file from disk in a single atomic validation + extraction pass
/// (checking revocation list by SHA-256 and pack ID; zero double-validation or TOCTOU window).
pub fn install_local_aetherpack(path: &Path, revoked: &RevokedList) -> Result<String, String> {
    let sha = hash_file(HashAlg::Sha256, path).ok();
    if revoked.is_revoked("", sha.as_deref()) {
        return Err("This pack was withdrawn for safety and can't be used.".into());
    }
    let dest_parent = community_dir();
    let _ = fs::create_dir_all(&dest_parent);
    let seq = next_tmp_seq();
    let stage = dest_parent.join(format!(".stage-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    let validated = extract_validated_pack(path, &stage, None, ValidationLimits::default())
        .map_err(|e| {
            let _ = fs::remove_dir_all(&stage);
            format!("This pack can't be installed: {e}")
        })?;
    if revoked.is_revoked(&validated.manifest.pack.id, sha.as_deref()) {
        let _ = fs::remove_dir_all(&stage);
        return Err("This pack was withdrawn for safety and can't be used.".into());
    }
    let is_dock = validated.manifest.pack.category == PackCategory::DockStyle;
    if is_dock {
        // Read with the list of allowed settings before anything of it is kept.
        let read = fs::read(stage.join(dock_style::FILE)).map_err(|_| "This package has no dock.ini");
        if let Err(e) = read.and_then(|b| dock_style::parse(&validated.manifest.pack.id, &String::from_utf8_lossy(&b))) {
            let _ = fs::remove_dir_all(&stage);
            return Err(e.into());
        }
    }
    let dest = dest_parent.join(&validated.manifest.pack.id);
    let backup = dest_parent.join(format!(".bak-{}-{}-{seq}", validated.manifest.pack.id, std::process::id()));
    let had_existing = dest.exists();
    if had_existing {
        let _ = fs::remove_dir_all(&backup);
        if let Err(e) = fs::rename(&dest, &backup) {
            let _ = fs::remove_dir_all(&stage);
            return Err(format!("The existing pack could not be replaced: {e}"));
        }
    }
    if let Err(e) = fs::rename(&stage, &dest) {
        let _ = fs::remove_dir_all(&stage);
        if had_existing {
            let _ = fs::rename(&backup, &dest);
        }
        return Err(format!("The pack could not be saved: {e}"));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup);
    }
    if is_dock {
        return Ok(format!("'{}' is installed. Choose it under Style in Edit Desktop.", validated.manifest.pack.name));
    }
    Ok(format!(
        "'{}' is installed.",
        validated.manifest.pack.name
    ))
}

/// Installs every `.aetherpack` in the folder for them.
pub fn install_inbox(revoked: &RevokedList) -> String {
    let dir = store_root().join("inbox");
    let _ = fs::create_dir_all(&dir);
    let is_pack = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("aetherpack"));
    let files: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(is_pack).collect();
    let mut last = format!("Put .aetherpack files into {} and choose this again.", dir.display());
    let mut installed = 0;
    for file in files {
        last = match install_local_aetherpack(&file, revoked) {
            Ok(said) => {
                installed += 1;
                said
            }
            Err(why) => why,
        };
    }
    if installed > 1 { format!("{installed} packs were installed.") } else { last }
}

fn note_installed(pack: &StorePack) {
    if is_installed(pack) {
        return;
    }
    let meta = format!(
        "[pack]\nid = \"{}\"\nname = \"{}\"\nversion = \"{}\"\nlicense = \"{}\"\n",
        toml_escape(&pack.id),
        toml_escape(&pack.name),
        toml_escape(&pack.version),
        toml_escape(&pack.license),
    );
    aether_core::save::keep(pack_dir(pack).join("manifest.toml"), meta);
}

/// Apply a Store pack (checking revocation list and saving rollback snapshot first) and broadcast live reload.
pub fn install_and_apply(pack: &StorePack, is_preview: bool, revoked: &RevokedList) -> String {
    if revoked.is_revoked(&pack.id, None) {
        return "This pack was withdrawn for safety and can't be used.".into();
    }
    save_rollback_snapshot();
    if !is_preview {
        note_installed(pack);
    }
    let ini = IniStore::new();
    if pack.nav == StoreNav::DockStyles && ini.get("shell", "mode").as_deref() == Some("2") {
        // The straight taskbar has no shape of its own; a style is for a dock.
        let _ = ini.set("shell", "mode", "1");
    }
    // A whole look leaves a notch alone that the user changed; a pack that is only about the notch was chosen for it.
    use aether_schema::notch_look::{usual, OWN};
    let own_notch = ini.get("shell", OWN).as_deref() == Some("1") && pack.apply_ini.iter().any(|i| i.1 == "theme");
    for (sec, key, val) in &pack.apply_ini {
        // Enforce strict Look key whitelist so packs never touch security/account/system keys.
        if is_look_key(sec, key) && !(own_notch && (key == "notch" || usual(key).is_some())) {
            let _ = ini.set(sec, key, val);
        }
    }
    if !pack.apply_ini.is_empty() {
        if is_preview {
            aether_core::save::keep(pending_rollback_flag(), b"1");
            notify_shell_code(0x5242);
            return format!("'{}' is on for 15 seconds. Keep it?", pack.name);
        }
        let _ = fs::remove_file(pending_rollback_flag());
        notify_shell_code(0x4B50);
        notify_shell_reload(false);
        return format!("'{}' is on.", pack.name);
    }
    if pack.widget_id.is_some() {
        notify_shell_reload(true);
        return format!("Edit Desktop is open. Drag '{}' onto your desktop there.", pack.name);
    }
    format!("'{}' is installed.", pack.name)
}

/// Send a specific `WPARAM` control code on `AetherRS.SettingsChanged` to `AetherRSShellMsg`.
pub fn notify_shell_code(code: usize) {
    let msg = settings_msg();
    if msg == 0 {
        return;
    }
    // SAFETY: read-only FindWindow + async PostMessageW.
    unsafe {
        let mut h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if h.0.is_null() {
            h = FindWindowExW(
                Some(HWND(-3isize as *mut std::ffi::c_void)),
                None,
                w!("AetherRSShellMsg"),
                PCWSTR::null(),
            )
            .unwrap_or_default();
        }
        if !h.0.is_null() {
            let _ = PostMessageW(Some(h), msg, WPARAM(code), LPARAM(0));
        }
    }
}

/// Broadcast `AetherRS.SettingsChanged` to Shell (and all open `aether-ui` apps).
pub fn notify_shell_reload(edit_desktop: bool) {
    let msg = settings_msg();
    if msg == 0 {
        return;
    }
    // SAFETY: read-only FindWindow + async PostMessageW.
    unsafe {
        if edit_desktop {
            let mut h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
            if h.0.is_null() {
                h = FindWindowExW(
                    Some(HWND(-3isize as *mut std::ffi::c_void)),
                    None,
                    w!("AetherRSShellMsg"),
                    PCWSTR::null(),
                )
                .unwrap_or_default();
            }
            if !h.0.is_null() {
                let _ = PostMessageW(Some(h), msg, WPARAM(0x5747), LPARAM(0));
            }
        } else {
            let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Strictly allowlisted external browser navigation (`https://github.com/AndroLay/...` only).
pub fn open_github_url(url: &str) {
    if !url.starts_with("https://github.com/AndroLay/") {
        return;
    }
    let target = to_wide_z(url);
    // Beside the window: the browser can take a while, and Windows would send this window messages meanwhile.
    aether_core::background::aside("open-page", move || {
        let _com = aether_core::com::ComGuard::sta();
        // SAFETY: both texts end with a zero and live for the call.
        unsafe { ShellExecuteW(None, w!("open"), pcw(&target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    });
}

pub fn open_store_folder() {
    let dir = store_root();
    let _ = fs::create_dir_all(&dir);
    let fm = aether_core::log::exe_dir().join("aetherfiles.exe");
    if fm.is_file() {
        aether_core::proc::run(Some(HWND::default()), &fm, &[&dir]);
    } else {
        aether_core::proc::run(Some(HWND::default()), Path::new("explorer.exe"), &[&dir]);
    }
}

pub fn open_aether_settings() {
    aether_core::proc::run(Some(HWND::default()), &aether_core::log::exe_dir().join("aethersettings.exe"), &aether_core::proc::PLAIN);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_has_no_secrets() {
        let out = sanitize_ini("[calendar]\r\n client_secret = abc \ntheme = dark\n; note\n");
        assert!(out.contains("client_secret=<REDACTED>\n") && !out.contains("abc"));
        assert!(out.contains("[calendar]\n") && out.contains("theme=dark\n") && out.contains("; note\n"));
    }

    #[test]
    fn names_stay_inside_their_quotes() {
        assert_eq!(toml_escape("a\"b\\c\r\nd\u{7}\t"), "a\\\"b\\\\c\\nd\\t");
    }
}
