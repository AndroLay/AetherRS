//! The window of the preview: where it opens, its live pictures, and what the pointer and the timers send to `update.rs`.
//! Every `HTHUMBNAIL` is given back when its card or the window goes (zero DWM/GPU leaks).

use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use aether_shell_rt::bar::HOT;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::{HI, reg_class, s};
use crate::shell::other_windows;
use super::{view, with};
use super::state::{Anchor, Card, MAX_TRACKED, MAX_VISIBLE, Open, front_first, preview_layout};
use super::update::Effect;

const CLASS: PCWSTR = w!("AetherRSTaskPreview");
/// Runs all the time while the window is there, and looks whether the pointer still is.
const T_LEAVE: usize = 0x7B01;
/// Once, a moment after a window was asked to close.
const T_FIT: usize = 0x7B02;
const LEAVE_GRACE_MS: u32 = 340;
const FIT_MS: u32 = 220;

pub fn register_class() {
    reg_class(CLASS, Some(proc), WNDCLASS_STYLES(0), true);
}

/// The pointer left the button on the taskbar. It gets a little time to reach the preview.
pub fn icon_left() {
    if let Some(h) = window().filter(|_| !pointer_inside()) {
        start_timer(h, T_LEAVE, LEAVE_GRACE_MS);
    }
}

fn window() -> Option<HWND> {
    with(|p| p.open.as_ref().map(|o| o.window))
}

/// Is the pointer in the window, or on the way to it from the button?
fn pointer_inside() -> bool {
    let Some((h, anchor)) = with(|p| p.open.as_ref().map(|o| (o.window, o.anchor))) else { return false };
    let mut pt = POINT::default();
    let mut rc = RECT::default();
    // SAFETY: plain questions; both structures live here.
    if unsafe { GetCursorPos(&mut pt).is_err() || GetWindowRect(h, &mut rc).is_err() } {
        return false;
    }
    anchor.holds(&rc, pt, s(32.0), s(24.0))
}

fn start_timer(h: HWND, id: usize, ms: u32) {
    // SAFETY: a timer of our own window; it ends with it.
    unsafe { SetTimer(Some(h), id, ms, None) };
}

fn draw_again(h: HWND) {
    // SAFETY: our own window; it is drawn later, not during this call.
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

fn give_back(card: &Card) {
    if card.thumb != 0 {
        // SAFETY: registered in `show`; the card was taken out of the state, so this happens once.
        let _ = unsafe { DwmUnregisterThumbnail(card.thumb) };
    }
}

fn run(todo: Vec<Effect>) {
    for e in todo {
        match e {
            Effect::Close { window, cards } => {
                cards.iter().for_each(give_back);
                // SAFETY: our own window, and the state has let go of it.
                unsafe {
                    let _ = KillTimer(Some(window), T_LEAVE);
                    let _ = DestroyWindow(window);
                }
            }
            Effect::Show { anchor, offset } => {
                show(anchor, offset);
            }
            Effect::Activate(target) => crate::shell::other_windows::activate_window(target),
            Effect::AskToClose(target) => ask_to_close(target),
        }
    }
}

/// The card goes at once; `T_FIT` looks a moment later what is left, because the window may take a while or ask whether
/// to save.
fn ask_to_close(target: HWND) {
    if !other_windows::close(target) {
        return;
    }
    if let Some(card) = with(|p| p.asked(target)) {
        give_back(&card);
    }
    if let Some(h) = window() {
        start_timer(h, T_FIT, FIT_MS);
        draw_again(h);
    }
}

/// Show a live DWM thumbnail preview strip for taskbar app `app_idx` anchored at `(ax, ay)`.
/// Caps visible DWM thumbnails at 4 (`MAX_VISIBLE`) and enables smooth horizontal scrolling when 5..20 windows are open (Part E3).
pub fn show_for_app(app_idx: i32, ax: i32, ay: i32, below: bool) -> bool {
    show(Anchor { app: app_idx, x: ax, y: ay, below }, 0)
}

/// `req_off` is the window that gets the first card, as far as there are enough.
fn show(anchor: Anchor, req_off: usize) -> bool {
    let Some(mut all_wins) = APPS.borrow().get(anchor.app as usize).map(|a| a.wins.clone()) else { return false };
    // SAFETY: IsWindow takes any handle.
    all_wins.retain(|&w| unsafe { IsWindow(Some(w)) }.as_bool());
    all_wins.truncate(MAX_TRACKED);
    // SAFETY: a plain question.
    front_first(&mut all_wins, unsafe { GetForegroundWindow() });
    if all_wins.is_empty() {
        return false;
    }
    let max_off = all_wins.len().saturating_sub(MAX_VISIBLE);
    let scroll_off = req_off.min(max_off);
    if with(|p| p.shows(anchor.app, scroll_off, all_wins.len())) {
        return true;
    }
    run(with(|p| p.close()));

    let mon = crate::shell::monitors::target_monitor().monitor;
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
    let x = (anchor.x - tw / 2).clamp(min_x, max_x);
    let min_y = mon.top + s(6.0);
    let max_y = (mon.bottom - th - s(6.0)).max(min_y);
    let y = if anchor.below {
        (anchor.y + s(8.0)).clamp(min_y, max_y)
    } else {
        (anchor.y - th - s(10.0)).clamp(min_y, max_y)
    };

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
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
        cards.push(Card {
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

    let open = Open { window: hwnd, anchor, all_wins, offset: scroll_off, nav_l, nav_r, cards, hot: None, tracking: false };
    with(|p| p.open = Some(open));

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = SetTimer(Some(hwnd), T_LEAVE, LEAVE_GRACE_MS, None);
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

fn win_title(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
    let s = String::from_utf16_lossy(&buf[..n.min(buf.len())]).trim().to_string();
    if s.is_empty() { "Window".into() } else { s }
}

/// A position in a mouse message.
fn point(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let todo = match m {
        // It never takes the focus.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            view::paint(h);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_FIT => {
            let _ = KillTimer(Some(h), T_FIT);
            let inside = pointer_inside();
            with(|p| p.fit(inside))
        }
        WM_TIMER if wp.0 == T_LEAVE => {
            let inside = pointer_inside();
            with(|p| p.leave_tick(inside, HOT.get() >= 0))
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lp);
            let moved = with(|p| p.moved(x, y));
            if moved.track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if moved.draw {
                draw_again(h);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|p| p.left());
            draw_again(h);
            start_timer(h, T_LEAVE, LEAVE_GRACE_MS);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let forward = ((wp.0 >> 16) as u16 as i16) < 0;
            with(|p| p.wheel(forward))
        }
        WM_MBUTTONUP => {
            let (x, y) = point(lp);
            with(|p| p.middle_click(x, y))
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lp);
            with(|p| p.click(x, y))
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    };
    run(todo);
    LRESULT(0)
}
