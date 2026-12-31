//! "When this, then that": the rules from Settings > Store & Add-ons. They are looked at where something may have
//! changed (the clock, the charger, the network, a program that fills the screen, the settings), so nothing runs for
//! them in between, and without a rule that is switched on nothing is even asked.
//!
//! A rule acts once, when its condition begins. What only makes sense while it lasts (do not disturb, the live
//! wallpaper that rests, saving energy) ends with it, unless the user changed it in between.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::SystemTime;

use aether_core::ini::IniStore;
use aether_shell_core::addons::addon_store::{self as store, Rule, RuleAction, SystemSnapshot, Trigger};
use aether_shell_core::quick::switches::{dnd_is_on, dnd_set};
use aether_shell_rt::battery::{BAT, CHARGING, HAS_BAT};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;

/// What a rule holds at the moment, one word each, so that a restart can still end it.
const HELD: &str = "RulesHold";

struct State {
    /// The rules that are switched on.
    rules: Vec<Rule>,
    /// The file as it was read.
    read: Option<SystemTime>,
    /// Whose condition was met at the last look.
    met: Vec<(String, bool)>,
    /// The words in `HELD`; `None` before the first look.
    held: Option<String>,
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State { rules: Vec::new(), read: None, met: Vec::new(), held: None }) };
}

/// `f` only reads or changes the state: Windows and the other features are asked before or after.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

/// The connection costs money by the megabyte. Asked beside the taskbar, and only for a rule about it.
static METERED: AtomicBool = AtomicBool::new(false);

/// The rules again, when their file changed. Then a look.
pub fn reload() {
    let path = store::rules_path();
    let file = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if with(|s| s.read != file) {
        // Without a file there are only the examples, and they are off.
        let mut rules = if file.is_some() { store::load_rules(&path) } else { Vec::new() };
        rules.retain(|r| r.enabled);
        with(|s| {
            s.met.retain(|(id, _)| rules.iter().any(|r| r.id == *id));
            (s.rules, s.read) = (rules, file);
        });
    }
    network();
    look();
}

/// The network changed: does the new one cost money?
pub fn network() {
    if !with(|s| s.rules.iter().any(|r| r.trigger == Trigger::NetworkMetered)) {
        return;
    }
    aether_core::background::aside("rules-network", || {
        let now = aether_shell_core::quick::switches::network_is_metered();
        if METERED.swap(now, Relaxed) != now {
            aether_core::app_frame::broadcast_settings_changed();
        }
    });
}

fn now() -> SystemSnapshot {
    // SAFETY: only reads the clock.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    SystemSnapshot {
        battery_pct: HAS_BAT.get().then(|| BAT.get().clamp(0, 100) as u8),
        on_ac: !HAS_BAT.get() || CHARGING.get(),
        minute_of_day: t.wHour * 60 + t.wMinute,
        fullscreen: FULLSCREEN.get(),
        dnd: dnd_is_on(),
        metered: METERED.load(Relaxed),
    }
}

/// Did a condition begin or end?
pub fn look() {
    let held = with(|s| s.held.take()).unwrap_or_else(|| crate::reg::get_string(crate::reg::OUR_KEY, HELD).unwrap_or_default());
    let nothing = with(|s| {
        s.held = Some(held.clone());
        s.rules.is_empty() && held.is_empty()
    });
    if nothing {
        return;
    }
    let snap = now();
    let step = with(|s| store::step(&s.rules, &snap, &mut s.met, &held));
    if step.start.is_empty() && step.end.is_empty() {
        return;
    }
    let mut holds: Vec<&str> = held.split(',').filter(|w| !w.is_empty()).collect();
    let mut news = false;
    for a in &step.end {
        let word = a.as_str();
        holds.retain(|h| *h != word);
        match a {
            RuleAction::DndOn if dnd_is_on() => dnd_set(false),
            RuleAction::LiveWallPause => news |= wall(false),
            RuleAction::PowerSaver if super::power::mode().0 == 0 => {
                super::power::set_mode(1);
            }
            _ => {}
        }
        log(&format!("rules: {word} is over"));
    }
    let mut words = Vec::new();
    for a in &step.start {
        // `true` = it was not so before, so the rule is the one who may end it.
        let ours = match a {
            RuleAction::DndOn if !dnd_is_on() => {
                dnd_set(true);
                true
            }
            RuleAction::DndOff if dnd_is_on() => {
                dnd_set(false);
                false
            }
            RuleAction::LiveWallPause => {
                let changed = wall(true);
                news |= changed;
                changed
            }
            RuleAction::LiveWallResume => {
                news |= wall(false);
                false
            }
            RuleAction::PowerSaver if super::power::mode().0 > 0 => super::power::set_mode(0),
            RuleAction::ThemeDark | RuleAction::ThemeLight => {
                let dark = *a == RuleAction::ThemeDark;
                news |= IniStore::new().set("shell", "theme", if dark { "dark" } else { "light" }).is_ok();
                aether_core::background::aside("rules-theme", move || {
                    crate::shell::theme_fade::set_dark(dark, dark);
                });
                false
            }
            RuleAction::Notify(text) => {
                crate::shell::popups::message(text, 0xE945, false, 5000);
                false
            }
            _ => false,
        };
        log(&format!("rules: {}", a.as_str()));
        if ours && a.lasts() {
            words.push(a.as_str());
        }
    }
    holds.extend(words.iter().map(String::as_str));
    let holds = holds.join(",");
    if holds != held {
        if holds.is_empty() {
            crate::reg::delete_value(crate::reg::OUR_KEY, HELD);
        } else {
            crate::reg::set_string(crate::reg::OUR_KEY, HELD, &holds);
        }
        with(|s| s.held = Some(holds));
    }
    if news {
        aether_core::app_frame::broadcast_settings_changed();
    }
}

/// Lets the live wallpaper rest, or move again. `true` when there is one and that is a change.
fn wall(rest: bool) -> bool {
    let ini = IniStore::new();
    ini.get_bool("livewall", "on", false) && ini.get_bool("livewall", "pause", false) != rest && ini.set("livewall", "pause", if rest { "1" } else { "0" }).is_ok()
}
