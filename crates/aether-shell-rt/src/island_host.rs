//! Aether Island IPC v2 Host (`\\.\pipe\aether-island`) + Event-Driven Privacy HUD (Camera & Mic).
//!
//! - Hardened Named Pipe (`PIPE_REJECT_REMOTE_CLIENTS` + current-user-SID-only DACL).
//! - PID-bound activity lease: crashed or exited producers have their activities auto-purged.
//! - IPC v2 two-way action callback (`reply_pipe`) via `aether_island_sdk::send_action_callback`.
//! - Event-driven Privacy HUD watching `CapabilityAccessManager\ConsentStore\webcam` and `microphone`
//!   via `RegNotifyChangeKeyValue` (~0% idle CPU).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use aether_island_sdk::{
    Activity, ActivityAction, ActivityCallbackEvent, ActivityCategory, ActivityManager, ActivityPriority,
    ActivityState, PIPE_NAME,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{ReadFile, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_QWORD,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::state::{MSG, WM_W12_ISLAND};
use crate::shell_ipc::{is_safe_action_uri, CurrentUserPipeSec};
use crate::wide::{pcw, to_wide_z};

/// Minimal, zero-dependency, non-recursive JSON string field extractor (DoS-safe, O(n)).
fn json_get_str(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut idx = 0usize;
    let bytes = json.as_bytes();
    while let Some(pos) = json[idx..].find(&needle) {
        let mut p = idx + pos + needle.len();
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        if p < bytes.len() && bytes[p] == b':' {
            p += 1;
            while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            if p < bytes.len() && bytes[p] == b'"' {
                p += 1;
                let mut out = String::new();
                while p < bytes.len() && out.len() < 4096 {
                    let b = bytes[p];
                    if b == b'"' {
                        return Some(out);
                    }
                    if b == b'\\' && p + 1 < bytes.len() {
                        p += 1;
                        match bytes[p] {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            other => out.push(other as char),
                        }
                        p += 1;
                        continue;
                    }
                    if let Some(ch) = json[p..].chars().next() {
                        out.push(ch);
                        p += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                return None;
            }
        }
        idx += pos + needle.len();
    }
    None
}

/// Minimal, zero-dependency, non-recursive JSON numeric field extractor.
fn json_get_num(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let mut idx = 0usize;
    let bytes = json.as_bytes();
    while let Some(pos) = json[idx..].find(&needle) {
        let mut p = idx + pos + needle.len();
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        if p < bytes.len() && bytes[p] == b':' {
            p += 1;
            while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
            let start = p;
            while p < bytes.len()
                && (bytes[p].is_ascii_digit() || matches!(bytes[p], b'-' | b'+' | b'.' | b'e' | b'E'))
            {
                p += 1;
            }
            if p > start {
                return json[start..p].parse::<f64>().ok();
            }
        }
        idx += pos + needle.len();
    }
    None
}

/// Minimal, zero-dependency, non-recursive JSON parser for `"actions":[{"id":"...","label":"..."}]`.
fn json_get_actions(json: &str) -> Vec<ActivityAction> {
    let mut out = Vec::new();
    let Some(pos) = json.find("\"actions\"") else {
        return out;
    };
    let rest = &json[pos + "\"actions\"".len()..];
    let Some(arr_start) = rest.find('[') else {
        return out;
    };
    let mut slice = &rest[arr_start + 1..];
    // Stop at closing bracket of the actions array (accounting for string literals).
    let mut depth = 1i32;
    let mut in_str = false;
    let mut esc = false;
    let mut arr_end = slice.len();
    for (i, b) in slice.bytes().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    arr_end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    slice = &slice[..arr_end];
    let mut p = 0usize;
    while out.len() < 3 && p < slice.len() {
        let Some(obj_rel) = slice[p..].find('{') else {
            break;
        };
        let obj_start = p + obj_rel;
        let mut obj_end = None;
        let mut s_in = false;
        let mut s_esc = false;
        let mut d = 0i32;
        for (i, b) in slice[obj_start..].bytes().enumerate() {
            if s_in {
                if s_esc {
                    s_esc = false;
                } else if b == b'\\' {
                    s_esc = true;
                } else if b == b'"' {
                    s_in = false;
                }
                continue;
            }
            match b {
                b'"' => s_in = true,
                b'{' => d += 1,
                b'}' => {
                    d -= 1;
                    if d == 0 {
                        obj_end = Some(obj_start + i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = obj_end else { break };
        let obj = &slice[obj_start..end];
        if let (Some(id), Some(label)) = (json_get_str(obj, "id"), json_get_str(obj, "label")) {
            if !id.is_empty() && !label.is_empty() {
                out.push(ActivityAction { id, label });
            }
        }
        p = end;
    }
    out
}

const MAX_ISLAND_LINE_BYTES: usize = 32 * 1024;

static STARTED: AtomicBool = AtomicBool::new(false);
static CAM_ACTIVE: AtomicBool = AtomicBool::new(false);
static MIC_ACTIVE: AtomicBool = AtomicBool::new(false);

struct IslandState {
    mgr: ActivityManager,
    /// Maps activity id -> producer PID for automatic lease cleanup when a client exits.
    leases: HashMap<String, u32>,
    /// Maps activity id -> the program that sent it, for switching it off.
    owners: HashMap<String, String>,
    /// Queued UI alerts from background pipe/privacy threads (text, glyph, red, ms).
    pending_alerts: Vec<(String, u16, bool, u32)>,
}

static ISLAND: Mutex<Option<IslandState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut IslandState) -> R) -> Option<R> {
    let mut g = ISLAND.lock().ok()?;
    let st = g.get_or_insert_with(|| IslandState {
        mgr: ActivityManager::new(16),
        leases: HashMap::new(),
        owners: HashMap::new(),
        pending_alerts: Vec::new(),
    });
    Some(f(st))
}

fn post_ui_update() {
    let h = MSG.get();
    if !h.0.is_null() {
        let _ = unsafe { PostMessageW(Some(h), WM_W12_ISLAND, WPARAM(0), LPARAM(0)) };
    }
}

/// Start both the hardened `\\.\pipe\aether-island` listener and the event-driven Privacy HUD watcher once.
pub fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("aether-island-ipc".into())
        .stack_size(256 * 1024)
        .spawn(pipe_loop);
    let _ = std::thread::Builder::new()
        .name("aether-privacy-hud".into())
        .stack_size(192 * 1024)
        .spawn(privacy_watch_loop);
}

/// Current live `(camera_in_use, microphone_in_use)` status from event-driven ConsentStore watcher.
pub fn privacy_active() -> (bool, bool) {
    (CAM_ACTIVE.load(Ordering::Relaxed), MIC_ACTIVE.load(Ordering::Relaxed))
}

/// Highest-priority currently active external Aether Island activity (if any), auto-expiring stale items.
pub fn primary_activity() -> Option<Activity> {
    let now = unsafe { GetTickCount64() };
    with_state(|st| {
        st.mgr.expire(now);
        st.mgr.primary().cloned()
    })
    .flatten()
}

/// Dismiss an external activity from the Island UI.
pub fn dismiss_activity(activity_id: &str) {
    with_state(|st| {
        st.leases.remove(activity_id);
        st.mgr.dismiss(activity_id);
    });
    post_ui_update();
}

/// Something the notch shows has changed.
pub fn redraw() {
    post_ui_update();
}

/// An activity of AetherRS itself, with a short notice.
pub fn publish(act: Option<Activity>, alert: Option<(String, u16, bool, u32)>) {
    // SAFETY: no arguments.
    let now = unsafe { GetTickCount64() };
    with_state(|st| {
        if let Some(mut a) = act {
            // The last known percentage stays until the drawing thread brings the next one.
            if a.progress.is_none() && a.state != ActivityState::Completed {
                a.progress = st.mgr.all().into_iter().find(|o| o.id == a.id && o.state != ActivityState::Completed).and_then(|o| o.progress);
            }
            st.mgr.upsert(a, now);
        }
        if let Some(a) = alert.filter(|_| st.pending_alerts.len() < 8) {
            st.pending_alerts.push(a);
        }
    });
    post_ui_update();
}

/// Take back an activity of AetherRS itself; nothing happens when it is not there.
/// The switches for add-ons have changed: what may no longer be shown goes.
pub fn drop_switched_off() {
    let gone = with_state(|st| {
        let gone: Vec<String> = st.owners.iter().filter(|(_, p)| !crate::addons::stays(p, crate::addons::Place::Notch)).map(|(id, _)| id.clone()).collect();
        for id in &gone {
            st.owners.remove(id);
            st.leases.remove(id);
            st.mgr.dismiss(id);
        }
        !gone.is_empty()
    });
    if gone == Some(true) {
        post_ui_update();
    }
}

pub fn retract(id: &str) {
    if with_state(|st| st.mgr.dismiss(id)) == Some(true) {
        post_ui_update();
    }
}

/// Change an activity that is shown and still running.
pub fn change(id: &str, f: impl FnOnce(&mut Activity)) {
    with_state(|st| {
        if let Some(a) = st.mgr.get_mut(id).filter(|a| a.state != ActivityState::Completed) {
            f(a);
        }
    });
}

/// Trigger an IPC v2 action callback (or validated deep_link) for an external Island activity.
pub fn trigger_action(activity_id: &str, action_id: &str) -> bool {
    if activity_id == super::notch::FOCUS_ID {
        super::notch::focus_act(action_id);
        return true;
    }
    if super::shell_downloads::ours(activity_id) {
        super::shell_downloads::act(activity_id, action_id);
        return true;
    }
    let reply = with_state(|st| {
        st.mgr
            .all()
            .into_iter()
            .find(|a| a.id == activity_id)
            .and_then(|a| a.reply_pipe.clone())
    })
    .flatten();
    if let Some(rp) = reply {
        let ev = ActivityCallbackEvent {
            id: activity_id.to_string(),
            action_id: action_id.to_string(),
        };
        return aether_island_sdk::send_action_callback(&rp, &ev).is_ok();
    }
    false
}

/// Called on the shell UI thread when `WM_W12_ISLAND` arrives.
pub fn handle_ipc() {
    let now = unsafe { GetTickCount64() };
    let alerts: Vec<(String, u16, bool, u32)> = with_state(|st| {
        st.mgr.expire(now);
        std::mem::take(&mut st.pending_alerts)
    })
    .unwrap_or_default();

    super::shell_downloads::add_percent();
    for (msg, glyph, red, ms) in alerts {
        super::notch::notch_alert(&msg, glyph, red, ms);
    }
    super::notch::notch_invalidate();
}

fn spawn_pid_lease_watcher(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name(format!("aether-lease-{pid}"))
        .stack_size(128 * 1024)
        .spawn(move || {
            let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
                return;
            };
            unsafe {
                let _ = WaitForSingleObject(h, INFINITE);
                let _ = CloseHandle(h);
            }
            let removed = with_state(|st| {
                let stale: Vec<String> = st
                    .leases
                    .iter()
                    .filter(|&(_, &p)| p == pid)
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in &stale {
                    st.leases.remove(id);
                    st.mgr.dismiss(id);
                }
                !stale.is_empty()
            })
            .unwrap_or(false);
            if removed {
                post_ui_update();
            }
        });
}

fn ingest_line(line: &str, client_pid: u32) {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ISLAND_LINE_BYTES {
        return;
    }
    let op = json_get_str(trimmed, "op").unwrap_or_default();
    let now = unsafe { GetTickCount64() };
    match op.as_str() {
        "upsert" => {
            let id = json_get_str(trimmed, "id").unwrap_or_default();
            let app = json_get_str(trimmed, "app").unwrap_or_else(|| "External".into());
            let title = json_get_str(trimmed, "title").unwrap_or_default();
            if id.is_empty() || title.is_empty() {
                return;
            }
            let mut act = Activity::new(id.clone(), app, title.clone())
                .category(ActivityCategory::parse(&json_get_str(trimmed, "category").unwrap_or_default()))
                .priority(ActivityPriority::parse(&json_get_str(trimmed, "priority").unwrap_or_default()))
                .state(ActivityState::parse(&json_get_str(trimmed, "state").unwrap_or_default()))
                .subtitle(json_get_str(trimmed, "subtitle").unwrap_or_default());
            if let Some(badge) = json_get_str(trimmed, "badge") {
                act = act.badge(badge);
            }
            if let Some(p) = json_get_num(trimmed, "progress") {
                act = act.progress(p as f32);
            }
            if let Some(ttl) = json_get_num(trimmed, "ttl_ms") {
                if ttl > 0.0 {
                    act = act.transient_ms((ttl as u32).clamp(1000, 60_000));
                }
            }
            if let Some(dl) = json_get_str(trimmed, "deep_link") {
                if is_safe_action_uri(&dl) {
                    act = act.deep_link(dl);
                }
            }
            if let Some(rp) = json_get_str(trimmed, "reply_pipe") {
                if rp.starts_with(r"\\.\pipe\") && rp.len() <= 160 {
                    act = act.reply_pipe(rp);
                }
            }
            // Parse IPC v2 `"actions":[{"id":...,"label":...}]` array plus optional inline shortcut.
            act.actions.extend(json_get_actions(trimmed));
            if act.actions.is_empty() {
                if let (Some(aid), Some(albl)) = (json_get_str(trimmed, "action_id"), json_get_str(trimmed, "action_label")) {
                    act.actions.push(ActivityAction { id: aid, label: albl });
                }
            }

            let is_persistent = matches!(act.lifecycle, aether_island_sdk::ActivityLifecycle::Persistent);
            let alert_text = if let Some(b) = &act.badge {
                format!("{} · {}", act.title, b)
            } else if !act.subtitle.is_empty() {
                format!("{} — {}", act.title, act.subtitle)
            } else {
                act.title.clone()
            };
            let glyph: u16 = match act.category {
                ActivityCategory::Transfer => 0xE896, // Download / Transfer
                ActivityCategory::Timer => 0xE916,    // Stopwatch / Timer
                ActivityCategory::Privacy => 0xE72E,  // Lock / Privacy
                ActivityCategory::AiAgent => 0xE99A,  // Robot / AI
                _ => 0xE946,                          // Info
            };
            let red = act.state == ActivityState::Failed || act.priority == ActivityPriority::Urgent;
            let show_ms = match act.lifecycle {
                aether_island_sdk::ActivityLifecycle::Transient { ttl_ms } => ttl_ms.clamp(2000, 8000),
                aether_island_sdk::ActivityLifecycle::Persistent => 3500,
            };

            let watch_new_pid = with_state(|st| {
                // Only bind PID-exit lease cleanup to Persistent activities; Transient CLI notifications
                // (e.g. `aether-island-ctl push --ttl=5000`) self-expire via `ttl_ms` after the CLI exits.
                let pid_already_watched = client_pid != 0 && st.leases.values().any(|&p| p == client_pid);
                if is_persistent && client_pid != 0 {
                    st.leases.insert(id, client_pid);
                } else {
                    st.leases.remove(&id);
                }
                st.mgr.upsert(act, now);
                if st.pending_alerts.len() < 8 {
                    st.pending_alerts.push((alert_text, glyph, red, show_ms));
                }
                is_persistent && client_pid != 0 && !pid_already_watched
            })
            .unwrap_or(false);

            if watch_new_pid {
                spawn_pid_lease_watcher(client_pid);
            }
            post_ui_update();
        }
        "dismiss" => {
            if let Some(id) = json_get_str(trimmed, "id") {
                with_state(|st| {
                    st.leases.remove(&id);
                    st.mgr.dismiss(&id);
                });
                post_ui_update();
            }
        }
        "clear_app" => {
            if let Some(app) = json_get_str(trimmed, "app") {
                with_state(|st| {
                    st.mgr.clear_app(&app);
                });
                post_ui_update();
            }
        }
        _ => {}
    }
}

fn pipe_loop() {
    let pipe_w = to_wide_z(PIPE_NAME);
    // Without the list of who may send, Windows' default rights would apply: rather no pipe at all.
    let Some(sec) = CurrentUserPipeSec::build() else { return };
    loop {
        let h: HANDLE = unsafe {
            CreateNamedPipeW(
                pcw(&pipe_w),
                FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_INBOUND.0),
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                0,
                MAX_ISLAND_LINE_BYTES as u32,
                0,
                Some(sec.as_ptr()),
            )
        };
        if h.is_invalid() {
            std::thread::sleep(std::time::Duration::from_millis(500));
            continue;
        }
        let connected = unsafe { ConnectNamedPipe(h, None) }.is_ok()
            || unsafe { windows::Win32::Foundation::GetLastError() }
                == windows::Win32::Foundation::ERROR_PIPE_CONNECTED;
        if connected {
            let mut client_pid = 0u32;
            let _ = unsafe { GetNamedPipeClientProcessId(h, &mut client_pid) };
            let acc = crate::shell_ipc::read_client(h, MAX_ISLAND_LINE_BYTES * 2, crate::shell_ipc::CLIENT_MS);
            // Who sends: known by its file, and may be switched off (addons.rs).
            let who = crate::addons::admit(client_pid, crate::addons::Place::Notch);
            if let (Some(_), Ok(text)) = (&who, std::str::from_utf8(&acc)) {
                for line in text.lines() {
                    if let (Some(id), Some(p)) = (json_get_str(line, "id"), &who) {
                        with_state(|st| st.owners.insert(id, p.path.clone()));
                    }
                    ingest_line(line, client_pid);
                }
            }
            let _ = unsafe { DisconnectNamedPipe(h) };
        }
        let _ = unsafe { CloseHandle(h) };
    }
}

/// Inspect a ConsentStore category (`webcam` or `microphone`) for any active consumer
/// where `LastUsedTimeStart > 0 && LastUsedTimeStop == 0`.
fn consent_category_in_use(category: &str) -> bool {
    let root_path = format!(
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{category}"
    );
    check_consent_key_recursive(&root_path, 0)
}

fn read_reg_qword(hk: HKEY, name: PCWSTR) -> Option<u64> {
    let mut ty = windows::Win32::System::Registry::REG_VALUE_TYPE(0);
    let mut val = 0u64;
    let mut cb = std::mem::size_of::<u64>() as u32;
    let ok = unsafe {
        RegQueryValueExW(hk, name, None, Some(&mut ty), Some(&mut val as *mut u64 as *mut u8), Some(&mut cb))
    };
    if ok.is_ok() && ty == REG_QWORD && cb == 8 {
        Some(val)
    } else {
        None
    }
}

fn check_consent_key_recursive(subpath: &str, depth: u8) -> bool {
    if depth > 2 {
        return false;
    }
    let sub_w = to_wide_z(subpath);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&sub_w), Some(0), KEY_READ, &mut hk) }.is_err() {
        return false;
    }
    let start_w = to_wide_z("LastUsedTimeStart");
    let stop_w = to_wide_z("LastUsedTimeStop");
    if let (Some(st), Some(sp)) = (read_reg_qword(hk, pcw(&start_w)), read_reg_qword(hk, pcw(&stop_w))) {
        if st > 0 && sp == 0 {
            let _ = unsafe { RegCloseKey(hk) };
            return true;
        }
    }
    let mut idx = 0u32;
    let mut active = false;
    let mut name_buf = [0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(hk, idx, Some(windows::core::PWSTR(name_buf.as_mut_ptr())), &mut name_len, None, None, None, None)
        };
        if rc.is_err() {
            break;
        }
        idx += 1;
        let child = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let next = format!(r"{subpath}\{child}");
        if check_consent_key_recursive(&next, depth + 1) {
            active = true;
            break;
        }
    }
    let _ = unsafe { RegCloseKey(hk) };
    active
}

/// Event-driven registry watcher for Camera & Microphone access (~0% idle CPU via RegNotifyChangeKeyValue).
fn privacy_watch_loop() {
    let base = to_wide_z(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore");
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&base), Some(0), KEY_NOTIFY | KEY_READ, &mut hk) }.is_err() {
        return;
    }
    let mut prev_cam = consent_category_in_use("webcam");
    let mut prev_mic = consent_category_in_use("microphone");
    CAM_ACTIVE.store(prev_cam, Ordering::Relaxed);
    MIC_ACTIVE.store(prev_mic, Ordering::Relaxed);

    loop {
        let rc = unsafe {
            RegNotifyChangeKeyValue(
                hk,
                true,
                REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME,
                None,
                false,
            )
        };
        if rc.is_err() {
            break;
        }
        let cam = consent_category_in_use("webcam");
        let mic = consent_category_in_use("microphone");
        CAM_ACTIVE.store(cam, Ordering::Relaxed);
        MIC_ACTIVE.store(mic, Ordering::Relaxed);

        if (cam && !prev_cam) || (mic && !prev_mic) {
            let (msg, glyph) = match (cam, mic) {
                (true, true) => ("Camera & Microphone in use", 0xE722u16),
                (true, false) => ("Camera in use", 0xE722u16),
                (false, true) => ("Microphone in use", 0xE720u16),
                _ => ("", 0),
            };
            if !msg.is_empty() {
                with_state(|st| {
                    if st.pending_alerts.len() < 8 {
                        st.pending_alerts.push((msg.to_string(), glyph, true, 3200));
                    }
                });
                post_ui_update();
            }
        }
        prev_cam = cam;
        prev_mic = mic;
    }
    let _ = unsafe { RegCloseKey(hk) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_json_extractor_handles_valid_and_malformed_inputs() {
        let valid = r#"{"v":2,"op":"upsert","id":"job-1","title":"Build \"OK\"","progress":0.75,"ttl_ms":4000}"#;
        assert_eq!(json_get_str(valid, "op").as_deref(), Some("upsert"));
        assert_eq!(json_get_str(valid, "title").as_deref(), Some("Build \"OK\""));
        assert!((json_get_num(valid, "progress").unwrap() - 0.75).abs() < 1e-6);
        assert_eq!(json_get_num(valid, "ttl_ms"), Some(4000.0));

        // Adversarial / truncated inputs must never panic.
        let deep = "[".repeat(4096) + "\"op\":\"upsert\"" + &"]".repeat(4096);
        let _ = json_get_str(&deep, "op");
        assert_eq!(json_get_str(r#"{"op":"unterminated"#, "op"), None);
        assert_eq!(json_get_num(r#"{"progress":not_a_number}"#, "progress"), None);

        // IPC v2 actions array extraction.
        let with_actions = r#"{"v":2,"op":"upsert","id":"dl-1","actions":[{"id":"pause","label":"Pause"},{"id":"cancel","label":"Cancel"}]}"#;
        let acts = json_get_actions(with_actions);
        assert_eq!(acts.len(), 2);
        assert_eq!(acts[0].id, "pause");
        assert_eq!(acts[0].label, "Pause");
        assert_eq!(acts[1].id, "cancel");
        assert_eq!(acts[1].label, "Cancel");
    }
}
