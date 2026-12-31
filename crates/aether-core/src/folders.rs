//! The user's own folders, wherever Windows has them now. OneDrive and people move them away from the profile.

use std::path::PathBuf;

use windows::core::GUID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

pub fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the id lives for the call; the text is copied and then given back with the call that belongs to it.
    let path = unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        path
    };
    path.ok().filter(|p| !p.is_empty()).map(PathBuf::from)
}

pub fn desktop() -> Option<PathBuf> {
    known(&FOLDERID_Desktop)
}
