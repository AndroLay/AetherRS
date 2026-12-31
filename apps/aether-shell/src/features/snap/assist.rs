//! After a layout was chosen: the windows of the group take the other places, and for a place that stays empty the user
//! can choose one of the open windows. Nothing is offered when every place is taken.

use aether_core::uia::{Item, Role};
use aether_schema::snap_sets::{Area, overlap};
use aether_shell_rt::drawing::{TF_B, TF_XS, fill_rr, stroke_rr, text};
use aether_shell_rt::live_cards::{let_go, paint, picture, round, title};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{HI, reg_class, s, sf};
use crate::shell::other_windows::activate_window;

use super::groups::{frac_to_rect, partners, stack_behind, together};
use super::place::{snap_to_frac, work_of};
use super::slots::takes_area;

const CLASS: PCWSTR = w!("AetherRSSnapAssist");
/// More windows than this are hard to tell apart at a glance.
const MOST: usize = 9;

struct Card {
    win: HWND,
    thumb: isize,
    title: String,
    at: RECT,
}

struct Choice {
    window: HWND,
    work: RECT,
    /// The windows that have their place already.
    group: Vec<HWND>,
    /// The empty places; the first is the one asked about.
    places: Vec<Area>,
    cards: Vec<Card>,
    hot: usize,
}

thread_local! {
    static OPEN: RefCell<Option<Choice>> = const { RefCell::new(None) };
}

/// Puts `target` into the place `at` of a layout, and the other windows of its group into the nearest other places.
pub(super) fn settle(target: HWND, work: RECT, layout: &[(&str, Area)], at: usize) {
    let mut free: Vec<Area> = layout.iter().enumerate().filter(|z| z.0 != at).map(|z| z.1.1).collect();
    let mut group = vec![target];
    for (w, area) in partners(target, false) {
        if w == target || work_of(w) != Some(work) {
            continue;
        }
        let far = |f: &Area| (0..4).map(|i| (f[i] - area[i]).abs()).sum::<f32>();
        let Some(i) = (0..free.len()).min_by(|a, b| far(&free[*a]).total_cmp(&far(&free[*b]))) else { break };
        snap_to_frac(w, work, free.remove(i));
        group.push(w);
    }
    snap_to_frac(target, work, layout[at].1);
    if group.len() > 1 {
        together(&group);
        stack_behind(target, group[1..].iter().copied());
    } else {
        // It may have found its place beside a window that was there already.
        for (w, area) in partners(target, true) {
            free.retain(|f| !overlap(f, &area));
            if w != target {
                group.push(w);
            }
        }
    }
    offer(group, work, free);
}

/// The open windows that could take a place, front to back.
fn others(group: &[HWND]) -> Vec<HWND> {
    let mut out = Vec::new();
    // SAFETY: walks the windows; one that goes away meanwhile ends the walk.
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    for _ in 0..2000 {
        if h.0.is_null() || out.len() == MOST {
            break;
        }
        // SAFETY: a plain question.
        let on_top = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
        if !on_top && !group.contains(&h) && takes_area(h) {
            out.push(h);
        }
        // SAFETY: as above.
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    out
}

/// Asks for a window for the first of the empty places. `false` = there is nothing to ask.
fn offer(group: Vec<HWND>, work: RECT, places: Vec<Area>) -> bool {
    close();
    let Some(place) = places.first() else { return false };
    let wins = others(&group);
    if wins.is_empty() {
        return false;
    }
    let z = frac_to_rect([work.left, work.top, work.right, work.bottom], *place);
    let edge = s(10.0);
    let (w, h) = ((z[2] - z[0] - edge * 2).max(s(120.0)), (z[3] - z[1] - edge * 2).max(s(120.0)));
    reg_class(CLASS, Some(proc), WNDCLASS_STYLES(0), true);
    // SAFETY: a plain window of ours.
    let made = unsafe {
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, CLASS, w!(""), WS_POPUP, z[0] + edge, z[1] + edge, w, h, None, None, Some(HI.get()), None)
    };
    let Ok(window) = made else { return false };
    round(window);
    let cards = cards(window, &wins, w, h);
    OPEN.set(Some(Choice { window, work, group, places, cards, hot: 0 }));
    // SAFETY: our own window.
    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    activate_window(window);
    aether_shell_rt::win::tell(window, items);
    true
}

/// As many cards side by side as fit, below the question.
fn cards(window: HWND, wins: &[HWND], w: i32, h: i32) -> Vec<Card> {
    let (pad, gap, head) = (s(14.0), s(10.0), s(46.0));
    let cols = ((w - pad * 2 + gap) / (s(190.0) + gap)).clamp(1, wins.len() as i32);
    let cw = ((w - pad * 2 + gap) / cols - gap).min(s(260.0));
    let ch = (cw * 5 / 8 + s(30.0)).min(h - head - pad);
    let rows = ((h - head - pad + gap) / (ch + gap)).max(1);
    let x0 = (w - cols * (cw + gap) + gap) / 2;
    let one = |(i, win): (usize, &HWND)| {
        let (c, r) = (i as i32 % cols, i as i32 / cols);
        let (l, t) = (x0 + c * (cw + gap), head + r * (ch + gap));
        let at = RECT { left: l, top: t, right: l + cw, bottom: t + ch };
        let e = s(8.0);
        let (thumb, _) = picture(window, *win, RECT { left: l + e, top: t + s(30.0), right: at.right - e, bottom: at.bottom - e });
        Card { win: *win, thumb, title: title(*win), at }
    };
    wins.iter().take((cols * rows) as usize).enumerate().map(one).collect()
}

fn draw() {
    OPEN.with_borrow(|o| {
        let Some(o) = o else { return };
        let p = *PALETTE.borrow();
        let r = |r: &RECT| (r.left as f32, r.top as f32, r.right as f32, r.bottom as f32);
        let wide = o.cards.iter().map(|c| c.at.right).max().unwrap_or(0) as f32;
        text("Choose a window for this place", TF_B.borrow().as_ref(), o.cards[0].at.left as f32, sf(10.0), wide.max(sf(240.0)), sf(38.0), p.text, 1.0);
        for (i, c) in o.cards.iter().enumerate() {
            let hot = i == o.hot;
            let (l, t, rt, b) = r(&c.at);
            fill_rr(l, t, rt, b, sf(8.0), if hot { p.hover } else { p.chip }, if hot { 0.85 } else { 0.55 });
            if hot {
                stroke_rr(l + 0.5, t + 0.5, rt - 0.5, b - 0.5, sf(8.0), p.accent, 0.9, sf(1.5));
            }
            text(aether_core::lang::keep(&c.title), TF_XS.borrow().as_ref(), l + sf(10.0), t + sf(4.0), rt - sf(8.0), t + sf(28.0), p.text, 1.0);
        }
    });
}

fn items() -> Vec<Item> {
    OPEN.with_borrow(|o| {
        let Some(o) = o else { return Vec::new() };
        let one = |(i, c): (usize, &Card)| {
            let at = [c.at.left as f32, c.at.top as f32, c.at.right as f32, c.at.bottom as f32];
            let mut item = Item::new(i as i32 + 1, Role::Button, at);
            item.name = c.title.clone();
            Item { focused: i == o.hot, ..item }
        };
        o.cards.iter().enumerate().map(one).collect()
    })
}

/// Another window came to the front: the question is over, unless it is the window that was just put in place.
pub fn front_is(w: HWND) {
    let done = OPEN.with_borrow(|o| o.as_ref().is_some_and(|o| o.window != w && !o.group.contains(&w)));
    if done {
        close();
    }
}

fn close() -> Option<Choice> {
    let o = OPEN.take()?;
    o.cards.iter().for_each(|c| let_go(c.thumb));
    // SAFETY: our own window, and nothing refers to it anymore.
    let _ = unsafe { DestroyWindow(o.window) };
    Some(o)
}

/// No window for this place. The one that was put in place first gets the keyboard back.
fn leave() {
    if let Some(o) = close() {
        activate_window(o.group[0]);
    }
}

fn pick(i: usize) {
    let Some(mut o) = close() else { return };
    let Some(w) = o.cards.get(i).map(|c| c.win) else { return };
    snap_to_frac(w, o.work, o.places.remove(0));
    o.group.push(w);
    together(&o.group);
    stack_behind(w, o.group.iter().copied().filter(|g| *g != w));
    if !offer(o.group, o.work, o.places) {
        activate_window(w);
    }
}

fn choose(h: HWND, i: usize) {
    if OPEN.with_borrow_mut(|o| o.as_mut().is_some_and(|o| i < o.cards.len() && std::mem::replace(&mut o.hot, i) != i)) {
        // SAFETY: our own window; it is drawn later.
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
        aether_shell_rt::win::tell(h, items);
    }
}

fn key(h: HWND, k: VIRTUAL_KEY) {
    let Some((hot, n, cols)) = OPEN.with_borrow(|o| {
        let o = o.as_ref()?;
        Some((o.hot, o.cards.len(), o.cards.iter().filter(|c| c.at.top == o.cards[0].at.top).count()))
    }) else {
        return;
    };
    match k {
        VK_ESCAPE => leave(),
        VK_RETURN | VK_SPACE => pick(hot),
        VK_LEFT => choose(h, hot.wrapping_sub(1)),
        VK_RIGHT => choose(h, hot + 1),
        VK_UP => choose(h, hot.wrapping_sub(cols)),
        VK_DOWN => choose(h, hot + cols),
        VK_TAB => {
            // SAFETY: a plain question about the keyboard.
            let back = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
            choose(h, (hot + if back { n - 1 } else { 1 }) % n);
        }
        _ => {}
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let under = || {
        let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
        OPEN.with_borrow(|o| o.as_ref()?.cards.iter().position(|c| x >= c.at.left && x < c.at.right && y >= c.at.top && y < c.at.bottom))
    };
    match m {
        WM_PAINT => paint(h, draw),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            if let Some(i) = under() {
                choose(h, i);
            }
        }
        WM_LBUTTONUP => match under() {
            Some(i) => pick(i),
            None => leave(),
        },
        WM_KEYDOWN => key(h, VIRTUAL_KEY(wp.0 as u16)),
        WM_CLOSE => leave(),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}
