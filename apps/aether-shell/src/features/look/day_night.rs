//! Dark at night, light by day, or one theme for each: by the clock or by the sun. No timer of its own: the shell's
//! status tick asks once a minute. Only the change from day to night does something, so what is chosen by hand stays
//! until then.

use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};
use windows::Win32::UI::WindowsAndMessaging::HWND_BROADCAST;
use aether_shell_rt::prefs::{ini_int, ini_string};
use aether_shell_rt::prelude::*;

/// Which side was used last, in our registry key: 1 = day, 2 = night.
const SIDE: &str = "DayNightNow";
static BUSY: AtomicBool = AtomicBool::new(false);
static MINUTE: AtomicI32 = AtomicI32::new(-1);
/// The settings of this page as they were last used.
static SETTINGS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// "7:30" -> 450
fn minutes(text: &str) -> Option<i32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m) = (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

/// Is it day at `now`? The day may also go over midnight.
fn is_day(now: i32, day: i32, night: i32) -> bool {
    if day <= night { (day..night).contains(&now) } else { now >= day || now < night }
}

/// Sunrise and sunset in minutes of UTC (they can lie outside of 0..1440), for a day of the year. `None` = the sun does
/// not rise or does not set that day; then `true` = it is up all day.
fn sun(day_of_year: i32, lat: f64, lon: f64) -> Result<(f64, f64), bool> {
    let g = std::f64::consts::TAU / 365.0 * (day_of_year as f64 - 1.0);
    let equation = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
    let tilt = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin() - 0.002697 * (3.0 * g).cos()
        + 0.00148 * (3.0 * g).sin();
    let la = lat.clamp(-89.9, 89.9).to_radians();
    // 90.833 degrees: the edge of the sun, and the bending of light in the air.
    let c = 90.833f64.to_radians().cos() / (la.cos() * tilt.cos()) - la.tan() * tilt.tan();
    if c.abs() > 1.0 {
        return Err(c < 0.0);
    }
    let half = c.acos().to_degrees() * 4.0;
    let noon = 720.0 - 4.0 * lon - equation;
    Ok((noon - half, noon + half))
}

/// (minutes of the day here, day of the year, minutes to add to UTC)
fn clock() -> (i32, i32, i32) {
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    // SAFETY: no arguments.
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let min = |t: &windows::Win32::Foundation::SYSTEMTIME| i32::from(t.wHour) * 60 + i32::from(t.wMinute);
    let mut off = min(&l) - min(&u);
    if l.wDay != u.wDay {
        // A day apart; the first of a month comes after its last.
        let later = l.wDay == u.wDay + 1 || (l.wDay == 1 && u.wDay > 1);
        off += if later { 1440 } else { -1440 };
    }
    ((min(&l)), (i32::from(l.wMonth) - 1) * 304 / 10 + i32::from(l.wDay), off)
}

fn day_now(mode: i32) -> bool {
    let (now, day, off) = clock();
    let at = |k: &str, usual: i32| minutes(&ini_string("shell", k, "", 8)).unwrap_or(usual);
    if mode == 2 {
        if let Some((p, _)) = crate::places::last() {
            return match sun(day, f64::from(p.lat), f64::from(p.lon)) {
                Ok((up, down)) => is_day(now, (up as i32 + off).rem_euclid(1440), (down as i32 + off).rem_euclid(1440)),
                Err(up) => up,
            };
        }
    }
    is_day(now, at("dayfrom", 7 * 60), at("nightfrom", 18 * 60 + 30))
}

/// From the status tick and after a change of the settings (`changed`).
pub fn look(changed: bool) {
    let mode = ini_int("shell", "daynight", 0);
    if mode == 0 {
        *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(String::new());
        return;
    }
    let minute = clock().0;
    if !changed && MINUTE.swap(minute, SeqCst) == minute {
        return;
    }
    // Not in the middle of a game: the next minute asks again.
    if crate::features::game::playing() || BUSY.load(SeqCst) {
        return;
    }
    let get = |k: &str| ini_string("shell", k, "", 80);
    let all = ["daynight", "daynightwhat", "daytheme", "nighttheme", "dayfrom", "nightfrom", "daynightwin"].map(get).join("|");
    // At the start of the shell the settings are not new; only the time may be.
    let new = SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).replace(all.clone()).is_some_and(|o| o != all);
    let day = day_now(mode);
    let side = if day { 1 } else { 2 };
    if !new && crate::reg::our_dword(SIDE) == side {
        return;
    }
    if BUSY.swap(true, SeqCst) {
        return;
    }
    let (themed, windows) = (ini_int("shell", "daynightwhat", 0) == 1, ini_int("shell", "daynightwin", 1) != 0);
    let (key, usual) = if day { ("daytheme", "Paper") } else { ("nighttheme", "Midnight") };
    let name = ini_string("shell", key, usual, 80);
    let find = mode == 2 && crate::places::last().is_none();
    // Themes read files and set the wallpaper: the taskbar does not wait for that.
    let work = move || {
        if find && crate::places::locate().is_some() {
            BUSY.store(false, SeqCst); // now it is known where the sun rises; look again in the next minute
            return;
        }
        let done = if themed && !name.is_empty() {
            let exe = crate::log::exe_dir().join("aethersettings.exe");
            exe.is_file()
                && std::process::Command::new(exe)
                    .args(["--bg-theme", &name])
                    .creation_flags(0x0800_0000)
                    .status()
                    .is_ok_and(|s| s.success())
        } else {
            aether_core::ini::IniStore::new()
                .set("shell", "theme", if day { "light" } else { "dark" })
                .is_ok()
        };
        if windows {
            crate::shell::theme_fade::set_dark(!day, !day);
        }
        // Also when a theme is gone: otherwise it would be tried every minute.
        crate::reg::set_our_dword(SIDE, side);
        log(&format!("day and night: {} now{}", if day { "day" } else { "night" }, if done { "" } else { "; its theme is no longer there" }));
        BUSY.store(false, SeqCst);
        // SAFETY: tells our own programs to read the settings again.
        let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), crate::app_frame::settings_msg(), WPARAM(0), LPARAM(0)) };
    };
    if std::thread::Builder::new().name("day-night".into()).stack_size(512 * 1024).spawn(work).is_err() {
        BUSY.store(false, SeqCst);
    }
}
