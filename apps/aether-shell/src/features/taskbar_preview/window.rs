//! The window of the preview: where it opens, its live pictures, and what the pointer and the timers send to `update.rs`.
//! Every `HTHUMBNAIL` is given back when its card or the window goes (zero DWM/GPU leaks).

use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use aether_shell_rt::bar::{HOT, ITEMS, IT_APP};
use aether_shell_rt::live_cards;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::win::{HI, reg_class, s};
use crate::shell::other_windows;
use super::{view, with};
use super::state::{Anchor, Card, MAX_TRACKED, MAX_VISIBLE, Open, Sizes, front_first, preview_layout};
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

/// Is the pointer on the button of a program with windows? Its preview takes the place of this one in a moment. Over
/// Start, the clock, or a program that isn't running, nothing would come after it.
fn on_program() -> bool {
    let app = ITEMS.borrow().get(HOT.get() as usize).filter(|it| it.ty == IT_APP).map(|it| it.app);
    app.is_some_and(|a| APPS.borrow().get(a as usize).is_some_and(|a| !a.wins.is_empty()))
}

/// Has the window of a card been closed in the meantime?
fn card_is_gone() -> bool {
    // SAFETY: IsWindow takes any handle and sends nothing.
    with(|p| p.open.as_ref().is_some_and(|o| o.cards.iter().any(|c| !unsafe { IsWindow(Some(c.src)) }.as_bool())))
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
    live_cards::let_go(card.thumb);
    card.more.iter().for_each(|m| live_cards::let_go(m.1));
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
            Effect::Raise(group) => crate::features::snap::groups::raise(&group),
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
    let mut groups = crate::features::snap::groups::snap_groups();
    groups.retain(|g| g.iter().any(|m| all_wins.contains(&m.0)));
    let count = all_wins.len() + groups.len();
    let max_off = count.saturating_sub(MAX_VISIBLE);
    let scroll_off = req_off.min(max_off);
    if with(|p| p.shows(anchor.app, scroll_off, count)) {
        return true;
    }
    run(with(|p| p.close()));

    let mon = crate::shell::monitors::target_monitor().monitor;
    let mon_w = (mon.right - mon.left).max(s(240.0));
    let has_scroll = count > MAX_VISIBLE;
    let nav_h = if has_scroll { s(26.0) } else { 0 };
    let visible = (count - scroll_off).min(MAX_VISIBLE);
    let n_cards = visible.max(1) as i32;
    let mut sizes = Sizes::new(0, s);
    let pad = sizes.pad;
    sizes.card_w = ((mon_w - s(20.0) - pad * 2 - (n_cards - 1) * sizes.gap) / n_cards).clamp(s(120.0), s(212.0));
    let (tw, base_th, rects) = preview_layout(visible, &sizes);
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

    live_cards::round(hwnd);
    let mut cards = Vec::with_capacity(visible);
    for (i, (card_r, close_r)) in rects.into_iter().enumerate() {
        let Some(&w) = all_wins.get(scroll_off + i) else {
            // The windows of a group lie in the card as they do on the screen.
            let Some(g) = groups.get(scroll_off + i - all_wins.len()) else { break };
            let p = sizes.picture(&card_r);
            let z = |f: &[f32; 4]| {
                let (x, y) = ((p.right - p.left) as f32, (p.bottom - p.top) as f32);
                RECT {
                    left: p.left + (x * f[0]) as i32 + 1,
                    top: p.top + (y * f[1]) as i32 + 1,
                    right: p.left + (x * f[2]) as i32 - 1,
                    bottom: p.top + (y * f[3]) as i32 - 1,
                }
            };
            let mut all = g.iter().map(|(w, f)| (*w, live_cards::picture(hwnd, *w, z(f)).0));
            let Some((src, thumb)) = all.next() else { break };
            let title = crate::lang::tr("Snap group").to_string();
            cards.push(Card { src, thumb, title, card_r, close_r, picture: RECT::default(), more: all.collect() });
            continue;
        };
        let (thumb, picture) = live_cards::picture(hwnd, w, sizes.picture(&card_r));
        cards.push(Card {
            src: w,
            thumb,
            title: live_cards::title(w),
            card_r,
            close_r,
            picture,
            more: Vec::new(),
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

    let open = Open { window: hwnd, anchor, all_wins, groups: groups.len(), offset: scroll_off, nav_l, nav_r, cards, hot: None, tracking: false };
    with(|p| p.open = Some(open));

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = SetTimer(Some(hwnd), T_LEAVE, LEAVE_GRACE_MS, None);
    }
    true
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
            live_cards::paint(h, view::draw);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_FIT => {
            let _ = KillTimer(Some(h), T_FIT);
            let inside = pointer_inside();
            with(|p| p.fit(inside))
        }
        WM_TIMER if wp.0 == T_LEAVE => {
            let inside = pointer_inside();
            if card_is_gone() {
                with(|p| p.fit(inside))
            } else {
                let button = on_program();
                with(|p| p.leave_tick(inside, button))
            }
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
