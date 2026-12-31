//! Background disk scanning, storage breakdown, and safe confirmed cleanup logic for AetherRS Disk Cleanup.

use std::path::{Path, PathBuf};

use windows::core::GUID;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
    SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
    SHERB_NOSOUND, SHQUERYRBINFO,
};

use crate::files::cleanup_walk as walk;
use walk::Entry;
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
    /// Free room on the drive before and after, asked from Windows.
    pub free: Option<(u64, u64)>,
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

/// Young temporary files may still be needed by a program that is running or being installed.
const YOUNG: u64 = 24 * 3600 * 10_000_000;

/// Which files a category is about.
fn belongs(c: &CleanCategory, e: &Entry, now: u64) -> bool {
    match &c.kind {
        CleanKind::DirPrefix { prefixes, .. } => prefixes.iter().any(|p| e.name.to_ascii_lowercase().starts_with(p)),
        _ => c.id != "temp" || now.saturating_sub(e.written) > YOUNG,
    }
}

/// Now, as Windows counts.
fn now() -> u64 {
    // SAFETY: only asks.
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Measures all categories in one go: every folder is read once, several at the same time.
fn measure(cats: &mut [CleanCategory]) {
    let mut places = Vec::new();
    for (i, c) in cats.iter().enumerate() {
        match &c.kind {
            CleanKind::Dirs(d) => places.extend(d.iter().map(|d| (i, d.clone()))),
            CleanKind::DirPrefix { dir, .. } => places.push((i, dir.clone())),
            CleanKind::RecycleBin(_) => {}
        }
    }
    let now = now();
    let (owner, dirs): (Vec<usize>, Vec<PathBuf>) = places.into_iter().unzip();
    let all = &*cats;
    let sums = walk::sizes(&dirs, &|i, e| belongs(&all[owner[i]], e, now));
    for (i, (b, f)) in owner.into_iter().zip(sums) {
        cats[i].bytes += b;
        cats[i].files += f;
    }
    for c in cats {
        if let CleanKind::RecycleBin(r) = &c.kind {
            (c.bytes, c.files) = query_recycle_bin(r);
        }
    }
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

/// Where the browsers keep copies of websites, in every profile. Passwords, history and settings lie elsewhere.
fn browser_caches(local: &Path, roaming: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for b in [
        r"Microsoft\Edge\User Data",
        r"Microsoft\Edge Beta\User Data",
        r"Microsoft\Edge Dev\User Data",
        r"Google\Chrome\User Data",
        r"BraveSoftware\Brave-Browser\User Data",
        r"Vivaldi\User Data",
        r"Chromium\User Data",
    ] {
        let b = local.join(b);
        walk::list(&b, &mut |e| {
            if e.folder && !e.link {
                for sub in [r"Cache\Cache_Data", r"Code Cache\js", "GPUCache"] {
                    let p = b.join(&e.name).join(sub);
                    if p.is_dir() {
                        out.push(p);
                    }
                }
            }
        });
    }
    for op in [r"Opera Software\Opera Stable\Cache\Cache_Data", r"Opera Software\Opera GX Stable\Cache\Cache_Data"] {
        let p = local.join(op);
        if p.is_dir() {
            out.push(p);
        }
    }
    let f = local.join(r"Mozilla\Firefox\Profiles");
    walk::list(&f, &mut |e| {
        let p = f.join(&e.name).join(r"cache2\entries");
        if e.folder && !e.link && p.is_dir() {
            out.push(p);
        }
    });
    let _ = roaming;
    out
}

/// Safe desktop application & Electron caches (never touches accounts, tokens, or user data).
fn app_caches(local: &Path, roaming: &Path) -> Vec<PathBuf> {
    let candidates = [
        roaming.join(r"discord\Cache\Cache_Data"),
        roaming.join(r"discord\Code Cache\js"),
        roaming.join(r"discord\GPUCache"),
        roaming.join(r"Slack\Cache\Cache_Data"),
        roaming.join(r"Slack\Code Cache\js"),
        roaming.join(r"Code\Cache\Cache_Data"),
        roaming.join(r"Code\CachedData"),
        roaming.join(r"Code\Code Cache\js"),
        roaming.join(r"Code\GPUCache"),
        local.join(r"Steam\htmlcache\Cache\Cache_Data"),
        local.join(r"Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\EBWebView\Default\Cache\Cache_Data"),
    ];
    candidates.into_iter().filter(|p| p.is_dir()).collect()
}

/// Safe package manager & toolchain caches (rebuildable downloads; unchecked by default).
fn pkg_manager_caches(local: &Path, roaming: &Path, home: &Path, temp: &Path) -> Vec<PathBuf> {
    let candidates = [
        local.join(r"pip\Cache"),
        local.join("npm-cache"),
        roaming.join("npm-cache"),
        local.join(r"Yarn\Cache"),
        local.join("go-build"),
        home.join(r".cargo\registry\cache"),
        home.join(r".gradle\caches\transforms-3"),
        home.join(r".gradle\caches\transforms-4"),
        temp.join("WinGet"),
    ];
    candidates.into_iter().filter(|p| p.is_dir()).collect()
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
        measure(&mut cats);
        return cats;
    }

    let sys_drive = env_path("SystemDrive")
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C:".into());
    let is_sys = drive_root.to_ascii_uppercase().starts_with(&sys_drive.to_ascii_uppercase());

    let mut cats = Vec::new();
    let local = env_path("LOCALAPPDATA").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"));
    let roaming = env_path("APPDATA").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Roaming"));
    let home = env_path("USERPROFILE").unwrap_or_else(|| PathBuf::from(r"C:\Users\Default"));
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
            desc: "Left behind by programs. Files from the last 24 hours stay.",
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
            name: "GPU & DirectX Shader Cache",
            desc: "Compiled DirectX, NVIDIA, AMD, and Intel shaders regenerated as needed.",
            kind: CleanKind::Dirs(vec![
                local.join("D3DSCache"),
                local.join(r"NVIDIA\DXCache"),
                local.join(r"NVIDIA\GLCache"),
                local.join(r"AMD\DxCache"),
                local.join(r"AMD\GLCache"),
                local.join(r"Intel\ShaderCache"),
            ]),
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
            id: "dumps",
            name: "Crash dumps",
            desc: "Memory pictures of programs that crashed. Only their makers can use them.",
            kind: CleanKind::Dirs(vec![local.join("CrashDumps")]),
            checked: true,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "edge_cache",
            name: "Browser caches",
            desc: "Web caches from Edge, Chrome, Brave, Vivaldi, Opera, and Firefox. Passwords and history stay.",
            kind: CleanKind::Dirs(browser_caches(&local, &roaming)),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "app_caches",
            name: "Application caches",
            desc: "Temporary web/GPU caches from Discord, VS Code, Slack, Steam, and Teams.",
            kind: CleanKind::Dirs(app_caches(&local, &roaming)),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "pkg_caches",
            name: "Package manager caches",
            desc: "Download caches for pip, npm, Yarn, Cargo, Gradle, Go, and WinGet (re-downloaded if needed).",
            kind: CleanKind::Dirs(pkg_manager_caches(&local, &roaming, &home, &temp)),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: false,
        });
        cats.push(CleanCategory {
            id: "win_temp",
            name: "Windows temp & log files",
            desc: "System temporary files and diagnostic logs in Windows\\Temp.",
            kind: CleanKind::Dirs(vec![win.join("Temp")]),
            checked: false,
            bytes: 0,
            files: 0,
            needs_admin: true,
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

    measure(&mut cats);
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
        // Where they are now: OneDrive or the person may have moved them, also to another drive.
        let at = |id: &GUID, name: &str| aether_core::folders::known(id).unwrap_or_else(|| home.join(name));
        let mut folders = vec![
            ("Downloads", at(&FOLDERID_Downloads, "Downloads"), (56, 152, 236)),
            ("Documents", at(&FOLDERID_Documents, "Documents"), (76, 194, 130)),
            ("Pictures", at(&FOLDERID_Pictures, "Pictures"), (234, 158, 56)),
            ("Videos", at(&FOLDERID_Videos, "Videos"), (174, 108, 240)),
            ("Music", at(&FOLDERID_Music, "Music"), (230, 96, 132)),
            ("Desktop", at(&FOLDERID_Desktop, "Desktop"), (78, 198, 212)),
            ("AppData", home.join("AppData"), (140, 148, 168)),
        ];
        let here = drive.root.to_ascii_uppercase();
        folders.retain(|f| f.1.to_string_lossy().to_ascii_uppercase().starts_with(&here));
        let sums = walk::sizes(&folders.iter().map(|f| f.1.clone()).collect::<Vec<_>>(), &|_, _| true);
        for ((name, path, rgb), (b, _)) in folders.into_iter().zip(sums) {
            // The temporary files have a line of their own.
            let b = if name == "AppData" { b.saturating_sub(temp_bytes) } else { b };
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
        let places: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| !n.starts_with('$') && !n.eq_ignore_ascii_case("System Volume Information"))
            .collect();
        let sums = walk::sizes(&places.iter().map(|p| p.1.clone()).collect::<Vec<_>>(), &|_, _| true);
        let mut dirs: Vec<(String, PathBuf, u64)> = places.into_iter().zip(sums).map(|((n, p), s)| (n, p, s.0)).collect();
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

/// Free room on a drive.
fn free_on(root: &str) -> Option<u64> {
    let r = to_wide_z(root);
    let mut free = 0u64;
    // SAFETY: the text and the number live for the call.
    unsafe { GetDiskFreeSpaceExW(pcw(&r), None, None, Some(&mut free)) }.ok()?;
    Some(free)
}

/// Permanently clean all checked categories (or simulate when `dry_run` is true). Only what was really deleted counts;
/// a file that is in use or protected stays and is counted as skipped.
pub fn clean_selected(cats: &[CleanCategory], dry_run: bool) -> CleanReport {
    let mut rep = CleanReport { dry_run, ..Default::default() };
    let drive = cats.iter().find_map(|c| match &c.kind {
        CleanKind::RecycleBin(r) => Some(r.clone()),
        CleanKind::Dirs(d) => d.first().and_then(|d| d.to_str()).map(|d| d.chars().take(3).collect()),
        CleanKind::DirPrefix { .. } => None,
    });
    let before = drive.as_deref().and_then(free_on);
    let mut places: Vec<(usize, PathBuf)> = Vec::new();
    for (i, c) in cats.iter().enumerate().filter(|c| c.1.checked) {
        match &c.kind {
            CleanKind::RecycleBin(root) if dry_run => {
                let (b, f) = query_recycle_bin(root);
                rep.freed_bytes += b;
                rep.deleted_files += f;
            }
            CleanKind::RecycleBin(root) => {
                let (b, f) = query_recycle_bin(root);
                let rw = to_wide_z(root);
                let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
                // SAFETY: the text lives for the call.
                let _ = unsafe { SHEmptyRecycleBinW(None, pcw(&rw), flags) };
                // What is still there was not deleted, whatever the call says.
                let (b2, f2) = query_recycle_bin(root);
                rep.freed_bytes += b.saturating_sub(b2);
                rep.deleted_files += f.saturating_sub(f2);
                rep.skipped_files += f2;
            }
            CleanKind::Dirs(ds) => {
                for d in ds {
                    if is_protected_root(d) {
                        rep.skipped_files += 1;
                    } else if d.is_dir() {
                        places.push((i, d.clone()));
                    }
                }
            }
            CleanKind::DirPrefix { dir, .. } => places.push((i, dir.clone())),
        }
    }
    let now = now();
    let roots: Vec<PathBuf> = places.iter().map(|p| p.1.clone()).collect();
    // Each folder is emptied while it is read; the folders themselves go afterwards, the deepest first.
    let parts = walk::pool(places, &|| (CleanReport::default(), Vec::<PathBuf>::new()), &|(i, dir): (usize, PathBuf), (rep, dirs): &mut (CleanReport, Vec<PathBuf>), more| {
        let c = &cats[i];
        let deep = matches!(c.kind, CleanKind::Dirs(_));
        let mut files = Vec::new();
        walk::list(&dir, &mut |e| {
            if e.link || e.online {
                return;
            }
            if e.folder {
                if deep {
                    let p = dir.join(&e.name);
                    dirs.push(p.clone());
                    more.push((i, p));
                }
            } else if belongs(c, &e, now) {
                files.push((e.name, e.bytes));
            }
        });
        for (name, bytes) in files {
            if dry_run || std::fs::remove_file(dir.join(name)).is_ok() {
                rep.freed_bytes += bytes;
                rep.deleted_files += 1;
            } else {
                rep.skipped_files += 1;
            }
        }
    });
    let mut dirs = Vec::new();
    for (r, d) in parts {
        rep.freed_bytes += r.freed_bytes;
        rep.deleted_files += r.deleted_files;
        rep.skipped_files += r.skipped_files;
        dirs.extend(d);
    }
    if !dry_run {
        dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
        // Only an empty folder goes. One that was made just now belongs to a program that is running.
        for d in dirs.iter().filter(|d| !roots.contains(d)) {
            let old = std::fs::metadata(d).and_then(|m| m.created()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 24 * 3600));
            if old || !d.starts_with(std::env::temp_dir()) {
                let _ = std::fs::remove_dir(d);
            }
        }
        rep.free = before.zip(drive.as_deref().and_then(free_on));
    }
    rep
}
