//! Weather, moon, news, shares, results and a quote.

use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::widget_logic as wl;
use crate::drawing::{fill_rr, rf, rgba, text_wrap};
use crate::prelude::*;
use crate::win::sf;
use super::face_clock::{clock_text, local_time, unix_now, wday};
use super::feeds::{Feed, Game, Quote, Weather, extra, feed_want};
use super::state::WG;
use super::kit::{Al, BOLD, Cx, GREEN, RED, REG, SEMI, THIN, col, disc, fade, hairline, hue, path, spark, wf};
use super::online::{online_source, weather_auto, weather_city};

/// Weather picture centred on (cx, cy); `r` is about half its size (pixels).
pub(super) fn sky_icon(cx: f32, cy: f32, r: f32, s: wl::Sky, day: bool) {
    let sun = |x: f32, y: f32, r: f32| {
        if day {
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                path(&[(x + r * 1.38 * a.cos(), y + r * 1.38 * a.sin()), (x + r * 1.72 * a.cos(), y + r * 1.72 * a.sin())], (r * 0.2).max(1.0), col(0xFFD60A), false);
            }
            disc(x, y, r, col(0xFFD60A));
        } else {
            moon_shape(x, y, r * 1.25, 0.16, col(0xF5E6B3), None);
        }
    };
    let cloud = |x: f32, y: f32, r: f32, c: D2D1_COLOR_F| {
        disc(x - r * 0.62, y + r * 0.10, r * 0.46, c);
        disc(x - r * 0.05, y - r * 0.22, r * 0.62, c);
        disc(x + r * 0.62, y + r * 0.06, r * 0.50, c);
        fill_rr(x - r * 1.06, y + r * 0.02, x + r * 1.10, y + r * 0.56, r * 0.27, c, 1.0);
    };
    let white = col(0xFFFFFF);
    let grey = col(0xD5DEEA);
    match s {
        wl::Sky::Clear => sun(cx, cy, r * 0.56),
        wl::Sky::PartlyCloudy => {
            sun(cx + r * 0.35, cy - r * 0.32, r * 0.42);
            cloud(cx - r * 0.10, cy + r * 0.22, r * 0.82, white);
        }
        wl::Sky::Cloudy => {
            cloud(cx + r * 0.25, cy - r * 0.18, r * 0.70, grey);
            cloud(cx - r * 0.08, cy + r * 0.16, r * 0.88, white);
        }
        wl::Sky::Fog => {
            for i in 0..4 {
                let y = cy - r * 0.5 + i as f32 * r * 0.34;
                let k = if i % 2 == 0 { 0.8 } else { 0.55 };
                path(&[(cx - r * k, y), (cx + r * k, y)], (r * 0.14).max(1.0), white, false);
            }
        }
        wl::Sky::Rain | wl::Sky::Storm | wl::Sky::Snow => {
            cloud(cx, cy - r * 0.22, r * 0.86, white);
            for i in 0..3 {
                let x = cx + (i as f32 - 1.0) * r * 0.46;
                if s == wl::Sky::Snow {
                    disc(x, cy + r * if i == 1 { 0.82 } else { 0.62 }, r * 0.11, white);
                } else if s == wl::Sky::Rain || i != 1 {
                    path(&[(x + r * 0.10, cy + r * 0.50), (x - r * 0.08, cy + r * 0.86)], (r * 0.14).max(1.0), col(0x9AD8FF), false);
                }
            }
            if s == wl::Sky::Storm {
                let b = [(0.10, 0.36), (-0.18, 0.74), (0.04, 0.74), (-0.10, 1.10), (0.26, 0.62), (0.04, 0.62), (0.22, 0.36)];
                path(&b.map(|(x, y)| (cx + x * r, cy + y * r)), 0.0, col(0xFFD60A), true);
            }
        }
    }
}

/// Sky and temperature in the upper right corner of a widget about something else; `r` = its right edge (DIP).
/// The weather now, for a widget that is no weather widget. `Err(true)` = no city was chosen yet.
fn weather_now(c: &Cx) -> Result<(f64, i64, bool, String), bool> {
    if c.preview {
        return Ok((18.0, 0, false, "Munich".into()));
    }
    let set = weather_city();
    if set.is_none() && !weather_auto() {
        return Err(true);
    }
    feed_want(Feed::Weather);
    let e = extra();
    let now = e.weather.as_ref().filter(|w| set.as_ref().is_some_and(|s| s.name == w.city));
    now.map(|w| (w.temp, w.code, w.day, w.city.clone())).ok_or(false)
}

/// Where the line of the weather stands from its `x`. `Beside` = two lines, right of a larger picture.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    Left,
    Middle,
    Right,
    Beside,
}

/// Picture, temperature, sky and city in one line with its middle at `y`, in letters of `size` (DIP).
/// How wide [`weather_line`] is, without the place for a city that is still to be chosen.
pub(super) fn weather_width(c: &Cx, place: Place, size: f32) -> f32 {
    weather_now(c).map_or(0.0, |(temp, code, _, city)| size * 1.95 + c.width(crate::lang::keep(&weather_text(place, temp, code, &city)), size, REG))
}

/// Beside a long date there is only room for the city, above the time only for the sky.
fn weather_text(place: Place, temp: f64, code: i64, city: &str) -> String {
    let sky = crate::lang::tr(wl::sky_text(code));
    match place {
        Place::Left if WG.letters.get() == 0 => format!("{temp:.0}°C {sky} \u{2022} {city}"),
        Place::Right => format!("{temp:.0}°C \u{2022} {city}"),
        _ => format!("{temp:.0}°C \u{2022} {sky}"),
    }
}

pub(super) fn weather_line(c: &mut Cx, place: Place, x: f32, y: f32, size: f32) {
    let ink = fade(c.pal.text, 0.80);
    let (temp, code, day, city) = match weather_now(c) {
        Ok(now) => now,
        Err(false) => return,
        Err(true) => {
            let long = c.width("Choose your city", 13.0, REG);
            let l = match place {
                Place::Left | Place::Beside => x,
                Place::Middle => x - long / 2.0,
                Place::Right => x - long,
            };
            c.mid("Choose your city", 13.0, REG, Al::L, [l, l + long + 8.0], y, ink);
            return c.hit(rf(sf(l), sf(y - 14.0), sf(l + long), sf(y + 14.0)), "wx:weather_city");
        }
    };
    if place == Place::Beside {
        let sky = crate::lang::tr(wl::sky_text(code));
        sign(c, x + 15.0, y, 16.0, code, day);
        // Only the date is narrow.
        let was = WG.letters.replace(0);
        c.big(&format!("{temp:.0}°C"), 16.0, SEMI, [x + 45.0, y - 16.0], c.pal.text);
        let line = format!("{sky} \u{2022} {city}");
        c.mid(crate::lang::keep(&line), 13.0, REG, Al::L, [x + 45.0, c.wd()], y + 13.0, ink);
        WG.letters.set(was);
        return c.hit(rf(sf(x), sf(y - 20.0), c.w, sf(y + 24.0)), "wx:weather_open");
    }
    let line = weather_text(place, temp, code, &city);
    let (pic, gap) = (size * 1.35, size * 0.6);
    let long = pic + gap + c.width(crate::lang::keep(&line), size, REG);
    let l = match place {
        Place::Middle => x - long / 2.0,
        Place::Right => x - long,
        _ => x,
    };
    sign(c, l + pic / 2.0, y, pic / 2.0, code, day);
    c.mid(crate::lang::keep(&line), size, REG, Al::L, [l + pic + gap, l + long + 12.0], y, ink);
    c.hit(rf(sf(l), sf(y - size), sf(l + long), sf(y + size)), "wx:weather_open");
}

/// The sky, with something behind white clouds where the text has to be dark.
fn picture(c: &Cx, x: f32, y: f32, r: f32, code: i64, day: bool) {
    if c.pal.text.g < 0.5 {
        disc(sf(x), sf(y), sf(r * 1.15), col(0x73B7F5));
    }
    sky_icon(sf(x), sf(y), sf(r), wl::sky(code), day);
}

/// As [`picture`], in the colour of the text beside it: a clear night is a moon of the same size as the letters.
fn sign(c: &Cx, x: f32, y: f32, r: f32, code: i64, day: bool) {
    if day || code > 1 {
        return picture(c, x, y, r, code, day);
    }
    // The part of a disc that a smaller one, up and to the right of it, leaves free.
    let (big, cut, off) = (r * 0.92, r * 0.80, r * 0.42);
    let far = off * std::f32::consts::SQRT_2;
    let half = |a: f32, b: f32| ((a * a + far * far - b * b) / (2.0 * a * far)).clamp(-1.0, 1.0).acos();
    let (outer, inner) = (half(big, cut), half(cut, big));
    let at = std::f32::consts::FRAC_PI_4;
    let point = |r: f32, a: f32, shift: f32| (sf(x + shift + r * a.cos()), sf(y - shift - r * a.sin()));
    const N: usize = 24;
    let whole = std::f32::consts::TAU - 2.0 * outer;
    let mut p = [(0.0, 0.0); 2 * N + 2];
    for i in 0..=N {
        let k = i as f32 / N as f32;
        p[i] = point(big, at + outer + whole * k, 0.0);
        p[N + 1 + i] = point(cut, at + std::f32::consts::PI + inner * (1.0 - 2.0 * k), off);
    }
    path(&p, 0.0, fade(c.pal.text, 0.90), true);
}

pub(super) fn weather_corner(c: &mut Cx, r: f32) {
    let (temp, code, day) = match weather_now(c) {
        Ok((temp, code, day, _)) => (temp, code, day),
        Err(false) => return,
        Err(true) => {
            c.t("Choose your city", 11.0, REG, Al::R, [150.0, 10.0, r, 28.0], c.pal.sub);
            return c.hit(rf(c.w * 0.5, 0.0, c.w, sf(34.0)), "wx:weather_city");
        }
    };
    c.t(&format!("{temp:.0}°"), 14.0, SEMI, Al::R, [150.0, 9.0, r, 28.0], c.pal.text);
    picture(c, r - 48.0, 18.0, 11.0, code, day);
    c.hit(rf(sf(r - 66.0), 0.0, c.w, sf(34.0)), "wx:weather_open");
}

pub(super) fn x_weather(c: &mut Cx) {
    let set = weather_city();
    let auto = weather_auto();
    let w = if c.preview {
        let days = [(1, 2, 24.0, 32.0), (2, 61, 24.0, 30.0), (3, 0, 25.0, 33.0), (4, 3, 24.0, 31.0), (5, 95, 23.0, 29.0)];
        Some(Weather { city: set.as_ref().map_or("Your city", |x| &x.name).into(), temp: 29.0, code: 2, day: true, days: days.to_vec() })
    } else {
        if set.is_some() || auto {
            feed_want(Feed::Weather);
        }
        extra().weather.clone().filter(|w| set.as_ref().is_some_and(|s| s.name == w.city))
    };
    let night = w.as_ref().is_some_and(|w| !w.day);
    let dull = w.as_ref().is_some_and(|w| !matches!(wl::sky(w.code), wl::Sky::Clear | wl::Sky::PartlyCloudy));
    let (a, b) = match (night, dull) {
        (true, _) => (0x101B3B, 0x35406E),
        (_, true) => (0x5B7189, 0x8FA3B5),
        _ => (0x2F80E4, 0x73B7F5),
    };
    c.flood(col(a), col(b));
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    let r = c.wd() - 16.0;
    let Some(w) = w else {
        let failed = extra().weather_failed;
        sky_icon(sf(44.0), sf(46.0), sf(24.0), wl::Sky::PartlyCloudy, true);
        let (head, sub) = match set {
            None if auto => ("Your city".to_string(), "Looking for where you are…"),
            None => ("Choose your city".to_string(), "Click to open Widgets in Settings"),
            Some(s) if failed => (s.name.to_string(), "No connection. Trying again soon."),
            Some(s) => (s.name.to_string(), "Getting the forecast…"),
        };
        c.t(&head, 16.0, SEMI, Al::L, [16.0, 84.0, r, 106.0], ink);
        c.t(sub, 11.5, REG, Al::L, [16.0, 106.0, r, 124.0], fade(ink, 0.85));
        c.bg = Some("wx:weather_city".into());
        return;
    };
    if c.wd() < 200.0 {
        // Small: city, temperature, sky.
        c.t(&w.city, 13.0, SEMI, Al::L, [15.0, 11.0, 138.0, 29.0], ink);
        c.t(&format!("{:.0}°", w.temp), 38.0, THIN, Al::L, [14.0, 28.0, 138.0, 76.0], ink);
        sky_icon(sf(30.0), sf(94.0), sf(13.0), wl::sky(w.code), w.day);
        c.t(wl::sky_text(w.code), 11.5, SEMI, Al::L, [15.0, 109.0, 138.0, 125.0], ink);
        if let Some(d) = w.days.first() {
            c.t(&format!("H:{:.0}° L:{:.0}°", d.3, d.2), 11.0, REG, Al::L, [15.0, 124.0, 84.0, 140.0], fade(ink, 0.85));
        }
        c.t("Open-Meteo", 8.0, REG, Al::R, [80.0, 128.0, 140.0, 140.0], fade(ink, 0.6));
        c.bg = Some("wx:weather_open".into());
        return;
    }
    c.t(&w.city, 14.0, SEMI, Al::L, [16.0, 10.0, 190.0, 30.0], ink);
    c.t(&format!("{:.0}°", w.temp), 36.0, THIN, Al::L, [15.0, 26.0, 130.0, 72.0], ink);
    sky_icon(sf(r - 18.0), sf(30.0), sf(19.0), wl::sky(w.code), w.day);
    c.t(wl::sky_text(w.code), 11.5, SEMI, Al::R, [130.0, 48.0, r, 64.0], ink);
    if let Some(d) = w.days.first() {
        c.t(&format!("H:{:.0}°  L:{:.0}°", d.3, d.2), 11.0, REG, Al::R, [130.0, 63.0, r, 78.0], fade(ink, 0.85));
    }
    let n = w.days.len().min(5);
    let cw = (c.wd() - 20.0) / n.max(1) as f32;
    for (i, (wd, code, _, hi)) in w.days.iter().take(5).enumerate() {
        let cx = 10.0 + cw * (i as f32 + 0.5);
        c.t(&if i == 0 { "Today".into() } else { wday(*wd, false) }, 10.5, SEMI, Al::C, [cx - 28.0, 82.0, cx + 28.0, 96.0], fade(ink, 0.85));
        sky_icon(sf(cx), sf(109.0), sf(11.0), wl::sky(*code), true);
        c.t(&format!("{hi:.0}°"), 11.5, SEMI, Al::C, [cx - 28.0, 121.0, cx + 28.0, 137.0], ink);
    }
    if c.h > sf(250.0) {
        // Large: the same days as rows with their whole range.
        hairline(sf(16.0), sf(146.0), sf(r), fade(ink, 0.25));
        let lo = w.days.iter().map(|d| d.2).fold(f64::MAX, f64::min);
        let hi = w.days.iter().map(|d| d.3).fold(f64::MIN, f64::max).max(lo + 1.0);
        for (i, (wd, code, a, b)) in w.days.iter().take(5).enumerate() {
            let y = 152.0 + i as f32 * 30.0;
            c.t(&if i == 0 { "Today".into() } else { wday(*wd, true) }, 12.5, SEMI, Al::L, [16.0, y, 104.0, y + 28.0], ink);
            sky_icon(sf(118.0), sf(y + 14.0), sf(10.0), wl::sky(*code), true);
            c.t(&format!("{a:.0}°"), 12.0, REG, Al::R, [130.0, y, 166.0, y + 28.0], fade(ink, 0.8));
            let (x0, x1) = (174.0, r - 40.0);
            let at = |v: f64| x0 + (x1 - x0) * ((v - lo) / (hi - lo)) as f32;
            fill_rr(sf(x0), sf(y + 12.0), sf(x1), sf(y + 16.0), sf(2.0), fade(ink, 0.22), 1.0);
            fill_rr(sf(at(*a)), sf(y + 12.0), sf(at(*b).max(at(*a) + 4.0)), sf(y + 16.0), sf(2.0), col(0xFFD60A), 1.0);
            c.t(&format!("{b:.0}°"), 12.0, SEMI, Al::R, [r - 36.0, y, r, y + 28.0], ink);
        }
    }
    // Credit for the free forecast data, as its licence asks.
    let foot = c.h / sf(1.0) - 13.0;
    c.t("Open-Meteo", 8.0, REG, Al::R, [r - 80.0, foot, r + 8.0, foot + 11.0], fade(ink, 0.6));
    c.bg = Some("wx:weather_open".into());
}

/// The lit part of a moon at `phase` (0 = new, 0.5 = full), over an optional dark disc.
fn moon_shape(cx: f32, cy: f32, r: f32, phase: f32, lit: D2D1_COLOR_F, dark: Option<D2D1_COLOR_F>) {
    if let Some(d) = dark {
        disc(cx, cy, r, d);
    }
    // The bright limb is a half circle on one side; the terminator is half an ellipse.
    let waxing = phase < 0.5;
    let k = (phase * std::f32::consts::TAU).cos();
    let side = if waxing { 1.0 } else { -1.0 };
    let n = 36;
    let mut pts = Vec::with_capacity(2 * n + 2);
    for i in 0..=n {
        let a = std::f32::consts::PI * i as f32 / n as f32;
        pts.push((cx + side * r * a.sin(), cy - r * a.cos()));
    }
    for i in (0..=n).rev() {
        let a = std::f32::consts::PI * i as f32 / n as f32;
        pts.push((cx + side * k * r * a.sin(), cy - r * a.cos()));
    }
    path(&pts, 0.0, lit, true);
}

pub(super) fn x_moon(c: &mut Cx) {
    c.flood(col(0x0B1026), col(0x232A52));
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    let phase = wl::moon_phase(unix_now());
    for (x, y, s) in [(22.0, 26.0, 1.1), (124.0, 20.0, 0.9), (132.0, 74.0, 1.2), (18.0, 78.0, 0.8), (112.0, 48.0, 0.7)] {
        disc(sf(x), sf(y), sf(s), fade(ink, 0.7));
    }
    moon_shape(c.w / 2.0, sf(54.0), sf(33.0), phase as f32, col(0xF3EBD3), Some(rgba(255, 255, 255, 0.10)));
    let mid = c.wd() / 2.0;
    c.t(wl::moon_name(phase), 12.5, SEMI, Al::C, [mid - 70.0, 97.0, mid + 70.0, 114.0], ink);
    let full = wl::days_to_full(phase);
    let sub = format!("{:.0}% lit · {}", wl::moon_lit(phase) * 100.0, if full == 0 { "full today".into() } else { format!("full in {full}d") });
    c.t(&sub, 10.5, REG, Al::C, [mid - 72.0, 115.0, mid + 72.0, 131.0], fade(ink, 0.75));
}

pub(super) fn x_quote(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let days = wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    c.flood(col(0x3A3D98), col(0x8E54C9));
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    c.t("THOUGHT OF THE DAY", 10.5, BOLD, Al::L, [18.0, 14.0, 260.0, 30.0], fade(ink, 0.75));
    text_wrap(wl::thought(days), wf(18.0, SEMI, Al::L).as_ref(), sf(18.0), sf(42.0), c.w - sf(18.0), c.h - sf(12.0), ink, 1.0);
}

/// Header of an online widget, and its message while there is nothing to list. True = the caller draws the list.
fn online_head(c: &mut Cx, title: &str, credit: &str, chosen: bool, failed: bool, n: usize, none: &str) -> bool {
    let r = c.wd() - 16.0;
    c.t(title, 12.0, SEMI, Al::L, [16.0, 10.0, if credit.is_empty() { r } else { r - 84.0 }, 27.0], c.pal.text);
    if n > 0 {
        c.t(credit, 9.0, REG, Al::R, [r - 110.0, 12.0, r, 26.0], c.pal.sub);
        return true;
    }
    let (head, sub) = match (chosen, failed) {
        (false, _) => ("Choose what to show", "Click to open Widgets in Settings"),
        (_, true) => ("No connection", "Trying again soon"),
        _ => (none, ""),
    };
    let y = c.h / sf(1.0) / 2.0 - 12.0;
    c.t(head, 14.0, SEMI, Al::L, [16.0, y, r, y + 20.0], c.pal.text);
    c.t(sub, 11.0, REG, Al::L, [16.0, y + 20.0, r, y + 36.0], c.pal.sub);
    c.bg = Some(if chosen { "wx:online".into() } else { "wx:weather_city".into() });
    false
}

pub(super) fn x_news(c: &mut Cx) {
    let id = online_source(Feed::News);
    let src = wl::NEWS.iter().find(|n| n.0 == id);
    let now = unix_now();
    let (list, failed) = if c.preview {
        let s = |t: &str, m: i64| wl::Story { title: t.into(), link: String::new(), at: now - m * 60 };
        (vec![s("City opens its new riverside park to the public", 8), s("Researchers map a coral reef in record detail", 42), s("Night train returns after eleven years", 130)], false)
    } else {
        if src.is_some() {
            feed_want(Feed::News);
        }
        let e = extra();
        (if e.news.of == id { e.news.list.clone() } else { Vec::new() }, e.news.failed)
    };
    let title = src.map_or("News", |s| s.1);
    if !online_head(c, title, "Click to read", src.is_some() || c.preview, failed, list.len(), "Getting the news\u{2026}") {
        return;
    }
    let r = c.wd() - 16.0;
    let rows = (((c.h / sf(1.0)) - 34.0) / 37.0).floor().max(1.0) as usize;
    for (i, s) in list.iter().take(rows).enumerate() {
        let y = 32.0 + i as f32 * 37.0;
        fill_rr(sf(16.0), sf(y + 3.0), sf(18.5), sf(y + 30.0), sf(1.2), hue(RED), 1.0);
        text_wrap(&s.title, wf(11.5, SEMI, Al::L).as_ref(), sf(26.0), sf(y), sf(r - 42.0), sf(y + 33.0), c.pal.text, 1.0);
        if s.at > 0 {
            c.t(&wl::age_text(now - s.at), 10.0, REG, Al::R, [r - 40.0, y + 1.0, r, y + 15.0], c.pal.sub);
        }
        c.hit(rf(sf(10.0), sf(y - 1.0), sf(r + 6.0), sf(y + 34.0)), format!("wx:web:{}", s.link));
    }
}

pub(super) fn x_stocks(c: &mut Cx) {
    let set = online_source(Feed::Stocks);
    let chosen = !wl::stock_list(&set).is_empty();
    let (list, failed) = if c.preview {
        let q = |n: &str, price: f64, pct: f64, l: [f32; 6]| Quote { sym: n.into(), name: n.into(), price, pct, line: l.to_vec() };
        (vec![q("Market index", 7412.35, 0.84, [1.0, 1.4, 1.2, 2.0, 2.4, 3.0]), q("Example Bank", 5975.0, -0.42, [3.0, 2.6, 2.8, 2.0, 1.6, 1.2]), q("Telecom", 3120.0, 1.3, [1.0, 1.1, 1.8, 1.6, 2.2, 2.9])], false)
    } else {
        if chosen {
            feed_want(Feed::Stocks);
        }
        let e = extra();
        (if e.stocks.of == set { e.stocks.list.clone() } else { Vec::new() }, e.stocks.failed)
    };
    let title = wl::MARKETS.iter().find(|m| m.0 == set).map_or("Markets", |m| m.1);
    let small = c.wd() < 200.0;
    if !online_head(c, title, if small { "" } else { "Yahoo Finance" }, chosen || c.preview, failed, list.len(), "Getting prices\u{2026}") {
        return;
    }
    let r = c.wd() - 16.0;
    let step = if small || c.h < sf(200.0) { 38.0 } else { 46.0 };
    let rows = (((c.h / sf(1.0)) - 32.0) / step).floor().max(1.0) as usize;
    for (i, q) in list.iter().take(rows).enumerate() {
        let y = 31.0 + i as f32 * step;
        let up = q.pct >= 0.0;
        let tint = hue(match (up, c.pal.text.g > 0.5) {
            (true, true) => GREEN,
            (true, false) => 0x1E8E3E,
            (false, _) => 0xE5484D,
        });
        let sign = if up { "+" } else { "\u{2212}" };
        let change = format!("{sign}{:.2}%", q.pct.abs());
        c.t(&q.name, 12.0, SEMI, Al::L, [16.0, y, if small { r - 48.0 } else { r - 156.0 }, y + 17.0], c.pal.text);
        if small {
            c.t(&wl::price_text(q.price), 10.5, REG, Al::L, [16.0, y + 15.0, r, y + 30.0], c.pal.sub);
            c.t(&change, 10.5, SEMI, Al::R, [r - 56.0, y + 1.0, r, y + 16.0], tint);
            continue;
        }
        if q.name != q.sym {
            c.t(&q.sym, 10.0, REG, Al::L, [16.0, y + 15.0, r - 156.0, y + 30.0], c.pal.sub);
        }
        spark([sf(r - 148.0), sf(y + 5.0), sf(r - 82.0), sf(y + 27.0)], &q.line, tint);
        c.t(&wl::price_text(q.price), 12.0, SEMI, Al::R, [r - 78.0, y, r, y + 17.0], c.pal.text);
        c.t(&change, 10.5, SEMI, Al::R, [r - 78.0, y + 15.0, r, y + 30.0], tint);
        c.hit(rf(sf(10.0), sf(y - 2.0), sf(r + 6.0), sf(y + 32.0)), format!("wx:web:https://finance.yahoo.com/quote/{}", wl::symbol_url(&q.sym)));
    }
}

pub(super) fn x_sports(c: &mut Cx) {
    let id = online_source(Feed::Sports);
    let league = wl::LEAGUES.iter().find(|l| l.0 == id);
    let now = unix_now();
    let (list, failed) = if c.preview {
        let g = |a: &str, x: &str, b: &str, y: &str, state, note: &str| Game { side: [(a.into(), x.into()), (b.into(), y.into())], at: now + 7200, state, note: note.into() };
        (vec![g("Harbour", "2", "United", "1", 1, "63'"), g("Rovers", "", "City", "", 0, ""), g("Athletic", "0", "Lions", "3", 2, "FT")], false)
    } else {
        if league.is_some() {
            feed_want(Feed::Sports);
        }
        let e = extra();
        (if e.sports.of == id { e.sports.list.clone() } else { Vec::new() }, e.sports.failed)
    };
    let loaded = extra().sports.of == id;
    if !online_head(c, league.map_or("Sports", |l| l.1), "ESPN", league.is_some() || c.preview, failed, list.len(), if loaded { "No games right now" } else { "Getting scores\u{2026}" }) {
        return;
    }
    let r = c.wd() - 16.0;
    let rows = (((c.h / sf(1.0)) - 32.0) / 38.0).floor().max(1.0) as usize;
    for (i, g) in list.iter().take(rows).enumerate() {
        let y = 31.0 + i as f32 * 38.0;
        fill_rr(sf(12.0), sf(y), c.w - sf(12.0), sf(y + 34.0), sf(9.0), fade(c.pal.text, 0.06), 1.0);
        let mid = c.wd() / 2.0;
        c.t(&g.side[0].0, 12.0, SEMI, Al::R, [20.0, y + 8.0, mid - 38.0, y + 26.0], c.pal.text);
        c.t(&g.side[1].0, 12.0, SEMI, Al::L, [mid + 38.0, y + 8.0, r - 4.0, y + 26.0], c.pal.text);
        let (top, sub, tint) = match g.state {
            0 => {
                let (h, m, day) = local_time(g.at);
                (clock_text(h, m), day, c.pal.sub)
            }
            1 => (format!("{} \u{2013} {}", g.side[0].1, g.side[1].1), g.note.clone(), hue(RED)),
            _ => (format!("{} \u{2013} {}", g.side[0].1, g.side[1].1), g.note.clone(), c.pal.sub),
        };
        c.t(&top, if g.state == 0 { 12.0 } else { 14.0 }, BOLD, Al::C, [mid - 38.0, y + 2.0, mid + 38.0, y + 20.0], c.pal.text);
        c.t(&sub, 9.5, SEMI, Al::C, [mid - 38.0, y + 18.0, mid + 38.0, y + 32.0], tint);
    }
    c.bg = Some("wx:online".into());
}
