//! The emoji panel (Win+. and Win+;): a grid in the bottom right corner of the pointer's screen, with category tabs
//! above it. Typing searches all categories (Indonesian and English words). Tab (or a click on a tab) changes the
//! category; Backspace deletes a letter; Esc clears the search, then closes. Enter or a click copies the emoji, gives
//! the focus back to the previous window and sends Ctrl+V. A click outside or the same shortcut closes the panel.
//! Glyphs are drawn in color by Direct2D with Segoe UI Emoji; without a target GDI draws them in one color.

mod data;

use std::cell::RefCell;
use aether_core::uia::{Item, Role};
use aether_shell_rt::drawing::{D2D, make_format};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::{HI, screen_at};
use data::{EMO_CATS, EMO_ITEMS, EmoItem};

/// Columns and rows of the grid; at most COLS * ROWS emoji are visible at once.
const EMO_COLS: usize = 8;
const EMO_ROWS: usize = 8;
const EMO_MAX_SHOWN: usize = EMO_COLS * EMO_ROWS;
/// Longest query (characters).
const EMO_QUERY_MAX: usize = 32;
/// Size of a cell and the panel's margin. All lengths are for a screen of 96 DPI; `px` makes them fit the real one.
const EMO_CELL: i32 = 44;
const EMO_PAD: i32 = 8;
/// Height of the title and of the tabs.
const EMO_HEAD: i32 = 32;
const EMO_TAB_H: i32 = 40;
/// Top of the grid (below title and tabs).
const EMO_GRID_Y: i32 = EMO_HEAD + EMO_TAB_H;
const EMO_W: i32 = EMO_PAD * 2 + EMO_COLS as i32 * EMO_CELL;
const EMO_H: i32 = EMO_GRID_Y + EMO_ROWS as i32 * EMO_CELL + EMO_PAD;
/// Em height of the glyph font.
const EMO_FONT_H: i32 = 24;

/// Colors as 0x00BBGGRR: those of the shell, or of a contrast theme.
struct Colors {
    bg: u32,
    fg: u32,
    dim: u32,
    /// Behind the selected emoji and the active tab.
    sel: u32,
    tab: u32,
}

impl Colors {
    fn now() -> Self {
        use aether_core::contrast::bgr;
        let (light, p) = (LIGHT.get(), *PALETTE.borrow());
        let accent = [p.accent.b, p.accent.g, p.accent.r].iter().fold(0, |n, c| n << 8 | (c.clamp(0.0, 1.0) * 255.0).round() as u32);
        let pick = |on_light, on_dark| if light { on_light } else { on_dark };
        Self {
            bg: bgr(pick(0x00F6_F4F4, 0x0020_2020), |c| c.ground),
            fg: bgr(pick(0x001A_1A1A, 0x00FF_FFFF), |c| c.ink),
            dim: bgr(pick(0x0060_6060, 0x00A0_A0A0), |c| c.ink),
            sel: bgr(accent, |c| c.mark),
            tab: bgr(pick(0x00DC_DADA, 0x0040_4040), |c| c.mark),
        }
    }
}

thread_local! {
    /// How much larger the screen of the panel shows things than at 96 DPI.
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
}

/// A length on the real screen.
fn px(dip: i32) -> i32 {
    (dip as f32 * SCALE.get()).round() as i32
}

static EMO_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static EMO_PREV: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static EMO_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// The selected cell in the list on screen.
static EMO_SEL_IDX: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
/// The active category (index into EMO_CATS); only used without a query.
static EMO_CAT: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
/// The query; empty = show the active category.
static EMO_QUERY: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

/// Access to the query (a RefCell in a SyncCell, used from the window procedure).
fn emo_qcell() -> &'static RefCell<String> {
    &EMO_QUERY
}

/// Win+. / Win+;: opens the panel, or closes it when it is open.
pub fn emo_toggle() {
    if !EMO_WND.get().0.is_null() {
        emo_close();
        return;
    }
    emo_open();
}

/// Opens the panel in the bottom right corner of the pointer's work area and asks for the keyboard focus.
fn emo_open() {
    let hi = HI.get();
    // SAFETY: GetForegroundWindow has no conditions; this window will receive Ctrl+V.
    EMO_PREV.set(unsafe { GetForegroundWindow() });
    EMO_SEL_IDX.set(0);
    EMO_CAT.set(0);
    emo_qcell().borrow_mut().clear();
    if !EMO_REG.get() {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(emo_proc);
        wc.hInstance = hi;
        // SAFETY: IDC_ARROW is a system cursor.
        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = cur;
        }
        wc.lpszClassName = w!("AetherRSEmojiPanel");
        // SAFETY: wc lives during the call.
        EMO_REG.set(unsafe { RegisterClassExW(&wc) } != 0);
    }
    let mut pt = POINT::default();
    // SAFETY: pt is a POINT that lives during the call.
    let _ = unsafe { GetCursorPos(&mut pt) };
    let (screen, scale) = screen_at(pt);
    SCALE.set(scale);
    let r = screen.rcWork;
    let (x, y) = (r.right - px(EMO_W + 12), r.bottom - px(EMO_H + 12));
    // SAFETY: the class AetherRSEmojiPanel is registered; a top-level window without a parent.
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("AetherRSEmojiPanel"),
            w!(""),
            WS_POPUP,
            x,
            y,
            px(EMO_W),
            px(EMO_H),
            None,
            None,
            Some(hi),
            None,
        )
    }) else {
        return;
    };
    EMO_WND.set(hwnd);
    // SAFETY: hwnd was just made above and nothing else uses it yet.
    unsafe {
        aether_core::motion::popup_show(hwnd, true, 12);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Closes the panel. The pointer is cleared first, so that the WM_ACTIVATE sent by DestroyWindow doesn't do it again.
fn emo_close() {
    let wnd = EMO_WND.get();
    if wnd.0.is_null() {
        return;
    }
    EMO_WND.set(HWND(std::ptr::null_mut()));
    // SAFETY: wnd is the panel window made by emo_open.
    let _ = unsafe { DestroyWindow(wnd) };
}

/// Asks for a WM_PAINT when the panel is still open.
fn emo_repaint() {
    let wnd = EMO_WND.get();
    if !wnd.0.is_null() {
        // SAFETY: wnd is the panel window, still alive.
        let _ = unsafe { InvalidateRect(Some(wnd), None, true) };
    }
}

/// The emoji on screen: the active category without a query, or the results from every category.
fn emo_visible() -> Vec<&'static EmoItem> {
    let cat = EMO_CAT.get();
    let q: String = emo_qcell().borrow().clone();
    EMO_ITEMS
        .iter()
        .filter(|it| {
            if q.is_empty() {
                it.cat == cat
            } else {
                it.ch.contains(q.as_str()) || it.kw.contains(q.as_str())
            }
        })
        .take(EMO_MAX_SHOWN)
        .collect()
}

/// Adds a character to the query (lower case, at most EMO_QUERY_MAX). Control characters (Backspace, Tab, Enter, Esc)
/// and surrogates are ignored: WM_KEYDOWN handles them, or they aren't valid.
fn emo_query_add(code: u32) {
    emo_query_edit(|q| crate::text_edit::typed("emoji", q, code as u16, EMO_QUERY_MAX));
}

/// Edit the query; the grid starts again at its first result. True = the key was for the text.
fn emo_query_edit(edit: impl FnOnce(&mut String) -> bool) -> bool {
    let (used, new) = {
        let mut q = emo_qcell().borrow_mut();
        let old = q.clone();
        let used = edit(&mut q);
        if q.chars().any(char::is_uppercase) {
            *q = q.to_lowercase();
        }
        (used, *q != old)
    };
    if new {
        EMO_SEL_IDX.set(0);
        emo_repaint();
    }
    used
}

/// Clears the query. False when it was empty already (Esc then closes the panel).
fn emo_query_clear() -> bool {
    let cleared = {
        let mut q = emo_qcell().borrow_mut();
        let had = !q.is_empty();
        q.clear();
        had
    };
    if cleared {
        EMO_SEL_IDX.set(0);
    }
    cleared
}

/// Goes to category `cat` (wraps around) and clears the query.
fn emo_set_cat(cat: usize) {
    emo_qcell().borrow_mut().clear();
    EMO_CAT.set(cat % EMO_CATS.len());
    EMO_SEL_IDX.set(0);
    emo_repaint();
}

/// Moves the selection by one cell left/right (dx) or up/down (dy), within the grid and the emoji on screen.
fn emo_move(dx: isize, dy: isize) {
    let n = emo_visible().len();
    if n == 0 {
        return;
    }
    let cur = EMO_SEL_IDX.get().min(n - 1);
    let col = ((cur % EMO_COLS) as isize + dx).clamp(0, EMO_COLS as isize - 1) as usize;
    let row = ((cur / EMO_COLS) as isize + dy).clamp(0, EMO_ROWS as isize - 1) as usize;
    EMO_SEL_IDX.set((row * EMO_COLS + col).min(n - 1));
    emo_repaint();
}

/// The tab at client point (x, y), when it is in the row of tabs.
fn emo_tab_at(x: i32, y: i32) -> Option<usize> {
    if x < EMO_PAD || y < EMO_HEAD || y >= EMO_GRID_Y {
        return None;
    }
    let col = ((x - EMO_PAD) / EMO_CELL) as usize;
    (col < EMO_CATS.len()).then_some(col)
}

/// The cell (in the list on screen) at client point (x, y), when it is inside the grid.
fn emo_cell_at(x: i32, y: i32) -> Option<usize> {
    if x < EMO_PAD || y < EMO_GRID_Y {
        return None;
    }
    let col = ((x - EMO_PAD) / EMO_CELL) as usize;
    let row = ((y - EMO_GRID_Y) / EMO_CELL) as usize;
    if col >= EMO_COLS || row >= EMO_ROWS {
        return None;
    }
    Some(row * EMO_COLS + col)
}

/// Copies emoji `pos` of the list on screen and pastes it: focus goes to the previous window while the panel is still
/// in the foreground, the panel closes, and Ctrl+V is sent after a short pause. Without such an emoji the panel stays
/// open.
fn emo_pick(pos: usize) {
    let items = emo_visible();
    let Some(item) = items.get(pos) else {
        return;
    };
    // Both need the panel in the foreground: only then may the shell give the focus to the other window.
    crate::features::clipboard::paste_text(item.ch, EMO_PREV.get());
    emo_close();
}

/// The panel's window procedure: drawing, arrows/Enter/Esc, clicks, and closing when it loses the focus.
unsafe extern "system" fn emo_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            emo_paint(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            // The arrows move in the grid; everything else about the text works as in other boxes.
            let grid = [VK_LEFT.0, VK_RIGHT.0, 0x23, 0x24].contains(&vk);
            if !grid && emo_query_edit(|q| crate::text_edit::key("emoji", q, vk, EMO_QUERY_MAX)) {
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                // Esc: clear the query first; when it is empty, close the panel.
                if emo_query_clear() {
                    emo_repaint();
                } else {
                    emo_close();
                }
            } else if vk == VK_RETURN.0 {
                emo_pick(EMO_SEL_IDX.get());
            } else if vk == VK_TAB.0 {
                aether_core::walk::took();
                // SAFETY: a plain question about the keyboard.
                let back = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
                emo_set_cat(EMO_CAT.get() + if back { EMO_CATS.len() - 1 } else { 1 });
            } else if vk == VK_LEFT.0 {
                emo_move(-1, 0);
            } else if vk == VK_RIGHT.0 {
                emo_move(1, 0);
            } else if vk == VK_UP.0 {
                emo_move(0, -1);
            } else if vk == VK_DOWN.0 {
                emo_move(0, 1);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let dip = |v: isize| ((v & 0xFFFF) as u16 as i16 as f32 / SCALE.get()) as i32;
            let (x, y) = (dip(lp.0), dip(lp.0 >> 16));
            if let Some(cat) = emo_tab_at(x, y) {
                emo_set_cat(cat);
            } else if let Some(pos) = emo_cell_at(x, y) {
                emo_pick(pos);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            emo_query_add(wp.0 as u32);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // WA_INACTIVE: the panel lost the focus (a click outside, or the focus went to the target window).
            if wp.0 & 0xFFFF == WA_INACTIVE as usize {
                emo_close();
            }
            LRESULT(0)
        }
        // SAFETY: the arguments are passed on as the system gave them.
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

/// The tab of a category, and the cell of an emoji, in pixels.
fn emo_tab(i: usize) -> RECT {
    let x = EMO_PAD + i as i32 * EMO_CELL;
    RECT { left: px(x), top: px(EMO_HEAD), right: px(x + EMO_CELL), bottom: px(EMO_GRID_Y) }
}

fn emo_cell(i: usize) -> RECT {
    let (x, y) = (EMO_PAD + (i % EMO_COLS) as i32 * EMO_CELL, EMO_GRID_Y + (i / EMO_COLS) as i32 * EMO_CELL);
    RECT { left: px(x), top: px(y), right: px(x + EMO_CELL), bottom: px(y + EMO_CELL) }
}

fn area(r: RECT) -> [f32; 4] {
    [r.left, r.top, r.right, r.bottom].map(|v| v as f32)
}

/// What a screen reader hears: it knows the names of emoji itself.
fn emo_places(items: &[&EmoItem], cat: usize, by_cat: bool) -> Vec<Item> {
    let tabs = EMO_CATS.iter().enumerate().map(|(i, c)| Item::new(i as i32 + 1, Role::Tab(by_cat && i == cat), area(emo_tab(i))).called(c.name));
    let sel = EMO_SEL_IDX.get();
    let cells = items.iter().enumerate().map(|(i, it)| {
        let item = Item::new(100 + i as i32, Role::Button, area(emo_cell(i)));
        Item { name: it.ch.into(), fixed: true, focused: i == sel, ..item }
    });
    tabs.chain(cells).collect()
}

fn emo_font(high: i32, face: PCWSTR) -> HFONT {
    // SAFETY: plain numbers and the name of a font; the caller deletes it.
    unsafe {
        CreateFontW(
            -px(high),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            face,
        )
    }
}

/// Draws background, title (category or search), tabs and the grid with the selected cell. Every GDI object is
/// deleted before EndPaint.
fn emo_paint(h: HWND) {
    // SAFETY: PAINTSTRUCT and RECT are zeroed and filled by the system; BeginPaint and EndPaint are a pair below.
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    let items = emo_visible();
    let cat = EMO_CAT.get().min(EMO_CATS.len() - 1);
    let query = emo_qcell().borrow().clone();
    let col = Colors::now();
    aether_core::uia::begin();
    unsafe {
        let dc = BeginPaint(h, &mut ps);
        let _ = GetClientRect(h, &mut rc);
        let bg = CreateSolidBrush(COLORREF(col.bg));
        let sel = CreateSolidBrush(COLORREF(col.sel));
        let tab_on = CreateSolidBrush(COLORREF(col.tab));
        let _ = FillRect(dc, &rc, bg);
        let _ = SetBkMode(dc, TRANSPARENT);
        let words = emo_font(12, w!("Segoe UI"));
        let old = SelectObject(dc, HGDIOBJ(words.0));
        let title_text = if query.is_empty() {
            crate::lang::tr(EMO_CATS[cat].name).into_owned()
        } else {
            crate::lang::tr(&format!("Search: {} ({} results)", query, items.len())).into_owned()
        };
        let title_rect = RECT { left: px(EMO_PAD + 4), top: 0, right: rc.right - px(EMO_PAD), bottom: px(EMO_HEAD) };
        emo_draw(dc, &title_text, title_rect, col.dim, DT_LEFT.0);
        aether_core::ime::here(title_rect.left as f32, title_rect.top as f32, title_rect.bottom as f32);
        aether_core::uia::wrote(&title_text, area(title_rect));

        let font = emo_font(EMO_FONT_H, w!("Segoe UI Emoji"));
        SelectObject(dc, HGDIOBJ(font.0));

        // The row of tabs; none is highlighted during a search. The emoji (tabs and cells) are collected and drawn
        // after all GDI highlights: in color by Direct2D, or in one color by GDI when that fails.
        let mut glyphs: Vec<(&str, RECT)> = Vec::with_capacity(EMO_CATS.len() + EMO_MAX_SHOWN);
        for (i, c) in EMO_CATS.iter().enumerate() {
            let tab = emo_tab(i);
            if i == cat && query.is_empty() {
                let _ = FillRect(dc, &tab, tab_on);
            }
            glyphs.push((c.icon, tab));
        }

        if items.is_empty() {
            let r = RECT { left: px(EMO_PAD), top: px(EMO_GRID_Y), right: rc.right - px(EMO_PAD), bottom: px(EMO_GRID_Y + EMO_CELL) };
            let none = crate::lang::tr("No results");
            emo_draw(dc, &none, r, col.dim, DT_CENTER.0);
            aether_core::uia::wrote(&none, area(r));
        }

        let cur = EMO_SEL_IDX.get();
        for (i, it) in items.iter().enumerate() {
            let cell = emo_cell(i);
            if i == cur {
                let r = RECT { left: cell.left + px(2), top: cell.top + px(2), right: cell.right - px(2), bottom: cell.bottom - px(2) };
                let _ = FillRect(dc, &r, sel);
            }
            glyphs.push((it.ch, cell));
        }

        if !emo_draw_color(dc, rc, &glyphs, col.fg) {
            for (s, r) in &glyphs {
                emo_draw(dc, s, *r, col.fg, DT_CENTER.0);
            }
        }

        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(words.0));
        let _ = DeleteObject(HGDIOBJ(bg.0));
        let _ = DeleteObject(HGDIOBJ(sel.0));
        let _ = DeleteObject(HGDIOBJ(tab_on.0));
        let _ = EndPaint(h, &ps);
    }
    aether_shell_rt::win::tell(h, || emo_places(&items, cat, query.is_empty()));
}

/// Draws color emoji with Direct2D (`D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`) into `dc`. `client` is the window's
/// client area (the `BindDC` rectangle). False when the target, brush, format or EndDraw fails; the caller then draws
/// with GDI.
fn emo_draw_color(dc: HDC, client: RECT, glyphs: &[(&str, RECT)], ink: u32) -> bool {
    use windows::Win32::Graphics::Direct2D::Common::*;
    use windows::Win32::Graphics::Direct2D::*;
    use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    let Some(d2d) = D2D.borrow().as_ref().cloned() else { return false };
    let Some(fmt) = make_format("Segoe UI Emoji", px(EMO_FONT_H) as f32, DWRITE_FONT_WEIGHT_NORMAL, true) else {
        return false;
    };
    let p = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, // as in create_target: without the GPU
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let Ok(rt) = (unsafe { d2d.CreateDCRenderTarget(&p) }) else { return false };
    // For the few signs without colors of their own.
    let part = |by: u32| (ink >> by & 0xFF) as f32 / 255.0;
    let ink = D2D1_COLOR_F { r: part(0), g: part(8), b: part(16), a: 1.0 };
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&ink, None) }) else { return false };
    if unsafe { rt.BindDC(dc, &client) }.is_err() {
        return false;
    }
    let b: &ID2D1Brush = &brush;
    unsafe {
        rt.BeginDraw();
        for (s, r) in glyphs {
            let units: Vec<u16> = s.encode_utf16().collect();
            let lay = D2D_RECT_F {
                left: r.left as f32,
                top: r.top as f32,
                right: r.right as f32,
                bottom: r.bottom as f32,
            };
            rt.DrawText(
                &units,
                &fmt,
                &lay as *const D2D_RECT_F,
                b,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        rt.EndDraw(None, None).is_ok()
    }
}

/// Draws one line of text in `rc`. `align` is DT_LEFT or DT_CENTER.
fn emo_draw(dc: HDC, s: &str, mut rc: RECT, col: u32, align: u32) {
    let mut buf: Vec<u16> = s.encode_utf16().collect();
    let fmt = DRAW_TEXT_FORMAT(align | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_NOPREFIX.0);
    // SAFETY: dc is a valid HDC from BeginPaint; buf and rc live during the call.
    unsafe {
        let _ = SetTextColor(dc, COLORREF(col));
        let _ = DrawTextW(dc, &mut buf, &mut rc, fmt);
    }
}
