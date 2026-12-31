//! Centralized custom shortcuts & per-app window placement rules shared by Settings and Shell.

use std::path::PathBuf;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};

pub const ACTIONS: &[(&str, &str)] = &[
    ("start", "Open Start"),
    ("desktop", "Show the desktop"),
    ("taskview", "Show all windows"),
    ("notifications", "Notifications and calendar"),
    ("edit", "Edit the desktop"),
    ("tile", "Arrange all windows"),
    ("large", "Make this window the large one"),
    ("float", "Leave this window out of the arrangement, or back in"),
    ("ontop", "Keep this window on top, or no longer"),
    ("snap", "Choose a window layout"),
    ("shot", "Take a screenshot"),
    ("clipboard", "Clipboard history"),
    ("emoji", "Emoji"),
    ("mic", "Mute the microphone"),
    ("nextback", "Next background"),
    ("nextspace", "Next workspace"),
    ("lock", "Lock the PC"),
    ("settings", "AetherRS Settings"),
];

pub const BUILTIN_SHORTCUTS: &[(&str, &str, &str, bool)] = &[
    ("Win", "Open Start menu", "", true),
    ("Win+S", "Search apps, files, and settings", "", true),
    ("Win+A", "Quick Settings", "", true),
    ("Win+N", "Notifications and calendar", "", true),
    ("Win+Alt+N", "Toggle Notch / Island", "", true),
    ("Win+D", "Show or hide desktop", "", true),
    ("Win+Tab", "Task View", "", true),
    ("Win+E", "File Explorer", "", true),
    ("Win+I", "Settings", "", true),
    ("Win+X", "Quick Link menu", "", true),
    ("Win+V", "Clipboard history", "", true),
    ("Win+.", "Emoji picker", "", true),
    ("Win+Shift+S", "Screenshot / Snipping Tool", "", true),
    ("Win+G", "Xbox Game Bar", "", true),
    ("Win+Number", "Programs on the taskbar", "", true),
    ("Win+Arrows", "Snap the window", "", true),
    ("Win+Z", "Snap layouts", "", true),
    ("Win+Alt+T", "Tile all windows", "", true),
    ("Win+W", "Show the widgets", "", true),
    ("Win+T", "Go through the taskbar", "", true),
    ("Win+B", "Go to the icons beside the clock", "", true),
    ("Win+M", "Minimize all windows", "", true),
    ("Win+,", "Look at the desktop", "", true),
    ("Win+Q", "Search", "", true),
    ("Win+Shift+F", "Fast File Search", "", true),
    ("Win+Shift+V", "Paste as plain text", "", true),
    ("Win+Ctrl+C", "Pick a color", "", true),
    ("Win+Alt+K", "Mute the microphone", "", true),
    ("Win+Alt+R", "Record the screen", "", true),
    ("PrtScn", "Take a screenshot", "", true),
    ("Win+L", "Lock PC", "Windows handles this one itself", false),
    ("Win+R", "Run dialog", "", false),
    ("Alt+Tab", "Switch windows", "", true),
    ("Ctrl+Shift+Esc", "Task Manager", "", false),
    ("Ctrl+Alt+Shift+Backspace", "Emergency switch to Windows Explorer", "Works even when the shell does not answer", true),
];

/// The section with a 0 for each shortcut of the list that is switched off, so that another tool can have the keys.
pub const BUILTIN_SEC: &str = "builtinkeys";

/// Windows' own, the way back to Windows, and those with a setting of their own can't be switched off here.
pub fn builtin_stays(keys: &str) -> bool {
    matches!(keys, "Win" | "Win+L" | "Alt+Tab" | "Ctrl+Shift+Esc" | "Ctrl+Alt+Shift+Backspace")
}

pub fn builtin_off(keys: &str) -> bool {
    !builtin_stays(keys) && aether_core::ini::IniStore::new().get(BUILTIN_SEC, keys).is_some_and(|v| v.trim() == "0")
}

/// Every key of a line of the list, as `(modifiers, key)`.
pub fn builtin_keys(keys: &str) -> Vec<(u32, u32)> {
    let win = MOD_WIN.0;
    match keys {
        "Win+Number" => (0x30..=0x39).map(|vk| (win, vk)).collect(),
        "Win+Arrows" => (0x25..=0x28).map(|vk| (win, vk)).collect(),
        "Win+." => vec![(win, 0xBE), (win, 0xBA)],
        "Win+," => vec![(win, 0xBC)],
        _ => keys_parse(keys).into_iter().collect(),
    }
}

/// The keys the shell leaves alone.
pub fn builtin_off_keys() -> Vec<(u32, u32)> {
    let ini = aether_core::ini::IniStore::new();
    let off = |k: &str| !builtin_stays(k) && ini.get(BUILTIN_SEC, k).is_some_and(|v| v.trim() == "0");
    BUILTIN_SHORTCUTS.iter().filter(|b| off(b.0)).flat_map(|b| builtin_keys(b.0)).collect()
}

pub const APP_SLOTS: usize = 5;

const NAMED: &[(&str, u32)] = &[
    ("Space", 0x20), ("Enter", 0x0D), ("Tab", 0x09), ("Esc", 0x1B), ("Backspace", 0x08), ("Delete", 0x2E), ("Insert", 0x2D), ("Home", 0x24), ("End", 0x23),
    ("PageUp", 0x21), ("PageDown", 0x22), ("Left", 0x25), ("Up", 0x26), ("Right", 0x27), ("Down", 0x28), ("Pause", 0x13), ("PrtScn", 0x2C),
    ("Plus", 0xBB), ("Comma", 0xBC), ("Minus", 0xBD), ("Period", 0xBE),
];

pub fn keys_text(mods: u32, vk: u32) -> Option<String> {
    let key = match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => NAMED.iter().find(|k| k.1 == vk)?.0.to_string(),
    };
    let mut o = String::new();
    for (m, n) in [(MOD_WIN.0, "Win+"), (MOD_CONTROL.0, "Ctrl+"), (MOD_ALT.0, "Alt+"), (MOD_SHIFT.0, "Shift+")] {
        if mods & m != 0 {
            o.push_str(n);
        }
    }
    Some(o + &key)
}

pub fn keys_parse(s: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut vk = None;
    for p in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match p.to_ascii_lowercase().as_str() {
            "win" => mods |= MOD_WIN.0,
            "ctrl" => mods |= MOD_CONTROL.0,
            "alt" => mods |= MOD_ALT.0,
            "shift" => mods |= MOD_SHIFT.0,
            k => {
                let one = k.as_bytes();
                let v = if one.len() == 1 && one[0].is_ascii_alphanumeric() {
                    u32::from(one[0].to_ascii_uppercase())
                } else if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
                    0x6F + n
                } else {
                    NAMED.iter().find(|n| n.0.eq_ignore_ascii_case(k))?.1
                };
                if vk.replace(v).is_some() {
                    return None;
                }
            }
        }
    }
    vk.map(|v| (mods, v))
}

pub fn keys_allowed(mods: u32, vk: u32) -> bool {
    let fkey = (0x70..=0x87).contains(&vk);
    let held = [MOD_CONTROL.0, MOD_ALT.0, MOD_SHIFT.0].iter().filter(|m| mods & **m != 0).count();
    let taken = vk == 0x73 && mods == MOD_ALT.0 || vk == 0x2E && mods & MOD_CONTROL.0 != 0 && mods & MOD_ALT.0 != 0;
    !taken && (mods & MOD_WIN.0 != 0 || held >= 2 || fkey && held >= 1)
}

pub fn shortcut_conflict(mods: u32, vk: u32) -> Option<String> {
    if let Some((k, title, _, _)) = BUILTIN_SHORTCUTS.iter().find(|b| builtin_keys(b.0).contains(&(mods, vk))) {
        if !builtin_off(k) {
            return Some(format!("Reserved built-in shortcut: {title} ({k})"));
        }
    }
    const PROBE_ID: i32 = 0x7E51;
    let ok = unsafe { RegisterHotKey(None, PROBE_ID, HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0), vk) }.is_ok();
    if ok {
        let _ = unsafe { UnregisterHotKey(None, PROBE_ID) };
        None
    } else {
        Some("Already in use by Windows or another running app".into())
    }
}

pub fn shortcuts_file_path() -> PathBuf {
    aether_core::ini::install_dir().join(aether_schema::shortcuts::SHORTCUTS_FILE)
}

pub fn shortcuts_get(key: &str) -> String {
    if let Ok(text) = std::fs::read_to_string(shortcuts_file_path()) {
        let map = aether_schema::shortcuts::parse_shortcuts_ini(&text);
        if let Some(v) = map.get(key) {
            return v.clone();
        }
    }
    aether_core::ini::IniStore::new().get("keys", key).unwrap_or_default()
}

pub fn shortcuts_set(key: &str, value: Option<&str>) {
    let done = aether_core::ini::change_text(&shortcuts_file_path(), |old| {
        let mut map = aether_schema::shortcuts::parse_shortcuts_ini(old);
        match value.map(str::trim).filter(|s| !s.is_empty()) {
            Some(v) => {
                let stored = if key.ends_with("path") {
                    v.to_string()
                } else {
                    let norm = aether_schema::shortcuts::normalize_chord(v);
                    if norm.is_empty() { v.to_string() } else { norm }
                };
                map.insert(key.to_string(), stored);
            }
            None => {
                map.remove(key);
            }
        }
        Some(aether_schema::shortcuts::format_shortcuts_ini(&map))
    });
    aether_core::save::noted("shortcuts", done);
}

pub fn all_custom_shortcuts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for &(id, _) in ACTIONS {
        let v = shortcuts_get(id);
        if !v.trim().is_empty() {
            out.push((id.to_string(), v));
        }
    }
    for n in 1..=APP_SLOTS {
        let id = format!("app{n}");
        let v = shortcuts_get(&id);
        if !v.trim().is_empty() {
            out.push((id, v));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Free,
    Max,
    Part([f32; 4]),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Rule {
    pub exe: String,
    pub place: Place,
    /// 0 = wherever the window opens, otherwise the number of a screen (`aether_core::screens::note`).
    pub screen: u32,
    pub on_top: bool,
}

impl Rule {
    pub fn line(&self) -> String {
        let place = match self.place {
            Place::Free => "free".into(),
            Place::Max => "max".into(),
            Place::Part(p) => format!("{:.4},{:.4},{:.4},{:.4}", p[0], p[1], p[2], p[3]),
        };
        format!("{}|{place}|{}|{}", self.exe, self.screen, u8::from(self.on_top))
    }

    pub fn read(line: &str) -> Option<Rule> {
        let mut p = line.trim().split('|').map(str::trim);
        let exe = p.next()?.to_lowercase();
        if exe.is_empty() || exe.starts_with('#') || exe.contains(['\\', '/']) {
            return None;
        }
        let place = match p.next()? {
            "free" => Place::Free,
            "max" => Place::Max,
            f => {
                let v: Vec<f32> = f.split(',').map_while(|n| n.trim().parse().ok()).collect();
                let f: [f32; 4] = v.try_into().ok()?;
                let sane = f.iter().all(|n| (0.0..=1.0).contains(n)) && f[2] - f[0] >= 0.1 && f[3] - f[1] >= 0.1;
                if !sane {
                    return None;
                }
                Place::Part(f)
            }
        };
        let screen = p.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Some(Rule { exe, place, screen, on_top: p.next() == Some("1") })
    }
}

pub fn part_of(r: [i32; 4], w: [i32; 4]) -> [f32; 4] {
    let (ww, wh) = ((w[2] - w[0]).max(1) as f32, (w[3] - w[1]).max(1) as f32);
    let x = |v: i32| ((v - w[0]) as f32 / ww).clamp(0.0, 1.0);
    let y = |v: i32| ((v - w[1]) as f32 / wh).clamp(0.0, 1.0);
    [x(r[0]), y(r[1]), x(r[2]), y(r[3])]
}

pub fn rules_file() -> PathBuf {
    crate::log::exe_dir().join("window-rules.txt")
}

pub fn rules_load() -> Vec<Rule> {
    let mut v: Vec<Rule> = Vec::new();
    for r in std::fs::read_to_string(rules_file())
        .unwrap_or_default()
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(Rule::read)
    {
        if !v.iter().any(|x| x.exe == r.exe) {
            v.push(r);
        }
    }
    v
}

pub fn rules_save(v: &[Rule]) -> bool {
    let mut t = String::from("# AetherRS window rules: program|place|screen|on top. Made from the taskbar: right-click an app.\r\n");
    for r in v {
        t.push_str(&r.line());
        t.push_str("\r\n");
    }
    aether_core::save::keep(rules_file(), t)
}
