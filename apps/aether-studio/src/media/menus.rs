//! The menus of Media Player.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::{dialogs, load_queue, Aspect, Hit, SPEEDS};
use super::commands::*;
use super::win::*;

pub(super) fn add(m: HMENU, id: u32, text: &str, enabled: bool, checked: bool) {
    let t = HSTRING::from(text);
    let mut flags = MF_STRING;
    if !enabled {
        flags |= MF_GRAYED;
    }
    if checked {
        flags |= MF_CHECKED;
    }
    // SAFETY: the menu copies the text.
    unsafe {
        let _ = crate::lang::AppendMenuW(m, flags, id as usize, &t);
    }
}

pub(super) fn sep(m: HMENU) {
    // SAFETY: plain call.
    unsafe {
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    }
}

/// Popup menu: `row` for a play queue row, `more` for the More button, else the video/art area.
pub(super) fn menu(h: HWND, pt: POINT, row: Option<usize>, more: bool) {
    let Some((has, playing, rate, cur_ok, full, n, aspect)) =
        with(|p| (!p.queue.is_empty(), p.playing, p.rate, p.current().map(|c| !c.contains("://")).unwrap_or(false), p.full, p.queue.len(), p.aspect))
    else {
        return;
    };
    // SAFETY: menus created and destroyed here; TrackPopupMenu runs modally outside the player borrow.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let speed = if row.is_none() {
            let sm = CreatePopupMenu().ok();
            if let Some(sm) = sm {
                for (i, r) in SPEEDS.iter().enumerate() {
                    let label = if *r == 1.0 { "Normal".to_string() } else { format!("{r}x") };
                    add(sm, C_SPEED + i as u32, &label, has, (*r - rate).abs() < 0.001);
                }
            }
            sm
        } else {
            None
        };
        // Only when there is something to choose.
        let tracks = if row.is_none() && has { with(|p| p.audio_tracks()).unwrap_or_default() } else { Vec::new() };
        let audio_m = if tracks.len() > 1 { CreatePopupMenu().ok() } else { None };
        if let Some(am) = audio_m {
            for (i, name, on) in &tracks {
                add(am, C_AUDIO + i, &name.replace('&', "&&"), true, *on);
            }
        }
        let aspect_m = if row.is_none() {
            let am = CreatePopupMenu().ok();
            if let Some(am) = am {
                let modes = [Aspect::Fit, Aspect::Fill, Aspect::Wide16x9, Aspect::Std4x3];
                for (i, a) in modes.iter().enumerate() {
                    add(am, C_ASPECT_BASE + i as u32, a.label(), has, *a == aspect);
                }
            }
            am
        } else {
            None
        };
        if let Some(i) = row {
            add(m, C_ROW_PLAY, "Play", true, false);
            add(m, C_ROW_NEXT, "Play next", n > 1, false);
            add(m, C_ROW_REMOVE, "Remove from queue", true, false);
            sep(m);
            add(m, C_ROW_FOLDER, "Show in folder", true, false);
            add(m, C_ROW_PROPS, "Properties", true, false);
            let _ = i;
        } else if more {
            let (lib_on, mini_on, subs_on, has_loop, sub_off) = with(|p| (p.lib_open, p.mini, p.subs_on, p.loop_a.is_some() || p.loop_b.is_some(), p.sub_offset)).unwrap_or((false, false, true, false, 0.0));
            add(m, C_OPEN_FILE, "Open file(s) / playlist...\tCtrl+O", true, false);
            add(m, C_OPEN_FOLDER, "Open folder...\tCtrl+Shift+O", true, false);
            add(m, C_LIBRARY, "Library (Music & Videos)\tCtrl+L", true, lib_on);
            add(m, C_MINI, "Picture-in-Picture / Mini\tCtrl+Shift+P", true, mini_on);
            if with(|p| p.video_mode()).unwrap_or(false) {
                add(m, C_SNAPSHOT, "Save snapshot (PNG)\tS", true, false);
            }
            sep(m);
            add(m, C_LOOP_A, "A-B Loop: Set point A\tShift+[", has, false);
            add(m, C_LOOP_B, "A-B Loop: Set point B\tShift+]", has, false);
            if has_loop {
                add(m, C_LOOP_CLEAR, "A-B Loop: Clear\t\\", true, false);
            }
            sep(m);
            add(m, C_LOAD_SUB, "Load subtitles (.srt/.vtt)...", has, false);
            add(m, C_TOGGLE_SUB, "Show subtitles\tCtrl+U", has, subs_on);
            add(m, C_SUB_EARLIER, "Subtitle sync -0.5s\tAlt+Left", has, false);
            add(m, C_SUB_LATER, &format!("Subtitle sync +0.5s ({sub_off:+.1}s)\tAlt+Right"), has, false);
            add(m, C_SAVE_M3U, "Save playlist (.m3u)...", has, false);
            sep(m);
            if let Some(sm) = speed {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, sm.0 as usize, w!("Speed"));
            }
            if let Some(am) = audio_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, am.0 as usize, w!("Audio track"));
            }
            if let Some(am) = aspect_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, am.0 as usize, w!("Aspect ratio"));
            }
            sep(m);
            add(m, C_SHOW_FOLDER, "Show in folder", cur_ok, false);
            add(m, C_PROPS, "Properties", cur_ok, false);
            add(m, C_CLEAR, "Clear queue", has, false);
        } else {
            add(m, C_PLAY_PAUSE, if playing { "Pause\tCtrl+P" } else { "Play\tCtrl+P" }, has, false);
            add(m, C_PREV, "Previous\tCtrl+B", has, false);
            add(m, C_NEXT, "Next\tCtrl+F", has, false);
            sep(m);
            add(m, C_FULL, if full { "Exit full screen\tF" } else { "Full screen\tF" }, true, false);
            let is_top = (GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
            add(m, C_ALWAYS_TOP, "Always on top", true, is_top);
            if with(|p| p.video_mode()).unwrap_or(false) {
                add(m, C_SNAPSHOT, "Save snapshot (PNG)\tS", true, false);
                add(m, C_COPY_FRAME, "Copy frame\tCtrl+Shift+C", true, false);
            }
            if let Some(sm) = speed {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, sm.0 as usize, w!("Speed"));
            }
            if let Some(am) = audio_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, am.0 as usize, w!("Audio track"));
            }
            if let Some(am) = aspect_m {
                let _ = crate::lang::AppendMenuW(m, MF_POPUP | if has { MF_ENABLED } else { MF_GRAYED }, am.0 as usize, w!("Aspect ratio"));
            }
            let (lib_on, mini_on, subs_on, recent) = with(|p| (p.lib_open, p.mini, p.subs_on, p.recent.clone())).unwrap_or_default();
            add(m, C_LOAD_SUB, "Load subtitles (.srt/.vtt)...", has, false);
            add(m, C_TOGGLE_SUB, "Show subtitles\tV", has, subs_on);
            sep(m);
            add(m, C_OPEN_FILE, "Open file(s)...\tCtrl+O", true, false);
            add(m, C_OPEN_FOLDER, "Open folder...\tCtrl+Shift+O", true, false);
            if !has {
                add(m, C_RESUME, "Continue where you stopped", load_queue().is_some(), false);
            }
            if let Some(rm) = CreatePopupMenu().ok().filter(|_| !recent.is_empty()) {
                for (i, f) in recent.iter().take(12).enumerate() {
                    let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().replace('&', "&&")).unwrap_or_default();
                    let _own = crate::lang::raw();
                    add(rm, C_RECENT + i as u32, &name, true, false);
                }
                sep(rm);
                add(rm, C_CLEAR_RECENT, "Clear recent files", true, false);
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, rm.0 as usize, w!("Recent files"));
            }
            sep(m);
            add(m, C_LIBRARY, "Library (Music & Videos)\tCtrl+L", true, lib_on);
            add(m, C_MINI, "Mini player\tCtrl+M", true, mini_on);
            sep(m);
            add(m, C_SHOW_FOLDER, "Show in folder", cur_ok, false);
            add(m, C_PROPS, "Properties", cur_ok, false);
        }
        with(|p| p.menu_open = true);
        let flags = if more { TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN } else { TPM_RETURNCMD | TPM_RIGHTBUTTON };
        let x = if more { pt.x + 40 } else { pt.x };
        let id = TrackPopupMenu(m, flags, x, pt.y, Some(0), h, None).0 as u32;
        let _ = DestroyMenu(m);
        with(|p| {
            p.menu_open = false;
            p.hot = None;
            p.poke();
            p.redraw();
        });
        match (id, row) {
            (0, _) => {}
            (C_CLEAR_RECENT, _) => activate(h, Hit::ClearRecent),
            (x, _) if (C_RECENT..C_RECENT + 12).contains(&x) => activate(h, Hit::Recent((x - C_RECENT) as usize)),
            (C_ROW_PLAY, Some(i)) => activate(h, Hit::Row(i)),
            (C_ROW_NEXT, Some(i)) => {
                with(|p| p.play_next(i));
            }
            (C_ROW_REMOVE, Some(i)) => {
                with(|p| p.remove(i));
            }
            (C_ROW_FOLDER, Some(i)) => {
                if let Some(path) = with(|p| p.queue.get(i).cloned()).flatten() {
                    dialogs::show_in_folder(&path);
                }
            }
            (C_ROW_PROPS, Some(i)) => {
                if let Some(path) = with(|p| p.queue.get(i).cloned()).flatten() {
                    dialogs::properties(h, &path);
                }
            }
            (id, _) => command(h, id),
        }
    }
}

pub(super) fn lib_menu(h: HWND, pt: POINT, idx: usize) {
    const C_LIB_COPY: u32 = 9101;
    const C_LIB_PROPS: u32 = 9102;
    let Some(path) = with(|p| p.lib_items.get(idx).cloned()).flatten() else { return };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        add(m, C_LIB_PLAY, "Play now", true, false);
        add(m, C_LIB_NEXT, "Play next", true, false);
        add(m, C_LIB_ADD, "Add to queue", true, false);
        sep(m);
        add(m, C_LIB_FOLDER, "Open folder in File Explorer", true, false);
        add(m, C_LIB_COPY, "Copy path", true, false);
        add(m, C_LIB_PROPS, "Properties", true, false);
        with(|p| p.menu_open = true);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), h, None).0 as u32;
        let _ = DestroyMenu(m);
        with(|p| {
            p.menu_open = false;
            p.hot = None;
            p.poke();
            p.redraw();
        });
        match id {
            C_LIB_PLAY => open_paths(vec![path], false),
            C_LIB_NEXT => {
                with(|p| {
                    if p.queue.is_empty() {
                        p.set_queue(vec![path], 0, true);
                    } else {
                        let pos = (p.pos + 1).min(p.queue.len());
                        p.queue.insert(pos, path);
                        p.say("Playing next");
                    }
                });
            }
            C_LIB_ADD => open_paths(vec![path], true),
            C_LIB_FOLDER => dialogs::show_in_folder(&path),
            C_LIB_COPY => {
                if crate::photos::actions::copy_path(h, &path) {
                    with(|p| p.say("Path copied"));
                }
            }
            C_LIB_PROPS => dialogs::properties(h, &path),
            _ => {}
        }
    }
}
