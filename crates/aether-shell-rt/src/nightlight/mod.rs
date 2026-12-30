//! Night Light: warmer colours in the evening, on every monitor, by hand or by the hour. Windows' own night light does not
//! work without `explorer.exe`, so this takes its place. `README.md` in this folder says how it works.

mod screen;
mod state;
mod window;

pub use state::{strength_to_kelvin, win_night, win_night_off, WinNight};
pub use window::open as open_settings;

use crate::core_c1::ini_int;
use crate::sync::SyncCell;
use state::{Config, State, WIN_STATE};
use std::cell::RefCell;
use windows::Win32::System::SystemInformation::GetLocalTime;

static STATE: SyncCell<RefCell<State>> = SyncCell::new(RefCell::new(State::NEW));

/// The only way to the data. `f` calls nothing that can send a message, and nothing of `screen`.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.borrow_mut())
}

fn hour() -> i32 {
    unsafe { GetLocalTime() }.wHour as i32
}

/// Changes the settings, writes them down, and gives them back.
fn change(f: impl FnOnce(&mut Config)) -> Config {
    let c = with(|s| {
        f(&mut s.cfg);
        s.cfg
    });
    save_cfg(c);
    c
}

fn save() {
    save_cfg(with(|s| s.cfg));
}

/// After the screens have changed or the PC woke up: drivers forget the tint.
pub fn reapply() {
    let (c, paused) = with(|s| (s.cfg, s.paused_for.is_some()));
    if c.enabled && !paused {
        screen::now(true, c.strength);
    }
}

/// The shell ends: true colours, now and without a fade. What is saved stays, so the next start puts the tint back.
pub fn end() {
    screen::end();
}

/// Reload `[nightlight]` design-app auto-pause settings when Settings updates `settings.ini`.
pub fn reload_design_pause() {
    let on = ini_int("nightlight", "pausedesign", 1) != 0;
    let custom = crate::ini::IniStore::new().get("nightlight", "pauseapps").unwrap_or_default();
    let (ended, c) = with(|s| (s.set_pause(on, &custom), s.cfg));
    if ended {
        if c.enabled {
            screen::fade(true, c.strength);
        }
        window::refresh();
    }
}

/// Automatically pause Night Light when a color-critical design or print app is in the foreground,
/// restoring true ICC/monitor color accuracy immediately and resuming once the user switches away.
pub fn on_foreground_exe(exe_name: &str) {
    if let Some(t) = with(|s| s.foreground(exe_name)) {
        screen::show(t);
        window::refresh();
    }
}

fn load_cfg() -> Config {
    let enabled = ini_int("nightlight", "enabled", 0) != 0;
    let strength = ini_int("nightlight", "strength", 48).clamp(0, 100);
    let schedule = ini_int("nightlight", "schedule", 0) != 0;
    let start_hour = ini_int("nightlight", "start_hour", 21).clamp(0, 23);
    let end_hour = ini_int("nightlight", "end_hour", 7).clamp(0, 23);
    let pause_design = ini_int("nightlight", "pausedesign", 1) != 0;
    Config { enabled, strength, schedule, start_hour, end_hour, last_in_window: None, pause_design }
}

fn save_cfg(c: Config) {
    let st = crate::ini::IniStore::new();
    let _ = st.set("nightlight", "enabled", if c.enabled { "1" } else { "0" });
    let _ = st.set("nightlight", "strength", &c.strength.to_string());
    let _ = st.set("nightlight", "schedule", if c.schedule { "1" } else { "0" });
    let _ = st.set("nightlight", "start_hour", &c.start_hour.to_string());
    let _ = st.set("nightlight", "end_hour", &c.end_hour.to_string());
    let _ = st.set("nightlight", "pausedesign", if c.pause_design { "1" } else { "0" });
}

/// Take over Windows' night light if it was switched on there.
pub fn follow_windows() {
    let Some(d) = crate::reg::get_binary(WIN_STATE, "Data") else { return };
    let was = win_night(&d);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as u32);
    let Some(off) = win_night_off(&d, now) else { return };
    if !crate::reg::set_binary(WIN_STATE, "Data", &off) {
        return;
    }
    crate::log::log(&format!("night light: Windows' own was {was:?}; AetherRS looks after it now"));
    if was == Some(WinNight::On) && !is_on() {
        set_enabled(true);
    }
}

/// On a schedule, from, to (hours).
pub fn schedule() -> (bool, i32, i32) {
    with(|s| (s.cfg.schedule, s.cfg.start_hour, s.cfg.end_hour))
}

/// Switch the schedule or move its hours. What it says for now is applied at once.
pub fn set_schedule(on: bool, start: i32, end: i32) {
    change(|c| {
        (c.schedule, c.start_hour, c.end_hour) = (on, start.rem_euclid(24), end.rem_euclid(24));
        c.last_in_window = None;
    });
    tick_schedule();
    window::refresh();
}

/// Initialize Night Light on shell startup and apply saved/scheduled state.
pub fn init() {
    let (saved, hour) = (load_cfg(), hour());
    let c = with(|s| {
        s.start(saved, hour);
        s.cfg
    });
    reload_design_pause();
    if c.enabled {
        screen::now(true, c.strength);
    }
    follow_windows();
}

/// Periodic schedule check (called from the shell's clock/minute timer).
pub fn tick_schedule() {
    follow_windows();
    let hour = hour();
    let (switched, c) = with(|s| (s.tick(hour), s.cfg));
    if switched {
        save_cfg(c);
        screen::fade(c.enabled, c.strength);
        window::refresh();
    }
}

pub fn is_on() -> bool {
    with(|s| s.cfg.enabled)
}

/// The chosen warmth, also while it is off.
pub fn chosen_kelvin() -> i32 {
    strength_to_kelvin(with(|s| s.cfg.strength))
}

pub fn current_kelvin() -> i32 {
    if is_on() { chosen_kelvin() } else { 6500 }
}

/// For a slider: changes the screens at once. `keep` writes it when the slider is let go.
pub fn set_kelvin(k: u32) {
    let k = (k as i32).clamp(1500, 6500);
    let s = ((6500 - k) / 50).clamp(0, 100);
    set_strength(s, false);
    window::refresh();
}

/// Writes what a slider has chosen.
pub fn keep() {
    save_cfg(with(|s| s.cfg));
}

pub fn toggle() -> bool {
    let on = !is_on();
    set_enabled(on);
    window::refresh();
    on
}

fn set_enabled(on: bool) {
    let c = change(|c| c.enabled = on);
    screen::fade(c.enabled, c.strength);
}

/// Choosing a strength also switches the light on. While the slider moves, nothing is written.
fn set_strength(s: i32, persist: bool) {
    let c = with(|st| {
        st.cfg.strength = s.clamp(0, 100);
        st.cfg.enabled = true;
        st.cfg
    });
    if persist {
        save_cfg(c);
    }
    screen::now(c.enabled, c.strength);
}

fn reset() {
    let c = change(|c| *c = Config::NEW);
    screen::now(false, c.strength);
}

fn flip_pause() {
    let c = change(|c| c.pause_design = !c.pause_design);
    if !c.pause_design && with(|s| s.paused_for.take()).is_some() && c.enabled {
        screen::fade(true, c.strength);
    }
}
