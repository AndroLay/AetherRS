//! Draws the cards.

use aether_shell_rt::drawing::{MEMDC, RT, TF_SC, TF_XS, TF_XSC, create_target, ensure_mem, fill_rr, line_round, rgba, stroke_rr, text};
use aether_shell_rt::icons::draw_icon_at_ok;
use aether_shell_rt::mica::{mica_begin, surface};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use super::with;
use super::state::{Hit, MAX_VISIBLE, Open};

pub(super) fn paint(h: HWND) {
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

    with(|p| if let Some(o) = &p.open { cards(o) });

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

fn cards(o: &Open) {
    let p = *PALETTE.borrow();
    for (i, c) in o.cards.iter().enumerate() {
        let hot = matches!(o.hot, Some(Hit::Card(k) | Hit::Close(k)) if k == i);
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
        // The icon, the title and the X have the same middle.
        let mid = (c.close_r.top + c.close_r.bottom) as f32 * 0.5;
        let mut x = c.card_r.left as f32 + sf(8.0);
        let drawn = APPS.borrow_mut().get_mut(o.anchor.app as usize).is_some_and(|a| draw_icon_at_ok(&mut a.icon, x, mid - sf(8.0), sf(16.0), 1.0));
        if drawn {
            x += sf(16.0 + 6.0);
        }
        text(&c.title, TF_XS.borrow().as_ref(), x, mid - sf(12.0), c.close_r.left as f32 - sf(8.0), mid + sf(12.0), p.text, 1.0);
        let r = &c.picture;
        if r.right > r.left {
            // Around the live picture: Windows covers whatever is drawn inside it.
            stroke_rr(r.left as f32 - 0.5, r.top as f32 - 0.5, r.right as f32 + 0.5, r.bottom as f32 + 0.5, 0.0, p.text, 0.14, 1.0);
        }
        let x_hot = o.hot == Some(Hit::Close(i));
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
        let ink = if x_hot { rgba(255, 255, 255, 1.0) } else { p.sub };
        let (cx, d) = ((c.close_r.left + c.close_r.right) as f32 * 0.5, sf(4.25));
        line_round(cx - d, mid - d, cx + d, mid + d, sf(1.5), ink);
        line_round(cx - d, mid + d, cx + d, mid - d, sf(1.5), ink);
    }
    if o.scrolls() {
        let can_l = o.offset > 0;
        let can_r = o.offset + MAX_VISIBLE < o.all_wins.len();
        fill_rr(o.nav_l.left as f32, o.nav_l.top as f32, o.nav_l.right as f32, o.nav_l.bottom as f32, sf(6.0), if o.hot == Some(Hit::Back) && can_l { p.hover } else { p.chip }, 0.9);
        fill_rr(o.nav_r.left as f32, o.nav_r.top as f32, o.nav_r.right as f32, o.nav_r.bottom as f32, sf(6.0), if o.hot == Some(Hit::Forward) && can_r { p.hover } else { p.chip }, 0.9);
        text("\u{2039}", TF_SC.borrow().as_ref(), o.nav_l.left as f32, o.nav_l.top as f32, o.nav_l.right as f32, o.nav_l.bottom as f32, if can_l { p.text } else { p.sub2 }, 1.0);
        text("\u{203A}", TF_SC.borrow().as_ref(), o.nav_r.left as f32, o.nav_r.top as f32, o.nav_r.right as f32, o.nav_r.bottom as f32, if can_r { p.text } else { p.sub2 }, 1.0);
        let range_lbl = format!("{}–{} of {} windows", o.offset + 1, (o.offset + o.cards.len()).min(o.all_wins.len()), o.all_wins.len());
        text(&range_lbl, TF_XSC.borrow().as_ref(), o.nav_l.right as f32 + sf(6.0), o.nav_l.top as f32, o.nav_r.left as f32 - sf(6.0), o.nav_l.bottom as f32, p.sub, 1.0);
    }
}
