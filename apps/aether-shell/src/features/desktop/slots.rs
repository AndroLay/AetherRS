//! Where each icon was put: a small file with one line per icon (`lower_path -> (col, row)`).

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use super::state::{DeskIcon, DeskState};

pub(super) fn slots_file_path() -> PathBuf {
    crate::log::exe_dir().join("desktop_icons.ini")
}

/// Pure helper: parse `key=col,row` lines into a grid-slot map.
pub fn parse_icon_slots(raw: &str) -> BTreeMap<String, (i32, i32)> {
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((k, v)) = line.rsplit_once('=') else {
            continue;
        };
        let Some((cs, rs)) = v.split_once(',') else {
            continue;
        };
        if let (Ok(c), Ok(r)) = (cs.trim().parse::<i32>(), rs.trim().parse::<i32>()) {
            let key = k.trim().to_ascii_lowercase();
            if !key.is_empty() && c >= 0 && r >= 0 {
                map.insert(key, (c, r));
            }
        }
    }
    map
}

/// Pure helper: serialize grid slots deterministically (`key=col,row`).
pub fn serialize_icon_slots(slots: &BTreeMap<String, (i32, i32)>) -> String {
    let mut out = String::from("# AetherRS desktop icon grid positions (key=col,row)\r\n");
    for (k, (c, r)) in slots {
        out.push_str(&format!("{k}={c},{r}\r\n"));
    }
    out
}

/// Pure helper: snap `desired` `(col, row)` to the nearest unoccupied cell in the desktop grid.
pub fn find_free_slot(desired: (i32, i32), max_cols: i32, max_rows: i32, occupied: &HashSet<(i32, i32)>) -> (i32, i32) {
    let rows = max_rows.max(1);
    let cols = max_cols.max(1);
    // A place beyond the last column was saved on a larger screen.
    let dc = desired.0.clamp(0, cols - 1);
    let dr = desired.1.clamp(0, rows - 1);
    if !occupied.contains(&(dc, dr)) {
        return (dc, dr);
    }
    let max_rad = cols.max(rows) + 4;
    for rad in 1..=max_rad {
        let mut best: Option<(i32, (i32, i32))> = None;
        for c in (dc - rad).max(0)..=(dc + rad) {
            for r in (dr - rad).max(0)..=(dr + rad).min(rows - 1) {
                if (c - dc).abs().max((r - dr).abs()) != rad {
                    continue;
                }
                if occupied.contains(&(c, r)) {
                    continue;
                }
                let dist = (c - dc).abs() + (r - dr).abs();
                if best.map_or(true, |(bd, _)| dist < bd) {
                    best = Some((dist, (c, r)));
                }
            }
        }
        if let Some((_, pos)) = best {
            return pos;
        }
    }
    for c in 0..(cols + 64) {
        for r in 0..rows {
            if !occupied.contains(&(c, r)) {
                return (c, r);
            }
        }
    }
    (dc, dr)
}

pub(super) fn load_slots_if_needed(st: &mut DeskState) {
    if st.slots_loaded {
        return;
    }
    st.slots_loaded = true;
    if let Ok(raw) = std::fs::read_to_string(slots_file_path()) {
        st.slots = parse_icon_slots(&raw);
    }
}

pub(super) fn save_slots(slots: &BTreeMap<String, (i32, i32)>) {
    aether_core::save::keep(slots_file_path(), serialize_icon_slots(slots));
}

pub(super) fn icon_key(ic: &DeskIcon) -> String {
    if !ic.path.is_empty() {
        ic.path.to_ascii_lowercase()
    } else {
        ic.label.to_ascii_lowercase()
    }
}
