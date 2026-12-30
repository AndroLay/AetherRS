//! The text files behind notes, tasks and the sticky note.

use crate::prelude::*;
use crate::session::DIR;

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

pub(super) fn todo_path() -> String {
    format!("{}\\todo.txt", DIR.borrow())
}

/// To-do and sticky files as last read: (size, modified, text).
static TEXT_CACHE: SyncCell<RefCell<Vec<(String, u64, u64, String)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// A small text file, read again only when it changed.
pub(super) fn cached_text(path: &str) -> String {
    let (sz, mt) = std::fs::metadata(path).map_or((0, 0), |m| {
        let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        (m.len(), t)
    });
    let mut c = TEXT_CACHE.borrow_mut();
    if let Some(e) = c.iter_mut().find(|e| e.0 == path) {
        if (e.1, e.2) != (sz, mt) {
            (e.1, e.2) = (sz, mt);
            e.3 = if sz > 256 * 1024 { String::new() } else { std::fs::read_to_string(path).unwrap_or_default() };
        }
        return e.3.clone();
    }
    let text = if sz == 0 || sz > 256 * 1024 { String::new() } else { std::fs::read_to_string(path).unwrap_or_default() };
    c.push((path.to_string(), sz, mt, text.clone()));
    text
}

pub(super) fn sticky_path() -> String {
    format!("{}\\sticky.txt", DIR.borrow())
}
