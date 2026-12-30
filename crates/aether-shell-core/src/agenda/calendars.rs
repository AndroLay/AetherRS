//! `calendars.json`: the names and colors a person sorts events with.

use std::io;

use aether_json::Json;

use super::Agenda;

const FILE: &str = "calendars.json";
/// The one item for everything that comes from links.
pub const LINKED: &str = "linked";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calendar {
    /// As in `Entry::calendar`. Empty for the first one, which is always there.
    pub id: String,
    /// Empty: "Personal", or "Linked calendars", in the language of the program.
    pub name: String,
    /// 0xRRGGBB
    pub color: u32,
    /// Whether Aether Calendar shows it. Reminders come anyway.
    pub shown: bool,
}

impl Calendar {
    fn first() -> Self {
        Self { id: String::new(), name: String::new(), color: 0x2B_A6B4, shown: true }
    }

    fn linked() -> Self {
        Self { id: LINKED.into(), color: 0x7D_86A8, ..Self::first() }
    }
}

impl Agenda {
    /// The first one, the person's others, and last the one for links. The first and the last are always there.
    pub fn calendars(&self) -> Vec<Calendar> {
        let text = crate::ini::read_text(&self.dir.join(FILE)).ok().flatten().unwrap_or_default();
        in_order(read(&text).unwrap_or_default())
    }

    /// Reads the calendars, lets `f` change them, and writes them. A damaged file is kept as a copy.
    pub fn change_calendars(&self, f: impl FnOnce(&mut Vec<Calendar>)) -> io::Result<()> {
        self.change(FILE, |text| text.trim().is_empty() || read(text).is_some(), |text| {
            let mut all = in_order(read(text).unwrap_or_default());
            f(&mut all);
            write(&in_order(all))
        })
    }
}

fn in_order(mut all: Vec<Calendar>) -> Vec<Calendar> {
    let mut take = |c: Calendar| all.iter().position(|o| o.id == c.id).map_or(c, |i| all.remove(i));
    let (first, linked) = (take(Calendar::first()), take(Calendar::linked()));
    all.insert(0, first);
    all.push(linked);
    all
}

fn read(text: &str) -> Option<Vec<Calendar>> {
    Some(Json::parse(text).ok()?.as_array()?.iter().filter_map(one).collect())
}

fn one(j: &Json) -> Option<Calendar> {
    Some(Calendar {
        id: j.get_str("id")?.into(),
        name: j.get_str("name").unwrap_or_default().into(),
        color: j.get_str("color").and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok()).unwrap_or(0x7D_86A8) & 0xFF_FFFF,
        shown: j.get_bool("shown").unwrap_or(true),
    })
}

fn write(all: &[Calendar]) -> String {
    let one = |c: &Calendar| {
        let all = [
            ("id", Json::Str(c.id.clone())),
            ("name", Json::Str(c.name.clone())),
            ("color", Json::Str(format!("#{:06X}", c.color))),
            ("shown", Json::Bool(c.shown)),
        ];
        Json::Obj(all.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    };
    Json::Arr(all.iter().map(one).collect()).to_string_compact()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_and_the_linked_one_are_always_there() {
        let dir = std::env::temp_dir().join(format!("aether-calendars-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = Agenda::in_folder(&dir);
        assert_eq!(a.calendars(), [Calendar::first(), Calendar::linked()]);
        let work = Calendar { id: "w".into(), name: "Work".into(), color: 0x12_34AB, shown: false };
        a.change_calendars(|all| {
            all.push(work.clone());
            all[0].name = "Home".into();
        })
        .unwrap();
        let all = a.calendars();
        assert_eq!((all.len(), all[0].name.as_str(), &all[1], all[2].id.as_str()), (3, "Home", &work, LINKED));
        a.change_calendars(|all| all.clear()).unwrap();
        assert_eq!(a.calendars().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_is_not_lost() {
        let dir = std::env::temp_dir().join(format!("aether-calendars-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "[{\"id\":").unwrap();
        let a = Agenda::in_folder(&dir);
        assert_eq!(a.calendars().len(), 2);
        a.change_calendars(|all| all[0].shown = false).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
