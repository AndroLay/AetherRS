//! Lightweight `settings.ini` reader/writer and install-directory resolver.
//! Breaks the inverted dependency between foundational modules (`app_frame`, `apps`) and `aether_settings::model`.

use std::path::{Path, PathBuf};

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

    /// Read a key from `[section]` (case-insensitive section & key match).
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        let raw_text = std::fs::read_to_string(&self.path).ok()?;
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
        if let Some(parent) = Path::new(&self.path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = lines.join("\r\n") + "\r\n";
        let tmp = self.path.with_extension(format!("ini.tmp.{}", std::process::id()));
        if std::fs::write(&tmp, &body).is_ok() {
            if std::fs::rename(&tmp, &self.path).is_ok() {
                return Ok(());
            }
            let _ = std::fs::remove_file(&tmp);
        }
        std::fs::write(&self.path, body)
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
