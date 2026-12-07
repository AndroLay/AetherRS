//! Optional external shell discovery shared by Settings and the File Manager.

use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::SearchPathW;

/// Find an executable through the Windows search path.
pub(crate) fn find_program(exe: &str) -> Option<String> {
    let name: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buffer = [0u16; 512];
    let len = unsafe {
        SearchPathW(PCWSTR::null(), PCWSTR(name.as_ptr()), PCWSTR::null(), Some(&mut buffer), None)
    } as usize;
    (len > 0 && len < buffer.len()).then(|| String::from_utf16_lossy(&buffer[..len]))
}

/// Resolve an installed Nushell executable across PATH, WinGet, Scoop, Cargo, Chocolatey, and Program Files.
pub(crate) fn nushell_path() -> Option<String> {
    if let Some(p) = find_program("nu.exe") {
        return Some(p);
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(&local);
        candidates.push(base.join("Programs").join("nu").join("bin").join("nu.exe"));
        candidates.push(base.join("Microsoft").join("WinGet").join("Links").join("nu.exe"));
        // WinGet packages folder scan (e.g. Nushell.Nushell_*)
        let pkgs = base.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(rd) = std::fs::read_dir(&pkgs) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("nushell") {
                    candidates.push(ent.path().join("nu.exe"));
                    candidates.push(ent.path().join("bin").join("nu.exe"));
                }
            }
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let base = PathBuf::from(&profile);
        candidates.push(base.join("scoop").join("shims").join("nu.exe"));
        candidates.push(base.join("scoop").join("apps").join("nu").join("current").join("nu.exe"));
        candidates.push(base.join(".cargo").join("bin").join("nu.exe"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let base = PathBuf::from(&pf);
        candidates.push(base.join("nu").join("bin").join("nu.exe"));
        candidates.push(base.join("Nushell").join("bin").join("nu.exe"));
    }
    candidates.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin\nu.exe"));

    for c in candidates {
        if c.is_file() {
            return Some(c.to_string_lossy().into_owned());
        }
    }
    None
}
