//! What became larger since an earlier reading of the same place. After a full reading the sizes of its larger folders
//! are kept in a small file on this PC; the next reading, a day or more later, is compared with it.

use super::map::Node;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Folders below this size are not kept: nobody looks for them.
const WORTH: u64 = 8 << 20;
/// So many folders down; what grows deeper down is seen in the folder above it.
const DEEP: usize = 5;
/// A reading is the one to compare with for at least this long.
const DAY: u64 = 20 * 3600;

/// How a folder changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub now: u64,
    /// `None` = it was not there, or too small to be kept.
    pub before: Option<u64>,
}

impl Change {
    pub fn by(&self) -> i64 {
        self.now as i64 - self.before.unwrap_or(0) as i64
    }
}

/// An earlier reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// Seconds since 1970.
    pub at: u64,
    pub sizes: HashMap<String, u64>,
}

fn walk(n: &Node, at: &str, deep: usize, out: &mut HashMap<String, u64>) {
    for k in n.kids.iter().filter(|k| k.folder && k.bytes >= WORTH) {
        let p = if at.is_empty() { k.name.clone() } else { format!("{at}\\{}", k.name) };
        if deep + 1 < DEEP {
            walk(k, &p, deep + 1, out);
        }
        out.insert(p, k.bytes);
    }
}

pub fn sizes(root: &Node) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    walk(root, "", 0, &mut out);
    out
}

/// What changed, the largest change first. A folder is left out when all of its change is in one folder below it: the
/// one below says more.
pub fn compare(now: &HashMap<String, u64>, before: &HashMap<String, u64>) -> Vec<Change> {
    let mut all: Vec<Change> = now.iter().map(|(p, n)| Change { path: p.clone(), now: *n, before: before.get(p).copied() }).collect();
    all.extend(before.iter().filter(|(p, _)| !now.contains_key(*p)).map(|(p, b)| Change { path: p.clone(), now: 0, before: Some(*b) }));
    all.retain(|c| c.by().unsigned_abs() >= WORTH);
    let by: HashMap<String, i64> = all.iter().map(|c| (c.path.clone(), c.by())).collect();
    let explained = |c: &Change| {
        let own = c.by();
        by.iter().any(|(p, b)| {
            p.len() > c.path.len() && p.starts_with(&c.path) && p.as_bytes()[c.path.len()] == b'\\' && b.signum() == own.signum() && b.unsigned_abs() * 10 >= own.unsigned_abs() * 9
        })
    };
    let mut out: Vec<Change> = all.iter().filter(|c| !explained(c)).cloned().collect();
    out.sort_by(|a, b| b.by().unsigned_abs().cmp(&a.by().unsigned_abs()).then_with(|| a.path.cmp(&b.path)));
    out.truncate(500);
    out
}

pub fn to_text(k: &Kept) -> String {
    let mut v: Vec<_> = k.sizes.iter().collect();
    v.sort();
    let mut s = format!("{}\n", k.at);
    for (p, b) in v {
        s += &format!("{b}\t{p}\n");
    }
    s
}

pub fn from_text(s: &str) -> Option<Kept> {
    let mut l = s.lines();
    let at = l.next()?.trim().parse().ok()?;
    let sizes = l.filter_map(|l| l.split_once('\t')).filter_map(|(b, p)| Some((p.to_string(), b.parse().ok()?))).collect();
    Some(Kept { at, sizes })
}

/// The file for a place. Its name says nothing about the place.
fn file(root: &Path) -> PathBuf {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for b in root.to_string_lossy().to_lowercase().trim_end_matches('\\').bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    crate::log::exe_dir().join("disk-sizes").join(format!("{h:016x}.txt"))
}

/// Compares a new reading with the earlier one and keeps the new one when it is time. The time of the earlier reading
/// comes along; `None` = this is the first one.
pub fn follow(root: &Path, n: &Node) -> (Option<u64>, Vec<Change>) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let f = file(root);
    let old = std::fs::read_to_string(&f).ok().and_then(|s| from_text(&s));
    let new = sizes(n);
    let changes = old.as_ref().map(|o| {
        // A folder that became small is not gone: its size is taken from the new reading.
        let mut all = new.clone();
        for p in o.sizes.keys().filter(|p| !new.contains_key(*p)) {
            let small = p.split('\\').try_fold(n, |n, name| n.kids.iter().find(|k| k.folder && k.name == name));
            all.extend(small.map(|k| (p.clone(), k.bytes)));
        }
        compare(&all, &o.sizes)
    });
    let changes = changes.unwrap_or_default();
    if old.as_ref().is_none_or(|o| now.saturating_sub(o.at) >= DAY) {
        let _ = f.parent().map(std::fs::create_dir_all);
        if std::fs::write(&f, to_text(&Kept { at: now, sizes: new })).is_err() {
            crate::log::log("disk map: the sizes for the next comparison could not be written");
        }
    }
    (old.map(|o| o.at), changes)
}

/// "today", "yesterday", "12 days ago"
pub fn ago(then: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs());
    match now.saturating_sub(then) / 86_400 {
        0 => "today".into(),
        1 => "yesterday".into(),
        d => format!("{d} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn m(v: &[(&str, u64)]) -> HashMap<String, u64> {
        v.iter().map(|(p, b)| (p.to_string(), b * MB)).collect()
    }

    #[test]
    fn the_folder_that_grew_is_named_not_the_ones_above_it() {
        let before = m(&[("Users", 100), (r"Users\a", 90), (r"Users\a\Videos", 50), ("Old", 40)]);
        let now = m(&[("Users", 300), (r"Users\a", 290), (r"Users\a\Videos", 250), ("New", 60)]);
        let c = compare(&now, &before);
        let names: Vec<_> = c.iter().map(|c| (c.path.as_str(), c.by() / MB as i64)).collect();
        assert_eq!(names, [(r"Users\a\Videos", 200), ("New", 60), ("Old", -40)]);
        assert_eq!(c[1].before, None);
    }

    #[test]
    fn sizes_survive_being_written_down() {
        let k = Kept { at: 1_798_000_000, sizes: m(&[("a b", 9), (r"a b\c", 8)]) };
        assert_eq!(from_text(&to_text(&k)), Some(k));
        assert_eq!(from_text("x"), None);
    }
}
