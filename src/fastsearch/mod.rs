//! AetherRS Fast File Search (`aethersearch.exe`).
//! Instant indexed file search: reads NTFS USN journal/MFT when elevated or walks user/drive
//! folders in parallel, filtering tens of thousands of entries live as you type.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, COLORREF, GENERIC_READ, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, EndPaint, InvalidateRect, SelectObject, SetBkColor, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DIB_RGB_COLORS, HBRUSH, HDC, HFONT, HGDIOBJ, OUT_TT_PRECIS, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::cleanup::scan::fmt_bytes;
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSSearch";
const ID_QUERY: usize = 301;
const WM_INDEX_UPDATE: u32 = WM_APP + 1;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone)]
struct FileEntry {
    name: Box<str>,
    dir_id: u32,
    size: u64,
    is_dir: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatFilter {
    All,
    Folders,
    Apps,
    Docs,
    Media,
}

impl CatFilter {
    const ALL: [CatFilter; 5] = [CatFilter::All, CatFilter::Folders, CatFilter::Apps, CatFilter::Docs, CatFilter::Media];
    fn label(self) -> &'static str {
        match self {
            CatFilter::All => "All",
            CatFilter::Folders => "Folders",
            CatFilter::Apps => "Apps",
            CatFilter::Docs => "Docs",
            CatFilter::Media => "Media",
        }
    }
    fn matches(self, name: &str, is_dir: bool) -> bool {
        match self {
            CatFilter::All => true,
            CatFilter::Folders => is_dir,
            CatFilter::Apps => !is_dir && has_ext(name, &["exe", "msi", "lnk", "bat", "cmd", "ps1"]),
            CatFilter::Docs => !is_dir && has_ext(name, &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rs", "py", "ts", "js", "json", "toml", "csv", "html", "css"]),
            CatFilter::Media => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "mp3", "wav", "flac", "mp4", "mkv", "mov", "avi"]),
        }
    }
}

fn has_ext(name: &str, exts: &[&str]) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    exts.iter().any(|e| ext.eq_ignore_ascii_case(e))
}

fn contains_icase(haystack: &str, needle_low: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle_low.as_bytes();
    if nb.is_empty() {
        return true;
    }
    if nb.len() > hb.len() {
        return false;
    }
    let first = nb[0];
    let limit = hb.len() - nb.len();
    for i in 0..=limit {
        if hb[i].to_ascii_lowercase() == first {
            let mut ok = true;
            for j in 1..nb.len() {
                if hb[i + j].to_ascii_lowercase() != nb[j] {
                    ok = false;
                    break;
                }
            }
            if ok {
                return true;
            }
        }
    }
    false
}

fn ends_with_ext_icase(name: &str, ext_low: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    ext.eq_ignore_ascii_case(ext_low)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Row(usize),
    Reveal(usize),
    ScopeUser,
    ScopeDrive,
    Reindex,
    Cat(CatFilter),
}

struct SharedIndex {
    dirs: Vec<Box<str>>,
    entries: Vec<FileEntry>,
    done: bool,
    elapsed_ms: u64,
    mode: &'static str,
}

struct AppState {
    hwnd: HWND,
    edit: HWND,
    edit_font: HFONT,
    edit_brush: HBRUSH,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    query: String,
    scope_drive: bool,
    cat: CatFilter,
    shared: Arc<Mutex<SharedIndex>>,
    matched: Vec<usize>,
    total_indexed: usize,
    index_done: bool,
    index_ms: u64,
    index_mode: &'static str,
    selected: usize,
    scroll: f32,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

impl Drop for AppState {
    fn drop(&mut self) {
        if !self.edit_font.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.edit_font.0)) };
        }
        if !self.edit_brush.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.edit_brush.0)) };
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn opaque_edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let prev = GetWindowLongPtrW(h, GWLP_USERDATA);
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let (w, hh) = (rc.right.max(1), rc.bottom.max(1));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -hh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mem = CreateCompatibleDC(Some(dc));
        let mut bits = std::ptr::null_mut();
        if !mem.is_invalid() {
            if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(prev), h, WM_PRINTCLIENT, WPARAM(mem.0 as usize), LPARAM(PRF_CLIENT as isize));
                if !bits.is_null() {
                    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * hh) as usize);
                    for p in px.iter_mut() {
                        *p |= 0xFF00_0000;
                    }
                }
                let _ = BitBlt(dc, 0, 0, w, hh, Some(mem), 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            let _ = DeleteDC(mem);
        }
        let _ = EndPaint(h, &ps);
        return LRESULT(0);
    }
    if msg == WM_CHAR && (wp.0 == 13 || wp.0 == 27) {
        return LRESULT(0);
    }
    CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(prev), h, msg, wp, lp)
}

/// Pure search matcher supporting space-separated tokens and `*.ext` suffix globs.
pub fn filter_query_matches(name_low: &str, dir_low: &str, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    q.split_whitespace().all(|t| {
        if let Some(ext) = t.strip_prefix("*.") {
            !ext.is_empty() && name_low.ends_with(&format!(".{ext}"))
        } else {
            name_low.contains(t) || dir_low.contains(t)
        }
    })
}

/// Fast NTFS MFT / USN journal volume indexer (`FSCTL_ENUM_USN_DATA`, requires elevated handle).
/// Returns `Some((dirs, entries))` on success, or `None` when not elevated / non-NTFS so caller falls back cleanly.
fn try_index_ntfs_mft(drive_letter: char, max_entries: usize) -> Option<(Vec<Box<str>>, Vec<FileEntry>)> {
    #[repr(C)]
    #[derive(Default)]
    struct UsnJournalDataV0 {
        usn_journal_id: u64,
        first_usn: i64,
        next_usn: i64,
        lowest_valid_usn: i64,
        max_usn: i64,
        maximum_size: u64,
        allocation_delta: u64,
    }
    #[repr(C)]
    struct MftEnumDataV0 {
        start_file_reference_number: u64,
        low_usn: i64,
        high_usn: i64,
    }
    #[repr(C)]
    struct UsnRecordV2Header {
        record_length: u32,
        major_version: u16,
        minor_version: u16,
        file_reference_number: u64,
        parent_file_reference_number: u64,
        usn: i64,
        time_stamp: i64,
        reason: u32,
        source_info: u32,
        security_id: u32,
        file_attributes: u32,
        file_name_length: u16,
        file_name_offset: u16,
    }
    const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
    const FSCTL_ENUM_USN_DATA: u32 = 0x0009_00B3;

    let vol = to_wide_z(&format!(r"\\.\{drive_letter}:"));
    let h = unsafe {
        CreateFileW(
            pcw(&vol),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .ok()?;

    let mut journal = UsnJournalDataV0::default();
    let mut returned = 0u32;
    let q_ok = unsafe {
        DeviceIoControl(
            h,
            FSCTL_QUERY_USN_JOURNAL,
            None,
            0,
            Some(&mut journal as *mut _ as *mut c_void),
            std::mem::size_of::<UsnJournalDataV0>() as u32,
            Some(&mut returned),
            None,
        )
    }
    .is_ok();
    if !q_ok {
        let _ = unsafe { CloseHandle(h) };
        return None;
    }

    let mut enum_in = MftEnumDataV0 {
        start_file_reference_number: 0,
        low_usn: 0,
        high_usn: journal.next_usn,
    };
    let mut buf = vec![0u8; 64 * 1024];
    let mut dirs: HashMap<u64, (u64, String)> = HashMap::with_capacity(32_768);
    let mut raw_items: Vec<(u64, String, bool)> = Vec::with_capacity(max_entries.min(180_000));

    while raw_items.len() < max_entries {
        let mut bytes = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                h,
                FSCTL_ENUM_USN_DATA,
                Some(&enum_in as *const _ as *const c_void),
                std::mem::size_of::<MftEnumDataV0>() as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                buf.len() as u32,
                Some(&mut bytes),
                None,
            )
        }
        .is_ok();
        if !ok || bytes <= 8 {
            break;
        }
        let next_ref = u64::from_le_bytes(buf[0..8].try_into().ok()?);
        enum_in.start_file_reference_number = next_ref;
        let mut off = 8usize;
        let end = bytes as usize;
        while off + std::mem::size_of::<UsnRecordV2Header>() <= end && raw_items.len() < max_entries {
            let hdr = unsafe { &*(buf.as_ptr().add(off) as *const UsnRecordV2Header) };
            let rlen = hdr.record_length as usize;
            if rlen == 0 || off + rlen > end {
                break;
            }
            let n_off = off + hdr.file_name_offset as usize;
            let n_bytes = hdr.file_name_length as usize;
            if n_off + n_bytes <= off + rlen && n_bytes >= 2 {
                let slice = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(n_off) as *const u16, n_bytes / 2) };
                let name = String::from_utf16_lossy(slice);
                let is_dir = (hdr.file_attributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                if is_dir {
                    dirs.insert(hdr.file_reference_number, (hdr.parent_file_reference_number, name.clone()));
                }
                raw_items.push((hdr.parent_file_reference_number, name, is_dir));
            }
            off += rlen;
        }
    }
    let _ = unsafe { CloseHandle(h) };

    let root_prefix = format!("{drive_letter}:\\");
    let mut cache: HashMap<u64, String> = HashMap::with_capacity(dirs.len());
    let resolve_dir = |mut cur: u64, dirs: &HashMap<u64, (u64, String)>, cache: &mut HashMap<u64, String>| -> String {
        if let Some(p) = cache.get(&cur) {
            return p.clone();
        }
        let mut chain = Vec::new();
        let mut depth = 0;
        while depth < 48 {
            if let Some(hit) = cache.get(&cur) {
                chain.push(hit.clone());
                break;
            }
            if let Some((parent, name)) = dirs.get(&cur) {
                chain.push(name.clone());
                if *parent == cur {
                    break;
                }
                cur = *parent;
            } else {
                break;
            }
            depth += 1;
        }
        chain.reverse();
        let mut out = if chain.first().is_some_and(|s| s.starts_with(&root_prefix)) {
            String::new()
        } else {
            root_prefix.clone()
        };
        for seg in chain {
            if !out.is_empty() && !out.ends_with('\\') {
                out.push('\\');
            }
            out.push_str(&seg);
        }
        cache.insert(cur, out.clone());
        out
    };

    let mut dir_list: Vec<Box<str>> = Vec::new();
    let mut dir_ids: HashMap<String, u32> = HashMap::new();
    let mut entries = Vec::with_capacity(raw_items.len());
    for (parent, name, is_dir) in raw_items {
        let dir_str = resolve_dir(parent, &dirs, &mut cache);
        let dir_id = if let Some(&id) = dir_ids.get(&dir_str) {
            id
        } else {
            let id = dir_list.len() as u32;
            dir_list.push(dir_str.clone().into_boxed_str());
            dir_ids.insert(dir_str, id);
            id
        };
        entries.push(FileEntry { name: name.into_boxed_str(), dir_id, size: 0, is_dir });
    }
    dir_list.shrink_to_fit();
    entries.shrink_to_fit();
    Some((dir_list, entries))
}

fn spawn_indexer(roots: Vec<PathBuf>, try_ntfs_drive: Option<char>, shared: Arc<Mutex<SharedIndex>>, hwnd_raw: usize) {
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let max_entries = 180_000usize;

        if let Some(drv) = try_ntfs_drive {
            if let Some((dirs, entries)) = try_index_ntfs_mft(drv, max_entries) {
                if let Ok(mut g) = shared.lock() {
                    g.dirs = dirs;
                    g.entries = entries;
                    g.done = true;
                    g.mode = "NTFS MFT";
                    g.elapsed_ms = t0.elapsed().as_millis() as u64;
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_INDEX_UPDATE, WPARAM(0), LPARAM(0));
                }
                return;
            }
        }

        let mut batch = Vec::with_capacity(2048);
        let mut dir_batch: Vec<Box<str>> = Vec::with_capacity(256);
        let mut next_dir_id: u32 = 0;
        let mut stack = roots;
        let mut total = 0usize;

        while let Some(dir) = stack.pop() {
            if total >= max_entries {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let dir_id = next_dir_id;
            next_dir_id += 1;
            dir_batch.push(dir.to_string_lossy().into_owned().into_boxed_str());
            for ent in rd.flatten() {
                if total >= max_entries {
                    break;
                }
                let Ok(ft) = ent.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().into_owned();
                let is_dir = ft.is_dir();
                // Skip noisy build/VCS internal folders for speed & relevance.
                if is_dir
                    && (name.eq_ignore_ascii_case(".git")
                        || name.eq_ignore_ascii_case("node_modules")
                        || name.eq_ignore_ascii_case("$recycle.bin")
                        || name.eq_ignore_ascii_case("system volume information"))
                {
                    continue;
                }
                let size = if ft.is_file() { ent.metadata().map(|m| m.len()).unwrap_or(0) } else { 0 };
                if is_dir {
                    stack.push(ent.path());
                }
                batch.push(FileEntry { name: name.into_boxed_str(), dir_id, size, is_dir });
                total += 1;
                if batch.len() >= 2000 {
                    if let Ok(mut g) = shared.lock() {
                        g.dirs.append(&mut dir_batch);
                        g.entries.append(&mut batch);
                        g.elapsed_ms = t0.elapsed().as_millis() as u64;
                    }
                    unsafe {
                        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_INDEX_UPDATE, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
        if let Ok(mut g) = shared.lock() {
            g.dirs.append(&mut dir_batch);
            g.entries.append(&mut batch);
            g.dirs.shrink_to_fit();
            g.entries.shrink_to_fit();
            g.done = true;
            g.elapsed_ms = t0.elapsed().as_millis() as u64;
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_INDEX_UPDATE, WPARAM(0), LPARAM(0));
        }
    });
}

fn default_roots() -> Vec<PathBuf> {
    let mut r = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"] {
            let p = home.join(sub);
            if p.is_dir() {
                r.push(p);
            }
        }
    }
    if r.is_empty() {
        r.push(PathBuf::from(r"C:\Users"));
    }
    r
}

impl AppState {
    fn refilter(&mut self) {
        let q = self.query.trim().to_ascii_lowercase();
        let tokens: Vec<&str> = q.split_whitespace().collect();
        self.matched.clear();
        if let Ok(g) = self.shared.lock() {
            self.total_indexed = g.entries.len();
            self.index_done = g.done;
            self.index_ms = g.elapsed_ms;
            self.index_mode = g.mode;
            for (i, e) in g.entries.iter().enumerate() {
                if !self.cat.matches(&e.name, e.is_dir) {
                    continue;
                }
                let hit = if tokens.is_empty() {
                    true
                } else {
                    let dir = g.dirs.get(e.dir_id as usize).map(|s| s.as_ref()).unwrap_or("");
                    tokens.iter().all(|t| {
                        if let Some(ext) = t.strip_prefix("*.") {
                            !ext.is_empty() && ends_with_ext_icase(&e.name, ext)
                        } else {
                            contains_icase(&e.name, t) || contains_icase(dir, t)
                        }
                    })
                };
                if hit {
                    self.matched.push(i);
                    if self.matched.len() >= 1500 {
                        break;
                    }
                }
            }
        }
        if self.selected >= self.matched.len() {
            self.selected = 0;
        }
        self.scroll = 0.0;
    }

    fn open_selected(&self, reveal: bool) {
        let Some(&idx) = self.matched.get(self.selected) else { return };
        let path = self.shared.lock().ok().and_then(|g| {
            let e = g.entries.get(idx)?;
            let dir = g.dirs.get(e.dir_id as usize).map(|s| s.as_ref()).unwrap_or("");
            Some(Path::new(dir).join(e.name.as_ref()))
        });
        let Some(p) = path else { return };
        if reveal {
            let dir = p.parent().unwrap_or(&p);
            let files_exe = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
            if files_exe.is_file() {
                let _ = std::process::Command::new(files_exe).arg(dir).spawn();
                return;
            }
        }
        let pw = to_wide_z(&p.to_string_lossy());
        let _ = unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(40, 40, 46, 0.76) } else { rgba(255, 255, 255, 0.86) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(238, 238, 244, 0.98) };
        let sel_bg = if dark { rgba(255, 255, 255, 0.11) } else { rgba(0, 0, 0, 0.07) };
        let edit_bg = if dark { rgba(32, 32, 36, 1.0) } else { rgba(255, 255, 255, 1.0) };

        let f_body = Font::new("Segoe UI Variable Text", 12.5, 500, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 11.5, 600, true, self.scale);

        // Search input box frame (top y: 12..46)
        let pad = 14.0;
        let sbox = Rect { left: pad, top: 12.0, right: self.w - 232.0, bottom: 46.0 };
        c.fill(sbox, 6.0, edit_bg);
        c.stroke(sbox, 6.0, border, 1.0);
        c.fill(Rect { left: sbox.left + 3.0, top: sbox.bottom - 2.0, right: sbox.right - 3.0, bottom: sbox.bottom }, 1.0, self.accent);

        let u_r = Rect { left: self.w - 222.0, top: 12.0, right: self.w - 164.0, bottom: 46.0 };
        let ui = hits.len();
        c.fill(u_r, 6.0, if !self.scope_drive { self.accent } else if self.hover == Some(ui) { btn_hov } else { btn_bg });
        if self.scope_drive { c.stroke(u_r, 6.0, border, 1.0); }
        c.text("User", &f_btn, u_r, if !self.scope_drive { rgba(255, 255, 255, 1.0) } else { text });
        hits.push((u_r, Hit::ScopeUser));

        let d_r = Rect { left: self.w - 158.0, top: 12.0, right: self.w - 104.0, bottom: 46.0 };
        let di = hits.len();
        c.fill(d_r, 6.0, if self.scope_drive { self.accent } else if self.hover == Some(di) { btn_hov } else { btn_bg });
        if !self.scope_drive { c.stroke(d_r, 6.0, border, 1.0); }
        c.text("C:\\", &f_btn, d_r, if self.scope_drive { rgba(255, 255, 255, 1.0) } else { text });
        hits.push((d_r, Hit::ScopeDrive));

        let re_r = Rect { left: self.w - 98.0, top: 12.0, right: self.w - pad, bottom: 46.0 };
        let ri = hits.len();
        c.fill(re_r, 6.0, if self.hover == Some(ri) { btn_hov } else { btn_bg });
        c.stroke(re_r, 6.0, border, 1.0);
        c.text("Re-index", &f_btn, re_r, text);
        hits.push((re_r, Hit::Reindex));

        // Category filter pills (All | Folders | Apps | Docs | Media)
        let mut px_cat = pad;
        for cat in CatFilter::ALL {
            let pw_cat = match cat {
                CatFilter::All => 46.0,
                CatFilter::Folders => 68.0,
                CatFilter::Apps => 54.0,
                CatFilter::Docs => 54.0,
                CatFilter::Media => 60.0,
            };
            let cr = Rect { left: px_cat, top: 54.0, right: px_cat + pw_cat, bottom: 78.0 };
            let ci = hits.len();
            let active = self.cat == cat;
            c.fill(cr, 12.0, if active { self.accent } else if self.hover == Some(ci) { btn_hov } else { btn_bg });
            if !active {
                c.stroke(cr, 12.0, border, 1.0);
            }
            c.text(cat.label(), &f_btn, cr, if active { rgba(255, 255, 255, 1.0) } else { sub });
            hits.push((cr, Hit::Cat(cat)));
            px_cat += pw_cat + 6.0;
        }

        // Results table
        let list_r = Rect { left: pad, top: 86.0, right: self.w - pad, bottom: self.h - 32.0 };
        c.fill(list_r, 8.0, card);
        c.stroke(list_r, 8.0, border, 1.0);

        // Column header
        c.text("Name", &f_sub, Rect { left: list_r.left + 32.0, top: list_r.top + 6.0, right: list_r.left + 266.0, bottom: list_r.top + 24.0 }, sub);
        c.text("Path", &f_sub, Rect { left: list_r.left + 276.0, top: list_r.top + 6.0, right: list_r.right - 150.0, bottom: list_r.top + 24.0 }, sub);
        c.text("Size", &f_sub, Rect { left: list_r.right - 140.0, top: list_r.top + 6.0, right: list_r.right - 64.0, bottom: list_r.top + 24.0 }, sub);
        c.line(list_r.left, list_r.top + 26.0, list_r.right, list_r.top + 26.0, border, 1.0);

        let body_r = Rect { left: list_r.left, top: list_r.top + 27.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(body_r));

        let f_badge = Font::new("Segoe UI Variable Text", 9.5, 700, true, self.scale);
        if let Ok(g) = self.shared.lock() {
            let mut y = body_r.top + 4.0 - self.scroll;
            for (mi, &ei) in self.matched.iter().enumerate() {
                let rr = Rect { left: body_r.left + 6.0, top: y, right: body_r.right - 6.0, bottom: y + 28.0 };
                if rr.bottom >= body_r.top && rr.top <= body_r.bottom {
                    if let Some(e) = g.entries.get(ei) {
                        let idx = hits.len();
                        if mi == self.selected {
                            c.fill(rr, 4.0, sel_bg);
                            c.fill(Rect { left: rr.left + 2.0, top: rr.top + 5.0, right: rr.left + 5.0, bottom: rr.bottom - 5.0 }, 1.5, self.accent);
                        } else if self.hover == Some(idx) {
                            c.fill(rr, 4.0, btn_bg);
                        }
                        // Color-coded type badge for instant visual scanning
                        let (badge_col, badge_txt) = if e.is_dir {
                            (rgba(232, 178, 56, 0.24), "D")
                        } else if has_ext(&e.name, &["exe", "msi", "lnk"]) {
                            (rgba(74, 158, 255, 0.24), "A")
                        } else if has_ext(&e.name, &["png", "jpg", "jpeg", "webp", "mp3", "mp4", "mkv"]) {
                            (rgba(232, 102, 168, 0.24), "M")
                        } else if has_ext(&e.name, &["rs", "py", "ts", "js", "json", "toml", "md", "pdf", "docx", "txt"]) {
                            (rgba(62, 198, 134, 0.24), "F")
                        } else {
                            (rgba(160, 164, 176, 0.18), "·")
                        };
                        let br = Rect { left: rr.left + 9.0, top: rr.top + 5.0, right: rr.left + 27.0, bottom: rr.bottom - 5.0 };
                        c.fill(br, 4.0, badge_col);
                        c.text(badge_txt, &f_badge, br, text);

                        let dir_str = g.dirs.get(e.dir_id as usize).map(|s| s.as_ref()).unwrap_or("");
                        c.text(&e.name, &f_body, Rect { left: rr.left + 33.0, top: rr.top + 4.0, right: rr.left + 268.0, bottom: rr.bottom - 2.0 }, text);
                        c.text(dir_str, &f_sub, Rect { left: rr.left + 274.0, top: rr.top + 6.0, right: rr.right - 146.0, bottom: rr.bottom - 2.0 }, sub);
                        if !e.is_dir {
                            c.text(&fmt_bytes(e.size), &f_sub, Rect { left: rr.right - 140.0, top: rr.top + 6.0, right: rr.right - 64.0, bottom: rr.bottom - 2.0 }, sub);
                        }
                        let rv = Rect { left: rr.right - 56.0, top: rr.top + 3.0, right: rr.right - 6.0, bottom: rr.bottom - 3.0 };
                        c.fill(rv, 4.0, btn_bg);
                        c.text("Folder", &f_btn, rv, sub);
                        hits.push((rr, Hit::Row(mi)));
                        hits.push((rv, Hit::Reveal(mi)));
                    }
                }
                y += 30.0;
            }
        }
        c.set_clip(None);

        // Status footer
        let st_txt = if self.index_done {
            format!("{} matches  |  {} items indexed in {} ms ({})", self.matched.len(), self.total_indexed, self.index_ms, self.index_mode)
        } else {
            format!("Indexing... {} items so far ({} matches)", self.total_indexed, self.matched.len())
        };
        c.text(&st_txt, &f_sub, Rect { left: pad, top: self.h - 24.0, right: self.w - pad, bottom: self.h - 6.0 }, sub);

        self.hits = hits;
        c.blit(hdc);
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let settings_m = STATE.with(|c| c.borrow().as_ref().map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
                let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            let move_info = STATE.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                st.w = (pw / st.scale).max(1.0);
                st.h = (ph / st.scale).max(1.0);
                (!st.edit.0.is_null()).then(|| {
                    (
                        st.edit,
                        (24.0 * st.scale).round() as i32,
                        (18.0 * st.scale).round() as i32,
                        ((st.w - 266.0).max(80.0) * st.scale).round() as i32,
                        (22.0 * st.scale).round() as i32,
                    )
                })
            });
            if let Some((ed, x, y, w, hh)) = move_info {
                let _ = MoveWindow(ed, x, y, w, hh, false);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut c_void);
            return STATE.with(|c| {
                if let Ok(b) = c.try_borrow() {
                    if let Some(st) = b.as_ref() {
                        SetTextColor(hdc, if st.dark { COLORREF(0x00F5_F5F8) } else { COLORREF(0x0018_181C) });
                        SetBkColor(hdc, if st.dark { COLORREF(0x0024_2020) } else { COLORREF(0x00FF_FFFF) });
                        return LRESULT(st.edit_brush.0 as isize);
                    }
                }
                LRESULT(0)
            });
        }
        WM_COMMAND => {
            if (wp.0 & 0xFFFF) == ID_QUERY && ((wp.0 >> 16) & 0xFFFF) == EN_CHANGE as usize {
                STATE.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        let len = GetWindowTextLengthW(st.edit);
                        let mut buf = vec![0u16; len.max(0) as usize + 1];
                        let got = GetWindowTextW(st.edit, &mut buf) as usize;
                        st.query = String::from_utf16_lossy(&buf[..got]);
                        st.refilter();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_INDEX_UPDATE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.refilter();
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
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
                    let hit = st.hit_at(px / st.scale, py / st.scale);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    st.hover = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let max_s = (st.matched.len() as f32 * 30.0 - (st.h - 130.0)).max(0.0);
                    st.scroll = (st.scroll - delta * 60.0).clamp(0.0, max_s);
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Row(i) => st.selected = i,
                            Hit::Reveal(i) => {
                                st.selected = i;
                                st.open_selected(true);
                            }
                            Hit::Cat(cat) => {
                                st.cat = cat;
                                st.refilter();
                            }
                            Hit::ScopeUser | Hit::ScopeDrive | Hit::Reindex => {
                                if st.hits[idx].1 == Hit::ScopeUser {
                                    st.scope_drive = false;
                                } else if st.hits[idx].1 == Hit::ScopeDrive {
                                    st.scope_drive = true;
                                }
                                let shared = Arc::new(Mutex::new(SharedIndex {
                                    dirs: Vec::new(),
                                    entries: Vec::new(),
                                    done: false,
                                    elapsed_ms: 0,
                                    mode: "Folder scan",
                                }));
                                st.shared = Arc::clone(&shared);
                                st.matched.clear();
                                if st.scope_drive {
                                    spawn_indexer(vec![PathBuf::from(r"C:\")], Some('C'), shared, h.0 as usize);
                                } else {
                                    spawn_indexer(default_roots(), None, shared, h.0 as usize);
                                }
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            STATE.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    st.open_selected(false);
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if vk == VK_DOWN.0 && st.selected + 1 < st.matched.len() {
                        st.selected += 1;
                    } else if vk == VK_UP.0 && st.selected > 0 {
                        st.selected -= 1;
                    } else if vk == VK_RETURN.0 {
                        st.open_selected(false);
                    } else if vk == VK_ESCAPE.0 {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            save_window(h, "SearchWindow", None);
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    let (big, small) = crate::app_frame::load_app_icons();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z("Fast File Search");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (920.0 * scale).round() as i32,
            (600.0 * scale).round() as i32,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let edit_cls = to_wide_z("EDIT");
    let empty = to_wide_z("");
    let edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&edit_cls),
            pcw(&empty),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            (24.0 * wdpi).round() as i32,
            (18.0 * wdpi).round() as i32,
            (680.0 * wdpi).round() as i32,
            (22.0 * wdpi).round() as i32,
            Some(hwnd),
            Some(HMENU(ID_QUERY as *mut c_void)),
            Some(inst.into()),
            None,
        )
    }
    .unwrap_or_default();

    let face = to_wide_z("Segoe UI");
    let edit_font = unsafe {
        CreateFontW(
            -((14.0 * wdpi).round() as i32),
            0, 0, 0, 400, 0, 0, 0,
            DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, pcw(&face),
        )
    };
    let edit_brush = unsafe { CreateSolidBrush(if dark { COLORREF(0x0024_2020) } else { COLORREF(0x00FF_FFFF) }) };
    if !edit.0.is_null() {
        let cue = to_wide_z("Search files instantly (e.g. *.rs cargo)...");
        unsafe {
            let _ = SendMessageW(edit, WM_SETFONT, Some(WPARAM(edit_font.0 as usize)), Some(LPARAM(1)));
            let _ = SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
            let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, opaque_edit_proc as *const () as isize);
            SetWindowLongPtrW(edit, GWLP_USERDATA, old);
        }
    }

    let mut custom_roots = Vec::new();
    let mut init_query = String::new();
    for a in std::env::args().skip(1) {
        if let Some(r) = a.strip_prefix("--root=") {
            custom_roots.push(PathBuf::from(r));
        } else if let Some(q) = a.strip_prefix("--query=") {
            init_query = q.to_string();
        }
    }
    let roots = if custom_roots.is_empty() { default_roots() } else { custom_roots };
    let shared = Arc::new(Mutex::new(SharedIndex { dirs: Vec::new(), entries: Vec::new(), done: false, elapsed_ms: 0, mode: "Folder scan" }));

    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            edit,
            edit_font,
            edit_brush,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            query: init_query.clone(),
            scope_drive: false,
            cat: CatFilter::All,
            shared: Arc::clone(&shared),
            matched: Vec::new(),
            total_indexed: 0,
            index_done: false,
            index_ms: 0,
            index_mode: "Folder scan",
            selected: 0,
            scroll: 0.0,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    if !init_query.is_empty() && !edit.0.is_null() {
        let qw = to_wide_z(&init_query);
        let _ = unsafe { SetWindowTextW(edit, pcw(&qw)) };
    }
    spawn_indexer(roots, None, shared, hwnd.0 as usize);

    if !restore_window(hwnd, "SearchWindow") {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    }
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        if !edit.0.is_null() {
            let _ = SetFocus(Some(edit));
        }
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if msg.message == WM_KEYDOWN && msg.hwnd == edit {
            let vk = msg.wParam.0 as u16;
            if vk == VK_DOWN.0 || vk == VK_UP.0 || vk == VK_RETURN.0 || vk == VK_ESCAPE.0 {
                let _ = unsafe { SendMessageW(hwnd, WM_KEYDOWN, Some(msg.wParam), Some(msg.lParam)) };
                continue;
            }
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}
