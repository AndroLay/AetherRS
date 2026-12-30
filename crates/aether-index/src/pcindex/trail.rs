//! What earlier searches found out: which folders have nothing with the words.
//!
//! While somebody types, words only get longer. A folder without "rep" has no "report" either, so it is not looked at again; after
//! Backspace the answer for the shorter word is still there. Only the words count, not the filters or where was searched, so every
//! window that searches in the same list can use it. It lives as long as the list: a newer one starts without it.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::search::Word;

/// So many searches are kept, one bit per folder each: 40 KB for 300,000 folders.
const STEPS: usize = 16;

#[derive(Default, Debug)]
pub(super) struct Trail(Mutex<Vec<Step>>);

#[derive(Debug)]
struct Step {
    words: Vec<String>,
    open: Arc<Folders>,
    /// Number of folders in `open`.
    left: u32,
}

/// One bit per folder.
#[derive(Debug)]
pub(super) struct Folders(Vec<AtomicU64>);

impl Folders {
    pub(super) fn none(folders: usize) -> Folders {
        Folders((0..folders.div_ceil(64)).map(|_| AtomicU64::new(0)).collect())
    }

    pub(super) fn has(&self, folder: usize) -> bool {
        self.0[folder / 64].load(Relaxed) & (1 << (folder % 64)) != 0
    }

    pub(super) fn add(&self, folder: usize) {
        self.0[folder / 64].fetch_or(1 << (folder % 64), Relaxed);
    }
}

impl Trail {
    /// The folders that can still have something with these words. None: all of them.
    pub(super) fn open(&self, words: &[Word]) -> Option<Arc<Folders>> {
        // What has the new words has the old ones too, when each old one is a piece of a new one.
        let narrower = |old: &[String]| old.iter().all(|o| words.iter().any(|w| w.as_str().contains(o.as_str())));
        self.steps().iter().filter(|s| narrower(&s.words)).min_by_key(|s| s.left).map(|s| Arc::clone(&s.open))
    }

    /// `open`: every folder that may have something with the words. A search that was stopped doesn't know that.
    pub(super) fn keep(&self, words: &[Word], open: Folders) {
        let left = open.0.iter().map(|b| b.load(Relaxed).count_ones()).sum();
        let words: Vec<String> = words.iter().map(|w| w.as_str().to_string()).collect();
        let mut steps = self.steps();
        steps.retain(|s| s.words != words);
        if steps.len() == STEPS {
            steps.remove(0);
        }
        steps.push(Step { words, open: Arc::new(open), left });
    }

    fn steps(&self) -> MutexGuard<'_, Vec<Step>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
