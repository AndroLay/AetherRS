//! Fast in-tab Search Results & Advanced Filter Bar for AetherRS File Explorer.
//!
//! Covers the active folder view (just like `thispc.rs`) when running whole-PC (`Search This PC`),
//! whole-drive, tag-filtered, or advanced index searches so results arrive in milliseconds via
//! `pcindex.rs` (USN-journal-updated) without stalling on unindexed Windows Search crawls.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, DeleteObject, EndPaint, InvalidateRect, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_PATH_ELLIPSIS, DT_RIGHT, DT_VCENTER, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::UI::Controls::{ImageList_Draw, ImageList_GetIconSize, HIMAGELIST, ILD_TRANSPARENT, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{SHGetFileInfoW, ShellExecuteW, SHFILEINFOW, SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::cleanup::scan::fmt_bytes;
use crate::files::chrome;
use crate::files::popup::{show_animated_menu, FmMenuItem};
use crate::files::state::FmWin;
use crate::pcindex::{self, Sort};
use crate::wide::{pcw, to_wide, to_wide_z};

const CLASS: PCWSTR = w!("AetherRSFilesSearchView");
const MSG_RESULTS: u32 = WM_APP + 11;
const RESULT_LIMIT: usize = 600;

static NEXT_GEN: AtomicU32 = AtomicU32::new(1);

#[derive(Clone)]
struct HitRow {
    path: String,
    name: String,
    folder: String,
    is_dir: bool,
    size: u64,
    tags: Vec<u32>,
}

struct SearchReply {
    gen: u32,
    rows: Vec<HitRow>,
    total: usize,
    elapsed_ms: u64,
    used_index: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Best,
    Name,
    Folder,
    Size,
}

#[derive(Clone)]
enum Hit {
    ToggleScope,
    AddFilter,
    RemoveChip(String),
    ClearAll,
    Sort(SortCol),
    Row(usize),
}

struct Page {
    frame: HWND,
    active: bool,
    loading: bool,
    gen: u32,
    root: String,
    query: String,
    scope_pc: bool,
    rows: Vec<HitRow>,
    total: usize,
    elapsed_ms: u64,
    used_index: bool,
    sort_col: SortCol,
    sort_asc: bool,
    sel: Option<usize>,
    hot: Option<usize>,
    scroll_y: i32,
    scroll_x: i32,
    max_scroll_x: i32,
    dark: bool,
    accent: u32,
    tracking: bool,
    himl: isize,
    icon_cache: HashMap<String, i32>,
    hits: Vec<(RECT, Hit)>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            frame: HWND::default(),
            active: false,
            loading: false,
            gen: 0,
            root: String::new(),
            query: String::new(),
            scope_pc: true,
            rows: Vec::new(),
            total: 0,
            elapsed_ms: 0,
            used_index: true,
            sort_col: SortCol::Best,
            sort_asc: true,
            sel: None,
            hot: None,
            scroll_y: 0,
            scroll_x: 0,
            max_scroll_x: 0,
            dark: true,
            accent: 0x3B82F6,
            tracking: false,
            himl: 0,
            icon_cache: HashMap::new(),
            hits: Vec::new(),
        }
    }
}

fn page_of(h: HWND) -> Option<&'static RefCell<Page>> {
    // SAFETY: set in WM_NCCREATE, freed in WM_NCDESTROY; UI thread only.
    unsafe { (GetWindowLongPtrW(h, GWLP_USERDATA) as *const RefCell<Page>).as_ref() }
}

fn find(frame: HWND) -> Option<HWND> {
    unsafe { FindWindowExW(Some(frame), None, CLASS, PCWSTR::null()) }
        .ok()
        .filter(|h| !h.0.is_null())
}

fn dpi_of(h: HWND) -> i32 {
    let d = unsafe { GetDpiForWindow(h) } as i32;
    if d == 0 { 96 } else { d }
}

fn px(dip: i32, dpi: i32) -> i32 {
    (dip as i64 * dpi as i64 + 48) as i32 / 96
}

/// Whether the fast search overlay is currently shown for `frame`.
pub(crate) fn active(frame: HWND) -> bool {
    find(frame)
        .and_then(page_of)
        .and_then(|c| c.try_borrow().ok().map(|p| p.active))
        .unwrap_or(false)
}

/// Start (or update) a fast background search and display the overlay over the active tab view.
pub(crate) fn start(w: &mut FmWin, root: &str, query: &str, scope_pc: bool) {
    let Some(h) = find(w.h).or_else(|| create(w.h)) else { return };
    let gen = NEXT_GEN.fetch_add(1, Ordering::Relaxed);
    let sort_col;
    let sort_asc;
    if let Some(cell) = page_of(h) {
        if let Ok(mut p) = cell.try_borrow_mut() {
            p.frame = w.h;
            p.active = true;
            p.loading = true;
            p.gen = gen;
            p.root = root.to_string();
            p.query = query.to_string();
            p.scope_pc = scope_pc;
            p.dark = w.dark;
            p.accent = chrome::accent_rgb(w.accent);
            p.scroll_y = 0;
            p.scroll_x = 0;
            p.sel = None;
            sort_col = p.sort_col;
            sort_asc = p.sort_asc;
        } else {
            return;
        }
    } else {
        return;
    }

    crate::files::app::fm_layout(w);
    crate::files::app::fm_status(
        w,
        if scope_pc {
            "Searching This PC\u{2026} Esc to close"
        } else {
            "Searching folder\u{2026} Esc to close"
        },
        false,
    );
    let _ = unsafe { InvalidateRect(Some(h), None, false) };

    let hwnd_raw = h.0 as isize;
    let root_s = root.to_string();
    let query_s = query.to_string();
    let _ = std::thread::Builder::new().name("search-fast".into()).spawn(move || {
        let reply = run_search(gen, &root_s, &query_s, scope_pc, sort_col, sort_asc);
        let raw = Box::into_raw(Box::new(reply));
        unsafe {
            if PostMessageW(Some(HWND(hwnd_raw as *mut c_void)), MSG_RESULTS, WPARAM(0), LPARAM(raw as isize)).is_err() {
                drop(Box::from_raw(raw));
            }
        }
    });
}

/// Close the fast search overlay (Esc, Back, tab change, or navigation).
pub(crate) fn close(w: &mut FmWin) -> bool {
    let Some(h) = find(w.h) else { return false };
    let was = if let Some(cell) = page_of(h) {
        if let Ok(mut p) = cell.try_borrow_mut() {
            let prev = p.active;
            p.active = false;
            p.loading = false;
            p.rows.clear();
            p.sel = None;
            prev
        } else {
            false
        }
    } else {
        false
    };
    if was {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
        crate::files::app::fm_layout(w);
        crate::files::app::fm_status(w, "", false);
        pcindex::release_cache();
    }
    was
}

/// Update colors when the user switches light/dark or accent theme live.
pub(crate) fn set_theme(frame: HWND, dark: bool, accent: COLORREF) {
    let Some(h) = find(frame) else { return };
    if let Some(cell) = page_of(h) {
        if let Ok(mut p) = cell.try_borrow_mut() {
            p.dark = dark;
            p.accent = chrome::accent_rgb(accent);
        }
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

/// Part of `fm_layout`: position the overlay over `view` when active. Returns true when covering `view`.
pub(crate) fn layout(w: &FmWin, view: RECT) -> bool {
    let Some(h) = find(w.h) else { return false };
    let is_on = page_of(h)
        .and_then(|c| c.try_borrow_mut().ok().map(|mut p| {
            p.dark = w.dark;
            p.accent = chrome::accent_rgb(w.accent);
            p.active
        }))
        .unwrap_or(false);
    if !is_on {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
        return false;
    }
    unsafe {
        let flags = SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_SHOWWINDOW;
        let _ = SetWindowPos(h, Some(HWND_TOP), view.left, view.top, view.right - view.left, view.bottom - view.top, flags);
        let _ = InvalidateRect(Some(h), None, false);
    }
    true
}

/// Transfer keyboard focus to the overlay if visible.
pub(crate) fn focus(any_child: HWND) -> bool {
    unsafe {
        let root = GetAncestor(any_child, GA_ROOT);
        let Some(h) = find(root) else { return false };
        let on = page_of(h).and_then(|c| c.try_borrow().ok().map(|p| p.active)).unwrap_or(false);
        if on {
            let _ = SetFocus(Some(h));
            return true;
        }
    }
    false
}

fn tag_lookup_map() -> HashMap<String, Vec<u32>> {
    let mut map: HashMap<String, Vec<u32>> = HashMap::new();
    for t in crate::files::tags::list_tags() {
        for p in crate::files::tags::files_for_tag(&t.name) {
            map.entry(p.to_string_lossy().to_ascii_lowercase())
                .or_default()
                .push(t.color);
        }
    }
    map
}

fn run_search(gen: u32, root: &str, query: &str, scope_pc: bool, sort_col: SortCol, sort_asc: bool) -> SearchReply {
    let t0 = Instant::now();
    let tag_map = tag_lookup_map();
    let sort = match sort_col {
        SortCol::Best => Sort::Best,
        SortCol::Name => Sort::Name(sort_asc),
        SortCol::Folder => Sort::Path(sort_asc),
        SortCol::Size => Sort::Size(sort_asc),
    };
    let clean_q = query.replace("scope:pc", "").trim().to_string();

    // Fast path: USN-journal-refreshed PC index (typically 15–60 ms across all fixed drives).
    if let Some(idx) = pcindex::cached_current(false) {
        let mut under = Vec::new();
        let mut can_use_idx = true;
        if !scope_pc && !root.starts_with("::") && !root.is_empty() {
            match idx.dir_of(Path::new(root)) {
                Some(d) if !idx.is_closed(d) => under.push(d),
                _ => can_use_idx = false,
            }
        }
        if can_use_idx {
            let has_content = clean_q.to_ascii_lowercase().contains("content:");
            let budget = Duration::from_millis(if has_content { 3000 } else { 1500 });
            let found = idx.find(&clean_q, &|_, _| true, &under, sort, RESULT_LIMIT, Instant::now() + budget);
            let rows: Vec<HitRow> = found
                .items
                .into_iter()
                .map(|it| {
                    let is_dir = it.file == pcindex::NONE;
                    let name = idx.name(it).to_string();
                    let folder = idx.folder(it);
                    let path = idx.path(it).to_string_lossy().into_owned();
                    let size = if is_dir { 0 } else { idx.size(it) };
                    let tags = tag_map.get(&path.to_ascii_lowercase()).cloned().unwrap_or_default();
                    HitRow { path, name, folder, is_dir, size, tags }
                })
                .collect();
            return SearchReply {
                gen,
                rows,
                total: found.total,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                used_index: true,
            };
        }
    }

    // Fallback when index does not exist yet or folder is unindexed (closed cache/network/removable):
    // parallel multi-threaded disk scan with bounded time budget.
    let roots = if scope_pc || root.starts_with("::") || root.is_empty() {
        crate::fastsearch::pc_roots()
    } else {
        vec![PathBuf::from(root)]
    };
    let found = crate::fastsearch::find_live(roots, &clean_q, RESULT_LIMIT, Duration::from_millis(1800), true);
    let mut rows: Vec<HitRow> = found
        .hits
        .into_iter()
        .map(|(path, is_dir, size)| {
            let p = Path::new(&path);
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
            let folder = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            let tags = tag_map.get(&path.to_ascii_lowercase()).cloned().unwrap_or_default();
            HitRow { path, name, folder, is_dir, size, tags }
        })
        .collect();
    sort_rows(&mut rows, sort_col, sort_asc);
    SearchReply {
        gen,
        rows,
        total: found.total,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        used_index: false,
    }
}

fn sort_rows(rows: &mut [HitRow], col: SortCol, asc: bool) {
    match col {
        SortCol::Best => return,
        SortCol::Name => rows.sort_by_cached_key(|r| r.name.to_ascii_lowercase()),
        SortCol::Folder => rows.sort_by_cached_key(|r| r.folder.to_ascii_lowercase()),
        SortCol::Size => rows.sort_by_key(|r| r.size),
    }
    if !asc {
        rows.reverse();
    }
}

/// Extract active structured filter chips from the query string for display in the filter bar.
fn parse_chips(query: &str) -> Vec<String> {
    let mut chips = Vec::new();
    let norm = query
        .replace("date:this week", "date:this_week")
        .replace("date:this month", "date:this_month")
        .replace("date:this year", "date:this_year");
    for tok in crate::fastsearch::split_query_tokens(&norm) {
        let low = tok.to_ascii_lowercase();
        if low.starts_with("scope:") {
            continue;
        }
        if low.starts_with("kind:")
            || low.starts_with("type:")
            || low.starts_with("date:")
            || low.starts_with("modified:")
            || low.starts_with("created:")
            || low.starts_with("size:")
            || low.starts_with("ext:")
            || low.starts_with("*.")
            || low.starts_with("tag:")
            || low.starts_with("content:")
            || low.starts_with("hidden:")
            || low.starts_with("in:")
            || low.starts_with("folder:")
        {
            chips.push(tok.replace('_', " "));
        }
    }
    chips
}

fn remove_chip_from_query(query: &str, chip: &str) -> String {
    let norm_chip = chip.to_ascii_lowercase();
    let low = query.to_ascii_lowercase();
    if let Some(pos) = low.find(&norm_chip) {
        let mut out = String::with_capacity(query.len());
        out.push_str(query[..pos].trim_end());
        let after = query[pos + chip.len()..].trim_start();
        if !out.is_empty() && !after.is_empty() {
            out.push(' ');
        }
        out.push_str(after);
        return out.trim().to_string();
    }
    query.to_string()
}

fn ensure_icon(p: &mut Page, name: &str, is_dir: bool) -> i32 {
    let key = if is_dir {
        ":dir".to_string()
    } else {
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| ".file".to_string())
    };
    if let Some(&idx) = p.icon_cache.get(&key) {
        return idx;
    }
    let w = to_wide_z(if is_dir { "folder" } else { &key });
    let attrs = if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let mut sfi = SHFILEINFOW::default();
    let himl = unsafe {
        SHGetFileInfoW(
            pcw(&w),
            attrs,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if himl != 0 {
        if p.himl == 0 {
            p.himl = himl as isize;
        }
        p.icon_cache.insert(key, sfi.iIcon);
        sfi.iIcon
    } else {
        p.icon_cache.insert(key, -1);
        -1
    }
}

fn paint(h: HWND, dc: HDC) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let (cw, ch) = (rc.right.max(1), rc.bottom.max(1));
    let dpi = dpi_of(h);
    let d = |v: i32| px(v, dpi);
    let Some(cell) = page_of(h) else { return };
    let Ok(mut p) = cell.try_borrow_mut() else { return };
    let Some(sf) = chrome::Surface::new(cw, ch) else { return };
    let mem = sf.dc;
    let pal = chrome::pal(p.dark);
    let acc = p.accent;
    chrome::fill(mem, &rc, pal.raised);

    let f_body = chrome::font(dpi, 9, "Segoe UI Variable Text");
    let f_bold = chrome::font_w(dpi, 9, "Segoe UI Variable Text", 600);
    let f_sub = chrome::font(dpi, 8, "Segoe UI Variable Small");
    let f_btn = chrome::font_w(dpi, 8, "Segoe UI Variable Text", 600);
    let mut hits: Vec<(RECT, Hit)> = Vec::new();

    // 1. Top Advanced Filter Bar (40 dip)
    let bar_h = d(40);
    chrome::fill(mem, &RECT { left: 0, top: 0, right: cw, bottom: bar_h }, pal.tabrow);
    chrome::fill(mem, &RECT { left: 0, top: bar_h - 1, right: cw, bottom: bar_h }, pal.line);

    let mut x = d(12);
    let pill_t = d(7);
    let pill_b = d(33);
    let mid = DT_CENTER | DT_VCENTER;
    let left = DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS;

    // Scope pill: This PC vs Current folder
    let scope_lbl = if p.scope_pc {
        crate::lang::tr("This PC").into_owned()
    } else {
        Path::new(&p.root)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| p.root.clone())
    };
    let sw = (chrome::text_width(mem, &to_wide(&scope_lbl), f_btn) + d(24)).clamp(d(68), d(160));
    let scope_r = RECT { left: x, top: pill_t, right: x + sw, bottom: pill_b };
    let si = hits.len();
    let sc_bg = if p.scope_pc { acc } else if p.hot == Some(si) { pal.hover } else { pal.raised };
    chrome::round_fill(mem, &scope_r, d(12), sc_bg);
    if !p.scope_pc {
        chrome::round_fill(mem, &scope_r, d(12), pal.card_line);
        chrome::round_fill(mem, &RECT { left: scope_r.left + 1, top: scope_r.top + 1, right: scope_r.right - 1, bottom: scope_r.bottom - 1 }, d(11), if p.hot == Some(si) { pal.hover } else { pal.raised });
    }
    chrome::text(mem, &scope_r, crate::lang::keep(&scope_lbl), if p.scope_pc { chrome::on_color(acc) } else { pal.text }, f_btn, mid);
    hits.push((scope_r, Hit::ToggleScope));
    x = scope_r.right + d(6);

    // "+ Filter" button
    let add_lbl = format!("+ {}", crate::lang::tr("Filters"));
    let aw = chrome::text_width(mem, &to_wide(&add_lbl), f_btn) + d(20);
    let add_r = RECT { left: x, top: pill_t, right: x + aw, bottom: pill_b };
    let ai = hits.len();
    chrome::round_fill(mem, &add_r, d(12), pal.card_line);
    chrome::round_fill(mem, &RECT { left: add_r.left + 1, top: add_r.top + 1, right: add_r.right - 1, bottom: add_r.bottom - 1 }, d(11), if p.hot == Some(ai) { pal.hover } else { pal.raised });
    chrome::text(mem, &add_r, crate::lang::keep(&add_lbl), pal.text, f_btn, mid);
    hits.push((add_r, Hit::AddFilter));
    x = add_r.right + d(6);

    // Status summary on the right
    let status_txt = if p.loading {
        crate::lang::tr("Searching...").into_owned()
    } else if p.total > p.rows.len() {
        format!("{} / {} · {} ms", p.rows.len(), p.total, p.elapsed_ms)
    } else {
        format!("{} {} · {} ms", p.total, if p.total == 1 { crate::lang::tr("item") } else { crate::lang::tr("items") }, p.elapsed_ms)
    };
    let st_w = chrome::text_width(mem, &to_wide(&status_txt), f_sub) + d(12);
    let clear_lbl = crate::lang::tr("Clear").into_owned();
    let clr_w = chrome::text_width(mem, &to_wide(&clear_lbl), f_btn) + d(18);
    let right_limit = cw - d(12) - st_w - clr_w - d(10);

    // Active filter chips (click to remove)
    let chips = parse_chips(&p.query);
    for chip in chips {
        let lbl = format!("{chip} \u{00D7}");
        let w_c = chrome::text_width(mem, &to_wide(&lbl), f_sub) + d(18);
        if x + w_c > right_limit {
            break;
        }
        let cr = RECT { left: x, top: pill_t + d(1), right: x + w_c, bottom: pill_b - d(1) };
        let ci = hits.len();
        let bg = chrome::blend(pal.tabrow, acc, if p.hot == Some(ci) { 0.34 } else { 0.20 });
        chrome::round_fill(mem, &cr, d(11), bg);
        chrome::text(mem, &cr, crate::lang::keep(&lbl), pal.text, f_sub, mid);
        hits.push((cr, Hit::RemoveChip(chip)));
        x = cr.right + d(5);
    }

    // Clear button + timing summary on the right
    let clr_r = RECT { left: cw - d(12) - st_w - clr_w - d(6), top: pill_t, right: cw - d(12) - st_w - d(6), bottom: pill_b };
    let cli = hits.len();
    chrome::round_fill(mem, &clr_r, d(12), pal.card_line);
    chrome::round_fill(mem, &RECT { left: clr_r.left + 1, top: clr_r.top + 1, right: clr_r.right - 1, bottom: clr_r.bottom - 1 }, d(11), if p.hot == Some(cli) { pal.hover } else { pal.raised });
    chrome::text(mem, &clr_r, crate::lang::keep(&clear_lbl), pal.sub, f_btn, mid);
    hits.push((clr_r, Hit::ClearAll));

    chrome::text(mem, &RECT { left: cw - d(12) - st_w, top: 0, right: cw - d(12), bottom: bar_h }, crate::lang::keep(&status_txt), pal.sub, f_sub, DT_RIGHT | DT_VCENTER);

    // 2. Column headers (26 dip)
    let hdr_t = bar_h;
    let hdr_h = d(26);
    let hdr_b = hdr_t + hdr_h;
    chrome::fill(mem, &RECT { left: 0, top: hdr_b - 1, right: cw, bottom: hdr_b }, pal.line);

    let name_w = ((cw as f32 * 0.36) as i32).clamp(d(160), d(380));
    let size_w = d(88);
    let pad_l = d(12);
    let col_name = RECT { left: pad_l + d(24), top: hdr_t, right: pad_l + name_w, bottom: hdr_b };
    let col_folder = RECT { left: col_name.right + d(8), top: hdr_t, right: (cw - size_w - d(16)).max(col_name.right + d(80)), bottom: hdr_b };
    let col_size = RECT { left: col_folder.right + d(4), top: hdr_t, right: cw - d(14), bottom: hdr_b };
    let arrow = |c: SortCol| -> &'static str {
        if p.sort_col == c { if p.sort_asc { " \u{25B4}" } else { " \u{25BE}" } } else { "" }
    };
    chrome::text(mem, &col_name, crate::lang::keep(&format!("{}{}", crate::lang::tr("Name"), arrow(SortCol::Name))), if p.sort_col == SortCol::Name { pal.text } else { pal.sub }, f_sub, left);
    chrome::text(mem, &col_folder, crate::lang::keep(&format!("{}{}", crate::lang::tr("Folder"), arrow(SortCol::Folder))), if p.sort_col == SortCol::Folder { pal.text } else { pal.sub }, f_sub, left);
    chrome::text(mem, &col_size, crate::lang::keep(&format!("{}{}", crate::lang::tr("Size"), arrow(SortCol::Size))), if p.sort_col == SortCol::Size { pal.text } else { pal.sub }, f_sub, DT_RIGHT | DT_VCENTER);
    hits.push((col_name, Hit::Sort(SortCol::Name)));
    hits.push((col_folder, Hit::Sort(SortCol::Folder)));
    hits.push((col_size, Hit::Sort(SortCol::Size)));

    // 3. Results list
    let list_t = hdr_b + d(2);
    let row_h = d(30);
    let (mut iw, mut ih) = (d(16), d(16));
    if p.himl != 0 {
        let _ = unsafe { ImageList_GetIconSize(HIMAGELIST(p.himl), Some(&mut iw), Some(&mut ih)) };
    }
    let body_h = (ch - list_t).max(1);
    let total_h = p.rows.len() as i32 * row_h + d(8);
    let max_sy = (total_h - body_h).max(0);
    p.scroll_y = p.scroll_y.clamp(0, max_sy);

    if p.rows.is_empty() {
        let msg = if p.loading {
            "Searching..."
        } else {
            "No matching items found. Try fewer filters or switch scope."
        };
        chrome::text(mem, &RECT { left: d(24), top: list_t + d(24), right: cw - d(24), bottom: list_t + d(60) }, msg, pal.sub, f_body, DT_CENTER | DT_VCENTER);
    } else {
        let mut widest_folder = col_folder.right - col_folder.left;
        let first_vis = (p.scroll_y / row_h).max(0) as usize;
        let vis_count = (body_h / row_h + 2) as usize;
        let end_vis = (first_vis + vis_count).min(p.rows.len());
        let rows_slice: Vec<HitRow> = p.rows[first_vis..end_vis].to_vec();
        let mut icons: Vec<i32> = Vec::with_capacity(rows_slice.len());
        for r in &rows_slice {
            icons.push(ensure_icon(&mut p, &r.name, r.is_dir));
            let fw = chrome::text_width(mem, &to_wide(&r.folder), f_sub);
            widest_folder = widest_folder.max(fw + d(12));
        }
        p.max_scroll_x = (widest_folder - (col_folder.right - col_folder.left)).max(0);
        p.scroll_x = p.scroll_x.clamp(0, p.max_scroll_x);

        let sx = p.scroll_x;
        let scroll_bar_pad = if max_sy > 0 { d(10) } else { 0 };
        for (offset, row) in rows_slice.iter().enumerate() {
            let idx = first_vis + offset;
            let ry = list_t + idx as i32 * row_h - p.scroll_y;
            if ry + row_h < list_t || ry > ch {
                continue;
            }
            let rr = RECT { left: d(6), top: ry + d(1), right: cw - d(6) - scroll_bar_pad, bottom: ry + row_h - d(1) };
            let hi = hits.len();
            let selected = p.sel == Some(idx);
            let hovered = p.hot == Some(hi);
            if selected {
                chrome::round_fill(mem, &rr, d(6), chrome::blend(pal.raised, acc, if p.dark { 0.22 } else { 0.14 }));
                chrome::round_fill(mem, &RECT { left: rr.left + d(2), top: rr.top + d(5), right: rr.left + d(5), bottom: rr.bottom - d(5) }, d(2), acc);
            } else if hovered {
                chrome::round_fill(mem, &rr, d(6), pal.hover);
            }

            let icon_idx = icons[offset];
            let iy = (rr.top + rr.bottom - ih) / 2;
            if icon_idx >= 0 && p.himl != 0 {
                let _ = unsafe { ImageList_Draw(HIMAGELIST(p.himl), icon_idx, mem, pad_l + d(2), iy, ILD_TRANSPARENT) };
            }

            // Inline colored tag dots after name when the file has tags.
            let dots_w = if row.tags.is_empty() { 0 } else { (row.tags.len().min(4) as i32) * d(9) + d(6) };
            let name_r = RECT { left: col_name.left, top: rr.top, right: (col_name.right - dots_w).max(col_name.left + d(40)), bottom: rr.bottom };
            chrome::text(mem, &name_r, crate::lang::keep(&row.name), pal.text, if selected { f_bold } else { f_body }, left);
            if !row.tags.is_empty() {
                let nw = chrome::text_width(mem, &to_wide(&row.name), if selected { f_bold } else { f_body });
                let mut dx = (name_r.left + nw + d(6)).min(col_name.right - dots_w);
                let cy = (rr.top + rr.bottom) / 2;
                let rad = d(3).max(2);
                for &col in row.tags.iter().take(4) {
                    chrome::round_fill(mem, &RECT { left: dx, top: cy - rad, right: dx + rad * 2, bottom: cy + rad }, rad, col);
                    dx += rad * 2 + d(3);
                }
            }

            // Folder column (supports Shift+wheel horizontal pan)
            let fr = RECT { left: col_folder.left - sx, top: rr.top, right: col_folder.right, bottom: rr.bottom };
            let saved = unsafe { windows::Win32::Graphics::Gdi::SaveDC(mem) };
            let _ = unsafe { windows::Win32::Graphics::Gdi::IntersectClipRect(mem, col_folder.left, rr.top, col_folder.right, rr.bottom) };
            chrome::text(mem, &fr, crate::lang::keep(&row.folder), pal.sub, f_sub, if sx > 0 { DT_LEFT | DT_VCENTER } else { DT_LEFT | DT_VCENTER | DT_PATH_ELLIPSIS });
            if saved != 0 {
                let _ = unsafe { windows::Win32::Graphics::Gdi::RestoreDC(mem, saved) };
            }

            if !row.is_dir {
                chrome::text(mem, &RECT { left: col_size.left, top: rr.top, right: rr.right - d(6), bottom: rr.bottom }, crate::lang::keep(&fmt_bytes(row.size)), pal.sub, f_sub, DT_RIGHT | DT_VCENTER);
            }
            hits.push((rr, Hit::Row(idx)));
        }

        // Slim vertical scrollbar thumb
        if max_sy > 0 {
            let track_h = (body_h - d(8)).max(d(20));
            let thumb_h = ((track_h as f64 * (body_h as f64 / total_h as f64)).round() as i32).clamp(d(24), track_h);
            let thumb_y = list_t + d(4) + ((track_h - thumb_h) as f64 * (p.scroll_y as f64 / max_sy as f64)).round() as i32;
            let tw = d(4).max(3);
            chrome::round_fill(mem, &RECT { left: cw - d(4) - tw, top: thumb_y, right: cw - d(4), bottom: thumb_y + thumb_h }, tw / 2, pal.dim);
        }
    }

    p.hits = hits;
    unsafe {
        let _ = BitBlt(dc, 0, 0, cw, ch, Some(mem), 0, 0, SRCCOPY);
        for f in [f_body, f_bold, f_sub, f_btn] {
            let _ = DeleteObject(HGDIOBJ(f.0));
        }
    }
}

fn sync_details(frame: HWND, row: Option<&HitRow>, total: usize) {
    crate::files::app::fm_with_win(frame, |w| {
        crate::files::details::update(w.details_pane, row.map(|r| r.path.as_str()), if row.is_some() { 1 } else { 0 }, total as i32, false);
    });
}

fn open_row(frame: HWND, row: &HitRow, open_parent: bool) {
    if open_parent {
        let target = row.path.clone();
        crate::files::app::fm_with_win(frame, |w| {
            close(w);
            let _ = crate::files::app::fm_navigate_to(w, &target, true);
        });
        return;
    }
    if row.is_dir {
        let target = row.path.clone();
        crate::files::app::fm_with_win(frame, |w| {
            close(w);
            let _ = crate::files::app::fm_navigate_to(w, &target, false);
        });
    } else {
        let _ = crate::files::openwith::activate_file(frame, Path::new(&row.path));
    }
}

fn copy_clipboard_text(hwnd: HWND, text: &str) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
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

fn show_row_menu(h: HWND, frame: HWND, row: HitRow, pt_client: POINT, dark: bool, accent: u32) {
    let mut pt = pt_client;
    let _ = unsafe { ClientToScreen(h, &mut pt) };
    let anchor = RECT { left: pt.x, top: pt.y, right: pt.x + 1, bottom: pt.y + 1 };
    let mut items = vec![
        FmMenuItem::action(1, "\u{E8E5}", "Open", "Enter", false, true),
        FmMenuItem::action(2, "\u{E7AC}", "Open with...", "", false, !row.is_dir),
        FmMenuItem::action(3, "\u{E838}", "Open file location", "", false, !row.folder.is_empty()),
        FmMenuItem::sep(),
        FmMenuItem::action(4, "\u{E8C8}", "Copy path", "", false, true),
        FmMenuItem::action(5, "\u{E946}", "Properties", "", false, true),
    ];
    let _ = &mut items;
    let acc_cr = COLORREF(((accent >> 16) & 0xFF) | (accent & 0xFF00) | ((accent & 0xFF) << 16));
    let Some(id) = show_animated_menu(frame, dark, acc_cr, anchor, items) else { return };
    match id {
        1 => open_row(frame, &row, false),
        2 => {
            let p = PathBuf::from(&row.path);
            let pdo = crate::files::openwith::data_object_for_path(&p);
            crate::files::openwith::show_dialog(frame, &p, pdo);
        }
        3 => open_row(frame, &row, true),
        4 => {
            copy_clipboard_text(frame, &row.path);
        }
        5 => {
            let verb = to_wide_z("properties");
            let pw = to_wide_z(&row.path);
            let _ = unsafe { ShellExecuteW(None, pcw(&verb), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        }
        _ => {}
    }
}

fn create(frame: HWND) -> Option<HWND> {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Search Results"),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(frame),
            None,
            Some(inst.into()),
            None,
        )
        .ok()
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let boxed = Box::new(RefCell::new(Page::default()));
            SetWindowLongPtrW(h, GWLP_USERDATA, Box::into_raw(boxed) as isize);
            return DefWindowProcW(h, msg, wp, lp);
        }
        WM_NCDESTROY => {
            let raw = SetWindowLongPtrW(h, GWLP_USERDATA, 0) as *mut RefCell<Page>;
            if !raw.is_null() {
                drop(Box::from_raw(raw));
            }
            return DefWindowProcW(h, msg, wp, lp);
        }
        WM_ERASEBKGND => return LRESULT(1),
        MSG_RESULTS => {
            let reply = Box::from_raw(lp.0 as *mut SearchReply);
            let mut status_upd = None;
            let mut first_row = None;
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    if p.gen == reply.gen && p.active {
                        p.loading = false;
                        p.rows = reply.rows;
                        p.total = reply.total;
                        p.elapsed_ms = reply.elapsed_ms;
                        p.used_index = reply.used_index;
                        p.sel = (!p.rows.is_empty()).then_some(0);
                        first_row = p.rows.first().cloned().map(|r| (p.frame, r, p.total));
                        let msg = if p.scope_pc {
                            format!("Found {} matching items on This PC in {} ms · Esc to close", p.total, p.elapsed_ms)
                        } else {
                            format!("Found {} matching items in {} ms · Esc to close", p.total, p.elapsed_ms)
                        };
                        status_upd = Some((p.frame, msg));
                    }
                }
            }
            if let Some((frame, msg)) = status_upd {
                crate::files::app::fm_with_win(frame, |w| crate::files::app::fm_status(w, &msg, false));
            }
            if let Some((frame, row, tot)) = first_row {
                sync_details(frame, Some(&row), tot);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint(h, dc);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut changed = false;
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    if !p.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        p.tracking = true;
                    }
                    let hot = p.hits.iter().enumerate().rev().find_map(|(i, (r, _))| {
                        (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom).then_some(i)
                    });
                    if hot != p.hot {
                        p.hot = hot;
                        changed = true;
                    }
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    p.tracking = false;
                    if p.hot.take().is_some() {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            const MK_SHIFT_BIT: usize = 0x0004;
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            let horiz = (wp.0 & MK_SHIFT_BIT) != 0;
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    let step = px(60, dpi);
                    if horiz {
                        p.scroll_x = (p.scroll_x - (delta * step / 120)).clamp(0, p.max_scroll_x);
                    } else {
                        p.scroll_y = (p.scroll_y - (delta * step / 120)).max(0);
                    }
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEHWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    let step = px(60, dpi);
                    p.scroll_x = (p.scroll_x + (delta * step / 120)).clamp(0, p.max_scroll_x);
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let _ = SetFocus(Some(h));
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut action = None;
            let mut sel_sync = None;
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    let hit = p.hits.iter().rev().find_map(|(r, ht)| {
                        (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom).then(|| (*r, ht.clone()))
                    });
                    if let Some((rect, ht)) = hit {
                        match ht {
                            Hit::Row(i) => {
                                p.sel = Some(i);
                                sel_sync = p.rows.get(i).cloned().map(|r| (p.frame, r, p.total));
                            }
                            Hit::Sort(c) => {
                                if p.sort_col == c {
                                    p.sort_asc = !p.sort_asc;
                                } else {
                                    p.sort_col = c;
                                    p.sort_asc = c != SortCol::Size;
                                }
                                let (sc, sa) = (p.sort_col, p.sort_asc);
                                sort_rows(&mut p.rows, sc, sa);
                            }
                            Hit::ToggleScope => {
                                let new_pc = !p.scope_pc;
                                action = Some((p.frame, 1u8, p.root.clone(), p.query.clone(), new_pc, rect));
                            }
                            Hit::AddFilter => {
                                action = Some((p.frame, 2u8, String::new(), String::new(), false, rect));
                            }
                            Hit::RemoveChip(ch) => {
                                let next_q = remove_chip_from_query(&p.query, &ch);
                                action = Some((p.frame, 3u8, p.root.clone(), next_q, p.scope_pc, rect));
                            }
                            Hit::ClearAll => {
                                action = Some((p.frame, 4u8, String::new(), String::new(), false, rect));
                            }
                        }
                    }
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
            if let Some((frame, row, tot)) = sel_sync {
                sync_details(frame, Some(&row), tot);
            }
            if let Some((frame, kind, root, q, pc, rect)) = action {
                match kind {
                    1 => {
                        crate::files::app::fm_with_win(frame, |w| start(w, &root, &q, pc));
                    }
                    2 => {
                        let mut tl = POINT { x: rect.left, y: rect.top };
                        let mut br = POINT { x: rect.right, y: rect.bottom };
                        let _ = ClientToScreen(h, &mut tl);
                        let _ = ClientToScreen(h, &mut br);
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(frame, &mut tl);
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(frame, &mut br);
                        let r = RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y };
                        crate::files::app::fm_with_win(frame, |w| crate::files::search_ui::filter_menu(w, r));
                    }
                    3 => {
                        crate::files::app::fm_with_win(frame, |w| {
                            if q.trim().is_empty() {
                                crate::files::search_ui::fm_search_cancel(w);
                            } else {
                                let qw = to_wide_z(&q);
                                let _ = SetWindowTextW(w.search, pcw(&qw));
                                start(w, &root, &q, pc);
                            }
                        });
                    }
                    4 => {
                        crate::files::app::fm_with_win(frame, crate::files::search_ui::fm_search_cancel);
                    }
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let open = page_of(h).and_then(|c| {
                c.try_borrow().ok().and_then(|p| {
                    p.hits.iter().rev().find_map(|(r, ht)| match ht {
                        Hit::Row(i) if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom => {
                            p.rows.get(*i).cloned().map(|row| (p.frame, row))
                        }
                        _ => None,
                    })
                })
            });
            if let Some((frame, row)) = open {
                open_row(frame, &row, false);
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let menu_info = page_of(h).and_then(|c| {
                c.try_borrow_mut().ok().and_then(|mut p| {
                    let idx = p.hits.iter().rev().find_map(|(r, ht)| match ht {
                        Hit::Row(i) if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom => Some(*i),
                        _ => None,
                    })?;
                    p.sel = Some(idx);
                    p.rows.get(idx).cloned().map(|row| (p.frame, row, p.dark, p.accent))
                })
            });
            if let Some((frame, row, dark, acc)) = menu_info {
                let _ = InvalidateRect(Some(h), None, false);
                show_row_menu(h, frame, row, POINT { x, y }, dark, acc);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u32;
            let dpi = dpi_of(h);
            let row_h = px(30, dpi);
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let body_h = (rc.bottom - px(68, dpi)).max(row_h);
            let mut act = None;
            let mut sync = None;
            if let Some(cell) = page_of(h) {
                if let Ok(mut p) = cell.try_borrow_mut() {
                    let len = p.rows.len();
                    match vk {
                        0x1B /* Esc */ => act = Some((p.frame, 1u8, None)),
                        0x0D /* Enter */ => {
                            if let Some(row) = p.sel.and_then(|i| p.rows.get(i)).cloned() {
                                act = Some((p.frame, 2u8, Some(row)));
                            }
                        }
                        0x26 /* Up */ if len > 0 => {
                            let next = p.sel.map_or(0, |i| i.saturating_sub(1));
                            p.sel = Some(next);
                            let top = next as i32 * row_h;
                            if top < p.scroll_y { p.scroll_y = top; }
                            sync = p.rows.get(next).cloned().map(|r| (p.frame, r, p.total));
                        }
                        0x28 /* Down */ if len > 0 => {
                            let next = p.sel.map_or(0, |i| (i + 1).min(len - 1));
                            p.sel = Some(next);
                            let bot = (next as i32 + 1) * row_h;
                            if bot > p.scroll_y + body_h { p.scroll_y = (bot - body_h).max(0); }
                            sync = p.rows.get(next).cloned().map(|r| (p.frame, r, p.total));
                        }
                        0x24 /* Home */ if len > 0 => {
                            p.sel = Some(0);
                            p.scroll_y = 0;
                            sync = p.rows.first().cloned().map(|r| (p.frame, r, p.total));
                        }
                        0x23 /* End */ if len > 0 => {
                            let last = len - 1;
                            p.sel = Some(last);
                            p.scroll_y = ((len as i32 * row_h) - body_h).max(0);
                            sync = p.rows.get(last).cloned().map(|r| (p.frame, r, p.total));
                        }
                        _ => {}
                    }
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
            if let Some((frame, row, tot)) = sync {
                sync_details(frame, Some(&row), tot);
            }
            if let Some((frame, kind, row)) = act {
                match kind {
                    1 => { crate::files::app::fm_with_win(frame, crate::files::search_ui::fm_search_cancel); }
                    2 => if let Some(r) = row { open_row(frame, &r, false); },
                    _ => {}
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}
