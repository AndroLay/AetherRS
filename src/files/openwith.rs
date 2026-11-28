//! Accurate Windows "Open with" handler enumeration (SHAssocEnumHandlers), menu icon loading
//! (Win32 icons + WIC UWP PNG logos), and a centered Win11 Mica "Open with" dialog with
//! "Always" and "Just once" actions.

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
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    ExtractIconExW, FileOpenDialog, IAssocHandler, IFileOpenDialog, SHAssocEnumHandlers,
    SHGetFileInfoW, SHLoadIndirectString, ShellExecuteW, ASSOC_FILTER_NONE, SHFILEINFOW,
    SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
use crate::app_frame::{apply_frame, want_dark};
use crate::wide::{from_wide, pcw, to_wide_z};

/// Menu command ID range reserved for our enriched "Open with" submenu (no overlap with shell CM).
pub const OW_CMD_FIRST: u32 = 0x6000;
pub const OW_CMD_CHOOSE: u32 = 0x7F00;

/// One registered application that can open a file type.
pub struct AssocApp {
    pub ui_name: String,
    pub raw_name: String,
    pub icon_path: String,
    pub icon_idx: i32,
    pub recommended: bool,
    pub handler: IAssocHandler,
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

/// Enumerate all applications Windows knows can open `file_path`, split cleanly into
/// Recommended apps first (in Windows order) followed by Other apps (alphabetical), deduplicated.
pub fn enumerate_handlers(file_path: &Path) -> Vec<AssocApp> {
    let ext = match file_path.extension().and_then(|e| e.to_str()) {
        Some(e) if !e.is_empty() => format!(".{e}"),
        // Extensionless files: fall back to .txt so text editors and general apps are offered.
        _ => ".txt".to_string(),
    };
    let ext_w = to_wide_z(&ext);
    let Ok(en) = (unsafe { SHAssocEnumHandlers(pcw(&ext_w), ASSOC_FILTER_NONE) }) else {
        return Vec::new();
    };

    let mut rec: Vec<AssocApp> = Vec::new();
    let mut other: Vec<AssocApp> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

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
        let key = ui_name.to_ascii_lowercase();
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
        let recommended = unsafe { h.IsRecommended() } == S_OK;
        let app = AssocApp { ui_name, raw_name, icon_path, icon_idx, recommended, handler: h };
        if let Some(pos) = seen.iter().position(|k| *k == key) {
            // If we already saw a non-recommended copy and now find a recommended one, promote it.
            if app.recommended {
                if let Some(oi) = other.iter().position(|a| a.ui_name.eq_ignore_ascii_case(&app.ui_name)) {
                    other.remove(oi);
                    rec.push(app);
                }
            }
            let _ = pos;
            continue;
        }
        seen.push(key);
        if app.recommended {
            rec.push(app);
        } else {
            other.push(app);
        }
    }

    other.sort_by(|a, b| a.ui_name.to_ascii_lowercase().cmp(&b.ui_name.to_ascii_lowercase()));
    rec.extend(other);
    rec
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
    // Scan directory for any file starting with `stem.` and ending with `.ext`.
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
        // Fix legacy icons that leave alpha = 0 on non-black pixels.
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

/// Extract an HICON for an `AssocApp` at `size` px (supports both Win32 EXE/DLL icons and UWP PNG logos).
pub fn load_app_hicon(app: &AssocApp, size: i32) -> Option<HICON> {
    // 1. Check if icon_path points to a PNG/JPG UWP package logo.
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
    // 2. Try ExtractIconExW on icon_path + icon_idx.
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
        // Fallback: try the other slot or SHGetFileInfoW on the executable path.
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
    // 3. Fallback: try raw_name if different from icon_path.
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
    // 4. Generic app icon fallback.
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
    // Escape '&' so app names like "A & B" do not turn into underline accelerators.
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

/// Build an accurate "Open with" submenu containing all recommended apps, other installed apps
/// (inline when recommended count is small, plus a "More apps" submenu when there are many),
/// and "Choose another app..." which opens our centered Win11 Mica picker dialog.
pub fn build_submenu(file_path: &Path, icon_px: i32) -> Option<OpenWithMenu> {
    let handlers = enumerate_handlers(file_path);
    let menu = unsafe { CreatePopupMenu() }.ok()?;
    let mut bitmaps: Vec<HBITMAP> = Vec::new();
    let mut more_menu: Option<HMENU> = None;

    let rec_count = handlers.iter().filter(|a| a.recommended).count();
    let other_count = handlers.len().saturating_sub(rec_count);

    // 1. Recommended apps directly in the submenu (matching Windows' top list).
    for (i, app) in handlers.iter().enumerate().take(rec_count.min(14)) {
        append_app_item(menu, OW_CMD_FIRST + i as u32, app, icon_px, &mut bitmaps);
    }

    // 2. Other apps: if there are few recommended apps (e.g. .toml, .rs, .md), show up to 6
    // directly so the user sees useful apps right away, and place any overflow into "More apps".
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
    let owned_do;
    let pdo = match data_obj {
        Some(d) => Some(d),
        None => {
            owned_do = data_object_for_path(file_path);
            owned_do.as_ref()
        }
    };
    if let Some(d) = pdo {
        if unsafe { app.handler.Invoke(d) }.is_ok() {
            return true;
        }
    }
    let raw = app.raw_name.trim().trim_matches('"');
    if !raw.is_empty() && Path::new(raw).is_file() && launch_exe_with_file(owner, raw, file_path) {
        return true;
    }
    // Fallback for AetherRS shell mode if a pure UWP app needs the UWP host.
    crate::shell_ipc::ask_shell_open(&file_path.to_string_lossy())
}

/// Set `app` as default handler (when Windows permits `MakeDefault`) and invoke it on `file_path`.
pub fn make_default_and_invoke(
    owner: HWND,
    app: &AssocApp,
    data_obj: Option<&IDataObject>,
    file_path: &Path,
) -> bool {
    let desc = to_wide_z(&app.ui_name);
    let _ = unsafe { app.handler.MakeDefault(pcw(&desc)) };
    invoke_handler(owner, app, data_obj, file_path)
}

/// Browse for any `.exe` on the PC and open `file_path` with it.
fn browse_exe_and_open(owner: HWND, file_path: &Path) -> bool {
    let Ok(dlg) = (unsafe {
        CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None::<&windows::core::IUnknown>, CLSCTX_INPROC_SERVER)
    }) else {
        return false;
    };
    let title = to_wide_z("Open with...");
    let f_name = to_wide_z("Programs (*.exe)");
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
// Centered Win11 Mica "Open with" dialog ("Always" / "Just once")
// ============================================================================

const DLG_CLASS: &str = "AetherRSOpenWithDlg";
/// Command bar height (DIP).
const FOOTER_H: f32 = 64.0;

struct RowEntry {
    /// None = section header; Some(idx) = index into `apps`.
    app_idx: Option<usize>,
    label: String,
    /// Link rows after the apps: 5 = Browse apps in the Microsoft Store, 2 = Choose an app on your PC.
    action: i32,
}

struct DlgState {
    hwnd: HWND,
    owner: HWND,
    file_path: PathBuf,
    ext_label: String,
    apps: Vec<AssocApp>,
    /// The current default app for the file type, listed first under "Default app".
    default_idx: Option<usize>,
    icons: Vec<Option<HICON>>,
    data_obj: Option<IDataObject>,
    rows: Vec<RowEntry>,
    selected: Option<usize>, // index into `apps`
    hover_row: Option<usize>,
    hover_btn: i32, // 0=none, 3=always, 4=once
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
            if a.recommended {
                rec.push(i);
            } else {
                oth.push(i);
            }
        }
        self.rows.clear();
        let header = |label: &str| RowEntry { app_idx: None, label: label.into(), action: 0 };
        let app_row = |i: usize, apps: &[AssocApp]| RowEntry { app_idx: Some(i), label: apps[i].ui_name.clone(), action: 0 };
        if let Some(d) = self.default_idx {
            self.rows.push(header("Default app"));
            self.rows.push(app_row(d, &self.apps));
        }
        if !rec.is_empty() {
            self.rows.push(header("Suggested apps"));
            for i in rec {
                self.rows.push(app_row(i, &self.apps));
            }
        }
        if !oth.is_empty() {
            self.rows.push(header("More options"));
            for i in oth {
                self.rows.push(app_row(i, &self.apps));
            }
        }
        self.rows.push(RowEntry { app_idx: None, label: "Browse apps in the Microsoft Store".into(), action: 5 });
        self.rows.push(RowEntry { app_idx: None, label: "Choose an app on your PC".into(), action: 2 });
        // Keep selection valid; otherwise pick the default app, or the first one listed.
        let sel_ok = self.selected.is_some_and(|s| self.rows.iter().any(|r| r.app_idx == Some(s)));
        if !sel_ok {
            self.selected = self.rows.iter().find_map(|r| r.app_idx);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Scrolling list between the title and the command bar (full width; rows are inset 12 DIP).
    fn list_rect(&self) -> Rect {
        Rect { left: 0.0, top: 61.0, right: self.w_dip, bottom: self.h_dip - FOOTER_H }
    }

    fn footer_rects(&self) -> (Rect, Rect) {
        let (pad, gap) = (24.0, 8.0);
        let btn_w = (self.w_dip - pad * 2.0 - gap) / 2.0;
        let top = self.h_dip - FOOTER_H + 16.0;
        let bot = top + 32.0;
        let always = Rect { left: pad, top, right: pad + btn_w, bottom: bot };
        let once = Rect { left: pad + btn_w + gap, top, right: self.w_dip - pad, bottom: bot };
        (always, once)
    }

    /// Section headers are 46 DIP; app rows 52 DIP plus a 4 DIP gap; the Choose link 44 DIP.
    fn row_height(r: &RowEntry) -> f32 {
        match (r.app_idx, r.action) {
            (Some(_), _) | (None, 5) => 56.0,
            (None, 2) => 48.0,
            _ => 46.0,
        }
    }

    fn content_height(&self) -> f32 {
        self.rows.iter().map(Self::row_height).sum()
    }

    fn max_scroll(&self) -> f32 {
        let lr = self.list_rect();
        (self.content_height() - (lr.bottom - lr.top)).max(0.0)
    }

    fn ensure_selected_visible(&mut self) {
        let Some(sel) = self.selected else { return };
        let lr = self.list_rect();
        let vh = lr.bottom - lr.top;
        let mut y = 0.0;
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
        if x < lr.left || x > lr.right || y < lr.top || y > lr.bottom {
            return None;
        }
        let mut ry = lr.top - self.scroll;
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
        let (always, once) = self.footer_rects();
        if in_r(always) {
            3
        } else if in_r(once) {
            4
        } else {
            0
        }
    }

    /// Layout and colors follow the Windows 11 app picker (a WinUI ContentDialog): title, grouped list of
    /// 52 DIP app rows with 32 DIP icons, and a command bar with two equal standard buttons.
    fn paint(&self, hdc: HDC) {
        let pw = (self.w_dip * self.scale).round() as i32;
        let ph = (self.h_dip * self.scale).round() as i32;
        let Some(c) = Canvas::new(pw, ph, self.scale) else { return };
        let dark = self.dark;
        let (body_bg, foot_bg) = if dark { (c_rgba(43, 43, 43, 1.0), c_rgba(32, 32, 32, 1.0)) } else { (c_rgba(251, 251, 251, 1.0), c_rgba(243, 243, 243, 1.0)) };
        c.clear(body_bg);
        let text = if dark { c_rgba(255, 255, 255, 1.0) } else { c_rgba(26, 26, 26, 1.0) };
        let sub = if dark { c_rgba(206, 206, 206, 1.0) } else { c_rgba(97, 97, 97, 1.0) };
        let dis = if dark { c_rgba(255, 255, 255, 0.36) } else { c_rgba(0, 0, 0, 0.36) };
        let (fill_hot, fill_sel, fill_sel_hot) = if dark {
            (c_rgba(255, 255, 255, 0.061), c_rgba(255, 255, 255, 0.061), c_rgba(255, 255, 255, 0.084))
        } else {
            (c_rgba(0, 0, 0, 0.037), c_rgba(0, 0, 0, 0.037), c_rgba(0, 0, 0, 0.024))
        };
        // Accent for indicators (Light 2 in dark mode) and hyperlinks (Light 3 / Dark 2).
        let mix = |k: f32| {
            let a = self.accent;
            if dark {
                Color { r: a.r + (1.0 - a.r) * k, g: a.g + (1.0 - a.g) * k, b: a.b + (1.0 - a.b) * k, a: 1.0 }
            } else {
                Color { r: a.r * (1.0 - k * 0.6), g: a.g * (1.0 - k * 0.6), b: a.b * (1.0 - k * 0.6), a: 1.0 }
            }
        };
        let (pill, link) = (mix(0.45), mix(0.62));

        let f_title = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 14.0, 400, false, self.scale);
        let f_item = Font::new("Segoe UI Variable Text", 14.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 14.0, 400, true, self.scale);
        let f_store = Font::new("Segoe Fluent Icons", 24.0, 400, true, self.scale);

        let heading = if self.ext_label.is_empty() {
            "Select an app to open this file".to_string()
        } else {
            format!("Select an app to open this {} file", self.ext_label)
        };
        c.text(&heading, &f_title, Rect { left: 24.0, top: 22.0, right: self.w_dip - 24.0, bottom: 56.0 }, text);

        let lr = self.list_rect();
        let max_s = self.max_scroll();
        c.set_clip(Some(lr));
        let mut ry = lr.top - self.scroll;
        for (i, row) in self.rows.iter().enumerate() {
            let rh = Self::row_height(row);
            if ry + rh >= lr.top && ry <= lr.bottom {
                let rr = Rect { left: 12.0, top: ry + 2.0, right: self.w_dip - 12.0, bottom: ry + 54.0 };
                let is_hov = self.hover_row == Some(i);
                match (row.app_idx, row.action) {
                    (Some(ai), _) => {
                        let is_sel = self.selected == Some(ai);
                        if is_sel {
                            c.fill(rr, 4.0, if is_hov { fill_sel_hot } else { fill_sel });
                            let my = (rr.top + rr.bottom) / 2.0;
                            c.fill(Rect { left: rr.left, top: my - 8.0, right: rr.left + 3.0, bottom: my + 8.0 }, 1.5, pill);
                        } else if is_hov {
                            c.fill(rr, 4.0, fill_hot);
                        }
                        if let Some(Some(ic)) = self.icons.get(ai) {
                            c.icon(*ic, 24.0, rr.top + 10.0, 32.0);
                        }
                        c.text(&row.label, &f_item, Rect { left: 70.0, top: rr.top, right: rr.right - 12.0, bottom: rr.bottom }, text);
                    }
                    (None, 5) => {
                        if is_hov {
                            c.fill(rr, 4.0, fill_hot);
                        }
                        c.text("\u{E719}", &f_store, Rect { left: 24.0, top: rr.top + 10.0, right: 56.0, bottom: rr.top + 42.0 }, pill);
                        c.text(&row.label, &f_item, Rect { left: 70.0, top: rr.top, right: rr.right - 12.0, bottom: rr.bottom }, text);
                    }
                    (None, 2) => {
                        let tw = c.text_w(&row.label, &f_item);
                        let lr2 = Rect { left: 24.0, top: ry + 8.0, right: 24.0 + tw, bottom: ry + 40.0 };
                        c.text(&row.label, &f_item, lr2, link);
                        if is_hov {
                            c.line(lr2.left, lr2.bottom - 7.0, lr2.right, lr2.bottom - 7.0, link, 1.0);
                        }
                    }
                    _ => {
                        c.text(&row.label, &f_sec, Rect { left: 24.0, top: ry + 14.0, right: self.w_dip - 24.0, bottom: ry + 36.0 }, sub);
                    }
                }
            }
            ry += rh;
        }
        // Overlay scroll indicator (collapsed WinUI ScrollBar).
        if max_s > 0.0 {
            let vh = lr.bottom - lr.top - 8.0;
            let total = self.content_height().max(vh);
            let th = (vh * (vh / total)).clamp(28.0, vh);
            let ty = lr.top + 4.0 + (self.scroll / max_s) * (vh - th);
            let sc = if dark { c_rgba(255, 255, 255, 0.54) } else { c_rgba(0, 0, 0, 0.45) };
            c.fill(Rect { left: self.w_dip - 6.0, top: ty, right: self.w_dip - 4.0, bottom: ty + th }, 1.0, sc);
        }
        c.set_clip(None);

        // Command bar: darker band, top divider, "Always" and "Just once" as equal standard buttons.
        let foot = Rect { left: 0.0, top: self.h_dip - FOOTER_H, right: self.w_dip, bottom: self.h_dip };
        c.fill(foot, 0.0, foot_bg);
        c.line(0.0, foot.top, self.w_dip, foot.top, if dark { c_rgba(255, 255, 255, 0.08) } else { c_rgba(0, 0, 0, 0.06) }, 1.0);
        let (always_r, once_r) = self.footer_rects();
        let has_sel = self.selected.is_some();
        for (r, label, id) in [(always_r, "Always", 3), (once_r, "Just once", 4)] {
            let hot = has_sel && self.hover_btn == id;
            let (bg, edge, edge_b) = if dark {
                (
                    c_rgba(255, 255, 255, if !has_sel { 0.042 } else if hot { 0.084 } else { 0.061 }),
                    c_rgba(255, 255, 255, 0.093),
                    c_rgba(255, 255, 255, 0.07),
                )
            } else {
                (
                    c_rgba(255, 255, 255, if hot { 0.5 } else { 0.7 }),
                    c_rgba(0, 0, 0, 0.058),
                    c_rgba(0, 0, 0, 0.162),
                )
            };
            c.fill(r, 4.0, bg);
            c.stroke(r, 4.0, edge, 1.0);
            if has_sel {
                c.line(r.left + 4.0, r.bottom - 0.5, r.right - 4.0, r.bottom - 0.5, edge_b, 1.0);
            }
            c.text(label, &f_btn, r, if has_sel { text } else { dis });
        }

        c.blit(hdc);
    }
}

fn dlg_trigger_action(action: i32) {
    // action: 2=browse, 3=always, 4=just once, 5=Microsoft Store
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
            // Microsoft Store page listing apps that can open this file type.
            let uri = to_wide_z(&format!("ms-windows-store://assoc/?FileExt={ext}"));
            let verb = to_wide_z("open");
            // SAFETY: NUL-terminated strings that live for the call.
            unsafe {
                let _ = windows::Win32::UI::Shell::ShellExecuteW(None, pcw(&verb), pcw(&uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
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
                    let (x, y) = (px / st.scale, py / st.scale);
                    let nr = st.hit_test_row(x, y);
                    let nb = st.hit_test_btn(x, y);
                    if nr != st.hover_row || nb != st.hover_btn {
                        st.hover_row = nr;
                        st.hover_btn = nb;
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
                    if st.hover_row.is_some() || st.hover_btn != 0 {
                        st.hover_row = None;
                        st.hover_btn = 0;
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
                    st.scroll = (st.scroll - delta * 56.0).clamp(0.0, st.max_scroll());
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
                    } else if btn >= 2 {
                        action = btn;
                    } else if let Some(ri) = st.hit_test_row(x, y) {
                        let link = st.rows.get(ri).map_or(0, |r| r.action);
                        if link != 0 {
                            action = link;
                        } else if let Some(ai) = st.rows.get(ri).and_then(|r| r.app_idx) {
                            st.selected = Some(ai);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    } else if y < 58.0 {
                        drag = true;
                    }
                }
            });
            if drag {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                let _ = SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
            } else if action >= 2 {
                dlg_trigger_action(action);
            }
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
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                ACTIVE_DLG.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.done = true;
                    }
                });
                return LRESULT(0);
            } else if vk == VK_RETURN.0 {
                dlg_trigger_action(4);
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

/// Show our centered, DPI-aware Win11 Mica "Open with" dialog with "Always" and "Just once"
/// buttons. Always centered over `owner` (or the active monitor) inside the monitor work area.
pub fn show_dialog(owner: HWND, file_path: &Path, data_obj: Option<IDataObject>) {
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

    // Determine target monitor & DPI (centered over owner, or cursor monitor when standalone).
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
    let w_dip = 448.0f32;
    let h_dip = 624.0f32;
    let ww = (work.right - work.left).max(320);
    let wh = (work.bottom - work.top).max(320);
    let pw = ((w_dip * scale).round() as i32).min(ww - 32);
    let ph = ((h_dip * scale).round() as i32).min(wh - 32);
    let w_dip = pw as f32 / scale;
    let h_dip = ph as f32 / scale;

    // Center over owner window rect when available; always clamp cleanly inside monitor work area.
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
    let border_col = COLORREF(if dark { 0x0045_4545 } else { 0x00CC_CCCC });
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border_col as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }

    let apps = enumerate_handlers(file_path);
    let icon_px = (32.0 * scale).round() as i32;
    let icons: Vec<Option<HICON>> = apps.iter().map(|a| load_app_hicon(a, icon_px)).collect();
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
        ext_label,
        apps,
        default_idx,
        icons,
        data_obj,
        rows: Vec::new(),
        selected: None,
        hover_row: None,
        hover_btn: 0,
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

    // Modal message loop.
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
    // SAFETY: `e` is NUL-terminated; `buf` holds `n` UTF-16 units.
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
