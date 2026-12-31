//! Month, week, today, next event, and how far the year is.

use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};
use crate::widget_logic as wl;
use crate::drawing::{TF_GLYPH_LG, TF_GLYPH_SM, fill_rr, glyph, measure_text, rf, text, text_wrap};
use crate::prelude::*;
use crate::win::sf;
use super::face_clock::{month, wday, wday_letter};
use super::kit::{Al, BLUE, BOLD, Cx, GREEN, RED, REG, SEMI, THIN, VIOLET, col, disc, fade, hue, wf};
use super::state::WG;

/// The month on the calendar.
pub(super) struct MonthState {
    /// ---- Calendar widget interaction state ----
    pub(super) offset: Cell<i32>,
    /// The day of the month when the clock last moved on.
    pub(super) day: Cell<u16>,
    pub(super) prev: Cell<D2D_RECT_F>,
    pub(super) next: Cell<D2D_RECT_F>,
    pub(super) head: Cell<D2D_RECT_F>,
}

impl MonthState {
    pub(super) const fn new() -> Self {
        Self {
            offset: Cell::new(0),
            day: Cell::new(0),
            prev: Cell::new(D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        }),
            next: Cell::new(D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        }),
            head: Cell::new(D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        }),
        }
    }
}

/// The month that is shown: this one, or another after a click on the arrows.
pub(super) fn cal_month() -> (i32, i32) {
    let st = unsafe { GetLocalTime() };
    let t = st.wYear as i32 * 12 + (st.wMonth as i32 - 1) + WG.month.offset.get();
    (t.div_euclid(12), t.rem_euclid(12) + 1)
}

pub(super) fn days_in(y: i32, m: i32) -> i32 {
    match m {
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub(super) fn first_dow(y: i32, m: i32) -> i32 {
    let st = SYSTEMTIME {
        wYear: y as u16,
        wMonth: m as u16,
        wDay: 1,
        ..Default::default()
    };
    let mut ft = FILETIME::default();
    let mut back = SYSTEMTIME::default();
    if unsafe { SystemTimeToFileTime(&st, &mut ft) }.is_ok() {
        let _ = unsafe { FileTimeToSystemTime(&ft, &mut back) };
    }
    back.wDayOfWeek as i32
}

pub(super) fn cal_rows() -> i32 {
    let (y, m) = cal_month();
    (first_dow(y, m) + days_in(y, m) + 6) / 7
}

/// The month grid. Row height and header match `base_size_for_id`; arrows and title are clicked through `CAL_*`.
pub(super) fn x_month(c: &mut Cx) {
    let (y, m) = cal_month();
    let r = c.wd() - 16.0;
    month_arrows(c, r);
    c.t(&month(m as i32), 15.0, BOLD, Al::L, [18.0, 11.0, 160.0, 35.0], c.accent());
    let mw = measure_text(&month(m as i32), wf(15.0, BOLD, Al::L).as_ref()) / sf(1.0);
    c.t(&y.to_string(), 15.0, REG, Al::L, [18.0 + mw + 6.0, 11.0, r - 64.0, 35.0], c.pal.sub);
    WG.month.head.set(rf(sf(16.0), sf(8.0), c.w - sf(80.0), sf(38.0)));
    month_days(c, (y, m), 42.0, (c.accent(), col(0xFFFFFF)));
}

/// The arrows to the month before and after, at the upper right; `r` = the right edge (DIP).
pub(super) fn month_arrows(c: &Cx, r: f32) {
    for (cell, l, g) in [(&WG.month.prev, r - 54.0, 0xE76Bu16), (&WG.month.next, r - 24.0, 0xE76C)] {
        cell.set(rf(sf(l), sf(10.0), sf(l + 26.0), sf(36.0)));
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(l + 13.0), sf(23.0), sf(9.0), c.pal.sub, 1.0);
    }
}

/// The days of a month from `top` (DIP) down: a line of letters, then rows of 26. `mark` = the disc on today and the
/// colour on it.
pub(super) fn month_days(c: &Cx, (y, m): (i32, i32), top: f32, mark: (D2D1_COLOR_F, D2D1_COLOR_F)) {
    let cw = (c.wd() - 24.0) / 7.0;
    for i in 0..7 {
        let cx = 12.0 + cw * (i as f32 + 0.5);
        c.t(&wday_letter(i), 10.5, SEMI, Al::C, [cx - 16.0, top, cx + 16.0, top + 18.0], c.pal.sub);
    }
    let now = unsafe { GetLocalTime() };
    let first = first_dow(y, m);
    for d in 1..=days_in(y, m) {
        let cell = first + d - 1;
        let (row, dow) = (cell / 7, cell % 7);
        let (cx, cy) = (12.0 + cw * (dow as f32 + 0.5), top + 22.0 + row as f32 * 26.0 + 13.0);
        let today = (now.wYear as i32, now.wMonth as i32, now.wDay as i32) == (y, m, d);
        if today {
            disc(sf(cx), sf(cy), sf(12.0), mark.0);
        } else if crate::calendar_sync::has_events_on(y, m as u8, d as u8) {
            disc(sf(cx), sf(cy + 11.0), sf(1.7), c.tint(BLUE));
        }
        let ink = if today { mark.1 } else if dow == 0 || dow == 6 { c.pal.sub } else { c.pal.text };
        c.t(&d.to_string(), 12.0, if today { BOLD } else { REG }, Al::C, [cx - 16.0, cy - 11.0, cx + 16.0, cy + 11.0], ink);
    }
}

pub(super) fn x_agenda(c: &mut Cx) {
    let hh = c.h / sf(1.0);
    let small = c.wd() < 200.0;
    let r = c.wd() - 15.0;
    let rows = (((hh - 46.0) / 40.0).floor() as usize).max(1);
    let list = crate::calendar_sync::upcoming_list(rows);
    c.t("Upcoming", 14.0, BOLD, Al::L, [16.0, 11.0, r - 30.0, 31.0], c.accent());
    if !small {
        glyph(0xE72C, TF_GLYPH_SM.borrow().as_ref(), sf(r - 9.0), sf(21.0), sf(9.0), c.pal.sub, 1.0);
        c.hit(rf(sf(r - 24.0), sf(6.0), c.w, sf(36.0)), "cmd:calendar_sync");
    }
    if list.is_empty() {
        let msg = if small { "Nothing planned" } else { "No upcoming events today or tomorrow" };
        c.t(msg, 12.5, REG, Al::L, [16.0, 42.0, r, 62.0], c.pal.sub);
        let b = rf(sf(16.0), sf(74.0), sf(if small { r } else { 156.0 }), sf(104.0));
        fill_rr(b.left, b.top, b.right, b.bottom, sf(15.0), c.pal.chip, 1.0);
        text("Calendar settings", wf(12.0, SEMI, Al::C).as_ref(), b.left, b.top, b.right, b.bottom, c.pal.text, 1.0);
        c.hit(b, "cmd:cal_feeds");
        return;
    }
    for (i, (e, today)) in list.iter().enumerate() {
        let y = 40.0 + i as f32 * 40.0;
        fill_rr(sf(16.0), sf(y), sf(19.0), sf(y + 33.0), sf(1.5), hue(if *today { RED } else { BLUE }), 1.0);
        let join = e.meeting_url.is_some() && !small;
        let right = if join { r - 58.0 } else { r };
        c.t(crate::lang::keep(&e.title), 12.5, SEMI, Al::L, [26.0, y - 1.0, right, y + 17.0], c.pal.text);
        let when = if *today { e.time_label() } else { format!("Tomorrow, {}", e.time_label()) };
        c.t(&when, 11.0, REG, Al::L, [26.0, y + 16.0, right, y + 33.0], c.pal.sub);
        if let (true, Some(u)) = (join, &e.meeting_url) {
            let b = rf(sf(r - 52.0), sf(y + 4.0), sf(r), sf(y + 28.0));
            fill_rr(b.left, b.top, b.right, b.bottom, sf(12.0), hue(GREEN), 1.0);
            text("Join", wf(11.5, SEMI, Al::C).as_ref(), b.left, b.top, b.right, b.bottom, col(0xFFFFFF), 1.0);
            c.hit(b, format!("open:{u}"));
        }
    }
    c.bg = Some("wx:calendar".into());
}

/// Today's date and the first thing that is still ahead.
pub(super) fn x_today(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.wd() - 14.0;
    c.t(&wday(t.wDayOfWeek as i32, true).to_uppercase(), 11.5, BOLD, Al::L, [15.0, 12.0, r, 28.0], c.accent());
    c.t(&t.wDay.to_string(), 46.0, THIN, Al::L, [13.0, 24.0, r, 82.0], c.pal.text);
    let next = crate::calendar_sync::upcoming_list(1).into_iter().find(|(_, today)| *today).map(|(e, _)| e);
    match next {
        Some(e) => {
            fill_rr(sf(15.0), sf(93.0), sf(18.0), sf(131.0), sf(1.5), hue(RED), 1.0);
            c.t(crate::lang::keep(&e.title), 12.0, SEMI, Al::L, [24.0, 92.0, r, 110.0], c.pal.text);
            c.t(&e.time_label(), 11.0, REG, Al::L, [24.0, 109.0, r, 127.0], c.pal.sub);
        }
        None => c.t("No events today", 11.5, REG, Al::L, [15.0, 110.0, r, 128.0], c.pal.sub),
    }
    c.bg = Some("wx:calendar".into());
}

pub(super) fn x_week(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let today = wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    c.t(&month(t.wMonth as i32), 13.0, BOLD, Al::L, [16.0, 11.0, 200.0, 29.0], c.accent());
    let cw = (c.wd() - 24.0) / 7.0;
    for i in 0..7 {
        let (y, m, d) = civil_from_days(today + i);
        let cx = 12.0 + cw * (i as f32 + 0.5);
        let wd = (t.wDayOfWeek as i32 + i as i32).rem_euclid(7);
        let weekend = wd == 0 || wd == 6;
        c.t(&wday_letter(wd), 10.5, SEMI, Al::C, [cx - 18.0, 33.0, cx + 18.0, 47.0], c.pal.sub);
        if i == 0 {
            disc(sf(cx), sf(61.0), sf(13.0), c.accent());
        }
        let ink = if i == 0 { col(0xFFFFFF) } else if weekend { c.pal.sub } else { c.pal.text };
        c.t(&d.to_string(), 13.5, if i == 0 { BOLD } else { REG }, Al::C, [cx - 18.0, 50.0, cx + 18.0, 72.0], ink);
        if crate::calendar_sync::has_events_on(y, m as u8, d as u8) {
            disc(sf(cx), sf(79.0), sf(1.9), c.pal.sub);
        }
    }
    let list = crate::calendar_sync::upcoming_list(2);
    if list.is_empty() {
        c.t("Nothing planned for today or tomorrow", 11.5, REG, Al::L, [16.0, 100.0, c.wd() - 14.0, 120.0], c.pal.sub);
    }
    for (i, (e, is_today)) in list.iter().enumerate() {
        let y = 91.0 + i as f32 * 24.0;
        fill_rr(sf(16.0), sf(y + 2.0), sf(19.0), sf(y + 18.0), sf(1.5), hue(if *is_today { RED } else { BLUE }), 1.0);
        c.t(crate::lang::keep(&e.title), 12.0, SEMI, Al::L, [25.0, y, c.wd() - 108.0, y + 20.0], c.pal.text);
        let when = if *is_today { e.time_label() } else { format!("Tomorrow {}", e.time_label()) };
        c.t(&when, 11.0, REG, Al::R, [c.wd() - 106.0, y, c.wd() - 14.0, y + 20.0], c.pal.sub);
    }
    c.bg = Some("wx:calendar".into());
}

pub(super) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m, d)
}

pub(super) fn x_nextup(c: &mut Cx) {
    let r = c.wd() - 14.0;
    c.t("UP NEXT", 11.0, BOLD, Al::L, [15.0, 12.0, r, 28.0], c.accent());
    match crate::calendar_sync::next_imminent() {
        Some((e, min)) => {
            c.t(&wl::until_text(min), 19.0, SEMI, Al::L, [15.0, 32.0, r, 58.0], c.pal.text);
            text_wrap(crate::lang::keep(&e.title), wf(12.5, SEMI, Al::L).as_ref(), sf(15.0), sf(66.0), sf(r), sf(102.0), c.pal.text, 1.0);
            c.t(&e.time_label(), 11.0, REG, Al::L, [15.0, 112.0, r, 130.0], c.pal.sub);
            c.bg = Some(e.meeting_url.map_or("wx:calendar".into(), |u| format!("open:{u}")));
        }
        None => {
            glyph(0xE73E, TF_GLYPH_LG.borrow().as_ref(), sf(31.0), sf(58.0), sf(26.0), hue(VIOLET), 1.0);
            c.t("All clear", 17.0, SEMI, Al::L, [15.0, 82.0, r, 106.0], c.pal.text);
            c.t("Next 3 hours", 11.0, REG, Al::L, [15.0, 106.0, r, 124.0], c.pal.sub);
            c.bg = Some("wx:calendar".into());
        }
    }
}

/// One dot per day of the year.
pub(super) fn x_year(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let (day, all) = wl::year_progress(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    let r = c.wd() - 16.0;
    c.t(&t.wYear.to_string(), 14.0, BOLD, Al::L, [16.0, 11.0, 120.0, 31.0], c.pal.text);
    c.t(&format!("{}% · {} days left", (day * 100) / all, all - day), 11.5, REG, Al::R, [110.0, 11.0, r, 31.0], c.pal.sub);
    let cols = 37;
    let (gx, gy) = ((c.wd() - 32.0) / cols as f32, 10.0);
    for i in 0..all {
        let (x, y) = (16.0 + gx * ((i % cols) as f32 + 0.5), 42.0 + gy * ((i / cols) as f32 + 0.5));
        let (rr, k) = if i + 1 == day { (3.4, c.acc) } else if i + 1 < day { (2.5, fade(c.pal.text, 0.75)) } else { (2.5, fade(c.pal.text, 0.16)) };
        disc(sf(x), sf(y), sf(rr), k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        for z in [0i64, 11_016, 11_017, 20_810, 21_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(wl::days_from_civil(y, m, d), z);
        }
    }
}
