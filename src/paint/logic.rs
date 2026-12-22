//! Pure helpers for Paint: save targets and undo history limits. No Win32 calls here,
//! so they can be unit-tested from tests/paint_logic.rs.

use std::path::{Path, PathBuf};

/// Undo snapshots kept at most (the newest one is always kept).
pub const UNDO_MAX_ENTRIES: usize = 28;
/// Total pixel bytes kept across undo snapshots. Large pictures hit this first.
pub const UNDO_MAX_BYTES: usize = 192 << 20;

/// Temporary file used while saving. It sits in the same folder as the target so the
/// final rename stays on one volume and can replace the old file atomically.
pub fn save_temp_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".into());
    let tmp_name = format!(".{name}.{}.tmp", std::process::id());
    match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

/// How many of the oldest undo entries to drop so that the count and the total bytes
/// fit the limits. `sizes` is ordered oldest to newest; the newest entry is never dropped.
pub fn undo_drop_count(sizes: &[usize], max_entries: usize, max_bytes: usize) -> usize {
    let n = sizes.len();
    if n <= 1 {
        return 0;
    }
    let mut total: usize = sizes.iter().sum();
    let mut drop = 0;
    while drop < n - 1 && (n - drop > max_entries || total > max_bytes) {
        total -= sizes[drop];
        drop += 1;
    }
    drop
}

/// The window must not end the Windows session while there are unsaved changes.
pub fn blocks_session_end(dirty: bool) -> bool {
    dirty
}
