//! Files in the results: a thread of its own answers what is typed.
//!
//! It starts with the first letter and ends a minute after the last one, and the list of file names leaves the memory with it. While
//! nobody searches, nothing runs and nothing is kept.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use aether_core::sync::Mailbox;
use aether_index::pcindex;
use aether_shell_rt::ids::WM_W12_FXHITS;
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;

use super::file_rows::{FileRow, Places};

/// The thread waits so long for the next letter before it ends.
const HOLD: Duration = Duration::from_secs(60);
/// And so long while the list of file names is being made.
const HOLD_FOR_LIST: Duration = Duration::from_secs(600);
/// It looks for that list this often.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

struct Question {
    text: String,
    limit: usize,
    /// Not answered yet.
    open: bool,
    /// The thread is there and will see a new question.
    running: bool,
}

static QUESTION: Mutex<Question> = Mutex::new(Question { text: String::new(), limit: 0, open: false, running: false });
static ASKED: Condvar = Condvar::new();
/// The number of the latest question. Answers to earlier ones are thrown away.
static ROUND: AtomicI32 = AtomicI32::new(0);
/// The list of file names is still being made.
static INDEXING: AtomicBool = AtomicBool::new(false);

pub struct FileAnswer {
    round: i32,
    rows: Vec<FileRow>,
}

/// Answers on their way from the search thread to the shell window.
pub static FS_ANSWERS: Mailbox<FileAnswer> = Mailbox::new();
/// The latest one, for the UI.
static SHOWN: SyncCell<RefCell<FileAnswer>> = SyncCell::new(RefCell::new(FileAnswer { round: 0, rows: Vec::new() }));

fn question() -> MutexGuard<'static, Question> {
    QUESTION.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn round() -> i32 {
    ROUND.load(Ordering::SeqCst)
}

/// Asks for the best `limit` files. The answer comes as `WM_W12_FXHITS`, sometimes twice: first from the list as it was, then with
/// what changed since.
pub(super) fn ask(text: &str, limit: usize) {
    let mut q = question();
    ROUND.fetch_add(1, Ordering::SeqCst);
    q.text = text.to_string();
    q.limit = limit;
    q.open = true;
    if q.running {
        ASKED.notify_one();
    } else {
        q.running = aether_core::background::aside("file-search", answer);
    }
}

/// The shell ends: what is still being searched is of no use.
pub fn stop() {
    ROUND.fetch_add(1, Ordering::SeqCst);
}

/// The list of file names is being made, so files may be missing.
pub(super) fn indexing() -> bool {
    INDEXING.load(Ordering::Relaxed)
}

/// Takes an answer over. `false`: something else has been typed since.
pub fn accept(answer: FileAnswer) -> bool {
    let fits = answer.round == round();
    if fits {
        SHOWN.replace(answer);
    }
    fits
}

/// The files for what is typed now. `f` must not call Windows: the list is in use.
pub(super) fn with_rows<R>(f: impl FnOnce(&[FileRow]) -> R) -> R {
    let shown = SHOWN.borrow();
    f(if shown.round == round() { &shown.rows } else { &[] })
}

/// One of the files on the screen, by its place in the last answer.
pub(super) fn row(at: i32) -> Option<FileRow> {
    SHOWN.borrow().rows.get(usize::try_from(at).ok()?).cloned()
}

fn answer() {
    drop_old_list();
    let places = Places::read();
    // The list was asked for once; when the file is another one than this, it is done.
    let mut asked_for_list = false;
    let mut unusable = None;
    while let Some((text, limit, round)) = next(unusable) {
        let stale = || round != self::round();
        let say = |index: Option<&pcindex::Index>| {
            let rows = places.find(index, &text, limit, &stale);
            if !stale() {
                let _ = FS_ANSWERS.post(MSG.get(), WM_W12_FXHITS, round as usize, FileAnswer { round, rows });
            }
        };
        unusable = list_date();
        let first = pcindex::last_known();
        INDEXING.store(first.is_none(), Ordering::Relaxed);
        say(first.as_deref());
        if stale() {
            continue; // the next letter is there already
        }
        if first.is_none() && std::mem::replace(&mut asked_for_list, true) {
            continue;
        }
        if let Some(now) = pcindex::cached_current().filter(|now| !first.as_ref().is_some_and(|f| Arc::ptr_eq(f, now))) {
            INDEXING.store(false, Ordering::Relaxed);
            say(Some(&now));
        }
    }
    INDEXING.store(false, Ordering::Relaxed);
    pcindex::release_cache();
}

/// When the list of file names was last written. None: there is none.
fn list_date() -> Option<SystemTime> {
    std::fs::metadata(pcindex::file()?).ok()?.modified().ok()
}

/// Waits for a question. None: nobody asks any more, and the thread has to end. `unusable`: the date of a list that can't be read.
fn next(unusable: Option<SystemTime>) -> Option<(String, usize, i32)> {
    let mut left = if indexing() { HOLD_FOR_LIST } else { HOLD };
    let mut q = question();
    loop {
        if std::mem::take(&mut q.open) {
            return Some((q.text.clone(), q.limit, round()));
        }
        if left.is_zero() {
            q.running = false;
            return None;
        }
        let pause = if indexing() { LOOK_AGAIN.min(left) } else { left };
        let (g, wait) = ASKED.wait_timeout(q, pause).unwrap_or_else(|e| e.into_inner());
        q = g;
        if wait.timed_out() {
            left = left.saturating_sub(pause);
            // The list is there now: answer the last question again.
            q.open |= indexing() && list_date() != unusable;
        }
    }
}

/// Start used to have a list of its own. It only had names in it.
fn drop_old_list() {
    if let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("AetherRSShell")) {
        for name in ["files.idx", "files.idx.new"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        // Only when nothing else is in it.
        let _ = std::fs::remove_dir(dir);
    }
}
