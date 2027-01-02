//! Flexible native right-side Preview & Details pane for AetherRS File Explorer.
//!
//! Two modes, switched at the top and persisted in the registry:
//! - `Details`: live preview (Windows `IPreviewHandler` for PDF, DOCX, XLSX, PPTX, RTF, HTML, SVG, etc.,
//!   scrollable text/code, or a WIC image) plus full file metadata.
//! - `Icon`: a crisp transparent icon plus essential info only (no previewer loaded, minimal RAM).
//!
//! Features a draggable left-edge resize splitter (`↔`) and works 100% standalone.

use aether_core::uia::{self, Item, Role};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::files::patience::limited;
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, DrawTextW, EndPaint, GetDIBits, GetObjectW, InvalidateRect, ScreenToClient, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_PATH_ELLIPSIS,
    DT_RIGHT, DT_VCENTER,
    DT_WORDBREAK, HBITMAP, HDC, HFONT, HGDIOBJ, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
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
    AssocQueryStringW, IPreviewHandler, IPreviewHandlerVisuals, IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName,
    SHCreateStreamOnFileEx, SHGetFileInfoW, ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION,
    SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos, KillTimer, LoadCursorW, MoveWindow,
    RegisterClassExW, SetCursor, SetTimer, ShowWindow, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, IDC_SIZEWE, SW_HIDE,
    SW_SHOW, WINDOW_EX_STYLE, WM_ERASEBKGND, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_VISIBLE,
};

use crate::files::chrome::{self, area};
use crate::sync::SyncCell;
use crate::wide::{pcw, to_wide, to_wide_z};

const CLASS_NAME: &str = "AetherRSFilesDetails";
const HOST_CLASS: &str = "AetherRSFilesPrevHost";
pub(crate) const DETAILS_W_DEFAULT_DIP: i32 = 286;
pub(crate) const DETAILS_W_MIN_DIP: i32 = 196;
pub(crate) const DETAILS_W_MAX_DIP: i32 = 560;
const SPLITTER_HIT_DIP: i32 = 6;
const TIMER_PREVIEW: usize = 77;
const TIMER_REPAINT: usize = 78;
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

/// Owned GDI HBITMAP wrapper safe to share inside `Arc<DetailInfo>` across the LRU cache.
/// Never selected into a DC concurrently (`draw_bitmap` only reads pixels via `GetDIBits`).
struct OwnedBmp(isize);

unsafe impl Send for OwnedBmp {}
unsafe impl Sync for OwnedBmp {}

impl OwnedBmp {
    fn from_hbitmap(h: HBITMAP) -> Self {
        Self(h.0 as isize)
    }
    fn empty() -> Self {
        Self(0)
    }
    fn handle(&self) -> HBITMAP {
        HBITMAP(self.0 as *mut c_void)
    }
    fn is_valid(&self) -> bool {
        self.0 != 0
    }
}

impl Drop for OwnedBmp {
    fn drop(&mut self) {
        if self.0 != 0 {
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0 as *mut c_void)) };
            self.0 = 0;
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
    /// (used, total) bytes when the item is a drive.
    space: Option<(u64, u64)>,
    tags: Vec<(String, u32)>,
    /// Facts stored in the file itself: duration, artist, camera, ...
    facts: Vec<(&'static str, String)>,
    /// Content is only in the cloud: never read it just to show a preview, that would download it.
    cloud: bool,
    text_lines: Vec<String>,
    /// True when the file is large/heavy and preview is deferred until the user clicks "Load preview".
    deferred_heavy: bool,
    thumb: OwnedBmp,
    thumb_w: i32,
    thumb_h: i32,
    thumb_alpha: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct CacheKey {
    path_low: String,
    mode: u8,
    max_thumb: i32,
    file_len: u64,
    mtime_secs: u64,
    allow_heavy: bool,
    epoch: u32,
}

const DETAIL_CACHE_MAX: usize = 20;
static DETAIL_CACHE: Mutex<Vec<(CacheKey, Arc<DetailInfo>)>> = Mutex::new(Vec::new());

fn metadata_stamp(path: &Path) -> Option<(u64, u64)> {
    let md = fs::metadata(path).ok()?;
    let len = if md.is_dir() { 0 } else { md.len() };
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((len, mtime))
}

fn cache_key_for(path_str: &str, mode: PaneMode, max_thumb: i32, allow_heavy: bool) -> Option<CacheKey> {
    let (file_len, mtime_secs) = metadata_stamp(Path::new(path_str))?;
    Some(CacheKey {
        path_low: path_str.to_ascii_lowercase(),
        mode: mode as u8,
        max_thumb,
        file_len,
        mtime_secs,
        allow_heavy,
        epoch: crate::files::tags::epoch(),
    })
}

fn cache_lookup(key: &CacheKey) -> Option<Arc<DetailInfo>> {
    let mut cache = DETAIL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(k, _)| k.epoch == key.epoch); // a tag changed since then
    let pos = cache.iter().position(|(k, _)| k == key)?;
    let entry = cache.remove(pos);
    let hit = Arc::clone(&entry.1);
    cache.push(entry);
    Some(hit)
}

fn cache_insert(key: CacheKey, info: Arc<DetailInfo>) {
    let mut cache = DETAIL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(k, _)| k != &key);
    cache.push((key, info));
    while cache.len() > DETAIL_CACHE_MAX {
        cache.remove(0);
    }
}

struct PlaceIcon {
    bmp: HBITMAP,
    w: i32,
    h: i32,
    alpha: bool,
}

impl Drop for PlaceIcon {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(HGDIOBJ(self.bmp.0)) };
    }
}

/// Tell the pane which place is open; `parse` is its parsing name.
pub(crate) fn set_place(h: HWND, title: &str, parse: &str) {
    let known = STATES.borrow().get(&(h.0 as isize)).is_none_or(|st| st.place.0 == title && st.place.1 == parse);
    if known {
        return;
    }
    // Only virtual places need it; real folders go through `build_detail`. Loaded before the state is borrowed:
    // the shell may deliver window messages while it works.
    let icon = parse
        .starts_with("::")
        .then(|| load_shell_thumb(Path::new(parse), px(96, dpi_of(h)), true))
        .flatten()
        .map(|(bmp, w, h, alpha)| PlaceIcon { bmp, w, h, alpha });
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        st.place = (title.to_string(), parse.to_string());
        st.place_icon = icon;
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

struct DetState {
    frame: HWND,
    host: HWND,
    com_preview: Option<IPreviewHandler>,
    com_preview_path: String,
    pending_preview_path: Option<String>,
    mode: PaneMode,
    info: Option<Arc<DetailInfo>>,
    sel_count: i32,
    folder_items: i32,
    dark: bool,
    accent: COLORREF,
    hover_btn: i32, // 0 none, 10..=11 mode pills, 20 load heavy preview
    hover_split: bool,
    drag_split: bool,
    text_scroll: usize,
    text_scroll_x: usize,
    text_max_scroll_x: usize,
    facts_scroll: usize,
    facts_max_scroll: usize,
    tracking: bool,
    mode_rects: [RECT; 2],
    load_btn_rect: RECT,
    preview_rect: RECT,
    facts_rect: RECT,
    /// Name and icon of the open place when it has no folder on disk (This PC, Home, ...).
    place: (String, String),
    place_icon: Option<PlaceIcon>,
    note: String,
    /// Path asked for last, and the number of that request.
    wanted: Option<String>,
    gen: u32,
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
            // The user's own short date and time format, as in the file list.
            use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};
            let (mut a, mut b) = ([0u16; 64], [0u16; 64]);
            let n = GetDateFormatEx(None, DATE_SHORTDATE, Some(&st), None, Some(&mut a), None);
            let m = GetTimeFormatEx(None, TIME_NOSECONDS, Some(&st), None, Some(&mut b));
            if n > 1 && m > 1 {
                return format!(
                    "{} {}",
                    String::from_utf16_lossy(&a[..n as usize - 1]),
                    String::from_utf16_lossy(&b[..m as usize - 1])
                );
            }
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
    // SAFETY: WIC objects of this thread; the bitmap has `stride * th` bytes.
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

/// Decode a small embedded preview (JPEG/PNG/BMP/TIFF bytes extracted from PSD/EPS/CDR headers) via WIC
/// without ever reading or decoding the surrounding multi-GB file.
fn load_wic_preview_bytes(data: &[u8], max_px: i32) -> Option<(HBITMAP, i32, i32)> {
    if data.len() < 16 {
        return None;
    }
    // SAFETY: WIC objects of this thread; the bitmap has `stride * th` bytes.
    unsafe {
        let fac: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = fac.CreateStream().ok()?;
        stream.InitializeFromMemory(data).ok()?;
        let dec = fac.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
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
        Some((hbmp, tw as i32, th as i32))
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

/// How long the viewer of a document may take to show it, and to change its size or go away. The window waits for it.
const MOST_TO_SHOW: Duration = Duration::from_secs(5);
const MOST_TO_CHANGE: Duration = Duration::from_secs(2);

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
    // Only as another process (Windows' prevhost.exe): when the viewer crashes, this window stays. `limited` covers a
    // viewer that hangs.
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
        if let Ok(look) = handler.cast::<IPreviewHandlerVisuals>() {
            let p = chrome::pal(chrome::DARK.load(std::sync::atomic::Ordering::Relaxed));
            let _ = look.SetBackgroundColor(rgb(p.raised));
            let _ = look.SetTextColor(rgb(p.text));
        }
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

/// Take the document preview out of the state. The caller passes the result to `release` once the state is no
/// longer borrowed: a preview handler runs in another process, so every call to it delivers window messages
/// (paints, timers) that need the state again.
fn detach(st: &mut DetState) -> (Option<IPreviewHandler>, HWND) {
    st.com_preview_path.clear();
    (st.com_preview.take(), st.host)
}

fn release((handler, host): (Option<IPreviewHandler>, HWND)) {
    // SAFETY: host is our child window or null; Unload has no preconditions.
    unsafe {
        if let Some(h) = handler {
            limited(MOST_TO_CHANGE, || {
                let _ = h.Unload();
                drop(h);
            });
        }
        if !host.0.is_null() {
            let _ = ShowWindow(host, SW_HIDE);
        }
    }
}

/// Let go of a preview from code that runs while the File Explorer window itself is in use (`update`, layout).
/// Hiding is immediate; the call into the other process waits for its own turn in the message queue, or a slow
/// document viewer would hold up the whole window.
fn release_later(h: HWND, (handler, host): (Option<IPreviewHandler>, HWND)) {
    if !host.0.is_null() {
        let _ = unsafe { ShowWindow(host, SW_HIDE) };
    }
    if let Some(p) = handler {
        let _ = UNLOADING.post(h, MSG_RELEASE, 0, Unloading(p));
    }
}

/// A preview that waits for `MSG_RELEASE`.
struct Unloading(IPreviewHandler);
// SAFETY: `release_later` and the window procedure run on the window's thread; no other thread touches it.
unsafe impl Send for Unloading {}
static UNLOADING: aether_core::sync::Mailbox<Unloading> = aether_core::sync::Mailbox::new();

fn post(h: HWND, msg: u32, lp: isize) -> windows::core::Result<()> {
    unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(h), msg, WPARAM(0), LPARAM(lp)) }
}

/// Unload the preview that waits in `UNLOADING`.
const MSG_RELEASE: u32 = 0x8000 + 0x33;
/// Fit the preview to the pane; lParam 1 = also show it again.
const MSG_FIT: u32 = 0x8000 + 0x34;

/// Fit the document preview to the pane. Same rule as `release`: never called with the state borrowed.
fn fit_preview(h: HWND, show: bool) {
    let found = STATES.borrow().get(&(h.0 as isize)).and_then(|st| st.com_preview.clone().map(|p| (p, st.host)));
    let Some((prev, host)) = found else { return };
    let r = preview_host_rect(h);
    let (w, hh) = ((r.right - r.left).max(40), (r.bottom - r.top).max(40));
    // SAFETY: host is our child window; the handler is kept alive by the clone.
    unsafe {
        let _ = MoveWindow(host, r.left, r.top, w, hh, true);
        if show {
            let _ = ShowWindow(host, SW_SHOW);
        }
        let _ = limited(MOST_TO_CHANGE, || prev.SetRect(&RECT { left: 0, top: 0, right: w, bottom: hh }));
    }
}

fn preview_host_rect(h: HWND) -> RECT {
    let mut rc = RECT::default();
    // SAFETY: local RECT for our own child window.
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let dpi = dpi_of(h);
    let pad = px(12, dpi);
    let top = px(48, dpi);
    let bot = (rc.bottom - px(82, dpi)).max(top + px(80, dpi));
    RECT {
        left: pad,
        top,
        right: (rc.right - pad).max(pad + px(80, dpi)),
        bottom: bot,
    }
}

const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "3gp", "flv"];
const AUDIO_EXTS: &[&str] = &["mp3", "m4a", "flac", "wav", "wma", "aac", "ogg", "opus"];

/// Warn when a file or folder path approaches or exceeds legacy Windows `MAX_PATH` (260 chars).
pub fn long_path_warning(path: &Path) -> Option<String> {
    let chars = path.as_os_str().to_string_lossy().chars().count();
    if chars >= 260 {
        Some(format!("{chars} chars (exceeds 260 — legacy apps may fail)"))
    } else if chars >= 240 {
        Some(format!("{chars} chars (near 260-char legacy limit)"))
    } else {
        None
    }
}

/// What Windows knows about a photo, video, song or document, formatted the way File Explorer shows it.
fn file_facts(path: &Path, ext: &str) -> Vec<(&'static str, String)> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::UI::Shell::PropertiesSystem::{PSFormatForDisplayAlloc, PDFF_DEFAULT};
    let want: &[(&'static str, &str)] = if IMG_EXTS.contains(&ext) {
        &[("Date taken", "System.Photo.DateTaken"), ("Camera", "System.Photo.CameraModel"), ("Exposure", "System.Photo.ExposureTime"), ("ISO", "System.Photo.ISOSpeed")]
    } else if VIDEO_EXTS.contains(&ext) {
        &[("Length", "System.Media.Duration"), ("Width", "System.Video.FrameWidth"), ("Height", "System.Video.FrameHeight"), ("Frame rate", "System.Video.FrameRate")]
    } else if AUDIO_EXTS.contains(&ext) {
        &[("Title", "System.Title"), ("Artist", "System.Music.Artist"), ("Album", "System.Music.AlbumTitle"), ("Length", "System.Media.Duration"), ("Bit rate", "System.Audio.EncodingBitrate")]
    } else if DOC_EXTS.contains(&ext) {
        &[("Title", "System.Title"), ("Author", "System.Author"), ("Pages", "System.Document.PageCount")]
    } else {
        return Vec::new();
    };
    let Some(st) = crate::files::props::store(path, false) else { return Vec::new() };
    let mut out = Vec::new();
    for &(label, name) in want {
        let Some(k) = crate::files::props::key(name) else { continue };
        // SAFETY: the value is cleared and the string freed after use.
        unsafe {
            let Ok(mut v) = st.GetValue(&k) else { continue };
            if let Ok(t) = PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT) {
                let text = t.to_string().unwrap_or_default();
                CoTaskMemFree(Some(t.0 as *const c_void));
                // Windows puts invisible direction marks into dates.
                let text = text.replace(['\u{200E}', '\u{200F}'], "").trim().to_string();
                if !text.is_empty() {
                    out.push((label, text));
                }
            }
            let _ = PropVariantClear(&mut v);
        }
    }
    // One "Dimensions" row instead of a width and a height.
    if let (Some(w), Some(h)) = (out.iter().position(|f| f.0 == "Width"), out.iter().position(|f| f.0 == "Height")) {
        let hv = out[h].1.clone();
        out[w] = ("Dimensions", format!("{} \u{00D7} {}", out[w].1, hv));
        out.remove(h);
    }
    out
}

/// Posted when a file's details are ready: wParam = request number, lParam = Box<Option<Arc<DetailInfo>>>.
const MSG_DETAIL: u32 = 0x8000 + 0x32;

struct Request {
    h: isize,
    gen: u32,
    path: String,
    max_thumb: i32,
    mode: PaneMode,
    allow_heavy: bool,
}

static QUEUE: (std::sync::Mutex<Vec<Request>>, std::sync::Condvar) = (std::sync::Mutex::new(Vec::new()), std::sync::Condvar::new());

/// A thumbnail or a type name comes from the program that knows the file. When it takes longer than this, the next
/// request gets a new thread, and the old one ends when its call returns.
const MOST_TO_READ_MS: u64 = 10_000;
static READER: AtomicU32 = AtomicU32::new(0);
/// Since when the thread is at work (GetTickCount64); 0 = it waits.
static READING_SINCE: AtomicU64 = AtomicU64::new(0);

/// Load details on a background thread, so moving through big photos never stalls the window.
/// A newer request of the same pane replaces one that has not started.
fn request(r: Request) {
    let since = READING_SINCE.load(Ordering::Acquire);
    let stuck = since != 0 && ticks().saturating_sub(since) > MOST_TO_READ_MS;
    if stuck {
        crate::log::log("files: reading the details of a file takes too long; going on without it");
    }
    if stuck || READER.load(Ordering::Acquire) == 0 {
        let me = READER.fetch_add(1, Ordering::AcqRel) + 1;
        READING_SINCE.store(0, Ordering::Release);
        let _ = std::thread::Builder::new().name("details".into()).spawn(move || read(me));
    }
    let mut q = QUEUE.0.lock().unwrap_or_else(|e| e.into_inner());
    q.retain(|x| x.h != r.h);
    q.push(r);
    QUEUE.1.notify_one();
}

fn ticks() -> u64 {
    // SAFETY: no preconditions.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }.max(1)
}

fn read(me: u32) {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    // SAFETY: this thread lives as long as the process, except when it got stuck; then nothing of it is used any more.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    while READER.load(Ordering::Acquire) == me {
        let r = {
            let mut q = QUEUE.0.lock().unwrap_or_else(|e| e.into_inner());
            while q.is_empty() {
                q = QUEUE.1.wait(q).unwrap_or_else(|e| e.into_inner());
            }
            q.remove(0)
        };
        READING_SINCE.store(ticks(), Ordering::Release);
        // A mistake of ours in one file must not end the thread for all others.
        let info = std::panic::catch_unwind(|| build_detail(&r.path, r.max_thumb, r.mode, r.allow_heavy)).ok().flatten();
        if READER.load(Ordering::Acquire) == me {
            READING_SINCE.store(0, Ordering::Release);
        }
        let _ = LOADED.post_raw(r.h, MSG_DETAIL, r.gen as usize, Loaded(info));
    }
}

/// What the background thread read, on its way to the pane.
struct Loaded(Option<Arc<DetailInfo>>);
// SAFETY: the thread keeps no copy, and the bitmaps inside belong to the process, not to a thread.
unsafe impl Send for Loaded {}
static LOADED: aether_core::sync::Mailbox<Loaded> = aether_core::sync::Mailbox::new();

/// The background thread finished: show the result unless something else was selected meanwhile.
fn on_detail(h: HWND, gen: u32, info: Option<Arc<DetailInfo>>) {
    let mut arm = false;
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        if st.gen != gen {
            return;
        }
        if let (PaneMode::Details, Some(i)) = (st.mode, &info) {
            let ext = Path::new(&i.path).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            if !i.deferred_heavy && !i.cloud && DOC_EXTS.contains(&ext.as_str()) {
                st.pending_preview_path = Some(i.path.clone());
                arm = true;
            }
        }
        st.info = info;
    }
    unsafe {
        if arm {
            let _ = SetTimer(Some(h), TIMER_PREVIEW, PREVIEW_DEBOUNCE_MS, None);
        }
        let _ = InvalidateRect(Some(h), None, false);
    }
}

/// Extra line for a multiple selection (its total size).
pub(crate) fn set_note(h: HWND, note: &str) {
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        if st.note == note {
            return;
        }
        st.note = note.to_string();
    }
    let _ = unsafe { InvalidateRect(Some(h), None, false) };
}

fn build_detail(path_str: &str, max_thumb: i32, mode: PaneMode, allow_heavy: bool) -> Option<Arc<DetailInfo>> {
    let key = cache_key_for(path_str, mode, max_thumb, allow_heavy);
    if let Some(ref k) = key {
        if let Some(hit) = cache_lookup(k) {
            return Some(hit);
        }
    }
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
        if count >= 1000 {
            "1,000+ items".into()
        } else {
            format!("{} item{}", crate::files::status::fmt_count(count as u64), if count == 1 { "" } else { "s" })
        }
    } else {
        crate::files::status::fmt_size(file_len)
    };
    let modified = fmt_time(md.modified().ok());
    let created = fmt_time(md.created().ok());

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
    let cloud = !is_dir && {
        use std::os::windows::fs::MetadataExt;
        md.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
    };
    let mut dims = None;
    let mut text_lines = Vec::new();
    let mut deferred_heavy = false;
    let mut thumb = HBITMAP::default();
    let mut thumb_w = 0;
    let mut thumb_h = 0;
    let mut thumb_alpha = false;

    // Fast header-only parse for print-shop files (TIFF, PSD/PSB, PDF, EPS, AI, CDR):
    // never decodes full multi-GB rasters, reports physical cm/m print size, DPI, and CMYK/RGB immediately.
    let print_meta = if !is_dir && !cloud && crate::files::print_meta::is_print_ext(&ext) {
        crate::files::print_meta::parse(&path, &ext)
    } else {
        None
    };
    if let Some(pm) = &print_meta {
        if let (Some(w), Some(h)) = (pm.width_px, pm.height_px) {
            dims = Some((w, h));
        }
    }

    if mode == PaneMode::Icon {
        if let Some((b, w, h, a)) = load_shell_thumb(&path, max_thumb.min(128), true) {
            thumb = b;
            thumb_w = w;
            thumb_h = h;
            thumb_alpha = a;
        }
    } else {
        let is_print = crate::files::print_meta::is_print_ext(&ext);
        let is_vec_print = crate::files::print_meta::is_vector_print_ext(&ext);
        let embedded_preview = print_meta.as_ref().and_then(|pm| pm.embedded_thumb.as_deref());
        let has_embedded = print_meta.as_ref().is_some_and(|pm| pm.has_embedded_preview);

        if cloud {
            // Only the thumbnail the provider keeps locally (below).
        } else if let Some(emb) = embedded_preview {
            // Decode only the compact embedded thumbnail from PSD/EPS/CDR headers (zero freeze even on GB files).
            if let Some((b, w, h)) = load_wic_preview_bytes(emb, max_thumb) {
                thumb = b;
                thumb_w = w;
                thumb_h = h;
                thumb_alpha = true;
            }
        } else if !is_dir && IMG_EXTS.contains(&ext.as_str()) {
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
        } else if !is_dir && (DOC_EXTS.contains(&ext.as_str()) || is_print) && !allow_heavy && file_len > MAX_AUTO_DOC_BYTES {
            deferred_heavy = true;
        }

        if thumb.0.is_null() && text_lines.is_empty() {
            // For EPS/AI/CDR: only request a shell thumbnail when an embedded preview exists or a handler app is installed.
            let icon_only = deferred_heavy
                || (is_vec_print && !has_embedded && !crate::files::print_meta::has_registered_app(&ext));
            if let Some((b, w, h, a)) = load_shell_thumb(&path, max_thumb.min(256), icon_only) {
                thumb = b;
                thumb_w = w;
                thumb_h = h;
                thumb_alpha = a;
            }
        }
    }

    let mut facts = if is_dir || cloud { Vec::new() } else { file_facts(&path, &ext) };
    // P0.3: Long path warning (>= 240/260 chars) & 3.1.2: Symlink / Junction target display.
    if let Some(warn) = long_path_warning(&path) {
        facts.insert(0, ("Long path", warn));
    }
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        if let Ok(target) = std::fs::read_link(&path) {
            facts.insert(0, ("Link target", target.display().to_string()));
        }
    }
    if let Some(pm) = &print_meta {
        if let (Some(wc), Some(hc)) = (pm.width_cm, pm.height_cm) {
            facts.insert(0, ("Print size", crate::files::print_meta::format_physical_size(wc, hc)));
        }
        if let Some(dx) = pm.dpi_x {
            let dy = pm.dpi_y.unwrap_or(dx);
            let dpi_s = if (dx - dy).abs() < 1.0 {
                format!("{} DPI", dx.round() as u32)
            } else {
                format!("{} \u{00D7} {} DPI", dx.round() as u32, dy.round() as u32)
            };
            facts.push(("Resolution", dpi_s));
        }
        if let Some(cm) = pm.color_mode {
            facts.push(("Color mode", cm.to_string()));
        }
        if let Some(pg) = pm.pages {
            if !facts.iter().any(|(k, _)| *k == "Pages") {
                facts.push(("Pages", pg.to_string()));
            }
        }
    }

    let built = Arc::new(DetailInfo {
        path: path_str.to_string(),
        name,
        kind,
        is_dir,
        size_str,
        modified,
        created,
        dims,
        facts,
        cloud,
        space: (path_str.len() <= 3).then(|| crate::files::places::tree::query_drive_space(path_str)).flatten(),
        tags: crate::files::tags::list_tags()
            .into_iter()
            .filter(|t| t.count > 0 && crate::files::tags::has_tag(&t.name, &path))
            .map(|t| (t.name, t.color))
            .collect(),
        text_lines,
        deferred_heavy,
        thumb: if thumb.0.is_null() { OwnedBmp::empty() } else { OwnedBmp::from_hbitmap(thumb) },
        thumb_w,
        thumb_h,
        thumb_alpha,
    });
    if let Some(k) = key {
        cache_insert(k, Arc::clone(&built));
    }
    Some(built)
}

/// Multi-line text, cut off with "..." when it does not fit. Returns the height used.
fn draw_wrapped(dc: HDC, r: &RECT, s: &str, color: u32, font: HFONT) -> i32 {
    if s.is_empty() {
        return 0; // DrawTextW reads past an empty buffer
    }
    let said = crate::lang::tr(s);
    uia::wrote(&said, area(r));
    let mut w = to_wide(&said);
    let fmt = DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL | DT_END_ELLIPSIS;
    let mut m = RECT { left: 0, top: 0, right: r.right - r.left, bottom: 0 };
    let mut out = *r;
    // SAFETY: valid memory DC and font; DT_END_ELLIPSIS without DT_MODIFYSTRING never grows the buffer.
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, rgb(color));
        let _ = DrawTextW(dc, &mut w, &mut m, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL | DT_CALCRECT);
        let _ = DrawTextW(dc, &mut w, &mut out, fmt);
        SelectObject(dc, old);
    }
    m.bottom.min(r.bottom - r.top)
}

struct PaneFonts {
    title: HFONT,
    label: HFONT,
    value: HFONT,
    code: HFONT,
    button: HFONT,
    button_semi: HFONT,
    icon: HFONT,
    big_icon: HFONT,
}

fn paint(h: HWND, dc: HDC) {
    let mut rc = RECT::default();
    // SAFETY: local RECT for our own window.
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let dpi = dpi_of(h);
    // A paint may arrive while the state is in use; paint again shortly instead of ending the program.
    let Ok(mut states) = STATES.try_borrow_mut() else {
        // SAFETY: setting a short retry timer on our own window.
        let _ = unsafe { SetTimer(Some(h), TIMER_REPAINT, 30, None) };
        return;
    };
    let Some(st) = states.get_mut(&(h.0 as isize)) else { return };
    let Some(sf) = chrome::Surface::new(rc.right, rc.bottom) else { return };
    let text = "Segoe UI Variable Text";
    let f = PaneFonts {
        title: chrome::font_w(dpi, 12, "Segoe UI Variable Display", 600),
        label: chrome::font(dpi, 8, "Segoe UI Variable Small"),
        value: chrome::font(dpi, 9, text),
        code: chrome::font(dpi, 8, "Cascadia Mono"),
        button: chrome::font(dpi, 8, text),
        button_semi: chrome::font_w(dpi, 8, text, 600),
        icon: chrome::font(dpi, 9, "Segoe Fluent Icons"),
        big_icon: chrome::font(dpi, 30, "Segoe Fluent Icons"),
    };
    uia::begin();
    draw_pane(h, st, sf.dc, rc.right, rc.bottom, dpi, &f);
    let ring = uia::offer(h, 0.0, 1.0, || {
        let modes = [PaneMode::Details, PaneMode::Icon];
        let tab = |(i, r): (usize, &RECT)| Item::new(10 + i as i32, Role::Tab(st.mode == modes[i]), area(r));
        let load = (st.load_btn_rect.right > st.load_btn_rect.left).then(|| Item::new(20, Role::Button, area(&st.load_btn_rect)));
        st.mode_rects.iter().enumerate().map(tab).chain(load).collect()
    });
    if let Some([l, t, r, b]) = ring {
        let at = RECT { left: l as i32, top: t as i32, right: r as i32, bottom: b as i32 };
        chrome::focus_ring(sf.dc, &at, chrome::pal(st.dark).text, dpi);
    }
    // SAFETY: both DCs are valid; the fonts were created above.
    unsafe {
        let _ = BitBlt(dc, 0, 0, rc.right, rc.bottom, Some(sf.dc), 0, 0, SRCCOPY);
        for x in [f.title, f.label, f.value, f.code, f.button, f.button_semi, f.icon, f.big_icon] {
            let _ = DeleteObject(HGDIOBJ(x.0));
        }
    }
}

fn draw_pane(h: HWND, st: &mut DetState, mem: HDC, cw: i32, ch: i32, dpi: i32, f: &PaneFonts) {
    let p = chrome::pal(st.dark);
    let acc = chrome::accent_rgb(st.accent);
    let d = |v: i32| px(v, dpi);
    let mid = DT_CENTER | DT_VCENTER;
    let left = DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS;
    // A raised block with a hairline edge.
    let block = |r: &RECT, rad: i32| {
        chrome::round_fill(mem, r, rad, p.card_line);
        chrome::round_fill(mem, &RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 }, rad - 1, p.raised);
    };
    chrome::fill(mem, &RECT { left: 0, top: 0, right: cw, bottom: ch }, p.tabrow);
    st.load_btn_rect = RECT::default();
    st.preview_rect = RECT::default();
    st.facts_rect = RECT::default();
    st.facts_max_scroll = 0;
    st.text_max_scroll_x = 0;

    let (l, r) = (d(12), cw - d(12));
    // Header: refined segmented Details / Icon switch (no X button — closed via the toolbar Details button).
    let seg = RECT { left: l, top: d(4), right: r, bottom: d(36) };
    chrome::round_fill(mem, &seg, d(9), p.card_line);
    chrome::round_fill(
        mem,
        &RECT { left: seg.left + 1, top: seg.top + 1, right: seg.right - 1, bottom: seg.bottom - 1 },
        d(8),
        chrome::blend(p.tabrow, p.hover, 0.72),
    );
    let half = (seg.right - seg.left) / 2;
    let modes = [("\u{E946}", "Details", PaneMode::Details), ("\u{E8FD}", "Icon", PaneMode::Icon)];
    for (i, (glyph, label, mode)) in modes.into_iter().enumerate() {
        let idx = i as i32;
        let b = RECT {
            left: seg.left + d(3) + idx * half,
            top: seg.top + d(3),
            right: if i == 1 { seg.right - d(3) } else { seg.left + (idx + 1) * half - d(2) },
            bottom: seg.bottom - d(3),
        };
        st.mode_rects[i] = b;
        let on = st.mode == mode;
        let hot = st.hover_btn == 10 + idx;
        if on {
            chrome::round_fill(mem, &b, d(6), p.box_line);
            chrome::round_fill(
                mem,
                &RECT { left: b.left + 1, top: b.top + 1, right: b.right - 1, bottom: b.bottom - 1 },
                d(5),
                if st.dark { p.press } else { p.raised },
            );
            // Subtle centered accent pill under the active mode.
            let uw = d(18).min((b.right - b.left) / 3);
            let ux = (b.left + b.right - uw) / 2;
            chrome::round_fill(mem, &RECT { left: ux, top: b.bottom - d(3), right: ux + uw, bottom: b.bottom - d(1) }, d(1), acc);
        } else if hot {
            chrome::round_fill(mem, &b, d(6), chrome::blend(p.hover, p.raised, 0.35));
        }
        let lbl_tr = crate::lang::tr(label);
        let btn_f = if on { f.button_semi } else { f.button };
        let tw = chrome::text_width(mem, &to_wide(&lbl_tr), btn_f);
        let iw = d(13);
        let gap = d(5);
        let tot = iw + gap + tw;
        let sx = ((b.left + b.right - tot) / 2).max(b.left + d(4));
        let ic = if on { acc } else if hot { p.text } else { p.sub };
        let tc = if on || hot { p.text } else { p.sub };
        chrome::text(mem, &RECT { left: sx, top: b.top, right: (sx + iw).min(b.right - d(2)), bottom: b.bottom - d(1) }, glyph, ic, f.icon, mid);
        let lbl_l = (sx + iw + gap).min(b.right - d(4));
        if lbl_l < b.right - d(4) {
            chrome::text(mem, &RECT { left: lbl_l, top: b.top, right: b.right - d(4), bottom: b.bottom - d(1) }, label, tc, btn_f, left);
        }
    }
    let mut y = d(46);

    if st.sel_count > 1 || st.info.is_none() {
        let card = RECT { left: l, top: y, right: r, bottom: y + d(120) };
        block(&card, d(10));
        let many = st.sel_count > 1;
        match &st.place_icon {
            Some(i) if !many => draw_bitmap(mem, (i.bmp, i.w, i.h, i.alpha), &card),
            _ => chrome::text(mem, &card, if many { "\u{E762}" } else if st.place.0.starts_with("Results for ") { "\u{E721}" } else { "\u{E8B7}" }, if many { acc } else { p.dim }, f.big_icon, mid),
        }
        y = card.bottom + d(12);
        let n = st.folder_items.max(0) as u64;
        let title = if many {
            format!("{} items selected", crate::files::status::fmt_count(st.sel_count as u64))
        } else if st.place.0.is_empty() {
            "No item selected".to_string()
        } else {
            st.place.0.clone()
        };
        y += draw_wrapped(mem, &RECT { left: l, top: y, right: r, bottom: y + d(46) }, &title, p.text, f.title) + d(4);
        let hint = if many {
            let total = if st.note.is_empty() { String::new() } else { format!("{}. ", st.note) };
            format!("{total}Select a single item to see its preview and details.")
        } else {
            format!(
                "{} item{}. Select one to see its preview and details.",
                crate::files::status::fmt_count(n),
                if n == 1 { "" } else { "s" }
            )
        };
        y += draw_wrapped(mem, &RECT { left: l, top: y, right: r, bottom: y + d(56) }, &hint, p.sub, f.value) + d(14);
        let shortcuts = [("Quick Look", "Space"), ("Properties", "Alt+Enter"), ("Toggle pane", "Alt+P")];
        let sh_row = d(24);
        let sh_h = sh_row * shortcuts.len() as i32;
        if y + sh_h <= ch - d(12) {
            let sh_card = RECT { left: l, top: y, right: r, bottom: y + sh_h };
            block(&sh_card, d(10));
            let (il, ir) = (l + d(10), r - d(10));
            for (k, (action, keys)) in shortcuts.iter().enumerate() {
                let ry = y + k as i32 * sh_row;
                if k > 0 {
                    chrome::fill(mem, &RECT { left: il, top: ry, right: ir, bottom: ry + 1 }, p.card_line);
                }
                let kw = chrome::text_width(mem, &to_wide(keys), f.label) + d(8);
                let act_r = (ir - kw).max(il + d(40));
                chrome::text(mem, &RECT { left: il, top: ry, right: act_r, bottom: ry + sh_row }, action, p.sub, f.label, left);
                chrome::text(mem, &RECT { left: act_r, top: ry, right: ir, bottom: ry + sh_row }, crate::lang::keep(keys), p.dim, f.label, DT_RIGHT | DT_VCENTER);
            }
        }
        splitter(st, mem, ch, acc, dpi);
        return;
    }

    let has_com = st.com_preview.is_some() && st.mode == PaneMode::Details;
    let Some(info) = st.info.clone() else { return };
    if has_com {
        // The document preview fills `st.host`; the facts go below it.
        y = preview_host_rect(h).bottom + d(8);
    } else {
        let live = st.mode == PaneMode::Details && (info.dims.is_some() || !info.text_lines.is_empty());
        let card_h = if st.mode == PaneMode::Icon {
            d(104)
        } else if live {
            (ch - y - d(224) - d(22) * info.facts.len().min(3) as i32).clamp(d(124), d(280))
        } else {
            d(114)
        };
        let card = RECT { left: l, top: y, right: r, bottom: y + card_h };
        st.preview_rect = card;
        block(&card, d(10));
        let inner = RECT { left: card.left + d(8), top: card.top + d(8), right: card.right - d(8), bottom: card.bottom - d(8) };
        if live && !info.text_lines.is_empty() {
            let line_h = d(15).max(12);
            let visible = ((inner.bottom - inner.top - d(6)) / line_h).max(1) as usize;
            let start = st.text_scroll.min(info.text_lines.len().saturating_sub(visible));
            let char_w = chrome::text_width(mem, &to_wide("M"), f.code).max(d(6));
            let text_l = inner.left + d(4);
            let text_r = inner.right - d(8);
            let vis_cols = ((text_r - text_l).max(char_w) / char_w).max(6) as usize;
            let longest = info.text_lines.iter().map(|s| s.chars().count()).max().unwrap_or(0);
            let max_sx = longest.saturating_sub(vis_cols);
            st.text_max_scroll_x = max_sx;
            st.text_scroll_x = st.text_scroll_x.min(max_sx);
            let sx = st.text_scroll_x;
            let mut ty = inner.top;
            for line in &info.text_lines[start..(start + visible).min(info.text_lines.len())] {
                let slice: String = line.chars().skip(sx).take(vis_cols + 4).collect();
                if !slice.is_empty() {
                    chrome::text(
                        mem,
                        &RECT { left: text_l, top: ty, right: text_r, bottom: ty + line_h },
                        crate::lang::keep(&slice),
                        p.text,
                        f.code,
                        DT_LEFT | DT_VCENTER,
                    );
                }
                ty += line_h;
            }
            if let Some((thumb_y, thumb_h)) = aether_core::ScrollbarMetrics::compute_i32(
                inner.top,
                (inner.bottom - inner.top - d(8)).max(d(16)),
                visible as i32,
                info.text_lines.len() as i32,
                start as i32,
                d(14),
            ) {
                let tw = d(3).max(2);
                chrome::round_fill(mem, &RECT { left: inner.right - tw, top: thumb_y, right: inner.right, bottom: thumb_y + thumb_h }, tw / 2, chrome::blend(p.dim, p.sub, 0.35));
            }
            if max_sx > 0 {
                if let Some((thumb_x, thumb_w)) = aether_core::ScrollbarMetrics::compute_i32(
                    text_l,
                    (text_r - text_l).max(d(20)),
                    vis_cols as i32,
                    longest.max(1) as i32,
                    sx as i32,
                    d(18),
                ) {
                    let th = d(3).max(2);
                    chrome::round_fill(mem, &RECT { left: thumb_x, top: inner.bottom - th, right: thumb_x + thumb_w, bottom: inner.bottom }, th / 2, chrome::blend(p.dim, p.sub, 0.35));
                }
            }
        } else if info.thumb.is_valid() && info.thumb_w > 0 && info.thumb_h > 0 {
            draw_bitmap(mem, (info.thumb.handle(), info.thumb_w, info.thumb_h, info.thumb_alpha), &inner);
        }
        if info.deferred_heavy && st.mode == PaneMode::Details {
            let bw = d(170).min(inner.right - inner.left);
            let bx = (card.left + card.right - bw) / 2;
            let b = RECT { left: bx, top: card.bottom - d(38), right: bx + bw, bottom: card.bottom - d(10) };
            st.load_btn_rect = b;
            let hot = st.hover_btn == 20;
            chrome::round_fill(mem, &b, d(7), if hot { acc } else { p.press });
            chrome::text(mem, &b, &format!("Load preview ({})", info.size_str), if hot { chrome::on_color(acc) } else { p.text }, f.button, mid);
        }
        y = card.bottom + d(10);
    }

    // Name and compact inline summary (kind · size · dimensions) to save vertical room.
    let name_h = if has_com { d(24) } else { d(46) };
    y += draw_wrapped(mem, &RECT { left: l, top: y, right: r, bottom: y + name_h }, crate::lang::keep(&info.name), p.text, f.title) + d(2);
    let summary = if has_com {
        format!("{} \u{00B7} {} \u{00B7} {}", info.kind, info.size_str, info.modified)
    } else if info.space.is_some() {
        info.kind.clone()
    } else if let Some((ow, oh)) = info.dims {
        format!("{} \u{00B7} {} \u{00B7} {} \u{00D7} {}", info.kind, info.size_str, ow, oh)
    } else {
        format!("{} \u{00B7} {}", info.kind, info.size_str)
    };
    chrome::text(mem, &RECT { left: l, top: y, right: r, bottom: y + d(17) }, crate::lang::keep(&summary), p.sub, f.value, left);
    y += d(22);

    if has_com {
        splitter(st, mem, ch, acc, dpi);
        return;
    }

    // Compact drive capacity bar right beneath the summary for drives.
    if let Some((used, total)) = info.space.filter(|s| s.1 > 0) {
        let frac = (used as f64 / total as f64).clamp(0.0, 1.0);
        let bh = d(5).max(3);
        let bar = RECT { left: l, top: y, right: r, bottom: y + bh };
        chrome::round_fill(mem, &bar, bh / 2, p.card_line);
        let fw = (((bar.right - bar.left) as f64) * frac).round() as i32;
        if fw > 0 {
            let c = if frac >= 0.90 { 0xE5484D } else if frac >= 0.80 { 0xE59838 } else { acc };
            chrome::round_fill(mem, &RECT { right: (bar.left + fw.max(bh)).min(bar.right), ..bar }, bh / 2, c);
        }
        y += bh + d(8);
    }

    // Tags as compact colored chips.
    if !info.tags.is_empty() {
        let mut x = l;
        for (name, color) in &info.tags {
            let w = (chrome::text_width(mem, &to_wide(name), f.button) + d(26)).min(r - l);
            if x + w > r && x > l {
                x = l;
                y += d(26);
            }
            let b = RECT { left: x, top: y, right: x + w, bottom: y + d(22) };
            chrome::round_fill(mem, &b, d(11), chrome::blend(p.tabrow, *color, 0.24));
            let (cy, dot) = ((b.top + b.bottom) / 2, d(3).max(2));
            chrome::round_fill(mem, &RECT { left: b.left + d(8), top: cy - dot, right: b.left + d(8) + dot * 2, bottom: cy + dot }, dot, *color);
            chrome::text(
                mem,
                &RECT { left: b.left + d(19), right: (b.right - d(8)).max(b.left + d(19)), ..b },
                crate::lang::keep(name),
                p.text,
                f.button,
                left,
            );
            x += w + d(5);
        }
        y += d(28);
    }

    // Facts, grouped cleanly in one compact card (scrollable when the window is short).
    let mut rows: Vec<(&str, String)> = Vec::new();
    if let Some((used, total)) = info.space {
        use crate::files::places::tree::fmt_gb;
        rows.push(("Free", fmt_gb(total.saturating_sub(used))));
        rows.push(("Used", fmt_gb(used)));
        rows.push(("Capacity", fmt_gb(total)));
    } else {
        rows.push((if info.is_dir { "Contains" } else { "Size" }, info.size_str.clone()));
        if let Some((ow, oh)) = info.dims {
            rows.push(("Dimensions", format!("{ow} \u{00D7} {oh}")));
        }
        rows.extend(info.facts.iter().cloned());
        if info.cloud {
            rows.push(("Available", crate::lang::tr("Online only").into_owned()));
        }
        rows.push(("Modified", info.modified.clone()));
        rows.push(("Created", info.created.clone()));
    }
    let row_h = d(26);
    let loc_h = d(44);
    let avail = (ch - d(10) - y).max(0);
    if avail < row_h {
        splitter(st, mem, ch, acc, dpi);
        return;
    }
    let total_rows = rows.len() + 1; // +1 sentinel for Location row
    let max_fit_rows = ((avail - loc_h).max(0) / row_h) as usize;
    let can_fit_all = rows.len() * row_h as usize + loc_h as usize <= avail as usize;
    let vis_count = if can_fit_all {
        total_rows
    } else {
        (avail / row_h).max(1) as usize
    };
    let max_scroll = if can_fit_all { 0 } else { total_rows.saturating_sub(vis_count.max(1)) };
    st.facts_max_scroll = max_scroll;
    st.facts_scroll = st.facts_scroll.min(max_scroll);

    let show_loc_end = can_fit_all || (st.facts_scroll + vis_count >= total_rows && avail >= row_h + loc_h);
    let fact_slots = if can_fit_all {
        rows.len()
    } else if show_loc_end {
        max_fit_rows.min(rows.len().saturating_sub(st.facts_scroll))
    } else {
        vis_count.min(rows.len().saturating_sub(st.facts_scroll))
    };
    let hgt = (fact_slots as i32 * row_h + if show_loc_end { loc_h } else { 0 }).min(avail);
    if hgt < row_h {
        splitter(st, mem, ch, acc, dpi);
        return;
    }
    let card_rc = RECT { left: l, top: y, right: r, bottom: y + hgt };
    st.facts_rect = card_rc;
    block(&card_rc, d(10));
    let scroll_pad = if max_scroll > 0 { d(8) } else { 0 };
    let (il, ir) = (l + d(10), r - d(10) - scroll_pad);
    let mut cy = y;
    for (k, (key, val)) in rows.iter().skip(st.facts_scroll).take(fact_slots).enumerate() {
        if k > 0 {
            chrome::fill(mem, &RECT { left: il, top: cy, right: ir, bottom: cy + 1 }, p.card_line);
        }
        let key_tr = crate::lang::tr(key);
        let max_kw = ((ir - il) / 2).max(d(40));
        let kw = chrome::text_width(mem, &to_wide(&key_tr), f.value).min(max_kw);
        chrome::text(mem, &RECT { left: il, top: cy, right: (il + kw + d(4)).min(ir), bottom: cy + row_h }, key, p.sub, f.value, left);
        let val_l = (il + kw + d(8)).min(ir);
        if val_l < ir {
            chrome::text(mem, &RECT { left: val_l, top: cy, right: ir, bottom: cy + row_h }, crate::lang::keep(val), p.text, f.value, DT_RIGHT | DT_VCENTER | DT_END_ELLIPSIS);
        }
        cy += row_h;
    }
    if show_loc_end {
        if fact_slots > 0 {
            chrome::fill(mem, &RECT { left: il, top: cy, right: ir, bottom: cy + 1 }, p.card_line);
        }
        chrome::text(mem, &RECT { left: il, top: cy + d(5), right: ir, bottom: cy + d(20) }, "Location", p.sub, f.label, left);
        chrome::text(mem, &RECT { left: il, top: cy + d(21), right: ir, bottom: cy + d(39) }, crate::lang::keep(&info.path), p.text, f.value, DT_LEFT | DT_VCENTER | DT_PATH_ELLIPSIS);
    }
    // Slim scroll indicator inside the facts card when rows exceed vertical space.
    if let Some((thumb_y, thumb_h)) = aether_core::ScrollbarMetrics::compute_i32(
        card_rc.top + d(6),
        (card_rc.bottom - card_rc.top - d(12)).max(d(16)),
        vis_count as i32,
        total_rows as i32,
        st.facts_scroll as i32,
        d(16),
    ) {
        let tw = d(3).max(2);
        chrome::round_fill(mem, &RECT { left: card_rc.right - d(5) - tw, top: thumb_y, right: card_rc.right - d(5), bottom: thumb_y + thumb_h }, tw / 2, chrome::blend(p.dim, p.sub, 0.35));
    }
    splitter(st, mem, ch, acc, dpi);
}

/// The resize handle, only visible while the pointer is on it.
fn splitter(st: &DetState, mem: HDC, ch: i32, acc: u32, dpi: i32) {
    if st.drag_split || st.hover_split {
        let w = px(3, dpi).max(2);
        chrome::round_fill(mem, &RECT { left: 0, top: px(10, dpi), right: w, bottom: ch - px(10, dpi) }, w / 2, acc);
    }
}

/// The thumbnail or icon, centered in `r` and never enlarged. Shrinks by averaging pixels: GDI's own
/// alpha stretch skips them and leaves jagged edges.
fn draw_bitmap(mem: HDC, (bmp, bw, bh, alpha): (HBITMAP, i32, i32, bool), r: &RECT) {
    let (rw, rh) = ((r.right - r.left).max(16), (r.bottom - r.top).max(16));
    let k = (rw as f64 / bw as f64).min(rh as f64 / bh as f64).min(1.0);
    let dw = ((bw as f64 * k).round() as i32).max(1);
    let dh = ((bh as f64 * k).round() as i32).max(1);
    let (dx, dy) = (r.left + (rw - dw) / 2, r.top + (rh - dh) / 2);
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut src = vec![0u32; (bw * bh) as usize];
    // SAFETY: src holds bw*bh 32-bit pixels, matching the header.
    let got = unsafe { GetDIBits(mem, bmp, 0, bh as u32, Some(src.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS) };
    if got == 0 {
        return;
    }
    let (sx, sy) = (bw as f64 / dw as f64, bh as f64 / dh as f64);
    let mut out = vec![0u32; (dw * dh) as usize];
    for y in 0..dh {
        let (y0, y1) = (y as f64 * sy, ((y + 1) as f64 * sy).min(bh as f64));
        for x in 0..dw {
            let (x0, x1) = (x as f64 * sx, ((x + 1) as f64 * sx).min(bw as f64));
            let (mut sum, mut area) = ([0.0f64; 4], 0.0);
            let mut py = y0.floor() as i32;
            while (py as f64) < y1 && py < bh {
                let hy = (y1.min(py as f64 + 1.0) - y0.max(py as f64)).max(0.0);
                let mut qx = x0.floor() as i32;
                while (qx as f64) < x1 && qx < bw {
                    let a = hy * (x1.min(qx as f64 + 1.0) - x0.max(qx as f64)).max(0.0);
                    let v = src[(py * bw + qx) as usize];
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += a * ((v >> (c * 8)) & 0xFF) as f64;
                    }
                    area += a;
                    qx += 1;
                }
                py += 1;
            }
            if area > 0.0 {
                let ch = |c: usize| ((sum[c] / area).round().clamp(0.0, 255.0) as u32) << (c * 8);
                out[(y * dw + x) as usize] = ch(0) | ch(1) | ch(2) | if alpha { ch(3) } else { 0xFF00_0000 };
            }
        }
    }
    bi.bmiHeader.biWidth = dw;
    bi.bmiHeader.biHeight = -dh;
    let Some(tmp) = chrome::Surface::new(dw, dh) else { return };
    let bf = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    // SAFETY: out holds dw*dh pixels; both DCs are valid.
    unsafe {
        windows::Win32::Graphics::Gdi::SetDIBitsToDevice(
            tmp.dc, 0, 0, dw as u32, dh as u32, 0, 0, 0, dh as u32, out.as_ptr() as *const c_void, &bi, DIB_RGB_COLORS,
        );
        let _ = AlphaBlend(mem, dx, dy, dw, dh, tmp.dc, 0, 0, dw, dh, bf);
    }
}

fn hit_any(st: &DetState, x: i32, y: i32) -> i32 {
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
    crate::files::win::guard_wndproc(
        "details::host_wnd_proc",
        || unsafe { host_wnd_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn host_wnd_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        let hdc = HDC(wp.0 as *mut c_void);
        if !hdc.0.is_null() {
            let mut rc = RECT::default();
            if windows::Win32::Graphics::Gdi::GetClipBox(hdc, &mut rc).0 > 0 {
                let dark = chrome::DARK.load(std::sync::atomic::Ordering::Relaxed);
                chrome::fill(hdc, &rc, chrome::pal(dark).raised);
            }
        }
        return LRESULT(1);
    }
    DefWindowProcW(h, msg, wp, lp)
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    crate::files::win::guard_wndproc(
        "details::wnd_proc",
        || unsafe { wnd_proc_inner(h, msg, wp, lp) },
        || unsafe { DefWindowProcW(h, msg, wp, lp) },
    )
}

unsafe fn wnd_proc_inner(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        MSG_DETAIL => {
            if let Some(Loaded(info)) = LOADED.take(h, lp) {
                on_detail(h, wp.0 as u32, info);
            }
            return LRESULT(0);
        }
        MSG_RELEASE => {
            if let Some(Unloading(p)) = UNLOADING.take(h, lp) {
                release((Some(p), HWND::default()));
            }
            return LRESULT(0);
        }
        MSG_FIT => {
            // Several sizes may be waiting; only the last one matters.
            use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE};
            let mut m = MSG::default();
            let mut show = lp.0 != 0;
            while PeekMessageW(&mut m, Some(h), MSG_FIT, MSG_FIT, PM_REMOVE).as_bool() {
                show |= m.lParam.0 != 0;
            }
            fit_preview(h, show);
            return LRESULT(0);
        }
        WM_SIZE => {
            let dragging = STATES.borrow().get(&(h.0 as isize)).is_some_and(|st| st.drag_split);
            if !dragging {
                let _ = post(h, MSG_FIT, 0);
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wp.0 == TIMER_REPAINT {
                let _ = KillTimer(Some(h), TIMER_REPAINT);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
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
                    let prev_res = limited(MOST_TO_SHOW, || attach_com_preview(host, &p, hr));
                    if let Some(prev) = prev_res {
                        // Handler to let go of: an older one, or the new one when something else was selected
                        // while it was loading.
                        let (old, hide) = match STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                            Some(st) if st.mode == PaneMode::Details && st.wanted.as_deref() == Some(p.as_str()) => {
                                st.com_preview_path = p;
                                (st.com_preview.replace(prev), HWND::default())
                            }
                            _ => (Some(prev), host),
                        };
                        release((old, hide));
                        let _ = InvalidateRect(Some(h), None, false);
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
            const MK_SHIFT_BIT: usize = 0x0004;
            const MK_CTRL_BIT: usize = 0x0008;
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let horiz = (wp.0 & (MK_SHIFT_BIT | MK_CTRL_BIT)) == MK_SHIFT_BIT;
            let mut pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(h, &mut pt);
            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if horiz {
                    if st.text_max_scroll_x > 0 {
                        let step = ((delta.abs() + 119) / 120).max(1) as usize * 4;
                        let next = if delta > 0 {
                            st.text_scroll_x.saturating_sub(step)
                        } else {
                            (st.text_scroll_x + step).min(st.text_max_scroll_x)
                        };
                        if next != st.text_scroll_x {
                            st.text_scroll_x = next;
                            changed = true;
                        }
                    }
                } else {
                    let over_facts = st.facts_rect.bottom > st.facts_rect.top
                        && pt.y >= st.facts_rect.top
                        && pt.y <= st.facts_rect.bottom;
                    let has_text = st.info.as_ref().is_some_and(|i| !i.text_lines.is_empty());
                    if over_facts && st.facts_max_scroll > 0 {
                        let next = if delta > 0 {
                            st.facts_scroll.saturating_sub(2)
                        } else {
                            (st.facts_scroll + 2).min(st.facts_max_scroll)
                        };
                        if next != st.facts_scroll {
                            st.facts_scroll = next;
                            changed = true;
                        }
                    } else if has_text {
                        if let Some(ref info) = st.info {
                            let step = 3usize;
                            let next = if delta > 0 {
                                st.text_scroll.saturating_sub(step)
                            } else {
                                (st.text_scroll + step).min(info.text_lines.len().saturating_sub(1))
                            };
                            if next != st.text_scroll {
                                st.text_scroll = next;
                                changed = true;
                            }
                        }
                    } else if st.facts_max_scroll > 0 {
                        let next = if delta > 0 {
                            st.facts_scroll.saturating_sub(2)
                        } else {
                            (st.facts_scroll + 2).min(st.facts_max_scroll)
                        };
                        if next != st.facts_scroll {
                            st.facts_scroll = next;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEHWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut changed = false;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if st.text_max_scroll_x > 0 {
                    let step = ((delta.abs() + 119) / 120).max(1) as usize * 4;
                    // Positive WM_MOUSEHWHEEL delta scrolls right.
                    let next = if delta > 0 {
                        (st.text_scroll_x + step).min(st.text_max_scroll_x)
                    } else {
                        st.text_scroll_x.saturating_sub(step)
                    };
                    if next != st.text_scroll_x {
                        st.text_scroll_x = next;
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
                    let moved = crate::files::win::fm_with_win(frame, |w| {
                        let moved = w.details_w != clamped;
                        if moved {
                            w.details_w = clamped;
                            crate::files::layout::fm_layout(w);
                        }
                        moved
                    });
                    if moved == Some(true) {
                        crate::files::win::fm_flush_paint(frame);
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
        WM_KILLFOCUS => crate::files::win::focus_left(h, wp),
        WM_LBUTTONUP => {
            let mut done_frame = None;
            if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
                if st.drag_split {
                    st.drag_split = false;
                    done_frame = Some(st.frame);
                }
            }
            if let Some(frame) = done_frame {
                fit_preview(h, true);
                if GetCapture() == h {
                    let _ = ReleaseCapture();
                }
                crate::files::win::fm_with_win(frame, |w| save_details_width(w.details_w));
                crate::files::win::fm_refresh_active_view(frame);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        0x0215 /* WM_CAPTURECHANGED */ => {
            let frame = STATES.try_borrow_mut().ok().and_then(|mut m| {
                m.get_mut(&(h.0 as isize)).and_then(|st| {
                    if st.drag_split {
                        st.drag_split = false;
                        Some(st.frame)
                    } else {
                        None
                    }
                })
            });
            if let Some(frame) = frame {
                fit_preview(h, true);
                crate::files::win::fm_refresh_active_view(frame);
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let dpi = dpi_of(h);
            if x <= px(SPLITTER_HIT_DIP, dpi) {
                let hide = STATES.borrow_mut().get_mut(&(h.0 as isize)).and_then(|st| {
                    st.drag_split = true;
                    (st.com_preview.is_some() && !st.host.0.is_null()).then_some(st.host)
                });
                if let Some(host) = hide {
                    let _ = ShowWindow(host, SW_HIDE);
                }
                let _ = SetCapture(h);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }

            let mut mode_switched = None;
            let mut load_heavy_req = None;
            {
                let mut states = STATES.borrow_mut();
                if let Some(st) = states.get_mut(&(h.0 as isize)) {
                    let hit = hit_any(st, x, y);
                    if hit == 20 {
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
            // In its own statement: inside `if let` the borrow would last through the release.
            let gone = STATES.borrow_mut().remove(&(h.0 as isize));
            if let Some(mut st) = gone {
                release(detach(&mut st));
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
                text_scroll_x: 0,
                text_max_scroll_x: 0,
                facts_scroll: 0,
                facts_max_scroll: 0,
                tracking: false,
                mode_rects: [RECT::default(); 2],
                load_btn_rect: RECT::default(),
                preview_rect: RECT::default(),
                facts_rect: RECT::default(),
                place: Default::default(),
                place_icon: None,
                note: String::new(),
                wanted: None,
                gen: 0,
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
    let mut old = None;
    if let Some(st) = STATES.borrow_mut().get_mut(&(h.0 as isize)) {
        if st.sel_count != sel_count || st.folder_items != folder_items {
            st.sel_count = sel_count;
            st.folder_items = folder_items;
            changed = true;
        }
        if force || st.wanted.as_deref() != path {
            st.text_scroll = 0;
            st.text_scroll_x = 0;
            st.facts_scroll = 0;
            st.pending_preview_path = None;
            old = Some(detach(st));
            // Only when the file changes: this function also runs on every selection check, and stopping the
            // timer there kept document previews from ever starting.
            let _ = unsafe { KillTimer(Some(h), TIMER_PREVIEW) };
            st.wanted = path.map(str::to_string);
            st.gen = st.gen.wrapping_add(1);
            match path {
                Some(p) => {
                    // Instant LRU cache hit for local paths avoids re-reading disk or re-decoding thumbnails.
                    let hit = (!p.starts_with(r"\\"))
                        .then(|| cache_key_for(p, st.mode, max_thumb, allow_heavy))
                        .flatten()
                        .and_then(|k| cache_lookup(&k));
                    if let Some(cached) = hit {
                        if st.mode == PaneMode::Details {
                            let ext = Path::new(&cached.path).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
                            if !cached.deferred_heavy && !cached.cloud && DOC_EXTS.contains(&ext.as_str()) {
                                st.pending_preview_path = Some(cached.path.clone());
                                let _ = unsafe { SetTimer(Some(h), TIMER_PREVIEW, PREVIEW_DEBOUNCE_MS, None) };
                            }
                        }
                        st.info = Some(cached);
                    } else {
                        // The previous file stays visible for the moment the new one takes to load.
                        request(Request {
                            h: h.0 as isize,
                            gen: st.gen,
                            path: p.to_string(),
                            max_thumb,
                            mode: st.mode,
                            allow_heavy,
                        });
                    }
                }
                None => st.info = None,
            }
            changed = true;
        }
    }
    if let Some(o) = old {
        release_later(h, o);
    }
    if changed {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}
