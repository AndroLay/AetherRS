//! Lightweight local File Tags, Quick Look (`Space` instant preview), and Tab Session Restore for `aetherfiles`.
//! Zero database overhead: persists tags in `%LOCALAPPDATA%\AetherRS\file-tags.ini` and tab session in `files-session.txt`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_SPACE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IExplorerBrowser, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, EBF_NONE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{pcw, to_wide_z};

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

/// Fast in-memory path -> tag colors cache for O(1) list-view custom draw painting.
static PATH_CACHE: Mutex<Option<(u64, HashMap<String, Vec<u32>>)>> = Mutex::new(None);
static TAG_EPOCH: AtomicU64 = AtomicU64::new(1);
static HIGHLIGHTS_ON: AtomicBool = AtomicBool::new(true);
static HIGHLIGHTS_LOADED: AtomicBool = AtomicBool::new(false);

pub fn highlights_enabled() -> bool {
    if !HIGHLIGHTS_LOADED.swap(true, Ordering::Relaxed) {
        let on = crate::aether_settings::model::Store::new()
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
    let _ = crate::aether_settings::model::Store::new().set("files", "tag_highlights", Some(if on { "1" } else { "0" }));
    crate::files::thumbs::repaint_all();
}

pub fn reload_highlight_setting() {
    HIGHLIGHTS_LOADED.store(false, Ordering::Relaxed);
    let _ = highlights_enabled();
    crate::files::thumbs::repaint_all();
}

fn invalidate_tag_caches() {
    TAG_EPOCH.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut g) = PATH_CACHE.lock() {
        *g = None;
    }
    crate::files::details::invalidate_cache();
    crate::files::thumbs::repaint_all();
}

/// Fast O(1) lookup of tag colors (`0xRRGGBB`) assigned to `path` for list-view highlights.
pub fn colors_for_path(path: &str) -> Vec<u32> {
    let ep = TAG_EPOCH.load(Ordering::Relaxed);
    let key = path.to_ascii_lowercase();
    let mut g = PATH_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let needs_build = g.as_ref().is_none_or(|(cached_ep, _)| *cached_ep != ep);
    if needs_build {
        let st = load_store();
        let mut map: HashMap<String, Vec<u32>> = HashMap::new();
        for (tag, list) in &st.items {
            let col = st.colors.get(tag).copied().unwrap_or(0x3B82F6);
            for p in list {
                map.entry(p.to_ascii_lowercase()).or_default().push(col);
            }
        }
        *g = Some((ep, map));
    }
    g.as_ref()
        .and_then(|(_, m)| m.get(&key).cloned())
        .unwrap_or_default()
}

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(crate::log::exe_dir)
}

fn tags_path() -> PathBuf {
    data_dir().join("file-tags.ini")
}

fn session_path() -> PathBuf {
    data_dir().join("files-session.txt")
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
        invalidate_tag_caches();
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
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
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
// tag from that file. (IExplorerBrowser::FillFromObject returns E_FAIL on this host, see flat.rs.)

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

pub fn fill_browser_with_tag(eb: &IExplorerBrowser, tag: &str) -> usize {
    let files = files_for_tag(tag);
    if files.is_empty() {
        return 0;
    }
    let mut pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(files.len());
    let mut const_pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(files.len());
    for p in &files {
        let wz = to_wide_z(&p.to_string_lossy());
        let idl = unsafe { ILCreateFromPathW(pcw(&wz)) };
        if !idl.is_null() {
            pidls.push(idl);
            const_pidls.push(idl as *const ITEMIDLIST);
        }
    }
    let count = const_pidls.len();
    if count > 0 {
        if let Ok(arr) = unsafe { SHCreateShellItemArrayFromIDLists(&const_pidls) } {
            let _ = unsafe { eb.FillFromObject(&arr, EBF_NONE) };
        }
    }
    for idl in pidls {
        unsafe { ILFree(Some(idl as *const ITEMIDLIST)) };
    }
    count
}

// ----------------------------------------------------------------------------
// Tab Session Restore (`files-session.txt`)
// ----------------------------------------------------------------------------

pub fn save_session(paths: &[String]) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let kept: Vec<&str> = paths
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.starts_with(TAG_URI_PREFIX) && Path::new(s).is_dir())
        .take(12)
        .collect();
    if kept.is_empty() {
        let _ = std::fs::remove_file(session_path());
    } else {
        let _ = std::fs::write(session_path(), kept.join("\r\n"));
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

// ----------------------------------------------------------------------------
// Quick Look (`Space` instant glass preview popup)
// ----------------------------------------------------------------------------

const QL_CLASS: &str = "AetherRSQuickLook";

struct QlState {
    hwnd: HWND,
    owner: HWND,
    path: PathBuf,
    title: String,
    meta: String,
    text_preview: String,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
}

thread_local! {
    static QL: RefCell<Option<QlState>> = const { RefCell::new(None) };
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn read_text_snippet(path: &Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let is_text = matches!(
        ext.as_str(),
        "txt" | "md" | "rs" | "toml" | "json" | "yaml" | "yml" | "ini" | "cfg" | "log" | "xml"
            | "html" | "css" | "js" | "ts" | "py" | "c" | "cpp" | "h" | "hpp" | "ps1" | "bat"
            | "cmd" | "sh" | "csv" | "sql" | "java" | "cs" | "go"
    );
    if !is_text {
        return String::new();
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    use std::io::Read;
    let mut buf = vec![0u8; 4096];
    let n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    if buf.contains(&0) {
        return String::new();
    }
    String::from_utf8_lossy(&buf)
        .lines()
        .take(18)
        .collect::<Vec<_>>()
        .join("\n")
}

fn fmt_size(b: u64) -> String {
    if b >= 1_073_741_824 {
        format!("{:.2} GB", b as f64 / 1_073_741_824.0)
    } else if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

pub fn quick_look_close() {
    let hwnd = QL.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.hwnd));
    if let Some(h) = hwnd {
        if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
    QL.with(|c| *c.borrow_mut() = None);
}

pub fn quick_look_toggle(owner: HWND, path: &Path) {
    let already_same = QL.with(|c| {
        c.borrow().as_ref().is_some_and(|s| s.path == path && unsafe { IsWindow(Some(s.hwnd)) }.as_bool())
    });
    if already_same {
        quick_look_close();
        return;
    }
    quick_look_close();

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls = to_wide_z(QL_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(ql_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe {
        if !owner.0.is_null() { GetDpiForWindow(owner) } else { 96 }
    }
    .max(96);
    let scale = dpi as f32 / 96.0;
    let w_dip = 540.0f32;
    let h_dip = 400.0f32;
    let pw = (w_dip * scale).round() as i32;
    let ph = (h_dip * scale).round() as i32;
    let mut orc = RECT::default();
    let (x, y) = if !owner.0.is_null() && unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
        (orc.left + ((orc.right - orc.left) - pw) / 2, orc.top + ((orc.bottom - orc.top) - ph) / 2)
    } else {
        ((unsafe { GetSystemMetrics(SM_CXSCREEN) } - pw) / 2, (unsafe { GetSystemMetrics(SM_CYSCREEN) } - ph) / 2)
    };

    let title = path.file_name().and_then(|n| n.to_str()).unwrap_or("Quick Look").to_string();
    let title_w = to_wide_z(&format!("{title} — Quick Look"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            pcw(&cls),
            pcw(&title_w),
            WS_POPUP | WS_THICKFRAME | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            pw,
            ph,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }

    let sz = std::fs::metadata(path).map(|m| fmt_size(m.len())).unwrap_or_else(|_| "Folder".into());
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("File").to_ascii_uppercase();
    let meta = format!("{ext}  ·  {sz}  ·  Press Enter to open, Space or Esc to close");
    let text_preview = read_text_snippet(path);

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    QL.with(|c| {
        *c.borrow_mut() = Some(QlState {
            hwnd,
            owner,
            path: path.to_path_buf(),
            title,
            meta,
            text_preview,
            dark,
            scale,
            w: (cr.right as f32 / scale).max(1.0),
            h: (cr.bottom as f32 / scale).max(1.0),
        });
    });

    unsafe {
        crate::app_frame::show_first(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn ql_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            QL.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_SPACE.0 || vk == VK_ESCAPE.0 {
                quick_look_close();
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let target = QL.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| (s.owner, s.path.clone())));
                quick_look_close();
                if let Some((owner, p)) = target {
                    let _ = crate::files::openwith::activate_file(owner, &p);
                }
                return LRESULT(0);
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            QL.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    let pw = (st.w * st.scale).round().max(1.0) as i32;
                    let ph = (st.h * st.scale).round().max(1.0) as i32;
                    if let Some(cv) = Canvas::new(pw, ph, st.scale) {
                        cv.set_mica(true);
                        cv.clear_transparent();
                        let text = if st.dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
                        let sub = if st.dark { rgba(170, 174, 184, 1.0) } else { rgba(96, 100, 110, 1.0) };
                        let card = Color { a: 0.86, ..aether_core::canvas::tint(st.dark, 0.09) };
                        let border = if st.dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) };
                        let f_h1 = Font::new("Segoe UI Variable Display", 17.0, 600, false, st.scale);
                        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, st.scale);
                        let f_mono = Font::new("Consolas", 11.5, 400, false, st.scale);
                        cv.text(crate::lang::keep(&st.title), &f_h1, Rect { left: 18.0, top: 12.0, right: st.w - 18.0, bottom: 38.0 }, text);
                        cv.text(&st.meta, &f_sub, Rect { left: 18.0, top: 38.0, right: st.w - 18.0, bottom: 56.0 }, sub);
                        let box_r = Rect { left: 16.0, top: 64.0, right: st.w - 16.0, bottom: st.h - 16.0 };
                        cv.fill(box_r, 8.0, card);
                        cv.stroke(box_r, 8.0, border, 1.0);
                        if !st.text_preview.is_empty() {
                            let mut y = box_r.top + 10.0;
                            for line in st.text_preview.lines() {
                                if y + 16.0 > box_r.bottom - 8.0 {
                                    break;
                                }
                                cv.text(crate::lang::keep(line), &f_mono, Rect { left: box_r.left + 12.0, top: y, right: box_r.right - 12.0, bottom: y + 16.0 }, text);
                                y += 16.5;
                            }
                        } else {
                            let (kind_name, hint) = classify_format(&st.path);
                            let mut msg = format!(
                                "Format: {kind_name}\n{hint}\n\nPath: {}\n\nPress Enter to open with default app.",
                                st.path.display()
                            );
                            if st.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                                let root_info = match aether_zip::single_root_dir(&st.path) {
                                    Ok(Some(r)) => format!("Single root folder: {r}"),
                                    Ok(None) => "Multiple root items (extracts into a new folder)".to_string(),
                                    Err(_) => "Encrypted or multi-part archive".to_string(),
                                };
                                msg = format!(
                                    "Format: {kind_name}\n{root_info}\n\nPath: {}\n\nPress Enter to open or right-click -> Extract here.",
                                    st.path.display()
                                );
                            }
                            cv.text(&msg, &f_sub, Rect { left: box_r.left + 14.0, top: box_r.top + 18.0, right: box_r.right - 14.0, bottom: box_r.bottom - 14.0 }, sub);
                        }
                        cv.blit(hdc);
                    }
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            QL.with(|c| *c.borrow_mut() = None);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Honest Smart Format Classifier for Quick Look & specialized file types (`71-21` / `Desktop.md §6`).
pub fn classify_format(path: &Path) -> (&'static str, &'static str) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "blend" => ("Blender 3D Project (.blend)", "Specialized 3D scene format — recommended app: Blender"),
        "psd" | "psb" => ("Photoshop Document (.psd)", "Layered raster project — recommended: Adobe Photoshop, GIMP, or Krita"),
        "ai" => ("Vector Illustration (.ai)", "Vector artwork — recommended: Adobe Illustrator or Inkscape"),
        "fig" | "sketch" => ("UI Design File", "Interface design package — recommended: Figma or compatible viewer"),
        "dwg" | "dxf" => ("CAD Drawing", "2D/3D engineering drawing — recommended: AutoCAD, LibreCAD, or FreeCAD"),
        "pdf" => ("PDF Document (.pdf)", "Open with Aether Daily Tools (PDF reader), browser, or installed PDF app"),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" => ("Archive Package", "Inspect contents or right-click -> Extract here"),
        "exe" | "msi" | "msix" => ("Windows Application / Installer", "Executable package — inspect publisher before running"),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico" | "avif" => ("Image File", "Open with Aether Photos for full zoom & editing"),
        "mp4" | "mkv" | "mov" | "avi" | "webm" => ("Video File", "Open with Aether Media Player"),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => ("Audio File", "Open with Aether Media Player"),
        "docx" | "xlsx" | "pptx" | "odt" | "ods" => ("Office Document", "Open with LibreOffice or Microsoft Office"),
        _ => ("Binary / Specialized File", "No inline text preview available for this format"),
    }
}

pub fn colorref_of(rgb: u32) -> COLORREF {
    COLORREF(((rgb >> 16) & 0xFF) | (rgb & 0xFF00) | ((rgb & 0xFF) << 16))
}

// ----------------------------------------------------------------------------
// Tag Manager Dialog (create, rename, color, delete, open, toggle highlights)
// ----------------------------------------------------------------------------

const TM_CLASS: &str = "AetherRSTagManager";

#[derive(Clone)]
enum TmHit {
    NewTag,
    ToggleHighlights,
    ColorSwatch(usize),
    CustomColor(usize),
    OpenTag(usize),
    RenameTag(usize),
    DeleteTag(usize),
}

struct TmState {
    hwnd: HWND,
    owner: HWND,
    dark: bool,
    scale: f32,
    w: f32,
    h: f32,
    scroll: f32,
    tags: Vec<TagDef>,
    hits: Vec<(Rect, TmHit)>,
    hover: Option<usize>,
    tracking: bool,
}

thread_local! {
    static TM: RefCell<Option<TmState>> = const { RefCell::new(None) };
}

fn pick_custom_color(owner: HWND, initial_rgb: u32) -> Option<u32> {
    use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
    let swap = |c: u32| ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
    let mut custom = [0x00FF_FFFFu32; 16];
    for (i, &c) in TAG_PALETTE.iter().enumerate().take(16) {
        custom[i] = swap(c);
    }
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner.0,
        hInstance: std::ptr::null_mut(),
        rgbResult: swap(initial_rgb),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT | CC_ANYCOLOR,
        lCustData: 0,
        lpfnHook: None,
        lpTemplateName: std::ptr::null(),
    };
    if unsafe { ChooseColorW(&mut cc) } != 0 {
        Some(swap(cc.rgbResult) & 0x00FF_FFFF)
    } else {
        None
    }
}

fn refresh_owner_after_tag_change(owner: HWND) {
    crate::files::app::fm_with_win(owner, |w| {
        crate::files::sidebar::refresh_drives(w.sidebar);
        let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
    });
}

/// Open (or focus) the interactive Tag Manager window for File Explorer.
pub fn show_manager(owner: HWND) {
    let existing = TM.with(|c| {
        c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| s.hwnd))
    });
    if let Some(h) = existing {
        if !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool() {
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tags = list_tags();
                }
            });
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
                let _ = SetForegroundWindow(h);
            }
            return;
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls = to_wide_z(TM_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(tm_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { if !owner.0.is_null() { GetDpiForWindow(owner) } else { 96 } }.max(96);
    let scale = dpi as f32 / 96.0;
    let pw = (500.0 * scale).round() as i32;
    let ph = (440.0 * scale).round() as i32;
    let mut orc = RECT::default();
    let (x, y) = if !owner.0.is_null() && unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
        (orc.left + ((orc.right - orc.left) - pw) / 2, orc.top + ((orc.bottom - orc.top) - ph) / 2)
    } else {
        ((unsafe { GetSystemMetrics(SM_CXSCREEN) } - pw) / 2, (unsafe { GetSystemMetrics(SM_CYSCREEN) } - ph) / 2)
    };
    let title_w = to_wide_z(&crate::lang::tr("Manage Tags"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            pcw(&cls),
            pcw(&title_w),
            WS_POPUP | WS_THICKFRAME | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            pw,
            ph,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };
    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }
    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    TM.with(|c| {
        *c.borrow_mut() = Some(TmState {
            hwnd,
            owner,
            dark,
            scale,
            w: (cr.right as f32 / scale).max(1.0),
            h: (cr.bottom as f32 / scale).max(1.0),
            scroll: 0.0,
            tags: list_tags(),
            hits: Vec::new(),
            hover: None,
            tracking: false,
        });
    });
    unsafe {
        crate::app_frame::show_first(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn tm_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wp.0 as u16 == VK_ESCAPE.0 {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let max_s = (st.tags.len() as f32 * 44.0 - (st.h - 110.0)).max(0.0);
                    st.scroll = (st.scroll - delta * 44.0).clamp(0.0, max_s);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut changed = false;
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let (lx, ly) = (px / st.scale, py / st.scale);
                    let hov = st.hits.iter().enumerate().rev().find_map(|(i, (r, _))| {
                        (lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom).then_some(i)
                    });
                    if hov != st.hover {
                        st.hover = hov;
                        changed = true;
                    }
                }
            });
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = None;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let clicked = TM.with(|c| {
                let b = c.try_borrow().ok()?;
                let st = b.as_ref()?;
                let (lx, ly) = (px / st.scale, py / st.scale);
                let hit = st.hits.iter().rev().find_map(|(r, ht)| {
                    (lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom).then(|| ht.clone())
                })?;
                Some((st.owner, hit, st.tags.clone()))
            });
            if let Some((owner, hit, tags)) = clicked {
                match hit {
                    TmHit::ToggleHighlights => {
                        set_highlights_enabled(!highlights_enabled());
                    }
                    TmHit::NewTag => {
                        if let Some(name) = crate::app_frame::prompt_text(h, "New Tag", "Enter tag name:", "") {
                            let col = TAG_PALETTE[tags.len() % TAG_PALETTE.len()];
                            if create_tag(&name, col) {
                                refresh_owner_after_tag_change(owner);
                            }
                        }
                    }
                    TmHit::ColorSwatch(i) => {
                        if let Some(td) = tags.get(i) {
                            let next_idx = TAG_PALETTE.iter().position(|&c| c == td.color).map_or(0, |p| (p + 1) % TAG_PALETTE.len());
                            set_tag_color(&td.name, TAG_PALETTE[next_idx]);
                            refresh_owner_after_tag_change(owner);
                        }
                    }
                    TmHit::CustomColor(i) => {
                        if let Some(td) = tags.get(i) {
                            if let Some(rgb) = pick_custom_color(h, td.color) {
                                set_tag_color(&td.name, rgb);
                                refresh_owner_after_tag_change(owner);
                            }
                        }
                    }
                    TmHit::OpenTag(i) => {
                        if let Some(td) = tags.get(i) {
                            let uri = format!("{TAG_URI_PREFIX}{}", td.name);
                            crate::files::app::fm_with_win(owner, |w| {
                                let _ = crate::files::app::fm_navigate_to(w, &uri, false);
                            });
                            let _ = DestroyWindow(h);
                            return LRESULT(0);
                        }
                    }
                    TmHit::RenameTag(i) => {
                        if let Some(td) = tags.get(i) {
                            if let Some(next) = crate::app_frame::prompt_text(h, "Rename Tag", "Enter new tag name:", &td.name) {
                                if rename_tag(&td.name, &next) {
                                    refresh_owner_after_tag_change(owner);
                                }
                            }
                        }
                    }
                    TmHit::DeleteTag(i) => {
                        if let Some(td) = tags.get(i) {
                            let ask = crate::lang::tr("Delete the tag {}? {} files lose it. The files themselves stay.").replacen("{}", &td.name, 1).replacen("{}", &td.count.to_string(), 1);
                            let (ask, title) = (to_wide_z(&ask), to_wide_z(&crate::lang::tr("Tags")));
                            use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO};
                            let sure = td.count == 0 || MessageBoxW(Some(h), pcw(&ask), pcw(&title), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES;
                            if sure && delete_tag(&td.name) {
                                refresh_owner_after_tag_change(owner);
                            }
                        }
                    }
                }
                TM.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.tags = list_tags();
                    }
                });
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            TM.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let pw = (st.w * st.scale).round().max(1.0) as i32;
                    let ph = (st.h * st.scale).round().max(1.0) as i32;
                    if let Some(cv) = Canvas::new(pw, ph, st.scale) {
                        cv.set_mica(true);
                        cv.backdrop(st.dark);
                        let (ar, ag, ab) = crate::app_frame::adaptive_accent(st.dark);
                        let acc = rgba(ar, ag, ab, 1.0);
                        let text = if st.dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
                        let sub = if st.dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
                        let card = if st.dark { rgba(255, 255, 255, 0.06) } else { rgba(255, 255, 255, 0.88) };
                        let border = if st.dark { rgba(255, 255, 255, 0.10) } else { rgba(0, 0, 0, 0.10) };
                        let btn = if st.dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
                        let btn_h = if st.dark { rgba(255, 255, 255, 0.16) } else { rgba(0, 0, 0, 0.11) };

                        let f_h1 = Font::new("Segoe UI Variable Display", 16.0, 600, false, st.scale);
                        let f_body = Font::new("Segoe UI Variable Text", 12.5, 600, false, st.scale);
                        let f_sub = Font::new("Segoe UI Variable Text", 11.0, 400, false, st.scale);
                        let f_btn = Font::new("Segoe UI Variable Text", 11.0, 600, true, st.scale);

                        let mut hits = Vec::new();
                        cv.text("Manage Tags", &f_h1, Rect { left: 16.0, top: 12.0, right: 200.0, bottom: 38.0 }, text);

                        // Highlight toggle pill
                        let hl_on = highlights_enabled();
                        let hl_r = Rect { left: st.w - 266.0, top: 12.0, right: st.w - 110.0, bottom: 38.0 };
                        let hi = hits.len();
                        cv.fill(hl_r, 6.0, if hl_on { acc } else if st.hover == Some(hi) { btn_h } else { btn });
                        if !hl_on { cv.stroke(hl_r, 6.0, border, 1.0); }
                        cv.text("Highlight tagged files", &f_btn, hl_r, if hl_on { rgba(255, 255, 255, 1.0) } else { text });
                        hits.push((hl_r, TmHit::ToggleHighlights));

                        // "+ New tag" pill
                        let new_r = Rect { left: st.w - 102.0, top: 12.0, right: st.w - 16.0, bottom: 38.0 };
                        let ni = hits.len();
                        cv.fill(new_r, 6.0, if st.hover == Some(ni) { btn_h } else { btn });
                        cv.stroke(new_r, 6.0, border, 1.0);
                        cv.text("+ New tag", &f_btn, new_r, text);
                        hits.push((new_r, TmHit::NewTag));

                        cv.text("Click a color dot to cycle colors, or Color to pick any custom shade. Deleting a tag never deletes your files.", &f_sub, Rect { left: 16.0, top: 44.0, right: st.w - 16.0, bottom: 64.0 }, sub);

                        let list_r = Rect { left: 16.0, top: 70.0, right: st.w - 16.0, bottom: st.h - 14.0 };
                        cv.set_clip(Some(list_r));
                        let mut y = list_r.top - st.scroll;
                        for (i, td) in st.tags.iter().enumerate() {
                            let rr = Rect { left: list_r.left, top: y, right: list_r.right, bottom: y + 38.0 };
                            if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                                cv.fill(rr, 7.0, card);
                                cv.stroke(rr, 7.0, border, 1.0);
                                let tc = rgba(((td.color >> 16) & 0xFF) as u8, ((td.color >> 8) & 0xFF) as u8, (td.color & 0xFF) as u8, 1.0);
                                let dot = Rect { left: rr.left + 12.0, top: rr.top + 10.0, right: rr.left + 30.0, bottom: rr.top + 28.0 };
                                cv.fill(dot, 9.0, tc);
                                hits.push((dot, TmHit::ColorSwatch(i)));

                                cv.text(crate::lang::keep(&td.name), &f_body, Rect { left: rr.left + 40.0, top: rr.top + 5.0, right: rr.right - 226.0, bottom: rr.top + 23.0 }, text);
                                let cnt = format!("{} {}", td.count, if td.count == 1 { crate::lang::tr("item") } else { crate::lang::tr("items") });
                                cv.text(crate::lang::keep(&cnt), &f_sub, Rect { left: rr.left + 40.0, top: rr.top + 21.0, right: rr.right - 226.0, bottom: rr.bottom - 2.0 }, sub);

                                let mut bx = rr.right - 8.0;
                                for (lbl, w_b, ht) in [
                                    ("Delete", 54.0, TmHit::DeleteTag(i)),
                                    ("Rename", 58.0, TmHit::RenameTag(i)),
                                    ("Color", 48.0, TmHit::CustomColor(i)),
                                    ("Open", 46.0, TmHit::OpenTag(i)),
                                ] {
                                    let br = Rect { left: bx - w_b, top: rr.top + 7.0, right: bx, bottom: rr.bottom - 7.0 };
                                    let bi = hits.len();
                                    cv.fill(br, 5.0, if st.hover == Some(bi) { btn_h } else { btn });
                                    cv.text(lbl, &f_btn, br, text);
                                    hits.push((br, ht));
                                    bx -= w_b + 5.0;
                                }
                            }
                            y += 44.0;
                        }
                        cv.set_clip(None);
                        st.hits = hits;
                        cv.blit(hdc);
                    }
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            TM.with(|c| *c.borrow_mut() = None);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_uri_prefix_and_size_fmt() {
        assert_eq!(fmt_size(512), "512 B");
        assert_eq!(fmt_size(2048), "2.0 KB");
        assert_eq!(TAG_URI_PREFIX, "aether-tag://");
    }
}
