//! A list of every file name on the PC, kept on disk, so a search doesn't have to read all folders again.
//!
//! Nothing runs in between searches. When a search starts, `refresh` finds the folders that changed since the
//! last one and reads only those: from the change journal Windows keeps for a drive (readable without
//! administrator rights, though without names), or, where there is none, from each folder's own date.

mod disk;
mod find;
mod journal;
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

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::search::Query;

pub use store::{build_aside, cached_current, current, file, last_known, release_cache, run_aside};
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
}

/// Where the change journal of a drive was when the index was made. `journal` 0 = the drive has none.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Drive {
    letter: u64,
    journal: u64,
    usn: i64,
}

#[derive(Default, Debug)]
pub struct Index {
    drives: Vec<Drive>,
    dirs: Vec<Dir>,
    files: Vec<File>,
    /// All names. For each folder: its own name, then the names of its files.
    pool: String,
    plain: plain::Plain,
    trail: trail::Trail,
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

/// What to say above a list with `only_close`.
pub const ONLY_CLOSE: &str = "Nothing has exactly this name. These come close";

pub struct Hits {
    pub items: Vec<Item>,
    pub total: usize,
    /// Nothing has the words. These names only come close.
    pub only_close: bool,
    /// false = the search was stopped, or the time ran out (only filters such as `modified:` look at the files themselves).
    pub complete: bool,
}

fn pack_size(n: u64) -> u32 {
    if n < 0x8000_0000 { n as u32 } else { 0x8000_0000 | (n >> 10).min(0x7FFF_FFFF) as u32 }
}

fn unpack_size(n: u32) -> u64 {
    if n & 0x8000_0000 == 0 { n as u64 } else { ((n & 0x7FFF_FFFF) as u64) << 10 }
}

fn letter(root: &str) -> char {
    root.chars().next().unwrap_or('C')
}

/// "C:" alone would mean the current folder of that drive.
fn root_path(root: &str) -> String {
    if root.ends_with(':') { format!("{root}\\") } else { root.to_string() }
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

impl Index {
    pub fn len(&self) -> usize {
        self.files.len() + self.dirs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// Reading stopped at the limit: there are files on this PC that no search in here can find.
    pub fn is_full(&self) -> bool {
        self.files.len() >= MAX_FILES
    }

    fn dir_name(&self, d: &Dir) -> &str {
        self.pool.get(d.name as usize..(d.name + d.len) as usize).unwrap_or("")
    }

    fn file_name(&self, d: &Dir, i: u32) -> &str {
        let from = if i == d.first { d.name + d.len } else { self.files[i as usize - 1].end };
        self.pool.get(from as usize..self.files[i as usize].end as usize).unwrap_or("")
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
        self.files.get(it.file as usize).map_or(0, |f| unpack_size(f.size))
    }

    /// The number of an indexed folder.
    pub fn dir_of(&self, path: &Path) -> Option<u32> {
        let want = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let (mut at, root) = self.dirs.iter().enumerate().filter(|(_, d)| d.parent == NONE).find_map(|(i, d)| {
            let r = self.dir_name(d).to_lowercase();
            (want == r || want.starts_with(&format!("{r}\\"))).then_some((i as u32, r.len()))
        })?;
        for part in want[root..].split('\\').filter(|p| !p.is_empty()) {
            // Children always come after their parent.
            at = (at as usize + 1..self.dirs.len()).find(|&i| self.dirs[i].parent == at && self.dir_name(&self.dirs[i]).to_lowercase() == part)? as u32;
        }
        Some(at)
    }

    /// Only the folder itself is listed, not what is in it (or it is empty).
    pub fn is_closed(&self, dir: u32) -> bool {
        self.dirs.get(dir as usize).is_none_or(|d| d.count == 0 && !self.dirs[dir as usize + 1..].iter().any(|k| k.parent == dir))
    }
}
