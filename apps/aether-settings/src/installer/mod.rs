//! AetherRS Per-User Installer & Uninstaller (`aethersetup.exe`).
//! One window with a moving picture (`crate::sky`), few words (`view.rs`) and the work behind it (`window.rs`): installs/upgrades AetherRS in place under `%LOCALAPPDATA%\AetherRS`
//! (or custom `--dir=<path>`), registers Settings > Apps > Installed apps (`HKCU\...\Uninstall\AetherRS`),
//! records every installed file in `install-manifest.txt`, and supports full clean `--uninstall` rollback.

mod plan;
mod view;
mod window;
use aether_core::few::SortFew;
pub use plan::PROGRAMS;
pub use view::{H as WINDOW_H, W as WINDOW_W};

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

use crate::wide::{pcw, to_wide_z};
use view::Page;

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherRS";
const BUNDLE_MAGIC_V1: &[u8; 8] = b"AETHPKG1";
const BUNDLE_MAGIC_V2: &[u8; 8] = b"AETHPKG2";
const FOOTER_LEN: usize = 24;
/// Hard ceiling per embedded bundle file (64 MB) and installer stub (16 MB) to prevent OOM on corrupt bundles.
const MAX_ENTRY_SIZE: u64 = 64 * 1024 * 1024;
const MAX_STUB_SIZE: u64 = 16 * 1024 * 1024;
/// Zip-bomb protection on compressed `AETHPKG2` entries (minimum size floor + maximum expansion ratio).
const BOMB_SIZE_FLOOR: u64 = 64 * 1024;
const MAX_BOMB_RATIO: u64 = 40;

/// Standard IEEE CRC-32 update (polynomial `0xEDB8_8320`, zero external crates).
fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

fn crc32_finalize(crc: u32) -> u32 {
    let v = !crc;
    // Reserve `0` for legacy v0 bundles written before checksum support.
    if v == 0 { 1 } else { v }
}

/// Validate a bundle entry name against path traversal (`..`, `.`), absolute paths, drive prefixes,
/// and control characters.
pub fn is_safe_bundle_name(name: &str) -> bool {
    use std::path::Component;
    if name.is_empty()
        || name.len() > 260
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains(':')
        || name.chars().any(|c| c.is_control())
    {
        return false;
    }
    let mut has_component = false;
    for comp in Path::new(name).components() {
        match comp {
            Component::Normal(seg) if !seg.is_empty() => has_component = true,
            _ => return false,
        }
    }
    has_component
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleEntry {
    pub name: String,
    pub offset: u64,
    /// Uncompressed size in bytes.
    pub size: u64,
    /// Stored bytes in the bundle (`== size` when uncompressed).
    pub comp_size: u64,
    /// `0` = raw stored, `1` = raw Deflate (`AETHPKG2`).
    pub method: u8,
}

#[derive(Clone, Debug)]
pub struct EmbeddedBundle {
    pub stub_size: u64,
    pub entries: Vec<BundleEntry>,
}

/// Inspect a PE `.exe` for an appended `AETHPKG2` (Deflate) or legacy `AETHPKG1` (raw) payload bundle.
pub fn read_embedded_bundle(exe_path: &Path) -> Option<EmbeddedBundle> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(exe_path).ok()?;
    let total = f.metadata().ok()?.len();
    if total < FOOTER_LEN as u64 {
        return None;
    }
    f.seek(SeekFrom::End(-(FOOTER_LEN as i64))).ok()?;
    let mut foot = [0u8; FOOTER_LEN];
    f.read_exact(&mut foot).ok()?;
    let is_v2 = match &foot[16..24] {
        m if m == BUNDLE_MAGIC_V2 => true,
        m if m == BUNDLE_MAGIC_V1 => false,
        _ => return None,
    };
    let start_off = u64::from_le_bytes(foot[0..8].try_into().ok()?);
    let count = u32::from_le_bytes(foot[8..12].try_into().ok()?) as usize;
    let stored_crc = u32::from_le_bytes(foot[12..16].try_into().ok()?);
    let payload_end = total - FOOTER_LEN as u64;
    if start_off >= payload_end || start_off > MAX_STUB_SIZE || count == 0 || count > 256 {
        return None;
    }
    if stored_crc != 0 {
        f.seek(SeekFrom::Start(start_off)).ok()?;
        let mut rem = payload_end - start_off;
        let mut crc = 0xFFFF_FFFFu32;
        let mut chunk = [0u8; 65_536];
        while rem > 0 {
            let want = (rem as usize).min(chunk.len());
            f.read_exact(&mut chunk[..want]).ok()?;
            crc = crc32_update(crc, &chunk[..want]);
            rem -= want as u64;
        }
        if crc32_finalize(crc) != stored_crc {
            return None;
        }
    }
    f.seek(SeekFrom::Start(start_off)).ok()?;
    let mut entries = Vec::with_capacity(count);
    let mut cur = start_off;
    for _ in 0..count {
        let mut nlen_b = [0u8; 2];
        f.read_exact(&mut nlen_b).ok()?;
        let nlen = u16::from_le_bytes(nlen_b) as usize;
        if nlen == 0 || nlen > 260 {
            return None;
        }
        let mut nb = vec![0u8; nlen];
        f.read_exact(&mut nb).ok()?;
        let name = String::from_utf8(nb).ok()?;
        if !is_safe_bundle_name(&name) {
            return None;
        }
        let (size, comp_size, method, hdr_extra) = if is_v2 {
            let mut hdr = [0u8; 17];
            f.read_exact(&mut hdr).ok()?;
            let orig = u64::from_le_bytes(hdr[0..8].try_into().ok()?);
            let comp = u64::from_le_bytes(hdr[8..16].try_into().ok()?);
            let m = hdr[16];
            if m > 1 || orig > MAX_ENTRY_SIZE || comp > MAX_ENTRY_SIZE {
                return None;
            }
            if m == 0 && orig != comp {
                return None;
            }
            if m == 1 && orig > BOMB_SIZE_FLOOR && orig > comp.saturating_mul(MAX_BOMB_RATIO) {
                return None;
            }
            (orig, comp, m, 17u64)
        } else {
            let mut sz_b = [0u8; 8];
            f.read_exact(&mut sz_b).ok()?;
            let sz = u64::from_le_bytes(sz_b);
            if sz > MAX_ENTRY_SIZE {
                return None;
            }
            (sz, sz, 0u8, 8u64)
        };
        cur = cur.checked_add(2 + nlen as u64 + hdr_extra)?;
        let data_off = cur;
        cur = cur.checked_add(comp_size)?;
        if cur > payload_end {
            return None;
        }
        f.seek(SeekFrom::Start(cur)).ok()?;
        entries.push(BundleEntry { name, offset: data_off, size, comp_size, method });
    }
    Some(EmbeddedBundle { stub_size: start_off, entries })
}

/// Pack `stub_exe` + all available payload binaries in `src_dir` into a single Deflate-compressed `AETHPKG2` `.exe`.
pub fn pack_bundle(stub_exe: &Path, src_dir: &Path, out_exe: &Path) -> Result<usize, String> {
    use std::io::Write;
    let stub_raw = std::fs::read(stub_exe).map_err(|e| format!("Failed to read stub {}: {e}", stub_exe.display()))?;
    // If stub itself already has a trailer, strip it so repacking stays clean.
    let stub_len = read_embedded_bundle(stub_exe)
        .map(|b| b.stub_size as usize)
        .unwrap_or(stub_raw.len())
        .min(stub_raw.len());
    let mut out = std::fs::File::create(out_exe).map_err(|e| format!("Failed to create {}: {e}", out_exe.display()))?;
    out.write_all(&stub_raw[..stub_len]).map_err(|e| e.to_string())?;
    let start_off = stub_len as u64;
    let mut count = 0u32;
    let mut crc = 0xFFFF_FFFFu32;
    for name in PAYLOAD_EXES {
        if name.eq_ignore_ascii_case("aethersetup.exe") {
            continue;
        }
        if !is_safe_bundle_name(name) {
            return Err(format!("Refusing unsafe bundle entry name: {name}"));
        }
        let p = src_dir.join(name);
        if !p.is_file() {
            continue;
        }
        let raw = std::fs::read(&p).map_err(|e| format!("Failed to read {name}: {e}"))?;
        if (raw.len() as u64) > MAX_ENTRY_SIZE {
            return Err(format!("Payload {name} exceeds {} MB limit", MAX_ENTRY_SIZE / (1024 * 1024)));
        }
        let deflated = aether_zip::deflate_bytes(&raw).map_err(|e| format!("Failed to compress {name}: {e}"))?;
        let (method, payload): (u8, &[u8]) = if deflated.len() < raw.len() {
            (1, &deflated)
        } else {
            (0, &raw)
        };
        let nb = name.as_bytes();
        let nlen_b = (nb.len() as u16).to_le_bytes();
        let orig_b = (raw.len() as u64).to_le_bytes();
        let comp_b = (payload.len() as u64).to_le_bytes();
        let m_b = [method];
        crc = crc32_update(crc, &nlen_b);
        crc = crc32_update(crc, nb);
        crc = crc32_update(crc, &orig_b);
        crc = crc32_update(crc, &comp_b);
        crc = crc32_update(crc, &m_b);
        crc = crc32_update(crc, payload);
        out.write_all(&nlen_b).map_err(|e| e.to_string())?;
        out.write_all(nb).map_err(|e| e.to_string())?;
        out.write_all(&orig_b).map_err(|e| e.to_string())?;
        out.write_all(&comp_b).map_err(|e| e.to_string())?;
        out.write_all(&m_b).map_err(|e| e.to_string())?;
        out.write_all(payload).map_err(|e| e.to_string())?;
        count += 1;
    }
    if count == 0 {
        return Err(format!("No payload binaries found in {}", src_dir.display()));
    }
    let checksum = crc32_finalize(crc);
    out.write_all(&start_off.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&count.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&checksum.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(BUNDLE_MAGIC_V2).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    Ok(count as usize)
}

const PAYLOAD_EXES: &[&str] = &[
    "aethershell.exe",
    "aetherisland.exe",
    "aetherwidgets.exe",
    "aetherboot.exe",
    "aetherguard.exe",
    "aethergov.exe",
    "aether-island-ctl.exe",
    "aether.exe",
    "aetherfiles.exe",
    "aethersettings.exe",
    "aethertaskmgr.exe",
    "aetherphotos.exe",
    "aethermedia.exe",
    "aethercleanup.exe",
    "aethernotepad.exe",
    "aethercalc.exe",
    "aetherclock.exe",
    "aethercalendar.exe",
    "aethersnip.exe",
    "aethervolmixer.exe",
    "aethercopy.exe",
    "aethersearch.exe",
    "aethercam.exe",
    "aetherrecorder.exe",
    "aethertools.exe",
    "aetherstore.exe",
    "aetherwall.exe",
    "aethersetup.exe",
    "LICENSE",
    "NOTICE",
    "THIRD_PARTY_NOTICES.txt",
    "data\\cities.txt",
    "lang\\de.txt",
    "lang\\es.txt",
    "lang\\id.txt",
    "lang\\pt-BR.txt",
    "lang\\ru.txt",
    "lang\\zh-CN.txt",
];

/// The language files lie in a folder of their own.
fn make_parent(file: &Path) {
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
}

fn default_install_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("AetherRS"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local\AetherRS"))
}

/// Where AetherRS is installed already, else the usual folder.
fn installed_dir() -> PathBuf {
    crate::reg::get_string(UNINSTALL_KEY, "InstallLocation")
        .map(|d| PathBuf::from(d.trim()))
        .filter(|d| d.is_absolute() && d.join("aethershell.exe").is_file())
        .unwrap_or_else(default_install_dir)
}

fn find_source_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("aethershell.exe").is_file() {
        return own;
    }
    let sib = own.join("install");
    if sib.join("aethershell.exe").is_file() {
        return sib;
    }
    own
}

/// Which parts of `plan::PROGRAMS` are installed. Everything else belongs to the core and always is.
/// All of them, until one is taken off the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstallModules {
    /// One bit per part that is left out.
    out: u32,
    /// Parts switched on by hand.
    woken: u32,
}

impl InstallModules {
    pub fn has(&self, part: usize) -> bool {
        self.out & (1 << part) == 0
    }

    fn woken(&self, part: usize) -> bool {
        self.woken & (1 << part) != 0
    }

    pub fn set(&mut self, part: usize, on: bool) {
        let bit = 1 << part;
        if on {
            self.woken |= self.out & bit;
            self.out &= !bit;
        } else {
            self.out |= bit;
            self.woken &= !bit;
        }
    }

    /// Record existing installed state during upgrade scan without marking the part as user-toggled.
    pub(crate) fn set_initial(&mut self, part: usize, on: bool) {
        let bit = 1 << part;
        if on {
            self.out &= !bit;
        } else {
            self.out |= bit;
        }
        self.woken &= !bit;
    }

    /// Whether anything of a group is installed.
    pub fn group(&self, group: u8) -> bool {
        plan::PROGRAMS.iter().enumerate().any(|(i, p)| p.group == group && self.has(i))
    }

    pub fn set_group(&mut self, group: u8, on: bool) {
        for (i, _) in plan::PROGRAMS.iter().enumerate().filter(|(_, p)| p.group == group) {
            self.set(i, on);
        }
    }

    /// Returns whether `exe_name` belongs to what was chosen.
    pub fn includes(&self, exe_name: &str) -> bool {
        plan::PROGRAMS.iter().position(|p| p.exes.iter().any(|e| e.eq_ignore_ascii_case(exe_name))).is_none_or(|i| self.has(i))
    }
}

/// Does Windows keep restore points on this PC? (System protection is on for the drive of Windows.)
pub fn keeps_restore_points() -> bool {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
    let off = |k: &str| crate::reg::get_dword_lm(k, "DisableSR").is_some_and(|v| v != 0);
    crate::reg::get_dword_lm(KEY, "RPSessionInterval").is_some_and(|v| v != 0) && !off(KEY) && !off(r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore")
}

/// A restore point was wanted and could not be made; the last page says so.
static NO_POINT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn point_missing() -> bool {
    NO_POINT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Best-effort native Windows System Restore Point via `srclient.dll!SRSetRestorePointW`
/// (zero PowerShell/WMI process spawns; gracefully skipped if non-elevated or System Protection is off).
fn try_create_restore_point(desc: &str) -> bool {
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    #[repr(C, packed(1))]
    struct RestorePointInfoW {
        event_type: u32,
        restore_pt_type: u32,
        sequence_number: i64,
        description: [u16; 256],
    }

    #[repr(C, packed(1))]
    struct StateMgrStatus {
        status: u32,
        sequence_number: i64,
    }

    type FnSrSetRestorePointW = unsafe extern "system" fn(*const RestorePointInfoW, *mut StateMgrStatus) -> i32;

    let dll_w = to_wide_z("srclient.dll");
    let Ok(lib) = (unsafe { LoadLibraryW(pcw(&dll_w)) }) else {
        return false;
    };
    let mut ok = false;
    if let Some(proc) = unsafe { GetProcAddress(lib, windows::core::PCSTR(b"SRSetRestorePointW\0".as_ptr())) } {
        // SAFETY: the documented type of SRSetRestorePointW.
        let func: FnSrSetRestorePointW = unsafe { std::mem::transmute(proc) };
        let mut rpi = RestorePointInfoW {
            event_type: 100,      // BEGIN_SYSTEM_CHANGE
            restore_pt_type: 0,   // APPLICATION_INSTALL
            sequence_number: 0,
            description: [0u16; 256],
        };
        for (i, ch) in desc.encode_utf16().take(255).enumerate() {
            rpi.description[i] = ch;
        }
        let mut st = StateMgrStatus { status: 0, sequence_number: 0 };
        if unsafe { func(&rpi, &mut st) } != 0 && st.status == 0 {
            rpi.event_type = 101; // END_SYSTEM_CHANGE
            rpi.sequence_number = st.sequence_number;
            let _ = unsafe { func(&rpi, &mut st) };
            ok = true;
        }
    }
    let _ = unsafe { FreeLibrary(lib) };
    ok
}

/// Move an existing installed binary aside before writing the new version.
/// If `<name>.prev` is still locked by a long-running helper from a previous upgrade (for example
/// `aether.exe mcp` spawned by an AI IDE), fall back to a unique `<name>.prev.<pid>.<n>` name so
/// upgrades never fail with Win32 error 32 (`ERROR_SHARING_VIOLATION`).
pub fn backup_for_replace(dst_dir: &Path, dst: &Path, name: &str) -> Option<PathBuf> {
    if !dst.is_file() {
        return None;
    }
    let primary = dst_dir.join(format!("{name}.prev"));
    let _ = std::fs::remove_file(&primary);
    if std::fs::rename(dst, &primary).is_ok() {
        return Some(primary);
    }
    let pid = std::process::id();
    for n in 0u32..32 {
        let alt = dst_dir.join(format!("{name}.prev.{pid}.{n}"));
        let _ = std::fs::remove_file(&alt);
        if std::fs::rename(dst, &alt).is_ok() {
            return Some(alt);
        }
    }
    None
}

/// Remove a `.prev` backup now, or ask Windows to delete it on next reboot if still locked.
fn remove_or_defer(path: &Path) {
    if std::fs::remove_file(path).is_ok() {
        return;
    }
    let w = HSTRING::from(path.as_os_str());
    unsafe {
        let _ = windows::Win32::Storage::FileSystem::MoveFileExW(
            PCWSTR(w.as_ptr()),
            PCWSTR::null(),
            windows::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT,
        );
    }
}

/// Best-effort removal of stale `*.prev` / `*.prev.<pid>.<n>` backup binaries once unlocked.
pub fn sweep_stale_prevs(dst_dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dst_dir) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".prev") || name.contains(".prev.") {
            remove_or_defer(&p);
        }
    }
}

pub fn perform_install(src_dir: &Path, dst_dir: &Path, dry_run: bool, mods: InstallModules) -> Result<String, String> {
    perform_install_progress(src_dir, dst_dir, dry_run, mods, |_, _| {})
}

pub fn perform_install_progress(
    src_dir: &Path,
    dst_dir: &Path,
    dry_run: bool,
    mods: InstallModules,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    on_progress(0.03, "Preparing installation...");
    if !dry_run {
        std::fs::create_dir_all(dst_dir).map_err(|e| format!("Failed to create {}: {e}", dst_dir.display()))?;
    }
    let mut copied = Vec::new();
    let mut total_kb = 0u64;
    // Track backups (`(dst, prev)`) and newly written files so a mid-install failure rolls back cleanly.
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut created: Vec<PathBuf> = Vec::new();
    let rollback = |backups: &[(PathBuf, PathBuf)], created: &[PathBuf]| {
        for p in created {
            let _ = std::fs::remove_file(p);
        }
        for (dst, bak) in backups.iter().rev() {
            if bak.is_file() {
                let _ = std::fs::remove_file(dst);
                aether_core::save::noted("installer: the old program back", std::fs::rename(bak, dst));
            }
        }
    };

    let self_exe = std::env::current_exe().ok();
    let embedded = self_exe.as_deref().and_then(read_embedded_bundle);

    if let (Some(exe), Some(bundle)) = (self_exe.as_deref(), embedded) {
        let mut src_f = std::fs::File::open(exe).map_err(|e| format!("Failed to read installer bundle: {e}"))?;
        let selected: Vec<&BundleEntry> = bundle.entries.iter().filter(|e| mods.includes(&e.name)).collect();
        let total_items = (selected.len() + 1).max(1) as f32;
        for (idx, ent) in selected.iter().enumerate() {
            let pct = 0.08 + 0.78 * (idx as f32 / total_items);
            on_progress(pct, &format!("Extracting {} ({}/{})...", ent.name, idx + 1, selected.len()));
            total_kb += ent.size / 1024;
            let dst = dst_dir.join(&ent.name);
            if !dry_run {
                let mut backed_up = false;
                if let Some(bak) = backup_for_replace(dst_dir, &dst, &ent.name) {
                    backups.push((dst.clone(), bak));
                    backed_up = true;
                }
                let step = (|| -> Result<(), String> {
                    if !is_safe_bundle_name(&ent.name) || ent.size > MAX_ENTRY_SIZE || ent.comp_size > MAX_ENTRY_SIZE {
                        return Err(format!("Rejected invalid bundle entry: {}", ent.name));
                    }
                    src_f.seek(SeekFrom::Start(ent.offset)).map_err(|e| e.to_string())?;
                    make_parent(&dst);
                    let mut out_f = std::fs::File::create(&dst)
                        .map_err(|e| format!("Failed to write {}: {e}", ent.name))?;
                    if ent.method == 1 {
                        use std::io::Write;
                        let mut comp = vec![0u8; ent.comp_size as usize];
                        src_f
                            .read_exact(&mut comp)
                            .map_err(|e| format!("Failed to read compressed {}: {e}", ent.name))?;
                        let raw = aether_zip::inflate_bytes_bounded(
                            &comp,
                            ent.size,
                            MAX_ENTRY_SIZE,
                            MAX_BOMB_RATIO,
                            BOMB_SIZE_FLOOR,
                        )
                        .map_err(|e| format!("Failed to decompress {}: {e}", ent.name))?;
                        out_f
                            .write_all(&raw)
                            .map_err(|e| format!("Failed to write {}: {e}", ent.name))?;
                    } else {
                        let copied_n = std::io::copy(&mut (&mut src_f).take(ent.size), &mut out_f)
                            .map_err(|e| format!("Failed to extract {}: {e}", ent.name))?;
                        if copied_n != ent.size {
                            return Err(format!("Truncated bundle entry {}", ent.name));
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = step {
                    rollback(&backups, &created);
                    return Err(e);
                }
                if !backed_up {
                    created.push(dst);
                }
            }
            copied.push(ent.name.clone());
        }
        // Install lightweight uninstaller stub (without the embedded payload trailer).
        on_progress(0.87, "Installing uninstaller stub...");
        total_kb += bundle.stub_size / 1024;
        if !dry_run {
            let dst_setup = dst_dir.join("aethersetup.exe");
            let step = (|| -> Result<(), String> {
                if bundle.stub_size > MAX_STUB_SIZE {
                    return Err("Uninstaller stub exceeds size limit".into());
                }
                src_f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                if dst_setup != exe {
                    if let Some(bak) = backup_for_replace(dst_dir, &dst_setup, "aethersetup.exe") {
                        backups.push((dst_setup.clone(), bak));
                    }
                    let mut out_stub = std::fs::File::create(&dst_setup)
                        .map_err(|e| format!("Failed to write aethersetup.exe: {e}"))?;
                    let copied_n = std::io::copy(&mut (&mut src_f).take(bundle.stub_size), &mut out_stub)
                        .map_err(|e| format!("Failed to extract uninstaller stub: {e}"))?;
                    if copied_n != bundle.stub_size {
                        return Err("Truncated uninstaller stub".into());
                    }
                }
                Ok(())
            })();
            if let Err(e) = step {
                rollback(&backups, &created);
                return Err(e);
            }
        }
        copied.push("aethersetup.exe".to_string());
    } else {
        let selected: Vec<&&str> = PAYLOAD_EXES.iter().filter(|n| mods.includes(n) && src_dir.join(n).is_file()).collect();
        let total_items = selected.len().max(1) as f32;
        for (idx, name) in selected.iter().enumerate() {
            let pct = 0.08 + 0.78 * (idx as f32 / total_items);
            on_progress(pct, &format!("Installing {} ({}/{})...", name, idx + 1, selected.len()));
            let src = src_dir.join(name);
            let sz = src.metadata().map(|m| m.len()).unwrap_or(0);
            total_kb += sz / 1024;
            let dst = dst_dir.join(name);
            if !dry_run && src != dst {
                let mut backed_up = false;
                // Rename running exe aside before replacing if needed.
                if let Some(bak) = backup_for_replace(dst_dir, &dst, name) {
                    backups.push((dst.clone(), bak));
                    backed_up = true;
                }
                make_parent(&dst);
                if let Err(e) = std::fs::copy(&src, &dst) {
                    rollback(&backups, &created);
                    return Err(format!("Failed to copy {name}: {e}"));
                }
                if !backed_up {
                    created.push(dst);
                }
            }
            copied.push((**name).to_string());
        }
    }
    if copied.is_empty() {
        return Err(format!("No AetherRS binaries found in {}", src_dir.display()));
    }
    if !dry_run {
        // Extraction succeeded: clean up temporary `.prev` rollback backups so upgrades leave zero stray files.
        for (_, bak) in &backups {
            remove_or_defer(bak);
        }
        sweep_stale_prevs(dst_dir);
        // Official installer uses `.prev` rollback; remove legacy `*-before-deploy-*.exe` dev backups
        // and superseded uncompressed `livewall-still.bmp` (replaced by lossless PNG in 0.8.0).
        prune_deploy_backups(dst_dir, 0);
        remove_or_defer(&dst_dir.join("livewall-still.bmp"));
        on_progress(0.91, "Registering AetherRS in Windows Apps & Start Menu...");
        for old in aether_shell_core::programs::apps::RETIRED {
            let _ = std::fs::remove_file(dst_dir.join(old));
            let _ = std::fs::remove_file(dst_dir.join(format!("{old}.prev")));
        }
        let manifest = dst_dir.join("install-manifest.txt");
        aether_core::save::keep(&manifest, copied.join("\n"));
        // Register per-user entry in Windows Settings > Apps > Installed apps.
        let uninst = format!("\"{}\" --uninstall --dir=\"{}\"", dst_dir.join("aethersetup.exe").display(), dst_dir.display());
        let icon = format!("{},0", dst_dir.join("aethersettings.exe").display());
        let _ = crate::reg::set_string(UNINSTALL_KEY, "DisplayName", "AetherRS Desktop Shell & Apps");
        let _ = crate::reg::set_string(UNINSTALL_KEY, "DisplayVersion", env!("CARGO_PKG_VERSION"));
        let _ = crate::reg::set_string(UNINSTALL_KEY, "Publisher", "AetherRS");
        let _ = crate::reg::set_string(UNINSTALL_KEY, "InstallLocation", &dst_dir.to_string_lossy());
        let _ = crate::reg::set_string(UNINSTALL_KEY, "DisplayIcon", &icon);
        let _ = crate::reg::set_string(UNINSTALL_KEY, "UninstallString", &uninst);
        let _ = crate::reg::set_dword(UNINSTALL_KEY, "EstimatedSize", total_kb.min(u32::MAX as u64) as u32);
        let _ = crate::reg::set_dword(UNINSTALL_KEY, "NoModify", 1);
        let _ = crate::reg::set_dword(UNINSTALL_KEY, "NoRepair", 1);
        on_progress(0.96, "Applying default settings & creating shortcuts...");
        seed_synced_defaults(dst_dir);
        create_start_menu_shortcut(dst_dir);
    }
    on_progress(1.0, "Installation complete!");
    let tag = if dry_run { "Dry-run verified" } else { "Installed" };
    Ok(format!(
        "{tag} {} components ({:.1} MB) to {}",
        copied.len(),
        total_kb as f64 / 1024.0,
        dst_dir.display()
    ))
}

/// Auto-rotate `*-before-deploy-*.exe` rollback files so each binary keeps at most `keep_per_bin` newest copies.
pub fn prune_deploy_backups(dir: &Path, keep_per_bin: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut groups: std::collections::BTreeMap<String, Vec<(std::time::SystemTime, PathBuf)>> =
        std::collections::BTreeMap::new();
    for ent in rd.flatten() {
        let path = ent.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".exe") {
            continue;
        }
        let Some((prefix, _)) = lower.split_once("-before-deploy-") else {
            continue;
        };
        let mtime = ent
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        groups.entry(prefix.to_string()).or_default().push((mtime, path));
    }
    for files in groups.values_mut() {
        files.sort_few_by(|a, b| b.0.cmp(&a.0));
        for (_, old) in files.iter().skip(keep_per_bin) {
            remove_or_defer(old);
        }
    }
}

/// Read and (when `AETHPKG2` compressed) safely inflate a single bundle entry with zip-bomb bounds.
fn read_bundle_entry(src_f: &mut std::fs::File, ent: &BundleEntry) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    if !is_safe_bundle_name(&ent.name) || ent.size > MAX_ENTRY_SIZE || ent.comp_size > MAX_ENTRY_SIZE {
        return Err(format!("Rejected invalid bundle entry: {}", ent.name));
    }
    src_f.seek(SeekFrom::Start(ent.offset)).map_err(|e| e.to_string())?;
    let mut raw_bytes = vec![0u8; ent.comp_size as usize];
    src_f
        .read_exact(&mut raw_bytes)
        .map_err(|e| format!("Failed to read {}: {e}", ent.name))?;
    if ent.method == 1 {
        aether_zip::inflate_bytes_bounded(
            &raw_bytes,
            ent.size,
            MAX_ENTRY_SIZE,
            MAX_BOMB_RATIO,
            BOMB_SIZE_FLOOR,
        )
        .map_err(|e| format!("Failed to decompress {}: {e}", ent.name))
    } else {
        Ok(raw_bytes)
    }
}

/// Launch a zero-modification Try-Out session from `%TEMP%\AetherRS-Try-<pid>`:
/// extracts core binaries without writing any registry keys, Startup entries, or Start Menu shortcuts.
/// When `timeout_minutes` is `Some(m)` (1..=120), waits for the session or timeout and cleans up `%TEMP%`.
pub fn perform_tryout(src_dir: &Path, dry_run: bool) -> Result<String, String> {
    perform_tryout_timed(src_dir, dry_run, None)
}

pub fn perform_tryout_timed(src_dir: &Path, dry_run: bool, timeout_minutes: Option<u32>) -> Result<String, String> {
    let tmp = std::env::temp_dir().join(format!("AetherRS-Try-{}", std::process::id()));
    let tryout_exes = ["aethershell.exe", "aethersettings.exe", "aetherfiles.exe", "aetherstore.exe"];
    if !dry_run {
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::create_dir_all(&tmp);
    }
    let self_exe = std::env::current_exe().ok();
    let embedded = self_exe.as_deref().and_then(read_embedded_bundle);
    let mut extracted = 0usize;
    if let (Some(exe), Some(bundle)) = (self_exe.as_deref(), embedded) {
        let mut src_f = std::fs::File::open(exe).map_err(|e| format!("Failed to read bundle: {e}"))?;
        for ent in &bundle.entries {
            if !tryout_exes.iter().any(|n| n.eq_ignore_ascii_case(&ent.name)) {
                continue;
            }
            if !dry_run {
                let buf = read_bundle_entry(&mut src_f, ent)?;
                std::fs::write(tmp.join(&ent.name), &buf)
                    .map_err(|e| format!("Failed to write {}: {e}", ent.name))?;
            }
            extracted += 1;
        }
    } else {
        for name in tryout_exes {
            let src = src_dir.join(name);
            if src.is_file() {
                if !dry_run {
                    std::fs::copy(&src, tmp.join(name)).map_err(|e| format!("Failed to write {name}: {e}"))?;
                }
                extracted += 1;
            }
        }
    }
    if extracted == 0 {
        return Err("No binaries available for Try-Out mode.".into());
    }
    if !dry_run {
        // Seed non-destructive settings.ini in %TEMP%\AetherRS-Try-<pid> (alongside Explorer, never replaces shell).
        let ini = tmp.join("settings.ini");
        if !ini.is_file() {
            aether_core::save::keep(&ini, "[shell]\r\ntheme=system\r\nglass=1\r\nmode=1\r\nshell_mode=sidebyside\r\n");
        }
        let shell = tmp.join("aethershell.exe");
        if shell.is_file() {
            if let Ok(mut child) = aether_core::start::Command::new(&shell).current_dir(&tmp).spawn() {
                if let Some(mins) = timeout_minutes {
                    let limit = std::time::Duration::from_secs(u64::from(mins.clamp(1, 120)) * 60);
                    let start = std::time::Instant::now();
                    while start.elapsed() < limit {
                        if let Ok(Some(_)) = child.try_wait() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_dir_all(&tmp);
                }
            }
        }
    }
    let tag = if dry_run { "Dry-run Try-Out ready" } else { "Try-Out launched" };
    Ok(format!("{tag} ({extracted} binaries in {} — zero registry changes).", tmp.display()))
}

/// The notch of whoever had AetherRS before looks and opens as it did: its shapes have other names since 0.8, and a new
/// one opens sooner. Asked once.
fn keep_notch(ini: &crate::ini::IniStore, update: bool) {
    use aether_schema::notch_look as look;
    if ini.get("setup", "notch").is_some() {
        return;
    }
    if update {
        let in_bar = ini.get("shell", "mode").as_deref().map(str::trim) == Some("3");
        let shape = ini.get("shell", look::SHAPE.key).unwrap_or_default();
        if let Some((to, curve)) = look::shape_before_0_8(&shape, in_bar) {
            let _ = ini.set("shell", look::SHAPE.key, to);
            let _ = ini.set("shell", look::CURVE.key, if curve { "1" } else { "0" });
        }
        if ini.get("shell", look::HOLD.key).is_none() {
            let _ = ini.set("shell", look::HOLD.key, "500");
        }
    }
    if update {
        // Whoever changed it keeps it when a theme is used.
        let own = |k: &&str| look::usual(k).is_some_and(|u| ini.get("shell", k).is_some_and(|v| v.trim() != u));
        if look::KEYS.iter().any(own) {
            let _ = ini.set("shell", look::OWN, "1");
        }
        // They know where it is.
        let _ = ini.set("shell", "notchintro", "1");
    }
    let _ = ini.set("setup", "notch", "1");
}

/// Seed out-of-the-box Windows Personalization & Desktop Widget sync defaults on fresh installs
/// without overwriting existing user `settings.ini` or `widgets.ini` files during upgrades.
fn seed_synced_defaults(dst_dir: &Path) {
    // Cache current Windows wallpaper so switching between Solid color and Picture restores it seamlessly.
    if crate::reg::get_string(crate::reg::OUR_KEY, "LastWallpaper").unwrap_or_default().trim().is_empty() {
        if let Some(wall) = crate::reg::get_string(r"Control Panel\Desktop", "WallPaper") {
            let trimmed = wall.trim();
            if !trimmed.is_empty() && Path::new(trimmed).is_file() {
                let _ = crate::reg::set_string(crate::reg::OUR_KEY, "LastWallpaper", trimmed);
            }
        }
    }

    // Seed settings.ini on fresh install with 2-way Windows Personalization sync & transparent Dock + Widgets ready.
    let settings_ini = dst_dir.join("settings.ini");
    let update = settings_ini.is_file();
    if !update {
        let default_settings = "\
[shell]\r\n\
theme=system\r\n\
glass=1\r\n\
mode=1\r\n\
wallsync=1\r\n\
wallpaperapps=1\r\n\
widgets=1\r\n\
desklayer=1\r\n\
\r\n\
[widgets]\r\n\
snap=1\r\n\
grid=16\r\n\
locked=0\r\n";
        aether_core::save::keep(&settings_ini, default_settings);
    }
    let ini = crate::ini::IniStore::from_path(settings_ini);
    keep_notch(&ini, update);

    // Seed widgets.ini on fresh install using the zero-dep aether-widget-sdk board engine.
    let widgets_ini = dst_dir.join("widgets.ini");
    if !widgets_ini.is_file() {
        let mut board = crate::widget_sdk::WidgetBoard::new();
        board.ensure("system", true);
        board.ensure("calendar", true);
        aether_core::save::keep(&widgets_ini, board.format_ini());
    }
}

fn start_menu_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join(r"Microsoft\Windows\Start Menu\Programs\AetherRS"))
}

/// Create a single clean Start Menu shortcut (`AetherRS.lnk` -> AetherRS Home app) using native
/// Win32 COM `IShellLinkW` + `IPersistFile` (zero `powershell.exe` process spawn).
fn create_start_menu_shortcut(dst_dir: &Path) {
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let Some(menu_dir) = start_menu_dir() else { return };
    let _ = std::fs::create_dir_all(&menu_dir);
    for old in ["AetherRS On.lnk", "AetherRS Off.lnk", "AetherRS Settings.lnk"] {
        let _ = std::fs::remove_file(menu_dir.join(old));
    }
    let exe = dst_dir.join("aethersettings.exe");
    if !exe.is_file() {
        return;
    }
    let lnk = menu_dir.join("AetherRS.lnk");
    let exe_w = to_wide_z(&exe.to_string_lossy());
    let dir_w = to_wide_z(&dst_dir.to_string_lossy());
    let desc_w = to_wide_z("AetherRS Desktop Shell & App Hub");
    let lnk_w = to_wide_z(&lnk.to_string_lossy());

    unsafe {
        let init_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) {
            let _ = link.SetPath(pcw(&exe_w));
            let _ = link.SetWorkingDirectory(pcw(&dir_w));
            let _ = link.SetIconLocation(pcw(&exe_w), 0);
            let _ = link.SetDescription(pcw(&desc_w));
            if let Ok(pf) = link.cast::<IPersistFile>() {
                let _ = pf.Save(pcw(&lnk_w), true);
            }
        }
        if init_ok {
            CoUninitialize();
        }
    }
}

fn remove_start_menu_shortcuts() {
    if let Some(menu_dir) = start_menu_dir() {
        let _ = std::fs::remove_dir_all(&menu_dir);
    }
}

pub fn perform_uninstall(dst_dir: &Path, dry_run: bool) -> Result<String, String> {
    perform_uninstall_progress(dst_dir, dry_run, |_, _| {})
}

/// Stop background CLI helper processes (`aether.exe`, e.g. `pcindex` background indexer)
/// running from `dst_dir` during uninstall so `aether.exe` and the list of file names can be removed cleanly.
/// Never touches user-facing applications.
fn stop_cli_helpers_in_dir(dst_dir: &Path) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };
    let target = dst_dir.join("aether.exe");
    let target_s = target.to_string_lossy().to_ascii_lowercase();
    let my_pid = std::process::id();
    let mut terminated = false;
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid != my_pid && crate::wide::from_wide(&pe.szExeFile).eq_ignore_ascii_case("aether.exe") {
                        let matches_dir = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                            .ok()
                            .map(|hp| {
                                let mut buf = [0u16; 1024];
                                let mut n = buf.len() as u32;
                                let ok = QueryFullProcessImageNameW(
                                    hp,
                                    PROCESS_NAME_WIN32,
                                    windows::core::PWSTR(buf.as_mut_ptr()),
                                    &mut n,
                                )
                                .is_ok();
                                let _ = CloseHandle(hp);
                                ok && String::from_utf16_lossy(&buf[..n as usize]).eq_ignore_ascii_case(&target_s)
                            })
                            .unwrap_or(true);
                        if matches_dir {
                            if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                                if TerminateProcess(hp, 0).is_ok() {
                                    terminated = true;
                                }
                                let _ = CloseHandle(hp);
                            }
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    if terminated {
        std::thread::sleep(std::time::Duration::from_millis(350));
    }
}

pub fn perform_uninstall_progress(
    dst_dir: &Path,
    dry_run: bool,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<String, String> {
    on_progress(0.05, "Reading installed component manifest...");
    let manifest = dst_dir.join("install-manifest.txt");
    let files: Vec<String> = if manifest.is_file() {
        std::fs::read_to_string(&manifest)
            .unwrap_or_default()
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        PAYLOAD_EXES.iter().map(|s| (*s).to_string()).collect()
    };
    let mut removed = 0usize;
    if !dry_run {
        // First, while nothing is changed yet and the user can still try again.
        if !aether_shell_core::takeover::apps_triggers::give_back_taskmgr(dst_dir) {
            return Err("Ctrl+Shift+Esc still opens the Task Manager of AetherRS. Allow the change when Windows asks, or no Task Manager could be opened afterwards. Nothing was removed".into());
        }
        // Politely ask open user-facing AetherRS apps to close (NEVER TerminateProcess user work!).
        if !crate::aether_settings::model::running_user_apps(true).is_empty() {
            on_progress(0.09, "Asking open AetherRS apps to close...");
            let still_open = crate::aether_settings::model::close_user_apps_gracefully(true, 10_000);
            if !still_open.is_empty() {
                let names: Vec<&str> = still_open.iter().map(|(_, n)| *n).collect();
                return Err(format!(
                    "Some AetherRS apps are still open ({}). Save your work, close them, and try removing AetherRS again.",
                    names.join(", ")
                ));
            }
        }
        // Safely stop desktop shell daemons only and ensure Windows Explorer desktop is active.
        on_progress(0.14, "Stopping AetherRS desktop & ensuring Windows Explorer is active...");
        let _ = crate::aether_settings::model::stop_desktop_shell_only(dst_dir, true);
        aether_shell_core::devices::screen_tint::neutral_after_shell();
        stop_cli_helpers_in_dir(dst_dir);
        on_progress(0.20, "Removing startup & Start Menu shortcuts...");
        crate::reg::delete_value(r"Software\Microsoft\Windows\CurrentVersion\Run", "AetherRS");
        aether_shell_core::takeover::apps_triggers::remove_all();
        aether_shell_core::takeover::to_windows::remove_shortcuts();
        let mut restored_widgets = false;
        if !aether_shell_core::takeover::logon_task::remove() && aether_shell_core::takeover::logon_task::active() {
            // Task may have been registered with admin rights during install; offer a single elevated cleanup
            // (which also restores Windows Widgets policy if AetherRS turned it off).
            let _ = remove_logon_task_elevated();
            restored_widgets = true;
        }
        if !restored_widgets && crate::win_widgets_policy::owned_by_aether() {
            let _ = crate::win_widgets_policy::set_via_uac(windows::Win32::Foundation::HWND::default(), false);
        }
        // N5: Silently restore any opt-in Windows components modified by AetherRS back to original state.
        aether_shell_core::takeover::win_components::restore_all_to_original();
        aether_shell_core::takeover::handlers::give_back();
        aether_shell_core::programs::apps::forget_all();
        remove_start_menu_shortcuts();
        let total = files.len().max(1) as f32;
        for (idx, f) in files.iter().enumerate() {
            let pct = 0.24 + 0.62 * (idx as f32 / total);
            on_progress(pct, &format!("Removing {} ({}/{})...", f, idx + 1, files.len()));
            let prev = dst_dir.join(format!("{f}.prev"));
            if prev.is_file() {
                let _ = std::fs::remove_file(&prev);
            }
            if f.eq_ignore_ascii_case("aethersetup.exe") {
                continue;
            }
            let p = dst_dir.join(f);
            if p.is_file() && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
        sweep_stale_prevs(dst_dir);
        // Official installer uses `.prev` rollback; remove legacy `*-before-deploy-*.exe` dev backups
        // and superseded uncompressed `livewall-still.bmp` (replaced by lossless PNG in 0.8.0).
        prune_deploy_backups(dst_dir, 0);
        remove_or_defer(&dst_dir.join("livewall-still.bmp"));
        on_progress(0.90, "Cleaning per-user registry & file associations...");
        let _ = std::fs::remove_file(&manifest);
        for d in ["lang", "data"] {
            let _ = std::fs::remove_dir(dst_dir.join(d)); // only when empty
        }
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(HSTRING::from(UNINSTALL_KEY).as_ptr()));
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(HSTRING::from(r"Software\AetherRS").as_ptr()));
            for progid in [
                r"Software\Classes\AetherRS.Photos.Image",
                r"Software\Classes\AetherRS.MediaPlayer.Audio",
                r"Software\Classes\AetherRS.MediaPlayer.Video",
                r"Software\Classes\AetherRS.Notepad.Text",
            ] {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(HSTRING::from(progid).as_ptr()));
            }
        }
        forget_what_was_noted(dst_dir);
        // The search index is always here, also when AetherRS was installed in another folder.
        crate::pcindex::forget();
        // Task Manager's note that AetherRS or its Apps-only triggers were switched on or off.
        crate::reg::delete_value(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run", "AetherRS");
        crate::reg::delete_value(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run", "AetherRSTriggers");
        // Clean up any leftover Try-Out sandbox directory.
        on_progress(0.96, "Removing temporary sandbox files...");
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("AetherRS-TryOut"));
        for name in ["AetherRS Photos", "AetherRS Media Player", "AetherRS Notepad"] {
            crate::reg::delete_value(r"Software\RegisteredApplications", name);
        }
        crate::reg::delete_value(crate::reg::OUR_KEY, "AppsRegistered");
        crate::reg::delete_value(crate::reg::OUR_KEY, crate::aether_settings::model::setup::PENDING);
    } else {
        removed = files.len();
    }
    on_progress(1.0, "Uninstall complete! Windows 11 desktop restored.");
    let tag = if dry_run { "Dry-run would remove" } else { "Uninstalled" };
    Ok(format!("{tag} {removed} files, stopped related processes, and kept Explorer desktop intact."))
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let mut dst_dir = installed_dir();
    let mut silent = false;
    let mut uninstall = false;
    let mut tryout = false;
    let mut try_minutes: Option<u32> = None;
    let mut dry_run = false;
    let mut enable_startup = false;
    let mut preview = None;
    let mut pack_out: Option<PathBuf> = None;
    // The copy with administrator rights, see `ask_admin`.
    let (mut task_dir, mut task_user, mut only_admin, mut remove_task) = (None::<PathBuf>, String::new(), false, false);
    let mut pack_src: Option<PathBuf> = None;
    let mut win_widgets_cmd: Option<bool> = None;
    let mut disable_win_widgets_admin = false;
    let mut keep_win_widgets = false;
    // For setting up many PCs the same way: everything the advanced page offers.
    let (mut without, mut set, mut alongside, mut apps_only, mut no_shortcut, mut restore_point) = (Vec::new(), Vec::new(), false, false, false, false);
    let mut only: Option<String> = None;
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    let mut ai = 0usize;
    while ai < cli_args.len() {
        let a = cli_args[ai].as_str();
        ai += 1;
        if a.eq_ignore_ascii_case("--silent") {
            silent = true;
        } else if a.eq_ignore_ascii_case("--uninstall") {
            uninstall = true;
        } else if a.eq_ignore_ascii_case("--tryout") {
            tryout = true;
        } else if a.eq_ignore_ascii_case("--try") {
            tryout = true;
            silent = true;
            if let Some(next_m) = cli_args.get(ai).and_then(|s| s.parse::<u32>().ok()) {
                try_minutes = Some(next_m.clamp(1, 120));
                ai += 1;
            }
        } else if let Some(m) = a.strip_prefix("--try=") {
            tryout = true;
            silent = true;
            try_minutes = m.trim().parse::<u32>().ok().map(|v| v.clamp(1, 120));
        } else if a.eq_ignore_ascii_case("--dry-run") {
            dry_run = true;
        } else if a.eq_ignore_ascii_case("--startup") {
            enable_startup = true;
        } else if a.eq_ignore_ascii_case("--alongside") {
            alongside = true;
        } else if a.eq_ignore_ascii_case("--apps-only") {
            apps_only = true;
        } else if a.eq_ignore_ascii_case("--no-shortcut") {
            no_shortcut = true;
        } else if a.eq_ignore_ascii_case("--restore-point") {
            restore_point = true;
        } else if a.eq_ignore_ascii_case("--disable-win-widgets") {
            disable_win_widgets_admin = true;
        } else if a.eq_ignore_ascii_case("--keep-win-widgets") {
            keep_win_widgets = true;
        } else if let Some(v) = a.strip_prefix("--win-widgets=") {
            win_widgets_cmd = Some(v.trim() == "0");
        } else if let Some(p) = a.strip_prefix("--without=") {
            without.push(p.to_string());
        } else if let Some(p) = a.strip_prefix("--only=") {
            only = Some(p.to_string());
        } else if let Some(p) = a.strip_prefix("--set=") {
            set.push(p.to_string());
        } else if let Some(p) = a.strip_prefix("--preview=") {
            // Look at one page; nothing is installed or removed.
            dry_run = true;
            preview = Page::named(p);
        } else if let Some(d) = a.strip_prefix("--dir=") {
            dst_dir = PathBuf::from(d.trim_matches('"'));
        } else if let Some(d) = a.strip_prefix("--sign-in-task=") {
            task_dir = Some(PathBuf::from(d.trim_matches('"')));
        } else if a.eq_ignore_ascii_case("--admin-steps") {
            only_admin = true;
        } else if a.eq_ignore_ascii_case("--remove-sign-in-task") {
            remove_task = true;
        } else if let Some(u) = a.strip_prefix("--for=") {
            task_user = u.trim_matches('"').to_string();
        } else if let Some(p) = a.strip_prefix("--pack-out=") {
            pack_out = Some(PathBuf::from(p.trim_matches('"')));
        } else if let Some(p) = a.strip_prefix("--pack-src=") {
            pack_src = Some(PathBuf::from(p.trim_matches('"')));
        }
    }

    if let Some(disable) = win_widgets_cmd {
        return i32::from(!crate::win_widgets_policy::apply_in_elevated_process(disable));
    }
    if remove_task {
        let task_ok = aether_shell_core::takeover::logon_task::remove();
        if crate::win_widgets_policy::owned_by_aether() {
            let _ = crate::win_widgets_policy::apply_in_elevated_process(false);
        }
        return i32::from(!task_ok);
    }
    if only_admin || task_dir.is_some() {
        // The copy with administrator rights: 1 = no task, 2 = no restore point, 4 = widgets policy unchanged.
        if restore_point {
            let_restore_service_in();
        }
        let no_point = restore_point && !try_create_restore_point("Before AetherRS");
        let no_task = task_dir.is_some_and(|dir| {
            let user = if task_user.is_empty() { aether_shell_core::takeover::logon_task::user() } else { task_user };
            aether_shell_core::takeover::logon_task::create_for(&user, &dir).is_err()
        });
        let no_widgets = disable_win_widgets_admin
            && !crate::win_widgets_policy::apply_in_elevated_process(true);
        return i32::from(no_task) | (i32::from(no_point) << 1) | (i32::from(no_widgets) << 2);
    }
    let src_dir = pack_src.unwrap_or_else(find_source_dir);
    if let Some(out) = pack_out {
        let Ok(self_exe) = std::env::current_exe() else { return 1 };
        return match pack_bundle(&self_exe, &src_dir, &out) {
            Ok(_) => 0,
            Err(_) => 1,
        };
    }
    if let Some(name) = only {
        return match add_program(&src_dir, &dst_dir, &name) {
            Ok(()) => 0,
            Err(e) => {
                crate::log::log(&format!("installer: {name} was not added: {e}"));
                1
            }
        };
    }
    let again = dst_dir.join("aethershell.exe").is_file();
    let mut plan = if again { plan::Plan::of(&dst_dir) } else { plan::Plan::default() };
    plan.with_windows |= enable_startup;
    plan.shortcut &= !no_shortcut;
    if keep_win_widgets {
        plan.disable_win_widgets = false;
    }
    // Windows asks for an administrator once in any case when AetherRS starts with it; the way back comes along.
    plan.restore_point = restore_point || !again && !silent && !uninstall && plan.with_windows && keeps_restore_points();
    if apps_only {
        plan.pick(plan::MODE, 2);
    } else if alongside {
        plan.pick(plan::MODE, 1);
    }
    // A mistyped wish must not be ignored: nothing is installed then.
    if !without.iter().all(|n| plan.leave_out(n)) || !set.iter().all(|s| plan.set_text(s)) {
        return 2;
    }
    if tryout && silent {
        return if perform_tryout_timed(&src_dir, dry_run, try_minutes).is_ok() { 0 } else { 1 };
    }
    if silent {
        let res = if uninstall {
            perform_uninstall(&dst_dir, dry_run)
        } else {
            let task = !dry_run && first_steps(&dst_dir, plan.with_windows && !plan.apps_only(), plan.restore_point, plan.disable_win_widgets, false, 0);
            let r = perform_install(&src_dir, &dst_dir, dry_run, plan.mods);
            if r.is_ok() && !dry_run {
                plan.apply(&dst_dir);
                switch_to_new_version(&dst_dir, plan.apps_only());
                crate::updates::news::tell(&dst_dir, again, &plan.new_names());
            } else if task && !again {
                aether_shell_core::takeover::logon_task::remove();
            }
            r
        };
        return if res.is_ok() { 0 } else { 1 };
    }

    let languages = languages(&src_dir);
    let set = crate::ini::IniStore::from_path(dst_dir.join("settings.ini")).get("shell", "language");
    // An installation without a choice speaks English; a new one starts in the language of Windows.
    let wish = set.unwrap_or_else(|| if again { "en".into() } else { windows_language() });
    let language = fitting(&languages, &wish);
    speak(&languages[language]);
    let page = preview.unwrap_or(if uninstall {
        Page::Confirm
    } else if again {
        Page::Update
    } else {
        Page::Start
    });
    window::show(window::Start {
        src: src_dir,
        dst: dst_dir,
        dry_run,
        page,
        again,
        plan,
        languages,
        language,
    })
}

/// A language the installer can speak. `text` is its file; English needs none.
pub struct Language {
    pub code: String,
    pub name: String,
    text: Option<String>,
}

/// (file, bytes) of everything that can be installed.
fn sizes(src_dir: &Path) -> Vec<(String, u64)> {
    if let Some(b) = std::env::current_exe().ok().as_deref().and_then(read_embedded_bundle) {
        return b.entries.iter().map(|e| (e.name.clone(), e.size)).collect();
    }
    PAYLOAD_EXES.iter().filter_map(|n| Some((n.to_string(), src_dir.join(n).metadata().ok()?.len()))).collect()
}

/// The languages in the installer itself, or next to it when it holds nothing. English is first.
fn languages(src_dir: &Path) -> Vec<Language> {
    let mut files: Vec<(String, String)> = Vec::new();
    let exe = std::env::current_exe().unwrap_or_default();
    if let (Some(bundle), Ok(mut f)) = (read_embedded_bundle(&exe), std::fs::File::open(&exe)) {
        for e in bundle.entries.iter().filter(|e| e.name.starts_with("lang\\") && e.size < 4 << 20) {
            if let Ok(b) = read_bundle_entry(&mut f, e) {
                files.push((e.name.clone(), String::from_utf8_lossy(&b).into_owned()));
            }
        }
    } else {
        for name in PAYLOAD_EXES.iter().filter(|n| n.starts_with("lang\\")) {
            if let Ok(t) = std::fs::read_to_string(src_dir.join(name)) {
                files.push(((*name).to_string(), t));
            }
        }
    }
    let mut v: Vec<Language> = files
        .into_iter()
        .filter_map(|(file, text)| {
            // First line: "# Deutsch"
            let name = text.lines().next()?.trim_start_matches('\u{feff}').strip_prefix('#')?.trim().to_string();
            let code = file.strip_prefix("lang\\")?.strip_suffix(".txt")?.to_string();
            Some(Language { code, name, text: Some(text) })
        })
        .collect();
    v.sort_few_by_key(|l| l.name.to_lowercase());
    v.insert(0, Language { code: "en".into(), name: "English".into(), text: None });
    v
}

/// From now on everything is written in this language.
fn speak(l: &Language) {
    crate::lang::set(l.text.as_deref());
}

/// The language for a name such as "de-AT": the same one, else one of the same family, else English.
fn fitting(all: &[Language], wish: &str) -> usize {
    let wish = wish.trim();
    let family = |s: &str| s.split('-').next().unwrap_or("").to_ascii_lowercase();
    // Traditional Chinese is another script: English is easier to read there than simplified characters.
    let other_script = ["zh-tw", "zh-hk", "zh-mo", "zh-hant"].iter().any(|t| wish.to_ascii_lowercase().starts_with(t));
    all.iter()
        .position(|l| l.code.eq_ignore_ascii_case(wish))
        .or_else(|| all.iter().position(|l| !other_script && family(&l.code) == family(wish)))
        .unwrap_or(0)
}

fn windows_language() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES};
    let mut b = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut b), LOCALE_ALLOW_NEUTRAL_NAMES) };
    String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize])
}

/// What AetherRS wrote down by itself while it ran: names of files, notifications, what happened when. It goes with the
/// programs. Settings and what somebody made (tags, notes, calendars, rules) stay for a later installation.
fn forget_what_was_noted(dir: &Path) {
    const FILES: [&str; 15] = [
        "live-info.txt", "crash.log",
        "names.idx", "search.idx", "notif_history.txt", "battery-history.dat", "tray-icons.dat", "boot.log", "files-session.txt", "calendar-login.ini",
        "copy-undo.txt", "recent.txt", "vdesk-hidden.txt", "updating.flag", "cal_accounts.dat",
    ];
    for f in FILES {
        let _ = std::fs::remove_file(dir.join(f));
    }
    for d in ["logs", "tag-index"] {
        let _ = std::fs::remove_dir_all(dir.join(d));
    }
}

/// What comes before the first file: a restore point, and the task that shows the desktop right after signing in.
/// Windows asks for an administrator at most once for both. Without the task, AetherRS starts with the other startup
/// programs. True = the task is there.
/// `owner` = the window the question belongs to (0 = none).
fn first_steps(dst_dir: &Path, with_windows: bool, point: bool, disable_win_widgets: bool, may_ask: bool, owner: isize) -> bool {
    use windows::Win32::Foundation::E_ACCESSDENIED;
    // SAFETY: no parameters.
    let admin = unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool();
    let mut point_missing = point;
    if point && admin {
        point_missing = !try_create_restore_point("Before AetherRS");
    }
    let want_widgets_off = disable_win_widgets
        && matches!(crate::win_widgets_policy::state(), crate::win_widgets_policy::PolicyState::WindowsOn);
    let mut widgets_pending = want_widgets_off;
    if want_widgets_off && admin {
        if crate::win_widgets_policy::apply_in_elevated_process(true) {
            let _ = crate::reg::set_our_dword("WinWidgetsPolicyOwned", 1);
            widgets_pending = false;
        }
    }
    let mut task = false;
    let mut denied = false;
    if with_windows {
        match aether_shell_core::takeover::logon_task::create(dst_dir) {
            Ok(()) => task = true,
            Err(e) => {
                denied = e.code() == E_ACCESSDENIED;
                crate::log::log(&format!("installer: no sign-in task yet: {e}"));
            }
        }
    }
    if may_ask && (denied || (point_missing && !admin) || (widgets_pending && !admin)) {
        let (no_task, no_point, no_widgets) = ask_admin(
            denied.then_some(dst_dir),
            point_missing && !admin,
            widgets_pending && !admin,
            owner,
        );
        task |= denied && !no_task;
        point_missing = point && if admin { point_missing } else { no_point };
        if widgets_pending && !no_widgets {
            let _ = crate::reg::set_our_dword("WinWidgetsPolicyOwned", 1);
        }
    }
    NO_POINT.store(point_missing, std::sync::atomic::Ordering::Relaxed);
    task
}

/// A folder as an argument. A backslash before the closing quotation mark would take the mark into the text.
fn quoted_folder(d: &Path) -> String {
    let text = d.display().to_string();
    let bare = text.trim_end_matches('\\');
    // `C:` alone would be the current folder of that drive: its root keeps the backslash, doubled.
    if bare.ends_with(':') { format!("\"{bare}\\\\\"") } else { format!("\"{bare}\"") }
}

/// Windows' restore service calls back into the program that asks: this says who may.
fn let_restore_service_in() {
    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: PCWSTR, revision: u32, sd: *mut PSECURITY_DESCRIPTOR, size: *mut u32) -> i32;
    }
    use windows::Win32::Security::PSECURITY_DESCRIPTOR;
    use windows::Win32::System::Com::{CoInitializeEx, CoInitializeSecurity, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IDENTIFY};
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: once, at the start of a short process of our own; the descriptor stays until it ends.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // Local service, network service, this account, the system, and administrators.
        let who = windows::core::w!("O:BAG:BAD:(A;;0x3;;;LS)(A;;0x3;;;NS)(A;;0x3;;;PS)(A;;0x3;;;SY)(A;;0x3;;;BA)");
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(who, 1, &mut sd, std::ptr::null_mut()) != 0 {
            if let Err(e) = CoInitializeSecurity(Some(sd), -1, None, None, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IDENTIFY, None, EOAC_NONE, None) {
                crate::log::log(&format!("installer: restore point without COM security: {e}"));
            }
        }
    }
}

fn remove_logon_task_elevated() -> bool {
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = HSTRING::from(exe.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: windows::core::w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: windows::core::w!("--remove-sign-in-task"),
        nShow: windows::Win32::UI::WindowsAndMessaging::SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info).is_ok() && !info.hProcess.is_invalid() {
            WaitForSingleObject(info.hProcess, 30_000);
            let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
        }
    }
    !aether_shell_core::takeover::logon_task::active()
}

/// The same through a second copy with administrator rights, for the account that is installing.
/// Returns what is missing afterwards: (the task, the restore point, windows widgets policy).
fn ask_admin(task_for: Option<&Path>, point: bool, disable_win_widgets: bool, owner: isize) -> (bool, bool, bool) {
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let Ok(exe) = std::env::current_exe() else { return (true, true, true) };
    let exe = HSTRING::from(exe.as_os_str());
    let mut args = String::from("--admin-steps");
    if point {
        args += " --restore-point";
    }
    if disable_win_widgets {
        args += " --disable-win-widgets";
    }
    if let Some(d) = task_for {
        args += &format!(" --sign-in-task={} --for=\"{}\"", quoted_folder(d), aether_shell_core::takeover::logon_task::user());
    }
    let args = HSTRING::from(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        // With a window of its own the question can't come up behind others.
        hwnd: windows::Win32::Foundation::HWND(owner as *mut _),
        lpVerb: windows::core::w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        ..Default::default()
    };
    let mut code = 7u32;
    // SAFETY: the texts live until the function returns; the handle is closed once.
    unsafe {
        if ShellExecuteExW(&mut info).is_err() || info.hProcess.is_invalid() {
            return (true, true, true); // refused
        }
        // A restore point takes up to a minute or two.
        WaitForSingleObject(info.hProcess, if point { 240_000 } else { 60_000 });
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
    }
    // Anything else means that it was ended or never finished.
    if code > 7 {
        return (true, true, true);
    }
    (code & 1 != 0, code & 2 != 0, code & 4 != 0)
}

static SWITCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The desktop changed to the new version during the update, so nobody has to sign out.
pub fn switched() -> bool {
    SWITCHED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Set for `aetherboot` while the running version is replaced.
pub use aether_shell_core::NEW_VERSION;

/// One part that was left out, added to the version that is installed. Nothing else changes and nothing is restarted.
/// (`--only=calc`, used by "Install" in Settings.)
fn add_program(src_dir: &Path, dir: &Path, name: &str) -> Result<(), String> {
    let part = plan::part(name).map(|i| &plan::PROGRAMS[i]).ok_or("no such program")?;
    if !dir.join("aethersettings.exe").is_file() {
        return Err("AetherRS is not installed".into());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = read_embedded_bundle(&me);
    for exe in part.exes {
        let bytes = match &bundle {
            Some(b) => {
                let entry = b.entries.iter().find(|e| e.name.eq_ignore_ascii_case(exe)).ok_or(format!("{exe} is not in this setup"))?;
                read_bundle_entry(&mut std::fs::File::open(&me).map_err(|e| e.to_string())?, entry)?
            }
            None => std::fs::read(src_dir.join(exe)).map_err(|e| format!("{exe}: {e}"))?,
        };
        let to = dir.join(exe);
        // It is there already, perhaps open: nothing to do.
        if to.is_file() {
            continue;
        }
        std::fs::write(&to, bytes).map_err(|e| format!("{exe}: {e}"))?;
        let list = dir.join("install-manifest.txt");
        let mut lines = std::fs::read_to_string(&list).unwrap_or_default();
        if !lines.lines().any(|l| l.trim().eq_ignore_ascii_case(exe)) {
            lines += if lines.is_empty() || lines.ends_with('\n') { "" } else { "\n" };
            lines += exe;
            aether_core::save::keep(&list, lines);
        }
    }
    let ini = crate::ini::IniStore::from_path(dir.join("settings.ini"));
    ini.set(part.switch.0, part.switch.1, "1").map_err(|e| format!("settings.ini: {e}"))?;
    aether_shell_core::programs::apps::sync();
    Ok(())
}

/// After an update: the desktop that is running is still the old one. Ends it and starts the new one; other programs
/// stay open. Does nothing when AetherRS isn't running. Then the same for the programs without a window.
fn switch_to_new_version(dir: &Path, apps_only: bool) {
    if !apps_only {
        switch_desktop(dir);
    }
    switch_helpers(dir);
}

/// The programs that run beside the desktop and outlive it: the live wallpaper, the governor, and the shortcuts of
/// "Apps only". What runs is ended and started again from its new file; what doesn't run stays off.
fn switch_helpers(dir: &Path) {
    use crate::aether_settings::model::{is_process_running, terminate_by_name};
    use aether_shell_core::takeover::apps_triggers;
    let gone = |exe: &str| {
        for _ in 0..40 {
            if !is_process_running(exe) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    };
    let start = |exe: &str, args: &[&str]| {
        // No black window: two of them are programs for the terminal.
        let started = aether_core::start::Command::new(dir.join(exe)).args(args).current_dir(dir).creation_flags(0x0800_0000).spawn();
        aether_core::save::noted(exe, started);
    };
    if is_process_running("aetherwall.exe") {
        start("aetherwall.exe", &["--exit"]);
        if !gone("aetherwall.exe") {
            terminate_by_name("aetherwall.exe");
        }
        // It looks at the settings itself and ends when it is switched off.
        start("aetherwall.exe", &[]);
    }
    if is_process_running("aethergov.exe") {
        terminate_by_name("aethergov.exe");
        gone("aethergov.exe");
        start("aethergov.exe", &["run", "--hidden"]);
    }
    if apps_triggers::is_running() {
        apps_triggers::stop();
        start("aetherguard.exe", &["triggers"]);
    }
}

fn switch_desktop(dir: &Path) {
    use crate::aether_settings::model::{is_process_running, shell_running, terminate_by_name};
    use std::time::Duration;
    let start = |exe: &str, arg: Option<&str>| aether_core::start::Command::new(dir.join(exe)).args(arg).current_dir(dir).spawn();
    let wait = |ms: u64, done: &dyn Fn() -> bool| {
        let until = std::time::Instant::now() + Duration::from_millis(ms);
        while !done() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(150));
        }
        done()
    };
    if !shell_running() {
        return;
    }
    // With a starter that looks after it, AetherRS is the whole desktop; otherwise it runs beside Explorer.
    let full = is_process_running("aetherboot.exe");
    if full {
        // The new starter takes over the desktop that is running.
        terminate_by_name("aetherboot.exe");
        wait(3000, &|| !is_process_running("aetherboot.exe"));
        if start("aetherboot.exe", Some("--no-startup")).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
    let gone = {
        // The starter must put the new one in its place at once: Windows starts Explorer when no desktop is there.
        let _ = crate::reg::set_our_dword(NEW_VERSION, u32::from(full));
        if let Ok(mut c) = start("aethershell.exe", Some("--exit")) {
            let _ = c.wait();
        }
        wait(10_000, &|| !shell_running())
    };
    if gone && !full {
        let _ = start("aethershell.exe", None);
    }
    let there = gone && wait(20_000, &shell_running);
    crate::log::log(&format!("installer: change to the new version: old one gone={gone}, new one there={there}"));
    SWITCHED.store(there, std::sync::atomic::Ordering::Relaxed);
}

fn start_with_windows(dst_dir: &Path, full_shell: bool) {
    let cmd = crate::aether_settings::model::startup_command_for(dst_dir, full_shell);
    let _ = crate::reg::set_string(r"Software\Microsoft\Windows\CurrentVersion\Run", "AetherRS", &cmd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_follows_windows() {
        let l = |c: &str| Language { code: c.into(), name: c.into(), text: None };
        let all = [l("en"), l("id"), l("de"), l("pt-BR"), l("zh-CN")];
        let pick = |w| all[fitting(&all, w)].code.as_str();
        assert_eq!(pick("id-ID"), "id");
        assert_eq!(pick("de-AT"), "de");
        assert_eq!(pick("pt-PT"), "pt-BR");
        assert_eq!(pick("zh-CN"), "zh-CN");
        assert_eq!(pick("zh-TW"), "en");
        assert_eq!(pick("fr-FR"), "en");
        assert_eq!(pick(""), "en");
    }

    #[test]
    fn removal_forgets_notes_but_keeps_settings() {
        let d = std::env::temp_dir().join(format!("aether-forget-{}", std::process::id()));
        std::fs::create_dir_all(d.join("logs")).unwrap();
        for f in ["names.idx", "notif_history.txt", "boot.log", "logs/crash.log", "settings.ini", "widgets.ini", "file-tags.ini", "mine.txt"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        forget_what_was_noted(&d);
        let mut left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(left, ["file-tags.ini", "mine.txt", "settings.ini", "widgets.ini"]);
    }

    #[test]
    fn an_update_keeps_how_the_notch_looks() {
        let file = std::env::temp_dir().join(format!("aether-notch-shape-{}.ini", std::process::id()));
        let ini = crate::ini::IniStore::from_path(file.clone());
        let now = |key: &str| ini.get("shell", key);
        std::fs::write(&file, "[shell]\r\nmode=3\r\nnotchshape=1\r\n").unwrap();
        keep_notch(&ini, true);
        assert_eq!((now("notchshape").as_deref(), now("notchcurve").as_deref(), now("notchhold").as_deref()), (Some("3"), Some("1"), Some("500")));
        // Attached was chosen later: another update leaves it.
        let _ = ini.set("shell", "notchshape", "1");
        keep_notch(&ini, true);
        assert_eq!(now("notchshape").as_deref(), Some("1"));
        std::fs::write(&file, "[shell]\r\nmode=1\r\nnotchshape=2\r\nnotchhold=0\r\n").unwrap();
        keep_notch(&ini, true);
        assert_eq!((now("notchshape").as_deref(), now("notchcurve").as_deref(), now("notchhold").as_deref()), (Some("1"), Some("0"), Some("0")));
        std::fs::write(&file, "[shell]\r\nmode=1\r\n").unwrap();
        keep_notch(&ini, false);
        assert_eq!((now("notchshape"), now("notchhold"), now("notchown"), now("notchintro")), (None, None, None, None));
        std::fs::write(&file, "[shell]\r\nnotchopacity=60\r\nnotchshape=0\r\n").unwrap();
        keep_notch(&ini, true);
        assert_eq!((now("notchown").as_deref(), now("notchintro").as_deref()), (Some("1"), Some("1")));
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn failures_are_said_in_plain_words() {
        assert!(view::reason("Failed to write a.exe: There is not enough space on the disk. (os error 112)").contains("free space"));
        assert!(view::reason("Failed to write a.exe: Access is denied. (os error 5)").contains("did not allow"));
        assert!(view::reason("Failed to copy a.exe: in use (os error 32)").contains("in use"));
        assert!(view::reason("No AetherRS binaries found").contains("try again"));
    }

    #[test]
    fn pack_and_read_bundle_roundtrip_and_dry_run() {
        let base = std::env::temp_dir().join(format!("aether_inst_test_{}", std::process::id()));
        let src = base.join("src");
        let dst = base.join("dst");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&src).unwrap();

        let stub = src.join("aethersetup.exe");
        std::fs::write(&stub, b"MZSTUBHEADER").unwrap();
        std::fs::write(src.join("aethershell.exe"), b"SHELL_BYTES_1234").unwrap();
        std::fs::write(src.join("aether-island-ctl.exe"), b"ISLAND_CTL_5678").unwrap();
        std::fs::write(src.join("aethergov.exe"), b"GOV_BYTES").unwrap();

        let out = base.join("AetherRS-Setup.exe");
        let packed = pack_bundle(&stub, &src, &out).unwrap();
        assert_eq!(packed, 3);

        let bundle = read_embedded_bundle(&out).expect("valid embedded bundle");
        assert_eq!(bundle.stub_size, 12);
        assert_eq!(bundle.entries.len(), 3);
        assert_eq!(bundle.entries[0].name, "aethershell.exe");
        assert!(bundle.entries.iter().any(|e| e.name == "aether-island-ctl.exe"));
        assert!(bundle.entries.iter().any(|e| e.name == "aethergov.exe"));

        let dry = perform_install(&src, &dst, true, InstallModules::default()).unwrap();
        assert!(dry.contains("Dry-run verified 4 components"), "{dry}");
        assert!(!dst.exists(), "dry-run must not create destination directory");

        // Selective module filtering: excluding Island omits aether-island-ctl.exe.
        let mut mods = InstallModules::default();
        mods.set_group(0, false);
        assert!(!mods.includes("aether-island-ctl.exe"));
        assert!(mods.includes("aethershell.exe"));
        let dry_sel = perform_install(&src, &dst, true, mods).unwrap();
        assert!(dry_sel.contains("Dry-run verified 3 components"));

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod payload_tests {
    /// Every shipped program of the project is in the installer; `aether.exe` was once forgotten.
    #[test]
    fn installer_holds_every_program() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut found = 0usize;
        if let Ok(rd) = std::fs::read_dir(root.join("src/bin")) {
            for e in rd.flatten() {
                if e.path().extension().and_then(|x| x.to_str()) != Some("rs") {
                    continue;
                }
                let exe = format!("{}.exe", e.path().file_stem().unwrap().to_string_lossy());
                assert!(super::PAYLOAD_EXES.contains(&exe.as_str()), "{exe} is missing");
                found += 1;
            }
        }
        for e in std::fs::read_dir(root.join("apps")).unwrap().flatten() {
            let dir_name = e.file_name().to_string_lossy().into_owned();
            if dir_name == "aether-ui-demo" {
                continue; // Dev-only UI Storybook sandbox (0 KB in release installer).
            }
            let toml = std::fs::read_to_string(e.path().join("Cargo.toml")).unwrap_or_default();
            let mut in_bin = false;
            let mut bin_names: Vec<String> = Vec::new();
            for raw in toml.lines() {
                let line = raw.trim();
                if line.starts_with('[') {
                    in_bin = line == "[[bin]]";
                } else if in_bin {
                    if let Some(rest) = line.strip_prefix("name") {
                        if let Some((_, val)) = rest.split_once('=') {
                            bin_names.push(val.trim().trim_matches('"').to_string());
                        }
                    }
                }
            }
            if bin_names.is_empty() {
                if let Ok(rd) = std::fs::read_dir(e.path().join("src/bin")) {
                    for b in rd.flatten() {
                        let p = b.path();
                        if p.is_file() && p.extension().and_then(|x| x.to_str()) == Some("rs") {
                            bin_names.push(p.file_stem().unwrap().to_string_lossy().into_owned());
                        } else if p.is_dir() && p.join("main.rs").is_file() {
                            bin_names.push(b.file_name().to_string_lossy().into_owned());
                        }
                    }
                }
            }
            if bin_names.is_empty() {
                bin_names.push(dir_name);
            }
            for name in bin_names {
                let exe = format!("{name}.exe");
                assert!(super::PAYLOAD_EXES.contains(&exe.as_str()), "{exe} is missing");
                found += 1;
            }
        }
        assert!(found >= 24, "expected all workspace binaries to be checked, found only {found}");
    }
}
