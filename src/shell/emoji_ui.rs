//! The emoji panel (Win+. and Win+;): a grid in the bottom right corner of the pointer's screen, with category tabs
//! above it. Typing searches all categories (Indonesian and English words). Tab (or a click on a tab) changes the
//! category; Backspace deletes a letter; Esc clears the search, then closes. Enter or a click copies the emoji, gives
//! the focus back to the previous window and sends Ctrl+V. A click outside or the same shortcut closes the panel.
//! Glyphs are drawn in color by Direct2D with Segoe UI Emoji; without a target GDI draws them in one color.
use super::cliphist_ui::{clp_send_ctrl_v, clp_set_clipboard};
use super::emoji_data::{EmoItem, EMO_CATS, EMO_ITEMS};
use super::prelude::*;
use std::cell::RefCell;

/// Columns and rows of the grid; at most COLS * ROWS emoji are visible at once.
const EMO_COLS: usize = 8;
const EMO_ROWS: usize = 8;
const EMO_MAX_SHOWN: usize = EMO_COLS * EMO_ROWS;
/// Longest query (characters).
const EMO_QUERY_MAX: usize = 32;
/// Size of a cell and the panel's margin (pixels).
const EMO_CELL: i32 = 44;
const EMO_PAD: i32 = 8;
/// Height of the title and of the tabs.
const EMO_HEAD: i32 = 32;
const EMO_TAB_H: i32 = 40;
/// Top of the grid (below title and tabs).
const EMO_GRID_Y: i32 = EMO_HEAD + EMO_TAB_H;
const EMO_W: i32 = EMO_PAD * 2 + EMO_COLS as i32 * EMO_CELL;
const EMO_H: i32 = EMO_GRID_Y + EMO_ROWS as i32 * EMO_CELL + EMO_PAD;
/// Pause before Ctrl+V is sent, as in the clipboard panel.
const EMO_PASTE_MS: u32 = 120;
/// Id of the timer (without a window) that sends Ctrl+V.
const EMO_PASTE_ID: usize = 0x5C51;
/// COLORREF values (0x00BBGGRR), the same as in the clipboard panel.
const EMO_BG: u32 = 0x0020_2020;
const EMO_SEL: u32 = 0x00D4_7800;
const EMO_FG: u32 = 0x00FF_FFFF;
const EMO_DIM: u32 = 0x00A0_A0A0;
/// Background of the active tab.
const EMO_TAB_ON: u32 = 0x0040_4040;
/// Em height of the glyph font (negative = character height).
const EMO_FONT_H: i32 = -24;
/// Size of the color emoji font (Direct2D, DIP at 96 DPI = pixels); the same as `EMO_FONT_H`.
const EMO_GLYPH_PX: f32 = 24.0;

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
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    // SAFETY: mi has cbSize set and lives during the call.
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let r = mi.rcWork;
    let (x, y) = (r.right - EMO_W - 12, r.bottom - EMO_H - 12);
    // SAFETY: the class AetherRSEmojiPanel is registered; a top-level window without a parent.
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("AetherRSEmojiPanel"),
            w!(""),
            WS_POPUP,
            x,
            y,
            EMO_W,
            EMO_H,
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
    if clp_set_clipboard(item.ch) {
        let prev = EMO_PREV.get();
        if !prev.0.is_null() {
            // SAFETY: the panel is in the foreground, so the shell may move the focus to the target window.
            let _ = unsafe { SetForegroundWindow(prev) };
        }
        emo_close();
        // SAFETY: a timer without a window; its callback runs from the shell thread's message queue.
        unsafe { SetTimer(None, EMO_PASTE_ID, EMO_PASTE_MS, Some(emo_paste_timer)) };
        return;
    }
    emo_close();
}

/// One-time timer callback: stops the timer, then sends Ctrl+V.
unsafe extern "system" fn emo_paste_timer(_h: HWND, _m: u32, id: usize, _t: u32) {
    // SAFETY: id is the timer set by emo_pick.
    let _ = unsafe { KillTimer(None, id) };
    clp_send_ctrl_v();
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
                emo_set_cat(EMO_CAT.get() + 1);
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
            let x = (lp.0 & 0xFFFF) as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i32;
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

/// Draws background, title (category or search), tabs and the grid with the selected cell. Every GDI object is
/// deleted before EndPaint.
fn emo_paint(h: HWND) {
    // SAFETY: PAINTSTRUCT and RECT are zeroed and filled by the system; BeginPaint and EndPaint are a pair below.
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    let items = emo_visible();
    let cat = EMO_CAT.get().min(EMO_CATS.len() - 1);
    let query = emo_qcell().borrow().clone();
    unsafe {
        let dc = BeginPaint(h, &mut ps);
        let _ = GetClientRect(h, &mut rc);
        let bg = CreateSolidBrush(COLORREF(EMO_BG));
        let sel = CreateSolidBrush(COLORREF(EMO_SEL));
        let tab_on = CreateSolidBrush(COLORREF(EMO_TAB_ON));
        let _ = FillRect(dc, &rc, bg);
        let _ = SetBkMode(dc, TRANSPARENT);
        let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
        let title_text = if query.is_empty() {
            EMO_CATS[cat].name.to_string()
        } else {
            format!("Search: {} ({} results)", query, items.len())
        };
        let title_rect = RECT { left: EMO_PAD + 4, top: 0, right: rc.right - EMO_PAD, bottom: EMO_HEAD };
        emo_draw(dc, &title_text, title_rect, EMO_DIM, DT_LEFT.0);

        let font = CreateFontW(
            EMO_FONT_H,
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
            w!("Segoe UI Emoji"),
        );
        SelectObject(dc, HGDIOBJ(font.0));

        // The row of tabs; none is highlighted during a search. The emoji (tabs and cells) are collected and drawn
        // after all GDI highlights: in color by Direct2D, or in one color by GDI when that fails.
        let mut glyphs: Vec<(&str, RECT)> = Vec::with_capacity(EMO_CATS.len() + EMO_MAX_SHOWN);
        for (i, c) in EMO_CATS.iter().enumerate() {
            let x0 = EMO_PAD + i as i32 * EMO_CELL;
            let tab = RECT { left: x0, top: EMO_HEAD, right: x0 + EMO_CELL, bottom: EMO_GRID_Y };
            if i == cat && query.is_empty() {
                let _ = FillRect(dc, &tab, tab_on);
            }
            glyphs.push((c.icon, tab));
        }

        if items.is_empty() {
            let r = RECT { left: EMO_PAD, top: EMO_GRID_Y, right: rc.right - EMO_PAD, bottom: EMO_GRID_Y + EMO_CELL };
            emo_draw(dc, "No results", r, EMO_DIM, DT_CENTER.0);
        }

        let cur = EMO_SEL_IDX.get();
        for (i, it) in items.iter().enumerate() {
            let x0 = EMO_PAD + (i % EMO_COLS) as i32 * EMO_CELL;
            let y0 = EMO_GRID_Y + (i / EMO_COLS) as i32 * EMO_CELL;
            if i == cur {
                let r = RECT { left: x0 + 2, top: y0 + 2, right: x0 + EMO_CELL - 2, bottom: y0 + EMO_CELL - 2 };
                let _ = FillRect(dc, &r, sel);
            }
            let cell = RECT { left: x0, top: y0, right: x0 + EMO_CELL, bottom: y0 + EMO_CELL };
            glyphs.push((it.ch, cell));
        }

        if !emo_draw_color(dc, rc, &glyphs) {
            for (s, r) in &glyphs {
                emo_draw(dc, s, *r, EMO_FG, DT_CENTER.0);
            }
        }

        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bg.0));
        let _ = DeleteObject(HGDIOBJ(sel.0));
        let _ = DeleteObject(HGDIOBJ(tab_on.0));
        let _ = EndPaint(h, &ps);
    }
}

/// Draws color emoji with Direct2D (`D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`) into `dc`. `client` is the window's
/// client area (the `BindDC` rectangle). False when the target, brush, format or EndDraw fails; the caller then draws
/// with GDI.
fn emo_draw_color(dc: HDC, client: RECT, glyphs: &[(&str, RECT)]) -> bool {
    use windows::Win32::Graphics::Direct2D::Common::*;
    use windows::Win32::Graphics::Direct2D::*;
    use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    let Some(d2d) = D2D.borrow().as_ref().cloned() else { return false };
    let Some(fmt) = make_format("Segoe UI Emoji", EMO_GLYPH_PX, DWRITE_FONT_WEIGHT_NORMAL, true) else {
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
    let white = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let Ok(brush) = (unsafe { rt.CreateSolidColorBrush(&white, None) }) else { return false };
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
