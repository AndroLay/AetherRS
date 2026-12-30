//! Making, changing and deleting an event: a form on its own thread. This one is for events of Google; `own_form.rs` has
//! the one for AetherRS's own calendar.

use std::sync::atomic::{AtomicBool, Ordering};

use aether_ical::{CalDate, CalEvent};
use windows::Win32::Foundation::HWND;

use super::files::data_dir_path;
use super::store::is_own;
use super::sync::sync_async;
use super::{own_form, today_and_min, STORE};

pub(super) const NOT_A_TIME: &str = "Type the day like 2026-12-24 and the time like 14:30";
pub(super) const NO_TITLE: &str = "The event needs a title";

fn google() -> bool {
    STORE.lock().is_ok_and(|s| s.providers.google && !s.accounts.is_empty())
}

/// Whether this event can be changed here. One from a link can only be read.
pub fn can_change(e: &CalEvent) -> bool {
    is_own(e) || e.uid.starts_with("gcal:") && google()
}

pub(super) fn tr(s: &str) -> String {
    crate::lang::tr(s).into_owned()
}

/// Shows a sentence and waits until it is read.
pub(super) fn say(s: &str) {
    let (a, b) = (crate::wide::to_wide_z(&tr(s)), crate::wide::to_wide_z(&tr("Calendar")));
    // SAFETY: both texts end with a zero and live for the call.
    unsafe { crate::lang::MessageBoxW(None, crate::wide::pcw(&a), crate::wide::pcw(&b), Default::default()) };
}

/// Minutes as a time of day: "09:05".
pub(super) fn clock(m: i64) -> String {
    format!("{:02}:{:02}", m / 60 % 24, m % 60)
}

/// "9", "9:30", "9.30" or "21:30" as minutes.
pub fn time_typed(s: &str) -> Option<u16> {
    let s = s.trim().replace('.', ":");
    let (h, m) = s.split_once(':').unwrap_or((&s, "0"));
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60 || h == 24 && m == 0).then_some(h * 60 + m)
}

/// "2026-12-24" as a day that exists.
pub fn day_typed(s: &str) -> Option<(i32, u8, u8)> {
    let p: Vec<&str> = s.trim().split(['-', '/', '.']).collect();
    let [y, m, d] = p[..] else { return None };
    let (y, m, d): (i32, u8, u8) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let last = match m {
        2 => 28 + leap as u8,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    ((1970..2200).contains(&y) && (1..=last).contains(&d)).then_some((y, m, d))
}

/// Asks for a new event on this day, or shows one that can be changed or deleted. Beside the desktop, on its own thread.
pub fn edit_event(day: (i32, u8, u8), event: Option<CalEvent>) {
    use crate::cal_oauth::{delete_event, save_event, series_of, Draft};
    use crate::form::{ask, Row};
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let dir = data_dir_path();
    let run = move || {
        let none = HWND::default();
        let id = event.as_ref().and_then(|e| e.uid.strip_prefix("gcal:")).map(str::to_string);
        let (_, now) = today_and_min();
        // The next full hour.
        let next = i64::from(now / 60 + 1).min(22) * 60;
        let here = event.is_some() || !google() || match ask(none, &tr("New event"), &[], &["In AetherRS", "In Google Calendar"]) {
            Some(a) => a.button == 0,
            None => return,
        };
        if id.is_none() && here {
            return own_form::edit(CalDate::new(day.0, day.1, day.2).to_epoch_days(), next, event.as_ref());
        }
        let mut t = match &event {
            Some(e) => [e.title.clone(), e.location.clone(), String::new(), clock(if e.all_day { next } else { e.start_min.into() }), clock(if e.all_day { next + 60 } else { e.end_min.into() })],
            None => [String::new(), String::new(), String::new(), clock(next), clock(next + 60)],
        };
        t[2] = format!("{:04}-{:02}-{:02}", day.0, day.1, day.2);
        let mut all_day = event.as_ref().is_some_and(|e| e.all_day);
        let first = (t.clone(), all_day);
        let mut repeat = 0;
        loop {
            let field = |label, text| Row::Field { label, text, lines: 1, fixed: false, mono: false };
            let days = [("All day", all_day)];
            let again = [("Once", repeat == 0), ("Every day", repeat == 1), ("Every week", repeat == 2), ("Every month", repeat == 3), ("Every year", repeat == 4)];
            let mut rows = vec![field("Title:", &t[0]), field("Place:", &t[1]), field("Day (year-month-day):", &t[2]), field("From:", &t[3]), field("Until:", &t[4]), Row::Boxes { all: &days, one: false }];
            if id.is_none() {
                rows.push(Row::Boxes { all: &again, one: true });
            }
            let buttons: &[&str] = if id.is_some() { &["Save", "Delete"] } else { &["Save"] };
            let Some(a) = ask(none, &tr(if id.is_some() { "Event" } else { "New event" }), &rows, buttons) else { return };
            t.clone_from_slice(&a.fields[..5]);
            all_day = a.boxes[0];
            repeat = a.boxes[1..].iter().position(|b| *b).unwrap_or(0);
            let done = if let (1, Some(id)) = (a.button, &id) {
                let whole = match series_of(id) {
                    Some(s) => match ask(none, &tr("Delete the event"), &[], &["Only this one", "The whole series"]) {
                        Some(b) => if b.button == 1 { s } else { id },
                        None => continue,
                    },
                    None => id,
                };
                delete_event(&dir, whole)
            } else {
                let (date, from, to) = (day_typed(&t[2]), time_typed(&t[3]), time_typed(&t[4]));
                let (Some(date), Some(start_min), Some(end_min)) = (date, from, to) else {
                    say(NOT_A_TIME);
                    continue;
                };
                if t[0].trim().is_empty() {
                    say(NO_TITLE);
                    continue;
                }
                let times = id.is_none() || t[2..] != first.0[2..] || all_day != first.1;
                let kinds = [None, Some("DAILY"), Some("WEEKLY"), Some("MONTHLY"), Some("YEARLY")];
                save_event(&dir, id.as_deref(), &Draft { title: t[0].trim().into(), place: t[1].trim().into(), date, all_day, start_min, end_min, repeat: kinds[repeat] }, times)
            };
            match done {
                Ok(()) => return sync_async(),
                Err(e) => say(e),
            }
        }
    };
    let started = aether_core::background::aside("aether-event", move || {
        struct ResetOpen;
        impl Drop for ResetOpen {
            fn drop(&mut self) {
                OPEN.store(false, Ordering::Release);
            }
        }
        let _guard = ResetOpen;
        // SAFETY: only this thread.
        unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        run();
    });
    if !started {
        OPEN.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod typed_tests {
    #[test]
    fn days_and_times_are_understood() {
        use super::{day_typed, time_typed};
        assert_eq!([time_typed("9"), time_typed("9.30"), time_typed(" 21:05 "), time_typed("25:00"), time_typed("x")], [Some(540), Some(570), Some(1265), None, None]);
        assert_eq!([day_typed("2028-02-29"), day_typed("2026-02-29"), day_typed("24-12"), day_typed("2026/12/24")], [Some((2028, 2, 29)), None, None, Some((2026, 12, 24))]);
    }
}
