//! Modern Win+V Clipboard History panel — Windows 11 polish with Notes-grade cards,
//! live search, category filters (All / Pinned / Text / Images / Links), relative timestamps,
//! Paste as Plain Text, Pin, Clear unpinned, and bounded RAM-only storage.
use super::cliphist::{
    ch_clear_unpinned, ch_entries, ch_remove_id, ch_toggle_pin_id, ClipEntry, ClipKind,
};
use super::prelude::*;
use windows::Win32::Graphics::Gdi::{
    StretchDIBits, BITMAPINFO, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};

const CLP_W: i32 = 412;
const CLP_H: i32 = 508;
const CLP_TOP_AREA: i32 = 114; // Header (38) + Search (36) + Filter pills (34) + gap
const CLP_CARD_H: i32 = 82;
const CLP_GAP: i32 = 8;
const CLP_PASTE_MS: u32 = 120;
const CLP_PASTE_ID: usize = 0x5C50;

const FILT_ALL: u8 = 0;
const FILT_PIN: u8 = 1;
const FILT_TEXT: u8 = 2;
const FILT_IMG: u8 = 3;
const FILT_LINK: u8 = 4;

static CLP_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static CLP_PREV: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static CLP_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static CLP_SEL_IDX: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static CLP_SCROLL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CLP_FILTER: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(FILT_ALL));
static CLP_QUERY: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static CLP_ITEMS: SyncCell<RefCell<Vec<ClipEntry>>> = SyncCell::new(RefCell::new(Vec::new()));
static CLP_HOV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

fn refresh_filtered() {
    let filt = CLP_FILTER.get();
    let q = CLP_QUERY.borrow().trim().to_ascii_lowercase();
    let all = ch_entries();
    let filtered: Vec<ClipEntry> = all
        .into_iter()
        .filter(|e| {
            let f_ok = match filt {
                FILT_PIN => e.pinned,
                FILT_TEXT => matches!(e.kind, ClipKind::Text | ClipKind::Code),
                FILT_IMG => e.kind == ClipKind::Image,
                FILT_LINK => e.kind == ClipKind::Link,
                _ => true,
            };
            f_ok && (q.is_empty() || e.text.to_ascii_lowercase().contains(&q))
        })
        .collect();
    let len = filtered.len();
    *CLP_ITEMS.borrow_mut() = filtered;
    if len == 0 {
        CLP_SEL_IDX.set(0);
        CLP_SCROLL.set(0);
    } else if CLP_SEL_IDX.get() >= len {
        CLP_SEL_IDX.set(len - 1);
    }
    clamp_scroll();
}

fn max_scroll() -> i32 {
    let n = CLP_ITEMS.borrow().len() as i32;
    let content_h = (n * (CLP_CARD_H + CLP_GAP)).max(0);
    let view_h = CLP_H - CLP_TOP_AREA - 32;
    (content_h - view_h).max(0)
}

fn clamp_scroll() {
    CLP_SCROLL.set(CLP_SCROLL.get().clamp(0, max_scroll()));
}

/// Win+V: opens the panel, or closes it when it is open.
pub fn clp_toggle() {
    if !CLP_WND.get().0.is_null() {
        clp_close();
        return;
    }
    clp_open();
}

fn clp_open() {
    let hi = HI.get();
    CLP_PREV.set(unsafe { GetForegroundWindow() });
    CLP_SEL_IDX.set(0);
    CLP_SCROLL.set(0);
    CLP_FILTER.set(FILT_ALL);
    CLP_QUERY.borrow_mut().clear();
    refresh_filtered();

    if !CLP_REG.get() {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(clp_proc);
        wc.hInstance = hi;
        if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = cur;
        }
        wc.lpszClassName = w!("AetherRSClipPanel");
        CLP_REG.set(unsafe { RegisterClassExW(&wc) } != 0);
    }

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let hm = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    if !unsafe { GetMonitorInfoW(hm, &mut mi) }.as_bool() {
        return;
    }
    let r = mi.rcWork;
    let (x, y) = ((r.right - CLP_W - 14).max(r.left + 8), (r.bottom - CLP_H - 14).max(r.top + 8));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("AetherRSClipPanel"),
            w!(""),
            WS_POPUP,
            x,
            y,
            CLP_W,
            CLP_H,
            None,
            None,
            Some(hi),
            None,
        )
    }) else {
        return;
    };
    CLP_WND.set(hwnd);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::WDA_EXCLUDEFROMCAPTURE,
        );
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

fn clp_close() {
    let wnd = CLP_WND.get();
    if wnd.0.is_null() {
        return;
    }
    CLP_WND.set(HWND(std::ptr::null_mut()));
    let _ = unsafe { DestroyWindow(wnd) };
}

fn clp_move(delta: isize) {
    let n = CLP_ITEMS.borrow().len();
    if n == 0 {
        return;
    }
    let next = (CLP_SEL_IDX.get() as isize + delta).clamp(0, n as isize - 1) as usize;
    CLP_SEL_IDX.set(next);
    let step = CLP_CARD_H + CLP_GAP;
    let y0 = next as i32 * step;
    let view_h = CLP_H - CLP_TOP_AREA - 32;
    let sc = CLP_SCROLL.get();
    if y0 < sc {
        CLP_SCROLL.set(y0);
    } else if y0 + CLP_CARD_H > sc + view_h {
        CLP_SCROLL.set((y0 + CLP_CARD_H - view_h).max(0));
    }
    clamp_scroll();
    clp_repaint();
}

fn clp_repaint() {
    let wnd = CLP_WND.get();
    if !wnd.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(wnd), None, false) };
    }
}

fn clp_pick(idx: usize, plain_only: bool) {
    let entry = CLP_ITEMS.borrow().get(idx).cloned();
    if let Some(e) = entry {
        let ok = if !plain_only && e.kind == ClipKind::Image {
            e.img_dib.as_deref().is_some_and(clp_set_dib_clipboard)
        } else {
            clp_set_clipboard(&e.text)
        };
        if ok {
            let prev = CLP_PREV.get();
            if !prev.0.is_null() {
                let _ = unsafe { SetForegroundWindow(prev) };
            }
            clp_close();
            unsafe { SetTimer(None, CLP_PASTE_ID, CLP_PASTE_MS, Some(clp_paste_timer)) };
            return;
        }
    }
    clp_close();
}

unsafe extern "system" fn clp_paste_timer(_h: HWND, _m: u32, id: usize, _t: u32) {
    let _ = unsafe { KillTimer(None, id) };
    clp_send_ctrl_v();
}

pub(super) fn clp_send_ctrl_v() {
    let keys: [(u16, KEYBD_EVENT_FLAGS); 4] = [
        (VK_CONTROL.0, KEYBD_EVENT_FLAGS(0)),
        (b'V' as u16, KEYBD_EVENT_FLAGS(0)),
        (b'V' as u16, KEYEVENTF_KEYUP),
        (VK_CONTROL.0, KEYEVENTF_KEYUP),
    ];
    let mut inp: [INPUT; 4] = unsafe { std::mem::zeroed() };
    for (slot, &(vk, flags)) in inp.iter_mut().zip(keys.iter()) {
        slot.r#type = INPUT_KEYBOARD;
        slot.Anonymous.ki.wVk = VIRTUAL_KEY(vk);
        slot.Anonymous.ki.dwFlags = flags;
        slot.Anonymous.ki.dwExtraInfo = W12_KBSIG;
    }
    unsafe { SendInput(&inp, std::mem::size_of::<INPUT>() as i32) };
}

pub(super) fn clp_set_plain_clipboard(text: &str) -> bool {
    clp_set_clipboard(text)
}

pub(super) fn clp_set_clipboard(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else { return false };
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
        if !ok { let _ = GlobalFree(Some(hg)); }
        ok
    }
}

fn clp_set_dib_clipboard(dib: &[u8]) -> bool {
    unsafe {
        let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, dib.len()) else { return false };
        let p = GlobalLock(hg) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(hg));
            return false;
        }
        std::ptr::copy_nonoverlapping(dib.as_ptr(), p, dib.len());
        let _ = GlobalUnlock(hg);
        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(Some(hg));
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(hg.0))).is_ok();
        let _ = CloseClipboard();
        if !ok { let _ = GlobalFree(Some(hg)); }
        ok
    }
}

fn rel_time(added_ms: u64) -> String {
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let sec = now.saturating_sub(added_ms) / 1000;
    if sec < 45 {
        "Just now".into()
    } else if sec < 3600 {
        format!("{}m ago", sec / 60)
    } else {
        format!("{}h ago", sec / 3600)
    }
}

unsafe extern "system" fn clp_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            clp_paint(h);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as i32;
            CLP_SCROLL.set(CLP_SCROLL.get() - (delta / 120) * 48);
            clamp_scroll();
            clp_repaint();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let nh = if y >= CLP_TOP_AREA && y < CLP_H - 28 {
                let rel = y - CLP_TOP_AREA + CLP_SCROLL.get();
                let step = CLP_CARD_H + CLP_GAP;
                let idx = rel / step;
                if idx >= 0 && (idx as usize) < CLP_ITEMS.borrow().len() { idx } else { -1 }
            } else {
                -1
            };
            if nh != CLP_HOV.get() {
                CLP_HOV.set(nh);
                clp_repaint();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                if !CLP_QUERY.borrow().is_empty() {
                    CLP_QUERY.borrow_mut().clear();
                    refresh_filtered();
                    clp_repaint();
                } else {
                    clp_close();
                }
            } else if vk == VK_RETURN.0 {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                clp_pick(CLP_SEL_IDX.get(), shift);
            } else if vk == VK_UP.0 {
                clp_move(-1);
            } else if vk == VK_DOWN.0 {
                clp_move(1);
            } else if vk == VK_BACK.0 {
                if CLP_QUERY.borrow_mut().pop().is_some() {
                    refresh_filtered();
                    clp_repaint();
                }
            } else if vk == VK_DELETE.0 {
                if let Some(id) = CLP_ITEMS.borrow().get(CLP_SEL_IDX.get()).map(|e| e.id) {
                    ch_remove_id(id);
                    refresh_filtered();
                    clp_repaint();
                }
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wp.0 as u32) {
                if !ch.is_control() {
                    let mut q = CLP_QUERY.borrow_mut();
                    if q.len() < 48 {
                        q.push(ch);
                    }
                    drop(q);
                    refresh_filtered();
                    clp_repaint();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let w = CLP_W;
            // Header row (0..38): Clear unpinned & Close (×)
            if y < 38 {
                if x >= w - 36 {
                    clp_close();
                } else if x >= w - 122 {
                    ch_clear_unpinned();
                    refresh_filtered();
                    clp_repaint();
                }
                return LRESULT(0);
            }
            // Filter pills row (76..108)
            if (76..110).contains(&y) {
                let pills = [(FILT_ALL, 12, 54), (FILT_PIN, 58, 122), (FILT_TEXT, 126, 178), (FILT_IMG, 182, 248), (FILT_LINK, 252, 310)];
                for (f, x0, x1) in pills {
                    if x >= x0 && x <= x1 {
                        CLP_FILTER.set(f);
                        CLP_SCROLL.set(0);
                        refresh_filtered();
                        clp_repaint();
                        break;
                    }
                }
                return LRESULT(0);
            }
            // Card list area
            if y >= CLP_TOP_AREA && y < CLP_H - 28 {
                let rel = y - CLP_TOP_AREA + CLP_SCROLL.get();
                let step = CLP_CARD_H + CLP_GAP;
                let idx = (rel / step) as usize;
                let inside_y = rel % step;
                if inside_y <= CLP_CARD_H && idx < CLP_ITEMS.borrow().len() {
                    let item = CLP_ITEMS.borrow()[idx].clone();
                    // Right-side action strip on the card header/footer
                    if inside_y >= CLP_CARD_H - 28 {
                        if x >= w - 38 {
                            ch_remove_id(item.id);
                            refresh_filtered();
                            clp_repaint();
                        } else if x >= w - 68 {
                            ch_toggle_pin_id(item.id);
                            refresh_filtered();
                            clp_repaint();
                        } else if x >= w - 126 && item.kind != ClipKind::Image {
                            clp_pick(idx, true);
                        } else {
                            clp_pick(idx, false);
                        }
                    } else {
                        clp_pick(idx, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if wp.0 & 0xFFFF == WA_INACTIVE as usize {
                clp_close();
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}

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
    let mut img_blits: Vec<(RECT, Vec<u8>, i32, i32)> = Vec::new();
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&p.panel));
    }
    mica_begin(h, &wr);
    surface(0.0, 0.0, w as f32, ht as f32, 0.0, p.panel);

    // 1. Header bar
    text("Clipboard", TF_BS.borrow().as_ref(), 14.0, 8.0, (w - 130) as f32, 34.0, p.text, 1.0);
    fill_rr((w - 122) as f32, 8.0, (w - 42) as f32, 32.0, 7.0, p.chip, 0.9);
    text("Clear all", TF_XS.borrow().as_ref(), (w - 114) as f32, 8.0, (w - 44) as f32, 32.0, p.text, 0.9);
    fill_rr((w - 36) as f32, 8.0, (w - 12) as f32, 32.0, 7.0, p.chip, 0.75);
    text("\u{00D7}", TF_S.borrow().as_ref(), (w - 30) as f32, 8.0, (w - 14) as f32, 32.0, p.sub, 1.0);

    // 2. Search bar
    let q = CLP_QUERY.borrow().clone();
    fill_rr(12.0, 40.0, (w - 12) as f32, 70.0, 9.0, p.chip, 0.95);
    stroke_rr(12.0, 40.0, (w - 12) as f32, 70.0, 9.0, if !q.is_empty() { p.accent } else { p.line }, 1.0, 1.0);
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), 26.0, 55.0, 8.0, p.sub, 0.85);
    if q.is_empty() {
        text("Type to search clips, links, or notes...", TF_XS.borrow().as_ref(), 40.0, 40.0, (w - 18) as f32, 70.0, p.sub, 0.85);
    } else {
        text(&format!("{q}|"), TF_S.borrow().as_ref(), 40.0, 40.0, (w - 18) as f32, 70.0, p.text, 1.0);
    }

    // 3. Filter pills
    let filt = CLP_FILTER.get();
    for (fid, lbl, x0, x1) in [
        (FILT_ALL, "All", 12.0, 54.0),
        (FILT_PIN, "Pinned", 58.0, 122.0),
        (FILT_TEXT, "Text", 126.0, 178.0),
        (FILT_IMG, "Images", 182.0, 248.0),
        (FILT_LINK, "Links", 252.0, 310.0),
    ] {
        let on = filt == fid;
        fill_rr(x0, 78.0, x1, 104.0, 13.0, if on { p.accent } else { p.chip }, if on { 0.95 } else { 0.85 });
        text(lbl, TF_XS.borrow().as_ref(), x0 + 10.0, 78.0, x1 - 4.0, 104.0, if on { p.accent_ink } else { p.sub }, 1.0);
    }

    // 4. Scrollable Notes-grade clip cards
    let items = CLP_ITEMS.borrow();
    let sc = CLP_SCROLL.get();
    let sel = CLP_SEL_IDX.get();
    let hov = CLP_HOV.get();
    let view_top = CLP_TOP_AREA as f32;
    let view_bot = (ht - 28) as f32;
    unsafe {
        rt.PushAxisAlignedClip(&rf(0.0, view_top, w as f32, view_bot), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
    if items.is_empty() {
        fill_rr(12.0, view_top + 12.0, (w - 12) as f32, view_top + 88.0, 11.0, p.chip, 0.65);
        text(
            if q.is_empty() { "Clipboard is empty. Copy text, links, or screenshots to see them here." } else { "No clips match your filter." },
            TF_S.borrow().as_ref(),
            22.0,
            view_top + 20.0,
            (w - 22) as f32,
            view_top + 80.0,
            p.sub,
            1.0,
        );
    }
    let step = CLP_CARD_H + CLP_GAP;
    for (i, item) in items.iter().enumerate() {
        let y0 = view_top + (i as i32 * step - sc) as f32;
        let y1 = y0 + CLP_CARD_H as f32;
        if y1 < view_top - 4.0 || y0 > view_bot + 4.0 {
            continue;
        }
        let is_sel = i == sel;
        let is_hov = i as i32 == hov;
        fill_rr(12.0, y0, (w - 12) as f32, y1, 11.0, if is_sel || is_hov { p.chip_hover } else { p.chip }, 0.92);
        stroke_rr(12.0, y0, (w - 12) as f32, y1, 11.0, if is_sel { p.accent } else { p.line }, 1.0, if is_sel { 1.4 } else { 1.0 });
        if item.pinned {
            fill_rr(14.0, y0 + 10.0, 17.5, y1 - 10.0, 2.0, rgba(250, 204, 21, 0.95), 1.0);
        }

        if item.kind == ClipKind::Image {
            let thumb = RECT { left: 22, top: (y0 + 8.0) as i32, right: 112, bottom: (y1 - 26.0) as i32 };
            fill_rr(thumb.left as f32, thumb.top as f32, thumb.right as f32, thumb.bottom as f32, 6.0, p.track, 0.8);
            if let Some(dib) = &item.img_dib {
                if thumb.top >= view_top as i32 && thumb.bottom <= view_bot as i32 {
                    img_blits.push((thumb, dib.clone(), item.img_w, item.img_h));
                }
            }
            text(&item.text, TF_BS.borrow().as_ref(), 122.0, y0 + 10.0, (w - 22) as f32, y0 + 32.0, p.text, 1.0);
            text("Click card to paste image", TF_XS.borrow().as_ref(), 122.0, y0 + 30.0, (w - 22) as f32, y0 + 48.0, p.sub, 0.85);
        } else {
            let lines: Vec<&str> = item.text.lines().map(str::trim).filter(|s| !s.is_empty()).take(2).collect();
            let l1: String = lines.first().copied().unwrap_or("").chars().take(64).collect();
            let l2: String = if lines.len() > 1 {
                lines[1].chars().take(64).collect()
            } else {
                item.text.trim().chars().skip(64).take(64).collect()
            };
            text(&l1, TF_S.borrow().as_ref(), 24.0, y0 + 7.0, (w - 22) as f32, y0 + 27.0, p.text, 1.0);
            if !l2.is_empty() {
                text(&l2, TF_XS.borrow().as_ref(), 24.0, y0 + 27.0, (w - 22) as f32, y0 + 46.0, p.sub, 0.9);
            }
        }

        // Metadata + action strip at bottom of card
        let meta = format!(
            "{} · {} · {}",
            item.kind_label(),
            if item.kind == ClipKind::Image { format!("{}×{}", item.img_w, item.img_h) } else { format!("{} chars", item.text.chars().count()) },
            rel_time(item.added_ms)
        );
        text(&meta, TF_XS.borrow().as_ref(), 24.0, y1 - 24.0, (w - 134) as f32, y1 - 6.0, p.sub, 0.78);

        if item.kind != ClipKind::Image {
            fill_rr((w - 126) as f32, y1 - 24.0, (w - 72) as f32, y1 - 6.0, 5.0, p.track, 0.7);
            text("Plain", TF_XS.borrow().as_ref(), (w - 116) as f32, y1 - 24.0, (w - 74) as f32, y1 - 6.0, p.text, 0.85);
        }
        let pin_c = if item.pinned { rgba(250, 204, 21, 1.0) } else { p.sub };
        text(if item.pinned { "\u{2605}" } else { "\u{2606}" }, TF_S.borrow().as_ref(), (w - 64) as f32, y1 - 26.0, (w - 40) as f32, y1 - 4.0, pin_c, 1.0);
        text("\u{00D7}", TF_S.borrow().as_ref(), (w - 34) as f32, y1 - 26.0, (w - 14) as f32, y1 - 4.0, p.sub, 0.85);
    }
    unsafe { rt.PopAxisAlignedClip(); }
    drop(items);

    // Footer tip bar
    fill_rr(0.0, view_bot, w as f32, ht as f32, 0.0, p.chip, 0.55);
    text("Enter: Paste · Shift+Enter: Plain text · RAM-only", TF_XS.borrow().as_ref(), 14.0, view_bot + 4.0, (w - 14) as f32, ht as f32, p.sub, 0.82);

    let hr = unsafe { rt.EndDraw(None, None) };
    if let Err(e) = hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
        }
    }
    unsafe {
        // Blit any visible image clip thumbnails cleanly onto MEMDC before presenting
        for (dst, dib, iw, ih) in img_blits {
            if dib.len() >= 40 {
                let bmi = dib.as_ptr() as *const BITMAPINFO;
                let hdr_sz = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
                let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]) as usize;
                let bits_off = (hdr_sz + clr_used * 4).min(dib.len());
                if bits_off < dib.len() {
                    let _ = StretchDIBits(
                        MEMDC.get(),
                        dst.left,
                        dst.top,
                        dst.right - dst.left,
                        dst.bottom - dst.top,
                        0,
                        0,
                        iw,
                        ih,
                        Some(dib.as_ptr().add(bits_off).cast()),
                        bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
            }
        }
        let _ = BitBlt(dc, 0, 0, w, ht, Some(MEMDC.get()), 0, 0, SRCCOPY);
        let _ = EndPaint(h, &ps);
    }
}
