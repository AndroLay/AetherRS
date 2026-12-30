//! The notifications kept for the Notification Center and the notch, those on their way to the screen, and those the
//! person has put away.

use std::collections::{HashSet, VecDeque};

use super::labels::{clean_source_label, notif_group_key};
use super::{wake, DISMISSED_KEYS, HISTORY, PENDING_WIN_REMOVE};

/// One notification on its way to the screen.
#[derive(Clone, Default)]
pub struct NtNotif {
    pub app: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub aumid: String,
    pub key: String,
    pub time: String,
    pub t: u64,
}

/// Rich notification entry retained in the shared Notification Center & Notch history (RAM-only, max 50).
#[derive(Clone, Debug)]
pub struct NotifRecord {
    pub id: u64,
    pub win_id: u32,
    pub app: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub aumid: String,
    pub key: String,
    pub time: String,
    pub tick_ms: u64,
    pub nl_source: bool,
}

pub(super) const MAX_HISTORY: usize = 50;

/// Upper bound for remembered dismissals; the oldest entry is dropped first when full.
pub(super) const MAX_DISMISSED_KEYS: usize = 512;

/// Dismissed notification keys, bounded and ordered so old entries age out first.
#[derive(Default)]
pub struct DismissedKeys {
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl DismissedKeys {
    pub fn insert(&mut self, key: String) {
        if key.is_empty() || self.set.contains(&key) {
            return;
        }
        if self.order.len() >= MAX_DISMISSED_KEYS {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
    }

    pub fn contains(&self, key: &str) -> bool {
        self.set.contains(key)
    }

    pub fn snapshot(&self) -> HashSet<String> {
        self.set.clone()
    }
}

/// Return recent notifications (newest first) shared between Taskbar Notification Center and Notch.
pub fn recent_notifications() -> Vec<NotifRecord> {
    HISTORY.lock().map(|h| h.iter().cloned().collect()).unwrap_or_default()
}

/// Number of history entries, without cloning them (used by per-frame drawing).
pub fn history_len() -> usize {
    HISTORY.lock().map(|h| h.len()).unwrap_or(0)
}

/// Dismiss a single notification by its monotonic record `id` (syncs Taskbar, Notch, and Windows Action Center).
pub fn dismiss_notification(id: u64) {
    let mut removed_win_id = 0u32;
    let mut removed_key = String::new();
    if let Ok(mut h) = HISTORY.lock() {
        if let Some(rec) = h.iter().find(|r| r.id == id) {
            removed_win_id = rec.win_id;
            removed_key = rec.key.clone();
        }
        h.retain(|r| r.id != id);
    }
    if !removed_key.is_empty() {
        if let Ok(mut dk) = DISMISSED_KEYS.lock() {
            dk.insert(removed_key);
        }
    }
    if removed_win_id != 0 {
        if let Ok(mut p) = PENDING_WIN_REMOVE.lock() {
            p.push(removed_win_id);
        }
        wake();
    }
}

/// Copy a notification's readable summary (`App (Source)\nTitle\nBody`) to the Windows clipboard.
pub fn copy_notification_text(id: u64) -> bool {
    let rec = HISTORY.lock().ok().and_then(|h| h.iter().find(|r| r.id == id).cloned());
    let Some(r) = rec else {
        return false;
    };
    let mut lines: Vec<String> = Vec::new();
    let src = clean_source_label(&r.app, &r.aumid, &r.source);
    let head = if !r.app.is_empty() && !src.eq_ignore_ascii_case(&r.app) {
        format!("{} ({})", r.app, src)
    } else if !r.app.is_empty() {
        r.app.clone()
    } else {
        src
    };
    if !head.is_empty() {
        lines.push(head);
    }
    if !r.title.is_empty() {
        lines.push(r.title);
    }
    if !r.body.is_empty() {
        lines.push(r.body);
    }
    let full = lines.join("\r\n");
    if full.is_empty() {
        return false;
    }
    aether_core::clipboard::set_text(crate::state::MSG.get(), &full)
}

/// Dismiss every notification belonging to an app group (e.g. all WhatsApp notifications at once).
pub fn dismiss_notification_group(group_key: &str) {
    let mut keys = Vec::new();
    let mut win_ids = Vec::new();
    if let Ok(mut h) = HISTORY.lock() {
        h.retain(|r| {
            let same = notif_group_key(r).eq_ignore_ascii_case(group_key);
            if same {
                if !r.key.is_empty() {
                    keys.push(r.key.clone());
                }
                if r.win_id != 0 {
                    win_ids.push(r.win_id);
                }
            }
            !same
        });
    }
    if !keys.is_empty() {
        if let Ok(mut dk) = DISMISSED_KEYS.lock() {
            for k in keys {
                dk.insert(k);
            }
        }
    }
    if !win_ids.is_empty() {
        if let Ok(mut p) = PENDING_WIN_REMOVE.lock() {
            p.extend(win_ids);
        }
        wake();
    }
}

/// Clear all notifications stored in the shared Notification Center & Notch history.
pub fn clear_notifications() {
    let mut keys = Vec::new();
    let mut win_ids = Vec::new();
    if let Ok(mut h) = HISTORY.lock() {
        for r in h.iter() {
            if !r.key.is_empty() {
                keys.push(r.key.clone());
            }
            if r.win_id != 0 {
                win_ids.push(r.win_id);
            }
        }
        h.clear();
    }
    if !keys.is_empty() {
        if let Ok(mut dk) = DISMISSED_KEYS.lock() {
            for k in keys {
                dk.insert(k);
            }
        }
    }
    if !win_ids.is_empty() {
        if let Ok(mut p) = PENDING_WIN_REMOVE.lock() {
            p.extend(win_ids);
        }
        wake();
    }
}
