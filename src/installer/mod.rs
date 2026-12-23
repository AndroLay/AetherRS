//! AetherRS Per-User Installer & Uninstaller (`aethersetup.exe`).
//! Single-exe Win11 Mica setup wizard: installs/upgrades AetherRS in place under `%LOCALAPPDATA%\AetherRS`
//! (or custom `--dir=<path>`), registers Settings > Apps > Installed apps (`HKCU\...\Uninstall\AetherRS`),
//! records every installed file in `install-manifest.txt`, and supports full clean `--uninstall` rollback.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};

const CLASS: &str = "AetherRSSetup";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AetherRS";
const BUNDLE_MAGIC: &[u8; 8] = b"AETHPKG1";
const FOOTER_LEN: usize = 24;
const WM_SETUP_PROGRESS: u32 = WM_APP + 20;
const WM_SETUP_DONE: u32 = WM_APP + 21;
const T_PROG: usize = 11;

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
    "aetherpaint.exe",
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

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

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
            | "aetherpaint.exe"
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    ToggleModIsland,
    ToggleModWidgets,
    ToggleModExplorer,
    ToggleModApps,
    ToggleStartup,
    ToggleLaunchAfter,
    ToggleRestorePoint,
    Install,
    TryOut,
    Uninstall,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BusyMode {
    Idle,
    Installing,
    Uninstalling,
}

struct SetupFonts {
    h1: Font,
    sec: Font,
    body: Font,
    sub: Font,
    btn: Font,
    pill: Font,
    ico: Font,
}

impl SetupFonts {
    fn new(scale: f32) -> Self {
        Self {
            h1: Font::new("Segoe UI Variable Display", 23.0, 700, false, scale),
            sec: Font::new("Segoe UI Variable Text", 13.0, 600, false, scale),
            body: Font::new("Segoe UI Variable Text", 12.5, 500, false, scale),
            sub: Font::new("Segoe UI Variable Text", 11.2, 400, false, scale),
            btn: Font::new("Segoe UI Variable Text", 12.5, 600, true, scale),
            pill: Font::new("Segoe UI Variable Text", 10.5, 600, true, scale),
            ico: Font::new("Segoe Fluent Icons", 16.0, 400, true, scale),
        }
    }
}

struct AppState {
    hwnd: HWND,
    icon: HICON,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    cv: Option<Canvas>,
    fonts: SetupFonts,
    src_dir: PathBuf,
    dst_dir: PathBuf,
    pkg_src: String,
    pkg_count: usize,
    already_installed: bool,
    dry_run: bool,
    uninstall_hint: bool,
    mods: InstallModules,
    enable_startup: bool,
    launch_after: bool,
    restore_point: bool,
    busy: BusyMode,
    progress_target: f32,
    progress_vis: f32,
    progress_t: Option<std::time::Instant>,
    status: String,
    is_err: bool,
    completed: bool,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

fn send_progress(hwnd_raw: isize, pct: f32, msg: &str) {
    let wp = (pct.clamp(0.0, 1.0) * 1000.0).round() as usize;
    let raw = Box::into_raw(Box::new(msg.to_string()));
    unsafe {
        let h = HWND(hwnd_raw as *mut _);
        if PostMessageW(Some(h), WM_SETUP_PROGRESS, WPARAM(wp), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
        }
    }
}

fn send_done(hwnd_raw: isize, res: Result<String, String>) {
    let (ok, text) = match res {
        Ok(m) => (1usize, m),
        Err(e) => (0usize, e),
    };
    let raw = Box::into_raw(Box::new(text));
    unsafe {
        let h = HWND(hwnd_raw as *mut _);
        if PostMessageW(Some(h), WM_SETUP_DONE, WPARAM(ok), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
        }
    }
}

impl AppState {
    fn ensure_canvas(&mut self) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let ok = self.cv.as_ref().is_some_and(|c| c.w == pw && c.h == ph && (c.scale - self.scale).abs() < 0.001);
        if !ok {
            self.cv = Canvas::new(pw, ph, self.scale);
        }
    }

    fn paint(&mut self, hdc: HDC) {
        self.ensure_canvas();
        let Some(c) = &self.cv else { return };
        c.set_mica(true);
        c.set_clip(None);

        let dark = self.dark;
        let bg_tint = if dark { rgba(18, 20, 26, 0.86) } else { rgba(244, 246, 250, 0.90) };
        c.fill_clear(bg_tint);

        let mut hits: Vec<(Rect, Hit)> = Vec::new();
        let text = if dark { rgba(246, 248, 252, 1.0) } else { rgba(20, 24, 32, 1.0) };
        let sub = if dark { rgba(164, 172, 188, 1.0) } else { rgba(92, 100, 114, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.84) };
        let card_hot = if dark { rgba(255, 255, 255, 0.095) } else { rgba(255, 255, 255, 0.98) };
        let border = if dark { rgba(255, 255, 255, 0.095) } else { rgba(15, 23, 42, 0.09) };
        let track_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(15, 23, 42, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.92) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(236, 240, 248, 1.0) };
        let danger = if dark { rgba(248, 113, 113, 1.0) } else { rgba(196, 43, 28, 1.0) };
        let danger_bg = if dark { rgba(248, 113, 113, 0.14) } else { rgba(196, 43, 28, 0.09) };
        let danger_hov = if dark { rgba(248, 113, 113, 0.24) } else { rgba(196, 43, 28, 0.16) };
        let ok_col = if dark { rgba(74, 222, 128, 1.0) } else { rgba(22, 163, 74, 1.0) };
        let accent = self.accent;
        let accent_soft = Color { a: if dark { 0.18 } else { 0.11 }, ..accent };
        let accent_line = Color { a: if dark { 0.65 } else { 0.55 }, ..accent };

        let pad = 24.0;
        let cw = self.w - pad * 2.0;

        // 1. Hero Header
        if !self.icon.0.is_null() {
            c.icon(self.icon, pad, 18.0, 42.0);
        } else {
            let lr = Rect { left: pad, top: 18.0, right: pad + 42.0, bottom: 60.0 };
            c.fill(lr, 10.0, accent);
            c.text("A", &self.fonts.h1, lr, rgba(255, 255, 255, 1.0));
        }
        let tx = pad + 54.0;
        let title = if self.dry_run { "AetherRS Setup (Dry Run)" } else { "AetherRS Setup" };
        let title_w = c.text_w(title, &self.fonts.h1);
        c.text(title, &self.fonts.h1, Rect { left: tx, top: 16.0, right: tx + title_w + 8.0, bottom: 44.0 }, text);

        // Version pill dynamically placed after title (never overlaps)
        let ver_txt = format!("v{}", env!("CARGO_PKG_VERSION"));
        let ver_w = (c.text_w(&ver_txt, &self.fonts.pill) + 18.0).max(52.0);
        let ver_l = tx + title_w + 12.0;
        let ver_r = Rect { left: ver_l, top: 20.0, right: ver_l + ver_w, bottom: 40.0 };
        c.fill(ver_r, 10.0, accent_soft);
        c.stroke(ver_r, 10.0, accent_line, 1.0);
        c.text(&ver_txt, &self.fonts.pill, ver_r, accent);

        // Right-aligned status badge
        let (badge_txt, badge_col, badge_bg) = match self.busy {
            BusyMode::Installing => ("Installing...", accent, accent_soft),
            BusyMode::Uninstalling => ("Uninstalling...", danger, danger_bg),
            BusyMode::Idle if self.completed && !self.is_err => ("Completed", ok_col, Color { a: 0.16, ..ok_col }),
            BusyMode::Idle if self.already_installed => ("Upgrade Ready", ok_col, Color { a: 0.14, ..ok_col }),
            _ => ("Per-User · Safe", sub, card),
        };
        let badge_w = (c.text_w(badge_txt, &self.fonts.pill) + 22.0).max(110.0);
        let br = Rect { left: self.w - pad - badge_w, top: 20.0, right: self.w - pad, bottom: 42.0 };
        c.fill(br, 11.0, badge_bg);
        c.stroke(br, 11.0, border, 1.0);
        c.text(badge_txt, &self.fonts.pill, br, badge_col);

        c.text(
            "Native Rust Windows 11 desktop shell & app suite · Zero system file patching",
            &self.fonts.sub,
            Rect { left: tx, top: 46.0, right: self.w - pad, bottom: 65.0 },
            sub,
        );

        // 2. Full-Width 2-Row Info Card (zero ellipsis truncation)
        let info = Rect { left: pad, top: 76.0, right: self.w - pad, bottom: 146.0 };
        c.fill(info, 10.0, card);
        c.stroke(info, 10.0, border, 1.0);
        let path_str = self.dst_dir.to_string_lossy();
        let pkg_str = format!("{} · {}/{} binaries · Per-user (HKCU)", self.pkg_src, self.pkg_count, PAYLOAD_EXES.len());
        c.text("Install path", &self.fonts.sec, Rect { left: info.left + 14.0, top: info.top + 10.0, right: info.left + 116.0, bottom: info.top + 32.0 }, sub);
        c.text(&path_str, &self.fonts.body, Rect { left: info.left + 120.0, top: info.top + 10.0, right: info.right - 14.0, bottom: info.top + 32.0 }, text);
        c.line(info.left + 14.0, info.top + 36.0, info.right - 14.0, info.top + 36.0, border, 1.0);
        c.text("Package", &self.fonts.sec, Rect { left: info.left + 14.0, top: info.top + 41.0, right: info.left + 116.0, bottom: info.top + 63.0 }, sub);
        c.text(&pkg_str, &self.fonts.body, Rect { left: info.left + 120.0, top: info.top + 41.0, right: info.right - 14.0, bottom: info.top + 63.0 }, text);

        // 3. Interactive 2x2 Module Cards
        c.text("Components (Core Shell & Settings always included)", &self.fonts.sec, Rect { left: pad, top: 158.0, right: self.w - pad, bottom: 178.0 }, sub);
        let gap = 12.0;
        let card_w = (cw - gap) * 0.5;
        let card_h = 62.0;
        let mod_items = [
            (0, 0, self.mods.island, "\u{E909}", "Aether Island & CLI", "Top media notch, HUD & IPC", Hit::ToggleModIsland),
            (1, 0, self.mods.widgets, "\u{E8A9}", "Desktop Widgets", "Modular glass desktop widgets", Hit::ToggleModWidgets),
            (0, 1, self.mods.explorer, "\u{E8B7}", "File Explorer & Search", "Tabs, Tags, Quick Look & F4 Term", Hit::ToggleModExplorer),
            (1, 1, self.mods.apps, "\u{E71D}", "Native System Apps (12)", "TaskMgr, Clock, Snip & 9 more", Hit::ToggleModApps),
        ];
        let is_busy = self.busy != BusyMode::Idle;
        for (col, row, checked, glyph, mtitle, mdesc, hit) in mod_items {
            let x = pad + col as f32 * (card_w + gap);
            let y = 184.0 + row as f32 * (card_h + gap);
            let mr = Rect { left: x, top: y, right: x + card_w, bottom: y + card_h };
            let idx = hits.len();
            let hot = !is_busy && self.hover == Some(idx);
            let bg = if checked {
                if hot { Color { a: if dark { 0.24 } else { 0.16 }, ..accent } } else { accent_soft }
            } else if hot {
                card_hot
            } else {
                card
            };
            c.fill(mr, 10.0, bg);
            c.stroke(mr, 10.0, if checked { accent_line } else { border }, 1.0);
            // Icon chip
            let ir = Rect { left: x + 12.0, top: y + 15.0, right: x + 44.0, bottom: y + 47.0 };
            c.fill(ir, 8.0, if checked { accent } else { track_bg });
            c.text(glyph, &self.fonts.ico, ir, if checked { rgba(255, 255, 255, 1.0) } else { sub });
            // Title & desc
            c.text(mtitle, &self.fonts.sec, Rect { left: x + 54.0, top: y + 12.0, right: x + card_w - 36.0, bottom: y + 32.0 }, text);
            c.text(mdesc, &self.fonts.sub, Rect { left: x + 54.0, top: y + 33.0, right: x + card_w - 36.0, bottom: y + 51.0 }, sub);
            // Check circle
            let cx = x + card_w - 20.0;
            let cy = y + card_h * 0.5;
            if checked {
                c.circle(cx, cy, 9.0, accent);
                c.text("\u{2713}", &self.fonts.pill, Rect { left: cx - 9.0, top: cy - 9.0, right: cx + 9.0, bottom: cy + 9.0 }, rgba(255, 255, 255, 1.0));
            } else {
                c.stroke(Rect { left: cx - 8.5, top: cy - 8.5, right: cx + 8.5, bottom: cy + 8.5 }, 8.5, border, 1.2);
            }
            if !is_busy {
                hits.push((mr, hit));
            }
        }

        // 4. Options Card (Fluent Pill Toggles)
        let opt_top = 332.0;
        let opt_h = 104.0;
        let ocard = Rect { left: pad, top: opt_top, right: self.w - pad, bottom: opt_top + opt_h };
        c.fill(ocard, 10.0, card);
        c.stroke(ocard, 10.0, border, 1.0);
        let opts = [
            (self.enable_startup, "Launch AetherRS at Windows sign-in", Hit::ToggleStartup),
            (self.launch_after, "Open AetherRS Settings Hub after installation", Hit::ToggleLaunchAfter),
            (self.restore_point, "Create Windows System Restore Point before install (if admin)", Hit::ToggleRestorePoint),
        ];
        for (i, (on, label, hit)) in opts.into_iter().enumerate() {
            let ry = opt_top + 6.0 + i as f32 * 31.0;
            let rr = Rect { left: ocard.left + 8.0, top: ry, right: ocard.right - 8.0, bottom: ry + 29.0 };
            let idx = hits.len();
            if !is_busy && self.hover == Some(idx) {
                c.fill(rr, 6.0, card_hot);
            }
            c.text(label, &self.fonts.body, Rect { left: rr.left + 8.0, top: ry, right: rr.right - 56.0, bottom: ry + 29.0 }, text);
            // Pill toggle
            let (sw_w, sw_h) = (38.0, 20.0);
            let sw_r = Rect { left: rr.right - sw_w - 6.0, top: ry + 4.5, right: rr.right - 6.0, bottom: ry + 4.5 + sw_h };
            c.fill(sw_r, sw_h * 0.5, if on { accent } else { track_bg });
            if !on {
                c.stroke(sw_r, sw_h * 0.5, border, 1.0);
            }
            let kx = if on { sw_r.right - 10.0 } else { sw_r.left + 10.0 };
            c.circle(kx, sw_r.top + 10.0, 6.2, if on { rgba(255, 255, 255, 1.0) } else { text });
            if !is_busy {
                hits.push((rr, hit));
            }
        }

        // 5. Real-Time Progress Bar Card (Install & Uninstall)
        let ptop = 448.0;
        let pcard = Rect { left: pad, top: ptop, right: self.w - pad, bottom: ptop + 70.0 };
        c.fill(pcard, 10.0, card);
        c.stroke(pcard, 10.0, if self.is_err { danger } else if self.completed { ok_col } else { border }, 1.0);

        let pct_int = (self.progress_vis.clamp(0.0, 1.0) * 100.0).round() as i32;
        let pct_lbl = if self.busy != BusyMode::Idle || self.completed {
            format!("{pct_int}%")
        } else {
            "Ready".into()
        };
        let st_col = if self.is_err {
            danger
        } else if self.completed {
            ok_col
        } else if self.busy != BusyMode::Idle {
            text
        } else {
            sub
        };
        c.text(&self.status, &self.fonts.body, Rect { left: pcard.left + 14.0, top: pcard.top + 11.0, right: pcard.right - 74.0, bottom: pcard.top + 33.0 }, st_col);
        c.text(&pct_lbl, &self.fonts.sec, Rect { left: pcard.right - 68.0, top: pcard.top + 11.0, right: pcard.right - 14.0, bottom: pcard.top + 33.0 }, if self.is_err { danger } else if self.completed { ok_col } else { accent });

        // Progress Track & Smooth Fill
        let tr = Rect { left: pcard.left + 14.0, top: pcard.top + 44.0, right: pcard.right - 14.0, bottom: pcard.top + 54.0 };
        c.fill(tr, 5.0, track_bg);
        let fill_frac = self.progress_vis.clamp(0.0, 1.0);
        if fill_frac > 0.005 {
            let fw = ((tr.right - tr.left) * fill_frac).max(10.0);
            let fill_col = if self.is_err {
                danger
            } else if self.completed {
                ok_col
            } else if self.busy == BusyMode::Uninstalling {
                rgba(245, 158, 11, 1.0)
            } else {
                accent
            };
            c.fill(Rect { left: tr.left, top: tr.top, right: (tr.left + fw).min(tr.right), bottom: tr.bottom }, 5.0, fill_col);
        }

        // 6. Footer Action Bar
        let by = self.h - 54.0;
        let bh = 38.0;
        let hover = self.hover;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, style: u8, hit: Hit| {
            let idx = hits.len();
            let hot = !is_busy && hover == Some(idx);
            let (bg, fg, brd) = match style {
                1 => {
                    let b = if is_busy {
                        Color { a: 0.45, ..accent }
                    } else if hot {
                        Color { r: (accent.r + 0.08).min(1.0), g: (accent.g + 0.08).min(1.0), b: (accent.b + 0.08).min(1.0), a: 1.0 }
                    } else {
                        accent
                    };
                    (b, rgba(255, 255, 255, if is_busy { 0.7 } else { 1.0 }), None)
                }
                2 => (if hot { danger_hov } else { danger_bg }, if is_busy { sub } else { danger }, Some(Color { a: 0.35, ..danger })),
                _ => (if hot { btn_hov } else { btn_bg }, if is_busy { sub } else { text }, Some(border)),
            };
            c.fill(r, 8.0, bg);
            if let Some(bc) = brd {
                c.stroke(r, 8.0, bc, 1.0);
            }
            c.text(lbl, &self.fonts.btn, r, fg);
            if !is_busy || hit == Hit::Close {
                hits.push((r, hit));
            }
        };

        let install_lbl = if self.busy == BusyMode::Installing {
            "Installing..."
        } else if self.already_installed {
            "Upgrade AetherRS"
        } else {
            "Install AetherRS"
        };
        let uninst_lbl = if self.busy == BusyMode::Uninstalling { "Uninstalling..." } else { "Uninstall" };
        let close_lbl = if self.completed && !self.is_err { "Finish" } else { "Close" };

        draw_btn(&mut hits, Rect { left: pad, top: by, right: pad + 176.0, bottom: by + bh }, install_lbl, if self.uninstall_hint { 0 } else { 1 }, Hit::Install);
        draw_btn(&mut hits, Rect { left: pad + 186.0, top: by, right: pad + 296.0, bottom: by + bh }, "Try Out", 0, Hit::TryOut);
        draw_btn(&mut hits, Rect { left: pad + 306.0, top: by, right: pad + 422.0, bottom: by + bh }, uninst_lbl, if self.uninstall_hint { 1 } else { 2 }, Hit::Uninstall);
        draw_btn(&mut hits, Rect { left: self.w - pad - 96.0, top: by, right: self.w - pad, bottom: by + bh }, close_lbl, 0, Hit::Close);

        self.hits = hits;
        c.blit(hdc);
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<usize> {
        for (i, &(r, _)) in self.hits.iter().enumerate().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return Some(i);
            }
        }
        None
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.borrow().as_ref().map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETUP_PROGRESS => {
            let pct = (wp.0 as f32 / 1000.0).clamp(0.0, 1.0);
            let text = if lp.0 != 0 { *Box::from_raw(lp.0 as *mut String) } else { String::new() };
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.progress_target = pct;
                    if !text.is_empty() {
                        st.status = text;
                    }
                    if st.progress_t.is_none() {
                        st.progress_t = Some(std::time::Instant::now());
                    }
                }
            });
            let _ = SetTimer(Some(h), T_PROG, aether_core::anim::frame_ms(), None);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_SETUP_DONE => {
            let ok = wp.0 != 0;
            let text = if lp.0 != 0 { *Box::from_raw(lp.0 as *mut String) } else { String::new() };
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let was_install = st.busy == BusyMode::Installing;
                    let was_uninstall = st.busy == BusyMode::Uninstalling;
                    st.busy = BusyMode::Idle;
                    st.status = text;
                    st.is_err = !ok;
                    st.completed = ok;
                    st.progress_target = if ok { 1.0 } else { st.progress_vis };
                    if ok && was_install {
                        st.already_installed = true;
                        st.uninstall_hint = false;
                    } else if ok && was_uninstall {
                        st.already_installed = false;
                    }
                    if st.progress_t.is_none() {
                        st.progress_t = Some(std::time::Instant::now());
                    }
                }
            });
            let _ = SetTimer(Some(h), T_PROG, aether_core::anim::frame_ms(), None);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_PROG => {
            let keep = STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let now = std::time::Instant::now();
                    let dt = st.progress_t.map(|t| now.saturating_duration_since(t).as_secs_f32()).unwrap_or(0.016).clamp(0.001, 0.05);
                    st.progress_t = Some(now);
                    st.progress_vis = aether_core::anim::exp_smooth(st.progress_vis, st.progress_target, 14.0, dt);
                    if (st.progress_vis - st.progress_target).abs() < 0.003 {
                        st.progress_vis = st.progress_target;
                        st.progress_t = None;
                        false
                    } else {
                        true
                    }
                } else {
                    false
                }
            });
            if !keep {
                let _ = KillTimer(Some(h), T_PROG);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let hand = STATE.with(|c| c.borrow().as_ref().is_some_and(|st| st.hover.is_some()));
            let _ = SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
            return LRESULT(1);
        }
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                    st.cv = None;
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        0x02E0 /* WM_DPICHANGED */ => {
            let dpi = ((wp.0 & 0xFFFF) as u32).max(96);
            let scale = dpi as f32 / 96.0;
            if lp.0 != 0 {
                let rc = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    rc.left,
                    rc.top,
                    (rc.right - rc.left).max(520),
                    (rc.bottom - rc.top).max(460),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scale = scale;
                    st.cv = None;
                    st.fonts = SetupFonts::new(scale);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let hit = st.hit_at(px / st.scale, py / st.scale);
                    if hit != st.hover {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    st.hover = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if let Some(idx) = st.hit_at(px / st.scale, py / st.scale) {
                        let hit = st.hits[idx].1;
                        if st.busy != BusyMode::Idle && hit != Hit::Close {
                            return;
                        }
                        match hit {
                            Hit::ToggleModIsland => { st.mods.island = !st.mods.island; }
                            Hit::ToggleModWidgets => { st.mods.widgets = !st.mods.widgets; }
                            Hit::ToggleModExplorer => { st.mods.explorer = !st.mods.explorer; }
                            Hit::ToggleModApps => { st.mods.apps = !st.mods.apps; }
                            Hit::ToggleStartup => { st.enable_startup = !st.enable_startup; }
                            Hit::ToggleLaunchAfter => { st.launch_after = !st.launch_after; }
                            Hit::ToggleRestorePoint => { st.restore_point = !st.restore_point; }
                            Hit::Install => {
                                st.busy = BusyMode::Installing;
                                st.completed = false;
                                st.is_err = false;
                                st.progress_vis = 0.02;
                                st.progress_target = 0.05;
                                st.status = "Starting installation...".into();
                                let hwnd_raw = h.0 as isize;
                                let src = st.src_dir.clone();
                                let dst = st.dst_dir.clone();
                                let dry = st.dry_run;
                                let mods = st.mods;
                                let rp = st.restore_point;
                                let startup = st.enable_startup;
                                let launch = st.launch_after;
                                std::thread::spawn(move || {
                                    let res = perform_install_progress(&src, &dst, dry, mods, rp, |pct, msg| {
                                        send_progress(hwnd_raw, pct, msg);
                                    });
                                    if res.is_ok() && !dry {
                                        if startup {
                                            let cmd = crate::aether_settings::model::startup_command_for(&dst, true);
                                            let _ = crate::reg::set_string(
                                                r"Software\Microsoft\Windows\CurrentVersion\Run",
                                                "AetherRS",
                                                &cmd,
                                            );
                                        }
                                        if launch {
                                            let hub = dst.join("aethersettings.exe");
                                            if hub.is_file() {
                                                let _ = std::process::Command::new(&hub)
                                                    .arg("--page=home")
                                                    .current_dir(&dst)
                                                    .spawn();
                                            }
                                        }
                                    }
                                    send_done(hwnd_raw, res);
                                });
                            }
                            Hit::TryOut => {
                                st.completed = false;
                                match perform_tryout(&st.src_dir, st.dry_run) {
                                    Ok(m) => { st.status = m; st.is_err = false; st.progress_target = 1.0; st.progress_vis = 1.0; }
                                    Err(e) => { st.status = e; st.is_err = true; }
                                }
                            }
                            Hit::Uninstall => {
                                st.busy = BusyMode::Uninstalling;
                                st.completed = false;
                                st.is_err = false;
                                st.progress_vis = 0.02;
                                st.progress_target = 0.05;
                                st.status = "Starting uninstall...".into();
                                let hwnd_raw = h.0 as isize;
                                let dst = st.dst_dir.clone();
                                let dry = st.dry_run;
                                std::thread::spawn(move || {
                                    let res = perform_uninstall_progress(&dst, dry, |pct, msg| {
                                        send_progress(hwnd_raw, pct, msg);
                                    });
                                    send_done(hwnd_raw, res);
                                });
                            }
                            Hit::Close => {
                                if st.busy == BusyMode::Idle {
                                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                                }
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            let busy = STATE.with(|c| c.borrow().as_ref().is_some_and(|s| s.busy != BusyMode::Idle));
            if busy {
                return LRESULT(0);
            }
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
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
                let cmd = crate::aether_settings::model::startup_command_for(&dst_dir, true);
                let _ = crate::reg::set_string(
                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                    "AetherRS",
                    &cmd,
                );
            }
            r
        };
        return if res.is_ok() { 0 } else { 1 };
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
    let (big, small) = crate::app_frame::load_app_icons();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let scale = dpi as f32 / 96.0;
    let ww = (720.0 * scale).round() as i32;
    let wh = (624.0 * scale).round() as i32;
    let mut work = RECT::default();
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let wx = work.left + ((work.right - work.left) - ww).max(0) / 2;
    let wy = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
    let title_w = to_wide_z("AetherRS Setup");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            wx,
            wy,
            ww,
            wh,
            None,
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return 1;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd, &margins); }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let embedded_cnt = std::env::current_exe()
        .ok()
        .and_then(|p| read_embedded_bundle(&p))
        .map(|b| b.entries.len() + 1);
    let (pkg_src, pkg_count) = if let Some(n) = embedded_cnt {
        ("Standalone bundle".to_string(), n)
    } else {
        let n = PAYLOAD_EXES.iter().filter(|n| src_dir.join(n).is_file()).count();
        ("Local build".to_string(), n)
    };
    let already_installed = dst_dir.join("aethershell.exe").is_file();
    let init_status = if uninstall {
        "Click Uninstall to cleanly remove AetherRS and restore Windows 11."
    } else if already_installed {
        "Existing installation detected. Choose components and click Upgrade AetherRS."
    } else {
        "Ready to install. Choose components and click Install AetherRS."
    };

    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            icon: big,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            cv: None,
            fonts: SetupFonts::new(wdpi),
            src_dir,
            dst_dir,
            pkg_src,
            pkg_count,
            already_installed,
            dry_run,
            uninstall_hint: uninstall,
            mods: InstallModules::default(),
            enable_startup,
            launch_after: true,
            restore_point: false,
            busy: BusyMode::Idle,
            progress_target: 0.0,
            progress_vis: 0.0,
            progress_t: None,
            status: init_status.into(),
            is_err: false,
            completed: false,
            hover: None,
            hits: Vec::new(),
            tracking: false,
            msg_settings: settings_msg(),
        }));
    });

    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(hwnd) };

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    STATE.with(|c| *c.borrow_mut() = None);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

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
