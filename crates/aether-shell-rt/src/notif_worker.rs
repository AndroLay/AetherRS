//! Windows notifications -> notch.
//! The MTA thread `w12-notif` reads toasts with `UserNotificationListener` (allowed for a process without a package).
//! NotificationChanged is tried first; when it isn't available, it polls. New notifications go to the UI thread with
//! WM_W12_NOTIF, and `notch_notify` shows them as cards.
//! "Notifications only in the notch" (`[shell] notchonly`, default 1): Windows' pop-up banners are turned off per app
//! (`ShowBanner=0` in HKCU\...\Notifications\Settings\<AUMID>). They still reach the Notification Center. The
//! original values are kept in `HKCU\Software\AetherRS\BannerBackup` (2 = there was none) and restored with
//! `notchonly=0`. Alarms and calls are left alone, so that none is missed.

use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationBinding, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{ERROR_SUCCESS, GlobalFree, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Storage::FileSystem::{
    FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::notch::{notch_notify, NtNotif};
use super::state::WM_W12_NOTIF;
use crate::log::log;
use crate::reg;
use crate::wide::{pcw, to_wide_z};

const NOTIF_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const BACKUP_KEY: &str = r"Software\AetherRS\BannerBackup";

static RUNNING: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicIsize = AtomicIsize::new(0);
static HWND_MSG: AtomicIsize = AtomicIsize::new(0);
static ONLY: AtomicBool = AtomicBool::new(true);
static ENABLED: AtomicBool = AtomicBool::new(true);

/// Uses the values of settings.ini again (called by the notch settings).
pub fn apply_settings() {
    start(HWND(HWND_MSG.load(Ordering::SeqCst) as *mut c_void));
}
static QUEUE: Mutex<VecDeque<NtNotif>> = Mutex::new(VecDeque::new());

/// Rich notification entry retained in the shared Notification Center & Notch history (RAM-only, max 50).
#[derive(Clone, Debug)]
pub struct NotifRecord {
    pub id: u64,
    pub win_id: u32,
    pub app: String,
    pub source: String,
    pub title: String,
    pub body: String,
    pub aumid: String,
    pub key: String,
    pub time: String,
    pub tick_ms: u64,
    pub nl_source: bool,
}

const MAX_HISTORY: usize = 50;
static NEXT_NOTIF_ID: AtomicU64 = AtomicU64::new(1);
static HISTORY: Mutex<VecDeque<NotifRecord>> = Mutex::new(VecDeque::new());
static DISMISSED_KEYS: LazyLock<Mutex<DismissedKeys>> = LazyLock::new(|| Mutex::new(DismissedKeys::default()));
static PENDING_WIN_REMOVE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Upper bound for remembered dismissals; the oldest entry is dropped first when full.
const MAX_DISMISSED_KEYS: usize = 512;

/// Dismissed notification keys, bounded and ordered so old entries age out first.
#[derive(Default)]
pub struct DismissedKeys {
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl DismissedKeys {
    pub fn insert(&mut self, key: String) {
        if key.is_empty() || self.set.contains(&key) {
            return;
        }
        if self.order.len() >= MAX_DISMISSED_KEYS {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
    }

    pub fn contains(&self, key: &str) -> bool {
        self.set.contains(key)
    }

    pub fn snapshot(&self) -> HashSet<String> {
        self.set.clone()
    }
}

/// Convert Unix epoch milliseconds into Windows FILETIME (100ns UTC ticks since 1601-01-01) and local stamp.
fn epoch_ms_to_stamp(epoch_ms: i64) -> String {
    if epoch_ms <= 0 {
        return filetime_to_stamp(0);
    }
    const EPOCH_DIFF_MS: i64 = 11_644_473_600_000;
    let ft_100ns = epoch_ms.saturating_add(EPOCH_DIFF_MS).saturating_mul(10_000);
    filetime_to_stamp(ft_100ns)
}

/// Format a local `SYSTEMTIME` from an earlier calendar day as `"Tue, 29 Dec"` (no noisy clock time).
fn format_day_date(st: &windows::Win32::Foundation::SYSTEMTIME) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let dow = DAYS.get(st.wDayOfWeek as usize).copied().unwrap_or("Day");
    let mon = MONTHS.get((st.wMonth as usize).saturating_sub(1)).copied().unwrap_or("");
    format!("{dow}, {} {mon}", st.wDay)
}

/// Convert Windows FILETIME (100ns UTC ticks since 1601-01-01) into a crisp local timestamp:
/// `"HH:MM"` if today, or `"Tue, 29 Dec"` if from an earlier calendar day.
fn filetime_to_stamp(universal_100ns: i64) -> String {
    if universal_100ns <= 0 {
        let lt = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        return format!("{:02}:{:02}", lt.wHour, lt.wMinute);
    }
    let u = universal_100ns as u64;
    let ft = windows::Win32::Foundation::FILETIME {
        dwLowDateTime: (u & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (u >> 32) as u32,
    };
    let mut lft = windows::Win32::Foundation::FILETIME::default();
    let mut st = windows::Win32::Foundation::SYSTEMTIME::default();
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    unsafe {
        if windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime(&ft, &mut lft).is_ok()
            && windows::Win32::System::Time::FileTimeToSystemTime(&lft, &mut st).is_ok()
        {
            if st.wYear == now.wYear && st.wMonth == now.wMonth && st.wDay == now.wDay {
                return format!("{:02}:{:02}", st.wHour, st.wMinute);
            }
            return format_day_date(&st);
        }
    }
    format!("{:02}:{:02}", now.wHour, now.wMinute)
}

/// Format relative + clock timestamp for display:
/// - Older calendar days: `"Tue, 29 Dec"` (date only, no clock time)
/// - Under 1 min: `"14:22 · now"`
/// - Under 1 hour: `"14:18 · 4m"`
/// - Earlier today: `"14:22"`
pub fn format_notif_when(time: &str, tick_ms: u64) -> String {
    // Already formatted as an earlier-day date (`"Tue, 29 Dec"`) — show date cleanly without clock time.
    if time.contains(',') {
        return time.to_string();
    }
    if tick_ms == 0 {
        return time.to_string();
    }
    let secs = tick().saturating_sub(tick_ms) / 1000;
    if secs >= 86_400 {
        // Notification sat in memory past a full day: compute its local date cleanly (`"Tue, 29 Dec"`).
        let now_ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
        let now_u = ((now_ft.dwHighDateTime as u64) << 32) | now_ft.dwLowDateTime as u64;
        let past_u = now_u.saturating_sub(secs.saturating_mul(10_000_000));
        return filetime_to_stamp(past_u as i64);
    }
    if secs < 60 {
        if time.is_empty() { "now".into() } else { format!("{time} \u{00B7} now") }
    } else if secs < 3600 {
        let m = secs / 60;
        if time.is_empty() { format!("{m}m ago") } else { format!("{time} \u{00B7} {m}m") }
    } else {
        time.to_string()
    }
}

/// Stable display & grouping key for a notification (e.g. `"WhatsApp"`, `"Discord"`, `"NectarLink"`).
pub fn notif_group_key(n: &NotifRecord) -> String {
    if !n.app.trim().is_empty() {
        return n.app.trim().to_string();
    }
    clean_source_label(&n.app, &n.aumid, &n.source)
}

/// Clean display label for a notification's source provider (`"NectarLink"`, `"Windows Security"`, etc.).
pub fn clean_source_label(app: &str, aumid: &str, source: &str) -> String {
    if !source.trim().is_empty() {
        return source.trim().to_string();
    }
    if aumid.to_ascii_lowercase().contains("nectarlink") || app.to_ascii_lowercase().contains("nectarlink") {
        return "NectarLink".to_string();
    }
    if !app.trim().is_empty() {
        return app.trim().to_string();
    }
    if !aumid.trim().is_empty() {
        let raw_leaf = aumid.rsplit(['\\', '/', '!']).next().unwrap_or(aumid).trim();
        // a path AUMID ends in ".exe": keep the file stem, not the extension
        let leaf = match raw_leaf.len().checked_sub(4) {
            Some(n) if raw_leaf.is_char_boundary(n) && raw_leaf[n..].eq_ignore_ascii_case(".exe") && n > 0 => {
                raw_leaf[..n].trim()
            }
            _ => raw_leaf.split('.').last().unwrap_or(raw_leaf).trim(),
        };
        if !leaf.is_empty() {
            return leaf.to_string();
        }
    }
    "Windows".to_string()
}

/// Return recent notifications (newest first) shared between Taskbar Notification Center and Notch.
pub fn recent_notifications() -> Vec<NotifRecord> {
    HISTORY.lock().map(|h| h.iter().cloned().collect()).unwrap_or_default()
}

/// Number of history entries, without cloning them (used by per-frame drawing).
pub fn history_len() -> usize {
    HISTORY.lock().map(|h| h.len()).unwrap_or(0)
}

/// Dismiss a single notification by its monotonic record `id` (syncs Taskbar, Notch, and Windows Action Center).
pub fn dismiss_notification(id: u64) {
    let mut removed_win_id = 0u32;
    let mut removed_key = String::new();
    if let Ok(mut h) = HISTORY.lock() {
        if let Some(rec) = h.iter().find(|r| r.id == id) {
            removed_win_id = rec.win_id;
            removed_key = rec.key.clone();
        }
        h.retain(|r| r.id != id);
    }
    if !removed_key.is_empty() {
        if let Ok(mut dk) = DISMISSED_KEYS.lock() {
            dk.insert(removed_key);
        }
    }
    if removed_win_id != 0 {
        if let Ok(mut p) = PENDING_WIN_REMOVE.lock() {
            p.push(removed_win_id);
        }
        wake();
    }
}

/// Copy a notification's readable summary (`App (Source)\nTitle\nBody`) to the Windows clipboard.
pub fn copy_notification_text(id: u64) -> bool {
    let rec = HISTORY.lock().ok().and_then(|h| h.iter().find(|r| r.id == id).cloned());
    let Some(r) = rec else {
        return false;
    };
    let mut lines: Vec<String> = Vec::new();
    let src = clean_source_label(&r.app, &r.aumid, &r.source);
    let head = if !r.app.is_empty() && !src.eq_ignore_ascii_case(&r.app) {
        format!("{} ({})", r.app, src)
    } else if !r.app.is_empty() {
        r.app.clone()
    } else {
        src
    };
    if !head.is_empty() {
        lines.push(head);
    }
    if !r.title.is_empty() {
        lines.push(r.title);
    }
    if !r.body.is_empty() {
        lines.push(r.body);
    }
    let full = lines.join("\r\n");
    if full.is_empty() {
        return false;
    }
    let wide = to_wide_z(&full);
    let bytes = wide.len() * 2;
    unsafe {
        use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
        use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
        use windows::Win32::System::Ole::CF_UNICODETEXT;
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(mem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(mem);
        let ok = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(mem.0))).is_ok();
        if !ok {
            let _ = GlobalFree(Some(mem));
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Dismiss every notification belonging to an app group (e.g. all WhatsApp notifications at once).
pub fn dismiss_notification_group(group_key: &str) {
    let mut keys = Vec::new();
    let mut win_ids = Vec::new();
    if let Ok(mut h) = HISTORY.lock() {
        h.retain(|r| {
            let same = notif_group_key(r).eq_ignore_ascii_case(group_key);
            if same {
                if !r.key.is_empty() {
                    keys.push(r.key.clone());
                }
                if r.win_id != 0 {
                    win_ids.push(r.win_id);
                }
            }
            !same
        });
    }
    if !keys.is_empty() {
        if let Ok(mut dk) = DISMISSED_KEYS.lock() {
            for k in keys {
                dk.insert(k);
            }
        }
    }
    if !win_ids.is_empty() {
        if let Ok(mut p) = PENDING_WIN_REMOVE.lock() {
            p.extend(win_ids);
        }
        wake();
    }
}

/// Clear all notifications stored in the shared Notification Center & Notch history.
pub fn clear_notifications() {
    let mut keys = Vec::new();
    let mut win_ids = Vec::new();
    if let Ok(mut h) = HISTORY.lock() {
        for r in h.iter() {
            if !r.key.is_empty() {
                keys.push(r.key.clone());
            }
            if r.win_id != 0 {
                win_ids.push(r.win_id);
            }
        }
        h.clear();
    }
    if !keys.is_empty() {
        if let Ok(mut dk) = DISMISSED_KEYS.lock() {
            for k in keys {
                dk.insert(k);
            }
        }
    }
    if !win_ids.is_empty() {
        if let Ok(mut p) = PENDING_WIN_REMOVE.lock() {
            p.extend(win_ids);
        }
        wake();
    }
}

/// Focus or launch NectarLink Desktop (even when minimized to the system tray!).
fn launch_nectarlink() {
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
                    super::hooks::activate_window(h);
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
                super::hooks::shell_open(&cand);
                return;
            }
        }
    }
    super::hooks::shell_open("shell:AppsFolder\\Nectarlink.Desktop!Nectarlink");
}

fn exe_stem_of_pid(pid: u32) -> Option<String> {
    let hp = unsafe {
        windows::Win32::System::Threading::OpenProcess(
            windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }
    .ok()?;
    let mut pbuf = [0u16; 520];
    let mut plen = pbuf.len() as u32;
    let ok = unsafe {
        windows::Win32::System::Threading::QueryFullProcessImageNameW(
            hp,
            windows::Win32::System::Threading::PROCESS_NAME_WIN32,
            PWSTR(pbuf.as_mut_ptr()),
            &mut plen,
        )
    }
    .is_ok();
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(hp) };
    ok.then(|| {
        std::path::Path::new(&String::from_utf16_lossy(&pbuf[..plen as usize]))
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    })
}

/// Interactively focus or launch the source application of a notification.
/// Handles NectarLink desktop/tray activation, running Win32/UWP/Electron windows, Windows Security,
/// and `shell:AppsFolder\<aumid>` cleanly — never falling back to broken `ms-actioncenter:`.
pub fn open_notification_app(app: &str, aumid: &str) -> bool {
    open_notification_source(app, aumid, "")
}

/// Returns false when there is no running window and no launch target left,
/// so the caller can tell the user the app is no longer installed.
pub fn open_notification_source(app: &str, aumid: &str, source: &str) -> bool {
    // Windows Security shows its notifications under a name that can't be opened.
    if aumid.eq_ignore_ascii_case(super::defender_watch::AUMID) {
        super::hooks::shell_open("ms-settings:windowsdefender");
        return true;
    }
    if aumid == aether_core::pe_info::UPDATE_REMINDER_AUMID {
        let exe = crate::log::exe_dir().join("aethersettings.exe");
        return std::process::Command::new(exe).arg("--page=updates").spawn().is_ok();
    }
    if aumid.starts_with("AetherRS.Printer.") {
        return super::hooks::printer_click(aumid);
    }
    // Message of a tray icon: the program itself decides what a click does. When it is gone, look for it by name.
    let aumid = match super::hooks::balloon_click(aumid) {
        Some(true) => return true,
        Some(false) => "",
        None => aumid,
    };
    let is_nl = source.eq_ignore_ascii_case("nectarlink")
        || aumid.to_ascii_lowercase().contains("nectarlink")
        || app.to_ascii_lowercase().contains("nectarlink");
    if is_nl {
        launch_nectarlink();
        return true;
    }

    let app_low = app.trim().to_ascii_lowercase();
    let aumid_low = aumid.to_ascii_lowercase();
    let aumid_token = aumid
        .split(['\\', '/', '!', '_', '.'])
        .filter(|s| {
            s.len() >= 3
                && !s.eq_ignore_ascii_case("microsoft")
                && !s.eq_ignore_ascii_case("windows")
                && !s.eq_ignore_ascii_case("app")
                && !s.eq_ignore_ascii_case("exe")
        })
        .map(|s| s.to_ascii_lowercase())
        .collect::<Vec<_>>();

    // 1. Try focusing an already-running window of the notifying app (instant & works for Win32 + UWP + Electron!).
    if !app_low.is_empty() || !aumid_token.is_empty() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetTopWindow, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            ShowWindow, GW_HWNDNEXT, SW_RESTORE,
        };
        let mut h = unsafe { GetTopWindow(None) }.unwrap_or_default();
        let mut guard = 0;
        while !h.0.is_null() && guard < 256 {
            guard += 1;
            if unsafe { IsWindowVisible(h) }.as_bool() && crate::shell::core_c1::is_task_window(h) {
                let mut tbuf = [0u16; 256];
                let tn = unsafe { GetWindowTextW(h, &mut tbuf) }.max(0) as usize;
                let title_low = String::from_utf16_lossy(&tbuf[..tn.min(tbuf.len())]).to_ascii_lowercase();
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
                let exe_low = if pid != 0 { exe_stem_of_pid(pid).unwrap_or_default() } else { String::new() };

                let matched = (!app_low.is_empty()
                    && (title_low.contains(&app_low)
                        || (!exe_low.is_empty() && (exe_low.contains(&app_low) || app_low.contains(&exe_low)))))
                    || aumid_token.iter().any(|tok| {
                        (!exe_low.is_empty() && exe_low.contains(tok)) || title_low.contains(tok)
                    });
                if matched {
                    if unsafe { IsIconic(h) }.as_bool() {
                        let _ = unsafe { ShowWindow(h, SW_RESTORE) };
                    }
                    super::hooks::activate_window(h);
                    return true;
                }
            }
            h = unsafe { GetWindow(h, GW_HWNDNEXT) }.unwrap_or_default();
        }
    }

    // 2. Special Windows Security toast handler.
    if aumid_low.contains("securitycenter") || aumid_low.contains("defender") || app_low.contains("windows security") {
        super::hooks::shell_open("windowsdefender:");
        return true;
    }

    // 3. Launch via AppsFolder AUMID if available.
    if !aumid.is_empty() {
        super::hooks::shell_open(&format!("shell:AppsFolder\\{aumid}"));
        return true;
    }

    // 4. Fallback: try direct launch if app string looks like a path or URI.
    if !app.trim().is_empty() && (app.contains('\\') || app.contains(':')) {
        super::hooks::shell_open(app.trim());
        return true;
    }
    false
}

fn wake() {
    let h = WAKE.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: an event from CreateEventW that lives as long as the process.
        let _ = unsafe { SetEvent(HANDLE(h as *mut c_void)) };
    }
}

/// Starts the notification worker. Reads `[shell] notchnotif` (default 1) and `notchonly` (default 1). Safe to call
/// again: the settings are read again and the thread is only made once. Windows' banners come back when notch
/// notifications are off or `notchonly=0`, so that notifications don't disappear altogether. History file next to
/// settings.ini: keeps the notification list and dismissed keys over a restart.
const HISTORY_FILE: &str = "notif_history.txt";
const HISTORY_MAGIC: &str = "AETHERNOTIF 1";
const HISTORY_SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(3);
/// Bodies longer than this are cut on save, so one huge toast cannot bloat the file.
const HISTORY_BODY_MAX: usize = 400;
/// Larger files are treated as damaged and ignored on load.
const HISTORY_FILE_MAX: u64 = 512 * 1024;
static HIST_STARTED: AtomicBool = AtomicBool::new(false);

fn history_path() -> std::path::PathBuf {
    crate::log::exe_dir().join(HISTORY_FILE)
}

/// Escape a field so one record stays on one tab-separated line.
fn hist_esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o
}

fn hist_unesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('t') => o.push('\t'),
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some(x) => o.push(x),
            None => {}
        }
    }
    o
}

/// Records and dismissed keys read from the history file.
#[derive(Debug, Default)]
pub struct HistoryFile {
    pub records: Vec<NotifRecord>,
    pub dismissed: Vec<String>,
}

/// Serialize history (newest first) and dismissed keys. Caps the counts and cuts long bodies.
pub fn history_encode(recs: &[NotifRecord], dismissed: &[String]) -> String {
    let mut out = String::new();
    out.push_str(HISTORY_MAGIC);
    out.push('\n');
    for r in recs.iter().take(MAX_HISTORY) {
        let body: String = if r.body.chars().count() > HISTORY_BODY_MAX {
            let mut b: String = r.body.chars().take(HISTORY_BODY_MAX).collect();
            b.push_str("...");
            b
        } else {
            r.body.clone()
        };
        let fields = [
            "H".to_string(),
            r.win_id.to_string(),
            r.tick_ms.to_string(),
            (r.nl_source as u8).to_string(),
            hist_esc(&r.time),
            hist_esc(&r.app),
            hist_esc(&r.source),
            hist_esc(&r.title),
            hist_esc(&body),
            hist_esc(&r.aumid),
            hist_esc(&r.key),
        ];
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    for k in dismissed.iter().filter(|k| !k.is_empty()).take(MAX_DISMISSED_KEYS) {
        out.push_str("D\t");
        out.push_str(&hist_esc(k));
        out.push('\n');
    }
    out
}

/// Parse the history file. Damaged lines are skipped; a file without the header yields nothing.
pub fn history_parse(text: &str) -> HistoryFile {
    let mut out = HistoryFile::default();
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some(HISTORY_MAGIC) {
        return out;
    }
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first().copied() {
            Some("H") if f.len() == 11 && out.records.len() < MAX_HISTORY => {
                let (Ok(win_id), Ok(tick_ms)) = (f[1].parse::<u32>(), f[2].parse::<u64>()) else {
                    continue;
                };
                out.records.push(NotifRecord {
                    id: 0,
                    win_id,
                    app: hist_unesc(f[5]),
                    source: hist_unesc(f[6]),
                    title: hist_unesc(f[7]),
                    body: hist_unesc(f[8]),
                    aumid: hist_unesc(f[9]),
                    key: hist_unesc(f[10]),
                    time: hist_unesc(f[4]),
                    tick_ms,
                    nl_source: f[3] == "1",
                });
            }
            Some("D") if f.len() == 2 && out.dismissed.len() < MAX_DISMISSED_KEYS => {
                let k = hist_unesc(f[1]);
                if !k.is_empty() {
                    out.dismissed.push(k);
                }
            }
            _ => {}
        }
    }
    out
}

/// Write to a temporary file, then replace the target, so a crash never leaves a half-written file.
pub fn history_write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Load the saved history into memory once at startup, before the notification worker runs.
fn history_load() {
    let path = history_path();
    if std::fs::metadata(&path).map(|m| m.len() > HISTORY_FILE_MAX).unwrap_or(true) {
        return;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let file = history_parse(&String::from_utf8_lossy(&bytes));
    if let Ok(mut h) = HISTORY.lock() {
        for mut r in file.records {
            r.id = NEXT_NOTIF_ID.fetch_add(1, Ordering::Relaxed);
            h.push_back(r);
        }
    }
    if let Ok(mut dk) = DISMISSED_KEYS.lock() {
        for k in file.dismissed {
            dk.insert(k);
        }
    }
}

/// Background saver: checks every few seconds and writes only when the encoded text changed.
/// Runs off the UI thread; locks are held only while copying the data.
fn history_saver() {
    let path = history_path();
    // Only a number of what was written last, not a second copy of it.
    let number = |t: &str| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        t.hash(&mut h);
        h.finish()
    };
    let mut last = 0u64;
    loop {
        std::thread::sleep(HISTORY_SAVE_EVERY);
        let recs = recent_notifications();
        let mut dismissed: Vec<String> = DISMISSED_KEYS.lock().map(|d| d.snapshot().into_iter().collect()).unwrap_or_default();
        dismissed.sort();
        let text = history_encode(&recs, &dismissed);
        let now = number(&text);
        if now != last && history_write_atomic(&path, &text).is_ok() {
            last = now;
        }
    }
}

pub fn start(msg: HWND) {
    super::defender_watch::start();
    if msg.0.is_null() {
        return;
    }
    HWND_MSG.store(msg.0 as isize, Ordering::SeqCst);
    if !HIST_STARTED.swap(true, Ordering::SeqCst) {
        history_load();
        let _ = std::thread::Builder::new().name("notif-history".into()).stack_size(256 * 1024).spawn(history_saver);
    }
    let on = super::core_c1::ini_int("shell", "notchnotif", 1) != 0;
    // Without a notch they come as cards (`popups`), so Windows' own banners are not needed either.
    let only = super::core_c1::ini_int("shell", "notchonly", 1) != 0;
    ENABLED.store(on, Ordering::SeqCst);
    ONLY.store(only && on, Ordering::SeqCst);
    if !on || !only {
        restore_banners();
    }
    if !on {
        log("notif: turned off (notchnotif=0)");
        return;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        if only {
            suppress_existing(); // turned on again in Settings while the worker runs
        }
        return;
    }
    if WAKE.load(Ordering::SeqCst) == 0 {
        // SAFETY: an auto-reset event without a name, kept as long as the process.
        if let Ok(h) = unsafe { CreateEventW(None, false, false, PCWSTR::null()) } {
            WAKE.store(h.0 as isize, Ordering::SeqCst);
        }
    }
    let _ = std::thread::Builder::new()
        .name("w12-notif".into())
        .stack_size(512 * 1024)
        .spawn(worker_main);
}

/// UI thread (WM_W12_NOTIF): passes queued notifications to the notch and adds them to the Notification Center's
/// history.
pub fn deliver() {
    let items: Vec<NtNotif> = match QUEUE.lock() {
        Ok(mut q) => q.drain(..).collect(),
        Err(_) => return,
    };
    let lt = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let fallback_stamp = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
    let mut to_notify: Vec<NtNotif> = Vec::new();
    if let Ok(mut hist) = HISTORY.lock() {
        for n in items {
            let stamp = if n.time.is_empty() { fallback_stamp.clone() } else { n.time.clone() };
            let nl = n.source.eq_ignore_ascii_case("nectarlink")
                || n.aumid.to_ascii_lowercase().contains("nectarlink")
                || n.app.to_ascii_lowercase().contains("nectarlink");
            let source = clean_source_label(&n.app, &n.aumid, &n.source);
            // Deduplicate simultaneous NectarLink Windows toast + NectarLink history update,
            // and suppress burst re-toasts (e.g. WhatsApp/messaging apps re-emitting the same
            // toast text under fresh Windows IDs every few seconds).
            let now_tick = n.t;
            let dup = hist.iter().take(24).any(|r| {
                (!n.key.is_empty() && r.key == n.key)
                    || (r.title == n.title
                        && r.body == n.body
                        && (r.app.eq_ignore_ascii_case(&n.app) || (r.nl_source && nl)))
                    || (!n.title.is_empty()
                        && r.title == n.title
                        && r.app.eq_ignore_ascii_case(&n.app)
                        && now_tick != 0
                        && r.tick_ms != 0
                        && now_tick.saturating_sub(r.tick_ms) < 20_000)
            });
            if dup {
                continue;
            }
            hist.push_front(NotifRecord {
                id: NEXT_NOTIF_ID.fetch_add(1, Ordering::Relaxed),
                win_id: 0,
                app: n.app.clone(),
                source: source.clone(),
                title: n.title.clone(),
                body: n.body.clone(),
                aumid: n.aumid.clone(),
                key: n.key.clone(),
                time: stamp,
                tick_ms: n.t,
                nl_source: nl,
            });
            while hist.len() > MAX_HISTORY {
                hist.pop_back();
            }
            to_notify.push(n);
        }
    }
    if !ENABLED.load(Ordering::SeqCst) {
        return; // turned off in Settings; the worker stays but no card is shown
    }
    for n in to_notify {
        notch_notify(n);
    }
}

/// Whether a toast of this app has arrived within the last `within`.
pub fn heard_from(aumid: &str, within: std::time::Duration) -> bool {
    let since = tick().saturating_sub(within.as_millis() as u64);
    let queued = QUEUE.lock().is_ok_and(|q| q.iter().any(|n| n.aumid.eq_ignore_ascii_case(aumid)));
    queued || HISTORY.lock().is_ok_and(|h| h.iter().any(|n| n.tick_ms >= since && n.aumid.eq_ignore_ascii_case(aumid)))
}

/// Queue a notification that did not come from Windows' list (tray icon messages, warnings of Windows Security).
pub fn push(n: NtNotif) {
    if let Ok(mut q) = QUEUE.lock() {
        if q.len() < 32 {
            q.push_back(n);
        }
    }
    post();
}

/// Replace any existing notification sharing the same `aumid` before showing `n`, so progressive
/// device setup notices ("Setting up" -> "Ready to use" / "Needs driver") never stack.
pub fn push_replacing_aumid(n: NtNotif) {
    if !n.aumid.is_empty() {
        if let Ok(mut h) = HISTORY.lock() {
            h.retain(|r| !r.aumid.eq_ignore_ascii_case(&n.aumid));
        }
        if let Ok(mut q) = QUEUE.lock() {
            q.retain(|q_item| !q_item.aumid.eq_ignore_ascii_case(&n.aumid));
        }
    }
    push(n);
}

fn post() {
    let h = HWND_MSG.load(Ordering::SeqCst);
    if h != 0 {
        // SAFETY: the UI thread's message window; does nothing when it is gone.
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut c_void)), WM_W12_NOTIF, WPARAM(0), LPARAM(0)) };
    }
}

fn tick() -> u64 {
    // SAFETY: only reads the tick count.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

fn worker_main() {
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

fn read(un: &UserNotification) -> Option<NtNotif> {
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

fn poll_nectarlink_history(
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

/// Alarms and calls keep the Windows banner (they must not be missed during full screen).
fn keep_banner(aumid: &str) -> bool {
    let l = aumid.to_ascii_lowercase();
    l.contains("alarms") || l.contains("calling") || l.contains("windows.systemtoast.call")
}

fn suppress_banner(aumid: &str) {
    if aumid.is_empty() || keep_banner(aumid) || aumid.contains('\\') {
        return;
    }
    let key = format!(r"{}\{}", NOTIF_KEY, aumid);
    let cur = reg::get_dword(&key, "ShowBanner");
    if cur == Some(0) {
        return;
    }
    if reg::get_dword(BACKUP_KEY, aumid).is_none() {
        let _ = reg::set_dword(BACKUP_KEY, aumid, cur.unwrap_or(2));
    }
    if reg::set_dword(&key, "ShowBanner", 0) {
        log(&format!("notif: Windows banner moved to the notch for {}", aumid));
    }
}

/// The names of the subkeys of HKCU\`path`.
fn subkeys(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let w = to_wide_z(path);
    let mut k = HKEY::default();
    // SAFETY: k is closed at the end; the name buffer is local.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&w), Some(0), KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let rc = RegEnumKeyExW(k, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None);
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// The names of the values in HKCU\`path`.
fn values(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let w = to_wide_z(path);
    let mut k = HKEY::default();
    // SAFETY: k is closed at the end; the name buffer is local.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, pcw(&w), Some(0), KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let rc = RegEnumValueW(k, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None);
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            i += 1;
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// Turns off the banner of every app known to the notification settings.
fn suppress_existing() {
    let keys = subkeys(NOTIF_KEY);
    let mut n = 0;
    for k in keys {
        let key = format!(r"{}\{}", NOTIF_KEY, k);
        if reg::get_dword(&key, "ShowBanner") != Some(0) && !keep_banner(&k) {
            suppress_banner(&k);
            n += 1;
        }
    }
    log(&format!("notif: {} apps moved to the notch", n));
}

/// Restores the original ShowBanner values (called with `notchonly=0`).
pub fn restore_banners() {
    let names = values(BACKUP_KEY);
    if names.is_empty() {
        return;
    }
    let mut n = 0;
    for a in names {
        let key = format!(r"{}\{}", NOTIF_KEY, a);
        match reg::get_dword(BACKUP_KEY, &a) {
            Some(2) => {
                let _ = reg::delete_value(&key, "ShowBanner");
            }
            Some(v) => {
                let _ = reg::set_dword(&key, "ShowBanner", v);
            }
            None => {}
        }
        let _ = reg::delete_value(BACKUP_KEY, &a);
        n += 1;
    }
    log(&format!("notif: Windows banners restored for {} apps", n));
}
