//! Notch / Island Visual Editor state: non-destructive edit/preview snapshots and page management
//! (enable/disable, add/restore, remove, rename, reorder) backed by `[shell]` in `settings.ini`.

use std::collections::HashMap;
use std::sync::Mutex;

use super::Store;

/// All `[shell]` keys managed by the Notch Visual Editor.
pub const NOTCH_KEYS: &[&str] = &[
    "notch",
    "notchshape",
    "notchsize",
    "notchwidth",
    "notchheight",
    "notchalign",
    "notchtop",
    "notchcorners",
    "notchpad",
    "notchgap",
    "notchstyle",
    "notchcolor",
    "notchaccent",
    "notchopacity",
    "notchborder",
    "notchshadow",
    "notchanim",
    "notchfont",
    "notchicons",
    "notchpages",
    "notchpage_names",
    "notchmain",
    "notchcards",
    "notchcustom_cards",
    "npage_home",
    "npage_downloads",
    "npage_shelf",
    "npage_timer",
    "npage_notes",
    "npage_notifications",
    "npage_calendar",
    "npage_custom",
    "ncard_clock",
    "ncard_media",
    "ncard_timer",
    "ncard_system",
    "notchnote",
];

pub const PAGE_IDS: &[(&str, &str)] = &[
    ("home", "Main page"),
    ("downloads", "Downloads"),
    ("shelf", "Shelf"),
    ("timer", "Timer"),
    ("notes", "Notes"),
    ("notifications", "Notifications"),
    ("calendar", "Calendar"),
    ("custom", "Custom"),
];

static SNAPSHOT: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// True while Notch Edit Mode has an active revertible snapshot.
pub fn is_editing() -> bool {
    SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// Capture the active Notch configuration before entering Notch Edit Mode so Preview/Edit never
/// permanently overwrites the user's active configuration unless they click Apply.
pub fn begin_edit(store: &Store) {
    let mut g = SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_some() {
        return;
    }
    let mut map = HashMap::with_capacity(NOTCH_KEYS.len());
    for &k in NOTCH_KEYS {
        map.insert(k.to_string(), store.get("shell", k));
    }
    *g = Some(map);
}

/// Commit changes made in Notch Edit Mode and drop the revert snapshot.
pub fn apply_edit() {
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Reset all Notch style, geometry, widget, and page settings to clean built-in defaults.
pub fn reset_defaults(store: &Store) {
    for &k in NOTCH_KEYS {
        if k == "notch" {
            continue;
        }
        let _ = store.set("shell", k, None);
    }
}

/// Discard all edits made in Notch Edit Mode and restore the exact previous configuration.
pub fn discard_edit(store: &Store) -> bool {
    let saved = SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(map) = saved else {
        return false;
    };
    for (k, v) in map {
        let _ = store.set("shell", &k, v.as_deref());
    }
    true
}

/// Parse `[shell] notchpage_names` ("home=Hub|notes=Scratchpad") into a lookup map.
pub fn parse_page_names(raw: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for part in raw.split('|') {
        if let Some((k, v)) = part.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if !k.is_empty() && !v.is_empty() {
                out.insert(k.to_string(), v.to_string());
            }
        }
    }
    out
}

pub fn format_page_names(map: &HashMap<String, String>) -> String {
    let mut pairs: Vec<(&String, &String)> = map.iter().collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={}", v.replace(['|', '='], " ")))
        .collect::<Vec<_>>()
        .join("|")
}

/// Read the current ordered list of all known page IDs.
pub fn page_order(store: &Store) -> Vec<String> {
    let raw = store.get("shell", "notchpages").unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    for p in raw.split(',').map(str::trim) {
        if PAGE_IDS.iter().any(|(id, _)| *id == p) && !order.iter().any(|x| x == p) {
            order.push(p.to_string());
        }
    }
    for &(id, _) in PAGE_IDS {
        if !order.iter().any(|x| x == id) {
            order.push(id.to_string());
        }
    }
    order
}

/// Move `page_id` earlier (`delta < 0`) or later (`delta > 0`) in the notch page tab bar.
pub fn move_page(store: &Store, page_id: &str, delta: i32) -> Option<String> {
    let mut order = page_order(store);
    let pos = order.iter().position(|x| x == page_id)?;
    let next = (pos as i32 + delta).clamp(0, (order.len() as i32) - 1) as usize;
    if next == pos {
        return None;
    }
    let item = order.remove(pos);
    order.insert(next, item);
    let joined = order.join(",");
    if store.set("shell", "notchpages", Some(&joined)) {
        Some(joined)
    } else {
        None
    }
}

/// Rename a notch page tab label (empty name restores the default label).
pub fn rename_page(store: &Store, page_id: &str, new_label: &str) -> bool {
    let mut names = parse_page_names(&store.get("shell", "notchpage_names").unwrap_or_default());
    let clean = new_label.trim().replace(['|', '='], " ");
    if clean.is_empty() {
        names.remove(page_id);
    } else {
        names.insert(page_id.to_string(), clean);
    }
    let serialized = format_page_names(&names);
    store.set("shell", "notchpage_names", if serialized.is_empty() { None } else { Some(&serialized) })
}

/// Summary of current page order and custom labels for display in the Editor.
pub fn pages_summary(store: &Store) -> String {
    let order = page_order(store);
    let names = parse_page_names(&store.get("shell", "notchpage_names").unwrap_or_default());
    let active: Vec<String> = order
        .iter()
        .filter(|id| store.get("shell", &format!("npage_{id}")).map_or(true, |v| v.trim() != "0"))
        .map(|id| {
            names
                .get(id)
                .cloned()
                .unwrap_or_else(|| PAGE_IDS.iter().find(|(k, _)| k == id).map_or(id.as_str(), |(_, l)| *l).to_string())
        })
        .collect();
    if active.is_empty() {
        "No pages enabled".into()
    } else {
        active.join(" \u{2192} ")
    }
}

/// Open/toggle the live Notch preview on the running AetherRS shell without stealing Settings focus permanently.
pub fn trigger_live_preview() -> bool {
    post_shell_notch_cmd(0x4E50) // 'NP' = Notch Preview
}

/// Open the running Notch directly in inline Edit Mode (no desktop zoom-out).
pub fn trigger_live_edit() -> bool {
    post_shell_notch_cmd(0x4E45) // 'NE' = Notch Edit
}

fn post_shell_notch_cmd(code: usize) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW};
    // SAFETY: broadcasts a registered message to the shell window if present.
    unsafe {
        let Ok(h) = FindWindowW(w!("AetherRSShellMsg"), w!("AetherRS")) else {
            return false;
        };
        if h.0.is_null() {
            return false;
        }
        let msg = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
        if msg != 0 {
            let _ = PostMessageW(Some(h), msg, WPARAM(code), LPARAM(0));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_names_roundtrip_sanitizes_delimiters() {
        let mut m = HashMap::new();
        m.insert("home".into(), "Hub|Main=1".into());
        m.insert("notes".into(), "Scratch".into());
        let s = format_page_names(&m);
        let back = parse_page_names(&s);
        assert_eq!(back.get("home").map(String::as_str), Some("Hub Main 1"));
        assert_eq!(back.get("notes").map(String::as_str), Some("Scratch"));
    }
}
