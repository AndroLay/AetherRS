//! A list of every file name on the PC, kept on disk, so a search doesn't have to read all folders again.
//!
//! Nothing runs in between searches. When a search starts, `refresh` finds the folders that changed since the
//! last one and reads only those: from the change journal Windows keeps for a drive (readable without
//! administrator rights, though without names), or, where there is none, from each folder's own date.

mod disk;
mod find;
mod journal;
mod map;
pub(crate) mod marks;
mod order;
mod plain;
mod read;
mod store;
mod tags;
mod trail;
#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod quality_tests;
#[cfg(test)]
mod tests;
mod update;

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::search::Query;

pub use store::{build_aside, cached_current, current, forget, last_known, rebuild, release_cache, run_aside, saved, written};
pub use tags::list_tag_names;
pub(crate) use tags::tagged_paths;

pub const NONE: u32 = u32::MAX;
/// Reading stops here. The folders being read at that moment still finish, so an index can have a few more.
pub const MAX_FILES: usize = 4_000_000;
/// Caches, packages, build output, programs: listed last.
const BULK: u32 = 1;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Dir {
    parent: u32,
    /// Name in the pool. Files of the folder follow each other in `files` from `first`.
    name: u32,
    len: u32,
    flags: u32,
    first: u32,
    count: u32,
    /// Number NTFS gives the folder; the journal names folders only by it.
    frn: u64,
    /// Last change of the folder's list, as FILETIME.
    date: u64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct File {
    /// Where the name ends in the pool. It starts where the one before ends (or at the folder's `text`).
    end: u32,
    /// Bytes, or kilobytes with the top bit set from 2 GB on.
    size: u32,
    /// When what is in it last changed, in minutes since 1601. 0 = not known.
    changed: u32,
}

/// Where the change journal of a drive was when the index was made. `journal` 0 = the drive has none.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Drive {
    letter: u64,
    journal: u64,
    usn: i64,
}

// SAFETY: numbers in C order, which fill it completely.
unsafe impl map::Plain for Dir {}
// SAFETY: as above.
unsafe impl map::Plain for File {}
// SAFETY: as above.
unsafe impl map::Plain for Drive {}

/// Files and names. For each folder: its own name, then the names of its files.
#[derive(Default, Debug)]
struct Names {
    files: map::Column<File>,
    pool: map::Text,
}

#[derive(Default, Debug)]
pub struct Index {
    drives: Vec<Drive>,
    /// `Rules::number` of the rules it was made with.
    rules: u64,
    dirs: map::Column<Dir>,
    /// As they are on disk. An index that was brought up to date still uses these, except for the folders that changed.
    base: Arc<Names>,
    /// The folders that changed since. Places are counted on from the end of `base`; the names of one folder are never divided.
    more: Names,
    /// Number of files.
    count: usize,
    plain: plain::Plain,
    trail: trail::Trail,
    ends: order::Ends,
}

/// A search result: a file in a folder, or (`file` = NONE) the folder itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub dir: u32,
    pub file: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Best,
    Name(bool),
    Path(bool),
    Modified(bool),
    Size(bool),
}

/// What to find, and where.
pub struct Ask<'a> {
    pub query: &'a Query,
    /// Narrows by name; the second value tells whether it is a folder.
    pub keep: &'a (dyn Fn(&str, bool) -> bool + Sync),
    /// Only in these folders. Empty = everywhere.
    pub under: &'a [u32],
    /// Leave out caches, packages, build output and programs, instead of listing them last.
    pub skip_bulk: bool,
    /// With only a few good names, add those that come close: a slip of the fingers, or the first letters of the words.
    pub close: bool,
    pub sort: Sort,
    /// So many are given back; all are counted.
    pub limit: usize,
    /// Filters that have to ask the disk stop then.
    pub until: Instant,
    /// Nobody waits for the answer any more. Asked once per part of the index, and before a file itself is looked at.
    pub stopped: &'a (dyn Fn() -> bool + Sync),
}

impl<'a> Ask<'a> {
    /// The best ones from everywhere.
    pub fn new(query: &'a Query, limit: usize, until: Instant) -> Self {
        Ask { query, keep: &|_, _| true, under: &[], skip_bulk: false, close: false, sort: Sort::Best, limit, until, stopped: &|| false }
    }
}

/// How the names in a list have what was typed.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub enum How {
    #[default]
    Exact,
    /// Nothing has the words. These names only come close.
    Close,
    /// Nothing has the words, but these have what the same keys give in another keyboard layout.
    OtherKeys(String),
}

impl How {
    /// What to say above the list, in the language of AetherRS.
    pub fn note(&self) -> Option<String> {
        use aether_core::lang::tr;
        match self {
            How::Exact => None,
            How::Close => Some(tr("Nothing has exactly this name. These come close").into_owned()),
            How::OtherKeys(text) => Some(format!("{}: {text}", tr("Typed with another keyboard layout"))),
        }
    }
}

pub struct Hits {
    pub items: Vec<Item>,
    pub total: usize,
    pub how: How,
    /// false = the search was stopped, or the time ran out (only filters such as `modified:` look at the files themselves).
    pub complete: bool,
}

fn pack_size(n: u64) -> u32 {
    if n < 0x8000_0000 { n as u32 } else { 0x8000_0000 | (n >> 10).min(0x7FFF_FFFF) as u32 }
}

fn unpack_size(n: u32) -> u64 {
    if n & 0x8000_0000 == 0 { n as u64 } else { ((n & 0x7FFF_FFFF) as u64) << 10 }
}

/// A FILETIME in minutes: enough for a filter that asks for days, in half the room.
fn minutes(date: u64) -> u32 {
    (date / 600_000_000) as u32
}

/// Minutes since 1601, as they are in the list.
pub(crate) fn now() -> u32 {
    const TO_1970: u64 = 11_644_473_600 / 60;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (since.as_secs() / 60 + TO_1970) as u32
}

fn letter(root: &str) -> char {
    root.chars().next().unwrap_or('C')
}

/// "C:" alone would mean the current folder of that drive.
fn root_path(root: &str) -> String {
    if root.ends_with(':') { format!("{root}\\") } else { root.to_string() }
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

impl Index {
    pub fn len(&self) -> usize {
        self.count + self.dirs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// Reading stopped at the limit: there are files on this PC that no search in here can find.
    pub fn is_full(&self) -> bool {
        self.count >= MAX_FILES
    }

    /// The names from here to there.
    fn text(&self, from: u32, to: u32) -> Option<&str> {
        let base = self.base.pool.len();
        match (from as usize).checked_sub(base) {
            Some(from) => self.more.pool.get(from..(to as usize).checked_sub(base)?),
            None => self.base.pool.get(from as usize..to as usize),
        }
    }

    fn files_of(&self, d: &Dir) -> &[File] {
        let (names, from) = match (d.first as usize).checked_sub(self.base.files.len()) {
            Some(from) => (&self.more, from),
            None => (&*self.base, d.first as usize),
        };
        names.files.get(from..from + d.count as usize).unwrap_or_default()
    }

    fn file(&self, i: u32) -> File {
        self.files_of(&Dir { first: i, count: 1, ..Default::default() }).first().copied().unwrap_or_default()
    }

    fn dir_name(&self, d: &Dir) -> &str {
        self.text(d.name, d.name + d.len).unwrap_or("")
    }

    fn file_name(&self, d: &Dir, i: u32) -> &str {
        let from = if i == d.first { d.name + d.len } else { self.file(i - 1).end };
        self.text(from, self.file(i).end).unwrap_or("")
    }

    /// The name of a folder and those of its files.
    fn text_of(&self, d: &Dir) -> &str {
        self.text(d.name, self.files_of(d).last().map_or(d.name + d.len, |f| f.end)).unwrap_or("")
    }

    /// So many folders are not as they are on disk.
    fn changed(&self) -> usize {
        self.dirs.iter().filter(|d| d.name as usize >= self.base.pool.len()).count()
    }

    pub fn dir_path(&self, dir: u32) -> String {
        let mut parts = Vec::new();
        let mut at = dir;
        while let Some(d) = self.dirs.get(at as usize) {
            parts.push(self.dir_name(d));
            at = d.parent;
        }
        if parts.len() == 1 {
            return root_path(parts[0]);
        }
        parts.reverse();
        parts.join("\\")
    }

    pub fn name(&self, it: Item) -> &str {
        let Some(d) = self.dirs.get(it.dir as usize) else { return "" };
        if it.file == NONE { self.dir_name(d) } else { self.file_name(d, it.file) }
    }

    /// The folder the item is in.
    pub fn folder(&self, it: Item) -> String {
        if it.file != NONE {
            return self.dir_path(it.dir);
        }
        match self.dirs.get(it.dir as usize) {
            Some(d) if d.parent != NONE => self.dir_path(d.parent),
            _ => String::new(),
        }
    }

    pub fn path(&self, it: Item) -> PathBuf {
        if it.file == NONE { self.dir_path(it.dir).into() } else { join(&self.dir_path(it.dir), self.name(it)).into() }
    }

    pub fn size(&self, it: Item) -> u64 {
        unpack_size(self.file(it.file).size)
    }

    /// Last-modified timestamp in minutes since 1601-01-01 UTC (0 = unknown).
    pub fn modified_minutes(&self, it: Item) -> u32 {
        if it.file == NONE {
            self.dirs.get(it.dir as usize).map_or(0, |d| minutes(d.date))
        } else {
            self.file(it.file).changed
        }
    }

    /// The folders on drives without a change journal. That a file there was written to isn't noticed, only that one came or went.
    fn undated(&self) -> Vec<Range<u32>> {
        let letters: Vec<u64> = self.drives.iter().filter(|d| d.journal == 0).map(|d| d.letter).collect();
        let roots = (0..self.dirs.len() as u32).filter(|&i| self.dirs[i as usize].parent == NONE);
        roots.filter(|&i| letters.contains(&(letter(self.dir_name(&self.dirs[i as usize])) as u64))).map(|i| self.below(i)).collect()
    }

    /// The number of an indexed folder.
    pub fn dir_of(&self, path: &Path) -> Option<u32> {
        let want = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let (mut at, root) = self.dirs.iter().enumerate().filter(|(_, d)| d.parent == NONE).find_map(|(i, d)| {
            let r = self.dir_name(d).to_lowercase();
            (want == r || want.starts_with(&format!("{r}\\"))).then_some((i as u32, r.len()))
        })?;
        for part in want[root..].split('\\').filter(|p| !p.is_empty()) {
            at = self.folders_in(at).find(|&i| self.dir_name(&self.dirs[i as usize]).to_lowercase() == part)?;
        }
        Some(at)
    }

    /// Only the folder itself is listed, not what is in it (or it is empty).
    pub fn is_closed(&self, dir: u32) -> bool {
        self.dirs.get(dir as usize).is_none_or(|d| d.count == 0 && self.below(dir).len() == 1)
    }
}
