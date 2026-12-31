//! Notifications as cards at the edge of the screen, and volume, brightness, and short messages outside the notch: for
//! those who like it the way of Windows, and for everybody without a notch. How both look belongs to a theme. The two
//! windows only exist while something is shown. `README.md` in this folder says how it works.

mod state;
mod update;
mod view;
mod window;

use std::sync::atomic::{AtomicU32, Ordering};
use crate::prefs::{NOTCH_ON, ini_int};
use crate::prelude::*;
use crate::session::{FULLSCREEN, QUITTING, SHELL_MODE};
use state::{Settings, State, What, Which};
use super::notch::{NT_WND, NtNotif, nt_fs_policy};

static STATE: SyncCell<RefCell<State>> = SyncCell::new(RefCell::new(State::NEW));

/// The only way to the data. `f` calls nothing that can send a message (no window, no icon): this feature's own window
/// would answer it while the data is still in use.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.borrow_mut())
}

fn no_notch() -> bool {
    !NOTCH_ON.get() || NT_WND.get().0.is_null()
}

/// Notifications come as cards whenever user chooses card style OR when Notch is disabled/hidden.
pub fn cards() -> bool {
    with(|s| s.set.cards) || no_notch()
}

/// Volume and brightness HUD popup: active whenever user picks non-notch HUD style OR Notch is off.
pub fn hud() -> bool {
    with(|s| s.set.hud) != 0 || no_notch()
}

/// Leaves a window that shows notifications out of recordings and shared screens, when the user wants that. Windows
/// does the work; nobody has to notice that a recording runs. For new windows, and after a change of the settings.
pub fn keep_private(h: HWND) {
    if h.0.is_null() {
        return;
    }
    let how = if ini_int("shell", "notifprivate", 0) == 1 { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    // SAFETY: one of our own windows; Windows refuses a handle that is gone.
    if let Err(e) = unsafe { SetWindowDisplayAffinity(h, how) } {
        aether_core::log::log(&format!("notifications: Windows did not hide them from recordings ({e})"));
    }
}

/// At the start of the shell and after a change of the settings.
pub fn reload() {
    let set = Settings {
        cards: ini_int("shell", "notifstyle", 0) == 1,
        place: ini_int("shell", "notifpos", 0).clamp(0, 3),
        stay_ms: ini_int("shell", "notifsecs", 5).clamp(2, 60) as u64 * 1000,
        hud: ini_int("shell", "hudstyle", 0).clamp(0, 3),
        look: ini_int("shell", "poplook", 0).clamp(0, 2),
    };
    with(|s| s.set = set);
    keep_private(with(|s| s.shown(Which::Cards).h));
    keep_private(NT_WND.get());
    // Without a notch nobody has asked Windows to tell about the brightness.
    window::watch_brightness(no_notch() && SHELL_MODE.get());
    if !cards() {
        with(State::forget_cards);
        window::leave(Which::Cards);
    }
}

/// What may be shown over a program that fills the screen is one setting for the notch and for this.
fn hidden_now() -> bool {
    FULLSCREEN.get() && nt_fs_policy() == 0 || QUITTING.get()
}

/// Whether a card would be seen now. Reminders wait until it is.
pub fn may_show() -> bool {
    !hidden_now()
}

/// Notifications that came while Do Not Disturb was on.
static DND_DIGEST_COUNT: AtomicU32 = AtomicU32::new(0);

/// A notification of a program. It is in the list behind the clock already.
pub fn card(n: NtNotif) {
    if hidden_now() {
        return;
    }
    if super::hooks::dnd_is_on() {
        DND_DIGEST_COUNT.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if with(|s| s.come(n, window::now())) {
        window::place_cards();
    }
}

/// Show a single concise digest summary when Do Not Disturb is turned off (`71-15` / `F1`).
pub fn flush_dnd_digest() {
    let count = DND_DIGEST_COUNT.swap(0, Ordering::Relaxed);
    if count > 0 {
        let label = if count == 1 {
            "Do Not Disturb off \u{00B7} 1 notification arrived while muted".to_string()
        } else {
            format!("Do Not Disturb off \u{00B7} {count} notifications arrived while muted")
        };
        message(&label, 0xEA8F, false, 3600);
    }
}

pub fn volume() {
    show(What::Volume, 1500);
}

pub fn brightness(v: i32) {
    show(What::Brightness(v), 1500);
}

/// A short message of AetherRS itself, when there is no notch for it.
pub fn message(text: &str, g: u16, red: bool, ms: u32) {
    show(What::Message(text.chars().take(95).collect(), g, red), ms);
}

/// Open one of our own programs. The user hears about it when that does not work.
pub fn open_own(exe: &str, args: &[&str]) -> bool {
    let started = aether_core::proc::run(None, &aether_core::log::exe_dir().join(exe), args);
    if !started {
        message(&format!("Could not open {exe}"), 0xE7BA, true, 4000);
    }
    started
}

fn show(w: What, ms: u32) {
    if hidden_now() {
        return;
    }
    with(|s| s.what = Some(w));
    window::show_hud(ms);
}

/// At the end of the shell.
pub fn end() {
    window::watch_brightness(false);
    window::close();
}
