//! The one index of this PC: where it is kept, who may use it, and the program that makes it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use aether_core::wide::{pcw, to_wide_z};

use super::Index;

pub fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("AetherRS").join("names.idx"))
}

/// The up-to-date index of all fixed drives. Reads the whole PC when there is none yet and `build` is set.
pub fn current(build: bool, low: bool) -> Option<Index> {
    let path = file()?;
    let roots: Vec<String> = crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect();
    let Some(old) = Index::load(&path) else {
        if !build {
            return None;
        }
        let i = Index::build(&roots, low);
        let _ = i.save(&path);
        return Some(i);
    };
    match old.refresh(&roots, low) {
        None => Some(old),
        Some((new, changes)) => {
            // Writing it all for a handful of folders isn't worth it: they are simply looked at again next time.
            let age = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).map_or(0, |d| d.as_secs());
            if changes >= 200 || age > 1800 {
                let _ = new.save(&path);
            }
            Some(new)
        }
    }
}

/// Shared in-memory snapshot for File Explorer fast searches, refreshed incrementally via the
/// NTFS USN journal and automatically released on cancel/idle so idle RAM stays near zero.
static CACHED_INDEX: Mutex<Option<(Arc<Index>, Instant)>> = Mutex::new(None);

/// Return an up-to-date `Arc<Index>` quickly without re-reading the index file on every keystroke.
/// If no index exists on disk yet and `allow_build` is false, spawns `build_aside()` and returns `None`
/// so the caller can run an immediate parallel live search without stalling.
pub fn cached_current(allow_build: bool) -> Option<Arc<Index>> {
    let roots: Vec<String> = crate::live::fixed_drive_letters().iter().map(|l| format!("{l}:")).collect();
    let prev = {
        let g = CACHED_INDEX.lock().unwrap_or_else(|e| e.into_inner());
        g.clone()
    };
    if let Some((idx, checked_at)) = prev {
        if checked_at.elapsed().as_secs() < 3 {
            return Some(idx);
        }
        let refreshed = match idx.refresh(&roots, false) {
            Some((new_idx, changes)) => {
                if let Some(p) = file() {
                    if changes >= 200 {
                        let _ = new_idx.save(&p);
                    }
                }
                Arc::new(new_idx)
            }
            None => idx,
        };
        if let Ok(mut g) = CACHED_INDEX.lock() {
            *g = Some((Arc::clone(&refreshed), Instant::now()));
        }
        return Some(refreshed);
    }
    let loaded = current(allow_build, false);
    if loaded.is_none() && !allow_build {
        build_aside();
        return None;
    }
    let arc = Arc::new(loaded?);
    if let Ok(mut g) = CACHED_INDEX.lock() {
        *g = Some((Arc::clone(&arc), Instant::now()));
    }
    Some(arc)
}

/// Free the cached in-memory index snapshot once search closes.
pub fn release_cache() {
    if let Ok(mut g) = CACHED_INDEX.lock() {
        *g = None;
    }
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
