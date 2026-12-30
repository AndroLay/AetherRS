//! What a click on a widget does.

use aether_shell_core::agenda;
use crate::widget_logic as wl;
use crate::bar::{FLY, MARGIN_B, PILLS, PN_CAL};
use crate::media::{media_cmd, media_seek};
use crate::prelude::*;
use crate::session::{DIR, RAD_WIFI};
use crate::win::{s, send_keys, w12_invalidate};
use super::board::{
    ensure_slot_vecs, wg_id_for_pill, wg_scale, wg_slot_idx, widgets_ini_path, widgets_save,
};
use super::change::wg_edit_click;
use super::feeds::{Feed, extra, feed_refresh};
use super::files::known_folder;
use super::moving::wg_is_edit_mode;
use super::nodes::in_rf;
use super::place::{wg_visible, widgets_visibility};
use super::refresh::invalidate_widget_by_id;
use super::state::WG;
use super::texts::{notes_file_path, sticky_path};

// ---- Board, dynamic slot bindings, declarative hit targets, and external SDK widgets ----
#[derive(Clone)]
pub(super) struct ActionHit {
    pub(super) rect: D2D_RECT_F,
    pub(super) action_id: String,
}

fn open_notes_file() {
    let path = notes_file_path();
    if !std::path::Path::new(&path).is_file() {
        let _ = std::fs::write(
            &path,
            "# AetherRS Quick Notes (each line appears on your desktop Notes widget)\r\nShip AetherRS desktop widgets\r\n",
        );
    }
    if !aether_shell_core::programs::apps::edit_text(&path) {
        crate::hooks::shell_open(&path);
    }
}

pub(super) fn open_widgets_ini_file() {
    let path = widgets_ini_path();
    if !std::path::Path::new(&path).is_file() {
        widgets_save();
    }
    if !aether_shell_core::programs::apps::edit_text(&path) {
        crate::hooks::shell_open(&path);
    }
}

fn dispatch_action(action: &str) -> bool {
    if let Some(a) = action.strip_prefix("wx:") {
        let done = wx_action(a);
        widgets_visibility();
        for id in ["timer", "todo", "toggles", "sound"] {
            invalidate_widget_by_id(id);
        }
        return done;
    }
    if let Some(uri) = action.strip_prefix("open:") {
        let t = uri.trim();
        if aether_shell_core::links::shell_ipc::is_safe_action_uri(t) {
            crate::hooks::shell_open(t);
            return true;
        }
        return false;
    }
    if let Some(app) = action.strip_prefix("app:") {
        let dir = DIR.borrow().clone();
        match app {
            "files" => {
                let exe = format!("{dir}\\aetherfiles.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                } else {
                    crate::hooks::shell_open("explorer.exe");
                }
            }
            "search" => {
                let exe = format!("{dir}\\aethersearch.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "taskmgr" => aether_shell_core::programs::apps::launch_taskmgr(None),
            "settings" => crate::hooks::open_aether_settings(Some("--page=home")),
            "snip" => {
                let exe = format!("{dir}\\aethersnip.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "clock" => {
                let exe = format!("{dir}\\aetherclock.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "cleanup" => run_own("aethercleanup.exe", None),
            "volmixer" => run_own("aethervolmixer.exe", None),
            "terminal" => {
                let _ = aether_shell_core::programs::terminal_shell::open_external(None, "");
            }
            _ => return false,
        }
        return true;
    }
    match action {
        "cmd:cal_feeds" => {
            let p = crate::calendar_sync::ensure_calendars_file();
            crate::hooks::shell_open(&p.to_string_lossy());
            true
        }
        "cmd:calendar_sync" => {
            crate::calendar_sync::sync_async();
            true
        }
        "cmd:edit_notes" => {
            open_notes_file();
            true
        }
        "cmd:media_prev" => {
            media_cmd(0, "widget");
            true
        }
        "cmd:media_toggle" => {
            media_cmd(1, "widget");
            true
        }
        "cmd:media_next" => {
            media_cmd(2, "widget");
            true
        }
        "app:media" => {
            let dir = DIR.borrow().clone();
            let exe = format!("{dir}\\aethermedia.exe");
            if std::path::Path::new(&exe).is_file() {
                let _ = std::process::Command::new(exe).spawn();
            }
            true
        }
        a if a.starts_with("cmd:media_seek:") => {
            if let Ok(frac) = a["cmd:media_seek:".len()..].parse::<f32>() {
                media_seek(frac);
            }
            true
        }
        _ => false,
    }
}

/// Handle a left-click on widget pill `pi` in unscaled widget coordinates `(x, y)`.
pub fn widget_click(pi: i32, x: i32, y: i32) -> bool {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return false;
    }
    let slot = k as usize;
    let Some(id) = wg_id_for_pill(pi) else { return false };

    if wg_is_edit_mode() {
        let sc = wg_scale(pi); // back to window pixels
        return wg_edit_click(pi, &id, (x as f32 * sc) as i32, (y as f32 * sc) as i32);
    }

    if id == "system" {
        aether_shell_core::programs::apps::launch_taskmgr(None);
        return true;
    }
    if id == "calendar" {
        let prev = WG.month.prev.get();
        let next = WG.month.next.get();
        let head = WG.month.head.get();
        if in_rf(&prev, x, y) {
            WG.month.offset.set(WG.month.offset.get() - 1);
        } else if in_rf(&next, x, y) {
            WG.month.offset.set(WG.month.offset.get() + 1);
        } else if in_rf(&head, x, y) {
            WG.month.offset.set(0);
        } else {
            return false;
        }
        crate::hooks::relayout();
        if let Some(h) = PILLS.borrow().get(pi as usize).map(|p| p.h) {
            w12_invalidate(h, None, false);
        }
        return true;
    }

    // Check declarative action hit targets first.
    ensure_slot_vecs();
    let hit_act = WG.hits
        .borrow()
        .get(slot)
        .and_then(|list| list.iter().find(|h| in_rf(&h.rect, x, y)).map(|h| h.action_id.clone()));
    if let Some(act) = hit_act {
        return dispatch_action(&act);
    }
    let bg_act = WG.background_acts.borrow().get(slot).cloned().flatten();
    if let Some(act) = bg_act {
        return dispatch_action(&act);
    }
    false
}

/// Open one of our apps from the install folder.
fn run_own(exe: &str, arg: Option<&str>) {
    let p = format!("{}\\{exe}", DIR.borrow());
    if std::path::Path::new(&p).is_file() {
        let mut c = std::process::Command::new(p);
        if let Some(a) = arg {
            c.arg(a);
        }
        let _ = c.spawn();
    }
}

/// Open a text file in Notepad, creating it with `first` when it isn't there.
fn edit_text(path: &str, first: &str) {
    if !std::path::Path::new(path).is_file() {
        let _ = std::fs::write(path, first);
    }
    if !aether_shell_core::programs::apps::edit_text(path) {
        crate::hooks::shell_open(path);
    }
}

fn wx_action(a: &str) -> bool {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Videos};
    let (verb, rest) = a.split_once(':').unwrap_or((a, ""));
    match verb {
        "pm" => crate::hooks::focus_toggle(),
        "pmreset" => crate::hooks::focus_reset(),
        "vol" => {
            use windows::Win32::System::SystemServices::{APPCOMMAND_VOLUME_DOWN, APPCOMMAND_VOLUME_UP};
            let up = rest == "up";
            if FLY.get().0.is_null() {
                send_keys(if up { 0xAF } else { 0xAE }, 0, 0); // standalone host: no shell to ask
            } else {
                crate::hooks::vol_key_post(if up { APPCOMMAND_VOLUME_UP.0 } else { APPCOMMAND_VOLUME_DOWN.0 });
            }
        }
        "mute" => crate::hooks::toggle_mute(),
        "photo_next" => feed_refresh(Feed::Photo),
        "open" => crate::hooks::shell_open(rest),
        "recent" => {
            let p = rest.parse::<usize>().ok().and_then(|i| extra().recents.get(i).cloned());
            if let Some((_, lnk)) = p {
                crate::hooks::shell_open(&lnk);
            }
        }
        "drive" => crate::hooks::open_folder_window(&format!("{rest}\\")),
        "folder" => match rest {
            "This PC" => crate::hooks::open_folder_window("shell:MyComputerFolder"),
            "Recycle Bin" => crate::hooks::open_folder_window("shell:RecycleBinFolder"),
            _ => {
                let id = match rest {
                    "Downloads" => &FOLDERID_Downloads,
                    "Documents" => &FOLDERID_Documents,
                    "Desktop" => &FOLDERID_Desktop,
                    "Music" => &FOLDERID_Music,
                    "Videos" => &FOLDERID_Videos,
                    _ => &windows::Win32::UI::Shell::FOLDERID_Pictures,
                };
                crate::hooks::open_folder_window(&known_folder(id));
            }
        },
        "todo" => {
            // By its name: the list may have changed since it was drawn.
            match agenda::Agenda::here().change_tasks(|all| all.iter_mut().filter(|t| t.id == rest).for_each(|t| t.done = !t.done)) {
                Ok(()) => agenda::say_changed(),
                Err(e) => crate::log::log(&format!("widgets: the task could not be saved: {e}")),
            }
        }
        "todo_edit" => run_own("aethercalendar.exe", Some("--tasks")),
        "sticky_edit" => edit_text(&sticky_path(), ""),
        "calendar" => run_or_panel_calendar(),
        "notifs" => crate::hooks::notch_open_notifications(),
        "weather_city" => crate::hooks::open_aether_settings(Some("--page=widgets")),
        "weather_open" => feed_refresh(Feed::Weather),
        "online" => {
            for f in [Feed::News, Feed::Stocks, Feed::Sports] {
                if wg_visible(f.widget()) {
                    feed_refresh(f);
                }
            }
        }
        "web" => {
            if wl::web_link(rest) {
                crate::hooks::shell_open(rest);
            }
        }
        "tog" => match rest {
            "wifi" => {
                crate::hooks::rad_start(1, RAD_WIFI.get() != 1);
            }
            "bt" => {
                crate::hooks::rad_start(3, crate::hooks::rad_bt_get() != 1);
            }
            "night" => {
                crate::nightlight::toggle();
            }
            "dark" => {
                crate::hooks::toggle_dark();
            }
            _ => return false,
        },
        _ => return false,
    }
    true
}

fn run_or_panel_calendar() {
    // The calendar panel belongs to the shell; the standalone widget host has none.
    if !FLY.get().0.is_null() {
        let mon = crate::monitors::target_monitor().monitor;
        crate::hooks::panel_toggle(PN_CAL, mon.right - s(180.0), mon.bottom - crate::hooks::bar_h() - s(MARGIN_B as f32));
    } else {
        run_own("aethercalendar.exe", None);
    }
}
