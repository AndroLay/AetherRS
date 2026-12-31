//! An update, how far it is, and how it ended.

use crate::updates::fetch::Stop;

/// A program with a newer version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppUpdate {
    pub id: String,
    pub name: String,
    pub from: String,
    pub to: String,
    /// Comes from the Microsoft Store.
    pub store: bool,
    /// "user" or "machine" when winget knows how it is installed.
    pub scope: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// `restart`: the PC must restart to finish.
    Done { restart: bool },
    Stopped(Stop),
}

pub type Outcome = Result<End, String>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Not looked yet.
    #[default]
    Idle,
    Checking,
    /// Looked; the list is current.
    Known,
    Failed(String),
}

/// Something that is being worked on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub text: String,
    /// How far it is, in thousandths. None = nobody knows.
    pub part: Option<u16>,
    pub can_pause: bool,
}

impl From<&str> for Work {
    fn from(t: &str) -> Self {
        Self { text: t.into(), ..Default::default() }
    }
}

/// What happens to one app or one Windows update right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Working(Work),
    /// Stopped by the user; it can go on.
    Paused(Option<u16>),
    Done { restart: bool },
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WinUpdate {
    pub title: String,
    pub downloaded: bool,
    /// Windows offers it under "Optional updates" and does not install it by itself.
    pub optional: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WinUpdateHistory {
    pub title: String,
    pub date: String,
    pub status: String,
    pub failed: bool,
}

/// What the installing copy reports: finished updates, failed ones, and whether a restart is needed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub done: u32,
    pub failed: u32,
    pub restart: bool,
    /// Settings was closed while it was paused.
    pub stopped: bool,
}

/// Interpret a `winget upgrade` / elevated helper exit code honestly (never claim success on non-zero errors).
pub fn winget_exit_outcome(code: u32) -> Outcome {
    match code {
        0 | 0x8A15_002B | 0x8A15_010D | 0x8A15_0061 => Ok(End::Done { restart: false }),
        3010 | 0x8A15_0109 => Ok(End::Done { restart: true }),
        1223 | 1602 | 0x8007_04C7 | 0x8A15_010C => Err("Cancelled".into()),
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0044 | 0x8A15_0045 | 0x8007_3D02 => {
            Err("The app is open. Close it and try again.".into())
        }
        1618 | 0x8A15_0102 => Err("Another installation is running. Try again when it is done.".into()),
        1603 => Err("The installation could not finish. Close the app or restart, then try again.".into()),
        0x8A15_0105 => Err("There is not enough room on the disk.".into()),
        0x8A15_0107 | 0x8A15_0008 => Err("The download failed. Check your internet connection.".into()),
        0x8A15_010A => Err("Restart the PC first, then try again.".into()),
        0x8A15_010F => Err("Blocked by a rule on this PC".into()),
        5 | 740 | 1925 | 0x8007_3D28 | 0x8007_0005 | 0x8007_02E4 => {
            Err("Administrator permission is required to update this app.".into())
        }
        c => Err(format!("The update failed (exit code 0x{c:08X})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_winget_says_becomes_an_answer() {
        assert!(matches!(winget_exit_outcome(0), Ok(End::Done { restart: false })));
        assert!(matches!(winget_exit_outcome(3010), Ok(End::Done { restart: true })));
        assert_eq!(winget_exit_outcome(1223).err().as_deref(), Some("Cancelled"));
        assert!(winget_exit_outcome(740).err().is_some_and(|e| e.contains("Administrator")));
        assert!(winget_exit_outcome(0x8A15_FFFF).err().is_some_and(|e| e.contains("0x8A15FFFF")));
    }
}
