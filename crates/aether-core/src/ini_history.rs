//! What changed in settings.ini: when, by which program, from what to what, and how to put it back.
//!
//! `IniStore` writes a line here with every change, so no program can forget it. The file lies beside settings.ini and
//! stays small: a line is only added at its end, and when it has grown past `ROOM` the newest `MOST` changes are kept.
//! Names that sound like a secret are left out altogether, and so is what programs only note down for themselves.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::ini::IniStore;

const FILE: &str = "settings-history.txt";
/// So many changes are kept.
pub const MOST: usize = 200;
const ROOM: u64 = 32 * 1024;
/// A slider that is pulled is one change.
const SAME_MOVE: u64 = 60;
/// A theme changes many settings at once.
const TOGETHER: u64 = 3;

/// A setting with one of these in its name is never written down. The same words as in `aether-schema`, which this
/// crate can't use; a test there compares them.
const SECRET: [&str; 13] = [
    "token", "secret", "password", "passwd", "email", "oauth", "cookie", "apikey", "api_key", "credential", "refresh",
    "client_id", "private",
];
/// Sections in which programs remember something. Nobody chose it.
const OWN_NOTES: [&str; 5] = ["state", "meta", "barscreens", "updates", "setup"];

pub fn sounds_secret(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    SECRET.iter().any(|w| key.contains(w))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Seconds since 1970, in UTC.
    pub at: u64,
    /// The program that wrote it, `aethersettings`.
    pub program: String,
    pub section: String,
    pub key: String,
    /// None = the setting was not in the file, so its usual value counted.
    pub old: Option<String>,
    pub new: Option<String>,
}

/// Called while the settings file is locked, so two programs never write here at once.
pub(crate) fn record(ini: &Path, section: &str, key: &str, old: Option<&str>, new: Option<&str>) {
    if !ini.file_name().is_some_and(|n| n.eq_ignore_ascii_case("settings.ini")) {
        return;
    }
    let odd = |v: &str| v.contains(['\t', '\r', '\n']);
    if old == new || sounds_secret(key) || OWN_NOTES.iter().any(|s| s.eq_ignore_ascii_case(section)) || odd(key) || odd(section) || [old, new].into_iter().flatten().any(odd) {
        return;
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let program = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_string_lossy().to_lowercase()));
    let line = written(at, &program.unwrap_or_default(), section, key, old, new);
    let path = ini.with_file_name(FILE);
    // The setting itself is saved. Without this line only its way back is missing.
    let done = std::fs::OpenOptions::new().append(true).create(true).open(&path).and_then(|mut f| {
        f.write_all(line.as_bytes())?;
        Ok(f.metadata()?.len())
    });
    if done.is_ok_and(|len| len > ROOM) {
        let kept = read_file(&path);
        let mut text = String::new();
        // From the newest back, so that long values can't fill the file for good.
        let mut from = kept.len();
        let mut size = 0;
        while from > 0 && kept.len() - from < MOST {
            let c = &kept[from - 1];
            size += line_of(c).len() as u64;
            if size > ROOM * 3 / 4 {
                break;
            }
            from -= 1;
        }
        kept[from..].iter().for_each(|c| text.push_str(&line_of(c)));
        crate::save::keep(&path, text);
    }
}

fn line_of(c: &Change) -> String {
    written(c.at, &c.program, &c.section, &c.key, c.old.as_deref(), c.new.as_deref())
}

fn written(at: u64, program: &str, section: &str, key: &str, old: Option<&str>, new: Option<&str>) -> String {
    let v = |v: Option<&str>| v.map_or("-".to_string(), |v| format!("={v}"));
    format!("{at}\t{program}\t{section}\t{key}\t{}\t{}\r\n", v(old), v(new))
}

/// Every change, the oldest first. Several steps of one move count as one.
pub fn read(ini: &IniStore) -> Vec<Change> {
    let mut all = read_file(&file(ini));
    let too_many = all.len().saturating_sub(MOST);
    all.drain(..too_many);
    all
}

pub fn file(ini: &IniStore) -> PathBuf {
    ini.path.with_file_name(FILE)
}

fn read_file(path: &Path) -> Vec<Change> {
    parse(&String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()))
}

fn parse(text: &str) -> Vec<Change> {
    let mut all: Vec<Change> = Vec::new();
    for line in text.lines() {
        let mut p = line.split('\t');
        let (Some(at), Some(program), Some(section), Some(key), Some(old), Some(new), None) =
            (p.next().and_then(|a| a.parse::<u64>().ok()), p.next(), p.next(), p.next(), p.next(), p.next(), p.next())
        else {
            continue;
        };
        let value = |v: &str| v.strip_prefix('=').map(str::to_string);
        let (old, new) = (value(old), value(new));
        let same = all.iter().rposition(|c| c.section.eq_ignore_ascii_case(section) && c.key.eq_ignore_ascii_case(key));
        if let Some(n) = same.filter(|&n| all[n].program == program && at.saturating_sub(all[n].at) <= SAME_MOVE && all[n].new == old) {
            if all[n].old == new {
                all.remove(n); // it is back where it began
            } else {
                all[n].new = new;
            }
            continue;
        }
        all.push(Change { at, program: program.into(), section: section.into(), key: key.into(), old, new });
    }
    all
}

/// The changes one click made, the newest first.
pub fn steps(all: Vec<Change>) -> Vec<Vec<Change>> {
    let mut out: Vec<Vec<Change>> = Vec::new();
    for c in all {
        match out.last_mut() {
            Some(s) if s.last().is_some_and(|l| l.program == c.program && c.at.saturating_sub(l.at) <= TOGETHER) => s.push(c),
            _ => out.push(vec![c]),
        }
    }
    out.reverse();
    out
}

/// Puts the values from before back. A setting that was changed again since then keeps what it has.
/// How many were put back.
pub fn undo(ini: &IniStore, step: &[Change]) -> usize {
    let back = |c: &Change| {
        ini.get(&c.section, &c.key) == c.new
            && match &c.old {
                Some(v) => ini.set(&c.section, &c.key, v),
                None => ini.delete(&c.section, &c.key),
            }
            .is_ok()
    };
    step.iter().rev().filter(|c| back(c)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[(u64, &str, &str, &str)]) -> String {
        lines.iter().map(|(at, key, old, new)| format!("{at}\taethersettings\tshell\t{key}\t{old}\t{new}\r\n")).collect()
    }

    #[test]
    fn a_pulled_slider_is_one_change() {
        let all = parse(&text(&[(100, "barsize", "-", "=101"), (101, "barsize", "=101", "=102"), (130, "barsize", "=102", "=120"), (900, "barsize", "=120", "=100")]));
        assert_eq!(all.iter().map(|c| (c.old.as_deref(), c.new.as_deref())).collect::<Vec<_>>(), [(None, Some("120")), (Some("120"), Some("100"))]);
        assert!(parse(&text(&[(100, "glass", "=1", "=0"), (105, "glass", "=0", "=1")])).is_empty(), "back where it began");
        assert!(parse("x\ty\n5\ta\tb\tc\n").is_empty());
    }

    #[test]
    fn what_changes_together_is_one_step() {
        let s = steps(parse(&text(&[(100, "a", "-", "=1"), (101, "b", "=1", "=2"), (200, "c", "=1", "-")])));
        assert_eq!(s.iter().map(Vec::len).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(s[0][0].key, "c");
    }

    #[test]
    fn a_change_is_written_down_and_can_be_put_back() {
        let dir = std::env::temp_dir().join(format!("aether_history_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ini = IniStore::from_path(dir.join("settings.ini"));
        ini.set("shell", "theme", "dark").unwrap();
        ini.set("calendar", "google_token", "abc").unwrap();
        ini.set("state", "seen", "1").unwrap();
        let all = read(&ini);
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(!std::fs::read_to_string(file(&ini)).unwrap().contains("token"));
        assert_eq!(undo(&ini, &all), 1);
        assert_eq!(ini.get("shell", "theme"), None);
        assert_eq!(undo(&ini, &all), 0, "it is not what this change made of it");
        for n in 0..3000 {
            ini.set("shell", &format!("key{}", n % 400), &n.to_string()).unwrap();
        }
        assert!(std::fs::metadata(file(&ini)).unwrap().len() <= ROOM + 200);
        assert!(read(&ini).len() <= MOST);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
