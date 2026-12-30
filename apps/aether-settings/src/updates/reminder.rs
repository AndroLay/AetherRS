//! The daily look for updates of programs, for a notification of the shell.

use crate::updates::kinds::AppUpdate;
use crate::updates::apps;

/// Text of the daily reminder, None when there is nothing to say.
pub fn reminder_text(list: &[AppUpdate]) -> Option<(String, String)> {
    let names: Vec<&str> = list.iter().map(|a| a.name.as_str()).collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(("An app update is available".into(), one.to_string())),
        [a, b] => Some(("2 app updates are available".into(), format!("{a} and {b}"))),
        [a, b, rest @ ..] => {
            let n = names.len();
            Some((format!("{n} app updates are available"), format!("{a}, {b} and {} more", rest.len())))
        }
    }
}

/// Should the shell look now? Once a day. A clock that was set back counts as due.
pub fn reminder_due(now: u64, last: u64) -> bool {
    now < last || now - last >= 24 * 3600
}

/// Runs one daily app-update check and returns the notification `(title, text)` when new updates are found.
pub fn check_reminder_once() -> Option<(String, String)> {
    use crate::reg::{get_string, set_string, OUR_KEY};
    const LAST: &str = "LastAppUpdateCheck";
    const SHOWN: &str = "LastAppUpdateShown";
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let last = get_string(OUR_KEY, LAST).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    if !reminder_due(now, last) {
        return None;
    }
    set_string(OUR_KEY, LAST, &now.to_string());
    let list = apps::check().ok()?;
    let key = list.iter().map(|a| format!("{}={}", a.id, a.to)).collect::<Vec<_>>().join("|");
    if get_string(OUR_KEY, SHOWN).as_deref() == Some(key.as_str()) {
        return None;
    }
    set_string(OUR_KEY, SHOWN, &key);
    reminder_text(&list)
}
