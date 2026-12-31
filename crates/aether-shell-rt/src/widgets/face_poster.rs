//! The time or the date as large as a poster, with the day, the weather and the week around it.

use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::widget_logic as wl;
use crate::drawing::{fill_rr, rf, stroke_rr};
use crate::prelude::*;
use crate::win::sf;
use super::face_calendar::civil_from_days;
use super::face_clock::{month, time_parts, wday};
use super::face_online::{Place, weather_line, weather_width};
use super::kit::{Al, BOLD, Cx, REG, SEMI, fade};

/// How a poster of the time is laid out (DIP). `x` is the left edge, or the middle when it is `centered`.
struct Poster {
    centered: bool,
    /// Left edge or middle, top and height of the digits.
    time: [f32; 3],
    /// "PM": height of the letters, at the top or at the foot of the digits, how far from them.
    half: (f32, bool, f32),
    half_weight: i32,
    date: Date,
    /// Left edge or middle, top and height of the letters of the date.
    day: [f32; 3],
    weather: (Place, f32, f32),
    /// Middle of the first day, top, height and width of a day, distance between them. None = without the week.
    week: Option<[f32; 5]>,
    /// Today with an outline only.
    outline: bool,
}

#[derive(Clone, Copy)]
enum Date {
    /// Thursday, 31 December
    Long,
    /// THU, 31 DEC
    Short,
    /// THU, 31 DEC 2026
    ShortYear,
    /// THURSDAY · 31 DECEMBER 2026, spaced out
    Wide,
}

const POSTERS: [Poster; 4] = [
    Poster {
        centered: false,
        time: [10.0, 14.0, 88.0],
        half: (19.0, false, 8.0),
        half_weight: SEMI,
        date: Date::Long,
        day: [7.0, 133.0, 18.5],
        weather: (Place::Left, 183.0, 16.0),
        week: Some([26.5, 223.0, 57.0, 44.0, 53.6]),
        outline: false,
    },
    Poster {
        centered: true,
        time: [206.0, 55.0, 85.0],
        half: (20.0, true, 5.0),
        half_weight: SEMI,
        date: Date::Short,
        day: [206.0, 165.0, 20.5],
        weather: (Place::Middle, 14.0, 19.0),
        week: Some([56.0, 211.0, 51.0, 43.0, 50.0]),
        outline: false,
    },
    Poster {
        centered: true,
        time: [264.0, 12.0, 125.0],
        half: (27.0, true, 8.0),
        half_weight: SEMI,
        date: Date::Wide,
        day: [10.0, 164.0, 13.0],
        weather: (Place::Right, 170.5, 18.5),
        week: None,
        outline: false,
    },
    Poster {
        centered: false,
        time: [9.0, 12.0, 66.0],
        half: (17.0, false, 11.0),
        half_weight: REG,
        date: Date::ShortYear,
        day: [6.0, 101.5, 12.8],
        weather: (Place::Left, 134.0, 14.5),
        week: Some([29.0, 167.0, 49.0, 47.0, 55.2]),
        outline: true,
    },
];

/// Width and height of the posters of the time.
pub(super) const POSTER_SIZES: [(f32, f32); 4] = [(380.0, 288.0), (412.0, 266.0), (528.0, 186.0), (394.0, 220.0)];

impl Date {
    fn text(self, t: &SYSTEMTIME) -> String {
        let (day, short) = (wday(t.wDayOfWeek as i32, false), month(t.wMonth as i32).chars().take(3).collect::<String>());
        match self {
            Self::Long => format!("{}, {} {}", wday(t.wDayOfWeek as i32, true), t.wDay, month(t.wMonth as i32)),
            Self::Short => format!("{day}, {} {short}", t.wDay).to_uppercase(),
            Self::ShortYear => format!("{day}, {} {short} {}", t.wDay, t.wYear).to_uppercase(),
            Self::Wide => {
                let s = format!("{} \u{00B7} {} {} {}", wday(t.wDayOfWeek as i32, true), t.wDay, month(t.wMonth as i32), t.wYear);
                spaced(&s.to_uppercase())
            }
        }
    }
}

/// With a hair space after every letter.
fn spaced(s: &str) -> String {
    s.chars().flat_map(|c| [c, '\u{200A}']).collect()
}

pub(super) fn x_clock_poster(c: &mut Cx, n: usize) {
    let p = &POSTERS[n.min(POSTERS.len() - 1)];
    let t = unsafe { GetLocalTime() };
    let (main, half) = time_parts();
    let [x, top, high] = p.time;
    let (small, at_top, gap) = p.half;
    let long = c.big_width(&main, high, BOLD);
    // In the wide one the two stand in the middle together, otherwise the digits alone.
    let after = if half.is_empty() || p.week.is_some() { 0.0 } else { gap + c.big_width(&half, small, p.half_weight) };
    let left = if p.centered { x - (long + after) / 2.0 } else { x };
    c.big(&main, high, BOLD, [left, top], c.pal.text);
    if !half.is_empty() {
        let y = if at_top { top } else { top + high - small };
        c.big(&half, small, p.half_weight, [left + long + gap, y], if p.outline { c.pal.sub } else { c.pal.text });
    }
    let (day, [dx, dy, dh]) = (p.date.text(&t), p.day);
    let weight = if matches!(p.date, Date::Wide) { REG } else { BOLD };
    let wide = c.big_width(&day, dh, weight);
    // In the wide one the line below reaches from edge to edge of the time, or further when it needs more.
    let below = if p.week.is_some() { 0.0 } else { wide + 28.0 + weather_width(c, p.weather.0, p.weather.2) };
    let reach = (long + after).max(below) / 2.0;
    let dx = match (p.centered, p.week.is_some()) {
        (true, true) => dx - wide / 2.0,
        (true, false) => x - reach,
        _ => dx,
    };
    c.big(&day, dh, weight, [dx, dy], if weight == REG { fade(c.pal.text, 0.80) } else { c.pal.text });
    let (place, y, size) = p.weather;
    let edge = match place {
        Place::Left | Place::Beside => dx,
        Place::Middle => c.wd() / 2.0,
        Place::Right => x + reach,
    };
    weather_line(c, place, edge, y, size);
    if let Some(week) = p.week {
        week_strip(c, &t, week, p.outline);
    }
    c.bg = Some("app:clock".into());
}

fn week_strip(c: &mut Cx, t: &SYSTEMTIME, [x, top, high, wide, step]: [f32; 5], outline: bool) {
    let today = wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    let back = super::face_big::into_week(t.wDayOfWeek as i32, crate::clock::first_weekday());
    for i in 0..7 {
        let cx = x + step * i as f32;
        let (_, _, d) = civil_from_days(today + (i - back) as i64);
        let (mut name, mut ink) = (c.pal.sub, c.pal.text);
        if i == back {
            let (mark, on) = c.mark();
            let r = [sf(cx - wide / 2.0), sf(top), sf(cx + wide / 2.0), sf(top + high)];
            if outline {
                fill_rr(r[0], r[1], r[2], r[3], sf(8.0), fade(mark, 0.18), 1.0);
                stroke_rr(r[0], r[1], r[2], r[3], sf(8.0), mark, 1.0, sf(1.3));
            } else {
                fill_rr(r[0], r[1], r[2], r[3], sf(9.0), mark, 1.0);
                (name, ink) = (on, on);
            }
        }
        c.mid(&wday(t.wDayOfWeek as i32 + i - back, false), 12.5, REG, Al::C, [cx - 30.0, cx + 30.0], top + high * 0.29, name);
        c.mid(&d.to_string(), 16.5, SEMI, Al::C, [cx - 30.0, cx + 30.0], top + high * 0.68, ink);
    }
    c.hit(rf(sf(x - step / 2.0), sf(top), sf(x + step * 6.5), sf(top + high)), "wx:calendar");
}

/// The day of the month in narrow digits, the month below it, the time and the weekday, and the weather beside them.
pub(super) fn x_day_poster(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    c.big(&t.wDay.to_string(), 164.0, BOLD, [8.0, 11.0], c.pal.text);
    c.big(&spaced(&month(t.wMonth as i32).to_uppercase()), 34.0, BOLD, [8.0, 204.0], c.pal.text);
    let (main, half) = time_parts();
    let line = format!("{main} {half}  |  {}", wday(t.wDayOfWeek as i32, true).to_uppercase());
    c.mid(&line.replace("   ", "  "), 15.0, REG, Al::L, [7.0, c.wd()], 260.0, fade(c.pal.text, 0.80));
    weather_line(c, Place::Beside, 240.0, 33.0, 22.0);
    c.bg = Some("wx:calendar".into());
}

pub(super) const DAY_POSTER: (f32, f32) = (440.0, 276.0);
