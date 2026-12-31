//! Parts of AetherRS that are not on this PC: Settings, System Apps offers them with a button.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::{act, notify_shell, Act, Item};
use crate::lang::tr;
use crate::parts::PROGRAMS;

/// One download at a time.
static BUSY: AtomicBool = AtomicBool::new(false);
/// What to say when it ended, until the window has said it.
static RESULT: Mutex<Option<(String, bool)>> = Mutex::new(None);

/// Replaces the switch of every program that isn't there by a row with "Install"; those without a switch here are added.
pub(crate) fn offer_missing(items: &mut Vec<Item>) {
    let dir = aether_core::ini::install_dir();
    // Without the desktop beside it this is no installation, but a folder of a developer.
    if !dir.join("aethershell.exe").is_file() {
        return;
    }
    let missing: Vec<usize> = (0..PROGRAMS.len()).filter(|&i| !dir.join(PROGRAMS[i].exes[0]).is_file()).collect();
    if missing.is_empty() {
        return;
    }
    items.retain(|it| !missing.iter().any(|&i| PROGRAMS[i].switch == (it.sec, it.key)));
    let rows = missing.iter().map(|&i| act(Act::InstallPart(i), PROGRAMS[i].name, PROGRAMS[i].about).i('\u{E896}').g("Not installed"));
    items.splice(0..0, rows);
}

/// Downloads the program in the background. The answer comes through `take_result`.
pub(crate) fn install(i: usize) -> String {
    let Some(p) = PROGRAMS.get(i) else { return String::new() };
    if BUSY.swap(true, Ordering::SeqCst) {
        return "Could not start yet: another program is still being installed".into();
    }
    aether_core::background::aside("add-part", move || {
        let end = crate::updates::aetherrs::add_program(p.switch.1);
        let said = match end {
            Ok(()) => (tr("{} is installed").replace("{}", &tr(p.name)), true),
            Err(e) => {
                crate::log::log(&format!("settings: {} was not installed: {e}", p.name));
                (tr("{} could not be installed. Check your internet connection and try again").replace("{}", &tr(p.name)), false)
            }
        };
        *RESULT.lock().unwrap_or_else(|e| e.into_inner()) = Some(said);
        BUSY.store(false, Ordering::SeqCst);
        // This window listens as well.
        notify_shell();
    });
    tr("{} is being downloaded").replace("{}", &tr(p.name))
}

pub(crate) fn take_result() -> Option<(String, bool)> {
    RESULT.lock().unwrap_or_else(|e| e.into_inner()).take()
}
