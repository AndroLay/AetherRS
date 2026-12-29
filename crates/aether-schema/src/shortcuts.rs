//! Centralized shortcut normalization, conflict detection, and `shortcuts.ini` codec.
//!
//! `shortcuts.ini` is the single source of truth for user custom shortcuts (under `[keys]`),
//! while callers maintain backward-compatible read fallback to `settings.ini` `[keys]` for
//! seamless upgrades from 0.7.x.

use std::collections::BTreeMap;

/// Canonical filename for per-user custom shortcuts inside the AetherRS data directory.
pub const SHORTCUTS_FILE: &str = "shortcuts.ini";

/// Normalize a shortcut chord into canonical modifier order: `Win+Ctrl+Alt+Shift+<Key>`.
/// Returns an empty string for empty/whitespace-only input.
pub fn normalize_chord(raw: &str) -> String {
    let mut win = false;
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key: Option<String> = None;
    for part in raw.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "win" | "super" | "meta" => win = true,
            "ctrl" | "control" => ctrl = true,
            "alt" | "menu" => alt = true,
            "shift" => shift = true,
            other => {
                let norm = if other.len() == 1 && other.as_bytes()[0].is_ascii_alphanumeric() {
                    other.to_ascii_uppercase()
                } else if let Some(n) = other.strip_prefix('f').and_then(|s| s.parse::<u32>().ok()) {
                    if (1..=24).contains(&n) {
                        format!("F{n}")
                    } else {
                        part.to_string()
                    }
                } else {
                    match other {
                        "space" => "Space".into(),
                        "tab" => "Tab".into(),
                        "enter" | "return" => "Enter".into(),
                        "backspace" => "Backspace".into(),
                        "insert" | "ins" => "Insert".into(),
                        "delete" | "del" => "Delete".into(),
                        "home" => "Home".into(),
                        "end" => "End".into(),
                        "pageup" | "pgup" => "PageUp".into(),
                        "pagedown" | "pgdn" => "PageDown".into(),
                        "left" => "Left".into(),
                        "up" => "Up".into(),
                        "right" => "Right".into(),
                        "down" => "Down".into(),
                        "pause" => "Pause".into(),
                        "prtscn" | "printscreen" => "PrtScn".into(),
                        "plus" => "Plus".into(),
                        "comma" => "Comma".into(),
                        "minus" => "Minus".into(),
                        "period" | "." => "Period".into(),
                        _ => part.to_string(),
                    }
                };
                key = Some(norm);
            }
        }
    }
    let Some(k) = key else {
        return if win && !ctrl && !alt && !shift {
            "Win".into()
        } else {
            String::new()
        };
    };
    let mut out = String::new();
    if win {
        out.push_str("Win+");
    }
    if ctrl {
        out.push_str("Ctrl+");
    }
    if alt {
        out.push_str("Alt+");
    }
    if shift {
        out.push_str("Shift+");
    }
    out.push_str(&k);
    out
}

/// Detected shortcut conflict between a custom binding and another custom or built-in shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutConflict {
    pub action_id: String,
    pub chord: String,
    pub reason: String,
}

/// Detect duplicate custom bindings and collisions against built-in AetherRS / Windows shortcuts.
/// `custom`: slice of `(action_id, chord)`.
/// `builtins`: slice of `(chord, description)`.
pub fn detect_conflicts(
    custom: &[(String, String)],
    builtins: &[(&str, &str)],
) -> Vec<ShortcutConflict> {
    let mut out = Vec::new();
    let norm_builtins: Vec<(String, &str)> = builtins
        .iter()
        .map(|&(k, title)| (normalize_chord(k), title))
        .filter(|(k, _)| !k.is_empty())
        .collect();

    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (id, raw_chord) in custom {
        let norm = normalize_chord(raw_chord);
        if norm.is_empty() {
            continue;
        }
        if let Some((_, title)) = norm_builtins.iter().find(|(bk, _)| bk.eq_ignore_ascii_case(&norm)) {
            out.push(ShortcutConflict {
                action_id: id.clone(),
                chord: norm.clone(),
                reason: format!("Conflicts with built-in: {title}"),
            });
            continue;
        }
        let key_low = norm.to_ascii_lowercase();
        if let Some(prev_id) = seen.get(&key_low) {
            if prev_id != id {
                out.push(ShortcutConflict {
                    action_id: id.clone(),
                    chord: norm,
                    reason: format!("Duplicate shortcut (also bound to '{prev_id}')"),
                });
            }
        } else {
            seen.insert(key_low, id.clone());
        }
    }
    out
}

/// Parse `[keys]` section entries from `shortcuts.ini`.
pub fn parse_shortcuts_ini(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut in_keys = true;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let sec = line[1..line.len() - 1].trim();
            in_keys = sec.eq_ignore_ascii_case("keys");
            continue;
        }
        if !in_keys {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    map
}

/// Serialize `[keys]` entries to deterministic `shortcuts.ini` format.
pub fn format_shortcuts_ini(entries: &BTreeMap<String, String>) -> String {
    let mut out = String::from(
        "; AetherRS centralized custom shortcuts (managed by Settings > Shortcuts)\r\n\
         [keys]\r\n",
    );
    for (k, v) in entries {
        if !k.trim().is_empty() && !v.trim().is_empty() {
            out.push_str(k.trim());
            out.push('=');
            out.push_str(v.trim());
            out.push_str("\r\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_orders_modifiers_canonically() {
        assert_eq!(normalize_chord("alt+ctrl+t"), "Ctrl+Alt+T");
        assert_eq!(normalize_chord("shift + win + s"), "Win+Shift+S");
        assert_eq!(normalize_chord("ctrl+shift+f12"), "Ctrl+Shift+F12");
        assert_eq!(normalize_chord("   "), "");
    }

    #[test]
    fn detect_conflicts_catches_duplicates_and_builtins() {
        let custom = vec![
            ("shot".into(), "shift+win+s".into()),
            ("lock".into(), "Ctrl+Alt+L".into()),
            ("settings".into(), "alt+ctrl+l".into()),
        ];
        let builtins = [("Win+Shift+S", "Screenshot / Snipping Tool")];
        let conflicts = detect_conflicts(&custom, &builtins);
        assert_eq!(conflicts.len(), 2);
        assert_eq!(conflicts[0].action_id, "shot");
        assert!(conflicts[0].reason.contains("built-in"));
        assert_eq!(conflicts[1].action_id, "settings");
        assert!(conflicts[1].reason.contains("lock"));
    }

    #[test]
    fn shortcuts_ini_roundtrip() {
        let mut m = BTreeMap::new();
        m.insert("settings".into(), "Ctrl+Alt+S".into());
        m.insert("app1".into(), "Win+Alt+1".into());
        let txt = format_shortcuts_ini(&m);
        let parsed = parse_shortcuts_ini(&txt);
        assert_eq!(parsed, m);
    }
}
