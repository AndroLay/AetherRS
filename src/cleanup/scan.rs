//! Background disk scanning, storage breakdown, and safe confirmed cleanup logic for AetherRS Disk Cleanup.

use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHQUERYRBINFO,
};

use crate::wide::{pcw, to_wide_z};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Debug)]
pub struct DriveInfo {
    pub root: String, // e.g. "C:\\"
    pub label: String,
    pub total: u64,
    pub free: u64,
}

impl DriveInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

#[derive(Clone, Debug)]
pub enum CleanKind {
    Dirs(Vec<PathBuf>),
    DirPrefix { dir: PathBuf, prefixes: &'static [&'static str] },
    RecycleBin(String),
}

#[derive(Clone, Debug)]
pub struct CleanCategory {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub kind: CleanKind,
    pub checked: bool,
    pub bytes: u64,
    pub files: u64,
    pub needs_admin: bool,
}

#[derive(Clone, Debug)]
pub struct StorageBucket {
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: u64,
    pub rgb: (u8, u8, u8),
}

#[derive(Clone, Debug, Default)]
pub struct CleanReport {
    pub freed_bytes: u64,
    pub deleted_files: u64,
    pub skipped_files: u64,
    pub dry_run: bool,
}

/// Format a byte count cleanly ("0 B", "12.4 KB", "348.2 MB", "14.8 GB").
pub use aether_core::fmt::fmt_bytes;

/// Enumerate fixed and removable drives with capacity and volume label.
pub fn list_drives() -> Vec<DriveInfo> {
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
        let rw = to_wide_z(&root);
        let dt = unsafe { GetDriveTypeW(pcw(&rw)) };
        if dt != DRIVE_FIXED && dt != DRIVE_REMOVABLE {
            continue;
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe {
            GetDiskFreeSpaceExW(pcw(&rw), Some(&mut avail), Some(&mut total), Some(&mut free))
        }
        .is_ok();
        if !ok || total == 0 {
            continue;
        }
        let mut vol = [0u16; 128];
        let mut label = String::new();
        if unsafe {
            GetVolumeInformationW(
                pcw(&rw),
                Some(&mut vol),
                None,
                None,
                None,
                None,
            )
        }
        .is_ok()
        {
            let vn = vol.iter().position(|&c| c == 0).unwrap_or(vol.len());
            label = String::from_utf16_lossy(&vol[..vn]);
        }
        if label.is_empty() {
            label = if dt == DRIVE_FIXED { "Local Disk".into() } else { "Removable Drive".into() };
        }
        out.push(DriveInfo { root, label, total, free });
    }
    out
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

fn dir_size_limited(root: &Path, max_entries: usize) -> (u64, u64) {
    if !root.is_dir() {
        return (0, 0);
    }
    let mut stack = vec![root.to_path_buf()];
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            visited += 1;
            if visited > max_entries {
                return (bytes, files);
            }
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(ent.path());
            } else if ft.is_file() {
                if let Ok(m) = ent.metadata() {
                    bytes = bytes.saturating_add(m.len());
                    files += 1;
                }
            }
        }
    }
    (bytes, files)
}

fn dir_prefix_size(dir: &Path, prefixes: &[&str]) -> (u64, u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, 0) };
    let mut bytes = 0u64;
    let mut files = 0u64;
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if prefixes.iter().any(|p| name.starts_with(p)) {
            if let Ok(m) = ent.metadata() {
                if m.is_file() {
                    bytes = bytes.saturating_add(m.len());
                    files += 1;
                }
            }
        }
    }
    (bytes, files)
}

fn query_recycle_bin(root: &str) -> (u64, u64) {
    let rw = to_wide_z(root);
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    if unsafe { SHQueryRecycleBinW(pcw(&rw), &mut info) }.is_ok() {
        (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
    } else {
        (0, 0)
    }
}

/// Build and scan cleanup categories for `drive_root` (or inside `sandbox` when testing).
pub fn scan_categories(drive_root: &str, sandbox: Option<&Path>) -> Vec<CleanCategory> {
    if let Some(sb) = sandbox {
        let temp_dir = sb.join("Temp");
        let cache_dir = sb.join("Cache");
        let logs_dir = sb.join("Logs");
        let mut cats = vec![
            CleanCategory {
                id: "sandbox_temp",
                name: "Sandbox temporary files",
                desc: "Temporary test files inside the isolated sandbox directory.",
                kind: CleanKind::Dirs(vec![temp_dir]),
                checked: true,
                bytes: 0,
                files: 0,
                needs_admin: false,
            },
            CleanCategory {
                id: "sandbox_cache",
                name: "Sandbox thumbnail & shader cache",
                desc: "Cached test artifacts inside the isolated sandbox directory.",
                kind: CleanKind::Dirs(vec![cache_dir]),
                checked: true,
                bytes: 0,
                files: 0,
                needs_admin: false,
            },
            CleanCategory {
                id: "sandbox_logs",
                name: "Sandbox error logs",
                desc: "Optional test log files inside the isolated sandbox directory.",
                kind: CleanKind::Dirs(vec![logs_dir]),
                checked: false,
                bytes: 0,
                files: 0,
                needs_admin: false,
            },
        ];
        for c in &mut cats {
            if let CleanKind::Dirs(ds) = &c.kind {
                let (b, f) = ds.iter().fold((0, 0), |(ab, af), d| {
                    let (db, df) = dir_size_limited(d, 50_000);
                    (ab + db, af + df)
                });
                c.bytes = b;
                c.files = f;
            }
        }
        return cats;
    }

    let sys_drive = env_path("SystemDrive")
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C:".into());
    let is_sys = drive_root.to_ascii_uppercase().starts_with(&sys_drive.to_ascii_uppercase());

    let mut cats = Vec::new();
    let local = env_path("LOCALAPPDATA").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"));
    let temp = env_path("TEMP").unwrap_or_else(|| local.join("Temp"));
    let win = env_path("SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let progdata = env_path("ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));

    // Recycle Bin exists per drive.
    cats.push(CleanCategory {
        id: "recycle",
        name: "Recycle Bin",
        desc: "Files you have deleted from this drive. Emptying permanently removes them.",
        kind: CleanKind::RecycleBin(drive_root.to_string()),
        checked: true,
        bytes: 0,
        files: 0,
        needs_admin: false,
    });

    if is_sys {
        cats.push(CleanCategory {
            id: "temp",
            name: "Temporary files",
            desc: "App temporary folders (%TEMP%) that are no longer needed.",
            kind: CleanKind::Dirs(vec![temp.clone()]),
            checked: true,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "thumbs",
            name: "Thumbnails",
            desc: "Cached picture, video, and document thumbnails rebuilt automatically.",
            kind: CleanKind::DirPrefix {
                dir: local.join(r"Microsoft\Windows\Explorer"),
                prefixes: &["thumbcache_", "iconcache_"],
            },
            checked: true,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "d3d",
            name: "DirectX Shader Cache",
            desc: "Compiled GPU shaders that applications regenerate as needed.",
            kind: CleanKind::Dirs(vec![local.join("D3DSCache")]),
            checked: true,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "wer",
            name: "Windows Error Reporting files",
            desc: "Crash reports and diagnostic archives collected by Windows.",
            kind: CleanKind::Dirs(vec![
                local.join(r"Microsoft\Windows\WER\ReportArchive"),
                local.join(r"Microsoft\Windows\WER\ReportQueue"),
                progdata.join(r"Microsoft\Windows\WER\ReportArchive"),
                progdata.join(r"Microsoft\Windows\WER\ReportQueue"),
            ]),
            checked: true,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "edge_cache",
            name: "Temporary Internet & Edge Cache",
            desc: "Cached web assets from Microsoft Edge.",
            kind: CleanKind::Dirs(vec![local.join(r"Microsoft\Edge\User Data\Default\Cache\Cache_Data")]),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "delivery",
            name: "Delivery Optimization Files",
            desc: "Cached update chunks shared with other devices.",
            kind: CleanKind::Dirs(vec![win.join(r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache")]),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: true,
        });
        cats.push(CleanCategory {
            id: "wucache",
            name: "Windows Update Cleanup",
            desc: "Downloaded Windows Update packages in SoftwareDistribution\\Download.",
            kind: CleanKind::Dirs(vec![win.join(r"SoftwareDistribution\Download")]),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: true,
        });
        cats.push(CleanCategory {
            id: "dpf",
            name: "Downloaded Program Files",
            desc: "Legacy ActiveX controls and Java applets downloaded automatically.",
            kind: CleanKind::Dirs(vec![win.join("Downloaded Program Files")]),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: true,
        });
    }

    for c in &mut cats {
        let (b, f) = match &c.kind {
            CleanKind::RecycleBin(r) => query_recycle_bin(r),
            CleanKind::Dirs(ds) => ds.iter().fold((0, 0), |(ab, af), d| {
                let (db, df) = dir_size_limited(d, 40_000);
                (ab + db, af + df)
            }),
            CleanKind::DirPrefix { dir, prefixes } => dir_prefix_size(dir, prefixes),
        };
        c.bytes = b;
        c.files = f;
    }
    cats
}

/// Scan high-level Storage usage breakdown for the selected drive.
pub fn scan_storage(drive: &DriveInfo, temp_bytes: u64) -> Vec<StorageBucket> {
    let sys_drive = env_path("SystemDrive")
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C:".into());
    let is_sys = drive.root.to_ascii_uppercase().starts_with(&sys_drive.to_ascii_uppercase());

    let mut out = Vec::new();
    let mut accounted = 0u64;

    if is_sys {
        let home = env_path("USERPROFILE").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default"));
        let folders: [(&str, PathBuf, (u8, u8, u8)); 7] = [
            ("Downloads", home.join("Downloads"), (56, 152, 236)),
            ("Documents", home.join("Documents"), (76, 194, 130)),
            ("Pictures", home.join("Pictures"), (234, 158, 56)),
            ("Videos", home.join("Videos"), (174, 108, 240)),
            ("Music", home.join("Music"), (230, 96, 132)),
            ("Desktop", home.join("Desktop"), (78, 198, 212)),
            ("AppData", home.join("AppData"), (140, 148, 168)),
        ];
        for (name, path, rgb) in folders {
            let (b, _) = dir_size_limited(&path, 45_000);
            accounted = accounted.saturating_add(b);
            out.push(StorageBucket { name: name.into(), path: Some(path), bytes: b, rgb });
        }
        out.push(StorageBucket {
            name: "Temporary & Cache".into(),
            path: env_path("TEMP"),
            bytes: temp_bytes,
            rgb: (242, 196, 68),
        });
        accounted = accounted.saturating_add(temp_bytes);
    } else if let Ok(rd) = std::fs::read_dir(&drive.root) {
        let palette = [
            (56, 152, 236),
            (76, 194, 130),
            (234, 158, 56),
            (174, 108, 240),
            (230, 96, 132),
            (78, 198, 212),
        ];
        let mut dirs: Vec<(String, PathBuf, u64)> = Vec::new();
        for ent in rd.flatten().take(24) {
            if let Ok(ft) = ent.file_type() {
                if ft.is_dir() && !ft.is_symlink() {
                    let name = ent.file_name().to_string_lossy().into_owned();
                    if name.starts_with('$') || name.eq_ignore_ascii_case("System Volume Information") {
                        continue;
                    }
                    let (b, _) = dir_size_limited(&ent.path(), 25_000);
                    dirs.push((name, ent.path(), b));
                }
            }
        }
        dirs.sort_by(|a, b| b.2.cmp(&a.2));
        for (idx, (name, path, b)) in dirs.into_iter().take(6).enumerate() {
            accounted = accounted.saturating_add(b);
            out.push(StorageBucket { name, path: Some(path), bytes: b, rgb: palette[idx % palette.len()] });
        }
    }

    let used = drive.used();
    let other = used.saturating_sub(accounted);
    out.push(StorageBucket {
        name: if is_sys { "System, Apps & Other".into() } else { "Other files".into() },
        path: None,
        bytes: other,
        rgb: (116, 122, 136),
    });
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

/// Roots that must never be emptied: drive roots, the user profile and its document folders, and any
/// root reached through a junction or symlink (its target is someone else's data).
fn is_protected_root(d: &Path) -> bool {
    if std::fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink()) {
        return true;
    }
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let dn = norm(d);
    if dn.len() <= 2 {
        return true;
    }
    let Some(home) = env_path("USERPROFILE").map(|h| norm(&h)) else { return false };
    if dn == home || home.starts_with(&format!("{dn}\\")) {
        return true;
    }
    ["documents", "desktop", "pictures", "videos", "music", "downloads"]
        .iter()
        .any(|f| dn == format!("{home}\\{f}") || dn.starts_with(&format!("{home}\\{f}\\")))
}

fn remove_dir_contents(dir: &Path, dry_run: bool, rep: &mut CleanReport) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            remove_dir_contents(&p, dry_run, rep);
            if !dry_run {
                let _ = std::fs::remove_dir(&p);
            }
        } else if ft.is_file() {
            let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
            if dry_run {
                rep.freed_bytes = rep.freed_bytes.saturating_add(sz);
                rep.deleted_files += 1;
            } else if std::fs::remove_file(&p).is_ok() {
                rep.freed_bytes = rep.freed_bytes.saturating_add(sz);
                rep.deleted_files += 1;
            } else {
                rep.skipped_files += 1;
            }
        }
    }
}

/// Permanently clean all checked categories (or simulate when `dry_run` is true).
pub fn clean_selected(cats: &[CleanCategory], dry_run: bool) -> CleanReport {
    let mut rep = CleanReport { dry_run, ..Default::default() };
    for c in cats.iter().filter(|c| c.checked) {
        match &c.kind {
            CleanKind::RecycleBin(root) => {
                if dry_run {
                    rep.freed_bytes = rep.freed_bytes.saturating_add(c.bytes);
                    rep.deleted_files = rep.deleted_files.saturating_add(c.files);
                } else {
                    let rw = to_wide_z(root);
                    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
                    if unsafe { SHEmptyRecycleBinW(None, pcw(&rw), flags) }.is_ok() {
                        rep.freed_bytes = rep.freed_bytes.saturating_add(c.bytes);
                        rep.deleted_files = rep.deleted_files.saturating_add(c.files);
                    }
                }
            }
            CleanKind::Dirs(ds) => {
                for d in ds {
                    if is_protected_root(d) {
                        rep.skipped_files += 1;
                        continue;
                    }
                    remove_dir_contents(d, dry_run, &mut rep);
                }
            }
            CleanKind::DirPrefix { dir, prefixes } => {
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for ent in rd.flatten() {
                        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                        if !prefixes.iter().any(|p| name.starts_with(p)) {
                            continue;
                        }
                        let p = ent.path();
                        let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                        if dry_run {
                            rep.freed_bytes = rep.freed_bytes.saturating_add(sz);
                            rep.deleted_files += 1;
                        } else if std::fs::remove_file(&p).is_ok() {
                            rep.freed_bytes = rep.freed_bytes.saturating_add(sz);
                            rep.deleted_files += 1;
                        } else {
                            rep.skipped_files += 1;
                        }
                    }
                }
            }
        }
    }
    rep
}
