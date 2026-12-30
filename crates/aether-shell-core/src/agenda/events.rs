//! `events.ics`: the events, in the format that every other calendar can read too.

use std::io;

use aether_ical::{read, write, Entry};

use super::Agenda;

const FILE: &str = "events.ics";

impl Agenda {
    /// All events. A file that isn't there yet is an empty calendar. Of a damaged file, what can still be read.
    pub fn events(&self) -> io::Result<Vec<Entry>> {
        Ok(crate::ini::read_text(&self.dir.join(FILE))?.map(|text| read(&text)).unwrap_or_default())
    }

    /// Reads the events, lets `f` change them, and writes them.
    pub fn change_events(&self, f: impl FnOnce(&mut Vec<Entry>)) -> io::Result<()> {
        self.change(FILE, whole, |old| {
            let mut all = read(old);
            f(&mut all);
            write(&all, aether_core::local_time::now())
        })
    }

    /// Puts it in the place of the one with the same `uid`, or adds it.
    pub fn save_event(&self, entry: Entry) -> io::Result<()> {
        self.change_events(|all| match all.iter_mut().find(|e| e.uid == entry.uid) {
            Some(old) => *old = entry,
            None => all.push(entry),
        })
    }

    pub fn delete_event(&self, uid: &str) -> io::Result<()> {
        self.change_events(|all| all.retain(|e| e.uid != uid))
    }

    /// Deletes one time of a series. `day` in days since 1970, as in `Time::day`.
    pub fn leave_out(&self, uid: &str, day: i64) -> io::Result<()> {
        self.change_events(|all| {
            if let Some(e) = all.iter_mut().find(|e| e.uid == uid && !e.except.contains(&day)) {
                e.except.push(day);
            }
        })
    }
}

/// The file is empty, or it has a beginning, an end, and every event in it can be read.
fn whole(text: &str) -> bool {
    let text = text.trim();
    let begun = text.lines().filter(|l| l.trim_end().eq_ignore_ascii_case("BEGIN:VEVENT")).count();
    text.is_empty() || text.starts_with("BEGIN:VCALENDAR") && text.ends_with("END:VCALENDAR") && begun == read(text).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agenda(name: &str) -> (Agenda, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("aether-agenda-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Agenda::in_folder(&dir), dir)
    }

    fn event(uid: &str) -> Entry {
        Entry { uid: uid.into(), title: format!("Event {uid}"), start: 29_000_000, minutes: 60, ..Default::default() }
    }

    fn uids(a: &Agenda) -> Vec<String> {
        a.events().unwrap().into_iter().map(|e| e.uid).collect()
    }

    #[test]
    fn events_are_added_changed_and_deleted() {
        let (a, dir) = agenda("change");
        assert!(uids(&a).is_empty());
        a.save_event(event("1")).unwrap();
        a.save_event(event("2")).unwrap();
        a.save_event(Entry { title: "New".into(), ..event("1") }).unwrap();
        assert_eq!(uids(&a), ["1", "2"]);
        assert_eq!(a.events().unwrap()[0].title, "New");
        a.leave_out("1", 5).unwrap();
        a.leave_out("1", 5).unwrap();
        assert_eq!(a.events().unwrap()[0].except, [5]);
        a.delete_event("1").unwrap();
        assert_eq!(uids(&a), ["2"]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no copies of a healthy file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_is_kept_as_a_copy() {
        let (a, dir) = agenda("damaged");
        a.save_event(event("1")).unwrap();
        let path = dir.join(FILE);
        let cut = std::fs::read_to_string(&path).unwrap().replace("END:VCALENDAR", "BEGIN:VEVENT\r\nSUMM");
        std::fs::write(&path, &cut).unwrap();
        a.save_event(event("2")).unwrap();
        assert_eq!(uids(&a), ["1", "2"]);
        let copy = std::fs::read_dir(&dir).unwrap().flatten().find(|f| f.file_name().to_string_lossy().contains("-damaged-")).unwrap();
        assert_eq!(std::fs::read_to_string(copy.path()).unwrap(), cut);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
