//! The mouse in the window of Media Player.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use super::{Hit, Player, ROW, T_TIP};
use super::commands::*;
use super::menus::{lib_menu, menu};
use super::win::*;

/// Which part of the window is at `x`, `y`: an edge to size it, the title to move it, or our own content.
pub(super) fn part_at(x: f32, y: f32, maximized: bool) -> u32 {
    let (cw, ch, s, full, hit) = with(|p| {
        let (w, hh) = p.client();
        (w, hh, p.scale, p.full, p.hit_at(x, y))
    })
    .unwrap_or((0.0, 0.0, 1.0, false, None));
    if !full && !maximized {
        let b = 6.0 * s;
        let (l, r, t, bo) = (x < b, x >= cw - b, y < b, y >= ch - b);
        let ht = match (l, r, t, bo) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (.., true) => HTBOTTOM,
            _ => 0,
        };
        if ht != 0 {
            return ht;
        }
    }
    if !full && hit == Some(Hit::CapMax) {
        return HTMAXBUTTON;
    }
    if !full && y < 44.0 * s && matches!(hit, None | Some(Hit::Content)) {
        return HTCAPTION;
    }
    HTCLIENT
}

/// The mouse moved: something is dragged, or something else lights up.
pub(super) fn moved(h: HWND, x: f32, y: f32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
        let _ = TrackMouseEvent(&mut tme);
        with(|p| {
            let moved = (x, y) != p.mouse;
            p.mouse = (x, y);
            if moved {
                p.poke();
            }
            match p.drag {
                Some((Hit::Seek, _)) => {
                    p.drag = Some((Hit::Seek, Player::frac(&p.seek_track, x)));
                    p.redraw();
                    return;
                }
                Some((Hit::Volume, _)) => {
                    let f = Player::frac(&p.vol_track, x);
                    p.drag = Some((Hit::Volume, f));
                    p.set_volume(f, false);
                    return;
                }
                _ => {}
            }
            let hot = p.hit_at(x, y).filter(|h| *h != Hit::Content);
            if hot != p.hot {
                p.hot = hot;
                p.tip = None;
                p.kill(T_TIP);
                if hot.is_some() {
                    p.timer(T_TIP, 600);
                }
                p.redraw();
            } else if hot == Some(Hit::Seek) {
                p.redraw();
            }
        });
    }
}

/// The left button went down, once or twice.
pub(super) fn pressed(h: HWND, x: f32, y: f32, twice: bool) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let _ = SetFocus(Some(h));
        let (hit, raised) = with(|p| {
            p.poke();
            (p.hit_at(x, y), std::mem::take(&mut p.raised))
        })
        .unwrap_or_default();
        if twice && hit == Some(Hit::Content) {
            let video = with(|p| {
                p.kill(T_CLICK);
                p.video_mode()
            })
            .unwrap_or(false);
            if video {
                command(h, C_FULL);
            }
            return;
        }
        SetCapture(h);
        with(|p| {
            p.pressed = hit;
            p.tip = None;
            match hit {
                Some(Hit::Seek) => p.drag = Some((Hit::Seek, Player::frac(&p.seek_track, x))),
                Some(Hit::Volume) => {
                    let f = Player::frac(&p.vol_track, x);
                    p.drag = Some((Hit::Volume, f));
                    p.set_volume(f, false);
                }
                // A click that only brings the window to the front doesn't stop the video.
                Some(Hit::Content) if !raised && p.on_picture(x, y) => p.timer(T_CLICK, GetDoubleClickTime()),
                _ => {}
            }
            p.redraw();
        });
    }
}

/// The left button came up.
pub(super) fn released(h: HWND, x: f32, y: f32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let _ = ReleaseCapture();
        let act = with(|p| {
            let pressed = p.pressed.take();
            match p.drag.take() {
                Some((Hit::Seek, f)) => {
                    let d = p.duration();
                    p.seek_to(f * d);
                    return None;
                }
                Some((_, f)) => {
                    p.set_volume(f, false);
                    return None;
                }
                None => {}
            }
            p.redraw();
            let now = p.hit_at(x, y);
            pressed.filter(|h| Some(*h) == now)
        })
        .flatten();
        if let Some(hit) = act {
            activate(h, hit);
        }
    }
}

/// The right button: the menu of what is under it.
pub(super) fn right(h: HWND, x: f32, y: f32) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let hit = with(|p| p.hit_at(x, y)).flatten();
        let mut pt = POINT { x: x as i32, y: y as i32 };
        let _ = ClientToScreen(h, &mut pt);
        match hit {
            Some(Hit::Row(i)) => menu(h, pt, Some(i), false),
            Some(Hit::LibRow(i)) | Some(Hit::LibAdd(i)) => lib_menu(h, pt, i),
            Some(Hit::Content) | None => menu(h, pt, None, false),
            _ => {}
        }
    }
}

/// The wheel turned by `delta` notches: a list scrolls, or the volume changes.
pub(super) fn wheel(p: &mut Player, delta: f32, x: f32, y: f32) {
    let q = p.queue_rect;
    let lr = p.lib_rect;
    if p.queue_open && x >= q.left && x < q.right && y >= q.top && y < q.bottom {
        p.scroll_queue(-delta * ROW * p.scale * 1.5);
    } else if p.queue.is_empty() {
        let (cw, _) = p.client();
        let side_w = if cw >= 620.0 * p.scale { 210.0 * p.scale } else { 0.0 };
        if side_w > 0.0 && x < side_w && y >= 52.0 * p.scale {
            p.lib_side_scroll =
                (p.lib_side_scroll - delta * 64.0 * p.scale).clamp(0.0, p.lib_side_max_scroll);
        } else {
            p.lib_scroll = (p.lib_scroll - delta * 92.0 * p.scale).clamp(0.0, p.lib_grid_max_scroll);
        }
        p.redraw();
    } else if p.lib_open && x >= lr.left && x < lr.right && y >= lr.top && y < lr.bottom {
        let row_h = ROW * p.scale;
        let max_s = (p.lib_items.len() as f32 * row_h - (lr.bottom - lr.top)).max(0.0);
        p.lib_scroll = (p.lib_scroll - delta * row_h * 1.5).clamp(0.0, max_s);
        p.redraw();
    } else {
        let v = if p.muted && delta > 0.0 { p.volume } else { p.volume + 0.02 * delta as f64 };
        p.set_volume(v, true);
    }
    p.poke();
}
