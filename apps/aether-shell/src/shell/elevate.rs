//! "Run as administrator" for every menu of the shell.
//!
//! Windows' question comes to the front only when the window that asks is in the foreground; otherwise it waits as a
//! flashing button on the taskbar and gives up after two minutes. The call returns only when the question is
//! answered. So the shell's message window takes the foreground first, and a thread of its own does the asking: the
//! taskbar keeps working, and a waiting question can be clicked.

use std::ffi::c_void;

use aether_core::proc::{start_as_admin, AdminStart, AdminTarget};

use super::hotkeys::toast_from_thread;
use super::prelude::*;

const ERROR_NO_ASSOCIATION: u32 = 1155;

/// A program or document with its arguments.
pub fn file(file: &str, args: &str) {
    let name = file.rsplit('\\').next().unwrap_or(file).to_string();
    let (file, args) = (file.to_string(), args.to_string());
    ask(name, move |owner| start_as_admin(owner, AdminTarget::File { file: &file, args: &args, dir: "" }));
}

/// An item of Start by its parsing name, so that a shortcut keeps its arguments. `exe` (may be empty) is for an item
/// without such a command.
pub fn item(parsing: &str, name: &str, exe: &str) {
    let (parsing, exe) = (parsing.to_string(), exe.to_string());
    ask(name.to_string(), move |owner| match start_as_admin(owner, AdminTarget::Item(&parsing)) {
        AdminStart::Failed(ERROR_NO_ASSOCIATION) if !exe.is_empty() => {
            start_as_admin(owner, AdminTarget::File { file: &exe, args: "", dir: "" })
        }
        done => done,
    });
}

/// The user's terminal.
pub fn terminal() {
    ask("Terminal".into(), crate::terminal_shell::open_external_as_admin);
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
    let (owner, before) = (owner.0 as isize, before.0 as isize);
    let label = name.clone();
    let asked = std::thread::Builder::new().name("as-admin".into()).spawn(move || {
        let _com = aether_core::com::ComGuard::sta();
        let owner = HWND(owner as *mut c_void);
        let done = start(owner);
        if let AdminStart::Failed(code) = done {
            failed(&label, code);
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
