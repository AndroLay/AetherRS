//! Live DWM Window Previews on Taskbar Hover (`71-19` / `Desktop.md §3.1`).
//! Shows up to 4 live DWM thumbnail cards side by side for a hovered running taskbar app,
//! with each window's title, click-to-focus, and a per-window close (`×`) button.
//! Every `HTHUMBNAIL` is strictly unregistered on hide/destroy (zero DWM/GPU leaks).

use super::prelude::*;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWMWA_WINDOW_CORNER_PREFERENCE, DWM_THUMBNAIL_PROPERTIES,
    DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};

const PREV_CLS: PCWSTR = w!("AetherRSTaskPreview");
const T_PREV_LEAVE: usize = 0x7B01;
const T_PREV_FIT: usize = 0x7B02;
const MAX_VISIBLE: usize = 4;
const MAX_TRACKED: usize = 20;
const LEAVE_GRACE_MS: u32 = 340;

#[derive(Clone)]
struct PrevCard {
    src: HWND,
    thumb: isize,
    title: String,
    card_r: RECT,
    close_r: RECT,
}

struct PrevState {
    hwnd: HWND,
    app_idx: i32,
    anchor_x: i32,
    anchor_y: i32,
    below: bool,
    all_wins: Vec<HWND>,
    scroll_off: usize,
    nav_l: RECT,
    nav_r: RECT,
    cards: Vec<PrevCard>,
    hov_card: i32,
    hov_close: i32,
    hov_nav: i32, // -1 none, 1 prev, 2 next
    tracking: bool,
}

static PREV_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static PREV: SyncCell<RefCell<Option<PrevState>>> = SyncCell::new(RefCell::new(None));

/// Pure layout helper computing card and close-button rects for `count` preview cards (`71-19` / Part E3).
pub fn preview_layout(count: usize, card_w: i32, card_h: i32, pad: i32, gap: i32, close_sz: i32) -> (i32, i32, Vec<(RECT, RECT)>) {
    let n = count.clamp(1, MAX_VISIBLE) as i32;
    let total_w = pad * 2 + n * card_w + (n - 1) * gap;
    let total_h = pad * 2 + card_h;
    let mut rects = Vec::with_capacity(n as usize);
    for i in 0..n {
        let l = pad + i * (card_w + gap);
        let t = pad;
        let card_r = RECT { left: l, top: t, right: l + card_w, bottom: t + card_h };
        let close_r = RECT {
            left: card_r.right - close_sz - 6,
            top: card_r.top + 4,
            right: card_r.right - 6,
            bottom: card_r.top + 4 + close_sz,
        };
        rects.push((card_r, close_r));
    }
    (total_w, total_h, rects)
}

pub fn is_open() -> bool {
    PREV.borrow().as_ref().is_some_and(|st| !st.hwnd.0.is_null())
}

pub fn cursor_inside() -> bool {
    let info = match PREV.borrow().as_ref() {
        Some(st) if !st.hwnd.0.is_null() => (st.hwnd, st.anchor_x, st.anchor_y, st.below),
        _ => return false,
    };
    let (h, ax, ay, below) = info;
    let mut pt = POINT::default();
    let mut rc = RECT::default();
    if unsafe { !GetCursorPos(&mut pt).is_ok() || !GetWindowRect(h, &mut rc).is_ok() } {
        return false;
    }
    // Inside the preview popup itself (with generous 8px forgiveness margin).
    if pt.x >= rc.left - 8 && pt.x <= rc.right + 8 && pt.y >= rc.top - 8 && pt.y <= rc.bottom + 8 {
        return true;
    }
    // Bridge corridor between the hovered taskbar icon and the preview popup so moving the mouse
    // upward (or downward for a top taskbar) never drops the preview across the gap!
    let bridge_l = (rc.left).min(ax - s(32.0)) - 8;
    let bridge_r = (rc.right).max(ax + s(32.0)) + 8;
    let (bridge_t, bridge_b) = if below {
        (ay - s(24.0), rc.top + 8)
    } else {
        (rc.bottom - 8, ay + s(24.0))
    };
    pt.x >= bridge_l && pt.x <= bridge_r && pt.y >= bridge_t && pt.y <= bridge_b
}

/// Defer hiding the preview briefly so the user can move the pointer from the taskbar icon up into a preview card.
pub fn schedule_hide() {
    let h = PREV.borrow().as_ref().map(|st| st.hwnd).unwrap_or_default();
    if !h.0.is_null() {
        unsafe {
            let _ = SetTimer(Some(h), T_PREV_LEAVE, LEAVE_GRACE_MS, None);
        }
    }
}

pub fn hide() {
    let st = PREV.try_borrow_mut().ok().and_then(|mut g| g.take());
    if let Some(st) = st {
        for c in &st.cards {
            if c.thumb != 0 {
                unsafe { let _ = DwmUnregisterThumbnail(c.thumb); }
            }
        }
        if !st.hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(Some(st.hwnd), T_PREV_LEAVE);
                let _ = DestroyWindow(st.hwnd);
            }
        }
    }
}

fn win_title(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
    let s = String::from_utf16_lossy(&buf[..n.min(buf.len())]).trim().to_string();
    if s.is_empty() { "Window".into() } else { s }
}

/// Show a live DWM thumbnail preview strip for taskbar app `app_idx` anchored at `(ax, ay)`.
/// Caps visible DWM thumbnails at 4 (`MAX_VISIBLE`) and enables smooth horizontal scrolling when 5..20 windows are open (Part E3).
pub fn show_for_app(app_idx: i32, ax: i32, ay: i32, below: bool) -> bool {
    show_for_app_offset(app_idx, ax, ay, below, 0)
}

fn show_for_app_offset(app_idx: i32, ax: i32, ay: i32, below: bool, req_off: usize) -> bool {
    let all_wins: Vec<HWND> = {
        let apps = APPS.borrow();
        let Some(a) = apps.get(app_idx as usize) else { return false };
        let mut list: Vec<HWND> = a
            .wins
            .iter()
            .copied()
            .filter(|&w| unsafe { IsWindow(Some(w)) }.as_bool())
            .take(MAX_TRACKED)
            .collect();
        // MRU ordering: place active foreground window first when present.
        let fg = unsafe { GetForegroundWindow() };
        if let Some(pos) = list.iter().position(|&w| w == fg) {
            if pos > 0 {
                let w = list.remove(pos);
                list.insert(0, w);
            }
        }
        list
    };
    if all_wins.is_empty() {
        return false;
    }
    let max_off = all_wins.len().saturating_sub(MAX_VISIBLE);
    let scroll_off = req_off.min(max_off);
    if PREV.borrow().as_ref().is_some_and(|st| {
        st.app_idx == app_idx && st.scroll_off == scroll_off && st.all_wins.len() == all_wins.len() && !st.hwnd.0.is_null()
    }) {
        return true;
    }
    hide();

    if !PREV_REG.get() {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(prev_proc);
        wc.hInstance = HI.get();
        wc.hCursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        wc.lpszClassName = PREV_CLS;
        PREV_REG.set(unsafe { RegisterClassExW(&wc) } != 0);
    }

    let mon = super::monitors::target_monitor().monitor;
    let mon_w = (mon.right - mon.left).max(s(240.0));
    let pad = s(10.0);
    let gap = s(8.0);
    let close_sz = s(20.0);
    let head_h = s(26.0);
    let has_scroll = all_wins.len() > MAX_VISIBLE;
    let nav_h = if has_scroll { s(26.0) } else { 0 };
    let vis_wins: Vec<HWND> = all_wins.iter().copied().skip(scroll_off).take(MAX_VISIBLE).collect();
    let n_cards = vis_wins.len().clamp(1, MAX_VISIBLE) as i32;
    let max_card_w = ((mon_w - s(20.0) - pad * 2 - (n_cards - 1) * gap) / n_cards).clamp(s(120.0), s(212.0));
    let card_w = s(212.0).min(max_card_w);
    let card_h = s(144.0);
    let (tw, base_th, rects) = preview_layout(vis_wins.len(), card_w, card_h, pad, gap, close_sz);
    let th = base_th + nav_h;

    let min_x = mon.left + s(6.0);
    let max_x = (mon.right - tw - s(6.0)).max(min_x);
    let x = (ax - tw / 2).clamp(min_x, max_x);
    let min_y = mon.top + s(6.0);
    let max_y = (mon.bottom - th - s(6.0)).max(min_y);
    let y = if below {
        (ay + s(8.0)).clamp(min_y, max_y)
    } else {
        (ay - th - s(10.0)).clamp(min_y, max_y)
    };

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PREV_CLS,
            w!(""),
            WS_POPUP,
            x,
            y,
            tw,
            th,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }) else {
        return false;
    };

    unsafe {
        let pref = aether_core::corners::dwm();
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }

    let mut cards = Vec::with_capacity(vis_wins.len());
    for (&w, (card_r, close_r)) in vis_wins.iter().zip(rects.into_iter()) {
        let thumb = unsafe { DwmRegisterThumbnail(hwnd, w) }.unwrap_or(0);
        if thumb != 0 {
            let dest_area = RECT {
                left: card_r.left + s(6.0),
                top: card_r.top + head_h + s(2.0),
                right: card_r.right - s(6.0),
                bottom: card_r.bottom - s(6.0),
            };
            let dst = fit_thumb_rect(thumb, dest_area);
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: dst,
                rcSource: RECT::default(),
                opacity: 255,
                fVisible: BOOL(1),
                fSourceClientAreaOnly: BOOL(0),
            };
            unsafe { let _ = DwmUpdateThumbnailProperties(thumb, &props); }
        }
        cards.push(PrevCard {
            src: w,
            thumb,
            title: win_title(w),
            card_r,
            close_r,
        });
    }

    let (nav_l, nav_r) = if has_scroll {
        let ny0 = base_th - s(2.0);
        let ny1 = th - s(6.0);
        let bw = s(44.0);
        (
            RECT { left: pad, top: ny0, right: pad + bw, bottom: ny1 },
            RECT { left: tw - pad - bw, top: ny0, right: tw - pad, bottom: ny1 },
        )
    } else {
        (RECT::default(), RECT::default())
    };

    *PREV.borrow_mut() = Some(PrevState {
        hwnd,
        app_idx,
        anchor_x: ax,
        anchor_y: ay,
        below,
        all_wins,
        scroll_off,
        nav_l,
        nav_r,
        cards,
        hov_card: -1,
        hov_close: -1,
        hov_nav: -1,
        tracking: false,
    });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = SetTimer(Some(hwnd), T_PREV_LEAVE, LEAVE_GRACE_MS, None);
    }
    true
}

fn fit_thumb_rect(thumb: isize, area: RECT) -> RECT {
    let aw = (area.right - area.left).max(1) as f32;
    let ah = (area.bottom - area.top).max(1) as f32;
    let sz = unsafe { DwmQueryThumbnailSourceSize(thumb) }.unwrap_or(SIZE { cx: 16, cy: 9 });
    let sw = sz.cx.max(1) as f32;
    let sh = sz.cy.max(1) as f32;
    let scale = (aw / sw).min(ah / sh);
    let dw = (sw * scale).round() as i32;
    let dh = (sh * scale).round() as i32;
    let l = area.left + ((aw as i32 - dw) / 2).max(0);
    let t = area.top + ((ah as i32 - dh) / 2).max(0);
    RECT { left: l, top: t, right: l + dw, bottom: t + dh }
}

fn pt_in(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Asks the window of a card to close. The card goes at once; `T_PREV_FIT` looks a moment later what is left, because
/// the window may take a while or ask whether to save.
fn close_card(h: HWND, idx: usize, target: HWND) {
    let gone = PREV.borrow_mut().as_mut().filter(|st| idx < st.cards.len()).map(|st| st.cards.remove(idx));
    unsafe {
        if let Some(c) = gone.filter(|c| c.thumb != 0) {
            let _ = DwmUnregisterThumbnail(c.thumb);
        }
        let _ = PostMessageW(Some(target), WM_CLOSE, WPARAM(0), LPARAM(0));
        SetTimer(Some(h), T_PREV_FIT, 220, None);
        let _ = InvalidateRect(Some(h), None, false);
    }
}

/// Lays the cards out again. What is needed is copied first: `hide` and `show_for_app` take `PREV` themselves.
fn fit_again() {
    let at = PREV.borrow().as_ref().map(|st| (st.app_idx, st.anchor_x, st.anchor_y, st.below));
    let inside = cursor_inside();
    hide();
    if let Some((app_idx, ax, ay, below)) = at.filter(|_| inside) {
        let _ = show_for_app(app_idx, ax, ay, below);
    }
}

unsafe extern "system" fn prev_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wp.0 == T_PREV_FIT => {
            let _ = KillTimer(Some(h), T_PREV_FIT);
            fit_again();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_PREV_LEAVE => {
            // Auto-hide smoothly when cursor left both the taskbar icon and the preview popup.
            if !cursor_inside() && HOT.get() < 0 {
                hide();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut dirty = false;
            if let Some(st) = PREV.borrow_mut().as_mut() {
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
                let mut hc = -1;
                let mut hx = -1;
                let mut hn = -1;
                if st.all_wins.len() > MAX_VISIBLE {
                    if pt_in(&st.nav_l, x, y) { hn = 1; }
                    else if pt_in(&st.nav_r, x, y) { hn = 2; }
                }
                if hn < 0 {
                    for (i, c) in st.cards.iter().enumerate() {
                        if pt_in(&c.close_r, x, y) {
                            hc = i as i32;
                            hx = i as i32;
                            break;
                        }
                        if pt_in(&c.card_r, x, y) {
                            hc = i as i32;
                            break;
                        }
                    }
                }
                if hc != st.hov_card || hx != st.hov_close || hn != st.hov_nav {
                    st.hov_card = hc;
                    st.hov_close = hx;
                    st.hov_nav = hn;
                    dirty = true;
                }
            }
            if dirty {
                let _ = InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as u16 as i16) as i32;
            let shift = PREV.borrow().as_ref().and_then(|st| {
                if st.all_wins.len() <= MAX_VISIBLE {
                    return None;
                }
                let max_off = st.all_wins.len() - MAX_VISIBLE;
                let next = if delta < 0 { (st.scroll_off + 1).min(max_off) } else { st.scroll_off.saturating_sub(1) };
                if next != st.scroll_off {
                    Some((st.app_idx, st.anchor_x, st.anchor_y, st.below, next))
                } else {
                    None
                }
            });
            if let Some((app_idx, ax, ay, below, next)) = shift {
                let _ = show_for_app_offset(app_idx, ax, ay, below, next);
            }
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            if let Some(st) = PREV.borrow_mut().as_mut() {
                st.tracking = false;
                st.hov_card = -1;
                st.hov_close = -1;
                st.hov_nav = -1;
            }
            let _ = InvalidateRect(Some(h), None, false);
            schedule_hide();
            LRESULT(0)
        }
        // Middle click closes the window, as on a tab.
        WM_MBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let hit = PREV.borrow().as_ref().and_then(|st| st.cards.iter().position(|c| pt_in(&c.card_r, x, y)).map(|i| (i, st.cards[i].src)));
            if let Some((idx, target)) = hit {
                close_card(h, idx, target);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let nav_shift = PREV.borrow().as_ref().and_then(|st| {
                if st.all_wins.len() <= MAX_VISIBLE {
                    return None;
                }
                let max_off = st.all_wins.len() - MAX_VISIBLE;
                if pt_in(&st.nav_l, x, y) {
                    Some((st.app_idx, st.anchor_x, st.anchor_y, st.below, st.scroll_off.saturating_sub(1)))
                } else if pt_in(&st.nav_r, x, y) {
                    Some((st.app_idx, st.anchor_x, st.anchor_y, st.below, (st.scroll_off + 1).min(max_off)))
                } else {
                    None
                }
            });
            if let Some((app_idx, ax, ay, below, next)) = nav_shift {
                let _ = show_for_app_offset(app_idx, ax, ay, below, next);
                return LRESULT(0);
            }
            let action = PREV.borrow().as_ref().and_then(|st| {
                for (i, c) in st.cards.iter().enumerate() {
                    if pt_in(&c.close_r, x, y) {
                        return Some((i, c.src, true));
                    }
                    if pt_in(&c.card_r, x, y) {
                        return Some((i, c.src, false));
                    }
                }
                None
            });
            if let Some((idx, target, close)) = action {
                if close {
                    close_card(h, idx, target);
                } else {
                    hide();
                    activate_window(target);
                }
            } else {
                hide();
            }
            LRESULT(0)
        }
        WM_PAINT => {
            prev_paint(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn prev_paint(h: HWND) {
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

    if let Some(st) = PREV.borrow().as_ref() {
        let head_h = sf(26.0);
        for (i, c) in st.cards.iter().enumerate() {
            let hot = st.hov_card == i as i32;
            let bg = if hot { p.hover } else { p.chip };
            fill_rr(
                c.card_r.left as f32,
                c.card_r.top as f32,
                c.card_r.right as f32,
                c.card_r.bottom as f32,
                sf(8.0),
                bg,
                if hot { 0.85 } else { 0.55 },
            );
            text(
                &c.title,
                TF_XS.borrow().as_ref(),
                (c.card_r.left + s(8.0)) as f32,
                (c.card_r.top + s(3.0)) as f32,
                (c.close_r.left - s(4.0)) as f32,
                c.card_r.top as f32 + head_h,
                p.text,
                1.0,
            );
            let x_hot = st.hov_close == i as i32;
            if x_hot {
                fill_rr(
                    c.close_r.left as f32,
                    c.close_r.top as f32,
                    c.close_r.right as f32,
                    c.close_r.bottom as f32,
                    sf(5.0),
                    rgba(220, 48, 48, 0.92),
                    1.0,
                );
            }
            text(
                "\u{00D7}",
                TF_S.borrow().as_ref(),
                c.close_r.left as f32,
                c.close_r.top as f32 - sf(1.0),
                c.close_r.right as f32,
                c.close_r.bottom as f32,
                if x_hot { rgba(255, 255, 255, 1.0) } else { p.sub },
                1.0,
            );
        }
        if st.all_wins.len() > MAX_VISIBLE {
            let can_l = st.scroll_off > 0;
            let can_r = st.scroll_off + MAX_VISIBLE < st.all_wins.len();
            fill_rr(st.nav_l.left as f32, st.nav_l.top as f32, st.nav_l.right as f32, st.nav_l.bottom as f32, sf(6.0), if st.hov_nav == 1 && can_l { p.hover } else { p.chip }, 0.9);
            fill_rr(st.nav_r.left as f32, st.nav_r.top as f32, st.nav_r.right as f32, st.nav_r.bottom as f32, sf(6.0), if st.hov_nav == 2 && can_r { p.hover } else { p.chip }, 0.9);
            text("\u{2039}", TF_SC.borrow().as_ref(), st.nav_l.left as f32, st.nav_l.top as f32, st.nav_l.right as f32, st.nav_l.bottom as f32, if can_l { p.text } else { p.sub2 }, 1.0);
            text("\u{203A}", TF_SC.borrow().as_ref(), st.nav_r.left as f32, st.nav_r.top as f32, st.nav_r.right as f32, st.nav_r.bottom as f32, if can_r { p.text } else { p.sub2 }, 1.0);
            let range_lbl = format!("{}–{} of {} windows", st.scroll_off + 1, (st.scroll_off + st.cards.len()).min(st.all_wins.len()), st.all_wins.len());
            text(&range_lbl, TF_XSC.borrow().as_ref(), st.nav_l.right as f32 + sf(6.0), st.nav_l.top as f32, st.nav_r.left as f32 - sf(6.0), st.nav_l.bottom as f32, p.sub, 1.0);
        }
    }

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
