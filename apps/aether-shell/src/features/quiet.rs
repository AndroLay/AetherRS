//! Do not disturb by itself: between two times of the day, and while a game fills the screen. It turns the same switch
//! as Quick Settings. What it turned on it also turns off; what the user does in between is left alone.

use aether_shell_rt::prefs::{ini_int, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;

/// Set while the switch is on because of this and not because of the user. Kept over a restart.
const OURS: &str = "DoNotDisturbByItself";

/// "22:30" as minutes of the day.
pub fn minutes(s: &str) -> Option<i32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

/// Whether `now` lies between the two times; the second one may be on the next day.
pub fn between(now: i32, from: i32, to: i32) -> bool {
    if from <= to { now >= from && now < to } else { now >= from || now < to }
}

fn wanted() -> bool {
    if ini_int("shell", "quietgame", 0) == 1 && FULLSCREEN.get() && aether_shell_rt::session::FS_KIND.get() == 2 {
        return true;
    }
    if ini_int("shell", "quiet", 0) != 1 {
        return false;
    }
    let time = |k: &str, d: &str| minutes(&ini_string("shell", k, d, 8)).or_else(|| minutes(d)).unwrap_or(0);
    // SAFETY: only reads the clock.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    between(i32::from(t.wHour) * 60 + i32::from(t.wMinute), time("quietfrom", "22:00"), time("quietto", "07:00"))
}

/// With every step of the clock, when something fills the screen or no longer does, and after a change of the settings.
pub fn look() {
    static LAST: SyncCell<Cell<Option<bool>>> = SyncCell::new(Cell::new(None));
    let want = wanted();
    if LAST.replace(Some(want)) == Some(want) {
        return;
    }
    let ours = crate::reg::get_dword(crate::reg::OUR_KEY, OURS) == Some(1);
    let on = crate::shell::qs_ops::dnd_is_on();
    if want && !on && !ours {
        crate::reg::set_dword(crate::reg::OUR_KEY, OURS, 1);
        crate::shell::qs_ops::dnd_set(true);
    } else if !want && ours {
        crate::reg::delete_value(crate::reg::OUR_KEY, OURS);
        if on {
            crate::shell::qs_ops::dnd_set(false);
        }
    }
}
