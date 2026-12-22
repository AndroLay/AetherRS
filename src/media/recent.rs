//! Recently opened files, kept next to `queue.txt`. Missing files are hidden, not deleted.

use std::path::{Path, PathBuf};

pub const MAX_RECENT: usize = 8;

fn file_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("AetherRS").join("Media Player").join("recent.txt"))
}

/// One path per line; blank lines are skipped.
pub fn parse(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).take(MAX_RECENT).map(str::to_string).collect()
}

/// Put `item` first. An existing entry (Windows paths compare case-insensitively) moves up instead of repeating.
pub fn add(list: &mut Vec<String>, item: &str) {
    list.retain(|x| !x.eq_ignore_ascii_case(item));
    list.insert(0, item.to_string());
    list.truncate(MAX_RECENT);
}

/// Entries that still exist, in order.
pub fn existing(list: &[String], exists: impl Fn(&str) -> bool) -> Vec<String> {
    list.iter().filter(|p| exists(p)).cloned().collect()
}

pub fn load_from(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).map(|s| parse(&s)).unwrap_or_default()
}

pub fn save_to(path: &Path, list: &[String]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = String::new();
    for item in list.iter().take(MAX_RECENT) {
        text.push_str(item);
        text.push_str("\r\n");
    }
    std::fs::write(path, text)
}

/// The list the player shows: saved entries whose files still exist.
pub fn load() -> Vec<String> {
    let Some(path) = file_path() else { return Vec::new() };
    existing(&load_from(&path), |p| Path::new(p).is_file())
}

/// Record a file as opened and return the list to show.
pub fn record(item: &str) -> Vec<String> {
    let Some(path) = file_path() else { return Vec::new() };
    let mut list = load_from(&path);
    add(&mut list, item);
    let _ = save_to(&path, &list);
    existing(&list, |p| Path::new(p).is_file())
}

/// Forget every recent file.
pub fn clear() {
    if let Some(path) = file_path() {
        let _ = std::fs::remove_file(path);
    }
}
