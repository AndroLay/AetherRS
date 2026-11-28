//! Accurate Windows "Open with" handler enumeration (`SHAssocEnumHandlers` + installed app
//! discovery), menu icon loading (Win32 icons + WIC UWP PNG logos), and an aesthetic,
//! centered Win11 Mica "Open with" picker with live search, smooth draggable scrolling,
//! and "Always" / "Just once" actions.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, GENERIC_READ, HWND, LPARAM, LRESULT, POINT, RECT, S_OK, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR,
    VK_RETURN, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    ExtractIconExW, FileOpenDialog, IAssocHandler, IFileOpenDialog, SHAssocEnumHandlers,
    SHGetFileInfoW, SHLoadIndirectString, ShellExecuteW, ASSOC_FILTER_NONE, SHFILEINFOW,
    SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{from_wide, pcw, to_wide_z};

/// Menu command ID range reserved for our enriched "Open with" submenu (no overlap with shell CM).
pub const OW_CMD_FIRST: u32 = 0x6000;
pub const OW_CMD_CHOOSE: u32 = 0x7F00;

/// One registered or discovered application that can open a file type.
pub struct AssocApp {
    pub ui_name: String,
    pub raw_name: String,
    pub icon_path: String,
    pub icon_idx: i32,
    pub recommended: bool,
    pub subtitle: String,
    pub handler: Option<IAssocHandler>,
}

fn take_cotask_pwstr(p: PWSTR) -> String {
    if p.0.is_null() {
        return String::new();
    }
    // SAFETY: p is a COM-allocated NUL-terminated UTF-16 string freed right below.
    let s = unsafe {
        let mut n = 0usize;
        while *p.0.add(n) != 0 {
            n += 1;
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n));
        CoTaskMemFree(Some(p.0 as *const c_void));
        out
    };
    s
}

/// Returns `true` if Windows currently has a default association registered for `file_path`'s extension.
pub fn has_default_assoc(file_path: &Path) -> bool {
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return false;
    };
    if matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe" | "lnk" | "bat" | "cmd" | "com" | "msi" | "msc" | "cpl" | "url" | "ps1"
    ) {
        return true;
    }
    default_app_name(&format!(".{ext}")).is_some()
}

fn clean_subtitle(raw: &str, recommended: bool) -> String {
    let base = Path::new(raw.trim().trim_matches('"'))
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if !base.is_empty() && base.to_ascii_lowercase().ends_with(".exe") {
        base.to_string()
    } else if recommended {
        "Recommended app".into()
    } else {
        "Installed app".into()
    }
}

fn enum_sh_assoc(ext: &str, mark_recommended: bool, rec: &mut Vec<AssocApp>, other: &mut Vec<AssocApp>, seen: &mut Vec<String>) {
    let ext_w = to_wide_z(ext);
    let Ok(en) = (unsafe { SHAssocEnumHandlers(pcw(&ext_w), ASSOC_FILTER_NONE) }) else {
        return;
    };
    for _ in 0..128 {
        let mut slot: [Option<IAssocHandler>; 1] = [None];
        let mut got = 0u32;
        if unsafe { en.Next(&mut slot, Some(&mut got)) }.is_err() || got == 0 {
            break;
        }
        let Some(h) = slot[0].take() else { break };
        let ui_name = unsafe { h.GetUIName() }.map(take_cotask_pwstr).unwrap_or_default();
        if ui_name.trim().is_empty() {
            continue;
        }
        let key = ui_name.trim().to_ascii_lowercase();
        let raw_name = unsafe { h.GetName() }.map(take_cotask_pwstr).unwrap_or_default();
        let (icon_path, icon_idx) = {
            let mut p = PWSTR::null();
            let mut idx = 0i32;
            if unsafe { h.GetIconLocation(&mut p, &mut idx) }.is_ok() {
                (take_cotask_pwstr(p), idx)
            } else {
                (String::new(), 0)
            }
        };
        let is_rec = mark_recommended && (unsafe { h.IsRecommended() } == S_OK);
        let subtitle = clean_subtitle(&raw_name, is_rec);
        let app = AssocApp {
            ui_name: ui_name.trim().to_string(),
            raw_name,
            icon_path,
            icon_idx,
            recommended: is_rec,
            subtitle,
            handler: Some(h),
        };
        if seen.iter().any(|k| *k == key) {
            if app.recommended {
                if let Some(oi) = other.iter().position(|a| a.ui_name.eq_ignore_ascii_case(&app.ui_name)) {
                    other.remove(oi);
                    rec.push(app);
                }
            }
            continue;
        }
        seen.push(key);
        if app.recommended {
            rec.push(app);
        } else {
            other.push(app);
        }
    }
}

fn reg_read_default_str(hkey: HKEY) -> Option<String> {
    let mut ty = REG_VALUE_TYPE(0);
    let mut sz = 0u32;
    let r = unsafe { RegQueryValueExW(hkey, PCWSTR::null(), None, Some(&mut ty), None, Some(&mut sz)) };
    if r.is_err() || sz < 2 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        return None;
    }
    let mut buf = vec![0u16; (sz as usize / 2) + 2];
    let r = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR::null(),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut sz),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let raw = String::from_utf16_lossy(&buf[..len]).trim().trim_matches('"').to_string();
    if raw.is_empty() {
        return None;
    }
    if raw.contains('%') {
        let mut out = vec![0u16; 1024];
        let src = to_wide_z(&raw);
        let n = unsafe {
            windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&src), Some(&mut out))
        } as usize;
        if n > 1 && n <= out.len() {
            return Some(String::from_utf16_lossy(&out[..n - 1]).trim().trim_matches('"').to_string());
        }
    }
    Some(raw)
}

fn friendly_name_for_exe(exe_path: &Path) -> String {
    let stem = exe_path.file_stem().and_then(|s| s.to_str()).unwrap_or("App");
    let lower = stem.to_ascii_lowercase();
    match lower.as_str() {
        "aethernotepad" => "AetherRS Notepad".into(),
        "aetherphotos" => "AetherRS Photos".into(),
        "aethermedia" => "AetherRS Media Player".into(),
        "aetherpaint" => "AetherRS Paint".into(),
        "aethersnip" => "AetherRS Snipping Tool".into(),
        "code" => "Visual Studio Code".into(),
        "cursor" => "Cursor".into(),
        "notepad++" => "Notepad++".into(),
        "chrome" => "Google Chrome".into(),
        "msedge" => "Microsoft Edge".into(),
        "firefox" => "Mozilla Firefox".into(),
        "brave" => "Brave Browser".into(),
        "vlc" => "VLC media player".into(),
        "7zfm" => "7-Zip File Manager".into(),
        "winrar" => "WinRAR".into(),
        "mspaint" => "Paint".into(),
        "notepad" => "Notepad".into(),
        "wordpad" => "WordPad".into(),
        "winword" => "Microsoft Word".into(),
        "excel" => "Microsoft Excel".into(),
        "powerpnt" => "Microsoft PowerPoint".into(),
        "acrord32" | "acrobat" => "Adobe Acrobat".into(),
        "sublime_text" => "Sublime Text".into(),
        "devenv" => "Visual Studio".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "App".into(),
            }
        }
    }
}

fn skip_helper_exe(stem_low: &str) -> bool {
    matches!(
        stem_low,
        "cmd" | "powershell" | "pwsh" | "conhost" | "regedit" | "taskmgr" | "mmc"
            | "rundll32" | "msiexec" | "setup" | "unins000" | "uninstall" | "update"
            | "updater" | "crashhandler" | "aethershell" | "aetherboot" | "aethergov"
            | "aetherguard" | "aetherfiles" | "aethersetup" | "aethercopy" | "aethersettings"
            | "aethertaskmgr" | "aethervolmixer" | "aetheradmin" | "aethercleanup"
            | "aethersearch" | "aethercam" | "aethercalc" | "aetherclock" | "explorer"
            | "iexplore" | "wmplayer" | "write" | "pbrush" | "cmmgr32" | "table30"
    ) || stem_low.contains("uninst")
        || stem_low.contains("helper")
        || stem_low.contains("daemon")
        || stem_low.contains("service")
}

/// Add AetherRS native file-capable apps + registered desktop App Paths so the Open With picker
/// always offers a comprehensive, selectable, scrollable list of real installed apps.
fn append_installed_apps(other: &mut Vec<AssocApp>, seen: &mut Vec<String>) {
    let dir = crate::log::exe_dir();
    let aether_apps = [
        ("AetherRS Notepad", "aethernotepad.exe"),
        ("AetherRS Photos", "aetherphotos.exe"),
        ("AetherRS Media Player", "aethermedia.exe"),
        ("AetherRS Paint", "aetherpaint.exe"),
        ("AetherRS Snipping Tool", "aethersnip.exe"),
    ];
    for (ui, exe) in aether_apps {
        let key = ui.to_ascii_lowercase();
        let p = dir.join(exe);
        if p.is_file() && !seen.iter().any(|k| *k == key) {
            seen.push(key);
            let ps = p.to_string_lossy().into_owned();
            other.push(AssocApp {
                ui_name: ui.into(),
                raw_name: ps.clone(),
                icon_path: ps,
                icon_idx: 0,
                recommended: false,
                subtitle: exe.into(),
                handler: None,
            });
        }
    }

    let subkey = to_wide_z(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths");
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hparent = HKEY::default();
        if unsafe { RegOpenKeyExW(root, pcw(&subkey), Some(0), KEY_READ, &mut hparent) }.is_err() {
            continue;
        }
        for idx in 0..256u32 {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let er = unsafe {
                RegEnumKeyExW(
                    hparent,
                    idx,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if er.is_err() {
                break;
            }
            let kname = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if !kname.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            let stem_low = Path::new(&kname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if stem_low.is_empty() || skip_helper_exe(&stem_low) {
                continue;
            }
            let kw = to_wide_z(&kname);
            let mut hsub = HKEY::default();
            if unsafe { RegOpenKeyExW(hparent, pcw(&kw), Some(0), KEY_READ, &mut hsub) }.is_err() {
                continue;
            }
            let path_opt = reg_read_default_str(hsub);
            let _ = unsafe { RegCloseKey(hsub) };
            let Some(exe_str) = path_opt else { continue };
            let exe_p = Path::new(&exe_str);
            if !exe_p.is_file() {
                continue;
            }
            let ui_name = friendly_name_for_exe(exe_p);
            let key = ui_name.to_ascii_lowercase();
            if seen.iter().any(|k| *k == key) {
                continue;
            }
            seen.push(key);
            other.push(AssocApp {
                ui_name,
                raw_name: exe_str.clone(),
                icon_path: exe_str,
                icon_idx: 0,
                recommended: false,
                subtitle: kname,
                handler: None,
            });
        }
        let _ = unsafe { RegCloseKey(hparent) };
    }
}

/// Enumerate all applications Windows knows can open `file_path`, split cleanly into
/// Recommended apps first (in Windows order) followed by Other apps (alphabetical), deduplicated,
/// supplemented with installed desktop apps so the picker is never empty.
pub fn enumerate_handlers(file_path: &Path) -> Vec<AssocApp> {
    let ext = match file_path.extension().and_then(|e| e.to_str()) {
        Some(e) if !e.is_empty() => format!(".{e}"),
        // Extensionless files: fall back to .txt so text editors and general apps are offered.
        _ => ".txt".to_string(),
    };

    let mut rec: Vec<AssocApp> = Vec::new();
    let mut other: Vec<AssocApp> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    enum_sh_assoc(&ext, true, &mut rec, &mut other, &mut seen);
    // If Windows returned few handlers for an uncommon/unknown extension, also include text/general handlers.
    if rec.len() + other.len() < 8 && !ext.eq_ignore_ascii_case(".txt") {
        enum_sh_assoc(".txt", false, &mut rec, &mut other, &mut seen);
    }
    append_installed_apps(&mut other, &mut seen);

    other.sort_by(|a, b| a.ui_name.to_ascii_lowercase().cmp(&b.ui_name.to_ascii_lowercase()));
    rec.extend(other);
    rec
}

/// Pure helper: filter apps by case-insensitive query matching `ui_name` or `subtitle`.
pub fn matches_app_filter(ui_name: &str, subtitle: &str, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    ui_name.to_ascii_lowercase().contains(&q) || subtitle.to_ascii_lowercase().contains(&q)
}

/// Pure helper: footer button labels for the Open With dialog.
/// When an app is selected, show ("Always", "Just once"); when no app is available/matched,
/// show ("Close", "Browse Microsoft Store").
pub fn footer_labels(has_selection: bool) -> (&'static str, &'static str) {
    if has_selection {
        ("Always", "Just once")
    } else {
        ("Close", "Browse Microsoft Store")
    }
}

/// Expand a Windows PRI / indirect resource string (`@{PackageFullName?ms-resource://...}`)
/// to a real filesystem path via `SHLoadIndirectString`.
fn expand_indirect_string(s: &str) -> Option<String> {
    if !s.starts_with('@') {
        return None;
    }
    let src = to_wide_z(s);
    let mut out = vec![0u16; 1024];
    if unsafe { SHLoadIndirectString(pcw(&src), &mut out, None) }.is_ok() {
        let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        let resolved = String::from_utf16_lossy(&out[..len]).trim().trim_matches('"').to_string();
        if !resolved.is_empty() {
            return Some(resolved);
        }
    }
    None
}

/// Resolve a UWP/MSIX resource logo path (including `@{...}` indirect strings and paths
/// missing `.scale-100` / `.targetsize-24` suffixes).
fn resolve_image_path(path: &str) -> Option<PathBuf> {
    let raw = path.trim().trim_matches('"');
    if raw.is_empty() {
        return None;
    }
    let expanded;
    let clean = if raw.starts_with('@') {
        expanded = expand_indirect_string(raw)?;
        expanded.as_str()
    } else {
        raw
    };
    let p = Path::new(clean);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    let ext = p.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("png") && !ext.eq_ignore_ascii_case("jpg") {
        return None;
    }
    let stem = p.file_stem()?.to_str()?;
    let dir = p.parent()?;
    for suffix in [
        ".targetsize-24_altform-unplated",
        ".targetsize-32_altform-unplated",
        ".targetsize-24",
        ".targetsize-32",
        ".scale-150",
        ".scale-125",
        ".scale-100",
        ".scale-200",
    ] {
        let cand = dir.join(format!("{stem}{suffix}.{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        let prefix = format!("{}.", stem.to_ascii_lowercase());
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if low.starts_with(&prefix) && low.ends_with(&format!(".{}", ext.to_ascii_lowercase())) {
                return Some(ent.path());
            }
        }
    }
    None
}

/// Decode an image file (PNG/JPG/BMP) via WIC into a top-down 32-bit premultiplied BGRA DIB.
fn decode_wic_dib(path: &Path, size: i32) -> Option<(HBITMAP, Vec<u32>)> {
    let f: IWICImagingFactory = unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
    }
    .ok()?;
    let wp = to_wide_z(&path.to_string_lossy());
    let dec = unsafe {
        f.CreateDecoderFromFilename(pcw(&wp), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
    }
    .ok()?;
    let fr = unsafe { dec.GetFrame(0) }.ok()?;
    let fsrc: &IWICBitmapSource = &fr;
    let scl = unsafe { f.CreateBitmapScaler() }.ok()?;
    unsafe { scl.Initialize(fsrc, size as u32, size as u32, WICBitmapInterpolationModeFant) }.ok()?;
    let cv = unsafe { f.CreateFormatConverter() }.ok()?;
    unsafe {
        cv.Initialize(
            &scl,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    }
    .ok()?;

    let stride = (size * 4) as u32;
    let mut pixels = vec![0u32; (size * size) as usize];
    let buf = unsafe {
        std::slice::from_raw_parts_mut(pixels.as_mut_ptr() as *mut u8, pixels.len() * 4)
    };
    unsafe { cv.CopyPixels(std::ptr::null(), stride, buf) }.ok()?;

    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
    }
    Some((bmp, pixels))
}

/// Convert a 32-bit DIB HBITMAP into an HICON (caller owns and destroys the HICON).
fn dib_to_hicon(color_bmp: HBITMAP, size: i32) -> Option<HICON> {
    let mask_bytes = (((size + 31) / 32) * 4 * size) as usize;
    let zeros = vec![0u8; mask_bytes.max(4)];
    let mask = unsafe {
        windows::Win32::Graphics::Gdi::CreateBitmap(size, size, 1, 1, Some(zeros.as_ptr() as *const c_void))
    };
    if mask.is_invalid() {
        return None;
    }
    let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color_bmp };
    let icon = unsafe { CreateIconIndirect(&ii) }.ok();
    let _ = unsafe { DeleteObject(HGDIOBJ(mask.0)) };
    icon.filter(|h| !h.is_invalid())
}

/// Render an HICON into a 32-bit premultiplied BGRA top-down HBITMAP for Win32 menus.
fn hicon_to_menu_bmp(icon: HICON, size: i32) -> Option<HBITMAP> {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let Ok(bmp) = (unsafe { CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) }) else {
        let _ = unsafe { DeleteDC(dc) };
        return None;
    };
    let n = (size * size) as usize;
    unsafe {
        std::slice::from_raw_parts_mut(bits as *mut u32, n).fill(0);
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        let _ = DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, n);
        let has_alpha = px.iter().any(|&p| (p >> 24) != 0);
        if !has_alpha {
            for p in px.iter_mut() {
                if (*p & 0x00FF_FFFF) != 0 {
                    *p |= 0xFF00_0000;
                }
            }
        }
    }
    Some(bmp)
}

/// Load a file's shell icon at 32px for the dialog header.
fn load_file_hicon(file_path: &Path) -> Option<HICON> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(|e| format!(".{e}"))
        .unwrap_or_else(|| ".txt".into());
    let w = to_wide_z(&ext);
    let mut sfi = SHFILEINFOW::default();
    let r = unsafe {
        SHGetFileInfoW(
            pcw(&w),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    (r != 0 && !sfi.hIcon.is_invalid()).then_some(sfi.hIcon)
}

/// Extract an HICON for an `AssocApp` at `size` px (supports both Win32 EXE/DLL icons and UWP PNG logos).
pub fn load_app_hicon(app: &AssocApp, size: i32) -> Option<HICON> {
    if let Some(img) = resolve_image_path(&app.icon_path) {
        let ext = img.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("bmp") {
            if let Some((bmp, _)) = decode_wic_dib(&img, size) {
                let icon = dib_to_hicon(bmp, size);
                let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
                if icon.is_some() {
                    return icon;
                }
            }
        }
    }
    let src = if !app.icon_path.is_empty() { &app.icon_path } else { &app.raw_name };
    let clean = src.trim().trim_matches('"');
    if !clean.is_empty() {
        let w = to_wide_z(clean);
        let mut small = HICON::default();
        let mut large = HICON::default();
        let n = unsafe {
            ExtractIconExW(
                pcw(&w),
                app.icon_idx,
                if size >= 24 { Some(&mut large) } else { None },
                if size < 24 { Some(&mut small) } else { None },
                1,
            )
        };
        let picked = if size >= 24 { large } else { small };
        if n > 0 && !picked.is_invalid() {
            return Some(picked);
        }
        let mut sfi = SHFILEINFOW::default();
        let flags = SHGFI_ICON | if size < 24 { SHGFI_SMALLICON } else { Default::default() };
        let r = unsafe {
            SHGetFileInfoW(
                pcw(&w),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if r != 0 && !sfi.hIcon.is_invalid() {
            return Some(sfi.hIcon);
        }
    }
    let raw = app.raw_name.trim().trim_matches('"');
    if !raw.is_empty() && raw != clean && Path::new(raw).is_file() {
        let w = to_wide_z(raw);
        let mut sfi = SHFILEINFOW::default();
        let flags = SHGFI_ICON | if size < 24 { SHGFI_SMALLICON } else { Default::default() };
        let r = unsafe {
            SHGetFileInfoW(
                pcw(&w),
                windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if r != 0 && !sfi.hIcon.is_invalid() {
            return Some(sfi.hIcon);
        }
    }
    let mut sfi = SHFILEINFOW::default();
    let exe_w = to_wide_z(".exe");
    let flags = SHGFI_ICON | SHGFI_USEFILEATTRIBUTES | if size < 24 { SHGFI_SMALLICON } else { Default::default() };
    let r = unsafe {
        SHGetFileInfoW(
            pcw(&exe_w),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    (r != 0 && !sfi.hIcon.is_invalid()).then_some(sfi.hIcon)
}

/// Load a 32-bit premultiplied BGRA menu bitmap for an `AssocApp`.
pub fn load_app_menu_bitmap(app: &AssocApp, size: i32) -> Option<HBITMAP> {
    if let Some(img) = resolve_image_path(&app.icon_path) {
        let ext = img.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("bmp") {
            if let Some((bmp, _)) = decode_wic_dib(&img, size) {
                return Some(bmp);
            }
        }
    }
    let icon = load_app_hicon(app, size)?;
    let bmp = hicon_to_menu_bmp(icon, size);
    let _ = unsafe { DestroyIcon(icon) };
    bmp
}

/// Built submenu + owned resources (`handlers` and `bitmaps` must be freed after menu tracking).
pub struct OpenWithMenu {
    pub menu: HMENU,
    pub more_menu: Option<HMENU>,
    pub handlers: Vec<AssocApp>,
    pub bitmaps: Vec<HBITMAP>,
}

impl OpenWithMenu {
    pub fn cleanup_bitmaps(&mut self) {
        for b in self.bitmaps.drain(..) {
            let _ = unsafe { DeleteObject(HGDIOBJ(b.0)) };
        }
    }
}

fn append_app_item(menu: HMENU, id: u32, app: &AssocApp, icon_px: i32, bitmaps: &mut Vec<HBITMAP>) {
    let label = app.ui_name.replace('&', "&&");
    let w = to_wide_z(&label);
    let _ = unsafe { AppendMenuW(menu, MF_STRING, id as usize, pcw(&w)) };
    if let Some(bmp) = load_app_menu_bitmap(app, icon_px) {
        let mii = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: bmp,
            ..Default::default()
        };
        let _ = unsafe { SetMenuItemInfoW(menu, id, false, &mii) };
        bitmaps.push(bmp);
    }
}

/// Build an accurate "Open with" submenu containing all recommended apps, other installed apps,
/// and "Choose another app..." which opens our centered Win11 Mica picker dialog.
pub fn build_submenu(file_path: &Path, icon_px: i32) -> Option<OpenWithMenu> {
    let handlers = enumerate_handlers(file_path);
    let menu = unsafe { CreatePopupMenu() }.ok()?;
    let mut bitmaps: Vec<HBITMAP> = Vec::new();
    let mut more_menu: Option<HMENU> = None;

    let rec_count = handlers.iter().filter(|a| a.recommended).count();
    let other_count = handlers.len().saturating_sub(rec_count);

    for (i, app) in handlers.iter().enumerate().take(rec_count.min(14)) {
        append_app_item(menu, OW_CMD_FIRST + i as u32, app, icon_px, &mut bitmaps);
    }

    if other_count > 0 {
        let inline_other = if rec_count <= 2 { other_count.min(6) } else { 0 };
        if inline_other > 0 {
            if rec_count > 0 {
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            for i in rec_count..(rec_count + inline_other) {
                append_app_item(menu, OW_CMD_FIRST + i as u32, &handlers[i], icon_px, &mut bitmaps);
            }
        }
        let rest_start = rec_count + inline_other;
        if rest_start < handlers.len() {
            if rec_count > 0 || inline_other > 0 {
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            if let Ok(sub) = unsafe { CreatePopupMenu() } {
                for i in rest_start..handlers.len().min(64) {
                    append_app_item(sub, OW_CMD_FIRST + i as u32, &handlers[i], icon_px, &mut bitmaps);
                }
                let lbl = to_wide_z("More apps");
                let _ = unsafe { AppendMenuW(menu, MF_POPUP, sub.0 as usize, pcw(&lbl)) };
                more_menu = Some(sub);
            }
        }
    }

    if !handlers.is_empty() {
        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    let choose = to_wide_z("&Choose another app...");
    let _ = unsafe { AppendMenuW(menu, MF_STRING, OW_CMD_CHOOSE as usize, pcw(&choose)) };

    Some(OpenWithMenu { menu, more_menu, handlers, bitmaps })
}

/// Launch `file_path` with `exe_path` via ShellExecuteW.
fn launch_exe_with_file(owner: HWND, exe_path: &str, file_path: &Path) -> bool {
    let verb = to_wide_z("open");
    let exe_w = to_wide_z(exe_path);
    let params = format!("\"{}\"", file_path.to_string_lossy());
    let params_w = to_wide_z(&params);
    let dir = file_path.parent().map(|d| to_wide_z(&d.to_string_lossy()));
    let dir_p = dir.as_ref().map_or(PCWSTR::null(), |v| pcw(v));
    let r = unsafe {
        ShellExecuteW(
            if owner.0.is_null() { None } else { Some(owner) },
            pcw(&verb),
            pcw(&exe_w),
            pcw(&params_w),
            dir_p,
            SW_SHOWNORMAL,
        )
    };
    (r.0 as isize) > 32
}

/// Create an `IDataObject` for a single file path (needed by `IAssocHandler::Invoke`).
pub fn data_object_for_path(path: &Path) -> Option<IDataObject> {
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, BHID_DataObject};
    let item: IShellItem = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)
    }
    .ok()?;
    unsafe { item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) }.ok()
}

/// Invoke `app` on `file_path` (tries `IAssocHandler::Invoke` first, then direct exe launch).
pub fn invoke_handler(owner: HWND, app: &AssocApp, data_obj: Option<&IDataObject>, file_path: &Path) -> bool {
    if let Some(ref handler) = app.handler {
        let owned_do;
        let pdo = match data_obj {
            Some(d) => Some(d),
            None => {
                owned_do = data_object_for_path(file_path);
                owned_do.as_ref()
            }
        };
        if let Some(d) = pdo {
            if unsafe { handler.Invoke(d) }.is_ok() {
                return true;
            }
        }
    }
    let raw = app.raw_name.trim().trim_matches('"');
    if !raw.is_empty() && Path::new(raw).is_file() && launch_exe_with_file(owner, raw, file_path) {
        return true;
    }
    crate::shell_ipc::ask_shell_open(&file_path.to_string_lossy())
}

/// Register a per-user HKCU `Applications\<exe>` + `OpenWithProgids` entry for a direct desktop EXE
/// when the user picks "Always" on a supplemental app without an `IAssocHandler`.
fn register_user_exe_default(exe_path: &str, ui_name: &str, file_path: &Path) {
    let Some(ext) = file_path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty()) else {
        return;
    };
    let Some(exe_name) = Path::new(exe_path).file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let progid = format!("AetherRS.Custom.{}", ext.to_ascii_lowercase());
    let cmd = format!("\"{exe_path}\" \"%1\"");
    let _ = crate::reg::set_string(&format!(r"Software\Classes\Applications\{exe_name}"), "FriendlyAppName", ui_name);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\Applications\{exe_name}\shell\open\command"), "", &cmd);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\{progid}"), "", ui_name);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\{progid}\DefaultIcon"), "", &format!("{exe_path},0"));
    let _ = crate::reg::set_string(&format!(r"Software\Classes\{progid}\shell\open\command"), "", &cmd);
    let _ = crate::reg::set_string(&format!(r"Software\Classes\.{ext}\OpenWithProgids"), &progid, "");
    // Only set HKCU default if no stronger UserChoice already owns the extension.
    if default_app_name(&format!(".{ext}")).is_none() {
        let _ = crate::reg::set_string(&format!(r"Software\Classes\.{ext}"), "", &progid);
    }
}

/// Set `app` as default handler (when Windows permits `MakeDefault`) and invoke it on `file_path`.
pub fn make_default_and_invoke(
    owner: HWND,
    app: &AssocApp,
    data_obj: Option<&IDataObject>,
    file_path: &Path,
) -> bool {
    if let Some(ref handler) = app.handler {
        let desc = to_wide_z(&app.ui_name);
        let _ = unsafe { handler.MakeDefault(pcw(&desc)) };
    } else {
        let raw = app.raw_name.trim().trim_matches('"');
        if !raw.is_empty() && Path::new(raw).is_file() {
            register_user_exe_default(raw, &app.ui_name, file_path);
        }
    }
    invoke_handler(owner, app, data_obj, file_path)
}

/// Browse for any `.exe` on the PC and open `file_path` with it.
fn browse_exe_and_open(owner: HWND, file_path: &Path) -> bool {
    let Ok(dlg) = (unsafe {
        CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
    }) else {
        return false;
    };
    let title = to_wide_z("Choose an app on your PC");
    let f_name = to_wide_z("Applications (*.exe)");
    let f_spec = to_wide_z("*.exe");
    let filters = [COMDLG_FILTERSPEC { pszName: pcw(&f_name), pszSpec: pcw(&f_spec) }];
    unsafe {
        let _ = dlg.SetTitle(pcw(&title));
        let _ = dlg.SetFileTypes(&filters);
    }
    if unsafe { dlg.Show(if owner.0.is_null() { None } else { Some(owner) }) }.is_err() {
        return false;
    }
    let Ok(item) = (unsafe { dlg.GetResult() }) else { return false };
    let Ok(p) = (unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }) else { return false };
    let exe = take_cotask_pwstr(p);
    if exe.is_empty() {
        return false;
    }
    launch_exe_with_file(owner, &exe, file_path)
}

// ============================================================================
// Centered Aesthetic Win11 Mica "Open with" dialog ("Always" / "Just once")
// ============================================================================

const DLG_CLASS: &str = "AetherRSOpenWithDlg";
const HEADER_H: f32 = 114.0;
const FOOTER_H: f32 = 84.0;

struct RowEntry {
    /// None = section header or utility link; Some(idx) = index into `apps`.
    app_idx: Option<usize>,
    label: String,
    sub: String,
    /// Link rows after apps: 2 = Choose an app on your PC, 5 = Browse apps in the Microsoft Store.
    action: i32,
}

struct DlgState {
    hwnd: HWND,
    owner: HWND,
    file_path: PathBuf,
    file_name: String,
    ext_label: String,
    file_icon: Option<HICON>,
    apps: Vec<AssocApp>,
    default_idx: Option<usize>,
    icons: Vec<Option<HICON>>,
    data_obj: Option<IDataObject>,
    filter: String,
    rows: Vec<RowEntry>,
    selected: Option<usize>,
    hover_row: Option<usize>,
    hover_btn: i32, // 0=none, 1=close, 3=always, 4=once, 6=clear_search
    hover_sb: bool,
    drag_sb: Option<(f32, f32)>, // (start_y_dip, start_scroll)
    scroll: f32,
    dark: bool,
    accent: Color,
    scale: f32,
    w_dip: f32,
    h_dip: f32,
    done: bool,
    tracking: bool,
}

impl Drop for DlgState {
    fn drop(&mut self) {
        if let Some(h) = self.file_icon.take() {
            let _ = unsafe { DestroyIcon(h) };
        }
        for ic in self.icons.drain(..) {
            if let Some(h) = ic {
                let _ = unsafe { DestroyIcon(h) };
            }
        }
    }
}

thread_local! {
    static ACTIVE_DLG: RefCell<Option<Box<DlgState>>> = const { RefCell::new(None) };
}

fn c_rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let packed = crate::reg::get_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
        .or_else(|| crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentColorMenu"))
        .unwrap_or(0xFFD4_7800);
    let r = (packed & 0xFF) as u8;
    let g = ((packed >> 8) & 0xFF) as u8;
    let b = ((packed >> 16) & 0xFF) as u8;
    c_rgba(r, g, b, 1.0)
}

impl DlgState {
    fn rebuild_rows(&mut self) {
        let mut rec = Vec::new();
        let mut oth = Vec::new();
        for (i, a) in self.apps.iter().enumerate() {
            if Some(i) == self.default_idx {
                continue;
            }
            if !matches_app_filter(&a.ui_name, &a.subtitle, &self.filter) {
                continue;
            }
            if a.recommended {
                rec.push(i);
            } else {
                oth.push(i);
            }
        }
        self.rows.clear();
        let header = |label: String| RowEntry { app_idx: None, label, sub: String::new(), action: 0 };
        let app_row = |i: usize, apps: &[AssocApp], tag: Option<&str>| RowEntry {
            app_idx: Some(i),
            label: apps[i].ui_name.clone(),
            sub: tag.map(|s| s.to_string()).unwrap_or_else(|| apps[i].subtitle.clone()),
            action: 0,
        };

        if let Some(d) = self.default_idx {
            if matches_app_filter(&self.apps[d].ui_name, &self.apps[d].subtitle, &self.filter) {
                self.rows.push(header("Default app".into()));
                self.rows.push(app_row(d, &self.apps, Some("Current default")));
            }
        }
        if !rec.is_empty() {
            let lbl = if self.ext_label.is_empty() {
                format!("Suggested apps ({})", rec.len())
            } else {
                format!("Suggested for {} ({})", self.ext_label, rec.len())
            };
            self.rows.push(header(lbl));
            for i in rec {
                self.rows.push(app_row(i, &self.apps, None));
            }
        }
        if !oth.is_empty() {
            self.rows.push(header(format!("More apps on your PC ({})", oth.len())));
            for i in oth {
                self.rows.push(app_row(i, &self.apps, None));
            }
        }
        let has_apps = self.rows.iter().any(|r| r.app_idx.is_some());
        if has_apps {
            self.rows.push(header("Other ways to open".into()));
            self.rows.push(RowEntry {
                app_idx: None,
                label: "Choose an app on your PC...".into(),
                sub: "Browse for any executable (.exe)".into(),
                action: 2,
            });
            self.rows.push(RowEntry {
                app_idx: None,
                label: "Browse apps in the Microsoft Store".into(),
                sub: "Find compatible apps in Store".into(),
                action: 5,
            });
        } else {
            if !self.filter.trim().is_empty() {
                self.rows.push(RowEntry {
                    app_idx: None,
                    label: "Clear search filter".into(),
                    sub: format!("Show all {} installed apps again", self.apps.len()),
                    action: 6,
                });
            }
            self.rows.push(RowEntry {
                app_idx: None,
                label: "Choose an app on your PC...".into(),
                sub: "Browse for any executable (.exe)".into(),
                action: 2,
            });
        }

        let sel_ok = self.selected.is_some_and(|s| self.rows.iter().any(|r| r.app_idx == Some(s)));
        if !sel_ok {
            self.selected = self.rows.iter().find_map(|r| r.app_idx);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn is_empty_state(&self) -> bool {
        self.selected.is_none()
    }

    fn list_start_offset(&self) -> f32 {
        if self.is_empty_state() { 268.0 } else { 4.0 }
    }

    fn close_rect(&self) -> Rect {
        Rect { left: self.w_dip - 42.0, top: 14.0, right: self.w_dip - 14.0, bottom: 42.0 }
    }

    fn search_rect(&self) -> Rect {
        Rect { left: 20.0, top: 68.0, right: self.w_dip - 20.0, bottom: 102.0 }
    }

    fn clear_search_rect(&self) -> Rect {
        let sr = self.search_rect();
        Rect { left: sr.right - 28.0, top: sr.top + 4.0, right: sr.right - 4.0, bottom: sr.bottom - 4.0 }
    }

    fn list_rect(&self) -> Rect {
        Rect { left: 0.0, top: HEADER_H, right: self.w_dip, bottom: self.h_dip - FOOTER_H }
    }

    fn scrollbar_track_rect(&self) -> Rect {
        let lr = self.list_rect();
        Rect { left: self.w_dip - 14.0, top: lr.top + 6.0, right: self.w_dip - 2.0, bottom: lr.bottom - 6.0 }
    }

    fn scrollbar_thumb_rect(&self) -> Option<Rect> {
        let max_s = self.max_scroll();
        if max_s <= 0.0 {
            return None;
        }
        let tr = self.scrollbar_track_rect();
        let vh = (tr.bottom - tr.top).max(1.0);
        let total = self.content_height().max(vh);
        let th = (vh * (vh / total)).clamp(32.0, vh);
        let ty = tr.top + (self.scroll / max_s) * (vh - th);
        let w = if self.hover_sb || self.drag_sb.is_some() { 6.0 } else { 4.0 };
        Some(Rect { left: self.w_dip - 5.0 - w, top: ty, right: self.w_dip - 5.0, bottom: ty + th })
    }

    fn footer_rects(&self) -> (Rect, Rect) {
        let (pad, gap) = (20.0, 10.0);
        let btn_w = (self.w_dip - pad * 2.0 - gap) / 2.0;
        let top = self.h_dip - 50.0;
        let bot = top + 36.0;
        let always = Rect { left: pad, top, right: pad + btn_w, bottom: bot };
        let once = Rect { left: pad + btn_w + gap, top, right: self.w_dip - pad, bottom: bot };
        (always, once)
    }

    fn row_height(r: &RowEntry) -> f32 {
        match (r.app_idx, r.action) {
            (Some(_), _) | (None, 2) | (None, 5) | (None, 6) => 60.0,
            _ => 34.0,
        }
    }

    fn content_height(&self) -> f32 {
        self.list_start_offset() + self.rows.iter().map(Self::row_height).sum::<f32>() + 10.0
    }

    fn max_scroll(&self) -> f32 {
        let lr = self.list_rect();
        (self.content_height() - (lr.bottom - lr.top)).max(0.0)
    }

    fn ensure_selected_visible(&mut self) {
        let Some(sel) = self.selected else { return };
        let lr = self.list_rect();
        let vh = lr.bottom - lr.top;
        let mut y = 4.0;
        for r in &self.rows {
            let h = Self::row_height(r);
            if r.app_idx == Some(sel) {
                if y < self.scroll {
                    self.scroll = y;
                } else if y + h > self.scroll + vh {
                    self.scroll = (y + h - vh).max(0.0);
                }
                break;
            }
            y += h;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn move_sel(&mut self, delta: i32) {
        let items: Vec<usize> = self.rows.iter().filter_map(|r| r.app_idx).collect();
        if items.is_empty() {
            return;
        }
        let cur = self.selected.and_then(|s| items.iter().position(|&x| x == s)).unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, items.len() as i32 - 1) as usize;
        self.selected = Some(items[next]);
        self.ensure_selected_visible();
    }

    fn hit_test_row(&self, x: f32, y: f32) -> Option<usize> {
        let lr = self.list_rect();
        if x < 12.0 || x > self.w_dip - 16.0 || y < lr.top || y > lr.bottom {
            return None;
        }
        let mut ry = lr.top + self.list_start_offset() - self.scroll;
        for (i, r) in self.rows.iter().enumerate() {
            let h = Self::row_height(r);
            if y >= ry && y < ry + h {
                return (r.app_idx.is_some() || r.action != 0).then_some(i);
            }
            ry += h;
        }
        None
    }

    fn hit_test_btn(&self, x: f32, y: f32) -> i32 {
        let in_r = |r: Rect| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if in_r(self.close_rect()) {
            return 1;
        }
        if !self.filter.is_empty() && in_r(self.clear_search_rect()) {
            return 6;
        }
        let (left_btn, right_btn) = self.footer_rects();
        if in_r(left_btn) {
            if self.is_empty_state() { 1 } else { 3 }
        } else if in_r(right_btn) {
            if self.is_empty_state() { 5 } else { 4 }
        } else {
            0
        }
    }

    fn paint(&self, hdc: HDC) {
        let pw = (self.w_dip * self.scale).round() as i32;
        let ph = (self.h_dip * self.scale).round() as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        c.set_mica(true);
        c.clear_transparent();

        let dark = self.dark;
        let body_bg = if dark { c_rgba(32, 33, 39, 0.94) } else { c_rgba(249, 250, 252, 0.96) };
        let foot_bg = if dark { c_rgba(25, 26, 31, 0.98) } else { c_rgba(241, 243, 247, 0.98) };
        let card_bg = if dark { c_rgba(255, 255, 255, 0.045) } else { c_rgba(255, 255, 255, 0.82) };
        let card_hot = if dark { c_rgba(255, 255, 255, 0.085) } else { c_rgba(255, 255, 255, 0.98) };
        let border = if dark { c_rgba(255, 255, 255, 0.09) } else { c_rgba(15, 23, 42, 0.09) };
        let text = if dark { c_rgba(248, 250, 252, 1.0) } else { c_rgba(18, 22, 28, 1.0) };
        let sub = if dark { c_rgba(166, 174, 188, 1.0) } else { c_rgba(92, 102, 118, 1.0) };
        let dis = if dark { c_rgba(255, 255, 255, 0.34) } else { c_rgba(0, 0, 0, 0.34) };

        let acc = self.accent;
        let acc_soft = Color { r: acc.r, g: acc.g, b: acc.b, a: if dark { 0.16 } else { 0.10 } };
        let acc_edge = Color { r: acc.r, g: acc.g, b: acc.b, a: if dark { 0.55 } else { 0.45 } };
        let acc_pill = if dark {
            Color { r: acc.r + (1.0 - acc.r) * 0.35, g: acc.g + (1.0 - acc.g) * 0.35, b: acc.b + (1.0 - acc.b) * 0.35, a: 1.0 }
        } else {
            acc
        };
        let acc_hov = Color { r: (acc.r * 0.88).clamp(0.0, 1.0), g: (acc.g * 0.88).clamp(0.0, 1.0), b: (acc.b * 0.88).clamp(0.0, 1.0), a: 1.0 };

        c.fill(Rect { left: 0.0, top: 0.0, right: self.w_dip, bottom: self.h_dip }, 0.0, body_bg);

        let f_title = Font::new("Segoe UI Variable Display", 17.5, 600, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 11.5, 600, false, self.scale);
        let f_item = Font::new("Segoe UI Variable Text", 13.5, 600, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 13.0, 600, true, self.scale);
        let f_glyph = Font::new("Segoe Fluent Icons", 14.0, 400, true, self.scale);
        let f_glyph_lg = Font::new("Segoe Fluent Icons", 20.0, 400, true, self.scale);

        // Header: file icon badge + title + filename + ext pill + close button
        let fplate = Rect { left: 20.0, top: 16.0, right: 60.0, bottom: 56.0 };
        c.fill(fplate, 10.0, card_bg);
        c.stroke(fplate, 10.0, border, 1.0);
        if let Some(fi) = self.file_icon {
            c.icon(fi, 26.0, 22.0, 28.0);
        } else {
            c.text("\u{E8A5}", &f_glyph_lg, fplate, acc_pill);
        }

        let heading = if self.ext_label.is_empty() {
            "Open this file with...".to_string()
        } else {
            format!("Open {} file with...", self.ext_label)
        };
        c.text(&heading, &f_title, Rect { left: 72.0, top: 15.0, right: self.w_dip - 52.0, bottom: 39.0 }, text);
        c.text(&self.file_name, &f_sub, Rect { left: 72.0, top: 39.0, right: self.w_dip - 52.0, bottom: 57.0 }, sub);

        let cr = self.close_rect();
        if self.hover_btn == 1 {
            c.fill(cr, 6.0, if dark { c_rgba(255, 255, 255, 0.10) } else { c_rgba(0, 0, 0, 0.07) });
        }
        c.text("\u{E8BB}", &f_glyph, cr, if self.hover_btn == 1 { text } else { sub });

        // Live Search / Filter bar
        let sr = self.search_rect();
        c.fill(sr, 7.0, if dark { c_rgba(255, 255, 255, 0.06) } else { c_rgba(255, 255, 255, 0.94) });
        c.stroke(sr, 7.0, if !self.filter.is_empty() { acc_edge } else { border }, 1.0);
        c.text("\u{E721}", &f_glyph, Rect { left: sr.left + 6.0, top: sr.top, right: sr.left + 32.0, bottom: sr.bottom }, sub);
        if self.filter.is_empty() {
            c.text("Type to search apps...", &f_sub, Rect { left: sr.left + 34.0, top: sr.top, right: sr.right - 12.0, bottom: sr.bottom }, dis);
        } else {
            let shown = format!("{}|", self.filter);
            c.text(&shown, &f_sub, Rect { left: sr.left + 34.0, top: sr.top, right: sr.right - 32.0, bottom: sr.bottom }, text);
            let xr = self.clear_search_rect();
            if self.hover_btn == 6 {
                c.fill(xr, 5.0, card_hot);
            }
            c.text("\u{E711}", &f_glyph, xr, sub);
        }

        // Subtle divider under header
        c.line(0.0, HEADER_H - 0.5, self.w_dip, HEADER_H - 0.5, border, 1.0);

        // Scrollable App List (or Empty-State Hero Card when no app is available/matched)
        let lr = self.list_rect();
        c.set_clip(Some(lr));
        if self.is_empty_state() {
            let f_above = Font::new("Segoe UI Variable Display", 15.5, 600, false, self.scale);
            let f_card_h = Font::new("Segoe UI Variable Display", 15.0, 600, true, self.scale);
            let f_card_p = Font::new("Segoe UI Variable Text", 12.0, 400, true, self.scale);
            let f_glyph_xl = Font::new("Segoe Fluent Icons", 24.0, 400, true, self.scale);

            let top0 = lr.top - self.scroll;
            // Refined headline & caption directly above the card
            let above_title = if !self.filter.trim().is_empty() {
                format!("No matching app for \"{}\"", self.filter.trim())
            } else if !self.ext_label.is_empty() {
                format!("No compatible app found for {} files", self.ext_label)
            } else {
                "No compatible app found on this PC".to_string()
            };
            let above_sub = if !self.filter.trim().is_empty() {
                "Try clearing your search or find a compatible app in the Microsoft Store."
            } else {
                "Find a trusted app in the Microsoft Store or select one manually below."
            };
            c.text(&above_title, &f_above, Rect { left: 22.0, top: top0 + 18.0, right: self.w_dip - 22.0, bottom: top0 + 42.0 }, text);
            c.text(above_sub, &f_sub, Rect { left: 22.0, top: top0 + 44.0, right: self.w_dip - 22.0, bottom: top0 + 62.0 }, sub);

            // Elevated empty-state card
            let card = Rect { left: 20.0, top: top0 + 72.0, right: self.w_dip - 20.0, bottom: top0 + 252.0 };
            c.fill(card, 12.0, card_bg);
            c.stroke(card, 12.0, acc_edge, 1.1);
            // Subtle accent top highlight bar inside card
            c.fill(Rect { left: card.left + 16.0, top: card.top, right: card.right - 16.0, bottom: card.top + 2.5 }, 1.2, acc_pill);

            let cx = (card.left + card.right) * 0.5;
            let badge = Rect { left: cx - 26.0, top: card.top + 20.0, right: cx + 26.0, bottom: card.top + 72.0 };
            c.fill(badge, 14.0, acc_soft);
            c.stroke(badge, 14.0, acc_edge, 1.0);
            c.text("\u{E719}", &f_glyph_xl, badge, acc_pill);

            let card_title = if !self.ext_label.is_empty() {
                format!("Get an app to open {} files", self.ext_label)
            } else {
                "Get an app from the Microsoft Store".to_string()
            };
            c.text(&card_title, &f_card_h, Rect { left: card.left + 20.0, top: card.top + 84.0, right: card.right - 20.0, bottom: card.top + 108.0 }, text);
            let line1 = format!("Windows doesn't have a matching app ready for \"{}\".", self.file_name);
            let line2 = "Choose Browse Microsoft Store below, or close this dialog.";
            c.text(&line1, &f_card_p, Rect { left: card.left + 20.0, top: card.top + 112.0, right: card.right - 20.0, bottom: card.top + 134.0 }, sub);
            c.text(line2, &f_card_p, Rect { left: card.left + 20.0, top: card.top + 134.0, right: card.right - 20.0, bottom: card.top + 156.0 }, sub);
        }

        let mut ry = lr.top + self.list_start_offset() - self.scroll;
        for (i, row) in self.rows.iter().enumerate() {
            let rh = Self::row_height(row);
            if ry + rh >= lr.top && ry <= lr.bottom {
                let rr = Rect { left: 16.0, top: ry + 3.0, right: self.w_dip - 18.0, bottom: ry + rh - 3.0 };
                let is_hov = self.hover_row == Some(i);
                match (row.app_idx, row.action) {
                    (Some(ai), _) => {
                        let is_sel = self.selected == Some(ai);
                        if is_sel {
                            c.fill(rr, 8.0, acc_soft);
                            c.stroke(rr, 8.0, acc_edge, 1.2);
                            let my = (rr.top + rr.bottom) * 0.5;
                            c.fill(Rect { left: rr.left + 2.0, top: my - 11.0, right: rr.left + 5.5, bottom: my + 11.0 }, 2.0, acc_pill);
                        } else if is_hov {
                            c.fill(rr, 8.0, card_hot);
                            c.stroke(rr, 8.0, border, 1.0);
                        } else {
                            c.fill(rr, 8.0, card_bg);
                        }
                        let iplate = Rect { left: rr.left + 12.0, top: rr.top + 8.0, right: rr.left + 50.0, bottom: rr.top + 46.0 };
                        c.fill(iplate, 8.0, if dark { c_rgba(255, 255, 255, 0.05) } else { c_rgba(15, 23, 42, 0.04) });
                        if let Some(Some(ic)) = self.icons.get(ai) {
                            c.icon(*ic, iplate.left + 5.0, iplate.top + 5.0, 28.0);
                        }
                        let text_r = rr.right - if is_sel { 38.0 } else { 14.0 };
                        c.text(&row.label, &f_item, Rect { left: iplate.right + 12.0, top: rr.top + 7.0, right: text_r, bottom: rr.top + 28.0 }, text);
                        c.text(&row.sub, &f_sub, Rect { left: iplate.right + 12.0, top: rr.top + 28.0, right: text_r, bottom: rr.bottom - 5.0 }, sub);
                        if is_sel {
                            let chk = Rect { left: rr.right - 30.0, top: (rr.top + rr.bottom) * 0.5 - 10.0, right: rr.right - 10.0, bottom: (rr.top + rr.bottom) * 0.5 + 10.0 };
                            c.fill(chk, 10.0, acc);
                            c.text("\u{E73E}", &f_glyph, chk, c_rgba(255, 255, 255, 1.0));
                        }
                    }
                    (None, 2) | (None, 5) | (None, 6) => {
                        c.fill(rr, 8.0, if is_hov { card_hot } else { card_bg });
                        c.stroke(rr, 8.0, if is_hov { acc_edge } else { border }, 1.0);
                        let iplate = Rect { left: rr.left + 12.0, top: rr.top + 8.0, right: rr.left + 50.0, bottom: rr.top + 46.0 };
                        c.fill(iplate, 8.0, acc_soft);
                        let glyph = match row.action {
                            2 => "\u{E8E5}",
                            6 => "\u{E711}",
                            _ => "\u{E719}",
                        };
                        c.text(glyph, &f_glyph_lg, iplate, acc_pill);
                        c.text(&row.label, &f_item, Rect { left: iplate.right + 12.0, top: rr.top + 7.0, right: rr.right - 28.0, bottom: rr.top + 28.0 }, text);
                        c.text(&row.sub, &f_sub, Rect { left: iplate.right + 12.0, top: rr.top + 28.0, right: rr.right - 28.0, bottom: rr.bottom - 5.0 }, sub);
                        c.text("\u{E76C}", &f_glyph, Rect { left: rr.right - 26.0, top: rr.top, right: rr.right - 8.0, bottom: rr.bottom }, sub);
                    }
                    _ => {
                        c.text(&row.label, &f_sec, Rect { left: 20.0, top: ry + 10.0, right: self.w_dip - 20.0, bottom: ry + rh - 2.0 }, sub);
                    }
                }
            }
            ry += rh;
        }

        // Interactive Fluent Scrollbar
        if let Some(thumb) = self.scrollbar_thumb_rect() {
            let sc = if self.drag_sb.is_some() {
                acc_pill
            } else if self.hover_sb {
                if dark { c_rgba(255, 255, 255, 0.58) } else { c_rgba(0, 0, 0, 0.48) }
            } else {
                if dark { c_rgba(255, 255, 255, 0.30) } else { c_rgba(0, 0, 0, 0.24) }
            };
            c.fill(thumb, 3.0, sc);
        }
        c.set_clip(None);

        // Elevated Footer Bar:
        // - When an app is selected: Always (primary left) / Just once (secondary right)
        // - When no app is available: Close (secondary left) / Browse Microsoft Store (primary right)
        let foot = Rect { left: 0.0, top: self.h_dip - FOOTER_H, right: self.w_dip, bottom: self.h_dip };
        c.fill(foot, 0.0, foot_bg);
        c.line(0.0, foot.top, self.w_dip, foot.top, border, 1.0);

        let sel_txt = match self.selected.and_then(|i| self.apps.get(i)) {
            Some(a) => format!("Selected: {}", a.ui_name),
            None => "No app selected · close or browse the Microsoft Store".into(),
        };
        c.text(&sel_txt, &f_sub, Rect { left: 20.0, top: foot.top + 7.0, right: self.w_dip - 20.0, bottom: foot.top + 25.0 }, sub);

        let (left_r, right_r) = self.footer_rects();
        let has_sel = self.selected.is_some();
        let (left_lbl, right_lbl) = footer_labels(has_sel);

        if has_sel {
            // Primary left: Always
            let a_bg = if self.hover_btn == 3 { acc_hov } else { acc };
            c.fill(left_r, 6.0, a_bg);
            c.text(left_lbl, &f_btn, left_r, c_rgba(255, 255, 255, 1.0));

            // Secondary right: Just once
            let o_bg = if self.hover_btn == 4 { card_hot } else { card_bg };
            c.fill(right_r, 6.0, o_bg);
            c.stroke(right_r, 6.0, if self.hover_btn == 4 { acc_edge } else { border }, 1.0);
            c.text(right_lbl, &f_btn, right_r, text);
        } else {
            // Secondary left: Close
            let c_bg = if self.hover_btn == 1 { card_hot } else { card_bg };
            c.fill(left_r, 6.0, c_bg);
            c.stroke(left_r, 6.0, if self.hover_btn == 1 { acc_edge } else { border }, 1.0);
            c.text(left_lbl, &f_btn, left_r, text);

            // Primary right: Browse Microsoft Store
            let s_bg = if self.hover_btn == 5 { acc_hov } else { acc };
            c.fill(right_r, 6.0, s_bg);
            c.text(right_lbl, &f_btn, right_r, c_rgba(255, 255, 255, 1.0));
        }

        c.blit(hdc);
    }
}

fn dlg_trigger_action(action: i32) {
    enum Choice {
        None,
        Browse(HWND, PathBuf),
        Store(String),
        Run { owner: HWND, idx: usize, always: bool },
    }
    let choice = ACTIVE_DLG.with(|cell| {
        let b = cell.borrow();
        let Some(st) = b.as_ref() else { return Choice::None };
        match action {
            2 => Choice::Browse(st.hwnd, st.file_path.clone()),
            5 => Choice::Store(st.ext_label.trim_start_matches('.').to_string()),
            3 | 4 => match st.selected {
                Some(idx) => Choice::Run { owner: st.owner, idx, always: action == 3 },
                None => Choice::None,
            },
            _ => Choice::None,
        }
    });
    match choice {
        Choice::None => {}
        Choice::Store(ext) => {
            let uri = to_wide_z(&format!("ms-windows-store://assoc/?FileExt={ext}"));
            let verb = to_wide_z("open");
            unsafe {
                let _ = ShellExecuteW(None, pcw(&verb), pcw(&uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.done = true;
                }
            });
        }
        Choice::Browse(dlg_hwnd, path) => {
            if browse_exe_and_open(dlg_hwnd, &path) {
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.done = true;
                    }
                });
            }
        }
        Choice::Run { owner, idx, always } => {
            ACTIVE_DLG.with(|c| {
                let mut b = c.borrow_mut();
                if let Some(st) = b.as_mut() {
                    if let Some(app) = st.apps.get(idx) {
                        if always {
                            let _ = make_default_and_invoke(owner, app, st.data_obj.as_ref(), &st.file_path);
                        } else {
                            let _ = invoke_handler(owner, app, st.data_obj.as_ref(), &st.file_path);
                        }
                    }
                    st.done = true;
                }
            });
        }
    }
}

unsafe extern "system" fn dlg_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow().as_ref() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let (x, y) = (px / st.scale, py / st.scale);
                    if let Some((sy, sscroll)) = st.drag_sb {
                        let tr = st.scrollbar_track_rect();
                        let max_s = st.max_scroll();
                        if let Some(th) = st.scrollbar_thumb_rect() {
                            let travel = ((tr.bottom - tr.top) - (th.bottom - th.top)).max(1.0);
                            st.scroll = (sscroll + ((y - sy) / travel) * max_s).clamp(0.0, max_s);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        return;
                    }
                    if !st.tracking {
                        st.tracking = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    let nr = st.hit_test_row(x, y);
                    let nb = st.hit_test_btn(x, y);
                    let tr = st.scrollbar_track_rect();
                    let nsb = st.max_scroll() > 0.0 && x >= tr.left && x <= tr.right && y >= tr.top && y <= tr.bottom;
                    if nr != st.hover_row || nb != st.hover_btn || nsb != st.hover_sb {
                        st.hover_row = nr;
                        st.hover_btn = nb;
                        st.hover_sb = nsb;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.tracking = false;
                    if st.hover_row.is_some() || st.hover_btn != 0 || st.hover_sb {
                        st.hover_row = None;
                        st.hover_btn = 0;
                        st.hover_sb = false;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.scroll = (st.scroll - delta * 62.0).clamp(0.0, st.max_scroll());
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let mut action = 0i32;
            let mut drag = false;
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let (x, y) = (px / st.scale, py / st.scale);
                    let btn = st.hit_test_btn(x, y);
                    if btn == 1 {
                        st.done = true;
                        return;
                    } else if btn == 6 {
                        st.filter.clear();
                        st.scroll = 0.0;
                        st.rebuild_rows();
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    } else if btn == 3 || btn == 4 || btn == 5 {
                        action = btn;
                        return;
                    }
                    // Interactive scrollbar click / drag
                    let tr = st.scrollbar_track_rect();
                    if st.max_scroll() > 0.0 && x >= tr.left && x <= tr.right && y >= tr.top && y <= tr.bottom {
                        if let Some(th) = st.scrollbar_thumb_rect() {
                            if y < th.top || y > th.bottom {
                                let frac = ((y - tr.top) / (tr.bottom - tr.top).max(1.0)).clamp(0.0, 1.0);
                                st.scroll = frac * st.max_scroll();
                            }
                            st.drag_sb = Some((y, st.scroll));
                            let _ = SetCapture(h);
                            let _ = InvalidateRect(Some(h), None, false);
                            return;
                        }
                    }
                    if let Some(ri) = st.hit_test_row(x, y) {
                        let link = st.rows.get(ri).map_or(0, |r| r.action);
                        if link == 6 {
                            st.filter.clear();
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        } else if link != 0 {
                            action = link;
                        } else if let Some(ai) = st.rows.get(ri).and_then(|r| r.app_idx) {
                            st.selected = Some(ai);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    } else if y < 64.0 {
                        drag = true;
                    }
                }
            });
            if drag {
                let _ = ReleaseCapture();
                let _ = SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
            } else if action >= 2 {
                dlg_trigger_action(action);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if st.drag_sb.take().is_some() {
                        let _ = ReleaseCapture();
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let clicked_app = ACTIVE_DLG.with(|c| {
                let mut b = c.borrow_mut();
                let st = b.as_mut()?;
                let ri = st.hit_test_row(px / st.scale, py / st.scale)?;
                let ai = st.rows.get(ri)?.app_idx?;
                st.selected = Some(ai);
                Some(())
            });
            if clicked_app.is_some() {
                dlg_trigger_action(4); // Just once
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            let ch = wp.0 as u32;
            if ch >= 0x20 && ch != 0x7F {
                if let Some(chr) = char::from_u32(ch) {
                    ACTIVE_DLG.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            if st.filter.chars().count() < 48 {
                                st.filter.push(chr);
                                st.scroll = 0.0;
                                st.rebuild_rows();
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                    });
                }
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if vk == VK_ESCAPE.0 {
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if !st.filter.is_empty() {
                            st.filter.clear();
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        } else {
                            st.done = true;
                        }
                    }
                });
                return LRESULT(0);
            } else if vk == VK_BACK.0 {
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if !st.filter.is_empty() {
                            if ctrl {
                                st.filter.clear();
                            } else {
                                st.filter.pop();
                            }
                            st.scroll = 0.0;
                            st.rebuild_rows();
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if vk == VK_RETURN.0 {
                dlg_trigger_action(if ctrl { 3 } else { 4 });
                return LRESULT(0);
            } else if matches!(vk, x if x == VK_UP.0 || x == VK_DOWN.0 || x == VK_PRIOR.0 || x == VK_NEXT.0 || x == VK_HOME.0 || x == VK_END.0) {
                let delta = if vk == VK_UP.0 {
                    -1
                } else if vk == VK_DOWN.0 {
                    1
                } else if vk == VK_PRIOR.0 {
                    -6
                } else if vk == VK_NEXT.0 {
                    6
                } else if vk == VK_HOME.0 {
                    -1000
                } else {
                    1000
                };
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.move_sel(delta);
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            ACTIVE_DLG.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.done = true;
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// Show our centered, DPI-aware Win11 Mica "Open with" dialog with live search, draggable scrolling,
/// and "Always" / "Just once" buttons (or empty-state card with "Close" / "Browse Microsoft Store").
pub fn show_dialog(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>) {
    show_dialog_opts(owner, file_path, data_obj, false);
}

/// Same as `show_dialog`, with `force_empty = true` to preview/display the no-matching-app state.
pub fn show_dialog_opts(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>, force_empty: bool) {
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(DLG_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(dlg_wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let mon = unsafe {
        if !owner.0.is_null() && IsWindow(Some(owner)).as_bool() {
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        }
    };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work = if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        }
    };

    let dpi = unsafe {
        let d = if !owner.0.is_null() { GetDpiForWindow(owner) } else { windows::Win32::UI::HiDpi::GetDpiForSystem() };
        if d > 0 { d } else { 96 }
    };
    let scale = dpi as f32 / 96.0;
    let w_dip = 480.0f32;
    let h_dip = 640.0f32;
    let ww = (work.right - work.left).max(320);
    let wh = (work.bottom - work.top).max(320);
    let pw = ((w_dip * scale).round() as i32).min(ww - 32);
    let ph = ((h_dip * scale).round() as i32).min(wh - 32);
    let w_dip = pw as f32 / scale;
    let h_dip = ph as f32 / scale;

    let (mut x, mut y) = (work.left + (ww - pw) / 2, work.top + (wh - ph) / 2);
    if !owner.0.is_null() && unsafe { IsWindowVisible(owner) }.as_bool() && !unsafe { IsIconic(owner) }.as_bool() {
        let mut orc = RECT::default();
        if unsafe { GetWindowRect(owner, &mut orc) }.is_ok() {
            x = orc.left + ((orc.right - orc.left) - pw) / 2;
            y = orc.top + ((orc.bottom - orc.top) - ph) / 2;
        }
    }
    x = x.clamp(work.left + 8, (work.right - pw - 8).max(work.left + 8));
    y = y.clamp(work.top + 8, (work.bottom - ph - 8).max(work.top + 8));

    let title_w = to_wide_z("Open with");
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            pw,
            ph,
            if owner.0.is_null() { None } else { Some(owner) },
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        return;
    };

    let dark = want_dark();
    apply_frame(hwnd, dark, true);
    let pref = DWMWCP_ROUND;
    let border_col = COLORREF(if dark { 0x0046_4852 } else { 0x00D0_D4DC });
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_col as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let apps = if force_empty { Vec::new() } else { enumerate_handlers(file_path) };
    let icon_px = (32.0 * scale).round() as i32;
    let icons: Vec<Option<HICON>> = apps.iter().map(|a| load_app_hicon(a, icon_px)).collect();
    let file_icon = load_file_hicon(file_path);
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("File")
        .to_string();
    let ext_label = file_path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let default_idx = default_app_name(&ext_label).and_then(|n| apps.iter().position(|a| a.ui_name.eq_ignore_ascii_case(&n)));

    let mut state = Box::new(DlgState {
        hwnd,
        owner,
        file_path: file_path.to_path_buf(),
        file_name,
        ext_label,
        file_icon,
        apps,
        default_idx,
        icons,
        data_obj,
        filter: String::new(),
        rows: Vec::new(),
        selected: None,
        hover_row: None,
        hover_btn: 0,
        hover_sb: false,
        drag_sb: None,
        scroll: 0.0,
        dark,
        accent: accent_color(),
        scale,
        w_dip,
        h_dip,
        done: false,
        tracking: false,
    });
    state.rebuild_rows();
    ACTIVE_DLG.with(|c| *c.borrow_mut() = Some(state));

    let disabled_owner = !owner.0.is_null() && unsafe { IsWindow(Some(owner)) }.as_bool();
    if disabled_owner {
        let _ = unsafe { EnableWindow(owner, false) };
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }

    let mut msg = MSG::default();
    loop {
        let done = ACTIVE_DLG.with(|c| c.borrow().as_ref().map_or(true, |s| s.done));
        if done || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            break;
        }
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            if r.0 == 0 {
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            }
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }

    if disabled_owner {
        let _ = unsafe { EnableWindow(owner, true) };
        let _ = unsafe { SetForegroundWindow(owner) };
    }
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    ACTIVE_DLG.with(|c| *c.borrow_mut() = None);
}

/// Friendly name of the current default app for `ext` (".mp3"), if one is set.
fn default_app_name(ext: &str) -> Option<String> {
    if ext.is_empty() {
        return None;
    }
    let e = to_wide_z(ext);
    let mut n: u32 = 260;
    let mut buf = vec![0u16; 260];
    let hr = unsafe {
        windows::Win32::UI::Shell::AssocQueryStringW(
            windows::Win32::UI::Shell::ASSOCF_NONE,
            windows::Win32::UI::Shell::ASSOCSTR_FRIENDLYAPPNAME,
            pcw(&e),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut n,
        )
    };
    if hr.is_err() {
        return None;
    }
    let s = from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    (!s.trim().is_empty()).then_some(s)
}
