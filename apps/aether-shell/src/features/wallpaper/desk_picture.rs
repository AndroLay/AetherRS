//! A picture of its own for a virtual desktop: `[vdesk] wall_0`, `wall_1`, ... in settings.ini. Without one a desktop
//! shows the wallpaper that is set in Windows. A slideshow and a live wallpaper are for all desktops and go first.
//! Virtual desktops say where the user is (`went_to`, `closed`); nothing here asks them.

use std::path::Path;
use std::sync::Mutex;
use aether_shell_rt::prefs::ini_write;
use aether_shell_rt::prelude::*;
use crate::features::task_requests::VD_MAX;

struct Pictures {
    at: usize,
    /// One path per desktop, empty = none. `None` = not read yet.
    all: Option<Vec<String>>,
}

static PICTURES: Mutex<Pictures> = Mutex::new(Pictures { at: 0, all: None });

fn read() -> Vec<String> {
    let store = crate::ini::IniStore::new();
    (0..VD_MAX).map(|n| store.get("vdesk", &format!("wall_{n}")).unwrap_or_default().trim().to_string()).collect()
}

fn with<R>(f: impl FnOnce(&mut usize, &mut Vec<String>) -> R) -> R {
    let mut p = PICTURES.lock().unwrap_or_else(|e| e.into_inner());
    let Pictures { at, all } = &mut *p;
    f(at, all.get_or_insert_with(read))
}

/// The picture of the desktop the user is on, when it has one and it shows.
pub(super) fn mine() -> Option<String> {
    let own = with(|at, all| all.get(*at).cloned()).filter(|p| !p.is_empty())?;
    let goes_first = super::slideshow::slideshow_current().is_some() || super::windows::wallapps_active();
    (!goes_first && Path::new(&own).is_file()).then_some(own)
}

/// What shows instead of the wallpaper that is set in Windows (any thread).
pub fn shown() -> Option<String> {
    super::slideshow::slideshow_current().or_else(mine)
}

/// Does `f`, and shows another picture when it made a difference.
fn change(f: impl FnOnce(&mut usize, &mut Vec<String>)) {
    let old = mine();
    with(f);
    let new = mine();
    if new != old {
        log(&format!("wallpaper: desktop shows {}", if new.is_some() { "its own picture" } else { "the wallpaper of all desktops" }));
        super::picture::desk_wall_load();
        super::glass_picture::mica_reload_wallpaper_if_changed(true, true);
    }
}

/// The user is on desktop `n` now.
pub fn went_to(n: i32) {
    change(|at, _| *at = n.max(0) as usize);
}

/// Desktop `n` is gone, the later ones moved up, and the user is on `now`.
pub fn closed(n: i32, now: i32) {
    let moved = with(|at, all| {
        let n = n.max(0) as usize;
        if n >= all.len() {
            return false;
        }
        let any = all[n..].iter().any(|p| !p.is_empty());
        all.remove(n);
        all.push(String::new());
        *at = now.max(0) as usize;
        any
    });
    if moved {
        let all = with(|_, all| all.clone());
        for (k, p) in all.iter().enumerate().skip(n.max(0) as usize) {
            ini_write("vdesk", &format!("wall_{k}"), p);
        }
    }
}

pub fn has(n: i32) -> bool {
    with(|_, all| all.get(n.max(0) as usize).is_some_and(|p| !p.is_empty()))
}

/// Desktop `n` shows the same as the others again.
pub fn clear(n: i32) {
    ini_write("vdesk", &format!("wall_{n}"), "");
    reload();
}

/// The settings were written, for example by the program in which a picture is chosen.
pub fn reload() {
    let new = read();
    change(|_, all| *all = new);
}
