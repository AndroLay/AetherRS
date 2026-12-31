//! Texts and paths from Windows: links, versions, environment variables.

use std::ffi::c_void;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ};
use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use crate::prelude::*;

/// lower case, one character for one character.
pub fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// copies at most `cch - 1` UTF-16 units (keeps room for the NUL).
pub fn copy_wide(s: &str, cch: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(cch.saturating_sub(1)).collect();
    String::from_utf16_lossy(&units)
}

/// FileDescription from the exe's version resource, or None.
pub fn file_description(exe: &str, cch: usize) -> Option<String> {
    aether_core::pe_info::version_field(exe, "FileDescription").map(|d| copy_wide(&d, cch))
}

/// MAX_PATH as usize: 260 characters with the NUL.
pub(super) const MAX_PATH: usize = 260;

/// frees shell memory. A null pointer is ignored.
pub(super) fn co_free(p: *mut u16) {
    if !p.is_null() {
        unsafe { CoTaskMemFree(Some(p as *const c_void)) };
    }
}

/// Empty when it fails or doesn't fit in `MAX_PATH`.
pub(super) fn windows_directory() -> String {
    let mut buf = [0u16; MAX_PATH];
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
    if n == 0 || n >= MAX_PATH {
        return String::new();
    }
    from_wide(&buf[..n])
}

/// None when the result is 0 or longer than `MAX_PATH`.
pub(super) fn expand_env(entry: &str) -> Option<String> {
    let source = to_wide_z(entry);
    let mut buf = [0u16; MAX_PATH];
    let n = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(crate::wide::pcw(&source), Some(&mut buf[..])) } as usize;
    if n == 0 || n > MAX_PATH {
        return None;
    }
    Some(from_wide(&buf[..]))
}

/// The target of a `.lnk`, through `IShellLinkW` + `IPersistFile`. None when a step fails.
pub(crate) fn shell_link_target(path: &str) -> Option<String> {
    let wp = to_wide_z(path);
    let sl: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }.ok()?;
    let pf: IPersistFile = sl.cast::<IPersistFile>().ok()?;
    unsafe { pf.Load(pcw(&wp), STGM_READ) }.ok()?;
    let mut t = [0u16; MAX_PATH];
    unsafe { sl.GetPath(&mut t[..], std::ptr::null_mut(), 0) }.ok()?;
    Some(from_wide(&t[..]))
}

/// the part after the last `\`, `/`, or `:`.
pub(super) fn path_find_file_name(p: &str) -> &str {
    match p.rfind(|c: char| c == '\\' || c == '/' || c == ':') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// the last dot after the last separator, dot included. "" when there is none.
pub(super) fn path_extension(p: &str) -> &str {
    let mut titik: Option<usize> = None;
    for (i, c) in p.char_indices() {
        match c {
            '\\' | '/' | ':' => titik = None,
            '.' => titik = Some(i),
            _ => {}
        }
    }
    match titik {
        Some(i) => &p[i..],
        None => "",
    }
}

/// drops the extension (with its dot).
pub(super) fn path_remove_extension(name: &str) -> String {
    let ext = path_extension(name);
    name[..name.len() - ext.len()].to_string()
}

/// The part after the last separator (`\`, `/`, `:`).
pub fn path_file_part(p: &str) -> &str {
    match p.rfind(['\\', '/', ':']) {
        Some(i) => &p[i + 1..],
        None => p,
    }
}
