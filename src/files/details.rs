//! Flexible native right-side Preview & Details pane for AetherRS File Explorer.
//!
//! Two modes, switched at the top and persisted in the registry:
//! - `Details`: live preview (Windows `IPreviewHandler` for PDF, DOCX, XLSX, PPTX, RTF, HTML, SVG, etc.,
//!   scrollable text/code, or a WIC image) plus full file metadata.
//! - `Icon`: a crisp transparent icon plus essential info only (no previewer loaded, minimal RAM).
//!
//! Features a draggable left-edge resize splitter (`↔`) and works 100% standalone.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetDIBits, GetObjectW, GetStockObject,
    InvalidateRect, LineTo, MoveToEx, RoundRect, ScreenToClient, SelectObject, SetBkMode, SetStretchBltMode,
    SetTextColor, StretchBlt, AC_SRC_ALPHA, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, HALFTONE, HBITMAP, HDC, HFONT, HGDIOBJ, NULL_PEN, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{
    CLSIDFromString, CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{
    AssocQueryStringW, IPreviewHandler, IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHCreateStreamOnFileEx, SHGetFileInfoW, ShellExecuteW, ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION,
    SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos, KillTimer, LoadCursorW, MoveWindow,
    RegisterClassExW, SetCursor, SetTimer, ShowWindow, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, IDC_SIZEWE, SW_HIDE,
    SW_SHOW, SW_SHOWNORMAL, WINDOW_EX_STYLE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
    WS_VISIBLE,
};

use crate::files::chrome;
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide, to_wide_z};

const CLASS_NAME: &str = "AetherRSFilesDetails";
const HOST_CLASS: &str = "AetherRSFilesPrevHost";
pub(crate) const DETAILS_W_DEFAULT_DIP: i32 = 286;
pub(crate) const DETAILS_W_MIN_DIP: i32 = 196;
pub(crate) const DETAILS_W_MAX_DIP: i32 = 560;
pub(crate) const DETAILS_MIN_WIN_DIP: i32 = 740;
const SPLITTER_HIT_DIP: i32 = 6;
const TIMER_PREVIEW: usize = 77;
const PREVIEW_DEBOUNCE_MS: u32 = 420;
const MAX_AUTO_DOC_BYTES: u64 = 20 * 1024 * 1024;
const MAX_AUTO_IMG_BYTES: u64 = 30 * 1024 * 1024;

const IMG_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif", "webp", "ico", "tif", "tiff", "heic", "heif", "jfif"];
const TEXT_EXTS: &[&str] = &[
    "txt", "md", "rs", "toml", "json", "ini", "cfg", "yaml", "yml", "xml", "html", "htm", "css", "js", "ts", "jsx",
    "tsx", "py", "c", "cpp", "h", "hpp", "cs", "go", "java", "sh", "ps1", "bat", "cmd", "nu", "log", "csv", "sql",
];
const DOC_EXTS: &[&str] = &[
    "pdf", "docx", "doc", "xlsx", "xls", "pptx", "ppt", "rtf", "odt", "ods", "odp", "svg", "eml", "msg", "xps",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaneMode {
    /// Smart live preview (COM IPreviewHandler / scrollable code / WIC image) + rich file metadata.
    Details = 0,
    /// Ultra-lightweight crisp icon + essential metadata (no heavy previewer loaded).
    Icon = 1,
}

impl PaneMode {
    fn from_u32(v: u32) -> Self {
        match v {
            1 | 2 => Self::Icon,
            _ => Self::Details,
        }
    }
}

struct DetailInfo {
    path: String,
    name: String,
    kind: String,
    is_dir: bool,
    size_str: String,
    modified: String,
    created: String,
    dims: Option<(u32, u32)>,
    text_lines: Vec<String>,
    /// True when the file is large/heavy and preview is deferred until the user clicks "Load preview".
    deferred_heavy: bool,
    thumb: HBITMAP,
    thumb_w: i32,
    thumb_h: i32,
    thumb_alpha: bool,
}

impl Drop for DetailInfo {
    fn drop(&mut self) {
        if !self.thumb.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.thumb.0)) };
            self.thumb = HBITMAP::default();
        }
    }
}

struct DetState {
    frame: HWND,
    host: HWND,
    com_preview: Option<IPreviewHandler>,
    com_preview_path: String,
    pending_preview_path: Option<String>,
    mode: PaneMode,
    info: Option<DetailInfo>,
    sel_count: i32,
    folder_items: i32,
    dark: bool,
    accent: COLORREF,
    hover_btn: i32, // 0 none, 10..=11 mode pills, 20 load heavy preview, 30 close pane
    hover_split: bool,
    drag_split: bool,
    text_scroll: usize,
    tracking: bool,
    mode_rects: [RECT; 2],
    close_rect: RECT,
    load_btn_rect: RECT,
}

static STATES: SyncCell<RefCell<BTreeMap<isize, DetState>>> = SyncCell::new(RefCell::new(BTreeMap::new()));

pub(crate) fn load_details_width() -> i32 {
    crate::reg::get_dword(r"Software\AetherRS\Files", "DetailsW")
        .map(|v| (v as i32).clamp(DETAILS_W_MIN_DIP, DETAILS_W_MAX_DIP))
        .unwrap_or(DETAILS_W_DEFAULT_DIP)
}

fn save_details_width(dip: i32) {
    let _ = crate::reg::set_dword(r"Software\AetherRS\Files", "DetailsW", dip.max(DETAILS_W_MIN_DIP) as u32);
}

fn load_pane_mode() -> PaneMode {
    PaneMode::from_u32(crate::reg::get_dword(r"Software\AetherRS\Files", "DetailsMode").unwrap_or(0))
}

fn save_pane_mode(mode: PaneMode) {
    let _ = crate::reg::set_dword(r"Software\AetherRS\Files", "DetailsMode", mode as u32);
}

fn dpi_of(h: HWND) -> i32 {
    let d = unsafe { GetDpiForWindow(h) } as i32;
    if d == 0 { 96 } else { d }
}

fn px(dip: i32, dpi: i32) -> i32 {
    (dip as i64 * dpi as i64 + 48) as i32 / 96
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c >> 16) & 0xFF) | (c & 0xFF00) | ((c & 0xFF) << 16))
}

fn fmt_size(bytes: u64) -> String {
    const GB: f64 = 1073741824.0;
    const MB: f64 = 1048576.0;
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} bytes")
    }
}

fn fmt_time(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return "-".into() };
    let Ok(d) = t.duration_since(UNIX_EPOCH) else { return "-".into() };
    let secs = d.as_secs() as i64;
    let ft_val = (secs + 11644473600) as u64 * 10_000_000;
    let ft = windows::Win32::Foundation::FILETIME {
        dwLowDateTime: (ft_val & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ft_val >> 32) as u32,
    };
    let mut lft = windows::Win32::Foundation::FILETIME::default();
    let mut st = windows::Win32::Foundation::SYSTEMTIME::default();
    unsafe {
        if windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime(&ft, &mut lft).is_ok()
            && windows::Win32::System::Time::FileTimeToSystemTime(&lft, &mut st).is_ok()
        {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute
            );
        }
    }
    "-".into()
}

fn shell_type_name(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "File folder".into();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let w = to_wide_z(if ext.is_empty() { "file" } else { &ext });
    let mut sfi = SHFILEINFOW::default();
    let r = unsafe {
        SHGetFileInfoW(
            pcw(&w),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if r != 0 {
        let n = sfi.szTypeName.iter().position(|&c| c == 0).unwrap_or(0);
        if n > 0 {
            return String::from_utf16_lossy(&sfi.szTypeName[..n]);
        }
    }
    if !ext.is_empty() {
        format!("{} File", ext.trim_start_matches('.').to_ascii_uppercase())
    } else {
        "File".into()
    }
}

fn load_wic_preview(path: &Path, max_px: i32) -> Option<(HBITMAP, i32, i32, u32, u32)> {
    unsafe {
        let fac: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wz = to_wide_z(&path.to_string_lossy());
        let dec = fac
            .CreateDecoderFromFilename(
                pcw(&wz),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut ow, mut oh) = (0u32, 0u32);
        frame.GetSize(&mut ow, &mut oh).ok()?;
        if ow == 0 || oh == 0 {
            return None;
        }
        let scale = (max_px as f64 / ow.max(oh) as f64).min(1.0);
        let tw = ((ow as f64 * scale).round() as u32).max(1);
        let th = ((oh as f64 * scale).round() as u32).max(1);

        let scaler = fac.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let conv = fac.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tw as i32,
                biHeight: -(th as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }
        let stride = tw * 4;
        let slice = std::slice::from_raw_parts_mut(bits as *mut u8, (stride * th) as usize);
        if conv.CopyPixels(std::ptr::null(), stride, slice).is_err() {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }
        Some((hbmp, tw as i32, th as i32, ow, oh))
    }
}

/// Convert any shell HBITMAP into a clean top-down 32-bit premultiplied BGRA DIBSection
/// so transparent icons/PNGs NEVER render with a black background box under AlphaBlend!
fn normalize_shell_bitmap(src: HBITMAP, w: i32, h: i32) -> Option<(HBITMAP, i32, i32, bool)> {
    if src.0.is_null() || w <= 0 || h <= 0 {
        return None;
    }
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let n = (w as usize).saturating_mul(h as usize);
    let mut raw = vec![0u32; n];
    unsafe {
        let sdc = CreateCompatibleDC(None);
        if sdc.0.is_null() {
            return Some((src, w, h, false));
        }
        let got = GetDIBits(sdc, src, 0, h as u32, Some(raw.as_mut_ptr() as *mut c_void), &mut { bi }, DIB_RGB_COLORS);
        let _ = DeleteDC(sdc);
        if got == 0 {
            return Some((src, w, h, false));
        }
        let has_alpha = raw.iter().any(|&p| (p >> 24) != 0);
        if has_alpha {
            // Check whether pixels are straight (un-premultiplied) alpha and premultiply if needed.
            let needs_premul = raw.iter().any(|&p| {
                let a = (p >> 24) & 0xFF;
                let r = (p >> 16) & 0xFF;
                let g = (p >> 8) & 0xFF;
                let b = p & 0xFF;
                r > a || g > a || b > a
            });
            if needs_premul {
                for p in &mut raw {
                    let a = (*p >> 24) & 0xFF;
                    let r = (((*p >> 16) & 0xFF) * a + 127) / 255;
                    let g = (((*p >> 8) & 0xFF) * a + 127) / 255;
                    let b = ((*p & 0xFF) * a + 127) / 255;
                    *p = (a << 24) | (r << 16) | (g << 8) | b;
                }
            }
        } else {
            // Opaque 32bpp thumbnail (e.g. JPEG/video frame with 0 alpha byte): force alpha=255.
            for p in &mut raw {
                *p |= 0xFF00_0000;
            }
        }
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return Some((src, w, h, false));
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(dib.0));
            return Some((src, w, h, false));
        }
        std::ptr::copy_nonoverlapping(raw.as_ptr(), bits as *mut u32, n);
        let _ = DeleteObject(HGDIOBJ(src.0));
        Some((dib, w, h, true))
    }
}

fn load_shell_thumb(path: &Path, size: i32, icon_only: bool) -> Option<(HBITMAP, i32, i32, bool)> {
    unsafe {
        let wz = to_wide_z(&path.to_string_lossy());
        let item: IShellItem = SHCreateItemFromParsingName(pcw(&wz), None).ok()?;
        let fac: IShellItemImageFactory = item.cast().ok()?;
        let sz = SIZE { cx: size, cy: size };
        let hbmp = if icon_only {
            fac.GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?
        } else {
            fac.GetImage(sz, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
                .or_else(|_| fac.GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK))
                .ok()?
        };
        let mut bm = BITMAP::default();
        let (bw, bh) = if GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut c_void),
        ) > 0
        {
            (bm.bmWidth, bm.bmHeight.abs())
        } else {
            (size, size)
        };
        normalize_shell_bitmap(hbmp, bw, bh)
    }
}

fn read_text_lines(path: &Path) -> Vec<String> {
    let Ok(mut f) = fs::File::open(path) else { return Vec::new() };
    use std::io::Read;
    let mut buf = vec![0u8; 32768];
    let Ok(n) = f.read(&mut buf) else { return Vec::new() };
    if n == 0 || buf[..n].contains(&0) {
        return Vec::new();
    }
    let s = String::from_utf8_lossy(&buf[..n]);
    s.lines().take(500).map(|l| l.replace('\t', "  ")).collect()
}

/// Host a native Windows `IPreviewHandler` (PDF, DOCX, XLSX, PPTX, RTF, HTML, SVG, etc.) inside `host`.
fn attach_com_preview(host: HWND, path_str: &str, host_rc: RECT) -> Option<IPreviewHandler> {
    let path = Path::new(path_str);
    let ext = path.extension()?.to_str()?;
    let ext_low = ext.to_ascii_lowercase();
    if !DOC_EXTS.contains(&ext_low.as_str()) {
        return None;
    }
    let dot_ext = to_wide_z(&format!(".{ext_low}"));
    // IID_IPreviewHandler = {8895b1c6-b41f-4c1c-a562-0d564250836f}
    let iid_prev = to_wide_z("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
    let mut clsid_buf = [0u16; 128];
    let mut len = clsid_buf.len() as u32;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_DEFAULTTOSTAR,
            ASSOCSTR_SHELLEXTENSION,
            pcw(&dot_ext),
            pcw(&iid_prev),
            Some(PWSTR(clsid_buf.as_mut_ptr())),
            &mut len,
        )
    };
    if hr.is_err() {
        return None;
    }
    let clsid = unsafe { CLSIDFromString(PCWSTR(clsid_buf.as_ptr())) }.ok()?;
    // ONLY CLSCTX_LOCAL_SERVER (isolated out-of-process prevhost.exe) so a buggy 3rd-party PDF/Office
    // preview handler can NEVER crash aetherfiles.exe!
    let handler: IPreviewHandler =
        unsafe { CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) }.ok()?;
    let path_w = to_wide_z(path_str);

    let inited = if let Ok(init_file) = handler.cast::<IInitializeWithFile>() {
        unsafe { init_file.Initialize(pcw(&path_w), STGM_READ.0) }.is_ok()
    } else {
        false
    };
    let inited = inited
        || if let Ok(init_stream) = handler.cast::<IInitializeWithStream>() {
            unsafe {
                SHCreateStreamOnFileEx(pcw(&path_w), STGM_READ.0, FILE_ATTRIBUTE_NORMAL.0, false, None)
                    .ok()
                    .is_some_and(|stm| init_stream.Initialize(&stm, STGM_READ.0).is_ok())
            }
        } else {
            false
        };
    if !inited {
        return None;
    }

    let local_rc = RECT {
        left: 0,
        top: 0,
        right: (host_rc.right - host_rc.left).max(40),
        bottom: (host_rc.bottom - host_rc.top).max(40),
    };
    unsafe {
        let _ = MoveWindow(
            host,
            host_rc.left,
            host_rc.top,
            local_rc.right,
            local_rc.bottom,
            true,
        );
        let _ = ShowWindow(host, SW_SHOW);
        if handler.SetWindow(host, &local_rc).is_err() {
            let _ = ShowWindow(host, SW_HIDE);
            return None;
        }
        let _ = handler.SetRect(&local_rc);
        if handler.DoPreview().is_err() {
            let _ = handler.Unload();
            let _ = ShowWindow(host, SW_HIDE);
            return None;
        }
    }
    Some(handler)
}

fn unload_com_preview(st: &mut DetState) {
    if let Some(h) = st.com_preview.take() {
        let _ = unsafe { h.Unload() };
    }
    st.com_preview_path.clear();
    if !st.host.0.is_null() {
        let _ = unsafe { ShowWindow(st.host, SW_HIDE) };
    }
}

fn preview_host_rect(h: HWND) -> RECT {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let dpi = dpi_of(h);
    let pad = px(12, dpi);
    let top = px(52, dpi);
    let bot = (rc.bottom - px(74, dpi)).max(top + px(80, dpi));
    RECT {
        left: pad,
        top,
        right: (rc.right - pad).max(pad + px(80, dpi)),
        bottom: bot,
    }
}

fn build_detail(path_str: &str, max_thumb: i32, mode: PaneMode, allow_heavy: bool) -> Option<DetailInfo> {
    let path = PathBuf::from(path_str);
    let md = fs::metadata(&path).ok()?;
    let is_dir = md.is_dir();
    let file_len = if is_dir { 0 } else { md.len() };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path_str.to_string());
    let kind = shell_type_name(&path, is_dir);
    let size_str = if is_dir {
        let count = fs::read_dir(&path).map(|rd| rd.take(1000).count()).unwrap_or(0);
        if count >= 1000 { "1000+ items".into() } else { format!("{count} items") }
    } else {
        fmt_size(file_len)
    };
    let modified = fmt_time(md.modified().ok());
    let created = fmt_time(md.created().ok());

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let mut dims = None;
    let mut text_lines = Vec::new();
    let mut deferred_heavy = false;
    let mut thumb = HBITMAP::default();
    let mut thumb_w = 0;
    let mut thumb_h = 0;
    let mut thumb_alpha = false;

    if mode == PaneMode::Icon {
        if let Some((b, w, h, a)) = load_shell_thumb(&path, max_thumb.min(128), true) {
            thumb = b;
            thumb_w = w;
            thumb_h = h;
            thumb_alpha = a;
        }
    } else {
        if !is_dir && IMG_EXTS.contains(&ext.as_str()) {
            if !allow_heavy && file_len > MAX_AUTO_IMG_BYTES {
                deferred_heavy = true;
            } else if let Some((b, w, h, ow, oh)) = load_wic_preview(&path, max_thumb) {
                thumb = b;
                thumb_w = w;
                thumb_h = h;
                thumb_alpha = true;
                dims = Some((ow, oh));
            }
        } else if !is_dir && TEXT_EXTS.contains(&ext.as_str()) {
            text_lines = read_text_lines(&path);
        } else if !is_dir && DOC_EXTS.contains(&ext.as_str()) && !allow_heavy && file_len > MAX_AUTO_DOC_BYTES {
            deferred_heavy = true;
        }

        if thumb.0.is_null() && text_lines.is_empty() {
            if let Some((b, w, h, a)) = load_shell_thumb(&path, max_thumb.min(256), deferred_heavy) {
                thumb = b;
                thumb_w = w;
                thumb_h = h;
                thumb_alpha = a;
            }
        }
    }

    Some(DetailInfo {
        path: path_str.to_string(),
        name,
        kind,
        is_dir,
        size_str,
        modified,
        created,
        dims,
        text_lines,
        deferred_heavy,
        thumb,
        thumb_w,
        thumb_h,
        thumb_alpha,
    })
}

fn fill_round(dc: HDC, r: &RECT, radius: i32, color: u32) {
    let br = unsafe { CreateSolidBrush(rgb(color)) };
    let old_b = unsafe { SelectObject(dc, HGDIOBJ(br.0)) };
    let old_p = unsafe { SelectObject(dc, GetStockObject(NULL_PEN)) };
    let _ = unsafe { RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius) };
    unsafe {
        SelectObject(dc, old_p);
        SelectObject(dc, old_b);
    }
    let _ = unsafe { DeleteObject(HGDIOBJ(br.0)) };
}

fn draw_text(dc: HDC, r: &mut RECT, s: &str, color: u32, font: HFONT, fmt: DRAW_TEXT_FORMAT) {
    let mut w = to_wide(s);
    let old_f = unsafe { SelectObject(dc, HGDIOBJ(font.0)) };
    unsafe { SetTextColor(dc, rgb(color)) };
    let _ = unsafe { DrawTextW(dc, &mut w, r, fmt) };
    unsafe { SelectObject(dc, old_f) };
}

fn paint(h: HWND, dc: HDC) {
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    if cw <= 0 || ch <= 0 {
        return;
    }
    let dpi = dpi_of(h);

    let mut states = STATES.borrow_mut();
    let Some(st) = states.get_mut(&(h.0 as isize)) else { return };
    let dark = st.dark;
    let p = chrome::pal(dark);

    let mem = unsafe { CreateCompatibleDC(Some(dc)) };
    let bmp = unsafe { CreateCompatibleBitmap(dc, cw, ch) };
    if mem.0.is_null() || bmp.0.is_null() {
        if !bmp.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
        }
        if !mem.0.is_null() {
            let _ = unsafe { DeleteDC(mem) };
        }
        return;
    }
    let old_bmp = unsafe { SelectObject(mem, HGDIOBJ(bmp.0)) };
    unsafe { SetBkMode(mem, TRANSPARENT) };

    let bg_col = if dark { 0x1E1E1E } else { 0xF5F6F8 };
    let card_col = if dark { 0x26282F } else { 0xFFFFFF };
    let pill_bg = if dark { 0x282A32 } else { 0xE6E9EF };
    let br_bg = unsafe { CreateSolidBrush(rgb(bg_col)) };
    unsafe { FillRect(mem, &rc, br_bg) };
    let _ = unsafe { DeleteObject(HGDIOBJ(br_bg.0)) };

    let acc_u32 = {
        let c = st.accent.0;
        ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
    };

    // Left separator line / splitter highlight
    let sep_col = if st.drag_split || st.hover_split { acc_u32 } else { p.sep };
    let sep_w = if st.drag_split || st.hover_split { px(2, dpi).max(2) } else { 1 };
    let sep_pen = unsafe { CreatePen(PS_SOLID, sep_w, rgb(sep_col)) };
    let old_pen = unsafe { SelectObject(mem, HGDIOBJ(sep_pen.0)) };
    unsafe {
        let _ = MoveToEx(mem, 0, 0, None);
        let _ = LineTo(mem, 0, ch);
    }
    unsafe { SelectObject(mem, old_pen) };
    let _ = unsafe { DeleteObject(HGDIOBJ(sep_pen.0)) };

    let f_title = chrome::font(dpi, 10, "Segoe UI Variable Display");
    let f_lbl = chrome::font(dpi, 8, "Segoe UI Variable Text");
    let f_val = chrome::font(dpi, 9, "Segoe UI Variable Text");
    let f_code = chrome::font(dpi, 8, "Cascadia Mono");
    let f_btn = chrome::font(dpi, 8, "Segoe UI Variable Text");

    let pad = px(12, dpi);
    let mut y = px(10, dpi);
    st.load_btn_rect = RECT::default();

    // Top 2-mode segmented switcher [ Details | Icon ] + crisp Close [×] toggle button
    let close_sz = px(28, dpi);
    let close_r = RECT {
        left: cw - pad - close_sz,
        top: y + px(1, dpi),
        right: cw - pad,
        bottom: y + px(1, dpi) + close_sz,
    };
    st.close_rect = close_r;
    if st.hover_btn == 30 {
        fill_round(mem, &close_r, px(6, dpi), if dark { 0x353946 } else { 0xDCE1EA });
    }
    let mut cr_t = close_r;
    draw_text(
        mem,
        &mut cr_t,
        "\u{00D7}",
        if st.hover_btn == 30 { p.text } else { p.dim },
        f_title,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );

    let seg_r = RECT { left: pad, top: y, right: close_r.left - px(8, dpi), bottom: y + px(30, dpi) };
    fill_round(mem, &seg_r, px(8, dpi), pill_bg);
    let seg_w = ((seg_r.right - seg_r.left - px(6, dpi)) / 2).max(px(44, dpi));
    let labels = ["Details", "Icon"];
    let modes = [PaneMode::Details, PaneMode::Icon];
    for i in 0..2 {
        let r = RECT {
            left: seg_r.left + px(3, dpi) + (i as i32) * seg_w,
            top: seg_r.top + px(3, dpi),
            right: if i == 1 { seg_r.right - px(3, dpi) } else { seg_r.left + px(3, dpi) + ((i + 1) as i32) * seg_w },
            bottom: seg_r.bottom - px(3, dpi),
        };
        st.mode_rects[i] = r;
        let is_cur = st.mode == modes[i];
        let is_hot = st.hover_btn == 10 + i as i32;
        if is_cur {
            fill_round(mem, &r, px(6, dpi), acc_u32);
        } else if is_hot {
            fill_round(mem, &r, px(6, dpi), if dark { 0x343844 } else { 0xD8DCE4 });
        }
        let mut tr = r;
        draw_text(
            mem,
            &mut tr,
            labels[i],
            if is_cur { 0xFFFFFF } else { p.text },
            f_btn,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
    y = seg_r.bottom + px(12, dpi);

    if st.sel_count > 1 {
        let msg = format!("{} items selected", st.sel_count);
        let mut mr = RECT { left: pad, top: y + px(16, dpi), right: cw - pad, bottom: y + px(42, dpi) };
        draw_text(mem, &mut mr, &msg, p.text, f_title, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    } else if let Some(info) = &st.info {
        let has_com = st.com_preview.is_some() && st.mode == PaneMode::Details;
        if has_com {
            // COM IPreviewHandler renders directly inside `st.host`; draw clean footer metadata below it.
            let hr = preview_host_rect(h);
            y = hr.bottom + px(10, dpi);
            let mut nr = RECT { left: pad, top: y, right: cw - pad, bottom: y + px(22, dpi) };
            draw_text(mem, &mut nr, &info.name, p.text, f_title, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
            y += px(24, dpi);
            let sub = format!("{} \u{00B7} {} \u{00B7} {}", info.kind, info.size_str, info.modified);
            let mut sr = RECT { left: pad, top: y, right: cw - pad, bottom: y + px(18, dpi) };
            draw_text(mem, &mut sr, &sub, p.dim, f_lbl, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        } else {
            // Details mode = generous live preview + full metadata; Icon mode = clean crisp icon + metadata
            let card_h = match st.mode {
                PaneMode::Details => (ch - y - px(210, dpi)).clamp(px(150, dpi), px(340, dpi)),
                PaneMode::Icon => px(112, dpi),
            };
            let card = RECT { left: pad, top: y, right: cw - pad, bottom: y + card_h };
            // Subtle border + elevated card surface (for Icon mode blend smoothly with pane so transparent icons float cleanly)
            let card_surface = if st.mode == PaneMode::Icon {
                if dark { 0x24262E } else { 0xECEEF3 }
            } else {
                card_col
            };
            fill_round(mem, &card, px(10, dpi), card_surface);

            if st.mode == PaneMode::Details && !info.text_lines.is_empty() {
                let line_h = px(15, dpi).max(12);
                let visible = ((card_h - px(16, dpi)) / line_h).max(1) as usize;
                let max_scroll = info.text_lines.len().saturating_sub(visible);
                let start = st.text_scroll.min(max_scroll);
                let snippet = info.text_lines[start..(start + visible).min(info.text_lines.len())].join("\n");
                let mut tr = RECT {
                    left: card.left + px(10, dpi),
                    top: card.top + px(8, dpi),
                    right: card.right - px(10, dpi),
                    bottom: card.bottom - px(8, dpi),
                };
                draw_text(mem, &mut tr, &snippet, p.text, f_code, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);
            } else if !info.thumb.0.is_null() && info.thumb_w > 0 && info.thumb_h > 0 {
                let inner_w = (card.right - card.left - px(16, dpi)).max(16);
                let inner_h = (card.bottom - card.top - px(16, dpi)).max(16);
                let scale = (inner_w as f64 / info.thumb_w as f64)
                    .min(inner_h as f64 / info.thumb_h as f64)
                    .min(1.0);
                let dw = ((info.thumb_w as f64 * scale).round() as i32).max(1);
                let dh = ((info.thumb_h as f64 * scale).round() as i32).max(1);
                let dx = card.left + (card.right - card.left - dw) / 2;
                let dy = card.top + (card.bottom - card.top - dh) / 2;
                let tdc = unsafe { CreateCompatibleDC(Some(mem)) };
                if !tdc.0.is_null() {
                    let old_t = unsafe { SelectObject(tdc, HGDIOBJ(info.thumb.0)) };
                    if info.thumb_alpha {
                        let bf = BLENDFUNCTION {
                            BlendOp: 0,
                            BlendFlags: 0,
                            SourceConstantAlpha: 255,
                            AlphaFormat: AC_SRC_ALPHA as u8,
                        };
                        let _ = unsafe { AlphaBlend(mem, dx, dy, dw, dh, tdc, 0, 0, info.thumb_w, info.thumb_h, bf) };
                    } else {
                        unsafe { SetStretchBltMode(mem, HALFTONE) };
                        let _ = unsafe { StretchBlt(mem, dx, dy, dw, dh, Some(tdc), 0, 0, info.thumb_w, info.thumb_h, SRCCOPY) };
                    }
                    unsafe { SelectObject(tdc, old_t) };
                    let _ = unsafe { DeleteDC(tdc) };
                }
            }
            if info.deferred_heavy && st.mode == PaneMode::Details {
                let bh = px(28, dpi);
                let bw = px(150, dpi).min((card.right - card.left - px(24, dpi)).max(px(90, dpi)));
                let bx = card.left + (card.right - card.left - bw) / 2;
                let by = card.bottom - bh - px(10, dpi);
                let lbr = RECT { left: bx, top: by, right: bx + bw, bottom: by + bh };
                st.load_btn_rect = lbr;
                fill_round(mem, &lbr, px(7, dpi), if st.hover_btn == 20 { acc_u32 } else if dark { 0x323642 } else { 0xDCE1EA });
                let mut lr = lbr;
                let lbl = format!("Load preview ({})", info.size_str);
                draw_text(
                    mem,
                    &mut lr,
                    &lbl,
                    if st.hover_btn == 20 { 0xFFFFFF } else { p.text },
                    f_btn,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            y = card.bottom + px(12, dpi);

            let mut nr = RECT { left: pad, top: y, right: cw - pad, bottom: y + px(24, dpi) };
            draw_text(mem, &mut nr, &info.name, p.text, f_title, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
            y += px(28, dpi);

            let mut rows: Vec<(&str, String)> = vec![
                ("Type", info.kind.clone()),
                ("Size", info.size_str.clone()),
                ("Modified", info.modified.clone()),
            ];
            if let Some((ow, oh)) = info.dims {
                rows.push(("Dimensions", format!("{ow} \u{00D7} {oh} px")));
            }
            if st.mode == PaneMode::Details {
                rows.push(("Created", info.created.clone()));
                rows.push(("Location", info.path.clone()));
            }

            for (k, v) in rows {
                if y + px(32, dpi) > ch {
                    break;
                }
                let mut kr = RECT { left: pad, top: y, right: cw - pad, bottom: y + px(14, dpi) };
                draw_text(mem, &mut kr, k, p.dim, f_lbl, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                let mut vr = RECT { left: pad, top: y + px(14, dpi), right: cw - pad, bottom: y + px(31, dpi) };
                draw_text(mem, &mut vr, &v, p.text, f_val, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                y += px(34, dpi);
            }
        }
    } else {
        let msg = if st.folder_items > 0 {
            format!("{} items in folder\n\nSelect any file to preview or inspect details.", st.folder_items)
        } else {
            "Select any file to preview or inspect details.".into()
        };
        let mut mr = RECT { left: pad, top: y + px(12, dpi), right: cw - pad, bottom: ch - pad };
        draw_text(mem, &mut mr, &msg, p.dim, f_val, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);
    }

    let _ = unsafe { BitBlt(dc, 0, 0, cw, ch, Some(mem), 0, 0, SRCCOPY) };
    unsafe { SelectObject(mem, old_bmp) };
    let _ = unsafe { DeleteObject(HGDIOBJ(bmp.0)) };
    let _ = unsafe { DeleteDC(mem) };
    for f in [f_title, f_lbl, f_val, f_code, f_btn] {
        if !f.0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(f.0)) };
        }
    }
}

fn hit_any(st: &DetState, x: i32, y: i32) -> i32 {
    let cr = st.close_rect;
    if cr.right > cr.left && x >= cr.left && x <= cr.right && y >= cr.top && y <= cr.bottom {
        return 30;
    }
    for (i, r) in st.mode_rects.iter().enumerate() {
        if r.right > r.left && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
            return 10 + i as i32;
        }
    }
    let lb = st.load_btn_rect;
    if lb.right > lb.left && x >= lb.left && x <= lb.right && y >= lb.top && y <= lb.bottom {
        return 20;
    }
    0
}

unsafe extern "system" fn host_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, msg, wp, lp)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if !st.drag_split {
                    if let Some(ref prev) = st.com_preview {
                        let hr = preview_host_rect(h);
                        let w = (hr.right - hr.left).max(40);
                        let hh = (hr.bottom - hr.top).max(40);
                        let _ = MoveWindow(st.host, hr.left, hr.top, w, hh, true);
                        let lrc = RECT { left: 0, top: 0, right: w, bottom: hh };
                        let _ = prev.SetRect(&lrc);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == TIMER_PREVIEW {
                let _ = KillTimer(Some(h), TIMER_PREVIEW);
                let pending = {
                    let mut states = STATES.borrow_mut();
                    states.get_mut(&(h.0 as isize)).and_then(|st| {
                        let p = st.pending_preview_path.take()?;
                        if st.mode == PaneMode::Details && !st.drag_split {
                            Some((st.host, p))
                        } else {
                            None
                        }
                    })
                };
                if let Some((host, p)) = pending {
                    let hr = preview_host_rect(h);
                    let prev_res = std::panic::catch_unwind(|| attach_com_preview(host, &p, hr)).ok().flatten();
                    if let Some(prev) = prev_res {
                        if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                            if st.mode == PaneMode::Details && st.info.as_ref().is_some_and(|i| i.path == p) {
                                unload_com_preview(st);
                                st.com_preview = Some(prev);
                                st.com_preview_path = p;
                                let _ = InvalidateRect(Some(h), None, false);
                            } else {
                                let _ = prev.Unload();
                                let _ = ShowWindow(host, SW_HIDE);
                            }
                        }
                    }
                }
                return LRESULT(0);
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            paint(h, dc);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let on_split = STATES
                .borrow()
                .get(&(h.0 as isize))
                .is_some_and(|st| st.hover_split || st.drag_split);
            if on_split {
                if let Ok(cur) = LoadCursorW(None, IDC_SIZEWE) {
                    let _ = SetCursor(Some(cur));
                    return LRESULT(1);
                }
            }
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if let Some(ref info) = st.info {
                    if !info.text_lines.is_empty() {
                        let step = 3usize;
                        if delta > 0 {
                            st.text_scroll = st.text_scroll.saturating_sub(step);
                        } else {
                            st.text_scroll = (st.text_scroll + step).min(info.text_lines.len().saturating_sub(1));
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            let drag_frame = STATES
                .borrow()
                .get(&(h.0 as isize))
                .and_then(|st| st.drag_split.then_some(st.frame));
            if let Some(frame) = drag_frame {
                let mut pt = POINT::default();
                let mut frc = RECT::default();
                if GetCursorPos(&mut pt).is_ok()
                    && ScreenToClient(frame, &mut pt).as_bool()
                    && GetClientRect(frame, &mut frc).is_ok()
                {
                    let want_px = frc.right - pt.x;
                    let new_dip = ((want_px as i64 * 96) / dpi.max(96) as i64) as i32;
                    let clamped = new_dip.clamp(DETAILS_W_MIN_DIP, DETAILS_W_MAX_DIP);
                    let moved = crate::files::app::fm_with_win(frame, |w| {
                        let moved = w.details_w != clamped;
                        if moved {
                            w.details_w = clamped;
                            crate::files::app::fm_layout(w);
                        }
                        moved
                    });
                    if moved == Some(true) {
                        crate::files::app::fm_flush_paint(frame);
                    }
                }
                return LRESULT(0);
            }
            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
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
                let on_split = x <= px(SPLITTER_HIT_DIP, dpi);
                let hit = if on_split { 0 } else { hit_any(st, x, y) };
                if on_split != st.hover_split || hit != st.hover_btn {
                    st.hover_split = on_split;
                    st.hover_btn = hit;
                    changed = true;
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                st.tracking = false;
                if st.hover_btn != 0 || st.hover_split {
                    st.hover_btn = 0;
                    st.hover_split = false;
                    changed = true;
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mut done_frame = None;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if st.drag_split {
                    st.drag_split = false;
                    done_frame = Some(st.frame);
                    if let Some(ref prev) = st.com_preview {
                        let hr = preview_host_rect(h);
                        let w = (hr.right - hr.left).max(40);
                        let hh = (hr.bottom - hr.top).max(40);
                        let _ = MoveWindow(st.host, hr.left, hr.top, w, hh, true);
                        let _ = ShowWindow(st.host, SW_SHOW);
                        let lrc = RECT { left: 0, top: 0, right: w, bottom: hh };
                        let _ = prev.SetRect(&lrc);
                    }
                }
            }
            if let Some(frame) = done_frame {
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                crate::files::app::fm_with_win(frame, |w| save_details_width(w.details_w));
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            if x <= px(SPLITTER_HIT_DIP, dpi) {
                if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                    st.drag_split = true;
                    if st.com_preview.is_some() && !st.host.0.is_null() {
                        let _ = ShowWindow(st.host, SW_HIDE);
                    }
                }
                let _ = SetCapture(h);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }

            let mut mode_switched = None;
            let mut load_heavy_req = None;
            let mut close_frame = None;
            {
                let mut states = STATES.borrow_mut();
                if let Some(st) = states.get_mut(&(h.0 as isize)) {
                    let hit = hit_any(st, x, y);
                    if hit == 30 {
                        close_frame = Some(st.frame);
                    } else if hit == 20 {
                        if let Some(info) = &st.info {
                            load_heavy_req = Some((info.path.clone(), st.sel_count, st.folder_items));
                        }
                    } else if (10..=11).contains(&hit) {
                        let nm = if hit == 11 { PaneMode::Icon } else { PaneMode::Details };
                        if nm != st.mode {
                            st.mode = nm;
                            save_pane_mode(nm);
                            let cur_p = st.info.as_ref().map(|i| i.path.clone());
                            mode_switched = Some((cur_p, st.sel_count, st.folder_items));
                        }
                    }
                }
            }
            if let Some(frame) = close_frame {
                crate::files::app::fm_with_win(frame, |w| crate::files::extras::pane_set(w, false));
                return LRESULT(0);
            }
            if let Some((p, sel, items)) = load_heavy_req {
                update_inner(h, Some(&p), sel, items, true, true);
                return LRESULT(0);
            }
            if let Some((cur_p, sel, items)) = mode_switched {
                update(h, cur_p.as_deref(), sel, items, true);
                return LRESULT(0);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            if let Some(mut st) = STATES.borrow_mut().remove(&(h.0 as isize)) {
                unload_com_preview(&mut st);
            }
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

pub(crate) fn create(frame: HWND, dark: bool, accent: COLORREF) -> HWND {
    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls = to_wide_z(CLASS_NAME);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let hcls = to_wide_z(HOST_CLASS);
    let hwc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(host_wnd_proc),
        hInstance: inst.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&hcls),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&hwc) };

    let h = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            Some(frame),
            None,
            Some(inst.into()),
            None,
        )
    }
    .unwrap_or_default();
    if !h.0.is_null() {
        let host = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                pcw(&hcls),
                PCWSTR::null(),
                WS_CHILD | WS_CLIPCHILDREN,
                0,
                0,
                0,
                0,
                Some(h),
                None,
                Some(inst.into()),
                None,
            )
        }
        .unwrap_or_default();
        STATES.borrow_mut().insert(
            h.0 as isize,
            DetState {
                frame,
                host,
                com_preview: None,
                com_preview_path: String::new(),
                pending_preview_path: None,
                mode: load_pane_mode(),
                info: None,
                sel_count: 0,
                folder_items: 0,
                dark,
                accent,
                hover_btn: 0,
                hover_split: false,
                drag_split: false,
                text_scroll: 0,
                tracking: false,
                mode_rects: [RECT::default(); 2],
                close_rect: RECT::default(),
                load_btn_rect: RECT::default(),
            },
        );
    }
    h
}

pub(crate) fn set_theme(h: HWND, dark: bool, accent: COLORREF) {
    if h.0.is_null() {
        return;
    }
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        st.dark = dark;
        st.accent = accent;
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

pub(crate) fn update(h: HWND, path: Option<&str>, sel_count: i32, folder_items: i32, force: bool) {
    update_inner(h, path, sel_count, folder_items, force, false);
}

fn update_inner(h: HWND, path: Option<&str>, sel_count: i32, folder_items: i32, force: bool, allow_heavy: bool) {
    if h.0.is_null() {
        return;
    }
    let dpi = dpi_of(h);
    let max_thumb = px(320, dpi).clamp(180, 640);
    let mut changed = false;
    let mut arm_timer = false;
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        if st.sel_count != sel_count || st.folder_items != folder_items {
            st.sel_count = sel_count;
            st.folder_items = folder_items;
            changed = true;
        }
        let cur_path = st.info.as_ref().map(|i| i.path.as_str());
        if force || cur_path != path {
            st.text_scroll = 0;
            st.pending_preview_path = None;
            unload_com_preview(st);
            let mode = st.mode;
            let info = path.and_then(|p| {
                std::panic::catch_unwind(|| build_detail(p, max_thumb, mode, allow_heavy))
                    .ok()
                    .flatten()
            });
            let defer_heavy = info.as_ref().is_some_and(|i| i.deferred_heavy);
            st.info = info;
            if mode == PaneMode::Details && !defer_heavy {
                if let Some(p) = path {
                    let ext = Path::new(p)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .unwrap_or_default();
                    if DOC_EXTS.contains(&ext.as_str()) {
                        st.pending_preview_path = Some(p.to_string());
                        arm_timer = true;
                    }
                }
            }
            changed = true;
        }
    }
    unsafe {
        let _ = KillTimer(Some(h), TIMER_PREVIEW);
        if arm_timer {
            let _ = SetTimer(Some(h), TIMER_PREVIEW, if allow_heavy { 30 } else { PREVIEW_DEBOUNCE_MS }, None);
        }
    }
    if changed {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}
