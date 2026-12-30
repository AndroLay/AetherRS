//! "Run as administrator" for every menu of the shell.
//!
//! Windows' question comes to the front only when the window that asks is in the foreground; otherwise it waits as a
//! flashing button on the taskbar and gives up after two minutes. The call returns only when the question is
//! answered. So the shell's message window takes the foreground first, and a thread of its own does the asking: the
//! taskbar keeps working, and a waiting question can be clicked.

use std::ffi::c_void;
use aether_core::proc::{AdminStart, AdminTarget, start_as_admin};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use crate::shell::toast::toast_from_thread;

const ERROR_NO_ASSOCIATION: u32 = 1155;
const ERROR_CANCELLED: u32 = 1223;
/// Nobody declines a question this quickly (ms): Windows gave up without showing it.
const TOO_QUICK: u128 = 250;
const APPS: &str = "shell:AppsFolder\\";

/// A program or document with its arguments.
pub fn file(file: &str, args: &str) {
    let name = file.rsplit('\\').next().unwrap_or(file).to_string();
    let (file, args) = (file.to_string(), args.to_string());
    ask(name, move |owner| start_as_admin(owner, AdminTarget::File { file: &file, args: &args, dir: "" }));
}

/// A task from an app's own list, with the folder it starts in.
pub fn task(name: &str, file: &str, args: &str, dir: &str) {
    let (file, args, dir) = (file.to_string(), args.to_string(), dir.to_string());
    ask(name.to_string(), move |owner| start_as_admin(owner, AdminTarget::File { file: &file, args: &args, dir: &dir }));
}

/// An item of Start by its parsing name, so that a shortcut keeps its arguments. `exe` (may be empty) is for an item
/// without such a command.
pub fn item(parsing: &str, name: &str, exe: &str) {
    let aumid = parsing.strip_prefix(APPS).unwrap_or(parsing);
    if aumid.contains('!') && !aumid.contains('\\') {
        return packaged(aumid, name);
    }
    let (parsing, exe) = (parsing.to_string(), exe.to_string());
    ask(name.to_string(), move |owner| match start_as_admin(owner, AdminTarget::Item(&parsing)) {
        AdminStart::Failed(ERROR_NO_ASSOCIATION) if !exe.is_empty() => {
            start_as_admin(owner, AdminTarget::File { file: &exe, args: "", dir: "" })
        }
        done => done,
    });
}

/// An app from the Store. Windows starts those as administrator through Explorer, which isn't there. Its own program
/// can be asked for like any other.
pub fn packaged(aumid: &str, name: &str) {
    match packaged_program(aumid) {
        Some(exe) => ask(name.to_string(), move |owner| start_as_admin(owner, AdminTarget::File { file: &exe, args: "", dir: "" })),
        None => {
            log(&format!("as administrator: {aumid} has no program of its own to start"));
            failed(name, ERROR_NO_ASSOCIATION);
        }
    }
}

/// The program of a Store app that may have administrator rights: the name it is called by on the command line
/// (`pwsh.exe`, `wt.exe`), otherwise the file in its folder. None for apps that run in Windows' sandbox.
pub fn packaged_program(aumid: &str) -> Option<String> {
    let (family, app) = aumid.split_once('!')?;
    let exe = crate::shell::open::packaged::packaged_exe_path(family, app)?;
    let own = exe.rsplit(['\\', '/']).next()?.to_string();
    let dir = format!("{}\\Microsoft\\WindowsApps\\{family}", std::env::var("LOCALAPPDATA").ok()?);
    let names: Vec<String> = std::fs::read_dir(&dir)
        .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.to_ascii_lowercase().ends_with(".exe")).collect())
        .unwrap_or_default();
    // With several names only the one of the program itself is certain to be this app.
    let name = names.iter().find(|n| n.eq_ignore_ascii_case(&own)).or(if names.len() == 1 { names.first() } else { None });
    Some(name.map_or(exe, |n| format!("{dir}\\{n}")))
}

/// The user's terminal.
pub fn terminal() {
    ask("Terminal".into(), aether_shell_core::programs::terminal_shell::open_external_as_admin);
}

/// UI thread, straight after the click or key press that asked for it: only then may the shell take the foreground.
fn ask(name: String, start: impl FnOnce(HWND) -> AdminStart + Send + 'static) {
    let owner = MSG.get();
    // SAFETY: plain window calls with the shell's own window.
    let before = unsafe {
        let before = GetForegroundWindow();
        let _ = SetForegroundWindow(owner);
        if GetForegroundWindow() != owner {
            log("as administrator: the shell did not get the foreground, the question may wait on the taskbar");
        }
        before
    };
    log("as administrator: asking Windows");
    let (owner, before) = (owner.0 as isize, before.0 as isize);
    let label = name.clone();
    let asked = std::thread::Builder::new().name("as-admin".into()).spawn(move || {
        let _com = aether_core::com::ComGuard::sta();
        let owner = HWND(owner as *mut c_void);
        let since = std::time::Instant::now();
        let done = start(owner);
        let ms = since.elapsed().as_millis();
        match done {
            AdminStart::Started => log(&format!("as administrator: started after {ms} ms")),
            AdminStart::Cancelled if ms < TOO_QUICK => failed(&label, ERROR_CANCELLED),
            AdminStart::Cancelled => log(&format!("as administrator: declined or not answered, after {ms} ms")),
            AdminStart::Failed(code) => failed(&label, code),
        }
        // SAFETY: as above; a window that is gone is refused.
        unsafe {
            // Nothing started, so the program from before gets the keyboard back.
            if done != AdminStart::Started && GetForegroundWindow() == owner {
                let _ = SetForegroundWindow(HWND(before as *mut c_void));
            }
        }
    });
    if let Err(e) = asked {
        failed(&name, e.raw_os_error().unwrap_or(0) as u32);
    }
}

fn failed(name: &str, code: u32) {
    let code = if code > 0xFFFF { format!("0x{code:08X}") } else { code.to_string() };
    log(&format!("as administrator: starting failed with error {code}"));
    // The message has room for 95 characters.
    let name: String = name.chars().take(36).collect();
    toast_from_thread(format!("Could not start as administrator: {name} (error {code})"), 0xE7BA);
}
