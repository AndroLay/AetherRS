//! What a notification is called and when it came, in words.

use super::state::NotifRecord;
use super::tick;

/// Convert Unix epoch milliseconds into Windows FILETIME (100ns UTC ticks since 1601-01-01) and local stamp.
pub(super) fn epoch_ms_to_stamp(epoch_ms: i64) -> String {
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
pub(super) fn filetime_to_stamp(universal_100ns: i64) -> String {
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

/// The notifications of one program.
pub struct NotifGroup<'a> {
    pub key: String,
    pub nl_source: bool,
    pub items: Vec<&'a NotifRecord>,
}

/// Together per program: the newest group first, and in each the newest message first.
pub fn notif_groups(all: &[NotifRecord]) -> Vec<NotifGroup<'_>> {
    let mut groups: Vec<NotifGroup> = Vec::new();
    for n in all {
        let key = notif_group_key(n);
        if let Some(g) = groups.iter_mut().find(|g| g.key.eq_ignore_ascii_case(&key)) {
            g.items.push(n);
            g.nl_source |= n.nl_source;
        } else {
            groups.push(NotifGroup { key, nl_source: n.nl_source, items: vec![n] });
        }
    }
    groups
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
