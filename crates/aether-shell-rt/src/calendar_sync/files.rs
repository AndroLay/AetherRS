//! The files next to settings.ini: the list of calendars, and what was fetched last.

use std::path::PathBuf;
use crate::session::DIR;

pub const CALENDARS_TEMPLATE: &str = "\
# AetherRS Calendar Feeds (Google Calendar, Microsoft Outlook/365, Apple iCloud, Nextcloud, or local .ics)\r\n\
# Paste one HTTPS iCal (.ics) link or local .ics file path per line. Lines starting with # are ignored.\r\n\
#\r\n\
# How to get your private iCal link (stays 100% local on your PC):\r\n\
# - Google Calendar: Settings -> your calendar -> Integrate calendar -> Secret address in iCal format\r\n\
# - Microsoft Outlook / 365: Settings -> Calendar -> Shared calendars -> Publish a calendar -> ICS link\r\n\
# - Apple iCloud / Nextcloud / Fastmail: Calendar share -> Public/Private Webcal (.ics) URL\r\n\
#\r\n\
# After saving this file, click 'Sync calendars now' in AetherRS Settings (or wait for auto-sync).\r\n\
\r\n";

pub fn calendars_file_path() -> PathBuf {
    let dir = DIR.borrow();
    if dir.is_empty() {
        let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join("AetherRS").join("calendars.txt")
    } else {
        PathBuf::from(dir.as_str()).join("calendars.txt")
    }
}

pub(super) fn cache_file_path() -> PathBuf {
    calendars_file_path().with_file_name("cal_cache.ics")
}

pub(super) fn oauth_cache_file_path() -> PathBuf {
    calendars_file_path().with_file_name(aether_shell_core::agenda::linked::ACCOUNTS)
}

pub(super) fn data_dir_path() -> PathBuf {
    calendars_file_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn ensure_oauth_config_file() -> PathBuf {
    aether_shell_core::agenda::cal_oauth::ensure_oauth_config_file(&data_dir_path())
}

/// Ensure `calendars.txt` exists with clear instructions for Google/Microsoft/iCloud feeds,
/// returning its full path.
pub fn ensure_calendars_file() -> PathBuf {
    let p = calendars_file_path();
    if !p.is_file() {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&p, CALENDARS_TEMPLATE);
    }
    p
}

pub(super) fn read_feeds(path: &PathBuf) -> Vec<String> {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    txt.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            // Convert webcal:// to https:// transparently for WinHttp.
            if let Some(rest) = l.strip_prefix("webcal://") {
                format!("https://{rest}")
            } else if let Some(rest) = l.strip_prefix("WEBCAL://") {
                format!("https://{rest}")
            } else {
                l.to_string()
            }
        })
        .take(12)
        .collect()
}
