//! The tags File Explorer keeps, only read here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Read-only lookup of lowercase file paths tagged with `want` (case-insensitive) from
/// `%LOCALAPPDATA%\AetherRS\file-tags.ini` without depending on `apps/aether-files`.
pub(crate) fn tagged_paths(want: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(aether_core::log::exe_dir);
    let Ok(raw) = std::fs::read_to_string(dir.join("file-tags.ini")) else {
        return out;
    };
    let want_low = want.to_lowercase();
    let mut active = false;
    for line in raw.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
            continue;
        }
        if l.starts_with('[') && l.ends_with(']') {
            let sec = l[1..l.len() - 1].trim();
            active = sec
                .strip_prefix("tag:")
                .is_some_and(|t| t.trim().to_lowercase() == want_low);
            continue;
        }
        if active && Path::new(l).exists() {
            out.insert(l.to_lowercase());
        }
    }
    out
}

/// Read-only list of `(tag_name, rgb_color)` from `%LOCALAPPDATA%\AetherRS\file-tags.ini`
/// so search utilities can offer `tag:` autocomplete without depending on `apps/aether-files`.
pub fn list_tag_names() -> Vec<(String, u32)> {
    const DEFAULTS: &[(&str, u32)] = &[
        ("Important", 0xE84E4E),
        ("Work", 0x3B82F6),
        ("Personal", 0x22C55E),
        ("Review", 0xF59E0B),
        ("Ideas", 0xA855F7),
    ];
    let mut map: std::collections::BTreeMap<String, u32> = DEFAULTS
        .iter()
        .map(|&(n, c)| (n.to_string(), c))
        .collect();
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(aether_core::log::exe_dir);
    if let Ok(raw) = std::fs::read_to_string(dir.join("file-tags.ini")) {
        let mut sec = String::new();
        for line in raw.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
                continue;
            }
            if l.starts_with('[') && l.ends_with(']') {
                sec = l[1..l.len() - 1].trim().to_string();
                continue;
            }
            if sec.eq_ignore_ascii_case("colors") {
                if let Some((k, v)) = l.split_once('=') {
                    let hex = v.trim().trim_start_matches('#');
                    if let Ok(col) = u32::from_str_radix(hex, 16) {
                        map.insert(k.trim().to_string(), col & 0x00FF_FFFF);
                    }
                }
            } else if let Some(tag) = sec.strip_prefix("tag:") {
                let t = tag.trim().to_string();
                if !t.is_empty() {
                    map.entry(t).or_insert(0x3B82F6);
                }
            }
        }
    }
    map.into_iter().collect()
}
