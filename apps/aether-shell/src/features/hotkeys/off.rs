//! Built-in shortcuts that are switched off in Settings. The keyboard hook asks for every key that is pressed together with
//! Win, on its own thread, so the list is a few plain numbers.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use aether_shell_core::personal_cfg::builtin_off_keys;

static MANY: AtomicUsize = AtomicUsize::new(0);
static KEYS: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];

/// Read the settings again.
pub(super) fn load() {
    let all = builtin_off_keys();
    let many = all.len().min(KEYS.len());
    MANY.store(0, Ordering::Release);
    for (slot, (mods, vk)) in KEYS.iter().zip(&all) {
        slot.store(mods << 16 | vk, Ordering::Relaxed);
    }
    MANY.store(many, Ordering::Release);
}

/// Does the shell leave this shortcut to others?
pub fn is_off(mods: u32, vk: u32) -> bool {
    let many = MANY.load(Ordering::Acquire);
    many > 0 && KEYS[..many].iter().any(|k| k.load(Ordering::Relaxed) == mods << 16 | vk)
}
