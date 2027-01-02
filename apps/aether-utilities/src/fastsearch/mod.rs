//! AetherRS Fast File Search (`aethersearch.exe`).
//! Searches all indexed files as you type from `aether_index::pcindex`, with Obsidian Standard visuals:
//! category vector icons, hover/selected quick actions, sortable Modified & right-aligned Size columns,
//! query highlighting, two-tone paths, relative dates, and an optional Quick Details / Preview Pane.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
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
    VK_ESCAPE, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::pcindex::{self, Index, Item, Sort};
use crate::wide::{pcw, to_wide_z};
use aether_core::background::Background;
use aether_core::fmt::fmt_bytes;
use aether_index::rules::Rules;
use aether_index::search::CatFilter;
use finder::{Answer, Question};
use icons::{FileKind, UiIcon};
use preview::{fmt_modified_mins, fmt_num, PreviewCache, Today};

mod finder;
mod icons;
mod preview;

const CLASS: &str = "AetherRSSearch";
const ID_QUERY: usize = 301;
const WM_INDEX_UPDATE: u32 = WM_APP + 1;
const WM_FOUND: u32 = WM_APP + 2;
const EM_GETSEL: u32 = 0x00B0;

const ROW_H: f32 = 34.0;
const ROW_STEP: f32 = 35.0;
const PREVIEW_W: f32 = 304.0;
const PREVIEW_MIN_WIN_W: f32 = 760.0;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

const CAT_PRIMARY: [CatFilter; 5] = [CatFilter::All, CatFilter::Folders, CatFilter::Apps, CatFilter::Docs, CatFilter::Media];
const CAT_EXTRA: [CatFilter; 5] = [CatFilter::Pictures, CatFilter::Videos, CatFilter::Audio, CatFilter::Archives, CatFilter::Code];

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SortCol {
    None,
    Name,
    Path,
    Modified,
    Size,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Row(usize),
    OpenRow(usize),
    Reveal(usize),
    CopyPath(usize),
    ClearQuery,
    ScopeUser,
    ScopeDrive,
    Reindex,
    ToggleAdv,
    TogglePreview,
    ClearFilters,
    Cat(CatFilter),
    Date(DateFilter),
    Size(SizeFilter),
    TagCycle,
    ToggleContent,
    ToggleHidden,
    Sort(SortCol),
    PreviewOpen,
    PreviewReveal,
    PreviewCopy,
}

/// The index as the background thread has it so far.
#[derive(Clone, Default)]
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
    preview_open: bool,
    preview_cache: Option<PreviewCache>,
    copied_until: Option<Instant>,
    sort_col: SortCol,
    sort_asc: bool,
    shared: Arc<Mutex<SharedIndex>>,
    /// The list `matched` is from.
    index: Arc<Index>,
    matched: Vec<Item>,
    /// The search that runs now, and its number.
    search: Option<Background>,
    round: u32,
    /// Enter was pressed before the answer came.
    open_when_found: bool,
    /// Folders searched in the "User" scope or given with `--root=`.
    roots: Vec<PathBuf>,
    /// When the disk was last compared with the index.
    looked: Instant,
    /// Matches beyond `SHOW_LIMIT` that are not listed.
    hidden_hits: usize,
    /// The time ran out before every file was looked at.
    late: bool,
    /// Nothing has the words; the names in the list only come close.
    how: Option<String>,
    total_indexed: usize,
    index_done: bool,
    index_ms: u64,
    index_note: &'static str,
    /// `--root=` names folders the index leaves out: only they are read.
    custom: bool,
    selected: usize,
    scroll: f32,
    hover: Option<usize>,
    cap_hot: Option<aether_ui::caption::CaptionButton>,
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

/// Top-bar search box geometry so `WM_SIZE` and `paint_inner` share the exact same coordinates.
fn search_box_rect(w: f32) -> Rect {
    let pad = 14.0;
    let top_off = 36.0;
    // Right controls: segmented pill (118) + gap (10) + Re-index (98) + pad (14) = 240, plus gap (10) = 250.
    Rect { left: pad, top: 12.0 + top_off, right: (w - 252.0).max(pad + 140.0), bottom: 46.0 + top_off }
}

fn edit_child_rect(w: f32, scale: f32) -> (i32, i32, i32, i32) {
    let sb = search_box_rect(w);
    // Reserve 34 DIP on the left for the vector magnifying glass and 30 DIP on the right for the `×` clear icon.
    let x = ((sb.left + 34.0) * scale).round() as i32;
    let y = ((sb.top + 6.0) * scale).round() as i32;
    let ew = (((sb.right - sb.left) - 64.0).max(60.0) * scale).round() as i32;
    let eh = (22.0 * scale).round() as i32;
    (x, y, ew, eh)
}

unsafe extern "system" fn opaque_edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let prev = GetWindowLongPtrW(h, GWLP_USERDATA);
    let orig = std::mem::transmute::<isize, WNDPROC>(prev);
    if msg == WM_PAINT {
        let dark = STATE.with(|c| c.try_borrow().ok().and_then(|b| b.as_ref().map(|s| s.dark)).unwrap_or(true));
        let fill_bg = if dark { 0xFF1A_1C24u32 } else { 0xFFFF_FFFFu32 };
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
    if aether_core::walk::key(GetParent(h).unwrap_or_default(), msg, wp, lp) {
        return LRESULT(0);
    }
    if msg == WM_CHAR && (wp.0 == 13 || wp.0 == 27) {
        return LRESULT(0);
    }
    let r = CallWindowProcW(orig, h, msg, wp, lp);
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

/// Rows shown in the result list; matches beyond it are counted in the footer.
pub const SHOW_LIMIT: usize = 1500;

/// Bring the index up to date in the background and send it to the window; the last known one is shown at once.
fn spawn_indexer(only: Option<Vec<PathBuf>>, again: bool, shared: Arc<Mutex<SharedIndex>>, hwnd_raw: usize) {
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let show = |index: Arc<Index>, done: bool, note: &'static str| {
            if let Ok(mut g) = shared.lock() {
                *g = SharedIndex { index, done, elapsed_ms: t0.elapsed().as_millis() as u64, note };
            }
            let _ = unsafe { PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_INDEX_UPDATE, WPARAM(0), LPARAM(0)) };
        };
        if let Some(roots) = only {
            let roots: Vec<String> = roots.iter().map(|r| r.to_string_lossy().trim_end_matches('\\').to_string()).collect();
            show(Arc::new(Index::build(&roots, &Rules::chosen().within(&roots), false)), true, "this folder read");
            return;
        }
        if again {
            return show(Arc::new(pcindex::rebuild(false)), true, "all drives read");
        }
        if let Some(old) = pcindex::saved() {
            show(Arc::new(old), false, "");
        }
        if let Some(new) = pcindex::current(true, false) {
            show(Arc::new(new), true, "up to date");
        }
    });
}

fn default_roots() -> Vec<PathBuf> {
    use aether_core::folders as f;
    let mut r: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.is_dir() && !r.iter().any(|x| p.starts_with(x)) {
            r.retain(|x| !x.starts_with(&p));
            r.push(p);
        }
    };
    for p in [f::desktop(), f::documents(), f::downloads(), f::pictures(), f::videos(), f::music()].into_iter().flatten() {
        add(p);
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

/// Extract plain highlight terms from the user's query (ignoring `key:value` filter tokens and wildcards).
fn query_terms(q: &str) -> Vec<String> {
    q.split_whitespace()
        .filter(|t| !t.contains(':') && !t.starts_with('-'))
        .map(|t| t.trim_matches(|c| c == '"' || c == '*' || c == '?').to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Find the earliest case-insensitive byte range in `text` matching any query term.
fn find_highlight_span(text: &str, terms: &[String]) -> Option<(usize, usize)> {
    if terms.is_empty() || text.is_empty() {
        return None;
    }
    // Map lowercase chars back to original UTF-8 byte offsets safely.
    let mut low = String::with_capacity(text.len());
    let mut map: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for (bi, ch) in text.char_indices() {
        for lc in ch.to_lowercase() {
            let mut b = [0u8; 4];
            let s = lc.encode_utf8(&mut b);
            for _ in s.as_bytes() {
                map.push(bi);
            }
            low.push_str(s);
        }
    }
    map.push(text.len());
    let mut best: Option<(usize, usize)> = None;
    for t in terms {
        if let Some(pos) = low.find(t.as_str()) {
            let end = pos + t.len();
            if pos < map.len() && end < map.len() {
                let s = map[pos];
                let e = map[end];
                if e > s && text.is_char_boundary(s) && text.is_char_boundary(e) {
                    if best.is_none_or(|(bs, be)| s < bs || (s == bs && e > be)) {
                        best = Some((s, e));
                    }
                }
            }
        }
    }
    best
}

/// Draw `text` with optional accent highlight on matched query substring.
fn draw_highlighted_text(c: &Canvas, text: &str, terms: &[String], f: &Font, f_hi: &Font, r: Rect, base_col: Color, hi_col: Color) {
    let Some((s, e)) = find_highlight_span(text, terms) else {
        c.text(crate::lang::keep(text), f, r, base_col);
        return;
    };
    let mut x = r.left;
    if s > 0 {
        let pre = &text[..s];
        let w = c.text_w(crate::lang::keep(pre), f);
        c.text(crate::lang::keep(pre), f, Rect { left: x, top: r.top, right: r.right, bottom: r.bottom }, base_col);
        x += w;
    }
    if x < r.right {
        let mid = &text[s..e];
        let w = c.text_w(crate::lang::keep(mid), f_hi);
        c.text(crate::lang::keep(mid), f_hi, Rect { left: x, top: r.top, right: r.right, bottom: r.bottom }, hi_col);
        x += w;
    }
    if x < r.right && e < text.len() {
        let post = &text[e..];
        c.text(crate::lang::keep(post), f, Rect { left: x, top: r.top, right: r.right, bottom: r.bottom }, base_col);
    }
}

/// Compact long paths from the left (`…\crates\aether-theme\src`) so the final parent folder stays legible,
/// then draw the dimmed prefix and brighter last folder segment (with optional query highlight).
fn draw_two_tone_path(
    c: &Canvas,
    dir_str: &str,
    terms: &[String],
    f: &Font,
    f_hi: &Font,
    r: Rect,
    dim_col: Color,
    bright_col: Color,
    hi_col: Color,
) {
    if dir_str.is_empty() || r.right <= r.left {
        return;
    }
    let avail = r.right - r.left;
    let display: String = if c.text_w(crate::lang::keep(dir_str), f) <= avail {
        dir_str.to_string()
    } else {
        // Keep trailing path segments prefixed with `…\` so the immediate parent folders stay readable.
        let segs: Vec<&str> = dir_str.split('\\').filter(|s| !s.is_empty()).collect();
        let mut built = String::new();
        for seg in segs.iter().rev() {
            let cand = if built.is_empty() {
                format!("\u{2026}\\{seg}")
            } else {
                format!("\u{2026}\\{seg}\\{built}")
            };
            if c.text_w(crate::lang::keep(&cand), f) <= avail || built.is_empty() {
                built = if built.is_empty() { (*seg).to_string() } else { format!("{seg}\\{built}") };
            } else {
                break;
            }
        }
        format!("\u{2026}\\{built}")
    };

    if let Some(sep) = display.rfind('\\') {
        let pre = &display[..=sep];
        let leaf = &display[sep + 1..];
        let pre_w = c.text_w(crate::lang::keep(pre), f);
        draw_highlighted_text(c, pre, terms, f, f_hi, Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, dim_col, hi_col);
        if r.left + pre_w < r.right && !leaf.is_empty() {
            draw_highlighted_text(
                c,
                leaf,
                terms,
                f,
                f_hi,
                Rect { left: r.left + pre_w, top: r.top, right: r.right, bottom: r.bottom },
                bright_col,
                hi_col,
            );
        }
    } else {
        draw_highlighted_text(c, &display, terms, f, f_hi, r, bright_col, hi_col);
    }
}

/// Draw right-aligned text cleanly inside `r`.
fn draw_right_text(c: &Canvas, s: &str, f: &Font, r: Rect, col: Color) {
    let tw = c.text_w(crate::lang::keep(s), f);
    let left = (r.right - tw).max(r.left);
    c.text(crate::lang::keep(s), f, Rect { left, top: r.top, right: r.right, bottom: r.bottom }, col);
}

impl AppState {
    fn start_index(&mut self, again: bool) {
        self.looked = Instant::now();
        let only = self.custom.then(|| self.roots.clone());
        spawn_indexer(only, again, Arc::clone(&self.shared), self.hwnd.0 as usize);
    }

    fn preview_visible(&self) -> bool {
        self.preview_open && self.w >= PREVIEW_MIN_WIN_W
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

    /// Active sort column shown in header (when query is empty and user hasn't picked a manual sort,
    /// empty-state defaults to Date Modified newest-first).
    fn effective_sort_visual(&self) -> (SortCol, bool) {
        if self.sort_col != SortCol::None {
            (self.sort_col, self.sort_asc)
        } else if self.query.trim().is_empty() {
            (SortCol::Modified, false)
        } else {
            (SortCol::None, false)
        }
    }

    /// Search for what the window asks for now.
    fn refilter(&mut self) {
        let Ok(list) = self.shared.lock().map(|g| g.clone()) else { return };
        self.round = self.round.wrapping_add(1);
        let sort = match self.sort_col {
            SortCol::None => {
                // P1 #1: Useful empty state — newest modified items first instead of shortest names.
                if self.query.trim().is_empty() {
                    Sort::Modified(false)
                } else {
                    Sort::Best
                }
            }
            SortCol::Name => Sort::Name(self.sort_asc),
            SortCol::Path => Sort::Path(self.sort_asc),
            SortCol::Modified => Sort::Modified(self.sort_asc),
            SortCol::Size => Sort::Size(self.sort_asc),
        };
        let question = Question {
            round: self.round,
            list,
            roots: (!self.scope_drive).then(|| self.roots.clone()),
            text: self.effective_query(),
            cat: self.cat,
            sort,
            budget: Duration::from_millis(if self.search_content { 2500 } else { 1500 }),
        };
        self.search = finder::start(self.hwnd, question);
    }

    fn found(&mut self, answer: Answer) {
        if answer.round != self.round {
            return;
        }
        self.search = None;
        self.index = answer.list.index;
        self.index_done = answer.list.done;
        self.index_ms = answer.list.elapsed_ms;
        self.index_note = answer.list.note;
        self.total_indexed = self.index.len();
        self.hidden_hits = answer.hits.total - answer.hits.items.len();
        self.late = !answer.hits.complete;
        self.how = answer.hits.how.note();
        self.matched = answer.hits.items;
        if self.selected >= self.matched.len() {
            self.selected = 0;
        }
        self.sync_preview(Today::now());
        if std::mem::take(&mut self.open_when_found) {
            self.open_selected(false);
        }
    }

    fn path_of(&self, idx: usize) -> Option<PathBuf> {
        self.matched.get(idx).map(|&it| self.index.path(it))
    }

    fn selected_path(&self) -> Option<PathBuf> {
        self.path_of(self.selected)
    }

    fn sync_preview(&mut self, today: Today) {
        if !self.preview_visible() {
            return;
        }
        let Some(&it) = self.matched.get(self.selected) else {
            self.preview_cache = None;
            return;
        };
        let path = self.index.path(it);
        if self.preview_cache.as_ref().is_some_and(|c| c.path == path) {
            return;
        }
        let is_dir = it.file == pcindex::NONE;
        let sz = if is_dir { 0 } else { self.index.size(it) };
        let mins = self.index.modified_minutes(it);
        self.preview_cache = Some(PreviewCache::load(&path, is_dir, sz, mins, today));
    }

    fn copy_path(&mut self, idx: usize) {
        if let Some(p) = self.path_of(idx) {
            aether_core::clipboard::set_text(self.hwnd, &p.to_string_lossy());
            self.copied_until = Some(Instant::now() + Duration::from_millis(1800));
        }
    }

    fn clear_query(&mut self) {
        if !self.query.is_empty() {
            self.query.clear();
            if !self.edit.0.is_null() {
                let empty = to_wide_z("");
                unsafe {
                    let _ = SetWindowTextW(self.edit, pcw(&empty));
                    let _ = SetFocus(Some(self.edit));
                }
            }
            self.scroll = 0.0;
            self.refilter();
        }
    }

    fn list_viewport_h(&self) -> f32 {
        let top_off = 36.0;
        let list_top = if self.adv_open { 194.0 + top_off } else { 88.0 + top_off };
        ((self.h - 32.0) - (list_top + 29.0)).max(ROW_STEP)
    }

    fn ensure_selected_visible(&mut self) {
        let view_h = self.list_viewport_h();
        let row_top = self.selected as f32 * ROW_STEP;
        let row_bot = row_top + ROW_H + 6.0;
        if row_top < self.scroll {
            self.scroll = row_top;
        } else if row_bot > self.scroll + view_h {
            self.scroll = (row_bot - view_h).max(0.0);
        }
        let max_s = (self.matched.len() as f32 * ROW_STEP - view_h + 8.0).max(0.0);
        self.scroll = self.scroll.clamp(0.0, max_s);
    }

    fn show_row_menu(&mut self) {
        let Some(p) = self.selected_path() else { return };
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let m_open = to_wide_z("Open\tEnter");
            let m_rev = to_wide_z("Show in Folder\tCtrl+Enter");
            let m_cp = to_wide_z("Copy full path\tCtrl+C");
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
                3 => self.copy_path(self.selected),
                4 => {
                    if let Some(n) = p.file_name() {
                        aether_core::clipboard::set_text(self.hwnd, &n.to_string_lossy());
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

    fn open_item(&self, idx: usize, reveal: bool) {
        let Some(p) = self.path_of(idx) else { return };
        if reveal {
            let dir = p.parent().unwrap_or(&p);
            let files_exe = aether_core::ini::install_dir().join("aetherfiles.exe");
            if files_exe.is_file() {
                aether_core::proc::run(Some(self.hwnd), &files_exe, &[dir]);
                return;
            }
            let arg = format!("/select,\"{}\"", p.to_string_lossy());
            let exp = to_wide_z("explorer.exe");
            let argw = to_wide_z(&arg);
            let _ = unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&exp), pcw(&argw), PCWSTR::null(), SW_SHOWNORMAL) };
            return;
        } else if p.is_file() && aether_shell_core::files::file_ops::activate_file_smart(self.hwnd, &p) {
            return;
        }
        let pw = to_wide_z(&p.to_string_lossy());
        let _ = unsafe { ShellExecuteW(None, PCWSTR::null(), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    }

    fn open_selected(&self, reveal: bool) {
        self.open_item(self.selected, reveal);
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
        let today = Today::now();
        self.sync_preview(today);

        // Remember which row (or its quick action buttons) was hovered before rebuilding hits.
        let prev_hov_row = self.hover.and_then(|hi| self.hits.get(hi)).and_then(|(_, h)| match *h {
            Hit::Row(i) | Hit::OpenRow(i) | Hit::Reveal(i) | Hit::CopyPath(i) => Some(i),
            _ => None,
        });

        c.set_mica(true);
        c.backdrop(self.dark);
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(242, 244, 250, 1.0) } else { rgba(22, 24, 30, 1.0) };
        let sub = if dark { rgba(154, 160, 176, 1.0) } else { rgba(96, 102, 116, 1.0) };
        let sub_dim = if dark { rgba(114, 120, 138, 0.92) } else { rgba(126, 132, 148, 0.92) };
        let sub_hi = if dark { rgba(196, 204, 222, 1.0) } else { rgba(54, 60, 76, 1.0) };
        let hi_col = if dark { rgba(112, 176, 255, 1.0) } else { self.accent };
        let card = if dark { rgba(255, 255, 255, 0.042) } else { rgba(255, 255, 255, 0.88) };
        let border = if dark { rgba(255, 255, 255, 0.085) } else { rgba(0, 0, 0, 0.09) };
        let row_div = if dark { rgba(255, 255, 255, 0.05) } else { rgba(0, 0, 0, 0.055) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.065) } else { rgba(255, 255, 255, 0.92) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.13) } else { rgba(236, 238, 246, 0.98) };
        let sel_bg = if dark { rgba(96, 132, 220, 0.14) } else { rgba(48, 106, 224, 0.10) };
        let row_hov_bg = if dark { rgba(255, 255, 255, 0.055) } else { rgba(0, 0, 0, 0.04) };
        let edit_bg = if dark { rgba(26, 28, 36, 0.96) } else { rgba(255, 255, 255, 1.0) };

        let f_body = Font::new("Segoe UI Variable Text", 12.5, 500, false, self.scale);
        let f_body_hi = Font::new("Segoe UI Variable Text", 12.5, 600, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_sub_hi = Font::new("Segoe UI Variable Text", 11.5, 600, false, self.scale);
        let f_hdr = Font::new("Segoe UI Variable Text", 11.0, 500, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 11.5, 600, true, self.scale);
        let f_btn_l = Font::new("Segoe UI Variable Text", 11.5, 500, false, self.scale);
        let f_foot = Font::new("Segoe UI Variable Text", 10.5, 400, false, self.scale);

        let pad = 14.0;
        crate::chrome::draw_titlebar(
            c,
            self.hwnd,
            self.w,
            self.scale,
            dark,
            self.accent,
            Some("\u{E721}"),
            "Fast File Search",
            self.cap_hot,
        );

        let top_off = 36.0f32;

        // P0 #4: Search input box with left magnifying glass icon + right clear `×` button
        let sbox = search_box_rect(self.w);
        c.fill(sbox, 8.0, edit_bg);
        c.stroke(sbox, 8.0, if dark { rgba(98, 152, 245, 0.55) } else { self.accent }, 1.2);
        icons::draw_ui_icon(
            c,
            UiIcon::Search,
            Rect { left: sbox.left + 10.0, top: sbox.top + 9.0, right: sbox.left + 26.0, bottom: sbox.top + 25.0 },
            sub,
        );
        if !self.query.is_empty() {
            let clr_r = Rect { left: sbox.right - 28.0, top: sbox.top + 5.0, right: sbox.right - 4.0, bottom: sbox.bottom - 5.0 };
            let ci = hits.len();
            if self.hover == Some(ci) {
                c.fill(clr_r, 6.0, btn_hov);
            }
            icons::draw_ui_icon(
                c,
                UiIcon::Clear,
                Rect { left: clr_r.left + 6.0, top: clr_r.top + 6.0, right: clr_r.right - 6.0, bottom: clr_r.bottom - 6.0 },
                if self.hover == Some(ci) { text } else { sub },
            );
            hits.push((clr_r, Hit::ClearQuery));
        }

        // P0 #4: Unified segmented pill for `User | All PC`
        let seg_r = Rect { left: sbox.right + 10.0, top: sbox.top, right: sbox.right + 128.0, bottom: sbox.bottom };
        c.fill(seg_r, 8.0, if dark { rgba(255, 255, 255, 0.045) } else { rgba(0, 0, 0, 0.05) });
        c.stroke(seg_r, 8.0, border, 1.0);
        let seg_mid = seg_r.left + (seg_r.right - seg_r.left) * 0.48;
        let u_r = Rect { left: seg_r.left + 2.0, top: seg_r.top + 2.0, right: seg_mid, bottom: seg_r.bottom - 2.0 };
        let d_r = Rect { left: seg_mid, top: seg_r.top + 2.0, right: seg_r.right - 2.0, bottom: seg_r.bottom - 2.0 };
        let seg_active_bg = if dark { rgba(255, 255, 255, 0.12) } else { rgba(255, 255, 255, 0.98) };

        let ui = hits.len();
        if !self.scope_drive {
            c.fill(u_r, 6.0, seg_active_bg);
            c.stroke(u_r, 6.0, border, 0.8);
        } else if self.hover == Some(ui) {
            c.fill(u_r, 6.0, btn_hov);
        }
        c.text("User", &f_btn, u_r, if !self.scope_drive { text } else { sub });
        hits.push((u_r, Hit::ScopeUser));

        let di = hits.len();
        if self.scope_drive {
            c.fill(d_r, 6.0, seg_active_bg);
            c.stroke(d_r, 6.0, border, 0.8);
        } else if self.hover == Some(di) {
            c.fill(d_r, 6.0, btn_hov);
        }
        c.text("All PC", &f_btn, d_r, if self.scope_drive { text } else { sub });
        hits.push((d_r, Hit::ScopeDrive));

        // P0 #4: Separate `Re-index` button with refresh vector icon
        let re_r = Rect { left: seg_r.right + 10.0, top: sbox.top, right: self.w - pad, bottom: sbox.bottom };
        let ri = hits.len();
        c.fill(re_r, 8.0, if self.hover == Some(ri) { btn_hov } else { btn_bg });
        c.stroke(re_r, 8.0, border, 1.0);
        icons::draw_ui_icon(
            c,
            UiIcon::Refresh,
            Rect { left: re_r.left + 10.0, top: re_r.top + 9.0, right: re_r.left + 25.0, bottom: re_r.top + 24.0 },
            text,
        );
        c.text("Re-index", &f_btn_l, Rect { left: re_r.left + 28.0, top: re_r.top, right: re_r.right - 6.0, bottom: re_r.bottom }, text);
        hits.push((re_r, Hit::Reindex));

        // Filter bar (y: 54..80 + top_off): left = category chips, right = Filters + Preview Pane
        let chip_t = 54.0 + top_off;
        let chip_b = 80.0 + top_off;
        let mut px_cat = pad;
        for cat in CAT_PRIMARY {
            let pw_cat = match cat {
                CatFilter::All => 44.0,
                CatFilter::Folders => 68.0,
                CatFilter::Apps => 54.0,
                CatFilter::Docs => 54.0,
                _ => 60.0,
            };
            let cr = Rect { left: px_cat, top: chip_t, right: px_cat + pw_cat, bottom: chip_b };
            let ci = hits.len();
            let active = self.cat == cat;
            c.fill(cr, 13.0, if active { self.accent } else if self.hover == Some(ci) { btn_hov } else { btn_bg });
            if !active {
                c.stroke(cr, 13.0, border, 1.0);
            }
            c.text(cat.label(), &f_btn, cr, if active { rgba(255, 255, 255, 1.0) } else { sub });
            hits.push((cr, Hit::Cat(cat)));
            px_cat += pw_cat + 6.0;
        }

        let active_n = self.active_filter_count();
        if active_n > 0 {
            let clr_r = Rect { left: px_cat + 2.0, top: chip_t, right: px_cat + 78.0, bottom: chip_b };
            let cli = hits.len();
            c.fill(clr_r, 13.0, if self.hover == Some(cli) { btn_hov } else { btn_bg });
            c.stroke(clr_r, 13.0, border, 1.0);
            c.text("Clear all", &f_btn, clr_r, sub);
            hits.push((clr_r, Hit::ClearFilters));
        }

        // Right-aligned controls on filter bar: `Preview Pane` toggle (far right) + `Filters ▾`
        let pv_btn_w = 114.0;
        let pv_r = Rect { left: self.w - pad - pv_btn_w, top: chip_t, right: self.w - pad, bottom: chip_b };
        let pvi = hits.len();
        let pv_on = self.preview_open;
        let pv_fill = if self.hover == Some(pvi) {
            btn_hov
        } else if pv_on {
            if dark { rgba(255, 255, 255, 0.11) } else { rgba(0, 0, 0, 0.07) }
        } else {
            btn_bg
        };
        c.fill(pv_r, 7.0, pv_fill);
        c.stroke(pv_r, 7.0, if pv_on { Color { a: 0.55, ..self.accent } } else { border }, 1.0);
        let pv_fg = if pv_on { text } else { sub };
        icons::draw_ui_icon(
            c,
            UiIcon::PreviewPane,
            Rect { left: pv_r.left + 9.0, top: pv_r.top + 6.0, right: pv_r.left + 23.0, bottom: pv_r.bottom - 6.0 },
            if pv_on { hi_col } else { sub },
        );
        c.text("Preview Pane", &f_btn_l, Rect { left: pv_r.left + 27.0, top: pv_r.top, right: pv_r.right - 6.0, bottom: pv_r.bottom }, pv_fg);
        hits.push((pv_r, Hit::TogglePreview));

        let adv_lbl = if active_n > 0 {
            format!("{} ({active_n})", crate::lang::tr("Filters"))
        } else {
            crate::lang::tr("Filters").into_owned()
        };
        let adv_w = if active_n > 0 { 108.0 } else { 90.0 };
        let adv_r = Rect { left: pv_r.left - 8.0 - adv_w, top: chip_t, right: pv_r.left - 8.0, bottom: chip_b };
        let ai = hits.len();
        let adv_on = self.adv_open || active_n > 0;
        let adv_fill = if self.adv_open {
            self.accent
        } else if self.hover == Some(ai) {
            btn_hov
        } else {
            btn_bg
        };
        c.fill(adv_r, 7.0, adv_fill);
        if !self.adv_open {
            c.stroke(adv_r, 7.0, if adv_on { Color { a: 0.65, ..self.accent } } else { border }, 1.0);
        }
        let adv_fg = if self.adv_open { rgba(255, 255, 255, 1.0) } else if adv_on { text } else { sub };
        icons::draw_ui_icon(
            c,
            UiIcon::Filter,
            Rect { left: adv_r.left + 9.0, top: adv_r.top + 6.0, right: adv_r.left + 22.0, bottom: adv_r.bottom - 6.0 },
            adv_fg,
        );
        c.text(
            crate::lang::keep(&adv_lbl),
            &f_btn_l,
            Rect { left: adv_r.left + 26.0, top: adv_r.top, right: adv_r.right - 20.0, bottom: adv_r.bottom },
            adv_fg,
        );
        icons::draw_ui_icon(
            c,
            UiIcon::ChevronDown,
            Rect { left: adv_r.right - 19.0, top: adv_r.top + 7.0, right: adv_r.right - 8.0, bottom: adv_r.bottom - 7.0 },
            adv_fg,
        );
        hits.push((adv_r, Hit::ToggleAdv));

        // Collapsible Advanced Search filter panel
        let list_top = if self.adv_open {
            let panel = Rect { left: pad, top: 88.0 + top_off, right: self.w - pad, bottom: 186.0 + top_off };
            crate::chrome::draw_card(c, panel, 12.0, dark, card, border);

            let mut rx = panel.left + 10.0;
            let ry1 = panel.top + 8.0;
            c.text("Type:", &f_sub, Rect { left: rx, top: ry1 + 2.0, right: rx + 44.0, bottom: ry1 + 20.0 }, sub);
            rx += 46.0;
            for cat in CAT_EXTRA {
                let w_p = 70.0;
                let r = Rect { left: rx, top: ry1, right: rx + w_p, bottom: ry1 + 22.0 };
                let hi = hits.len();
                let on = self.cat == cat;
                c.fill(r, 11.0, if on { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !on { c.stroke(r, 11.0, border, 1.0); }
                c.text(cat.label(), &f_btn, r, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((r, Hit::Cat(cat)));
                rx += w_p + 5.0;
            }

            let mut rx = panel.left + 10.0;
            let ry2 = panel.top + 38.0;
            c.text("Date:", &f_sub, Rect { left: rx, top: ry2 + 2.0, right: rx + 44.0, bottom: ry2 + 20.0 }, sub);
            rx += 46.0;
            for df in DateFilter::ALL {
                let w_p = if df == DateFilter::Today { 56.0 } else { 78.0 };
                let r = Rect { left: rx, top: ry2, right: rx + w_p, bottom: ry2 + 22.0 };
                let hi = hits.len();
                let on = self.date_filter == df;
                c.fill(r, 11.0, if on { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !on { c.stroke(r, 11.0, border, 1.0); }
                c.text(df.label(), &f_btn, r, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((r, Hit::Date(df)));
                rx += w_p + 5.0;
            }

            let mut rx = panel.left + 10.0;
            let ry3 = panel.top + 68.0;
            c.text("Size:", &f_sub, Rect { left: rx, top: ry3 + 2.0, right: rx + 44.0, bottom: ry3 + 20.0 }, sub);
            rx += 46.0;
            for sf in SizeFilter::ALL {
                let w_p = if sf == SizeFilter::Any { 64.0 } else { 62.0 };
                let r = Rect { left: rx, top: ry3, right: rx + w_p, bottom: ry3 + 22.0 };
                let hi = hits.len();
                let on = self.size_filter == sf;
                c.fill(r, 11.0, if on { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !on { c.stroke(r, 11.0, border, 1.0); }
                c.text(sf.label(), &f_btn, r, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((r, Hit::Size(sf)));
                rx += w_p + 5.0;
            }
            rx += 6.0;
            let tag_lbl = match &self.tag_filter {
                Some(t) => format!("{}: {t}", crate::lang::tr("Tag")),
                None => format!("{}: {}", crate::lang::tr("Tag"), crate::lang::tr("Any")),
            };
            let tr = Rect { left: rx, top: ry3, right: (rx + 106.0).min(panel.right - 10.0), bottom: ry3 + 22.0 };
            if tr.right > tr.left + 40.0 {
                let ti = hits.len();
                let on = self.tag_filter.is_some();
                c.fill(tr, 11.0, if on { self.accent } else if self.hover == Some(ti) { btn_hov } else { btn_bg });
                if !on { c.stroke(tr, 11.0, border, 1.0); }
                c.text(crate::lang::keep(&tag_lbl), &f_btn, tr, if on { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((tr, Hit::TagCycle));
                rx = tr.right + 5.0;
            }
            let cr = Rect { left: rx, top: ry3, right: (rx + 88.0).min(panel.right - 10.0), bottom: ry3 + 22.0 };
            if cr.right > cr.left + 40.0 {
                let ci = hits.len();
                c.fill(cr, 11.0, if self.search_content { self.accent } else if self.hover == Some(ci) { btn_hov } else { btn_bg });
                if !self.search_content { c.stroke(cr, 11.0, border, 1.0); }
                c.text("Inside files", &f_btn, cr, if self.search_content { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((cr, Hit::ToggleContent));
                rx = cr.right + 5.0;
            }
            let hr = Rect { left: rx, top: ry3, right: (rx + 84.0).min(panel.right - 10.0), bottom: ry3 + 22.0 };
            if hr.right > hr.left + 40.0 {
                let hi = hits.len();
                c.fill(hr, 11.0, if self.only_hidden { self.accent } else if self.hover == Some(hi) { btn_hov } else { btn_bg });
                if !self.only_hidden { c.stroke(hr, 11.0, border, 1.0); }
                c.text("Hidden only", &f_btn, hr, if self.only_hidden { rgba(255, 255, 255, 1.0) } else { text });
                hits.push((hr, Hit::ToggleHidden));
            }
            194.0 + top_off
        } else {
            88.0 + top_off
        };

        // Main content split: Results Table + optional P2 Quick Details / Preview Pane (~300 DIP)
        let pv_show = self.preview_visible();
        let list_right = if pv_show { self.w - pad - PREVIEW_W - 10.0 } else { self.w - pad };
        let list_r = Rect { left: pad, top: list_top, right: list_right, bottom: self.h - 32.0 };
        crate::chrome::draw_card(c, list_r, 12.0, dark, card, border);

        // Adaptive 4-column layout: Name | Path | Modified | Size (right-aligned) | Hover/Selected Quick Actions (88 DIP)
        let table_w = (list_r.right - list_r.left).max(320.0);
        let actions_w = 88.0;
        let size_w = 78.0;
        let mod_w = 104.0;
        let size_r = list_r.right - actions_w - 8.0;
        let size_l = size_r - size_w;
        let mod_r = size_l - 12.0;
        let mod_l = mod_r - mod_w;
        let name_l = list_r.left + 38.0;
        let remain = (mod_l - name_l - 16.0).max(120.0);
        let name_w = (remain * 0.44).clamp(130.0, 260.0);
        let name_r = name_l + name_w;
        let path_l = name_r + 12.0;
        let path_r = (mod_l - 10.0).max(path_l + 40.0);
        let _ = table_w;

        // Sortable column headers
        let (vis_sort, vis_asc) = self.effective_sort_visual();
        let col_arrow = |col: SortCol| -> &'static str {
            if vis_sort == col { if vis_asc { " \u{2191}" } else { " \u{2193}" } } else { "" }
        };
        let hdr_t = list_r.top + 4.0;
        let hdr_b = list_r.top + 28.0;
        let hdr_name = Rect { left: list_r.left + 12.0, top: hdr_t, right: name_r, bottom: hdr_b };
        let hdr_path = Rect { left: path_l, top: hdr_t, right: path_r, bottom: hdr_b };
        let hdr_mod = Rect { left: mod_l, top: hdr_t, right: mod_r, bottom: hdr_b };
        let hdr_size = Rect { left: size_l, top: hdr_t, right: size_r, bottom: hdr_b };

        for (col, hr, label, right_align) in [
            (SortCol::Name, hdr_name, "Name", false),
            (SortCol::Path, hdr_path, "Path", false),
            (SortCol::Modified, hdr_mod, "Modified", false),
            (SortCol::Size, hdr_size, "Size", true),
        ] {
            let hi = hits.len();
            if self.hover == Some(hi) {
                c.fill(hr, 5.0, row_hov_bg);
            }
            let txt = format!("{}{}", crate::lang::tr(label), col_arrow(col));
            let col_ink = if vis_sort == col { text } else { sub };
            if right_align {
                draw_right_text(c, &txt, &f_hdr, hr, col_ink);
            } else {
                c.text(crate::lang::keep(&txt), &f_hdr, hr, col_ink);
            }
            hits.push((hr, Hit::Sort(col)));
        }
        c.line(list_r.left, list_r.top + 30.0, list_r.right, list_r.top + 30.0, border, 1.0);

        let body_r = Rect { left: list_r.left, top: list_r.top + 31.0, right: list_r.right, bottom: list_r.bottom };
        c.set_clip(Some(body_r));

        let terms = query_terms(&self.query);
        let mut y = body_r.top + 4.0 - c.glide(1, self.scroll);
        for (mi, &it) in self.matched.iter().enumerate() {
            let rr = Rect { left: body_r.left + 6.0, top: y, right: body_r.right - 6.0, bottom: y + ROW_H };
            if rr.bottom >= body_r.top && rr.top <= body_r.bottom {
                let is_dir = it.file == pcindex::NONE;
                let name_s = self.index.name(it);
                let sz = self.index.size(it);
                let mins = self.index.modified_minutes(it);
                let dir_str = self.index.folder(it);
                let is_sel = mi == self.selected;
                let is_hov = prev_hov_row == Some(mi);

                if is_sel {
                    c.fill(rr, 6.0, sel_bg);
                    c.fill(
                        Rect { left: rr.left + 1.0, top: rr.top + 6.0, right: rr.left + 4.0, bottom: rr.bottom - 6.0 },
                        1.5,
                        self.accent,
                    );
                } else if is_hov {
                    c.fill(rr, 6.0, row_hov_bg);
                }

                // Subtle horizontal row divider
                c.line(rr.left + 8.0, rr.bottom + 0.5, rr.right - 8.0, rr.bottom + 0.5, row_div, 1.0);

                // P0 #1: Clean vector category icon (16x16 DIP)
                let icon_r = Rect { left: rr.left + 12.0, top: rr.top + 9.0, right: rr.left + 28.0, bottom: rr.top + 25.0 };
                icons::draw_file_icon(c, FileKind::classify(name_s, is_dir), icon_r, dark);

                // P1 #2: Name with query substring highlight
                draw_highlighted_text(
                    c,
                    name_s,
                    &terms,
                    &f_body,
                    &f_body_hi,
                    Rect { left: name_l, top: rr.top + 2.0, right: name_r, bottom: rr.bottom - 2.0 },
                    text,
                    hi_col,
                );

                // P1 #2: Two-tone Path (dimmer prefix, brighter last parent folder)
                draw_two_tone_path(
                    c,
                    &dir_str,
                    &terms,
                    &f_sub,
                    &f_sub_hi,
                    Rect { left: path_l, top: rr.top + 2.0, right: path_r, bottom: rr.bottom - 2.0 },
                    sub_dim,
                    sub_hi,
                    hi_col,
                );

                // P0 #3: Relative Modified column
                let mod_txt = fmt_modified_mins(mins, today);
                c.text(
                    crate::lang::keep(&mod_txt),
                    &f_sub,
                    Rect { left: mod_l, top: rr.top + 2.0, right: mod_r, bottom: rr.bottom - 2.0 },
                    if is_sel { text } else { sub },
                );

                // P0 #3: Right-aligned tabular Size column
                let sz_txt = if is_dir { "\u{2014}".to_string() } else { fmt_bytes(sz) };
                draw_right_text(
                    c,
                    &sz_txt,
                    &f_sub,
                    Rect { left: size_l, top: rr.top + 2.0, right: size_r, bottom: rr.bottom - 2.0 },
                    if is_sel { text } else { sub },
                );

                // Register row hit first so action buttons drawn on top win clicks!
                hits.push((rr, Hit::Row(mi)));

                // P0 #2: 3 hover/selected quick-action icon buttons (Open, Reveal in Folder, Copy Path)
                if is_sel || is_hov {
                    let act_sz = 24.0;
                    let act_gap = 4.0;
                    let act_y = rr.top + (ROW_H - act_sz) * 0.5;
                    let mut ax = rr.right - 8.0 - (act_sz * 3.0 + act_gap * 2.0);
                    for (icon_k, hit_k) in [
                        (UiIcon::OpenExternal, Hit::OpenRow(mi)),
                        (UiIcon::RevealFolder, Hit::Reveal(mi)),
                        (UiIcon::Copy, Hit::CopyPath(mi)),
                    ] {
                        let br = Rect { left: ax, top: act_y, right: ax + act_sz, bottom: act_y + act_sz };
                        let bi = hits.len();
                        let b_hov = self.hover == Some(bi);
                        if b_hov {
                            c.fill(br, 6.0, btn_hov);
                        }
                        icons::draw_ui_icon(
                            c,
                            icon_k,
                            Rect { left: br.left + 5.0, top: br.top + 5.0, right: br.right - 5.0, bottom: br.bottom - 5.0 },
                            if b_hov { text } else { sub_hi },
                        );
                        hits.push((br, hit_k));
                        ax += act_sz + act_gap;
                    }
                }
            }
            y += ROW_STEP;
        }
        c.set_clip(None);

        // Minimal vertical scroll thumb on right edge of table card when list overflows
        let content_h = self.matched.len() as f32 * ROW_STEP + 8.0;
        let view_h = (body_r.bottom - body_r.top).max(1.0);
        if content_h > view_h {
            let max_s = (content_h - view_h).max(1.0);
            let track_h = (view_h - 10.0).max(1.0);
            let thumb_h = (track_h * view_h / content_h).clamp(24.0, track_h);
            let ty = body_r.top + 5.0 + (track_h - thumb_h) * (self.scroll / max_s).clamp(0.0, 1.0);
            c.fill(
                Rect { left: body_r.right - 6.0, top: ty, right: body_r.right - 2.0, bottom: ty + thumb_h },
                2.0,
                if dark { rgba(255, 255, 255, 0.22) } else { rgba(0, 0, 0, 0.22) },
            );
        }

        // P2: Right-hand Quick Details / Preview Pane (~300 DIP)
        if pv_show {
            let pv_pane = Rect { left: list_r.right + 10.0, top: list_top, right: self.w - pad, bottom: self.h - 32.0 };
            preview::paint_pane(c, pv_pane, self.scale, dark, self.accent, self.hover, self.preview_cache.as_ref(), &mut hits);
        }

        // P1 #3: Clean Footer — green status dot + thousand-separated counts on left, shortcut legend on right
        let foot_t = self.h - 26.0;
        let foot_b = self.h - 6.0;
        let dot_col = if self.index_done {
            rgba(56, 214, 122, 1.0)
        } else {
            rgba(246, 186, 62, 1.0)
        };
        c.circle(pad + 4.0, (foot_t + foot_b) * 0.5, 3.2, dot_col);

        let copied_msg = self.copied_until.is_some_and(|t| Instant::now() < t);
        let st_txt = if copied_msg {
            "Path copied to clipboard".to_string()
        } else if self.search_content && self.search.is_some() {
            "Searching inside files\u{2026}".to_string()
        } else if self.index_done {
            let shown = if self.hidden_hits > 0 {
                format!("{} of {} matches", fmt_num(self.matched.len()), fmt_num(self.matched.len() + self.hidden_hits))
            } else {
                format!("{} matches", fmt_num(self.matched.len()))
            };
            format!("{} \u{b7} {} items indexed in {} ms", shown, fmt_num(self.total_indexed), fmt_num(self.index_ms as usize))
        } else if self.index.is_empty() {
            "Reading all drives for the first time\u{2026}".to_string()
        } else {
            format!("{} matches \u{b7} refreshing index\u{2026}", fmt_num(self.matched.len() + self.hidden_hits))
        };
        let st_txt = if !copied_msg && self.index_done && self.late {
            format!("{} \u{b7} {}", crate::lang::tr("Time ran out"), st_txt)
        } else if let Some(how) = self.how.as_ref().filter(|_| !copied_msg && self.index_done) {
            format!("{how} \u{b7} {st_txt}")
        } else {
            st_txt
        };

        let legend = "\u{2191}\u{2193} Navigate  \u{b7}  Enter Open  \u{b7}  Ctrl+Enter Reveal  \u{b7}  Ctrl+C Copy path";
        let leg_w = c.text_w(crate::lang::keep(legend), &f_foot);
        let left_w = c.text_w(crate::lang::keep(&st_txt), &f_foot);
        let show_legend = self.w - pad * 2.0 > left_w + leg_w + 36.0;
        let left_r = if show_legend { self.w - pad - leg_w - 16.0 } else { self.w - pad };
        c.text(
            crate::lang::keep(&st_txt),
            &f_foot,
            Rect { left: pad + 13.0, top: foot_t, right: left_r, bottom: foot_b },
            if copied_msg { dot_col } else { sub },
        );
        if show_legend {
            draw_right_text(
                c,
                legend,
                &f_foot,
                Rect { left: left_r + 8.0, top: foot_t, right: self.w - pad, bottom: foot_b },
                sub_dim,
            );
        }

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
        crate::app_frame::keep_min_size(h, lp, 640.0, 420.0);
        return LRESULT(0);
    }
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
                st.edit_brush = CreateSolidBrush(if st.dark { COLORREF(0x0024_1C1A) } else { COLORREF(0x00FF_FFFF) });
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
        WM_NCCALCSIZE | WM_NCHITTEST | WM_NCMOUSEMOVE | 0x02A2 | WM_NCLBUTTONDOWN => {
            let mut handled = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    handled = crate::chrome::handle_nc_msg(
                        h,
                        msg,
                        wp,
                        lp,
                        st.scale,
                        st.w,
                        st.h,
                        0.0,
                        st.w - crate::chrome::STRIP_W,
                        &mut st.cap_hot,
                    );
                } else if msg == WM_NCCALCSIZE {
                    handled = Some(crate::chrome::nc_calc_size(h, wp, lp));
                }
            });
            if let Some(res) = handled {
                return res;
            }
        }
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
                    let (x, y, ew, eh) = edit_child_rect(st.w, st.scale);
                    (st.edit, x, y, ew, eh)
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
                        SetTextColor(hdc, if st.dark { COLORREF(0x00FA_F4F2) } else { COLORREF(0x0018_181C) });
                        SetBkColor(hdc, if st.dark { COLORREF(0x0024_1C1A) } else { COLORREF(0x00FF_FFFF) });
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
                        st.open_when_found = false;
                        st.scroll = 0.0;
                        st.refilter();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_ACTIVATE if wp.0 & 0xFFFF != 0 => {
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
        WM_FOUND => {
            let Some(answer) = finder::take(h, lp) else { return LRESULT(0) };
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.found(answer);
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
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    let cap_changed = crate::chrome::update_client_caption_hover(dx, dy, st.w, &mut st.cap_hot);
                    let hit = st.hit_at(dx, dy);
                    if hit != st.hover || cap_changed {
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
                    st.cap_hot = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let view_h = st.list_viewport_h();
                    let max_s = (st.matched.len() as f32 * ROW_STEP - view_h + 8.0).max(0.0);
                    st.scroll = (st.scroll - delta * ROW_STEP * 3.0).clamp(0.0, max_s);
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let cap_consumed = STATE.with(|c| {
                c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| {
                    crate::chrome::handle_client_caption_click(h, px / st.scale, py / st.scale, st.w)
                })
            });
            if cap_consumed {
                return LRESULT(0);
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        match st.hits[idx].1 {
                            Hit::Row(i) => {
                                st.selected = i;
                                st.sync_preview(Today::now());
                            }
                            Hit::OpenRow(i) => {
                                st.selected = i;
                                st.open_item(i, false);
                            }
                            Hit::Reveal(i) => {
                                st.selected = i;
                                st.open_item(i, true);
                            }
                            Hit::CopyPath(i) => {
                                st.selected = i;
                                st.copy_path(i);
                            }
                            Hit::PreviewOpen => st.open_selected(false),
                            Hit::PreviewReveal => st.open_selected(true),
                            Hit::PreviewCopy => st.copy_path(st.selected),
                            Hit::ClearQuery => st.clear_query(),
                            Hit::Cat(cat) => {
                                st.cat = if st.cat == cat { CatFilter::All } else { cat };
                                st.scroll = 0.0;
                                st.refilter();
                            }
                            Hit::ToggleAdv => {
                                st.adv_open = !st.adv_open;
                            }
                            Hit::TogglePreview => {
                                st.preview_open = !st.preview_open;
                                if st.preview_open {
                                    st.sync_preview(Today::now());
                                }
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
                                let tags = crate::pcindex::list_tag_names();
                                if tags.is_empty() {
                                    st.tag_filter = None;
                                } else {
                                    st.tag_filter = match &st.tag_filter {
                                        None => Some(tags[0].0.clone()),
                                        Some(cur) => {
                                            let idx = tags.iter().position(|(n, _)| n == cur);
                                            idx.and_then(|i| tags.get(i + 1)).map(|(n, _)| n.clone())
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
                                let (cur_col, cur_asc) = st.effective_sort_visual();
                                if cur_col == col {
                                    st.sort_col = col;
                                    st.sort_asc = !cur_asc;
                                } else {
                                    st.sort_col = col;
                                    st.sort_asc = !matches!(col, SortCol::Size | SortCol::Modified);
                                }
                                st.scroll = 0.0;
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
                        if let Hit::Row(i) | Hit::OpenRow(i) | Hit::Reveal(i) | Hit::CopyPath(i) = st.hits[idx].1 {
                            st.selected = i;
                            st.sync_preview(Today::now());
                            let _ = InvalidateRect(Some(h), None, false);
                            st.show_row_menu();
                            if st.search.is_some() || !st.index_done {
                                st.refilter();
                            }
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
            if ctrl && vk == b'C' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.copy_path(st.selected);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
            if ctrl && !shift && vk == b'P' as u16 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.preview_open = !st.preview_open;
                        if st.preview_open {
                            st.sync_preview(Today::now());
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if vk == VK_DOWN.0 && st.selected + 1 < st.matched.len() {
                        st.selected += 1;
                        st.ensure_selected_visible();
                        st.sync_preview(Today::now());
                    } else if vk == VK_UP.0 && st.selected > 0 {
                        st.selected -= 1;
                        st.ensure_selected_visible();
                        st.sync_preview(Today::now());
                    } else if vk == VK_NEXT.0 && !st.matched.is_empty() {
                        let page = (st.list_viewport_h() / ROW_STEP).max(1.0) as usize;
                        st.selected = (st.selected + page).min(st.matched.len() - 1);
                        st.ensure_selected_visible();
                        st.sync_preview(Today::now());
                    } else if vk == VK_PRIOR.0 && !st.matched.is_empty() {
                        let page = (st.list_viewport_h() / ROW_STEP).max(1.0) as usize;
                        st.selected = st.selected.saturating_sub(page);
                        st.ensure_selected_visible();
                        st.sync_preview(Today::now());
                    } else if vk == VK_RETURN.0 && ctrl {
                        st.open_selected(true);
                    } else if vk == VK_RETURN.0 && st.search.is_some() {
                        st.open_when_found = true;
                    } else if vk == VK_RETURN.0 {
                        st.open_selected(false);
                    } else if vk == VK_ESCAPE.0 {
                        if !st.query.is_empty() {
                            st.clear_query();
                        } else {
                            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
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
            (1140.0 * scale).round() as i32,
            (680.0 * scale).round() as i32,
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
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        crate::chrome::apply_borderless_frame(hwnd);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let init_w = (cr.right as f32 / wdpi).max(1.0);
    let (ex, ey, ew, eh) = edit_child_rect(init_w, wdpi);

    let edit_cls = to_wide_z("EDIT");
    let empty = to_wide_z("");
    let edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&edit_cls),
            pcw(&empty),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            ex,
            ey,
            ew,
            eh,
            Some(hwnd),
            Some(HMENU(ID_QUERY as *mut c_void)),
            Some(inst.into()),
            None,
        )
    }
    .unwrap_or_default();

    let face = to_wide_z("Segoe UI Variable Text");
    let edit_font = unsafe {
        CreateFontW(
            -((14.0 * wdpi).round() as i32),
            0, 0, 0, 400, 0, 0, 0,
            DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, pcw(&face),
        )
    };
    let edit_brush = unsafe { CreateSolidBrush(if dark { COLORREF(0x0024_1C1A) } else { COLORREF(0x00FF_FFFF) }) };
    if !edit.0.is_null() {
        let cue = to_wide_z(&crate::lang::tr("Search files, e.g. *.rs or ext:pdf size:>5mb"));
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
    let known = pcindex::saved();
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
            w: init_w,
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
            preview_open: true,
            preview_cache: None,
            copied_until: None,
            sort_col: SortCol::None,
            sort_asc: false,
            shared,
            index: Arc::default(),
            matched: Vec::new(),
            search: None,
            round: 0,
            open_when_found: false,
            roots,
            looked: Instant::now(),
            hidden_hits: 0,
            late: false,
            how: None,
            total_indexed: 0,
            index_done: false,
            index_ms: 0,
            index_note: "",
            custom,
            selected: 0,
            scroll: 0.0,
            hover: None,
            cap_hot: None,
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
    aether_shell_core::guide::on(hwnd, "search");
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
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            let forward_copy = if ctrl && vk == b'C' as u16 {
                if shift {
                    true
                } else {
                    // Only steal Ctrl+C from the search box when no text is selected inside the search box.
                    let mut s = 0u32;
                    let mut e = 0u32;
                    unsafe {
                        let _ = SendMessageW(
                            edit,
                            EM_GETSEL,
                            Some(WPARAM(&mut s as *mut u32 as usize)),
                            Some(LPARAM(&mut e as *mut u32 as isize)),
                        );
                    }
                    s == e
                }
            } else {
                false
            };
            if vk == VK_DOWN.0
                || vk == VK_UP.0
                || vk == VK_PRIOR.0
                || vk == VK_NEXT.0
                || vk == VK_RETURN.0
                || vk == VK_ESCAPE.0
                || forward_copy
                || (ctrl && !shift && vk == b'P' as u16)
            {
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
