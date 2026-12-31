//! Every screen keeps its own arrangement of the taskbar (`[shell] screenbar=1`): kind, edge, size, and whether it hides.
//!
//! `[shell]` always holds what is used now, so everything that reads or changes it stays as it is. Only when the taskbar
//! comes to another screen, what was used is kept in `[barscreens]` under the number of the screen it leaves, and what
//! that section has for the new one takes its place. A screen that is new here begins with what the last one had.
//!
//! A theme changes the screen it is used on, never the ones that aren't in use.

use aether_core::screens;
use aether_shell_rt::monitors::target_monitor;
use aether_shell_rt::prefs::{ini_delete, ini_int, ini_string, ini_write};

const KEPT: &str = "barscreens";
/// The screen whose arrangement `[shell]` holds.
const NOW: &str = "now";
/// What belongs to a screen. The rest of the taskbar is the same everywhere.
const KEYS: [&str; 10] =
    ["mode", "barpos", "dockside", "barsize", "topsize", "bariconsize", "small", "barlen", "barhide", "topbarhide"];

/// Is the taskbar on another screen than before? Then `[shell]` has that screen's arrangement now: true = read it again.
pub fn follow() -> bool {
    let before = ini_int(KEPT, NOW, 0);
    if ini_int("shell", "screenbar", 0) != 1 {
        if before != 0 {
            // Changes from now on are for every screen, so they must not be kept for this one later.
            ini_delete(KEPT, NOW);
        }
        return false;
    }
    let at = target_monitor().monitor;
    let all = screens::all();
    let Some(place) = all.iter().position(|s| s.monitor == at) else { return false };
    let here = screens::note(&all, place);
    if here == before {
        return false;
    }
    if before != 0 {
        ini_write(KEPT, &before.to_string(), &written(|k| ini_string("shell", k, "", 16)));
    }
    ini_write(KEPT, NOW, &here.to_string());
    let Some(kept) = kept_for(here).filter(|_| before != 0) else { return false };
    let mut changed = false;
    for (key, to) in read(&kept) {
        let is = ini_string("shell", key, "", 16);
        match to {
            Some(v) if is != v.to_string() => changed |= ini_write("shell", key, &v.to_string()),
            None if !is.is_empty() => changed |= ini_delete("shell", key),
            _ => {}
        }
    }
    changed
}

/// What was kept for this screen. One of the same model at another connection counts too, if there is only one.
fn kept_for(screen: i32) -> Option<String> {
    let exact = ini_string(KEPT, &screen.to_string(), "", 400);
    if !exact.is_empty() {
        return Some(exact);
    }
    let all = aether_core::ini::IniStore::new().entries(KEPT);
    let mut alike = all.into_iter().filter(|(k, _)| k.parse::<i32>().is_ok_and(|k| k >> 16 != 0 && k >> 16 == screen >> 16));
    alike.next().filter(|_| alike.next().is_none()).map(|(_, v)| v)
}

/// `mode:1 barpos:0 …`. What `[shell]` doesn't have is left out.
fn written(value: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    for key in KEYS {
        if let Ok(v) = value(key).trim().parse::<i32>() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&format!("{key}:{v}"));
        }
    }
    out
}

/// Every key with what was kept for it. Anything else in the line is ignored.
fn read(line: &str) -> [(&'static str, Option<i32>); KEYS.len()] {
    KEYS.map(|key| {
        let kept = line.split(' ').filter_map(|p| p.split_once(':')).find(|(k, _)| *k == key);
        (key, kept.and_then(|(_, v)| v.parse().ok()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrangement_comes_back_as_it_was() {
        let line = written(|k| match k {
            "mode" => "3".into(),
            "barsize" => " 85".into(),
            "small" => "yes".into(),
            _ => String::new(),
        });
        assert_eq!(line, "mode:3 barsize:85");
        let back = read(&line);
        assert_eq!(back.iter().filter(|(_, v)| v.is_some()).count(), 2);
        assert_eq!((back[0], back[3]), (("mode", Some(3)), ("barsize", Some(85))));
        assert!(read("theme:1 mode:x barpos").iter().all(|(_, v)| v.is_none()));
    }
}
