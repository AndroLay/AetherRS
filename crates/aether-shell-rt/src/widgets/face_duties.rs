//! What is to be done: the month with its events, the tasks, both in one card, and the focus timer with the music.

use windows::Win32::System::SystemInformation::GetLocalTime;
use aether_shell_core::agenda::Task;
use crate::drawing::{TF_GLYPH_SM, fill_rr, glyph, rf, stroke_rr};
use crate::prelude::*;
use crate::win::sf;
use super::face_calendar::{cal_month, days_in, first_dow};
use super::face_clock::{clock_text, month, wday};
use super::face_player::{Player, x_player};
use super::kit::{Al, BLUE, BOLD, Cx, REG, INDIGO, SEMI, TEAL, arc, col, disc, fade, hairline, hue};
use super::state::WG;
use super::texts::cached_tasks;

/// How a month is laid out (DIP); all heights count from the top of the card.
struct Month {
    /// A small heading above.
    label: bool,
    /// Name of the month between the arrows, otherwise at the left.
    centered: bool,
    head: f32,
    letters: f32,
    first: f32,
    /// From one week to the next when there are five.
    step: f32,
    /// Middle of the first column.
    side: f32,
    line: f32,
    /// First event and the distance to the second.
    events: [f32; 2],
    /// A mark before each event.
    marks: bool,
    /// Today as a ring.
    ring: bool,
}

const MONTHS: [Month; 3] = [
    Month { label: false, centered: true, head: 26.5, letters: 55.6, first: 85.5, step: 32.8, side: 27.5, line: 241.0, events: [259.0, 15.8], marks: false, ring: false },
    Month { label: true, centered: true, head: 51.0, letters: 83.0, first: 114.6, step: 36.0, side: 32.7, line: 288.0, events: [309.5, 22.0], marks: true, ring: false },
    Month { label: false, centered: false, head: 26.5, letters: 61.6, first: 91.0, step: 39.9, side: 33.0, line: 287.5, events: [307.0, 19.6], marks: false, ring: true },
];

pub(super) const MONTH_SIZES: [(f32, f32); 3] = [(273.0, 297.0), (301.0, 354.0), (291.0, 352.0)];

/// Something in the calendar, in words.
struct Event {
    time: String,
    title: String,
    today: bool,
    act: Option<String>,
}

fn events(c: &Cx, n: usize) -> Vec<Event> {
    if c.preview {
        return [(11, 30, "Release Coordination"), (14, 0, "Architecture Review"), (16, 30, "Final Sign-off")]
            .into_iter()
            .take(n)
            .map(|(h, m, t)| Event { time: clock_text(h, m), title: t.into(), today: true, act: None })
            .collect();
    }
    let list = crate::calendar_sync::upcoming_list(n);
    let time = |e: &aether_ical::CalEvent| if e.all_day { e.time_label() } else { clock_text(i32::from(e.start_min) / 60, i32::from(e.start_min) % 60) };
    list.into_iter().map(|(e, today)| Event { time: time(&e), title: e.title, today, act: e.meeting_url.map(|u| format!("open:{u}")) }).collect()
}

/// The days of this month that have events, by number; one look at the calendar for all of them.
fn busy_days(c: &Cx, (y, m): (i32, i32)) -> [u8; 32] {
    let mut out = [0u8; 32];
    for d in 1..=days_in(y, m) {
        out[d as usize] = if c.preview { [0, 1, 0, 2, 1, 0, 0, 1][(d % 8) as usize] } else { crate::calendar_sync::events_on(y, m as u8, d as u8).min(3) as u8 };
    }
    out
}

pub(super) fn x_month_events(c: &mut Cx, n: usize) {
    let p = &MONTHS[n.min(MONTHS.len() - 1)];
    let (y, m) = cal_month();
    let (w, r) = (c.wd(), c.wd() - 16.0);
    if p.label {
        c.mid(&crate::lang::tr("Calendar").to_uppercase(), 12.0, REG, Al::L, [15.0, r], 22.0, c.pal.sub);
    }
    let name = month(m);
    let spaced = WG.letters.get() == 2 || !p.label;
    let head = if spaced { format!("{} {y}", name.to_uppercase()) } else { format!("{name} {y}") };
    let (al, l, size) = if p.centered { (Al::C, 40.0, 15.0) } else { (Al::L, 18.0, 14.0) };
    c.mid(&head, size, SEMI, al, [l, w - 40.0], p.head, c.pal.text);
    let (before, after) = if p.centered { (p.side - 3.0, w - p.side + 3.0) } else { (w - 52.0, w - 26.0) };
    for (cell, x, g) in [(&WG.month.prev, before, 0xE76Bu16), (&WG.month.next, after, 0xE76C)] {
        cell.set(rf(sf(x - 14.0), sf(p.head - 14.0), sf(x + 14.0), sf(p.head + 14.0)));
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(x), sf(p.head), sf(9.0), fade(c.pal.text, 0.75), 1.0);
    }
    WG.month.head.set(rf(sf(before + 16.0).min(sf(18.0)), sf(p.head - 14.0), sf(before.max(w * 0.5)), sf(p.head + 14.0)));

    let begin = crate::clock::first_weekday(); // 0 = Monday
    let wide = (w - 2.0 * p.side) / 6.0;
    let x = |i: i32| p.side + wide * i as f32;
    for i in 0..7 {
        let day: String = wday(i + 1 + begin, false).chars().take(2).collect();
        c.mid(&day, 12.0, REG, Al::C, [x(i) - 18.0, x(i) + 18.0], p.letters, c.pal.sub);
    }
    let lead = (first_dow(y, m) + 6 - begin).rem_euclid(7);
    let days = days_in(y, m);
    let rows = (lead + days + 6) / 7;
    let step = if rows > 5 { p.step * 4.0 / (rows - 1) as f32 } else { p.step };
    let last = days_in(if m == 1 { y - 1 } else { y }, if m == 1 { 12 } else { m - 1 });
    let now = unsafe { GetLocalTime() };
    let busy = busy_days(c, (y, m));
    let (mark, on) = c.mark();
    for cell in 0..rows * 7 {
        let d = cell - lead + 1;
        let (cx, cy) = (x(cell % 7), p.first + step * (cell / 7) as f32);
        let (shown, here) = if d < 1 { (d + last, false) } else if d > days { (d - days, false) } else { (d, true) };
        let today = here && (now.wYear as i32, now.wMonth as i32, now.wDay as i32) == (y, m, d);
        let mut ink = if here { c.pal.text } else { fade(c.pal.text, 0.35) };
        if today && p.ring {
            disc(sf(cx), sf(cy), sf(14.0), fade(mark, 0.18));
            arc(sf(cx), sf(cy), sf(14.0), 0.0, 360.0, sf(1.3), mark);
        } else if today {
            disc(sf(cx), sf(cy), sf((step * 0.43).min(15.5)), mark);
            ink = on;
        } else if here && busy[d as usize] > 0 {
            dots(c, cx, cy + step * 0.37, busy[d as usize], p, mark);
        }
        c.mid(&shown.to_string(), if p.label { 14.5 } else { 13.5 }, if today { SEMI } else { REG }, Al::C, [cx - 18.0, cx + 18.0], cy, ink);
    }

    // A card that was made lower has no room for the events.
    if c.h < sf(p.line + 20.0) {
        return;
    }
    hairline(sf(16.0), sf(p.line), sf(r), fade(c.pal.text, 0.16));
    let list = events(c, 2);
    if list.is_empty() {
        c.mid("Nothing planned for today or tomorrow", 12.0, REG, Al::L, [16.0, r], p.events[0], c.pal.sub);
    }
    for (i, e) in list.iter().enumerate() {
        let y = p.events[0] + p.events[1] * i as f32;
        let time = if e.today { e.time.clone() } else { format!("{} {}", crate::lang::tr("Tomorrow"), e.time) };
        let line = format!("\u{2014} {}", e.title);
        let (at, size) = if p.marks { (25.0, 13.0) } else { (16.0, 12.0) };
        if p.marks {
            fill_rr(sf(15.0), sf(y - 8.0), sf(17.5), sf(y + 8.0), sf(1.2), mark, 1.0);
        }
        let (weight, ink) = if p.marks { (SEMI, c.pal.text) } else { (REG, c.pal.sub) };
        c.mid(crate::lang::keep(&time), size, weight, Al::L, [at, r], y, ink);
        let from = at + c.width(crate::lang::keep(&time), size, weight) + size * if WG.letters.get() == 2 { 0.58 } else { 0.27 };
        c.mid(crate::lang::keep(&line), size, REG, Al::L, [from, r], y, if p.marks { fade(c.pal.text, 0.85) } else { c.pal.sub });
    }
}

/// One dot for a day with events; where today is a ring, up to three in different colours.
fn dots(c: &Cx, cx: f32, y: f32, n: u8, p: &Month, mark: D2D1_COLOR_F) {
    if !p.ring {
        return disc(sf(cx), sf(y), sf(2.0), if p.marks { mark } else { fade(c.pal.text, 0.55) });
    }
    let tints = [mark, hue(0xFF7A66), hue(0x5B78E6)];
    for i in 0..n {
        disc(sf(cx + 7.0 * (f32::from(i) - f32::from(n - 1) / 2.0)), sf(y - 1.0), sf(2.2), tints[usize::from(i) % 3]);
    }
}

/// How a task is ticked off.
#[derive(Clone, Copy, PartialEq)]
enum Tick {
    Round,
    /// In the colour of the text.
    Square,
    /// In the accent.
    Accent,
}

fn tasks_shown(c: &Cx) -> Vec<Task> {
    let list = cached_tasks();
    if !c.preview || !list.is_empty() {
        return list;
    }
    [("Review 0.8.0-dev binary sizes", true, 0), ("Refine widget tokens", false, 45), ("Verify multi-monitor DPI scaling", false, 0), ("Test Safe Mode watchdog trigger", false, 0), ("Update the release notes", false, 0)]
        .into_iter()
        .map(|(t, done, minutes)| Task { title: t.to_string(), done, minutes, ..Default::default() })
        .collect()
}

/// As many tasks as there is room for, the first with its middle at `top`.
fn task_rows(c: &mut Cx, list: &[Task], top: f32, step: f32, tick: Tick) {
    let (r, foot) = (c.wd() - 14.0, c.h / sf(1.0) - 8.0);
    if list.is_empty() {
        return c.mid("Nothing here yet. Click to add a task.", 12.5, REG, Al::L, [18.0, r], top, c.pal.sub);
    }
    // Letters of one width need more room.
    let size = if WG.letters.get() == 2 { 12.0 } else { 13.0 };
    let room = ((foot - top - 6.0) / step + 1.0).floor().max(1.0) as usize;
    for (i, t) in list.iter().take(room).enumerate() {
        let y = top + step * i as f32;
        let (x, n) = (26.0, 7.3);
        let edge = [sf(x - n), sf(y - n), sf(x + n), sf(y + n)];
        let rad = if tick == Tick::Round { sf(n) } else { sf(3.5) };
        if t.done {
            let (fill, on) = if tick == Tick::Accent { c.mark() } else { (fade(c.pal.text, 0.75), if c.pal.text.g > 0.5 { col(0x23262F) } else { col(0xFFFFFF) }) };
            fill_rr(edge[0], edge[1], edge[2], edge[3], rad, fill, 1.0);
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), sf(x), sf(y), sf(8.0), on, 1.0);
        } else {
            stroke_rr(edge[0], edge[1], edge[2], edge[3], rad, fade(c.pal.text, 0.60), 1.0, sf(1.1));
        }
        c.mid(crate::lang::keep(&t.title), size, REG, Al::L, [42.0, r], y, if t.done { fade(c.pal.text, 0.75) } else { c.pal.text });
        let more = [(t.minutes > 0).then(|| format!("{}m", t.minutes)), t.tags.first().map(|t| format!("#{t}"))];
        let more: Vec<String> = more.into_iter().flatten().collect();
        let from = 42.0 + c.width(crate::lang::keep(&t.title), size, REG) + 4.0;
        if !more.is_empty() && from + 40.0 < r {
            c.mid(crate::lang::keep(&format!("({})", more.join(" \u{2022} "))), size, REG, Al::L, [from, r], y, c.pal.sub);
        }
        c.hit(rf(sf(10.0), sf(y - step / 2.0), sf(r), sf(y + step / 2.0)), format!("wx:todo:{}", t.id));
    }
}

/// The tasks with their name above. `count` = how many are done, and square boxes.
pub(super) fn x_tasks(c: &mut Cx, count: bool) {
    let list = tasks_shown(c);
    c.title(if count { "Today's Tasks" } else { "To Do" }, 25.5);
    if count && !list.is_empty() {
        let done = list.iter().filter(|t| t.done).count();
        c.mid(&format!("({done}/{})", list.len()), 12.5, REG, Al::R, [c.wd() - 90.0, c.wd() - 18.0], 25.5, c.pal.sub);
    }
    let (top, step, tick) = if count { (54.5, 27.8, Tick::Square) } else { (52.0, 27.0, Tick::Round) };
    task_rows(c, &list, top, step, tick);
    c.bg = Some("wx:todo_edit".into());
}

pub(super) const TASKS: (f32, f32) = (273.0, 157.0);
pub(super) const TASKS_COUNTED: (f32, f32) = (314.0, 191.0);

/// What is planned, and below it what is to be done.
pub(super) fn x_agenda_tasks(c: &mut Cx) {
    c.title("Today's Schedule & Tasks", 28.0);
    let r = c.wd() - 18.0;
    let list = events(c, 3);
    let tints = [hue(BLUE), hue(INDIGO), hue(TEAL)];
    if list.is_empty() {
        c.mid("Nothing planned for today or tomorrow", 13.0, REG, Al::L, [18.5, r], 66.0, c.pal.sub);
    }
    for (i, e) in list.iter().enumerate() {
        let y = 66.0 + 32.3 * i as f32;
        c.mid(crate::lang::keep(&e.time), 13.0, REG, Al::L, [18.5, 88.0], y, c.pal.sub);
        fill_rr(sf(91.0), sf(y - 10.0), sf(94.5), sf(y + 10.0), sf(1.7), tints[i % 3], 1.0);
        let title = if e.today { e.title.clone() } else { format!("{}: {}", crate::lang::tr("Tomorrow"), e.title) };
        c.mid(crate::lang::keep(&title), 13.5, REG, Al::L, [104.0, r], y, c.pal.text);
        if let Some(act) = &e.act {
            c.hit(rf(0.0, sf(y - 15.0), c.w, sf(y + 15.0)), act.clone());
        }
    }
    c.hit(rf(0.0, 0.0, c.w, sf(157.0)), "wx:calendar");
    hairline(sf(18.5), sf(158.0), sf(r), fade(c.pal.text, 0.16));
    c.mid("Tasks", 13.5, SEMI, Al::L, [18.5, r], 180.6, c.pal.text);
    let list = tasks_shown(c);
    task_rows(c, &list, 209.6, 28.5, Tick::Accent);
    c.bg = Some("wx:todo_edit".into());
}

pub(super) const AGENDA_TASKS: (f32, f32) = (349.0, 293.0);

/// The focus timer and the music.
pub(super) fn x_focus_player(c: &mut Cx) {
    c.title("Focus Timer & Media", 26.8);
    let r = c.wd() - 18.0;
    c.within([18.0, 47.5, r, 94.5], |c| {
        c.inlay();
        let (st, left, total) = crate::hooks::focus_view();
        let (left, total) = if c.preview || total == 0 { (1500, 1500) } else { (left, total) };
        let y = c.h / sf(1.0) / 2.0;
        let part = if st == 0 { 0.62 } else { left as f32 / total as f32 };
        arc(sf(23.6), sf(y), sf(11.5), 0.0, 360.0, sf(2.6), fade(c.pal.text, 0.20));
        arc(sf(23.6), sf(y), sf(11.5), 0.0, 360.0 * part, sf(2.6), if st == 1 { c.accent() } else { fade(c.pal.text, 0.72) });
        c.mid(&format!("{:02}:{:02}", left / 60, left % 60), 22.0, BOLD, Al::L, [46.0, 130.0], y, c.pal.text);
        let state = if st == 2 { "Paused" } else { crate::hooks::focus_phase().label() };
        c.mid(state, 13.0, REG, Al::R, [130.0, c.wd() - 11.0], y, fade(c.pal.text, 0.80));
        c.bg = Some("wx:pm".into());
    });
    c.within([18.0, 104.5, r, 151.5], |c| {
        c.inlay();
        x_player(c, Player::Time);
    });
}

pub(super) const FOCUS_PLAYER: (f32, f32) = (314.0, 169.0);
