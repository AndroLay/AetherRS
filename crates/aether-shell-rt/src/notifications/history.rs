//! The file next to settings.ini that keeps the notifications and what was put away over a restart.

use aether_core::few::SortFew;
use std::sync::Mutex;

use super::state::*;
use super::with;

/// Next to settings.ini.
const HISTORY_FILE: &str = "notif_history.txt";
const HISTORY_MAGIC: &str = "AETHERNOTIF 1";
const HISTORY_SAVE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// Bodies longer than this are cut on save, so one huge toast cannot bloat the file.
const HISTORY_BODY_MAX: usize = 400;

/// Larger files are treated as damaged and ignored on load.
const HISTORY_FILE_MAX: u64 = 512 * 1024;

fn history_path() -> std::path::PathBuf {
    crate::log::exe_dir().join(HISTORY_FILE)
}

/// Escape a field so one record stays on one tab-separated line.
fn hist_esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o
}

fn hist_unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('t') => o.push('\t'),
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some(x) => o.push(x),
            None => {}
        }
    }
    o
}

/// Records and dismissed keys read from the history file.
#[derive(Debug, Default)]
pub struct HistoryFile {
    pub records: Vec<NotifRecord>,
    pub dismissed: Vec<String>,
}

/// Serialize history (newest first) and dismissed keys. Caps the counts and cuts long bodies.
pub fn history_encode(recs: &[NotifRecord], dismissed: &[String]) -> String {
    let mut out = String::new();
    out.push_str(HISTORY_MAGIC);
    out.push('\n');
    for r in recs.iter().take(MAX_HISTORY) {
        let body: String = if r.body.chars().count() > HISTORY_BODY_MAX {
            let mut b: String = r.body.chars().take(HISTORY_BODY_MAX).collect();
            b.push_str("...");
            b
        } else {
            r.body.clone()
        };
        let fields = [
            "H".to_string(),
            r.win_id.to_string(),
            r.tick_ms.to_string(),
            (r.nl_source as u8).to_string(),
            hist_esc(&r.time),
            hist_esc(&r.app),
            hist_esc(&r.source),
            hist_esc(&r.title),
            hist_esc(&body),
            hist_esc(&r.aumid),
            hist_esc(&r.key),
        ];
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    for k in dismissed.iter().filter(|k| !k.is_empty()).take(MAX_DISMISSED_KEYS) {
        out.push_str("D\t");
        out.push_str(&hist_esc(k));
        out.push('\n');
    }
    out
}

/// Parse the history file. Damaged lines are skipped; a file without the header yields nothing.
pub fn history_parse(text: &str) -> HistoryFile {
    let mut out = HistoryFile::default();
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some(HISTORY_MAGIC) {
        return out;
    }
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied() {
            Some("H") if f.len() == 11 && out.records.len() < MAX_HISTORY => {
                let (Ok(win_id), Ok(tick_ms)) = (f[1].parse::<u32>(), f[2].parse::<u64>()) else {
                    continue;
                };
                out.records.push(NotifRecord {
                    id: 0,
                    win_id,
                    app: hist_unesc(f[5]),
                    source: hist_unesc(f[6]),
                    title: hist_unesc(f[7]),
                    body: hist_unesc(f[8]),
                    aumid: hist_unesc(f[9]),
                    key: hist_unesc(f[10]),
                    time: hist_unesc(f[4]),
                    tick_ms,
                    nl_source: f[3] == "1",
                });
            }
            Some("D") if f.len() == 2 && out.dismissed.len() < MAX_DISMISSED_KEYS => {
                let k = hist_unesc(f[1]);
                if !k.is_empty() {
                    out.dismissed.push(k);
                }
            }
            _ => {}
        }
    }
    out
}

/// Write to a temporary file, then replace the target, so a crash never leaves a half-written file.
pub fn history_write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Load the saved history into memory once at startup, before the notification worker runs.
pub(super) fn history_load() {
    let path = history_path();
    if std::fs::metadata(&path).map(|m| m.len() > HISTORY_FILE_MAX).unwrap_or(true) {
        return;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let file = history_parse(&String::from_utf8_lossy(&bytes));
    with(|s| s.restore(file.records, file.dismissed));
}

/// Thread `notif-history`: sleeps until something changed, waits a moment so that a burst is written once, and saves.
pub(super) fn history_saver() {
    loop {
        super::wait_for_change();
        std::thread::sleep(HISTORY_SAVE_AFTER);
        save_now();
    }
}

/// Writes the history when the file misses a change. Also called when the program ends.
pub fn save_now() {
    // One at a time: the end of the program waits for a save that is under way.
    static SAVING: Mutex<()> = Mutex::new(());
    let _one = SAVING.lock();
    let Some((recs, dismissed)) = with(|s| std::mem::take(&mut s.unsaved).then(|| (s.history.clone(), s.dismissed.snapshot())))
    else {
        return;
    };
    let mut dismissed: Vec<String> = dismissed.into_iter().collect();
    dismissed.sort_few();
    if history_write_atomic(&history_path(), &history_encode(&recs, &dismissed)).is_err() {
        with(|s| s.unsaved = true); // tried again after the pause
    }
}
