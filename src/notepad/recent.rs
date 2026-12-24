//! Recent files in `recent.txt` (data folder). One absolute path per line, the newest first.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::notepad::store;

/// Most entries kept.
pub const MAX: usize = 10;

/// Key for comparing. Windows ignores case in paths.
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn file() -> PathBuf {
    store::data_dir().join("recent.txt")
}

/// Loads the list from disk. Only files that still exist are given; duplicates are dropped.
pub fn load() -> Vec<PathBuf> {
    let text = store::read_text(&file()).unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let p = PathBuf::from(line);
        if !p.is_file() || out.iter().any(|q| key(q) == key(&p)) {
            continue;
        }
        out.push(p);
        if out.len() == MAX {
            break;
        }
    }
    out
}

/// Puts `p` first and saves the list. An entry that is there already (case ignored) moves up.
pub fn remember(list: &mut Vec<PathBuf>, p: &Path) {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let k = key(&abs);
    list.retain(|q| key(q) != k);
    list.insert(0, abs);
    list.truncate(MAX);
    save(list);
}

/// Writes the list to `recent.txt`. A failure is ignored, because the list is only a convenience.
fn save(list: &[PathBuf]) {
    let mut text = String::new();
    for p in list {
        text.push_str(&p.to_string_lossy());
        text.push('\n');
    }
    let _ = store::write_text(&file(), &text);
}
