//! Why a program did not start or a setup failed, in plain words, and what helps. Windows only gives a number.

/// (what happened, what to do about it)
pub type Why = (&'static str, &'static str);

const AGAIN: &str = "Download it again from the maker's website.";
const RESTART: &str = "Restart the PC and try again.";
const REINSTALL: &str = "Install the program again. If that does not help, look for the parts it needs on the maker's website.";

/// The program ended by itself right after it was started. `None` = nothing says that something went wrong.
pub fn ended(code: u32) -> Option<Why> {
    Some(match code {
        0xC000_0135 | 0xC06D_007E => ("A part of the program is missing on this PC.", REINSTALL),
        0xC000_0139 | 0xC06D_007F => ("The program and one of its parts do not fit together.", REINSTALL),
        0xC000_007B => ("The program is damaged, or a part of it is for another kind of Windows.", REINSTALL),
        0xC000_0142 => ("The program could not get ready to start.", RESTART),
        0xC000_001D => ("The program needs a newer processor.", "Look for a version for older PCs."),
        0xC000_0022 => ("Windows did not let the program open something it needs.", "Right-click it and choose Run as administrator, if you trust it."),
        0xC000_0017 | 0xC000_012D => ("There is not enough memory.", "Close some programs and try again."),
        0xE043_4352 => ("The program stopped because of an error of its own.", "Look for an update, or for the version of .NET it needs."),
        c if c >= 0xC000_0000 => ("The program stopped because of an error of its own.", "Try again. If it happens every time, look for an update."),
        _ => return None,
    })
}

/// A setup ended with this number. Small numbers mean something else in every setup, so nothing is made up for them.
pub fn setup(code: u32) -> Why {
    match code {
        1601 => ("The installation service of Windows did not answer.", RESTART),
        1603 => ("Something stopped the installation half way.", "Close the program if it is open, restart the PC, and try again."),
        1618 => ("Another installation is running.", "Wait until it is done, then try again."),
        1612 | 1619 | 1620 | 1635 | 1636 => ("The setup file is damaged or incomplete.", AGAIN),
        1625 | 1643 | 1644 | 1260 => ("A rule on this PC does not allow this installation.", "Ask the person who looks after this PC."),
        1632 => ("Windows' folder for temporary files is full or can't be used.", "Free up some space and try again."),
        1633 | 1654 => ("This version is not for this kind of PC.", "Look for a version for your Windows."),
        1638 => ("Another version is installed already.", "Remove the old version first."),
        112 | 0x8007_0070 => ("There is not enough free space.", "Free up some space and try again."),
        c => ended(c).unwrap_or(("The setup reported an error.", "Close other programs, restart the PC, and try again.")),
    }
}

/// How the number is written: as Windows' own messages do, so it can be looked up.
pub fn number(code: u32) -> String {
    if code > 0xFFFF { format!("0x{code:08X}") } else { code.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_end_is_no_error() {
        for c in [0, 1, 2, 3, 259, 1223, 0x4000_0000] {
            assert_eq!(ended(c), None, "{c}");
        }
        assert!(ended(0xC000_0135).unwrap().0.contains("missing"));
        assert!(ended(0xC000_0005).is_some() && ended(0xE043_4352).is_some());
    }

    #[test]
    fn known_setup_errors_have_their_own_words() {
        let common = setup(7777);
        for c in [1601, 1603, 1618, 1619, 1625, 1632, 1633, 1638, 112, 0xC000_0135] {
            assert_ne!(setup(c), common, "{c}");
        }
        assert_eq!(number(1603), "1603");
        assert_eq!(number(0xC000_0005), "0xC0000005");
    }
}
