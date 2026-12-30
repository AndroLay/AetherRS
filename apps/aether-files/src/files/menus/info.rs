//! Two small answers from the menu: the checksum of a file and the size of a folder.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::wide::{pcw, to_wide_z};

/// Compute SHA-256, SHA-1, and MD5 off the UI thread and offer to copy SHA-256 to clipboard (`B9`).
pub(crate) fn show_checksum_dialog(owner: HWND, path: &std::path::Path) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    let title = to_wide_z("File Checksum");
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    match aether_core::hash::hash_file_all(path) {
        Ok((sha256, sha1, md5)) => {
            let body = format!(
                "{name} ({bytes} bytes)\n\nSHA-256:\n{sha256}\n\nSHA-1:\n{sha1}\n\nMD5:\n{md5}\n\nClick Yes to copy SHA-256 to the clipboard."
            );
            let bw = to_wide_z(&body);
            // SAFETY: NUL-terminated UTF-16 strings; runs on its own worker thread.
            let res = unsafe { MessageBoxW(Some(owner), pcw(&bw), pcw(&title), MB_YESNO | MB_ICONINFORMATION) };
            if res == IDYES {
                aether_core::clipboard::set_text(owner, &sha256);
            }
        }
        Err(e) => {
            let bw = to_wide_z(&format!("Could not compute checksum for {name}:\n{e}"));
            unsafe { let _ = MessageBoxW(Some(owner), pcw(&bw), pcw(&title), MB_OK | MB_ICONWARNING); }
        }
    }
}

/// Compute folder size on demand off the UI thread, skipping symlinks and cloud-only OneDrive placeholders (`B3`).
pub(crate) fn show_folder_size_dialog(owner: HWND, root: &std::path::Path) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const MAX_ENTRIES: u64 = 500_000;

    let mut total_bytes: u64 = 0;
    let mut files: u64 = 0;
    let mut folders: u64 = 0;
    let mut skipped_cloud: u64 = 0;
    let mut truncated = false;
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            if files + folders >= MAX_ENTRIES {
                truncated = true;
                break;
            }
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                folders += 1;
                stack.push(ent.path());
            } else if ft.is_file() {
                files += 1;
                if let Ok(meta) = ent.metadata() {
                    let attrs = meta.file_attributes();
                    if (attrs & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)) != 0 {
                        skipped_cloud += 1;
                    } else {
                        total_bytes = total_bytes.saturating_add(meta.len());
                    }
                }
            }
        }
        if truncated {
            break;
        }
    }

    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
    let human = format_bytes_human(total_bytes);
    let mut body = format!(
        "{name}\n\nTotal local size: {human} ({total_bytes} bytes)\nFiles: {files}\nSubfolders: {folders}"
    );
    if skipped_cloud > 0 {
        body.push_str(&format!("\nSkipped cloud-only placeholders (not hydrated): {skipped_cloud}"));
    }
    if truncated {
        body.push_str(&format!("\n(Stopped after scanning {MAX_ENTRIES} entries)"));
    }
    let title = to_wide_z("Folder Size");
    let bw = to_wide_z(&body);
    unsafe { let _ = MessageBoxW(Some(owner), pcw(&bw), pcw(&title), MB_OK | MB_ICONINFORMATION); }
}

fn format_bytes_human(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0usize;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{bytes} B") } else { format!("{v:.2} {}", UNITS[u]) }
}
