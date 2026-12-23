//! What went wrong with one item, in words a person can act on, and the possible answers.

use std::path::{Path, PathBuf};

use crate::wide::{from_wide, pcw, to_wide_z};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    /// Win32 error code.
    pub code: u32,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Retry,
    Skip,
    /// Skip this one and every later one without asking; the list at the end shows them.
    SkipAll,
    Cancel,
}

pub enum Question<'a> {
    /// One item failed; the rest waits.
    Item(&'a Problem),
    /// Everything was tried. `Retry` runs the failed ones once more, anything else ends the transfer.
    Summary(&'a [Problem]),
}

pub type Ask<'a> = &'a mut dyn FnMut(Question) -> Answer;

/// Another program has the file open (sharing or lock violation).
pub fn is_busy(code: u32) -> bool {
    matches!(code, 32 | 33)
}

/// The usual reasons a transfer fails.
pub fn describe(code: u32) -> &'static str {
    match code {
        2 | 3 | 53 | 67 => "it is no longer there",
        5 => "you don't have permission, or it is in use",
        19 => "the disk is write-protected",
        21 | 55 | 64 | 1167 => "the drive is not connected",
        23 | 1117 => "the disk could not read or write it",
        32 | 33 => "another program is using it",
        39 | 112 => "there is not enough space on the disk",
        206 => "the name or path is too long",
        223 => "it is too large for this disk (FAT32 allows 4 GB)",
        224..=226 => "Windows security blocked it",
        362 | 389 | 395 | 404 => "OneDrive could not download it",
        1816 => "your disk quota is used up",
        _ => "Windows reported an error",
    }
}

impl Problem {
    pub fn new(path: &Path, code: u32) -> Self {
        let reason = if is_busy(code) || code == 5 {
            match users_of(path).as_slice() {
                [] => describe(code).to_string(),
                [a] => format!("{a} is using it"),
                [a, b] => format!("{a} and {b} are using it"),
                [a, rest @ ..] => format!("{a} and {} other programs are using it", rest.len()),
            }
        } else {
            match describe(code) {
                "Windows reported an error" => format!("Windows reported error {code}"),
                d => d.to_string(),
            }
        };
        Problem { path: path.to_path_buf(), code, reason }
    }

    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.display().to_string())
    }
}

/// Names of the programs that have `path` open, from Windows' Restart Manager (it only looks, nothing is closed).
fn users_of(path: &Path) -> Vec<String> {
    use windows::Win32::System::RestartManager::{RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO};
    if !path.is_file() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut session = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let wide = to_wide_z(&path.to_string_lossy());
    // SAFETY: every buffer outlives its call; the session is always ended.
    unsafe {
        if RmStartSession(&mut session, None, windows::core::PWSTR(key.as_mut_ptr())).0 != 0 {
            return out;
        }
        if RmRegisterResources(session, Some(&[pcw(&wide)]), None, None).0 == 0 {
            let mut list = vec![RM_PROCESS_INFO::default(); 8];
            let (mut needed, mut count, mut reasons) = (0u32, list.len() as u32, 0u32);
            if RmGetList(session, &mut needed, &mut count, Some(list.as_mut_ptr()), &mut reasons).0 == 0 {
                for p in &list[..(count as usize).min(list.len())] {
                    let name = from_wide(&p.strAppName);
                    if !name.is_empty() && !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
        }
        let _ = RmEndSession(session);
    }
    out
}
