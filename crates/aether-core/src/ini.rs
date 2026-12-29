//! Lightweight `settings.ini` reader/writer and install-directory resolver.
//! Breaks the inverted dependency between foundational modules (`app_frame`, `apps`) and `aether_settings::model`.
//! Uses a process-local `(mtime, size)` cache for fast reads and atomic NTFS replacement (`MoveFileExW`) for writes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

struct CachedIni {
    mtime: Option<SystemTime>,
    len: u64,
    text: String,
}

static INI_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedIni>>> = OnceLock::new();

fn ini_cache() -> &'static Mutex<HashMap<PathBuf, CachedIni>> {
    INI_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read_cached_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok();
    let len = meta.len();
    if let Ok(guard) = ini_cache().lock() {
        if let Some(hit) = guard.get(path) {
            if hit.mtime == mtime && hit.len == len {
                return Some(hit.text.clone());
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    if let Ok(mut guard) = ini_cache().lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), CachedIni { mtime, len, text: text.clone() });
    }
    Some(text)
}

fn atomic_write_file(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.{pid}.{seq}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("settings.ini")
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut f = std::fs::File::create(&tmp_path)?;
        f.write_all(content.as_bytes())?;
        f.sync_data()?;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

    let src_w = crate::wide::to_wide_z(&tmp_path.to_string_lossy());
    let dst_w = crate::wide::to_wide_z(&path.to_string_lossy());
    // SAFETY: both pointers are NUL-terminated UTF-16 buffers alive for the duration of the call.
    let ok = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
    if ok != 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    let _ = std::fs::remove_file(&tmp_path);
    Err(err)
}

/// Locate the AetherRS installation directory (contains `settings.ini` or `aethershell.exe`,
/// falling back to `%LOCALAPPDATA%\AetherRS` or the current executable's directory).
pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("aethershell.exe").is_file() {
        return own;
    }
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        let cand = PathBuf::from(la).join("AetherRS");
        if cand.join("settings.ini").is_file() || cand.join("aethershell.exe").is_file() {
            return cand;
        }
    }
    own
}

/// Current `settings.ini` schema version (`1` = 0.7.x legacy/absent, `2` = 0.8.0+).
pub const CONFIG_SCHEMA_VERSION: u32 = 2;

/// Thin INI reader/writer backed by a local `settings.ini` file (zero Win32 PrivateProfile limits).
#[derive(Clone, Debug)]
pub struct IniStore {
    pub path: PathBuf,
}

impl IniStore {
    pub fn new() -> Self {
        Self { path: install_dir().join("settings.ini") }
    }

    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Return the persisted schema version (`1` when upgrading from 0.7.x where `[meta]` did not exist).
    pub fn schema_version(&self) -> u32 {
        self.get("meta", "schema_version")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1)
    }

    /// Read a key with a guaranteed fallback default for backward-compatible upgrades.
    pub fn get_or(&self, section: &str, key: &str, default: &str) -> String {
        self.get(section, key)
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default.to_string())
    }

    /// Read a boolean (`1`/`true`/`yes`/`on`) with a safe fallback default.
    pub fn get_bool(&self, section: &str, key: &str, default: bool) -> bool {
        match self.get(section, key).as_deref().map(str::trim) {
            Some("1" | "true" | "TRUE" | "yes" | "on") => true,
            Some("0" | "false" | "FALSE" | "no" | "off") => false,
            _ => default,
        }
    }

    /// Read an integer with a safe fallback default.
    pub fn get_i32(&self, section: &str, key: &str, default: i32) -> i32 {
        self.get(section, key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(default)
    }

    /// Perform a lossless `0.7.1 -> 0.8.0` schema upgrade in-place without overwriting any user key.
    /// Returns `Ok(true)` if the file was migrated, `Ok(false)` if already current or absent.
    pub fn ensure_compatible_migration(&self) -> std::io::Result<bool> {
        if !self.path.is_file() {
            return Ok(false);
        }
        let cur = self.schema_version();
        if cur >= CONFIG_SCHEMA_VERSION {
            return Ok(false);
        }
        self.set("meta", "schema_version", &CONFIG_SCHEMA_VERSION.to_string())?;
        Ok(true)
    }

    /// Read a key from `[section]` (case-insensitive section & key match), using the `(mtime, size)` cache.
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        let raw_text = read_cached_text(&self.path)?;
        let text = raw_text.trim_start_matches('\u{FEFF}');
        let mut in_sec = false;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_sec = line[1..line.len() - 1].trim().eq_ignore_ascii_case(section);
                continue;
            }
            if in_sec {
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim().eq_ignore_ascii_case(key) {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
        None
    }

    /// Write or update `key=val` inside `[section]` while preserving other lines.
    pub fn set(&self, section: &str, key: &str, val: &str) -> std::io::Result<()> {
        let existing = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut lines: Vec<String> = existing.lines().map(|l| l.to_string()).collect();
        let mut sec_idx: Option<usize> = None;
        let mut sec_end: usize = lines.len();
        let mut in_sec = false;
        let mut updated = false;

        for i in 0..lines.len() {
            let t = lines[i].trim();
            if t.starts_with('[') && t.ends_with(']') {
                if in_sec {
                    sec_end = i;
                    break;
                }
                if t[1..t.len() - 1].trim().eq_ignore_ascii_case(section) {
                    in_sec = true;
                    sec_idx = Some(i);
                }
            } else if in_sec {
                if let Some((k, _)) = t.split_once('=') {
                    if k.trim().eq_ignore_ascii_case(key) {
                        lines[i] = format!("{key}={val}");
                        updated = true;
                        break;
                    }
                }
            }
        }
        if !updated {
            if sec_idx.is_some() {
                lines.insert(sec_end, format!("{key}={val}"));
            } else {
                if !lines.is_empty() && !lines.last().unwrap().is_empty() {
                    lines.push(String::new());
                }
                lines.push(format!("[{section}]"));
                lines.push(format!("{key}={val}"));
            }
        }
        let body = lines.join("\r\n") + "\r\n";
        atomic_write_file(&self.path, &body)?;
        if let Ok(mut guard) = ini_cache().lock() {
            if let Ok(meta) = std::fs::metadata(&self.path) {
                guard.insert(
                    self.path.clone(),
                    CachedIni { mtime: meta.modified().ok(), len: meta.len(), text: body },
                );
            } else {
                guard.remove(&self.path);
            }
        }
        Ok(())
    }
}

impl Default for IniStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::IniStore;

    #[test]
    fn ini_store_reads_and_updates_in_place() {
        let p = std::env::temp_dir().join(format!("aether_core_ini_{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let st = IniStore::from_path(&p);
        st.set("shell", "theme", "dark").unwrap();
        st.set("shell", "glass", "1").unwrap();
        assert_eq!(st.get("shell", "theme").as_deref(), Some("dark"));
        st.set("shell", "theme", "light").unwrap();
        assert_eq!(st.get("shell", "theme").as_deref(), Some("light"));
        assert_eq!(st.get("shell", "glass").as_deref(), Some("1"));
        let _ = std::fs::remove_file(&p);
    }
}
