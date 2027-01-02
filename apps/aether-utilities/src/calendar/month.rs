//! The month: six weeks at most, with bars for what takes several days.

use aether_core::lang::tr;
use aether_ical::CalDate;
use aether_ui::{FontSpec, Rect, TextAlign};

use super::data::Shown;
use super::layout::bars;
use super::paint::{Hit, Painter, SMALL_MIDDLE, SMALL_SEMI_MIDDLE};
use super::when::{self, Form};
use super::App;

const HEAD: f32 = 28.0;
const LANE: f32 = 21.0;
/// Above the first line of a day, for its number.
const NUMBER: f32 = 29.0;

/// First day and number of weeks in the picture of a month.
pub fn weeks(month: i64, week_start: u8) -> (i64, i64) {
    let first = when::week_of(month, week_start);
    (first, (when::month_of(month, 1) - first + 6) / 7)
}

/// What is written on a bar or a line.
pub fn label(app: &App, t: &Shown) -> String {
    let title = app.title(t.of);
    if t.whole_days() { title } else { format!("{title} · {}", when::time(t.start)) }
}

pub fn draw(p: &mut Painter, app: &App, r: Rect) {
    let th = p.th;
    let (first, weeks) = weeks(app.day_month(), app.week_start);
    let next = when::month_of(app.day_month(), 1);
    let wide = r.w / 7.0;
    for i in 0..7 {
        p.text(&when::date(first + i, Form::Weekday), Rect::new(r.x + wide * i as f32, r.y, wide, HEAD), SMALL_MIDDLE, th.text_secondary);
    }
    let high = (r.h - HEAD) / weeks as f32;
    let lanes = ((high - NUMBER - 2.0) / LANE).floor().clamp(0.0, 40.0) as u8;
    for week in 0..weeks {
        let y = r.y + HEAD + high * week as f32;
        let begin = first + week * 7;
        for i in 0..7 {
            let day = begin + i;
            let cell = Rect::new(r.x + wide * i as f32, y, wide, high);
            let hot = p.hit(cell, Hit::Day(day));
            let inside = (app.day_month()..next).contains(&day);
            if day == app.today {
                p.dc.fill_rect(cell, if hot { th.accent_soft.with_alpha((th.accent_soft.a + 0.06).min(1.0)) } else { th.accent_soft });
            } else if hot {
                p.dc.fill_rect(cell, th.pill_hover);
            } else if aether_ical::weekday(day) > 4 {
                p.dc.fill_rect(cell, th.pill_bg.with_alpha(0.03));
            }
            if day == app.day {
                p.dc.stroke_rounded(Rect::new(cell.x + 1.5, cell.y + 1.5, cell.w - 3.0, cell.h - 3.0), 6.0, th.accent.with_alpha(0.80), 1.4);
            } else if hot {
                p.dc.stroke_rounded(Rect::new(cell.x + 1.5, cell.y + 1.5, cell.w - 3.0, cell.h - 3.0), 6.0, th.card_border, 1.0);
            }
            let number = CalDate::from_epoch_days(day).day.to_string();
            let spot = Rect::new(cell.right() - 32.0, y + 3.0, 26.0, 24.0);
            if day == app.today {
                p.dc.fill_circle(spot.center_x(), spot.center_y(), 12.0, if hot { th.accent_hover } else { th.accent });
                p.text(&number, spot, SMALL_SEMI_MIDDLE, th.accent_ink);
                let today_label = tr("Today");
                let tw = (p.dc.measure_text_width(&today_label, FontSpec::caption()) + 12.0).min(wide - 46.0);
                if tw >= 32.0 {
                    let badge = Rect::new(cell.x + 7.0, spot.y + 3.0, tw, 18.0);
                    p.dc.fill_rounded(badge, 9.0, th.accent.with_alpha(0.22));
                    p.dc.stroke_rounded(badge, 9.0, th.accent.with_alpha(0.50), 1.0);
                    p.text(&today_label, badge, FontSpec::caption().aligned(TextAlign::Center), th.accent);
                }
            } else {
                let num_ink = if inside || hot { th.text_primary } else { th.text_muted.with_alpha(0.55) };
                p.text(&number, spot, if day == app.day { SMALL_SEMI_MIDDLE } else { SMALL_MIDDLE }, num_ink);
            }
        }
        let (all, more) = bars(&app.times, begin, 7, lanes);
        for b in &all {
            let t = &app.times[b.of];
            let (left, right) = (if b.before { 0.0 } else { 4.0 }, if b.after { 0.0 } else { 4.0 });
            let x = r.x + wide * f32::from(b.from) + left;
            let bar = Rect::new(x, y + NUMBER + LANE * f32::from(b.lane), wide * f32::from(b.to - b.from + 1) - left - right, LANE - 3.0);
            event(p, app, bar, b.of, t.whole_days() || b.to > b.from);
        }
        for (i, n) in more.iter().enumerate().filter(|(_, n)| **n > 0) {
            let line = Rect::new(r.x + wide * i as f32 + 4.0, y + NUMBER + LANE * f32::from(lanes.saturating_sub(1)), wide - 8.0, LANE - 3.0);
            let hot = p.hit(line, Hit::More(begin + i as i64));
            p.dc.fill_rounded(line, 5.0, if hot { th.pill_hover } else { th.pill_bg });
            p.text(&tr(&format!("+{n} more")), line, SMALL_MIDDLE, th.text_secondary);
        }
        p.dc.draw_line(r.x, y, r.right(), y, th.sidebar_border, 1.0);
    }
    for i in 1..7 {
        let x = r.x + wide * i as f32;
        p.dc.draw_line(x, r.y + HEAD, x, r.bottom(), th.sidebar_border, 1.0);
    }
}

/// A bar or a line with the name of an event. `strong`: a full surface.
pub fn event(p: &mut Painter, app: &App, r: Rect, of: usize, strong: bool) {
    let Some(t) = app.times.get(of) else { return };
    let hot = p.hit(r, Hit::Event(of));
    let (surface, line) = p.colors(app.data.color(t.of), strong || hot);
    p.dc.fill_rounded(r, 5.0, surface);
    p.dc.stroke_rounded(r, 5.0, line.with_alpha(if hot { 0.72 } else { 0.34 }), 1.0);
    if !strong {
        p.dc.fill_rounded(Rect::new(r.x, r.y + 2.0, 3.0, r.h - 4.0), 1.5, line);
    }
    let mut x = r.x + 8.0;
    let mut ink = p.th.text_primary;
    if let Some(done) = app.data.task(t.of).map(|t| t.done) {
        let hot = p.hit(Rect::new(r.x, r.y, 20.0, r.h), Hit::Done(of));
        p.tick(r.x + 12.0, r.center_y(), 5.5, done, hot);
        x += 13.0;
        ink = if done { p.th.text_muted } else { ink };
    }
    let font = if strong { FontSpec { weight: 600, ..FontSpec::small() } } else { FontSpec::small() };
    p.text(&label(app, t), Rect::new(x, r.y, r.right() - 4.0 - x, r.h), font.aligned(TextAlign::Left), ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_weeks_as_the_month_touches() {
        let month = |y, m| CalDate::new(y, m, 1).to_epoch_days();
        // December 2026 begins on a Tuesday, February 2027 on a Monday with 28 days, August 2027 on a Sunday.
        assert_eq!(weeks(month(2026, 12), 0), (month(2026, 12) - 1, 5));
        assert_eq!(weeks(month(2027, 2), 0), (month(2027, 2), 4));
        assert_eq!(weeks(month(2027, 8), 0).1, 6);
        assert_eq!(weeks(month(2027, 8), 6).1, 5);
    }
}
