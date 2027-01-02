//! The "This PC" page: drives and connected devices as cards with a usage bar, in the look of AetherRS.
//!
//! It lies over the Windows view of the same place, which stays loaded underneath, so history, tabs and the
//! address bar work as everywhere else. Any other view than Tiles (Details, List, icons) shows the Windows
//! list again, as does the split view.

use aether_core::uia::{self, Item, Role};
use std::ffi::c_void;
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, DeleteObject, EndPaint, InvalidateRect, UpdateWindow, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_VCENTER, HGDIOBJ,
    PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{FOLDERID_ComputerFolder, ILIsEqual, SHGetKnownFolderIDList};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::files::chrome::{self, area};
use crate::files::places::tree;
use crate::files::state::{FmWin, Node};

const CLASS: PCWSTR = w!("AetherRSFilesThisPC");
const MSG_ITEMS: u32 = WM_APP + 1;
const MSG_MENU: u32 = WM_APP + 2;
const MSG_OPEN: u32 = WM_APP + 3;
/// Windows' name for the Tiles view, the one This PC opens with.
const FVM_TILE: i32 = 6;

#[derive(Clone)]
pub(crate) struct Place {
    pub label: String,
    pub path: Option<String>,
    pub pidl: Option<Vec<u8>>,
    /// (used, total) bytes.
    pub space: Option<(u64, u64)>,
    pub glyph: &'static str,
    /// HICON owned by the cache, 0 = draw the glyph.
    pub icon: isize,
    pub removable: bool,
}

/// The last list read, so the page is filled the moment it opens.
static CACHE: Mutex<Vec<Place>> = Mutex::new(Vec::new());

fn cache() -> std::sync::MutexGuard<'static, Vec<Place>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Page {
    items: Vec<Place>,
    sel: Option<usize>,
    hot: Option<usize>,
    scroll: i32,
    dark: bool,
    accent: u32,
    tracking: bool,
}

/// Whether `h` is such a page.
pub(crate) fn is_page(h: HWND) -> bool {
    // SAFETY: plain window questions.
    unsafe { GetParent(h) }.ok().and_then(find) == Some(h)
}

fn page_of(h: HWND) -> Option<&'static std::cell::RefCell<Page>> {
    // SAFETY: set in WM_NCCREATE, cleared in WM_NCDESTROY; only this window's thread uses it.
    unsafe { (GetWindowLongPtrW(h, GWLP_USERDATA) as *const std::cell::RefCell<Page>).as_ref() }
}

fn find(frame: HWND) -> Option<HWND> {
    // SAFETY: plain window query.
    unsafe { FindWindowExW(Some(frame), None, CLASS, PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())
}

fn visible(frame: HWND) -> Option<HWND> {
    // SAFETY: plain window query; the style is read because the frame itself may be hidden.
    find(frame).filter(|h| unsafe { GetWindowLongPtrW(*h, GWL_STYLE) } as u32 & WS_VISIBLE.0 != 0)
}

fn wanted(w: &FmWin) -> bool {
    use std::sync::atomic::Ordering;
    let Some(t) = usize::try_from(w.tabs.active).ok().and_then(|i| w.tab.get(i)).filter(|_| w.tabs.n > 0) else { return false };
    if t.cur.is_null() || t.eb.is_none() || t.filter.flat.load(Ordering::Relaxed) || crate::files::view::filter::active(t) || crate::files::search::results::active(w.h) {
        return false;
    }
    if !matches!(w.view_mode, 0 | FVM_TILE) || crate::files::win::visible_pair(w).is_some() || crate::files::win::is_dialog() {
        return false;
    }
    // SAFETY: the PIDL is freed after the comparison.
    unsafe {
        let Ok(pc) = SHGetKnownFolderIDList(&FOLDERID_ComputerFolder, 0, None) else { return false };
        let same = ILIsEqual(t.cur, pc).as_bool();
        windows::Win32::System::Com::CoTaskMemFree(Some(pc as *const c_void));
        same
    }
}

/// Part of `fm_layout`: put the page over `view` when This PC is open. True = the Windows view is covered.
pub(crate) fn layout(w: &FmWin, view: RECT) -> bool {
    if !wanted(w) {
        if let Some(h) = find(w.h) {
            // SAFETY: our child window.
            let _ = unsafe { ShowWindow(h, SW_HIDE) };
        }
        return false;
    }
    let was = visible(w.h);
    let Some(h) = find(w.h).or_else(|| create(w.h)) else { return false };
    if let Some(p) = page_of(h) {
        let mut p = p.borrow_mut();
        (p.dark, p.accent) = (w.dark, chrome::accent_rgb(w.accent));
        if was.is_none() {
            p.items = cache().clone();
            (p.sel, p.hot, p.scroll) = (None, None, 0);
        }
    }
    // SAFETY: our child window; the focus follows only when the file view had it.
    unsafe {
        let flags = SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_SHOWWINDOW;
        let _ = SetWindowPos(h, Some(HWND_TOP), view.left, view.top, view.right - view.left, view.bottom - view.top, flags);
        let _ = InvalidateRect(Some(h), None, false);
    }
    if was.is_none() {
        load(h);
    }
    true
}

/// The place or the view mode changed: lay out again when the page has to appear or go.
pub(crate) fn sync(w: &mut FmWin) {
    if wanted(w) != visible(w.h).is_some() {
        crate::files::asks::layout(w);
    }
}

/// Give the page the keyboard instead of the covered Windows view. False = it isn't shown.
pub(crate) fn focus(any_child: HWND) -> bool {
    // SAFETY: plain window queries, focus within our own window.
    unsafe {
        let Some(h) = visible(GetAncestor(any_child, GA_ROOT)) else { return false };
        let _ = SetFocus(Some(h));
    }
    true
}

/// F5, or a drive was plugged in or removed.
pub(crate) fn refresh(frame: HWND) {
    if let Some(h) = visible(frame) {
        load(h);
    }
}

/// Update colors live when the user switches dark/light or accent theme.
pub(crate) fn set_theme(frame: HWND, dark: bool, accent: COLORREF) {
    if let Some(h) = find(frame) {
        if let Some(p) = page_of(h) {
            let mut p = p.borrow_mut();
            (p.dark, p.accent) = (dark, chrome::accent_rgb(accent));
        }
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

/// Lists on their way to the page that asked.
static LISTS: aether_core::sync::Mailbox<Vec<Place>> = aether_core::sync::Mailbox::new();

/// Read the drives on a worker thread: a sleeping disk or a missing network drive can take seconds.
fn load(h: HWND) {
    let h = h.0 as isize;
    let _ = std::thread::Builder::new().name("this-pc".into()).spawn(move || {
        // SAFETY: COM for this thread only.
        unsafe {
            let com = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED).is_ok();
            if let Err(list) = LISTS.post_raw(h, MSG_ITEMS, 0, tree::places()) {
                free_icons(&list);
            }
            if com {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    });
}

fn free_icons(list: &[Place]) {
    for p in list.iter().filter(|p| p.icon != 0) {
        // SAFETY: made by `places` for this list only.
        let _ = unsafe { DestroyIcon(HICON(p.icon as *mut c_void)) };
    }
}

fn create(frame: HWND) -> Option<HWND> {
    // SAFETY: class registration (repeats are refused harmlessly) and a child window on this thread.
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("This PC"), WS_CHILD | WS_CLIPSIBLINGS, 0, 0, 0, 0, Some(frame), None, Some(inst.into()), None).ok()
    }
}

// ---------------------------------------------------------------- layout

pub(crate) struct Grid {
    pub cards: Vec<RECT>,
    /// (text, rectangle) of the section titles.
    pub heads: Vec<(&'static str, RECT)>,
    pub height: i32,
    pub cols: usize,
}

/// Cards in rows as wide as the page allows, drives first. Pure, so it can be tested.
pub(crate) fn grid(width: i32, drives: usize, others: usize, dpi: i32) -> Grid {
    let d = |v: i32| v * dpi / 96;
    let (pad, gap, min_w, h, head) = (d(16), d(10), d(236), d(84), d(34));
    let room = (width - 2 * pad).max(d(120));
    let cols = ((room + gap) / (min_w + gap)).max(1);
    let cw = ((room - gap * (cols - 1)) / cols).min(d(380));
    let mut g = Grid { cards: Vec::new(), heads: Vec::new(), height: 0, cols: cols as usize };
    let mut y = d(8);
    for (title, n) in [("Devices and drives", drives), ("Other places", others)] {
        if n == 0 {
            continue;
        }
        g.heads.push((title, RECT { left: pad, top: y, right: width - pad, bottom: y + head }));
        y += head;
        for i in 0..n as i32 {
            let (c, r) = (i % cols, i / cols);
            let (x, top) = (pad + c * (cw + gap), y + r * (h + gap));
            g.cards.push(RECT { left: x, top, right: x + cw, bottom: top + h });
        }
        y += (n as i32 + cols - 1) / cols * (h + gap) + d(6);
    }
    g.height = y + d(8);
    g
}

/// Where an arrow key leads from card `at`; `drives` cards come first, then the other section.
pub(crate) fn step(at: Option<usize>, key: u16, cols: usize, drives: usize, total: usize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    let Some(i) = at else { return Some(0) };
    let (from, to) = if i < drives { (0, drives) } else { (drives, total) };
    Some(match key {
        0x25 => i.saturating_sub(1),
        0x27 => (i + 1).min(total - 1),
        0x24 => 0,
        0x23 => total - 1,
        0x26 if i - from >= cols => i - cols,
        // Up from the first row of the lower section: the last row above it.
        0x26 if from > 0 => (((from - 1) / cols) * cols + (i - from) % cols).min(from - 1),
        0x28 if i + cols < to => i + cols,
        0x28 if (i - from) / cols < (to - from - 1) / cols => to - 1,
        0x28 if to < total => (to + (i - from) % cols).min(total - 1),
        _ => i,
    })
}

fn is_drive(p: &Place) -> bool {
    p.space.is_some() || p.path.as_deref().is_some_and(|x| x.len() <= 3)
}

fn dpi_of(h: HWND) -> i32 {
    // SAFETY: valid window.
    unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) }.max(96) as i32
}

fn client(h: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: local rect.
    let _ = unsafe { GetClientRect(h, &mut r) };
    r
}

fn grid_of(h: HWND, p: &Page) -> Grid {
    let drives = p.items.iter().filter(|x| is_drive(x)).count();
    grid(client(h).right, drives, p.items.len() - drives, dpi_of(h))
}

fn hit(h: HWND, p: &Page, lp: LPARAM) -> Option<usize> {
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32 + p.scroll);
    grid_of(h, p).cards.iter().position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
}

// ---------------------------------------------------------------- drawing

fn size(b: u64) -> String {
    crate::widget_logic::size_text(b)
}

fn paint(h: HWND, p: &Page) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: a paint on our own window; every font is deleted below.
    unsafe {
        let dc = BeginPaint(h, &mut ps);
        let rc = client(h);
        if let Some(sf) = chrome::Surface::new(rc.right, rc.bottom) {
            draw(h, p, sf.dc, rc);
            let _ = BitBlt(dc, 0, 0, rc.right, rc.bottom, Some(sf.dc), 0, 0, SRCCOPY);
        }
        let _ = EndPaint(h, &ps);
    }
}

fn draw(h: HWND, p: &Page, dc: windows::Win32::Graphics::Gdi::HDC, rc: RECT) {
    let c = chrome::pal(p.dark);
    let dpi = dpi_of(h);
    let d = |v: i32| v * dpi / 96;
    let fonts = [
        chrome::font_w(dpi, 10, "Segoe UI Variable Text", 600),
        chrome::font_w(dpi, 9, "Segoe UI Variable Text", 600),
        chrome::font(dpi, 8, "Segoe UI Variable Small"),
        chrome::font(dpi, 22, "Segoe Fluent Icons"),
    ];
    let [f_head, f_name, f_sub, f_icon] = fonts;
    let left = DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS;
    chrome::fill(dc, &rc, c.card);
    let g = grid_of(h, p);
    for (t, r) in &g.heads {
        let r = RECT { top: r.top - p.scroll, bottom: r.bottom - p.scroll, ..*r };
        chrome::text(dc, &r, t, c.text, f_head, left);
    }
    // SAFETY: plain window query.
    let focused = unsafe { GetFocus() } == h;
    for (i, (it, r)) in p.items.iter().zip(&g.cards).enumerate() {
        let r = RECT { top: r.top - p.scroll, bottom: r.bottom - p.scroll, ..*r };
        if r.bottom < 0 || r.top > rc.bottom {
            continue;
        }
        let on = p.sel == Some(i);
        let hot = p.hot == Some(i);
        let edge = if on {
            chrome::blend(c.card_line, p.accent, if focused { 1.0 } else { 0.55 })
        } else if hot {
            chrome::blend(c.card_line, c.sub, 0.45)
        } else {
            c.card_line
        };
        chrome::round_fill(dc, &r, d(10), edge);
        let w = if on { d(2).max(2) } else { 1 };
        let inner = RECT { left: r.left + w, top: r.top + w, right: r.right - w, bottom: r.bottom - w };
        let base = if on { chrome::blend(c.raised, p.accent, 0.14) } else { c.raised };
        chrome::round_fill(dc, &inner, d(10) - w, if hot { chrome::blend(base, c.text, 0.07) } else { base });
        let ic = d(40);
        let (ix, iy) = (r.left + d(14), (r.top + r.bottom - ic) / 2);
        if it.icon != 0 {
            // SAFETY: the icon lives in the cache.
            let _ = unsafe { DrawIconEx(dc, ix, iy, HICON(it.icon as *mut c_void), ic, ic, 0, None, DI_NORMAL) };
        } else {
            let gr = RECT { left: ix, top: iy, right: ix + ic, bottom: iy + ic };
            chrome::text(dc, &gr, it.glyph, p.accent, f_icon, DT_CENTER | DT_VCENTER);
        }
        let (x0, x1) = (ix + ic + d(14), r.right - d(14));
        let line = |a: i32, b: i32| RECT { left: x0, top: r.top + d(a), right: x1, bottom: r.top + d(b) };
        let Some((used, total)) = it.space.filter(|s| s.1 > 0) else {
            chrome::text(dc, &line(18, 38), &it.label, c.text, f_name, left);
            let what = if is_drive(it) { "No disk inside, or not connected" } else { "Device or online place" };
            chrome::text(dc, &line(42, 62), what, c.sub, f_sub, left);
            continue;
        };
        chrome::text(dc, &line(11, 31), &it.label, c.text, f_name, left);
        let bar = line(37, 43);
        chrome::round_fill(dc, &bar, d(3), chrome::blend(c.raised, c.text, 0.16));
        let part = (used as f64 / total as f64).clamp(0.0, 1.0);
        let fill_c = if part >= 0.90 { 0xE5484D } else if part >= 0.80 { 0xE59838 } else { p.accent };
        let fill = RECT { right: (bar.left + (((bar.right - bar.left) as f64 * part) as i32).max(d(6))).min(bar.right), ..bar };
        chrome::round_fill(dc, &fill, d(3), fill_c);
        chrome::text(dc, &line(50, 70), &format!("{} free of {}", size(total - used), size(total)), c.sub, f_sub, left);
    }
    if p.items.is_empty() {
        let cy = rc.bottom / 2;
        chrome::text(dc, &RECT { left: d(16), top: cy - d(42), right: rc.right - d(16), bottom: cy - d(6) }, "\u{E7F4}", c.dim, f_icon, DT_CENTER | DT_VCENTER);
        chrome::text(dc, &RECT { left: d(16), top: cy, right: rc.right - d(16), bottom: cy + d(24) }, "Looking for drives\u{2026}", c.sub, f_name, DT_CENTER | DT_VCENTER);
    }
    // Slim vertical scrollbar when drive cards exceed viewport height.
    if let Some((thumb_y, thumb_h)) = aether_core::ScrollbarMetrics::compute_i32(
        d(8),
        (rc.bottom - d(16)).max(d(20)),
        rc.bottom,
        g.height,
        p.scroll,
        d(24),
    ) {
        let tw = d(4).max(3);
        let sb_r = RECT { left: rc.right - d(4) - tw, top: d(8), right: rc.right - d(4), bottom: rc.bottom - d(8) };
        chrome::round_fill(dc, &sb_r, tw / 2, chrome::blend(c.card, c.card_line, 0.45));
        chrome::round_fill(
            dc,
            &RECT { left: sb_r.left, top: thumb_y, right: sb_r.right, bottom: thumb_y + thumb_h },
            tw / 2,
            chrome::blend(c.dim, c.sub, 0.35),
        );
    }
    let one = |(i, r): (usize, &RECT)| {
        let r = RECT { top: r.top - p.scroll, bottom: r.bottom - p.scroll, ..*r };
        let on = p.sel == Some(i);
        Item { focused: on && focused, ..Item::new(i as i32 + 1, Role::Choice(on), area(&r)) }
    };
    uia::present(h, false, 0.0, 1.0, || grid_of(h, p).cards.iter().enumerate().map(one).collect());
    for f in fonts {
        // SAFETY: created above.
        let _ = unsafe { DeleteObject(HGDIOBJ(f.0)) };
    }
}

// ---------------------------------------------------------------- input

fn scroll_to(h: HWND, p: &mut Page, y: i32) {
    let max = (grid_of(h, p).height - client(h).bottom).max(0);
    p.scroll = y.clamp(0, max);
}

fn select(h: HWND, p: &mut Page, i: Option<usize>) {
    p.sel = i;
    if let Some(r) = i.and_then(|i| grid_of(h, p).cards.get(i).copied()) {
        let (gap, view) = (dpi_of(h) * 12 / 96, client(h).bottom);
        if r.top - gap < p.scroll {
            scroll_to(h, p, if i == Some(0) { 0 } else { r.top - gap });
        } else if r.bottom + gap > p.scroll + view {
            scroll_to(h, p, r.bottom + gap - view);
        }
    }
}

/// Open card `i`; the page state is not in use while File Explorer navigates.
fn open(h: HWND, i: usize, tab: bool) {
    let Some(it) = page_of(h).and_then(|p| p.borrow().items.get(i).cloned()) else { return };
    // SAFETY: plain window query.
    let frame = unsafe { GetAncestor(h, GA_ROOT) };
    crate::files::asks::open_place(frame, it.path, it.pidl, tab);
}

fn menu(h: HWND, i: usize, at: POINT) {
    let Some(it) = page_of(h).and_then(|p| p.borrow().items.get(i).cloned()) else { return };
    let n = Node {
        index: -1,
        label: it.label,
        path: it.path,
        pidl: it.pidl,
        has_children: false,
        expanded: false,
        removable: it.removable,
        is_pc: false,
        is_network: false,
    };
    // SAFETY: plain window query.
    let frame = unsafe { GetAncestor(h, GA_ROOT) };
    crate::files::asks::place_menu(h, frame, n, at);
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "places::this_pc::wnd_proc",
        || unsafe { wnd_proc_inner(h, m, wp, lp) },
        || unsafe { DefWindowProcW(h, m, wp, lp) },
    )
}

unsafe fn wnd_proc_inner(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_NCCREATE {
        SetWindowLongPtrW(h, GWLP_USERDATA, Box::into_raw(Box::new(std::cell::RefCell::new(Page::default()))) as isize);
        return DefWindowProcW(h, m, wp, lp);
    }
    if m == MSG_ITEMS {
        let Some(list) = LISTS.take(h, lp) else { return LRESULT(0) };
        let old = std::mem::replace(&mut *cache(), list.clone());
        // Every page of this process that still shows the old icons gets the new list before they are freed.
        let mut at = HWND::default();
        let frame_class = crate::wide::to_wide_z(crate::files::state::CLASS_FRAME);
        while let Ok(top) = FindWindowExW(None, Some(at), crate::wide::pcw(&frame_class), PCWSTR::null()) {
            at = top;
            let mut pid = 0;
            GetWindowThreadProcessId(top, Some(&mut pid));
            let Some(page) = find(top).filter(|_| pid == std::process::id()) else { continue };
            if let Some(Ok(mut p)) = page_of(page).map(|p| p.try_borrow_mut()) {
                let keep = p.sel.and_then(|i| p.items.get(i)).map(|x| x.label.clone());
                p.items = list.clone();
                p.sel = keep.and_then(|k| p.items.iter().position(|x| x.label == k));
                p.hot = None;
                let y = p.scroll;
                scroll_to(page, &mut p, y);
            }
            let _ = InvalidateRect(Some(page), None, false);
        }
        free_icons(&old);
        return LRESULT(0);
    }
    let Some(cell) = page_of(h) else { return DefWindowProcW(h, m, wp, lp) };
    let Ok(mut p) = cell.try_borrow_mut() else { return DefWindowProcW(h, m, wp, lp) };
    let redraw = || {
        let _ = InvalidateRect(Some(h), None, false);
    };
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            paint(h, &p);
            return LRESULT(0);
        }
        WM_SIZE => {
            let y = p.scroll;
            scroll_to(h, &mut p, y);
            redraw();
        }
        WM_SETFOCUS | WM_KILLFOCUS => redraw(),
        WM_GETDLGCODE => return LRESULT((DLGC_WANTARROWS | DLGC_WANTCHARS) as isize),
        WM_MOUSEMOVE => {
            if !p.tracking {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                p.tracking = TrackMouseEvent(&mut t).is_ok();
            }
            let i = hit(h, &p, lp);
            if i != p.hot {
                p.hot = i;
                redraw();
            }
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            (p.tracking, p.hot) = (false, None);
            redraw();
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let i = hit(h, &p, lp);
            p.sel = i;
            drop(p);
            let _ = SetFocus(Some(h));
            redraw();
            let _ = UpdateWindow(h);
        }
        WM_LBUTTONDBLCLK | WM_MBUTTONUP => {
            if let Some(i) = hit(h, &p, lp) {
                let _ = PostMessageW(Some(h), MSG_OPEN, WPARAM(i), LPARAM((m == WM_MBUTTONUP) as isize));
            }
        }
        WM_RBUTTONUP => {
            if let Some(i) = hit(h, &p, lp) {
                let _ = PostMessageW(Some(h), MSG_MENU, WPARAM(i), lp);
            }
        }
        WM_MOUSEWHEEL => {
            let y = p.scroll - ((wp.0 >> 16) as u16 as i16 as i32) * dpi_of(h) / 96;
            scroll_to(h, &mut p, y);
            redraw();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let key = wp.0 as u16;
            let shift = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) < 0;
            match key {
                0x23..=0x28 => {
                    let cols = grid_of(h, &p).cols;
                    let drives = p.items.iter().filter(|x| is_drive(x)).count();
                    let to = step(p.sel, key, cols, drives, p.items.len());
                    select(h, &mut p, to);
                    redraw();
                }
                0x0D => {
                    if let Some(i) = p.sel {
                        let _ = PostMessageW(Some(h), MSG_OPEN, WPARAM(i), LPARAM(0));
                    }
                }
                0x5D | 0x79 if key == 0x5D || shift => {
                    if let Some((i, r)) = p.sel.and_then(|i| Some((i, *grid_of(h, &p).cards.get(i)?))) {
                        let (x, y) = (r.left + 40, (r.top + r.bottom) / 2 - p.scroll);
                        let _ = PostMessageW(Some(h), MSG_MENU, WPARAM(i), LPARAM((x & 0xFFFF | y << 16) as isize));
                    }
                }
                _ => return DefWindowProcW(h, m, wp, lp),
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            // A letter goes to that drive.
            if let Some(ch) = char::from_u32(wp.0 as u32).filter(|c| c.is_alphanumeric()) {
                let ch = ch.to_ascii_uppercase();
                let first = |s: &str| s.chars().next().is_some_and(|c| c.to_ascii_uppercase() == ch);
                let i = p.items.iter().position(|x| x.path.as_deref().is_some_and(first)).or_else(|| p.items.iter().position(|x| first(&x.label)));
                if i.is_some() {
                    select(h, &mut p, i);
                    redraw();
                }
            }
            return LRESULT(0);
        }
        MSG_OPEN | MSG_MENU => {
            drop(p);
            if m == MSG_OPEN {
                open(h, wp.0, lp.0 != 0);
            } else {
                menu(h, wp.0, POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 });
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            drop(p);
            let ptr = SetWindowLongPtrW(h, GWLP_USERDATA, 0) as *mut std::cell::RefCell<Page>;
            drop(Box::from_raw(ptr));
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_stay_inside_and_apart() {
        for dpi in [96, 144, 192] {
            for width in [150, 420, 800, 1300, 2600] {
                let w = width * dpi / 96;
                let g = grid(w, 5, 2, dpi);
                assert_eq!((g.cards.len(), g.heads.len()), (7, 2));
                for (i, a) in g.cards.iter().enumerate() {
                    assert!(a.left >= 0 && a.right <= w && a.bottom <= g.height, "{width} at {dpi}");
                    for b in &g.cards[i + 1..] {
                        assert!(a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top);
                    }
                }
            }
        }
        assert!(grid(800, 0, 0, 96).cards.is_empty());
    }

    #[test]
    fn arrow_keys() {
        let (l, u, r, dn, end) = (0x25, 0x26, 0x27, 0x28, 0x23);
        // Two rows of three (the second holds two), then two more places.
        let go = |at: usize, k| step(Some(at), k, 3, 5, 7).unwrap();
        assert_eq!(step(None, dn, 3, 5, 7), Some(0));
        assert_eq!(step(None, dn, 3, 0, 0), None);
        assert_eq!((go(0, l), go(0, u), go(0, r), go(0, dn)), (0, 0, 1, 3));
        assert_eq!((go(2, dn), go(3, dn), go(4, dn)), (4, 5, 6));
        assert_eq!((go(5, u), go(6, u), go(4, u), go(6, r), go(0, end)), (3, 4, 1, 6, 6));
    }
}
