//! The tabs that come back the next time.

use std::path::{Path, PathBuf};


use crate::files::tags::{data_dir, TAG_URI_PREFIX};

fn session_path() -> PathBuf {
    data_dir().join("files-session.txt")
}

pub fn save_session(paths: &[String]) {
    let kept: Vec<&str> = paths
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.starts_with(TAG_URI_PREFIX) && Path::new(s).is_dir())
        .take(12)
        .collect();
    if kept.is_empty() {
        let _ = std::fs::remove_file(session_path());
    } else {
        aether_core::save::keep(session_path(), kept.join("\r\n"));
    }
}

pub fn load_session() -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(session_path()) else {
        return Vec::new();
    };
    raw.lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && Path::new(l).is_dir())
        .take(12)
        .collect()
}
