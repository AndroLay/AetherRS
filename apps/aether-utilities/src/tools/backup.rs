//! Q37(c) — Safe Incremental Personal File Backup to External Drives.
//!
//! Never modifies or deletes source files, and never removes existing files on the backup drive.
//! Copies selected user folders into `<Drive>\AetherRS-Backup\<ComputerName>\<Folder>\...`,
//! skipping files that already match in size and modification timestamp (within 2 seconds for FAT32/exFAT).

use aether_core::few::SortFew;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};

use crate::wide::{pcw, to_wide_z};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Debug)]
pub struct BackupDrive {
    pub root: PathBuf,
    pub label: String,
    pub removable: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct BackupFolder {
    pub name: String,
    pub path: PathBuf,
    pub checked: bool,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Clone, Debug, Default)]
pub struct BackupProgress {
    pub current_file: String,
    pub copied_files: u64,
    pub skipped_files: u64,
    pub failed_files: u64,
    /// Only in the cloud, so not copied.
    pub cloud_files: u64,
    pub copied_bytes: u64,
    pub done: bool,
    pub cancelled: bool,
    pub destination: PathBuf,
    pub error: Option<String>,
}

/// Detect removable drives (USB flash, SD card) and non-system fixed drives (external USB HDD/SSD).
pub fn list_external_drives() -> Vec<BackupDrive> {
    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .to_ascii_uppercase();
    let mut buf = vec![0u16; 512];
    let n = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < n && buf[i] != 0 {
        let mut end = i;
        while end < n && buf[end] != 0 {
            end += 1;
        }
        let root = String::from_utf16_lossy(&buf[i..end]);
        i = end + 1;
        if root.to_ascii_uppercase().starts_with(&sys_drive) {
            continue;
        }
        let rw = to_wide_z(&root);
        let dt = unsafe { GetDriveTypeW(pcw(&rw)) };
        if dt != DRIVE_REMOVABLE && dt != DRIVE_FIXED {
            continue;
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(pcw(&rw), Some(&mut avail), Some(&mut total), Some(&mut free)) }.is_err()
            || total == 0
        {
            continue;
        }
        let mut vol = [0u16; 128];
        let mut label = String::new();
        if unsafe { GetVolumeInformationW(pcw(&rw), Some(&mut vol), None, None, None, None) }.is_ok() {
            let vn = vol.iter().position(|&c| c == 0).unwrap_or(vol.len());
            label = String::from_utf16_lossy(&vol[..vn]);
        }
        if label.is_empty() {
            label = if dt == DRIVE_REMOVABLE {
                "USB drive".into()
            } else {
                "Another drive".into()
            };
        }
        out.push(BackupDrive {
            root: PathBuf::from(root),
            label,
            removable: dt == DRIVE_REMOVABLE,
            total_bytes: total,
            free_bytes: free,
        });
    }
    out.sort_few_by(|a, b| b.removable.cmp(&a.removable).then_with(|| a.root.cmp(&b.root)));
    out
}

/// Measure size and file count of a single directory (non-symlink traversal).
pub fn measure_folder(root: &Path) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(ent.path());
            } else if ft.is_file() {
                files += 1;
                if let Ok(m) = ent.metadata() {
                    bytes = bytes.saturating_add(m.len());
                }
            }
        }
    }
    (bytes, files)
}

impl BackupFolder {
    pub fn of(path: PathBuf, checked: bool) -> BackupFolder {
        let name = path.file_name().map_or_else(|| "Folder".to_string(), |s| s.to_string_lossy().into_owned());
        let (bytes, files) = measure_folder(&path);
        BackupFolder { name, path, checked, bytes, files }
    }
}

/// Kept only in the cloud: reading it would download it.
fn in_the_cloud(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
    m.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}

/// The user's own folders, where they really are: OneDrive and Windows can move them.
pub fn default_personal_folders() -> Vec<BackupFolder> {
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    let all = [
        (FOLDERID_Desktop, "Desktop", true),
        (FOLDERID_Documents, "Documents", true),
        (FOLDERID_Pictures, "Pictures", true),
        (FOLDERID_Music, "Music", false),
        (FOLDERID_Videos, "Videos", false),
        (FOLDERID_Downloads, "Downloads", false),
    ];
    let mut out: Vec<BackupFolder> = Vec::new();
    for (id, name, checked) in all {
        // SAFETY: the text is copied and given back.
        let path = unsafe {
            SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
                let s = p.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
                s
            })
        };
        if let Some(path) = path.map(PathBuf::from).filter(|p| p.is_dir()) {
            out.push(BackupFolder { name: name.into(), ..BackupFolder::of(path, checked) });
        }
    }
    out
}

/// One file, complete or not at all: the copy from last time stays until the new one is there.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<u64> {
    let mut part = to.as_os_str().to_owned();
    part.push(".aetherpart");
    let part = PathBuf::from(part);
    let done = std::fs::copy(from, &part).and_then(|n| {
        // A copy that is write-protected could not be replaced next time.
        if let Ok(m) = std::fs::metadata(to) {
            let mut p = m.permissions();
            if p.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                p.set_readonly(false);
                let _ = std::fs::set_permissions(to, p);
            }
        }
        std::fs::rename(&part, to).map(|()| n)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

fn same_file(src_meta: &std::fs::Metadata, dst: &Path) -> bool {
    let Ok(dst_meta) = std::fs::metadata(dst) else {
        return false;
    };
    if src_meta.len() != dst_meta.len() {
        return false;
    }
    match (src_meta.modified(), dst_meta.modified()) {
        (Ok(a), Ok(b)) => {
            let diff = a.duration_since(b).or_else(|_| b.duration_since(a)).unwrap_or(Duration::MAX);
            diff <= Duration::from_secs(2)
        }
        _ => false,
    }
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "MyPC".into())
}

/// Run an incremental copy of all checked `folders` into `<dest_root>\AetherRS-Backup\<ComputerName>`.
/// Sends periodic progress updates through `tx` and honors `cancel`.
pub fn run_backup(
    folders: Vec<BackupFolder>,
    dest_root: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: Sender<BackupProgress>,
    on_tick: impl Fn(),
) {
    let target_base = dest_root.join("AetherRS-Backup").join(computer_name());
    let mut prog = BackupProgress { destination: target_base.clone(), ..Default::default() };

    if !dest_root.is_dir() {
        prog.error = Some("The drive or folder is not there".into());
        prog.done = true;
        let _ = tx.send(prog);
        on_tick();
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&target_base) {
        prog.error = Some(super::pdf::write_error(&e));
        prog.done = true;
        let _ = tx.send(prog);
        on_tick();
        return;
    }

    let mut last_notify = SystemTime::now();
    let mut used = std::collections::HashSet::new();
    'all: for folder in folders.into_iter().filter(|f| f.checked) {
        if cancel.load(Ordering::Relaxed) {
            prog.cancelled = true;
            break;
        }
        // A folder cannot be copied into itself.
        let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        if low(&target_base).starts_with(low(&folder.path)) {
            prog.error = Some("The backup cannot go into one of the folders it copies. Choose another place".into());
            break;
        }
        // Two folders with one name stay apart.
        let mut name = folder.name.clone();
        if used.contains(&name.to_lowercase()) {
            let above = folder.path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            name = format!("{name} - {above}");
        }
        let mut n = 2;
        while !used.insert(name.to_lowercase()) {
            name = format!("{} ({n})", folder.name);
            n += 1;
        }
        let folder_dst = target_base.join(&name);
        let mut stack = vec![(folder.path.clone(), folder_dst)];
        while let Some((src_dir, dst_dir)) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                prog.cancelled = true;
                break;
            }
            if std::fs::create_dir_all(&dst_dir).is_err() {
                prog.failed_files += 1;
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&src_dir) else {
                prog.failed_files += 1;
                continue;
            };
            for ent in rd.flatten() {
                if cancel.load(Ordering::Relaxed) {
                    prog.cancelled = true;
                    break;
                }
                let Ok(ft) = ent.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let src_p = ent.path();
                let dst_p = dst_dir.join(ent.file_name());
                if ft.is_dir() {
                    stack.push((src_p, dst_p));
                    continue;
                }
                if !ft.is_file() {
                    continue;
                }
                prog.current_file = src_p.to_string_lossy().into_owned();
                let Ok(meta) = ent.metadata() else {
                    prog.failed_files += 1;
                    continue;
                };
                if same_file(&meta, &dst_p) {
                    prog.skipped_files += 1;
                } else if in_the_cloud(&meta) {
                    prog.cloud_files += 1;
                } else {
                    match copy_file(&src_p, &dst_p) {
                        Ok(n) => {
                            prog.copied_files += 1;
                            prog.copied_bytes = prog.copied_bytes.saturating_add(n);
                        }
                        // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL: every other file would fail too.
                        Err(e) if matches!(e.raw_os_error(), Some(112 | 39)) => {
                            prog.error = Some("The drive is full. What was copied until now is safe".into());
                            break 'all;
                        }
                        Err(_) if !dest_root.is_dir() => {
                            prog.error = Some("The drive is no longer connected".into());
                            break 'all;
                        }
                        Err(_) => prog.failed_files += 1,
                    }
                }
                if last_notify.elapsed().unwrap_or_default() >= Duration::from_millis(120) {
                    last_notify = SystemTime::now();
                    let _ = tx.send(prog.clone());
                    on_tick();
                }
            }
        }
    }

    prog.done = true;
    prog.current_file.clear();
    let _ = tx.send(prog);
    on_tick();
}
