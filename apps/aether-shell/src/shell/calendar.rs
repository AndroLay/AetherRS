//! The Calendar flyout: measuring, drawing and clicks. The grid's logic is in crate::cal_logic; panel.rs calls the
//! functions here.

use std::cell::{Cell, RefCell};

use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, ENUM_DATE_FORMATS_FLAGS, LOCALE_IFIRSTDAYOFWEEK,
};
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::core_c1::{fill_rr, glyph, s, sf, text, w12_invalidate, PALETTE};
use super::prelude::*; // bt_card, wf_text_c, shell_open
use super::panel::pan_hover;
use super::state::{
    PAN, PAN_ID_CAL_NEXT, PAN_ID_CAL_PREV, PAN_ID_CAL_TODAY, TF_B, TF_BS, TF_GLYPH, TF_S, TF_SS,
    TF_XS, TF_XSC,
};
use crate::cal_logic::{w12_month_grid, W12Day};
use crate::sync::SyncCell;
use crate::wide::{from_wide, pcw, to_wide_z};

/// Calendar & Notification Center flyout dimensions (widens cleanly when a notification is expanded).
const FLY_CAL_W: i32 = 364;
const FLY_CAL_W_EXPANDED: i32 = 446;
const FLY_CAL_H: i32 = 664;
const FLY_CAL_H_EXPANDED: i32 = 716;

const PAN_ID_CAL_DAY: i32 = 510; // 510..551 (42 grid cells)
const PAN_ID_CAL_SYNC: i32 = 560;
const PAN_ID_CAL_NEW: i32 = 572;
const PAN_ID_CAL_EDIT: i32 = 573; // 573..575: the same rows, to change them
const PAN_ID_CAL_FEEDS: i32 = 561;
const PAN_ID_CAL_EV: i32 = 562; // 562..564 (up to 3 agenda rows)
const PAN_ID_CAL_CLEAR_NOTIF: i32 = 566;
const PAN_ID_CAL_DND: i32 = 567;
const PAN_ID_CAL_FOC_DN: i32 = 568;
const PAN_ID_CAL_FOC_UP: i32 = 569;
const PAN_ID_CAL_FOC_GO: i32 = 570;
const PAN_ID_CAL_FOC_STOP: i32 = 571;
const PAN_ID_CAL_SIGNOUT: i32 = 576;
const CAL_NOTIF_VIS_MAX: i32 = 20;
const PAN_ID_CAL_NOTIF_ROW: i32 = 600; // 600..619: single click expands wider, double click opens
const PAN_ID_CAL_NOTIF_SRC: i32 = 630; // 630..649: clickable app/source badge (opens source app directly)
const PAN_ID_CAL_NOTIF_OPEN: i32 = 660; // 660..679: expanded card Open button
const PAN_ID_CAL_NOTIF_COPY: i32 = 690; // 690..709: expanded card Copy button
const PAN_ID_CAL_NOTIF_X: i32 = 720; // 720..739: Delete / dismiss single notification
const PAN_ID_CAL_NOTIF_GRP: i32 = 750; // 750..769: toggle expand/collapse app group
const PAN_ID_CAL_NOTIF_GRP_X: i32 = 780; // 780..799: clear entire app notification group

/// Shared icon-only calendar provider tile (Google, Outlook, iCloud, Other apps) with a clean
/// green checkmark dot when connected. Used by both Taskbar Calendar and Notch Calendar tab.
pub(crate) fn draw_cal_provider_badge(
    provider: super::cal_sync::CalProvider,
    cx: f32,
    cy: f32,
    size: f32,
    connected: bool,
) {
    let p = *PALETTE.borrow();
    let half = size * 0.5;
    let rad = (size * 0.30).max(sf(7.0));
    let x0 = cx - half;
    let y0 = cy - half;
    let x1 = cx + half;
    let y1 = cy + half;

    let white = rgba(255, 255, 255, 1.0);
    let ok_green = rgba(34, 197, 94, 1.0);
    let border = if connected { ok_green } else { p.line };
    bt_card(x0, y0, x1, y1, rad, &p.panel, &border, 0.92);

    let inner = size * 0.66;
    let ih = inner * 0.5;
    let ix0 = cx - ih;
    let iy0 = cy - ih;
    let ix1 = cx + ih;
    let iy1 = cy + ih;
    let irad = (inner * 0.28).max(sf(4.5));

    match provider {
        super::cal_sync::CalProvider::Google => {
            // A letter on a tile of our own. The logo of Google may only be shown as Google draws it.
            fill_rr(ix0, iy0, ix1, iy1, irad, rgba(99, 91, 255, 1.0), 1.0);
            let tf = if size >= sf(36.0) { TF_BS.borrow() } else { TF_SS.borrow() };
            wf_text_c("G", tf.as_ref(), cx, iy0, iy1, &white);
        }
        super::cal_sync::CalProvider::Microsoft => {
            fill_rr(ix0, iy0, ix1, iy1, irad, rgba(13, 148, 136, 1.0), 1.0);
            let tf = if size >= sf(36.0) { TF_BS.borrow() } else { TF_SS.borrow() };
            wf_text_c("O", tf.as_ref(), cx, iy0, iy1, &white);
        }
        super::cal_sync::CalProvider::ICloud => {
            // A plain cloud
            let ic_blue = rgba(56, 189, 248, 1.0);
            fill_rr(ix0, iy0, ix1, iy1, irad, ic_blue, 1.0);
            let gs = if size >= sf(36.0) { sf(10.0) } else { sf(7.5) };
            let tf = if size >= sf(36.0) { TF_GLYPH.borrow() } else { TF_GLYPH_SM.borrow() };
            glyph(0xE753, tf.as_ref(), cx, cy, gs, white, 1.0);
        }
        super::cal_sync::CalProvider::Other => {
            // Universal other calendars badge (Proton, Fastmail, Yahoo, Nextcloud, Notion, .ics)
            let oth_purple = rgba(139, 92, 246, 1.0);
            fill_rr(ix0, iy0, ix1, iy1, irad, oth_purple, 1.0);
            let gs = if size >= sf(36.0) { sf(9.5) } else { sf(7.2) };
            let tf = if size >= sf(36.0) { TF_GLYPH.borrow() } else { TF_GLYPH_SM.borrow() };
            glyph(0xE710, tf.as_ref(), cx, cy, gs, white, 1.0);
        }
    }

    if connected {
        // Simple green connected checkmark dot at bottom-right corner
        let dr = (size * 0.19).clamp(sf(4.5), sf(7.0));
        let dx = x1 - dr * 0.65;
        let dy = y1 - dr * 0.65;
        fill_rr(dx - dr - sf(1.0), dy - dr - sf(1.0), dx + dr + sf(1.0), dy + dr + sf(1.0), dr + sf(1.0), p.panel, 1.0);
        fill_rr(dx - dr, dy - dr, dx + dr, dy + dr, dr, ok_green, 1.0);
        glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), dx, dy, dr * 0.72, white, 1.0);
    }
}

/// Currently displayed month and selected day.
static CAL_Y: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_M: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_SEL_Y: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_SEL_M: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_SEL_D: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_GRID: SyncCell<RefCell<[W12Day; 42]>> = SyncCell::new(RefCell::new([W12Day {
    y: 0,
    m: 0,
    d: 0,
    in_month: false,
}; 42]));
static CAL_EV_URLS: SyncCell<RefCell<[String; 3]>> =
    SyncCell::new(RefCell::new([String::new(), String::new(), String::new()]));
static CAL_NOTIF_SCROLL: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static CAL_NOTIF_MAX_SCROLL: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static CAL_NOTIF_EXPANDED: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
static CAL_NOTIF_OPEN_GRP: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static CAL_NOTIF_LAST_CLICK: SyncCell<Cell<(u64, u64)>> = SyncCell::new(Cell::new((0, 0)));
static CAL_NOTIF_COPIED: SyncCell<Cell<(u64, u64)>> = SyncCell::new(Cell::new((0, 0)));
static CAL_NOTIF_VIS: SyncCell<RefCell<Vec<u64>>> = SyncCell::new(RefCell::new(Vec::new()));
static CAL_NOTIF_GRPS: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

pub fn cal_on_close() {
    CAL_Y.set(0);
    CAL_NOTIF_SCROLL.set(0.0);
    CAL_NOTIF_MAX_SCROLL.set(0.0);
    CAL_NOTIF_EXPANDED.set(0);
    CAL_NOTIF_OPEN_GRP.borrow_mut().clear();
    CAL_NOTIF_LAST_CLICK.set((0, 0));
    CAL_NOTIF_VIS.borrow_mut().clear();
    CAL_NOTIF_GRPS.borrow_mut().clear();
}

pub fn cal_wheel(delta: i32) {
    let max_sc = CAL_NOTIF_MAX_SCROLL.get();
    if max_sc <= 0.5 {
        return;
    }
    let step = -(delta as f32 / 120.0) * sf(48.0);
    let next = (CAL_NOTIF_SCROLL.get() + step).clamp(0.0, max_sc);
    CAL_NOTIF_SCROLL.set(next);
}

/// True when a grid cell is the given local date (year, month, day). Only cells of the shown
/// month count, so the leading and trailing days of neighbouring months never get the marker.
pub fn cal_is_today(day: &W12Day, today: (i32, i32, i32)) -> bool {
    day.in_month && (day.y, day.m, day.d) == today
}

/// LOCALE_IFIRSTDAYOFWEEK: 0 = Monday ... 6 = Sunday (the same as w12_month_grid).
fn cal_first_dow() -> i32 {
    let mut b = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b[..])) };
    if n > 0 && b[0] >= b'0' as u16 && b[0] <= b'6' as u16 {
        return (b[0] - b'0' as u16) as i32;
    }
    0
}

pub(crate) fn cal_today() {
    let lt = unsafe { GetLocalTime() };
    CAL_Y.set(lt.wYear as i32);
    CAL_M.set(lt.wMonth as i32);
    CAL_SEL_Y.set(lt.wYear as i32);
    CAL_SEL_M.set(lt.wMonth as i32);
    CAL_SEL_D.set(lt.wDay as i32);
}

fn cal_step(delta: i32) {
    let mut y = CAL_Y.get();
    let mut m = CAL_M.get() + delta;
    while m < 1 {
        m += 12;
        y -= 1;
    }
    while m > 12 {
        m -= 12;
        y += 1;
    }
    CAL_Y.set(y);
    CAL_M.set(m);
}

/// A date in the user's locale (GetDateFormatEx), cut at the first NUL.
fn date_text(st: &SYSTEMTIME, fmt: &str, cap: usize) -> String {
    let fmt_w = to_wide_z(fmt);
    let mut out = vec![0u16; cap];
    unsafe {
        GetDateFormatEx(
            crate::lang::locale(),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(st as *const SYSTEMTIME),
            pcw(&fmt_w),
            Some(&mut out[..]),
            PCWSTR::null(),
        );
    }
    let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    from_wide(&out[..end])
}

/// The size of the Calendar flyout (shell mode). Adapts cleanly to notification count and agenda items
/// so empty states stay compact (single-row pill) instead of wasting vertical space (Part F3).
pub fn cal_measure(cw: &mut i32, ch: &mut i32) {
    let work = super::monitors::target_monitor().work;
    let max_w = (work.right - work.left - s(24.0)).max(s(340.0));
    let max_h = (work.bottom - work.top - s(24.0)).max(s(420.0));
    if CAL_Y.get() == 0 {
        cal_today();
    }
    let expanded = CAL_NOTIF_EXPANDED.get() != 0 || !CAL_NOTIF_OPEN_GRP.borrow().is_empty();
    let notifs_len = super::notifications::recent_notifications().len();
    let notif_h_dip: i32 = if notifs_len == 0 {
        40 // compact single-row "✓ All caught up" pill
    } else if expanded {
        290
    } else {
        (notifs_len.min(3) as i32 * 58 + 14).clamp(72, 200)
    };
    let (sy, sm, sd) = (CAL_SEL_Y.get(), CAL_SEL_M.get(), CAL_SEL_D.get());
    let ev_len = if super::cal_sync::feed_count() > 0 {
        super::cal_sync::events_for_day(sy, sm as u8, sd as u8).len()
    } else {
        0
    };
    let agenda_h_dip: i32 = if ev_len == 0 {
        32 // compact 1-line "Today's agenda · No events today" row
    } else {
        32 + (ev_len.min(3) as i32 * 30 + 12)
    };
    // Header(40) + notif_h + gap(12) + date/month/grid(276) + agenda + gap(10) + focus(40) + pad(16)
    let want_h = (40 + notif_h_dip + 12 + 276 + agenda_h_dip + 10 + 40 + 16).clamp(436, FLY_CAL_H_EXPANDED);
    *cw = s(if expanded { FLY_CAL_W_EXPANDED } else { FLY_CAL_W } as f32).min(max_w);
    *ch = s(want_h as f32).min(max_h);
}

fn cal_notif_card_h(n: &super::notifications::NotifRecord, expanded: bool, in_open_group: bool, text_w: f32) -> f32 {
    if !expanded {
        if in_open_group {
            // Inside an expanded app group: show full title + up to 3 wrapped lines so messages are clearly readable.
            let title_h = if n.title.is_empty() {
                0.0
            } else {
                super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), text_w).clamp(sf(15.0), sf(32.0))
            };
            let body_h = if n.body.is_empty() {
                0.0
            } else {
                super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), text_w).clamp(sf(14.0), sf(48.0))
            };
            return (sf(20.0) + title_h + if body_h > 0.0 { body_h + sf(2.0) } else { 0.0 } + sf(8.0)).clamp(sf(52.0), sf(112.0));
        }
        return sf(50.0);
    }
    let title_h = if n.title.is_empty() {
        0.0
    } else {
        super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), text_w).clamp(sf(16.0), sf(42.0))
    };
    let body_h = if n.body.is_empty() {
        0.0
    } else {
        super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), text_w).clamp(sf(15.0), sf(84.0))
    };
    // Header (source + timestamp) + title + body + action pills bar + padding
    (sf(30.0) + title_h + if body_h > 0.0 { body_h + sf(4.0) } else { 0.0 } + sf(34.0)).clamp(sf(104.0), sf(204.0))
}

/// Draws the Calendar and notification flyout (PN_CAL).
pub fn cal_draw(w: f32, h: f32) {
    let lt = unsafe { GetLocalTime() };
    // Copy the palette's colors first, so that PALETTE isn't borrowed while drawing.
    let (c_text, c_sub, c_sub2, c_glyph, c_line, c_chip, c_accent) = {
        let p = PALETTE.borrow();
        (p.text, p.sub, p.sub2, p.glyph, p.line, p.chip, p.accent)
    };
    let lx = sf(18.0);
    let rx = w - sf(18.0);
    let expanded_id = CAL_NOTIF_EXPANDED.get();

    // Notifications header + scrollable interactive Notification Center feed (synced with Notch + NectarLink)
    let notifs = super::notifications::recent_notifications();
    if expanded_id != 0 && !notifs.iter().any(|n| n.id == expanded_id) {
        CAL_NOTIF_EXPANDED.set(0);
    }
    let (sy, sm, sd) = (CAL_SEL_Y.get(), CAL_SEL_M.get(), CAL_SEL_D.get());
    let feeds = super::cal_sync::feed_count();
    let events = if feeds > 0 {
        super::cal_sync::events_for_day(sy, sm as u8, sd as u8)
    } else {
        Vec::new()
    };
    let agenda_body_h = if events.is_empty() {
        0.0
    } else {
        (events.len().min(3) as f32 * sf(30.0) + sf(12.0)).max(sf(42.0))
    };
    let cal_block_h = sf(354.0) + agenda_body_h;
    let notif_top = sf(40.0);
    let has_open_grp = !CAL_NOTIF_OPEN_GRP.borrow().is_empty();
    let notif_bot = if notifs.is_empty() {
        notif_top + sf(38.0) // compact single-row "All caught up" pill
    } else {
        let max_nb = if expanded_id != 0 || has_open_grp { sf(320.0) } else { sf(232.0) };
        (h - cal_block_h - sf(14.0)).clamp(notif_top + sf(56.0), max_nb)
    };
    let dy = notif_bot - sf(94.0);

    let nhdr = if !notifs.is_empty() {
        format!("Notifications ({})", notifs.len())
    } else {
        "Notifications".to_string()
    };
    let dnd_on = super::qs_ops::dnd_is_on();
    let dnd_r = if notifs.is_empty() { rx } else { rx - sf(66.0) };
    let dnd_w = if dnd_on { sf(74.0) } else { sf(30.0) };
    let dnd_l = dnd_r - dnd_w;
    text(&nhdr, TF_BS.borrow().as_ref(), lx, sf(14.0), dnd_l - sf(6.0), sf(34.0), c_text, 1.0);
    // DND header control: compact bell-slash icon when OFF, accent "DND On" pill when ON (contoh notifikasi dan kalender.jpeg)
    if dnd_on {
        fill_rr(dnd_l, sf(14.0), dnd_r, sf(33.0), sf(9.5), c_accent, 1.0);
        pan_hover(dnd_l, sf(14.0), dnd_r, sf(33.0), sf(9.5), PAN_ID_CAL_DND);
        glyph(0xE7ED, TF_GLYPH_SM.borrow().as_ref(), dnd_l + sf(13.0), sf(23.5), sf(7.0), rgba(255, 255, 255, 1.0), 1.0);
        text("DND On", TF_XS.borrow().as_ref(), dnd_l + sf(23.0), sf(14.0), dnd_r - sf(4.0), sf(33.0), rgba(255, 255, 255, 1.0), 1.0);
    } else {
        bt_card(dnd_l, sf(14.0), dnd_r, sf(33.0), sf(9.5), &c_chip, &c_line, 1.0);
        pan_hover(dnd_l, sf(14.0), dnd_r, sf(33.0), sf(9.5), PAN_ID_CAL_DND);
        glyph(0xE7ED, TF_GLYPH_SM.borrow().as_ref(), (dnd_l + dnd_r) * 0.5, sf(23.5), sf(7.5), c_sub, 1.0);
    }
    if !notifs.is_empty() {
        pan_hover(rx - sf(62.0), sf(13.0), rx, sf(33.0), sf(8.0), PAN_ID_CAL_CLEAR_NOTIF);
        wf_text_c("Clear all", TF_XS.borrow().as_ref(), rx - sf(31.0), sf(13.0), sf(33.0), &c_accent);
    }
    bt_card(lx, notif_top, rx, notif_bot, sf(11.0), &c_chip, &c_line, 1.0);
    CAL_NOTIF_VIS.borrow_mut().clear();
    CAL_NOTIF_GRPS.borrow_mut().clear();
    if notifs.is_empty() {
        CAL_NOTIF_SCROLL.set(0.0);
        CAL_NOTIF_MAX_SCROLL.set(0.0);
        CAL_NOTIF_OPEN_GRP.borrow_mut().clear();
        let empty_msg = if dnd_on {
            "\u{2713} All caught up  \u{00B7}  Do not disturb is on"
        } else {
            "\u{2713} All caught up"
        };
        wf_text_c(
            empty_msg,
            TF_S.borrow().as_ref(),
            (lx + rx) * 0.5,
            notif_top,
            notif_bot,
            &c_sub,
        );
    } else {
        // Group notifications per app (newest group first, newest message first inside each group).
        struct NotifGroup<'a> {
            key: String,
            nl_source: bool,
            items: Vec<&'a super::notifications::NotifRecord>,
        }
        let mut groups: Vec<NotifGroup> = Vec::new();
        for n in &notifs {
            let key = super::notifications::notif_group_key(n);
            if let Some(g) = groups.iter_mut().find(|g| g.key.eq_ignore_ascii_case(&key)) {
                g.items.push(n);
                g.nl_source |= n.nl_source;
            } else {
                groups.push(NotifGroup { key, nl_source: n.nl_source, items: vec![n] });
            }
        }
        // Clear stale open-group state if that app no longer has >= 2 notifications.
        {
            let mut og = CAL_NOTIF_OPEN_GRP.borrow_mut();
            if !og.is_empty() && !groups.iter().any(|g| g.items.len() >= 2 && g.key.eq_ignore_ascii_case(&og)) {
                og.clear();
            }
        }
        let open_grp = CAL_NOTIF_OPEN_GRP.borrow().clone();

        let vp_l = lx + sf(4.0);
        let vp_t = notif_top + sf(4.0);
        let vp_r = rx - sf(4.0);
        let vp_b = notif_bot - sf(4.0);
        let vp_h = (vp_b - vp_t).max(sf(40.0));
        let gap = sf(5.0);
        let text_w = (vp_r - vp_l - sf(42.0)).max(sf(120.0));
        let grp_hdr_h = sf(30.0);
        let grp_collapsed_h = sf(66.0);

        let total_h: f32 = groups
            .iter()
            .enumerate()
            .map(|(gi, g)| {
                let h_g = if g.items.len() == 1 {
                    let n = g.items[0];
                    cal_notif_card_h(n, n.id == CAL_NOTIF_EXPANDED.get(), false, text_w)
                } else if g.key.eq_ignore_ascii_case(&open_grp) {
                    let items_h: f32 = g
                        .items
                        .iter()
                        .map(|n| cal_notif_card_h(n, n.id == CAL_NOTIF_EXPANDED.get(), true, text_w - sf(12.0)))
                        .sum::<f32>()
                        + sf(4.0) * g.items.len().saturating_sub(1) as f32;
                    grp_hdr_h + sf(4.0) + items_h + sf(4.0)
                } else {
                    grp_collapsed_h
                };
                h_g + if gi + 1 < groups.len() { gap } else { 0.0 }
            })
            .sum();

        let max_scroll = (total_h - vp_h).max(0.0);
        CAL_NOTIF_MAX_SCROLL.set(max_scroll);
        let scroll = CAL_NOTIF_SCROLL.get().clamp(0.0, max_scroll);
        CAL_NOTIF_SCROLL.set(scroll);
        let has_sb = max_scroll > 1.0;
        let content_r = if has_sb { vp_r - sf(8.0) } else { vp_r };

        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe {
                    rt.PushAxisAlignedClip(
                        &rf(vp_l, vp_t, vp_r, vp_b),
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
            }
        }

        let now_ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let (copied_id, copied_t) = CAL_NOTIF_COPIED.get();
        let mut cur_y = vp_t - scroll;
        let mut vis_ids: Vec<u64> = Vec::new();
        let mut vis_grps: Vec<String> = Vec::new();
        let nl_accent = rgba(56, 189, 248, 1.0);
        let del_red = rgba(239, 68, 68, 1.0);
        let white = rgba(255, 255, 255, 1.0);

        let mut draw_single_card = |n: &super::notifications::NotifRecord, card_l: f32, ry: f32, rh: f32, in_grp: bool| {
            let row_b = ry + rh;
            if row_b <= vp_t || ry >= vp_b || vis_ids.len() >= CAL_NOTIF_VIS_MAX as usize {
                return;
            }
            let slot = vis_ids.len() as i32;
            vis_ids.push(n.id);

            let exp = n.id == CAL_NOTIF_EXPANDED.get();
            let hit_t = ry.max(vp_t);
            let hit_b = row_b.min(vp_b);
            let bar_col = if n.nl_source { nl_accent } else { c_accent };
            let src_label = super::notifications::clean_source_label(&n.app, &n.aumid, &n.source);
            let app_src = if !n.app.is_empty() && !src_label.eq_ignore_ascii_case(&n.app) {
                format!("{} \u{00B7} {}", n.app, src_label)
            } else if !n.app.is_empty() {
                n.app.clone()
            } else {
                src_label.clone()
            };
            let when = super::notifications::format_notif_when(&n.time, n.tick_ms);

            if exp {
                let card_bg = if LIGHT.get() { rgba(255, 255, 255, 0.72) } else { rgba(255, 255, 255, 0.065) };
                bt_card(card_l, ry, content_r, row_b, sf(9.0), &card_bg, &bar_col, 1.0);
            } else if in_grp {
                let sub_bg = if LIGHT.get() { rgba(255, 255, 255, 0.50) } else { rgba(255, 255, 255, 0.04) };
                bt_card(card_l, ry, content_r, row_b, sf(8.0), &sub_bg, &c_line, 0.85);
            }
            if hit_b > hit_t {
                pan_hover(card_l, hit_t, content_r, hit_b, sf(9.0), PAN_ID_CAL_NOTIF_ROW + slot);
            }
            fill_rr(card_l + sf(4.0), ry + sf(6.0), card_l + sf(6.5), row_b - sf(6.0), sf(1.2), bar_col, if in_grp { 0.72 } else { 1.0 });

            let x_sz = sf(20.0);
            let x_l = content_r - sf(4.0) - x_sz;
            let time_r = if exp { content_r - sf(8.0) } else { x_l - sf(4.0) };
            let tw = super::core_c1::measure_text(&when, TF_XS.borrow().as_ref()).min(sf(96.0));
            let badge_l = card_l + sf(11.0);
            let badge_t = ry + sf(4.0);
            let badge_b = badge_t + sf(18.0);

            if !in_grp {
                let badge_max_r = (time_r - tw - sf(8.0)).max(badge_l + sf(48.0));
                let badge_txt = format!("{app_src} \u{2197}");
                let bw = (super::core_c1::measure_text(&badge_txt, TF_XS.borrow().as_ref()) + sf(10.0))
                    .min(badge_max_r - badge_l)
                    .max(sf(40.0));
                let badge_bg = D2D1_COLOR_F { r: bar_col.r, g: bar_col.g, b: bar_col.b, a: if LIGHT.get() { 0.14 } else { 0.18 } };
                fill_rr(badge_l, badge_t, badge_l + bw, badge_b, sf(6.0), badge_bg, 1.0);
                if badge_b > vp_t && badge_t < vp_b {
                    pan_hover(badge_l, badge_t.max(vp_t), badge_l + bw, badge_b.min(vp_b), sf(6.0), PAN_ID_CAL_NOTIF_SRC + slot);
                }
                text(&badge_txt, TF_XS.borrow().as_ref(), badge_l + sf(5.0), badge_t, badge_l + bw - sf(3.0), badge_b, bar_col, 1.0);
                text(&when, TF_XS.borrow().as_ref(), time_r - tw, badge_t, time_r, badge_b, c_sub, 1.0);
            } else {
                // Inside an expanded group: show sender/title cleanly on top left and timestamp on top right + crisp ×
                let top_lbl = if !n.title.is_empty() { n.title.as_str() } else { app_src.as_str() };
                text(crate::lang::keep(top_lbl), TF_SS.borrow().as_ref(), badge_l, badge_t, (time_r - tw - sf(6.0)).max(badge_l + sf(40.0)), badge_b, c_text, 1.0);
                text(&when, TF_XS.borrow().as_ref(), time_r - tw, badge_t, time_r, badge_b, c_sub, 1.0);
            }

            if !exp {
                let x_t = ry + sf(4.0);
                if x_t + x_sz > vp_t && x_t < vp_b {
                    pan_hover(x_l, x_t.max(vp_t), x_l + x_sz, (x_t + x_sz).min(vp_b), sf(6.0), PAN_ID_CAL_NOTIF_X + slot);
                }
                glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + x_sz * 0.5, x_t + x_sz * 0.5, sf(6.5), c_sub, 0.85);
                if in_grp {
                    let body_txt = if !n.body.is_empty() { n.body.as_str() } else { n.title.as_str() };
                    super::core_c1::text_wrap(crate::lang::keep(body_txt), TF_XS.borrow().as_ref(), badge_l, badge_b + sf(2.0), content_r - sf(10.0), row_b - sf(4.0), c_sub, 1.0);
                } else {
                    let detail = if !n.title.is_empty() && !n.body.is_empty() {
                        format!("{} \u{2014} {}", n.title, n.body)
                    } else if !n.title.is_empty() {
                        n.title.clone()
                    } else {
                        n.body.clone()
                    };
                    text(crate::lang::keep(&detail), TF_XS.borrow().as_ref(), badge_l, badge_b + sf(2.0), x_l - sf(6.0), row_b - sf(3.0), c_text, 1.0);
                }
            } else {
                // Expanded rich view: full multi-line title + body + Open / Copy / Delete action pills!
                let mut ty = badge_b + sf(5.0);
                let tr = content_r - sf(10.0);
                if !n.title.is_empty() && !in_grp {
                    let th = super::core_c1::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), tr - badge_l).clamp(sf(16.0), sf(42.0));
                    super::core_c1::text_wrap(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), badge_l, ty, tr, ty + th, c_text, 1.0);
                    ty += th + sf(3.0);
                }
                if !n.body.is_empty() {
                    let bh = (row_b - sf(34.0) - ty).max(sf(15.0));
                    super::core_c1::text_wrap(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), badge_l, ty, tr, ty + bh, c_sub, 1.0);
                }
                let ab_b = row_b - sf(6.0);
                let ab_t = ab_b - sf(22.0);
                let mut ax = badge_l;
                let btn_gap = sf(6.0);

                let open_w = sf(58.0);
                fill_rr(ax, ab_t, ax + open_w, ab_b, sf(7.0), bar_col, 1.0);
                if ab_b > vp_t && ab_t < vp_b {
                    pan_hover(ax, ab_t.max(vp_t), ax + open_w, ab_b.min(vp_b), sf(7.0), PAN_ID_CAL_NOTIF_OPEN + slot);
                }
                wf_text_c("Open", TF_XS.borrow().as_ref(), ax + open_w * 0.5, ab_t, ab_b, &white);
                ax += open_w + btn_gap;

                let is_copied = copied_id == n.id && now_ms.saturating_sub(copied_t) < 1600;
                let copy_lbl = if is_copied { "Copied" } else { "Copy" };
                let copy_w = sf(58.0);
                bt_card(ax, ab_t, ax + copy_w, ab_b, sf(7.0), &c_chip, &c_line, 1.0);
                if ab_b > vp_t && ab_t < vp_b {
                    pan_hover(ax, ab_t.max(vp_t), ax + copy_w, ab_b.min(vp_b), sf(7.0), PAN_ID_CAL_NOTIF_COPY + slot);
                }
                wf_text_c(copy_lbl, TF_XS.borrow().as_ref(), ax + copy_w * 0.5, ab_t, ab_b, if is_copied { &bar_col } else { &c_text });

                let del_w = sf(62.0);
                let del_l = tr - del_w;
                let del_bg = D2D1_COLOR_F { r: del_red.r, g: del_red.g, b: del_red.b, a: if LIGHT.get() { 0.12 } else { 0.18 } };
                fill_rr(del_l, ab_t, tr, ab_b, sf(7.0), del_bg, 1.0);
                if ab_b > vp_t && ab_t < vp_b {
                    pan_hover(del_l, ab_t.max(vp_t), tr, ab_b.min(vp_b), sf(7.0), PAN_ID_CAL_NOTIF_X + slot);
                }
                wf_text_c("Delete", TF_XS.borrow().as_ref(), del_l + del_w * 0.5, ab_t, ab_b, &del_red);
            }
        };

        for g in &groups {
            if g.items.len() == 1 {
                let n = g.items[0];
                let rh = cal_notif_card_h(n, n.id == CAL_NOTIF_EXPANDED.get(), false, text_w);
                draw_single_card(n, vp_l, cur_y, rh, false);
                cur_y += rh + gap;
            } else {
                let is_open = g.key.eq_ignore_ascii_case(&open_grp);
                let bar_col = if g.nl_source { nl_accent } else { c_accent };
                let newest = g.items[0];
                let when = super::notifications::format_notif_when(&newest.time, newest.tick_ms);
                let gslot = if vis_grps.len() < CAL_NOTIF_VIS_MAX as usize {
                    let s_i = vis_grps.len() as i32;
                    vis_grps.push(g.key.clone());
                    Some(s_i)
                } else {
                    None
                };

                if !is_open {
                    // Collapsed App Group Card with subtle stacked-card deck layer + group × button
                    let ry = cur_y;
                    let row_b = ry + grp_collapsed_h;
                    cur_y = row_b + gap;
                    if row_b <= vp_t || ry >= vp_b {
                        continue;
                    }
                    // Stacked paper hint underneath
                    fill_rr(vp_l + sf(8.0), row_b - sf(4.0), content_r - sf(8.0), row_b, sf(5.0), c_line, 0.55);
                    let card_b = row_b - sf(3.0);
                    let grp_bg = if LIGHT.get() { rgba(255, 255, 255, 0.62) } else { rgba(255, 255, 255, 0.05) };
                    bt_card(vp_l, ry, content_r, card_b, sf(9.0), &grp_bg, &c_line, 1.0);
                    if let Some(gs) = gslot {
                        pan_hover(vp_l, ry.max(vp_t), content_r, card_b.min(vp_b), sf(9.0), PAN_ID_CAL_NOTIF_GRP + gs);
                    }
                    fill_rr(vp_l + sf(4.0), ry + sf(6.0), vp_l + sf(7.0), card_b - sf(6.0), sf(1.5), bar_col, 1.0);

                    // Top row: App badge + Count pill + timestamp + chevron + Group Clear ×
                    let x_sz = sf(20.0);
                    let x_l = content_r - sf(5.0) - x_sz;
                    let x_t = ry + sf(5.0);
                    let chev_l = x_l - sf(18.0);
                    let time_r = chev_l - sf(4.0);
                    let tw = super::core_c1::measure_text(&when, TF_XS.borrow().as_ref()).min(sf(92.0));
                    let bl = vp_l + sf(12.0);
                    let bt = ry + sf(5.0);
                    let bb = bt + sf(18.0);
                    let cnt_s = format!("{}", g.items.len());
                    let cnt_w = (super::core_c1::measure_text(&cnt_s, TF_XS.borrow().as_ref()) + sf(12.0)).max(sf(20.0));
                    let max_app_w = (time_r - tw - cnt_w - sf(14.0) - bl).max(sf(48.0));
                    let app_w = (super::core_c1::measure_text(&g.key, TF_XS.borrow().as_ref()) + sf(10.0)).min(max_app_w);
                    let badge_bg = D2D1_COLOR_F { r: bar_col.r, g: bar_col.g, b: bar_col.b, a: if LIGHT.get() { 0.14 } else { 0.19 } };
                    fill_rr(bl, bt, bl + app_w, bb, sf(6.0), badge_bg, 1.0);
                    text(crate::lang::keep(&g.key), TF_XS.borrow().as_ref(), bl + sf(5.0), bt, bl + app_w - sf(3.0), bb, bar_col, 1.0);
                    let cl = bl + app_w + sf(5.0);
                    fill_rr(cl, bt + sf(1.0), cl + cnt_w, bb - sf(1.0), sf(8.0), bar_col, 0.92);
                    wf_text_c(&cnt_s, TF_XS.borrow().as_ref(), cl + cnt_w * 0.5, bt, bb, &white);
                    text(&when, TF_XS.borrow().as_ref(), time_r - tw, bt, time_r, bb, c_sub, 1.0);
                    glyph(0xE70D, TF_GLYPH_SM.borrow().as_ref(), chev_l + sf(8.0), (bt + bb) * 0.5, sf(6.5), c_sub, 0.85);
                    if let Some(gs) = gslot {
                        if x_t + x_sz > vp_t && x_t < vp_b {
                            pan_hover(x_l, x_t.max(vp_t), x_l + x_sz, (x_t + x_sz).min(vp_b), sf(6.0), PAN_ID_CAL_NOTIF_GRP_X + gs);
                        }
                    }
                    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + x_sz * 0.5, x_t + x_sz * 0.5, sf(6.5), c_sub, 0.88);

                    // Preview of latest message + "+N more" hint
                    let preview = if !newest.title.is_empty() && !newest.body.is_empty() {
                        format!("{} \u{2014} {}", newest.title, newest.body)
                    } else if !newest.title.is_empty() {
                        newest.title.clone()
                    } else {
                        newest.body.clone()
                    };
                    text(crate::lang::keep(&preview), TF_XS.borrow().as_ref(), bl, bb + sf(3.0), content_r - sf(10.0), bb + sf(20.0), c_text, 1.0);
                    let more = format!("+{} more from {} \u{00B7} Click to expand", g.items.len() - 1, g.key);
                    text(&more, TF_XS.borrow().as_ref(), bl, bb + sf(20.0), content_r - sf(10.0), card_b - sf(3.0), c_sub, 0.9);
                } else {
                    // Expanded App Group: sticky-style header with Group × + scrollable list of full messages each with its own ×!
                    let hy = cur_y;
                    let hb = hy + grp_hdr_h;
                    if hb > vp_t && hy < vp_b {
                        let hdr_bg = D2D1_COLOR_F { r: bar_col.r, g: bar_col.g, b: bar_col.b, a: if LIGHT.get() { 0.12 } else { 0.16 } };
                        bt_card(vp_l, hy, content_r, hb, sf(8.0), &hdr_bg, &bar_col, 0.85);
                        if let Some(gs) = gslot {
                            pan_hover(vp_l, hy.max(vp_t), content_r, hb.min(vp_b), sf(8.0), PAN_ID_CAL_NOTIF_GRP + gs);
                        }
                        let x_sz = sf(20.0);
                        let x_l = content_r - sf(5.0) - x_sz;
                        let x_t = hy + (grp_hdr_h - x_sz) * 0.5;
                        let chev_l = x_l - sf(18.0);
                        let hdr_lbl = format!("{} ({})", g.key, g.items.len());
                        text(crate::lang::keep(&hdr_lbl), TF_SS.borrow().as_ref(), vp_l + sf(10.0), hy, chev_l - sf(6.0), hb, bar_col, 1.0);
                        glyph(0xE70E, TF_GLYPH_SM.borrow().as_ref(), chev_l + sf(8.0), (hy + hb) * 0.5, sf(6.5), bar_col, 0.9);
                        if let Some(gs) = gslot {
                            if x_t + x_sz > vp_t && x_t < vp_b {
                                pan_hover(x_l, x_t.max(vp_t), x_l + x_sz, (x_t + x_sz).min(vp_b), sf(6.0), PAN_ID_CAL_NOTIF_GRP_X + gs);
                            }
                        }
                        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + x_sz * 0.5, x_t + x_sz * 0.5, sf(6.5), del_red, 0.92);
                    }
                    cur_y = hb + sf(4.0);
                    for n in &g.items {
                        let rh = cal_notif_card_h(n, n.id == CAL_NOTIF_EXPANDED.get(), true, text_w - sf(12.0));
                        draw_single_card(n, vp_l + sf(8.0), cur_y, rh, true);
                        cur_y += rh + sf(4.0);
                    }
                    cur_y += gap;
                }
            }
        }
        *CAL_NOTIF_VIS.borrow_mut() = vis_ids;
        *CAL_NOTIF_GRPS.borrow_mut() = vis_grps;

        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PopAxisAlignedClip() };
            }
        }

        // Sleek vertical scrollbar thumb when scrollable
        if has_sb {
            let sb_l = vp_r - sf(4.5);
            let sb_r = vp_r - sf(1.5);
            let max_th = (vp_h - sf(8.0)).max(sf(12.0));
            let min_th = sf(22.0).min(max_th);
            let thumb_h = ((vp_h / total_h) * vp_h).clamp(min_th, max_th);
            let frac = (scroll / max_scroll).clamp(0.0, 1.0);
            let thumb_t = vp_t + frac * (vp_h - thumb_h);
            fill_rr(sb_l, vp_t, sb_r, vp_b, sf(1.5), c_line, 0.45);
            fill_rr(sb_l, thumb_t, sb_r, thumb_t + thumb_h, sf(1.5), c_sub, 0.72);
        }
    }

    // title: today's date in the user's locale, e.g. "Thursday, 12 November"
    let title = date_text(&lt, "dddd, d MMMM", 64);
    text(&title, TF_B.borrow().as_ref(), lx, sf(104.0) + dy, rx, sf(126.0) + dy, c_text, 1.0);

    // the month and year on screen, then Today pill + ‹ › buttons (Part F3)
    let ms = SYSTEMTIME {
        wYear: CAL_Y.get() as u16,
        wMonth: CAL_M.get() as u16,
        wDay: 1,
        ..Default::default()
    };
    let my = date_text(&ms, "MMMM yyyy", 48);
    let nt = sf(136.0) + dy;
    let nb = sf(164.0) + dy;
    let today_r = rx - sf(70.0);
    let today_l = today_r - sf(52.0);
    text(&my, TF_BS.borrow().as_ref(), lx, nt, today_l - sf(6.0), nb, c_text, 1.0);
    bt_card(today_l, nt + sf(2.0), today_r, nb - sf(2.0), sf(11.0), &c_chip, &c_line, 1.0);
    pan_hover(today_l, nt + sf(2.0), today_r, nb - sf(2.0), sf(11.0), PAN_ID_CAL_TODAY);
    wf_text_c("Today", TF_XS.borrow().as_ref(), (today_l + today_r) * 0.5, nt, nb, &c_text);
    pan_hover(rx - sf(64.0), nt, rx - sf(36.0), nb, sf(14.0), PAN_ID_CAL_PREV);
    glyph(0xE76B, TF_GLYPH.borrow().as_ref(), rx - sf(50.0), (nt + nb) * 0.5, sf(10.0), c_glyph, 1.0);
    pan_hover(rx - sf(28.0), nt, rx, nb, sf(14.0), PAN_ID_CAL_NEXT);
    glyph(0xE76C, TF_GLYPH.borrow().as_ref(), rx - sf(14.0), (nt + nb) * 0.5, sf(10.0), c_glyph, 1.0);

    // day names: the order follows the first day of the week. 1..7 Nov 2026 = Sunday..Saturday.
    let first_dow = cal_first_dow();
    let start_sun = (first_dow + 1) % 7; // from Sunday = 0
    let cw7 = (rx - lx) / 7.0;
    for c in 0..7 {
        let dn = SYSTEMTIME {
            wYear: 2026,
            wMonth: 11,
            wDay: (1 + (start_sun + c) % 7) as u16,
            ..Default::default()
        };
        let dl = date_text(&dn, "ddd", 16);
        wf_text_c(
            &dl,
            TF_XSC.borrow().as_ref(),
            lx + c as f32 * cw7 + cw7 * 0.5,
            sf(170.0) + dy,
            sf(186.0) + dy,
            &c_sub,
        );
    }

    // 6x7 month grid: today = accent circle, selected = accent border, synced events = indicator dot
    let mut g = [W12Day::default(); 42];
    w12_month_grid(CAL_Y.get(), CAL_M.get(), first_dow, &mut g);
    *CAL_GRID.borrow_mut() = g;
    let (sy, sm, sd) = (CAL_SEL_Y.get(), CAL_SEL_M.get(), CAL_SEL_D.get());
    let top = sf(192.0) + dy;
    let cell = sf(30.0);
    for (i, day) in g.iter().enumerate() {
        let r = (i / 7) as f32;
        let c = (i % 7) as f32;
        let cx = lx + c * cw7 + cw7 * 0.5;
        let cy = top + r * cell + cell * 0.5;
        // GetLocalTime runs on every draw, so the marker moves as soon as the date changes.
        let today = cal_is_today(day, (lt.wYear as i32, lt.wMonth as i32, lt.wDay as i32));
        let selected = day.y == sy && day.m == sm && day.d == sd;
        pan_hover(cx - sf(14.0), cy - sf(14.0), cx + sf(14.0), cy + sf(14.0), sf(14.0), PAN_ID_CAL_DAY + i as i32);
        if today {
            fill_rr(cx - sf(14.0), cy - sf(14.0), cx + sf(14.0), cy + sf(14.0), sf(14.0), c_accent, 1.0);
        } else if selected {
            bt_card(cx - sf(14.0), cy - sf(14.0), cx + sf(14.0), cy + sf(14.0), sf(14.0), &c_chip, &c_accent, 1.0);
        }
        let num = format!("{}", day.d);
        let white = rgba(255, 255, 255, 1.0);
        let ink = if today {
            white
        } else if day.in_month {
            c_text
        } else {
            c_sub2
        };
        let has_ev = super::cal_sync::has_events_on(day.y, day.m as u8, day.d as u8);
        let y_off = if has_ev { -sf(1.5) } else { 0.0 };
        let tf_day = if today { TF_SS.borrow() } else { TF_S.borrow() };
        wf_text_c(&num, tf_day.as_ref(), cx, cy - sf(11.0) + y_off, cy + sf(11.0) + y_off, &ink);
        if has_ev {
            let dot_c = if today { white } else { c_accent };
            let dr = sf(1.8);
            fill_rr(cx - dr, cy + sf(8.0) - dr, cx + dr, cy + sf(8.0) + dr, dr, dot_c, 1.0);
        }
    }

    // Adaptive Agenda section (Part F3: compact 1-line row when empty; expands cleanly when events exist!)
    let is_today = sy == lt.wYear as i32 && sm == lt.wMonth as i32 && sd == lt.wDay as i32;
    let ag_base = if is_today {
        "Today's agenda".to_string()
    } else {
        let sel_st = SYSTEMTIME {
            wYear: sy.max(1601) as u16,
            wMonth: sm.clamp(1, 12) as u16,
            wDay: sd.clamp(1, 31) as u16,
            ..Default::default()
        };
        date_text(&sel_st, "ddd, d MMM", 32)
    };
    let edits = super::cal_sync::can_edit();
    let ag_y0 = sf(378.0) + dy;
    let ag_y1 = sf(404.0) + dy;
    let ag_cy = (ag_y0 + ag_y1) * 0.5;
    let ag_hdr = if events.is_empty() {
        format!("{ag_base}  \u{00B7}  No events")
    } else {
        ag_base
    };
    text(&ag_hdr, TF_SS.borrow().as_ref(), lx, ag_y0, rx - sf(94.0), ag_y1, if events.is_empty() { c_sub } else { c_text }, 1.0);
    // Compact right actions: Sync + Settings (+ Add when editable)
    let ico_s = sf(22.0);
    let mut ax = rx;
    let set_l = ax - ico_s;
    pan_hover(set_l, ag_cy - ico_s * 0.5, ax, ag_cy + ico_s * 0.5, sf(7.0), PAN_ID_CAL_FEEDS);
    glyph(0xE713, TF_GLYPH_SM.borrow().as_ref(), set_l + ico_s * 0.5, ag_cy, sf(7.0), c_sub, 1.0);
    ax = set_l - sf(4.0);
    if feeds > 0 {
        let sy_l = ax - ico_s;
        pan_hover(sy_l, ag_cy - ico_s * 0.5, ax, ag_cy + ico_s * 0.5, sf(7.0), PAN_ID_CAL_SYNC);
        glyph(0xE895, TF_GLYPH_SM.borrow().as_ref(), sy_l + ico_s * 0.5, ag_cy, sf(7.0), c_glyph, 1.0);
        ax = sy_l - sf(4.0);
    }
    if edits {
        let add_l = ax - sf(46.0);
        bt_card(add_l, ag_y0 + sf(2.0), ax, ag_y1 - sf(2.0), sf(8.0), &c_chip, &c_line, 1.0);
        pan_hover(add_l, ag_y0 + sf(2.0), ax, ag_y1 - sf(2.0), sf(8.0), PAN_ID_CAL_NEW);
        wf_text_c("+ Add", TF_XS.borrow().as_ref(), (add_l + ax) * 0.5, ag_y0, ag_y1, &c_accent);
    }

    {
        let mut urls = CAL_EV_URLS.borrow_mut();
        for u in urls.iter_mut() {
            u.clear();
        }
    }
    // Bottom Quick Focus Timer bar pinned cleanly at bottom (Part F3)
    let foc_b = h - sf(12.0);
    let foc_t = foc_b - sf(38.0);
    if !events.is_empty() {
        let card_t = ag_y1 + sf(6.0);
        let card_b = (foc_t - sf(10.0)).max(card_t + sf(36.0));
        bt_card(lx, card_t, rx, card_b, sf(12.0), &c_chip, &c_line, 1.0);
        let row_h = sf(28.0);
        let mut urls = CAL_EV_URLS.borrow_mut();
        for (idx, ev) in events.iter().take(3).enumerate() {
            let ry = card_t + sf(4.0) + idx as f32 * row_h;
            if ry + row_h > card_b {
                break;
            }
            let has_join = ev.meeting_url.is_some();
            let own = edits && ev.uid.starts_with("gcal:");
            if own {
                pan_hover(lx + sf(4.0), ry, rx - sf(4.0), ry + row_h - sf(2.0), sf(8.0), PAN_ID_CAL_EDIT + idx as i32);
            }
            if let Some(u) = &ev.meeting_url {
                urls[idx] = u.clone();
                let l = if own { rx - sf(48.0) } else { lx + sf(4.0) };
                pan_hover(l, ry, rx - sf(4.0), ry + row_h - sf(2.0), sf(8.0), PAN_ID_CAL_EV + idx as i32);
            }
            fill_rr(lx + sf(10.0), ry + sf(5.0), lx + sf(13.0), ry + row_h - sf(7.0), sf(1.5), c_accent, 1.0);
            let time_s = ev.time_label();
            let time_w = sf(46.0);
            text(&time_s, TF_XS.borrow().as_ref(), lx + sf(18.0), ry, lx + sf(18.0) + time_w, ry + row_h - sf(2.0), c_sub, 1.0);
            let title_r = if has_join { rx - sf(50.0) } else { rx - sf(10.0) };
            text(crate::lang::keep(&ev.title), TF_S.borrow().as_ref(), lx + sf(66.0), ry, title_r, ry + row_h - sf(2.0), c_text, 1.0);
            if has_join {
                let white = rgba(255, 255, 255, 1.0);
                fill_rr(rx - sf(46.0), ry + sf(4.0), rx - sf(8.0), ry + row_h - sf(6.0), sf(8.0), c_accent, 1.0);
                wf_text_c("Join", TF_XS.borrow().as_ref(), rx - sf(27.0), ry + sf(4.0), ry + row_h - sf(6.0), &white);
            }
        }
    }

    // Quick Focus Timer Bar (Part F3: Idle `- 30 mins + | ▶ Focus`, Running `⏱ Focus · MM:SS left | ⏸ Pause | ■ Stop`)
    bt_card(lx, foc_t, rx, foc_b, sf(12.0), &c_chip, &c_line, 1.0);
    let foc = crate::focus::current();
    let now_ms = crate::focus::now_ms();
    let white = rgba(255, 255, 255, 1.0);
    match foc.run {
        crate::focus::Run::Idle => {
            let mins = (foc.length(crate::focus::Phase::Work) / 60).max(5);
            let dn_r = lx + sf(34.0);
            let up_l = lx + sf(112.0);
            let up_r = up_l + sf(26.0);
            pan_hover(lx + sf(6.0), foc_t + sf(5.0), dn_r, foc_b - sf(5.0), sf(8.0), PAN_ID_CAL_FOC_DN);
            wf_text_c("\u{2212}", TF_BS.borrow().as_ref(), lx + sf(20.0), foc_t, foc_b, &c_text);
            wf_text_c(&format!("{mins} mins"), TF_SS.borrow().as_ref(), (dn_r + up_l) * 0.5, foc_t, foc_b, &c_text);
            pan_hover(up_l, foc_t + sf(5.0), up_r, foc_b - sf(5.0), sf(8.0), PAN_ID_CAL_FOC_UP);
            wf_text_c("+", TF_BS.borrow().as_ref(), (up_l + up_r) * 0.5, foc_t, foc_b, &c_text);

            let go_l = rx - sf(92.0);
            fill_rr(go_l, foc_t + sf(5.0), rx - sf(6.0), foc_b - sf(5.0), sf(9.0), c_accent, 1.0);
            pan_hover(go_l, foc_t + sf(5.0), rx - sf(6.0), foc_b - sf(5.0), sf(9.0), PAN_ID_CAL_FOC_GO);
            wf_text_c("\u{25B6} Focus", TF_XS.borrow().as_ref(), (go_l + rx - sf(6.0)) * 0.5, foc_t + sf(5.0), foc_b - sf(5.0), &white);
        }
        crate::focus::Run::Until(_) | crate::focus::Run::Paused(_) => {
            let left_s = (foc.left_ms(now_ms) + 999) / 1000;
            let mm = left_s / 60;
            let ss = left_s % 60;
            let paused = matches!(foc.run, crate::focus::Run::Paused(_));
            let frac = 1.0 - (foc.left_ms(now_ms) as f32 / foc.total_ms().max(1) as f32).clamp(0.0, 1.0);
            let pb_w = (rx - lx - sf(12.0)) * frac;
            fill_rr(lx + sf(6.0), foc_b - sf(3.0), lx + sf(6.0) + pb_w.max(sf(4.0)), foc_b - sf(1.0), sf(1.0), c_accent, 0.9);
            glyph(0xE916, TF_GLYPH_SM.borrow().as_ref(), lx + sf(16.0), (foc_t + foc_b) * 0.5, sf(7.5), c_accent, 1.0);
            let lbl = format!("Focus \u{00B7} {mm:02}:{ss:02}{}", if paused { " (Paused)" } else { " left" });
            text(&lbl, TF_SS.borrow().as_ref(), lx + sf(28.0), foc_t, rx - sf(122.0), foc_b - sf(2.0), c_text, 1.0);
            let stp_l = rx - sf(56.0);
            let pau_l = stp_l - sf(62.0);
            fill_rr(pau_l, foc_t + sf(6.0), stp_l - sf(4.0), foc_b - sf(6.0), sf(8.0), c_accent, 1.0);
            pan_hover(pau_l, foc_t + sf(6.0), stp_l - sf(4.0), foc_b - sf(6.0), sf(8.0), PAN_ID_CAL_FOC_GO);
            wf_text_c(if paused { "\u{25B6} Go" } else { "\u{23F8} Pause" }, TF_XS.borrow().as_ref(), (pau_l + stp_l - sf(4.0)) * 0.5, foc_t + sf(6.0), foc_b - sf(6.0), &white);
            bt_card(stp_l, foc_t + sf(6.0), rx - sf(6.0), foc_b - sf(6.0), sf(8.0), &c_chip, &c_line, 1.0);
            pan_hover(stp_l, foc_t + sf(6.0), rx - sf(6.0), foc_b - sf(6.0), sf(8.0), PAN_ID_CAL_FOC_STOP);
            wf_text_c("\u{25A0} Stop", TF_XS.borrow().as_ref(), (stp_l + rx - sf(6.0)) * 0.5, foc_t + sf(6.0), foc_b - sf(6.0), &c_text);
        }
    }
}

/// Handle clicks in the Calendar flyout (navigation, day selection, sync, feeds, meeting Join).
pub fn cal_activate(id: i32) {
    if id == PAN_ID_CAL_PREV {
        cal_step(-1);
    } else if id == PAN_ID_CAL_NEXT {
        cal_step(1);
    } else if id == PAN_ID_CAL_TODAY {
        cal_today();
    } else if id == PAN_ID_CAL_SYNC {
        super::cal_sync::sync_async();
    } else if id == PAN_ID_CAL_DND {
        let next = !super::qs_ops::dnd_is_on();
        super::qs_ops::dnd_set(next);
    } else if id == PAN_ID_CAL_FOC_DN || id == PAN_ID_CAL_FOC_UP {
        let delta: i32 = if id == PAN_ID_CAL_FOC_UP { 5 } else { -5 };
        crate::focus::change(|f| {
            let cur_m = (f.length(crate::focus::Phase::Work) / 60) as i32;
            let next_m = (cur_m + delta).clamp(5, 180) as u32;
            f.set_length(crate::focus::Phase::Work, next_m * 60);
        });
    } else if id == PAN_ID_CAL_FOC_GO {
        let now = crate::focus::now_ms();
        crate::focus::change(|f| f.toggle(now));
    } else if id == PAN_ID_CAL_FOC_STOP {
        crate::focus::change(|f| f.stop());
    } else if id == PAN_ID_CAL_SIGNOUT {
        super::cal_sync::sign_out_all();
    } else if id == PAN_ID_CAL_CLEAR_NOTIF {
        super::notifications::clear_notifications();
        let was_exp = CAL_NOTIF_EXPANDED.get() != 0 || !CAL_NOTIF_OPEN_GRP.borrow().is_empty();
        CAL_NOTIF_EXPANDED.set(0);
        CAL_NOTIF_OPEN_GRP.borrow_mut().clear();
        CAL_NOTIF_SCROLL.set(0.0);
        if was_exp {
            super::panel::panel_resize_current();
            return;
        }
    } else if (PAN_ID_CAL_NOTIF_GRP..PAN_ID_CAL_NOTIF_GRP + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_GRP) as usize;
        // Taken out first: an `if let` would keep the list borrowed while the panel draws itself again.
        let key = CAL_NOTIF_GRPS.borrow().get(slot).cloned();
        if let Some(key) = key {
            let mut og = CAL_NOTIF_OPEN_GRP.borrow_mut();
            if og.eq_ignore_ascii_case(&key) {
                og.clear();
            } else {
                *og = key;
            }
            drop(og);
            CAL_NOTIF_EXPANDED.set(0);
            CAL_NOTIF_SCROLL.set(0.0);
            super::panel::panel_resize_current();
            return;
        }
    } else if (PAN_ID_CAL_NOTIF_GRP_X..PAN_ID_CAL_NOTIF_GRP_X + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_GRP_X) as usize;
        // Taken out first: an `if let` would keep the list borrowed while the panel draws itself again.
        let key = CAL_NOTIF_GRPS.borrow().get(slot).cloned();
        if let Some(key) = key {
            super::notifications::dismiss_notification_group(&key);
            let was_open = CAL_NOTIF_OPEN_GRP.borrow().eq_ignore_ascii_case(&key);
            if was_open {
                CAL_NOTIF_OPEN_GRP.borrow_mut().clear();
            }
            CAL_NOTIF_EXPANDED.set(0);
            CAL_NOTIF_SCROLL.set(0.0);
            super::panel::panel_resize_current();
            return;
        }
    } else if (PAN_ID_CAL_NOTIF_ROW..PAN_ID_CAL_NOTIF_ROW + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_ROW) as usize;
        let nid = CAL_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 {
            let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
            let dbl_ms = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }.max(350) as u64;
            let (prev_id, prev_t) = CAL_NOTIF_LAST_CLICK.get();
            CAL_NOTIF_LAST_CLICK.set((nid, now));
            if prev_id == nid && now.saturating_sub(prev_t) <= dbl_ms {
                // Double-click: open notification's source app immediately!
                CAL_NOTIF_LAST_CLICK.set((0, 0));
                if let Some(n) = super::notifications::recent_notifications().into_iter().find(|r| r.id == nid) {
                    super::panel::panel_close();
                    if !super::notifications::open_notification_source(&n.app, &n.aumid, &n.source) {
                super::notch::notch_missing_app(&n.app);
            }
                    return;
                }
            } else {
                // Single-click: toggle expanded wider view!
                let next = if CAL_NOTIF_EXPANDED.get() == nid { 0 } else { nid };
                CAL_NOTIF_EXPANDED.set(next);
                super::panel::panel_resize_current();
                return;
            }
        }
    } else if (PAN_ID_CAL_NOTIF_SRC..PAN_ID_CAL_NOTIF_SRC + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_SRC) as usize;
        let nid = CAL_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if let Some(n) = super::notifications::recent_notifications().into_iter().find(|r| r.id == nid) {
            super::panel::panel_close();
            if !super::notifications::open_notification_source(&n.app, &n.aumid, &n.source) {
                super::notch::notch_missing_app(&n.app);
            }
            return;
        }
    } else if (PAN_ID_CAL_NOTIF_OPEN..PAN_ID_CAL_NOTIF_OPEN + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_OPEN) as usize;
        let nid = CAL_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if let Some(n) = super::notifications::recent_notifications().into_iter().find(|r| r.id == nid) {
            super::panel::panel_close();
            if !super::notifications::open_notification_source(&n.app, &n.aumid, &n.source) {
                super::notch::notch_missing_app(&n.app);
            }
            return;
        }
    } else if (PAN_ID_CAL_NOTIF_COPY..PAN_ID_CAL_NOTIF_COPY + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_COPY) as usize;
        let nid = CAL_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 && super::notifications::copy_notification_text(nid) {
            let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
            CAL_NOTIF_COPIED.set((nid, now));
        }
    } else if (PAN_ID_CAL_NOTIF_X..PAN_ID_CAL_NOTIF_X + CAL_NOTIF_VIS_MAX).contains(&id) {
        let slot = (id - PAN_ID_CAL_NOTIF_X) as usize;
        let nid = CAL_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 {
            super::notifications::dismiss_notification(nid);
            if CAL_NOTIF_EXPANDED.get() == nid {
                CAL_NOTIF_EXPANDED.set(0);
                super::panel::panel_resize_current();
                return;
            }
        }
    } else if id == PAN_ID_CAL_FEEDS {
        let p = super::cal_sync::ensure_calendars_file();
        shell_open(&p.to_string_lossy());
        return;
    } else if (PAN_ID_CAL_DAY..PAN_ID_CAL_DAY + 42).contains(&id) {
        let d = CAL_GRID.borrow()[(id - PAN_ID_CAL_DAY) as usize];
        if d.y > 0 {
            CAL_SEL_Y.set(d.y);
            CAL_SEL_M.set(d.m);
            CAL_SEL_D.set(d.d);
            if !d.in_month {
                CAL_Y.set(d.y);
                CAL_M.set(d.m);
            }
        }
    } else if id == PAN_ID_CAL_NEW || (PAN_ID_CAL_EDIT..PAN_ID_CAL_EDIT + 3).contains(&id) {
        let day = (CAL_SEL_Y.get(), CAL_SEL_M.get() as u8, CAL_SEL_D.get() as u8);
        let event = (id != PAN_ID_CAL_NEW).then(|| super::cal_sync::events_for_day(day.0, day.1, day.2).into_iter().nth((id - PAN_ID_CAL_EDIT) as usize)).flatten();
        super::panel::panel_close();
        super::cal_sync::edit_event(day, event);
        return;
    } else if (PAN_ID_CAL_EV..PAN_ID_CAL_EV + 3).contains(&id) {
        let url = CAL_EV_URLS.borrow()[(id - PAN_ID_CAL_EV) as usize].clone();
        if !url.is_empty() {
            shell_open(&url);
        }
        return;
    } else {
        return;
    }
    let pan = PAN.get();
    if !pan.0.is_null() {
        w12_invalidate(pan, None, false);
    }
}
