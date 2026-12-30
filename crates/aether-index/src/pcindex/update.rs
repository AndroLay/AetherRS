//! Makes an index and brings it up to date.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use aether_core::wide::{pcw, to_wide_z};
use windows::Win32::Storage::FileSystem::{GetFileAttributesExW, GetFileExInfoStandard, WIN32_FILE_ATTRIBUTE_DATA};

use crate::rules::Rules;

use super::journal::{journal_since, mark};
use super::order::{GONE, depth_first};
use super::read::{Listing, OLD, bulk_name, ft, list, long, spread, threads, walk};
use super::{BULK, Dir, Drive, File, Index, NONE, join, letter, root_path};

impl Index {
    /// Read everything below `roots` ("C:" for a whole drive). `low`: few threads, for work in the background.
    pub fn build(roots: &[String], rules: &Rules, low: bool) -> Index {
        // Taken before reading: a change made meanwhile is looked at again next time.
        let drives = roots.iter().map(|r| mark(letter(r))).collect();
        let start = roots.iter().map(|r| (NONE, r.clone(), 0, root_path(r))).collect();
        let nodes = walk(start, rules, threads(low));
        let parents: Vec<u32> = nodes.iter().map(|n| n.parent).collect();
        let mut out = Index { drives, rules: rules.number(), ..Default::default() };
        let mut to = vec![NONE; nodes.len()];
        for i in depth_first(&parents) {
            let n = &nodes[i as usize];
            to[i as usize] = out.dirs.len() as u32;
            out.push(if n.parent == NONE { NONE } else { to[n.parent as usize] }, &n.name, n.flags, &n.listing);
        }
        out
    }

    /// An empty list that can take folders over from this one without copying their names.
    pub(super) fn with_same_base(&self, drives: Vec<Drive>) -> Index {
        Index { drives, rules: self.rules, base: Arc::clone(&self.base), ..Default::default() }
    }

    /// Where the next folder and the next file go.
    fn next(&self) -> (u32, u32) {
        ((self.base.pool.len() + self.more.pool.len()) as u32, (self.base.files.len() + self.more.files.len()) as u32)
    }

    pub(super) fn push(&mut self, parent: u32, name: &str, flags: u32, l: &Listing) {
        let (at, first) = self.next();
        let (len, count) = (name.len() as u32, l.files.len() as u32);
        self.dirs.own().push(Dir { parent, name: at, len, flags, first, count, frn: l.frn, date: l.date });
        self.more.pool.push_str(name);
        self.more.pool.push_str(&l.names);
        self.more.files.own().extend(l.files.iter().map(|f| File { end: at + len + f.end, ..*f }));
        self.count += l.files.len();
    }

    /// Bring the index up to date. None = nothing changed. With other rules than it was made with, only what is read now follows them.
    pub fn refresh(&self, roots: &[String], rules: &Rules, low: bool) -> Option<Index> {
        let workers = threads(low);
        let mut drives = Vec::new();
        let mut look: Vec<u32> = Vec::new();
        let mut by_date: Vec<u32> = Vec::new();
        let mut gone_roots: Vec<u32> = Vec::new();
        for (r, d) in self.dirs.iter().enumerate().filter(|(_, d)| d.parent == NONE) {
            let letter = letter(self.dir_name(d));
            if !roots.iter().any(|r| r == self.dir_name(d)) {
                gone_roots.push(r as u32);
                continue;
            }
            let mine = self.below(r as u32);
            let was = self.drives.iter().find(|m| m.letter == letter as u64).copied().unwrap_or_default();
            let now = mark(letter);
            let since = if was.journal == 0 { None } else { journal_since(letter, was.journal, was.usn) };
            match since {
                Some((set, usn)) => {
                    if !set.is_empty() {
                        look.extend(mine.filter(|&i| set.contains(&self.dirs[i as usize].frn)));
                    }
                    drives.push(Drive { usn, ..was });
                }
                None if was.journal == 0 && now.journal == 0 => {
                    by_date.extend(mine);
                    drives.push(now);
                }
                // The journal is new, or doesn't reach back to the last look. A file that was written to shows nowhere else.
                None => {
                    look.extend(mine);
                    drives.push(now);
                }
            }
        }
        look.extend(self.with_another_date(&by_date, workers.max(if low { 1 } else { 16 })));
        let new_roots: Vec<&String> = roots.iter().filter(|r| !self.dirs.iter().any(|d| d.parent == NONE && self.dir_name(d) == r.as_str())).collect();
        if look.is_empty() && new_roots.is_empty() && gone_roots.is_empty() {
            return None;
        }

        // Read the changed folders.
        let fresh: Mutex<HashMap<u32, Option<Listing>>> = Mutex::new(HashMap::with_capacity(look.len()));
        spread(look.len(), workers, |k| {
            let mut buf = vec![0u64; 8192];
            let l = list(&self.dir_path(look[k]), rules, &mut buf);
            fresh.lock().unwrap_or_else(|e| e.into_inner()).insert(look[k], l);
        });
        let fresh = fresh.into_inner().unwrap_or_else(|e| e.into_inner());

        // Compare their subfolders with the known ones: gone or new.
        let mut drop: HashSet<u32> = gone_roots.into_iter().collect();
        let mut start: Vec<(u32, String, u32, String)> = Vec::new();
        for (&dir, l) in &fresh {
            let Some(l) = l else {
                // No longer readable. A deleted folder is also missing from its parent's list.
                drop.insert(dir);
                continue;
            };
            let mut here: HashMap<u64, &str> = l.dirs.iter().map(|(n, f)| (*f, n.as_str())).collect();
            for k in self.folders_in(dir) {
                let d = &self.dirs[k as usize];
                // A renamed one is read again as a new folder: what changed inside it was looked for under its old name.
                if here.get(&d.frn).is_some_and(|n| *n == self.dir_name(d)) {
                    here.remove(&d.frn);
                } else {
                    drop.insert(k);
                }
            }
            let base = self.dir_path(dir);
            for (_, n) in here {
                let flags = self.dirs[dir as usize].flags | if bulk_name(rules, n) { BULK } else { 0 };
                start.push((OLD | dir, n.to_string(), flags, join(&base, n)));
            }
        }
        for r in new_roots {
            drives.push(mark(letter(r)));
            start.push((NONE, r.clone(), 0, root_path(r)));
        }
        // A new folder can lie inside one that is gone from its old place; `drop` decides below.
        let nodes = walk(start, rules, workers);

        // Make a new list of folders. The names of those that didn't change stay where they are.
        let mut out = self.with_same_base(drives);
        out.dirs.own().reserve_exact(self.dirs.len() + nodes.len());
        // The new folders are counted on after the old ones.
        let known = self.dirs.len() as u32;
        let old = self.dirs.iter().enumerate().map(|(i, d)| if drop.contains(&(i as u32)) { GONE } else { d.parent });
        let new = nodes.iter().map(|n| match n.parent {
            NONE => NONE,
            p if p & OLD != 0 => p & !OLD,
            p => known + p,
        });
        let parents: Vec<u32> = old.chain(new).collect();
        let mut to = vec![NONE; parents.len()];
        for i in depth_first(&parents) {
            let parent = match parents[i as usize] {
                NONE => NONE,
                p => to[p as usize],
            };
            to[i as usize] = out.dirs.len() as u32;
            let Some(d) = self.dirs.get(i as usize) else {
                let n = &nodes[(i - known) as usize];
                out.push(parent, &n.name, n.flags, &n.listing);
                continue;
            };
            match fresh.get(&i) {
                Some(Some(l)) => out.push(parent, self.dir_name(d), d.flags, l),
                _ => out.take(self, d, parent),
            }
        }
        Some(out)
    }

    /// Those of the folders whose own date is not the one in the list: something in them came or went.
    pub(super) fn with_another_date(&self, folders: &[u32], workers: usize) -> Vec<u32> {
        let found = Mutex::new(Vec::new());
        spread(folders.len(), workers, |k| {
            let i = folders[k];
            let w = to_wide_z(&long(&self.dir_path(i)));
            let mut a = WIN32_FILE_ATTRIBUTE_DATA::default();
            // SAFETY: a NUL-terminated path and a structure of the size this level asks for.
            let ok = unsafe { GetFileAttributesExW(pcw(&w), GetFileExInfoStandard, &mut a as *mut _ as *mut c_void) }.is_ok();
            if !ok || ft(a.ftLastWriteTime) != self.dirs[i as usize].date {
                found.lock().unwrap_or_else(|e| e.into_inner()).push(i);
            }
        });
        found.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    /// Take a folder over unchanged from a list with the same base.
    pub(super) fn take(&mut self, from: &Index, d: &Dir, parent: u32) {
        self.count += d.count as usize;
        if (d.name as usize) < self.base.pool.len() {
            return self.dirs.own().push(Dir { parent, ..*d });
        }
        let (name, first) = self.next();
        self.dirs.own().push(Dir { parent, name, first, ..*d });
        self.more.pool.push_str(from.text_of(d));
        self.more.files.own().extend(from.files_of(d).iter().map(|f| File { end: f.end - d.name + name, ..*f }));
    }
}
