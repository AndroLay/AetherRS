//! Layer 1 (`aether-schema`): canonical `settings.ini` schema, Look vs Backup contracts,
//! centralized shortcuts model, and shared strongly-typed configuration enums (zero dependencies).

#![deny(clippy::undocumented_unsafe_blocks)]

pub mod bar_fields;
pub mod bar_plan;
pub mod cal_logic;
pub mod diag;
pub mod dock_logic;
pub mod dock_style;
pub mod dock_wave;
pub mod downloads;
pub mod gesture_logic;
pub mod gov_logic;
pub mod kite;
pub mod media_calm;
pub mod nl_json;
pub mod notch_look;
pub mod presets;
pub mod shortcuts;
pub mod snap_sets;
pub mod start_lists;
pub mod stophosts;
pub mod switcher_logic;
pub mod tasks_logic;
pub mod themepack;
pub mod ui_logic;
pub mod vdfile;
pub mod version;
pub mod why;
pub mod widget_catalog;
pub mod widget_logic;

/// Canonical audio extensions supported by AetherRS Media Player and file-handler registration.
pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "m4a", "aac", "adts", "wma", "wav", "flac", "alac", "ogg", "oga", "opus", "ac3", "ec3", "amr", "3ga", "aif", "aiff",
    "aifc", "mka", "m4b",
];

/// Canonical video extensions supported by AetherRS Media Player and file-handler registration.
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mp4v", "mov", "wmv", "asf", "avi", "mkv", "mk3d", "webm", "3gp", "3gpp", "3g2", "3gp2", "ts", "m2ts", "mts",
    "tts", "m2t", "mpg", "mpeg", "mpe", "m2v", "wtv", "dvr-ms", "ogv",
];

/// Strip XML/HTML tags and decode standard entities (`&amp;`, `&lt;`, numeric `&#...;`), preserving paragraph breaks.
pub fn xml_text(x: &str) -> String {
    let mut out = String::with_capacity(x.len() / 2);
    let mut rest = x;
    while let Some(i) = rest.find('<') {
        unescape_xml(&rest[..i], &mut out);
        let Some(j) = rest[i..].find('>') else { return out };
        let tag = &rest[i + 1..i + j];
        let name = tag.trim_start_matches('/').split([' ', '/']).next().unwrap_or("");
        if matches!(
            name,
            "w:p" | "a:p" | "si" | "c" | "row" | "p" | "div" | "br" | "w:br" | "w:tab" | "text:p" | "text:h" | "table:table-cell" | "li" | "h1" | "h2" | "h3"
        ) {
            out.push(if name == "w:tab" { ' ' } else { '\n' });
        }
        rest = &rest[i + j + 1..];
    }
    unescape_xml(rest, &mut out);
    out
}

fn unescape_xml(s: &str, out: &mut String) {
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            n => {
                let n = n.strip_prefix('#')?;
                let v = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(v)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
}

/// Current `settings.ini` schema version written on upgrades.
pub const CONFIG_SCHEMA_VERSION: u32 = 2;

/// Strict appearance-only whitelist ("Look") allowed for Store packs & 15s Shell rollback.
/// Never includes account, security, hotkey, or system-control keys.
pub const LOOK_KEYS: &[(&str, &str)] = &[
    ("shell", "theme"),
    ("shell", "mode"),
    ("shell", "barzoom"),
    ("shell", "notch"),
    ("shell", "notchshape"),
    ("shell", "notchstyle"),
    ("shell", "accent"),
    ("shell", "tbcolormode"),
    ("shell", "tbcolor"),
    ("shell", "iconframe"),
    ("shell", "corners"),
    ("shell", "glass"),
    ("shell", "glasslight"),
    ("shell", "animpreset"),
];

/// Files included in full user profile backups (`.aetherbackup`), strictly stripped of secrets.
pub const PROFILE_FILES: &[&str] = &[
    "settings.ini",
    "widgets.ini",
    "file-tags.ini",
    "start-links.ini",
    "shortcuts.ini",
];

/// Substrings identifying sensitive INI keys that must always be redacted on export/diagnostics.
pub const SENSITIVE_KEY_WORDS: &[&str] = &[
    "token", "secret", "password", "passwd", "email", "oauth", "cookie", "apikey", "api_key",
    "credential", "refresh", "client_id", "private",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellMode {
    Replace,
    SideBySide,
    AppsOnly,
}

impl ShellMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sidebyside" | "alongside" => Self::SideBySide,
            "appsonly" | "apps_only" => Self::AppsOnly,
            _ => Self::Replace,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::SideBySide => "sidebyside",
            Self::AppsOnly => "appsonly",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemePref {
    Dark,
    Light,
    System,
}

impl ThemePref {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "system" => Self::System,
            _ => Self::Dark,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }
}

/// Parse `[shell] notchpage_names` ("home=Hub|notes=Scratchpad") into a lookup map.
pub fn parse_notch_page_names(raw: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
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

/// Serialize a notch page-name lookup map back into `"key=val|..."` INI form.
pub fn format_notch_page_names(map: &std::collections::HashMap<String, String>) -> String {
    let mut pairs: Vec<(&String, &String)> = map.iter().collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={}", v.replace(['|', '='], " ")))
        .collect::<Vec<_>>()
        .join("|")
}

/// Everything that is a look: `LOOK_KEYS` and what a dock style may set.
pub fn look_keys() -> impl Iterator<Item = (&'static str, &'static str)> {
    let dock = bar_fields::FIELDS.iter().filter(|f| f.style).map(|f| ("shell", f.key));
    LOOK_KEYS.iter().copied().chain(dock.filter(|d| !LOOK_KEYS.contains(d)))
}

/// Returns true if `(section, key)` is permitted inside declarative Store Look packs.
pub fn is_look_key(section: &str, key: &str) -> bool {
    look_keys().any(|(s, k)| s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key))
}

/// Returns true if an INI key name looks sensitive and must be redacted.
pub fn is_sensitive_key(key: &str) -> bool {
    let low = key.trim().to_ascii_lowercase();
    SENSITIVE_KEY_WORDS.iter().any(|w| low.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_keys_exclude_security_and_accounts() {
        assert!(is_look_key("shell", "theme"));
        assert!(is_look_key("shell", "accent"));
        assert!(!is_look_key("shell", "shell_mode"));
        assert!(!is_look_key("calendar", "google_client_secret"));
        assert!(is_sensitive_key("google_client_secret"));
        assert!(!is_sensitive_key("accent"));
    }
}
