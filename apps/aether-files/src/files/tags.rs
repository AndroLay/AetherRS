//! Lightweight local File Tags, Quick Look (`Space` instant preview), and Tab Session Restore for `aetherfiles`.
//! Zero database overhead: persists tags in `%LOCALAPPDATA%\AetherRS\file-tags.ini` and tab session in `files-session.txt`.

use aether_core::few::SortFew;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::core::Interface;

use crate::canvas::Color;

pub const TAG_URI_PREFIX: &str = "aether-tag://";

#[derive(Clone, Debug)]
pub struct TagDef {
    pub name: String,
    pub color: u32, // 0xRRGGBB
    pub count: usize,
}

const DEFAULT_TAGS: &[(&str, u32)] = &[
    ("Important", 0xE84E4E),
    ("Work", 0x3B82F6),
    ("Personal", 0x22C55E),
    ("Review", 0xF59E0B),
    ("Ideas", 0xA855F7),
];

pub const TAG_PALETTE: &[u32] = &[
    0xE84E4E, // Red
    0xF97316, // Orange
    0xF59E0B, // Amber
    0x22C55E, // Green
    0x14B8A6, // Teal
    0x06B6D4, // Cyan
    0x3B82F6, // Blue
    0x6366F1, // Indigo
    0xA855F7, // Purple
    0xEC4899, // Pink
];

static TAG_EPOCH: AtomicU32 = AtomicU32::new(1);
static HIGHLIGHTS_ON: AtomicBool = AtomicBool::new(true);
static HIGHLIGHTS_LOADED: AtomicBool = AtomicBool::new(false);

pub fn highlights_enabled() -> bool {
    if !HIGHLIGHTS_LOADED.swap(true, Ordering::Relaxed) {
        let on = crate::ini::IniStore::new()
            .get("files", "tag_highlights")
            .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true);
        HIGHLIGHTS_ON.store(on, Ordering::Relaxed);
    }
    HIGHLIGHTS_ON.load(Ordering::Relaxed)
}

pub fn set_highlights_enabled(on: bool) {
    HIGHLIGHTS_LOADED.store(true, Ordering::Relaxed);
    HIGHLIGHTS_ON.store(on, Ordering::Relaxed);
    let _ = crate::ini::IniStore::new().set("files", "tag_highlights", if on { "1" } else { "0" });
}

pub fn reload_highlight_setting() {
    HIGHLIGHTS_LOADED.store(false, Ordering::Relaxed);
    let _ = highlights_enabled();
}

/// Changes when a tag changes. Who remembers something about tags keeps the number beside it.
pub(crate) fn epoch() -> u32 {
    TAG_EPOCH.load(Ordering::Relaxed)
}

pub(crate) fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(crate::log::exe_dir)
}

fn tags_path() -> PathBuf {
    data_dir().join("file-tags.ini")
}

#[derive(Default)]
struct TagStore {
    colors: BTreeMap<String, u32>,
    items: BTreeMap<String, Vec<String>>,
    /// The file exists but could not be read: nothing may be saved from this.
    unreadable: bool,
}

fn load_store() -> TagStore {
    let mut st = TagStore::default();
    for &(n, col) in DEFAULT_TAGS {
        st.colors.insert(n.to_string(), col);
        st.items.entry(n.to_string()).or_default();
    }
    let raw = match std::fs::read_to_string(tags_path()) {
        Ok(r) => r,
        Err(e) => {
            // Only a missing file means "no tags yet". After any other error (file in use, disk trouble) saving
            // would replace every tag with this empty start.
            st.unreadable = e.kind() != std::io::ErrorKind::NotFound;
            return st;
        }
    };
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
                    st.colors.insert(k.trim().to_string(), col & 0x00FF_FFFF);
                    st.items.entry(k.trim().to_string()).or_default();
                }
            }
        } else if let Some(tag) = sec.strip_prefix("tag:") {
            let t = tag.trim().to_string();
            if !t.is_empty() {
                st.colors.entry(t.clone()).or_insert(0x3B82F6);
                let vec = st.items.entry(t).or_default();
                if !vec.iter().any(|p| p.eq_ignore_ascii_case(l)) {
                    vec.push(l.to_string());
                }
            }
        }
    }
    st
}

fn save_store(st: &TagStore) {
    if st.unreadable {
        return;
    }
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut out = String::from("# AetherRS File Tags\r\n[colors]\r\n");
    for (k, v) in &st.colors {
        out.push_str(&format!("{k}=#{:06X}\r\n", v & 0x00FF_FFFF));
    }
    for (k, list) in &st.items {
        if list.is_empty() {
            continue;
        }
        out.push_str(&format!("\r\n[tag:{k}]\r\n"));
        for p in list {
            out.push_str(p);
            out.push_str("\r\n");
        }
    }
    // Through a temporary file, so a crash or a full disk keeps the old tags.
    let tmp = tags_path().with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, out).is_err() || std::fs::rename(&tmp, tags_path()).is_err() {
        let _ = std::fs::remove_file(&tmp);
    } else {
        TAG_EPOCH.fetch_add(1, Ordering::Relaxed);
    }
}

/// Create a new tag (with custom RGB color) without requiring a file to be selected.
pub fn create_tag(name: &str, color: u32) -> bool {
    let clean = name.trim().replace(['[', ']', '\r', '\n', '='], "");
    if clean.is_empty() {
        return false;
    }
    let mut st = load_store();
    if st.colors.keys().any(|k| k.eq_ignore_ascii_case(&clean)) {
        return false;
    }
    st.colors.insert(clean.clone(), color & 0x00FF_FFFF);
    st.items.entry(clean).or_default();
    save_store(&st);
    true
}

/// Change a tag's color (`0xRRGGBB`).
pub fn set_tag_color(name: &str, color: u32) -> bool {
    let mut st = load_store();
    let Some(canon) = st.colors.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned() else {
        return false;
    };
    st.colors.insert(canon, color & 0x00FF_FFFF);
    save_store(&st);
    true
}

/// Rename a tag, preserving its color and all tagged file paths. Never touches user files.
pub fn rename_tag(old_name: &str, new_name: &str) -> bool {
    let clean = new_name.trim().replace(['[', ']', '\r', '\n', '='], "");
    if clean.is_empty() {
        return false;
    }
    let mut st = load_store();
    let Some(old_key) = st.colors.keys().find(|k| k.eq_ignore_ascii_case(old_name)).cloned() else {
        return false;
    };
    if old_key != clean && st.colors.keys().any(|k| k.eq_ignore_ascii_case(&clean)) {
        return false;
    }
    let col = st.colors.remove(&old_key).unwrap_or(0x3B82F6);
    let items = st.items.remove(&old_key).unwrap_or_default();
    st.colors.insert(clean.clone(), col);
    st.items.insert(clean.clone(), items);
    save_store(&st);
    let old_dir = tags_root().join(safe_name(&old_key));
    let new_dir = tags_root().join(safe_name(&clean));
    if old_dir.is_dir() && old_dir != new_dir {
        let _ = std::fs::rename(&old_dir, &new_dir);
    }
    let old_idx = tag_index_path(&old_key);
    let new_idx = tag_index_path(&clean);
    if old_idx.is_file() && old_idx != new_idx {
        let _ = std::fs::rename(&old_idx, &new_idx);
    }
    true
}

/// Delete a tag definition and its virtual shortcut folder. Never deletes the user's real files.
pub fn delete_tag(name: &str) -> bool {
    let mut st = load_store();
    let Some(key) = st.colors.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned() else {
        return false;
    };
    st.colors.remove(&key);
    st.items.remove(&key);
    save_store(&st);
    let _ = std::fs::remove_dir_all(tags_root().join(safe_name(&key)));
    let _ = std::fs::remove_file(tag_index_path(&key));
    true
}

pub fn list_tags() -> Vec<TagDef> {
    let st = load_store();
    let mut out: Vec<TagDef> = st
        .colors
        .iter()
        .map(|(name, &color)| {
            let count = st
                .items
                .get(name)
                .map(|v| v.iter().filter(|p| Path::new(p).exists()).count())
                .unwrap_or(0);
            TagDef { name: name.clone(), color, count }
        })
        .collect();
    out.sort_few_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn files_for_tag(tag: &str) -> Vec<PathBuf> {
    let st = load_store();
    st.items
        .get(tag)
        .map(|v| v.iter().map(PathBuf::from).filter(|p| p.exists()).collect())
        .unwrap_or_default()
}

pub fn has_tag(tag: &str, path: &Path) -> bool {
    let st = load_store();
    let ps = path.to_string_lossy();
    st.items
        .get(tag)
        .is_some_and(|v| v.iter().any(|p| p.eq_ignore_ascii_case(&ps)))
}

/// Toggle `tag` on `path`. Returns `true` if now tagged, `false` if removed.
pub fn toggle_tag(tag: &str, path: &Path) -> bool {
    let mut st = load_store();
    st.colors.entry(tag.to_string()).or_insert(0x3B82F6);
    let ps = path.to_string_lossy().to_string();
    let list = st.items.entry(tag.to_string()).or_default();
    if let Some(pos) = list.iter().position(|p| p.eq_ignore_ascii_case(&ps)) {
        list.remove(pos);
        save_store(&st);
        false
    } else {
        list.push(ps);
        save_store(&st);
        true
    }
}

pub fn add_custom_tag(tag: &str, path: &Path) -> bool {
    let clean = tag.trim().replace(['[', ']', '\r', '\n', '='], "");
    if clean.is_empty() {
        return false;
    }
    let mut st = load_store();
    let palette = [0x06B6D4, 0xEC4899, 0x10B981, 0xF97316, 0x8B5CF6, 0x3B82F6];
    let col = palette[st.colors.len() % palette.len()];
    st.colors.entry(clean.clone()).or_insert(col);
    let ps = path.to_string_lossy().to_string();
    let list = st.items.entry(clean).or_default();
    if !list.iter().any(|p| p.eq_ignore_ascii_case(&ps)) {
        list.push(ps);
    }
    save_store(&st);
    true
}

// Populate `IExplorerBrowser` directly with all valid files/folders carrying `tag`.
// Items behave natively: double-click opens the file directly, Details pane previews it, right-click works.
// ----------------------------------------------------------------------------
// Tags as virtual folders
// ----------------------------------------------------------------------------
//
// `%LOCALAPPDATA%\AetherRS\Tags\<tag>` holds one shortcut per tagged item, rebuilt from file-tags.ini each
// time the tag is opened. The built-in view shows it like any folder (sort, group, preview, details, Open,
// Open file location) while the files themselves stay where they are. Deleting a shortcut there removes the
// tag from that file. (IExplorerBrowser::FillFromObject returns E_FAIL on this host, see search/flat.rs.)

pub fn tags_root() -> PathBuf {
    data_dir().join("Tags")
}

fn tag_index_path(tag: &str) -> PathBuf {
    data_dir().join("tag-index").join(format!("{}.txt", safe_name(tag)))
}

fn safe_name(s: &str) -> String {
    let v: String = s
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let v = v.trim().trim_end_matches('.').to_string();
    if v.is_empty() { "_".into() } else { v }
}

fn create_shortcut(lnk: &Path, target: &Path) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    // SAFETY: COM STA on the UI thread; every string outlives its call.
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            let _ = sl.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()));
        }
        let pf: IPersistFile = sl.cast()?;
        pf.Save(&HSTRING::from(lnk.as_os_str()), true)
    }
}

/// Build the tag folder and return its path.
pub fn materialize_tag(tag: &str) -> Option<PathBuf> {
    let dir = tags_root().join(safe_name(tag));
    std::fs::create_dir_all(&dir).ok()?;
    // Shortcuts the user deleted since the last build: remove the tag from those files.
    let index = tag_index_path(tag);
    if let Ok(text) = std::fs::read_to_string(&index) {
        for line in text.lines() {
            if let Some((lnk, target)) = line.split_once('\t') {
                if !dir.join(lnk).exists() && has_tag(tag, Path::new(target)) {
                    toggle_tag(tag, Path::new(target));
                }
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    let mut used = std::collections::HashSet::new();
    let mut idx = String::new();
    for f in files_for_tag(tag) {
        let base = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "item".into());
        let mut name = format!("{base}.lnk");
        let mut k = 2;
        while !used.insert(name.to_ascii_lowercase()) {
            name = format!("{base} ({k}).lnk");
            k += 1;
        }
        if create_shortcut(&dir.join(&name), &f).is_ok() {
            idx.push_str(&format!("{name}\t{}\n", f.display()));
        }
    }
    if let Some(d) = index.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&index, idx);
    Some(dir)
}

/// Build the Tags root (one folder per tag) and return its path.
pub fn materialize_root() -> PathBuf {
    let root = tags_root();
    let _ = std::fs::create_dir_all(&root);
    for t in list_tags() {
        let _ = std::fs::create_dir_all(root.join(safe_name(&t.name)));
    }
    root
}

/// Breadcrumb for a path inside the Tags root: `["Tags", "<tag>", ...]`; `None` elsewhere.
pub fn crumb_names(path: &str) -> Option<Vec<String>> {
    let root = tags_root();
    let root_s = root.to_string_lossy();
    let low = path.to_ascii_lowercase();
    if !low.starts_with(&root_s.to_ascii_lowercase()) {
        return None;
    }
    let rest = &path[root_s.len()..];
    if !(rest.is_empty() || rest.starts_with('\\')) {
        return None;
    }
    let mut v = vec!["Tags".to_string()];
    v.extend(rest.split('\\').filter(|s| !s.is_empty()).map(str::to_string));
    Some(v)
}

// ----------------------------------------------------------------------------
// Tab Session Restore (`files-session.txt`)
// ----------------------------------------------------------------------------

pub(crate) fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_uri_prefix() {
        assert_eq!(TAG_URI_PREFIX, "aether-tag://");
    }
}
