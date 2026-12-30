//! The thread `w12-notif`: reads the toasts of Windows and passes new ones on.

use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::Ordering;

use windows::core::HSTRING;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationBinding, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{WaitForMultipleObjects, WaitForSingleObject};

use super::banners::{suppress_banner, suppress_existing};
use super::labels::{clean_source_label, filetime_to_stamp};
use super::messages::poll_nectarlink_history;
use super::state::*;
use super::{post, tick, wake, HISTORY, NEXT_NOTIF_ID, ONLY, PENDING_WIN_REMOVE, QUEUE, RUNNING, WAKE};
use crate::log::log;
use crate::wide::{pcw, to_wide_z};

pub(super) fn worker_main() {
    // SAFETY: COM per thread; CoUninitialize is called only when CoInitializeEx succeeds.
    let com_own = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    run();
    if com_own {
        // SAFETY: pairs with successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    RUNNING.store(false, Ordering::SeqCst);
}

/// Safety net: the whole list is read at least this often.
const FULL_READ_EVERY_MS: u64 = 120_000;

fn run() {
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(e) => {
            log(&format!("notif: UserNotificationListener failed hr=0x{:08X}", e.code().0 as u32));
            return;
        }
    };
    let mut access = listener.GetAccessStatus().unwrap_or(UserNotificationListenerAccessStatus::Unspecified);
    if access != UserNotificationListenerAccessStatus::Allowed {
        access = listener
            .RequestAccessAsync()
            .and_then(|op| op.get())
            .unwrap_or(UserNotificationListenerAccessStatus::Denied);
    }
    if access != UserNotificationListenerAccessStatus::Allowed {
        log(&format!("notif: access denied ({})", access.0));
        return;
    }
    let tok = listener
        .NotificationChanged(&TypedEventHandler::new(|_, _| {
            wake();
            Ok(())
        }))
        .ok();
    let chg = if tok.is_some() { None } else { notif_db_watch() };
    let poll_ms: u32 = if tok.is_some() { 5_000 } else { 2_000 };
    log(&format!(
        "notif: listener ready (events={}, watching-db={}, notchonly={})",
        tok.is_some(),
        chg.is_some(),
        ONLY.load(Ordering::SeqCst)
    ));
    if ONLY.load(Ordering::SeqCst) {
        suppress_existing();
    }
    let mut seen: HashSet<u32> = HashSet::new();
    // Remember recently seen Windows toast IDs even across transient empty snapshots
    // (e.g., Action Center reconnect or sleep/wake) so historical toasts never replay with sound.
    let mut seen_ring: VecDeque<u32> = VecDeque::with_capacity(512);
    let mut seen_nl_keys: HashSet<String> = HashSet::new();
    let mut nl_stamp: (u64, u64) = (0, 0);
    let mut first = true;
    let mut logged = 0u32;
    let mut last_read: u64;
    let mut idle_wakes = 0u32;
    // Without the event every write to the database would mean a full read, and a full read writes to it again.
    let probe = if tok.is_some() { None } else { crate::notif_db::ToastProbe::open_system() };
    let mut last_stamp: Option<crate::notif_db::Stamp> = None;
    let mut last_full = 0u64;
    let mut again = false;
    loop {
        let mut full = first;
        // Drain any user-dismissed Windows notification IDs cleanly from Action Center too.
        if let Ok(mut rem) = PENDING_WIN_REMOVE.lock() {
            if !rem.is_empty() {
                full = true;
                for wid in rem.drain(..) {
                    let _ = listener.RemoveNotification(wid);
                }
            }
        }
        // Taken before the read: a toast that arrives during it changes the next stamp.
        let stamp = probe.as_ref().and_then(|p| p.stamp());
        full |= stamp.is_none() || stamp != last_stamp || tick().saturating_sub(last_full) > FULL_READ_EVERY_MS;
        let newer = matches!((stamp, last_stamp), (Some(a), Some(b)) if a.0 > b.0 || a.1 > b.1);
        last_stamp = stamp;
        let list = full.then(|| listener.GetNotificationsAsync(NotificationKinds::Toast).and_then(|op| op.get()));
        last_read = tick();
        if full {
            last_full = last_read;
        }
        let failed = matches!(list, Some(Err(_)));
        let mut fresh: Vec<NtNotif> = Vec::new();
        if let Some(Ok(v)) = list {
            let n = v.Size().unwrap_or(0);
            let mut now_ids: HashSet<u32> = HashSet::with_capacity(n as usize);
            for i in 0..n {
                let Ok(un) = v.GetAt(i) else { continue };
                let Ok(id) = un.Id() else { continue };
                now_ids.insert(id);
                if seen.contains(&id) {
                    continue;
                }
                if seen.insert(id) {
                    seen_ring.push_back(id);
                    while seen_ring.len() > 512 {
                        if let Some(old_id) = seen_ring.pop_front() {
                            if !now_ids.contains(&old_id) {
                                seen.remove(&old_id);
                            }
                        }
                    }
                }
                if !first {
                    if let Some(item) = read(&un) {
                        fresh.push(item);
                    }
                } else if let Some(item) = read(&un) {
                    // Seed existing Windows toasts silently into shared history (no banner/chime) so
                    // Notification Center & Notch immediately show prior notifications with their timestamps!
                    if let Ok(mut hist) = HISTORY.lock() {
                        if hist.len() < MAX_HISTORY {
                            let nl = item.source.eq_ignore_ascii_case("nectarlink")
                                || item.aumid.to_ascii_lowercase().contains("nectarlink");
                            let src = clean_source_label(&item.app, &item.aumid, &item.source);
                            hist.push_back(NotifRecord {
                                id: NEXT_NOTIF_ID.fetch_add(1, Ordering::Relaxed),
                                win_id: id,
                                app: item.app,
                                source: src,
                                title: item.title,
                                body: item.body,
                                aumid: item.aumid,
                                key: item.key,
                                time: item.time,
                                tick_ms: 0,
                                nl_source: nl,
                            });
                        }
                    }
                }
            }
            // Keep `seen` monotonic across transient empty lists so prior toasts never re-fire.
            if !now_ids.is_empty() {
                for id in now_ids {
                    if seen.insert(id) {
                        seen_ring.push_back(id);
                    }
                }
            }
        }
        // The database has a newer toast than the list: look once more on the next round.
        if failed || (newer && fresh.is_empty() && !again) {
            last_stamp = None;
            again = !failed;
        } else {
            again = false;
        }
        // Sync NectarLink phone notification history cleanly (bounded head read, mtime-gated, 0% idle CPU).
        poll_nectarlink_history(first, &mut nl_stamp, &mut seen_nl_keys, &mut fresh);
        first = false;
        idle_wakes = if fresh.is_empty() { idle_wakes.saturating_add(1) } else { 0 };
        if !fresh.is_empty() {
            for it in &fresh {
                if ONLY.load(Ordering::SeqCst) && !it.aumid.is_empty() {
                    suppress_banner(&it.aumid);
                }
                if logged < 200 {
                    logged += 1;
                    log(&format!(
                        "notif: new src={} app={} title_len={} body_len={}",
                        it.source,
                        it.app,
                        it.title.chars().count(),
                        it.body.chars().count()
                    ));
                }
            }
            if let Ok(mut q) = QUEUE.lock() {
                q.extend(fresh);
                while q.len() > 24 {
                    q.pop_front();
                }
            }
            post();
        }
        let h = WAKE.load(Ordering::SeqCst);
        if let (Some(c), true) = (chg, h != 0) {
            // Without events: wait until the notification database changes (a new toast writes to -wal at once), with
            // a safety net of 5 s (which also syncs NectarLink).
            let hs = [HANDLE(h as *mut c_void), c];
            // SAFETY: both handles are valid as long as the process lives (the worker's loop never ends).
            let r = unsafe { WaitForMultipleObjects(&hs, false, 5_000) };
            if r.0 == WAIT_OBJECT_0.0 + 1 {
                // SAFETY: c comes from FindFirstChangeNotificationW.
                let _ = unsafe { FindNextChangeNotification(c) };
                // One toast means several writes in a row, and other programs can write to the database dozens of
                // times per second (progress toasts), so the pause between reads adapts: 1 s, or 3 s after 5 reads
                // without a new notification. With ToastProbe a check is almost free, so a new toast shows without
                // that long pause.
                let gap: u64 = if last_stamp.is_some() { 300 } else if idle_wakes >= 5 { 3000 } else { 1000 };
                let since = tick().saturating_sub(last_read);
                let pause = if since < gap { gap - since } else { 250 };
                std::thread::sleep(std::time::Duration::from_millis(pause.max(250)));
                // SAFETY: as above; takes the signals of the writes during the pause.
                if unsafe { WaitForSingleObject(c, 0) } == WAIT_OBJECT_0 {
                    let _ = unsafe { FindNextChangeNotification(c) };
                }
            }
        } else if h != 0 {
            // SAFETY: the event is valid as long as the process lives.
            let _ = unsafe { WaitForSingleObject(HANDLE(h as *mut c_void), poll_ms) };
        } else {
            std::thread::sleep(std::time::Duration::from_millis(poll_ms as u64));
        }
    }
}

/// A change handle for the folder of Windows' notification database (%LOCALAPPDATA%\Microsoft\Windows\Notifications).
/// Used when NotificationChanged isn't available (a process without a package), instead of polling every 2 s.
fn notif_db_watch() -> Option<HANDLE> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    let dir = to_wide_z(&format!(r"{}\Microsoft\Windows\Notifications", base));
    // SAFETY: dir is a UTF-16 string with NUL that lives during the call.
    let h = unsafe {
        FindFirstChangeNotificationW(pcw(&dir), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE)
    }
    .ok()?;
    if h.is_invalid() {
        return None;
    }
    Some(h)
}

/// Adds the text of one toast binding (without duplicates or line breaks).
fn push_texts(b: &NotificationBinding, texts: &mut Vec<String>) {
    let Ok(els) = b.GetTextElements() else { return };
    for i in 0..els.Size().unwrap_or(0) {
        if let Ok(t) = els.GetAt(i).and_then(|e| e.Text()) {
            let s = t.to_string().replace(['\r', '\n'], " ").trim().to_string();
            if !s.is_empty() && !texts.contains(&s) {
                texts.push(s);
            }
        }
    }
}

pub(super) fn read(un: &UserNotification) -> Option<NtNotif> {
    let (mut app, aumid) = match un.AppInfo() {
        Ok(ai) => (
            ai.DisplayInfo().and_then(|d| d.DisplayName()).map(|h| h.to_string()).unwrap_or_default(),
            ai.AppUserModelId().map(|h| h.to_string()).unwrap_or_default(),
        ),
        Err(_) => (String::new(), String::new()),
    };
    let mut texts: Vec<String> = Vec::new();
    if let Ok(vis) = un.Notification().and_then(|n| n.Visual()) {
        // Every binding, not only ToastGeneric: some apps (e.g. WhatsApp) put the message in another one.
        if let Ok(binds) = vis.Bindings() {
            for i in 0..binds.Size().unwrap_or(0) {
                if let Ok(b) = binds.GetAt(i) {
                    push_texts(&b, &mut texts);
                }
            }
        }
        if texts.is_empty() {
            if let Ok(b) = vis.GetBinding(&KnownNotificationBindings::ToastGeneric().unwrap_or_else(|_| HSTRING::from("ToastGeneric"))) {
                push_texts(&b, &mut texts);
            }
        }
    }
    if texts.is_empty() && app.is_empty() {
        return None;
    }
    let is_nl = aumid.to_ascii_lowercase().contains("nectarlink") || app.to_ascii_lowercase().contains("nectarlink");
    let source = if is_nl {
        "NectarLink".to_string()
    } else {
        clean_source_label(&app, &aumid, "")
    };
    let (mut title, mut body) = if is_nl && texts.len() >= 3 && texts[0].chars().count() <= 28 {
        app = texts[0].clone();
        (texts[1].clone(), texts[2..].join(" \u{00B7} "))
    } else {
        (
            texts.first().cloned().unwrap_or_default(),
            if texts.len() > 1 { texts[1..].join(" \u{00B7} ") } else { String::new() },
        )
    };
    // If NectarLink packs "AppName · Title" or "AppName: Title" into the title line, surface the phone app cleanly.
    if is_nl && app.eq_ignore_ascii_case("nectarlink") {
        for sep in [" \u{00B7} ", " - ", ": "] {
            if let Some((left, right)) = title.split_once(sep) {
                let l = left.trim();
                let r = right.trim();
                if !l.is_empty() && l.chars().count() <= 24 && !r.is_empty() {
                    app = l.to_string();
                    title = r.to_string();
                    break;
                }
            }
        }
    }
    if body.is_empty() && texts.len() > 1 {
        body = texts[1..].join(" \u{00B7} ");
    }
    let time = un
        .CreationTime()
        .map(|dt| filetime_to_stamp(dt.UniversalTime))
        .unwrap_or_else(|_| filetime_to_stamp(0));
    Some(NtNotif {
        app,
        source,
        title: title.chars().take(160).collect(),
        body: body.chars().take(480).collect(),
        aumid,
        key: String::new(),
        time,
        t: tick(),
    })
}
