//! What AetherRS wrote down when one of its programs ended by a fault. It is shown the way it would be shared, and it only
//! leaves this PC when the user pastes it somewhere.

use super::kinds::{act, keep, Act, Item, Page};

pub const PAGE: &str = "crashes";

/// So many entries have a row of their own. The report has all of them.
const MOST_ROWS: usize = 30;

pub(crate) fn page_crashes() -> Page {
    Page {
        id: PAGE,
        icon: '\u{E9D9}',
        tint: (100, 116, 139),
        section: 3,
        title: "Problem reports",
        subtitle: "What AetherRS wrote down when a program ended by a fault. Nothing is sent by itself",
        items: items(),
    }
}

/// The rows, from what the file has now.
pub(crate) fn items() -> Vec<Item> {
    rows(&aether_core::diag::redact_sensitive(&aether_core::crash::read()))
}

fn rows(text: &str) -> Vec<Item> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return vec![act(Act::Tell, "No problems", "No program of AetherRS has ended by a fault").i('\u{E73E}').g("The report")];
    }
    let mut v = vec![
        act(Act::CrashCopy, "Copy the report", "All entries, with the version of AetherRS and Windows. Names of you and this PC are left out").i('\u{E8C8}').g("The report"),
        act(Act::CrashShow, "Read the report", "Opens the same text in Notepad").i('\u{E8A5}').g("The report"),
        act(Act::CrashSend, "Report it on GitHub", "Copies the report and opens the form. Nothing is sent until you paste it there").i('\u{E774}').g("The report"),
        act(Act::CrashClear, "Delete all entries", "The report is empty afterwards").i('\u{E74D}').g("The report"),
    ];
    v.extend(lines.iter().rev().take(MOST_ROWS).map(|l| {
        let (title, what) = parts(l);
        act(Act::Tell, keep(&title), keep(what)).i('\u{E7BA}').g("Entries")
    }));
    v
}

/// "2026-12-31 10:11:12 aetherfiles 0.8.0 panic at ..." has the program and the time as its title.
fn parts(line: &str) -> (String, &str) {
    let mut p = line.splitn(5, ' ');
    match (p.next(), p.next(), p.next(), p.next(), p.next()) {
        (Some(day), Some(time), Some(app), Some(_version), Some(what)) if day.len() == 10 && time.len() == 8 => (format!("{app}, {day} {time}"), what),
        _ => ("AetherRS".into(), line),
    }
}

/// The text to share: the versions, then every entry, the oldest first.
fn report() -> String {
    let windows = aether_shell_core::takeover::diag_bundle::windows_version_summary();
    let entries = aether_core::diag::redact_sensitive(&aether_core::crash::read());
    format!("AetherRS {}\r\n{windows}\r\n\r\n{}\r\n", crate::version::display_full(), entries.trim_end().replace("\r\n", "\n").replace('\n', "\r\n"))
}

pub(crate) fn copy() -> Result<String, String> {
    if aether_core::clipboard::set_text(Default::default(), &report()) {
        Ok("The report is copied".into())
    } else {
        Err("The report could not be copied. Try again".into())
    }
}

pub(crate) fn show() -> Result<String, String> {
    let file = aether_core::crash::crash_log_path().with_file_name("report.txt");
    if !aether_core::save::keep(&file, report()) {
        return Err("The report could not be written".into());
    }
    aether_core::proc::run(None, std::path::Path::new("notepad.exe"), &[file]);
    Ok(String::new())
}

/// The address has nothing about this PC: what it says reaches GitHub before the user could read it.
pub(crate) fn send() -> Result<String, String> {
    copy()?;
    crate::os::open("https://github.com/AndroLay/AetherRS/issues/new?template=bug_report.yml");
    Ok("The report is copied. Paste it into the form under Logs".into())
}

pub(crate) fn clear() -> Result<String, String> {
    let _ = std::fs::remove_file(aether_core::crash::crash_log_path().with_file_name("report.txt"));
    aether_core::crash::clear().map(|()| "All entries are deleted".into()).map_err(|e| format!("The entries could not be deleted: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_entry_comes_first_and_old_forms_stay_readable() {
        assert_eq!(rows("\r\n").len(), 1);
        let v = rows("[1767] app=aetherwall msg=x\r\n2026-12-31 10:11:12 aetherfiles 0.8.0 panic at tabs.rs:40\r\n");
        let entries: Vec<_> = v.iter().filter(|i| i.group == "Entries").map(|i| (i.title, i.desc)).collect();
        assert_eq!(entries, [("aetherfiles, 2026-12-31 10:11:12", "panic at tabs.rs:40"), ("AetherRS", "[1767] app=aetherwall msg=x")]);
    }
}
