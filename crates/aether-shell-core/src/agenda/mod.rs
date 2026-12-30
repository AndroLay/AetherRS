//! What people write into AetherRS's own calendar, in `%LOCALAPPDATA%\AetherRS\Calendar`. No account, no internet.
//!
//! The shell and Aether Calendar both read and write here. `README.md` in this folder says how they stay out of each other's way.

pub mod cal_oauth;
mod calendars;
pub mod draft;
mod events;
pub mod linked;
mod reminders;
mod tasks;

pub use calendars::{Calendar, LINKED};
pub use draft::Draft;
pub use reminders::Reminder;
pub use tasks::{List, Task};

use std::io;
use std::path::{Path, PathBuf};

/// Where reminders come from, for the list of notifications.
pub const AUMID: &str = "AetherRS.Calendar";

/// The folder of the calendar. Made with the first thing that is written.
#[derive(Clone, Debug)]
pub struct Agenda {
    dir: PathBuf,
    /// The tasks from before there was `tasks.json`.
    todo: PathBuf,
}

impl Agenda {
    pub fn here() -> Self {
        let base = std::env::var_os("LOCALAPPDATA").map_or_else(crate::ini::install_dir, |d| PathBuf::from(d).join("AetherRS"));
        Self { dir: base.join("Calendar"), todo: crate::ini::install_dir().join("todo.txt") }
    }

    pub fn in_folder(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self { todo: dir.join("todo.txt"), dir }
    }

    /// Changes a file while no other program can. `f` gets the text and gives the new one.
    /// `whole` says whether everything in it can be read: if not, a copy is kept first, and without that copy nothing is written.
    fn change(&self, name: &str, whole: impl FnOnce(&str) -> bool, f: impl FnOnce(&str) -> String) -> io::Result<()> {
        let path = self.dir.join(name);
        let mut kept = Ok(());
        crate::ini::change_text(&path, |old| {
            if !whole(old) {
                kept = keep_copy(&path);
            }
            kept.is_ok().then(|| f(old))
        })?;
        kept
    }
}

/// `events.ics` as `events-damaged-1767139200.ics` beside it.
fn keep_copy(path: &Path) -> io::Result<()> {
    let part = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let copy = path.with_file_name(format!("{}-damaged-{secs}.{}", part(path.file_stem()), part(path.extension())));
    crate::log::log(&format!("calendar: {} is damaged, a copy is kept", part(path.file_name())));
    std::fs::copy(path, copy).map(|_| ())
}

/// The message that says so when the calendar has changed. Its number (`WPARAM`) is the program that changed it.
pub fn changed_message() -> u32 {
    // SAFETY: a constant name.
    unsafe { windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(windows::core::w!("AetherRS.CalendarChanged")) }
}

/// Tells the shell and Aether Calendar that they should read it again. Waits for nobody.
pub fn say_changed() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST};
    // SAFETY: only numbers are sent.
    let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), changed_message(), WPARAM(std::process::id() as usize), LPARAM(0)) };
}

/// A name that nothing else has, also not on another PC.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{nanos:x}-{:x}-{:x}@aether", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}
