//! The shortcuts themselves: which keys belong to which action, and registering them with Windows.

use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::win::MSG;
use crate::features::snap::places::{SNL_BOTTOM, SNL_TOP};
use crate::features::task_requests::{TK_DESK_CLOSE, TK_DESK_GO, TK_DESK_NEW, TK_MOVE_WIN, TK_TASKVIEW};
use crate::ui_logic::W12_STARTKEY_SEARCH;
use super::actions::{
    HK_CAL, HK_CLIP, HK_COLOR, HK_CYCLE, HK_DOCK, HK_EMOJI, HK_GAMEBAR, HK_GAME_REC, HK_GAME_SHOT, HK_INFO, HK_MIC,
    HK_MINALL, HK_MINOTHERS, HK_OPEN, HK_PASTE_PLAIN, HK_PEEK, HK_RESTOREALL, HK_SHELLKEY, HK_SHOT, HK_SHOT_AREA,
    HK_SHOT_WIN, HK_SNAPLAYOUT, HK_SNAPMENU, HK_START, HK_TASK, HK_TILEALL, HK_TRAY, HkDef, run_def,
};
use super::off;
use super::peek::hk_peek_end;

const HK_ID0: i32 = 0x5700;
const HK_MAXN: usize = 128;
const HK_M_WIN: u32 = MOD_WIN.0;
const HK_M_SHIFT: u32 = MOD_SHIFT.0;
const HK_M_CTRL: u32 = MOD_CONTROL.0;
const HK_M_ALT: u32 = MOD_ALT.0;
const HK_M_NOREPEAT: u32 = MOD_NOREPEAT.0;

/// Shortcuts with their registration state (source g_hk and g_hkOn).
struct HkSlot {
    def: HkDef,
    on: bool,
}

/// Shell mode shortcut table. Filled by `hotkeys_start`, emptied by `hotkeys_stop`.
static HK_TABLE: SyncCell<RefCell<Vec<HkSlot>>> = SyncCell::new(RefCell::new(Vec::new()));

fn hk_add(t: &mut Vec<HkSlot>, mods: u32, vk: u32, act: i32, arg: i32, arg2: i32, text: &'static str) {
    if t.len() < HK_MAXN {
        t.push(HkSlot {
            def: HkDef {
                mods,
                vk,
                act,
                arg,
                arg2,
                text,
            },
            on: false,
        });
    }
}

/// Fill the table in source order; the index sets the WM_HOTKEY id (HK_ID0 + index). Source HkBuild, 572–624.
fn hk_build() -> Vec<HkSlot> {
    let mut t: Vec<HkSlot> = Vec::with_capacity(HK_MAXN);
    let wm = HK_M_WIN;
    let sm = HK_M_SHIFT;
    let cm = HK_M_CTRL;
    let am = HK_M_ALT;
    // Shortcuts already handled by the hook: registered too so they keep working while an admin window has focus.
    let shell_keys = [
        b'E' as u32,
        b'R' as u32,
        b'I' as u32,
        b'D' as u32,
        b'A' as u32,
        b'X' as u32,
        VK_LEFT.0 as u32,
        VK_RIGHT.0 as u32,
        VK_UP.0 as u32,
        VK_DOWN.0 as u32,
    ];
    for vk in shell_keys {
        hk_add(&mut t, wm, vk, HK_SHELLKEY, vk as i32, 0, "");
    }
    for n in 1..=9u32 {
        let k = b'0' as u32 + n;
        hk_add(&mut t, wm, k, HK_SHELLKEY, k as i32, 0, "");
        hk_add(&mut t, wm | sm, k, HK_DOCK, n as i32, 0, ""); // new instance
        hk_add(&mut t, wm | cm, k, HK_DOCK, n as i32, 1, ""); // last window
        hk_add(&mut t, wm | am, k, HK_DOCK, n as i32, 2, ""); // menu app (jump list)
    }
    hk_add(&mut t, wm | sm, b'S' as u32, HK_SHELLKEY, b'S' as i32, 0, "");
    hk_add(&mut t, wm, b'S' as u32, HK_START, W12_STARTKEY_SEARCH, 0, "");
    hk_add(&mut t, wm, b'Q' as u32, HK_START, W12_STARTKEY_SEARCH, 0, "");
    hk_add(&mut t, wm, VK_TAB.0 as u32, HK_TASK, TK_TASKVIEW, 0, "");
    hk_add(&mut t, wm | cm, b'D' as u32, HK_TASK, TK_DESK_NEW, 0, "");
    hk_add(&mut t, wm | cm, VK_F4.0 as u32, HK_TASK, TK_DESK_CLOSE, 0, "");
    hk_add(&mut t, wm | cm, VK_LEFT.0 as u32, HK_TASK, TK_DESK_GO, -1, "");
    hk_add(&mut t, wm | cm, VK_RIGHT.0 as u32, HK_TASK, TK_DESK_GO, 1, "");
    hk_add(&mut t, wm | cm | sm, VK_LEFT.0 as u32, HK_TASK, TK_MOVE_WIN, -1, "");
    hk_add(&mut t, wm | cm | sm, VK_RIGHT.0 as u32, HK_TASK, TK_MOVE_WIN, 1, "");
    // New shortcuts (they used to do nothing without Explorer).
    hk_add(&mut t, wm, b'M' as u32, HK_MINALL, 0, 0, "");
    hk_add(&mut t, wm | sm, b'M' as u32, HK_RESTOREALL, 0, 0, "");
    hk_add(&mut t, wm, VK_HOME.0 as u32, HK_MINOTHERS, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_COMMA.0 as u32, HK_PEEK, 0, 0, "");
    hk_add(&mut t, wm, b'W' as u32, HK_SHELLKEY, b'D' as i32, 0, ""); // AetherRS widgets live on the desktop: show the desktop
    hk_add(&mut t, wm, b'T' as u32, HK_CYCLE, 1, 0, "");
    hk_add(&mut t, wm | sm, b'T' as u32, HK_CYCLE, -1, 0, "");
    hk_add(&mut t, wm, b'B' as u32, HK_TRAY, 0, 0, "");
    hk_add(&mut t, wm, b'N' as u32, HK_CAL, 0, 0, "");
    hk_add(&mut t, wm | am, b'D' as u32, HK_CAL, 0, 0, "");
    hk_add(&mut t, wm, b'Z' as u32, HK_SNAPMENU, 0, 0, "");
    hk_add(&mut t, wm | am, VK_UP.0 as u32, HK_SNAPLAYOUT, SNL_TOP, 0, "");
    hk_add(&mut t, wm | am, VK_DOWN.0 as u32, HK_SNAPLAYOUT, SNL_BOTTOM, 0, "");
    hk_add(&mut t, wm, VK_PAUSE.0 as u32, HK_OPEN, 0, 0, "ms-settings:about");
    hk_add(&mut t, wm, VK_SNAPSHOT.0 as u32, HK_SHOT, 0, 0, "");
    hk_add(&mut t, wm | am, b'K' as u32, HK_MIC, 0, 0, "");
    hk_add(&mut t, wm | cm, b'O' as u32, HK_OPEN, 0, 0, "osk.exe");
    hk_add(&mut t, wm | cm, b'N' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess-narrator");
    hk_add(&mut t, wm | cm, b'M' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess-magnifier");
    hk_add(&mut t, wm | cm, b'C' as u32, HK_COLOR, 0, 0, "");
    hk_add(&mut t, wm, b'F' as u32, HK_OPEN, 0, 0, "feedback-hub:");
    hk_add(&mut t, wm | cm, b'Q' as u32, HK_OPEN, 0, 0, "ms-quick-assist:");
    // Parts of Explorer/TextInputHost with no replacement yet: say so instead of staying silent.
    hk_add(&mut t, wm, b'V' as u32, HK_CLIP, 0, 0, "");
    hk_add(&mut t, wm | sm, b'V' as u32, HK_PASTE_PLAIN, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_PERIOD.0 as u32, HK_EMOJI, 0, 0, "");
    hk_add(&mut t, wm, VK_OEM_1.0 as u32, HK_EMOJI, 0, 0, "");
    hk_add(&mut t, wm, b'H' as u32, HK_INFO, 0, 0, "Voice typing needs regular Windows");
    hk_add(&mut t, wm, b'G' as u32, HK_GAMEBAR, 0, 0, "");
    // Plain PrtScn opens the capture overlay, like Windows 11. Win+PrtScn saves the full screen.
    // Alt+PrtScn: active window. Placed at the end so the indexes (WM_HOTKEY ids) of older shortcuts do not shift.
    hk_add(&mut t, 0, VK_SNAPSHOT.0 as u32, HK_SHOT_AREA, 0, 0, "");
    hk_add(&mut t, am, VK_SNAPSHOT.0 as u32, HK_SHOT_WIN, 0, 0, "");
    hk_add(&mut t, wm | am, b'T' as u32, HK_TILEALL, 0, 0, ""); // tile all windows in a grid
    hk_add(&mut t, wm | sm, b'F' as u32, HK_OPEN, 0, 0, "aethersearch.exe"); // Fast File Search (Win+Shift+F)
    hk_add(&mut t, wm, b'U' as u32, HK_OPEN, 0, 0, "ms-settings:easeofaccess"); // Accessibility
    hk_add(&mut t, wm, VK_OEM_PLUS.0 as u32, HK_OPEN, 0, 0, "magnify.exe"); // Magnifier (Win+Esc closes it)
    hk_add(&mut t, wm, VK_ADD.0 as u32, HK_OPEN, 0, 0, "magnify.exe");
    hk_add(&mut t, wm, b'0' as u32, HK_SHELLKEY, b'0' as i32, 0, ""); // tenth app
    hk_add(&mut t, wm | am, b'R' as u32, HK_GAME_REC, 0, 0, ""); // Win+Alt+R (U4)
    hk_add(&mut t, wm | am, VK_SNAPSHOT.0 as u32, HK_GAME_SHOT, 0, 0, ""); // Win+Alt+PrtScn (U4)
    for n in 1..=9u32 {
        hk_add(&mut t, wm | cm | sm, b'0' as u32 + n, HK_DOCK, n as i32, 3, ""); // as administrator
    }
    t
}

/// Shortcut name for failure messages, e.g. "Win+Ctrl+D" (source HkName, 626–633).
fn hk_name(d: &HkDef) -> String {
    let key = if d.vk >= b'0' as u32 && d.vk <= b'Z' as u32 {
        (d.vk as u8 as char).to_string()
    } else {
        format!("vk{:02X}", d.vk)
    };
    format!(
        "Win{}{}{}+{}",
        if d.mods & HK_M_CTRL != 0 { "+Ctrl" } else { "" },
        if d.mods & HK_M_SHIFT != 0 { "+Shift" } else { "" },
        if d.mods & HK_M_ALT != 0 { "+Alt" } else { "" },
        key
    )
}

/// Register shell mode shortcuts on the MSG message window and log failures (source HotkeysStart, 635–651).
pub fn hotkeys_start() {
    let msg = MSG.get();
    if msg.0.is_null() {
        return;
    }
    crate::features::clipboard::start(msg);
    off::load();
    let mut t = hk_build();
    let mut ok = 0usize;
    let mut left = 0usize;
    let mut taken = String::new();
    for (i, slot) in t.iter_mut().enumerate() {
        if off::is_off(slot.def.mods, slot.def.vk) {
            left += 1;
            continue;
        }
        slot.on = take(msg, i, &slot.def);
        if slot.on {
            ok += 1;
            continue;
        }
        let nm = hk_name(&slot.def);
        if taken.len() + nm.len() + 2 < 400 {
            if !taken.is_empty() {
                taken.push(' ');
            }
            taken.push_str(&nm);
        }
    }
    let total = t.len();
    let suffix = if taken.is_empty() {
        String::new()
    } else {
        format!(": {}", taken)
    };
    log(&format!(
        "shell mode shortcuts: {} registered, {} switched off, {} held by other processes{}",
        ok,
        left,
        total - ok - left,
        suffix
    ));
    *HK_TABLE.borrow_mut() = t;
}

fn take(msg: HWND, i: usize, def: &HkDef) -> bool {
    // SAFETY: msg is the shell's message window; the id is unique within the HK_ID0 range.
    unsafe { RegisterHotKey(Some(msg), HK_ID0 + i as i32, HOT_KEY_MODIFIERS(def.mods | HK_M_NOREPEAT), def.vk) }.is_ok()
}

/// The settings changed: give up what was switched off, take back what was switched on.
pub fn hotkeys_reload() {
    off::load();
    let msg = MSG.get();
    let mut t = std::mem::take(&mut *HK_TABLE.borrow_mut());
    for (i, slot) in t.iter_mut().enumerate() {
        let want = !off::is_off(slot.def.mods, slot.def.vk);
        if slot.on && !want {
            // SAFETY: the id is the same as registered by `take`.
            let _ = unsafe { UnregisterHotKey(Some(msg), HK_ID0 + i as i32) };
            slot.on = false;
        } else if !slot.on && want {
            slot.on = take(msg, i, &slot.def);
        }
    }
    *HK_TABLE.borrow_mut() = t;
}

/// Release all shell mode shortcuts and close the peek window (source HotkeysStop, 653–660).
pub fn hotkeys_stop() {
    let msg = MSG.get();
    if msg.0.is_null() {
        return;
    }
    crate::features::clipboard::stop(msg);
    {
        let mut t = HK_TABLE.borrow_mut();
        for (i, slot) in t.iter_mut().enumerate() {
            if slot.on {
                // SAFETY: the id is the same as registered by `take`.
                let _ = unsafe { UnregisterHotKey(Some(msg), HK_ID0 + i as i32) };
                slot.on = false;
            }
        }
        t.clear();
    }
    hk_peek_end();
}

/// Run the shortcut action for WM_HOTKEY id `id`. false when the id is not in this table (source HotkeyRun, 663–694).
pub fn hotkey_run(id: i32) -> bool {
    let i = id - HK_ID0;
    if i < 0 || !SHELL_MODE.get() {
        return false;
    }
    // Copy the definition so the table borrow ends before any action runs.
    let def = {
        let t = HK_TABLE.borrow();
        match t.get(i as usize) {
            Some(slot) => slot.def,
            None => return false,
        }
    };
    run_def(def);
    true
}

/// An action chosen by name (features/personal): the same code as the built-in shortcut.
pub(crate) fn action_run(name: &str) {
    let (act, arg) = match name {
        "start" => (HK_START, 0),
        "desktop" => (HK_SHELLKEY, b'D' as i32),
        "taskview" => (HK_TASK, TK_TASKVIEW),
        "notifications" => (HK_CAL, 0),
        "tile" => (HK_TILEALL, 0),
        "snap" => (HK_SNAPMENU, 0),
        "shot" => (HK_SHOT_AREA, 0),
        "clipboard" => (HK_CLIP, 0),
        "emoji" => (HK_EMOJI, 0),
        "mic" => (HK_MIC, 0),
        _ => return,
    };
    run_def(HkDef { mods: 0, vk: 0, act, arg, arg2: 0, text: "" });
}
