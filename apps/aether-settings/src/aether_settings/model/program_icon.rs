//! `--icon-for=<names>`: a picture of the user as the icon of one program. The menu of the program asks for it (Start and
//! the taskbar); the shell doesn't show file windows itself, see `desk_picture.rs`.

use std::path::{Path, PathBuf};
use aether_shell_core::media::img::{encode_png_file, open_file_dialog, save_file_dialog};
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::MB_OK;
use crate::themepack as tp;
use super::start_pic;
use super::store::{install_dir, notify_shell, Store};

pub const ARG: &str = "--icon-for=";

fn themes() -> PathBuf {
    install_dir().join("themes")
}

/// `names` = what the shell looks the icon up with, separated by `|`.
pub fn run(names: &str) -> i32 {
    let keys = tp::own_keys(names);
    if keys.is_empty() {
        return 2;
    }
    let types = "*.png;*.ico;*.svg;*.jpg;*.jpeg;*.bmp;*.gif;*.webp";
    let Some(p) = open_file_dialog(Default::default(), &crate::lang::tr("Pictures"), types) else { return 0 };
    let said = match start_pic::read(&p) {
        None => "Could not open this picture. Try a PNG, SVG, or JPG",
        Some(small) if save(&keys, &|to| encode_png_file(to, &small).is_ok()) => return 0,
        Some(_) => "Could not save the picture",
    };
    let (text, title) = (aether_core::wide::to_wide_z(&crate::lang::tr(said)), aether_core::wide::to_wide_z("AetherRS"));
    // SAFETY: both texts end with a zero and live for the call.
    let _ = unsafe { crate::lang::MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK) };
    1
}

fn save(keys: &[String], put: &dyn Fn(&Path) -> bool) -> bool {
    let dir = tp::own_icons(&themes());
    let done = std::fs::create_dir_all(&dir).is_ok()
        && keys.iter().all(|k| {
            let (to, new) = (dir.join(format!("{k}.png")), dir.join(format!("{k}.new")));
            let ok = put(&new) && std::fs::rename(&new, &to).is_ok();
            if !ok {
                let _ = std::fs::remove_file(&new);
            }
            ok
        });
    // Another number each time: the shell reads the names again.
    let store = Store::new();
    let next = store.get("shell", "ownicons").and_then(|n| n.parse::<u16>().ok()).unwrap_or(0).wrapping_add(1).max(1);
    let told = store.set("shell", "ownicons", Some(&next.to_string()));
    notify_shell();
    done && told
}

/// How many icons the user has chosen.
pub fn count() -> usize {
    std::fs::read_dir(tp::own_icons(&themes())).map_or(0, |d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "png")).count())
}

/// The chosen icons as a pack, to keep or to pass on.
pub fn export() -> Result<String, String> {
    let Some(mut to) = save_file_dialog(Default::default(), "My icons.aetherpack", "AetherRS theme", "*.aetherpack") else {
        return Ok(String::new());
    };
    to.set_extension(tp::EXTENSION);
    let name = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let look = format!("AetherRS theme 1\r\nname={name}\r\nabout=Icons chosen by hand\r\n");
    tp::write(&look, &tp::own_dir(&themes()), None)
        .and_then(|pack| std::fs::write(&to, pack))
        .map_err(|_| "The theme could not be saved there".to_string())?;
    Ok("Saved your icons as a pack".into())
}
