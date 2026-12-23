//! AetherRS Per-User Installer & Uninstaller (`aethersetup.exe`).
//! One window with a moving picture (`crate::sky`), few words (`view.rs`) and the work behind it (`window.rs`): installs/upgrades AetherRS in place under `%LOCALAPPDATA%\AetherRS`
//! (or custom `--dir=<path>`), registers Settings > Apps > Installed apps (`HKCU\...\Uninstall\AetherRS`),
//! records every installed file in `install-manifest.txt`, and supports full clean `--uninstall` rollback.

mod view;
mod window;

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

use crate::wide::{pcw, to_wide_z};
use view::Page;

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherRS";
const BUNDLE_MAGIC: &[u8; 8] = b"AETHPKG1";
const FOOTER_LEN: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleEntry {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct EmbeddedBundle {
    pub stub_size: u64,
    pub entries: Vec<BundleEntry>,
}

/// Inspect a PE `.exe` for an appended `AETHPKG1` standalone payload bundle.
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
    if &foot[16..24] != BUNDLE_MAGIC {
        return None;
    }
    let start_off = u64::from_le_bytes(foot[0..8].try_into().ok()?);
    let count = u32::from_le_bytes(foot[8..12].try_into().ok()?) as usize;
    if start_off >= total - FOOTER_LEN as u64 || count == 0 || count > 256 {
        return None;
    }
    f.seek(SeekFrom::Start(start_off)).ok()?;
    let mut entries = Vec::with_capacity(count);
    let mut cur = start_off;
    let payload_end = total - FOOTER_LEN as u64;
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
        let mut sz_b = [0u8; 8];
        f.read_exact(&mut sz_b).ok()?;
        let size = u64::from_le_bytes(sz_b);
        cur = cur.checked_add(2 + nlen as u64 + 8)?;
        let data_off = cur;
        cur = cur.checked_add(size)?;
        if cur > payload_end {
            return None;
        }
        f.seek(SeekFrom::Start(cur)).ok()?;
        entries.push(BundleEntry { name, offset: data_off, size });
    }
    Some(EmbeddedBundle { stub_size: start_off, entries })
}

/// Pack `stub_exe` + all available payload binaries in `src_dir` into a single standalone `.exe`.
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
    for name in PAYLOAD_EXES {
        if name.eq_ignore_ascii_case("aethersetup.exe") {
            continue;
        }
        let p = src_dir.join(name);
        if !p.is_file() {
            continue;
        }
        let data = std::fs::read(&p).map_err(|e| format!("Failed to read {name}: {e}"))?;
        let nb = name.as_bytes();
        out.write_all(&(nb.len() as u16).to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(nb).map_err(|e| e.to_string())?;
        out.write_all(&(data.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
        out.write_all(&data).map_err(|e| e.to_string())?;
        count += 1;
    }
    if count == 0 {
        return Err(format!("No payload binaries found in {}", src_dir.display()));
    }
    out.write_all(&start_off.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&count.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&0u32.to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(BUNDLE_MAGIC).map_err(|e| e.to_string())?;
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
    "aethersnip.exe",
    "aethervolmixer.exe",
    "aethercopy.exe",
    "aetheradmin.exe",
    "aethersearch.exe",
    "aethercam.exe",
    "aetherrecorder.exe",
    "aethersetup.exe",
    "data\\cities.txt",
    "lang\\de.txt",
    "lang\\es.txt",
    "lang\\id.txt",
    "lang\\pt-BR.txt",
    "lang\\ru.txt",
    "lang\\zh-CN.txt",
];

/// Programs of older versions; an update takes them away.
const RETIRED: &[&str] = &["aetherpaint.exe", "aetherpaint.exe.prev"];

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallModules {
    pub island: bool,
    pub widgets: bool,
    pub explorer: bool,
    pub apps: bool,
}

impl Default for InstallModules {
    fn default() -> Self {
        Self { island: true, widgets: true, explorer: true, apps: true }
    }
}

impl InstallModules {
    /// Returns whether `exe_name` belongs to the selected module set.
    /// Core shell binaries (`aethershell`, `aetherboot`, `aetherguard`, `aethergov`, `aethersettings`, `aethersetup`)
    /// are always included.
    pub fn includes(&self, exe_name: &str) -> bool {
        let low = exe_name.to_ascii_lowercase();
        match low.as_str() {
            "aetherisland.exe" | "aether-island-ctl.exe" => self.island,
            "aetherwidgets.exe" => self.widgets,
            "aetherfiles.exe" | "aethercopy.exe" | "aethersearch.exe" => self.explorer,
            "aethertaskmgr.exe"
            | "aetherphotos.exe"
            | "aethermedia.exe"
            | "aethercleanup.exe"
            | "aethernotepad.exe"
            | "aethercalc.exe"
            | "aetherclock.exe"
            | "aethersnip.exe"
            | "aethervolmixer.exe"
            | "aetheradmin.exe"
            | "aethercam.exe"
            | "aetherrecorder.exe" => self.apps,
            _ => true,
        }
    }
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

pub fn perform_install(src_dir: &Path, dst_dir: &Path, dry_run: bool) -> Result<String, String> {
    perform_install_with(src_dir, dst_dir, dry_run, InstallModules::default(), false)
}

pub fn perform_install_with(
    src_dir: &Path,
    dst_dir: &Path,
    dry_run: bool,
    mods: InstallModules,
    restore_point: bool,
) -> Result<String, String> {
    perform_install_progress(src_dir, dst_dir, dry_run, mods, restore_point, |_, _| {})
}

pub fn perform_install_progress(
    src_dir: &Path,
    dst_dir: &Path,
    dry_run: bool,
    mods: InstallModules,
    restore_point: bool,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut rp_note = "";
    on_progress(0.03, "Preparing installation...");
    if !dry_run {
        if restore_point {
            on_progress(0.06, "Creating Windows System Restore Point...");
            rp_note = if try_create_restore_point("AetherRS Install / Upgrade") {
                " · Restore point created"
            } else {
                " · Restore point skipped (requires admin/System Protection)"
            };
        }
        std::fs::create_dir_all(dst_dir).map_err(|e| format!("Failed to create {}: {e}", dst_dir.display()))?;
    }
    let mut copied = Vec::new();
    let mut total_kb = 0u64;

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
                if dst.is_file() {
                    let bak = dst_dir.join(format!("{}.prev", ent.name));
                    let _ = std::fs::remove_file(&bak);
                    let _ = std::fs::rename(&dst, &bak);
                }
                src_f.seek(SeekFrom::Start(ent.offset)).map_err(|e| e.to_string())?;
                let mut buf = vec![0u8; ent.size as usize];
                src_f.read_exact(&mut buf).map_err(|e| format!("Failed to extract {}: {e}", ent.name))?;
                make_parent(&dst);
                std::fs::write(&dst, &buf).map_err(|e| format!("Failed to write {}: {e}", ent.name))?;
            }
            copied.push(ent.name.clone());
        }
        // Install lightweight uninstaller stub (without the embedded payload trailer).
        on_progress(0.87, "Installing uninstaller stub...");
        total_kb += bundle.stub_size / 1024;
        if !dry_run {
            src_f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            let mut stub = vec![0u8; bundle.stub_size as usize];
            src_f.read_exact(&mut stub).map_err(|e| format!("Failed to extract uninstaller stub: {e}"))?;
            let dst_setup = dst_dir.join("aethersetup.exe");
            if dst_setup.is_file() && dst_setup != exe {
                let bak = dst_dir.join("aethersetup.exe.prev");
                let _ = std::fs::remove_file(&bak);
                let _ = std::fs::rename(&dst_setup, &bak);
            }
            if dst_setup != exe {
                std::fs::write(&dst_setup, &stub).map_err(|e| format!("Failed to write aethersetup.exe: {e}"))?;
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
                // Rename running exe aside before replacing if needed.
                if dst.is_file() {
                    let bak = dst_dir.join(format!("{name}.prev"));
                    let _ = std::fs::remove_file(&bak);
                    let _ = std::fs::rename(&dst, &bak);
                }
                make_parent(&dst);
                std::fs::copy(&src, &dst).map_err(|e| format!("Failed to copy {name}: {e}"))?;
            }
            copied.push((**name).to_string());
        }
    }
    if copied.is_empty() {
        return Err(format!("No AetherRS binaries found in {}", src_dir.display()));
    }
    if !dry_run {
        on_progress(0.91, "Registering AetherRS in Windows Apps & Start Menu...");
        for old in RETIRED {
            let _ = std::fs::remove_file(dst_dir.join(old));
        }
        let manifest = dst_dir.join("install-manifest.txt");
        let _ = std::fs::write(&manifest, copied.join("\n"));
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
        "{tag} {} components ({:.1} MB) to {}{rp_note}",
        copied.len(),
        total_kb as f64 / 1024.0,
        dst_dir.display()
    ))
}

/// Launch a zero-modification Try-Out session from `%TEMP%\AetherRS-TryOut`:
/// extracts core binaries without writing any registry keys, Startup entries, or Start Menu shortcuts.
pub fn perform_tryout(src_dir: &Path, dry_run: bool) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let tmp = std::env::temp_dir().join("AetherRS-TryOut");
    let tryout_exes = ["aethershell.exe", "aethersettings.exe", "aetherfiles.exe"];
    if !dry_run {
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
                src_f.seek(SeekFrom::Start(ent.offset)).map_err(|e| e.to_string())?;
                let mut buf = vec![0u8; ent.size as usize];
                src_f.read_exact(&mut buf).map_err(|e| format!("Failed to extract {}: {e}", ent.name))?;
                let _ = std::fs::write(tmp.join(&ent.name), &buf);
            }
            extracted += 1;
        }
    } else {
        for name in tryout_exes {
            let src = src_dir.join(name);
            if src.is_file() {
                if !dry_run {
                    let _ = std::fs::copy(&src, tmp.join(name));
                }
                extracted += 1;
            }
        }
    }
    if extracted == 0 {
        return Err("No binaries available for Try-Out mode.".into());
    }
    if !dry_run {
        // Seed non-destructive settings.ini in %TEMP%\AetherRS-TryOut (alongside Explorer, never replaces shell).
        let ini = tmp.join("settings.ini");
        if !ini.is_file() {
            let _ = std::fs::write(&ini, "[shell]\r\ntheme=system\r\nglass=1\r\nmode=1\r\nshell_mode=alongside\r\n");
        }
        let shell = tmp.join("aethershell.exe");
        if shell.is_file() {
            let _ = std::process::Command::new(&shell).current_dir(&tmp).spawn();
        }
    }
    let tag = if dry_run { "Dry-run Try-Out ready" } else { "Try-Out launched" };
    Ok(format!("{tag} ({extracted} binaries in {} — zero registry changes).", tmp.display()))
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
    if !settings_ini.is_file() {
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
        let _ = std::fs::write(&settings_ini, default_settings);
    }

    // Seed widgets.ini on fresh install using the zero-dep aether-widget-sdk board engine.
    let widgets_ini = dst_dir.join("widgets.ini");
    if !widgets_ini.is_file() {
        let mut board = crate::widget_sdk::WidgetBoard::new();
        board.ensure("system", true);
        board.ensure("calendar", true);
        let _ = std::fs::write(&widgets_ini, board.format_ini());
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
        // Safely stop all running AetherRS processes first and ensure Windows Explorer desktop is active.
        on_progress(0.12, "Stopping AetherRS processes & ensuring Windows Explorer is active...");
        let _ = crate::aether_settings::model::stop_all_aether_processes(dst_dir, false);
        on_progress(0.20, "Removing startup & Start Menu shortcuts...");
        crate::reg::delete_value(r"Software\Microsoft\Windows\CurrentVersion\Run", "AetherRS");
        remove_start_menu_shortcuts();
        let total = files.len().max(1) as f32;
        for (idx, f) in files.iter().enumerate() {
            let pct = 0.24 + 0.62 * (idx as f32 / total);
            on_progress(pct, &format!("Removing {} ({}/{})...", f, idx + 1, files.len()));
            if f.eq_ignore_ascii_case("aethersetup.exe") {
                continue;
            }
            let p = dst_dir.join(f);
            if p.is_file() && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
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
        // Clean up any leftover Try-Out sandbox directory.
        on_progress(0.96, "Removing temporary sandbox files...");
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("AetherRS-TryOut"));
        for name in ["AetherRS Photos", "AetherRS Media Player", "AetherRS Notepad"] {
            crate::reg::delete_value(r"Software\RegisteredApplications", name);
        }
        crate::reg::delete_value(crate::reg::OUR_KEY, "AppsRegistered");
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

    let mut dst_dir = default_install_dir();
    let mut silent = false;
    let mut uninstall = false;
    let mut tryout = false;
    let mut dry_run = false;
    let mut enable_startup = false;
    let mut preview = None;
    let mut pack_out: Option<PathBuf> = None;
    let mut pack_src: Option<PathBuf> = None;
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--silent") {
            silent = true;
        } else if a.eq_ignore_ascii_case("--uninstall") {
            uninstall = true;
        } else if a.eq_ignore_ascii_case("--tryout") {
            tryout = true;
        } else if a.eq_ignore_ascii_case("--dry-run") {
            dry_run = true;
        } else if a.eq_ignore_ascii_case("--startup") {
            enable_startup = true;
        } else if let Some(p) = a.strip_prefix("--preview=") {
            // Look at one page; nothing is installed or removed.
            dry_run = true;
            preview = Page::named(p);
        } else if let Some(d) = a.strip_prefix("--dir=") {
            dst_dir = PathBuf::from(d.trim_matches('"'));
        } else if let Some(p) = a.strip_prefix("--pack-out=") {
            pack_out = Some(PathBuf::from(p.trim_matches('"')));
        } else if let Some(p) = a.strip_prefix("--pack-src=") {
            pack_src = Some(PathBuf::from(p.trim_matches('"')));
        }
    }

    let src_dir = pack_src.unwrap_or_else(find_source_dir);
    if let Some(out) = pack_out {
        let Ok(self_exe) = std::env::current_exe() else { return 1 };
        return match pack_bundle(&self_exe, &src_dir, &out) {
            Ok(_) => 0,
            Err(_) => 1,
        };
    }
    if tryout && silent {
        return if perform_tryout(&src_dir, dry_run).is_ok() { 0 } else { 1 };
    }
    if silent {
        let res = if uninstall {
            perform_uninstall(&dst_dir, dry_run)
        } else {
            let r = perform_install(&src_dir, &dst_dir, dry_run);
            if r.is_ok() && !dry_run && enable_startup {
                start_with_windows(&dst_dir);
            }
            r
        };
        return if res.is_ok() { 0 } else { 1 };
    }

    let again = dst_dir.join("aethershell.exe").is_file();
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
        with_windows: enable_startup,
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

/// The languages in the installer itself, or next to it when it holds nothing. English is first.
fn languages(src_dir: &Path) -> Vec<Language> {
    use std::io::{Read, Seek, SeekFrom};
    let mut files: Vec<(String, String)> = Vec::new();
    let exe = std::env::current_exe().unwrap_or_default();
    if let (Some(bundle), Ok(mut f)) = (read_embedded_bundle(&exe), std::fs::File::open(&exe)) {
        for e in bundle.entries.iter().filter(|e| e.name.starts_with("lang\\") && e.size < 4 << 20) {
            let mut b = vec![0u8; e.size as usize];
            if f.seek(SeekFrom::Start(e.offset)).is_ok() && f.read_exact(&mut b).is_ok() {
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
    v.sort_by_key(|l| l.name.to_lowercase());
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

fn start_with_windows(dst_dir: &Path) {
    let cmd = crate::aether_settings::model::startup_command_for(dst_dir, true);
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

        let dry = perform_install(&src, &dst, true).unwrap();
        assert!(dry.contains("Dry-run verified 4 components"));
        assert!(!dst.exists(), "dry-run must not create destination directory");

        // Selective module filtering: excluding Island omits aether-island-ctl.exe.
        let mut mods = InstallModules::default();
        mods.island = false;
        assert!(!mods.includes("aether-island-ctl.exe"));
        assert!(mods.includes("aethershell.exe"));
        let dry_sel = perform_install_with(&src, &dst, true, mods, false).unwrap();
        assert!(dry_sel.contains("Dry-run verified 3 components"));

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod payload_tests {
    /// Every program of the project is in the installer; `aether.exe` was once forgotten.
    #[test]
    fn installer_holds_every_program() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for dir in ["src/bin", "apps"] {
            for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
                let exe = format!("{}.exe", e.path().file_stem().unwrap().to_string_lossy());
                assert!(super::PAYLOAD_EXES.contains(&exe.as_str()), "{exe} is missing");
            }
        }
    }
}
