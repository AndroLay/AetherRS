//! `settings.ini` with a memory for reading, undo, and telling the shell about a change.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ASFW_ANY, FindWindowExW, FindWindowW, HWND_BROADCAST, HWND_MESSAGE, PostMessageW,
    RegisterWindowMessageW,
};
use windows::core::{PCWSTR, w};

use crate::aether_settings::model::kinds::{Item, Kind};
use crate::wide::from_wide;

pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("aethershell.exe").is_file() {
        return own;
    }
    running_shell_dir().unwrap_or(own)
}

fn running_shell_dir() -> Option<PathBuf> {
    // SAFETY: snapshot and process handles are closed; local buffer.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case("aethershell.exe") {
                    if let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                        let mut buf = [0u16; 1024];
                        let mut n = buf.len() as u32;
                        if QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                            found = Path::new(&String::from_utf16_lossy(&buf[..n as usize])).parent().map(Path::to_path_buf);
                        }
                        let _ = CloseHandle(hp);
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// settings.ini access with an in-memory read cache so WM_PAINT never hits disk per frame,
/// plus a 30-step session undo stack (`71-14` / `G5`, Ctrl+Z in Settings).
pub struct Store {
    pub ini: PathBuf,
    pub(crate) cache: std::cell::RefCell<std::collections::HashMap<(String, String), Option<String>>>,
    pub(crate) undo: std::cell::RefCell<Vec<(String, String, Option<String>)>>,
}

impl Store {
    pub fn new() -> Self {
        Store {
            ini: install_dir().join("settings.ini"),
            cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            undo: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// Another file of the same kind.
    pub fn at(ini: PathBuf) -> Self {
        Store { ini, cache: Default::default(), undo: Default::default() }
    }

    pub fn clear_cache(&self) {
        self.cache.borrow_mut().clear();
    }

    pub fn get(&self, sec: &str, key: &str) -> Option<String> {
        let k_key = (sec.to_ascii_lowercase(), key.to_ascii_lowercase());
        if let Some(hit) = self.cache.borrow().get(&k_key) {
            return hit.clone();
        }
        if sec == crate::aether_settings::model::windows::SECTION {
            let now = crate::aether_settings::model::windows::get(key);
            self.cache.borrow_mut().insert(k_key, now.clone());
            return now;
        }
        let out = crate::ini::IniStore::from_path(&self.ini).profile_string(sec, key);
        self.cache.borrow_mut().insert(k_key, out.clone());
        out
    }

    pub fn set(&self, sec: &str, key: &str, val: Option<&str>) -> bool {
        // A size that was pulled at Start's edges wins over the choice, so a new choice takes it away.
        if sec == "shell" && key == "start_size" {
            for pulled in ["startW", "startH", "startY"] {
                if self.get(sec, pulled).is_some() {
                    self.set_raw(sec, pulled, None);
                }
            }
        }
        let prev = self.get(sec, key);
        let ok = self.set_raw(sec, key, val);
        if ok && prev.as_deref() != val {
            let mut u = self.undo.borrow_mut();
            if u.len() >= 30 {
                u.remove(0);
            }
            u.push((sec.to_string(), key.to_string(), prev));
        }
        ok
    }

    /// Undo the most recent setting change in this session (`Ctrl+Z`, `71-14` / `G5`).
    pub fn undo_last(&self) -> Option<(String, String, Option<String>)> {
        let (sec, key, prev) = self.undo.borrow_mut().pop()?;
        if self.set_raw(&sec, &key, prev.as_deref()) {
            Some((sec, key, prev))
        } else {
            None
        }
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.borrow().len()
    }

    pub(crate) fn set_raw(&self, sec: &str, key: &str, val: Option<&str>) -> bool {
        if sec == crate::aether_settings::model::windows::SECTION {
            let ok = crate::aether_settings::model::windows::set(key, val);
            self.cache.borrow_mut().insert((sec.to_ascii_lowercase(), key.to_ascii_lowercase()), crate::aether_settings::model::windows::get(key));
            return ok;
        }
        let ini = crate::ini::IniStore::from_path(&self.ini);
        let ok = match val {
            Some(v) => ini.set(sec, key, v),
            None => ini.delete(sec, key),
        }
        .is_ok();
        if ok {
            let k_key = (sec.to_ascii_lowercase(), key.to_ascii_lowercase());
            self.cache.borrow_mut().insert(k_key, val.map(str::to_string));
        }
        ok
    }

    /// Whether the row's condition is met (no condition = always).
    pub fn req_ok(&self, it: &Item) -> bool {
        let Some(r) = it.req else { return true };
        let v = self.get(r.sec, r.key).unwrap_or_else(|| r.def.to_string());
        let v = v.trim();
        // `!2` = anything but 2.
        if let Some(not) = r.want.strip_prefix('!') {
            return !v.eq_ignore_ascii_case(not);
        }
        // Toggle values: any non-zero number counts as "1".
        if r.want == "1" || r.want == "0" {
            if let Ok(n) = v.parse::<i32>() {
                return (n != 0) == (r.want == "1");
            }
        }
        v.eq_ignore_ascii_case(r.want)
    }

    pub fn toggle(&self, it: &Item) -> bool {
        match it.kind {
            Kind::Toggle { def } => match self.get(it.sec, it.key) {
                Some(v) => v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(def),
                None => def,
            },
            Kind::ListMember { item } => self.list(it).iter().any(|x| x.eq_ignore_ascii_case(item)),
            _ => false,
        }
    }

    pub(crate) fn list(&self, it: &Item) -> Vec<String> {
        self.get(it.sec, it.key)
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn set_toggle(&self, it: &Item, on: bool) -> bool {
        match it.kind {
            Kind::Toggle { .. } => self.chosen(it, self.set(it.sec, it.key, Some(if on { "1" } else { "0" }))),
            Kind::ListMember { item } => {
                let mut l = self.list(it);
                l.retain(|x| !x.eq_ignore_ascii_case(item));
                if on {
                    l.push(item.to_string());
                }
                self.set(it.sec, it.key, Some(&l.join(",")))
            }
            _ => false,
        }
    }

    /// Index of the active option for `Choice` (unknown value = default).
    pub fn choice(&self, it: &Item) -> usize {
        let Kind::Choice { def, opts } = &it.kind else { return 0 };
        let cur = self.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        opts.iter()
            .position(|(v, _)| v.eq_ignore_ascii_case(cur.trim()))
            .or_else(|| opts.iter().position(|(v, _)| v == def))
            .unwrap_or(0)
    }

    pub fn set_choice(&self, it: &Item, idx: usize) -> bool {
        let Kind::Choice { opts, .. } = &it.kind else { return false };
        let Some((v, _)) = opts.get(idx) else { return false };
        // Empty value = delete the key so the shell uses its automatic behavior.
        self.chosen(it, self.set(it.sec, it.key, (!v.is_empty()).then_some(*v)))
    }

    pub fn slider(&self, it: &Item) -> i32 {
        let Kind::Slider { def, min, max, .. } = &it.kind else { return 0 };
        self.get(it.sec, it.key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(*def)
            .clamp(*min, *max)
    }

    pub fn set_slider(&self, it: &Item, val: i32) -> bool {
        let Kind::Slider { min, max, .. } = &it.kind else { return false };
        let clamped = val.clamp(*min, *max).to_string();
        self.chosen(it, self.set(it.sec, it.key, Some(&clamped)))
    }

    /// The user changed this row: the look of the notch is their own then (`notch_look::OWN`).
    pub(crate) fn chosen(&self, it: &Item, ok: bool) -> bool {
        use aether_schema::notch_look as look;
        if ok && it.sec == "shell" && look::usual(it.key).is_some() && self.get("shell", look::OWN).as_deref() != Some("1") {
            self.set_raw("shell", look::OWN, Some("1"));
        }
        ok
    }
}

/// The shell's message window (class `AetherRSShellMsg`), if the shell is running.
pub(crate) fn shell_window() -> Option<HWND> {
    // SAFETY: only looks up a window by class name.
    unsafe {
        // What is asked of it next may open a window, which should come to the front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        (!h.0.is_null()).then_some(h)
    }
}

pub fn shell_running() -> bool {
    shell_window().is_some()
}

/// Broadcast `AetherRS.SettingsChanged` to the running shell, live wallpaper, and every open AetherRS app.
/// Returns false when the shell itself is not running.
pub fn notify_shell() -> bool {
    let shell_ok = shell_window().is_some();
    // SAFETY: static message name; PostMessageW does not wait.
    let msg = unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) };
    if msg != 0 {
        // Every AetherRS top-level window (including AetherRSShellMsg and AetherRSWall) listens for this message.
        // SAFETY: non-blocking broadcast of a registered message without pointers.
        let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0)) };
    }
    if !shell_ok {
        sync_livewall_standalone();
    }
    shell_ok
}

/// Start `aetherwall.exe` directly when live wallpaper is switched on while the AetherRS desktop shell is off.
fn sync_livewall_standalone() {
    let store = Store::new();
    let on = store.get("livewall", "on").is_some_and(|v| v.trim() == "1");
    let allow = store.get("shell", "wallpaperapps").map_or(true, |v| v.trim() != "0");
    if !on || !allow {
        return;
    }
    // SAFETY: static class/title lookup.
    let running = unsafe { FindWindowW(w!("AetherRSWall"), w!("AetherRS live wallpaper")) }
        .ok()
        .is_some_and(|h| !h.0.is_null());
    if running {
        return;
    }
    let exe = install_dir().join("aetherwall.exe");
    if exe.is_file() {
        aether_core::save::noted("live wallpaper", aether_core::start::Command::new(exe).current_dir(install_dir()).spawn());
    }
}
