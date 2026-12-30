//! `tasks.json`: what a person wants to do. The widget "To Do" and Aether Calendar show the same list.

use std::io;
use std::path::PathBuf;

use aether_json::Json;
use aether_schema::widget_logic::todo_parse;

use super::Agenda;

const FILE: &str = "tasks.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum List {
    #[default]
    Today,
    Inbox,
    Backlog,
}

impl List {
    pub const ALL: [List; 3] = [List::Today, List::Inbox, List::Backlog];

    /// In the file, and on its button.
    pub fn name(self) -> &'static str {
        match self {
            List::Today => "Today",
            List::Inbox => "Inbox",
            List::Backlog => "Backlog",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub list: List,
    pub done: bool,
    /// How long it will take.
    pub minutes: u16,
    pub high: bool,
    /// Without `#`.
    pub tags: Vec<String>,
    /// As in `Entry::calendar`.
    pub calendar: String,
    /// When it is planned, in minutes since 1970 on the clock of the person, as in `Entry::start`.
    pub start: Option<i64>,
}

impl Default for Task {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            list: List::Today,
            done: false,
            minutes: 30,
            high: false,
            tags: Vec::new(),
            calendar: String::new(),
            start: None,
        }
    }
}

/// The longest a task can be.
const LONGEST: u16 = 1440;

impl Task {
    /// `Call the bank 15m #home !high`. Only what stands at the end is read this way, so "Buy 5m of cable" stays as it is.
    pub fn typed(line: &str) -> Option<Self> {
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let mut task = Self::default();
        let mut long = None;
        while let Some(word) = words.last().filter(|_| words.len() > 1) {
            if let Some(tag) = word.strip_prefix('#').filter(|t| t.chars().any(char::is_alphabetic)) {
                task.tags.insert(0, tag.to_string());
            } else if word.eq_ignore_ascii_case("!high") {
                task.high = true;
            } else if let Some(m) = minutes(word).filter(|_| long.is_none()) {
                long = Some(m);
            } else {
                break;
            }
            words.pop();
        }
        task.title = words.join(" ");
        task.minutes = long.unwrap_or(task.minutes);
        (!task.title.is_empty()).then_some(task)
    }
}

/// `45m`, `2h`, `1h30m`, `1h30`
fn minutes(word: &str) -> Option<u16> {
    let word = word.to_ascii_lowercase();
    let number = |s: &str| if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) { None } else { s.parse::<u16>().ok() };
    let all = match word.split_once('h') {
        Some((h, "")) => number(h)?.checked_mul(60)?,
        Some((h, m)) => number(h)?.checked_mul(60)?.checked_add(number(m.strip_suffix('m').unwrap_or(m)).filter(|m| *m < 60)?)?,
        None => number(word.strip_suffix('m')?)?,
    };
    (1..=LONGEST).contains(&all).then_some(all)
}

impl Agenda {
    /// The file the tasks are read from now: until the first change that is `todo.txt`, where the widget had them before.
    pub fn tasks_file(&self) -> PathBuf {
        let file = self.dir.join(FILE);
        if file.is_file() { file } else { self.todo.clone() }
    }

    /// In the order they are kept.
    pub fn tasks(&self) -> Vec<Task> {
        match crate::ini::read_text(&self.dir.join(FILE)) {
            Ok(text) => self.tasks_in(&text.unwrap_or_default()),
            // It is there. The old list would be the wrong one.
            Err(_) => Vec::new(),
        }
    }

    fn tasks_in(&self, text: &str) -> Vec<Task> {
        if text.trim().is_empty() { self.tasks_before() } else { read(text).unwrap_or_default() }
    }

    /// `todo.txt`. It is only read, and stays where it is.
    fn tasks_before(&self) -> Vec<Task> {
        let text = std::fs::read(&self.todo).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let all = todo_parse(text.trim_start_matches('\u{feff}')).into_iter();
        // The name says which line it was and what stood there: it is the same in every program.
        all.map(|t| Task { id: format!("todo-{}-{:x}", t.line, number_of(&t.text)), title: t.text, done: t.done, ..Default::default() }).collect()
    }

    /// Reads the tasks, lets `f` change them, and writes them. A damaged file is kept as a copy.
    pub fn change_tasks(&self, f: impl FnOnce(&mut Vec<Task>)) -> io::Result<()> {
        self.change(FILE, |text| text.trim().is_empty() || read(text).is_some(), |text| {
            let mut all = self.tasks_in(text);
            f(&mut all);
            write(&all)
        })
    }
}

/// The same number for the same text, today and in every program (FNV-1a).
fn number_of(text: &str) -> u32 {
    text.bytes().fold(0x811C_9DC5, |n, b| (n ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

fn read(text: &str) -> Option<Vec<Task>> {
    Some(Json::parse(text).ok()?.as_array()?.iter().filter_map(one).collect())
}

fn one(j: &Json) -> Option<Task> {
    let text = |key| j.get_str(key).unwrap_or_default().to_string();
    let list = j.get_str("list").unwrap_or_default();
    Some(Task {
        id: j.get_str("id")?.into(),
        title: text("title"),
        list: List::ALL.into_iter().find(|l| l.name() == list).unwrap_or_default(),
        done: j.get_bool("done").unwrap_or(false),
        minutes: j.get_u64("minutes").map_or(30, |m| m.clamp(1, LONGEST.into()) as u16),
        high: j.get_bool("high").unwrap_or(false),
        tags: j.get("tags").and_then(Json::as_array).unwrap_or_default().iter().filter_map(|t| t.as_str().map(str::to_string)).collect(),
        calendar: text("calendar"),
        start: j.get("start").and_then(Json::as_i64),
    })
}

fn write(all: &[Task]) -> String {
    let one = |t: &Task| {
        let mut all = vec![
            ("id", Json::Str(t.id.clone())),
            ("title", Json::Str(t.title.clone())),
            ("list", Json::Str(t.list.name().into())),
            ("done", Json::Bool(t.done)),
            ("minutes", Json::Num(t.minutes.into())),
            ("high", Json::Bool(t.high)),
            ("tags", Json::Arr(t.tags.iter().cloned().map(Json::Str).collect())),
            ("calendar", Json::Str(t.calendar.clone())),
        ];
        if let Some(start) = t.start {
            all.push(("start", Json::Num(start as f64)));
        }
        Json::Obj(all.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    };
    Json::Arr(all.iter().map(one).collect()).to_string_compact()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aether-tasks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_line_as_it_is_typed() {
        let t = Task::typed("  Call the bank 1h30m #home #money !HIGH ").unwrap();
        assert_eq!((t.title.as_str(), t.minutes, t.high), ("Call the bank", 90, true));
        assert_eq!(t.tags, ["home", "money"]);
        let t = Task::typed("Buy 5m of cable").unwrap();
        assert_eq!((t.title.as_str(), t.minutes), ("Buy 5m of cable", 30));
        // Nothing would be left as a title, and "#1" is a number.
        assert_eq!(Task::typed("45m").unwrap().title, "45m");
        assert_eq!(Task::typed("Room #1").unwrap().title, "Room #1");
        assert_eq!(Task::typed("  "), None);
    }

    #[test]
    fn how_long() {
        assert_eq!(["45m", "2H", "1h30", "24h", "25h", "0m", "h", "1h75m", "90", "+5m", "99999999h"].map(minutes), [
            Some(45),
            Some(120),
            Some(90),
            Some(1440),
            None,
            None,
            None,
            None,
            None,
            None,
            None
        ]);
    }

    #[test]
    fn the_old_list_moves_in_once() {
        let dir = folder("before");
        let old = "# list\r\n- [ ] milk\r\n- [x] bread\r\ncaf\u{e9}\r\n";
        std::fs::write(dir.join("todo.txt"), old).unwrap();
        let a = Agenda::in_folder(&dir);
        let before = a.tasks();
        assert_eq!(before.iter().map(|t| (t.title.as_str(), t.done)).collect::<Vec<_>>(), [("milk", false), ("bread", true), ("caf\u{e9}", false)]);
        assert_eq!(a.tasks_file(), dir.join("todo.txt"));
        let id = before[0].id.clone();
        a.change_tasks(|all| all.iter_mut().filter(|t| t.id == id).for_each(|t| t.done = true)).unwrap();
        assert_eq!(a.tasks_file(), dir.join(FILE));
        assert!(a.tasks()[0].done);
        assert_eq!(std::fs::read_to_string(dir.join("todo.txt")).unwrap(), old);
        // An empty list is a list: the old one doesn't come back.
        a.change_tasks(|all| all.clear()).unwrap();
        assert!(a.tasks().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn everything_about_a_task_is_kept() {
        let dir = folder("kept");
        let a = Agenda::in_folder(&dir);
        let t = Task {
            id: "a".into(),
            title: "\"Tokens\" \u{2615}".into(),
            list: List::Backlog,
            done: true,
            minutes: 45,
            high: true,
            tags: vec!["dev".into()],
            calendar: "w".into(),
            start: Some(29_800_000),
        };
        a.change_tasks(|all| all.push(t.clone())).unwrap();
        assert_eq!(a.tasks(), [t]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
