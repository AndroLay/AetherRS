//! Lightweight local File Tags, Quick Look (`Space` instant preview), and Tab Session Restore for `aetherfiles`.
//! Zero database overhead: persists tags in `%LOCALAPPDATA%\AetherRS\file-tags.ini` and tab session in `files-session.txt`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
    }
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
                            let msg = format!(
                                "Path: {}\n\nPress Enter to open with default app.",
                                st.path.display()
                            );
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

pub fn colorref_of(rgb: u32) -> COLORREF {
    COLORREF(((rgb >> 16) & 0xFF) | (rgb & 0xFF00) | ((rgb & 0xFF) << 16))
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
