//! The right-click menu of a program: Open, "More options" with what Windows and other apps offer, then the commands of AetherRS.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS,
    RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::core::{PCWSTR, PWSTR};
use aether_shell_core::links::menu_link::Entry;
use crate::shell::program_icon;
use aether_shell_rt::bar::PAN;
use aether_shell_rt::hooks::panel_close;
use aether_shell_rt::icons::icon_free;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::{APPS, resolve_entry};
use aether_shell_rt::win::{MSG, w12_invalidate};
use super::pan_uri;

const ID_OPEN: u32 = 0x9001;
const ID_ADMIN: u32 = 0x9002;
const ID_PIN_START: u32 = 0x9003;
const ID_PIN_TASK: u32 = 0x9004;
const ID_LOC: u32 = 0x9005;
const ID_ICON: u32 = 0x9021;
const ID_ICON_BACK: u32 = 0x9022;
const ID_COPY: u32 = 0x9006;
const ID_SETTINGS: u32 = 0x9007;
const ID_UNINST: u32 = 0x9008;
/// The app's own tasks and its recent files, as in Windows.
const ID_TASK: u32 = 0x9100;
const ID_RECENT: u32 = 0x9200;

/// The shell command ids (from 1, as TrackPopupMenuEx gives them) of the verbs we use. 0 = none.
#[derive(Default, Clone, Copy)]
pub(super) struct ShellVerbs {
    pub runas: u32,
    pub location: u32,
    pub uninstall: u32,
}

/// What the menu needs to know about a program.
pub(super) struct CtxApp {
    pub ident: String,
    pub name: String,
    /// Exe or target path (empty for Store apps).
    pub exe: String,
    /// A Store app (its AUMID contains '!').
    pub packaged: bool,
    pub is_file: bool,
    tasks: Vec<crate::features::dock::jump_tasks::Task>,
}

impl CtxApp {
    pub(super) fn can_admin(&self, sv: &ShellVerbs) -> bool {
        if self.packaged { crate::shell::elevate::packaged_program(&self.ident).is_some() } else { sv.runas != 0 || !self.exe.is_empty() }
    }
}

pub(super) fn ctx_app(parsing: &str, file_hit: bool) -> CtxApp {
    let ident = crate::features::dock::pins::ident_from_parsing(parsing);
    let packaged = ident.contains('!') && !ident.contains('\\');
    let mut name = String::new();
    let mut exe = String::new();
    if file_hit {
        exe = parsing.to_string();
        name = parsing.rsplit('\\').next().unwrap_or(parsing).to_string();
    } else if let Some(i) = crate::features::dock::pins::app_index_by_ident(&ident) {
        let apps = APPS.borrow();
        name = apps[i].name.clone();
        exe = apps[i].exe.clone();
    } else if let Some(mut a) = resolve_entry(&ident) {
        name = a.name.clone();
        exe = a.exe.clone();
        icon_free(&mut a.icon);
    }
    if exe.is_empty() && (ident.contains('\\') || ident.contains('/')) {
        exe = ident.clone();
    }
    let tasks = if file_hit { Vec::new() } else { crate::features::dock::jump_tasks::without_own_admin(crate::features::dock::jump_tasks::of(&ident), &exe) };
    crate::features::dock::jump_list::jump_list_load(if file_hit { "" } else { &ident });
    CtxApp { ident, name, exe, packaged, is_file: file_hit, tasks }
}

/// Notes the commands we use, then removes them and Explorer's pin commands: each command is there once.
pub(super) fn take_own_verbs(entries: &mut Vec<Entry>, is_file: bool) -> ShellVerbs {
    let mut sv = ShellVerbs::default();
    entries.retain(|e| {
        match e.verb.as_str() {
            "runas" => sv.runas = e.id,
            "opencontainer" | "openfilelocation" => sv.location = e.id,
            // A setup file has its own, and the menu of a file doesn't offer it.
            "uninstall" if !is_file => sv.uninstall = e.id,
            "open" | "pintohome" | "taskbarpin" | "taskbarunpin" | "pintostartscreen" | "unpinfromstartscreen" | "pintostart"
            | "unpinfromstart" => {}
            _ => return true,
        }
        false
    });
    aether_shell_core::links::menu_link::tidy_lines(entries);
    sv
}

fn menu_add(m: HMENU, id: u32, label: &str, enabled: bool) {
    let w = to_wide_z(label);
    let f = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
    // SAFETY: w ends with a NUL and lives during the call.
    let _ = unsafe { crate::lang::AppendMenuW(m, f, id as usize, pcw(&w)) };
}

fn menu_sep(m: HMENU) {
    // SAFETY: a separator has no text.
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
}

/// Puts entries before everything that is in `m`, with a line below them.
fn menu_add_first(m: HMENU, own: &[(u32, &str, bool)]) {
    // SAFETY: m is a valid menu; every text lives during its call.
    unsafe {
        if GetMenuItemCount(Some(m)) > 0 {
            let _ = InsertMenuW(m, 0, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null());
        }
        for (id, t, on) in own.iter().rev() {
            let w = to_wide_z(&crate::lang::tr(t));
            let f = if *on { MF_STRING } else { MF_STRING | MF_GRAYED };
            let _ = InsertMenuW(m, 0, MF_BYPOSITION | f, *id as usize, pcw(&w));
        }
    }
}

/// The main menu. `sub` becomes "More options" below Open, as in Windows: the rest of ours first, then what Windows
/// and other apps offer.
pub(super) fn menu_build(m: HMENU, app: &CtxApp, sv: &ShellVerbs, sub: Option<HMENU>) {
    menu_add(m, ID_OPEN, "Open", true);
    if let Some(s) = sub {
        if !app.is_file {
            // Always there, also for an app whose own menu could not be read.
            let own = [
                (ID_SETTINGS, "App settings", true),
                (ID_COPY, "Copy path", !app.exe.is_empty() || app.packaged),
                (ID_ICON, "Change icon...", true),
                (ID_ICON_BACK, "Use the original icon", true),
            ];
            let shown = if program_icon::chosen(&program_icon::names(&app.ident, &app.exe)) { 4 } else { 3 };
            menu_add_first(s, &own[..shown]);
        }
        // SAFETY: s becomes owned by m after AppendMenuW (destroyed with m).
        if unsafe { GetMenuItemCount(Some(s)) } > 0 {
            let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, s.0 as usize, w!("More options")) };
        }
    }
    menu_sep(m);
    if !app.tasks.is_empty() || !crate::features::dock::jump_list::JL_NAMES.borrow().is_empty() {
        // Names of the app and of files: never translated, and "&" is no shortcut key.
        let _own = crate::lang::raw();
        for (i, t) in app.tasks.iter().enumerate() {
            menu_add(m, ID_TASK + i as u32, &t.name.replace('&', "&&"), true);
        }
        if !crate::features::dock::jump_list::JL_NAMES.borrow().is_empty() {
            if !app.tasks.is_empty() {
                menu_sep(m);
            }
            for (i, n) in crate::features::dock::jump_list::JL_NAMES.borrow().iter().enumerate() {
                menu_add(m, ID_RECENT + i as u32, &n.replace('&', "&&"), true);
            }
        }
        menu_sep(m);
    }
    if app.is_file {
        if sv.runas != 0 {
            menu_add(m, ID_ADMIN, "Run as administrator", true);
        }
        menu_add(m, ID_LOC, "Open file location", true);
        menu_add(m, ID_COPY, "Copy path", true);
    } else {
        menu_add(m, ID_ADMIN, "Run as administrator", app.can_admin(sv));
        menu_sep(m);
        let (in_start, in_task) = crate::features::dock::pins::ident_pin_state(&app.ident);
        menu_add(m, ID_PIN_START, if in_start { "Unpin from Start" } else { "Pin to Start" }, true);
        menu_add(m, ID_PIN_TASK, if in_task { "Unpin from taskbar" } else { "Pin to taskbar" }, true);
        menu_sep(m);
        let can_loc = sv.location != 0 || !app.exe.is_empty();
        menu_add(m, ID_LOC, "Open file location", can_loc);
        menu_add(m, ID_UNINST, "Uninstall", true);
    }
}

/// The commands as buttons in the preview of a search result: number, symbol, text.
pub(super) fn buttons(app: &CtxApp) -> Vec<(u32, u16, &'static str)> {
    let mut v = Vec::with_capacity(6);
    let runs = |p: &str| [".exe", ".bat", ".cmd", ".msi", ".lnk"].iter().any(|e| p.to_ascii_lowercase().ends_with(e));
    if if app.is_file { runs(&app.exe) } else { app.can_admin(&BUTTON_VERBS) } {
        v.push((ID_ADMIN, 0xE7EF, "Run as administrator"));
    }
    if !app.exe.is_empty() {
        v.push((ID_LOC, 0xE838, "Open file location"));
    }
    if !app.is_file {
        let (in_start, in_task) = crate::features::dock::pins::ident_pin_state(&app.ident);
        let pin = |on: bool| if on { 0xE77A } else { 0xE718 };
        v.push((ID_PIN_START, pin(in_start), if in_start { "Unpin from Start" } else { "Pin to Start" }));
        v.push((ID_PIN_TASK, pin(in_task), if in_task { "Unpin from taskbar" } else { "Pin to taskbar" }));
    }
    if !app.exe.is_empty() {
        v.push((ID_COPY, 0xE8C8, "Copy path"));
    }
    if !app.is_file {
        v.push((ID_UNINST, 0xE74D, "Uninstall"));
    }
    v
}

/// Without the menu of Windows: as administrator goes through the item of Start, the rest through the program's file.
pub(super) const BUTTON_VERBS: ShellVerbs = ShellVerbs { runas: 1, location: 0, uninstall: 0 };

fn shell_exec(verb: &str, file: &str, params: &str) -> bool {
    let wv = to_wide_z(verb);
    let wf = to_wide_z(file);
    let wp = to_wide_z(params);
    // SAFETY: every buffer lives until ShellExecuteW returns.
    let h = unsafe {
        ShellExecuteW(
            None,
            pcw(&wv),
            pcw(&wf),
            if params.is_empty() { PCWSTR::null() } else { pcw(&wp) },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    h.0 as isize > 32
}

/// Runs an AetherRS command. False when `cmd` isn't one of this menu. `invoke_shell(id)` runs a shell command (ids
/// from 1) through the menu helper.
pub(super) fn menu_run(cmd: u32, app: &CtxApp, parsing: &str, sv: &ShellVerbs, invoke_shell: &mut dyn FnMut(u32)) -> bool {
    match cmd {
        c if (ID_TASK..ID_TASK + app.tasks.len() as u32).contains(&c) => {
            panel_close();
            crate::features::dock::jump_tasks::run(&app.tasks[(c - ID_TASK) as usize]);
        }
        c if (ID_RECENT..ID_RECENT + 0x100).contains(&c) => {
            let item = crate::features::dock::jump_list::JL_ITEMS.borrow().get((c - ID_RECENT) as usize).cloned();
            panel_close();
            if let Some(i) = item {
                crate::features::dock::jump_list::jump_list_open(MSG.get(), &i);
            }
        }
        ID_OPEN => {
            panel_close();
            pan_uri(parsing);
        }
        ID_ADMIN => {
            panel_close();
            if app.packaged {
                crate::shell::elevate::packaged(&app.ident, &app.name);
            } else if sv.runas != 0 {
                crate::shell::elevate::item(parsing, &app.name, &app.exe);
            } else if !app.exe.is_empty() {
                crate::shell::elevate::file(&app.exe, "");
            }
        }
        ID_PIN_START | ID_PIN_TASK => {
            if cmd == ID_PIN_START {
                crate::features::dock::pins::start_pin_toggle_ident(&app.ident);
            } else {
                crate::features::dock::pins::taskbar_pin_toggle_ident(&app.ident);
            }
            if !PAN.get().0.is_null() {
                let _ = w12_invalidate(PAN.get(), None, false);
            }
        }
        ID_ICON => {
            panel_close();
            program_icon::choose(&program_icon::names(&app.ident, &app.exe));
        }
        ID_ICON_BACK => program_icon::forget(&program_icon::names(&app.ident, &app.exe)),
        ID_LOC => {
            panel_close();
            if sv.location != 0 && !app.is_file {
                invoke_shell(sv.location);
            } else if !app.exe.is_empty() {
                let dir = app.exe.rsplit_once('\\').map(|(d, _)| d.to_string()).unwrap_or_default();
                if !dir.is_empty() {
                    crate::shell::open::open_folder_window(&dir);
                }
            }
        }
        ID_COPY => {
            let text = if app.exe.is_empty() { app.ident.clone() } else { app.exe.clone() };
            aether_core::clipboard::set_text(MSG.get(), &text);
        }
        ID_SETTINGS => {
            panel_close();
            pan_uri("ms-settings:appsfeatures");
        }
        ID_UNINST => {
            panel_close();
            uninstall_app(app, sv, invoke_shell);
        }
        _ => return false,
    }
    true
}

fn uninstall_app(app: &CtxApp, sv: &ShellVerbs, invoke_shell: &mut dyn FnMut(u32)) {
    if sv.uninstall != 0 {
        invoke_shell(sv.uninstall);
        return;
    }
    let found = if app.packaged || app.name.is_empty() { None } else { find_uninstaller(&app.name, &app.exe) };
    let Some(cmdline) = found else {
        // A Store app, or no uninstaller was found: the page Installed apps in Settings.
        pan_uri("ms-settings:appsfeatures");
        return;
    };
    let msg = to_wide_z(&format!(
        "Uninstall \"{}\"?\n\nThe app's own uninstaller will start.",
        app.name
    ));
    // SAFETY: msg lives during the call.
    let r = unsafe { crate::lang::MessageBoxW(None, pcw(&msg), w!("AetherRS"), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST) };
    if r != IDYES {
        return;
    }
    let (file, params) = aether_core::proc::split_command(&cmdline);
    log(&format!("start: uninstall {}", app.name));
    if !shell_exec("open", &file, &params) {
        pan_uri("ms-settings:appsfeatures");
    }
}

fn reg_str(k: HKEY, sub: &str, name: &str) -> Option<String> {
    let ws = to_wide_z(sub);
    let wn = to_wide_z(name);
    let mut buf = vec![0u16; 1024];
    let mut cb = (buf.len() * 2) as u32;
    // SAFETY: a local buffer whose size in bytes is passed.
    let rc = unsafe {
        RegGetValueW(k, pcw(&ws), pcw(&wn), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut cb))
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let n = (cb as usize / 2).min(buf.len());
    let end = buf[..n].iter().position(|&c| c == 0).unwrap_or(n);
    let v = String::from_utf16_lossy(&buf[..end]);
    if v.trim().is_empty() {
        None
    } else {
        Some(v)
    }
}

fn name_key(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Looks for UninstallString in the Uninstall keys (HKLM 64/32-bit and HKCU): DisplayName is the program's name, or
/// InstallLocation contains the exe's folder.
fn find_uninstaller(name: &str, exe: &str) -> Option<String> {
    let want = name_key(name);
    let exe_dir = exe.rsplit_once('\\').map(|(d, _)| d.to_ascii_lowercase()).unwrap_or_default();
    let roots: [(HKEY, REG_SAM_FLAGS); 3] = [
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, REG_SAM_FLAGS(0)),
    ];
    let base = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let wb = to_wide_z(base);
    let mut prefix_hit: Option<String> = None;
    for (root, wow) in roots {
        let mut k = HKEY::default();
        // SAFETY: k is closed at the end of each round.
        if unsafe { RegOpenKeyExW(root, pcw(&wb), Some(0), KEY_READ | wow, &mut k) } != ERROR_SUCCESS {
            continue;
        }
        let mut i = 0u32;
        loop {
            let mut nb = [0u16; 260];
            let mut nl = nb.len() as u32;
            // SAFETY: a local name buffer.
            let rc = unsafe { RegEnumKeyExW(k, i, Some(PWSTR(nb.as_mut_ptr())), &mut nl, None, None, None, None) };
            if rc != ERROR_SUCCESS {
                break;
            }
            i += 1;
            let sub = String::from_utf16_lossy(&nb[..nl as usize]);
            let Some(dn) = reg_str(k, &sub, "DisplayName") else { continue };
            let Some(un) = reg_str(k, &sub, "UninstallString") else { continue };
            let d = name_key(&dn);
            if d == want {
                // SAFETY: k was opened above.
                unsafe {
                    let _ = RegCloseKey(k);
                }
                return Some(un);
            }
            if prefix_hit.is_none() && want.len() >= 4 && d.starts_with(&want) {
                prefix_hit = Some(un.clone());
            }
            if prefix_hit.is_none() && !exe_dir.is_empty() {
                if let Some(loc) = reg_str(k, &sub, "InstallLocation") {
                    let l = loc.trim_matches('"').trim_end_matches('\\').to_ascii_lowercase();
                    if l.len() > 3 && exe_dir.starts_with(&l) {
                        prefix_hit = Some(un.clone());
                    }
                }
            }
        }
        // SAFETY: k was opened above.
        unsafe {
            let _ = RegCloseKey(k);
        }
    }
    prefix_hit
}
