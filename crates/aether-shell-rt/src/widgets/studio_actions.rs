//! Edit Desktop: what a click does, styles, packages, dragging.

use std::os::windows::process::CommandExt;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use aether_core::few::SortFew;
use aether_widget_sdk::NO_POS;
use crate::bar::{PILLS, WG_MODE, WG_PILL};
use crate::bar_fields::{At, FIELDS, Kind};
use crate::bar_plan::Part;
use crate::dock_style::{self};
use crate::prefs::ini_write;
use crate::prelude::*;
use crate::session::DIR;
use crate::theme::LIGHT;
use crate::win::{s, sf, sync_popup_menu_theme};
use super::bar_edit::{bar_drag_begin, bar_note, bar_save, bar_settle, bar_setup, bar_shown};
use super::bar_shelf::{SEC_BAR, bar_card_click, bar_cards, bar_reset};
use super::board::{wg_scale, wg_slot_to_pill, widgets_save};
use super::change::{wg_add, wg_copy, wg_remove};
use super::desktop_menu::{
    CMD_DESK_AUTOARRANGE, CMD_DESK_PRESET_MIN, CMD_DESK_PRESET_POWER, CMD_DESK_PRESET_PROD, CMD_DESK_SNAP,
    wg_handle_desktop_cmd,
};
use super::guides::wg_overlaps;
use super::history::{wg_remember, wg_undo, wg_use_board};
use super::moving::wg_set_edit_mode;
use super::place::monitor_work_area_for;
use super::refresh::invalidate_widget_by_id;
use super::shelf_layout::{gallery_cards, gallery_section};
use super::stage::{edit_cursor, stage_changed, stage_follow, stage_make_room, stage_retitle, stage_sync, stage_wnd};
use super::state::WG;
use super::studio_layout::{
    SIDE_LEAST, STUDIO_SWATCHES, StudioHit, studio_active_widget_ids, studio_ensure_selected, studio_focus,
    studio_in_rect, studio_layout_now, studio_repaint, studio_select_widget, studio_side_most,
};
use super::studio_props::{
    Focus, StyleCard, part_more, studio_kind, studio_put, studio_slide_at, studio_try_bar, studio_value,
};
use super::studio_shots::widget_first_style;

pub(super) fn studio_hit_at(x_px: i32, y_px: i32) -> Option<StudioHit> {
    let k = sf(1.0).max(0.5);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    let st = WG.studio.borrow();
    st.hits.iter().rev().find(|(r, _)| studio_in_rect(*r, x, y)).map(|(_, h)| h.clone())
}

pub(super) fn studio_point_in_panels(x_px: i32, y_px: i32) -> bool {
    let Some(mon) = WG.stage.borrow().as_ref().map(|s| s.mon) else { return false };
    let k = sf(1.0).max(0.5);
    let lay = studio_layout_now((mon.right - mon.left) as f32 / k, (mon.bottom - mon.top) as f32 / k);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    studio_in_rect(lay.top, x, y) || studio_in_rect(lay.left, x, y) || studio_in_rect(lay.right, x, y) || studio_in_rect(lay.footer, x, y)
}

pub(super) fn studio_scroll_at(x_px: i32, y_px: i32, delta_dip: f32) -> bool {
    let Some(mon) = WG.stage.borrow().as_ref().map(|s| s.mon) else { return false };
    let k = sf(1.0).max(0.5);
    let lay = studio_layout_now((mon.right - mon.left) as f32 / k, (mon.bottom - mon.top) as f32 / k);
    let (x, y) = (x_px as f32 / k, y_px as f32 / k);
    let mut st = WG.studio.borrow_mut();
    if studio_in_rect(lay.left, x, y) {
        let next = (st.left_scroll + delta_dip).clamp(0.0, st.left_max);
        if (next - st.left_scroll).abs() > 0.1 {
            st.left_scroll = next;
            drop(st);
            studio_repaint();
        }
        return true;
    }
    if studio_in_rect(lay.right, x, y) {
        let next = (st.right_scroll + delta_dip).clamp(0.0, st.right_max);
        if (next - st.right_scroll).abs() > 0.1 {
            st.right_scroll = next;
            drop(st);
            studio_repaint();
        }
        return true;
    }
    false
}

fn studio_align_selected(pos: u8) {
    let Some(id) = studio_ensure_selected() else { return };
    let Some(slot) = WG.ids.borrow().iter().position(|s| s.as_deref() == Some(id.as_str())) else { return };
    let pi = wg_slot_to_pill(slot);
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return };
    let work = monitor_work_area_for(p.x, p.y, p.w, p.ht);
    let m = s(20.0);
    wg_remember();
    {
        let mut b = WG.board.borrow_mut();
        let pl = b.ensure(&id, true);
        match pos {
            0 => { pl.x = work.left + m; pl.y = work.top + m; }
            1 => { pl.x = work.left + (work.right - work.left - p.w) / 2; pl.y = work.top + m; }
            2 => { pl.x = work.right - p.w - m; pl.y = work.top + m; }
            3 => { pl.x = work.left + m; pl.y = work.bottom - p.ht - m; }
            4 => { pl.x = work.left + (work.right - work.left - p.w) / 2; pl.y = work.bottom - p.ht - m; }
            5 => { pl.x = work.right - p.w - m; pl.y = work.bottom - p.ht - m; }
            _ => { pl.x = NO_POS; pl.y = NO_POS; }
        }
    }
    widgets_save();
    crate::hooks::relayout();
    invalidate_widget_by_id(&id);
    stage_changed();
    studio_repaint();
}

/// Writes files as a package that can be sent to somebody or put in the Store; returns where it is.
fn studio_pack(id: &str, name: &str, category: &str, about: &str, files: &[(&str, Vec<u8>)]) -> Result<std::path::PathBuf, String> {
    let home = std::path::PathBuf::from(DIR.borrow().as_str());
    let dir = home.join("exports");
    let from = dir.join("studio_stage_pack");
    let _ = std::fs::remove_dir_all(&from);
    std::fs::create_dir_all(&from).map_err(|e| e.to_string())?;
    let plain = |t: &str| t.replace(['"', '\\', '\n', '\r'], "");
    let author = plain(&std::env::var("USERNAME").unwrap_or_else(|_| "Community".into()));
    let manifest = format!(
        "[pack]\nid = \"{}\"\nname = \"{}\"\nversion = \"1.0.0\"\ncategory = \"{category}\"\nlicense = \"Apache-2.0\"\nmin_aetherrs = \"{}\"\ndescription = \"{}\"\ntags = [\"community\", \"setup\"]\n\n[author]\nname = \"{author}\"\ngithub = \"\"\n\n[components]\nsummary = [{}]\n",
        plain(id),
        plain(name),
        env!("CARGO_PKG_VERSION"),
        plain(about),
        files.iter().map(|f| format!("\"{}\"", f.0)).collect::<Vec<_>>().join(", "),
    );
    let done = (|| {
        std::fs::write(from.join("manifest.toml"), manifest).map_err(|e| e.to_string())?;
        for (file, bytes) in files {
            std::fs::write(from.join(file), bytes).map_err(|e| e.to_string())?;
        }
        let desk = std::env::var_os("USERPROFILE").map(|u| std::path::PathBuf::from(u).join("Desktop")).filter(|d| d.is_dir());
        let out = desk.unwrap_or(dir).join(format!("{id}.aetherpack"));
        // The same command that creators use. It checks the finished package too, and the shell doesn't have to carry
        // the code for packages.
        let made = std::process::Command::new(home.join("aether.exe"))
            .args(["pack", "export"])
            .args([&from, &out])
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()
            .map_err(|e| e.to_string())?;
        if !made.status.success() {
            return Err(String::from_utf8_lossy(&made.stderr).trim().trim_start_matches("aether pack export: ").to_string());
        }
        Ok(out)
    })();
    let _ = std::fs::remove_dir_all(&from);
    done
}

/// The widgets and the settings of this desktop as a package.
fn studio_export_aetherpack() {
    let data = std::path::PathBuf::from(DIR.borrow().as_str());
    let files: Vec<(&str, Vec<u8>)> = ["settings.ini", "widgets.ini"].into_iter().filter_map(|f| std::fs::read(data.join(f)).ok().map(|b| (f, b))).collect();
    studio_say_pack(studio_pack("MyAetherSetup", "My Desktop Setup", "community_setup", "Exported from Edit Desktop", &files));
}

fn studio_say_pack(done: Result<std::path::PathBuf, String>) {
    *WG.shelf.note.borrow_mut() = match done {
        Ok(p) => crate::lang::tr(&format!("Saved as {}", p.display())).into_owned(),
        Err(e) => crate::lang::tr(&format!("It could not be saved: {e}")).into_owned(),
    };
}

/// Built-in dock styles, those of the user, and those from the Store. Only read when the Studio opens or a style is
/// added; a file that is no dock style is passed over.
pub(super) fn studio_styles_load() -> Vec<StyleCard> {
    const MOST: usize = 80;
    let mut out: Vec<StyleCard> = dock_style::built_in().into_iter().map(|style| StyleCard { style, own: None }).collect();
    let store = std::path::PathBuf::from(DIR.borrow().as_str()).join("store");
    for (sub, mine) in [("dock", true), ("community", false)] {
        let mut dirs: Vec<_> = std::fs::read_dir(store.join(sub)).into_iter().flatten().flatten().map(|e| e.path()).collect();
        dirs.sort_few();
        for dir in dirs {
            let file = dir.join(dock_style::FILE);
            if out.len() >= MOST || !std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= dock_style::LARGEST as u64) {
                continue;
            }
            let id = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if let Some(style) = std::fs::read(&file).ok().and_then(|b| dock_style::parse(&id, &String::from_utf8_lossy(&b)).ok()) {
                out.push(StyleCard { style, own: mine.then_some(dir) });
            }
        }
    }
    out
}

fn studio_styles_again() {
    let list = studio_styles_load();
    if let Ok(mut st) = WG.studio.try_borrow_mut() {
        (st.styles, st.forget) = (list, None);
    }
}

fn studio_style_use(i: usize) {
    let Some(style) = WG.studio.borrow().styles.get(i).map(|c| c.style.clone()) else { return };
    let mut b = bar_setup();
    style.apply(&mut b);
    if b == bar_setup() {
        return;
    }
    wg_remember();
    if studio_try_bar(&b) {
        bar_save(&bar_setup());
        bar_note("Style applied. Undo brings yours back");
    }
}

/// Keeps the look of the taskbar under the name that was typed.
pub(super) fn studio_style_keep() {
    let Some(name) = WG.studio.borrow().naming.clone() else { return };
    if name.trim().is_empty() {
        return bar_note("Type a name first");
    }
    let mut style = dock_style::from_setup(&bar_setup(), &name);
    if style.values.is_empty() {
        WG.studio.borrow_mut().naming = None;
        return bar_note("The taskbar looks as usual, so there is nothing to save");
    }
    style.by = std::env::var("USERNAME").unwrap_or_default();
    let dir = std::path::PathBuf::from(DIR.borrow().as_str()).join("store").join("dock").join(style.folder());
    let done = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(dock_style::FILE), dock_style::write(&style)));
    if done.is_err() {
        return bar_note("The style could not be saved");
    }
    WG.studio.borrow_mut().naming = None;
    studio_styles_again();
    bar_note("Style saved");
}

/// Takes a style of the user away: the first click asks, the second one does it.
fn studio_style_forget(i: usize) {
    let (dir, sure) = {
        let mut st = WG.studio.borrow_mut();
        let Some(dir) = st.styles.get(i).and_then(|c| c.own.clone()) else { return };
        let sure = st.forget == Some(i);
        st.forget = Some(i);
        (dir, sure)
    };
    if !sure {
        return bar_note("Click the bin again to delete this style for good");
    }
    // Only the file we wrote; the folder goes with it when nothing else is in there.
    let gone = std::fs::remove_file(dir.join(dock_style::FILE)).is_ok();
    let _ = std::fs::remove_dir(&dir);
    studio_styles_again();
    bar_note(if gone { "Style deleted" } else { "The style could not be deleted" });
}

fn studio_style_share() {
    let b = bar_setup();
    let known = WG.studio.borrow().styles.iter().find(|c| c.style.worn(&b)).map(|c| c.style.clone());
    let style = known.unwrap_or_else(|| dock_style::from_setup(&b, "My dock"));
    let text = dock_style::write(&style).into_bytes();
    studio_say_pack(studio_pack(&style.folder(), &style.name, "dock_style", "A dock style", &[(dock_style::FILE, text)]));
}

/// One place to the left or right among what can be seen on the same taskbar.
fn studio_part_move(p: Part, by: i32) {
    let mut b = bar_setup();
    let Some(at) = b.order.iter().position(|o| *o == p) else { return };
    let second = b.order.iter().position(|o| *o == Part::Second).is_some_and(|s| s < at);
    let shown = bar_shown(None, second, None);
    let to = shown.iter().position(|o| o.1 == at).and_then(|n| n.checked_add_signed(by as isize)).and_then(|n| shown.get(n)).map(|o| o.1);
    let Some(to) = to else { return };
    b.order.remove(at);
    b.order.insert(to.min(b.order.len()), p);
    wg_remember();
    if studio_try_bar(&b) {
        bar_save(&bar_setup());
        bar_note("Moved");
    }
}

/// The options of a part as they were at first.
fn studio_part_reset(p: Part) {
    let mut b = bar_setup();
    for f in FIELDS.iter().filter(|f| f.at == At::Part(p) || part_more(p).contains(&f.key)) {
        f.set(&mut b, f.usual);
    }
    if b != bar_setup() {
        wg_remember();
        if studio_try_bar(&b) {
            bar_save(&bar_setup());
        }
    }
}

/// The mouse holds a slider or the edge of a panel. True = the move belonged to it.
pub(super) fn studio_held_move(x_px: i32) -> bool {
    let (slide, grip) = {
        let st = WG.studio.borrow();
        (st.slide, st.grip)
    };
    let x = x_px as f32 / sf(1.0).max(0.5);
    if let Some((key, left, right)) = slide {
        if let Some(v) = studio_slide_at(key, left, right, x).filter(|v| *v != studio_value(key)) {
            studio_put(key, v, false);
        }
        return true;
    }
    let (Some(left), Some(mon)) = (grip, WG.stage.borrow().as_ref().map(|s| s.mon)) else { return false };
    let w = (mon.right - mon.left) as f32 / sf(1.0).max(0.5);
    let wide = (if left { x - 6.0 } else { w - 6.0 - x }).clamp(SIDE_LEAST, studio_side_most(w));
    WG.studio.borrow_mut().side[!left as usize] = wide.round();
    stage_follow();
    true
}

/// The mouse let go of it: what was only shown is written now.
pub(super) fn studio_held_end() -> bool {
    let (slide, grip) = {
        let mut st = WG.studio.borrow_mut();
        (st.slide.take(), st.grip.take())
    };
    if let Some((key, ..)) = slide {
        if let Some(was) = WG.bar.held.take() {
            bar_settle(&was);
        }
        studio_put(key, studio_value(key), true);
    }
    if let Some(left) = grip {
        let wide = WG.studio.borrow().side[!left as usize] as i32;
        ini_write("shell", if left { "studioleft" } else { "studioright" }, &wide.to_string());
        studio_repaint();
    }
    slide.is_some() || grip.is_some()
}

/// A press on something that is held and not just clicked. True = it was.
pub(super) fn studio_held_begin(h: HWND, hit: &StudioHit, x_px: i32) -> bool {
    match hit {
        StudioHit::Slide(key) => {
            let track = WG.studio.borrow().hits.iter().rev().find(|(_, o)| o == hit).map(|(r, _)| *r);
            let Some(r) = track else { return true };
            wg_remember();
            WG.studio.borrow_mut().slide = Some((key, r.left, r.right));
            WG.bar.held.set(Some(bar_setup()));
            // SAFETY: our own window on this thread.
            unsafe { SetCapture(h) };
            studio_held_move(x_px);
        }
        StudioHit::Grip(left) => {
            WG.studio.borrow_mut().grip = Some(*left);
            // SAFETY: as above.
            unsafe { SetCapture(h) };
        }
        _ => return false,
    }
    studio_repaint();
    true
}

fn studio_layouts_menu(h: HWND) {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    let snap = WG.board.borrow().config.snap_to_grid;
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let cmd = unsafe {
        if WG.shelf.section.get() == SEC_BAR {
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 9001, w!("Put the taskbar back as it was at first"));
            let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        }
        for (name, cmd) in [("Minimal", CMD_DESK_PRESET_MIN), ("Productivity", CMD_DESK_PRESET_PROD), ("Power user", CMD_DESK_PRESET_POWER)] {
            let w = to_wide_z(name);
            let _ = crate::lang::AppendMenuW(m, MF_STRING, cmd as usize, pcw(&w));
        }
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, CMD_DESK_AUTOARRANGE as usize, w!("Auto-arrange"));
        let _ = crate::lang::AppendMenuW(m, if snap { MF_STRING | MF_CHECKED } else { MF_STRING }, CMD_DESK_SNAP as usize, w!("Snap to grid"));
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 9002, w!("Export setup as .aetherpack"));
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_TOPALIGN | TPM_RIGHTALIGN, pt.x, pt.y + 8, None, h, None).0;
        let _ = DestroyMenu(m);
        c
    };
    if cmd == 9001 {
        bar_reset();
        studio_repaint();
        return;
    }
    if cmd == 9002 {
        studio_export_aetherpack();
        studio_repaint();
        return;
    }
    if cmd != 0 {
        wg_remember();
        let _ = wg_handle_desktop_cmd(cmd);
        *WG.shelf.note.borrow_mut() = if cmd == CMD_DESK_SNAP { String::new() } else { "Layout changed. Undo brings yours back".into() };
        let _ = studio_ensure_selected();
        stage_changed();
        studio_repaint();
    }
}

pub(super) fn studio_click(h: HWND, hit: StudioHit) {
    match hit {
        StudioHit::ModeWidgets => {
            let mut st = WG.studio.borrow_mut();
            let opened = !st.left_open;
            st.left_open = true;
            st.left_scroll = 0.0;
            st.right_scroll = 0.0;
            drop(st);
            if WG.shelf.section.get() == SEC_BAR {
                WG.shelf.section.set(0);
                WG.shelf.find.borrow_mut().clear();
                let _ = studio_ensure_selected();
                stage_retitle();
            }
            if opened {
                stage_make_room(0);
            }
            studio_repaint();
        }
        StudioHit::ModeTaskbar => {
            let mut st = WG.studio.borrow_mut();
            let opened = !st.left_open;
            st.left_open = true;
            st.left_scroll = 0.0;
            st.right_scroll = 0.0;
            drop(st);
            if WG.shelf.section.get() != SEC_BAR {
                WG.shelf.section.set(SEC_BAR);
                WG.shelf.find.borrow_mut().clear();
                stage_retitle();
            }
            if opened {
                stage_make_room(0);
            }
            studio_repaint();
        }
        StudioHit::Undo => {
            wg_undo(false);
            let _ = studio_ensure_selected();
            stage_changed();
            studio_repaint();
        }
        StudioHit::Redo => {
            wg_undo(true);
            let _ = studio_ensure_selected();
            stage_changed();
            studio_repaint();
        }
        StudioHit::Layouts => studio_layouts_menu(h),
        StudioHit::Cancel => {
            // Taken out first: the board that comes back changes the widgets and the taskbar.
            let before = WG.history.borrow().cancel();
            if let Some(b) = before {
                wg_use_board(b);
            }
            wg_set_edit_mode(false);
        }
        StudioHit::Done => wg_set_edit_mode(false),
        StudioHit::Search => {
            let _ = unsafe { SetForegroundWindow(h) };
        }
        StudioHit::Cat(sec) => {
            WG.shelf.section.set(sec);
            WG.studio.borrow_mut().left_scroll = 0.0;
            studio_repaint();
        }
        StudioHit::LeftCard(idx) => {
            let card = gallery_section(gallery_cards(), WG.shelf.section.get(), &WG.shelf.find.borrow()).into_iter().nth(idx);
            if let Some(c) = card {
                wg_remember();
                match wg_add(&c.id, None) {
                    Err(e) => *WG.shelf.note.borrow_mut() = e.to_string(),
                    Ok(id) => {
                        studio_select_widget(&id);
                        *WG.shelf.note.borrow_mut() = if wg_overlaps(&id) {
                            format!("{} added on top: drag to place", c.title)
                        } else {
                            format!("{} added", c.title)
                        };
                    }
                }
                stage_sync();
                let _ = unsafe { SetForegroundWindow(h) };
                studio_repaint();
            }
        }
        StudioHit::BarPart(idx) => {
            if let Some(&p) = bar_cards().get(idx) {
                // What is there already is not taken off by a click that wants to change it.
                if p.spacer() || bar_setup().on & p.bit() == 0 {
                    bar_card_click(p);
                    stage_changed();
                }
                studio_focus(Focus::Part(p));
            }
        }
        StudioHit::SelPrev | StudioHit::SelNext => {
            let active = studio_active_widget_ids();
            if active.len() > 1 {
                let cur = WG.studio.borrow().selected.clone();
                let idx = cur.as_ref().and_then(|c| active.iter().position(|a| a == c)).unwrap_or(0) as isize;
                let next = if matches!(hit, StudioHit::SelNext) {
                    (idx + 1).rem_euclid(active.len() as isize) as usize
                } else {
                    (idx - 1).rem_euclid(active.len() as isize) as usize
                };
                studio_select_widget(&active[next]);
            }
        }
        StudioHit::Set(key, v) => {
            wg_remember();
            studio_put(key, v, true);
        }
        StudioHit::Step(key, by) => {
            let Some(Kind::Range { min, max, step, .. }) = studio_kind(key) else { return };
            wg_remember();
            studio_put(key, (studio_value(key) + by * step.max(1)).clamp(min, max), true);
        }
        StudioHit::Pick(key) => {
            let now = u32::try_from(studio_value(key)).unwrap_or(STUDIO_SWATCHES[0]);
            if let Some(rgb) = aether_core::dialogs::pick_color(h, now, None) {
                wg_remember();
                studio_put(key, (rgb & 0xFF_FFFF) as i32, true);
            }
        }
        StudioHit::Slide(_) | StudioHit::Grip(_) => {} // held, not clicked
        StudioHit::Focus(f) => studio_focus(f),
        StudioHit::Tab(t) => {
            {
                let mut st = WG.studio.borrow_mut();
                (st.tab, st.right_scroll, st.naming, st.forget) = (t, 0.0, None, None);
            }
            studio_repaint();
        }
        StudioHit::PartToggle(p) => {
            bar_card_click(p);
            if p.spacer() || bar_setup().on & p.bit() != 0 {
                studio_focus(Focus::Part(p));
            }
            stage_changed();
            studio_repaint();
        }
        StudioHit::PartMove(p, by) => {
            studio_part_move(p, by);
            stage_changed();
            studio_repaint();
        }
        StudioHit::PartReset(p) => {
            studio_part_reset(p);
            stage_changed();
            studio_repaint();
        }
        StudioHit::Style(i) => {
            WG.studio.borrow_mut().forget = None;
            studio_style_use(i);
            stage_changed();
            studio_repaint();
        }
        StudioHit::StyleForget(i) => studio_style_forget(i),
        StudioHit::StyleNaming(on) => {
            WG.studio.borrow_mut().naming = on.then(String::new);
            let _ = unsafe { SetForegroundWindow(h) };
            studio_repaint();
        }
        StudioHit::StyleKeep => studio_style_keep(),
        StudioHit::StyleShare => {
            studio_style_share();
            studio_repaint();
        }
        StudioHit::StyleStore => {
            let exe = crate::log::exe_dir().join("aetherstore.exe");
            wg_set_edit_mode(false);
            let _ = std::process::Command::new(exe).arg("--tab=dock").spawn();
        }
        StudioHit::ToggleLeftDrawer => {
            {
                let mut st = WG.studio.borrow_mut();
                st.left_open = !st.left_open;
            }
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::ToggleRightDrawer => {
            {
                let mut st = WG.studio.borrow_mut();
                st.right_open = !st.right_open;
            }
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::TogglePresetsPopover => {
            {
                let mut st = WG.studio.borrow_mut();
                st.presets_open = !st.presets_open;
            }
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::ToggleBottomDock => {
            let mut st = WG.studio.borrow_mut();
            st.bottom_collapsed = !st.bottom_collapsed;
            if st.bottom_collapsed { st.presets_open = false; }
            drop(st);
            stage_make_room(0);
            studio_repaint();
        }
        StudioHit::OpenWallpaper => {
            wg_set_edit_mode(false);
            crate::hooks::open_aether_settings(Some("--page=background"));
        }
        StudioHit::PropAlign(pos) => studio_align_selected(pos),
        StudioHit::PropDuplicate => {
            if let Some(id) = studio_ensure_selected() {
                wg_copy(&id);
                let _ = studio_ensure_selected();
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::PropReset => {
            let Some(id) = studio_ensure_selected() else { return };
            wg_remember();
            {
                let mut b = WG.board.borrow_mut();
                let pl = b.ensure(&id, true);
                (pl.scale, pl.size, pl.style) = (1.0, 0, widget_first_style(&id));
            }
            widgets_save();
            crate::hooks::relayout();
            invalidate_widget_by_id(&id);
            stage_changed();
            studio_repaint();
        }
        StudioHit::PropRemove => {
            if let Some(id) = studio_ensure_selected() {
                wg_remove(&id);
                let _ = studio_ensure_selected();
                stage_changed();
                studio_repaint();
            }
        }
        StudioHit::BarReset => {
            bar_reset();
            stage_changed();
            studio_repaint();
        }
        StudioHit::QuickPreset(cmd) => {
            wg_remember();
            let _ = wg_handle_desktop_cmd(cmd);
            *WG.shelf.note.borrow_mut() = "Preset applied. Undo brings yours back".into();
            let _ = studio_ensure_selected();
            stage_changed();
            studio_repaint();
        }
        StudioHit::ToggleSnapGrid => {
            let _ = wg_handle_desktop_cmd(CMD_DESK_SNAP as i32);
            stage_changed();
            studio_repaint();
        }
        StudioHit::OpenGlobalTheme => {
            wg_set_edit_mode(false);
            crate::hooks::open_aether_settings(Some("--page=themes"));
        }
        StudioHit::OpenNotchEdit => {
            wg_set_edit_mode(false);
            crate::hooks::notch_enter_edit();
        }
        StudioHit::OpenStore => {
            wg_set_edit_mode(false);
            let exe = crate::log::exe_dir().join("aetherstore.exe");
            let arg = if WG.shelf.section.get() == SEC_BAR { "--tab=themes" } else { "--tab=widgets" };
            let _ = std::process::Command::new(exe).arg(arg).spawn();
        }
    }
}

/// A card of the library is dragged onto the desktop.
pub(super) fn studio_drag_begin(card_idx: usize) {
    if WG.shelf.section.get() == SEC_BAR {
        if let Some(&p) = bar_cards().get(card_idx) {
            bar_drag_begin(p, None);
        }
        return;
    }
    let Some(c) = gallery_section(gallery_cards(), WG.shelf.section.get(), &WG.shelf.find.borrow()).into_iter().nth(card_idx) else { return };
    let at = edit_cursor();
    wg_remember();
    let id = match wg_add(&c.id, Some(at)) {
        Ok(id) => id,
        Err(e) => {
            *WG.shelf.note.borrow_mut() = e.into();
            studio_repaint();
            return;
        }
    };
    studio_select_widget(&id);
    let Some(slot) = WG.ids.borrow().iter().position(|s| s.as_deref() == Some(id.as_str())) else { return };
    let pi = wg_slot_to_pill(slot);
    let Some(p) = PILLS.borrow().get(pi as usize).copied() else { return };
    WG_PILL.set(pi);
    WG_MODE.set(2);
    WG.moving.down.set(at);
    WG.moving.rect.set(RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht });
    WG.moving.scale.set(wg_scale(pi));
    WG.shelf.drag.set(pi);
    stage_sync();
    let st_h = stage_wnd();
    if !st_h.0.is_null() {
        let _ = unsafe { SetForegroundWindow(st_h) };
    }
    studio_repaint();
}
