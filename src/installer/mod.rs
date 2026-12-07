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
    "aethersetup.exe",
];

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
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
            | "aethercam.exe" => self.apps,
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
    use std::io::{Read, Seek, SeekFrom};
    let mut rp_note = "";
    if !dry_run {
        if restore_point {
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
        for ent in &bundle.entries {
            if !mods.includes(&ent.name) {
                continue;
            }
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
                std::fs::write(&dst, &buf).map_err(|e| format!("Failed to write {}: {e}", ent.name))?;
            }
            copied.push(ent.name.clone());
        }
        // Install lightweight uninstaller stub (without the embedded payload trailer).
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
        for name in PAYLOAD_EXES {
            if !mods.includes(name) {
                continue;
            }
            let src = src_dir.join(name);
            if !src.is_file() {
                continue;
            }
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
                std::fs::copy(&src, &dst).map_err(|e| format!("Failed to copy {name}: {e}"))?;
            }
            copied.push((*name).to_string());
        }
    }
    if copied.is_empty() {
        return Err(format!("No AetherRS binaries found in {}", src_dir.display()));
    }
    if !dry_run {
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
        seed_synced_defaults(dst_dir);
        create_start_menu_shortcut(dst_dir);
    }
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
        let _ = crate::aether_settings::model::stop_all_aether_processes(dst_dir, false);
        crate::reg::delete_value(r"Software\Microsoft\Windows\CurrentVersion\Run", "AetherRS");
        remove_start_menu_shortcuts();
        for f in &files {
            if f.eq_ignore_ascii_case("aethersetup.exe") {
                continue;
            }
            let p = dst_dir.join(f);
            if p.is_file() && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
        let _ = std::fs::remove_file(&manifest);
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
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("AetherRS-TryOut"));
        for name in ["AetherRS Photos", "AetherRS Media Player", "AetherRS Notepad"] {
            crate::reg::delete_value(r"Software\RegisteredApplications", name);
        }
        crate::reg::delete_value(crate::reg::OUR_KEY, "AppsRegistered");
    } else {
        removed = files.len();
    }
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

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    src_dir: PathBuf,
    dst_dir: PathBuf,
    dry_run: bool,
    mods: InstallModules,
    enable_startup: bool,
    launch_after: bool,
    restore_point: bool,
    status: String,
    is_err: bool,
    hover: Option<usize>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

impl AppState {
    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();
        let mut hits: Vec<(Rect, Hit)> = Vec::new();

        let dark = self.dark;
        let text = if dark { rgba(245, 245, 248, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(40, 40, 46, 0.78) } else { rgba(255, 255, 255, 0.86) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.16) } else { rgba(238, 238, 244, 0.98) };

        let f_h1 = Font::new("Segoe UI Variable Display", 22.0, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 400, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale);

        let pad = 22.0;
        let title = if self.dry_run { "AetherRS Setup (Dry Run)" } else { "AetherRS Setup" };
        c.text(title, &f_h1, Rect { left: pad, top: 18.0, right: self.w - pad, bottom: 48.0 }, text);
        c.text(
            "Per-user installer for AetherRS Desktop Shell & 16 native Rust Windows apps.",
            &f_sub,
            Rect { left: pad, top: 50.0, right: self.w - pad, bottom: 70.0 },
            sub,
        );

        let info = Rect { left: pad, top: 76.0, right: self.w - pad, bottom: 204.0 };
        c.fill(info, 8.0, card);
        c.stroke(info, 8.0, border, 1.0);

        let embedded_cnt = std::env::current_exe()
            .ok()
            .and_then(|p| read_embedded_bundle(&p))
            .map(|b| b.entries.len() + 1);
        let (pkg_src, available) = if let Some(n) = embedded_cnt {
            ("Embedded standalone bundle (self-extracting)".to_string(), n)
        } else {
            let n = PAYLOAD_EXES.iter().filter(|n| self.src_dir.join(n).is_file()).count();
            (self.src_dir.to_string_lossy().into_owned(), n)
        };
        let rows = [
            ("Package:", pkg_src),
            ("Install path:", self.dst_dir.to_string_lossy().into_owned()),
            ("Version / Ready:", format!("v{} · {available}/{} binaries", env!("CARGO_PKG_VERSION"), PAYLOAD_EXES.len())),
            ("Scope & Safety:", "Per-user (HKCU) · Try-Out sandbox · Full clean rollback".into()),
        ];
        let mut ry = info.top + 12.0;
        for (k, v) in rows {
            c.text(k, &f_sec, Rect { left: info.left + 14.0, top: ry, right: info.left + 132.0, bottom: ry + 20.0 }, sub);
            c.text(&v, &f_body, Rect { left: info.left + 136.0, top: ry, right: info.right - 14.0, bottom: ry + 20.0 }, text);
            ry += 28.0;
        }

        // Per-module selection card (2x2 grid)
        let mcard = Rect { left: pad, top: 214.0, right: self.w - pad, bottom: 306.0 };
        c.fill(mcard, 8.0, card);
        c.stroke(mcard, 8.0, border, 1.0);
        c.text(
            "Modules to install (Core Shell always included):",
            &f_sec,
            Rect { left: mcard.left + 14.0, top: mcard.top + 8.0, right: mcard.right - 14.0, bottom: mcard.top + 28.0 },
            sub,
        );
        let col_w = (mcard.right - mcard.left - 28.0) * 0.5;
        let mod_items = [
            (0, 0, self.mods.island, "Aether Island & CLI", Hit::ToggleModIsland),
            (1, 0, self.mods.widgets, "Desktop Widgets", Hit::ToggleModWidgets),
            (0, 1, self.mods.explorer, "File Explorer & Search", Hit::ToggleModExplorer),
            (1, 1, self.mods.apps, "Native System Apps (12)", Hit::ToggleModApps),
        ];
        for (col, row, checked, label, hit) in mod_items {
            let lx = mcard.left + 14.0 + col as f32 * col_w;
            let ty = mcard.top + 34.0 + row as f32 * 26.0;
            let cb_row = Rect { left: lx, top: ty, right: lx + col_w - 8.0, bottom: ty + 22.0 };
            let cb_box = Rect { left: lx, top: ty + 2.0, right: lx + 18.0, bottom: ty + 20.0 };
            c.fill(cb_box, 4.0, if checked { self.accent } else { btn_bg });
            c.stroke(cb_box, 4.0, if checked { self.accent } else { border }, 1.0);
            if checked {
                c.text("\u{2713}", &f_btn, cb_box, rgba(255, 255, 255, 1.0));
            }
            c.text(label, &f_sub, Rect { left: lx + 25.0, top: ty + 1.0, right: cb_row.right, bottom: ty + 21.0 }, text);
            hits.push((cb_row, hit));
        }

        // Options checkboxes
        let draw_cb = |hits: &mut Vec<(Rect, Hit)>, top: f32, checked: bool, label: &str, hit: Hit| {
            let cb_row = Rect { left: pad, top, right: self.w - pad, bottom: top + 24.0 };
            let cb_box = Rect { left: pad, top: top + 3.0, right: pad + 18.0, bottom: top + 21.0 };
            c.fill(cb_box, 4.0, if checked { self.accent } else { btn_bg });
            c.stroke(cb_box, 4.0, if checked { self.accent } else { border }, 1.0);
            if checked {
                c.text("\u{2713}", &f_btn, cb_box, rgba(255, 255, 255, 1.0));
            }
            c.text(label, &f_sub, Rect { left: pad + 26.0, top: top + 2.0, right: self.w - pad, bottom: top + 22.0 }, text);
            hits.push((cb_row, hit));
        };
        draw_cb(&mut hits, 316.0, self.enable_startup, "Enable AetherRS at Windows sign-in (optional startup)", Hit::ToggleStartup);
        draw_cb(&mut hits, 342.0, self.launch_after, "Open AetherRS app after install (start/stop & settings hub)", Hit::ToggleLaunchAfter);
        draw_cb(&mut hits, 368.0, self.restore_point, "Create a Windows System Restore Point before install (if admin)", Hit::ToggleRestorePoint);

        // Status banner
        let st_col = if self.is_err { rgba(232, 78, 78, 1.0) } else { rgba(76, 200, 124, 1.0) };
        c.text(&self.status, &f_sub, Rect { left: pad, top: 400.0, right: self.w - pad, bottom: 444.0 }, if self.status.starts_with("Ready") { sub } else { st_col });

        // Action buttons
        let by = self.h - 54.0;
        let bh = 36.0;
        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, r: Rect, lbl: &str, primary: bool, hit: Hit| {
            let idx = hits.len();
            let bg = if primary { accent } else if hover == Some(idx) { btn_hov } else { btn_bg };
            c.fill(r, 6.0, bg);
            if !primary {
                c.stroke(r, 6.0, border, 1.0);
            }
            c.text(lbl, &f_btn, r, if primary { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, hit));
        };

        draw_btn(&mut hits, Rect { left: pad, top: by, right: pad + 158.0, bottom: by + bh }, "Install / Upgrade", true, Hit::Install);
        draw_btn(&mut hits, Rect { left: pad + 166.0, top: by, right: pad + 286.0, bottom: by + bh }, "Try Out", false, Hit::TryOut);
        draw_btn(&mut hits, Rect { left: pad + 294.0, top: by, right: pad + 404.0, bottom: by + bh }, "Uninstall", false, Hit::Uninstall);
        draw_btn(&mut hits, Rect { left: self.w - pad - 88.0, top: by, right: self.w - pad, bottom: by + bh }, "Close", false, Hit::Close);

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
        WM_SIZE => {
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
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
                    (rc.right - rc.left).max(480),
                    (rc.bottom - rc.top).max(380),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scale = scale;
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
                        match st.hits[idx].1 {
                            Hit::ToggleModIsland => { st.mods.island = !st.mods.island; }
                            Hit::ToggleModWidgets => { st.mods.widgets = !st.mods.widgets; }
                            Hit::ToggleModExplorer => { st.mods.explorer = !st.mods.explorer; }
                            Hit::ToggleModApps => { st.mods.apps = !st.mods.apps; }
                            Hit::ToggleStartup => {
                                st.enable_startup = !st.enable_startup;
                            }
                            Hit::ToggleLaunchAfter => {
                                st.launch_after = !st.launch_after;
                            }
                            Hit::ToggleRestorePoint => {
                                st.restore_point = !st.restore_point;
                            }
                            Hit::Install => {
                                match perform_install_with(&st.src_dir, &st.dst_dir, st.dry_run, st.mods, st.restore_point) {
                                    Ok(m) => {
                                        if !st.dry_run {
                                            if st.enable_startup {
                                                let cmd = crate::aether_settings::model::startup_command_for(&st.dst_dir, true);
                                                let _ = crate::reg::set_string(
                                                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                                                    "AetherRS",
                                                    &cmd,
                                                );
                                            }
                                            if st.launch_after {
                                                let hub = st.dst_dir.join("aethersettings.exe");
                                                if hub.is_file() {
                                                    let _ = std::process::Command::new(&hub)
                                                        .arg("--page=home")
                                                        .current_dir(&st.dst_dir)
                                                        .spawn();
                                                }
                                            }
                                        }
                                        st.status = m;
                                        st.is_err = false;
                                    }
                                    Err(e) => {
                                        st.status = e;
                                        st.is_err = true;
                                    }
                                }
                            }
                            Hit::TryOut => match perform_tryout(&st.src_dir, st.dry_run) {
                                Ok(m) => { st.status = m; st.is_err = false; }
                                Err(e) => { st.status = e; st.is_err = true; }
                            },
                            Hit::Uninstall => match perform_uninstall(&st.dst_dir, st.dry_run) {
                                Ok(m) => { st.status = m; st.is_err = false; }
                                Err(e) => { st.status = e; st.is_err = true; }
                            },
                            Hit::Close => {
                                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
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
    let title_w = to_wide_z("AetherRS Setup");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (600.0 * scale).round() as i32,
            (520.0 * scale).round() as i32,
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

    STATE.with(|c| {
        *c.borrow_mut() = Some(Box::new(AppState {
            hwnd,
            dark,
            accent: accent_color(),
            scale: wdpi,
            w: (cr.right as f32 / wdpi).max(1.0),
            h: (cr.bottom as f32 / wdpi).max(1.0),
            src_dir,
            dst_dir,
            dry_run,
            mods: InstallModules::default(),
            enable_startup,
            launch_after: true,
            restore_point: false,
            status: "Ready. Choose modules and click Install / Upgrade, Try Out, or Uninstall.".into(),
            is_err: false,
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
