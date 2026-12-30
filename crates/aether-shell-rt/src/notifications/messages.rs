//! NectarLink, the program that brings the notifications of a phone. It writes them to a file, whose head is read here.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use super::labels::epoch_ms_to_stamp;
use super::open::exe_stem_of_pid;
use super::state::*;
use super::{tick, DISMISSED_KEYS, HISTORY, NEXT_NOTIF_ID};
use crate::hooks;

/// Focus or launch NectarLink Desktop (even when minimized to the system tray!).
pub(super) fn launch_nectarlink() {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetTopWindow, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, ShowWindow, GW_HWNDNEXT,
        SW_RESTORE, SW_SHOW,
    };
    // 1. Try restoring/focusing an existing NectarLink window (even if minimized).
    let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
    let mut guard = 0;
    while !h.0.is_null() && guard < 384 {
        guard += 1;
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid != 0 && unsafe { IsWindowVisible(h) }.as_bool() && crate::shell::core_c1::is_task_window(h) {
            if let Some(stem) = exe_stem_of_pid(pid) {
                if stem.contains("nectarlink") {
                    if unsafe { IsIconic(h) }.as_bool() {
                        let _ = unsafe { ShowWindow(h, SW_RESTORE) };
                    } else {
                        let _ = unsafe { ShowWindow(h, SW_SHOW) };
                    }
                    hooks::activate_window(h);
                    return;
                }
            }
        }
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
    }
    // 2. Launch nectarlink-desktop.exe directly (activates existing single-instance tray app cleanly!).
    for env_var in ["ProgramFiles", "LOCALAPPDATA"] {
        if let Ok(root) = std::env::var(env_var) {
            let cand = format!("{root}\\Nectarlink\\nectarlink-desktop.exe");
            if std::path::Path::new(&cand).is_file() {
                hooks::shell_open(&cand);
                return;
            }
        }
    }
    hooks::shell_open("shell:AppsFolder\\Nectarlink.Desktop!Nectarlink");
}

// ---------------------------------------------------------------- NectarLink phone notifications sync
// Reads only the bounded head (newest entries) of `%LOCALAPPDATA%\Nectarlink\notification-history.json`
// whenever its mtime/size changes, ensuring phone notifications from NectarLink appear with rich app
// attribution (`app_name` + `NectarLink` source) and full interactivity.

fn json_unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('n') => out.push(' '),
            Some('r') => {}
            Some('t') => out.push(' '),
            Some('u') => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    if let Some(h) = it.next() {
                        hex.push(h);
                    }
                }
                if let Ok(u1) = u16::from_str_radix(&hex, 16) {
                    if (0xD800..=0xDBFF).contains(&u1) {
                        // Surrogate pair
                        if it.peek() == Some(&'\\') {
                            let _ = it.next();
                            if it.peek() == Some(&'u') {
                                let _ = it.next();
                                let mut hex2 = String::with_capacity(4);
                                for _ in 0..4 {
                                    if let Some(h) = it.next() {
                                        hex2.push(h);
                                    }
                                }
                                if let Ok(u2) = u16::from_str_radix(&hex2, 16) {
                                    if (0xDC00..=0xDFFF).contains(&u2) {
                                        let cp = 0x10000 + (((u1 as u32 - 0xD800) << 10) | (u2 as u32 - 0xDC00));
                                        if let Some(ch) = char::from_u32(cp) {
                                            out.push(ch);
                                        }
                                        continue;
                                    }
                                }
                            }
                        }
                    } else if let Some(ch) = char::from_u32(u1 as u32) {
                        out.push(ch);
                    }
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out.trim().to_string()
}

fn json_extract_str(obj: &str, field: &str) -> String {
    let needle = format!("\"{field}\"");
    let Some(pos) = obj.find(&needle) else {
        return String::new();
    };
    let rest = &obj[pos + needle.len()..];
    let Some(colon) = rest.find(':') else {
        return String::new();
    };
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('"') {
        return String::new();
    }
    let bytes = after.as_bytes();
    let mut i = 1usize;
    let mut esc = false;
    while i < bytes.len() {
        if esc {
            esc = false;
        } else if bytes[i] == b'\\' {
            esc = true;
        } else if bytes[i] == b'"' {
            return json_unescape(&after[1..i]);
        }
        i += 1;
    }
    String::new()
}

fn json_extract_i64(obj: &str, field: &str) -> i64 {
    let needle = format!("\"{field}\"");
    let Some(pos) = obj.find(&needle) else {
        return 0;
    };
    let rest = &obj[pos + needle.len()..];
    let Some(colon) = rest.find(':') else {
        return 0;
    };
    let after = rest[colon + 1..].trim_start();
    let num: String = after
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    num.parse::<i64>().unwrap_or(0)
}

fn parse_nectarlink_head(buf: &str, limit: usize) -> Vec<NtNotif> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while out.len() < limit {
        let Some(rel) = buf[cursor..].find("\"notification\"") else {
            break;
        };
        let npos = cursor + rel + "\"notification\"".len();
        let Some(b_rel) = buf[npos..].find('{') else {
            break;
        };
        let start = npos + b_rel;
        let bytes = buf.as_bytes();
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        let mut end = None;
        for (idx, &b) in bytes[start..].iter().enumerate() {
            if in_str {
                if esc {
                    esc = false;
                } else if b == b'\\' {
                    esc = true;
                } else if b == b'"' {
                    in_str = false;
                }
            } else {
                match b {
                    b'"' => in_str = true,
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(start + idx + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some(end_pos) = end else {
            break;
        };
        cursor = end_pos;
        let slice = &buf[start..end_pos];
        let key = json_extract_str(slice, "key");
        let app_name = json_extract_str(slice, "app_name");
        let pkg = json_extract_str(slice, "app");
        let title = json_extract_str(slice, "title");
        let text = json_extract_str(slice, "text");
        let when_ms = json_extract_i64(slice, "when");
        if title.is_empty() && text.is_empty() {
            continue;
        }
        let app = if !app_name.is_empty() {
            app_name
        } else if !pkg.is_empty() {
            pkg.rsplit('.').next().unwrap_or(&pkg).to_string()
        } else {
            "Phone".to_string()
        };
        out.push(NtNotif {
            app,
            source: "NectarLink".to_string(),
            title: title.chars().take(160).collect(),
            body: text.chars().take(480).collect(),
            aumid: "Nectarlink.Desktop!Nectarlink".to_string(),
            key: if key.is_empty() { format!("nl:{when_ms}") } else { format!("nl:{key}") },
            time: epoch_ms_to_stamp(when_ms),
            t: 0,
        });
    }
    out
}

pub(super) fn poll_nectarlink_history(
    initial: bool,
    stamp: &mut (u64, u64),
    seen_keys: &mut HashSet<String>,
    fresh: &mut Vec<NtNotif>,
) {
    if !crate::nl_json::is_installed() {
        return;
    }
    let Ok(local) = std::env::var("LOCALAPPDATA") else {
        return;
    };
    let path = std::path::PathBuf::from(local).join("Nectarlink").join("notification-history.json");
    let Ok(meta) = std::fs::metadata(&path) else {
        return;
    };
    let sz = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    if sz == 0 || (*stamp == (sz, mtime) && !initial) {
        return;
    }
    *stamp = (sz, mtime);

    let Ok(mut f) = std::fs::File::open(&path) else {
        return;
    };
    use std::io::Read;
    let cap = (sz as usize).min(65_536);
    let mut raw = vec![0u8; cap];
    let n = f.read(&mut raw).unwrap_or(0);
    if n == 0 {
        return;
    }
    raw.truncate(n);
    let text = String::from_utf8_lossy(&raw);
    let parsed = parse_nectarlink_head(&text, 16);
    if parsed.is_empty() {
        return;
    }
    let dismissed: HashSet<String> = DISMISSED_KEYS.lock().map(|d| d.snapshot()).unwrap_or_default();
    if initial {
        if let Ok(mut hist) = HISTORY.lock() {
            for item in parsed {
                seen_keys.insert(item.key.clone());
                if dismissed.contains(&item.key) {
                    continue;
                }
                let dup = hist.iter().any(|r| {
                    (!item.key.is_empty() && r.key == item.key)
                        || (r.title == item.title && r.body == item.body && r.nl_source)
                });
                if !dup && hist.len() < MAX_HISTORY {
                    hist.push_back(NotifRecord {
                        id: NEXT_NOTIF_ID.fetch_add(1, Ordering::Relaxed),
                        win_id: 0,
                        app: item.app,
                        source: item.source,
                        title: item.title,
                        body: item.body,
                        aumid: item.aumid,
                        key: item.key,
                        time: item.time,
                        tick_ms: 0,
                        nl_source: true,
                    });
                }
            }
        }
    } else {
        for mut item in parsed.into_iter().rev() {
            if seen_keys.contains(&item.key) || dismissed.contains(&item.key) {
                continue;
            }
            seen_keys.insert(item.key.clone());
            item.t = tick();
            fresh.push(item);
        }
    }
}
