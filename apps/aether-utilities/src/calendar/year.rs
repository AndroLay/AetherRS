//! Twelve months at once. The fuller a day is, the stronger its color; the dots have the colors of its calendars.

use aether_core::lang::tr;
use aether_ical::CalDate;
use aether_ui::{FontSpec, Rect, TextAlign};

use super::paint::{Hit, Painter, SMALL_MIDDLE, SMALL_SEMI_MIDDLE};
use super::when::{self, Form};
use super::App;

const LEGEND: f32 = 28.0;
const NAME: f32 = 26.0;
const LETTERS: f32 = 15.0;
const SMALL: FontSpec = FontSpec::caption().aligned(TextAlign::Center);

/// How strong the color of a day with so many events is.
fn strength(n: u8) -> f32 {
    [0.0, 0.16, 0.30, 0.44, 0.58][usize::from(n.min(4))]
}

/// How many months stand beside each other.
fn across(wide: f32) -> usize {
    if wide >= 760.0 { 4 } else { 3 }
}

pub fn draw(p: &mut Painter, app: &App, r: Rect) {
    legend(p, r);
    let year = CalDate::from_epoch_days(app.small).year;
    let first = CalDate::new(year, 1, 1).to_epoch_days();
    let across = across(r.w);
    let (wide, high) = ((r.w - 12.0) / across as f32, (r.h - LEGEND - 6.0) / (12 / across) as f32);
    for m in 0..12u8 {
        let (column, row) = (usize::from(m) % across, usize::from(m) / across);
        let at = Rect::new(r.x + 6.0 + wide * column as f32, r.y + LEGEND + high * row as f32, wide, high);
        month(p, app, CalDate::new(year, m + 1, 1).to_epoch_days(), first, Rect::new(at.x + 8.0, at.y, at.w - 16.0, at.h - 6.0));
    }
}

fn legend(p: &Painter, r: Rect) {
    let ink = p.th.text_muted;
    let (less, more) = (tr("Less"), tr("More"));
    let font = FontSpec::small();
    let wide = p.dc.measure_text_width(&more, font) + 4.0;
    let mut x = r.right() - 18.0 - wide;
    p.text(&more, Rect::new(x, r.y + 5.0, wide, 20.0), font, ink);
    for n in (0..=4u8).rev() {
        x -= 16.0;
        let spot = Rect::new(x, r.y + 9.0, 12.0, 12.0);
        p.dc.fill_rounded(spot, 3.0, if n == 0 { p.th.pill_bg } else { p.th.accent.with_alpha(strength(n)) });
    }
    let wide = p.dc.measure_text_width(&less, font) + 8.0;
    p.text(&less, Rect::new(x - wide, r.y + 5.0, wide, 20.0), font, ink);
}

fn month(p: &mut Painter, app: &App, begin: i64, year: i64, r: Rect) {
    let th = p.th;
    let name = Rect::new(r.x, r.y, r.w, NAME - 4.0);
    let number = CalDate::from_epoch_days(begin).month;
    let hot = p.hit(name, Hit::OpenMonth(number));
    let ink = if hot || begin == app.day_month() { th.accent } else { th.text_primary };
    p.text(&when::date(begin, Form::LongMonth), Rect::new(name.x + 4.0, name.y, name.w, name.h), FontSpec::body_semi(), ink);
    let week = when::week_of(begin, app.week_start);
    let (wide, high) = (r.w / 7.0, (r.h - NAME - LETTERS) / 6.0);
    for i in 0..7 {
        let letters: String = when::date(week + i, Form::Weekday).chars().take(2).collect();
        p.text(&letters, Rect::new(r.x + wide * i as f32, r.y + NAME, wide, LETTERS), SMALL, th.text_muted);
    }
    for day in begin..when::month_of(begin, 1) {
        let at = day - week;
        let cell = Rect::new(r.x + wide * (at % 7) as f32, r.y + NAME + LETTERS + high * (at / 7) as f32, wide, high);
        let hot = p.hit(cell, Hit::YearDay(day));
        let spot = Rect::new(cell.x + 1.0, cell.y + 1.0, cell.w - 2.0, cell.h - 2.0);
        let fill = app.year.get((day - year) as usize).copied().unwrap_or_default();
        if fill.n > 0 {
            p.dc.fill_rounded(spot, 5.0, th.accent.with_alpha(strength(fill.n)));
        } else if hot {
            p.dc.fill_rounded(spot, 5.0, th.pill_hover);
        }
        if day == app.day || hot {
            p.dc.stroke_rounded(spot, 5.0, if day == app.day { th.accent } else { th.glass_border }, if day == app.day { 1.4 } else { 1.0 });
        }
        // Dots only where they don't touch the number.
        let dots = if high >= 25.0 { fill.colors().len() } else { 0 };
        let text = Rect::new(cell.x, cell.y, cell.w, if dots > 0 { cell.h - 7.0 } else { cell.h });
        let (ink, font) = if day == app.today {
            p.dc.fill_circle(text.center_x(), text.center_y(), (text.h * 0.5).min(10.0), if hot { th.accent_hover } else { th.accent });
            (th.accent_ink, if high >= 20.0 { SMALL_SEMI_MIDDLE } else { SMALL })
        } else {
            (th.text_primary, if high >= 20.0 { SMALL_MIDDLE } else { SMALL })
        };
        p.text(&CalDate::from_epoch_days(day).day.to_string(), text, font, ink);
        for (i, color) in fill.colors().iter().take(dots).enumerate() {
            let x = cell.center_x() + 6.0 * (i as f32 - (dots - 1) as f32 * 0.5);
            p.dc.fill_circle(x, cell.bottom() - 6.0, 2.0, p.colors(*color, true).1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuller_days_are_stronger() {
        assert!((0..4).all(|n| strength(n) < strength(n + 1)));
        assert_eq!(strength(200), strength(4));
        assert_eq!((across(620.0), across(1000.0)), (3, 4));
    }
}
