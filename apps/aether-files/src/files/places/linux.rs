//! The Linux systems of WSL, for the sidebar. Only the registry is asked: touching one of these folders starts
//! Linux, and that should happen when somebody opens it, not when File Explorer does.

use crate::reg;

/// Windows' own place with all of them.
pub(crate) const ALL: &str = "shell:::{B2B4A4D1-2754-4140-A2EB-9A76D9D7CDC6}";
const PLACE: &str = r"SOFTWARE\Classes\CLSID\{B2B4A4D1-2754-4140-A2EB-9A76D9D7CDC6}\Instance\InitPropertyBag";
const SYSTEMS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
const INSTALLED: u32 = 1;

/// Name and address of each installed system, by name. Empty without WSL.
pub(crate) fn systems() -> Vec<(String, String)> {
    // `\\wsl.localhost`, or `\\wsl$` before Windows 11.
    let Some(root) = reg::get_string_lm(PLACE, "ResName") else { return Vec::new() };
    let mut out: Vec<(String, String)> = reg::subkeys(SYSTEMS)
        .iter()
        .map(|k| format!(r"{SYSTEMS}\{k}"))
        .filter(|k| reg::get_dword(k, "State") == Some(INSTALLED))
        .filter_map(|k| reg::get_string(&k, "DistributionName"))
        .map(|name| (name.clone(), format!(r"{root}\{name}")))
        .collect();
    aether_core::few::SortFew::sort_few_by(&mut out[..], |a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

/// Whether the address leads into one of them. Asking Windows about such a folder would start Linux.
pub(crate) fn holds(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.starts_with(r"\\wsl.localhost\") || p.starts_with(r"\\wsl$\")
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_folders_of_wsl_are_linux() {
        assert!(super::holds(r"\\wsl.localhost\Arch"));
        assert!(super::holds(r"\\WSL$\Arch\home"));
        assert!(!super::holds(r"\\server\wsl$"));
        assert!(!super::holds(r"C:\wsl"));
    }
}
