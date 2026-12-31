//! Volume and media keys, and the mouse wheel on the volume icon.

use std::time::{Duration, Instant};
use windows::Win32::System::SystemServices::{
    APPCOMMAND_MEDIA_NEXTTRACK, APPCOMMAND_MEDIA_PLAY_PAUSE, APPCOMMAND_MEDIA_PREVIOUSTRACK, APPCOMMAND_VOLUME_DOWN,
    APPCOMMAND_VOLUME_MUTE, APPCOMMAND_VOLUME_UP,
};
use aether_shell_rt::bar::{IT_VOL, PANEL_OPEN};
use aether_shell_rt::ids::WM_W12_VOLKEY;
use aether_shell_rt::media::media_cmd;
use aether_shell_rt::notch::notch_volume;
use aether_shell_rt::prefs::{ini_int, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::volume::{EP_VOL, MUTE, VOL};
use aether_shell_rt::win::MSG;
use super::start_key::invalidate_pan;

/// `FAPPCOMMAND_MASK` (winuser.h), missing in windows 0.61.3.
const FAPPCOMMAND_MASK_W12: u32 = 0xF000;

/// `(short)HIWORD(lp) & ~FAPPCOMMAND_MASK`.
pub fn get_appcommand_lparam(lp: LPARAM) -> i32 {
    let hi = ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    hi & !(FAPPCOMMAND_MASK_W12 as i32)
}

/// `HIWORD(lp) & FAPPCOMMAND_MASK`.
pub fn get_device_lparam(lp: LPARAM) -> u32 {
    (((lp.0 >> 16) & 0xFFFF) as u32) & FAPPCOMMAND_MASK_W12
}

/// When songs were skipped, and until when skipping is blocked.
static APPCMD_AT: SyncCell<RefCell<Vec<Instant>>> = SyncCell::new(RefCell::new(Vec::new()));
static APPCMD_BLOCK: SyncCell<Cell<Option<Instant>>> = SyncCell::new(Cell::new(None));

/// More than 4 skips within 10 s are blocked for 60 s.
fn app_cmd_skip_allowed() -> bool {
    let now = Instant::now();
    if let Some(until) = APPCMD_BLOCK.get() {
        if now < until {
            return false;
        }
        APPCMD_BLOCK.set(None);
    }
    let mut at = APPCMD_AT.borrow_mut();
    at.retain(|t| now.duration_since(*t) < Duration::from_millis(10_000));
    if at.len() >= 4 {
        APPCMD_BLOCK.set(Some(now + Duration::from_secs(60)));
        at.clear();
        crate::log::log("media: more than 4 track skips from APPCOMMAND in 10 s, blocked for 60 s");
        return false;
    }
    at.push(now);
    true
}

/// `true` = the command is swallowed (not passed on to other programs).
pub fn shell_app_command(cmd: i32, dev: u32) -> bool {
    let src = if dev == FAPPCOMMAND_MOUSE {
        "appcommand-mouse"
    } else if dev == FAPPCOMMAND_OEM {
        "appcommand-oem"
    } else {
        "appcommand-key"
    };
    let c = cmd as u32;
    if c == APPCOMMAND_VOLUME_UP.0 {
        let ep = EP_VOL.borrow().as_ref().cloned();
        if let Some(ep) = ep {
            let _ = unsafe { ep.VolumeStepUp(std::ptr::null()) };
        }
        true
    } else if c == APPCOMMAND_VOLUME_DOWN.0 {
        let ep = EP_VOL.borrow().as_ref().cloned();
        if let Some(ep) = ep {
            let _ = unsafe { ep.VolumeStepDown(std::ptr::null()) };
        }
        true
    } else if c == APPCOMMAND_VOLUME_MUTE.0 {
        crate::features::quick_settings::toggle_mute();
        true
    } else if c == APPCOMMAND_MEDIA_PREVIOUSTRACK.0 {
        if app_cmd_skip_allowed() {
            media_cmd(0, src);
        } else {
            aether_shell_rt::media::media_log(0, "appcommand (diblokir)");
        }
        true
    } else if c == APPCOMMAND_MEDIA_PLAY_PAUSE.0 {
        media_cmd(1, src);
        true
    } else if c == APPCOMMAND_MEDIA_NEXTTRACK.0 {
        if app_cmd_skip_allowed() {
            media_cmd(2, src);
        } else {
            aether_shell_rt::media::media_log(2, "appcommand (diblokir)");
        }
        true
    } else {
        false
    }
}

/// Queues a volume key for the UI thread (from the keyboard hook and the wheel on the volume pill).
pub fn vol_key_post(cmd: u32) {
    let _ = unsafe { PostMessageW(Some(MSG.get()), WM_W12_VOLKEY, WPARAM(cmd as usize), LPARAM(0)) };
}

/// The volume was scrolled on the taskbar: the next change also opens the icon's pop-up.
static VOL_WHEEL: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Mouse wheel on the volume pill: one step per notch (the same as the volume keys, without Windows' own display).
pub fn vol_wheel_post(up: bool) {
    VOL_WHEEL.set(true);
    vol_key_post(if up { APPCOMMAND_VOLUME_UP.0 } else { APPCOMMAND_VOLUME_DOWN.0 });
}

/// `WM_VOLCHG`: the volume is another one, from whatever cause.
pub(super) fn changed(wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (pv, pm) = (VOL.get(), MUTE.get());
    let new_mute = wp.0 != 0;
    let new_vol = lp.0 as i32;
    MUTE.set(new_mute);
    VOL.set(new_vol);
    crate::features::dock::pills::invalidate_pills(true, false);
    if PANEL_OPEN.get() >= 0 {
        invalidate_pan();
    }
    crate::features::dock::tooltip::tip_refresh(IT_VOL, VOL_WHEEL.replace(false));
    super::widgets::widgets_on_volume();
    notch_volume(pv, pm); // the volume shown in the notch (or popup HUD when notch is off)
    if pv >= 0 && (new_vol != pv || (pm && !new_mute)) && !new_mute && new_vol > 0 && !aether_shell_core::quick::switches::dnd_is_on() {
        if ini_int("shell", "volsound", 1) != 0 {
            let theme = ini_string("shell", "sounds", "windows", 16);
            let sv = ini_int("shell", "soundvol", 60).clamp(0, 100) as u32;
            aether_shell_core::media::tones::play_volume_tick(new_vol, new_mute, &theme, sv);
        }
    }
    return LRESULT(0);
}
