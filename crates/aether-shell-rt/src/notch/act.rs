//! What a click does.

use std::io::Write;
use crate::media::{focus_media_source, media_cmd, media_seek};
use crate::notch::state::{HUD_MSG, NTT_HOME, NTT_NOTES, NTT_TIMER, NT_HUD, NT_OPEN};
use crate::prefs::{NOTCH_ALWAYS, NOTCH_LIVE, NOTCH_LYRICS, NOTCH_MEDIA_TEMP, ini_write};
use crate::prelude::*;
use super::downloads_tab::nt_down_act;
use super::focus::{focus_act, focus_step, focus_typed_done, pm_toggle};
use super::ids::{
    NI_ACT_BTN, NI_ACT_DISMISS, NI_ACT_OPEN, NI_BAT, NI_BODY, NI_CAL_EV, NI_CAL_FEEDS, NI_CAL_NEXT, NI_CAL_PREV,
    NI_CAL_SYNC, NI_CAL_TODAY, NI_FDOWN, NI_FSKIP, NI_FUP, NI_FVAL, NI_MEDIA, NI_MUTE, NI_NET, NI_NEXT, NI_NOTECLEAR,
    NI_NOTECOPY, NI_NOTEDEL, NI_NOTEFILE, NI_NOTEROW, NI_PMGO, NI_PMSTOP, NI_PMTOG, NI_PREV, NI_RING, NI_SEEK, NI_SET,
    NI_SYS, NI_SYS_ALWAYS, NI_SYS_LYR, NI_SYS_MEDIA, NI_SYS_MEDTEMP, NI_TAB, NTT_CAL, NTT_DOWN, NTT_NOTIF,
};
use super::notes::{note_clear_all, note_delete_recent, nt_copy, nt_note_path, nt_notes_load};
use super::open::{nt_close, nt_open};
use super::pages::{PAGES, nt_refit};
use super::parts::{nt_inval, nt_local, nt_wstr};
use super::place::{nt_go, nt_idle_apply};
use super::shelf::nt_shelf_act;
use super::song::{nt_live_sync, nt_lyr_want};
use super::state::{NOTCH, NT_STATE, NT_WND, nt_tick64};

// Click on a notch element: open, media, tab, timer, notes, network/battery, and more.
pub(super) fn nt_act(id: i32) {
    if nt_down_act(id) {
        return;
    }
    let st = NT_STATE.get();
    focus_typed_done(); // a click elsewhere takes over what was typed
    if id == NI_ACT_OPEN {
        if let Some(act) = crate::island_host::primary_activity() {
            if let Some(dl) = act.deep_link {
                if crate::shell_ipc::is_safe_action_uri(&dl) {
                    nt_close(false);
                    if let Some(alias) = dl.strip_prefix("app:") {
                        let exe_name = match alias {
                            "files" => "aetherfiles.exe",
                            "settings" => "aethersettings.exe",
                            "taskmgr" => "aethertaskmgr.exe",
                            "photos" => "aetherphotos.exe",
                            "media" => "aethermedia.exe",
                            "notepad" => "aethernotepad.exe",
                            "calc" => "aethercalc.exe",
                            "clock" => "aetherclock.exe",
                            "calendar" => "aethercalendar.exe",
                            "search" => "aethersearch.exe",
                            "cleanup" => "aethercleanup.exe",
                            _ => "",
                        };
                        if !exe_name.is_empty() {
                            let p = crate::log::exe_dir().join(exe_name);
                            if p.is_file() {
                                crate::hooks::shell_open(&p.to_string_lossy());
                            }
                        }
                    } else {
                        crate::hooks::shell_open(&dl);
                    }
                }
            }
        }
        return;
    }
    if super::messages::act(id) || super::edit::act(id) || super::settings_tab::act(id) {
        return;
    }
    if id == NI_ACT_DISMISS {
        if let Some(act) = crate::island_host::primary_activity() {
            crate::island_host::dismiss_activity(&act.id);
        }
        nt_inval();
        return;
    }
    if (NI_ACT_BTN..NI_ACT_BTN + 3).contains(&id) {
        let idx = (id - NI_ACT_BTN) as usize;
        if let Some(act) = crate::island_host::primary_activity() {
            if let Some(a) = act.actions.get(idx) {
                let _ = crate::island_host::trigger_action(&act.id, &a.id);
            }
        }
        nt_inval();
        return;
    }
    if id == NI_BODY || (id == NI_MEDIA && st != NT_OPEN) {
        if st != NT_OPEN {
            let target_tab = if st == NT_HUD && NOTCH.hud.kind.get() == HUD_MSG {
                if NOTCH.msg.glyph.get() == 0xE787 { NTT_CAL } else { NTT_TIMER }
            } else {
                crate::prefs::NOTCH_PAGES.borrow().first().map_or(NTT_HOME, |i| PAGES[*i].1)
            };
            nt_open(target_tab);
        }
        return;
    }
    if id == NI_MEDIA {
        nt_close(false);
        focus_media_source();
        return;
    }
    if (NI_PREV..=NI_NEXT).contains(&id) {
        media_cmd(id - NI_PREV, "notch");
        return;
    }
    if id == NI_SEEK {
        // the fraction is computed from the click position against the last drawn bar line (drawing space: NOTCH.origin_x)
        let (bl, br, _) = NOTCH.song.bar.get();
        if br > bl {
            media_seek((nt_local(NOTCH.click_x.get()) - bl) / (br - bl));
        }
        nt_inval();
        return;
    }
    if id == NI_SYS_MEDIA {
        // "Media" chip on the System card: turns the media island on or off, saved to the ini
        let on = !NOTCH_LIVE.get();
        NOTCH_LIVE.set(on);
        let _ = ini_write("shell", "notchlive", if on { "1" } else { "0" });
        nt_live_sync();
        nt_inval();
        return;
    }
    if id == NI_SYS_LYR {
        // "Lyrics" chip: saved to [shell] notchlyrics; when enabled, lyrics for the active song are requested
        let on = !NOTCH_LYRICS.get();
        NOTCH_LYRICS.set(on);
        let _ = ini_write("shell", "notchlyrics", if on { "1" } else { "0" });
        if on {
            nt_lyr_want();
        }
        nt_inval();
        return;
    }
    if id == NI_SYS_MEDTEMP {
        // "Keep"/"Temporary" chip: saved to [shell] notchmedtemp
        let on = !NOTCH_MEDIA_TEMP.get();
        NOTCH_MEDIA_TEMP.set(on);
        let _ = ini_write("shell", "notchmedtemp", if on { "1" } else { "0" });
        nt_live_sync();
        nt_inval();
        return;
    }
    if id == NI_SYS_ALWAYS {
        // "Auto-hide"/"Always show" chip: saved to [shell] notchalways
        let on = !NOTCH_ALWAYS.get();
        NOTCH_ALWAYS.set(on);
        let _ = ini_write("shell", "notchalways", if on { "1" } else { "0" });
        nt_idle_apply();
        nt_inval();
        return;
    }
    if id == NI_SET {
        NOTCH.settings_open.set(!NOTCH.settings_open.get());
        if NOTCH.settings_open.get() {
            NOTCH.edit.on.set(false);
        }
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_NET || id == NI_BAT {
        nt_close(false);
        crate::hooks::shell_open(if id == NI_NET { "ms-settings:network-status" } else { "ms-settings:batterysaver" });
        return;
    }
    if id == NI_MUTE {
        crate::hooks::toggle_mute(); // the new value also arrives via WM_VOLCHG
    } else if (NI_TAB..NI_TAB + 8).contains(&id) {
        let was_exp = NOTCH.msg.expanded.get() != 0;
        NOTCH.tab.set(id - NI_TAB);
        NOTCH.settings_open.set(false);
        if NOTCH.tab.get() == NTT_DOWN {
            crate::shell_downloads::look_finished();
        }
        if NOTCH.tab.get() != NTT_NOTIF && was_exp {
            NOTCH.msg.expanded.set(0);
            if NT_STATE.get() == NT_OPEN {
                nt_go(NT_OPEN);
            }
        }
        if NOTCH.tab.get() == NTT_NOTES {
            nt_notes_load();
        }
        nt_refit();
    } else if nt_shelf_act(id) {
        return;
    } else if id == NI_CAL_PREV {
        NOTCH.calendar.offset.set(NOTCH.calendar.offset.get() - 1);
    } else if id == NI_CAL_NEXT {
        NOTCH.calendar.offset.set(NOTCH.calendar.offset.get() + 1);
    } else if id == NI_CAL_TODAY {
        NOTCH.calendar.offset.set(0);
    } else if id == NI_CAL_SYNC {
        crate::calendar_sync::sync_async();
    } else if id == NI_CAL_FEEDS {
        let p = crate::calendar_sync::ensure_calendars_file();
        nt_close(false);
        crate::hooks::shell_open(&p.to_string_lossy());
        return;
    } else if (NI_CAL_EV..NI_CAL_EV + 4).contains(&id) {
        let url = NOTCH.calendar.urls.borrow()[(id - NI_CAL_EV) as usize].clone();
        if !url.is_empty() {
            nt_close(false);
            crate::hooks::shell_open(&url);
            return;
        }
    } else if id == NI_RING || id == NI_PMTOG || id == NI_PMGO {
        pm_toggle();
    } else if id == NI_PMSTOP {
        focus_act("stop");
    } else if id == NI_FSKIP {
        focus_act("skip");
    } else if (NI_FDOWN..NI_FDOWN + 4).contains(&id) {
        focus_step(id - NI_FDOWN, -1);
    } else if (NI_FUP..NI_FUP + 4).contains(&id) {
        focus_step(id - NI_FUP, 1);
    } else if (NI_FVAL..NI_FVAL + 3).contains(&id) {
        NOTCH.focus.typed.borrow_mut().clear();
        NOTCH.focus.editing.set(id - NI_FVAL);
    } else if id == NI_NOTEFILE {
        let path = nt_note_path();
        if !path.exists() {
            // does not exist yet: create it empty (UTF-8 BOM) so it can be opened
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                let _ = f.write_all(&[0xEF, 0xBB, 0xBF]);
            }
        }
        nt_close(false);
        crate::hooks::shell_open(&path.to_string_lossy());
        return;
    } else if id == NI_NOTECLEAR {
        NOTCH.notes.editing.set(-1);
        let _ = note_clear_all(&nt_note_path());
        nt_notes_load();
    } else if (NI_NOTEDEL..NI_NOTEDEL + NOTCH.notes.count.get()).contains(&id) {
        let i = (id - NI_NOTEDEL) as usize;
        if NOTCH.notes.editing.get() == i as i32 {
            NOTCH.notes.editing.set(-1);
            NOTCH.notes.typed.borrow_mut()[0] = 0;
            NOTCH.notes.typed_len.set(0);
        }
        let _ = note_delete_recent(&nt_note_path(), i);
        nt_notes_load();
    } else if (NI_NOTECOPY..NI_NOTECOPY + NOTCH.notes.count.get()).contains(&id) {
        let i = (id - NI_NOTECOPY) as usize;
        let row = nt_wstr(&NOTCH.notes.lines.borrow()[i]);
        nt_copy(&row);
        NOTCH.notes.copied.set(i as i32);
        NOTCH.notes.copied_at.set(nt_tick64());
    } else if (NI_NOTEROW..NI_NOTEROW + NOTCH.notes.count.get()).contains(&id) {
        // Clicking a note loads it into the input bar for live editing & updating.
        let i = (id - NI_NOTEROW) as usize;
        let row = nt_wstr(&NOTCH.notes.lines.borrow()[i]);
        let units: Vec<u16> = row.encode_utf16().take(299).collect();
        let mut buf = NOTCH.notes.typed.borrow_mut();
        buf[..units.len()].copy_from_slice(&units);
        buf[units.len()] = 0;
        drop(buf);
        NOTCH.notes.typed_len.set(units.len() as i32);
        NOTCH.notes.editing.set(i as i32);
        let _ = unsafe { SetForegroundWindow(NT_WND.get()) };
    } else if id == NI_SYS {
        nt_close(false);
        crate::hooks::shell_open("taskmgr.exe");
        return;
    }
    nt_inval();
}
