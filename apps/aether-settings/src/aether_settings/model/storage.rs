//! Unified Storage & Disk Cleanup state for Settings > System > Storage & Disk Cleanup.
//! All scanning and cleanup runs on a background thread (never blocks the UI thread) and delegates
//! strictly to `aether_shell_core::files::cleanup_scan` (which enforces `is_protected_root` and reports real freed/skipped counts).

use aether_core::few::SortFew;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use aether_shell_core::files::cleanup_scan::{
    clean_selected, CleanCategory, CleanReport, DriveInfo, fmt_bytes, list_drives, scan_categories, scan_storage,
    StorageBucket,
};

#[derive(Clone, Default)]
pub struct StorageState {
    pub drives: Vec<DriveInfo>,
    pub drive_idx: usize,
    pub categories: Vec<CleanCategory>,
    pub buckets: Vec<StorageBucket>,
    pub top_apps: Vec<(String, u64)>,
    pub scanned: bool,
    pub scanning: bool,
    pub cleaning: bool,
    pub last_report: Option<CleanReport>,
}

static STATE: Mutex<StorageState> = Mutex::new(StorageState {
    drives: Vec::new(),
    drive_idx: 0,
    categories: Vec::new(),
    buckets: Vec::new(),
    top_apps: Vec::new(),
    scanned: false,
    scanning: false,
    cleaning: false,
    last_report: None,
});
static BUSY: AtomicBool = AtomicBool::new(false);
static VERSION: AtomicU64 = AtomicU64::new(0);

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

pub fn snapshot() -> StorageState {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Ensure the drive list is populated once without blocking on full folder walks.
pub fn ensure_drives() {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.drives.is_empty() {
        g.drives = list_drives();
        if g.drive_idx >= g.drives.len() {
            g.drive_idx = 0;
        }
        VERSION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Cycle to the next detected drive and trigger a fresh scan.
pub fn next_drive() -> String {
    let label = {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if g.drives.is_empty() {
            g.drives = list_drives();
        }
        if g.drives.is_empty() {
            return "No fixed or removable drives found".into();
        }
        g.drive_idx = (g.drive_idx + 1) % g.drives.len();
        g.scanned = false;
        g.last_report = None;
        let d = &g.drives[g.drive_idx];
        format_drive_line(d)
    };
    VERSION.fetch_add(1, Ordering::Relaxed);
    scan_async();
    format!("Drive: {label}")
}

/// Trigger a background scan of the active drive's storage buckets, cleanup categories, and app sizes.
pub fn scan_async() {
    ensure_drives();
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let drive = {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        g.scanning = true;
        g.drives.get(g.drive_idx).cloned()
    };
    VERSION.fetch_add(1, Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("settings-storage-scan".into()).spawn(move || {
        let drives = list_drives();
        let active = drive.or_else(|| drives.first().cloned());
        if let Some(d) = active {
            let mut cats = scan_categories(&d.root, None);
            // Preserve user's previous check state per category id if rescanned.
            {
                let prev = STATE.lock().unwrap_or_else(|e| e.into_inner());
                for c in &mut cats {
                    if let Some(old) = prev.categories.iter().find(|o| o.id == c.id) {
                        c.checked = old.checked;
                    }
                }
            }
            let temp_bytes: u64 = cats.iter().map(|c| c.bytes).sum();
            let buckets = scan_storage(&d, temp_bytes);
            let mut top_apps: Vec<(String, u64)> = crate::updates::installed::list()
                .map(|apps| {
                    apps.iter()
                        .filter(|a| a.size > 0)
                        .map(|a| (a.name.clone(), u64::from(a.size).saturating_mul(1024)))
                        .collect()
                })
                .unwrap_or_default();
            top_apps.sort_few_by(|a, b| b.1.cmp(&a.1));
            top_apps.truncate(6);

            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.drives = drives;
            if let Some(idx) = g.drives.iter().position(|x| x.root.eq_ignore_ascii_case(&d.root)) {
                g.drive_idx = idx;
            }
            g.categories = cats;
            g.buckets = buckets;
            g.top_apps = top_apps;
            g.scanned = true;
            g.scanning = false;
        } else {
            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.scanning = false;
        }
        VERSION.fetch_add(1, Ordering::Relaxed);
        BUSY.store(false, Ordering::Release);
    });
}

/// Toggle whether a cleanup category is included in the next cleanup run.
pub fn toggle_category(id: &str) -> Option<(String, bool)> {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let cat = g.categories.iter_mut().find(|c| c.id == id)?;
    cat.checked = !cat.checked;
    let out = (cat.name.to_string(), cat.checked);
    VERSION.fetch_add(1, Ordering::Relaxed);
    Some(out)
}

/// Summary of currently selected categories for the confirmation dialog (preview before deletion).
pub fn preview_selected() -> Option<(usize, u64, u64, String)> {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let selected: Vec<&CleanCategory> = g.categories.iter().filter(|c| c.checked).collect();
    if selected.is_empty() {
        return None;
    }
    let total_bytes: u64 = selected.iter().map(|c| c.bytes).sum();
    let total_files: u64 = selected.iter().map(|c| c.files).sum();
    let lines: Vec<String> = selected
        .iter()
        .map(|c| format!("\u{2022} {}: {} ({} files)", c.name, fmt_bytes(c.bytes), c.files))
        .collect();
    Some((selected.len(), total_bytes, total_files, lines.join("\n")))
}

/// Execute cleanup of currently checked categories on a background thread (call only after user confirmation).
pub fn clean_confirmed_async() -> bool {
    if BUSY.swap(true, Ordering::AcqRel) {
        return false;
    }
    let cats = {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if g.categories.iter().all(|c| !c.checked) {
            BUSY.store(false, Ordering::Release);
            return false;
        }
        g.cleaning = true;
        g.categories.clone()
    };
    VERSION.fetch_add(1, Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("settings-storage-clean".into()).spawn(move || {
        let rep = clean_selected(&cats, false);
        let drives = list_drives();
        let active_root = {
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            g.drives.get(g.drive_idx).map(|d| d.root.clone()).unwrap_or_else(|| "C:\\".into())
        };
        let mut refreshed = scan_categories(&active_root, None);
        {
            let prev = STATE.lock().unwrap_or_else(|e| e.into_inner());
            for c in &mut refreshed {
                if let Some(old) = prev.categories.iter().find(|o| o.id == c.id) {
                    c.checked = old.checked;
                }
            }
        }
        let temp_bytes: u64 = refreshed.iter().map(|c| c.bytes).sum();
        let buckets = drives
            .iter()
            .find(|d| d.root.eq_ignore_ascii_case(&active_root))
            .map(|d| scan_storage(d, temp_bytes))
            .unwrap_or_default();

        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        g.drives = drives;
        g.categories = refreshed;
        if !buckets.is_empty() {
            g.buckets = buckets;
        }
        g.last_report = Some(rep);
        g.cleaning = false;
        VERSION.fetch_add(1, Ordering::Relaxed);
        BUSY.store(false, Ordering::Release);
    });
    true
}

pub fn format_drive_line(d: &DriveInfo) -> String {
    let used = d.used();
    let pct = if d.total > 0 { (used as f64 / d.total as f64) * 100.0 } else { 0.0 };
    if d.label.is_empty() {
        format!("{} \u{2014} {} used of {} ({:.0}%), {} free", d.root, fmt_bytes(used), fmt_bytes(d.total), pct, fmt_bytes(d.free))
    } else {
        format!("{} ({}) \u{2014} {} used of {} ({:.0}%), {} free", d.root, d.label, fmt_bytes(used), fmt_bytes(d.total), pct, fmt_bytes(d.free))
    }
}

pub fn overview_drive_text() -> String {
    ensure_drives();
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(d) = g.drives.get(g.drive_idx) else {
        return "No fixed or removable drives detected".into();
    };
    let extra = if g.drives.len() > 1 {
        format!(" \u{00B7} Click to switch drive ({}/{})", g.drive_idx + 1, g.drives.len())
    } else {
        String::new()
    };
    format!("{}{}", format_drive_line(d), extra)
}

pub fn buckets_summary_text() -> String {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.scanning {
        return "Scanning folders and categories\u{2026}".into();
    }
    if g.buckets.is_empty() {
        return "Click Scan storage now to measure Downloads, Documents, AppData, and Temporary files".into();
    }
    g.buckets
        .iter()
        .take(5)
        .map(|b| format!("{}: {}", b.name, fmt_bytes(b.bytes)))
        .collect::<Vec<_>>()
        .join(" \u{00B7} ")
}

pub fn apps_summary_text() -> String {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.top_apps.is_empty() {
        if crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
            return "Measuring installed application sizes\u{2026}".into();
        }
        return "Click to open Installed apps for full per-application sizes".into();
    }
    g.top_apps
        .iter()
        .take(4)
        .map(|(n, b)| format!("{n}: {}", fmt_bytes(*b)))
        .collect::<Vec<_>>()
        .join(" \u{00B7} ")
}

pub fn clean_button_text() -> String {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.cleaning {
        return "Cleaning selected temporary files\u{2026}".into();
    }
    if let Some(rep) = &g.last_report {
        let skipped = if rep.skipped_files > 0 {
            format!(", {} in-use/locked skipped", rep.skipped_files)
        } else {
            String::new()
        };
        return format!(
            "Last cleanup freed {} ({} files deleted{}). Click to preview and clean again",
            fmt_bytes(rep.freed_bytes),
            rep.deleted_files,
            skipped
        );
    }
    if !g.scanned {
        return "Scan storage first to preview reclaimable space before deleting".into();
    }
    let sel_bytes: u64 = g.categories.iter().filter(|c| c.checked).map(|c| c.bytes).sum();
    let sel_files: u64 = g.categories.iter().filter(|c| c.checked).map(|c| c.files).sum();
    let sel_count = g.categories.iter().filter(|c| c.checked).count();
    if sel_count == 0 {
        "Select at least one cleanup category above".into()
    } else {
        format!("Estimated reclaimable: {} across {} files in {} categories (asks before deleting)", fmt_bytes(sel_bytes), sel_files, sel_count)
    }
}

pub fn category_row_text(id: &str) -> String {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.scanning {
        return "Scanning\u{2026}".into();
    }
    let Some(c) = g.categories.iter().find(|c| c.id == id) else {
        return "Not present on the selected drive".into();
    };
    let mark = if c.checked { "[Selected]" } else { "[Skipped]" };
    let admin = if c.needs_admin { " \u{00B7} admin" } else { "" };
    format!("{mark} {} ({} files){admin} \u{2014} {}", fmt_bytes(c.bytes), c.files, c.desc)
}

#[cfg(test)]
mod tests {
    use super::format_drive_line;
    use aether_shell_core::files::cleanup_scan::DriveInfo;

    #[test]
    fn format_drive_line_reports_real_used_and_free() {
        let d = DriveInfo {
            root: "C:\\".into(),
            label: "Windows".into(),
            total: 100 * 1024 * 1024 * 1024,
            free: 25 * 1024 * 1024 * 1024,
        };
        let s = format_drive_line(&d);
        assert!(s.contains("C:\\ (Windows)"));
        assert!(s.contains("75%"));
        assert!(s.contains("25.0 GB free"));
    }
}
