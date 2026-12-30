//! Fetching, on threads of their own: the calendars, signing in through the browser, and signing out.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use crate::win::MSG;
use super::{
    ACCOUNT_CACHE, CalProvider, ConnectedProviders, STORE, load_settings, notify_cal_ui,
    today_and_min,
};
use super::files::*;
use aether_shell_core::agenda::linked::{load_accounts, save_accounts, ACCOUNTS};
use super::store::merged;

static SIGNIN_GEN: AtomicU64 = AtomicU64::new(0);
static SIGNING_IN: AtomicBool = AtomicBool::new(false);

fn compute_providers(dir: &std::path::Path, feeds: &[String]) -> ConnectedProviders {
    let mut cp = ConnectedProviders::default();
    for a in aether_shell_core::agenda::cal_oauth::load_accounts(dir) {
        match a.provider {
            CalProvider::Google => cp.google = true,
            CalProvider::Microsoft => cp.outlook = true,
            CalProvider::ICloud => cp.icloud = true,
            CalProvider::Other => cp.other = true,
        }
    }
    for f in feeds {
        match aether_shell_core::agenda::cal_oauth::classify_feed_provider(f) {
            CalProvider::Google => cp.google = true,
            CalProvider::Microsoft => cp.outlook = true,
            CalProvider::ICloud => cp.icloud = true,
            CalProvider::Other => cp.other = true,
        }
    }
    cp
}

/// Load the events of the last sync from disk inside `dir` (fast, no network, no global shell state).
pub fn load_cached_in(dir: &std::path::Path) {
    let feed_path = dir.join("calendars.txt");
    let feeds = read_feeds(&feed_path);
    let oauth_accts: Vec<String> = aether_shell_core::agenda::cal_oauth::load_accounts(dir)
        .into_iter()
        .map(|a| if a.email.is_empty() { a.provider.label().to_string() } else { a.email })
        .collect();
    let providers = compute_providers(dir, &feeds);
    let cached_ics = if !feeds.is_empty() {
        std::fs::read_to_string(dir.join("cal_cache.ics")).ok().into_iter().collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let cached_oauth = if !oauth_accts.is_empty() {
        load_accounts(&dir.join(ACCOUNTS))
    } else {
        Vec::new()
    };
    if !feeds.is_empty() || !oauth_accts.is_empty() {
        let found = merged(&cached_ics, cached_oauth, feeds.len(), oauth_accts, providers);
        if let Ok(mut s) = STORE.lock() {
            let now = s.signed_out;
            s.put(now, found);
        }
    }
}

/// Load the events of the last sync from disk (fast, no network).
pub fn load_cached() {
    load_cached_in(&data_dir_path());
}

/// Reads AetherRS's own calendar again.
fn read_own() {
    use aether_shell_core::agenda::Agenda;
    use super::store::{Own, OWN};
    let entries = match Agenda::here().events() {
        Ok(all) => all,
        Err(e) => return crate::log::log(&format!("calendar: the events can't be read: {e}")),
    };
    let (today, _) = today_and_min();
    // More ahead than from links: these don't come new every quarter of an hour, and somebody who plans the summer wants to see it.
    let (a, b) = (today.add_days(-31), today.add_days(400));
    let (mut events, mut own) = (Vec::new(), Vec::new());
    for mut e in entries {
        e.uid.insert_str(0, OWN);
        events.extend(aether_ical::events_of(&e, &aether_core::local_time::ahead, a, b));
        own.push(Own { uid: e.uid, before: e.reminders, focus: e.focus });
    }
    if let Ok(mut s) = STORE.lock() {
        s.own_day = today.to_epoch_days();
        s.put_own(events, own);
    }
}

/// Somebody changed AetherRS's own calendar, or a new day has begun.
pub fn own_changed() {
    let hwnd = MSG.get().0 as usize;
    aether_core::background::aside("aether-agenda", move || {
        read_own();
        notify_cal_ui(hwnd);
    });
}

/// True: this message said that Aether Calendar or another program of AetherRS changed the calendar.
pub fn heard(m: u32, wp: windows::Win32::Foundation::WPARAM) -> bool {
    use aether_shell_core::agenda::changed_message;
    // Messages with a name have numbers from here on. They are rare enough to ask for the name every time.
    if m < 0xC000 || m != changed_message() {
        return false;
    }
    if wp.0 != std::process::id() as usize {
        own_changed();
    }
    true
}

/// Load offline cached events immediately on startup, then trigger background sync.
pub fn init_and_sync() {
    load_settings();
    super::store::load_looked();
    read_own();
    load_cached();
    sync_async();
}

/// Fetch an HTTP/HTTPS iCal feed directly via WinHttp (zero `curl.exe` process spawn).
fn fetch_ics_winhttp(url: &str) -> Option<String> {
    use crate::winhttp::{winhttp_close, winhttp_connect, winhttp_open, winhttp_open_request, winhttp_read_data, winhttp_receive_response, winhttp_send_request, winhttp_set_timeouts};
    use crate::wide::{pcw, to_wide_z};
    use windows::core::{w, PCWSTR};

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const MAX_ICS_BYTES: usize = 2 * 1024 * 1024;

    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => match p.parse::<u16>() {
            Ok(port) => (h, port),
            Err(_) => (authority, if secure { 443 } else { 80 }),
        },
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }

    unsafe {
        let h_sess = winhttp_open(w!("AetherRS/1.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if h_sess.is_null() {
            return None;
        }
        let _ = winhttp_set_timeouts(h_sess, 5000, 5000, 8000, 12000);
        let host_w = to_wide_z(host);
        let h_conn = winhttp_connect(h_sess, pcw(&host_w), port, 0);
        if h_conn.is_null() {
            winhttp_close(h_sess);
            return None;
        }
        let path_w = to_wide_z(path);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let h_req = winhttp_open_request(
            h_conn,
            w!("GET"),
            pcw(&path_w),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            winhttp_close(h_conn);
            winhttp_close(h_sess);
            return None;
        }
        let mut body = Vec::new();
        let ok = winhttp_send_request(h_req, PCWSTR::null(), 0, std::ptr::null(), 0, 0, 0) != 0
            && winhttp_receive_response(h_req, std::ptr::null_mut()) != 0;
        if ok {
            let mut buf = [0u8; 8192];
            loop {
                let mut got = 0u32;
                if winhttp_read_data(h_req, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) == 0 || got == 0 {
                    break;
                }
                if body.len().saturating_add(got as usize) > MAX_ICS_BYTES {
                    break;
                }
                body.extend_from_slice(&buf[..got as usize]);
            }
        }
        winhttp_close(h_req);
        winhttp_close(h_conn);
        winhttp_close(h_sess);
        if !ok || body.is_empty() {
            return None;
        }
        String::from_utf8(body).ok()
    }
}

/// Fetch all configured OAuth accounts (Google/Microsoft) and iCal feeds on a background thread.
pub fn sync_async() {
    load_settings();
    let dir = data_dir_path();
    let feed_path = calendars_file_path();
    let feeds = read_feeds(&feed_path);
    let oauth_present = !aether_shell_core::agenda::cal_oauth::load_accounts(&dir).is_empty();
    let hwnd = MSG.get().0 as usize;
    if feeds.is_empty() && !oauth_present {
        if let Ok(mut s) = STORE.lock() {
            s.no_sources();
        }
        notify_cal_ui(hwnd);
        return;
    }
    let Some(number) = STORE.lock().ok().and_then(|mut s| s.begin()) else {
        return;
    };
    let cache_path = cache_file_path();
    let oauth_cache_path = oauth_cache_file_path();
    let (today, _) = today_and_min();
    let win_a = today.add_days(-31);
    let win_b = today.add_days(62);
    let off = aether_core::local_time::ahead(aether_core::local_time::now());

    let started = aether_core::background::aside("aether-calsync", move || {
        let mut blobs = Vec::new();
        for src in &feeds {
            if src.starts_with("https://") || src.starts_with("http://") {
                if let Some(txt) = fetch_ics_winhttp(src) {
                    if txt.contains("BEGIN:VCALENDAR") {
                        blobs.push(txt);
                    }
                }
            } else if let Ok(txt) = std::fs::read_to_string(src) {
                if txt.contains("BEGIN:VCALENDAR") {
                    blobs.push(txt);
                }
            }
        }
        if !blobs.is_empty() {
            let new = blobs.join("\r\n");
            if std::fs::read_to_string(&cache_path).ok().as_deref() != Some(new.as_str()) && std::fs::write(&cache_path, new).is_ok() {
                aether_shell_core::agenda::say_changed();
            }
        }
        let (oauth_events, oauth_labels, whole) =
            aether_shell_core::agenda::cal_oauth::fetch_all_oauth_events(&dir, win_a, win_b, off);
        if whole {
            let last_word = ACCOUNT_CACHE.lock();
            // Also when nothing is left: the last event was deleted.
            let changed = STORE.lock().is_ok_and(|s| s.signed_out == number) && save_accounts(&oauth_cache_path, &oauth_events);
            drop(last_word);
            if changed {
                aether_shell_core::agenda::say_changed();
            }
        }
        let use_oauth = if !whole && oauth_events.is_empty() {
            load_accounts(&oauth_cache_path)
        } else {
            oauth_events
        };
        let use_ics = if blobs.is_empty() && !feeds.is_empty() {
            std::fs::read_to_string(&cache_path).ok().into_iter().collect::<Vec<_>>()
        } else {
            blobs
        };
        let providers = compute_providers(&dir, &feeds);
        let found = merged(&use_ics, use_oauth, feeds.len(), oauth_labels, providers);
        let again = STORE.lock().is_ok_and(|mut s| {
            s.put(number, found);
            s.end()
        });
        notify_cal_ui(hwnd);
        if again {
            sync_async();
        }
    });
    if !started {
        if let Ok(mut s) = STORE.lock() {
            s.end();
        }
    }
}

/// Interactive browser OAuth 2.0 + PKCE sign-in for Google Calendar or Microsoft Outlook.
/// Always opens directly in the user's browser; supersedes any previous unfinished sign-in session.
pub fn sign_in_async(provider: CalProvider) {
    let my_gen = SIGNIN_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    SIGNING_IN.store(true, Ordering::Release);
    let dir = data_dir_path();
    let hwnd = MSG.get().0 as usize;
    if let Ok(mut s) = STORE.lock() {
        s.auth_status = format!("Opening {} sign-in in your browser...", provider.label());
    }
    notify_cal_ui(hwnd);

    let started = aether_core::background::aside("aether-caloauth", move || {
        let mut do_sync = false;
        let res = aether_shell_core::agenda::cal_oauth::run_browser_signin(&dir, provider, || {
            SIGNIN_GEN.load(Ordering::Acquire) != my_gen
        });
        if SIGNIN_GEN.load(Ordering::Acquire) != my_gen {
            return;
        }
        match res {
            aether_shell_core::agenda::cal_oauth::SignInResult::Ok(acct) => {
                if let Ok(mut s) = STORE.lock() {
                    s.auth_status = format!("Connected: {}", acct.email);
                }
                do_sync = true;
            }
            aether_shell_core::agenda::cal_oauth::SignInResult::IcsConnected(_) => {
                if let Ok(mut s) = STORE.lock() {
                    s.auth_status = format!("{} calendar connected!", provider.label());
                }
                do_sync = true;
            }
            aether_shell_core::agenda::cal_oauth::SignInResult::Err(msg) => {
                if let Ok(mut s) = STORE.lock() {
                    s.auth_status = format!("{} sign-in: {}", provider.label(), msg);
                }
            }
        }
        if SIGNIN_GEN.load(Ordering::Acquire) == my_gen {
            SIGNING_IN.store(false, Ordering::Release);
        }
        notify_cal_ui(hwnd);
        if do_sync {
            sync_async();
        }
    });
    if !started {
        SIGNING_IN.store(false, Ordering::Release);
        if let Ok(mut s) = STORE.lock() {
            s.auth_status.clear();
        }
        notify_cal_ui(hwnd);
    }
}

/// Sign out all connected Google/Microsoft OAuth calendar accounts and clear cached OAuth events.
pub fn sign_out_all() {
    let dir = data_dir_path();
    // The number first: a sync that is running now may not write the cache any more.
    if let Ok(mut s) = STORE.lock() {
        s.signed_out += 1;
        s.auth_status = "Signed out of calendar accounts".to_string();
    }
    let _ = aether_shell_core::agenda::cal_oauth::remove_account(&dir, None);
    {
        let _last_word = ACCOUNT_CACHE.lock();
        let _ = std::fs::remove_file(oauth_cache_file_path());
    }
    aether_shell_core::agenda::say_changed();
    sync_async();
}
