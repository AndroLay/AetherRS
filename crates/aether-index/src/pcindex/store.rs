//! The one index of this PC: where it is kept, who may use it, and the program that makes it.
//!
//! A list on disk never changes. A newer one gets the next number in its name, and the older ones go as soon as no program has
//! them open any more.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use aether_core::wide::{pcw, to_wide_z};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::Owned;

use crate::rules::Rules;

use super::{Index, marks};

const NAME: &str = "names";

pub(super) fn place() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("AetherRS"))
}

/// The number in `names-7.idx`, for the name "names". Before 0.8.0 there was only `names.idx`.
pub(super) fn number(file: &str, name: &str) -> Option<u64> {
    match file.strip_prefix(name)?.strip_suffix(".idx")? {
        "" => Some(0),
        n => n.strip_prefix('-')?.parse().ok(),
    }
}

/// All files of this name in the folder, the newest first.
pub(super) fn lists(dir: &Path, name: &str) -> Vec<(u64, PathBuf)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut out: Vec<_> = files.filter_map(|f| Some((number(f.file_name().to_str()?, name)?, f.path()))).collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out
}

/// The newest one that can be read. The others are deleted, except those another program still has open.
pub(super) fn newest<T>(dir: &Path, name: &str, load: fn(&Path) -> Option<T>) -> Option<T> {
    let lists = lists(dir, name);
    let (at, newest) = lists.iter().enumerate().find_map(|(at, (_, path))| Some((at, load(path)?)))?;
    // The one before `at` can be a newer list than this, written a moment ago and not yet readable: only the older ones go.
    for (_, path) in &lists[at + 1..] {
        let _ = std::fs::remove_file(path);
    }
    Some(newest)
}

/// Where the next one goes.
pub(super) fn next(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}-{}.idx", lists(dir, name).first().map_or(1, |(n, _)| n + 1)))
}

/// Write a list as the newest one, and go on with what is on disk instead of what is in memory.
pub(super) fn keep(dir: &Path, index: Index) -> Index {
    let path = next(dir, NAME);
    index.save(&path).ok().and_then(|_| Index::load(&path)).unwrap_or(index)
}

/// The list as it was last written, without a look at what changed since.
pub fn saved() -> Option<Index> {
    newest(&place()?, NAME, Index::load)
}

/// When the list was last written. None: there is none.
pub fn written() -> Option<SystemTime> {
    let (_, path) = lists(&place()?, NAME).into_iter().next()?;
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Delete everything that was kept here.
pub fn forget() {
    let Some(dir) = place() else { return };
    for (_, path) in [lists(&dir, NAME), lists(&dir, marks::NAME)].concat() {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir(dir); // only when nothing else is in it
}

fn roots() -> Vec<String> {
    crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect()
}

/// Is it worth writing a new list? A handful of folders isn't, they are simply looked at again next time.
fn is_worth_it(index: &Index) -> bool {
    let age = written().and_then(|t| t.elapsed().ok()).unwrap_or_default();
    index.changed() >= 200 || age > Duration::from_secs(1800)
}

/// Bring it up to date. None = nothing changed. The program that makes the list writes it, not the one somebody is waiting for.
fn renew(old: &Index, low: bool) -> Option<Index> {
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    let rules = Rules::chosen();
    let new = old.refresh(&roots(), &rules, low);
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if asked.is_none_or(|t| t.elapsed().as_secs() >= 60) && (old.rules != rules.number() || new.as_ref().is_some_and(is_worth_it)) {
        *asked = Some(Instant::now());
        build_aside();
    }
    new
}

/// The up-to-date index of all fixed drives. Reads the whole PC when there is none yet and `build` is set.
pub fn current(build: bool, low: bool) -> Option<Index> {
    match saved() {
        Some(old) => Some(renew(&old, low).unwrap_or(old)),
        None => build.then(|| rebuild(low)),
    }
}

/// Read the whole PC, whatever there is already.
pub fn rebuild(low: bool) -> Index {
    let index = Index::build(&roots(), &Rules::chosen(), low);
    match place() {
        Some(dir) => keep(&dir, index),
        None => index,
    }
}

/// The index one program keeps while somebody searches, and when it was last brought up to date. `release_cache` lets it go.
struct Cached {
    index: Arc<Index>,
    /// `written` when it was opened.
    written: Option<SystemTime>,
    looked: Option<Instant>,
}

static CACHED: Mutex<Option<Cached>> = Mutex::new(None);

fn cached() -> MutexGuard<'static, Option<Cached>> {
    CACHED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The index as it is in memory or on disk, without a look at what changed since. Quick enough for the first letter.
pub fn last_known() -> Option<Arc<Index>> {
    let mut g = cached();
    if g.is_none() {
        let written = written();
        *g = Some(Cached { index: Arc::new(saved()?), written, looked: None });
    }
    g.as_ref().map(|c| c.index.clone())
}

/// The up-to-date index, without looking at the disk again for every letter. While there is none, a program of its own makes
/// one and the answer is None, so that the caller can search the disk itself.
pub fn cached_current() -> Option<Arc<Index>> {
    let Some(index) = last_known() else {
        build_aside();
        return None;
    };
    let (was_written, fresh) = cached().as_ref().map_or((None, false), |c| (c.written, c.looked.is_some_and(|t| t.elapsed().as_secs() < 3)));
    if fresh {
        return Some(index);
    }
    // Meanwhile a new list was written: less that has to be kept in memory.
    let written = written();
    let index = if written == was_written { index } else { saved().map_or(index, Arc::new) };
    let index = renew(&index, false).map_or(index, Arc::new);
    // Let go meanwhile: then it stays gone.
    if let Some(c) = cached().as_mut() {
        *c = Cached { index: index.clone(), written, looked: Some(Instant::now()) };
    }
    Some(index)
}

/// The search is closed: free the memory.
pub fn release_cache() {
    *cached() = None;
    marks::release();
}

/// Make or update the index in a small program of its own, with low priority: no memory stays behind here.
pub fn build_aside() {
    use std::os::windows::process::CommandExt;
    let exe = aether_core::log::exe_dir().join("aether.exe");
    // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS
    let _ = std::process::Command::new(exe).arg("index").creation_flags(0x0800_0000 | 0x0000_4000).spawn();
}

/// Only one program at a time does this work, as long as the answer is kept. None: another one does it.
pub(super) fn alone(work: &str) -> Option<Owned<HANDLE>> {
    let name = to_wide_z(work);
    // SAFETY: a named mutex, closed when it is dropped; the last error belongs to the call before.
    unsafe {
        let held = Owned::new(CreateMutexW(None, true, pcw(&name)).ok()?);
        (GetLastError() != ERROR_ALREADY_EXISTS).then_some(held)
    }
}

/// `aether index`: the names, and then what is in the files of the folders that were chosen for it.
pub fn run_aside() -> i32 {
    match names() {
        Some(index) => marks::renew(&index),
        None => return 0,
    }
    0
}

fn names() -> Option<Index> {
    let (_alone, dir) = (alone("AetherRS-NameIndex")?, place()?);
    let t = Instant::now();
    let rules = Rules::chosen();
    // Made with other rules: read again as a whole. Until then the old one is used.
    let index = match newest(&dir, NAME, Index::load).filter(|old| old.rules == rules.number()) {
        None => rebuild(true),
        Some(old) => match old.refresh(&roots(), &rules, true) {
            Some(new) if is_worth_it(&new) => keep(&dir, new),
            Some(new) => new,
            None => old,
        },
    };
    println!("{} files and folders, {} ms", index.len(), t.elapsed().as_millis());
    Some(index)
}
