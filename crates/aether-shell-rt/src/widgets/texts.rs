//! The text files behind notes, tasks and the sticky note.

use crate::prelude::*;
use crate::session::DIR;
use aether_core::few::SortFew;
use aether_shell_core::agenda::{Agenda, List, Task};

/// Cached Quick Notes content (invalidated when file mtime/size changes).
static NOTES_CACHE: SyncCell<RefCell<(u64, u64, Vec<String>)>> = SyncCell::new(RefCell::new((0, 0, Vec::new())));

pub(super) fn notes_file_path() -> String {
    let dir = DIR.borrow().clone();
    format!("{dir}\\notes.txt")
}

pub(super) fn read_notes_lines() -> Vec<String> {
    let path = notes_file_path();
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    let sz = meta.len();
    let mt = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    {
        let c = NOTES_CACHE.borrow();
        if c.0 == sz && c.1 == mt && (!c.2.is_empty() || sz == 0) {
            return c.2.clone();
        }
    }
    let lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .take(5)
        .map(|l| l.chars().take(48).collect())
        .collect();
    *NOTES_CACHE.borrow_mut() = (sz, mt, lines.clone());
    lines
}

/// A file that was read: its name, its size, when it was changed.
type Stamp = (std::path::PathBuf, u64, u64);

/// The tasks and the sticky note as last read.
struct Kept {
    tasks: (Stamp, Vec<Task>),
    sticky: (Stamp, String),
}

const NOTHING: Stamp = (std::path::PathBuf::new(), 0, 0);
static KEPT: SyncCell<RefCell<Kept>> =
    SyncCell::new(RefCell::new(Kept { tasks: (NOTHING, Vec::new()), sticky: (NOTHING, String::new()) }));

fn stamp(path: std::path::PathBuf) -> Stamp {
    let (sz, mt) = std::fs::metadata(&path).map_or((0, 0), |m| {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        (m.len(), t)
    });
    (path, sz, mt)
}

/// What is planned for today and what is not sorted yet, read again only when the file changed.
pub(super) fn cached_tasks() -> Vec<Task> {
    let agenda = Agenda::here();
    let now = stamp(agenda.tasks_file());
    let kept = &mut KEPT.borrow_mut().tasks;
    if kept.0 != now {
        let mut all = agenda.tasks();
        all.retain(|t| t.list != List::Backlog);
        all.sort_few_by_key(|t| (t.done, t.list != List::Today, !t.high));
        *kept = (now, all);
    }
    kept.1.clone()
}

/// The sticky note, read again only when the file changed.
pub(super) fn cached_sticky() -> String {
    let now = stamp(sticky_path().into());
    let kept = &mut KEPT.borrow_mut().sticky;
    if kept.0 != now {
        let text = if now.1 > 256 * 1024 { String::new() } else { std::fs::read_to_string(&now.0).unwrap_or_default() };
        *kept = (now, text);
    }
    kept.1.clone()
}

pub(super) fn sticky_path() -> String {
    format!("{}\\sticky.txt", DIR.borrow())
}
