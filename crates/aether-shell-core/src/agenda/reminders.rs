//! `snoozed.json`: reminders that shall come once more. A file, so that they also come after a restart.

use std::io;

use aether_json::Json;

use super::Agenda;

const FILE: &str = "snoozed.json";

/// A reminder of an event. Times are minutes since 1970 as the clock of this PC shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reminder {
    pub uid: String,
    pub title: String,
    pub place: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// When it is told.
    pub at: i64,
}

impl Agenda {
    /// A damaged file counts as empty: there is nothing in it that would be missed for long.
    pub fn snoozed(&self) -> Vec<Reminder> {
        let text = crate::ini::read_text(&self.dir.join(FILE)).ok().flatten().unwrap_or_default();
        Json::parse(&text).ok().and_then(|j| Some(j.as_array()?.iter().filter_map(one).collect())).unwrap_or_default()
    }

    pub fn keep_snoozed(&self, all: &[Reminder]) -> io::Result<()> {
        crate::ini::write_text(&self.dir.join(FILE), &Json::Arr(all.iter().map(json).collect()).to_string_compact())
    }
}

fn one(j: &Json) -> Option<Reminder> {
    let text = |key| j.get_str(key).unwrap_or_default().to_string();
    let time = |key| j.get(key).and_then(Json::as_i64);
    Some(Reminder {
        uid: text("uid"),
        title: text("title"),
        place: text("place"),
        start: time("start")?,
        end: time("end")?,
        all_day: j.get_bool("all_day").unwrap_or(false),
        at: time("at")?,
    })
}

fn json(r: &Reminder) -> Json {
    let text = |s: &str| Json::Str(s.into());
    let all = [
        ("uid", text(&r.uid)),
        ("title", text(&r.title)),
        ("place", text(&r.place)),
        ("start", Json::Num(r.start as f64)),
        ("end", Json::Num(r.end as f64)),
        ("all_day", Json::Bool(r.all_day)),
        ("at", Json::Num(r.at as f64)),
    ];
    Json::Obj(all.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snoozed_reminders_are_read_again() {
        let dir = std::env::temp_dir().join(format!("aether-snoozed-{}", std::process::id()));
        let a = Agenda::in_folder(&dir);
        assert!(a.snoozed().is_empty());
        let r = Reminder { uid: "a".into(), title: "One \"two\"\n".into(), start: 29_600_000, end: 29_600_060, at: 29_600_010, ..Default::default() };
        a.keep_snoozed(std::slice::from_ref(&r)).unwrap();
        assert_eq!(a.snoozed(), [r]);
        std::fs::write(dir.join(FILE), "[{\"uid\":").unwrap();
        assert!(a.snoozed().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
