//! The strip with the name of the program, the row of buttons under it, and the line that says what was done.

use aether_core::lang::tr;
use aether_ui::{ButtonKind, FontSpec, IconId, Rect, Size};

use super::paint::{Hit, Painter, View, SMALL_SEMI_MIDDLE};
use super::when::{self, Form};
use super::{hours, tasks, App};

pub const STRIP: f32 = aether_ui::CAPTION_TITLE_H;
const ROW: f32 = 52.0;
/// The calendar begins here.
pub const HIGH: f32 = STRIP + ROW;
/// Narrower windows have no panel on the left and short words.
pub const NARROW: f32 = 940.0;

const VIEWS: [(View, &str); 4] = [(View::Day, "Day"), (View::Week, "Week"), (View::Month, "Month"), (View::Year, "Year")];

/// `short`: 0, or 1 and 2 when there is less room.
fn title(app: &App, short: usize) -> String {
    match app.view {
        View::Year => aether_ical::CalDate::from_epoch_days(app.small).year.to_string(),
        View::Month => when::date(app.day, if short > 0 { Form::BriefMonth } else { Form::Month }),
        View::Day => when::date(app.day, [Form::Full, Form::Short, Form::Brief][short]),
        View::Week => {
            let (first, days) = hours::days(app);
            format!("{} – {}", when::date(first, Form::DayMonth), when::date(first + i64::from(days) - 1, if short > 0 { Form::DayMonth } else { Form::Short }))
        }
    }
}

pub fn draw(p: &mut Painter, app: &App, size: Size) {
    let th = p.th;
    p.text(&tr("Calendar"), Rect::new(16.0, 0.0, 220.0, STRIP), FontSpec::body(), th.text_secondary);
    let left = app.sides(size).0;
    let words = |space: f32| VIEWS.iter().map(|(_, t)| p.dc.measure_text_width(&tr(t), FontSpec::small())).fold(44.0, f32::max) + space;
    p.dc.draw_line(0.0, STRIP, size.w, STRIP, th.sidebar_border, 1.0);
    p.dc.draw_line(left, HIGH, size.w, HIGH, th.sidebar_border, 1.0);
    let (y, high) = (STRIP + 9.0, 34.0);

    let label = tr("Today");
    let today = (p.dc.measure_text_width(&label, FontSpec::body_semi()) + 26.0).max(70.0);
    p.button(Rect::new(left + 14.0, y, today, high), "Today", None, ButtonKind::Secondary, Hit::Today);
    let x = left + 14.0 + today + 8.0;
    p.button(Rect::new(x, y, 30.0, high), "", Some(IconId::Back), ButtonKind::Ghost, Hit::Previous);
    p.button(Rect::new(x + 32.0, y, 30.0, high), "", Some(IconId::ChevronRight), ButtonKind::Ghost, Hit::Next);

    let mut right = size.w - 14.0;
    let new = p.dc.measure_text_width(&tr("New event"), FontSpec::body_semi()) + 48.0;
    // The title needs at least so much, whatever it is now: the buttons stay where they are.
    let narrow = size.w - (x + 72.0) - 170.0 < words(26.0) * VIEWS.len() as f32 + new + 156.0;
    let new = if narrow { 38.0 } else { new };
    let one = words(if narrow { 14.0 } else { 26.0 });
    p.button(Rect::new(right - new, y, new, high), if narrow { "" } else { "New event" }, Some(IconId::Plus), ButtonKind::Primary, Hit::NewEvent);
    right -= new + 8.0;
    p.button(Rect::new(right - 34.0, y, 34.0, high), "", Some(IconId::More), ButtonKind::Ghost, Hit::Menu);
    right -= 34.0 + 4.0;
    p.button(Rect::new(right - 34.0, y, 34.0, high), "", Some(IconId::Search), ButtonKind::Ghost, Hit::Search);
    right -= 34.0 + 4.0;
    let kind = if app.tasks_open(size) { ButtonKind::Secondary } else { ButtonKind::Ghost };
    p.button(Rect::new(right - 34.0, y, 34.0, high), "", Some(IconId::Queue), kind, Hit::Tasks);
    right -= 34.0 + 10.0;
    let all = Rect::new(right - one * VIEWS.len() as f32 - 6.0, y, one * VIEWS.len() as f32 + 6.0, high);
    p.dc.fill_rounded(all, th.radius_control, th.pill_bg);
    p.dc.stroke_rounded(all, th.radius_control, th.card_border, 1.0);
    for (i, (view, text)) in VIEWS.into_iter().enumerate() {
        let r = Rect::new(all.x + 3.0 + one * i as f32, y + 3.0, one, high - 6.0);
        p.choice(r, &tr(text), app.view == view, Hit::View(view));
    }

    let x = x + 72.0;
    let fits = |t: &String| p.dc.measure_text_width(t, FontSpec::heading()) <= all.x - 10.0 - x;
    let title = (0..2).map(|short| title(app, short)).find(fits).unwrap_or_else(|| title(app, 2));
    p.text(&title, Rect::new(x, y, all.x - 10.0 - x, high), FontSpec::heading(), th.text_primary);
    if let Some(n) = tasks::progress(&app.data.tasks).filter(|_| app.view == View::Day && app.day == app.today) {
        let label = tr(&format!("{n}% done")).into_owned();
        let wide = p.dc.measure_text_width(&label, FontSpec::small()) + 20.0;
        let pill = Rect::new(x + p.dc.measure_text_width(&title, FontSpec::heading()) + 14.0, y + 6.0, wide, high - 12.0);
        if pill.right() < all.x - 10.0 {
            p.dc.fill_rounded(pill, pill.h * 0.5, th.accent_soft);
            p.dc.stroke_rounded(pill, pill.h * 0.5, th.accent.with_alpha(0.42), 1.0);
            p.text(&label, pill, SMALL_SEMI_MIDDLE, th.text_primary);
        }
    }
}

/// "Event deleted   Undo"
pub fn toast(p: &mut Painter, app: &App, size: Size) {
    let Some((text, _)) = &app.said else { return };
    let th = p.th;
    let words = p.dc.measure_text_width(text, FontSpec::body());
    let undo = if app.undo.is_some() { p.dc.measure_text_width(&tr("Undo"), FontSpec::body_semi()) + 28.0 } else { 0.0 };
    let wide = (words + 36.0 + undo).min(size.w - 24.0);
    let r = Rect::new((size.w - wide) * 0.5, size.h - 58.0, wide, 40.0);
    p.dc.fill_rounded(r, 10.0, p.panel());
    p.dc.stroke_rounded(r, 10.0, th.glass_border, 1.0);
    p.text(text, Rect::new(r.x + 16.0, r.y, wide - undo - 20.0, r.h), FontSpec::body(), th.text_primary);
    if undo > 0.0 {
        p.button(Rect::new(r.right() - undo - 5.0, r.y + 5.0, undo, 30.0), "Undo", None, ButtonKind::Ghost, Hit::Undo);
    }
}
