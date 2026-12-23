//! Custom service menu like Dolphin's "service menus" (2026-11-26).
//!
//! Defined in settings.ini (exe folder), one line per service:
//! ```ini
//! [services]
//! Open with Notepad=notepad.exe %f
//! Command Prompt here=cmd.exe /k cd /d %d
//! ```
//! `%F` = all selected items, `%f` = the first item, `%d` = the current folder (all already quoted).
//! Lines starting with `;` are ignored. Shown in the ⋯ menu > Services and via Ctrl+Shift+L.
//! When the `[services]` section is empty, two built-in examples are used; "Edit services..." writes them to settings.ini.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetCursorPos, TrackPopupMenu, HMENU, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
};

use crate::files::app::fm_status;
use crate::files::state::FmWin;

const DEFAULTS: [(&str, &str); 2] =
    [("Open with Notepad", "notepad.exe %f"), ("Command Prompt here", "cmd.exe /k cd /d %d")];
/// Index of the "Edit services..." command (relative to the menu id base).
const EDIT: usize = 39;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPrivateProfileSectionW(app: *const u16, out: *mut u16, n: u32, file: *const u16) -> u32;
    fn WritePrivateProfileStringW(app: *const u16, key: *const u16, val: *const u16, file: *const u16) -> i32;
}

fn ini() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("settings.ini")))
        .unwrap_or_else(|| std::path::PathBuf::from("settings.ini"))
}

/// (name, command) from `[services]`, or the built-in examples when empty.
fn load() -> Vec<(String, String)> {
    let f = crate::wide::to_wide_z(&ini().to_string_lossy());
    let s = crate::wide::to_wide_z("services");
    let mut buf = vec![0u16; 16 * 1024];
    // SAFETY: buf is large enough; the function writes at most buf.len() units.
    let n = unsafe { GetPrivateProfileSectionW(s.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, f.as_ptr()) } as usize;
    let mut out: Vec<(String, String)> = buf[..n.min(buf.len())]
        .split(|&c| c == 0)
        .map(String::from_utf16_lossy)
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with(';'))
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .take(EDIT)
        .collect();
    if out.is_empty() {
        out = DEFAULTS.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    }
    out
}

fn add(menu: HMENU, id: usize, label: &str, enabled: bool) {
    let t = crate::wide::to_wide_z(label);
    let f = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
    // SAFETY: local NUL-terminated label; menu owned by the caller.
    let _ = unsafe { crate::lang::AppendMenuW(menu, f, id, crate::wide::pcw(&t)) };
}

fn fill(menu: HMENU, base: usize) {
    for (i, (name, _)) in load().iter().enumerate() {
        add(menu, base + i, name, true);
    }
    // SAFETY: menu owned by the caller.
    let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    add(menu, base + EDIT, "Edit services...", true);
}

/// "Services" submenu for the ⋯ menu (ids base..base+39).
pub(crate) fn append_submenu(menu: HMENU, base: usize) {
    // SAFETY: the submenu is owned by the parent menu after AppendMenuW (destroyed with it).
    unsafe {
        let Ok(sub) = CreatePopupMenu() else { return };
        fill(sub, base);
        let t = crate::wide::to_wide_z("Services\tCtrl+Shift+L");
        let _ = crate::lang::AppendMenuW(menu, MF_POPUP, sub.0 as usize, crate::wide::pcw(&t));
    }
}

/// Ctrl+Shift+L: services menu at the cursor position.
pub(crate) fn menu_at_cursor(w: &mut FmWin) {
    // SAFETY: temporary menu owned by this function.
    let id = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        fill(menu, 1);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, w.h, None).0;
        let _ = DestroyMenu(menu);
        id
    };
    if id > 0 {
        run(w, id as usize - 1);
    }
}

fn quote(p: &str) -> String {
    format!("\"{}\"", p.trim_end_matches('\\'))
}

/// Replace `%F`, `%f`, `%d`.
pub(crate) fn expand(cmd: &str, sel: &[String], dir: &str) -> String {
    let all = sel.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    let first = sel.first().map(|s| quote(s)).unwrap_or_default();
    let d = if dir.is_empty() { String::new() } else { quote(dir) };
    cmd.replace("%F", &all).replace("%f", &first).replace("%d", &d)
}

/// Split the program and arguments (the program may be quoted).
fn split_cmd(cmd: &str) -> (String, String) {
    let c = cmd.trim();
    if let Some(rest) = c.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return (rest[..end].to_string(), rest[end + 1..].trim().to_string());
        }
    }
    match c.split_once(' ') {
        Some((p, a)) => (p.to_string(), a.trim().to_string()),
        None => (c.to_string(), String::new()),
    }
}

fn shell_exec(owner: HWND, file: &str, params: &str, dir: &str) -> bool {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    let (f, p, d) = (HSTRING::from(file), HSTRING::from(params), HSTRING::from(dir));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner,
        lpFile: PCWSTR(f.as_ptr()),
        lpParameters: if params.is_empty() { PCWSTR::null() } else { PCWSTR(p.as_ptr()) },
        lpDirectory: if dir.is_empty() { PCWSTR::null() } else { PCWSTR(d.as_ptr()) },
        nShow: 1,
        ..Default::default()
    };
    // SAFETY: strings live for the duration of the call.
    unsafe { ShellExecuteExW(&mut sei) }.is_ok()
}

/// Run service `i` (or "Edit services...").
pub(crate) fn run(w: &mut FmWin, i: usize) {
    if i == EDIT {
        edit(w);
        return;
    }
    let list = load();
    let Some((name, cmd)) = list.get(i).cloned() else { return };
    let sel: Vec<String> = crate::files::ops::selected(w).iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let dir = crate::files::bar::fm_tab_path(w, w.tabs.active)
        .filter(|p| p.len() >= 2 && (p.as_bytes()[1] == b':' || p.starts_with("\\\\")))
        .unwrap_or_default();
    if (cmd.contains("%F") || cmd.contains("%f")) && sel.is_empty() {
        fm_status(w, &format!("\"{name}\" needs a selected item"), true);
        return;
    }
    let (prog, args) = split_cmd(&expand(&cmd, &sel, &dir));
    if shell_exec(w.h, &prog, &args, &dir) {
        fm_status(w, &format!("Running \"{name}\""), false);
    } else {
        fm_status(w, &format!("\"{name}\" failed to run: {prog}"), true);
    }
}

/// "Edit services...": write the built-in examples if the section is empty, then open settings.ini in Notepad.
fn edit(w: &mut FmWin) {
    let path = ini();
    let f = crate::wide::to_wide_z(&path.to_string_lossy());
    let s = crate::wide::to_wide_z("services");
    let mut buf = vec![0u16; 4];
    // SAFETY: a small buf is enough to detect an empty section.
    let n = unsafe { GetPrivateProfileSectionW(s.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, f.as_ptr()) };
    if n == 0 {
        let help = (
            "; Petunjuk",
            "Name=command  (%F all selected items, %f first item, %d current folder; already quoted)",
        );
        for (k, v) in std::iter::once(help).chain(DEFAULTS.iter().copied()) {
            let (k, v) = (crate::wide::to_wide_z(k), crate::wide::to_wide_z(v));
            // SAFETY: local NUL-terminated strings (WritePrivateProfileString keeps the file encoding).
            unsafe {
                let _ = WritePrivateProfileStringW(s.as_ptr(), k.as_ptr(), v.as_ptr(), f.as_ptr());
            }
        }
    }
    let ok = shell_exec(w.h, "notepad.exe", &quote(&path.to_string_lossy()), "");
    fm_status(w, if ok { "Edit the [services] section and save; the menu uses the new contents right away" } else { "Could not open settings.ini" }, !ok);
}
