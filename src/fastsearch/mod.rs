//! AetherRS Fast File Search (`aethersearch.exe`).
//! Searches the names of all files as you type, from the index in `pcindex.rs`.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, InvalidateRect, SelectObject, SetBkColor,
    SetTextColor, UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, HBRUSH, HDC, HFONT, HGDIOBJ,
    OUT_TT_PRECIS, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{SetWindowTheme, EM_SETCUEBANNER, MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::cleanup::scan::fmt_bytes;
use crate::pcindex::{self, Index, Item, Sort};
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CatFilter {
    All,
    Folders,
    Apps,
    Docs,
    Media,
    Pictures,
    Videos,
    Audio,
    Archives,
    Code,
}

impl CatFilter {
    const PRIMARY: [CatFilter; 5] = [CatFilter::All, CatFilter::Folders, CatFilter::Apps, CatFilter::Docs, CatFilter::Media];
    const EXTRA: [CatFilter; 5] = [CatFilter::Pictures, CatFilter::Videos, CatFilter::Audio, CatFilter::Archives, CatFilter::Code];
    fn label(self) -> &'static str {
        match self {
            CatFilter::All => "All",
            CatFilter::Folders => "Folders",
            CatFilter::Apps => "Apps",
            CatFilter::Docs => "Docs",
            CatFilter::Media => "Media",
            CatFilter::Pictures => "Pictures",
            CatFilter::Videos => "Videos",
            CatFilter::Audio => "Audio",
            CatFilter::Archives => "Archives",
            CatFilter::Code => "Code",
        }
    }
    fn matches(self, name: &str, is_dir: bool) -> bool {
        match self {
            CatFilter::All => true,
            CatFilter::Folders => is_dir,
            CatFilter::Apps => !is_dir && has_ext(name, &["exe", "msi", "lnk", "bat", "cmd", "ps1"]),
            CatFilter::Docs => !is_dir && has_ext(name, &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "odp", "csv"]),
            CatFilter::Media => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "heic", "tif", "tiff", "mp3", "wav", "flac", "aac", "ogg", "m4a", "mp4", "mkv", "mov", "avi", "webm"]),
            CatFilter::Pictures => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "ico", "heic", "heif", "tif", "tiff", "psd", "ai", "eps", "cdr"]),
            CatFilter::Videos => !is_dir && has_ext(name, &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "flv"]),
            CatFilter::Audio => !is_dir && has_ext(name, &["mp3", "wav", "flac", "aac", "ogg", "m4a", "opus", "wma"]),
            CatFilter::Archives => !is_dir && has_ext(name, &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst", "iso", "cab"]),
            CatFilter::Code => !is_dir && has_ext(name, &["rs", "py", "ts", "tsx", "js", "jsx", "c", "cpp", "h", "hpp", "cs", "go", "java", "json", "toml", "yaml", "yml", "xml", "html", "css", "sql", "sh", "ps1"]),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DateFilter {
    Any,
    Today,
    Week,
    Month,
    Year,
}

impl DateFilter {
    const ALL: [DateFilter; 5] = [Self::Any, Self::Today, Self::Week, Self::Month, Self::Year];
    fn label(self) -> &'static str {
        match self {
            Self::Any => "Any time",
            Self::Today => "Today",
            Self::Week => "This week",
            Self::Month => "This month",
            Self::Year => "This year",
        }
    }
    fn token(self) -> Option<&'static str> {
        match self {
            Self::Any => None,
            Self::Today => Some("modified:today"),
            Self::Week => Some("modified:week"),
            Self::Month => Some("modified:month"),
            Self::Year => Some("modified:year"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SizeFilter {
    Any,
    Over1Mb,
    Over10Mb,
    Over100Mb,
    Over1Gb,
}

impl SizeFilter {
    const ALL: [SizeFilter; 5] = [Self::Any, Self::Over1Mb, Self::Over10Mb, Self::Over100Mb, Self::Over1Gb];
    fn label(self) -> &'static str {
        match self {
            Self::Any => "Any size",
            Self::Over1Mb => "> 1 MB",
            Self::Over10Mb => "> 10 MB",
            Self::Over100Mb => "> 100 MB",
            Self::Over1Gb => "> 1 GB",
        }
    }
    fn token(self) -> Option<&'static str> {
        match self {
            Self::Any => None,
            Self::Over1Mb => Some("size:>1mb"),
            Self::Over10Mb => Some("size:>10mb"),
            Self::Over100Mb => Some("size:>100mb"),
            Self::Over1Gb => Some("size:>1gb"),
        }
    }
}

fn has_ext(name: &str, exts: &[&str]) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    exts.iter().any(|e| ext.eq_ignore_ascii_case(e))
}

/// Lowercase with Latin diacritics removed (e-acute -> e, n-tilde -> n), so "resume" finds "Resume" with accents.
pub(crate) fn fold_char(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' | 'ø' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => c,
    }
}

pub(crate) fn contains_icase(haystack: &str, needle_low: &str) -> bool {
    if !(haystack.is_ascii() && needle_low.is_ascii()) {
        // Unicode path: compare per char after folding. An empty needle always matches.
        let n: Vec<char> = needle_low.chars().map(fold_char).collect();
        if n.is_empty() {
            return true;
        }
        let h: Vec<char> = haystack.chars().map(fold_char).collect();
        return h.windows(n.len()).any(|w| w == n.as_slice());
    }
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SortCol {
    None,
    Name,
    Path,
    Size,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Row(usize),
    Reveal(usize),
    ScopeUser,
    ScopeDrive,
    Reindex,
    ToggleAdv,
    ClearFilters,
    Cat(CatFilter),
    Date(DateFilter),
    Size(SizeFilter),
    TagCycle,
    ToggleContent,
    ToggleHidden,
    Sort(SortCol),
}

/// The index as the background thread has it so far.
#[derive(Default)]
struct SharedIndex {
    index: Arc<Index>,
    /// Up to date with the disk.
    done: bool,
    elapsed_ms: u64,
    note: &'static str,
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
    date_filter: DateFilter,
    size_filter: SizeFilter,
    tag_filter: Option<String>,
    search_content: bool,
    only_hidden: bool,
    adv_open: bool,
    sort_col: SortCol,
    sort_asc: bool,
    shared: Arc<Mutex<SharedIndex>>,
    index: Arc<Index>,
    matched: Vec<Item>,
    /// Folders searched in the "User" scope or given with `--root=`.
    roots: Vec<PathBuf>,
    /// When the disk was last compared with the index.
    looked: Instant,
    /// Matches beyond `SHOW_LIMIT` that are not listed.
    hidden_hits: usize,
    total_indexed: usize,
    index_done: bool,
    index_ms: u64,
    index_note: &'static str,
    /// `--root=` names folders the index leaves out: only they are read.
    custom: bool,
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

fn copy_to_clipboard(hwnd: HWND, text: &str) {
    let w = to_wide_z(text);
    let bytes = w.len() * 2;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_ok() {
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let ptr = GlobalLock(hmem);
                let mut ok = false;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, ptr as *mut u8, bytes);
                    let _ = GlobalUnlock(hmem);
                    ok = SetClipboardData(13, Some(HANDLE(hmem.0))).is_ok();
                }
                if !ok {
                    let _ = windows::Win32::Foundation::GlobalFree(Some(hmem));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

unsafe extern "system" fn opaque_edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let prev = GetWindowLongPtrW(h, GWLP_USERDATA);
    let orig = std::mem::transmute::<isize, WNDPROC>(prev);
    if msg == WM_PAINT {
        let dark = STATE.with(|c| c.try_borrow().ok().and_then(|b| b.as_ref().map(|s| s.dark)).unwrap_or(true));
        let fill_bg = if dark { 0xFF20_2024u32 } else { 0xFFFF_FFFFu32 };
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
                if !bits.is_null() {
                    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * hh) as usize);
                    px.fill(fill_bg);
                }
                CallWindowProcW(
                    orig,
                    h,
                    WM_PRINTCLIENT,
                    WPARAM(mem.0 as usize),
                    LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize),
                );
                crate::app_frame::draw_cue(h, mem);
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
    let r = CallWindowProcW(orig, h, msg, wp, lp);
    // EDIT paints selection/caret directly via GetDC with alpha=0, turning black over DWM Mica.
    // Force an immediate opaque WM_PAINT pass after selection/input changes.
    if matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_MOUSEMOVE
            | WM_KEYDOWN
            | WM_CHAR
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | 0x00B1 // EM_SETSEL
            | 0x0300 // WM_CUT
            | 0x0302 // WM_PASTE
            | 0x0304 // WM_UNDO
    ) {
        let _ = InvalidateRect(Some(h), None, false);
        let _ = UpdateWindow(h);
    }
    r
}

/// Parse human-readable size suffixes (`10mb`, `500kb`, `2gb`, `1024b`, `4096`) into bytes.
fn parse_size_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    let (num_str, mult) = if let Some(n) = s.strip_suffix("gb").or_else(|| s.strip_suffix('g')) {
        (n, 1024u64 * 1024 * 1024)
    } else if let Some(n) = s.strip_suffix("mb").or_else(|| s.strip_suffix('m')) {
        (n, 1024u64 * 1024)
    } else if let Some(n) = s.strip_suffix("kb").or_else(|| s.strip_suffix('k')) {
        (n, 1024u64)
    } else if let Some(n) = s.strip_suffix('b') {
        (n, 1u64)
    } else {
        (s.as_str(), 1u64)
    };
    num_str.trim().parse::<u64>().ok().and_then(|v| v.checked_mul(mult))
}

/// Split query into whitespace tokens while keeping `"quoted phrases"` intact.
pub(crate) fn split_query_tokens(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for ch in q.chars() {
        match ch {
            '"' => {
                in_q = !in_q;
                if !in_q && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c if c.is_whitespace() && !in_q => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn match_size_expr(size: u64, expr: &str) -> bool {
    if let Some((lo, hi)) = expr.split_once("..") {
        let lo_ok = lo.trim().is_empty() || parse_size_bytes(lo).is_some_and(|v| size >= v);
        let hi_ok = hi.trim().is_empty() || parse_size_bytes(hi).is_some_and(|v| size <= v);
        return lo_ok && hi_ok;
    }
    if let Some(rhs) = expr.strip_prefix(">=") {
        parse_size_bytes(rhs).is_some_and(|v| size >= v)
    } else if let Some(rhs) = expr.strip_prefix("<=") {
        parse_size_bytes(rhs).is_some_and(|v| size <= v)
    } else if let Some(rhs) = expr.strip_prefix('>') {
        parse_size_bytes(rhs).is_some_and(|v| size > v)
    } else if let Some(rhs) = expr.strip_prefix('<') {
        parse_size_bytes(rhs).is_some_and(|v| size < v)
    } else {
        parse_size_bytes(expr).is_some_and(|v| size == v)
    }
}

fn match_time_expr(path: &Path, expr: &str, use_created: bool) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    let t = if use_created { meta.created() } else { meta.modified() };
    let Ok(ts) = t else { return false };
    let Ok(age) = std::time::SystemTime::now().duration_since(ts) else { return true };
    let secs = age.as_secs();
    match expr {
        "today" | "1d" => secs <= 86_400,
        "week" | "this_week" | "7d" => secs <= 7 * 86_400,
        "month" | "this_month" | "30d" => secs <= 30 * 86_400,
        "year" | "this_year" | "365d" => secs <= 365 * 86_400,
        _ => false,
    }
}

fn match_kind(name: &str, is_dir: bool, kind: &str) -> bool {
    match kind {
        "folder" | "dir" => is_dir,
        "file" => !is_dir,
        "picture" | "pictures" | "photo" | "image" => CatFilter::Pictures.matches(name, is_dir),
        "video" | "videos" => CatFilter::Videos.matches(name, is_dir),
        "music" | "audio" => CatFilter::Audio.matches(name, is_dir),
        "document" | "documents" | "doc" | "docs" => CatFilter::Docs.matches(name, is_dir),
        "archive" | "archives" | "zip" => CatFilter::Archives.matches(name, is_dir),
        "code" | "source" => CatFilter::Code.matches(name, is_dir),
        "app" | "apps" | "program" => CatFilter::Apps.matches(name, is_dir),
        "media" => CatFilter::Media.matches(name, is_dir),
        _ => false,
    }
}

pub(crate) fn match_token_core(name: &str, dir: &str, is_dir: bool, size: u64, t: &str, lazy_path: bool) -> bool {
    if let Some(neg) = t.strip_prefix('-').or_else(|| t.strip_prefix('!')) {
        if neg.is_empty() {
            return true;
        }
        return !match_token_core(name, dir, is_dir, size, neg, lazy_path);
    }
    if let Some(ext) = t.strip_prefix("*.").or_else(|| t.strip_prefix("ext:")) {
        let exts = ext.trim_start_matches('.');
        !exts.is_empty() && exts.split(',').any(|e| !e.is_empty() && ends_with_ext_icase(name, e.trim_start_matches('.')))
    } else if let Some(folder) = t.strip_prefix("folder:").or_else(|| t.strip_prefix("in:")) {
        !folder.is_empty() && contains_icase(dir, folder)
    } else if let Some(ty) = t.strip_prefix("type:").or_else(|| t.strip_prefix("is:")).or_else(|| t.strip_prefix("kind:")) {
        match_kind(name, is_dir, ty)
    } else if let Some(expr) = t.strip_prefix("size:") {
        if is_dir {
            return false;
        }
        let eff_size = if size == 0 && lazy_path {
            std::fs::metadata(Path::new(dir).join(name)).map(|m| m.len()).unwrap_or(0)
        } else {
            size
        };
        match_size_expr(eff_size, expr)
    } else if let Some(expr) = t.strip_prefix("modified:").or_else(|| t.strip_prefix("date:")) {
        if !lazy_path {
            return true;
        }
        match_time_expr(&Path::new(dir).join(name), expr, false)
    } else if let Some(expr) = t.strip_prefix("created:") {
        if !lazy_path {
            return true;
        }
        match_time_expr(&Path::new(dir).join(name), expr, true)
    } else if let Some(val) = t.strip_prefix("hidden:") {
        if !lazy_path {
            return true;
        }
        use std::os::windows::fs::MetadataExt;
        let is_hidden = std::fs::metadata(Path::new(dir).join(name))
            .map(|m| (m.file_attributes() & 0x2) != 0)
            .unwrap_or(false);
        match val {
            "only" | "yes" | "true" | "1" => is_hidden,
            "no" | "false" | "0" => !is_hidden,
            _ => true,
        }
    } else if let Some(needle) = t.strip_prefix("content:") {
        if !lazy_path {
            return true;
        }
        if is_dir {
            return false;
        }
        let n = needle.trim().trim_matches('"');
        !n.is_empty() && crate::files::content::file_has(&Path::new(dir).join(name), n)
    } else {
        contains_icase(name, t) || contains_icase(dir, t)
    }
}

/// Pure search matcher supporting tokens, `"quoted phrases"`, `-exclude`, `*.ext`, `ext:rs,toml`,
/// `folder:src`, `type:folder|file`, `size:>10mb`, `size:<500kb`, `modified:today|week|month`.
pub fn filter_query_matches_with_size(name: &str, dir: &str, size: u64, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    split_query_tokens(&q).iter().all(|t| match_token_core(name, dir, false, size, t, false))
}

/// Pure search matcher supporting space-separated tokens, `*.ext`, `ext:`, and `folder:` operators.
pub fn filter_query_matches(name_low: &str, dir_low: &str, query: &str) -> bool {
    filter_query_matches_with_size(name_low, dir_low, 0, query)
}

/// Result of `find_live`.
pub struct Found {
    /// Best matches first: (path, is folder, size).
    pub hits: Vec<(String, bool, u64)>,
    /// All matches, also those left out.
    pub total: usize,
    /// false = the time ran out before every folder was read.
    pub complete: bool,
    /// Caches, packages and build folders were not read, because there were results without them.
    pub skipped: bool,
}

/// Folders that only add noise: version control, packages, Windows' own stores.
pub(crate) fn is_noise(name: &str) -> bool {
    [".git", "node_modules", "$recycle.bin", "system volume information", "winsxs"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Big folders of caches, packages and build output. They are read last, so what people look for comes first.
pub(crate) fn is_bulk(name: &str) -> bool {
    const BULK: [&str; 14] = [
        "appdata", "target", "build", "dist", "venv", "site-packages", ".cargo", ".rustup", ".gradle", ".npm", ".cache", ".nuget", "windowsapps",
        "__pycache__",
    ];
    BULK.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Where a search of the whole PC looks: every fixed drive without Windows and the program folders.
pub fn pc_roots() -> Vec<PathBuf> {
    const SKIP: [&str; 6] = ["windows", "program files", "program files (x86)", "programdata", "recovery", "msocache"];
    let mut out = Vec::new();
    for d in fixed_drive_letters() {
        let Ok(rd) = std::fs::read_dir(format!("{d}:\\")) else { continue };
        out.extend(rd.flatten().map(|e| e.path()).filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            p.is_dir() && !is_noise(&n) && !SKIP.contains(&n.as_str())
        }));
    }
    out
}

/// Search names on disk right now, without an index or a window, on several threads for at most `budget`.
/// `skip_bulk`: read caches and build folders only when nothing else was found.
pub fn find_live(roots: Vec<PathBuf>, query: &str, limit: usize, budget: std::time::Duration, skip_bulk: bool) -> Found {
    let tokens = split_query_tokens(&query.trim().to_ascii_lowercase());
    let needle = tokens.iter().find(|t| !t.starts_with(['-', '!']) && !t.contains([':', '*'])).map(|t| t.trim_matches('"').to_string()).unwrap_or_default();
    let slow = |t: &str| ["size:", "modified:", "date:"].iter().any(|p| t.trim_start_matches(['-', '!']).starts_with(p));
    let end = Instant::now() + budget;
    // folders still to read, big ones for the end, and how many threads are reading one
    let todo = Mutex::new((roots, Vec::<PathBuf>::new(), 0usize));
    let hits = Mutex::new((Vec::<(u8, usize, String, bool, u64)>::new(), 0usize));
    let late = std::sync::atomic::AtomicBool::new(false);
    let work = || loop {
        if Instant::now() > end {
            late.store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        let next = {
            let mut t = todo.lock().unwrap_or_else(|e| e.into_inner());
            // the big ones only once nothing else is left or being read
            let d = t.0.pop().or_else(|| {
                if t.2 > 0 || (skip_bulk && hits.lock().is_ok_and(|h| h.1 > 0)) { None } else { t.1.pop() }
            });
            match d {
                Some(d) => {
                    t.2 += 1;
                    Some(d)
                }
                None if t.2 == 0 => return,
                None => None,
            }
        };
        let Some(dir) = next else {
            std::thread::sleep(std::time::Duration::from_millis(1));
            continue;
        };
        let (mut folders, mut bulk, mut found) = (Vec::new(), Vec::new(), Vec::new());
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let shown = dir.to_string_lossy();
            for e in rd.flatten() {
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if ft.is_dir() && is_noise(&name) {
                    continue;
                }
                // Windows delivers the size together with the name
                let size = if ft.is_dir() { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
                let hit = |lazy: bool| tokens.iter().filter(|t| slow(t) == lazy).all(|t| match_token_core(&name, &shown, ft.is_dir(), size, t, lazy));
                if hit(false) && hit(true) {
                    found.push((name_relevance(&name.to_ascii_lowercase(), &needle), name.len(), e.path().to_string_lossy().into_owned(), ft.is_dir(), size));
                }
                if ft.is_dir() {
                    if is_bulk(&name) { &mut bulk } else { &mut folders }.push(e.path());
                }
            }
        }
        {
            let mut t = todo.lock().unwrap_or_else(|e| e.into_inner());
            t.0.extend(folders);
            t.1.extend(bulk);
            t.2 -= 1;
        }
        if !found.is_empty() {
            let mut h = hits.lock().unwrap_or_else(|e| e.into_inner());
            h.1 += found.len();
            h.0.extend(found);
            // keep only what can still be shown
            if h.0.len() > 20_000 {
                h.0.sort();
                h.0.truncate(limit);
            }
        }
    };
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(work);
        }
    });
    let (mut v, total) = hits.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort();
    v.truncate(limit);
    Found { hits: v.into_iter().map(|(_, _, p, d, n)| (p, d, n)).collect(), total, complete: !late.into_inner(), skipped: todo.into_inner().is_ok_and(|t| !t.1.is_empty()) }
}

/// Result rank for a file name against the main query word (lower is better): exact, prefix,
/// word start, substring, other. Both arguments must already be lowercase.
pub fn name_relevance(name_low: &str, needle_low: &str) -> u8 {
    if needle_low.is_empty() {
        return 1;
    }
    if name_low == needle_low {
        return 0;
    }
    if name_low.starts_with(needle_low) {
        return 1;
    }
    match name_low.find(needle_low) {
        Some(pos) => {
            let word_start = name_low[..pos].chars().last().map_or(true, |c| !c.is_alphanumeric());
            if word_start { 2 } else { 3 }
        }
        None => 4,
    }
}

/// Rows shown in the result list; matches beyond it are counted in the footer.
pub const SHOW_LIMIT: usize = 1500;

pub(crate) fn fixed_drive_letters() -> Vec<char> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) != 0 {
            let letter = (b'A' + i as u8) as char;
            let root = to_wide_z(&format!("{letter}:\\"));
            // DRIVE_FIXED = 3
            if unsafe { GetDriveTypeW(pcw(&root)) } == 3 {
                out.push(letter);
            }
        }
    }
    if out.is_empty() {
        out.push('C');
    }
    out
}

/// Bring the index up to date in the background and send it to the window; the last known one is shown at once.
/// `only`: folders outside the index, read just for this window. `again`: read everything anew.
fn spawn_indexer(only: Option<Vec<PathBuf>>, again: bool, shared: Arc<Mutex<SharedIndex>>, hwnd_raw: usize) {
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let show = |index: Arc<Index>, done: bool, note: &'static str| {
            if let Ok(mut g) = shared.lock() {
                *g = SharedIndex { index, done, elapsed_ms: t0.elapsed().as_millis() as u64, note };
            }
            // SAFETY: posting to a window that may be gone only fails.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_INDEX_UPDATE, WPARAM(0), LPARAM(0)) };
        };
        if let Some(roots) = only {
            let roots: Vec<String> = roots.iter().map(|r| r.to_string_lossy().trim_end_matches('\\').to_string()).collect();
            show(Arc::new(Index::build(&roots, false)), true, "this folder read");
            return;
        }
        if again {
            if let Some(f) = pcindex::file() {
                let _ = std::fs::remove_file(f);
            }
        } else if let Some(old) = pcindex::file().and_then(|f| Index::load(&f)) {
            show(Arc::new(old), false, "");
        }
        if let Some(new) = pcindex::current(true, false) {
            show(Arc::new(new), true, if again { "all drives read" } else { "up to date" });
        }
    });
}

fn default_roots() -> Vec<PathBuf> {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath,
        KF_FLAG_DEFAULT,
    };
    let mut r: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        // not twice, and not inside one that is there already
        if p.is_dir() && !r.iter().any(|x| p.starts_with(x)) {
            r.retain(|x| !x.starts_with(&p));
            r.push(p);
        }
    };
    // where Windows really keeps them: OneDrive moves Desktop, Documents and Pictures
    for id in [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Videos, FOLDERID_Music] {
        // SAFETY: the returned string is freed with CoTaskMemFree.
        unsafe {
            if let Ok(p) = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) {
                add(PathBuf::from(p.to_string().unwrap_or_default()));
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"] {
            add(home.join(sub));
        }
    }
    if r.is_empty() {
        r.push(PathBuf::from(r"C:\Users"));
    }
    r
}

impl AppState {
    fn start_index(&mut self, again: bool) {
        self.looked = Instant::now();
        let only = self.custom.then(|| self.roots.clone());
        spawn_indexer(only, again, Arc::clone(&self.shared), self.hwnd.0 as usize);
    }

    fn active_filter_count(&self) -> usize {
        let mut n = 0;
        if self.cat != CatFilter::All { n += 1; }
        if self.date_filter != DateFilter::Any { n += 1; }
        if self.size_filter != SizeFilter::Any { n += 1; }
        if self.tag_filter.is_some() { n += 1; }
        if self.search_content { n += 1; }
        if self.only_hidden { n += 1; }
        n
    }

    fn effective_query(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let q = self.query.trim();
        if !q.is_empty() {
            if self.search_content && !q.to_ascii_lowercase().contains("content:") {
                parts.push(format!("content:\"{}\"", q.replace('"', "")));
            } else {
                parts.push(q.to_string());
            }
        }
        if let Some(dt) = self.date_filter.token() {
            parts.push(dt.to_string());
        }
        if let Some(sz) = self.size_filter.token() {
            parts.push(sz.to_string());
        }
        if let Some(ref tag) = self.tag_filter {
            parts.push(format!("tag:\"{}\"", tag.replace('"', "")));
        }
        if self.only_hidden {
            parts.push("hidden:only".to_string());
        }
        parts.join(" ")
    }

    fn refilter(&mut self) {
        if let Ok(g) = self.shared.lock() {
            self.index = Arc::clone(&g.index);
            self.index_done = g.done;
            self.index_ms = g.elapsed_ms;
            self.index_note = g.note;
        }
        self.total_indexed = self.index.len();
        let mut under = Vec::new();
        if !self.scope_drive {
            under = self.roots.iter().filter_map(|r| self.index.dir_of(r)).collect();
            if under.is_empty() && !self.index.is_empty() {
                under.push(pcindex::NONE); // nothing of it is indexed yet
            }
        }
        let sort = match self.sort_col {
            SortCol::None => Sort::Best,
            SortCol::Name => Sort::Name(self.sort_asc),
            SortCol::Path => Sort::Path(self.sort_asc),
            SortCol::Size => Sort::Size(self.sort_asc),
        };
        let cat = self.cat;
        let eff_q = self.effective_query();
        let until = Instant::now() + std::time::Duration::from_millis(if self.search_content { 2500 } else { 1500 });
        let found = self.index.find(&eff_q, &|n, d| cat.matches(n, d), &under, sort, SHOW_LIMIT, until);
        // Best ones first, then cut; report how many were left out.
        self.hidden_hits = found.total - found.items.len();
        self.matched = found.items;
        if self.selected >= self.matched.len() {
            self.selected = 0;
        }
    }

    fn selected_path(&self) -> Option<PathBuf> {
        self.matched.get(self.selected).map(|&it| self.index.path(it))
    }

    fn show_row_menu(&self) {
        let Some(p) = self.selected_path() else { return };
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let m_open = to_wide_z("Open");
            let m_rev = to_wide_z("Open containing folder");
            let m_cp = to_wide_z("Copy full path\tCtrl+Shift+C");
            let m_cn = to_wide_z("Copy file name");
            let m_prop = to_wide_z("Properties");
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 1, pcw(&m_open));
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 2, pcw(&m_rev));
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 3, pcw(&m_cp));
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 4, pcw(&m_cn));
            let _ = crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(menu, MF_STRING, 5, pcw(&m_prop));
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            match cmd.0 {
                1 => self.open_selected(false),
                2 => self.open_selected(true),
                3 => copy_to_clipboard(self.hwnd, &p.to_string_lossy()),
                4 => {
                    if let Some(n) = p.file_name() {
                        copy_to_clipboard(self.hwnd, &n.to_string_lossy());
                    }
                }
                5 => {
                    let verb = to_wide_z("properties");
                    let pw = to_wide_z(&p.to_string_lossy());
                    let _ = ShellExecuteW(None, pcw(&verb), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
                _ => {}
            }
        }
    }

    fn open_selected(&self, reveal: bool) {
        let Some(p) = self.selected_path() else { return };
        if reveal {
            let dir = p.parent().unwrap_or(&p);
            let files_exe = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
            if files_exe.is_file() {
                let _ = std::process::Command::new(files_exe).arg(dir).spawn();
                return;
            }
        } else if p.is_file() && crate::files::openwith::activate_file(self.hwnd, &p) {
            return;
        }
        let pw = to_wide_z(&p.to_string_lossy());
        let _ = unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.86) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(238, 238, 244, 0.98) };
        let sel_bg = if dark { rgba(255, 255, 255, 0.11) } else { rgba(0, 0, 0, 0.07) };
        let edit_bg = if dark { crate::aether_settings::canvas::tint(true, 0.09) } else { rgba(255, 255, 255, 1.0) };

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
        c.text("All PC", &f_btn, d_r, if self.scope_drive { rgba(255, 255, 255, 1.0) } else { text });
        hits.push((d_r, Hit::ScopeDrive));

        let re_r = Rect { left: self.w - 98.0, top: 12.0, right: self.w - pad, bottom: 46.0 };
        let ri = hits.len();
        c.fill(re_r, 6.0, if self.hover == Some(ri) { btn_hov } else { btn_bg });
        c.stroke(re_r, 6.0, border, 1.0);
        c.text("Re-index", &f_btn, re_r, text);
        hits.push((re_r, Hit::Reindex));

        // Primary category filter pills + collapsible Advanced Filters toggle
        let mut px_cat = pad;
        for cat in CatFilter::PRIMARY {
            let pw_cat = match cat {
                CatFilter::All => 46.0,
                CatFilter::Folders => 68.0,
                CatFilter::Apps => 54.0,
                CatFilter::Docs => 54.0,
                _ => 60.0,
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

        let active_n = self.active_filter_count();
        let adv_lbl = if active_n > 0 {
            format!("{} ({active_n})", crate::lang::tr("Filters"))
        } else {
            crate::lang::tr("Filters").into_owned()
        };
        let adv_w = if active_n > 0 { 92.0 } else { 74.0 };
        let adv_r = Rect { left: px_cat + 4.0, top: 54.0, right: px_cat + 4.0 + adv_w, bottom: 78.0 };
        let ai = hits.len();
        let adv_on = self.adv_open || active_n > 0;
        c.fill(adv_r, 12.0, if self.adv_open { self.accent } else if self.hover == Some(ai) { btn_hov } else { btn_bg });
        if !self.adv_open {
            c.stroke(adv_r, 12.0, if adv_on { self.accent } else { border }, 1.0);
        }
        c.text(crate::lang::keep(&adv_lbl), &f_btn, adv_r, if self.adv_open { rgba(255, 255, 255, 1.0) } else if adv_on { text } else { sub });
        hits.push((adv_r, Hit::ToggleAdv));
        px_cat = adv_r.right + 6.0;

        if active_n > 0 {
            let clr_r = Rect { left: px_cat, top: 54.0, right: px_cat + 96.0, bottom: 78.0 };
            let cli = hits.len();
            c.fill(clr_r, 12.0, if self.hover == Some(cli) { btn_hov } else { btn_bg });
            c.stroke(clr_r, 12.0, border, 1.0);
            c.text("Clear filters", &f_btn, clr_r, sub);
            hits.push((clr_r, Hit::ClearFilters));
        }

        // Collapsible Advanced Search filter panel
        let list_top = if self.adv_open {
            let panel = Rect { left: pad, top: 84.0, right: self.w - pad, bottom: 184.0 };
            c.fill(panel, 8.0, card);
            c.stroke(panel, 8.0, border, 1.0);

            // Row 1: Extra Types
            let mut rx = panel.left + 10.0;
            let ry1 = panel.top + 8.0;
            c.text("Type:", &f_sub, Rect { left: rx, top: ry1 + 3.0, right: rx + 44.0, bottom: ry1 + 21.0 }, sub);
            rx += 46.0;
            for cat in CatFilter::EXTRA {
                let w_p = 70.0;
                let r = Rect { left: rx, top: ry1, right: rx + w_p, bottom: ry1 + 22.0 };
                let hi = hits.len();
                let on = self.cat == cat;
                c.fill(r, 11.0, if on { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !on { c.stroke(r, 11.0, border, 1.0); }
                c.text(cat.label(), &f_sub, r, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((r, Hit::Cat(cat)));
                rx += w_p + 5.0;
            }

            // Row 2: Date & Size
            let mut rx = panel.left + 10.0;
            let ry2 = panel.top + 38.0;
            c.text("Date:", &f_sub, Rect { left: rx, top: ry2 + 3.0, right: rx + 44.0, bottom: ry2 + 21.0 }, sub);
            rx += 46.0;
            for df in DateFilter::ALL {
                let w_p = if df == DateFilter::Today { 54.0 } else { 78.0 };
                let r = Rect { left: rx, top: ry2, right: rx + w_p, bottom: ry2 + 22.0 };
                let hi = hits.len();
                let on = self.date_filter == df;
                c.fill(r, 11.0, if on { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !on { c.stroke(r, 11.0, border, 1.0); }
                c.text(df.label(), &f_sub, r, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((r, Hit::Date(df)));
                rx += w_p + 5.0;
            }

            // Row 3: Size + Tag + Inside files + Hidden files
            let mut rx = panel.left + 10.0;
            let ry3 = panel.top + 68.0;
            c.text("Size:", &f_sub, Rect { left: rx, top: ry3 + 3.0, right: rx + 44.0, bottom: ry3 + 21.0 }, sub);
            rx += 46.0;
            for sf in SizeFilter::ALL {
                let w_p = if sf == SizeFilter::Any { 64.0 } else { 62.0 };
                let r = Rect { left: rx, top: ry3, right: rx + w_p, bottom: ry3 + 22.0 };
                let hi = hits.len();
                let on = self.size_filter == sf;
                c.fill(r, 11.0, if on { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !on { c.stroke(r, 11.0, border, 1.0); }
                c.text(sf.label(), &f_sub, r, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((r, Hit::Size(sf)));
                rx += w_p + 5.0;
            }
            rx += 6.0;
            let tag_lbl = match &self.tag_filter {
                Some(t) => format!("{}: {t}", crate::lang::tr("Tag")),
                None => format!("{}: {}", crate::lang::tr("Tag"), crate::lang::tr("Any")),
            };
            let tr = Rect { left: rx, top: ry3, right: (rx + 108.0).min(panel.right - 10.0), bottom: ry3 + 22.0 };
            if tr.right > tr.left + 40.0 {
                let ti = hits.len();
                let on = self.tag_filter.is_some();
                c.fill(tr, 11.0, if on { self.accent } else if self.hover == Some(ti) { btn_hov } else { btn_bg });
                if !on { c.stroke(tr, 11.0, border, 1.0); }
                c.text(crate::lang::keep(&tag_lbl), &f_sub, tr, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((tr, Hit::TagCycle));
                rx = tr.right + 5.0;
            }
            let cr = Rect { left: rx, top: ry3, right: (rx + 90.0).min(panel.right - 10.0), bottom: ry3 + 22.0 };
            if cr.right > cr.left + 40.0 {
                let ci = hits.len();
                c.fill(cr, 11.0, if self.search_content { self.accent } else if self.hover == Some(ci) { btn_hov } else { btn_bg });
                if !self.search_content { c.stroke(cr, 11.0, border, 1.0); }
                c.text("Inside files", &f_sub, cr, if self.search_content { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((cr, Hit::ToggleContent));
                rx = cr.right + 5.0;
            }
            let hr = Rect { left: rx, top: ry3, right: (rx + 84.0).min(panel.right - 10.0), bottom: ry3 + 22.0 };
            if hr.right > hr.left + 40.0 {
                let hi = hits.len();
                c.fill(hr, 11.0, if self.only_hidden { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !self.only_hidden { c.stroke(hr, 11.0, border, 1.0); }
                c.text("Hidden only", &f_sub, hr, if self.only_hidden { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((hr, Hit::ToggleHidden));
            }
            192.0
        } else {
            86.0
        };

        // Results table
        let list_r = Rect { left: pad, top: list_top, right: self.w - pad, bottom: self.h - 32.0 };
        c.fill(list_r, 8.0, card);
        c.stroke(list_r, 8.0, border, 1.0);

        // Sortable Column headers
        let col_arrow = |col: SortCol| -> &'static str {
            if self.sort_col == col { if self.sort_asc { " \u{25B4}" } else { " \u{25BE}" } } else { "" }
        };
        let hdr_name = Rect { left: list_r.left + 32.0, top: list_r.top + 3.0, right: list_r.left + 266.0, bottom: list_r.top + 25.0 };
        let hdr_path = Rect { left: list_r.left + 276.0, top: list_r.top + 3.0, right: list_r.right - 150.0, bottom: list_r.top + 25.0 };
        let hdr_size = Rect { left: list_r.right - 140.0, top: list_r.top + 3.0, right: list_r.right - 64.0, bottom: list_r.top + 25.0 };
        c.text(&format!("{}{}", crate::lang::tr("Name"), col_arrow(SortCol::Name)), &f_sub, hdr_name, if self.sort_col == SortCol::Name { text } else { sub });
        c.text(&format!("{}{}", crate::lang::tr("Path"), col_arrow(SortCol::Path)), &f_sub, hdr_path, if self.sort_col == SortCol::Path { text } else { sub });
        c.text(&format!("{}{}", crate::lang::tr("Size"), col_arrow(SortCol::Size)), &f_sub, hdr_size, if self.sort_col == SortCol::Size { text } else { sub });
        hits.push((hdr_name, Hit::Sort(SortCol::Name)));
        hits.push((hdr_path, Hit::Sort(SortCol::Path)));
        hits.push((hdr_size, Hit::Sort(SortCol::Size)));
        c.line(list_r.left, list_r.top + 26.0, list_r.right, list_r.top + 26.0, border, 1.0);

        let body_r = Rect { left: list_r.left, top: list_r.top + 27.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(body_r));

        let f_badge = Font::new("Segoe UI Variable Text", 9.5, 700, true, self.scale);
        {
            let mut y = body_r.top + 4.0 - c.glide(1, self.scroll);
            for (mi, &it) in self.matched.iter().enumerate() {
                let rr = Rect { left: body_r.left + 6.0, top: y, right: body_r.right - 6.0, bottom: y + 28.0 };
                if rr.bottom >= body_r.top && rr.top <= body_r.bottom {
                    {
                        let is_dir = it.file == pcindex::NONE;
                        let name_s = self.index.name(it);
                        let sz = self.index.size(it);
                        let dir_str = self.index.folder(it);
                        let idx = hits.len();
                        if mi == self.selected {
                            c.fill(rr, 4.0, sel_bg);
                            c.fill(Rect { left: rr.left + 2.0, top: rr.top + 5.0, right: rr.left + 5.0, bottom: rr.bottom - 5.0 }, 1.5, self.accent);
                        } else if self.hover == Some(idx) {
                            c.fill(rr, 4.0, btn_bg);
                        }
                        // Color-coded type badge for instant visual scanning
                        let (badge_col, badge_txt) = if is_dir {
                            (rgba(232, 178, 56, 0.24), "D")
                        } else if has_ext(crate::lang::keep(name_s), &["exe", "msi", "lnk"]) {
                            (rgba(74, 158, 255, 0.24), "A")
                        } else if has_ext(crate::lang::keep(name_s), &["png", "jpg", "jpeg", "webp", "mp3", "mp4", "mkv"]) {
                            (rgba(232, 102, 168, 0.24), "M")
                        } else if has_ext(crate::lang::keep(name_s), &["rs", "py", "ts", "js", "json", "toml", "md", "pdf", "docx", "txt"]) {
                            (rgba(62, 198, 134, 0.24), "F")
                        } else {
                            (rgba(160, 164, 176, 0.18), "·")
                        };
                        let br = Rect { left: rr.left + 9.0, top: rr.top + 5.0, right: rr.left + 27.0, bottom: rr.bottom - 5.0 };
                        c.fill(br, 4.0, badge_col);
                        c.text(badge_txt, &f_badge, br, text);

                        c.text(crate::lang::keep(name_s), &f_body, Rect { left: rr.left + 33.0, top: rr.top + 4.0, right: rr.left + 268.0, bottom: rr.bottom - 2.0 }, text);
                        c.text(crate::lang::keep(&dir_str), &f_sub, Rect { left: rr.left + 274.0, top: rr.top + 6.0, right: rr.right - 146.0, bottom: rr.bottom - 2.0 }, sub);
                        if !is_dir {
                            c.text(&fmt_bytes(sz), &f_sub, Rect { left: rr.right - 140.0, top: rr.top + 6.0, right: rr.right - 64.0, bottom: rr.bottom - 2.0 }, sub);
                        }
                        let rv = Rect { left: rr.right - 56.0, top: rr.top + 3.0, right: rr.right - 6.0, bottom: rr.bottom - 3.0 };
                        c.fill(rv, 4.0, btn_bg);
                        c.text("Show", &f_btn, rv, sub);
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
            let shown = if self.hidden_hits > 0 {
                format!("Top {} of {} matches", self.matched.len(), self.matched.len() + self.hidden_hits)
            } else {
                format!("{} matches", self.matched.len())
            };
            format!("{}  |  {} files and folders, {} in {} ms", shown, self.total_indexed, self.index_note, self.index_ms)
        } else if self.index.is_empty() {
            "Reading all drives for the first time. This takes a moment, only once\u{2026}".into()
        } else {
            format!("{} matches  |  looking for changes\u{2026}", self.matched.len() + self.hidden_hits)
        };
        c.text(&st_txt, &f_sub, Rect { left: pad, top: self.h - 24.0, right: self.w - pad, bottom: self.h - 6.0 }, sub);

        self.hits = hits;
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
    if msg == WM_GETMINMAXINFO {
        crate::app_frame::keep_min_size(h, lp, 600.0, 400.0);
        return LRESULT(0);
    }
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                st.accent = accent_color();
                if !st.edit_brush.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(st.edit_brush.0));
                }
                st.edit_brush = CreateSolidBrush(if st.dark { COLORREF(0x0024_2020) } else { COLORREF(0x00FF_FFFF) });
                if !st.edit.0.is_null() {
                    let th = to_wide_z(if st.dark { "DarkMode_Explorer" } else { "Explorer" });
                    let _ = SetWindowTheme(st.edit, pcw(&th), PCWSTR::null());
                    let _ = InvalidateRect(Some(st.edit), None, true);
                }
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
                Canvas::release_cached_and_trim();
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
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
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
        WM_ACTIVATE if wp.0 & 0xFFFF != 0 => {
            // Back from another app: files may have changed.
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.index_done && !st.custom && st.looked.elapsed().as_secs() >= 5 {
                        st.start_index(false);
                    }
                }
            });
        }
        WM_INDEX_UPDATE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.refilter();
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    rc.left,
                    rc.top,
                    (rc.right - rc.left).max(480),
                    (rc.bottom - rc.top).max(360),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = scale;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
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
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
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
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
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
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Row(i) => st.selected = i,
                            Hit::Reveal(i) => {
                                st.selected = i;
                                st.open_selected(true);
                            }
                            Hit::Cat(cat) => {
                                st.cat = if st.cat == cat { CatFilter::All } else { cat };
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::ToggleAdv => {
                                st.adv_open = !st.adv_open;
                            }
                            Hit::ClearFilters => {
                                st.cat = CatFilter::All;
                                st.date_filter = DateFilter::Any;
                                st.size_filter = SizeFilter::Any;
                                st.tag_filter = None;
                                st.search_content = false;
                                st.only_hidden = false;
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::Date(df) => {
                                st.date_filter = df;
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::Size(sf) => {
                                st.size_filter = sf;
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::TagCycle => {
                                let tags = crate::files::tags::list_tags();
                                if tags.is_empty() {
                                    st.tag_filter = None;
                                } else {
                                    st.tag_filter = match &st.tag_filter {
                                        None => Some(tags[0].name.clone()),
                                        Some(cur) => {
                                            let idx = tags.iter().position(|t| t.name == *cur);
                                            idx.and_then(|i| tags.get(i + 1)).map(|t| t.name.clone())
                                        }
                                    };
                                }
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::ToggleContent => {
                                st.search_content = !st.search_content;
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::ToggleHidden => {
                                st.only_hidden = !st.only_hidden;
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::Sort(col) => {
                                if st.sort_col == col {
                                    st.sort_asc = !st.sort_asc;
                                } else {
                                    st.sort_col = col;
                                    st.sort_asc = col != SortCol::Size;
                                }
                                st.refilter();
                            }
                            Hit::ScopeUser | Hit::ScopeDrive | Hit::Reindex => {
                                if st.hits[idx].1 == Hit::ScopeUser {
                                    st.scope_drive = false;
                                } else if st.hits[idx].1 == Hit::ScopeDrive {
                                    st.scope_drive = true;
                                }
                                let again = st.hits[idx].1 == Hit::Reindex;
                                if again {
                                    st.start_index(true);
                                }
                                st.refilter();
                                st.scroll = 0.0;
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        if let Hit::Row(i) = st.hits[idx].1 {
                            st.selected = i;
                            st.open_selected(false);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut pt = POINT { x: px as i32, y: py as i32 };
            let _ = ClientToScreen(h, &mut pt);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        if let Hit::Row(i) | Hit::Reveal(i) = st.hits[idx].1 {
                            st.selected = i;
                            let _ = InvalidateRect(Some(h), None, false);
                            st.show_row_menu();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            if ctrl && shift && vk == b'C' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.borrow().as_ref() {
                        if let Some(p) = st.selected_path() {
                            copy_to_clipboard(h, &p.to_string_lossy());
                        }
                    }
                });
                return LRESULT(0);
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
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
    let title_w = to_wide_z(&crate::lang::tr("Fast File Search"));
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
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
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
        let cue = to_wide_z(&crate::lang::tr("Search files, for example *.rs or ext:pdf size:>5mb"));
        let th = to_wide_z(if dark { "DarkMode_Explorer" } else { "Explorer" });
        unsafe {
            let _ = SetWindowTheme(edit, pcw(&th), PCWSTR::null());
            let _ = SendMessageW(edit, WM_SETFONT, Some(WPARAM(edit_font.0 as usize)), Some(LPARAM(1)));
            let _ = SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
            let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, opaque_edit_proc as *const () as isize);
            SetWindowLongPtrW(edit, GWLP_USERDATA, old);
        }
    }

    let mut custom_roots = Vec::new();
    let mut init_query = String::new();
    let mut scope_pc = false;
    for a in std::env::args().skip(1) {
        if let Some(r) = a.strip_prefix("--root=") {
            custom_roots.push(PathBuf::from(r));
        } else if let Some(q) = a.strip_prefix("--query=") {
            init_query = q.to_string();
        } else if a == "--pc" {
            scope_pc = true;
        }
    }
    // Folders the index leaves out (caches, Windows itself, other drives) are read just for this window.
    let known = pcindex::file().and_then(|f| Index::load(&f));
    let custom = custom_roots.iter().any(|r| known.as_ref().is_none_or(|i| i.dir_of(r).is_none_or(|d| i.is_closed(d))));
    drop(known);
    let roots = if custom_roots.is_empty() { default_roots() } else { custom_roots };
    let shared = Arc::new(Mutex::new(SharedIndex::default()));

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
            scope_drive: scope_pc,
            cat: CatFilter::All,
            date_filter: DateFilter::Any,
            size_filter: SizeFilter::Any,
            tag_filter: None,
            search_content: false,
            only_hidden: false,
            adv_open: false,
            sort_col: SortCol::None,
            sort_asc: true,
            shared,
            index: Arc::default(),
            matched: Vec::new(),
            roots,
            looked: Instant::now(),
            hidden_hits: 0,
            total_indexed: 0,
            index_done: false,
            index_ms: 0,
            index_note: "",
            custom,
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
    STATE.with(|c| {
        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
            st.start_index(false);
        }
    });

    crate::app_frame::follow_title(hwnd, "Fast File Search");
    crate::guide::on(hwnd, "search");
    if !restore_window(hwnd, "SearchWindow") {
        crate::app_frame::show_first(hwnd);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_user_search_operators_work() {
        assert!(filter_query_matches_with_size("main.rs", r"D:\Dev\AetherRS\src", 4096, "ext:rs folder:src"));
        assert!(!filter_query_matches_with_size("main.rs", r"D:\Dev\AetherRS\docs", 4096, "ext:rs folder:src"));
        assert!(filter_query_matches_with_size("video.mp4", r"C:\Users\Me\Videos", 25 * 1024 * 1024, "size:>10mb *.mp4"));
        assert!(!filter_query_matches_with_size("clip.mp4", r"C:\Users\Me\Videos", 5 * 1024 * 1024, "size:>10mb *.mp4"));
        assert!(filter_query_matches_with_size("note.txt", r"C:\Users\Me\Documents", 200 * 1024, "size:<500kb"));
        assert!(!filter_query_matches_with_size("note.txt", r"C:\Users\Me\Documents", 200 * 1024, "size:>notanumber"));
    }
}
