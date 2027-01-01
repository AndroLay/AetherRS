//! The keyboard hook: Win alone, the volume and Caps Lock keys, and what a full-screen game gets. It has its own
//! thread, so that typing never waits for the shell.

use std::ffi::c_void;
use windows::Win32::System::SystemServices::{APPCOMMAND_VOLUME_DOWN, APPCOMMAND_VOLUME_MUTE, APPCOMMAND_VOLUME_UP};
use windows::Win32::System::Threading::{CreateThread, THREAD_CREATION_FLAGS, WaitForSingleObject};
use aether_shell_rt::ids::{W12_KBSIG, WM_W12_SHELLKEY, WM_W12_TASKMGR, WM_WINKEY};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{GAME_FS, QUITTING, SHELL_MODE, WIN_KEY};
use aether_shell_rt::win::{HI, MSG};
use crate::features::hotkeys::is_off;
use crate::ui_logic::{W12_STARTKEY_NONE, W12_STARTKEY_TOGGLE};

static KB_HOOK: crate::sync::AtomicHandle<HHOOK> = crate::sync::AtomicHandle::null();
static KB_THREAD: crate::sync::AtomicHandle<HANDLE> = crate::sync::AtomicHandle::null();
static KB_TID: crate::sync::AtomicU32Cell = crate::sync::AtomicU32Cell::new(0);
// The state of the Win key; only used by the hook's thread.
static KB_WIN_DOWN: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_COMBO: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_SEARCH: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_WIN_SS_SWALLOWED: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);
static KB_CTRL_ESC_PENDING: crate::sync::AtomicFlag = crate::sync::AtomicFlag::new(false);

/// Is the key down now?
#[inline]
fn ak(vk: u32) -> i16 {
    unsafe { GetAsyncKeyState(vk as i32) }
}

/// Windows opens its Start when Win is released and no other key was seen; the unused VK 0xE8 is sent to prevent
/// that. The hook lets this input pass (dwExtraInfo = W12_KBSIG).
/// A window is moved with a key held (`altdrag`): neither the menu of that window nor Start opens when it goes up.
pub(crate) fn drag_began() {
    if KB_WIN_DOWN.get() {
        KB_WIN_COMBO.set(true);
        KB_WIN_SEARCH.set(false);
    }
    kb_mask_start_key();
}

fn kb_mask_start_key() {
    let mut inp: [INPUT; 2] = unsafe { std::mem::zeroed() };
    for i in inp.iter_mut() {
        i.r#type = INPUT_KEYBOARD;
        i.Anonymous.ki.dwExtraInfo = W12_KBSIG;
    }
    inp[0].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
    inp[1].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
    inp[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    unsafe { SendInput(&inp, std::mem::size_of::<INPUT>() as i32) };
}

/// Runs on the hook's thread (kb_thread).
unsafe extern "system" fn kb_hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k: &KBDLLHOOKSTRUCT = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if k.dwExtraInfo != W12_KBSIG {
            // the shell's own input passes (see above)
            let vk = k.vkCode;
            let win = vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32;
            let msg = wp.0 as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;

            crate::features::altdrag::key(vk, down);
            crate::features::signs::key(vk, down);

            // Correct the Win state when its release never reached the hook (e.g. Win+L: it happens on the lock
            // screen). Without this, digits, arrows and shortcut letters are swallowed until Win is pressed again.
            if KB_WIN_DOWN.get() && !win && ak(VK_LWIN.0 as u32) >= 0 && ak(VK_RWIN.0 as u32) >= 0 {
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
            }

            // Game mode (a full-screen window while Explorer is the shell): only the Win key and its combinations are
            // handled. Every other key, also volume and Ctrl+Esc, goes straight to the game or Windows.
            if GAME_FS.load(std::sync::atomic::Ordering::Relaxed) && !SHELL_MODE.get() && !win && !KB_WIN_DOWN.get() {
                return CallNextHookEx(Some(KB_HOOK.get()), code, wp, lp);
            }

            // Volume keys: swallowed here, so that Windows' own volume display doesn't appear. The shell changes the
            // volume (shell_app_command) and shows it in the notch through WM_VOLCHG.
            if matches!(vk, 0xAD | 0xAE | 0xAF) && !MSG.get().0.is_null() {
                if down {
                    let cmd = match vk {
                        0xAF => APPCOMMAND_VOLUME_UP.0,
                        0xAE => APPCOMMAND_VOLUME_DOWN.0,
                        _ => APPCOMMAND_VOLUME_MUTE.0,
                    };
                    crate::shell::volume_keys::vol_key_post(cmd);
                }
                return LRESULT(1);
            }

            // Ctrl+Shift+Esc: route to AetherRS Task Manager when Task Manager is set to "AetherRS only".
            if vk == 0x1B
                && down
                && ak(0x11) < 0
                && ak(0x10) < 0
                && ak(0x12) >= 0
                && aether_shell_core::programs::apps::replaces_windows(&aether_shell_core::programs::apps::TASKMGR)
            {
                aether_core::background::aside("task-manager", || aether_shell_core::programs::apps::launch_taskmgr(None));
                return LRESULT(1);
            }

            // Calculator key (VK_LAUNCH_APP2): route to AetherRS Calculator when set to "AetherRS only".
            if vk == 0xB7 && aether_shell_core::programs::apps::replaces_windows(&aether_shell_core::programs::apps::CALC) {
                if down {
                    aether_core::background::aside("calc", || {
                        let _ = aether_shell_core::programs::apps::open_builtin("calc.exe", None);
                    });
                }
                return LRESULT(1);
            }

            let tab_off = vk == VK_TAB.0 as u32 && KB_WIN_DOWN.get() && is_off(MOD_WIN.0, vk);
            if SHELL_MODE.get() && !tab_off {
                let r = crate::features::switcher::window::tasks_key(k, wp.0, KB_WIN_DOWN.get());
                if r == 2 {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                }
                if r != 0 {
                    if KB_WIN_DOWN.get() {
                        kb_mask_start_key();
                    }
                    return LRESULT(1);
                }
            }

            if !win && vk == 'S' as u32 && KB_WIN_SS_SWALLOWED.get() {
                if !down {
                    KB_WIN_SS_SWALLOWED.set(false);
                    return LRESULT(1);
                }
                if KB_WIN_DOWN.get() || ak('S' as u32) < 0 {
                    return LRESULT(1);
                }
                KB_WIN_SS_SWALLOWED.set(false); // correct it when Windows never sent the earlier release of S
            }

            if !win && vk == VK_ESCAPE.0 as u32 {
                if down {
                    // Ctrl+Shift+Esc -> AetherRS Task Manager when `[apps] taskmgr` is enabled.
                    let ctrl_shift_esc = !KB_WIN_DOWN.get()
                        && ak(VK_CONTROL.0 as u32) < 0
                        && ak(VK_SHIFT.0 as u32) < 0
                        && ak(VK_MENU.0 as u32) >= 0;
                    if ctrl_shift_esc && !QUITTING.get() && !MSG.get().0.is_null() && aether_shell_core::programs::apps::enabled(&aether_shell_core::programs::apps::TASKMGR) {
                        let _ = PostMessageW(Some(MSG.get()), WM_W12_TASKMGR, WPARAM(0), LPARAM(0));
                        return LRESULT(1);
                    }
                    let ctrl_esc = !KB_WIN_DOWN.get()
                        && ak(VK_CONTROL.0 as u32) < 0
                        && ak(VK_SHIFT.0 as u32) >= 0
                        && ak(VK_MENU.0 as u32) >= 0;
                    let action = crate::ui_logic::w12_start_shortcut_action(
                        false,
                        false,
                        ctrl_esc,
                        WIN_KEY.get(),
                        QUITTING.get(),
                        !MSG.get().0.is_null(),
                    );
                    if action == W12_STARTKEY_TOGGLE {
                        KB_CTRL_ESC_PENDING.set(true);
                        return LRESULT(1);
                    }
                    KB_CTRL_ESC_PENDING.set(false);
                } else if KB_CTRL_ESC_PENDING.get() {
                    KB_CTRL_ESC_PENDING.set(false);
                    let action = crate::ui_logic::w12_start_shortcut_action(
                        false,
                        false,
                        true,
                        WIN_KEY.get(),
                        QUITTING.get(),
                        !MSG.get().0.is_null(),
                    );
                    if action != W12_STARTKEY_NONE {
                        let _ = PostMessageW(Some(MSG.get()), WM_WINKEY, WPARAM(action as usize), LPARAM(0));
                        return LRESULT(1);
                    }
                }
            }

            if win && down {
                // a new press (not a repeat): reset the state, also when the last release got lost (e.g. Win+L)
                if !KB_WIN_DOWN.get() || ak(vk) >= 0 {
                    KB_WIN_DOWN.set(true);
                    KB_WIN_COMBO.set(
                        ak(VK_CONTROL.0 as u32) < 0 || ak(VK_SHIFT.0 as u32) < 0 || ak(VK_MENU.0 as u32) < 0,
                    );
                    KB_WIN_SEARCH.set(false);
                    if ak('S' as u32) >= 0 {
                        KB_WIN_SS_SWALLOWED.set(false);
                    }
                }
            } else if win {
                let action = crate::ui_logic::w12_start_shortcut_action(
                    KB_WIN_DOWN.get() && !KB_WIN_COMBO.get() && !KB_WIN_SEARCH.get(),
                    KB_WIN_SEARCH.get() && !KB_WIN_COMBO.get(),
                    false,
                    WIN_KEY.get(),
                    QUITTING.get(),
                    !MSG.get().0.is_null(),
                );
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
                if action != W12_STARTKEY_NONE {
                    // The real release of Win is held back; its replacement (0xE8 down/up + VK Win up) is sent here.
                    let mut inp: [INPUT; 3] = std::mem::zeroed();
                    for i in inp.iter_mut() {
                        i.r#type = INPUT_KEYBOARD;
                        i.Anonymous.ki.dwExtraInfo = W12_KBSIG;
                    }
                    inp[0].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
                    inp[1].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
                    inp[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
                    inp[2].Anonymous.ki.wVk = VIRTUAL_KEY(k.vkCode as u16);
                    inp[2].Anonymous.ki.dwFlags = KEYBD_EVENT_FLAGS(KEYEVENTF_KEYUP.0 | KEYEVENTF_EXTENDEDKEY.0);
                    SendInput(&inp, std::mem::size_of::<INPUT>() as i32);
                    let _ = PostMessageW(Some(MSG.get()), WM_WINKEY, WPARAM(action as usize), LPARAM(0));
                    return LRESULT(1);
                }
            } else if KB_WIN_DOWN.get() && down {
                // Switched off in Settings: it goes on to whoever wants it.
                let mut held = MOD_WIN.0;
                for (key, one) in [(VK_CONTROL, MOD_CONTROL), (VK_SHIFT, MOD_SHIFT), (VK_MENU, MOD_ALT)] {
                    if ak(key.0 as u32) < 0 {
                        held |= one.0;
                    }
                }
                if is_off(held, vk) {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                    return CallNextHookEx(Some(KB_HOOK.get()), code, wp, lp);
                }
                if vk == 'S' as u32
                    && !KB_WIN_COMBO.get()
                    && ak(VK_CONTROL.0 as u32) >= 0
                    && ak(VK_SHIFT.0 as u32) >= 0
                    && ak(VK_MENU.0 as u32) >= 0
                {
                    KB_WIN_SEARCH.set(true);
                    KB_WIN_SS_SWALLOWED.set(true);
                    return LRESULT(1);
                }
                // Win+Shift+S in shell mode.
                let sh_down = ak(VK_SHIFT.0 as u32) < 0;
                let ct_down = ak(VK_CONTROL.0 as u32) < 0;
                let al_down = ak(VK_MENU.0 as u32) < 0;
                let mods: usize = (usize::from(sh_down)) | (usize::from(ct_down) << 1) | (usize::from(al_down) << 2);

                if SHELL_MODE.get() && vk == 'S' as u32 && mods == 1 {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                    KB_WIN_SS_SWALLOWED.set(true);
                    kb_mask_start_key();
                    let _ = PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM('S' as usize), LPARAM(1));
                    return LRESULT(1);
                }
                // Intercept all supported Win+<key> combos reliably in shell mode (never intercept Win+L lock screen).
                let bare_win = mods == 0
                    && (matches!(
                        vk,
                        0x45 | 0x52 | 0x49 | 0x44 | 0x4D | 0x41 | 0x4E | 0x58 | 0x56 | 0xBE | 0xBA
                        | 0x5A | 0x50 | 0x4B | 0x57 | 0x24 | 0x13 | 0x2C
                    ) // E R I D M A N X V . ; Z P K W Home Pause PrtScn
                        || ('1' as u32..='9' as u32).contains(&vk)
                        || (VK_LEFT.0 as u32..=VK_DOWN.0 as u32).contains(&vk));
                let space = vk == 0x20 && crate::features::kbd::SEVERAL.load(std::sync::atomic::Ordering::Relaxed);
                let bare_win = bare_win || mods == 0 && space;
                let shift_win = mods == 1 && (space || matches!(vk, 0x4D | 0x25 | 0x27 | 0x52)); // Win+Shift+M / Left / Right / R
                let ctrl_win = mods == 2 && matches!(vk, 0x4C | 0x43 | 0x4F); // Win+Ctrl+L / C / O
                let alt_win = mods == 4 && matches!(vk, 0x54 | 0x44); // Win+Alt+T / D
                if SHELL_MODE.get() && (bare_win || shift_win || ctrl_win || alt_win) {
                    KB_WIN_COMBO.set(true);
                    KB_WIN_SEARCH.set(false);
                    kb_mask_start_key();
                    let _ = PostMessageW(Some(MSG.get()), WM_W12_SHELLKEY, WPARAM(vk as usize), LPARAM(mods as isize));
                    return LRESULT(1);
                }
                KB_WIN_COMBO.set(true);
                KB_WIN_SEARCH.set(false);
            }
        }
    }
    CallNextHookEx(Some(KB_HOOK.get()), code, wp, lp)
}

/// WM_QUIT from kb_hook_stop ends the message loop.
unsafe extern "system" fn kb_thread(_param: *mut c_void) -> u32 {
    // Run at HIGHEST priority so 100% CPU spikes (builds, games, video export) never starve
    // kb_hook_proc past Windows's 300 ms LowLevelHooksTimeout and cause silent hook removal.
    let _ = windows::Win32::System::Threading::SetThreadPriority(
        windows::Win32::System::Threading::GetCurrentThread(),
        windows::Win32::System::Threading::THREAD_PRIORITY_HIGHEST,
    );
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), Some(HI.get()), 0).ok();
    KB_HOOK.set(hook.unwrap_or(HHOOK(std::ptr::null_mut())));
    let mut m: MSG = std::mem::zeroed();
    // Windows silently removes a low-level hook that exceeds LowLevelHooksTimeout once (e.g. heavy CPU load).
    // Check every 30 s (instead of 5 s) to minimize idle kernel wake-ups while keeping recovery automatic.
    let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(None, 0, 30_000, None);
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let game_active = GAME_FS.load(std::sync::atomic::Ordering::Relaxed) && !SHELL_MODE.get();
        if m.message == windows::Win32::UI::WindowsAndMessaging::WM_TIMER && !game_active {
            if KB_WIN_DOWN.get() && ak(VK_LWIN.0 as u32) >= 0 && ak(VK_RWIN.0 as u32) >= 0 {
                KB_WIN_DOWN.set(false);
                KB_WIN_COMBO.set(false);
                KB_WIN_SEARCH.set(false);
            }
            if !KB_WIN_DOWN.get() {
                let old = KB_HOOK.get();
                if !old.0.is_null() {
                    let _ = UnhookWindowsHookEx(old);
                }
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), Some(HI.get()), 0).ok();
                KB_HOOK.set(hook.unwrap_or(HHOOK(std::ptr::null_mut())));
                if hook.is_none() {
                    crate::log::log("keyboard hook: reinstalling failed");
                }
            }
        }
    }
    if !KB_HOOK.get().0.is_null() {
        let _ = UnhookWindowsHookEx(KB_HOOK.get());
        KB_HOOK.set(HHOOK(std::ptr::null_mut()));
    }
    0
}

/// the hook's thread starts when the Win key is used or in shell mode.
pub fn kb_hook_start() {
    if (WIN_KEY.get() || SHELL_MODE.get()) && KB_THREAD.get().0.is_null() {
        let mut tid: u32 = 0;
        let th = unsafe {
            CreateThread(
                None,
                0,
                Some(kb_thread),
                None,
                THREAD_CREATION_FLAGS(0),
                Some(&mut tid as *mut u32),
            )
        };
        if let Ok(h) = th {
            KB_THREAD.set(h);
            KB_TID.set(tid);
        }
    }
}

pub fn kb_hook_stop() {
    let th = KB_THREAD.get();
    if th.0.is_null() {
        return;
    }
    unsafe {
        let _ = PostThreadMessageW(KB_TID.get(), WM_QUIT, WPARAM(0), LPARAM(0));
        WaitForSingleObject(th, 1000);
        let _ = CloseHandle(th);
    }
    KB_THREAD.set(HANDLE(std::ptr::null_mut()));
}
