//! Where everything stands in the window: the list or what covers it, the second pane, the terminal, the file dialog.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Shell::SVUIA_ACTIVATE_FOCUS;
use windows::Win32::UI::WindowsAndMessaging::{MoveWindow, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOZORDER, SW_HIDE, SW_SHOW};

use crate::files::chrome;
use crate::files::state::{FM_TERMH_DIP, FmTab, FmWin};
use crate::files::win::{fm_current_view, px, rect0};

/// UIActivate(SVUIA_ACTIVATE_FOCUS) on the active tab's view.
pub(crate) fn fm_focus_view(t: &mut FmTab) {
    if let Some(sv) = fm_current_view(t) {
        // SAFETY: the view is alive; Search Results or This PC may cover it.
        if unsafe { sv.GetWindow() }.is_ok_and(|h| crate::files::search::results::focus(h) || crate::files::places::this_pc::focus(h)) {
            return;
        }
        // SVUIA_STATUS is i32-based; UIActivate takes u32 (value 2 is the same).
        let _ = unsafe { sv.UIActivate(SVUIA_ACTIVATE_FOCUS.0 as u32) };
    }
}

/// Tab content area below the bar.
/// Since 2026-11-18: between the top bar and the bottom status bar (chrome::body_rect).
pub(crate) fn fm_body_rect(w: &FmWin) -> RECT {
    crate::files::chrome::body_rect(w)
}

pub(crate) fn fm_layout(w: &mut FmWin) {
    // The EDIT boxes sit inside the rounded boxes drawn by chrome.rs.
    let g = crate::files::chrome::geo(w);
    let ar = crate::files::chrome::edit_rect(&g, &crate::files::chrome::addr_box(&g), 8);
    let sr = crate::files::chrome::edit_rect(&g, &crate::files::chrome::search_box(&g), 34);
    for (edit, r) in [(w.addr, ar), (w.search, sr)] {
        // Without its old picture: when the box moved, that would stay behind beside the new text.
        // SAFETY: the box is a child window of ours.
        let _ = unsafe { SetWindowPos(edit, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS) };
    }
    // SAFETY: our own window.
    let _ = unsafe { InvalidateRect(Some(w.h), None, false) };
    let mut body = fm_body_rect(w);
    let body_h = (body.bottom - body.top).max(0);
    if crate::files::win::is_dialog() {
        crate::files::picker::layout(g.cw, body.bottom, px(crate::files::picker::BAR_DIP, g.dpi));
    }
    // Left Windows-Explorer-style expandable sidebar with Dolphin disk bars (stops above F4 terminal!)
    let sb_min = px(crate::files::places::sidebar::SIDEBAR_MIN_WIN_DIP, g.dpi);
    let sb_w = if !w.sidebar.0.is_null() && g.cw >= sb_min {
        px(w.sidebar_w, g.dpi).min((g.cw / 2).max(px(152, g.dpi)))
    } else {
        0
    };
    if !w.sidebar.0.is_null() {
        unsafe {
            if sb_w > 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    w.sidebar,
                    None,
                    0,
                    body.top,
                    sb_w,
                    body_h,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOCOPYBITS,
                );
                let _ = ShowWindow(w.sidebar, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
            } else {
                let _ = ShowWindow(w.sidebar, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
        }
    }
    body.left += sb_w;
    w.side_px = sb_w;

    // Right Details & Live Preview pane (stops above F4 terminal; SWP_NOCOPYBITS prevents white drag flash)
    let det_on = crate::files::panes::pane_on(true) || crate::files::panes::pane_on(false);
    let det_min = px(DETAILS_MIN_WIN_DIP, g.dpi);
    let det_w = if !w.details_pane.0.is_null() && det_on && g.cw >= det_min {
        px(w.details_w, g.dpi).min(((g.cw - sb_w) / 2).max(px(180, g.dpi)))
    } else {
        0
    };
    if !w.details_pane.0.is_null() {
        unsafe {
            if det_w > 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    w.details_pane,
                    None,
                    (g.cw - det_w).max(body.left),
                    body.top,
                    det_w,
                    body_h,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOCOPYBITS,
                );
                let _ = ShowWindow(w.details_pane, windows::Win32::UI::WindowsAndMessaging::SW_SHOW);
            } else {
                let _ = ShowWindow(w.details_pane, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
        }
    }
    w.det_px = det_w;
    let card = crate::files::chrome::card_rect(w);
    let view = crate::files::chrome::card_inner(w, &card);

    let active = w.tabs.active;
    // Split view (Ctrl+Shift+S): the tab pair is shown side by side.
    let pair = crate::files::win::visible_pair(w);
    let (lc, rc) = crate::files::win::pane_rects(w, card);
    let (lr, rr) = (crate::files::chrome::card_inner(w, &lc), crate::files::chrome::card_inner(w, &rc));
    let thispc_covered = crate::files::places::this_pc::layout(w, view);
    let search_covered = crate::files::search::results::layout(w, view);
    let covered = search_covered || thispc_covered;
    for (i, t) in w.tab.iter_mut().enumerate() {
        if let Some(eb) = &t.eb {
            let r = match pair {
                Some((l, _)) if i == l => lr,
                Some((_, r)) if i == r => rr,
                _ if i as i32 == active && !covered => view,
                _ => rect0(),
            };
            let _ = unsafe { eb.SetRect(None, r) };
        }
    }
    term_layout(w);
    // Details columns adapt to the new width (deferred so it does not repeat while dragging a resize)
    crate::files::view::memory::fill_soon(w.h);
}

/// Position the terminal panel (called by fm_layout).
pub(crate) fn term_layout(w: &FmWin) {
    if w.term.0.is_null() {
        return;
    }
    let g = chrome::geo(w);
    unsafe {
        if w.term_on && g.stat_top > g.term_top {
            let _ = MoveWindow(w.term, 0, g.term_top, g.cw, g.stat_top - g.term_top, true);
            let _ = ShowWindow(w.term, SW_SHOW);
        } else {
            let _ = ShowWindow(w.term, SW_HIDE);
        }
    }
}

/// Splitter drag: panel height = distance from the cursor to the status bar (DIP), limited in chrome::geo.
pub(crate) fn split_drag(w: &mut FmWin, y: i32) {
    let g = chrome::geo(w);
    let dpi = g.dpi.max(96);
    let h_px = (g.stat_top - y).max(0);
    let dip = h_px * 96 / dpi;
    let max_dip = ((g.stat_top - g.bar_h) * 96 / dpi - 120).max(80);
    let v = dip.clamp(80, max_dip);
    if v != w.term_h {
        w.term_h = v;
        fm_layout(w);
        unsafe {
            let _ = InvalidateRect(Some(w.h), None, false);
        }
    }
}

/// Default panel height (double-click the splitter).
pub(crate) fn split_reset(w: &mut FmWin) {
    w.term_h = FM_TERMH_DIP;
    fm_layout(w);
}

pub(crate) const DETAILS_MIN_WIN_DIP: i32 = 740;
