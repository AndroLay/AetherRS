//! Layer 1 (`aether-schema`): canonical `settings.ini` schema, Look vs Backup contracts,
//! centralized shortcuts model, and shared strongly-typed configuration enums (zero dependencies).

pub mod shortcuts;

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

/// Returns true if `(section, key)` is permitted inside declarative Store Look packs.
pub fn is_look_key(section: &str, key: &str) -> bool {
    LOOK_KEYS
        .iter()
        .any(|&(s, k)| s.eq_ignore_ascii_case(section) && k.eq_ignore_ascii_case(key))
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
