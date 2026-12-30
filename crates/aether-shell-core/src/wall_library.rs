//! The user's own pictures and videos for the desktop: at most fifty of each, in groups of their own. Only the places of
//! the files are kept. Nothing here ever deletes, moves, or changes a picture or video.

use std::path::{Path, PathBuf};

pub const MOST: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Of {
    Pictures,
    /// Their groups are the times of day in `PARTS`; without one it may come at any time.
    Videos,
}

/// Part of the day, its name on the screen, and the hour it begins.
pub const PARTS: [(&str, &str, u32); 4] = [("morning", "Morning", 5), ("day", "Daytime", 10), ("evening", "Evening", 17), ("night", "Night", 21)];

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct One {
    pub group: String,
    pub path: PathBuf,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Library {
    /// Also those without a picture.
    pub groups: Vec<String>,
    /// The newest first.
    pub all: Vec<One>,
}

pub fn file(of: Of) -> PathBuf {
    crate::log::exe_dir().join(match of {
        Of::Pictures => "background-pictures.txt",
        Of::Videos => "background-videos.txt",
    })
}

pub fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// A name for a group: one line, not endless, and without the sign that separates it from the path.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && *c != '|').take(40).collect::<String>().trim().to_string()
}

impl Library {
    /// `group|C:\path` on each line; `#group` alone is one without pictures.
    pub fn parse(text: &str) -> Library {
        let mut l = Library::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some(g) = line.strip_prefix('#') {
                l.group(&clean(g));
            } else if let Some((g, p)) = line.split_once('|') {
                let (g, p) = (clean(g), PathBuf::from(p.trim()));
                if p.is_absolute() && l.all.len() < MOST && !l.all.iter().any(|o| same(&o.path, &p)) {
                    l.group(&g);
                    l.all.push(One { group: g, path: p });
                }
            }
        }
        l
    }

    pub fn format(&self) -> String {
        let mut o = String::new();
        for g in &self.groups {
            o.push_str(&format!("#{g}\r\n"));
        }
        for i in &self.all {
            o.push_str(&format!("{}|{}\r\n", i.group, i.path.display()));
        }
        o
    }

    pub fn load(of: Of) -> Library {
        Library::parse(&std::fs::read_to_string(file(of)).unwrap_or_default())
    }

    pub fn save(&self, of: Of) -> bool {
        let (to, part) = (file(of), file(of).with_extension("new"));
        std::fs::write(&part, self.format()).and_then(|()| std::fs::rename(&part, &to)).is_ok()
    }

    /// Know a group; its name as it is written already.
    pub fn group(&mut self, name: &str) -> String {
        if name.is_empty() {
            return String::new();
        }
        if let Some(g) = self.groups.iter().find(|g| g.eq_ignore_ascii_case(name)) {
            return g.clone();
        }
        self.groups.push(name.to_string());
        name.to_string()
    }

    /// Which ones have to leave when these come: the oldest.
    pub fn leaving(&self, new: &[PathBuf]) -> Vec<PathBuf> {
        let coming = new.iter().filter(|p| !self.all.iter().any(|o| same(&o.path, p))).count();
        let keep = MOST.saturating_sub(coming.min(MOST));
        self.all.iter().skip(keep).map(|o| o.path.clone()).collect()
    }

    /// The new ones first. One that is there already moves to the front.
    pub fn add(&mut self, new: &[PathBuf], group: &str) {
        let g = self.group(&clean(group));
        for p in new.iter().rev() {
            let old = self.all.iter().position(|o| same(&o.path, p)).map(|i| self.all.remove(i));
            let group = if g.is_empty() { old.map(|o| o.group).unwrap_or_default() } else { g.clone() };
            self.all.insert(0, One { group, path: p.clone() });
        }
        self.all.truncate(MOST);
    }

    pub fn put_in(&mut self, p: &Path, group: &str) {
        let g = self.group(&clean(group));
        if let Some(o) = self.all.iter_mut().find(|o| same(&o.path, p)) {
            o.group = g;
        } else {
            self.add(&[p.to_path_buf()], &g);
        }
    }

    pub fn remove(&mut self, p: &Path) {
        self.all.retain(|o| !same(&o.path, p));
    }

    /// The file was moved: it keeps its place and its group.
    pub fn moved(&mut self, old: &Path, new: &Path) {
        self.all.retain(|o| !same(&o.path, new) || same(&o.path, old));
        if let Some(o) = self.all.iter_mut().find(|o| same(&o.path, old)) {
            o.path = new.to_path_buf();
        }
    }

    pub fn rename(&mut self, old: &str, new: &str) {
        let new = clean(new);
        if new.is_empty() {
            return;
        }
        self.groups.retain(|g| !g.eq_ignore_ascii_case(old));
        let new = self.group(&new);
        self.all.iter_mut().filter(|o| o.group.eq_ignore_ascii_case(old)).for_each(|o| o.group = new.clone());
    }

    /// The group goes, its pictures stay.
    pub fn drop_group(&mut self, name: &str) {
        self.groups.retain(|g| !g.eq_ignore_ascii_case(name));
        self.all.iter_mut().filter(|o| o.group.eq_ignore_ascii_case(name)).for_each(|o| o.group.clear());
    }
}

/// The part of the day at this hour.
pub fn part_at(hour: u32) -> &'static str {
    PARTS.iter().rev().find(|p| hour >= p.2).map_or("night", |p| p.0)
}

/// Those that may be shown now: made for this part of the day; if there are none, those without a time; else all.
pub fn fitting(l: &Library, part: Option<&str>) -> Vec<PathBuf> {
    let there = |want: Option<&str>| -> Vec<PathBuf> { l.all.iter().filter(|o| want.is_none_or(|w| o.group == w) && o.path.is_file()).map(|o| o.path.clone()).collect() };
    for want in [part, part.map(|_| ""), None] {
        let v = there(want);
        if !v.is_empty() {
            return v;
        }
    }
    Vec::new()
}

/// The one after `now`, or any other one. `dice` = any number.
pub fn after(list: &[PathBuf], now: &Path, shuffle: bool, dice: u64) -> Option<PathBuf> {
    if list.is_empty() {
        return None;
    }
    let at = list.iter().position(|p| same(p, now));
    if shuffle && list.len() > 1 {
        let others: Vec<&PathBuf> = list.iter().filter(|p| !same(p, now)).collect();
        return Some(others[(dice % others.len() as u64) as usize].clone());
    }
    Some(list[at.map_or(0, |i| (i + 1) % list.len())].clone())
}

/// Show the next video of the collection. None = there is no other one.
pub fn next_video() -> Option<PathBuf> {
    let st = crate::ini::IniStore::new();
    let get = |k: &str| st.get("livewall", k).unwrap_or_default().trim().to_string();
    // SAFETY: only reads the clock.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let list = fitting(&Library::load(Of::Videos), (get("bytime") == "1").then(|| part_at(u32::from(t.wHour))));
    let now = PathBuf::from(get("file"));
    let dice = u64::from(t.wMilliseconds) * 7 + u64::from(t.wSecond) * 131 + u64::from(t.wMinute);
    let p = after(&list, &now, get("shuffle") == "1", dice).filter(|p| !same(p, &now))?;
    st.set("livewall", "file", &p.to_string_lossy()).is_ok().then_some(p)
}
