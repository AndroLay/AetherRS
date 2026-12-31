//! The mouse in the window of Task Manager.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use super::ui::*;

/// The mouse moved to `at`: a column or the scroll bar is dragged, or something else lights up.
pub(super) fn moved(h: HWND, at: POINT) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let changed = with_app(|a| {
            let (x, y) = (at.x as f32 / a.scale, at.y as f32 / a.scale);
            if let Some((ci, sx, sw)) = a.col_drag {
                let pi = page_index(a.page);
                if a.col_widths[pi].len() <= ci {
                    a.col_widths[pi].resize(ci + 1, 0.0);
                }
                a.col_widths[pi][ci] = (sw + (x - sx)).clamp(54.0, 560.0);
                return true;
            }
            if let Some((sy, sscroll)) = a.sb_drag {
                let (view, content) = a.table_h.get();
                let (_, track_h, _, thumb_h) = a.sb_geom.get();
                let span = (track_h - thumb_h).max(1.0);
                let max_s = (content - view).max(0.0);
                let pi = page_index(a.page);
                a.scroll[pi] = (sscroll + (y - sy) * max_s / span).clamp(0.0, max_s);
                a.scroll_to[pi] = a.scroll[pi];
                return true;
            }
            let hot = a.hit(x, y);
            let c = hot != a.hot;
            a.hot = hot;
            c
        })
        .unwrap_or(false);
        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
        let _ = TrackMouseEvent(&mut tme);
        if changed {
            redraw(h);
        }
    }
}

/// The left button went down, once or twice.
pub(super) fn pressed(h: HWND, at: POINT, dbl: bool) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let _ = SetFocus(Some(h));
        let mut open_drop: Option<(usize, POINT)> = None;
        let mut need_capture = false;
        with_app(|a| {
            let (x, y) = (at.x as f32 / a.scale, at.y as f32 / a.scale);
            let hit = a.hit(x, y);
            match hit {
                Some(Hit::ColSplit(ci)) => {
                    let pi = page_index(a.page);
                    if dbl {
                        if ci < a.col_widths[pi].len() {
                            a.col_widths[pi][ci] = 0.0;
                        }
                    } else {
                        let cur_w = a.hits.borrow().iter().rev().find_map(|(hh, r)| if *hh == Hit::Head(ci) { Some(r.right - r.left) } else { None }).unwrap_or(100.0);
                        a.col_drag = Some((ci, x, cur_w));
                        need_capture = true;
                    }
                    return;
                }
                Some(Hit::ScrollThumb) => {
                    let pi = page_index(a.page);
                    a.sb_drag = Some((y, a.scroll[pi]));
                    need_capture = true;
                    return;
                }
                Some(Hit::ScrollTrack) => {
                    let (view, content) = a.table_h.get();
                    let (track_top, track_h, _, thumb_h) = a.sb_geom.get();
                    let max_s = (content - view).max(0.0);
                    let span = (track_h - thumb_h).max(1.0);
                    let pi = page_index(a.page);
                    let frac = ((y - track_top - thumb_h / 2.0) / span).clamp(0.0, 1.0);
                    a.scroll[pi] = frac * max_s;
                    a.scroll_to[pi] = a.scroll[pi];
                    a.sb_drag = Some((y, a.scroll[pi]));
                    need_capture = true;
                    return;
                }
                Some(Hit::Btn(Btn::More)) => {
                    if let Some((_, rr)) = a.hits.borrow().iter().rev().find(|(hh, _)| *hh == Hit::Btn(Btn::More)) {
                        let mut pt = POINT { x: (rr.right * a.scale).round() as i32, y: (rr.bottom * a.scale).round() as i32 };
                        let _ = ClientToScreen(h, &mut pt);
                        open_drop = Some((usize::MAX, pt));
                    }
                    return;
                }
                Some(Hit::SettingDrop(idx)) => {
                    if let Some((_, rr)) = a.hits.borrow().iter().rev().find(|(hh, _)| *hh == Hit::SettingDrop(idx)) {
                        let mut pt = POINT { x: (rr.left * a.scale).round() as i32, y: (rr.bottom * a.scale).round() as i32 };
                        let _ = ClientToScreen(h, &mut pt);
                        open_drop = Some((idx, pt));
                    }
                    return;
                }
                _ => {}
            }
            a.click(x, y, dbl);
        });
        if need_capture {
            let _ = SetCapture(h);
        }
        redraw(h);
        if let Some((idx, pt)) = open_drop {
            if idx == usize::MAX {
                super::rows::more_menu(h, pt);
            } else {
                super::rows::settings_dropdown(h, idx, pt);
            }
        }
    }
}

/// The left button came up.
pub(super) fn released(h: HWND, at: POINT) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let was_drag = with_app(|a| {
            let d = a.col_drag.take().is_some() | a.sb_drag.take().is_some();
            d
        })
        .unwrap_or(false);
        if was_drag {
            let _ = ReleaseCapture();
            redraw(h);
            return;
        }
        let hit = with_app(|a| {
            let (x, y) = (at.x as f32 / a.scale, at.y as f32 / a.scale);
            a.hit(x, y)
        })
        .flatten();
        match hit {
            Some(Hit::Min) => {
                let _ = ShowWindow(h, SW_MINIMIZE);
            }
            Some(Hit::Close) => {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            _ => {}
        }
    }
}

/// The right button: the menu of what is under it.
pub(super) fn right(h: HWND, at: POINT) {
    // SAFETY: plain window calls on the thread of this window.
    unsafe {
        let mut on_head = false;
        let mut on_perf = false;
        let pos = with_app(|a| {
            let (x, y) = (at.x as f32 / a.scale, at.y as f32 / a.scale);
            match a.hit(x, y) {
                Some(Hit::Head(_)) | Some(Hit::ColSplit(_)) if a.page == Page::Procs => {
                    on_head = true;
                }
                Some(Hit::PerfGraph) if a.page == Page::Perf => {
                    on_perf = true;
                }
                Some(Hit::Row(id)) => {
                    let i = page_index(a.page);
                    a.sel[i] = id;
                }
                _ => {}
            }
            (x, y)
        });
        redraw(h);
        if pos.is_some() {
            let mut pt = at;
            let _ = ClientToScreen(h, &mut pt);
            if on_head {
                super::rows::column_menu(h, pt);
            } else if on_perf {
                super::rows::perf_menu(h, pt);
            } else {
                super::rows::context_menu(h, pt);
            }
        }
    }
}
