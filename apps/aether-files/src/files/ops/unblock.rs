//! Files from the internet carry a note from which zone they came. Windows warns before it opens them, and some
//! programs refuse to. Removing the note is what "Unblock" in the properties of a file does.

use std::path::{Path, PathBuf};

/// From this zone on Windows treats a file as blocked: 3 = the internet, 4 = restricted.
const INTERNET: u32 = 3;
/// How many files of a selection are looked at before the menu opens.
const LOOK_AT: usize = 16;

fn note_of(file: &Path) -> PathBuf {
    let mut p = file.as_os_str().to_os_string();
    p.push(":Zone.Identifier");
    PathBuf::from(p)
}

fn zone(note: &str) -> Option<u32> {
    note.lines().find_map(|l| l.trim().strip_prefix("ZoneId=")?.trim().parse().ok())
}

fn is_blocked(file: &Path) -> bool {
    // The addresses in the note may hold any bytes; only the zone counts.
    std::fs::read(note_of(file)).is_ok_and(|b| zone(&String::from_utf8_lossy(&b)).is_some_and(|z| z >= INTERNET))
}

/// Whether one of the first files is blocked.
pub(crate) fn any_blocked(files: impl Iterator<Item = PathBuf>) -> bool {
    files.take(LOOK_AT).any(|f| is_blocked(&f))
}

/// Unblocks the files and says how it went.
pub(crate) fn unblock(files: Vec<PathBuf>, say: impl FnOnce(String, bool) + Send + 'static) {
    std::thread::spawn(move || {
        let (mut done, mut failed) = (0, 0);
        for f in files.iter().filter(|f| is_blocked(f)) {
            // Removes only the note; the file stays as it is.
            if std::fs::remove_file(note_of(f)).is_ok() { done += 1 } else { failed += 1 }
        }
        if failed > 0 {
            say(format!("Files that could not be unblocked: {failed}"), true);
        } else {
            say(format!("Files unblocked: {done}"), false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::zone;

    #[test]
    fn the_zone_is_read_from_the_note() {
        assert_eq!(zone("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.org/\r\n"), Some(3));
        assert_eq!(zone("[ZoneTransfer]\r\nLastWriterPackageFamilyName=x\r\n"), None);
    }
}
