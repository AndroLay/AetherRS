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

/// Folder open/explore verbs (used when File Explorer replacement + catch is enabled).
const FOLDER_VERBS: [(&str, &str); 2] = [
    (r"Folder\shell\open\command", "\"%1\""),
    (r"Folder\shell\explore\command", "\"%1\""),
];
/// (below `Software\Classes`, arguments). Machine-wide settings are never touched.
const VERBS: [(&str, &str); 3] =
    [(r"Folder\shell\open\command", "\"%1\""), (r"Folder\shell\explore\command", "\"%1\""), (r"Unknown\shell\openas\command", "--openwith \"%1\"")];
/// Windows 10/11 fallback shell verbs that otherwise delegate to `CLSID_ExecuteUnknown` (`OpenWith.exe -Embedding`).
/// In `AetherRS only` mode (without Explorer), Windows 11's `OpenWith.exe` cannot render AND `CLSID_ExecuteUnknown`
/// has `AppId` with `RunAs = Interactive User` in HKLM so COM SCM ignores HKCU `LocalServer32` whenever
/// `DelegateExecute` is still set. Clearing `DelegateExecute = ""` per-user on all 6 verbs makes `ShellExecuteExW`
/// from ANY terminal, AI tool, browser, or 32/64-bit external app pass the real file path directly to
/// `aetherfiles.exe --openwith "%1"` (including `.md` / ambiguous extensions routed through `Undecided`).
const OPENWITH_DESKTOP_VERBS: [(&str, &str); 6] = [
    (r"Undecided\shell\open\command", "--openwith \"%1\""),
    (r"Unknown\shell\openas\command", "--openwith \"%1\""),
    (r"Unknown\shell\Open\command", "--openwith \"%1\""),
    (r"Unknown\shell\OpenWithSetDefaultOn\command", "--openwith \"%1\""),
    (r"Unknown\shell\InvokeDefaultVerbInOtherProcess\command", "--openwith \"%1\""),
    (r"AllProtocols\shell\openas\command", "--openwith \"%1\""),
];
/// Windows 10/11 `Execute Unknown` (`OpenWith.exe`) COM LocalServer32 CLSIDs (64-bit & WOW6432Node).
/// Overridden strictly per-user under `HKCU\Software\Classes` ONLY while `AetherRS only` runs without Explorer,
/// and removed cleanly on `Side-by-side`, `Apps only`, `Windows only`, and uninstall.
const EXEC_UNKNOWN_CLSIDS: [&str; 2] = [
    r"CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}",
    r"WOW6432Node\CLSID\{e44e9428-bdbc-4987-a099-40dc8fd255e7}",
];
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
    fn take_verbs(&self, files_exe: &str, verbs: &[(&str, &str)]) -> bool {
        let mut changed = false;
        for (verb, args) in verbs {
            let key = format!(r"{}\{verb}", self.root);
            let want = format!("\"{files_exe}\" {args}");
            let now = crate::reg::get_string(&key, "");
            let delegate = crate::reg::get_string(&key, DELEGATE);
            // Somebody else is there already.
            if now.as_deref().is_some_and(|c| !c.is_empty() && !ours(c))
                || (now.is_none() && delegate.as_deref().is_some_and(|d| !d.is_empty()))
            {
                continue;
            }
            if now.as_deref() != Some(want.as_str()) || delegate.as_deref() != Some("") {
                changed |= crate::reg::set_string(&key, "", &want) && crate::reg::set_string(&key, DELEGATE, "");
            }
        }
        changed
    }

    fn give_back_verbs(&self, verbs: &[(&str, &str)]) -> bool {
        let mut changed = false;
        for (verb, _) in verbs {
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

    /// Returns whether anything was changed.
    pub fn take(&self, files_exe: &str) -> bool {
        self.take_verbs(files_exe, &VERBS)
    }

    /// Remove only folder verbs (leaving desktop OpenWith fallbacks to `give_back_exec_unknown`).
    pub fn give_back_folders(&self) -> bool {
        self.give_back_verbs(&FOLDER_VERBS)
    }

    /// Register our per-user Open With shell verbs (`Undecided`, `Unknown\*`, `AllProtocols`) AND
    /// COM LocalServer32 overrides for `CLSID_ExecuteUnknown` (64-bit & WOW6432Node) used ONLY in
    /// `AetherRS only` without Explorer so terminals, AI tools, and external apps never hit Windows 11's
    /// broken `OpenWith.exe -Embedding`.
    pub fn take_exec_unknown(&self, files_exe: &str) -> bool {
        let mut changed = self.take_verbs(files_exe, &OPENWITH_DESKTOP_VERBS);
        let want = format!("\"{files_exe}\" --openwith-server");
        for clsid in EXEC_UNKNOWN_CLSIDS {
            let parent = format!(r"{}\{clsid}", self.root);
            let ls32 = format!(r"{parent}\LocalServer32");
            let now = crate::reg::get_string(&ls32, "");
            if now.as_deref().is_some_and(|c| !c.is_empty() && !ours(c)) {
                continue;
            }
            if now.as_deref() != Some(want.as_str()) {
                changed |= crate::reg::set_string(&ls32, "", &want);
            }
            // Clear inherited HKLM AppId (`RunAs = Interactive User`) per-user while our LocalServer32 owns it.
            if crate::reg::get_string(&parent, "AppId").as_deref() != Some("") {
                changed |= crate::reg::set_string(&parent, "AppId", "");
            }
        }
        changed
    }

    /// Remove our per-user `Undecided`/`Unknown`/`AllProtocols` and `CLSID_ExecuteUnknown` overrides cleanly.
    /// Set `keep_unknown_openas = true` when `Apps only` still wants `Unknown\shell\openas\command`.
    pub fn give_back_exec_unknown_opts(&self, keep_unknown_openas: bool) -> bool {
        let mut changed = false;
        for pair in OPENWITH_DESKTOP_VERBS {
            if keep_unknown_openas && pair.0.eq_ignore_ascii_case(r"Unknown\shell\openas\command") {
                continue;
            }
            changed |= self.give_back_verbs(&[pair]);
        }
        for clsid in EXEC_UNKNOWN_CLSIDS {
            let parent = format!(r"{}\{clsid}", self.root);
            let ls32 = format!(r"{parent}\LocalServer32");
            let ls_ours = crate::reg::get_string(&ls32, "").is_some_and(|c| ours(&c));
            let appid_empty = crate::reg::get_string(&parent, "AppId").as_deref() == Some("");
            if !ls_ours && !appid_empty {
                continue;
            }
            if ls_ours {
                crate::reg::delete_value(&ls32, "");
            }
            if appid_empty {
                crate::reg::delete_value(&parent, "AppId");
            }
            let mut at = ls32.as_str();
            while at.len() > self.root.len() && remove_empty(at) {
                at = at.rsplit_once('\\').map_or("", |p| p.0);
            }
            // Also prune parent if LocalServer32 was already absent.
            let mut pat = parent.as_str();
            while pat.len() > self.root.len() && remove_empty(pat) {
                pat = pat.rsplit_once('\\').map_or("", |p| p.0);
            }
            changed = true;
        }
        changed
    }

    /// Remove our per-user `CLSID_ExecuteUnknown` and desktop OpenWith overrides cleanly.
    pub fn give_back_exec_unknown(&self) -> bool {
        self.give_back_exec_unknown_opts(false)
    }

    /// Takes away what `take` and `take_exec_unknown` wrote, and the keys that are empty after that.
    pub fn give_back(&self) -> bool {
        let mut changed = self.give_back_exec_unknown();
        changed |= self.give_back_verbs(&VERBS);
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
    super::snap_popup::sync(desktop);
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    let catch = aether_core::ini::IniStore::new().get("files", "catch").is_none_or(|v| v.trim() != "0");
    let want = (desktop || crate::programs::apps::apps_only_mode()) && catch && exe.is_file() && crate::programs::apps::files_replace_mode();
    let h = Handlers::default();
    let exe_s = exe.to_string_lossy();
    let mut changed = if want { h.take(&exe_s) } else { h.give_back_folders() };
    // In `AetherRS only` (no Explorer), Windows 11's `OpenWith.exe` cannot render. Override all 6
    // `Undecided`/`Unknown`/`AllProtocols` verbs + `CLSID_ExecuteUnknown` per-user ONLY while `desktop == true`
    // so terminals (CMD, PowerShell, pwsh, Antigravity/Electron, Git Bash) and external apps pass real paths.
    changed |= if desktop && exe.is_file() {
        h.take_exec_unknown(&exe_s)
    } else {
        h.give_back_exec_unknown_opts(want)
    };
    if changed {
        tell_windows();
        crate::log::log(&format!("handlers: folders and unknown files are opened by {}", if want { "AetherRS" } else { "Windows" }));
    }
}

/// For the return to Windows' own desktop and for the removal of AetherRS.
pub fn give_back() {
    super::snap_popup::sync(false);
    if Handlers::default().give_back() {
        tell_windows();
    }
}
