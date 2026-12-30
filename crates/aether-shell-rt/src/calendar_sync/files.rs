//! The files next to settings.ini: the list of calendars, and what was fetched last.

use std::path::PathBuf;
use aether_ical::{CalDate, CalEvent};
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
    calendars_file_path().with_file_name("cal_oauth_cache.tsv")
}

pub(super) fn data_dir_path() -> PathBuf {
    calendars_file_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn ensure_oauth_config_file() -> PathBuf {
    crate::cal_oauth::ensure_oauth_config_file(&data_dir_path())
}

pub(super) fn save_oauth_cache(path: &PathBuf, events: &[CalEvent]) {
    if events.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut out = String::new();
    for ev in events {
        let url = ev.meeting_url.as_deref().unwrap_or("");
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            clean(&ev.uid),
            clean(&ev.title),
            ev.date.year,
            ev.date.month,
            ev.date.day,
            ev.start_min,
            ev.end_min,
            if ev.all_day { 1 } else { 0 },
            clean(&ev.location),
            clean(url),
            ev.part,
        ));
    }
    let _ = std::fs::write(path, out);
}

pub(super) fn load_oauth_cache(path: &PathBuf) -> Vec<CalEvent> {
    let Ok(txt) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in txt.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() < 10 {
            continue;
        }
        let (Ok(y), Ok(m), Ok(d), Ok(sm), Ok(em)) = (
            p[2].parse::<i32>(),
            p[3].parse::<u8>(),
            p[4].parse::<u8>(),
            p[5].parse::<u16>(),
            p[6].parse::<u16>(),
        ) else {
            continue;
        };
        out.push(CalEvent {
            uid: p[0].to_string(),
            title: p[1].to_string(),
            date: CalDate::new(y, m, d),
            start_min: sm,
            end_min: em,
            all_day: p[7] == "1",
            part: p.get(10).and_then(|part| part.parse().ok()).unwrap_or(0),
            location: p[8].to_string(),
            meeting_url: if p[9].is_empty() { None } else { Some(p[9].to_string()) },
        });
    }
    out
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
