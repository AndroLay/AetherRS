//! Search on the disk itself, for folders that are not in the index and while there is none.

use aether_core::few::SortFew;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use aether_core::wide::{pcw, to_wide_z};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};

use crate::rules::Rules;
use crate::search::{About, Passed, Query, rank};

/// Result of `find_live`.
pub struct Found {
    /// Best matches first: (path, is folder, size).
    pub hits: Vec<(String, bool, u64)>,
    /// All matches, also those left out.
    pub total: usize,
    /// false = the search was stopped, or the time ran out before every folder was read.
    pub complete: bool,
    /// Caches, packages and build folders were not read, because there were results without them.
    pub skipped: bool,
}

pub fn fixed_drive_letters() -> Vec<char> {
    // SAFETY: only a question to Windows.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) != 0 {
            let letter = (b'A' + i as u8) as char;
            let root = to_wide_z(&format!("{letter}:\\"));
            // DRIVE_FIXED = 3
            // SAFETY: only a question to Windows.
            if unsafe { GetDriveTypeW(pcw(&root)) } == 3 {
                out.push(letter);
            }
        }
    }
    if out.is_empty() {
        out.push('C');
    }
    out
}

/// Where a search of the whole PC looks: every fixed drive without Windows and the program folders.
pub fn pc_roots() -> Vec<PathBuf> {
    const SKIP: [&str; 6] = ["windows", "program files", "program files (x86)", "programdata", "recovery", "msocache"];
    let (mut out, rules) = (Vec::new(), Rules::chosen());
    for d in fixed_drive_letters() {
        let Ok(rd) = std::fs::read_dir(format!("{d}:\\")) else { continue };
        out.extend(rd.flatten().map(|e| e.path()).filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            p.is_dir() && !rules.is_hidden(&n) && !rules.is_skipped(&p.to_string_lossy()) && !SKIP.contains(&n.as_str())
        }));
    }
    out
}

/// What the threads of `find_live` share.
#[derive(Default)]
struct Todo {
    folders: Vec<PathBuf>,
    /// Caches and build folders, read only when nothing else is left.
    bulk: Vec<PathBuf>,
    busy: usize,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Hit {
    rank: u32,
    len: usize,
    path: String,
    is_dir: bool,
    size: u64,
}

/// Search names on disk right now, without an index or a window, on several threads for at most `budget`.
/// `skip_bulk`: read caches and build folders only when nothing else was found. `stopped`: nobody waits for the answer any more.
pub fn find_live(
    roots: Vec<PathBuf>,
    query: &str,
    limit: usize,
    budget: Duration,
    skip_bulk: bool,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Found {
    let (query, rules) = (Query::parse(query), Rules::chosen());
    let end = Instant::now() + budget;
    let todo = Mutex::new(Todo { folders: roots, ..Default::default() });
    let hits = Mutex::new((Vec::<Hit>::new(), 0usize));
    let late = AtomicBool::new(false);
    let is_late = || {
        let is = Instant::now() > end || stopped();
        if is {
            late.store(true, Ordering::Relaxed);
        }
        is
    };
    let work = || {
        while !is_late() {
            let next = {
                let mut t = todo.lock().unwrap_or_else(|e| e.into_inner());
                let next = t.folders.pop().or_else(|| {
                    let wait = t.busy > 0 || (skip_bulk && hits.lock().is_ok_and(|h| h.1 > 0));
                    if wait { None } else { t.bulk.pop() }
                });
                match next {
                    Some(_) => t.busy += 1,
                    None if t.busy == 0 => return,
                    None => {}
                }
                next
            };
            let Some(dir) = next else {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            let (mut folders, mut bulk, mut found) = (Vec::new(), Vec::new(), Vec::new());
            if let Ok(rd) = std::fs::read_dir(&dir) {
                let shown = dir.to_string_lossy();
                let known = query.words_in(&shown, 0);
                for e in rd.flatten() {
                    let Ok(ft) = e.file_type() else { continue };
                    if ft.is_symlink() {
                        continue;
                    }
                    let name = e.file_name().to_string_lossy().into_owned();
                    let is_dir = ft.is_dir();
                    if is_dir && rules.is_hidden(&name) {
                        continue;
                    }
                    if query.has_words(&name, known) {
                        let size = if is_dir { 0 } else { e.metadata().map_or(0, |m| m.len()) };
                        if query.passes(&name, About { is_dir, size, changed: None }, || Cow::Borrowed(&*shown), is_late) == Passed::Yes {
                            let path = e.path().to_string_lossy().into_owned();
                            found.push(Hit { rank: rank(&name, query.words(), false), len: name.chars().count(), path, is_dir, size });
                        }
                    }
                    if is_dir && !rules.is_skipped(&crate::pcindex::join(&shown, &name)) {
                        if rules.is_bulk(&name) { &mut bulk } else { &mut folders }.push(e.path());
                    }
                }
            }
            {
                let mut t = todo.lock().unwrap_or_else(|e| e.into_inner());
                t.folders.extend(folders);
                t.bulk.extend(bulk);
                t.busy -= 1;
            }
            if !found.is_empty() {
                let mut h = hits.lock().unwrap_or_else(|e| e.into_inner());
                h.1 += found.len();
                h.0.extend(found);
                if h.0.len() > 20_000 {
                    h.0.sort_few();
                    h.0.truncate(limit);
                }
            }
        }
    };
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(work);
        }
    });
    let (mut v, total) = hits.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_few();
    v.truncate(limit);
    Found {
        hits: v.into_iter().map(|h| (h.path, h.is_dir, h.size)).collect(),
        total,
        complete: !late.into_inner(),
        skipped: todo.into_inner().is_ok_and(|t| !t.bulk.is_empty()),
    }
}
