//! Which widgets there are and their settings (`widgets.ini`). A widget on the screen has a slot; its window is a pill.

use aether_schema::widget_catalog::BUILTIN_WIDGETS;
use aether_widget_sdk::{WidgetBoard, WidgetStyle};
use crate::bar::{MAXPILLS, MAX_WIDGET_SLOTS, P_CAL, P_SYS, P_WG_EXT, WG_SCALE};
use crate::session::DIR;
use super::feeds::{Feed, feed_refresh};
use super::history::wg_kind;
use super::place::wg_visible;
use super::refresh::invalidate_widget_by_id;
use super::state::WG;

/// Widget slot index (`0..MAX_WIDGET_SLOTS`) for pill `pi`, or `-1` if not a desktop widget.
#[inline]
pub(super) fn wg_idx(pi: i32) -> i32 {
    wg_slot_idx(pi)
}

/// Scale factor for widget pill `pi` (`1.0` for non-widgets).
#[inline]
pub(super) fn wg_scale(pi: i32) -> f32 {
    let k = wg_slot_idx(pi);
    if k < 0 {
        1.0
    } else {
        WG_SCALE.get().get(k as usize).copied().unwrap_or(1.0)
    }
}

pub(super) const PREVIEW_SLOT: usize = MAX_WIDGET_SLOTS;

pub(super) fn ensure_slot_vecs() {
    let mut ids = WG.ids.borrow_mut();
    if ids.len() < MAX_WIDGET_SLOTS {
        ids.resize(MAX_WIDGET_SLOTS, None);
    }
    let mut hits = WG.hits.borrow_mut();
    // One more than the slots: the gallery draws its previews into `PREVIEW_SLOT`.
    if hits.len() <= PREVIEW_SLOT {
        hits.resize_with(PREVIEW_SLOT + 1, Vec::new);
    }
    let mut bg = WG.background_acts.borrow_mut();
    if bg.len() <= PREVIEW_SLOT {
        bg.resize(PREVIEW_SLOT + 1, None);
    }
}

/// Convert a pill index `pi` into widget slot index `0..MAX_WIDGET_SLOTS`, or `-1` if not a widget pill.
pub fn wg_slot_idx(pi: i32) -> i32 {
    if pi == P_SYS {
        0
    } else if pi == P_CAL {
        1
    } else if pi >= P_WG_EXT && pi < MAXPILLS {
        2 + (pi - P_WG_EXT)
    } else {
        -1
    }
}

/// Convert widget slot index `0..MAX_WIDGET_SLOTS` back into pill index `pi`.
pub(super) fn wg_slot_to_pill(slot: usize) -> i32 {
    match slot {
        0 => P_SYS,
        1 => P_CAL,
        k => P_WG_EXT + (k as i32 - 2),
    }
}

/// Return the widget ID bound to pill `pi`, if any.
pub(super) fn wg_id_for_pill(pi: i32) -> Option<String> {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return None;
    }
    ensure_slot_vecs();
    WG.ids.borrow().get(k as usize).cloned().flatten()
}

/// Return the per-widget visual customization style for pill `pi`.
pub fn wg_style(pi: i32) -> WidgetStyle {
    let Some(id) = wg_id_for_pill(pi) else {
        return WidgetStyle::default();
    };
    WG.board
        .borrow()
        .get(&id)
        .map(|p| p.style)
        .unwrap_or_default()
}

pub(super) fn widgets_ini_path() -> String {
    let dir = DIR.borrow().clone();
    format!("{dir}\\widgets.ini")
}

fn sync_scales_from_board() {
    ensure_slot_vecs();
    let mut sc = [1.0f32; MAX_WIDGET_SLOTS];
    let ids = WG.ids.borrow();
    let board = WG.board.borrow();
    for slot in 0..MAX_WIDGET_SLOTS {
        if let Some(id) = ids[slot].as_deref() {
            if let Some(p) = board.get(id) {
                sc[slot] = WidgetBoard::clamp_scale(p.scale);
            }
        }
    }
    WG_SCALE.set(sc);
}

pub(super) fn assign_slots() {
    ensure_slot_vecs();
    let wanted: Vec<String> = {
        let board = WG.board.borrow();
        let on = |id: &str, def: bool| board.get(id).map_or(def, |p| p.enabled);
        BUILTIN_WIDGETS
            .iter()
            .filter(|d| d.id != "system" && d.id != "calendar" && on(d.id, d.default_enabled))
            .map(|d| d.id.to_string())
            .chain(board.items.iter().filter(|p| p.enabled && wg_kind(&p.id) != p.id).map(|p| p.id.clone())) // copies
            .chain(WG.external.borrow().iter().filter(|e| on(&e.id, true)).map(|e| e.id.clone()))
            .collect()
    };
    {
        let mut ids = WG.ids.borrow_mut();
        ids[0] = Some("system".to_string());
        ids[1] = Some("calendar".to_string());
        // A widget keeps its window: adding or removing one leaves the others alone.
        for s in ids.iter_mut().skip(2) {
            if s.as_ref().is_some_and(|id| !wanted.contains(id)) {
                *s = None;
            }
        }
        for id in &wanted {
            if ids.iter().any(|s| s.as_ref() == Some(id)) {
                continue;
            }
            match ids.iter_mut().skip(2).find(|s| s.is_none()) {
                Some(free) => *free = Some(id.clone()),
                None => break, // every slot is in use; `wg_add` says so before it gets here
            }
        }
    }
    sync_scales_from_board();
}

/// Load `widgets.ini` (migrating legacy `[sistem]`/`[kalender]` entries seamlessly) and sync board config.
pub fn widgets_load() {
    let path = widgets_ini_path();
    let mut board = match std::fs::read_to_string(&path) {
        Ok(text) => WidgetBoard::parse_ini(&text),
        Err(_) => WidgetBoard::new(),
    };
    for def in BUILTIN_WIDGETS {
        board.ensure(def.id, def.default_enabled);
    }
    // Honor [widgets] overrides in settings.ini if present (allows AetherRS Settings toggles to take effect live).
    let settings_path = format!("{}\\settings.ini", DIR.borrow());
    if let Ok(s_text) = std::fs::read_to_string(&settings_path) {
        let mut in_wg = false;
        for raw in s_text.lines() {
            let line = raw.trim();
            if line.starts_with('[') && line.ends_with(']') {
                in_wg = line[1..line.len() - 1].eq_ignore_ascii_case("widgets");
                continue;
            }
            if !in_wg {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "snap" => board.config.snap_to_grid = val != "0",
                    "grid" => {
                        if let Ok(g) = val.parse::<i32>() {
                            board.config.grid_size = g.clamp(8, 64);
                        }
                    }
                    "locked" => board.config.locked = val == "1",
                    _ => {}
                }
            }
        }
    }
    *WG.board.borrow_mut() = board;
    assign_slots();
}

/// Persist the current widget board layout and visual customization to `widgets.ini`.
pub(super) fn widgets_save() {
    let text = WG.board.borrow().format_ini();
    let _ = write_atomic(&widgets_ini_path(), &text);
}

/// Write to a temp file, flush it to disk, then replace the target. A crash mid-write keeps the old layout.
pub(super) fn write_atomic(path: &str, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = format!("{path}.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    // std::fs::rename replaces an existing file on Windows (MoveFileExW with MOVEFILE_REPLACE_EXISTING).
    let res = std::fs::rename(&tmp, path);
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Reload widget configuration when `AetherRS.SettingsChanged` fires.
pub fn widgets_on_settings_reload() {
    widgets_load();
    crate::hooks::relayout();
    // The weather city or the photo folder may be another one now.
    for f in [Feed::Weather, Feed::Photo, Feed::News, Feed::Stocks, Feed::Sports] {
        if wg_visible(f.widget()) {
            feed_refresh(f);
        }
    }
    for id in ["weather", "worldclock", "news", "stocks", "sports"] {
        invalidate_widget_by_id(id);
    }
}
