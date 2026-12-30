//! Calendar files of other programs: events come in from one, and all of the person's own go out as one.
//!
//! The dialogs of Windows run on a thread of their own. They handle messages while they are open, and this window must not
//! get any in the middle of an event.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use aether_core::lang::tr;
use aether_core::local_time::{ahead, now};
use aether_ical::Entry;
use aether_shell_core::agenda::{new_id, Calendar, LINKED};
use aether_shell_core::media::img::{open_multi_files_dialog, save_file_dialog};
use aether_ui::{ButtonKind, FontSpec, Rect, Size};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::form::{buttons, head, middle, Over, COLORS};
use super::paint::{Hit, Painter};
use super::{App, Effects, Undo};

/// The thread of a dialog has something to say.
pub const FILE_DONE: u32 = 2;
const KIND: (&str, &str) = ("iCalendar (*.ics)", "*.ics");
/// More than any calendar needs.
const LARGEST: u64 = 32 << 20;

/// What a thread leaves for the window.
pub enum Done {
    Read { name: String, entries: Vec<Entry> },
    Said(&'static str),
}

/// Events on their way in.
pub struct Import {
    /// Of the file.
    name: String,
    entries: Vec<Entry>,
    /// So many of the file are in the calendar already.
    there: usize,
    /// The calendar they go to. None = a new one with the name of the file.
    pub into: Option<String>,
}

/// Makes the events of a file ready to be kept here: only those that aren't here yet, each with a name of its own.
fn new_ones(entries: Vec<Entry>, here: impl Fn(&str) -> bool) -> (Vec<Entry>, usize) {
    let all = entries.len();
    let mut names = std::collections::HashSet::new();
    let new: Vec<Entry> = entries
        .into_iter()
        .filter(|e| e.uid.is_empty() || !here(&e.uid))
        .map(|e| {
            let mut e = e.moved_here(&ahead);
            // A changed time of a series has the name of the series.
            if e.uid.is_empty() || !names.insert(e.uid.clone()) {
                e.uid = new_id();
            }
            e
        })
        .collect();
    let there = all - new.len();
    (new, there)
}

/// Several files become one calendar with the name of the first.
fn read(paths: &[PathBuf]) -> Done {
    let text = |path: &Path| {
        let fits = std::fs::metadata(path).is_ok_and(|m| m.len() <= LARGEST);
        fits.then(|| aether_core::ini::read_text(path).ok().flatten()).flatten()
    };
    let mut entries = Vec::new();
    for path in paths {
        let Some(text) = text(path) else { return Done::Said("The file could not be read") };
        entries.extend(aether_ical::read(&text));
    }
    if entries.is_empty() {
        return Done::Said("There are no events in this file");
    }
    let name = paths.first().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned());
    Done::Read { name: name.unwrap_or_default(), entries }
}

impl App {
    /// `f` asks for a file and does the work. None: the person changed their mind.
    fn with_file(&mut self, window: HWND, f: impl FnOnce(HWND) -> Option<Done> + Send + 'static) {
        let (to, window) = (Arc::clone(&self.file), window.0 as usize);
        let started = std::thread::Builder::new().name("calendar-file".into()).spawn(move || {
            let window = HWND(window as *mut _);
            let Some(done) = f(window) else { return };
            if let Ok(mut to) = to.lock() {
                *to = Some(done);
            }
            // SAFETY: only numbers; a window that is gone gets nothing.
            let _ = unsafe { PostMessageW(Some(window), WM_APP + FILE_DONE, WPARAM(0), LPARAM(0)) };
        });
        if started.is_err() {
            self.say("The file could not be read");
        }
    }

    pub(super) fn ask_import(&mut self, window: HWND, fx: &mut Effects) {
        self.close(fx);
        self.with_file(window, |window| {
            let paths = open_multi_files_dialog(window, KIND.0, KIND.1);
            (!paths.is_empty()).then(|| read(&paths))
        });
    }

    pub(super) fn ask_export(&mut self, window: HWND, fx: &mut Effects) {
        self.close(fx);
        let own: Vec<Entry> = self.data.events.iter().filter(|e| !e.linked).map(|e| e.entry.clone()).collect();
        if own.is_empty() {
            return self.say("There are no events to export");
        }
        let name = format!("{}.ics", tr("Calendar"));
        self.with_file(window, move |window| {
            let path = save_file_dialog(window, &name, KIND.0, KIND.1)?;
            let path = if path.extension().is_none() { path.with_extension("ics") } else { path };
            let text = aether_ical::write(&own, now());
            Some(Done::Said(match aether_core::ini::write_text(&path, &text) {
                Ok(()) => "The events were exported",
                Err(e) => {
                    aether_core::log::log(&format!("calendar: could not be exported: {e}"));
                    "The file could not be written"
                }
            }))
        });
    }

    pub(super) fn file_done(&mut self, fx: &mut Effects) {
        let done = self.file.lock().ok().and_then(|mut f| f.take());
        match done {
            Some(Done::Said(text)) => self.say(text),
            Some(Done::Read { name, entries }) => {
                let here: std::collections::HashSet<&str> = self.data.events.iter().filter(|e| !e.linked).map(|e| e.entry.uid.as_str()).collect();
                let (entries, there) = new_ones(entries, |uid| here.contains(uid));
                if entries.is_empty() {
                    return self.say("All events of this file are there already");
                }
                // Whatever was open was closed when the file was asked for.
                self.close(fx);
                self.over = Over::Import(Box::new(Import { name, entries, there, into: None }));
                self.focus = Some(Hit::Save);
            }
            None => {}
        }
    }

    /// The calendars that events can go to.
    fn targets(&self) -> impl Iterator<Item = (usize, &Calendar)> {
        self.data.calendars.iter().enumerate().filter(|(_, c)| c.id != LINKED)
    }

    /// The first line is the new calendar.
    pub(super) fn import_into(&mut self, line: usize) {
        let id = line.checked_sub(1).and_then(|n| self.targets().nth(n)).map(|(_, c)| c.id.clone());
        if let Over::Import(i) = &mut self.over {
            i.into = id;
        }
    }

    /// Whether this line is the chosen one.
    pub(super) fn goes_to(&self, line: usize) -> bool {
        let Over::Import(i) = &self.over else { return false };
        line.checked_sub(1).and_then(|n| self.targets().nth(n)).map(|(_, c)| &c.id) == i.into.as_ref()
    }

    pub(super) fn import(&mut self, fx: &mut Effects) {
        let Over::Import(i) = &self.over else { return };
        let old = i.into.clone().filter(|id| self.targets().any(|(_, c)| c.id == *id));
        let new = old.is_none().then(|| {
            let color = COLORS.into_iter().find(|c| !self.data.calendars.iter().any(|o| o.color == *c)).unwrap_or(COLORS[0]);
            Calendar { id: new_id(), name: i.name.clone(), color, shown: true }
        });
        let id = old.or(new.as_ref().map(|c| c.id.clone())).unwrap_or_default();
        let mut entries = i.entries.clone();
        entries.iter_mut().for_each(|e| e.calendar.clone_from(&id));
        let undo = Undo::Import(entries.iter().map(|e| e.uid.clone()).collect(), new.is_some().then_some(id));
        let done = self.write(Some(undo), "The events were imported", |a| {
            if let Some(new) = new {
                a.change_calendars(|all| all.push(new))?;
            }
            a.change_events(|all| all.extend(entries))
        });
        if done {
            self.close(fx);
        }
    }

    /// `calendar`: the one that was made for them.
    pub(super) fn undo_import(&mut self, uids: &[String], calendar: Option<&str>) {
        let uids: std::collections::HashSet<&str> = uids.iter().map(String::as_str).collect();
        self.write(None, "Undone", |a| {
            a.change_events(|all| all.retain(|e| !uids.contains(e.uid.as_str())))?;
            match calendar {
                Some(id) => a.change_calendars(|all| all.retain(|c| c.id != id)),
                None => Ok(()),
            }
        });
    }
}

/// "12 new events", and where they shall go.
pub fn draw(p: &mut Painter, app: &App, i: &Import, size: Size, all: Rect) {
    const LINE: f32 = 32.0;
    let names: Vec<(String, u32)> = std::iter::once((tr(&format!("New calendar \"{}\"", i.name)).into_owned(), 0))
        .chain(app.targets().map(|(n, c)| (app.calendar_name(n), c.color)))
        .collect();
    let room = ((size.h - 210.0) / LINE).max(1.0) as usize;
    let window = middle(size, 440.0, 176.0 + LINE * names.len().min(room) as f32);
    p.cover(true);
    p.window(window, all, true);
    head(p, window, &tr("Import events"));
    let th = p.th;
    let (x, wide) = (window.x + 22.0, window.w - 44.0);
    p.text(&tr(&format!("New events: {}", i.entries.len())), Rect::new(x, window.y + 48.0, wide, 20.0), FontSpec::body(), th.text_primary);
    if i.there > 0 {
        let text = tr(&format!("Already there, they stay as they are: {}", i.there)).into_owned();
        p.text(&text, Rect::new(x, window.y + 68.0, wide, 18.0), FontSpec::small(), th.text_muted);
    }
    let from = window.y + 96.0;
    for (n, (name, color)) in names.iter().take(room).enumerate() {
        let r = Rect::new(x, from + LINE * n as f32, wide, LINE - 2.0);
        let (hot, on) = (p.hit(r, Hit::Choose(n)), app.goes_to(n));
        if hot || on {
            p.dc.fill_rounded(r, 7.0, if on { th.accent_soft } else { th.pill_bg });
        }
        p.dc.stroke_circle(r.x + 14.0, r.center_y(), 6.5, if on { th.accent } else { th.text_muted }, 1.5);
        if on {
            p.dc.fill_circle(r.x + 14.0, r.center_y(), 3.5, th.accent);
        }
        let mut left = r.x + 30.0;
        if n > 0 {
            p.dc.fill_circle(left + 5.0, r.center_y(), 5.0, p.colors(*color, true).1);
            left += 18.0;
        }
        p.text(name, Rect::new(left, r.y, r.right() - left - 6.0, r.h), FontSpec::body(), th.text_primary);
    }
    let end = Rect::new(x, window.bottom() - 52.0, wide, 34.0);
    buttons(p, end, &[("Cancel", ButtonKind::Secondary, Hit::Close), ("Import", ButtonKind::Primary, Hit::Save)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_new_and_every_one_with_its_own_name() {
        let one = |uid: &str| Entry { uid: uid.into(), minutes: 60, ..Default::default() };
        let (new, there) = new_ones(vec![one("a"), one("b"), one("b"), one("")], |uid| uid == "a");
        assert_eq!((new.len(), there), (3, 1));
        assert_eq!(new[0].uid, "b");
        assert!(new[1].uid != "b" && !new[2].uid.is_empty() && new[1].uid != new[2].uid);
    }
}
