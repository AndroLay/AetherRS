//! The one index of this PC: where it is kept, who may use it, and the program that makes it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use aether_core::wide::{pcw, to_wide_z};

use super::Index;

pub fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("AetherRS").join("names.idx"))
}

fn roots() -> Vec<String> {
    crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect()
}

/// Bring it up to date. None = nothing changed. Writes the file when that is worth it: a handful of folders isn't, they are simply
/// looked at again next time.
fn renew(old: &Index, low: bool) -> Option<Index> {
    let (new, changes) = old.refresh(&roots(), low)?;
    if let Some(path) = file() {
        let age = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs());
        if changes >= 200 || age > 1800 {
            let _ = new.save(&path);
        }
    }
    Some(new)
}

/// The up-to-date index of all fixed drives. Reads the whole PC when there is none yet and `build` is set.
pub fn current(build: bool, low: bool) -> Option<Index> {
    let path = file()?;
    let Some(old) = Index::load(&path) else {
        if !build {
            return None;
        }
        let i = Index::build(&roots(), low);
        let _ = i.save(&path);
        return Some(i);
    };
    let new = renew(&old, low);
    Some(new.unwrap_or(old))
}

/// The index one program keeps in memory while somebody searches, and when it was last brought up to date.
/// `release_cache` lets it go.
struct Cached {
    index: Arc<Index>,
    looked: Option<Instant>,
}

static CACHED: Mutex<Option<Cached>> = Mutex::new(None);

/// The index as it is in memory or on disk, without a look at what changed since. Quick enough for the first letter.
pub fn last_known() -> Option<Arc<Index>> {
    let mut g = CACHED.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(Cached { index: Arc::new(Index::load(&file()?)?), looked: None });
    }
    g.as_ref().map(|c| c.index.clone())
}

/// The up-to-date index, without reading the file again for every letter. While there is none, a program of its own makes
/// one and the answer is None, so that the caller can search the disk itself.
pub fn cached_current() -> Option<Arc<Index>> {
    let Some(index) = last_known() else {
        build_aside();
        return None;
    };
    let fresh = |c: &Cached| c.looked.is_some_and(|t| t.elapsed().as_secs() < 3);
    if CACHED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(fresh) {
        return Some(index);
    }
    let index = renew(&index, false).map_or(index, Arc::new);
    // Let go meanwhile: then it stays gone.
    if let Some(c) = CACHED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        *c = Cached { index: index.clone(), looked: Some(Instant::now()) };
    }
    Some(index)
}

/// The search is closed: free the memory.
pub fn release_cache() {
    *CACHED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Make or update the index in a small program of its own, with low priority: no memory stays behind here.
pub fn build_aside() {
    use std::os::windows::process::CommandExt;
    let exe = aether_core::log::exe_dir().join("aether.exe");
    // CREATE_NO_WINDOW and BELOW_NORMAL_PRIORITY_CLASS
    let _ = std::process::Command::new(exe).arg("index").creation_flags(0x0800_0000 | 0x0000_4000).spawn();
}

/// `aether index`: only one at a time.
pub fn run_aside() -> i32 {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    let name = to_wide_z("AetherRS-NameIndex");
    // SAFETY: a named mutex held until this program ends.
    let held = unsafe { windows::Win32::System::Threading::CreateMutexW(None, true, pcw(&name)) };
    // SAFETY: directly after the call above.
    if held.is_err() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return 0;
    }
    let t = Instant::now();
    match current(true, true) {
        Some(i) => {
            println!("{} files and folders, {} ms", i.len(), t.elapsed().as_millis());
            0
        }
        None => 1,
    }
}
