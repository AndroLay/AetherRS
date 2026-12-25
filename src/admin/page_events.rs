//! The Event Viewer page.

use super::events::{self as ev, Event, Level, Wish};
use super::ui::{Ask, News, Tool, Ui};
use super::{rgba, Color, Rect};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const ROWS: u32 = 1000;
const LOGS: [&str; 3] = ["System", "Application", "Security"];
const MORE: u32 = 5;
const LEVELS: [(&str, u32, Option<Level>); 4] = [
    ("Everything", 10, None),
    ("Warnings", 11, Some(Level::Warning)),
    ("Errors", 12, Some(Level::Error)),
    ("Critical", 13, Some(Level::Critical)),
];
const TIMES: [(&str, u32, Option<u32>); 4] = [("1 hour", 20, Some(1)), ("24 hours", 21, Some(24)), ("7 days", 22, Some(168)), ("Any time", 23, None)];
const GROUP: u32 = 30;
const AROUND: u32 = 31;
const COPY: u32 = 32;
const SAVE: u32 = 33;
const BACK: u32 = 34;
const ADMIN: u32 = 35;
const FILTER_SRC: u32 = 36;
const CLEAR_SRC: u32 = 37;
/// The bars of the time line.
const BARS: u32 = 500;
const BAR_COUNT: usize = 60;
/// More could not be read by anyone; the filters lead further.
const MOST: usize = 2000;

pub struct Page {
    news: Option<News>,
    log: String,
    level: Option<Level>,
    hours: Option<u32>,
    group: bool,
    source_filter: Option<String>,
    find: String,
    all: Vec<Event>,
    list: Vec<(Event, usize)>,
    error: Option<String>,
    /// Shown instead of the list: which log to open.
    logs: Option<Vec<String>>,
    /// The moment whose surroundings are shown.
    moment: Option<String>,
    chosen: Option<usize>,
    reading: bool,
    /// Counts the readings: an older one stops and is not shown.
    turn: Arc<AtomicU64>,
    work: Option<Receiver<Result<Vec<Event>, String>>>,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            news: None,
            log: "System".into(),
            level: Some(Level::Warning),
            hours: Some(168),
            group: true,
            source_filter: None,
            find: String::new(),
            all: Vec::new(),
            list: Vec::new(),
            error: None,
            logs: None,
            moment: None,
            chosen: None,
            reading: false,
            turn: Arc::default(),
            work: None,
        }
    }
}

/// The events a search leaves. A number looks for that event number.
pub fn found<'a>(all: &'a [(Event, usize)], find: &str) -> Vec<&'a (Event, usize)> {
    let f = find.trim().to_lowercase();
    let id = f.parse::<u32>().ok();
    all.iter()
        .filter(|(e, _)| f.is_empty() || id == Some(e.id) || e.source.to_lowercase().contains(&f) || e.message.to_lowercase().contains(&f))
        .collect()
}

/// A time as people here read it.
pub fn local(time: &str) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let n = |a: usize, b: usize| time.get(a..b).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
    let utc = SYSTEMTIME { wYear: n(0, 4), wMonth: n(5, 7), wDay: n(8, 10), wHour: n(11, 13), wMinute: n(14, 16), wSecond: n(17, 19), ..Default::default() };
    let mut t = SYSTEMTIME::default();
    // SAFETY: both structures live for the call.
    match unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut t) } {
        Ok(()) => format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond),
        Err(_) => time.to_string(),
    }
}

/// Seconds since 1970 of a time as Windows writes it into events.
pub fn seconds(time: &str) -> Option<i64> {
    let n = |a: usize, b: usize| time.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Days since 1970, with the year beginning in March.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

/// The events over time: how many are in each part, the most serious of them, and the first one in the list.
pub fn bars(times: &[(i64, Level)], count: usize) -> Vec<(usize, Level, usize)> {
    let rank = |l: Level| match l {
        Level::Critical => 0,
        Level::Error => 1,
        Level::Warning => 2,
        Level::Info => 3,
        Level::Detail => 4,
    };
    let mut out = vec![(0, Level::Detail, 0); count];
    let (Some(from), Some(to)) = (times.iter().map(|t| t.0).min(), times.iter().map(|t| t.0).max()) else { return out };
    for (i, (t, l)) in times.iter().enumerate() {
        let b = &mut out[((t - from) as f64 / (to - from + 1) as f64 * count as f64) as usize];
        if b.0 == 0 || rank(*l) < rank(b.1) {
            (b.1, b.2) = (*l, i);
        }
        b.0 += 1;
    }
    out
}

/// One line of a table other programs can open.
pub fn csv(e: &Event) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    format!("{},{},{},{},{},{}\r\n", q(&local(&e.time)), q(e.level.label()), q(&e.source), e.id, q(&e.log), q(&e.message))
}

fn color(l: Level) -> Color {
    match l {
        Level::Critical => rgba(200, 44, 60, 1.0),
        Level::Error => rgba(226, 88, 80, 1.0),
        Level::Warning => rgba(230, 166, 50, 1.0),
        Level::Info => rgba(74, 134, 222, 0.9),
        Level::Detail => rgba(140, 146, 158, 0.8),
    }
}

impl Page {
    fn read(&mut self) {
        let turn = self.turn.fetch_add(1, Ordering::SeqCst) + 1;
        let (now, news) = (Arc::clone(&self.turn), self.news);
        let (log, moment) = (self.log.clone(), self.moment.clone());
        let wish = Wish { level: self.level, hours: self.hours, ..Default::default() };
        let (tx, rx) = channel();
        self.work = Some(rx);
        (self.reading, self.chosen, self.error) = (true, None, None);
        self.all.clear();
        self.list.clear();
        std::thread::spawn(move || {
            let goes_on = || now.load(Ordering::SeqCst) == turn;
            let r = match moment {
                Some(t) => Ok(ev::around(&t, 5, &goes_on)),
                None => ev::read(&log, &wish, MOST, &goes_on),
            };
            if goes_on() && tx.send(r).is_ok() {
                news.into_iter().for_each(News::tell);
            }
        });
    }
    /// The list as it is shown: every event, or repeated ones as one, optionally filtered by source.
    fn arrange(&mut self) {
        let base = if self.group && self.moment.is_none() { ev::together(&self.all) } else { self.all.iter().map(|e| (e.clone(), 1)).collect() };
        self.list = match &self.source_filter {
            Some(src) => base.into_iter().filter(|(e, _)| e.source.eq_ignore_ascii_case(src)).collect(),
            None => base,
        };
    }
    fn logs_found(&self) -> Vec<String> {
        let f = self.find.to_lowercase();
        self.logs.iter().flatten().filter(|l| l.to_lowercase().contains(&f)).cloned().collect()
    }
    fn at(&self) -> Option<Event> {
        found(&self.list, &self.find).get(self.chosen?).map(|e| e.0.clone())
    }
}

impl Tool for Page {
    fn open(&mut self, news: News) {
        self.news = Some(news);
        self.read();
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let mut y = r.top;
        if let Some(t) = &self.moment {
            let x = ui.button("Back", r.left, y, BACK, false);
            let line = format!("5 minutes before and after {}", local(t));
            ui.note(Rect { left: x - 8.0, top: y - 8.0, right: r.right, bottom: y + 28.0 }, &line);
            y += 36.0;
        } else {
            let mut b: Vec<(&str, u32, bool)> = LOGS.iter().enumerate().map(|(i, l)| (*l, 1 + i as u32, self.logs.is_none() && self.log == *l)).collect();
            b.push(("More logs", MORE, self.logs.is_some() || !LOGS.contains(&self.log.as_str())));
            b.push(("", 0, false));
            b.extend(LEVELS.iter().map(|(l, id, v)| (*l, *id, self.level == *v)));
            b.push(("", 0, false));
            b.extend(TIMES.iter().map(|(l, id, v)| (*l, *id, self.hours == *v)));
            b.push(("", 0, false));
            b.push(("Repeated as one", GROUP, self.group));
            if self.source_filter.is_some() {
                b.push(("Clear source filter", CLEAR_SRC, true));
            }
            y = ui.buttons(r.left, r.right, y, &b);
        }
        ui.find(r.left, r.right, y, if self.logs.is_some() { "Type to find a log" } else { "Type to search: words, a source, or an event number" });
        y += 36.0;
        let split = r.left + ((r.right - r.left) * 0.56).max(280.0);
        let list = Rect { left: r.left, top: y, right: split - 8.0, bottom: r.bottom };
        if self.logs.is_some() {
            let l = self.logs_found();
            ui.c.set_clip(Some(list));
            for (i, q) in ui.rows(list, l.len(), l.iter().position(|x| *x == self.log), ROWS) {
                let (group, name) = l[i].split_once('/').unwrap_or((l[i].as_str(), ""));
                ui.two(q, color(Level::Detail), group, name, "", true);
            }
            ui.c.set_clip(None);
            let mut p = ui.page(Rect { left: split, top: y, ..r });
            ui.long(&mut p, "Windows and its parts keep their own logs. Most of them are only of interest when something specific is looked for.", false);
            return ui.page_end(p);
        }
        let shown = found(&self.list, &self.find);
        if let Some(e) = &self.error {
            ui.note(list, e);
            if e.contains("administrator") {
                ui.button("Open as administrator", list.left + 16.0, list.top + 44.0, ADMIN, true);
            }
        } else if shown.is_empty() {
            ui.note(list, if self.reading { "Reading\u{2026}" } else { "Nothing found. That is good news when looking for errors." });
        }
        let mut list = list;
        if shown.len() > 4 {
            // When it happened, at a glance. A click goes to the most serious one of that time.
            let times: Vec<(i64, Level)> = shown.iter().map(|(e, _)| (seconds(&e.time).unwrap_or(0), e.level)).collect();
            let all = bars(&times, BAR_COUNT);
            let most = all.iter().map(|b| b.0).max().unwrap_or(1).max(1) as f32;
            let (high, w) = (30.0, (list.right - list.left - 8.0) / BAR_COUNT as f32);
            for (i, (n, level, _)) in all.iter().enumerate() {
                let x = list.left + 2.0 + i as f32 * w;
                let q = Rect { left: x, top: y, right: x + w - 1.5, bottom: y + high };
                if *n == 0 {
                    ui.c.fill(Rect { top: q.bottom - 1.5, ..q }, 0.0, ui.line);
                    continue;
                }
                // The root lets a single event be seen beside a hundred.
                ui.c.fill(Rect { top: q.bottom - (*n as f32 / most).sqrt().max(0.12) * high, ..q }, 1.5, color(*level));
                ui.hits.push((q, BARS + i as u32));
            }
            list.top += high + 8.0;
        }
        ui.c.set_clip(Some(list));
        let mark = self.moment.as_ref();
        for (i, q) in ui.rows(list, shown.len(), self.chosen, ROWS) {
            let (e, n) = shown[i];
            let first = e.message.lines().next().unwrap_or("");
            let source = e.source.strip_prefix("Microsoft-Windows-").unwrap_or(&e.source);
            let title = if *n > 1 { format!("{source}  {}  \u{d7}{n}", e.id) } else { format!("{source}  {}", e.id) };
            if mark == Some(&e.time) {
                ui.c.stroke(q, 6.0, ui.accent, 1.4);
            }
            ui.two(q, color(e.level), &title, first, &local(&e.time), true);
        }
        ui.c.set_clip(None);
        let mut p = ui.page(Rect { left: split, top: y, ..r });
        match self.chosen.and_then(|i| shown.get(i)) {
            None => ui.long(&mut p, "Choose an event to read all of it.", false),
            Some((e, n)) => {
                ui.title(&mut p, &format!("{} {}", e.source, e.id));
                let mut b = vec![("Copy", COPY, false), ("Filter by source", FILTER_SRC, false), ("Save the list", SAVE, false)];
                if self.moment.is_none() {
                    b.insert(0, ("What else happened then?", AROUND, true));
                }
                p.y = ui.buttons(p.r.left, p.r.right, p.y, &b) + 6.0;
                ui.long(&mut p, &e.message, true);
                ui.fact(&mut p, "Level", e.level.label(), false);
                ui.fact(&mut p, "Source", &e.source, true);
                ui.fact(&mut p, "Event ID", &e.id.to_string(), true);
                ui.fact(&mut p, "Time", &local(&e.time), true);
                if *n > 1 {
                    ui.fact(&mut p, "Occurrences", &format!("{n} times in this list"), false);
                }
                ui.fact(&mut p, "Log", &e.log, true);
            }
        }
        ui.page_end(p);
    }

    fn menu(&self) -> Vec<(&'static str, u32, bool)> {
        if self.logs.is_some() || self.chosen.is_none() {
            return Vec::new();
        }
        vec![
            ("Copy", COPY, true),
            ("Filter by source", FILTER_SRC, true),
            ("What else happened then?", AROUND, self.moment.is_none()),
        ]
    }

    fn click(&mut self, id: u32) -> Ask {
        if id >= ROWS {
            let i = (id - ROWS) as usize;
            if self.logs.is_some() {
                if let Some(l) = self.logs_found().get(i).cloned() {
                    (self.log, self.logs) = (l, None);
                    self.find.clear();
                    // Small logs rarely have errors: show everything first.
                    (self.level, self.hours) = (None, None);
                    self.read();
                }
            } else {
                self.chosen = Some(i);
            }
            return Ask::Nothing;
        }
        if let Some(b) = id.checked_sub(BARS).map(|b| b as usize).filter(|b| *b < BAR_COUNT) {
            let times: Vec<(i64, Level)> = found(&self.list, &self.find).iter().map(|(e, _)| (seconds(&e.time).unwrap_or(0), e.level)).collect();
            self.chosen = bars(&times, BAR_COUNT).get(b).filter(|b| b.0 > 0).map(|b| b.2);
            return Ask::Nothing;
        }
        if let Some(l) = id.checked_sub(1).and_then(|i| LOGS.get(i as usize)) {
            (self.log, self.logs) = ((*l).into(), None);
            self.read();
        } else if let Some(l) = LEVELS.iter().find(|l| l.1 == id) {
            self.level = l.2;
            self.read();
        } else if let Some(t) = TIMES.iter().find(|t| t.1 == id) {
            self.hours = t.2;
            self.read();
        }
        match id {
            MORE => {
                self.logs = if self.logs.is_some() { None } else { Some(ev::logs()) };
                self.find.clear();
            }
            GROUP => {
                (self.group, self.chosen) = (!self.group, None);
                self.arrange();
            }
            FILTER_SRC => {
                if let Some(e) = self.at() {
                    self.source_filter = Some(e.source);
                    self.chosen = None;
                    self.arrange();
                }
            }
            CLEAR_SRC => {
                self.source_filter = None;
                self.chosen = None;
                self.arrange();
            }
            AROUND => {
                if let Some(e) = self.at() {
                    self.moment = Some(e.time);
                    self.find.clear();
                    self.read();
                }
            }
            BACK => {
                self.moment = None;
                self.read();
            }
            COPY => {
                if let Some(e) = self.at() {
                    return Ask::Copy(format!("{}  {}  {} {}\r\n{}", local(&e.time), e.level.label(), e.source, e.id, e.message.replace('\n', "\r\n")));
                }
            }
            SAVE => {
                let mut t = String::from("\u{feff}Time,Kind,Source,Number,Log,Message\r\n");
                found(&self.list, &self.find).iter().for_each(|e| t += &csv(&e.0));
                return Ask::Save("Events.csv".into(), t);
            }
            ADMIN => return Ask::Admin,
            _ => {}
        }
        Ask::Nothing
    }

    fn answer(&mut self, _id: u32, _text: &str) -> Ask {
        Ask::Nothing
    }

    fn news(&mut self) {
        if let Some(r) = self.work.as_ref().and_then(|w| w.try_recv().ok()) {
            (self.reading, self.work) = (false, None);
            match r {
                Ok(l) => {
                    self.chosen = self.moment.as_ref().and_then(|t| l.iter().position(|e| e.time == *t));
                    self.all = l;
                    self.arrange();
                }
                Err(e) => self.error = Some(e),
            }
        }
    }

    fn typed(&mut self, text: &str) -> bool {
        self.find = text.to_string();
        self.chosen = None;
        true
    }

    fn list(&self) -> String {
        format!("{} {:?} {:?} {} {:?} {}", self.log, self.level, self.hours, self.group, self.moment, self.logs.is_some())
    }

    fn forgets(&self, id: u32) -> bool {
        self.find.is_empty() && matches!(id, MORE | AROUND | ROWS..)
    }

    fn step(&mut self, by: i32) {
        let n = found(&self.list, &self.find).len() as i64;
        if n > 0 && self.logs.is_none() {
            self.chosen = Some(self.chosen.map_or(0, |c| (c as i64 + i64::from(by)).clamp(0, n - 1)) as usize);
        }
    }

    fn status(&self) -> String {
        if self.reading { "Reading\u{2026}".into() } else { format!("{} events", self.all.len()) }
    }
}
