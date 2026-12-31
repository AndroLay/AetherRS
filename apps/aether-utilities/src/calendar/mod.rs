//! Aether Calendar (`aethercalendar.exe`): a calendar on this PC, without an account. What it writes is in
//! `aether_shell_core::agenda`, which the shell reads too. `README.md` says what is where.

mod data;
mod drag;
mod files;
mod find;
mod form;
mod hours;
mod keys;
mod layout;
mod month;
mod mouse;
mod paint;
mod side;
mod tasks;
mod top;
mod when;
mod year;

use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aether_core::lang::tr;
use aether_core::uia::{id_of, Item, Role};
use aether_core::wide::{pcw, to_wide_z};
use aether_ical::{CalDate, Entry};
use aether_shell_core::agenda::{changed_message, new_id, say_changed, Agenda, Calendar, Draft, Task, LINKED};
use aether_ui::{field, run_window, AetherApp, DrawCtx, Effect, Field, MouseBtn, Rect, ScrollArea, ScrollMode, UiEvent, WindowConfig, WindowCtx};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, PostMessageW, RegisterWindowMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOWNORMAL, WM_APP,
};

use data::{Data, Fill, Of, Shown};
use form::{CalendarForm, EventForm, Open, Over, What};
use paint::{Hit, Kind, Painter, View};

const CLASS: &str = "AetherRSCalendar";
/// The thread has read what came from links.
const LINKED_READ: u32 = 1;
/// So long the line at the bottom stays.
const SAID: Duration = Duration::from_secs(8);
/// So far one turn of the wheel goes.
const ROLL: f32 = 96.0;

/// How the last change is taken back.
enum Undo {
    Put(Box<Entry>),
    Drop(String),
    /// A series, and the event that was made of one of its times.
    Single(Box<Entry>, String),
    /// Tasks, and where they were in the list.
    Tasks(Vec<(usize, Task)>),
    DropTask(String),
    /// Events that came from a file, and the calendar that was made for them.
    Import(Vec<String>, Option<String>),
}

pub struct App {
    data: Data,
    linked: Arc<Mutex<Option<Vec<Entry>>>>,
    file: Arc<Mutex<Option<files::Done>>>,
    view: View,
    /// The chosen day, and the month in the small calendar.
    day: i64,
    small: i64,
    today: i64,
    minute: i64,
    week_start: u8,
    /// Everything in the picture, in order.
    times: Vec<Shown>,
    /// The first two of tomorrow.
    soon: Vec<Shown>,
    panel: tasks::Panel,
    year: Vec<Fill>,
    over: Over,
    drag: Option<drag::Drag>,
    undo: Option<Undo>,
    said: Option<(String, Instant)>,
    scroll: ScrollArea,
    /// Height of an hour.
    hour: f32,
    /// The hours were just opened: show the morning.
    morning: bool,
    /// A minute of the day that shall be seen.
    see: Option<i64>,
    /// Where the keyboard is, and whether it was used last.
    focus: Option<Hit>,
    keyboard: bool,
    pointer: (f32, f32),
    hot: Option<Hit>,
    /// What the mouse pressed last: only that can be clicked twice.
    pressed: Option<Hit>,
    /// How far the wheel is on its way to the next month.
    turned: f32,
    hits: Vec<(Rect, Hit)>,
    layer: usize,
    changed: u32,
    show: u32,
    /// What to begin with, as in `show_message`.
    ask: usize,
    started: bool,
}

type Effects = Vec<Effect>;

impl App {
    fn new(day: Option<i64>, ask: usize) -> Self {
        let (today, minute) = when::now();
        let day = day.unwrap_or(today);
        let mut app = Self {
            data: Data::default(),
            linked: Arc::default(),
            file: Arc::default(),
            view: View::Month,
            day,
            small: when::month_of(day, 0),
            today,
            minute,
            week_start: when::week_start(),
            times: Vec::new(),
            soon: Vec::new(),
            panel: tasks::Panel::new(),
            year: Vec::new(),
            over: Over::None,
            drag: None,
            undo: None,
            said: None,
            scroll: ScrollArea::new(ScrollMode::OverlayAutoHide),
            hour: 60.0,
            morning: true,
            see: None,
            focus: None,
            keyboard: false,
            pointer: (-1.0, -1.0),
            hot: None,
            pressed: None,
            turned: 0.0,
            hits: Vec::new(),
            layer: 0,
            changed: changed_message(),
            show: show_message(),
            ask,
            started: false,
        };
        app.read();
        app
    }

    // ---- what the picture asks

    fn day_month(&self) -> i64 {
        when::month_of(self.day, 0)
    }

    /// A day or a week, hour by hour.
    fn by_hours(&self) -> bool {
        matches!(self.view, View::Day | View::Week)
    }

    fn title(&self, of: Of) -> String {
        let title = match of {
            Of::Event(i) => self.data.events.get(i).map(|e| &e.entry.title),
            Of::Task(i) => self.data.tasks.get(i).map(|t| &t.title),
        };
        title.filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| tr("No title").into_owned())
    }

    fn calendar_name(&self, i: usize) -> String {
        match self.data.calendars.get(i) {
            Some(c) if !c.name.is_empty() => c.name.clone(),
            Some(c) => Self::given_name(&c.id).into_owned(),
            None => String::new(),
        }
    }

    /// The two that are always there have a name in the language of AetherRS until they get another.
    fn given_name(id: &str) -> Cow<'static, str> {
        match id {
            "" => tr("Personal"),
            LINKED => tr("Linked calendars"),
            _ => tr("Calendar"),
        }
    }

    /// The one for links is only there when there are any.
    fn shows(&self, i: usize) -> bool {
        self.data.calendars[i].id != LINKED || self.data.has_linked()
    }

    fn body(&self, ctx: &WindowCtx) -> Rect {
        let (left, right) = self.sides(ctx.size);
        Rect::new(left, top::HIGH, ctx.size.w - left - right, ctx.size.h - top::HIGH)
    }

    // ---- reading

    fn read(&mut self) {
        if let Err(e) = self.data.read_own() {
            aether_core::log::log(&format!("calendar: the events can't be read: {e}"));
            self.say("The calendar could not be read");
        }
        self.read_tasks();
        self.other_events();
    }

    /// The list of events is a new one: a window that shows one of the old list goes.
    fn other_events(&mut self) {
        if matches!(self.over, Over::Event(_)) {
            self.over = Over::None;
            self.focus = None;
        }
        self.again();
        self.find_again();
    }

    fn read_linked(&self, window: HWND) {
        let (to, window) = (Arc::clone(&self.linked), window.0 as usize);
        // Without this thread only the events of links are missing.
        let _ = std::thread::Builder::new().name("calendar-links".into()).spawn(move || {
            let all = data::read_linked();
            if let Ok(mut to) = to.lock() {
                *to = Some(all);
            }
            // SAFETY: only a number; a window that is gone gets nothing.
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_APP + LINKED_READ, WPARAM(0), LPARAM(0)) };
        });
    }

    /// Counts again what is in the picture.
    fn again(&mut self) {
        let year = CalDate::from_epoch_days(self.small).year;
        let (first, days) = data::days_of_year(year);
        let whole = self.data.times(first, first + days - 1);
        self.year = self.data.fill(&whole, year);
        let (from, to) = match self.view {
            View::Year => (first, first + days - 1),
            View::Month => {
                let (first, weeks) = month::weeks(self.day_month(), self.week_start);
                (first, first + weeks * 7 - 1)
            }
            View::Day | View::Week => {
                let (first, days) = hours::days(self);
                (first, first + i64::from(days) - 1)
            }
        };
        self.times = if self.view == View::Year { whole } else { self.data.times(from, to) };
        self.soon = self.data.times(self.today + 1, self.today + 1);
        self.soon.truncate(2);
        // The numbers of the events are others now. Until the next picture nothing may be taken for another one.
        self.drag = None;
        self.hits.iter_mut().filter(|(_, h)| matches!(h, Hit::Event(_) | Hit::End(_) | Hit::Done(_) | Hit::Soon(_) | Hit::Found(_))).for_each(|(r, _)| *r = Rect::default());
        if matches!(self.focus, Some(Hit::Event(_) | Hit::Soon(_))) {
            self.focus = None;
        }
    }

    fn go(&mut self, day: i64) {
        self.day = day;
        self.small = when::month_of(day, 0);
        self.again();
    }

    fn look_at(&mut self, view: View) {
        if self.view != view {
            self.morning = true;
        }
        self.view = view;
        self.again();
    }

    /// One picture further or back.
    fn step(&mut self, by: i64) {
        let day = match self.view {
            View::Day => self.day + by,
            View::Week => self.day + by * 7,
            View::Month => when::same_day_in(self.day, when::month_of(self.day, by as i32)),
            View::Year => when::same_day_in(self.day, when::month_of(self.day, by as i32 * 12)),
        };
        self.go(day);
    }

    // ---- changing

    fn say(&mut self, text: &str) {
        self.said = Some((tr(text).into_owned(), Instant::now() + SAID));
    }

    /// Changes what is kept, tells the others, and shows it. False: it could not be written.
    fn write(&mut self, undo: Option<Undo>, said: &str, f: impl FnOnce(&Agenda) -> std::io::Result<()>) -> bool {
        match f(&Agenda::here()) {
            Ok(()) => {
                self.undo = undo;
                self.say(said);
                self.read();
                say_changed();
                true
            }
            Err(e) => {
                aether_core::log::log(&format!("calendar: could not be saved: {e}"));
                self.undo = None;
                self.say("The event could not be saved");
                false
            }
        }
    }

    fn new_event(&mut self, day: i64, from: i64, minutes: i64, fx: &mut Effects) {
        let mut form = EventForm::new(Draft::new(day, from), None);
        form.last(minutes);
        // The first calendar that is shown, so that the new one doesn't vanish.
        if let Some(c) = self.data.calendars.iter().find(|c| c.shown && c.id != LINKED) {
            form.draft.calendar.clone_from(&c.id);
        }
        form.first = form.draft.clone();
        self.open(form, fx);
    }

    /// The next full hour, or nine o'clock on another day than today.
    fn hour_on(&self, day: i64) -> i64 {
        if day == self.today { (self.minute / 60 + 1).min(23) * 60 } else { 540 }
    }

    fn next_hour(&self) -> i64 {
        self.hour_on(self.day)
    }

    fn open(&mut self, form: EventForm, fx: &mut Effects) {
        self.over = Over::Form(Box::new(form));
        self.focus = Some(Hit::Field(form::TITLE));
        fx.push(Effect::Focus(Some(form::TITLE)));
    }

    fn close(&mut self, fx: &mut Effects) {
        self.over = Over::None;
        self.focus = None;
        fx.push(Effect::Focus(None));
    }

    fn open_event(&mut self, i: usize, fx: &mut Effects) {
        if let Some(t) = self.times.get(i).copied() {
            self.open_time(t, fx);
        }
    }

    fn open_time(&mut self, t: Shown, fx: &mut Effects) {
        if let Of::Task(i) = t.of {
            return self.open_task(i, fx);
        }
        let Some(e) = self.data.event(t.of) else { return };
        if e.linked {
            self.over = Over::Event(t);
            self.focus = Some(Hit::Close);
            return;
        }
        let entry = e.entry.clone();
        self.open(EventForm::new(Draft::of(&entry, t.day, self.next_hour()), Some(entry)), fx);
    }

    fn save(&mut self, fx: &mut Effects) {
        match &mut self.over {
            Over::Form(f) => {
                let old = f.old.clone();
                match f.entry() {
                    Err(why) => f.error = Some(why),
                    Ok(e) => {
                        let undo = old.map_or_else(|| Undo::Drop(e.uid.clone()), |old| Undo::Put(Box::new(old)));
                        let day = f.draft.day;
                        if self.write(Some(undo), "Saved", |a| a.save_event(e)) {
                            self.close(fx);
                            self.go(day);
                        }
                    }
                }
            }
            Over::Find(_) => self.open_found(0, fx),
            Over::Import(_) => self.import(fx),
            Over::Calendar(c) => {
                let mut name = c.name.trim().to_string();
                let always = c.id.as_deref().filter(|id| id.is_empty() || *id == LINKED);
                if always.is_some_and(|id| name == Self::given_name(id)) {
                    // Not written down, so that it changes with the language.
                    name.clear();
                }
                if name.is_empty() && always.is_none() {
                    c.error = Some("The calendar needs a name");
                    return;
                }
                let (id, color) = (c.id.clone(), c.color);
                let done = self.write(None, "Saved", |a| {
                    a.change_calendars(|all| match all.iter_mut().find(|c| Some(&c.id) == id.as_ref()) {
                        Some(c) => (c.name, c.color) = (name, color),
                        None => all.push(Calendar { id: new_id(), name, color, shown: true }),
                    })
                });
                if done {
                    self.close(fx);
                }
            }
            Over::Task(_) => self.save_task(fx),
            _ => {}
        }
    }

    /// `all`: every time of a series, not only the one that was opened.
    fn delete(&mut self, all: bool, fx: &mut Effects) {
        let Over::Form(f) = &self.over else { return };
        let Some(old) = f.old.clone() else { return };
        let (uid, day) = (old.uid.clone(), f.first.day);
        let done = self.write(Some(Undo::Put(Box::new(old))), "Event deleted", |a| if all { a.delete_event(&uid) } else { a.leave_out(&uid, day) });
        if done {
            self.close(fx);
        }
    }

    fn delete_calendar(&mut self, fx: &mut Effects) {
        let Over::Calendar(c) = &mut self.over else { return };
        if !c.sure {
            c.sure = true;
            return;
        }
        let Some(id) = c.id.clone() else { return };
        // The events first: if that fails, the calendar is still there.
        let done = self.write(None, "Calendar deleted", |a| {
            a.change_events(|all| all.iter_mut().filter(|e| e.calendar == id).for_each(|e| e.calendar.clear()))?;
            a.change_calendars(|all| all.retain(|c| c.id != id))
        });
        if done {
            self.close(fx);
        }
    }

    fn take_back(&mut self) {
        match self.undo.take() {
            Some(Undo::Put(e)) => {
                let day = e.start.div_euclid(1440);
                if self.write(None, "Undone", |a| a.save_event(*e)) && self.by_hours() {
                    self.go(day);
                }
            }
            Some(Undo::Drop(uid)) => {
                self.write(None, "Undone", |a| a.delete_event(&uid));
            }
            Some(Undo::Single(old, uid)) => {
                self.write(None, "Undone", |a| {
                    a.change_events(|all| {
                        all.retain(|e| e.uid != uid);
                        all.iter_mut().filter(|e| e.uid == old.uid).for_each(|e| *e = (*old).clone());
                    })
                });
            }
            Some(Undo::Tasks(old)) => self.undo_tasks(old),
            Some(Undo::DropTask(id)) => self.drop_task(&id),
            Some(Undo::Import(uids, calendar)) => self.undo_import(&uids, calendar.as_deref()),
            None => {}
        }
    }

    // ---- using

    fn act(&mut self, hit: Hit, ctx: &WindowCtx, fx: &mut Effects) {
        fx.push(Effect::Redraw);
        if self.act_on_tasks(hit, ctx, fx) {
            return;
        }
        match hit {
            Hit::Today => self.go(self.today),
            Hit::Previous => self.step(-1),
            Hit::Next => self.step(1),
            Hit::View(v) => self.look_at(v),
            Hit::NewEvent => self.new_event(self.day, self.next_hour(), 60, fx),
            Hit::Settings => {
                let exe = aether_core::log::exe_dir().join("aethersettings.exe");
                if aether_core::start::Command::new(exe).arg("--page=calendar").spawn().is_err() {
                    self.say("The Settings could not be opened");
                }
                self.close(fx);
            }
            Hit::MonthBefore | Hit::MonthAfter => {
                let by = if hit == Hit::MonthAfter { 1 } else { -1 };
                if let Over::Form(f) = &mut self.over {
                    if let Some(Open::Days { month, .. }) = &mut f.open {
                        *month = when::month_of(*month, by);
                    }
                } else {
                    self.small = when::month_of(self.small, by);
                    self.again();
                }
            }
            Hit::SmallDay(day) | Hit::Day(day) => self.go(day),
            Hit::Search => self.begin_find(fx),
            Hit::Found(i) => self.open_found(i, fx),
            Hit::Menu => {
                self.over = Over::Menu;
                self.focus = None;
            }
            Hit::Import => self.ask_import(ctx.hwnd, fx),
            Hit::Export => self.ask_export(ctx.hwnd, fx),
            Hit::OfYear(month) | Hit::OpenMonth(month) => {
                let year = CalDate::from_epoch_days(self.small).year;
                self.go(when::same_day_in(self.day, CalDate::new(year, month, 1).to_epoch_days()));
                if matches!(hit, Hit::OpenMonth(_)) {
                    self.look_at(View::Month);
                }
            }
            Hit::ShowCalendar(i) => {
                let Some(id) = self.data.calendars.get(i).map(|c| c.id.clone()) else { return };
                let done = Agenda::here().change_calendars(|all| all.iter_mut().filter(|c| c.id == id).for_each(|c| c.shown = !c.shown));
                if done.is_err() {
                    self.say("The event could not be saved");
                }
                self.read();
            }
            Hit::EditCalendar(i) => {
                let Some(c) = self.data.calendars.get(i) else { return };
                self.over = Over::Calendar(CalendarForm { id: Some(c.id.clone()), name: self.calendar_name(i), color: c.color, sure: false, error: None });
                self.name(fx);
            }
            Hit::AddCalendar => {
                let used = |c: &u32| self.data.calendars.iter().any(|o| o.color == *c);
                let color = form::COLORS.into_iter().find(|c| !used(c)).unwrap_or(form::COLORS[0]);
                self.over = Over::Calendar(CalendarForm { id: None, name: String::new(), color, sure: false, error: None });
                self.name(fx);
            }
            Hit::Event(i) | Hit::End(i) => self.open_event(i, fx),
            Hit::More(day) | Hit::YearDay(day) => {
                let near = self.hits.iter().find(|(_, h)| *h == hit).map_or(Rect::default(), |(r, _)| *r);
                if matches!(hit, Hit::YearDay(_)) {
                    self.go(day);
                }
                // The hours show only their own days.
                self.over = Over::Day(day, near);
                self.focus = Some(Hit::OpenDay(day));
            }
            Hit::OpenDay(day) => {
                self.over = Over::None;
                self.focus = None;
                self.look_at(View::Day);
                self.go(day);
            }
            Hit::Free(from, until) => self.new_event(from.div_euclid(1440), from.rem_euclid(1440), (until - from).min(60), fx),
            Hit::Undo => self.take_back(),
            Hit::Outside => self.outside(fx),
            Hit::Close => self.close(fx),
            Hit::OpenLink => {
                let Over::Event(t) = &self.over else { return };
                let link = self.data.event(t.of).and_then(|e| form::link(&e.entry));
                if let Some(link) = link {
                    // SAFETY: a web address (`form::link`) goes to the browser; the text lives for the call.
                    unsafe { ShellExecuteW(Some(ctx.hwnd), w!("open"), &HSTRING::from(link.as_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                }
                self.close(fx);
            }
            Hit::Save => self.save(fx),
            Hit::Delete => match &mut self.over {
                Over::Form(f) if f.old.as_ref().is_some_and(|e| e.rule.is_some()) => {
                    f.which = true;
                    self.focus = Some(Hit::Choose(0));
                }
                Over::Form(_) => self.delete(true, fx),
                Over::Task(f) => {
                    let id = f.first.id.clone();
                    self.delete_task(&id, fx);
                }
                _ => self.delete_calendar(fx),
            },
            Hit::Color(i) => {
                if let Over::Calendar(c) = &mut self.over {
                    c.color = form::COLORS[i];
                }
            }
            Hit::Choose(i) if matches!(self.over, Over::Moved(_)) => {
                if let Over::Moved(m) = std::mem::replace(&mut self.over, Over::None) {
                    self.focus = None;
                    self.put_event(&m, i == 1);
                }
            }
            Hit::Choose(line) if matches!(self.over, Over::Import(_)) => self.import_into(line),
            _ => self.act_in_form(hit, fx),
        }
    }

    /// The keyboard goes to the name of the calendar.
    fn name(&mut self, fx: &mut Effects) {
        self.focus = Some(Hit::Field(form::NAME));
        fx.push(Effect::Focus(Some(form::NAME)));
    }

    fn act_in_form(&mut self, hit: Hit, fx: &mut Effects) {
        if let Hit::Field(id) = hit {
            self.focus = Some(hit);
            fx.push(Effect::Focus(Some(id)));
            return;
        }
        let Over::Form(f) = &mut self.over else { return };
        f.error = None;
        match hit {
            Hit::PickDay | Hit::PickLastDay => {
                let last = hit == Hit::PickLastDay;
                f.open = Some(Open::Days { last, month: when::month_of(if last { f.draft.last } else { f.draft.day }, 0) });
            }
            Hit::Pick(day) => {
                if let Some(Open::Days { last, .. }) = f.open.take() {
                    if last { f.draft.last = day.max(f.draft.day) } else { f.draft.move_to(day) }
                    self.focus = Some(if last { Hit::PickLastDay } else { Hit::PickDay });
                }
            }
            Hit::AllDay => {
                f.draft.all_day = !f.draft.all_day;
                f.draft.focus &= !f.draft.all_day;
            }
            Hit::Remind(i) => f.draft.remind[i] = !f.draft.remind[i],
            Hit::Open(what) => {
                f.open = Some(Open::List(what));
                let Over::Form(f) = &self.over else { return };
                let now = f.choices(what, self).iter().position(|c| c.2).unwrap_or(0);
                self.focus = Some(Hit::Choose(now));
            }
            Hit::Choose(i) => match f.open.take() {
                Some(Open::List(what)) => {
                    f.choose(what, i, &self.data.calendars);
                    self.focus = Some(Hit::Open(what));
                    if what == What::Length {
                        fx.push(Effect::FillField(form::UNTIL));
                    }
                }
                _ if f.which => self.delete(i == 1, fx),
                _ => {}
            },
            _ => {}
        }
    }

    /// Beside a small window: it closes, but not when something was typed in it.
    fn outside(&mut self, fx: &mut Effects) {
        match &mut self.over {
            Over::Form(f) if f.open.is_some() => f.open = None,
            Over::Form(f) if f.which => f.which = false,
            Over::Task(f) if f.days.is_some() => f.days = None,
            Over::Form(f) if f.draft != f.first => {}
            Over::Task(f) if f.draft != f.first => {}
            Over::Calendar(_) => {}
            _ => self.close(fx),
        }
    }

    // ---- time

    /// The clock moved on, or the window can be seen again.
    fn tick(&mut self, fx: &mut Effects) {
        let (today, minute) = when::now();
        if today != self.today {
            // Whoever looks at today still wants to.
            if self.day == self.today {
                self.day = today;
                self.small = when::month_of(today, 0);
            }
            self.today = today;
            self.again();
            fx.push(Effect::Redraw);
        }
        if minute != self.minute && self.by_hours() {
            fx.push(Effect::Redraw);
        }
        self.minute = minute;
        if self.said.as_ref().is_some_and(|(_, until)| *until <= Instant::now()) {
            self.said = None;
            fx.push(Effect::Redraw);
        }
    }

    /// One timer for whatever comes next: another minute, or the end of the line at the bottom.
    fn wake(&self, fx: &mut Effects) {
        let line = self.said.as_ref().map(|(_, until)| until.saturating_duration_since(Instant::now()).as_millis() as u32 + 20);
        fx.push(Effect::Later(line.unwrap_or(u32::MAX).min(when::next_minute())));
    }
}

impl AetherApp for App {
    fn on_event(&mut self, ctx: &WindowCtx, ev: UiEvent, fx: &mut Effects) {
        match ev {
            UiEvent::Resize(_) => {
                if !self.started {
                    self.started = true;
                    aether_shell_core::guide::on(ctx.hwnd, "calendar");
                    self.read_linked(ctx.hwnd);
                    self.wake(fx);
                    if self.ask != 0 {
                        // Later, when the window can be seen: a form that isn't shown can't have the keyboard.
                        // SAFETY: only numbers, to our own window.
                        let _ = unsafe { PostMessageW(Some(ctx.hwnd), self.show, WPARAM(self.ask), LPARAM(0)) };
                    }
                }
                fx.push(Effect::Redraw);
            }
            UiEvent::PointerMove { x, y, .. } => self.moved(x, y, ctx, fx),
            UiEvent::PointerLeave if self.drag.is_some() => {}
            UiEvent::PointerLeave => self.moved(-1.0, -1.0, ctx, fx),
            UiEvent::PointerDown { x, y, btn: MouseBtn::Left, .. } => self.pressed(x, y, ctx, fx),
            UiEvent::PointerUp { btn: MouseBtn::Left, .. } => {
                fx.push(Effect::Capture(false));
                if self.scroll.on_pointer_up() | self.panel.scroll.on_pointer_up() {
                    fx.push(Effect::Animate(true));
                }
                self.let_go(ctx, fx);
            }
            UiEvent::DoubleClick { x, y } => self.double(x, y, ctx, fx),
            UiEvent::Wheel { x, y, delta, horizontal: false, ctrl, .. } => self.wheel(x, y, delta, ctrl, fx),
            UiEvent::KeyDown { vk, shift, ctrl } => self.key(vk, shift, ctrl, ctx, fx),
            UiEvent::FieldChanged(id) => {
                let text = field::text(id);
                match &mut self.over {
                    Over::Form(f) => {
                        if f.typed(id, text) {
                            fx.push(Effect::FillField(form::UNTIL));
                        }
                    }
                    Over::Calendar(c) => (c.name, c.error) = (text, None),
                    Over::Task(f) => f.typed(id, text),
                    Over::Find(_) => self.find(text),
                    _ if id == tasks::ADD => self.panel.adding = text,
                    _ => {}
                }
                fx.push(Effect::Redraw);
            }
            UiEvent::FieldEntered(id) => {
                self.focus = Some(Hit::Field(id));
                fx.push(Effect::Redraw);
            }
            UiEvent::Tick(dt) => {
                let more = self.scroll.step(dt) | self.panel.scroll.step(dt) | self.drag_on(dt, ctx);
                fx.extend([Effect::Animate(more), Effect::Redraw]);
            }
            UiEvent::Later => self.tick(fx),
            UiEvent::Hidden(true) => fx.push(Effect::Later(0)),
            UiEvent::Hidden(false) => {
                self.tick(fx);
                self.wake(fx);
                fx.push(Effect::Redraw);
            }
            UiEvent::Told { message, number } if message == self.changed && number != std::process::id() as usize => {
                self.read();
                self.read_linked(ctx.hwnd);
                fx.push(Effect::Redraw);
            }
            UiEvent::Told { message, number } if message == self.show => {
                let day = (number / 4) as i64;
                if matches!(self.over, Over::None) {
                    self.go(if day == 0 { self.day } else { day });
                    match number % 4 {
                        NEW => self.new_event(self.day, self.next_hour(), 60, fx),
                        TASKS => self.begin_task(fx),
                        _ => {}
                    }
                }
                fx.push(Effect::Redraw);
            }
            UiEvent::WorkerWake(LINKED_READ) => {
                let new = self.linked.lock().ok().and_then(|mut l| l.take());
                if let Some(new) = new {
                    self.data.put_linked(new);
                    self.other_events();
                    fx.push(Effect::Redraw);
                }
            }
            UiEvent::WorkerWake(files::FILE_DONE) => {
                self.file_done(fx);
                self.wake(fx);
                fx.push(Effect::Redraw);
            }
            UiEvent::ThemeChanged => {
                // Other settings of Windows come with the same message.
                self.week_start = when::week_start();
                self.again();
            }
            _ => {}
        }
        // Something was said, or the minute is over.
        if matches!(ev, UiEvent::Later | UiEvent::PointerDown { .. } | UiEvent::PointerUp { .. } | UiEvent::KeyDown { .. }) {
            self.wake(fx);
        }
    }

    fn on_paint(&mut self, dc: &DrawCtx, ctx: &WindowCtx) {
        let body = self.body(ctx);
        let (list, high) = tasks::seen(self, ctx.size);
        self.panel.scroll.set_bounds(list, high);
        if self.by_hours() {
            let at = hours::places(self, body);
            self.scroll.set_bounds(at.hours, hours::high(self));
            if std::mem::take(&mut self.morning) {
                let seen = at.hours.h / self.hour * 60.0;
                let now = self.minute as f32;
                let today = (at.first..at.first + i64::from(at.days)).contains(&self.today);
                let top = if today && now > 480.0 + seen * 0.8 { now - seen * 0.5 } else if today { now.min(540.0) - 60.0 } else { 480.0 };
                self.scroll.jump_y(top.max(0.0) * self.hour / 60.0);
            }
            if let Some(minute) = self.see.take() {
                self.scroll.jump_y((minute as f32 / 60.0 * self.hour - at.hours.h * 0.3).max(0.0));
            }
        }
        let covered = !matches!(self.over, Over::None) || self.drag.as_ref().is_some_and(|d| d.on);
        let mut p = Painter::new(dc, &ctx.theme, self.pointer, covered);
        dc.draw_indigo_mica_bg(Rect::new(0.0, 0.0, ctx.size.w, ctx.size.h), &ctx.theme);
        if body.x > 0.0 {
            side::draw(&mut p, self, Rect::new(0.0, top::STRIP, side::WIDE, ctx.size.h - top::STRIP));
        }
        top::draw(&mut p, self, ctx.size);
        tasks::draw(&mut p, self, ctx.size);
        match self.view {
            View::Month => month::draw(&mut p, self, body),
            View::Year => year::draw(&mut p, self, body),
            View::Day | View::Week => hours::draw(&mut p, self, body),
        }
        top::toast(&mut p, self, ctx.size);
        form::draw(&mut p, self, ctx.size);
        drag::draw(&p, self, body, ctx.size);
        if self.keyboard && !matches!(self.focus, Some(Hit::Field(_))) {
            p.ring(self.focus);
        }
        let Painter { hits, layer, .. } = p;
        (self.hits, self.layer) = (hits, layer);
    }

    fn fields(&self, ctx: &WindowCtx) -> Vec<Field> {
        form::fields(self, ctx.size, &ctx.theme)
    }

    fn spoken(&self, ctx: &WindowCtx) -> Vec<Item> {
        let role = |h: Hit| match (h, &self.over) {
            (Hit::View(v), _) => Role::Choice(v == self.view),
            (Hit::SmallDay(d) | Hit::Day(d) | Hit::YearDay(d), _) => Role::Choice(d == self.day),
            (Hit::ShowCalendar(i), _) => Role::Switch(self.data.calendars.get(i).is_some_and(|c| c.shown)),
            (Hit::AllDay, Over::Form(f)) => Role::Switch(f.draft.all_day),
            (Hit::Remind(i), Over::Form(f)) => Role::Switch(f.draft.remind[i]),
            (Hit::Color(i), Over::Calendar(c)) => Role::Choice(form::COLORS[i] == c.color),
            (Hit::Tasks, _) => Role::Switch(self.tasks_open(ctx.size)),
            (Hit::Done(i), _) => Role::Switch(self.times.get(i).and_then(|t| self.data.task(t.of)).is_some_and(|t| t.done)),
            (Hit::Planned, Over::Task(f)) => Role::Switch(f.draft.start.is_some()),
            (Hit::Kind(k), Over::Form(f)) => Role::Choice((k == Kind::Focus) == f.draft.focus && k != Kind::Task),
            (Hit::Kind(k), Over::Task(_)) => Role::Choice(k == Kind::Task),
            (Hit::Tick(i), _) => Role::Switch(self.data.tasks.get(i).is_some_and(|t| t.done)),
            (Hit::List(list), Over::Task(f)) => Role::Choice(list == f.draft.list),
            (Hit::List(list), _) => Role::Choice(list == self.panel.list),
            (Hit::Length(i), Over::Task(f)) => Role::Choice(form::LENGTHS[i] == i64::from(f.draft.minutes)),
            (Hit::Choose(line), Over::Import(_)) => Role::Choice(self.goes_to(line)),
            (Hit::High, Over::Task(f)) => Role::Switch(f.draft.high),
            _ => Role::Button,
        };
        // Text fields speak for themselves.
        let all = self.hits[self.layer.min(self.hits.len())..].iter().filter(|(_, h)| !matches!(h, Hit::Field(_) | Hit::Outside | Hit::End(_)));
        all.map(|(r, h)| {
            let mut item = Item::new(id_of(h), role(*h), [r.x, r.y, r.right(), r.bottom()]).named(&h.name());
            let task = match h {
                Hit::Tick(i) => self.data.tasks.get(*i),
                Hit::Done(i) => self.times.get(*i).and_then(|t| self.data.task(t.of)),
                _ => None,
            };
            if let Some(t) = task {
                item.name.clone_from(&t.title);
            }
            item.focused = self.focus == Some(*h);
            item
        })
        .collect()
    }
}

/// Asks the window that is already open to show a day. Its number: four times the day, and `NEW` or `TASKS`.
fn show_message() -> u32 {
    // SAFETY: a constant name.
    unsafe { RegisterWindowMessageW(w!("AetherRS.CalendarShow")) }
}

/// The form of a new event.
const NEW: usize = 1;
/// "Add a task".
const TASKS: usize = 2;

/// `--day=2026-12-31`, `--new`, `--tasks`
pub fn run() -> i32 {
    let mut day = None;
    let mut first = 0;
    for a in std::env::args().skip(1) {
        if let Some(d) = a.strip_prefix("--day=") {
            let p: Vec<i32> = d.split('-').filter_map(|p| p.parse().ok()).collect();
            if let [y @ 1970..=2199, m @ 1..=12, d @ 1..=31] = p[..] {
                day = Some(CalDate::new(y, m as u8, d as u8).to_epoch_days());
            }
        }
        first = match a.as_str() {
            "--new" => NEW,
            "--tasks" => TASKS,
            _ => first,
        };
    }
    let ask = day.unwrap_or(0) as usize * 4 + first;
    let class = to_wide_z(CLASS);
    // SAFETY: a window of our own class; the class name ends with a zero.
    unsafe {
        if let Ok(open) = FindWindowW(pcw(&class), PCWSTR::null()) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            let _ = PostMessageW(Some(open), show_message(), WPARAM(ask), LPARAM(0));
            return 0;
        }
    }
    let mut cfg = WindowConfig::new(CLASS, tr("Calendar"));
    cfg.persist_key = Some("CalendarWindow".into());
    (cfg.min_width, cfg.min_height) = (720, 520);
    match run_window(cfg, App::new(day, first)) {
        Ok(()) => 0,
        Err(e) => {
            aether_core::log::log(&format!("calendar: no window: {e}"));
            1
        }
    }
}
