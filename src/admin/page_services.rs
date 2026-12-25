//! The Services page.

use super::data::{self, ServiceRow, StartType};
use super::services::{self as sv, Change, Details};
use super::ui::{Ask, News, Tool, Ui};
use super::{rgba, Rect};
use std::sync::mpsc::{channel, Receiver};

const ROWS: u32 = 1000;
const ALL: u32 = 1;
const RUNNING: u32 = 2;
const STOPPED: u32 = 3;
const START: u32 = 10;
const STOP: u32 = 11;
const RESTART: u32 = 12;
const PAUSE: u32 = 13;
const AUTO: u32 = 14;
const LATER: u32 = 15;
const MANUAL: u32 = 16;
const OFF: u32 = 17;
const SHOW: u32 = 18;
const UNDO: u32 = 19;
const ADMIN: u32 = 20;
const COPY_NAME: u32 = 21;
const COPY_CMD: u32 = 22;

enum Work {
    List(Vec<ServiceRow>),
    About(Box<Result<Details, String>>),
    Done(String, Result<(), String>),
}

#[derive(Default)]
pub struct Page {
    news: Option<News>,
    all: Vec<ServiceRow>,
    find: String,
    only: u32,
    chosen: Option<String>,
    about: Option<Result<Details, String>>,
    work: Vec<Receiver<Work>>,
    busy: bool,
    said: String,
    denied: bool,
    changed: Vec<Change>,
}

/// The services a search leaves: by shown name, name, or program.
pub fn found<'a>(all: &'a [ServiceRow], find: &str, only: u32) -> Vec<&'a ServiceRow> {
    let f = find.to_lowercase();
    all.iter()
        .filter(|s| match only {
            RUNNING => s.running,
            STOPPED => !s.running,
            _ => true,
        })
        .filter(|s| f.is_empty() || s.display.to_lowercase().contains(&f) || s.name.to_lowercase().contains(&f))
        .collect()
}

fn starts(kind: u32, late: bool) -> &'static str {
    match (kind, late) {
        (2, false) => "Automatic",
        (2, true) => "Automatic (Delayed Start)",
        (3, _) => "Manual",
        (4, _) => "Disabled",
        _ => "Boot / System",
    }
}

impl Page {
    fn run(&mut self, f: impl FnOnce() -> Work + Send + 'static) {
        let (tx, rx) = channel();
        self.work.push(rx);
        let news = self.news;
        std::thread::spawn(move || {
            if tx.send(f()).is_ok() {
                news.into_iter().for_each(News::tell);
            }
        });
    }
    fn list(&mut self) {
        self.changed = sv::changes(&sv::changes_file());
        self.run(|| Work::List(data::list_services()));
    }
    fn look(&mut self) {
        self.about = None;
        if let Some(n) = self.chosen.clone() {
            self.run(move || Work::About(Box::new(sv::details(&n))));
        }
    }
    /// Something that changes a service. `said` is shown when it worked.
    fn change(&mut self, said: String, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
        if self.busy {
            return;
        }
        (self.busy, self.denied) = (true, false);
        self.said = "Working\u{2026}".into();
        self.run(move || Work::Done(said, f()));
    }
    fn set(&mut self, n: String, kind: StartType, late: bool) {
        self.change(format!("Changed: {n}. Undo takes it back."), move || sv::set_start(&n, kind, late, &sv::changes_file()).map(drop));
    }
}

impl Tool for Page {
    fn open(&mut self, news: News) {
        self.news = Some(news);
        self.said.clear();
        self.list();
        self.look();
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect) {
        let mut x = r.left;
        for (label, id) in [("All", ALL), ("Running", RUNNING), ("Stopped", STOPPED)] {
            x = ui.button(label, x, r.top, id, self.only.max(ALL) == id);
        }
        ui.find(x + 4.0, r.right, r.top, "Type to find a service");
        let top = r.top + 38.0;
        let split = r.left + ((r.right - r.left) * 0.52).max(260.0);
        let list = Rect { left: r.left, top, right: split - 8.0, bottom: r.bottom };
        let shown = found(&self.all, &self.find, self.only);
        if shown.is_empty() {
            ui.note(list, if self.all.is_empty() { "Reading\u{2026}" } else { "Nothing found" });
        }
        ui.c.set_clip(Some(list));
        let at = shown.iter().position(|s| Some(&s.name) == self.chosen.as_ref());
        for (i, q) in ui.rows(list, shown.len(), at, ROWS) {
            let s = shown[i];
            let dot = if s.running { rgba(62, 178, 96, 1.0) } else { rgba(140, 146, 158, 0.8) };
            ui.two(q, dot, &s.display, &s.name, s.state, true);
        }
        ui.c.set_clip(None);

        let mut p = ui.page(Rect { left: split, top, ..r });
        match &self.about {
            None if self.chosen.is_none() => ui.long(&mut p, "Choose a service to see what it does and who needs it.", false),
            None => ui.long(&mut p, "Reading\u{2026}", false),
            Some(Err(e)) => ui.long(&mut p, e, false),
            Some(Ok(d)) => {
                ui.title(&mut p, &d.display);
                if !d.about.is_empty() {
                    ui.long(&mut p, &d.about, true);
                }
                let on = d.state == 4;
                let mut b: Vec<(&str, u32, bool)> = Vec::new();
                if d.state == 1 && d.start != 4 {
                    b.push(("Start", START, false));
                }
                if !sv::vital(&d.name) && on && d.can_stop {
                    b.extend([("Restart", RESTART, false), ("Stop", STOP, false)]);
                }
                if d.can_pause {
                    b.push((if d.state == 7 { "Continue" } else { "Pause" }, PAUSE, false));
                }
                if d.program.is_file() {
                    b.push(("Show the program", SHOW, false));
                }
                p.y = ui.buttons(p.r.left, p.r.right, p.y, &b) + 4.0;
                if self.denied {
                    p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Open as administrator", ADMIN, true)]) + 4.0;
                }
                if sv::vital(&d.name) {
                    ui.long(&mut p, "Windows can't do without this service, so it can't be stopped here.", false);
                }
                ui.fact(&mut p, "Startup type", starts(d.start, d.late), false);
                if (2..=4).contains(&d.start) && !sv::vital(&d.name) {
                    let k = (d.start, d.late);
                    p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Automatic", AUTO, k == (2, false)), ("Automatic (Delayed)", LATER, k == (2, true)), ("Manual", MANUAL, d.start == 3), ("Disabled", OFF, d.start == 4)]) + 6.0;
                }
                if let Some(c) = self.changed.iter().find(|c| c.name == d.name && c.after == (d.start, d.late)) {
                    let before = starts(c.before.0, c.before.1);
                    ui.fact(&mut p, "Changed here. Before, it started", before, false);
                    p.y = ui.buttons(p.r.left, p.r.right, p.y, &[("Undo", UNDO, false)]) + 6.0;
                }
                let by: Vec<String> = d.needed_by.iter().map(|n| if n.2 { n.1.clone() } else { format!("{} (-)", n.1) }).collect();
                ui.fact(&mut p, "Needed by", &by.join("\n"), true);
                ui.fact(&mut p, "It needs", &d.needs.join(", "), true);
                ui.fact(&mut p, "Name", &d.name, true);
                ui.fact(&mut p, "Account", &d.account, true);
                ui.fact(&mut p, "Command", &d.command, true);
                if let Some(s) = self.all.iter().find(|s| s.name == d.name && s.pid != 0) {
                    ui.fact(&mut p, "Process number", &s.pid.to_string(), true);
                }
            }
        }
        ui.page_end(p);
    }

    fn menu(&self) -> Vec<(&'static str, u32, bool)> {
        let Some(s) = self.chosen.as_ref().and_then(|n| self.all.iter().find(|s| s.name == *n)) else { return Vec::new() };
        let free = !sv::vital(&s.name);
        vec![
            ("Start", START, s.state == "Stopped"),
            ("Stop", STOP, free && s.state == "Running"),
            ("Restart", RESTART, free && s.state == "Running"),
            ("Show the program", SHOW, true),
            ("Copy service name", COPY_NAME, true),
            ("Copy command", COPY_CMD, self.about.as_ref().is_some_and(|r| r.is_ok())),
        ]
    }

    fn click(&mut self, id: u32) -> Ask {
        if id >= ROWS {
            self.chosen = found(&self.all, &self.find, self.only).get((id - ROWS) as usize).map(|s| s.name.clone());
            self.said.clear();
            self.denied = false;
            self.look();
            return Ask::Nothing;
        }
        if (ALL..=STOPPED).contains(&id) {
            self.only = id;
            return Ask::Nothing;
        }
        let Some(Ok(d)) = self.about.clone() else { return Ask::Nothing };
        let n = d.name.clone();
        match id {
            START => self.change(format!("Started: {}", d.display), move || sv::start(&n)),
            STOP | RESTART => {
                let also: Vec<&str> = d.needed_by.iter().filter(|x| x.2).map(|x| x.1.as_str()).collect();
                if also.is_empty() && id == RESTART {
                    return self.answer(id, "");
                }
                let mut text = if id == STOP { "It stays stopped until it is started again.".to_string() } else { "It is started again right away.".to_string() };
                if !also.is_empty() {
                    text = format!("{}\n\n{}\n{}", crate::lang::tr(&text), crate::lang::tr("These services need it and stop as well:"), also.join("\n"));
                }
                return Ask::Sure(format!("{}: {}", crate::lang::tr(if id == STOP { "Stop" } else { "Restart" }), d.display), text, id);
            }
            PAUSE => {
                let on = d.state != 7;
                self.change(d.display.clone(), move || sv::pause(&n, on));
            }
            AUTO => self.set(n, StartType::Auto, false),
            LATER => self.set(n, StartType::Auto, true),
            MANUAL => self.set(n, StartType::Manual, false),
            OFF => return Ask::Sure(format!("{}: {}", crate::lang::tr("Never start"), d.display), "Programs that need this service may stop working. Undo brings it back.".into(), OFF),
            SHOW => return Ask::Show(d.program),
            COPY_NAME => return Ask::Copy(d.name),
            COPY_CMD => return Ask::Copy(d.command),
            UNDO => {
                if let Some(c) = self.changed.iter().find(|c| c.name == n && c.after == (d.start, d.late)).cloned() {
                    self.change("Back to how it was before".into(), move || sv::undo(&c));
                }
            }
            ADMIN => return Ask::Admin,
            _ => {}
        }
        Ask::Nothing
    }

    fn answer(&mut self, id: u32, _text: &str) -> Ask {
        let Some(Ok(d)) = self.about.clone() else { return Ask::Nothing };
        let n = d.name;
        match id {
            STOP => self.change(format!("Stopped: {}", d.display), move || sv::stop(&n).map(drop)),
            RESTART => self.change(format!("Started again: {}", d.display), move || sv::restart(&n)),
            OFF => self.set(n, StartType::Disabled, false),
            _ => {}
        }
        Ask::Nothing
    }

    fn news(&mut self) {
        let mut got = Vec::new();
        self.work.retain(|rx| match rx.try_recv() {
            Ok(w) => {
                got.push(w);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for w in got {
            match w {
                Work::List(l) => self.all = l,
                // Another service was chosen meanwhile: its own answer is on the way.
                Work::About(a) => {
                    if a.as_ref().as_ref().map_or(true, |d| Some(&d.name) == self.chosen.as_ref()) {
                        self.about = Some(*a);
                    }
                }
                Work::Done(said, r) => {
                    self.busy = false;
                    self.denied = matches!(&r, Err(e) if e.contains("administrator"));
                    self.said = r.map_or_else(|e| e, |()| said);
                    self.list();
                    self.look();
                }
            }
        }
    }

    fn typed(&mut self, text: &str) -> bool {
        self.find = text.to_string();
        true
    }

    fn step(&mut self, by: i32) {
        let l = found(&self.all, &self.find, self.only);
        let at = l.iter().position(|s| Some(&s.name) == self.chosen.as_ref());
        let to = at.map_or(0, |a| (a as i64 + i64::from(by)).clamp(0, l.len() as i64 - 1) as usize);
        if let Some(n) = l.get(to).map(|s| s.name.clone()) {
            self.chosen = Some(n);
            self.look();
        }
    }

    fn list(&self) -> String {
        self.only.to_string()
    }

    fn status(&self) -> String {
        if !self.said.is_empty() {
            return self.said.clone();
        }
        format!("{} services ({} running)", self.all.len(), self.all.iter().filter(|s| s.running).count())
    }
}
