//! Designs with one large thing in them: the time with the week under it, the day with the month under it.

use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::widget_logic as wl;
use crate::drawing::{fill_rr, measure_number, rf};
use crate::prelude::*;
use crate::win::sf;
use super::face_calendar::{cal_month, civil_from_days, month_arrows, month_days};
use super::face_clock::{month, time_parts, wday, wday_letter};
use super::face_online::weather_corner;
use super::kit::{Al, BOLD, Cx, REG, SEMI, col, wf};
use super::state::WG;

/// A mark that stands out, and the colour of what is written on it: the chosen accent, otherwise the colour of the text
/// itself. So it can be told apart on any wallpaper.
fn badge(c: &Cx) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
    let back = c.custom_acc.unwrap_or(c.pal.text);
    let bright = 0.2126 * back.r + 0.7152 * back.g + 0.0722 * back.b > 0.55;
    (back, if bright { col(0x14181F) } else { col(0xFFFFFF) })
}

/// "THU, 23 APR"
fn short_day(t: &SYSTEMTIME) -> String {
    let m: String = month(t.wMonth as i32).chars().take(3).collect();
    format!("{}, {} {m}", wday(t.wDayOfWeek as i32, false), t.wDay).to_uppercase()
}

/// Days since the week of `dow` (0 = Sunday) began, in a week that begins with `first` (0 = Monday, as Windows counts).
pub(super) fn into_week(dow: i32, first: i32) -> i32 {
    (dow + 6 - first).rem_euclid(7)
}

pub(super) fn x_clock_big(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.wd() - 14.0;
    c.t(&short_day(&t), 13.0, SEMI, Al::L, [14.0, 9.0, 210.0, 28.0], c.pal.sub);
    if c.style.weather {
        weather_corner(c, r);
    }
    let (main, tail) = time_parts();
    c.t(&main, 64.0, BOLD, Al::L, [11.0, 24.0, r, 100.0], c.pal.text);
    if !tail.is_empty() {
        let x = 11.0 + measure_number(&main, wf(64.0 * c.fscale, BOLD, Al::L).as_ref()) / sf(1.0) + 7.0;
        c.t(&tail, 17.0, SEMI, Al::L, [x, 66.0, r + 10.0, 90.0], c.pal.sub);
    }
    let today = wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    let back = into_week(t.wDayOfWeek as i32, crate::clock::first_weekday());
    let cw = (c.wd() - 16.0) / 7.0;
    for i in 0..7 {
        let cx = 8.0 + cw * (i as f32 + 0.5);
        let (_, _, d) = civil_from_days(today + (i - back) as i64);
        let on = i == back;
        let (text, sub) = if on {
            let (mark, ink) = badge(c);
            fill_rr(sf(cx - 17.0), sf(105.0), sf(cx + 17.0), sf(149.0), sf(11.0), mark, 1.0);
            (ink, ink)
        } else {
            (c.pal.text, c.pal.sub)
        };
        c.t(&wday_letter(t.wDayOfWeek as i32 + i - back), 10.5, SEMI, Al::C, [cx - 20.0, 108.0, cx + 20.0, 123.0], sub);
        c.t(&d.to_string(), 14.0, if on { BOLD } else { REG }, Al::C, [cx - 20.0, 123.0, cx + 20.0, 145.0], text);
    }
    c.hit(rf(0.0, sf(103.0), c.w, c.h), "wx:calendar");
    c.bg = Some("app:clock".into());
}

/// Today: the day as large as it goes, the month, and what comes next.
pub(super) fn x_today_big(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.wd() - 8.0;
    c.t(&wday(t.wDayOfWeek as i32, true).to_uppercase(), 11.5, SEMI, Al::L, [14.0, 9.0, r, 26.0], c.pal.sub);
    c.t(&t.wDay.to_string(), 88.0, BOLD, Al::L, [9.0, 14.0, r + 8.0, 112.0], c.pal.text);
    c.t(&month(t.wMonth as i32).to_uppercase(), 15.0, SEMI, Al::L, [14.0, 106.0, r, 126.0], c.pal.text);
    if let Some((e, _)) = crate::calendar_sync::upcoming_list(1).into_iter().find(|(_, today)| *today) {
        let line = format!("{}  {}", e.time_label(), e.title);
        c.t(crate::lang::keep(&line), 11.0, REG, Al::L, [14.0, 126.0, r, 143.0], c.pal.sub);
    }
    c.bg = Some("wx:calendar".into());
}

/// The month with today's day large above it. In another month its name takes that place.
pub(super) fn x_month_big(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let (y, m) = cal_month();
    let r = c.wd() - 16.0;
    month_arrows(c, r);
    WG.month.head.set(rf(sf(12.0), sf(6.0), c.w - sf(80.0), sf(82.0)));
    if (y, m) == (t.wYear as i32, t.wMonth as i32) {
        let day = t.wDay.to_string();
        c.t(&day, 66.0, BOLD, Al::L, [11.0, 4.0, 130.0, 82.0], c.pal.text);
        let x = 11.0 + measure_number(&day, wf(66.0 * c.fscale, BOLD, Al::L).as_ref()) / sf(1.0) + 11.0;
        c.t(&month(m).to_uppercase(), 16.0, SEMI, Al::L, [x, 26.0, r, 47.0], c.pal.text);
        c.t(&format!("{}, {y}", wday(t.wDayOfWeek as i32, true)), 12.0, REG, Al::L, [x, 46.0, r, 64.0], c.pal.sub);
    } else {
        c.t(&month(m), 30.0, BOLD, Al::L, [15.0, 14.0, r - 60.0, 54.0], c.pal.text);
        c.t(&y.to_string(), 13.0, REG, Al::L, [16.0, 54.0, r, 73.0], c.pal.sub);
    }
    month_days(c, (y, m), 86.0, badge(c));
}

#[cfg(test)]
mod tests {
    use super::into_week;

    #[test]
    fn the_week_begins_where_windows_says() {
        // Sunday, Monday, Saturday in a week from Monday.
        assert_eq!([0, 1, 6].map(|d| into_week(d, 0)), [6, 0, 5]);
        // The same in a week from Sunday (6).
        assert_eq!([0, 1, 6].map(|d| into_week(d, 6)), [0, 1, 6]);
    }
}
