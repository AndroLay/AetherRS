//! Programs that come and go through Windows, installers and the Store: the list is read again, and pins follow.

use std::collections::{HashMap, HashSet};
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_NOTIFY, KEY_WOW64_64KEY, REG_NOTIFY_CHANGE_NAME,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForMultipleObjects};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;
use aether_shell_rt::icons::icon_free;
use aether_shell_rt::ids::WM_W12_STARTNOTIFY;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, reload_icons, save_apps};
use aether_shell_rt::win::{MSG, set_timer};
use super::home::start_lists_invalidate;
use super::index::StIdxEntry;
use super::state::{START, ST_APP_INDEX_MAX, ST_NL_ICON_TRIED};

/// Where Windows writes down what is installed: programs with an uninstaller, and apps from the Store. The messages
/// about the Start Menu (`start::st_idx_register_notify`) do not cover those.
const PLACES: [(HKEY, &str); 4] = [
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_CURRENT_USER, r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages"),
];

/// Wait for changes on a thread that sleeps until there is one.
pub fn watch_programs() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let msg = MSG.get().0 as isize;
    crate::nl_json::probe_installed();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("app-list".into()).stack_size(128 * 1024).spawn(move || watch_places(msg));
    });
}

fn watch_places(msg: isize) {
    let mut keys: Vec<(HKEY, HANDLE)> = Vec::new();
    // Asked before the change is reported, so none falls between two waits.
    // SAFETY: key and event stay open as long as this thread, which is as long as the shell.
    let ask = |k: HKEY, e: HANDLE| unsafe { RegNotifyChangeKeyValue(k, false, REG_NOTIFY_CHANGE_NAME, Some(e), true) } == ERROR_SUCCESS;
    for (root, path) in PLACES {
        let (p, mut k) = (to_wide_z(path), HKEY::default());
        // SAFETY: the path ends in NUL.
        unsafe {
            if RegOpenKeyExW(root, pcw(&p), None, KEY_NOTIFY | KEY_WOW64_64KEY, &mut k) != ERROR_SUCCESS {
                continue;
            }
            let Ok(e) = CreateEventW(None, false, false, PCWSTR::null()) else { continue };
            if ask(k, e) {
                keys.push((k, e));
            }
        }
    }
    let events: Vec<HANDLE> = keys.iter().map(|k| k.1).collect();
    if events.is_empty() {
        return log("apps: changes of installed programs are not reported; the list is read again now and then");
    }
    loop {
        // SAFETY: valid events of this thread.
        let i = unsafe { WaitForMultipleObjects(&events, false, INFINITE) }.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        let Some(&(k, e)) = keys.get(i) else { return };
        if !ask(k, e) {
            return log("apps: Windows stopped reporting changes of installed programs");
        }
        let _ = crate::nl_json::refresh_installed();
        // SAFETY: posting to our message window; it fails harmlessly while the shell closes.
        let _ = unsafe { PostMessageW(Some(HWND(msg as *mut std::ffi::c_void)), WM_W12_STARTNOTIFY, WPARAM(0), LPARAM(0)) };
    }
}

/// Updates take a program away for a moment. Only what is still gone after this long was removed.
const GONE_MS: u64 = 60_000;
/// Identity of a pin whose program is not there, and since when.
static MISSING: SyncCell<RefCell<Vec<(String, u64)>>> = SyncCell::new(RefCell::new(Vec::new()));

fn pin_file(p: &str) -> String {
    p.rsplit(['\\', '/']).next().unwrap_or(p).to_lowercase()
}

/// Not there, although its drive is. Drives that can be unplugged and network folders say nothing about a program.
fn file_gone(p: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let b = p.as_bytes();
    if b.len() < 4 || b[1] != b':' || b[2] != b'\\' {
        return false;
    }
    let root = to_wide_z(&p[..3]);
    // SAFETY: the text ends in NUL. 3 = a built-in drive.
    let built_in = unsafe { GetDriveTypeW(pcw(&root)) } == 3;
    built_in && std::path::Path::new(&p[..3]).exists() && std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// The list of programs was read: put the pins right. UI thread; nothing is read from the disk for a program that is in
/// the list.
pub(super) fn sort_out_pins(list: &[StIdxEntry]) {
    if crate::nl_json::refresh_installed() || !crate::nl_json::is_installed() {
        ST_NL_ICON_TRIED.set(false);
        START.phone.exe.borrow_mut().clear();
        if !crate::nl_json::is_installed() {
            START.phone.state.set(0);
            crate::features::nectarlink::close();
        }
        start_lists_invalidate();
    }
    // Half a list (Windows is still starting, or more programs than fit) proves nothing.
    if list.len() < 10 || list.len() >= ST_APP_INDEX_MAX as usize {
        return;
    }
    let ids: HashSet<String> = list.iter().map(|e| e.id.to_lowercase()).collect();
    if !ids.iter().any(|i| i.contains('!')) {
        return;
    }
    let mut by_file: HashMap<String, Vec<&str>> = HashMap::new();
    for e in list.iter().filter(|e| !e.exe.is_empty()) {
        by_file.entry(pin_file(&e.exe)).or_default().push(&e.exe);
    }
    // SAFETY: no parameters.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let mut waiting: Vec<(String, u64)> = Vec::new();
    let (mut remove, mut moved) = (Vec::new(), false);
    for a in APPS.borrow_mut().iter_mut().filter(|a| (a.pin >= 0 || a.spin > 0) && a.wins.is_empty()) {
        let gone = if a.aumid.contains('!') {
            !ids.contains(&a.aumid.to_lowercase())
        } else if a.exe.is_empty() {
            false
        } else {
            let same = by_file.get(&pin_file(&a.exe));
            if same.is_some_and(|s| s.iter().any(|p| p.eq_ignore_ascii_case(&a.exe))) || !file_gone(&a.exe) {
                false
            } else if let Some(new) = same.filter(|s| s.len() == 1).map(|s| s[0].to_string()).filter(|n| !file_gone(n)) {
                // Some programs move into a new folder with every update.
                if a.launch.eq_ignore_ascii_case(&a.exe) {
                    a.launch = new.clone();
                }
                a.exe = new;
                moved = true;
                false
            } else {
                true
            }
        };
        if !gone {
            continue;
        }
        let ident = aether_shell_rt::programs::app_identity(a).to_string();
        let since = MISSING.borrow().iter().find(|m| m.0 == ident).map_or(now, |m| m.1);
        if now.saturating_sub(since) >= GONE_MS {
            remove.push((ident, a.name.clone()));
        } else {
            waiting.push((ident, since));
        }
    }
    let look_again = !waiting.is_empty();
    *MISSING.borrow_mut() = waiting;
    for (ident, name) in &remove {
        log("apps: the program of a pin was removed; the pin goes too");
        let mut apps = APPS.borrow_mut();
        if let Some(i) = apps.iter().position(|a| aether_shell_rt::programs::app_identity(a) == *ident) {
            let mut old = apps.remove(i);
            icon_free(&mut old.icon);
        }
        drop(apps);
        crate::shell::toast::hk_toast(&format!("No longer installed, removed from your pins: {name}"), 0xE74D);
    }
    if moved || !remove.is_empty() {
        save_apps();
        start_lists_invalidate();
        reload_icons();
        crate::features::dock::place::relayout();
    }
    if look_again {
        set_timer(aether_shell_rt::ids::T_APPIDX_DEBOUNCE, GONE_MS as u32 + 2_000);
    }
}
