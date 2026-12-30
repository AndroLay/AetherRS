//! The Calendar page.

use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::drawing::{TF_BS, TF_GLYPH_LG, TF_S, TF_XS, bt_card, fill_rr, glyph, rgba, text, wf_text_c};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::win::sf;
use super::ids::{NI_CAL_EV, NI_CAL_NEXT, NI_CAL_PREV, NI_CAL_TODAY};
use super::parts::{nt_card, nt_fit, nt_hover};
use super::state::NOTCH;

/// The Calendar page.
pub(super) struct CalendarState {
    pub(super) urls: RefCell<[String; 4]>,
    /// Month offset from current month (`0` = current month).
    pub(super) offset: Cell<i32>,
}

impl CalendarState {
    pub(super) const fn new() -> Self {
        Self {
            urls: RefCell::new([
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ]),
            offset: Cell::new(0),
        }
    }
}

pub(super) fn nt_cal_tab(l: f32, t: f32, r: f32, b: f32) {
    use crate::cal_logic::{w12_month_grid, W12Day};
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let st = unsafe { GetLocalTime() };
    let today_y = st.wYear as i32;
    let today_m = st.wMonth as i32;
    let today_d = st.wDay as i32;

    let off = NOTCH.calendar.offset.get();
    let total_m = today_y * 12 + (today_m - 1) + off;
    let view_y = total_m.div_euclid(12);
    let view_m = total_m.rem_euclid(12) + 1;

    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    const WDAYS_FULL: [&str; 7] = [
        "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
    ];
    const WDAYS_SH: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

    let split_x = l + (r - l) * 0.52;
    fill_rr(split_x, t + pad, split_x + sf(1.0), b - pad, 0.0, p.line, 0.85);

    // ---- LEFT COLUMN: Native Monthly Calendar Grid ----
    let cl0 = l + pad;
    let cl1 = split_x - pad;
    let hdr_b = t + sf(32.0);
    let mon_lbl = format!("{} {}", MONTHS[(view_m - 1).clamp(0, 11) as usize], view_y);
    text(&mon_lbl, TF_BS.borrow().as_ref(), cl0, t + sf(9.0), cl1 - sf(92.0), hdr_b, p.text, 1.0);

    // Compact month controls: < | Today | >
    let nav_h = sf(22.0);
    let nav_t = t + sf(10.0);
    let nav_b = nav_t + nav_h;
    let nx_r = cl1;
    let nx_l = nx_r - sf(22.0);
    let td_r = nx_l - sf(4.0);
    let td_l = td_r - sf(42.0);
    let pv_r = td_l - sf(4.0);
    let pv_l = pv_r - sf(22.0);
    for (x0, x1, lbl, id) in [
        (pv_l, pv_r, "\u{2039}", NI_CAL_PREV),
        (td_l, td_r, "Today", NI_CAL_TODAY),
        (nx_l, nx_r, "\u{203A}", NI_CAL_NEXT),
    ] {
        bt_card(x0, nav_t, x1, nav_b, sf(7.0), &p.chip, &p.line, 0.9);
        nt_hover(x0, nav_t, x1, nav_b, sf(7.0), id);
        wf_text_c(lbl, TF_XS.borrow().as_ref(), (x0 + x1) * 0.5, nav_t, nav_b, &p.text);
    }

    // Weekday header row
    let gw = cl1 - cl0;
    let col_w = gw / 7.0;
    let wd_t = hdr_b + sf(4.0);
    let wd_b = wd_t + sf(16.0);
    for (ci, wd) in WDAYS_SH.iter().enumerate() {
        let cx = cl0 + (ci as f32 + 0.5) * col_w;
        wf_text_c(wd, TF_XS.borrow().as_ref(), cx, wd_t, wd_b, &p.sub);
    }

    // 6-row Gregorian month grid (`first_dow = 6` -> Sunday first)
    let mut cells = [W12Day::default(); 42];
    w12_month_grid(view_y, view_m, 6, &mut cells);
    let grid_t = wd_b + sf(2.0);
    let grid_b = b - sf(8.0);
    let rows_needed = if cells[35].in_month { 6 } else { 5 };
    let row_h = ((grid_b - grid_t) / rows_needed as f32).max(sf(16.0));
    let white = rgba(255, 255, 255, 1.0);
    for row in 0..rows_needed {
        for col in 0..7 {
            let cell = cells[row * 7 + col];
            let cx = cl0 + (col as f32 + 0.5) * col_w;
            let ry0 = grid_t + row as f32 * row_h;
            let ry1 = ry0 + row_h;
            let cy = (ry0 + ry1) * 0.5;
            let is_today = cell.in_month && cell.y == today_y && cell.m == today_m && cell.d == today_d;
            if is_today {
                let rad = (row_h * 0.44).min(col_w * 0.42).max(sf(8.0));
                fill_rr(cx - rad, cy - rad, cx + rad, cy + rad, rad, p.accent, 1.0);
            }
            let d_txt = format!("{}", cell.d);
            let fg = if is_today {
                white
            } else if cell.in_month {
                p.text
            } else {
                p.sub
            };
            let op = if is_today || cell.in_month { 1.0 } else { 0.42 };
            let c_fg = D2D1_COLOR_F { a: fg.a * op, ..fg };
            wf_text_c(&d_txt, TF_XS.borrow().as_ref(), cx, ry0, ry1, &c_fg);
        }
    }

    // ---- RIGHT COLUMN: Today summary + Upcoming local / .ics agenda ----
    let rl0 = split_x + pad;
    let rl1 = r - pad;
    let today_str = format!(
        "{}, {} {}",
        WDAYS_FULL[(st.wDayOfWeek as usize).min(6)],
        MONTHS[(today_m - 1).clamp(0, 11) as usize],
        today_d
    );
    text(&today_str, TF_BS.borrow().as_ref(), rl0, t + sf(9.0), rl1, hdr_b, p.text, 1.0);

    {
        let mut urls = NOTCH.calendar.urls.borrow_mut();
        for u in urls.iter_mut() {
            u.clear();
        }
    }

    let list = crate::calendar_sync::upcoming_list(4);
    let ag_top = hdr_b + sf(8.0);
    if list.is_empty() {
        let cy = (ag_top + b - pad) * 0.5;
        let cx = (rl0 + rl1) * 0.5;
        glyph(0xE787, TF_GLYPH_LG.borrow().as_ref(), cx, cy - sf(12.0), sf(13.0), p.sub, 0.8);
        wf_text_c("No upcoming events", TF_S.borrow().as_ref(), cx, cy + sf(6.0), cy + sf(24.0), &p.sub);
        return;
    }

    let ev_h = ((b - pad - ag_top) / 4.0).clamp(sf(24.0), sf(34.0));
    let mut urls = NOTCH.calendar.urls.borrow_mut();
    for (i, (ev, is_today)) in list.iter().enumerate() {
        let ry = ag_top + i as f32 * ev_h;
        let has_join = ev.meeting_url.is_some();
        if let Some(u) = &ev.meeting_url {
            urls[i] = u.clone();
            nt_hover(rl0 - sf(4.0), ry, rl1 + sf(4.0), ry + ev_h - sf(2.0), sf(8.0), NI_CAL_EV + i as i32);
        }
        fill_rr(rl0, ry + sf(4.0), rl0 + sf(3.0), ry + ev_h - sf(6.0), sf(1.5), if *is_today { p.accent } else { p.sub }, 1.0);
        let when = format!("{} \u{00B7} {}", if *is_today { "Today" } else { "Tomorrow" }, ev.time_label());
        let title_r = if has_join { rl1 - sf(48.0) } else { rl1 };
        let fitted = nt_fit(&ev.title, TF_XS.borrow().as_ref(), (title_r - rl0 - sf(10.0)).max(sf(40.0)));
        text(&fitted, TF_XS.borrow().as_ref(), rl0 + sf(9.0), ry, title_r, ry + ev_h * 0.55, p.text, 1.0);
        text(&when, TF_XS.borrow().as_ref(), rl0 + sf(9.0), ry + ev_h * 0.45, title_r, ry + ev_h - sf(2.0), p.sub, 0.85);
        if has_join {
            fill_rr(rl1 - sf(44.0), ry + sf(4.0), rl1, ry + ev_h - sf(6.0), sf(7.0), p.accent, 1.0);
            wf_text_c("Join", TF_XS.borrow().as_ref(), rl1 - sf(22.0), ry + sf(4.0), ry + ev_h - sf(6.0), &white);
        }
    }
}
