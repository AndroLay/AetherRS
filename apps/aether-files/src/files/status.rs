//! What the bar at the bottom says: how many files are selected, how big they are, and how much room is left. Sizes are
//! added up on a thread that stops when something else is selected.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToStringAlloc, PropVariantToUInt32WithDefault,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;
use windows::core::HSTRING;

use aether_shell_core::media_meta::key;
use crate::files::props::{stars_of, store};
use crate::files::state::FmWin;
use crate::files::win::selection_paths;

/// Selection size result: WPARAM = generation, LPARAM = Box<SizeMsg>.
pub(crate) const MSG_SELSIZE: u32 = WM_APP + 0x50;

struct SizeMsg {
    bytes: u64,
    done: bool,
    files: u64,
    dirs: u64,
    largest: Option<(String, u64)>,
}

static GEN: AtomicU64 = AtomicU64::new(0);

/// Free space of the active folder's drive ("120 GB free"), cached per folder for 5 seconds.
pub(crate) fn free_label(w: &mut FmWin) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path = crate::files::win::fm_tab_path(w, w.tabs.active)?;
    if let Some((p, at, s)) = &w.ops.free {
        if *p == path && at.elapsed() < Duration::from_secs(5) {
            return s.clone();
        }
    }
    let mut free = 0u64;
    let is_fs = path.len() >= 2 && (path.as_bytes()[1] == b':' || path.starts_with("\\\\"));
    // SAFETY: local NUL-terminated path.
    let ok = is_fs && unsafe { GetDiskFreeSpaceExW(&HSTRING::from(path.as_str()), Some(&mut free), None, None) }.is_ok();
    let s = ok.then(|| format!("{} free", fmt_size(free)));
    w.ops.free = Some((path, Instant::now(), s.clone()));
    s
}

/// Called after the selection status is refreshed: recompute the size when the selection changed.
pub(crate) fn sel_changed(w: &mut FmWin) {
    let paths = if w.n_sel > 0 { selection_paths(w) } else { Vec::new() };
    let mut hs = DefaultHasher::new();
    paths.hash(&mut hs);
    let key = hs.finish();
    if key == w.ops.sel_key {
        return;
    }
    w.ops.sel_key = key;
    w.ops.sel_size = None;
    w.ops.sel_largest = None;
    w.ops.meta = if paths.len() == 1 { meta_label(&paths[0]) } else { None };
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    if paths.is_empty() {
        return;
    }
    let h = w.h.0 as isize;
    std::thread::spawn(move || measure(h, gen, paths));
}

/// Sizes on their way from `measure` to the frame window.
static SIZES: aether_core::sync::Mailbox<SizeMsg> = aether_core::sync::Mailbox::new();

fn post(h: isize, gen: u64, bytes: u64, done: bool, files: u64, dirs: u64, largest: Option<(String, u64)>) {
    let _ = SIZES.post_raw(h, MSG_SELSIZE, gen as usize, SizeMsg { bytes, done, files, dirs, largest });
}

/// Background thread: sum file sizes; symbolic links/junctions are not followed. Stops when the selection changes.
fn measure(h: isize, gen: u64, paths: Vec<PathBuf>) {
    let mut total = 0u64;
    let (mut files, mut dirs) = (0u64, 0u64);
    let mut stack: Vec<PathBuf> = Vec::new();
    let mut any_dir = false;
    let mut top_files = 0u64;
    let mut top_dirs = 0u64;
    let mut largest: Option<(String, u64)> = None;
    for p in paths {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => {
                any_dir = true;
                top_dirs += 1;
                stack.push(p);
            }
            Ok(m) => {
                top_files += 1;
                let sz = m.len();
                total += sz;
                if largest.as_ref().is_none_or(|(_, prev)| sz > *prev) {
                    if let Some(n) = p.file_name().map(|x| x.to_string_lossy().into_owned()) {
                        largest = Some((n, sz));
                    }
                }
            }
            Err(_) => {}
        }
    }
    let mut last = Instant::now();
    while let Some(dir) = stack.pop() {
        if GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                dirs += 1;
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                files += 1;
                let sz = m.len();
                total += sz;
                if largest.as_ref().is_none_or(|(_, prev)| sz > *prev) {
                    if let Some(n) = e.file_name().to_str().map(str::to_string) {
                        largest = Some((n, sz));
                    }
                }
            }
        }
        if last.elapsed() > Duration::from_millis(400) {
            last = Instant::now();
            post(h, gen, total, false, files, dirs, largest.clone());
        }
    }
    let (f, d) = if any_dir { (files + top_files, dirs + top_dirs) } else if top_files > 1 { (top_files, 0) } else { (u64::MAX, 0) };
    let show_largest = (top_files + top_dirs > 1 || any_dir).then_some(largest).flatten();
    post(h, gen, total, true, f, d, show_largest);
}

/// MSG_SELSIZE on the frame window.
pub(crate) fn on_msg(h: HWND, wp: WPARAM, lp: LPARAM) {
    if let Some(m) = SIZES.take(h, lp) {
        crate::files::win::fm_with_win(h, |w| show_size(w, wp, m));
    }
}

fn show_size(w: &mut FmWin, wp: WPARAM, m: SizeMsg) {
    if wp.0 as u64 != GEN.load(Ordering::Relaxed) {
        return;
    }
    w.ops.sel_size = Some((m.bytes, m.done, m.files, m.dirs));
    w.ops.sel_largest = m.largest;
    // SAFETY: window owned by this thread.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(w.h), None, false);
    }
}

/// "12.4 MB" (1024 units, like Explorer).
pub(crate) fn fmt_size(b: u64) -> String {
    const U: [&str; 5] = ["byte", "KB", "MB", "GB", "TB"];
    if b < 1024 {
        return format!("{b} byte{}", if b == 1 { "" } else { "s" });
    }
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let s = if v < 10.0 { format!("{v:.2}") } else if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", s, U[i])
}

/// Extra status bar text for the selection.
pub(crate) fn sel_label(w: &FmWin) -> Option<String> {
    let meta = w.ops.meta.clone();
    let Some((b, done, files, dirs)) = w.ops.sel_size else { return meta };
    let mut s = if done { fmt_size(b) } else { format!("{}…", fmt_size(b)) };
    // Folder contents summary (Dolphin: information panel): files and subfolders inside the selection.
    if done && files != u64::MAX {
        s.push_str(&format!("  \u{00B7}  {files} files, {dirs} folders"));
    }
    if done {
        if let Some((ref name, sz)) = w.ops.sel_largest {
            if sz > 0 {
                s.push_str(&format!("  \u{00B7}  largest: {name} ({})", fmt_size(sz)));
            }
        }
    }
    if let Some(m) = meta {
        s.push_str("  ·  ");
        s.push_str(&m);
    }
    Some(s)
}

/// Force re-reading the selection's rating/tags (after props.rs writes).
pub(crate) fn meta_invalidate(w: &mut FmWin) {
    w.ops.sel_key = 0;
    sel_changed(w);
}

/// Read (star rating, tag text "a; b") of one file.
pub(crate) fn read_meta(p: &Path) -> (u32, String) {
    let Some(s) = store(p, false) else { return (0, String::new()) };
    let mut stars = 0;
    let mut tags = String::new();
    // SAFETY: the PROPVARIANT is cleared after reading; the string is freed with CoTaskMemFree.
    unsafe {
        if let Some(k) = key("System.Rating") {
            if let Ok(mut v) = s.GetValue(&k) {
                stars = stars_of(PropVariantToUInt32WithDefault(&v, 0));
                let _ = PropVariantClear(&mut v);
            }
        }
        if let Some(k) = key("System.Keywords") {
            if let Ok(mut v) = s.GetValue(&k) {
                if let Ok(p) = PropVariantToStringAlloc(&v) {
                    tags = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                }
                let _ = PropVariantClear(&mut v);
            }
        }
    }
    (stars, tags)
}

/// Rating/tag text for the status bar (one selected file).
pub(crate) fn meta_label(p: &Path) -> Option<String> {
    if p.is_dir() {
        return None;
    }
    let (stars, tags) = read_meta(p);
    let mut parts = Vec::new();
    if stars > 0 {
        parts.push(format!("{}{}", "★".repeat(stars as usize), "☆".repeat(5 - stars as usize)));
    }
    if !tags.is_empty() {
        parts.push(format!("tag: {tags}"));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}

/// Status text from a background job; it waits in `NOTES` (text, is an error).
pub(crate) const MSG_NOTE: u32 = 0x8000 + 0x35;
static NOTES: aether_core::sync::Mailbox<(String, bool)> = aether_core::sync::Mailbox::new();

pub(crate) fn post_note(frame: isize, text: String, error: bool) {
    let _ = NOTES.post_raw(frame, MSG_NOTE, 0, (text, error));
}

pub(crate) fn take_note(h: HWND, lp: LPARAM) -> Option<(String, bool)> {
    NOTES.take(h, lp)
}
