//! The notifications kept for the Notification Center and the notch, those on their way to the screen, and those the
//! person has put away.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use super::{wake, with};
use super::labels::{clean_source_label, notif_group_key};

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
    /// The number of the toast in Windows' list, 0 when it did not come from there.
    pub win_id: u32,
    /// Set when this is a reminder of an event: it comes as a card with buttons.
    pub reminder: Option<Box<Snooze>>,
}

/// What the button "Snooze" does. The calendar gives it along, so that the cards need not know the calendar.
#[derive(Clone)]
pub struct Snooze {
    pub what: aether_shell_core::agenda::Reminder,
    pub later: fn(aether_shell_core::agenda::Reminder),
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

/// Everything the notifications remember, behind one lock (`with`). Nothing here calls Windows; a `true` that comes
/// back means that the worker has something to do (`wake`).
#[derive(Default)]
pub(super) struct State {
    pub queue: VecDeque<NtNotif>,
    /// Newest first. Shared with whoever draws it, and only copied when it changes while someone still looks.
    pub history: Arc<Vec<NotifRecord>>,
    pub dismissed: DismissedKeys,
    /// Numbers of Windows for toasts that must leave its list too.
    pub to_remove: Vec<u32>,
    /// The file does not have the last change yet.
    pub unsaved: bool,
    last_id: u64,
}

/// Most notifications that other code can have waiting.
const MAX_PUSHED: usize = 32;

/// Most that stay waiting after the worker added what it read; the oldest go first.
const MAX_READ: usize = 24;

/// The same title of the same program within this time is the same notification again.
const SAME_TITLE_MS: u64 = 20_000;

impl State {
    fn new_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// One notification from other code. Dropped when too many are waiting.
    pub fn push(&mut self, n: NtNotif) {
        if self.queue.len() < MAX_PUSHED {
            self.queue.push_back(n);
        }
    }

    /// What the worker read just now.
    pub fn push_read(&mut self, fresh: Vec<NtNotif>) {
        self.queue.extend(fresh);
        while self.queue.len() > MAX_READ {
            self.queue.pop_front();
        }
    }

    /// Forgets what this program showed before.
    pub fn forget_program(&mut self, aumid: &str) {
        let before = self.history.len();
        Arc::make_mut(&mut self.history).retain(|r| !r.aumid.eq_ignore_ascii_case(aumid));
        self.unsaved |= self.history.len() < before;
        self.queue.retain(|n| !n.aumid.eq_ignore_ascii_case(aumid));
    }

    pub fn heard_from(&self, aumid: &str, since: u64) -> bool {
        self.queue.iter().any(|n| n.aumid.eq_ignore_ascii_case(aumid))
            || self.history.iter().any(|n| n.tick_ms >= since && n.aumid.eq_ignore_ascii_case(aumid))
    }

    /// Moves what is waiting to the history and gives back what is new. `now` is the time for those that have none.
    pub fn take_new(&mut self, now: &str) -> Vec<NtNotif> {
        let mut new = Vec::new();
        for n in std::mem::take(&mut self.queue) {
            let nl = n.source.eq_ignore_ascii_case("nectarlink")
                || n.aumid.to_ascii_lowercase().contains("nectarlink")
                || n.app.to_ascii_lowercase().contains("nectarlink");
            // Deduplicate simultaneous NectarLink Windows toast + NectarLink history update,
            // and suppress burst re-toasts (e.g. WhatsApp/messaging apps re-emitting the same
            // toast text under fresh Windows IDs every few seconds).
            let dup = self.history.iter().take(24).any(|r| {
                (!n.key.is_empty() && r.key == n.key)
                    || (r.title == n.title
                        && r.body == n.body
                        && (r.app.eq_ignore_ascii_case(&n.app) || (r.nl_source && nl)))
                    || (!n.title.is_empty()
                        && r.title == n.title
                        && r.app.eq_ignore_ascii_case(&n.app)
                        && n.t != 0
                        && r.tick_ms != 0
                        && n.t.saturating_sub(r.tick_ms) < SAME_TITLE_MS)
            });
            if dup {
                continue;
            }
            self.write_down(&n, now, nl);
            new.push(n);
        }
        new
    }

    fn write_down(&mut self, n: &NtNotif, now: &str, nl_source: bool) {
        let id = self.new_id();
        let history = Arc::make_mut(&mut self.history);
        history.truncate(MAX_HISTORY - 1);
        history.insert(0, NotifRecord {
            id,
            win_id: n.win_id,
            app: n.app.clone(),
            source: clean_source_label(&n.app, &n.aumid, &n.source),
            title: n.title.clone(),
            body: n.body.clone(),
            aumid: n.aumid.clone(),
            key: n.key.clone(),
            time: if n.time.is_empty() { now.to_string() } else { n.time.clone() },
            tick_ms: n.t,
            nl_source,
        });
        self.unsaved = true;
    }

    /// Into the list, in the place of an older one with the same key.
    pub fn replace(&mut self, n: &NtNotif, now: &str) {
        self.forget_key(&n.key);
        self.write_down(n, now, false);
    }

    pub fn forget_key(&mut self, key: &str) {
        let before = self.history.len();
        Arc::make_mut(&mut self.history).retain(|r| r.key != key);
        self.unsaved |= self.history.len() < before;
    }

    /// A toast that was already in Windows' list at the start: into the history, without a card. One that the file
    /// remembered is not added again.
    pub fn seed_toast(&mut self, n: NtNotif) {
        let same = |r: &NotifRecord| r.title == n.title && r.body == n.body && r.app.eq_ignore_ascii_case(&n.app);
        if let Some(i) = self.history.iter().position(same) {
            if self.history[i].win_id != n.win_id {
                Arc::make_mut(&mut self.history)[i].win_id = n.win_id;
                self.unsaved = true;
            }
            return;
        }
        let nl = n.source.eq_ignore_ascii_case("nectarlink") || n.aumid.to_ascii_lowercase().contains("nectarlink");
        let source = clean_source_label(&n.app, &n.aumid, &n.source);
        self.seed(NtNotif { source, ..n }, nl);
    }

    /// A message of the phone that was already in NectarLink's file at the start.
    pub fn seed_message(&mut self, n: NtNotif) {
        let known = self.dismissed.contains(&n.key)
            || self.history.iter().any(|r| {
                (!n.key.is_empty() && r.key == n.key) || (r.title == n.title && r.body == n.body && r.nl_source)
            });
        if !known {
            self.seed(n, true);
        }
    }

    fn seed(&mut self, n: NtNotif, nl_source: bool) {
        if self.history.len() < MAX_HISTORY {
            let id = self.new_id();
            self.unsaved = true;
            Arc::make_mut(&mut self.history).push(NotifRecord {
                id,
                win_id: n.win_id,
                app: n.app,
                source: n.source,
                title: n.title,
                body: n.body,
                aumid: n.aumid,
                key: n.key,
                time: n.time,
                tick_ms: 0,
                nl_source,
            });
        }
    }

    /// What the file remembered of the last time.
    pub fn restore(&mut self, records: Vec<NotifRecord>, dismissed: Vec<String>) {
        for mut r in records {
            r.id = self.new_id();
            Arc::make_mut(&mut self.history).push(r);
        }
        for k in dismissed {
            self.dismissed.insert(k);
        }
    }

    /// Takes the matching notifications out and remembers that they were put away.
    pub fn put_away(&mut self, matches: impl Fn(&NotifRecord) -> bool) -> bool {
        let State { history, dismissed, to_remove, unsaved, .. } = self;
        let before = to_remove.len();
        Arc::make_mut(history).retain(|r| {
            let gone = matches(r);
            if gone {
                *unsaved = true;
                dismissed.insert(r.key.clone());
                if r.win_id != 0 {
                    to_remove.push(r.win_id);
                }
            }
            !gone
        });
        to_remove.len() > before
    }
}

/// Return recent notifications (newest first) shared between Taskbar Notification Center and Notch. No copy is made.
pub fn recent_notifications() -> Arc<Vec<NotifRecord>> {
    with(|s| s.history.clone())
}

/// One notification of the history.
pub fn find_notification(id: u64) -> Option<NotifRecord> {
    with(|s| s.history.iter().find(|r| r.id == id).cloned())
}

/// Number of history entries, without cloning them (used by per-frame drawing).
pub fn history_len() -> usize {
    with(|s| s.history.len())
}

/// Dismiss a single notification by its monotonic record `id` (syncs Taskbar, Notch, and Windows Action Center).
pub fn dismiss_notification(id: u64) {
    if with(|s| s.put_away(|r| r.id == id)) {
        wake();
    }
}

/// Copy a notification's readable summary (`App (Source)\nTitle\nBody`) to the Windows clipboard.
pub fn copy_notification_text(id: u64) -> bool {
    let Some(r) = find_notification(id) else {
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
    aether_core::clipboard::set_text(crate::win::MSG.get(), &full)
}

/// Dismiss every notification belonging to an app group (e.g. all WhatsApp notifications at once).
pub fn dismiss_notification_group(group_key: &str) {
    if with(|s| s.put_away(|r| notif_group_key(r).eq_ignore_ascii_case(group_key))) {
        wake();
    }
}

/// Clear all notifications stored in the shared Notification Center & Notch history.
pub fn clear_notifications() {
    if with(|s| s.put_away(|_| true)) {
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(app: &str, title: &str, t: u64) -> NtNotif {
        NtNotif { app: app.into(), aumid: app.into(), title: title.into(), key: format!("{app}{title}{t}"), t, ..Default::default() }
    }

    fn titles(s: &State) -> Vec<&str> {
        s.history.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn a_full_queue_takes_no_more_from_other_code() {
        let mut s = State::default();
        for i in 0..40 {
            s.push(toast("a", &i.to_string(), i));
        }
        assert_eq!(s.queue.len(), 32);
        assert_eq!(s.queue[0].title, "0", "the first ones stay");
    }

    #[test]
    fn what_the_worker_read_pushes_out_the_oldest() {
        let mut s = State::default();
        s.push_read((0..30).map(|i| toast("a", &i.to_string(), i)).collect());
        assert_eq!(s.queue.len(), 24);
        assert_eq!(s.queue[0].title, "6");
    }

    #[test]
    fn newest_first_and_never_more_than_fifty() {
        let mut s = State::default();
        for i in 1..=60 {
            s.push(toast("a", &i.to_string(), i));
            assert_eq!(s.take_new("10:00").len(), 1);
        }
        assert_eq!(s.history.len(), MAX_HISTORY);
        assert_eq!((s.history[0].title.as_str(), s.history[0].id), ("60", 60));
        assert_eq!(s.history[0].time, "10:00");
    }

    #[test]
    fn the_same_title_counts_once_within_twenty_seconds() {
        let mut s = State::default();
        for (t, body, shown) in [(1_000, "x", 1), (20_999, "y", 0), (21_000, "z", 1)] {
            s.push(NtNotif { body: body.into(), ..toast("chat", "Dana", t) });
            assert_eq!(s.take_new("").len(), shown, "at {t}");
        }
    }

    #[test]
    fn a_message_that_was_put_away_does_not_come_back() {
        let mut s = State::default();
        s.seed_message(toast("phone", "hello", 0));
        assert!(!s.put_away(|r| r.title == "hello"), "not in Windows' list, so nothing for the worker");
        s.seed_message(toast("phone", "hello", 0));
        assert!(s.history.is_empty());
    }

    #[test]
    fn putting_a_group_away_leaves_what_is_waiting() {
        let mut s = State::default();
        s.seed_toast(NtNotif { win_id: 7, ..toast("chat", "old", 0) });
        s.seed_toast(NtNotif { win_id: 8, ..toast("mail", "other", 0) });
        s.push(toast("chat", "new", 5));
        assert!(s.put_away(|r| r.app == "chat"));
        assert_eq!(s.to_remove, [7]);
        assert_eq!(titles(&s), ["other"]);
        assert_eq!(s.take_new("").len(), 1);
        assert_eq!(titles(&s), ["new", "other"]);
    }

    #[test]
    fn forgetting_a_program_clears_both_lists_but_does_not_put_away() {
        let mut s = State::default();
        s.seed_toast(toast("setup", "a", 0));
        s.push(toast("SETUP", "b", 1));
        s.forget_program("Setup");
        assert!(s.history.is_empty() && s.queue.is_empty());
        assert!(!s.dismissed.contains("setupa0"));
    }

    #[test]
    fn a_toast_leaves_windows_too_and_shows_once_after_a_restart() {
        let mut s = State::default();
        for (win_id, title) in [(3, "keep"), (4, "delete")] {
            s.push_read(vec![NtNotif { win_id, ..toast("mail", title, 1) }]);
            s.take_new("");
        }
        assert!(s.put_away(|r| r.title == "delete"));
        assert_eq!(s.to_remove, [4]);
        s.seed_toast(NtNotif { win_id: 3, ..toast("mail", "keep", 9) });
        assert_eq!(titles(&s), ["keep"]);
    }

    #[test]
    fn only_a_real_change_asks_for_saving() {
        let mut s = State::default();
        s.restore(vec![], vec!["gone".into()]);
        s.put_away(|_| true);
        s.forget_program("a");
        assert!(!s.unsaved, "nothing changed");
        s.push(toast("a", "x", 1));
        assert!(!s.unsaved, "waiting ones are not in the file");
        s.take_new("");
        assert!(std::mem::take(&mut s.unsaved));
        s.push(toast("a", "x", 1));
        s.take_new("");
        assert!(!s.unsaved, "the same one again");
        s.put_away(|_| true);
        assert!(s.unsaved);
    }

    #[test]
    fn a_restart_gives_new_numbers_and_keeps_what_was_put_away() {
        let mut old = State::default();
        old.seed_toast(toast("a", "x", 0));
        let mut s = State::default();
        s.restore(old.history.to_vec(), vec!["gone".into()]);
        assert_eq!(s.history[0].id, 1);
        assert!(s.dismissed.contains("gone"));
    }
}
