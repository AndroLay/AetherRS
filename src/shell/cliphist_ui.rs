//! The Win+V panel: the clipboard history (from `cliphist`) in the bottom right corner of the pointer's screen. Enter
//! or a click on a row copies the text, gives the focus back to the previous window and sends Ctrl+V. Esc, a click
//! outside or Win+V again closes the panel. The history is never written to disk.
use super::cliphist::{ch_is_pinned, ch_items, ch_remove, ch_toggle_pin};
use super::prelude::*;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Panel width (pixels).
const CLP_W: i32 = 360;
/// Height of the title.
const CLP_HEAD: i32 = 40;
/// Height of one row.
const CLP_ROW: i32 = 44;
/// Rows shown at once; the arrow keys scroll to the others.
const CLP_VIS: usize = 8;
/// Pause before Ctrl+V is sent, so that the target window can become active again.
const CLP_PASTE_MS: u32 = 120;
/// Id of the timer (without a window) that sends Ctrl+V.
const CLP_PASTE_ID: usize = 0x5C50;
/// Dark-mode fallback background COLORREF (#202020); active palette colors come from `PALETTE`.
const CLP_BG: u32 = 0x0020_2020;

static CLP_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static CLP_PREV: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static CLP_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static CLP_SEL_IDX: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static CLP_TOP: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static CLP_ITEMS: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Win+V: opens the panel, or closes it when it is open.
pub fn clp_toggle() {
    if !CLP_WND.get().0.is_null() {
        clp_close();
        return;
    }
    clp_open();
}

/// Opens the panel in the bottom right corner of the pointer's work area and asks for the keyboard focus.
fn clp_open() {
    let items = ch_items();
    let hi = HI.get();
    // SAFETY: GetForegroundWindow has no conditions; this window will receive Ctrl+V.
    CLP_PREV.set(unsafe { GetForegroundWindow() });
    CLP_SEL_IDX.set(0);
    CLP_TOP.set(0);
    *CLP_ITEMS.borrow_mut() = items;
    if !CLP_REG.get() {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(clp_proc);
        wc.hInstance = hi;
        // SAFETY: IDC_ARROW is a system cursor.
        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = cur;
        }
        wc.lpszClassName = w!("AetherRSClipPanel");
        // SAFETY: wc lives during the call.
        CLP_REG.set(unsafe { RegisterClassExW(&wc) } != 0);
    }
    let rows = CLP_ITEMS.borrow().len().clamp(1, CLP_VIS) as i32;
    let height = CLP_HEAD + rows * CLP_ROW + 8;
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
    let (x, y) = (r.right - CLP_W - 12, r.bottom - height - 12);
    // SAFETY: the class AetherRSClipPanel is registered; a top-level window without a parent.
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("AetherRSClipPanel"),
            w!(""),
            WS_POPUP,
            x,
            y,
            CLP_W,
            height,
            None,
            None,
            Some(hi),
            None,
        )
    }) else {
        return;
    };
    CLP_WND.set(hwnd);
    // 1.1.5: Exclude Clipboard History popup from screen sharing / capture tools (Zoom, Teams, Discord, OBS).
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::WDA_EXCLUDEFROMCAPTURE,
        );
    }
    // Apply Windows 11 DWM rounded corners so the Win+V popup matches the shell design language.
    unsafe {
        let pref = aether_core::corners::dwm();
        let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
        aether_core::motion::popup_show(hwnd, true, 12);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Closes the panel. The pointer is cleared first, so that the WM_ACTIVATE sent by DestroyWindow doesn't do it again.
fn clp_close() {
    let wnd = CLP_WND.get();
    if wnd.0.is_null() {
        return;
    }
    CLP_WND.set(HWND(std::ptr::null_mut()));
    // SAFETY: wnd is the panel window made by clp_open.
    let _ = unsafe { DestroyWindow(wnd) };
}

/// Moves the selection by `delta` and scrolls the list when it leaves the visible part.
fn clp_move(delta: isize) {
    let n = CLP_ITEMS.borrow().len();
    if n == 0 {
        return;
    }
    let cur = CLP_SEL_IDX.get() as isize;
    let next = (cur + delta).clamp(0, n as isize - 1) as usize;
    CLP_SEL_IDX.set(next);
    let top = CLP_TOP.get();
    if next < top {
        CLP_TOP.set(next);
    } else if next >= top + CLP_VIS {
        CLP_TOP.set(next + 1 - CLP_VIS);
    }
    clp_repaint();
}

/// Deletes entry `idx` from the history and the panel. The selection stays valid; an empty panel closes.
fn clp_delete(idx: usize) {
    let text = {
        let mut items = CLP_ITEMS.borrow_mut();
        if idx >= items.len() {
            return;
        }
        items.remove(idx)
    };
    ch_remove(&text);
    let n = CLP_ITEMS.borrow().len();
    if n == 0 {
        clp_close();
        return;
    }
    let sel = idx.min(n - 1);
    let mut top = CLP_TOP.get();
    if sel < top {
        top = sel;
    }
    if top + CLP_VIS > n {
        top = n.saturating_sub(CLP_VIS);
    }
    CLP_SEL_IDX.set(sel);
    CLP_TOP.set(top);
    clp_repaint();
}

/// Asks for a WM_PAINT when the panel is still open.
fn clp_repaint() {
    let wnd = CLP_WND.get();
    if !wnd.0.is_null() {
        // SAFETY: wnd is the panel window, still alive.
        let _ = unsafe { InvalidateRect(Some(wnd), None, true) };
    }
}

/// Copies entry `idx` and pastes it: focus goes to the previous window while the panel is still in the foreground,
/// the panel closes, and Ctrl+V is sent after a short pause.
fn clp_pick(idx: usize) {
    let text = CLP_ITEMS.borrow().get(idx).cloned();
    if let Some(text) = text {
        if clp_set_clipboard(&text) {
            let prev = CLP_PREV.get();
            if !prev.0.is_null() {
                // SAFETY: the panel is in the foreground, so the shell may move the focus to the target window.
                let _ = unsafe { SetForegroundWindow(prev) };
            }
            clp_close();
            // SAFETY: a timer without a window; its callback runs from the shell thread's message queue.
            unsafe { SetTimer(None, CLP_PASTE_ID, CLP_PASTE_MS, Some(clp_paste_timer)) };
            return;
        }
    }
    clp_close();
}

/// One-time timer callback: stops the timer, then sends Ctrl+V.
unsafe extern "system" fn clp_paste_timer(_h: HWND, _m: u32, id: usize, _t: u32) {
    // SAFETY: id is the timer set by clp_pick.
    let _ = unsafe { KillTimer(None, id) };
    clp_send_ctrl_v();
}

/// Sends Ctrl+V. dwExtraInfo = W12_KBSIG, so that the keyboard hook leaves this input alone.
pub(super) fn clp_send_ctrl_v() {
    let keys: [(u16, KEYBD_EVENT_FLAGS); 4] = [
        (VK_CONTROL.0, KEYBD_EVENT_FLAGS(0)),
        (b'V' as u16, KEYBD_EVENT_FLAGS(0)),
        (b'V' as u16, KEYEVENTF_KEYUP),
        (VK_CONTROL.0, KEYEVENTF_KEYUP),
    ];
    // SAFETY: INPUT is zeroed and every field in use is filled in below.
    let mut inp: [INPUT; 4] = unsafe { std::mem::zeroed() };
    for (slot, &(vk, flags)) in inp.iter_mut().zip(keys.iter()) {
        slot.r#type = INPUT_KEYBOARD;
        slot.Anonymous.ki.wVk = VIRTUAL_KEY(vk);
        slot.Anonymous.ki.dwFlags = flags;
        slot.Anonymous.ki.dwExtraInfo = W12_KBSIG;
    }
    // SAFETY: inp holds four complete keyboard INPUTs.
    unsafe { SendInput(&inp, std::mem::size_of::<INPUT>() as i32) };
}

/// Alias used by `ch_paste_plain_text_now` (`Win+Shift+V`) to place plain text on the clipboard.
pub(super) fn clp_set_plain_clipboard(text: &str) -> bool {
    clp_set_clipboard(text)
}

/// Writes text to the clipboard as CF_UNICODETEXT. The memory is freed when it could not be handed over.
pub(super) fn clp_set_clipboard(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the memory is allocated, filled, unlocked and handed to the clipboard; on failure it is freed.
    unsafe {
        let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
            return false;
        };
        let p = GlobalLock(hg) as *mut u16;
        if p.is_null() {
            let _ = GlobalFree(Some(hg));
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(hg);
        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(Some(hg));
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hg.0))).is_ok();
        let _ = CloseClipboard();
        if !ok {
            let _ = GlobalFree(Some(hg));
        }
        ok
    }
}

/// The panel's window procedure: drawing, arrows/Enter/Esc, clicks, and closing when it loses the focus.
unsafe extern "system" fn clp_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            clp_paint(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                clp_close();
            } else if vk == VK_RETURN.0 {
                clp_pick(CLP_SEL_IDX.get());
            } else if vk == VK_UP.0 {
                clp_move(-1);
            } else if vk == VK_DOWN.0 {
                clp_move(1);
            } else if vk == VK_DELETE.0 {
                clp_delete(CLP_SEL_IDX.get());
            } else if vk == b'P' as u16 {
                let idx = CLP_SEL_IDX.get();
                let target = CLP_ITEMS.borrow().get(idx).cloned();
                if let Some(text) = target {
                    ch_toggle_pin(&text);
                    let updated = ch_items();
                    let next_sel = updated.iter().position(|x| x == &text).unwrap_or(0);
                    *CLP_ITEMS.borrow_mut() = updated;
                    CLP_SEL_IDX.set(next_sel);
                    let top = CLP_TOP.get();
                    if next_sel < top {
                        CLP_TOP.set(next_sel);
                    } else if next_sel >= top + CLP_VIS {
                        CLP_TOP.set(next_sel + 1 - CLP_VIS);
                    }
                    clp_repaint();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(h, &mut rc);
            let w = rc.right.max(1);
            // Header "Clear" button on the top-right clears all unpinned entries.
            if y < CLP_HEAD && x >= w - 76 && !CLP_ITEMS.borrow().is_empty() {
                super::cliphist::ch_clear();
                *CLP_ITEMS.borrow_mut() = ch_items();
                CLP_SEL_IDX.set(0);
                CLP_TOP.set(0);
                clp_repaint();
                return LRESULT(0);
            }
            if y >= CLP_HEAD {
                let idx = CLP_TOP.get() + ((y - CLP_HEAD) / CLP_ROW) as usize;
                let len = CLP_ITEMS.borrow().len();
                if idx < len {
                    // Per-row Delete (×) button at right edge
                    if x >= w - 34 {
                        clp_delete(idx);
                    // Per-row Pin (★) button right beside Delete
                    } else if x >= w - 62 {
                        let target = CLP_ITEMS.borrow().get(idx).cloned();
                        if let Some(text) = target {
                            ch_toggle_pin(&text);
                            let updated = ch_items();
                            let next_sel = updated.iter().position(|it| it == &text).unwrap_or(0);
                            *CLP_ITEMS.borrow_mut() = updated;
                            CLP_SEL_IDX.set(next_sel);
                            clp_repaint();
                        }
                    } else {
                        clp_pick(idx);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // WA_INACTIVE: the panel lost the focus (a click outside, or the focus went to the target window).
            if wp.0 & 0xFFFF == WA_INACTIVE as usize {
                clp_close();
            }
            LRESULT(0)
        }
        // SAFETY: the arguments are passed on as the system gave them.
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

/// Direct2D + DirectWrite + Mica renderer for the Win+V clipboard history popup (adaptive `PALETTE`).
fn clp_paint(h: HWND) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    let mut wr: RECT = unsafe { std::mem::zeroed() };
    let dc = unsafe { BeginPaint(h, &mut ps) };
    unsafe {
        let _ = GetClientRect(h, &mut rc);
        let _ = GetWindowRect(h, &mut wr);
    }
    let w = (rc.right - rc.left).max(1);
    let ht = (rc.bottom - rc.top).max(1);
    let Some(rt) = RT.borrow().as_ref().cloned() else {
        unsafe { let _ = EndPaint(h, &ps); }
        return;
    };
    ensure_mem(w, ht);
    let br = RECT { left: 0, top: 0, right: w, bottom: ht };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        unsafe { let _ = EndPaint(h, &ps); }
        return;
    }

    let p = *PALETTE.borrow();
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&p.panel));
    }
    mica_begin(h, &wr);
    surface(0.0, 0.0, w as f32, ht as f32, 0.0, p.panel);

    let items = CLP_ITEMS.borrow();
    let top = CLP_TOP.get();
    let cur = CLP_SEL_IDX.get();
    text(
        "Clipboard history",
        TF_SS.borrow().as_ref(),
        14.0,
        0.0,
        (w - 84) as f32,
        CLP_HEAD as f32,
        p.sub,
        1.0,
    );
    if !items.is_empty() {
        fill_rr((w - 72) as f32, 6.0, (w - 10) as f32, (CLP_HEAD - 6) as f32, 6.0, p.chip, 0.85);
        text(
            "Clear",
            TF_XS.borrow().as_ref(),
            (w - 60) as f32,
            0.0,
            (w - 14) as f32,
            CLP_HEAD as f32,
            p.text,
            1.0,
        );
    }
    if items.is_empty() {
        text(
            "No history yet. Copy some text first.",
            TF_S.borrow().as_ref(),
            14.0,
            CLP_HEAD as f32,
            (w - 14) as f32,
            (CLP_HEAD + CLP_ROW) as f32,
            p.sub,
            1.0,
        );
    }
    for (i, raw) in items.iter().enumerate().skip(top).take(CLP_VIS) {
        let y0 = (CLP_HEAD + ((i - top) as i32) * CLP_ROW) as f32;
        let pinned = ch_is_pinned(raw);
        let row_fg = if i == cur {
            fill_rr(8.0, y0 + 2.0, (w - 8) as f32, y0 + CLP_ROW as f32 - 2.0, 8.0, p.accent, 0.92);
            p.accent_ink
        } else {
            fill_rr(8.0, y0 + 2.0, (w - 8) as f32, y0 + CLP_ROW as f32 - 2.0, 8.0, p.chip, 0.45);
            p.text
        };
        let clean: String = raw
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(120)
            .collect::<String>()
            .trim()
            .to_string();
        text(
            &clean,
            TF_S.borrow().as_ref(),
            16.0,
            y0,
            (w - 68) as f32,
            y0 + CLP_ROW as f32,
            row_fg,
            1.0,
        );
        // Clickable Pin (★) and Delete (×) buttons right on every row.
        let pin_c = if pinned { rgba(250, 204, 21, 1.0) } else { row_fg };
        text(
            if pinned { "\u{2605}" } else { "\u{2606}" },
            TF_S.borrow().as_ref(),
            (w - 58) as f32,
            y0,
            (w - 36) as f32,
            y0 + CLP_ROW as f32,
            pin_c,
            if pinned { 1.0 } else { 0.65 },
        );
        text(
            "\u{00D7}",
            TF_S.borrow().as_ref(),
            (w - 30) as f32,
            y0,
            (w - 10) as f32,
            y0 + CLP_ROW as f32,
            row_fg,
            0.78,
        );
    }
    drop(items);

    let hr = unsafe { rt.EndDraw(None, None) };
    if let Err(e) = hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
        }
    }
    unsafe {
        let _ = BitBlt(dc, 0, 0, w, ht, Some(MEMDC.get()), 0, 0, SRCCOPY);
        let _ = EndPaint(h, &ps);
    }
}
