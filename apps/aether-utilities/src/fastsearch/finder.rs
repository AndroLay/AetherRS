//! One search on a thread of its own, so that typing never waits for it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use aether_core::background::Background;
use aether_core::sync::Mailbox;
use aether_index::pcindex::{Ask, Hits, NONE, Sort};
use aether_index::search::{CatFilter, Query};
use windows::Win32::Foundation::{HWND, LPARAM};

use super::{SHOW_LIMIT, SharedIndex, WM_FOUND};

/// What a thread gets when it doesn't ask for a size.
const STACK: usize = 2 << 20;

pub(super) struct Question {
    /// The answer carries the same number.
    pub(super) round: u32,
    pub(super) list: SharedIndex,
    /// Only in these folders. None: everywhere.
    pub(super) roots: Option<Vec<PathBuf>>,
    pub(super) text: String,
    pub(super) cat: CatFilter,
    pub(super) sort: Sort,
    pub(super) budget: Duration,
}

pub(super) struct Answer {
    pub(super) round: u32,
    /// `hits` are places in this list.
    pub(super) list: SharedIndex,
    pub(super) hits: Hits,
}

/// Answers on their way to the window that asked.
static ANSWERS: Mailbox<Answer> = Mailbox::new();

/// The answer that came with a `WM_FOUND`.
pub(super) fn take(window: HWND, lp: LPARAM) -> Option<Answer> {
    ANSWERS.take(window, lp)
}

/// Sends the answer as `WM_FOUND`. Dropping what this gives back stops the search, and then there is no answer.
pub(super) fn start(window: HWND, q: Question) -> Option<Background> {
    let window = window.0 as isize;
    Background::start("search", STACK, move |stop| {
        let index = &q.list.index;
        let mut under = Vec::new();
        if let Some(roots) = &q.roots {
            under = roots.iter().filter_map(|r| index.dir_of(r)).collect();
            if under.is_empty() && !index.is_empty() {
                under.push(NONE); // nothing of it is indexed yet
            }
        }
        let query = Query::parse(&q.text);
        let ask = Ask {
            keep: &|name, is_dir| q.cat.matches(name, is_dir),
            under: &under,
            close: true,
            sort: q.sort,
            stopped: &|| stop.asked(),
            ..Ask::new(&query, SHOW_LIMIT, Instant::now() + q.budget)
        };
        let hits = index.find(&ask);
        if !stop.asked() {
            let _ = ANSWERS.post_raw(window, WM_FOUND, 0, Answer { round: q.round, list: q.list, hits });
        }
    })
}
