//! Own shortcuts: `[keys] <action>=Ctrl+Alt+T` in settings.ini; `app1`..`app5` start the program in `app1path`..

use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
use aether_shell_core::personal_cfg::{ACTIONS, APP_SLOTS, keys_allowed, keys_parse, shortcuts_get};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use super::actions::run;

const KEY_ID0: i32 = 0x5900;
/// Registered shortcuts: what each one does.
static KEYS: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

pub(super) fn keys_stop() {
    let n = std::mem::take(&mut *KEYS.borrow_mut()).len();
    for i in 0..n {
        // SAFETY: ids registered below on our own message window.
        let _ = unsafe { UnregisterHotKey(Some(MSG.get()), KEY_ID0 + i as i32) };
    }
}

pub(super) fn keys_start() {
    keys_stop();
    let names = ACTIONS.iter().map(|a| a.0.to_string()).chain((1..=APP_SLOTS).map(|n| format!("app{n}")));
    let mut on = Vec::new();
    let mut taken = Vec::new();
    for name in names {
        let text = shortcuts_get(&name);
        let Some((mods, vk)) = keys_parse(&text).filter(|k| keys_allowed(k.0, k.1)) else { continue };
        let id = KEY_ID0 + on.len() as i32;
        // SAFETY: our own message window; the ids are not used elsewhere.
        if unsafe { RegisterHotKey(Some(MSG.get()), id, HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0), vk) }.is_ok() {
            on.push(name);
        } else {
            taken.push(text);
        }
    }
    if !taken.is_empty() {
        log(&format!("own shortcuts: in use by another program: {}", taken.join(", ")));
        crate::shell::toast::hk_toast(&format!("Another program already uses {}", taken.join(", ")), 0xE783);
    }
    *KEYS.borrow_mut() = on;
}

/// WM_HOTKEY of an own shortcut. false = not one of ours.
pub fn key_pressed(id: i32) -> bool {
    let name = usize::try_from(id - KEY_ID0).ok().and_then(|i| KEYS.borrow().get(i).cloned());
    let Some(name) = name else { return false };
    run(&name);
    true
}
