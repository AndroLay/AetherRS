//! The icon of a single program, chosen by the user in the menu of that program (Start and the taskbar).

use std::path::PathBuf;
use aether_shell_rt::prefs::{ini_int, ini_write};
use crate::features::look::icon_pack;
use crate::themepack as tp;

/// What the icon of a program is looked up with: its app id and its file.
pub fn names(id: &str, exe: &str) -> String {
    format!("{id}|{exe}")
}

fn files(names: &str) -> Vec<PathBuf> {
    let dir = tp::own_icons(&crate::log::exe_dir().join("themes"));
    tp::own_keys(names).iter().map(|k| dir.join(format!("{k}.png"))).filter(|f| f.is_file()).collect()
}

pub fn chosen(names: &str) -> bool {
    !files(names).is_empty()
}

/// Asks for a picture. The settings program does that, and tells us when it is there.
pub fn choose(names: &str) {
    super::open::open_aether_settings(Some(&format!("\"--icon-for={names}\"")));
}

pub fn forget(names: &str) {
    for f in files(names) {
        if let Err(e) = std::fs::remove_file(&f) {
            crate::log::log(&format!("icons: {} could not be removed ({e})", f.display()));
        }
    }
    ini_write("shell", "ownicons", &ini_int("shell", "ownicons", 0).wrapping_add(1).max(1).to_string());
    icon_pack::reload();
}
