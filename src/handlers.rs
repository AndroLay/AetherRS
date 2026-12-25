//! Who opens folders, and files of a kind Windows does not know, while AetherRS runs without Explorer.
//!
//! Without this, another program that opens a folder makes Windows start Explorer for one window, and an unknown file
//! ends in Windows' "Open with" window, which stays empty without Explorer and does not say which file it was for.
//!
//! Only this account is changed, and only while AetherRS is the desktop: `take` when it begins, `give_back` when Windows'
//! own desktop returns and when AetherRS is removed. Somebody else's choice, such as another file manager, is left alone.

use crate::wide::{pcw, to_wide_z};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteKeyW, RegOpenKeyExW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER, KEY_READ,
};

/// (below `Software\Classes`, arguments). Machine-wide settings are never touched.
const VERBS: [(&str, &str); 3] =
    [(r"Folder\shell\open\command", "\"%1\""), (r"Folder\shell\explore\command", "\"%1\""), (r"Unknown\shell\openas\command", "--openwith \"%1\"")];
/// Windows 10/11 `Execute Unknown` (`OpenWith.exe`) COM LocalServer32 CLSID invoked by `ShellExecuteExW`
/// from ANY terminal (CMD, PowerShell, pwsh, Nushell, Git Bash) or external app when a file type has
/// multiple `OpenWithProgids` and no `UserChoice` (e.g. `.csv`), or an unknown extension.
/// Overridden strictly per-user under `HKCU\Software\Classes` ONLY while `AetherRS only` runs without Explorer,
/// and removed cleanly on `Side-by-side`, `Apps only`, `Windows only`, and uninstall.
const EXEC_UNKNOWN_LS32: &str = r"CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}\LocalServer32";
const CLASSES: &str = r"Software\Classes";
/// Windows asks this component first; an empty value here makes it use the command.
const DELEGATE: &str = "DelegateExecute";

fn ours(command: &str) -> bool {
    command.to_ascii_lowercase().contains("\\aetherfiles.exe\"")
}

/// Under another root in tests.
pub struct Handlers {
    pub root: String,
}

impl Default for Handlers {
    fn default() -> Self {
        Self { root: CLASSES.into() }
    }
}

impl Handlers {
    /// Returns whether anything was changed.
    pub fn take(&self, files_exe: &str) -> bool {
        let mut changed = false;
        for (verb, args) in VERBS {
            let key = format!(r"{}\{verb}", self.root);
            let want = format!("\"{files_exe}\" {args}");
            let now = crate::reg::get_string(&key, "");
            let delegate = crate::reg::get_string(&key, DELEGATE);
            // Somebody else is there already.
            if now.as_deref().is_some_and(|c| !c.is_empty() && !ours(c)) || (now.is_none() && delegate.as_deref().is_some_and(|d| !d.is_empty())) {
                continue;
            }
            if now.as_deref() != Some(want.as_str()) || delegate.as_deref() != Some("") {
                changed |= crate::reg::set_string(&key, "", &want) && crate::reg::set_string(&key, DELEGATE, "");
            }
        }
        changed
    }

    /// Register our per-user COM LocalServer32 for `CLSID_ExecuteUnknown` (used only in `AetherRS only`
    /// without Explorer so terminals/shells/external apps never hit Windows 11's broken `OpenWith.exe -Embedding`).
    pub fn take_exec_unknown(&self, files_exe: &str) -> bool {
        let key = format!(r"{}\{EXEC_UNKNOWN_LS32}", self.root);
        let want = format!("\"{files_exe}\" --openwith-server");
        let now = crate::reg::get_string(&key, "");
        if now.as_deref().is_some_and(|c| !c.is_empty() && !ours(c)) {
            return false;
        }
        if now.as_deref() != Some(want.as_str()) {
            return crate::reg::set_string(&key, "", &want);
        }
        false
    }

    /// Remove our per-user `CLSID_ExecuteUnknown` LocalServer32 override cleanly.
    pub fn give_back_exec_unknown(&self) -> bool {
        let key = format!(r"{}\{EXEC_UNKNOWN_LS32}", self.root);
        if !crate::reg::get_string(&key, "").is_some_and(|c| ours(&c)) {
            return false;
        }
        crate::reg::delete_value(&key, "");
        let mut at = key.as_str();
        while at.len() > self.root.len() && remove_empty(at) {
            at = at.rsplit_once('\\').map_or("", |p| p.0);
        }
        true
    }

    /// Takes away what `take` wrote, and the keys that are empty after that.
    pub fn give_back(&self) -> bool {
        let mut changed = self.give_back_exec_unknown();
        for (verb, _) in VERBS {
            let key = format!(r"{}\{verb}", self.root);
            if !crate::reg::get_string(&key, "").is_some_and(|c| ours(&c)) {
                continue;
            }
            crate::reg::delete_value(&key, "");
            crate::reg::delete_value(&key, DELEGATE);
            let mut at = key.as_str();
            while at.len() > self.root.len() && remove_empty(at) {
                at = at.rsplit_once('\\').map_or("", |p| p.0);
            }
            changed = true;
        }
        changed
    }
}

/// Removes a key only if it holds nothing. `false` = it stays.
fn remove_empty(path: &str) -> bool {
    let p = to_wide_z(path);
    let mut key = HKEY::default();
    let (mut keys, mut values) = (1u32, 1u32);
    // SAFETY: the path ends with a zero, the counters live for the call, and the handle is closed right after it.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&p), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return false;
        }
        let read = RegQueryInfoKeyW(key, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None);
        let _ = RegCloseKey(key);
        read == ERROR_SUCCESS && keys == 0 && values == 0 && RegDeleteKeyW(HKEY_CURRENT_USER, pcw(&p)) == ERROR_SUCCESS
    }
}

fn tell_windows() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    // SAFETY: this event takes no items.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Brings the account in line with the settings. `desktop` = AetherRS runs without Explorer.
/// Also activates cleanly in `Apps only` mode when File Explorer replace mode and `catch` are enabled.
pub fn sync(desktop: bool) {
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    let catch = crate::aether_settings::model::Store::new().get("files", "catch").is_none_or(|v| v.trim() != "0");
    let want = (desktop || crate::apps::apps_only_mode()) && catch && exe.is_file() && crate::apps::files_replace_mode();
    let h = Handlers::default();
    let mut changed = if want { h.take(&exe.to_string_lossy()) } else { h.give_back() };
    // In `AetherRS only` (no Explorer), Windows 11's `OpenWith.exe` COM server (`CLSID_ExecuteUnknown`)
    // fails to render. Override it per-user in HKCU ONLY while `desktop == true` so terminals (CMD,
    // PowerShell, pwsh, Nushell, Git Bash) and external apps open files cleanly with their real paths.
    changed |= if desktop && exe.is_file() {
        h.take_exec_unknown(&exe.to_string_lossy())
    } else {
        h.give_back_exec_unknown()
    };
    if changed {
        tell_windows();
        crate::log::log(&format!("handlers: folders and unknown files are opened by {}", if want { "AetherRS" } else { "Windows" }));
    }
}

/// For the return to Windows' own desktop and for the removal of AetherRS.
pub fn give_back() {
    if Handlers::default().give_back() {
        tell_windows();
    }
}
