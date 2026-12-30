//! Makes an index and brings it up to date.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Mutex;

use aether_core::wide::{pcw, to_wide_z};
use windows::Win32::Storage::FileSystem::{GetFileAttributesExW, GetFileExInfoStandard, WIN32_FILE_ATTRIBUTE_DATA};

use super::journal::{journal_since, mark};
use super::order::{GONE, depth_first};
use super::read::{Listing, OLD, bulk_name, ft, list, long, spread, threads, walk};
use super::{BULK, Dir, Drive, File, Index, NONE, join, letter, root_path};

impl Index {
    /// Read everything below `roots` ("C:" for a whole drive). `low`: few threads, for work in the background.
    pub fn build(roots: &[String], low: bool) -> Index {
        // Taken before reading: a change made meanwhile is looked at again next time.
        let drives = roots.iter().map(|r| mark(letter(r))).collect();
        let start = roots.iter().map(|r| (NONE, r.clone(), 0, root_path(r))).collect();
        let nodes = walk(start, threads(low));
        let parents: Vec<u32> = nodes.iter().map(|n| n.parent).collect();
        let mut out = Index { drives, ..Default::default() };
        let mut to = vec![NONE; nodes.len()];
        for i in depth_first(&parents) {
            let n = &nodes[i as usize];
            to[i as usize] = out.dirs.len() as u32;
            out.push(if n.parent == NONE { NONE } else { to[n.parent as usize] }, &n.name, n.flags, &n.listing);
        }
        out.shrink();
        out
    }

    pub(super) fn push(&mut self, parent: u32, name: &str, flags: u32, l: &Listing) {
        let at = self.pool.len() as u32;
        self.pool.push_str(name);
        let text = self.pool.len() as u32;
        let first = self.files.len() as u32;
        self.dirs.push(Dir { parent, name: at, len: name.len() as u32, flags, first, count: l.files.len() as u32, frn: l.frn, date: l.date });
        self.pool.push_str(&l.names);
        self.files.extend(l.files.iter().map(|f| File { end: text + f.end, size: f.size }));
    }

    pub(super) fn shrink(&mut self) {
        self.dirs.shrink_to_fit();
        self.files.shrink_to_fit();
        self.pool.shrink_to_fit();
    }

    /// Bring the index up to date. None = nothing changed.
    pub fn refresh(&self, roots: &[String], low: bool) -> Option<(Index, usize)> {
        let workers = threads(low);
        let mut drives = Vec::new();
        let mut look: Vec<u32> = Vec::new();
        let mut by_date: Vec<u32> = Vec::new();
        let mut gone_roots: Vec<u32> = Vec::new();
        // Which drive a folder is on, by its root.
        let mut root = vec![0u32; self.dirs.len()];
        for (i, d) in self.dirs.iter().enumerate() {
            root[i] = if d.parent == NONE { i as u32 } else { root[d.parent as usize] };
        }
        for (r, d) in self.dirs.iter().enumerate().filter(|(_, d)| d.parent == NONE) {
            let letter = letter(self.dir_name(d));
            if !roots.iter().any(|r| r == self.dir_name(d)) {
                gone_roots.push(r as u32);
                continue;
            }
            let mine = |i: &usize| root[*i] == r as u32;
            let was = self.drives.iter().find(|m| m.letter == letter as u64).copied().unwrap_or_default();
            let now = mark(letter);
            match (was.journal != 0).then(|| journal_since(letter, was.journal, was.usn)).flatten() {
                Some((set, usn)) => {
                    if !set.is_empty() {
                        look.extend((0..self.dirs.len()).filter(mine).filter(|&i| set.contains(&self.dirs[i].frn)).map(|i| i as u32));
                    }
                    drives.push(Drive { usn, ..was });
                }
                None => {
                    by_date.extend((0..self.dirs.len()).filter(mine).map(|i| i as u32));
                    drives.push(now);
                }
            }
        }
        if !by_date.is_empty() {
            let found = Mutex::new(Vec::new());
            spread(by_date.len(), workers.max(if low { 1 } else { 16 }), |k| {
                let i = by_date[k];
                let w = to_wide_z(&long(&self.dir_path(i)));
                let mut a = WIN32_FILE_ATTRIBUTE_DATA::default();
                // SAFETY: a NUL-terminated path and a structure of the size this level asks for.
                let ok = unsafe { GetFileAttributesExW(pcw(&w), GetFileExInfoStandard, &mut a as *mut _ as *mut c_void) }.is_ok();
                if !ok || ft(a.ftLastWriteTime) != self.dirs[i as usize].date {
                    found.lock().unwrap_or_else(|e| e.into_inner()).push(i);
                }
            });
            look.extend(found.into_inner().unwrap_or_else(|e| e.into_inner()));
        }
        let new_roots: Vec<&String> = roots.iter().filter(|r| !self.dirs.iter().any(|d| d.parent == NONE && self.dir_name(d) == r.as_str())).collect();
        if look.is_empty() && new_roots.is_empty() && gone_roots.is_empty() {
            return None;
        }

        // Read the changed folders.
        let fresh: Mutex<HashMap<u32, Option<Listing>>> = Mutex::new(HashMap::with_capacity(look.len()));
        spread(look.len(), workers, |k| {
            let mut buf = vec![0u64; 8192];
            let l = list(&self.dir_path(look[k]), &mut buf);
            fresh.lock().unwrap_or_else(|e| e.into_inner()).insert(look[k], l);
        });
        let fresh = fresh.into_inner().unwrap_or_else(|e| e.into_inner());

        // Compare their subfolders with the known ones: gone or new.
        let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
        for (i, d) in self.dirs.iter().enumerate() {
            if d.parent != NONE && fresh.contains_key(&d.parent) {
                kids.entry(d.parent).or_default().push(i as u32);
            }
        }
        let mut drop: HashSet<u32> = gone_roots.into_iter().collect();
        let mut start: Vec<(u32, String, u32, String)> = Vec::new();
        for (&dir, l) in &fresh {
            let Some(l) = l else {
                // No longer readable. A deleted folder is also missing from its parent's list.
                drop.insert(dir);
                continue;
            };
            let old = kids.remove(&dir).unwrap_or_default();
            let mut here: HashMap<u64, &str> = l.dirs.iter().map(|(n, f)| (*f, n.as_str())).collect();
            for k in old {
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
                let flags = self.dirs[dir as usize].flags | if bulk_name(n) { BULK } else { 0 };
                start.push((OLD | dir, n.to_string(), flags, join(&base, n)));
            }
        }
        for r in new_roots {
            drives.push(mark(letter(r)));
            start.push((NONE, r.clone(), 0, root_path(r)));
        }
        // A new folder can lie inside one that is gone from its old place; `drop` decides below.
        let nodes = walk(start, workers);

        // Write a new index: the old one with the changes put in.
        let mut out = Index { drives, ..Default::default() };
        out.dirs.reserve(self.dirs.len() + nodes.len());
        out.files.reserve(self.files.len());
        out.pool.reserve(self.pool.len() + (1 << 16));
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
                _ => out.copy(self, d, parent, self.dir_name(d)),
            }
        }
        Some((out, look.len() + nodes.len()))
    }

    /// Take a folder over unchanged.
    pub(super) fn copy(&mut self, from: &Index, d: &Dir, parent: u32, name: &str) {
        let at = self.pool.len() as u32;
        self.pool.push_str(name);
        let first = self.files.len() as u32;
        let old_text = d.name + d.len;
        let text = self.pool.len() as u32;
        let mine = &from.files[d.first as usize..(d.first + d.count) as usize];
        if let Some(last) = mine.last() {
            self.pool.push_str(&from.pool[old_text as usize..last.end as usize]);
        }
        self.files.extend(mine.iter().map(|f| File { end: f.end - old_text + text, size: f.size }));
        self.dirs.push(Dir { parent, name: at, len: name.len() as u32, first, ..*d });
    }
}
