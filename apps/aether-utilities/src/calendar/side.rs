//! The panel on the left: a small month, the whole year in dots, and the calendars.

use aether_core::lang::tr;
use aether_ical::CalDate;
use aether_ui::{ButtonKind, Color, FontSpec, IconId, Rect};

use super::data::Fill;
use super::paint::{Hit, Painter, SMALL_MIDDLE, SMALL_SEMI_MIDDLE};
use super::when::{self, Form};
use super::App;

pub const WIDE: f32 = 236.0;
const ROW: f32 = 28.0;

/// A small month with its name and arrows, 7 × 6 days. Gives the height it takes.
pub struct Small {
    pub month: i64,
    pub today: i64,
    pub chosen: i64,
    pub week_start: u8,
    pub before: Hit,
    pub after: Hit,
    pub day: fn(i64) -> Hit,
}

pub const SMALL_HIGH: f32 = 30.0 + 20.0 + 6.0 * 25.0;

pub fn small_month(p: &mut Painter, x: f32, y: f32, wide: f32, m: &Small) {
    let th = p.th;
    p.text(&when::date(m.month, Form::Month), Rect::new(x + 4.0, y, wide - 64.0, 26.0), FontSpec::body_semi(), th.text_primary);
    p.button(Rect::new(x + wide - 56.0, y, 26.0, 26.0), "", Some(IconId::Back), ButtonKind::Ghost, m.before);
    p.button(Rect::new(x + wide - 28.0, y, 26.0, 26.0), "", Some(IconId::ChevronRight), ButtonKind::Ghost, m.after);
    let cell = wide / 7.0;
    let first = when::week_of(m.month, m.week_start);
    let next = when::month_of(m.month, 1);
    for i in 0..7 {
        let name: String = when::date(first + i, Form::Weekday).chars().take(2).collect();
        p.text(&name, Rect::new(x + cell * i as f32, y + 30.0, cell, 18.0), SMALL_MIDDLE, th.text_muted);
    }
    for i in 0..42 {
        let day = first + i;
        let r = Rect::new(x + cell * (i % 7) as f32, y + 50.0 + 25.0 * (i / 7) as f32, cell, 25.0);
        let spot = Rect::new(r.center_x() - 12.0, r.y + 0.5, 24.0, 24.0);
        let hot = p.hit(r, (m.day)(day));
        let inside = (m.month..next).contains(&day);
        let (ink, font) = if day == m.today {
            p.dc.fill_rounded(spot, 7.0, if hot { th.accent_hover } else { th.accent });
            (th.accent_ink, SMALL_SEMI_MIDDLE)
        } else {
            if day == m.chosen {
                p.dc.fill_rounded(spot, 7.0, if hot { th.pill_hover } else { th.accent_soft });
                p.dc.stroke_rounded(spot, 7.0, th.accent.with_alpha(0.70), 1.0);
            } else if hot {
                p.dc.fill_rounded(spot, 7.0, th.pill_hover);
                p.dc.stroke_rounded(spot, 7.0, th.card_border, 1.0);
            }
            let c = if inside || hot || day == m.chosen { th.text_primary } else { th.text_muted.with_alpha(0.55) };
            (c, if day == m.chosen { SMALL_SEMI_MIDDLE } else { SMALL_MIDDLE })
        };
        if day == m.chosen && day == m.today {
            p.dc.stroke_rounded(Rect::new(spot.x - 2.0, spot.y - 2.0, spot.w + 4.0, spot.h + 4.0), 9.0, th.accent, 1.0);
        }
        p.text(&CalDate::from_epoch_days(day).day.to_string(), r, font, ink);
    }
}

/// The dots of one month.
fn dots(p: &Painter, x: f32, y: f32, first: i64, week_start: u8, fill: &[Fill]) {
    let before = first - when::week_of(first, week_start);
    for (i, f) in fill.iter().enumerate() {
        let at = before + i as i64;
        let c = match f.colors().first() {
            Some(color) => p.colors(*color, true).1.with_alpha(0.45 + 0.18 * f32::from(f.n.min(3))),
            None => p.th.text_muted.with_alpha(0.25),
        };
        p.dc.fill_circle(x + 3.0 + 6.6 * (at % 7) as f32, y + 3.0 + 6.6 * (at / 7) as f32, 2.3, c);
    }
}

pub fn draw(p: &mut Painter, app: &App, r: Rect) {
    let th = p.th;
    p.dc.fill_rect(r, th.sidebar_bg);
    p.dc.draw_line(r.right(), r.y, r.right(), r.bottom(), th.sidebar_border, 1.0);
    let (x, wide) = (r.x + 14.0, r.w - 28.0);
    let mut y = r.y + 12.0;
    let small = Small {
        month: app.small,
        today: app.today,
        chosen: app.day,
        week_start: app.week_start,
        before: Hit::MonthBefore,
        after: Hit::MonthAfter,
        day: Hit::SmallDay,
    };
    small_month(p, x, y, wide, &small);
    y += SMALL_HIGH + 12.0;

    let shown: Vec<usize> = (0..app.data.calendars.len()).filter(|i| app.shows(*i)).collect();
    let list = 40.0 + ROW * shown.len() as f32;
    const MONTH: f32 = 60.0;
    if r.bottom() - y > 30.0 + 3.0 * MONTH + list + 24.0 {
        p.dc.draw_line(r.x, y, r.right(), y, th.sidebar_border, 1.0);
        y += 10.0;
        let year = CalDate::from_epoch_days(app.small).year;
        p.text(&year.to_string(), Rect::new(x + 4.0, y, wide, 22.0), FontSpec::body_semi(), th.text_primary);
        y += 28.0;
        let first = CalDate::new(year, 1, 1).to_epoch_days();
        let shown_month = CalDate::from_epoch_days(app.small).month;
        for m in 1..=12u8 {
            let begin = CalDate::new(year, m, 1).to_epoch_days();
            let days = i64::from(aether_ical::days_in_month(year, m));
            let (col, row) = (f32::from((m - 1) % 4), f32::from((m - 1) / 4));
            let cell = Rect::new(x + col * wide / 4.0, y + row * MONTH, wide / 4.0, MONTH - 2.0);
            let hot = p.hit(cell, Hit::OfYear(m));
            if m == shown_month {
                p.dc.fill_rounded(cell, 6.0, th.accent_soft);
                p.dc.stroke_rounded(cell, 6.0, th.accent.with_alpha(0.70), 1.0);
            } else if hot {
                p.dc.fill_rounded(cell, 6.0, th.pill_hover);
                p.dc.stroke_rounded(cell, 6.0, th.card_border, 1.0);
            }
            let m_ink = if m == shown_month { th.accent } else if hot { th.text_primary } else { th.text_secondary };
            let m_weight = if m == shown_month { 600 } else { 400 };
            p.text(&when::date(begin, Form::OnlyMonth), Rect::new(cell.x + 3.0, cell.y + 1.0, cell.w - 4.0, 13.0), FontSpec { size_tenths: 100, weight: m_weight, ..FontSpec::small() }, m_ink);
            let from = (begin - first) as usize;
            if let Some(fill) = app.year.get(from..from + days as usize) {
                dots(p, cell.x + 3.0, cell.y + 16.0, begin, app.week_start, fill);
            }
        }
        y += 3.0 * MONTH + 8.0;
    }

    p.dc.draw_line(r.x, y, r.right(), y, th.sidebar_border, 1.0);
    y += 8.0;
    p.text(&tr("My calendars"), Rect::new(x + 4.0, y, wide - 34.0, 26.0), FontSpec::body_semi(), th.text_primary);
    p.button(Rect::new(x + wide - 28.0, y, 26.0, 26.0), "", Some(IconId::Plus), ButtonKind::Ghost, Hit::AddCalendar);
    y += 30.0;
    // All of them can be reached, also in a small window.
    let row = ((r.bottom() - 6.0 - y) / shown.len().max(1) as f32).clamp(16.0, ROW);
    for i in shown {
        let c = &app.data.calendars[i];
        let line = Rect::new(x, y, wide, row);
        let hot = p.hit(Rect::new(x, y, wide - 30.0, row), Hit::ShowCalendar(i));
        let pen = Rect::new(line.right() - 28.0, y, 28.0, row);
        let hot_pen = p.hit(pen, Hit::EditCalendar(i));
        if hot || hot_pen {
            p.dc.fill_rounded(line, 6.0, th.pill_hover);
            p.dc.stroke_rounded(line, 6.0, th.card_border, 1.0);
        }
        let color = p.colors(c.color, true).1;
        let tick = Rect::new(x + 5.0, line.center_y() - 8.0, 16.0, 16.0);
        if c.shown {
            p.dc.fill_rounded(tick, 5.0, color);
            let lum = 0.299 * color.r + 0.587 * color.g + 0.114 * color.b;
            let check_ink = if lum > 0.56 { Color::rgb(12, 14, 22) } else { Color::rgb(248, 250, 255) };
            p.dc.draw_icon(IconId::Check, Rect::new(tick.x + 3.0, tick.y + 3.0, 10.0, 10.0), check_ink);
        } else {
            p.dc.stroke_rounded(tick, 5.0, color, 1.5);
        }
        let name_ink = if c.shown || hot { th.text_primary } else { th.text_muted };
        p.text(&app.calendar_name(i), Rect::new(x + 30.0, y, wide - 62.0, row), FontSpec::body(), name_ink);
        if hot || hot_pen || app.focus == Some(Hit::EditCalendar(i)) {
            if hot_pen {
                let pr = Rect::new(pen.x + 2.0, pen.center_y() - 10.0, 24.0, 20.0);
                p.dc.fill_rounded(pr, 5.0, th.card_hover);
            }
            p.dc.draw_icon(IconId::Edit, Rect::new(pen.center_x() - 6.5, pen.center_y() - 6.5, 13.0, 13.0), if hot_pen { th.text_primary } else { th.text_muted });
        }
        y += row;
    }
}
