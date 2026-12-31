//! The user's own folders, wherever Windows has them now. OneDrive and people move them away from the profile.

use std::path::PathBuf;

use windows::core::GUID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
    SHGetKnownFolderPath, KF_FLAG_DEFAULT,
};

/// Where Windows keeps this folder. It need not exist.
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

pub fn documents() -> Option<PathBuf> {
    known(&FOLDERID_Documents)
}

pub fn downloads() -> Option<PathBuf> {
    known(&FOLDERID_Downloads)
}

pub fn pictures() -> Option<PathBuf> {
    known(&FOLDERID_Pictures)
}

pub fn videos() -> Option<PathBuf> {
    known(&FOLDERID_Videos)
}

pub fn music() -> Option<PathBuf> {
    known(&FOLDERID_Music)
}

/// The same as text, empty when Windows doesn't know the folder.
pub fn text(p: Option<PathBuf>) -> String {
    p.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}
