//! AetherRS Daily Tools (`aethertools.exe`) — Obsidian / macOS Preview Standard:
//! (a) Lightweight PDF Reader with continuous vertical scroll, thumbnail sidebar, zero-flicker async cache,
//!     drag-select & copy text layer, live highlighted search, rotation, context menu, draggable scrollbar,
//!     drag-and-drop, print, merge & extract pages (`Windows.Data.Pdf` + offline `aether-ocr`)
//! (b) Document Scanner (WIA 2.0) + Offline OCR
//! (c) Safe Incremental Personal File Backup to External Drives
//! (d) Pure-Rust QR Code Generator (inline Text / Wi-Fi form) & Decoder (File, Drop, Clipboard, Screen)

pub mod backup;
use aether_core::few::SortFew;
pub use aether_shell_core::media::img;
pub mod pdf;
pub mod pdfcopy;
pub use aether_shell_core::media::qr;
pub mod scanner;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, ScreenToClient, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_F3, VK_HOME, VK_LEFT,
    VK_NEXT, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SUBTRACT,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, ShellExecuteW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_core::text_edit;
use aether_ui::caption::CaptionButton;
use crate::app_frame::{apply_frame, prompt_text, restore_window, save_window, settings_msg, want_dark};
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::chrome;
use crate::wide::{pcw, to_wide_z};
use img::BgraImage;

const CLASS: &str = "AetherRSTools";
const WM_WORKER: u32 = WM_APP + 1;
const TIMER_CARET: usize = 1;
const PDF_GAP: f32 = 16.0;
const PDF_PAD_V: f32 = 22.0;
const PDF_PAD_H: f32 = 24.0;
const PDF_MAX_CACHE: usize = 10;
const PDF_MAX_THUMBS: usize = 64;
const PDF_SIDEBAR_W: f32 = 156.0;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

/// High-contrast foreground text (white vs obsidian ink) over any accent fill using WCAG relative luminance.
fn on_accent(c: Color) -> Color {
    let lin = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let lum = 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b);
    if lum > 0.22 { rgba(12, 11, 25, 1.0) } else { rgba(255, 255, 255, 1.0) }
}

/// Format an integer with ASCII comma thousand separators (e.g. `12,480`).
fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

fn status_is_warn(msg: &str) -> bool {
    let l = msg.to_ascii_lowercase();
    l.contains("no ") || l.contains("not ") || l.contains("could not") || l.contains("fail") || l.contains("error") || l.contains("password") || l.contains("stopped")
}

#[derive(Clone, Copy)]
struct Palette {
    well: Color,
    bar: Color,
    sidebar: Color,
    card: Color,
    sub_card: Color,
    control: Color,
    control_hov: Color,
    border: Color,
    border_soft: Color,
    text: Color,
    sub: Color,
    muted: Color,
    pill_bg: Color,
    scroll_thumb: Color,
    scroll_hot: Color,
}

impl Palette {
    fn of(dark: bool) -> Self {
        if dark {
            // Deep violet-black matching the AetherRS logo (#0C0B19 ground, #7F52F7 tint) & aether-ui
            Self {
                well: rgba(8, 7, 18, 1.0),
                bar: rgba(19, 16, 37, 0.96),
                sidebar: rgba(18, 16, 34, 1.0),
                card: rgba(26, 23, 46, 1.0),
                sub_card: rgba(15, 13, 30, 1.0),
                control: rgba(35, 32, 58, 1.0),
                control_hov: rgba(46, 42, 76, 1.0),
                border: rgba(255, 255, 255, 0.09),
                border_soft: rgba(255, 255, 255, 0.06),
                text: rgba(244, 242, 255, 1.0),
                sub: rgba(183, 177, 211, 1.0),
                muted: rgba(131, 125, 163, 1.0),
                pill_bg: rgba(18, 16, 34, 0.94),
                scroll_thumb: rgba(255, 255, 255, 0.28),
                scroll_hot: rgba(255, 255, 255, 0.50),
            }
        } else {
            // Soft cool blue matching the AetherRS logo (#EEF3FD ground, #3B7BFF tint) & aether-ui
            Self {
                well: rgba(220, 230, 250, 1.0),
                bar: rgba(229, 237, 253, 0.97),
                sidebar: rgba(232, 239, 252, 1.0),
                card: rgba(255, 255, 255, 0.96),
                sub_card: rgba(242, 246, 254, 1.0),
                control: rgba(234, 240, 252, 1.0),
                control_hov: rgba(220, 230, 249, 1.0),
                border: rgba(20, 34, 68, 0.11),
                border_soft: rgba(20, 34, 68, 0.07),
                text: rgba(19, 27, 46, 1.0),
                sub: rgba(78, 93, 123, 1.0),
                muted: rgba(116, 132, 163, 1.0),
                pill_bg: rgba(244, 248, 255, 0.95),
                scroll_thumb: rgba(20, 34, 68, 0.28),
                scroll_hot: rgba(20, 34, 68, 0.50),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Pdf,
    Scanner,
    Backup,
    Qr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ZoomMode {
    FitWidth,
    FitPage,
    Custom(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SidebarTab {
    Pages,
    Outline,
    Marks,
    Matches,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PdfViewMode {
    Single,
    TwoPage,
    Grid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PdfTool {
    Select,
    Highlight,
    Underline,
    Text,
    Note,
    Ink,
    StampSig,
    Redact,
}

#[derive(Clone)]
struct PdfDocTab {
    path: PathBuf,
    password: Option<String>,
    title: String,
    page: u32,
    scroll: f32,
    zoom: ZoomMode,
    view_mode: PdfViewMode,
    rot: u8,
    order: Vec<(u32, u16)>,
    bookmarks: HashSet<u32>,
    anns: HashMap<u32, Vec<pdf::PdfAnnotation>>,
    outline: Vec<pdfcopy::OutlineEntry>,
    dirty: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum QrMode {
    Wifi,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WifiSec {
    Wpa,
    Wep,
    Open,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Focus {
    None,
    PdfSearch,
    QrText,
    QrWifiSsid,
    QrWifiPass,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CtxAction {
    CopySelection,
    SelectAllPage,
    CopyPageImage,
    Rotate,
    FitWidth,
    FitPage,
    Extract,
    Print,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Tab(Tab),
    // PDF
    PdfSidebarToggle,
    PdfSideTab(SidebarTab),
    PdfOpen,
    PdfTabSelect(usize),
    PdfTabClose(usize),
    PdfFromClipboard,
    PdfViewModeBtn(PdfViewMode),
    PdfToolBtn(PdfTool),
    PdfSaveEdited,
    PdfSaveSig,
    PdfStampDate,
    PdfSetWatermark,
    PdfTogglePageNums,
    PdfCompress(pdf::CompressPreset),
    PdfProtect,
    PdfBookmarkToggle,
    PdfPageUp(usize),
    PdfPageDown(usize),
    PdfPageRot(usize),
    PdfPageDel(usize),
    PdfPageStar(usize),
    PdfOutlineJump(usize),
    PdfAnnRemove(u32, usize),
    PdfGridPick(usize),
    PdfPrevPage,
    PdfNextPage,
    PdfZoomOut,
    PdfZoomReset,
    PdfZoomIn,
    PdfRotate,
    PdfSearchBox,
    PdfSearchRun,
    PdfSearchClear,
    PdfMatchPrev,
    PdfMatchNext,
    PdfPrint,
    PdfMoreToggle,
    PdfSplit,
    PdfMerge,
    PdfThumb(u32),
    PdfSearchJump(usize), // index into pdf_hits
    PdfCtxItem(CtxAction),
    // Scanner
    ScanRefresh,
    ScanDevice(usize),
    ScanAcquire,
    ScanImport,
    ScanClipboard,
    ScanAutoCrop,
    ScanPrev,
    ScanNext,
    ScanDeletePage,
    ScanSavePdf,
    ScanSavePng,
    ScanOcr,
    ScanCopyOcr,
    ScanSaveOcr,
    // Backup
    BkRefresh,
    BkDrive(usize),
    BkPickDest,
    BkFolderToggle(usize),
    BkFolderRemove(usize),
    BkAddFolder,
    BkStart,
    BkCancel,
    BkOpenDest,
    // QR
    QrModeBtn(QrMode),
    QrSecBtn(WifiSec),
    QrFocus(Focus),
    QrTogglePass,
    QrCopyImage,
    QrSavePng,
    QrCopyPayload,
    QrScanFile,
    QrScanClipboard,
    QrScanScreen,
    QrCopyDecoded,
    QrOpenLink,
}

#[derive(Clone, Copy, Debug)]
struct PdfTextSel {
    page: u32,
    anchor: usize,
    focus: usize,
}

impl PdfTextSel {
    fn range(self) -> std::ops::RangeInclusive<usize> {
        self.anchor.min(self.focus)..=self.anchor.max(self.focus)
    }
}

enum Msg {
    PdfOpened(PathBuf, Option<String>, u64, Result<(pdf::PdfMeta, BgraImage, Vec<pdfcopy::OutlineEntry>), String>),
    PdfPageReady(u64, u32, u32, Result<BgraImage, String>),
    PdfThumbReady(u64, u32, Result<BgraImage, String>),
    PdfWordsReady(u64, u32, Result<Vec<pdf::NormWord>, String>),
    PdfSearched(u64, u32, u32, Option<Vec<pdf::NormWord>>, Vec<pdf::PdfSearchHit>),
    PdfSearchDone(u64, Result<(), String>),
    SheetAdded(Result<Arc<img::Sheet>, String>),
    FolderAdded(backup::BackupFolder),
    PdfOpDone(Result<String, String>),
    ScannersListed(Vec<scanner::ScannerInfo>),
    OcrDone(Result<String, String>),
    BackupScanDone(Vec<backup::BackupDrive>, Vec<backup::BackupFolder>),
    BackupTick(backup::BackupProgress),
    QrDecoded(Result<String, String>),
}

/// Rotate a BGRA image clockwise by `steps * 90` degrees (`steps` in 0..=3).
fn rotate_bgra(src: &BgraImage, steps: u8) -> BgraImage {
    let steps = steps % 4;
    if steps == 0 || src.w == 0 || src.h == 0 {
        return src.clone();
    }
    let (sw, sh) = (src.w as usize, src.h as usize);
    let (dw, dh) = if steps % 2 == 1 { (sh, sw) } else { (sw, sh) };
    let mut out = vec![0u32; dw * dh];
    for y in 0..sh {
        let row = y * sw;
        for x in 0..sw {
            let (nx, ny) = match steps {
                1 => (sh - 1 - y, x),
                2 => (sw - 1 - x, sh - 1 - y),
                _ => (y, sw - 1 - x),
            };
            out[ny * dw + nx] = src.px[row + x];
        }
    }
    BgraImage { w: dw as u32, h: dh as u32, px: out }
}

fn wifi_payload_full(ssid: &str, password: &str, sec: WifiSec) -> String {
    let esc = |s: &str| {
        s.replace('\\', r"\\")
            .replace(';', r"\;")
            .replace(',', r"\,")
            .replace(':', r"\:")
            .replace('"', "\\\"")
    };
    match sec {
        WifiSec::Open => format!("WIFI:T:nopass;S:{};;", esc(ssid)),
        WifiSec::Wep => format!("WIFI:T:WEP;S:{};P:{};;", esc(ssid), esc(password)),
        WifiSec::Wpa => qr::wifi_payload(ssid, password, password.is_empty()),
    }
}

fn is_image_ext(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "webp" | "heic"))
}

struct PdfLayout {
    view: Rect,
    /// `(x_rel_to_view, top_y, height, width)` per visual slot in `pdf_order`.
    pages: Vec<(f32, f32, f32, f32)>,
    total_h: f32,
    render_px: u32,
}

impl PdfLayout {
    fn page_rect(&self, slot: u32, scroll: f32) -> Option<Rect> {
        let &(px, py, ph, pw) = self.pages.get(slot as usize)?;
        let sx = self.view.left + px;
        let sy = self.view.top + py - scroll;
        Some(Rect { left: sx, top: sy, right: sx + pw, bottom: sy + ph })
    }
}

fn unmap_point_from_rot(x: f32, y: f32, rot: u8) -> (f32, f32) {
    let x = x.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    match rot % 4 {
        1 => (y, 1.0 - x),
        2 => (1.0 - x, 1.0 - y),
        3 => (1.0 - y, x),
        _ => (x, y),
    }
}

fn map_point_to_rot(x: f32, y: f32, rot: u8) -> (f32, f32) {
    match rot % 4 {
        1 => (1.0 - y, x),
        2 => (1.0 - x, 1.0 - y),
        3 => (y, 1.0 - x),
        _ => (x, y),
    }
}

fn map_box_to_rot(x: f32, y: f32, w: f32, h: f32, rot: u8) -> (f32, f32, f32, f32) {
    match rot % 4 {
        1 => (1.0 - (y + h), x, h, w),
        2 => (1.0 - (x + w), 1.0 - (y + h), w, h),
        3 => (y, 1.0 - (x + w), h, w),
        _ => (x, y, w, h),
    }
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    tab: Tab,
    status: String,
    status_until: Option<Instant>,
    scroll: f32,
    scroll_most: f32,
    hover: Hit,
    hover_pos: (f32, f32),
    cap_hot: Option<CaptionButton>,
    hits: Vec<(Rect, Hit)>,
    tabs_rect: Rect,
    tracking: bool,
    msg_settings: u32,
    rx_list: Vec<Receiver<Msg>>,
    focus: Focus,
    caret_on: bool,
    caret_timer: bool,

    // PDF state
    pdf_gen: u64,
    pdf_meta: Option<pdf::PdfMeta>,
    pdf_page: u32,
    pdf_zoom: ZoomMode,
    pdf_rot: u8,
    pdf_sidebar: bool,
    pdf_side_tab: SidebarTab,
    pdf_side_scroll: f32,
    pdf_side_scroll_most: f32,
    pdf_side_rect: Rect,
    pdf_more_open: bool,
    pdf_ctx: Option<(f32, f32)>,
    pdf_pages: HashMap<u32, (u32, BgraImage)>,
    pdf_rot_pages: HashMap<(u32, u8), (u32, BgraImage)>,
    pdf_thumbs: HashMap<u32, BgraImage>,
    pdf_rot_thumbs: HashMap<(u32, u8), BgraImage>,
    pdf_words: HashMap<u32, Vec<pdf::NormWord>>,
    pdf_ocr_pending: HashSet<u32>,
    pdf_ocr_failed: Option<String>,
    pdf_pending: HashSet<u32>,
    pdf_failed: HashSet<u32>,
    pdf_thumb_pending: HashSet<u32>,
    pdf_stop: Arc<AtomicBool>,
    pdf_search_stop: Arc<AtomicBool>,
    pdf_search_text: String,
    pdf_search_last: String,
    pdf_hits: Vec<pdf::PdfSearchHit>,
    pdf_active_hit: Option<usize>,
    pdf_searching: bool,
    pdf_busy: bool,
    pdf_locked: Option<PathBuf>,
    // PDF text selection, markup/redact, tabs & drag scrollbar
    pdf_tabs: Vec<PdfDocTab>,
    pdf_tab_idx: usize,
    pdf_view_mode: PdfViewMode,
    pdf_tool: PdfTool,
    pdf_order: Vec<(u32, u16)>,
    pdf_outline: Vec<pdfcopy::OutlineEntry>,
    pdf_bookmarks: HashSet<u32>,
    pdf_anns: HashMap<u32, Vec<pdf::PdfAnnotation>>,
    pdf_dirty: bool,
    pdf_watermark: String,
    pdf_page_nums: bool,
    pdf_saved_sig: Vec<(f32, f32)>,
    pdf_draw_slot: Option<usize>,
    pdf_draw_start: (f32, f32),
    pdf_draw_cur: (f32, f32),
    pdf_draw_ink: Vec<(f32, f32)>,
    pdf_sel: Option<PdfTextSel>,
    pdf_dragging_sel: bool,
    pdf_sb_track: Rect,
    pdf_sb_thumb: Rect,
    pdf_dragging_sb: bool,
    pdf_sb_drag_off: f32,

    // Scanner state
    scanners: Vec<scanner::ScannerInfo>,
    scanner_idx: usize,
    scanners_loaded: bool,
    scan_pages: Vec<Arc<img::Sheet>>,
    scan_idx: usize,
    scan_ocr_text: String,
    scan_ocr_busy: bool,

    // Backup state
    bk_loaded: bool,
    bk_scanning: bool,
    bk_drives: Vec<backup::BackupDrive>,
    bk_drive_idx: Option<usize>,
    bk_custom_dest: Option<PathBuf>,
    bk_folders: Vec<backup::BackupFolder>,
    bk_custom_folders: HashSet<PathBuf>,
    bk_scroll: f32,
    bk_scroll_most: f32,
    bk_list_rect: Rect,
    bk_running: bool,
    bk_cancel: Arc<AtomicBool>,
    bk_progress: Option<backup::BackupProgress>,

    // QR state (inline Obsidian form — zero modal popups)
    qr_mode: QrMode,
    qr_ssid: String,
    qr_pass: String,
    qr_show_pass: bool,
    qr_sec: WifiSec,
    qr_text: String,
    qr_payload: String,
    qr_preview: Option<BgraImage>,
    qr_decoded: String,
    qr_busy: bool,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

impl AppState {
    fn set_focus(&mut self, next: Focus) {
        self.focus = next;
        self.caret_on = true;
        if next != Focus::None && !self.caret_timer {
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_CARET, 530, None);
            }
            self.caret_timer = true;
        } else if next == Focus::None && self.caret_timer {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
            }
            self.caret_timer = false;
        }
    }

    fn flash_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_until = Some(Instant::now() + Duration::from_secs(3));
    }

    fn check_status_expiry(&mut self) {
        if let Some(until) = self.status_until {
            if Instant::now() >= until {
                self.status_until = None;
                self.status.clear();
            }
        }
    }

    fn spawn_job(&mut self, f: impl FnOnce() -> Msg + Send + 'static) {
        self.spawn_many(move |tell| tell(f()));
    }

    fn spawn_many(&mut self, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        let (tx, rx) = channel();
        self.rx_list.push(rx);
        let raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            f(&|m| {
                if tx.send(m).is_ok() {
                    // SAFETY: message without pointers; ignored if window is gone.
                    let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_WORKER, WPARAM(0), LPARAM(0)) };
                }
            });
        });
    }

    fn new_search_stop(&mut self) -> Arc<AtomicBool> {
        self.pdf_search_stop.store(true, Ordering::Relaxed);
        self.pdf_searching = false;
        self.pdf_search_stop = Arc::new(AtomicBool::new(false));
        self.pdf_search_stop.clone()
    }

    fn cancel_pdf_workers(&mut self) {
        self.pdf_stop.store(true, Ordering::Relaxed);
        self.pdf_stop = Arc::new(AtomicBool::new(false));
        self.pdf_pending.clear();
        self.pdf_failed.clear();
        self.pdf_thumb_pending.clear();
        self.pdf_ocr_pending.clear();
    }

    fn zoom_label(&self) -> String {
        match self.pdf_zoom {
            ZoomMode::FitWidth => "Fit Width".into(),
            ZoomMode::FitPage => "Fit Page".into(),
            ZoomMode::Custom(p) => format!("{p}%"),
        }
    }

    fn effective_zoom_pct(&self) -> u32 {
        match self.pdf_zoom {
            ZoomMode::Custom(p) => p,
            ZoomMode::FitWidth | ZoomMode::FitPage => 100,
        }
    }

    fn pdf_subbar_h(&self) -> f32 {
        if self.pdf_meta.is_some() || !self.pdf_tabs.is_empty() { 30.0 } else { 0.0 }
    }

    fn pdf_view_rect(&self) -> Rect {
        let top = chrome::TITLE_H + 40.0 + self.pdf_subbar_h();
        let side = if self.pdf_meta.is_some() && self.pdf_sidebar { PDF_SIDEBAR_W } else { 0.0 };
        Rect { left: side, top, right: self.w, bottom: self.h }
    }

    fn slot_source(&self, slot: usize) -> (u32, u8) {
        if let Some(&(src, extra)) = self.pdf_order.get(slot) {
            (src, (self.pdf_rot + ((extra / 90) % 4) as u8) % 4)
        } else {
            (slot as u32, self.pdf_rot % 4)
        }
    }

    fn slot_for_source(&self, src_page: u32) -> usize {
        self.pdf_order
            .iter()
            .position(|&(p, _)| p == src_page)
            .unwrap_or(src_page as usize)
            .min(self.pdf_order.len().saturating_sub(1))
    }

    fn page_pt_size_for(&self, src_page: u32, rot: u8) -> (f32, f32) {
        let (pw, ph) = self
            .pdf_meta
            .as_ref()
            .and_then(|m| m.page_sizes.get(src_page as usize).copied())
            .unwrap_or((595.0, 842.0));
        if rot % 2 == 1 { (ph, pw) } else { (pw, ph) }
    }

    fn page_pt_size(&self, slot: u32) -> (f32, f32) {
        let (src, rot) = self.slot_source(slot as usize);
        self.page_pt_size_for(src, rot)
    }

    fn compute_pdf_layout(&self) -> PdfLayout {
        let view = self.pdf_view_rect();
        let full_vw = (view.right - view.left).max(160.0);
        let vw = (full_vw - PDF_PAD_H * 2.0 - 10.0).max(160.0);
        let vh = (view.bottom - view.top - PDF_PAD_V * 2.0 - 32.0).max(160.0);
        let Some(ref meta) = self.pdf_meta else {
            return PdfLayout { view, pages: Vec::new(), total_h: 0.0, render_px: (vw * self.scale) as u32 };
        };
        let count = if self.pdf_order.is_empty() { meta.page_count as usize } else { self.pdf_order.len() };
        let mut pages = Vec::with_capacity(count);
        let mut y = PDF_PAD_V;
        let mut max_w = 0.0f32;

        match self.pdf_view_mode {
            PdfViewMode::Single => {
                for slot in 0..count {
                    let (pw, ph) = self.page_pt_size(slot as u32);
                    let dw = match self.pdf_zoom {
                        ZoomMode::FitWidth => vw.min(840.0),
                        ZoomMode::FitPage => {
                            let s = (vw / pw).min(vh / ph);
                            (pw * s).max(120.0)
                        }
                        ZoomMode::Custom(pct) => (vw.min(760.0) * (pct as f32 / 100.0)).max(120.0),
                    };
                    let dh = dw * (ph / pw.max(1.0));
                    if dw > max_w {
                        max_w = dw;
                    }
                    let px = ((full_vw - dw) * 0.5).max(PDF_PAD_H);
                    pages.push((px, y, dh, dw));
                    y += dh + PDF_GAP;
                }
            }
            PdfViewMode::TwoPage => {
                let gap = 14.0;
                let half_w = ((vw - gap) * 0.5).max(140.0);
                let mut slot = 0usize;
                while slot < count {
                    let (pw1, ph1) = self.page_pt_size(slot as u32);
                    let dw1 = match self.pdf_zoom {
                        ZoomMode::FitWidth => half_w.min(520.0),
                        ZoomMode::FitPage => {
                            let s = (half_w / pw1).min(vh / ph1);
                            (pw1 * s).max(110.0)
                        }
                        ZoomMode::Custom(pct) => (half_w.min(480.0) * (pct as f32 / 100.0)).max(110.0),
                    };
                    let dh1 = dw1 * (ph1 / pw1.max(1.0));
                    if slot + 1 < count {
                        let (pw2, ph2) = self.page_pt_size((slot + 1) as u32);
                        let dw2 = match self.pdf_zoom {
                            ZoomMode::FitWidth => half_w.min(520.0),
                            ZoomMode::FitPage => {
                                let s = (half_w / pw2).min(vh / ph2);
                                (pw2 * s).max(110.0)
                            }
                            ZoomMode::Custom(pct) => (half_w.min(480.0) * (pct as f32 / 100.0)).max(110.0),
                        };
                        let dh2 = dw2 * (ph2 / pw2.max(1.0));
                        let row_w = dw1 + gap + dw2;
                        let row_h = dh1.max(dh2);
                        let x0 = ((full_vw - row_w) * 0.5).max(PDF_PAD_H);
                        pages.push((x0, y + (row_h - dh1) * 0.5, dh1, dw1));
                        pages.push((x0 + dw1 + gap, y + (row_h - dh2) * 0.5, dh2, dw2));
                        max_w = max_w.max(dw1).max(dw2);
                        y += row_h + PDF_GAP;
                        slot += 2;
                    } else {
                        let x0 = ((full_vw - dw1) * 0.5).max(PDF_PAD_H);
                        pages.push((x0, y, dh1, dw1));
                        max_w = max_w.max(dw1);
                        y += dh1 + PDF_GAP;
                        slot += 1;
                    }
                }
            }
            PdfViewMode::Grid => {
                // Contact Sheet: responsive grid of all pages at once.
                let gap = 16.0;
                let cols = ((vw + gap) / 172.0).floor().clamp(2.0, 6.0) as usize;
                let cell_w = ((vw - gap * (cols - 1) as f32) / cols as f32).clamp(120.0, 210.0);
                let cell_h = (cell_w * 1.28).clamp(152.0, 260.0);
                let row_w = cols as f32 * cell_w + (cols - 1) as f32 * gap;
                let x0 = ((full_vw - row_w) * 0.5).max(PDF_PAD_H);
                for slot in 0..count {
                    let col = slot % cols;
                    let row = slot / cols;
                    let (pw, ph) = self.page_pt_size(slot as u32);
                    let fit = ((cell_w - 14.0) / pw.max(1.0)).min((cell_h - 32.0) / ph.max(1.0));
                    let dw = (pw * fit).max(60.0);
                    let dh = (ph * fit).max(60.0);
                    let cx = x0 + col as f32 * (cell_w + gap) + (cell_w - dw) * 0.5;
                    let cy = PDF_PAD_V + row as f32 * (cell_h + gap) + (cell_h - 22.0 - dh) * 0.5;
                    pages.push((cx, cy, dh, dw));
                    max_w = max_w.max(dw);
                }
                let rows = count.div_ceil(cols);
                y = PDF_PAD_V + rows as f32 * (cell_h + gap);
            }
        }
        let total_h = (y - PDF_GAP + PDF_PAD_V + 48.0).max(0.0);
        let render_px = ((max_w * self.scale).round() as u32).clamp(240, 2800);
        PdfLayout { view, pages, total_h, render_px }
    }

    fn save_active_pdf_tab(&mut self) {
        if let Some(slot) = self.pdf_tabs.get_mut(self.pdf_tab_idx) {
            slot.page = self.pdf_page;
            slot.scroll = self.scroll;
            slot.zoom = self.pdf_zoom;
            slot.view_mode = self.pdf_view_mode;
            slot.rot = self.pdf_rot;
            slot.order = self.pdf_order.clone();
            slot.bookmarks = self.pdf_bookmarks.clone();
            slot.anns = self.pdf_anns.clone();
            slot.outline = self.pdf_outline.clone();
            slot.dirty = self.pdf_dirty;
        }
    }

    fn switch_pdf_tab(&mut self, idx: usize) {
        if idx >= self.pdf_tabs.len() || idx == self.pdf_tab_idx {
            return;
        }
        self.save_active_pdf_tab();
        self.pdf_tab_idx = idx;
        let t = self.pdf_tabs[idx].clone();
        self.open_pdf_internal(t.path, t.password, false);
        self.pdf_page = t.page;
        self.scroll = t.scroll;
        self.pdf_zoom = t.zoom;
        self.pdf_view_mode = t.view_mode;
        self.pdf_rot = t.rot;
        self.pdf_order = t.order;
        self.pdf_bookmarks = t.bookmarks;
        self.pdf_anns = t.anns;
        self.pdf_outline = t.outline;
        self.pdf_dirty = t.dirty;
    }

    fn close_pdf_tab(&mut self, idx: usize) {
        if idx >= self.pdf_tabs.len() {
            return;
        }
        self.pdf_tabs.remove(idx);
        if self.pdf_tabs.is_empty() {
            self.cancel_pdf_workers();
            self.pdf_meta = None;
            self.pdf_order.clear();
            self.pdf_outline.clear();
            self.pdf_bookmarks.clear();
            self.pdf_anns.clear();
            self.pdf_dirty = false;
            self.pdf_pages.clear();
            self.pdf_thumbs.clear();
            self.pdf_words.clear();
            self.pdf_tab_idx = 0;
            return;
        }
        let next = if idx < self.pdf_tab_idx {
            self.pdf_tab_idx - 1
        } else {
            self.pdf_tab_idx.min(self.pdf_tabs.len() - 1)
        };
        self.pdf_tab_idx = usize::MAX;
        self.switch_pdf_tab(next);
    }

    fn open_pdf(&mut self, path: PathBuf, password: Option<String>) {
        // Reuse existing tab if this exact file is already open.
        if let Some(existing) = self.pdf_tabs.iter().position(|t| t.path == path) {
            if self.pdf_meta.is_some() && existing == self.pdf_tab_idx && password.is_none() {
                return;
            }
            if existing != self.pdf_tab_idx {
                self.switch_pdf_tab(existing);
                return;
            }
        }
        if self.pdf_meta.is_some() {
            self.save_active_pdf_tab();
        }
        let title = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "PDF".into());
        self.pdf_tabs.push(PdfDocTab {
            path: path.clone(),
            password: password.clone(),
            title,
            page: 0,
            scroll: 0.0,
            zoom: ZoomMode::FitWidth,
            view_mode: PdfViewMode::Single,
            rot: 0,
            order: Vec::new(),
            bookmarks: HashSet::new(),
            anns: HashMap::new(),
            outline: Vec::new(),
            dirty: false,
        });
        self.pdf_tab_idx = self.pdf_tabs.len() - 1;
        self.open_pdf_internal(path, password, true);
    }

    fn open_pdf_internal(&mut self, path: PathBuf, password: Option<String>, reset_edits: bool) {
        self.new_search_stop();
        self.cancel_pdf_workers();
        self.pdf_gen = self.pdf_gen.wrapping_add(1);
        let gen = self.pdf_gen;
        self.pdf_busy = true;
        self.pdf_more_open = false;
        self.pdf_ctx = None;
        self.pdf_hits.clear();
        self.pdf_active_hit = None;
        self.pdf_search_last.clear();
        self.pdf_sel = None;
        self.pdf_draw_slot = None;
        self.pdf_draw_ink.clear();
        self.pdf_ocr_failed = None;
        self.pdf_side_tab = SidebarTab::Pages;
        if reset_edits {
            self.pdf_zoom = ZoomMode::FitWidth;
            self.pdf_view_mode = PdfViewMode::Single;
            self.pdf_rot = 0;
            self.pdf_order.clear();
            self.pdf_outline.clear();
            self.pdf_bookmarks.clear();
            self.pdf_anns.clear();
            self.pdf_dirty = false;
        }
        self.status_until = None;
        self.status = "Opening PDF...".into();
        let view = self.pdf_view_rect();
        let wide = (((view.right - view.left - PDF_PAD_H * 2.0).min(840.0).max(320.0)) * self.scale).round() as u32;
        let pw_copy = password.clone();
        self.spawn_job(move || {
            let res = pdf::inspect_pdf(&path, password.as_deref()).and_then(|meta| {
                let first = pdf::render_pdf_page(&meta, 0, wide.clamp(560, 1800))?;
                let outline = pdf::extract_outline(&path);
                Ok((meta, first, outline))
            });
            Msg::PdfOpened(path, pw_copy, gen, res)
        });
    }

    fn schedule_pdf_renders(&mut self, layout: &PdfLayout) {
        let Some(meta) = self.pdf_meta.clone() else { return };
        let gen = self.pdf_gen;
        let stop = self.pdf_stop.clone();
        let view_h = (layout.view.bottom - layout.view.top).max(1.0);
        let req_w = layout.render_px.clamp(240, 2400);

        let mut wanted = Vec::new();
        let mut vis_slots: Vec<usize> = Vec::new();
        for (slot, &(_, py, ph, _)) in layout.pages.iter().enumerate() {
            if py + ph >= self.scroll - 140.0 && py <= self.scroll + view_h + 140.0 {
                vis_slots.push(slot);
            }
        }
        let is_grid = self.pdf_view_mode == PdfViewMode::Grid;
        if !is_grid {
            let lo = vis_slots.first().copied().unwrap_or(self.pdf_page as usize).saturating_sub(1);
            let hi = (vis_slots.last().copied().unwrap_or(self.pdf_page as usize) + 2).min(layout.pages.len());
            for slot in lo..hi {
                let (p, _) = self.slot_source(slot);
                let needs = match self.pdf_pages.get(&p) {
                    Some(&(cw, _)) => cw + 140 < req_w || cw > req_w + 520,
                    None => true,
                };
                if needs && !self.pdf_failed.contains(&p) && self.pdf_pending.insert(p) {
                    wanted.push((p, req_w));
                }
            }
            if !wanted.is_empty() {
                let m = meta.clone();
                let s = stop.clone();
                self.spawn_many(move |tell| {
                    pdf::render_pages_batch(&m, &wanted, &s, |pg, tw, res| {
                        tell(Msg::PdfPageReady(gen, pg, tw, res));
                    });
                });
            }

            if self.pdf_ocr_failed.is_none() {
                for &slot in vis_slots.iter().take(2) {
                    let (p, _) = self.slot_source(slot);
                    if !self.pdf_words.contains_key(&p) && self.pdf_ocr_pending.len() < 2 && self.pdf_ocr_pending.insert(p) {
                        if let Some((_, im)) = self.pdf_pages.get(&p).cloned() {
                            self.spawn_job(move || Msg::PdfWordsReady(gen, p, pdf::ocr_words(&im)));
                        } else {
                            let m = meta.clone();
                            self.spawn_job(move || {
                                let res = pdf::render_pdf_page(&m, p, 1250).and_then(|im| pdf::ocr_words(&im));
                                Msg::PdfWordsReady(gen, p, res)
                            });
                        }
                    }
                }
            }
        }

        // Thumbnails batch (also drives Contact Sheet grid!)
        let mut thumbs_todo = Vec::new();
        let thumb_px = ((132.0 * self.scale).round() as u32).clamp(240, 360);
        let max_t = meta.page_count.min(if is_grid { 128 } else { PDF_MAX_THUMBS as u32 });
        for &slot in &vis_slots {
            let (p, _) = self.slot_source(slot);
            if !self.pdf_thumbs.contains_key(&p) && self.pdf_thumb_pending.insert(p) {
                thumbs_todo.push((p, thumb_px));
                if thumbs_todo.len() >= 12 {
                    break;
                }
            }
        }
        if thumbs_todo.len() < 12 {
            for p in 0..max_t {
                if !self.pdf_thumbs.contains_key(&p) && self.pdf_thumb_pending.insert(p) {
                    thumbs_todo.push((p, thumb_px));
                    if thumbs_todo.len() >= 12 {
                        break;
                    }
                }
            }
        }
        if !thumbs_todo.is_empty() {
            let m = meta;
            let s = stop;
            self.spawn_many(move |tell| {
                pdf::render_pages_batch(&m, &thumbs_todo, &s, |pg, _tw, res| {
                    tell(Msg::PdfThumbReady(gen, pg, res));
                });
            });
        }
    }

    fn evict_far_pages(&mut self) {
        if self.pdf_pages.len() <= PDF_MAX_CACHE {
            return;
        }
        let cur = self.pdf_page;
        let mut keys: Vec<u32> = self.pdf_pages.keys().copied().collect();
        keys.sort_by_key(|&k| k.abs_diff(cur));
        for k in keys.into_iter().skip(PDF_MAX_CACHE) {
            self.pdf_pages.remove(&k);
            self.pdf_rot_pages.retain(|&(p, _), _| p != k);
        }
    }

    fn rotated_page_with(&mut self, page: u32, rot: u8) -> Option<BgraImage> {
        let rot = rot % 4;
        if rot == 0 {
            return self.pdf_pages.get(&page).map(|(_, im)| im.clone());
        }
        if let Some((w, im)) = self.pdf_pages.get(&page) {
            if let Some((rw, rim)) = self.pdf_rot_pages.get(&(page, rot)) {
                if rw == w {
                    return Some(rim.clone());
                }
            }
            let rotated = rotate_bgra(im, rot);
            let w_copy = *w;
            self.pdf_rot_pages.insert((page, rot), (w_copy, rotated.clone()));
            return Some(rotated);
        }
        None
    }

    fn rotated_page(&mut self, slot: u32) -> Option<BgraImage> {
        let (src, rot) = self.slot_source(slot as usize);
        self.rotated_page_with(src, rot)
    }

    fn rotated_thumb_with(&mut self, page: u32, rot: u8) -> Option<BgraImage> {
        let rot = rot % 4;
        if rot == 0 {
            return self.pdf_thumbs.get(&page).cloned();
        }
        if let Some(im) = self.pdf_rot_thumbs.get(&(page, rot)) {
            return Some(im.clone());
        }
        let src = self.pdf_thumbs.get(&page)?;
        let rotated = rotate_bgra(src, rot);
        self.pdf_rot_thumbs.insert((page, rot), rotated.clone());
        Some(rotated)
    }

    fn rotated_thumb(&mut self, slot: u32) -> Option<BgraImage> {
        let (src, rot) = self.slot_source(slot as usize);
        self.rotated_thumb_with(src, rot)
    }

    fn jump_to_page(&mut self, slot: u32) {
        let Some(ref meta) = self.pdf_meta else { return };
        let max_slots = if self.pdf_order.is_empty() { meta.page_count } else { self.pdf_order.len() as u32 };
        let target = slot.min(max_slots.saturating_sub(1));
        self.pdf_page = target;
        let layout = self.compute_pdf_layout();
        if let Some(&(_, py, _, _)) = layout.pages.get(target as usize) {
            let max_s = (layout.total_h - (layout.view.bottom - layout.view.top)).max(0.0);
            self.scroll_most = max_s;
            self.scroll = (py - PDF_PAD_V).clamp(0.0, max_s);
        }
        let ty = target as f32 * 168.0;
        let side_h = (self.pdf_side_rect.bottom - self.pdf_side_rect.top - 40.0).max(120.0);
        if ty < self.pdf_side_scroll {
            self.pdf_side_scroll = ty.max(0.0);
        } else if ty + 158.0 > self.pdf_side_scroll + side_h {
            self.pdf_side_scroll = (ty + 168.0 - side_h).clamp(0.0, self.pdf_side_scroll_most);
        }
        let layout = self.compute_pdf_layout();
        self.schedule_pdf_renders(&layout);
    }

    fn jump_to_hit(&mut self, idx: usize) {
        let Some(hit) = self.pdf_hits.get(idx).cloned() else { return };
        self.pdf_active_hit = Some(idx);
        let slot = self.slot_for_source(hit.page_index) as u32;
        self.pdf_page = slot;
        let (_, rot) = self.slot_source(slot as usize);
        let layout = self.compute_pdf_layout();
        if let Some(pr) = layout.page_rect(slot, 0.0) {
            let mut target_y = pr.top - layout.view.top - PDF_PAD_V;
            if let Some(words) = self.pdf_words.get(&hit.page_index) {
                if let Some(w) = words.get(hit.word_start) {
                    let (_, wy, _, wh) = pdf::map_word_rect(w, rot);
                    let ph = pr.bottom - pr.top;
                    let vh = layout.view.bottom - layout.view.top;
                    target_y = (pr.top - layout.view.top) + (wy + wh * 0.5) * ph - vh * 0.42;
                }
            }
            let max_s = (layout.total_h - (layout.view.bottom - layout.view.top)).max(0.0);
            self.scroll_most = max_s;
            self.scroll = target_y.clamp(0.0, max_s);
        }
        let layout = self.compute_pdf_layout();
        self.schedule_pdf_renders(&layout);
    }

    fn step_match(&mut self, dir: i32) {
        if self.pdf_hits.is_empty() {
            return;
        }
        let len = self.pdf_hits.len() as i32;
        let cur = self.pdf_active_hit.map(|i| i as i32).unwrap_or(if dir > 0 { -1 } else { 0 });
        let next = (cur + dir).rem_euclid(len) as usize;
        self.jump_to_hit(next);
    }

    fn sync_page_from_scroll(&mut self, layout: &PdfLayout) {
        if layout.pages.is_empty() {
            return;
        }
        let probe = self.scroll + (layout.view.bottom - layout.view.top) * 0.30;
        let mut best = 0u32;
        for (i, &(_, py, ph, _)) in layout.pages.iter().enumerate() {
            if py <= probe {
                best = i as u32;
            }
            if py + ph >= probe {
                best = i as u32;
                break;
            }
        }
        self.pdf_page = best;
    }

    /// Instant live match update from already-indexed pages as the user types.
    fn update_live_hits(&mut self) {
        let q = self.pdf_search_text.trim().to_string();
        if q.is_empty() {
            self.pdf_hits.clear();
            self.pdf_active_hit = None;
            self.pdf_search_last.clear();
            self.pdf_side_tab = SidebarTab::Pages;
            return;
        }
        let mut pages: Vec<u32> = self.pdf_words.keys().copied().collect();
        pages.sort_unstable();
        let mut hits = Vec::new();
        for p in pages {
            if let Some(words) = self.pdf_words.get(&p) {
                hits.extend(pdf::build_page_hits(p, words, &q));
            }
        }
        self.pdf_hits = hits;
        self.pdf_active_hit = (!self.pdf_hits.is_empty()).then_some(0);
    }

    fn run_pdf_search(&mut self) {
        let q = self.pdf_search_text.trim().to_string();
        if q.is_empty() {
            self.new_search_stop();
            self.pdf_hits.clear();
            self.pdf_active_hit = None;
            self.pdf_search_last.clear();
            self.pdf_side_tab = SidebarTab::Pages;
            self.status.clear();
            return;
        }
        // Pressing Enter again on the same finished query jumps to the next match!
        if !self.pdf_searching && q.eq_ignore_ascii_case(&self.pdf_search_last) && !self.pdf_hits.is_empty() {
            self.step_match(1);
            return;
        }
        let Some(m) = self.pdf_meta.clone() else { return };
        let gen = self.pdf_gen;
        let stop = self.new_search_stop();
        self.pdf_search_last = q.clone();
        self.pdf_searching = true;
        self.pdf_hits.clear();
        self.pdf_active_hit = None;
        self.pdf_sidebar = true;
        self.pdf_side_tab = SidebarTab::Matches;
        self.status_until = None;
        self.status = "Searching...".into();
        let cached = self.pdf_words.clone();
        self.spawn_many(move |tell| {
            let r = pdf::search_pdf_with_words(&m, &q, &cached, |page, new_words, hits| {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                tell(Msg::PdfSearched(gen, page, m.page_count, new_words, hits));
                true
            });
            if !stop.load(Ordering::Relaxed) {
                tell(Msg::PdfSearchDone(gen, r));
            }
        });
    }

    fn word_rect_on_screen(&self, pr: Rect, w: &pdf::NormWord, rot: u8) -> Rect {
        let (rx, ry, rw, rh) = pdf::map_word_rect(w, rot);
        let pw = pr.right - pr.left;
        let ph = pr.bottom - pr.top;
        Rect {
            left: pr.left + rx * pw,
            top: pr.top + ry * ph,
            right: pr.left + (rx + rw) * pw,
            bottom: pr.top + (ry + rh) * ph,
        }
    }

    fn pdf_canvas_point_at(&self, dx: f32, dy: f32) -> Option<(usize, u32, f32, f32)> {
        if self.pdf_view_mode == PdfViewMode::Grid {
            return None;
        }
        let layout = self.compute_pdf_layout();
        if dx < layout.view.left || dx > layout.view.right || dy < layout.view.top || dy > layout.view.bottom {
            return None;
        }
        for slot in 0..layout.pages.len() {
            let Some(pr) = layout.page_rect(slot as u32, self.scroll) else { continue };
            if dx >= pr.left && dx <= pr.right && dy >= pr.top && dy <= pr.bottom {
                let (src, rot) = self.slot_source(slot);
                let pw = (pr.right - pr.left).max(1.0);
                let ph = (pr.bottom - pr.top).max(1.0);
                let rx = ((dx - pr.left) / pw).clamp(0.0, 1.0);
                let ry = ((dy - pr.top) / ph).clamp(0.0, 1.0);
                let (nx, ny) = unmap_point_from_rot(rx, ry, rot);
                return Some((slot, src, nx, ny));
            }
        }
        None
    }

    fn pdf_word_hit_at(&self, dx: f32, dy: f32, allow_nearest: bool) -> Option<(u32, usize)> {
        if self.pdf_view_mode == PdfViewMode::Grid {
            return None;
        }
        let layout = self.compute_pdf_layout();
        if dx < layout.view.left || dx > layout.view.right || dy < layout.view.top || dy > layout.view.bottom {
            return None;
        }
        for slot in 0..layout.pages.len() {
            let Some(pr) = layout.page_rect(slot as u32, self.scroll) else { continue };
            if dx < pr.left - 8.0 || dx > pr.right + 8.0 || dy < pr.top - 4.0 || dy > pr.bottom + 4.0 {
                continue;
            }
            let (src, rot) = self.slot_source(slot);
            let words = self.pdf_words.get(&src)?;
            if words.is_empty() {
                return None;
            }
            let mut best: Option<(usize, f32)> = None;
            for (wi, w) in words.iter().enumerate() {
                let wr = self.word_rect_on_screen(pr, w, rot);
                let m = (wr.bottom - wr.top).max(4.0) * 0.25;
                if dx >= wr.left - m && dx <= wr.right + m && dy >= wr.top - m && dy <= wr.bottom + m {
                    return Some((src, wi));
                }
                if allow_nearest {
                    let fx = (wr.left - dx).max(dx - wr.right).max(0.0);
                    let fy = (wr.top - dy).max(dy - wr.bottom).max(0.0);
                    let score = fy * 4.5 + fx;
                    if best.is_none_or(|(_, bs)| score < bs) {
                        best = Some((wi, score));
                    }
                }
            }
            if allow_nearest {
                return best.map(|(wi, _)| (src, wi));
            }
            return None;
        }
        None
    }

    fn selected_pdf_text(&self) -> String {
        let Some(sel) = self.pdf_sel else { return String::new() };
        let Some(words) = self.pdf_words.get(&sel.page) else { return String::new() };
        let r = sel.range();
        let end = (*r.end() + 1).min(words.len());
        let start = (*r.start()).min(end);
        pdf::join_words(&words[start..end])
    }

    fn copy_selected_pdf_text(&mut self) -> bool {
        let txt = self.selected_pdf_text();
        if txt.is_empty() {
            return false;
        }
        aether_core::clipboard::set_text(self.hwnd, &txt);
        let chars = txt.chars().count();
        self.flash_status(format!("Copied {chars} chars"));
        true
    }

    fn select_all_on_pdf_page(&mut self) {
        let (p, _) = self.slot_source(self.pdf_page as usize);
        if let Some(words) = self.pdf_words.get(&p) {
            if !words.is_empty() {
                self.pdf_sel = Some(PdfTextSel { page: p, anchor: 0, focus: words.len() - 1 });
                self.flash_status(format!("Selected {} words on page {}", words.len(), self.pdf_page + 1));
            }
        }
    }

    fn load_scanners(&mut self, force: bool) {
        if self.scanners_loaded && !force {
            return;
        }
        self.scanners_loaded = true;
        self.status = "Looking for scanners...".into();
        self.spawn_job(|| Msg::ScannersListed(scanner::list_scanners()));
    }

    fn load_backup(&mut self, force: bool) {
        if self.bk_loaded && !force {
            return;
        }
        self.bk_loaded = true;
        self.bk_scanning = true;
        self.status.clear();
        self.spawn_job(|| Msg::BackupScanDone(backup::list_external_drives(), backup::default_personal_folders()));
    }

    fn rebuild_qr(&mut self) {
        let payload = match self.qr_mode {
            QrMode::Text => self.qr_text.clone(),
            QrMode::Wifi => {
                if self.qr_ssid.trim().is_empty() {
                    String::new()
                } else {
                    wifi_payload_full(self.qr_ssid.trim(), &self.qr_pass, self.qr_sec)
                }
            }
        };
        self.qr_payload = payload;
        if self.qr_payload.is_empty() {
            self.qr_preview = None;
            return;
        }
        match qr::encode_qr(&self.qr_payload) {
            Ok(m) => {
                self.qr_preview = Some(m.render_bgra(8));
                if self.status_until.is_none() {
                    self.status.clear();
                }
            }
            Err(e) => {
                self.qr_preview = None;
                self.status = e;
            }
        }
    }

    fn handle_dropped_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if let Some(pdf_path) = paths.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))) {
            self.tab = Tab::Pdf;
            self.open_pdf(pdf_path.clone(), None);
            return;
        }
        let images: Vec<PathBuf> = paths.into_iter().filter(|p| is_image_ext(p)).collect();
        if images.is_empty() {
            return;
        }
        match self.tab {
            Tab::Qr => {
                let p = images[0].clone();
                self.qr_busy = true;
                self.status = "Scanning image...".into();
                self.spawn_job(move || Msg::QrDecoded(img::decode_file_bgra(&p).and_then(|im| qr::decode_qr(&im))));
            }
            Tab::Pdf => {
                self.status = "Converting images to PDF...".into();
                let tmp = std::env::temp_dir().join("AetherRS").join(format!(
                    "pdf-drop-{}.pdf",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs())
                ));
                let mut decoded = Vec::new();
                for p in &images {
                    if let Ok(im) = img::decode_file_bgra(p) {
                        decoded.push(im);
                    }
                }
                if !decoded.is_empty() {
                    if let Some(par) = tmp.parent() {
                        let _ = std::fs::create_dir_all(par);
                    }
                    match pdf::write_images_as_pdf(&decoded, &tmp) {
                        Ok(()) => self.open_pdf(tmp, None),
                        Err(e) => self.flash_status(e),
                    }
                }
            }
            _ => {
                self.tab = Tab::Scanner;
                self.load_scanners(false);
                self.status = "Opening...".into();
                self.spawn_many(move |tell| {
                    for p in images {
                        tell(Msg::SheetAdded(img::decode_file_bgra(&p).and_then(|im| img::Sheet::new(&im)).map(Arc::new)));
                    }
                });
            }
        }
    }

    fn drain_messages(&mut self) {
        let mut arrived = Vec::new();
        self.rx_list.retain(|rx| {
            let mut keep = true;
            loop {
                match rx.try_recv() {
                    Ok(m) => arrived.push(m),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        keep = false;
                        break;
                    }
                }
            }
            keep
        });
        let mut need_schedule = false;
        let mut jump_first_hit = false;
        for m in arrived {
            match m {
                Msg::PdfOpened(path, pw, gen, Ok((meta, bmp, outline))) if gen == self.pdf_gen => {
                    self.pdf_busy = false;
                    self.pdf_pages.clear();
                    self.pdf_rot_pages.clear();
                    self.pdf_thumbs.clear();
                    self.pdf_rot_thumbs.clear();
                    self.pdf_words.clear();
                    self.pdf_ocr_pending.clear();
                    self.pdf_pending.clear();
                    self.pdf_failed.clear();
                    self.pdf_thumb_pending.clear();
                    let w = bmp.w;
                    self.pdf_pages.insert(0, (w, bmp));
                    if self.pdf_order.is_empty() {
                        self.pdf_order = (0..meta.page_count).map(|p| (p, 0)).collect();
                    }
                    if self.pdf_outline.is_empty() {
                        self.pdf_outline = outline;
                    }
                    if let Some(tab) = self.pdf_tabs.get_mut(self.pdf_tab_idx) {
                        tab.path = path;
                        tab.password = pw;
                        tab.order = self.pdf_order.clone();
                        tab.outline = self.pdf_outline.clone();
                    }
                    self.pdf_meta = Some(meta);
                    self.pdf_page = self.pdf_page.min(self.pdf_order.len().saturating_sub(1) as u32);
                    self.pdf_side_scroll = 0.0;
                    self.status.clear();
                    need_schedule = true;
                }
                Msg::PdfOpened(path, _, gen, Err(e)) if gen == self.pdf_gen => {
                    self.pdf_busy = false;
                    if e == pdf::PASSWORD {
                        self.status = "This PDF has a password".into();
                        self.pdf_locked = Some(path);
                    } else {
                        self.status = e;
                    }
                }
                Msg::PdfOpened(..) => {}
                Msg::PdfPageReady(gen, page, tw, Ok(bmp)) if gen == self.pdf_gen => {
                    self.pdf_pending.remove(&page);
                    self.pdf_failed.remove(&page);
                    self.pdf_pages.insert(page, (tw, bmp));
                    self.pdf_rot_pages.retain(|&(p, _), _| p != page);
                    self.evict_far_pages();
                }
                Msg::PdfPageReady(gen, page, _, Err(e)) if gen == self.pdf_gen => {
                    self.pdf_pending.remove(&page);
                    self.pdf_failed.insert(page);
                    crate::log::log(&format!("tools/pdf: render page {} failed: {e}", page + 1));
                }
                Msg::PdfPageReady(..) => {}
                Msg::PdfThumbReady(gen, page, Ok(bmp)) if gen == self.pdf_gen => {
                    self.pdf_thumb_pending.remove(&page);
                    self.pdf_thumbs.insert(page, bmp);
                    self.pdf_rot_thumbs.retain(|&(p, _), _| p != page);
                    need_schedule = true;
                }
                Msg::PdfThumbReady(gen, page, Err(_)) if gen == self.pdf_gen => {
                    self.pdf_thumb_pending.remove(&page);
                }
                Msg::PdfThumbReady(..) => {}
                Msg::PdfWordsReady(gen, page, Ok(words)) if gen == self.pdf_gen => {
                    self.pdf_ocr_pending.remove(&page);
                    self.pdf_words.insert(page, words);
                    if !self.pdf_search_text.trim().is_empty() && !self.pdf_searching {
                        self.update_live_hits();
                    }
                }
                Msg::PdfWordsReady(gen, page, Err(e)) if gen == self.pdf_gen => {
                    self.pdf_ocr_pending.remove(&page);
                    self.pdf_ocr_failed = Some(e);
                }
                Msg::PdfWordsReady(..) => {}
                Msg::PdfSearched(gen, page, all, new_words, hits) if gen == self.pdf_gen && self.pdf_searching => {
                    if let Some(w) = new_words {
                        self.pdf_words.insert(page, w);
                    }
                    let was_empty = self.pdf_hits.is_empty();
                    self.pdf_hits.extend(hits);
                    if was_empty && !self.pdf_hits.is_empty() {
                        jump_first_hit = true;
                    }
                    self.status = format!("Searching page {} of {all} ({} found)", page + 1, self.pdf_hits.len());
                }
                Msg::PdfSearched(..) => {}
                Msg::PdfSearchDone(gen, r) if gen == self.pdf_gen => {
                    self.pdf_searching = false;
                    self.status = match (r, self.pdf_hits.len()) {
                        (Err(e), _) => {
                            self.pdf_ocr_failed = Some(e.clone());
                            e
                        }
                        (_, 0) => "No matches found".into(),
                        (_, 1) => "1 match found".into(),
                        (_, n) => format!("{n} matches found"),
                    };
                    if !self.pdf_hits.is_empty() && self.pdf_active_hit.is_none() {
                        jump_first_hit = true;
                    }
                }
                Msg::PdfSearchDone(..) => {}
                Msg::SheetAdded(Ok(s)) => {
                    self.scan_pages.push(s);
                    self.scan_idx = self.scan_pages.len() - 1;
                    self.status.clear();
                }
                Msg::SheetAdded(Err(e)) => self.status = e,
                Msg::FolderAdded(f) => {
                    if !self.bk_folders.iter().any(|o| o.path == f.path) {
                        self.bk_custom_folders.insert(f.path.clone());
                        self.bk_folders.push(f);
                    }
                }
                Msg::PdfOpDone(r) => self.flash_status(r.unwrap_or_else(|e| e)),
                Msg::ScannersListed(list) => {
                    self.scanners = list;
                    self.scanner_idx = 0;
                    self.status.clear();
                }
                Msg::OcrDone(Ok(text)) => {
                    self.scan_ocr_busy = false;
                    self.scan_ocr_text = text;
                    self.flash_status(if self.scan_ocr_text.is_empty() {
                        "No text was found on this page"
                    } else {
                        "Text extracted"
                    });
                }
                Msg::OcrDone(Err(e)) => {
                    self.scan_ocr_busy = false;
                    self.status = e;
                }
                Msg::BackupScanDone(drives, folders) => {
                    self.bk_scanning = false;
                    self.bk_drives = drives;
                    self.bk_drive_idx = (!self.bk_drives.is_empty()).then_some(0);
                    self.bk_folders = folders;
                    self.status.clear();
                }
                Msg::BackupTick(prog) => {
                    if prog.done {
                        self.bk_running = false;
                        self.status = match &prog.error {
                            Some(e) => e.clone(),
                            None if prog.cancelled => "Stopped. The next backup continues from here".into(),
                            None if prog.failed_files > 0 => "Done, but some files could not be copied".into(),
                            None => "Done. Everything is copied".into(),
                        };
                    }
                    self.bk_progress = Some(prog);
                }
                Msg::QrDecoded(Ok(text)) => {
                    self.qr_busy = false;
                    self.qr_decoded = text;
                    self.flash_status("QR code decoded");
                }
                Msg::QrDecoded(Err(e)) => {
                    self.qr_busy = false;
                    self.status = e;
                }
            }
        }
        if jump_first_hit {
            self.jump_to_hit(0);
        } else if need_schedule {
            let layout = self.compute_pdf_layout();
            self.schedule_pdf_renders(&layout);
        }
    }

    fn active_backup_dest(&self) -> Option<PathBuf> {
        if let Some(ref p) = self.bk_custom_dest {
            return Some(p.clone());
        }
        self.bk_drive_idx.and_then(|i| self.bk_drives.get(i)).map(|d| d.root.clone())
    }

    fn selected_backup_bytes(&self) -> u64 {
        self.bk_folders.iter().filter(|f| f.checked).map(|f| f.bytes).fold(0u64, u64::saturating_add)
    }

    fn desired_cursor(&self, dx: f32, dy: f32) -> PCWSTR {
        let hit = self.hit_at(dx, dy);
        match hit {
            Hit::PdfSearchBox | Hit::QrFocus(_) => IDC_IBEAM,
            Hit::None => {
                if self.tab == Tab::Pdf && self.pdf_meta.is_some() {
                    if self.pdf_tool != PdfTool::Select && self.pdf_canvas_point_at(dx, dy).is_some() {
                        IDC_CROSS
                    } else if self.pdf_word_hit_at(dx, dy, false).is_some() {
                        IDC_IBEAM
                    } else {
                        IDC_ARROW
                    }
                } else {
                    IDC_ARROW
                }
            }
            _ => IDC_HAND,
        }
    }

    fn paint(&mut self, hdc: HDC) {
        self.check_status_expiry();
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn draw_button(&mut self, c: &Canvas, pal: &Palette, f: &Font, r: Rect, label: &str, primary: bool, hit: Hit) {
        let hov = self.hover == hit;
        let on_acc = on_accent(self.accent);
        let bg = if primary {
            if hov {
                Color { r: (self.accent.r * 1.10).min(1.0), g: (self.accent.g * 1.10).min(1.0), b: (self.accent.b * 1.10).min(1.0), a: 1.0 }
            } else {
                self.accent
            }
        } else if hov {
            pal.control_hov
        } else {
            pal.control
        };
        c.fill(r, 7.0, bg);
        if primary {
            c.stroke(r, 7.0, Color { a: if hov { 0.30 } else { 0.16 }, ..on_acc }, 1.0);
        } else {
            c.stroke(r, 7.0, if hov { Color { a: 0.45, ..self.accent } } else { pal.border }, 1.0);
        }
        c.text(label, f, r, if primary { on_acc } else { pal.text });
        self.hits.push((r, hit));
    }

    fn draw_icon_btn(&mut self, c: &Canvas, pal: &Palette, f_ico: &Font, r: Rect, glyph: &str, active: bool, hit: Hit) {
        let hov = self.hover == hit;
        let bg = if active {
            Color { a: if self.dark { if hov { 0.32 } else { 0.24 } } else if hov { 0.24 } else { 0.16 }, ..self.accent }
        } else if hov {
            pal.control_hov
        } else {
            pal.control
        };
        c.fill(r, 7.0, bg);
        c.stroke(
            r,
            7.0,
            if active { self.accent } else if hov { Color { a: 0.45, ..self.accent } } else { pal.border },
            1.0,
        );
        c.text(glyph, f_ico, r, if active { self.accent } else if hov { pal.text } else { pal.sub });
        self.hits.push((r, hit));
    }

    fn draw_status_line(&self, c: &Canvas, pal: &Palette, f: &Font, r: Rect) {
        if self.status.is_empty() {
            return;
        }
        let warn = status_is_warn(&self.status);
        let dot_c = if warn { rgba(239, 146, 72, 1.0) } else { self.accent };
        let cy = (r.top + r.bottom) * 0.5;
        c.circle(r.left + 4.0, cy, 3.0, dot_c);
        c.text(
            crate::lang::keep(&self.status),
            f,
            Rect { left: r.left + 12.0, top: r.top, right: r.right, bottom: r.bottom },
            if warn { dot_c } else { pal.text },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_box(
        &mut self,
        c: &Canvas,
        pal: &Palette,
        f: &Font,
        r: Rect,
        id: &'static str,
        value: &str,
        placeholder: &str,
        focused: bool,
        secret: bool,
        right_pad: f32,
        hit: Hit,
    ) {
        c.fill(r, 8.0, pal.control);
        c.stroke(r, 8.0, if focused { self.accent } else { pal.border }, if focused { 1.4 } else { 1.0 });
        let pad_x = 10.0;
        let inner = Rect { left: r.left + pad_x, top: r.top, right: (r.right - pad_x - right_pad).max(r.left + pad_x + 12.0), bottom: r.bottom };
        let shown: String = if secret { "\u{2022}".repeat(value.chars().count()) } else { value.to_string() };
        c.set_clip(Some(inner));
        if shown.is_empty() {
            c.text(placeholder, f, inner, pal.muted);
            if focused && self.caret_on {
                c.text_cursor(inner.left + 1.0, r.top + 6.0, r.bottom - 6.0);
            }
        } else {
            let (caret_b, sel) = text_edit::view(id, value);
            let slice_disp = |byte_end: usize| -> String {
                let be = byte_end.min(value.len());
                if secret {
                    "\u{2022}".repeat(value[..be].chars().count())
                } else {
                    value[..be].to_string()
                }
            };
            let cx_off = c.text_w(crate::lang::keep(&slice_disp(caret_b)), f);
            let avail_w = (inner.right - inner.left).max(20.0);
            let scroll_x = if focused && cx_off > avail_w - 6.0 { cx_off - avail_w + 6.0 } else { 0.0 };

            // Draw real selection highlight when text is selected (e.g. Ctrl+A / Shift+Arrow)
            if focused && sel.start < sel.end {
                let x0 = c.text_w(crate::lang::keep(&slice_disp(sel.start)), f);
                let x1 = c.text_w(crate::lang::keep(&slice_disp(sel.end)), f);
                let sr = Rect {
                    left: inner.left + x0 - scroll_x,
                    top: r.top + 5.0,
                    right: inner.left + x1 - scroll_x,
                    bottom: r.bottom - 5.0,
                };
                c.fill(sr, 3.0, Color { a: 0.36, ..self.accent });
            }

            let text_r = Rect { left: inner.left - scroll_x, top: inner.top, right: inner.right + scroll_x + 300.0, bottom: inner.bottom };
            c.text(crate::lang::keep(&shown), f, text_r, pal.text);
            if focused && self.caret_on {
                c.text_cursor(inner.left + cx_off - scroll_x + 0.5, r.top + 6.0, r.bottom - 6.0);
            }
        }
        c.set_clip(None);
        self.hits.push((r, hit));
    }

    fn draw_scrollbar(&self, c: &Canvas, pal: &Palette, track: Rect, content_h: f32, scroll: f32) -> Rect {
        let view_h = (track.bottom - track.top).max(1.0);
        if content_h <= view_h + 1.0 {
            return Rect::default();
        }
        let ratio = (view_h / content_h).clamp(0.06, 1.0);
        let th = (view_h * ratio).max(32.0);
        let max_s = (content_h - view_h).max(1.0);
        let frac = (scroll / max_s).clamp(0.0, 1.0);
        let ty = track.top + (view_h - th) * frac;
        let thumb = Rect { left: track.left, top: ty, right: track.right, bottom: ty + th };
        let (hx, hy) = self.hover_pos;
        let dragging = self.pdf_dragging_sb && (track.left - self.pdf_sb_track.left).abs() < 1.0;
        let hot = dragging || (hx >= track.left - 5.0 && hx <= track.right + 4.0 && hy >= track.top && hy <= track.bottom);
        let rad = (track.right - track.left) * 0.5;
        let track_c = if self.dark {
            rgba(255, 255, 255, if hot { 0.08 } else { 0.045 })
        } else {
            rgba(20, 34, 68, if hot { 0.08 } else { 0.045 })
        };
        c.fill(track, rad, track_c);
        let thumb_c = if dragging {
            Color { a: 0.90, ..self.accent }
        } else if hot {
            pal.scroll_hot
        } else {
            pal.scroll_thumb
        };
        c.fill(thumb, rad, thumb_c);
        thumb
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        self.hits.clear();

        let pal = Palette::of(self.dark);
        let f_sec = Font::new("Segoe UI Variable Text", 14.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 400, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_tiny = Font::new("Segoe UI Variable Text", 10.5, 600, true, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 11.5, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 12.5, 400, true, self.scale);

        // Single 38px Header: Icon + Title | Centered Segmented Pill Tabs | Caption Buttons
        chrome::draw_titlebar(
            c, self.hwnd, self.w, self.scale, self.dark, self.accent,
            Some("\u{E90F}"), "Daily Tools", self.cap_hot,
        );
        c.line(0.0, chrome::TITLE_H - 0.5, self.w, chrome::TITLE_H - 0.5, pal.border_soft, 1.0);

        let tabs = [(Tab::Pdf, "PDF"), (Tab::Scanner, "Scan"), (Tab::Backup, "Backup"), (Tab::Qr, "QR Code")];
        let tab_w = 72.0;
        let total_tw = tab_w * tabs.len() as f32 + 6.0;
        let left_min = 148.0;
        let right_max = self.w - chrome::STRIP_W - 12.0;
        let tx0 = ((self.w - total_tw) * 0.5).max(left_min).min((right_max - total_tw).max(left_min));
        let strip_r = Rect { left: tx0, top: 6.0, right: (tx0 + total_tw).min(right_max), bottom: chrome::TITLE_H - 6.0 };
        self.tabs_rect = strip_r;
        if strip_r.right - strip_r.left > 120.0 {
            c.fill(strip_r, 8.0, pal.card);
            c.stroke(strip_r, 8.0, pal.border_soft, 1.0);
            let mut x = strip_r.left + 3.0;
            let iw = ((strip_r.right - strip_r.left - 6.0) / tabs.len() as f32).max(28.0);
            let on_acc = on_accent(self.accent);
            for (tab, lbl) in tabs {
                let r = Rect { left: x, top: strip_r.top + 2.5, right: x + iw, bottom: strip_r.bottom - 2.5 };
                x += iw;
                let active = self.tab == tab;
                let hov = self.hover == Hit::Tab(tab);
                if active {
                    c.fill(r, 6.0, self.accent);
                    c.stroke(r, 6.0, Color { a: 0.22, ..on_acc }, 1.0);
                } else if hov {
                    c.fill(r, 6.0, pal.control_hov);
                }
                c.text(lbl, &f_btn, r, if active { on_acc } else if hov { pal.text } else { pal.sub });
                self.hits.push((r, Hit::Tab(tab)));
            }
        }

        match self.tab {
            Tab::Pdf => self.paint_pdf(c, &pal, &f_sec, &f_body, &f_sub, &f_tiny, &f_btn, &f_ico),
            Tab::Scanner => self.paint_scan(c, &pal, &f_sec, &f_body, &f_sub, &f_btn, &f_ico),
            Tab::Backup => self.paint_backup(c, &pal, &f_sec, &f_body, &f_sub, &f_btn, &f_ico),
            Tab::Qr => self.paint_qr(c, &pal, &f_sec, &f_body, &f_sub, &f_btn, &f_ico),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_pdf(
        &mut self,
        c: &Canvas,
        pal: &Palette,
        _f_sec: &Font,
        f_body: &Font,
        f_sub: &Font,
        f_tiny: &Font,
        f_btn: &Font,
        f_ico: &Font,
    ) {
        let tb_top = chrome::TITLE_H;
        let tb_bot = tb_top + 40.0;
        c.fill(Rect { left: 0.0, top: tb_top, right: self.w, bottom: tb_bot }, 0.0, pal.bar);
        c.line(0.0, tb_bot - 0.5, self.w, tb_bot - 0.5, pal.border_soft, 1.0);

        let by = tb_top + 6.0;
        let bh = 28.0;
        let has_pdf = self.pdf_meta.is_some();

        // Left group: Sidebar toggle + Open
        if has_pdf {
            self.draw_icon_btn(c, pal, f_ico, Rect { left: 12.0, top: by, right: 40.0, bottom: by + bh }, "\u{EA49}", self.pdf_sidebar, Hit::PdfSidebarToggle);
        }
        let open_x = if has_pdf { 46.0 } else { 12.0 };
        let open_w = if self.w >= 760.0 { 72.0 } else { 32.0 };
        let open_r = Rect { left: open_x, top: by, right: open_x + open_w, bottom: by + bh };
        let open_hov = self.hover == Hit::PdfOpen;
        c.fill(open_r, 7.0, if open_hov { pal.control_hov } else { pal.control });
        c.stroke(open_r, 7.0, if open_hov { Color { a: 0.50, ..self.accent } } else { pal.border }, 1.0);
        if open_w > 40.0 {
            c.text("\u{E8E5}", f_ico, Rect { left: open_r.left + 6.0, top: open_r.top, right: open_r.left + 26.0, bottom: open_r.bottom }, self.accent);
            c.text("Open", f_btn, Rect { left: open_r.left + 22.0, top: open_r.top, right: open_r.right - 4.0, bottom: open_r.bottom }, pal.text);
        } else {
            c.text("\u{E8E5}", f_ico, open_r, self.accent);
        }
        self.hits.push((open_r, Hit::PdfOpen));

        // Right group: Search (always visible when PDF open!) + Print + More
        let more_r = Rect { left: self.w - 40.0, top: by, right: self.w - 12.0, bottom: by + bh };
        self.draw_icon_btn(c, pal, f_ico, more_r, "\u{E712}", self.pdf_more_open, Hit::PdfMoreToggle);
        let mut right_edge = more_r.left - 6.0;
        if has_pdf {
            let print_r = Rect { left: right_edge - 28.0, top: by, right: right_edge, bottom: by + bh };
            self.draw_icon_btn(c, pal, f_ico, print_r, "\u{E749}", false, Hit::PdfPrint);
            right_edge = print_r.left - 8.0;

            let has_hits = !self.pdf_hits.is_empty();
            let has_q = !self.pdf_search_text.is_empty();
            let sw = if self.w >= 960.0 {
                if has_hits { 228.0 } else { 188.0 }
            } else if self.w >= 760.0 {
                if has_hits { 182.0 } else { 150.0 }
            } else {
                122.0
            };
            let sr = Rect { left: (right_edge - sw).max(open_r.right + 10.0), top: by, right: right_edge, bottom: by + bh };
            let r_pad = if has_hits { 68.0 } else if has_q { 42.0 } else { 22.0 };
            let q = self.pdf_search_text.clone();
            self.draw_text_box(
                c, pal, f_sub, sr, "pdf_search", &q, "Search PDF...",
                self.focus == Focus::PdfSearch, false, r_pad, Hit::PdfSearchBox,
            );
            let mut rx = sr.right - 24.0;
            let go_r = Rect { left: rx, top: sr.top, right: sr.right, bottom: sr.bottom };
            if self.hover == Hit::PdfSearchRun {
                c.fill(Rect { left: go_r.left + 1.0, top: go_r.top + 3.0, right: go_r.right - 3.0, bottom: go_r.bottom - 3.0 }, 5.0, pal.control_hov);
            }
            c.text("\u{E721}", f_ico, go_r, if self.hover == Hit::PdfSearchRun || self.pdf_searching { self.accent } else { pal.muted });
            self.hits.push((go_r, Hit::PdfSearchRun));
            if has_q {
                rx -= 20.0;
                let clr_r = Rect { left: rx, top: sr.top, right: rx + 20.0, bottom: sr.bottom };
                if self.hover == Hit::PdfSearchClear {
                    c.fill(Rect { left: clr_r.left + 1.0, top: clr_r.top + 4.0, right: clr_r.right - 1.0, bottom: clr_r.bottom - 4.0 }, 4.0, pal.control_hov);
                }
                c.text("\u{E711}", &Font::new("Segoe Fluent Icons", 9.5, 400, true, self.scale), clr_r, if self.hover == Hit::PdfSearchClear { pal.text } else { pal.muted });
                self.hits.push((clr_r, Hit::PdfSearchClear));
            }
            if has_hits && sr.right - sr.left >= 150.0 {
                let nxt_r = Rect { left: rx - 18.0, top: sr.top, right: rx, bottom: sr.bottom };
                let prv_r = Rect { left: nxt_r.left - 18.0, top: sr.top, right: nxt_r.left, bottom: sr.bottom };
                let f_nav = Font::new("Segoe Fluent Icons", 9.0, 400, true, self.scale);
                if self.hover == Hit::PdfMatchPrev {
                    c.fill(Rect { left: prv_r.left + 1.0, top: prv_r.top + 4.0, right: prv_r.right - 1.0, bottom: prv_r.bottom - 4.0 }, 4.0, pal.control_hov);
                }
                if self.hover == Hit::PdfMatchNext {
                    c.fill(Rect { left: nxt_r.left + 1.0, top: nxt_r.top + 4.0, right: nxt_r.right - 1.0, bottom: nxt_r.bottom - 4.0 }, 4.0, pal.control_hov);
                }
                c.text("\u{E76B}", &f_nav, prv_r, if self.hover == Hit::PdfMatchPrev { self.accent } else { pal.sub });
                c.text("\u{E76C}", &f_nav, nxt_r, if self.hover == Hit::PdfMatchNext { self.accent } else { pal.sub });
                self.hits.push((prv_r, Hit::PdfMatchPrev));
                self.hits.push((nxt_r, Hit::PdfMatchNext));
            }
            right_edge = sr.left - 8.0;
        }

        // Center group: guaranteed zero overlap with left & right groups!
        if has_pdf {
            let avail_l = open_r.right + 10.0;
            let avail_r = right_edge;
            let avail = avail_r - avail_l;
            let page_cnt = if self.pdf_order.is_empty() {
                self.pdf_meta.as_ref().map_or(1, |m| m.page_count)
            } else {
                self.pdf_order.len() as u32
            };
            let show_pager = avail >= 286.0;
            let pager_w = if show_pager { 108.0 } else { 0.0 };
            let zoom_w = if avail >= 166.0 { 126.0 } else { 0.0 };
            let rot_w = if avail >= 32.0 { 28.0 } else { 0.0 };
            let gaps = (if show_pager { 6.0 } else { 0.0 }) + (if zoom_w > 0.0 && rot_w > 0.0 { 6.0 } else { 0.0 });
            let total_cw = pager_w + zoom_w + rot_w + gaps;
            let mut cx = avail_l + ((avail - total_cw) * 0.5).max(0.0);

            if show_pager {
                let pr = Rect { left: cx, top: by, right: cx + pager_w, bottom: by + bh };
                c.fill(pr, 7.0, pal.card);
                c.stroke(pr, 7.0, pal.border, 1.0);
                let prev_r = Rect { left: cx, top: by, right: cx + 24.0, bottom: by + bh };
                let num_r = Rect { left: cx + 24.0, top: by, right: cx + pager_w - 24.0, bottom: by + bh };
                let next_r = Rect { left: cx + pager_w - 24.0, top: by, right: cx + pager_w, bottom: by + bh };
                if self.hover == Hit::PdfPrevPage { c.fill(prev_r, 6.0, pal.control_hov); }
                if self.hover == Hit::PdfNextPage { c.fill(next_r, 6.0, pal.control_hov); }
                let f_nav = Font::new("Segoe Fluent Icons", 9.5, 400, true, self.scale);
                c.text("\u{E76B}", &f_nav, prev_r, if self.pdf_page > 0 { pal.text } else { pal.muted });
                c.text(&format!("{} / {}", self.pdf_page + 1, page_cnt), f_btn, num_r, pal.text);
                c.text("\u{E76C}", &f_nav, next_r, if self.pdf_page + 1 < page_cnt { pal.text } else { pal.muted });
                self.hits.push((prev_r, Hit::PdfPrevPage));
                self.hits.push((next_r, Hit::PdfNextPage));
                cx += pager_w + 6.0;
            }
            if zoom_w > 0.0 {
                let z_lbl = self.zoom_label();
                let grp_r = Rect { left: cx, top: by, right: cx + zoom_w, bottom: by + bh };
                c.fill(grp_r, 7.0, pal.card);
                c.stroke(grp_r, 7.0, pal.border, 1.0);
                let out_r = Rect { left: cx, top: by, right: cx + 26.0, bottom: by + bh };
                let mid_r = Rect { left: cx + 26.0, top: by, right: cx + zoom_w - 26.0, bottom: by + bh };
                let in_r = Rect { left: cx + zoom_w - 26.0, top: by, right: cx + zoom_w, bottom: by + bh };
                if self.hover == Hit::PdfZoomOut { c.fill(out_r, 6.0, pal.control_hov); }
                if self.hover == Hit::PdfZoomReset { c.fill(mid_r, 0.0, pal.control_hov); }
                if self.hover == Hit::PdfZoomIn { c.fill(in_r, 6.0, pal.control_hov); }
                c.line(mid_r.left, by + 4.0, mid_r.left, by + bh - 4.0, pal.border_soft, 1.0);
                c.line(in_r.left, by + 4.0, in_r.left, by + bh - 4.0, pal.border_soft, 1.0);
                c.text("\u{E738}", f_ico, out_r, pal.text);
                c.text(&z_lbl, f_btn, mid_r, pal.text);
                c.text("\u{E710}", f_ico, in_r, pal.text);
                self.hits.push((out_r, Hit::PdfZoomOut));
                self.hits.push((mid_r, Hit::PdfZoomReset));
                self.hits.push((in_r, Hit::PdfZoomIn));
                cx += zoom_w + 6.0;
            }
            if rot_w > 0.0 {
                self.draw_icon_btn(c, pal, f_ico, Rect { left: cx, top: by, right: cx + 28.0, bottom: by + bh }, "\u{E7AD}", self.pdf_rot != 0, Hit::PdfRotate);
            }
        }

        // Sub-bar (30px): Multi-Tab Strip | View Modes (1P/2P/Grid) | Markup & Redact Tools | Save
        let sub_h = self.pdf_subbar_h();
        let view_top = tb_bot + sub_h;
        if sub_h > 0.0 {
            let sub_r = Rect { left: 0.0, top: tb_bot, right: self.w, bottom: view_top };
            c.fill(sub_r, 0.0, pal.sidebar);
            c.line(0.0, view_top - 0.5, self.w, view_top - 0.5, pal.border_soft, 1.0);
            let sy = tb_bot + 3.0;
            let sh = 24.0;
            let on_acc = on_accent(self.accent);

            // Right side controls: Save + Markup Tools + View Mode
            let mut rx = self.w - 10.0;
            if has_pdf {
                let save_w = if self.pdf_dirty { 64.0 } else { 52.0 };
                let save_r = Rect { left: rx - save_w, top: sy, right: rx, bottom: sy + sh };
                self.draw_button(c, pal, f_tiny, save_r, if self.pdf_dirty { "Save*" } else { "Save" }, self.pdf_dirty, Hit::PdfSaveEdited);
                rx = save_r.left - 8.0;

                // Markup tools pill: Sel | Hi | Und | Txt | Note | Sign | Redact
                let tools = [
                    (PdfTool::Select, "Sel", 28.0),
                    (PdfTool::Highlight, "Hi", 24.0),
                    (PdfTool::Underline, "Und", 30.0),
                    (PdfTool::Text, "Txt", 28.0),
                    (PdfTool::Note, "Note", 34.0),
                    (PdfTool::Ink, "Sign", 32.0),
                    (PdfTool::Redact, "Redact", 44.0),
                ];
                let tools_w: f32 = tools.iter().map(|t| t.2).sum::<f32>() + 4.0;
                if rx - tools_w >= 260.0 {
                    let tr = Rect { left: rx - tools_w, top: sy, right: rx, bottom: sy + sh };
                    c.fill(tr, 6.0, pal.card);
                    c.stroke(tr, 6.0, pal.border_soft, 1.0);
                    let mut tx = tr.left + 2.0;
                    for (tool, lbl, tw) in tools {
                        let br = Rect { left: tx, top: sy + 2.0, right: tx + tw, bottom: sy + sh - 2.0 };
                        let active = self.pdf_tool == tool;
                        let hov = self.hover == Hit::PdfToolBtn(tool);
                        if active {
                            let bg = if tool == PdfTool::Redact { rgba(220, 38, 38, 0.90) } else { self.accent };
                            c.fill(br, 4.5, bg);
                        } else if hov {
                            c.fill(br, 4.5, pal.control_hov);
                        }
                        let fg = if active {
                            if tool == PdfTool::Redact { rgba(255, 255, 255, 1.0) } else { on_acc }
                        } else if hov {
                            pal.text
                        } else {
                            pal.sub
                        };
                        c.text(lbl, f_tiny, br, fg);
                        self.hits.push((br, Hit::PdfToolBtn(tool)));
                        tx += tw;
                    }
                    rx = tr.left - 8.0;
                }

                // View mode pill: 1P | 2P | Grid
                let modes = [(PdfViewMode::Single, "1P", 28.0), (PdfViewMode::TwoPage, "2P", 28.0), (PdfViewMode::Grid, "Grid", 34.0)];
                let modes_w: f32 = modes.iter().map(|m| m.2).sum::<f32>() + 4.0;
                if rx - modes_w >= 170.0 {
                    let mr = Rect { left: rx - modes_w, top: sy, right: rx, bottom: sy + sh };
                    c.fill(mr, 6.0, pal.card);
                    c.stroke(mr, 6.0, pal.border_soft, 1.0);
                    let mut mx = mr.left + 2.0;
                    for (vm, lbl, mw) in modes {
                        let br = Rect { left: mx, top: sy + 2.0, right: mx + mw, bottom: sy + sh - 2.0 };
                        let active = self.pdf_view_mode == vm;
                        let hov = self.hover == Hit::PdfViewModeBtn(vm);
                        if active {
                            c.fill(br, 4.5, Color { a: if self.dark { 0.28 } else { 0.18 }, ..self.accent });
                            c.stroke(br, 4.5, Color { a: 0.65, ..self.accent }, 1.0);
                        } else if hov {
                            c.fill(br, 4.5, pal.control_hov);
                        }
                        c.text(lbl, f_tiny, br, if active || hov { pal.text } else { pal.sub });
                        self.hits.push((br, Hit::PdfViewModeBtn(vm)));
                        mx += mw;
                    }
                    rx = mr.left - 8.0;
                }
            }

            // Left side: Open PDF document tabs + (+) + Clip
            let mut tx = 10.0;
            let tabs_limit = (rx - 66.0).max(120.0);
            let tab_cnt = self.pdf_tabs.len();
            if tab_cnt > 0 {
                let per_w = ((tabs_limit - tx) / tab_cnt as f32 - 4.0).clamp(64.0, 148.0);
                let f_x = Font::new("Segoe Fluent Icons", 8.0, 400, true, self.scale);
                let tabs_snap: Vec<(String, bool)> = self.pdf_tabs.iter().enumerate().map(|(i, t)| {
                    let dirty = if i == self.pdf_tab_idx { self.pdf_dirty } else { t.dirty };
                    (t.title.clone(), dirty)
                }).collect();
                for (i, (title, dirty)) in tabs_snap.into_iter().enumerate() {
                    if tx + 54.0 > tabs_limit {
                        break;
                    }
                    let tw = per_w.min(tabs_limit - tx);
                    let tr = Rect { left: tx, top: sy, right: tx + tw, bottom: sy + sh };
                    let active = i == self.pdf_tab_idx;
                    let hov = self.hover == Hit::PdfTabSelect(i);
                    c.fill(tr, 6.0, if active { pal.card } else if hov { pal.control_hov } else { pal.sub_card });
                    c.stroke(tr, 6.0, if active { Color { a: 0.65, ..self.accent } } else { pal.border_soft }, 1.0);
                    let shown = if dirty { format!("* {title}") } else { title };
                    c.set_clip(Some(Rect { left: tr.left + 7.0, top: tr.top, right: tr.right - 20.0, bottom: tr.bottom }));
                    c.text(crate::lang::keep(&shown), f_sub, Rect { left: tr.left + 7.0, top: tr.top, right: tr.right + 80.0, bottom: tr.bottom }, if active { pal.text } else { pal.sub });
                    c.set_clip(None);
                    self.hits.push((tr, Hit::PdfTabSelect(i)));
                    let cr = Rect { left: tr.right - 18.0, top: tr.top + 3.0, right: tr.right - 2.0, bottom: tr.bottom - 3.0 };
                    if self.hover == Hit::PdfTabClose(i) {
                        c.fill(cr, 4.0, pal.control_hov);
                    }
                    c.text("\u{E711}", &f_x, cr, if self.hover == Hit::PdfTabClose(i) { pal.text } else { pal.muted });
                    self.hits.push((cr, Hit::PdfTabClose(i)));
                    tx += tw + 4.0;
                }
            }
            let plus_r = Rect { left: tx, top: sy, right: tx + 24.0, bottom: sy + sh };
            self.draw_button(c, pal, f_tiny, plus_r, "+", false, Hit::PdfOpen);
            let clip_r = Rect { left: plus_r.right + 4.0, top: sy, right: plus_r.right + 42.0, bottom: sy + sh };
            if clip_r.right <= rx {
                self.draw_button(c, pal, f_tiny, clip_r, "Clip", false, Hit::PdfFromClipboard);
            }
        }

        let layout = self.compute_pdf_layout();

        // Empty State
        let Some(meta) = self.pdf_meta.clone() else {
            c.fill(Rect { left: 0.0, top: view_top, right: self.w, bottom: self.h }, 0.0, pal.well);
            let cw = 448.0f32.min(self.w - 48.0);
            let ch = 252.0;
            let card_r = Rect {
                left: (self.w - cw) * 0.5,
                top: view_top + ((self.h - view_top) - ch) * 0.44,
                right: (self.w + cw) * 0.5,
                bottom: view_top + ((self.h - view_top) + ch) * 0.44,
            };
            chrome::draw_card(c, card_r, 14.0, self.dark, pal.card, pal.border);
            let icon_box = Rect { left: card_r.left + cw * 0.5 - 26.0, top: card_r.top + 26.0, right: card_r.left + cw * 0.5 + 26.0, bottom: card_r.top + 78.0 };
            c.fill(icon_box, 13.0, Color { a: if self.dark { 0.22 } else { 0.14 }, ..self.accent });
            c.text("\u{EA90}", &Font::new("Segoe Fluent Icons", 24.0, 400, true, self.scale), icon_box, self.accent);
            c.text(
                if self.pdf_busy { "Opening PDF..." } else { "Open or Drop a PDF or Images" },
                &Font::new("Segoe UI Variable Text", 15.0, 600, true, self.scale),
                Rect { left: card_r.left + 16.0, top: icon_box.bottom + 12.0, right: card_r.right - 16.0, bottom: icon_box.bottom + 34.0 },
                pal.text,
            );
            c.text(
                if self.status.is_empty() { "Annotate, permanently redact, reorder, compress, encrypt, or merge" } else { crate::lang::keep(&self.status) },
                &Font::new("Segoe UI Variable Text", 11.5, 400, true, self.scale),
                Rect { left: card_r.left + 18.0, top: icon_box.bottom + 34.0, right: card_r.right - 18.0, bottom: icon_box.bottom + 56.0 },
                pal.sub,
            );
            let bw = ((cw - 52.0) / 3.0).clamp(96.0, 128.0);
            let total_bw = bw * 3.0 + 16.0;
            let bx0 = card_r.left + (cw - total_bw) * 0.5;
            let by0 = card_r.bottom - 72.0;
            self.draw_button(c, pal, f_btn, Rect { left: bx0, top: by0, right: bx0 + bw, bottom: by0 + 34.0 }, "Open PDF", true, Hit::PdfOpen);
            self.draw_button(c, pal, f_btn, Rect { left: bx0 + bw + 8.0, top: by0, right: bx0 + bw * 2.0 + 8.0, bottom: by0 + 34.0 }, "Clipboard", false, Hit::PdfFromClipboard);
            self.draw_button(c, pal, f_btn, Rect { left: bx0 + bw * 2.0 + 16.0, top: by0, right: bx0 + total_bw, bottom: by0 + 34.0 }, "Merge PDFs", false, Hit::PdfMerge);
            c.line(card_r.left + 20.0, card_r.bottom - 28.0, card_r.right - 20.0, card_r.bottom - 28.0, pal.border_soft, 1.0);
            c.text(
                "Ctrl+O Open  ·  Ctrl+N Clipboard  ·  Ctrl+F Search  ·  Ctrl+S Save",
                &Font::new("Segoe UI Variable Text", 10.5, 400, true, self.scale),
                Rect { left: card_r.left + 12.0, top: card_r.bottom - 24.0, right: card_r.right - 12.0, bottom: card_r.bottom - 6.0 },
                pal.muted,
            );
            self.paint_pdf_more_menu(c, pal, f_body, more_r, false);
            return;
        };

        let page_cnt = if self.pdf_order.is_empty() { meta.page_count } else { self.pdf_order.len() as u32 };

        // Collapsible Left Sidebar: Pages (with Reorder/Rotate/Bookmark/Delete) | Outline (TOC) | Marks | Hits
        if self.pdf_sidebar {
            let sr = Rect { left: 0.0, top: view_top, right: PDF_SIDEBAR_W, bottom: self.h };
            self.pdf_side_rect = sr;
            c.fill(sr, 0.0, pal.sidebar);
            c.line(sr.right - 0.5, sr.top, sr.right - 0.5, sr.bottom, pal.border_soft, 1.0);

            let mut list_top = sr.top + 8.0;
            let sw_r = Rect { left: 6.0, top: list_top, right: sr.right - 6.0, bottom: list_top + 24.0 };
            c.fill(sw_r, 6.0, pal.card);
            c.stroke(sw_r, 6.0, pal.border_soft, 1.0);
            let side_tabs = [
                (SidebarTab::Pages, "Pg"),
                (SidebarTab::Outline, "TOC"),
                (SidebarTab::Marks, "Mk"),
                (SidebarTab::Matches, "Hit"),
            ];
            let tw = (sw_r.right - sw_r.left - 4.0) / side_tabs.len() as f32;
            let act_bg = Color { a: if self.dark { 0.24 } else { 0.16 }, ..self.accent };
            let act_bd = Color { a: 0.65, ..self.accent };
            for (ti, (st_tab, lbl)) in side_tabs.into_iter().enumerate() {
                let r = Rect {
                    left: sw_r.left + 2.0 + ti as f32 * tw,
                    top: sw_r.top + 2.0,
                    right: sw_r.left + 2.0 + (ti + 1) as f32 * tw,
                    bottom: sw_r.bottom - 2.0,
                };
                let active = self.pdf_side_tab == st_tab;
                let hov = self.hover == Hit::PdfSideTab(st_tab);
                if active {
                    c.fill(r, 4.5, act_bg);
                    c.stroke(r, 4.5, act_bd, 1.0);
                } else if hov {
                    c.fill(r, 4.5, pal.control_hov);
                }
                c.text(lbl, f_tiny, r, if active || hov { pal.text } else { pal.sub });
                self.hits.push((r, Hit::PdfSideTab(st_tab)));
            }
            list_top += 30.0;
            c.line(8.0, list_top - 2.0, sr.right - 8.0, list_top - 2.0, pal.border_soft, 1.0);

            let clip_r = Rect { left: 0.0, top: list_top, right: sr.right - 1.0, bottom: sr.bottom };
            c.set_clip(Some(clip_r));
            let content_h = match self.pdf_side_tab {
                SidebarTab::Matches => {
                    if self.pdf_hits.is_empty() && !self.pdf_searching {
                        c.text("Press Ctrl+F to search", f_sub, Rect { left: 10.0, top: list_top + 14.0, right: sr.right - 10.0, bottom: list_top + 36.0 }, pal.muted);
                        0.0
                    } else {
                        let total_mh = self.pdf_hits.len() as f32 * 58.0 + 12.0;
                        self.pdf_side_scroll_most = (total_mh - (clip_r.bottom - clip_r.top)).max(0.0);
                        self.pdf_side_scroll = self.pdf_side_scroll.clamp(0.0, self.pdf_side_scroll_most);
                        let mut hy = list_top + 4.0 - self.pdf_side_scroll;
                        let hits_snap = self.pdf_hits.clone();
                        for (hi, hit) in hits_snap.into_iter().enumerate() {
                            let rr = Rect { left: 8.0, top: hy, right: sr.right - 10.0, bottom: hy + 52.0 };
                            if rr.bottom >= clip_r.top && rr.top <= clip_r.bottom {
                                let active = self.pdf_active_hit == Some(hi);
                                let hov = self.hover == Hit::PdfSearchJump(hi);
                                c.fill(rr, 7.0, if active { act_bg } else if hov { pal.control_hov } else { pal.card });
                                c.stroke(rr, 7.0, if active { self.accent } else { pal.border_soft }, if active { 1.4 } else { 1.0 });
                                if active {
                                    c.fill(Rect { left: rr.left + 1.0, top: rr.top + 8.0, right: rr.left + 4.0, bottom: rr.bottom - 8.0 }, 1.5, self.accent);
                                }
                                let disp_pg = self.slot_for_source(hit.page_index) + 1;
                                c.text(&format!("Page {disp_pg}"), f_tiny, Rect { left: rr.left + 9.0, top: rr.top + 5.0, right: rr.right - 8.0, bottom: rr.top + 20.0 }, self.accent);
                                c.text(crate::lang::keep(&hit.snippet), f_sub, Rect { left: rr.left + 9.0, top: rr.top + 22.0, right: rr.right - 8.0, bottom: rr.bottom - 6.0 }, pal.sub);
                                self.hits.push((rr, Hit::PdfSearchJump(hi)));
                            }
                            hy += 58.0;
                        }
                        total_mh
                    }
                }
                SidebarTab::Outline => {
                    if self.pdf_outline.is_empty() {
                        wrapped(c, "No table of contents in this PDF.", f_sub, Rect { left: 10.0, top: list_top + 14.0, right: sr.right - 10.0, bottom: list_top + 60.0 }, pal.muted);
                        0.0
                    } else {
                        let total_oh = self.pdf_outline.len() as f32 * 30.0 + 12.0;
                        self.pdf_side_scroll_most = (total_oh - (clip_r.bottom - clip_r.top)).max(0.0);
                        self.pdf_side_scroll = self.pdf_side_scroll.clamp(0.0, self.pdf_side_scroll_most);
                        let mut oy = list_top + 4.0 - self.pdf_side_scroll;
                        let out_snap = self.pdf_outline.clone();
                        for (oi, ent) in out_snap.into_iter().enumerate() {
                            let rr = Rect { left: 8.0, top: oy, right: sr.right - 10.0, bottom: oy + 26.0 };
                            if rr.bottom >= clip_r.top && rr.top <= clip_r.bottom {
                                let hov = self.hover == Hit::PdfOutlineJump(oi);
                                if hov { c.fill(rr, 6.0, pal.control_hov); }
                                let indent = (ent.depth.min(3) as f32) * 10.0;
                                c.text(crate::lang::keep(&ent.title), f_sub, Rect { left: rr.left + 6.0 + indent, top: rr.top, right: rr.right - 22.0, bottom: rr.bottom }, if hov { pal.text } else { pal.sub });
                                c.text(&format!("{}", self.slot_for_source(ent.page as u32) + 1), f_tiny, Rect { left: rr.right - 22.0, top: rr.top, right: rr.right - 4.0, bottom: rr.bottom }, pal.muted);
                                self.hits.push((rr, Hit::PdfOutlineJump(oi)));
                            }
                            oy += 30.0;
                        }
                        total_oh
                    }
                }
                SidebarTab::Marks => {
                    let mut bms: Vec<u32> = self.pdf_bookmarks.iter().copied().collect();
                    bms.sort_unstable();
                    let mut ann_rows: Vec<(u32, usize, String)> = Vec::new();
                    for slot in 0..page_cnt as usize {
                        let (src, _) = self.slot_source(slot);
                        if let Some(list) = self.pdf_anns.get(&src) {
                            for (ai, a) in list.iter().enumerate() {
                                let lbl = match a {
                                    pdf::PdfAnnotation::Highlight { .. } => format!("P{} Highlight", slot + 1),
                                    pdf::PdfAnnotation::Underline { .. } => format!("P{} Underline", slot + 1),
                                    pdf::PdfAnnotation::Note { text, .. } => format!("P{} Note: {text}", slot + 1),
                                    pdf::PdfAnnotation::Text { text, .. } => format!("P{} Text: {text}", slot + 1),
                                    pdf::PdfAnnotation::Ink { .. } => format!("P{} Signature", slot + 1),
                                    pdf::PdfAnnotation::Redact { .. } => format!("P{} Redact", slot + 1),
                                };
                                ann_rows.push((src, ai, lbl));
                            }
                        }
                    }
                    if bms.is_empty() && ann_rows.is_empty() {
                        wrapped(c, "Use ★ to bookmark pages or Hi / Note / Redact tools to annotate.", f_sub, Rect { left: 10.0, top: list_top + 14.0, right: sr.right - 10.0, bottom: list_top + 78.0 }, pal.muted);
                        0.0
                    } else {
                        let rows_cnt = bms.len() + ann_rows.len() + 2;
                        let total_h = rows_cnt as f32 * 30.0 + 16.0;
                        self.pdf_side_scroll_most = (total_h - (clip_r.bottom - clip_r.top)).max(0.0);
                        self.pdf_side_scroll = self.pdf_side_scroll.clamp(0.0, self.pdf_side_scroll_most);
                        let mut my = list_top + 4.0 - self.pdf_side_scroll;
                        if !bms.is_empty() {
                            c.text("BOOKMARKS", f_tiny, Rect { left: 10.0, top: my, right: sr.right - 10.0, bottom: my + 18.0 }, pal.muted);
                            my += 20.0;
                            for src_pg in bms {
                                let slot = self.slot_for_source(src_pg) as u32;
                                let rr = Rect { left: 8.0, top: my, right: sr.right - 10.0, bottom: my + 26.0 };
                                if rr.bottom >= clip_r.top && rr.top <= clip_r.bottom {
                                    let hov = self.hover == Hit::PdfThumb(slot);
                                    c.fill(rr, 6.0, if hov { pal.control_hov } else { pal.card });
                                    c.stroke(rr, 6.0, pal.border_soft, 1.0);
                                    c.text(&format!("★  Page {}", slot + 1), f_sub, Rect { left: rr.left + 8.0, top: rr.top, right: rr.right - 8.0, bottom: rr.bottom }, pal.text);
                                    self.hits.push((rr, Hit::PdfThumb(slot)));
                                }
                                my += 30.0;
                            }
                        }
                        if !ann_rows.is_empty() {
                            c.text("ANNOTATIONS", f_tiny, Rect { left: 10.0, top: my + 4.0, right: sr.right - 10.0, bottom: my + 22.0 }, pal.muted);
                            my += 24.0;
                            for (src_pg, ai, lbl) in ann_rows {
                                let rr = Rect { left: 8.0, top: my, right: sr.right - 10.0, bottom: my + 26.0 };
                                if rr.bottom >= clip_r.top && rr.top <= clip_r.bottom {
                                    c.fill(rr, 6.0, pal.card);
                                    c.stroke(rr, 6.0, pal.border_soft, 1.0);
                                    c.text(crate::lang::keep(&lbl), f_sub, Rect { left: rr.left + 8.0, top: rr.top, right: rr.right - 22.0, bottom: rr.bottom }, pal.sub);
                                    let rm = Rect { left: rr.right - 20.0, top: rr.top + 2.0, right: rr.right - 2.0, bottom: rr.bottom - 2.0 };
                                    if self.hover == Hit::PdfAnnRemove(src_pg, ai) { c.fill(rm, 4.0, pal.control_hov); }
                                    c.text("×", f_tiny, rm, if self.hover == Hit::PdfAnnRemove(src_pg, ai) { rgba(239, 68, 68, 1.0) } else { pal.muted });
                                    self.hits.push((rm, Hit::PdfAnnRemove(src_pg, ai)));
                                }
                                my += 30.0;
                            }
                        }
                        total_h
                    }
                }
                SidebarTab::Pages => {
                    let item_h = 166.0;
                    let total_th = page_cnt as f32 * item_h + 12.0;
                    self.pdf_side_scroll_most = (total_th - (clip_r.bottom - clip_r.top)).max(0.0);
                    self.pdf_side_scroll = self.pdf_side_scroll.clamp(0.0, self.pdf_side_scroll_most);
                    let on_acc = on_accent(self.accent);
                    let f_mini = Font::new("Segoe UI Variable Text", 9.5, 600, true, self.scale);
                    for i in 0..page_cnt {
                        let ty = list_top + 6.0 + i as f32 * item_h - self.pdf_side_scroll;
                        if ty + item_h < clip_r.top || ty > clip_r.bottom {
                            continue;
                        }
                        let (src, _) = self.slot_source(i as usize);
                        let (pw, ph) = self.page_pt_size(i);
                        let fit = (94.0 / pw).min(112.0 / ph);
                        let (tw, th) = ((pw * fit).max(46.0), (ph * fit).max(46.0));
                        let tx = (sr.right - tw) * 0.5;
                        let box_r = Rect { left: tx, top: ty, right: tx + tw, bottom: ty + th };
                        let active = i == self.pdf_page;
                        let starred = self.pdf_bookmarks.contains(&src);
                        let hov = self.hover == Hit::PdfThumb(i);
                        let click_r = Rect { left: 8.0, top: ty - 4.0, right: sr.right - 10.0, bottom: ty + th + 42.0 };
                        if active {
                            c.fill(click_r, 8.0, Color { a: if self.dark { 0.14 } else { 0.09 }, ..self.accent });
                            c.fill(Rect { left: 3.0, top: ty + 14.0, right: 6.0, bottom: ty + th - 6.0 }, 1.5, self.accent);
                        } else if hov {
                            c.fill(click_r, 8.0, pal.control_hov);
                        }
                        if let Some(im) = self.rotated_thumb(i) {
                            c.image(&im.px, im.w as i32, im.h as i32, box_r, false, true);
                        } else {
                            c.fill(box_r, 4.0, if self.dark { rgba(35, 32, 58, 1.0) } else { rgba(242, 246, 254, 1.0) });
                            c.text(&format!("{}", i + 1), f_sub, box_r, pal.muted);
                        }
                        c.stroke(
                            Rect { left: box_r.left - 2.0, top: box_r.top - 2.0, right: box_r.right + 2.0, bottom: box_r.bottom + 2.0 },
                            5.0,
                            if active { self.accent } else if hov { pal.sub } else { pal.border_soft },
                            if active { 2.0 } else { 1.0 },
                        );
                        let badge_lbl = if starred { format!("★ {}", i + 1) } else { format!("{}", i + 1) };
                        let badge_r = Rect { left: (sr.right - 40.0) * 0.5, top: box_r.bottom + 4.0, right: (sr.right + 40.0) * 0.5, bottom: box_r.bottom + 20.0 };
                        if active { c.fill(badge_r, 8.0, self.accent); }
                        c.text(&badge_lbl, f_tiny, badge_r, if active { on_acc } else if starred { rgba(250, 204, 21, 1.0) } else if hov { pal.text } else { pal.sub });
                        self.hits.push((click_r, Hit::PdfThumb(i)));

                        // Per-page management bar: ↑ ↓ ↻ ★ ×
                        let ay = box_r.bottom + 22.0;
                        let slot_i = i as usize;
                        let actions = [
                            ("↑", Hit::PdfPageUp(slot_i)),
                            ("↓", Hit::PdfPageDown(slot_i)),
                            ("↻", Hit::PdfPageRot(slot_i)),
                            ("★", Hit::PdfPageStar(slot_i)),
                            ("×", Hit::PdfPageDel(slot_i)),
                        ];
                        let bw = 22.0;
                        let ax0 = (sr.right - bw * actions.len() as f32) * 0.5;
                        for (ai, (sym, ahit)) in actions.into_iter().enumerate() {
                            let ar = Rect { left: ax0 + ai as f32 * bw, top: ay, right: ax0 + (ai + 1) as f32 * bw - 2.0, bottom: ay + 16.0 };
                            let ahov = self.hover == ahit;
                            if ahov { c.fill(ar, 4.0, pal.control_hov); }
                            let col = if ahit == Hit::PdfPageStar(slot_i) && starred {
                                rgba(250, 204, 21, 1.0)
                            } else if ahit == Hit::PdfPageDel(slot_i) && ahov {
                                rgba(239, 68, 68, 1.0)
                            } else if ahov {
                                pal.text
                            } else {
                                pal.muted
                            };
                            c.text(sym, &f_mini, ar, col);
                            self.hits.push((ar, ahit));
                        }
                    }
                    total_th
                }
            };
            c.set_clip(None);
            let side_track = Rect { left: sr.right - 7.5, top: list_top + 4.0, right: sr.right - 2.0, bottom: sr.bottom - 4.0 };
            let _ = self.draw_scrollbar(c, pal, side_track, content_h, self.pdf_side_scroll);
        }

        // Document Well (Single / Two-Page Book / Contact Sheet Grid + Markup & Permanent Redaction Overlay)
        let view = layout.view;
        let view_h = (view.bottom - view.top).max(1.0);
        let view_w = (view.right - view.left).max(1.0);
        self.scroll_most = (layout.total_h - view_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.scroll_most);
        if self.pdf_view_mode != PdfViewMode::Grid {
            self.sync_page_from_scroll(&layout);
        }
        self.schedule_pdf_renders(&layout);

        c.fill(view, 0.0, pal.well);
        c.set_clip(Some(view));
        let is_grid = self.pdf_view_mode == PdfViewMode::Grid;
        for slot in 0..layout.pages.len() {
            let p = slot as u32;
            let Some(page_r) = layout.page_rect(p, self.scroll) else { continue };
            if page_r.bottom < view.top - 40.0 || page_r.top > view.bottom + 40.0 {
                continue;
            }
            let (src, rot) = self.slot_source(slot);

            if is_grid {
                let card_r = Rect { left: page_r.left - 8.0, top: page_r.top - 8.0, right: page_r.right + 8.0, bottom: page_r.bottom + 26.0 };
                let active = p == self.pdf_page;
                let hov = self.hover == Hit::PdfGridPick(slot);
                c.fill(card_r, 8.0, if active { Color { a: if self.dark { 0.18 } else { 0.11 }, ..self.accent } } else if hov { pal.control_hov } else { pal.card });
                c.stroke(card_r, 8.0, if active { self.accent } else if hov { pal.sub } else { pal.border_soft }, if active { 1.8 } else { 1.0 });
                if let Some(im) = self.rotated_thumb(p).or_else(|| self.rotated_page(p)) {
                    c.image(&im.px, im.w as i32, im.h as i32, page_r, false, true);
                } else {
                    c.fill(page_r, 4.0, pal.sub_card);
                    c.text(&format!("{}", slot + 1), f_sub, page_r, pal.muted);
                }
                let starred = self.pdf_bookmarks.contains(&src);
                let lbl = if starred { format!("★ Page {}", slot + 1) } else { format!("Page {}", slot + 1) };
                c.text(&lbl, f_tiny, Rect { left: card_r.left, top: page_r.bottom + 4.0, right: card_r.right, bottom: card_r.bottom - 2.0 }, if active { self.accent } else { pal.sub });
                self.hits.push((card_r, Hit::PdfGridPick(slot)));
                continue;
            }

            let sh_a = if self.dark { 0.42 } else { 0.14 };
            c.fill(Rect { left: page_r.left - 3.0, top: page_r.top + 8.0, right: page_r.right + 3.0, bottom: page_r.bottom + 14.0 }, 7.0, rgba(0, 0, 0, sh_a * 0.45));
            c.fill(Rect { left: page_r.left - 1.0, top: page_r.top + 4.0, right: page_r.right + 1.0, bottom: page_r.bottom + 7.0 }, 5.0, rgba(0, 0, 0, sh_a));

            if let Some(im) = self.rotated_page(p) {
                c.image(&im.px, im.w as i32, im.h as i32, page_r, false, true);
            } else if let Some(th) = self.rotated_thumb(p) {
                c.image(&th.px, th.w as i32, th.h as i32, page_r, false, true);
            } else if self.pdf_failed.contains(&src) {
                c.fill(page_r, 4.0, pal.card);
                c.text(&format!("Page {} could not be drawn", slot + 1), f_body, page_r, pal.muted);
            } else {
                c.fill(page_r, 4.0, pal.card);
                c.text(&format!("Page {}…", slot + 1), f_body, page_r, pal.muted);
            }
            c.stroke(page_r, 3.0, pal.border_soft, 1.0);

            let pw = page_r.right - page_r.left;
            let ph = page_r.bottom - page_r.top;

            // Render saved annotations & permanent redactions on this page
            if let Some(anns) = self.pdf_anns.get(&src) {
                for ann in anns {
                    match ann {
                        pdf::PdfAnnotation::Highlight { x, y, w, h, .. } => {
                            let (rx, ry, rw, rh) = map_box_to_rot(*x, *y, *w, *h, rot);
                            c.fill(Rect { left: page_r.left + rx * pw, top: page_r.top + ry * ph, right: page_r.left + (rx + rw) * pw, bottom: page_r.top + (ry + rh) * ph }, 2.0, rgba(250, 204, 21, 0.38));
                        }
                        pdf::PdfAnnotation::Underline { x, y, w, h, .. } => {
                            let (rx, ry, rw, rh) = map_box_to_rot(*x, *y, *w, *h, rot);
                            let by = page_r.top + (ry + rh) * ph;
                            c.line(page_r.left + rx * pw, by, page_r.left + (rx + rw) * pw, by, rgba(239, 68, 68, 0.95), 2.2);
                        }
                        pdf::PdfAnnotation::Note { x, y, text } => {
                            let (rx, ry) = map_point_to_rot(*x, *y, rot);
                            let nx = page_r.left + rx * pw;
                            let ny = page_r.top + ry * ph;
                            let nr = Rect { left: nx, top: ny, right: (nx + 18.0).min(page_r.right), bottom: (ny + 18.0).min(page_r.bottom) };
                            c.fill(nr, 4.0, rgba(250, 204, 21, 0.95));
                            c.stroke(nr, 4.0, rgba(161, 98, 7, 0.9), 1.0);
                            if !text.is_empty() {
                                let tw = (c.text_w(crate::lang::keep(text), f_tiny) + 12.0).clamp(36.0, 180.0);
                                let tr = Rect { left: nr.right + 4.0, top: nr.top, right: (nr.right + 4.0 + tw).min(page_r.right - 4.0), bottom: nr.top + 18.0 };
                                if tr.right - tr.left > 24.0 {
                                    c.fill(tr, 4.0, rgba(24, 22, 38, 0.92));
                                    c.text(crate::lang::keep(text), f_tiny, Rect { left: tr.left + 4.0, top: tr.top, right: tr.right - 4.0, bottom: tr.bottom }, rgba(254, 240, 138, 1.0));
                                }
                            }
                        }
                        pdf::PdfAnnotation::Text { x, y, text, color } => {
                            let (rx, ry) = map_point_to_rot(*x, *y, rot);
                            let nx = page_r.left + rx * pw;
                            let ny = page_r.top + ry * ph;
                            let col = rgba(((*color >> 16) & 0xFF) as u8, ((*color >> 8) & 0xFF) as u8, (*color & 0xFF) as u8, 0.96);
                            let tw = (c.text_w(crate::lang::keep(text), f_body) + 10.0).clamp(30.0, (page_r.right - nx).max(30.0));
                            let tr = Rect { left: nx, top: ny, right: (nx + tw).min(page_r.right - 2.0), bottom: (ny + 20.0).min(page_r.bottom - 2.0) };
                            c.text(crate::lang::keep(text), f_body, tr, col);
                        }
                        pdf::PdfAnnotation::Ink { pts, .. } => {
                            for win in pts.windows(2) {
                                let (x0, y0) = map_point_to_rot(win[0].0, win[0].1, rot);
                                let (x1, y1) = map_point_to_rot(win[1].0, win[1].1, rot);
                                c.line(page_r.left + x0 * pw, page_r.top + y0 * ph, page_r.left + x1 * pw, page_r.top + y1 * ph, rgba(30, 64, 175, 0.95), 2.2);
                            }
                        }
                        pdf::PdfAnnotation::Redact { x, y, w, h } => {
                            let (rx, ry, rw, rh) = map_box_to_rot(*x, *y, *w, *h, rot);
                            let rr = Rect { left: page_r.left + rx * pw, top: page_r.top + ry * ph, right: page_r.left + (rx + rw) * pw, bottom: page_r.top + (ry + rh) * ph };
                            c.fill(rr, 1.0, rgba(0, 0, 0, 1.0));
                            c.stroke(rr, 1.0, rgba(239, 68, 68, 0.75), 1.0);
                        }
                    }
                }
            }

            // Live drag preview for active markup/redaction/ink stroke
            if self.pdf_draw_slot == Some(slot) {
                match self.pdf_tool {
                    PdfTool::Ink => {
                        for win in self.pdf_draw_ink.windows(2) {
                            let (x0, y0) = map_point_to_rot(win[0].0, win[0].1, rot);
                            let (x1, y1) = map_point_to_rot(win[1].0, win[1].1, rot);
                            c.line(page_r.left + x0 * pw, page_r.top + y0 * ph, page_r.left + x1 * pw, page_r.top + y1 * ph, rgba(30, 64, 175, 0.95), 2.2);
                        }
                    }
                    PdfTool::Highlight | PdfTool::Underline | PdfTool::Redact => {
                        let x0 = self.pdf_draw_start.0.min(self.pdf_draw_cur.0);
                        let y0 = self.pdf_draw_start.1.min(self.pdf_draw_cur.1);
                        let rw = (self.pdf_draw_start.0 - self.pdf_draw_cur.0).abs();
                        let rh = (self.pdf_draw_start.1 - self.pdf_draw_cur.1).abs();
                        let (rx, ry, bw, bh) = map_box_to_rot(x0, y0, rw, rh, rot);
                        let rr = Rect { left: page_r.left + rx * pw, top: page_r.top + ry * ph, right: page_r.left + (rx + bw) * pw, bottom: page_r.top + (ry + bh) * ph };
                        let col = match self.pdf_tool {
                            PdfTool::Redact => rgba(0, 0, 0, 0.92),
                            PdfTool::Underline => rgba(239, 68, 68, 0.30),
                            _ => rgba(250, 204, 21, 0.42),
                        };
                        c.fill(rr, 2.0, col);
                        c.stroke(rr, 2.0, if self.pdf_tool == PdfTool::Redact { rgba(239, 68, 68, 0.9) } else { self.accent }, 1.2);
                    }
                    _ => {}
                }
            }

            // Overlay search match highlights directly on the page!
            if let Some(words) = self.pdf_words.get(&src) {
                for (hi, hit) in self.pdf_hits.iter().enumerate() {
                    if hit.page_index != src {
                        continue;
                    }
                    let is_active = self.pdf_active_hit == Some(hi);
                    let fill_c = if is_active { rgba(249, 115, 22, 0.48) } else { rgba(250, 204, 21, 0.34) };
                    let ring_c = if is_active { rgba(234, 88, 12, 0.90) } else { rgba(217, 119, 6, 0.55) };
                    let end = hit.word_end.min(words.len());
                    for wi in hit.word_start..end {
                        let wr = self.word_rect_on_screen(page_r, &words[wi], rot);
                        let hr = Rect { left: wr.left - 1.5, top: wr.top - 1.0, right: wr.right + 1.5, bottom: wr.bottom + 1.0 };
                        c.fill(hr, 3.0, fill_c);
                        if is_active { c.stroke(hr, 3.0, ring_c, 1.2); }
                    }
                }
                // Overlay drag-selected text highlights!
                if let Some(sel) = self.pdf_sel {
                    if sel.page == src {
                        let rng = sel.range();
                        let end = (*rng.end() + 1).min(words.len());
                        let start = (*rng.start()).min(end);
                        let sel_c = Color { a: 0.34, ..self.accent };
                        for w in &words[start..end] {
                            let wr = self.word_rect_on_screen(page_r, w, rot);
                            c.fill(Rect { left: wr.left - 1.0, top: wr.top - 1.0, right: wr.right + 1.0, bottom: wr.bottom + 1.0 }, 2.5, sel_c);
                        }
                    }
                }
            }
        }
        c.set_clip(None);

        // Draggable vertical scrollbar for document canvas
        let sb_track = Rect { left: view.right - 10.0, top: view.top + 6.0, right: view.right - 2.0, bottom: view.bottom - 6.0 };
        self.pdf_sb_track = sb_track;
        self.pdf_sb_thumb = self.draw_scrollbar(c, pal, sb_track, layout.total_h, self.scroll);

        // Floating Bottom Status Pill with shortcut & transient feedback indicator
        let name = meta.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let has_transient = !self.status.is_empty();
        let dirty_tag = if self.pdf_dirty { " · Unsaved*" } else { "" };
        let (cur_src, _) = self.slot_source(self.pdf_page as usize);
        let pill_txt = if has_transient {
            format!("{}  ·  {}", name, self.status)
        } else if self.pdf_tool != PdfTool::Select {
            let tname = match self.pdf_tool {
                PdfTool::Highlight => "Highlight: drag over page",
                PdfTool::Underline => "Underline: drag over page",
                PdfTool::Text => "Fill Text: click page to type text",
                PdfTool::Note => "Note: click page to place sticky note",
                PdfTool::Ink => "Sign: draw freehand ink on page",
                PdfTool::StampSig => "Stamp Signature: click page to place saved signature",
                PdfTool::Redact => "Redact: drag to permanently blackout on Save",
                PdfTool::Select => "",
            };
            format!("{tname}  ·  Esc Exit{dirty_tag}")
        } else if self.pdf_sel.is_some() {
            format!("{}  ·  Page {} / {}  ·  Ctrl+C Copy  ·  Esc Clear", name, self.pdf_page + 1, page_cnt)
        } else if let Some(ai) = self.pdf_active_hit {
            format!("{}  ·  Match {} / {}  ·  Enter/F3 Next  ·  Page {} / {}", name, ai + 1, self.pdf_hits.len(), self.pdf_page + 1, page_cnt)
        } else if self.pdf_ocr_pending.contains(&cur_src) {
            format!("{}  ·  Page {} / {}  ·  Indexing text…", name, self.pdf_page + 1, page_cnt)
        } else if view_w >= 640.0 {
            format!("{}  ·  Page {} / {}  ·  {}{dirty_tag}  ·  Ctrl+F Search", name, self.pdf_page + 1, page_cnt, self.zoom_label())
        } else {
            format!("{}  ·  Page {} / {}  ·  {}{dirty_tag}", name, self.pdf_page + 1, page_cnt, self.zoom_label())
        };
        let dot_pad = if has_transient { 12.0 } else { 0.0 };
        let pill_w = (c.text_w(crate::lang::keep(&pill_txt), f_sub) + 28.0 + dot_pad).clamp(160.0, (view_w - 36.0).max(160.0));
        let pill_r = Rect {
            left: view.left + (view_w - pill_w) * 0.5,
            top: view.bottom - 38.0,
            right: view.left + (view_w + pill_w) * 0.5,
            bottom: view.bottom - 12.0,
        };
        let warn = has_transient && status_is_warn(&self.status);
        let dot_c = if warn { rgba(239, 146, 72, 1.0) } else { self.accent };
        c.fill(pill_r, 13.0, pal.pill_bg);
        c.stroke(pill_r, 13.0, if has_transient { Color { a: 0.55, ..dot_c } } else { pal.border }, 1.0);
        if has_transient {
            c.circle(pill_r.left + 13.0, (pill_r.top + pill_r.bottom) * 0.5, 3.0, dot_c);
        }
        c.text(crate::lang::keep(&pill_txt), f_sub, Rect { left: pill_r.left + 12.0 + dot_pad, top: pill_r.top, right: pill_r.right - 12.0, bottom: pill_r.bottom }, pal.text);

        // Floating Menus
        self.paint_pdf_more_menu(c, pal, f_body, more_r, true);
        self.paint_pdf_ctx_menu(c, pal, f_body);
    }

    fn paint_pdf_more_menu(&mut self, c: &Canvas, pal: &Palette, f_body: &Font, anchor: Rect, has_pdf: bool) {
        if !self.pdf_more_open {
            return;
        }
        let wm_lbl = if self.pdf_watermark.trim().is_empty() {
            "Set Watermark Text...".to_string()
        } else {
            format!("Watermark: {}...", self.pdf_watermark.trim())
        };
        let pn_lbl = if self.pdf_page_nums {
            "Page Numbers on Save: ON".to_string()
        } else {
            "Page Numbers on Save: OFF".to_string()
        };
        let items: Vec<(Hit, String)> = if has_pdf {
            vec![
                (Hit::PdfSaveEdited, "Save Edited PDF... (Ctrl+S)".into()),
                (Hit::PdfFromClipboard, "New from Clipboard (Ctrl+N)".into()),
                (Hit::PdfBookmarkToggle, "Bookmark Page (Ctrl+B)".into()),
                (Hit::PdfSaveSig, "Save Last Ink as My Signature".into()),
                (Hit::PdfToolBtn(PdfTool::StampSig), "Stamp Saved Signature".into()),
                (Hit::PdfStampDate, "Stamp Today's Date".into()),
                (Hit::PdfSetWatermark, wm_lbl),
                (Hit::PdfTogglePageNums, pn_lbl),
                (Hit::PdfCompress(pdf::CompressPreset::Balanced), "Compress: Balanced".into()),
                (Hit::PdfCompress(pdf::CompressPreset::Compact), "Compress: Compact".into()),
                (Hit::PdfCompress(pdf::CompressPreset::Small), "Compress: Small".into()),
                (Hit::PdfProtect, "Protect with Password...".into()),
                (Hit::PdfSplit, "Extract Pages...".into()),
                (Hit::PdfMerge, "Merge PDFs...".into()),
            ]
        } else {
            vec![
                (Hit::PdfFromClipboard, "New from Clipboard (Ctrl+N)".into()),
                (Hit::PdfMerge, "Merge PDFs...".into()),
            ]
        };
        let mw = 236.0;
        let mr = Rect {
            left: (anchor.right - mw).max(12.0),
            top: anchor.bottom + 6.0,
            right: anchor.right,
            bottom: anchor.bottom + 12.0 + items.len() as f32 * 28.0,
        };
        c.fill(Rect { left: mr.left - 2.0, top: mr.top + 4.0, right: mr.right + 2.0, bottom: mr.bottom + 8.0 }, 11.0, rgba(0, 0, 0, if self.dark { 0.45 } else { 0.14 }));
        c.fill(mr, 9.0, pal.card);
        c.stroke(mr, 9.0, pal.border, 1.0);
        let mut my = mr.top + 4.0;
        for (hit, lbl) in items {
            let rr = Rect { left: mr.left + 4.0, top: my, right: mr.right - 4.0, bottom: my + 26.0 };
            if self.hover == hit { c.fill(rr, 6.0, pal.control_hov); }
            c.text(crate::lang::keep(&lbl), f_body, Rect { left: rr.left + 10.0, top: rr.top, right: rr.right - 8.0, bottom: rr.bottom }, pal.text);
            self.hits.push((rr, hit));
            my += 28.0;
        }
    }

    fn paint_pdf_ctx_menu(&mut self, c: &Canvas, pal: &Palette, f_body: &Font) {
        let Some((mx, my)) = self.pdf_ctx else { return };
        let mut items: Vec<(CtxAction, &str)> = Vec::new();
        if self.pdf_sel.is_some() {
            items.push((CtxAction::CopySelection, "Copy Selected Text"));
        }
        if self.pdf_words.get(&self.pdf_page).is_some_and(|w| !w.is_empty()) {
            items.push((CtxAction::SelectAllPage, "Select All on Page"));
        }
        items.push((CtxAction::CopyPageImage, "Copy Page as Image"));
        items.push((CtxAction::Rotate, "Rotate 90°"));
        items.push((CtxAction::FitWidth, "Fit Width"));
        items.push((CtxAction::FitPage, "Fit Page"));
        items.push((CtxAction::Extract, "Extract Pages..."));
        items.push((CtxAction::Print, "Print..."));

        let mw = 196.0;
        let mh = items.len() as f32 * 30.0 + 10.0;
        let left = mx.min(self.w - mw - 8.0).max(8.0);
        let top = my.min(self.h - mh - 8.0).max(chrome::TITLE_H + 4.0);
        let mr = Rect { left, top, right: left + mw, bottom: top + mh };
        c.fill(Rect { left: mr.left - 2.0, top: mr.top + 4.0, right: mr.right + 2.0, bottom: mr.bottom + 8.0 }, 11.0, rgba(0, 0, 0, if self.dark { 0.50 } else { 0.16 }));
        c.fill(mr, 9.0, pal.card);
        c.stroke(mr, 9.0, pal.border, 1.0);
        let mut y = mr.top + 5.0;
        for (act, lbl) in items {
            let rr = Rect { left: mr.left + 4.0, top: y, right: mr.right - 4.0, bottom: y + 28.0 };
            if self.hover == Hit::PdfCtxItem(act) { c.fill(rr, 6.0, pal.control_hov); }
            c.text(lbl, f_body, Rect { left: rr.left + 10.0, top: rr.top, right: rr.right - 8.0, bottom: rr.bottom }, pal.text);
            self.hits.push((rr, Hit::PdfCtxItem(act)));
            y += 30.0;
        }
    }

    fn paint_scan(&mut self, c: &Canvas, pal: &Palette, f_sec: &Font, f_body: &Font, f_sub: &Font, f_btn: &Font, f_ico: &Font) {
        let pad = 22.0;
        let max_w = (self.w - pad * 2.0).min(960.0);
        let x0 = (self.w - max_w) * 0.5;
        let y0 = chrome::TITLE_H + 18.0;
        let y1 = self.h - 22.0;
        let gap = 16.0;
        let lw = (max_w * 0.40).clamp(260.0, 344.0);

        let left_r = Rect { left: x0, top: y0, right: x0 + lw, bottom: y1 };
        let right_top_h = ((y1 - y0 - gap) * 0.58).max(160.0);
        let preview_r = Rect { left: left_r.right + gap, top: y0, right: x0 + max_w, bottom: y0 + right_top_h };
        let ocr_r = Rect { left: left_r.right + gap, top: preview_r.bottom + gap, right: x0 + max_w, bottom: y1 };

        chrome::draw_card(c, left_r, 12.0, self.dark, pal.card, pal.border);
        let lx = left_r.left + 18.0;
        let lr = left_r.right - 18.0;
        let mut sy = left_r.top + 18.0;
        c.text("Document Scanner", f_sec, Rect { left: lx, top: sy, right: lr - 34.0, bottom: sy + 20.0 }, pal.text);
        self.draw_icon_btn(c, pal, f_ico, Rect { left: lr - 28.0, top: sy - 2.0, right: lr, bottom: sy + 26.0 }, "\u{E72C}", false, Hit::ScanRefresh);
        sy += 20.0;
        c.text("Direct WIA 2.0 native capture", f_sub, Rect { left: lx, top: sy, right: lr, bottom: sy + 18.0 }, pal.sub);
        sy += 24.0;
        c.line(lx, sy, lr, sy, pal.border_soft, 1.0);
        sy += 10.0;

        c.text("Device", f_sub, Rect { left: lx, top: sy, right: lr, bottom: sy + 16.0 }, pal.sub);
        sy += 20.0;
        if self.scanners.is_empty() {
            let empty_d = Rect { left: lx, top: sy, right: lr, bottom: sy + 44.0 };
            c.fill(empty_d, 8.0, pal.sub_card);
            c.stroke(empty_d, 8.0, pal.border_soft, 1.0);
            c.text("No scanner found — open or drop an image", f_sub, Rect { left: empty_d.left + 10.0, top: empty_d.top, right: empty_d.right - 10.0, bottom: empty_d.bottom }, pal.muted);
            sy += 54.0;
        } else {
            for (i, sc) in self.scanners.iter().take(3).enumerate() {
                let rr = Rect { left: lx, top: sy, right: lr, bottom: sy + 36.0 };
                let sel = i == self.scanner_idx;
                let hov = self.hover == Hit::ScanDevice(i);
                c.fill(rr, 8.0, if sel { Color { a: if self.dark { 0.16 } else { 0.10 }, ..self.accent } } else if hov { pal.control_hov } else { pal.sub_card });
                c.stroke(rr, 8.0, if sel { self.accent } else if hov { pal.border } else { pal.border_soft }, if sel { 1.4 } else { 1.0 });
                if sel {
                    c.fill(Rect { left: rr.left + 1.0, top: rr.top + 7.0, right: rr.left + 4.0, bottom: rr.bottom - 7.0 }, 1.5, self.accent);
                }
                c.text(crate::lang::keep(&sc.name), f_body, Rect { left: rr.left + 12.0, top: rr.top, right: rr.right - 10.0, bottom: rr.bottom }, pal.text);
                self.hits.push((rr, Hit::ScanDevice(i)));
                sy += 42.0;
            }
            sy += 6.0;
        }

        if !self.scan_pages.is_empty() {
            let bw = (lr - lx - 12.0) / 3.0;
            self.draw_button(c, pal, f_btn, Rect { left: lx, top: sy, right: lx + bw, bottom: sy + 30.0 }, "Read text", false, Hit::ScanOcr);
            self.draw_button(c, pal, f_btn, Rect { left: lx + bw + 6.0, top: sy, right: lx + bw * 2.0 + 6.0, bottom: sy + 30.0 }, "Save PDF", false, Hit::ScanSavePdf);
            self.draw_button(c, pal, f_btn, Rect { left: lx + bw * 2.0 + 12.0, top: sy, right: lr, bottom: sy + 30.0 }, "Save PNG", false, Hit::ScanSavePng);
            sy += 36.0;
            let nbw = (lr - lx - 18.0) / 4.0;
            self.draw_button(c, pal, f_btn, Rect { left: lx, top: sy, right: lx + nbw, bottom: sy + 28.0 }, "Crop", false, Hit::ScanAutoCrop);
            self.draw_button(c, pal, f_btn, Rect { left: lx + nbw + 6.0, top: sy, right: lx + nbw * 2.0 + 6.0, bottom: sy + 28.0 }, "Prev", false, Hit::ScanPrev);
            self.draw_button(c, pal, f_btn, Rect { left: lx + nbw * 2.0 + 12.0, top: sy, right: lx + nbw * 3.0 + 12.0, bottom: sy + 28.0 }, "Next", false, Hit::ScanNext);
            self.draw_button(c, pal, f_btn, Rect { left: lx + nbw * 3.0 + 18.0, top: sy, right: lr, bottom: sy + 28.0 }, "Del", false, Hit::ScanDeletePage);
            sy += 34.0;
            c.text(&format!("Page {} of {}  ·  ←/→ Switch", self.scan_idx + 1, self.scan_pages.len()), f_sub, Rect { left: lx, top: sy, right: lr, bottom: sy + 18.0 }, pal.sub);
        }

        self.draw_status_line(c, pal, f_sub, Rect { left: lx, top: left_r.bottom - 108.0, right: lr, bottom: left_r.bottom - 90.0 });
        c.line(lx, left_r.bottom - 88.0, lr, left_r.bottom - 88.0, pal.border_soft, 1.0);
        let imp_w = (lr - lx - 8.0) * 0.5;
        self.draw_button(c, pal, f_btn, Rect { left: lx, top: left_r.bottom - 80.0, right: lx + imp_w, bottom: left_r.bottom - 48.0 }, "Open Picture...", false, Hit::ScanImport);
        self.draw_button(c, pal, f_btn, Rect { left: lx + imp_w + 8.0, top: left_r.bottom - 80.0, right: lr, bottom: left_r.bottom - 48.0 }, "Clipboard", false, Hit::ScanClipboard);
        self.draw_button(c, pal, f_btn, Rect { left: lx, top: left_r.bottom - 42.0, right: lr, bottom: left_r.bottom - 12.0 }, "Start Scan", true, Hit::ScanAcquire);

        // Preview Well
        c.fill(preview_r, 12.0, pal.well);
        c.stroke(preview_r, 12.0, pal.border_soft, 1.0);
        if let Some(im) = self.scan_pages.get(self.scan_idx).map(|s| &s.view) {
            let bw = (preview_r.right - preview_r.left - 32.0).max(40.0);
            let bh = (preview_r.bottom - preview_r.top - 32.0).max(40.0);
            let s = (bw / im.w.max(1) as f32).min(bh / im.h.max(1) as f32);
            let (dw, dh) = (im.w as f32 * s, im.h as f32 * s);
            let ix = preview_r.left + (preview_r.right - preview_r.left - dw) * 0.5;
            let iy = preview_r.top + (preview_r.bottom - preview_r.top - dh) * 0.5;
            c.fill(Rect { left: ix - 2.0, top: iy + 6.0, right: ix + dw + 2.0, bottom: iy + dh + 10.0 }, 4.0, rgba(0, 0, 0, 0.35));
            c.image(&im.px, im.w as i32, im.h as i32, Rect { left: ix, top: iy, right: ix + dw, bottom: iy + dh }, false, true);
        } else {
            let pw = 196.0;
            let ph = ((preview_r.bottom - preview_r.top) - 48.0).clamp(112.0, 210.0);
            let pr = Rect {
                left: (preview_r.left + preview_r.right - pw) * 0.5,
                top: (preview_r.top + preview_r.bottom - ph) * 0.5,
                right: (preview_r.left + preview_r.right + pw) * 0.5,
                bottom: (preview_r.top + preview_r.bottom + ph) * 0.5,
            };
            c.fill(pr, 8.0, pal.card);
            c.stroke(pr, 8.0, pal.border, 1.0);
            c.text("\u{E722}", &Font::new("Segoe Fluent Icons", 24.0, 400, true, self.scale), Rect { left: pr.left, top: pr.top + 22.0, right: pr.right, bottom: pr.top + 60.0 }, pal.muted);
            c.text("Drop images or scan pages here", &Font::new("Segoe UI Variable Text", 11.5, 400, true, self.scale), Rect { left: pr.left + 12.0, top: pr.top + 68.0, right: pr.right - 12.0, bottom: pr.top + 92.0 }, pal.sub);
        }

        // Offline OCR Card
        chrome::draw_card(c, ocr_r, 12.0, self.dark, pal.card, pal.border);
        let ox = ocr_r.left + 16.0;
        let or_ = ocr_r.right - 16.0;
        c.text("Offline OCR Text", f_sec, Rect { left: ox, top: ocr_r.top + 12.0, right: or_ - 150.0, bottom: ocr_r.top + 32.0 }, pal.text);
        if !self.scan_ocr_text.is_empty() {
            self.draw_button(c, pal, f_btn, Rect { left: or_ - 144.0, top: ocr_r.top + 10.0, right: or_ - 76.0, bottom: ocr_r.top + 34.0 }, "Copy", false, Hit::ScanCopyOcr);
            self.draw_button(c, pal, f_btn, Rect { left: or_ - 70.0, top: ocr_r.top + 10.0, right: or_, bottom: ocr_r.top + 34.0 }, "Save .txt", false, Hit::ScanSaveOcr);
        }
        c.line(ox, ocr_r.top + 40.0, or_, ocr_r.top + 40.0, pal.border_soft, 1.0);
        let body_r = Rect { left: ox, top: ocr_r.top + 46.0, right: or_, bottom: ocr_r.bottom - 12.0 };
        let mut ocr_content_h = 0.0f32;
        c.set_clip(Some(body_r));
        if self.scan_ocr_busy {
            c.text("Reading text from page...", f_body, body_r, pal.sub);
        } else if self.scan_ocr_text.is_empty() {
            wrapped(c, "Click Read text to extract words offline (Ctrl+C to copy). Nothing leaves this PC.", f_body, body_r, pal.muted);
        } else {
            let lines: Vec<&str> = self.scan_ocr_text.lines().collect();
            ocr_content_h = lines.len() as f32 * 19.0;
            self.scroll_most = (ocr_content_h - (body_r.bottom - body_r.top)).max(0.0);
            self.scroll = self.scroll.clamp(0.0, self.scroll_most);
            let txt_r = if self.scroll_most > 0.0 { body_r.right - 10.0 } else { body_r.right };
            let mut ly = body_r.top - self.scroll;
            for line in lines {
                if ly + 19.0 >= body_r.top && ly <= body_r.bottom {
                    c.text(crate::lang::keep(line), f_body, Rect { left: body_r.left, top: ly, right: txt_r, bottom: ly + 19.0 }, pal.text);
                }
                ly += 19.0;
            }
        }
        c.set_clip(None);
        if ocr_content_h > 0.0 {
            let _ = self.draw_scrollbar(c, pal, Rect { left: or_ - 5.5, top: body_r.top + 2.0, right: or_, bottom: body_r.bottom - 2.0 }, ocr_content_h, self.scroll);
        }
    }

    fn paint_backup(&mut self, c: &Canvas, pal: &Palette, f_sec: &Font, f_body: &Font, f_sub: &Font, f_btn: &Font, f_ico: &Font) {
        let pad = 22.0;
        let max_w = (self.w - pad * 2.0).min(960.0);
        let x0 = (self.w - max_w) * 0.5;
        let y0 = chrome::TITLE_H + 18.0;
        let y1 = self.h - 22.0;
        let gap = 16.0;
        let half = (max_w - gap) * 0.5;
        let left_r = Rect { left: x0, top: y0, right: x0 + half, bottom: y1 };
        let right_r = Rect { left: x0 + half + gap, top: y0, right: x0 + max_w, bottom: y1 };
        let selected_bytes = self.selected_backup_bytes();

        // Left Card: Scrollable Source Folders
        chrome::draw_card(c, left_r, 12.0, self.dark, pal.card, pal.border);
        let lx = left_r.left + 18.0;
        let lr = left_r.right - 18.0;
        c.text("Source Folders", f_sec, Rect { left: lx, top: left_r.top + 16.0, right: lr - 96.0, bottom: left_r.top + 38.0 }, pal.text);
        let badge_txt = aether_core::fmt::fmt_bytes(selected_bytes);
        let bw = (c.text_w(&badge_txt, f_btn) + 20.0).max(60.0);
        let badge_r = Rect { left: lr - bw, top: left_r.top + 16.0, right: lr, bottom: left_r.top + 38.0 };
        c.fill(badge_r, 11.0, Color { a: if self.dark { 0.22 } else { 0.14 }, ..self.accent });
        c.stroke(badge_r, 11.0, Color { a: 0.40, ..self.accent }, 1.0);
        c.text(&badge_txt, f_btn, badge_r, if self.dark { pal.text } else { self.accent });
        c.line(lx, left_r.top + 46.0, lr, left_r.top + 46.0, pal.border_soft, 1.0);

        let list_r = Rect { left: lx, top: left_r.top + 54.0, right: lr, bottom: left_r.bottom - 56.0 };
        self.bk_list_rect = list_r;
        let total_fh = self.bk_folders.len() as f32 * 54.0;
        self.bk_scroll_most = (total_fh - (list_r.bottom - list_r.top)).max(0.0);
        self.bk_scroll = self.bk_scroll.clamp(0.0, self.bk_scroll_most);
        c.set_clip(Some(list_r));
        let on_acc = on_accent(self.accent);
        let mut fy = list_r.top - self.bk_scroll;
        for (i, f) in self.bk_folders.iter().enumerate() {
            let rr = Rect { left: lx, top: fy, right: lr - if self.bk_scroll_most > 0.0 { 11.0 } else { 0.0 }, bottom: fy + 48.0 };
            if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                let is_custom = self.bk_custom_folders.contains(&f.path);
                let hov = self.hover == Hit::BkFolderToggle(i);
                c.fill(rr, 9.0, if hov { pal.control_hov } else { pal.sub_card });
                c.stroke(rr, 9.0, if f.checked { Color { a: 0.45, ..self.accent } } else if hov { pal.border } else { pal.border_soft }, 1.0);
                let cb = Rect { left: rr.left + 12.0, top: rr.top + 15.0, right: rr.left + 30.0, bottom: rr.top + 33.0 };
                if f.checked {
                    c.fill(cb, 5.0, self.accent);
                    c.text("\u{E73E}", f_ico, cb, on_acc);
                } else {
                    c.stroke(cb, 5.0, pal.muted, 1.3);
                }
                let right_pad = if is_custom && !self.bk_running { 112.0 } else { 90.0 };
                c.text(crate::lang::keep(&f.name), f_body, Rect { left: rr.left + 40.0, top: rr.top + 7.0, right: rr.right - right_pad, bottom: rr.top + 25.0 }, pal.text);
                c.text(crate::lang::keep(&f.path.to_string_lossy()), f_sub, Rect { left: rr.left + 40.0, top: rr.top + 26.0, right: rr.right - right_pad, bottom: rr.top + 43.0 }, pal.muted);
                let sz = aether_core::fmt::fmt_bytes(f.bytes);
                let sw = c.text_w(&sz, f_sub) + 4.0;
                let tx_r = if is_custom && !self.bk_running { rr.right - 30.0 } else { rr.right - 12.0 };
                c.text(&sz, f_sub, Rect { left: tx_r - sw, top: rr.top + 8.0, right: tx_r, bottom: rr.top + 25.0 }, pal.sub);
                let fc = format!("{} files", fmt_int(f.files));
                let fw = c.text_w(&fc, f_sub) + 4.0;
                c.text(&fc, f_sub, Rect { left: tx_r - fw, top: rr.top + 26.0, right: tx_r, bottom: rr.top + 43.0 }, pal.muted);
                if !self.bk_running {
                    self.hits.push((rr, Hit::BkFolderToggle(i)));
                    if is_custom {
                        let rm_r = Rect { left: rr.right - 26.0, top: rr.top + 12.0, right: rr.right - 6.0, bottom: rr.top + 36.0 };
                        c.text("\u{E711}", &Font::new("Segoe Fluent Icons", 9.5, 400, true, self.scale), rm_r, if self.hover == Hit::BkFolderRemove(i) { rgba(239, 108, 72, 1.0) } else { pal.muted });
                        self.hits.push((rm_r, Hit::BkFolderRemove(i)));
                    }
                }
            }
            fy += 54.0;
        }
        c.set_clip(None);
        let _ = self.draw_scrollbar(c, pal, Rect { left: lr - 6.5, top: list_r.top + 2.0, right: lr - 1.0, bottom: list_r.bottom - 2.0 }, total_fh, self.bk_scroll);

        c.line(lx, left_r.bottom - 52.0, lr, left_r.bottom - 52.0, pal.border_soft, 1.0);
        if !self.bk_running {
            self.draw_button(c, pal, f_btn, Rect { left: lx, top: left_r.bottom - 44.0, right: lx + 128.0, bottom: left_r.bottom - 14.0 }, "Add Folder...", false, Hit::BkAddFolder);
        }

        // Right Card: Target Drive + Live Progress Bar
        chrome::draw_card(c, right_r, 12.0, self.dark, pal.card, pal.border);
        let rx = right_r.left + 18.0;
        let rr_x = right_r.right - 18.0;
        c.text("Target Drive", f_sec, Rect { left: rx, top: right_r.top + 16.0, right: rr_x - 134.0, bottom: right_r.top + 36.0 }, pal.text);
        if !self.bk_running {
            self.draw_button(c, pal, f_btn, Rect { left: rr_x - 128.0, top: right_r.top + 14.0, right: rr_x - 34.0, bottom: right_r.top + 40.0 }, "Other...", false, Hit::BkPickDest);
            self.draw_icon_btn(c, pal, f_ico, Rect { left: rr_x - 28.0, top: right_r.top + 14.0, right: rr_x, bottom: right_r.top + 40.0 }, "\u{E72C}", false, Hit::BkRefresh);
        }
        c.text("Incremental backup — never modifies sources", f_sub, Rect { left: rx, top: right_r.top + 36.0, right: rr_x, bottom: right_r.top + 54.0 }, pal.sub);
        c.line(rx, right_r.top + 58.0, rr_x, right_r.top + 58.0, pal.border_soft, 1.0);

        let mut dy = right_r.top + 66.0;
        if self.bk_scanning {
            let sr = Rect { left: rx, top: dy, right: rr_x, bottom: dy + 48.0 };
            c.fill(sr, 9.0, pal.sub_card);
            c.stroke(sr, 9.0, pal.border_soft, 1.0);
            c.text("Looking for drives...", f_body, Rect { left: sr.left + 14.0, top: sr.top, right: sr.right - 14.0, bottom: sr.bottom }, pal.sub);
            dy += 58.0;
        } else if self.bk_drives.is_empty() && self.bk_custom_dest.is_none() {
            let er = Rect { left: rx, top: dy, right: rr_x, bottom: dy + 58.0 };
            c.fill(er, 9.0, pal.sub_card);
            c.stroke(er, 9.0, pal.border_soft, 1.0);
            wrapped(c, "Connect a USB or external drive, or click Other... to pick a folder.", f_body, Rect { left: er.left + 14.0, top: er.top + 12.0, right: er.right - 14.0, bottom: er.bottom - 8.0 }, pal.sub);
            dy += 68.0;
        } else {
            for (i, d) in self.bk_drives.iter().enumerate() {
                let active = self.bk_custom_dest.is_none() && self.bk_drive_idx == Some(i);
                let hov = self.hover == Hit::BkDrive(i);
                let box_h = if active { 84.0 } else { 52.0 };
                let dr = Rect { left: rx, top: dy, right: rr_x, bottom: dy + box_h };
                c.fill(dr, 10.0, if active { Color { a: if self.dark { 0.12 } else { 0.08 }, ..self.accent } } else if hov { pal.control_hov } else { pal.sub_card });
                c.stroke(dr, 10.0, if active { self.accent } else if hov { pal.border } else { pal.border_soft }, if active { 1.5 } else { 1.0 });
                if active {
                    c.fill(Rect { left: dr.left + 1.0, top: dr.top + 10.0, right: dr.left + 4.0, bottom: dr.bottom - 10.0 }, 1.5, self.accent);
                }
                let head = format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\'));
                c.text(crate::lang::keep(&head), f_body, Rect { left: dr.left + 14.0, top: dr.top + 8.0, right: dr.right - 110.0, bottom: dr.top + 28.0 }, pal.text);
                let free_s = format!("{} free", aether_core::fmt::fmt_bytes(d.free_bytes));
                let fw = c.text_w(&free_s, f_sub) + 4.0;
                let enough = selected_bytes <= d.free_bytes;
                c.text(&free_s, f_sub, Rect { left: dr.right - 14.0 - fw, top: dr.top + 9.0, right: dr.right - 14.0, bottom: dr.top + 27.0 }, if enough { rgba(56, 217, 137, 1.0) } else { rgba(239, 108, 72, 1.0) });
                if active {
                    let ratio = if d.free_bytes == 0 { 1.0 } else { (selected_bytes as f64 / d.free_bytes as f64).clamp(0.0, 1.0) as f32 };
                    let track = Rect { left: dr.left + 14.0, top: dr.top + 38.0, right: dr.right - 14.0, bottom: dr.top + 46.0 };
                    c.fill(track, 4.0, if self.dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) });
                    let fill_w = ((track.right - track.left) * ratio).max(if selected_bytes > 0 { 6.0 } else { 0.0 });
                    if fill_w > 0.0 { c.fill(Rect { right: track.left + fill_w, ..track }, 4.0, if enough { self.accent } else { rgba(239, 108, 72, 1.0) }); }
                    let cap_s = format!("{} selected / {} available", aether_core::fmt::fmt_bytes(selected_bytes), aether_core::fmt::fmt_bytes(d.free_bytes));
                    c.text(&cap_s, f_sub, Rect { left: dr.left + 14.0, top: dr.top + 54.0, right: dr.right - 14.0, bottom: dr.top + 74.0 }, pal.sub);
                } else {
                    c.text(&format!("{} of {} total", aether_core::fmt::fmt_bytes(d.free_bytes), aether_core::fmt::fmt_bytes(d.total_bytes)), f_sub, Rect { left: dr.left + 14.0, top: dr.top + 28.0, right: dr.right - 14.0, bottom: dr.top + 46.0 }, pal.muted);
                }
                if !self.bk_running { self.hits.push((dr, Hit::BkDrive(i))); }
                dy += box_h + 10.0;
            }
            if let Some(ref p) = self.bk_custom_dest {
                let cr = Rect { left: rx, top: dy, right: rr_x, bottom: dy + 48.0 };
                c.fill(cr, 10.0, Color { a: if self.dark { 0.12 } else { 0.08 }, ..self.accent });
                c.stroke(cr, 10.0, self.accent, 1.4);
                c.fill(Rect { left: cr.left + 1.0, top: cr.top + 8.0, right: cr.left + 4.0, bottom: cr.bottom - 8.0 }, 1.5, self.accent);
                c.text(&format!("Folder: {}", p.to_string_lossy()), f_sub, Rect { left: cr.left + 14.0, top: cr.top + 6.0, right: cr.right - 14.0, bottom: cr.top + 26.0 }, self.accent);
                c.text(&format!("{} selected", aether_core::fmt::fmt_bytes(selected_bytes)), f_sub, Rect { left: cr.left + 14.0, top: cr.top + 26.0, right: cr.right - 14.0, bottom: cr.top + 42.0 }, pal.sub);
                dy += 58.0;
            }
        }

        if let Some(ref prog) = self.bk_progress {
            let pr = Rect { left: rx, top: dy, right: rr_x, bottom: (dy + 114.0).min(right_r.bottom - 76.0) };
            c.fill(pr, 9.0, pal.sub_card);
            c.stroke(pr, 9.0, pal.border_soft, 1.0);
            c.text(&format!("Copied: {} ({})", fmt_int(prog.copied_files), aether_core::fmt::fmt_bytes(prog.copied_bytes)), f_body, Rect { left: pr.left + 12.0, top: pr.top + 8.0, right: pr.right - 12.0, bottom: pr.top + 26.0 }, pal.text);
            c.text(&format!("Already up-to-date: {}", fmt_int(prog.skipped_files)), f_sub, Rect { left: pr.left + 12.0, top: pr.top + 28.0, right: pr.right - 12.0, bottom: pr.top + 46.0 }, pal.sub);
            let total_files: u64 = self.bk_folders.iter().filter(|f| f.checked).map(|f| f.files).sum();
            let done_files = prog.copied_files + prog.skipped_files + prog.failed_files + prog.cloud_files;
            let bar_frac = if prog.done { 1.0 } else if total_files > 0 { (done_files as f32 / total_files as f32).clamp(0.02, 0.99) } else { 0.0 };
            let bar = Rect { left: pr.left + 12.0, top: pr.top + 52.0, right: pr.right - 12.0, bottom: pr.top + 58.0 };
            c.fill(bar, 3.0, if self.dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) });
            if bar_frac > 0.0 {
                c.fill(Rect { right: bar.left + (bar.right - bar.left) * bar_frac, ..bar }, 3.0, self.accent);
            }
            if prog.failed_files > 0 || prog.cloud_files > 0 {
                c.text(&format!("Skipped: {} unreadable, {} cloud-only", fmt_int(prog.failed_files), fmt_int(prog.cloud_files)), f_sub, Rect { left: pr.left + 12.0, top: pr.top + 66.0, right: pr.right - 12.0, bottom: pr.top + 84.0 }, rgba(224, 158, 60, 1.0));
            }
            if !prog.current_file.is_empty() {
                c.text(crate::lang::keep(&prog.current_file), f_sub, Rect { left: pr.left + 12.0, top: pr.bottom - 24.0, right: pr.right - 12.0, bottom: pr.bottom - 6.0 }, pal.muted);
            }
        }

        self.draw_status_line(c, pal, f_sub, Rect { left: rx, top: right_r.bottom - 74.0, right: rr_x, bottom: right_r.bottom - 56.0 });
        c.line(rx, right_r.bottom - 52.0, rr_x, right_r.bottom - 52.0, pal.border_soft, 1.0);
        if self.bk_running {
            self.draw_button(c, pal, f_btn, Rect { left: rx, top: right_r.bottom - 46.0, right: rr_x, bottom: right_r.bottom - 12.0 }, "Stop Backup", true, Hit::BkCancel);
        } else if self.bk_progress.as_ref().is_some_and(|p| p.done && p.error.is_none()) {
            let bw = (rr_x - rx - 10.0) * 0.5;
            self.draw_button(c, pal, f_btn, Rect { left: rx, top: right_r.bottom - 46.0, right: rx + bw, bottom: right_r.bottom - 12.0 }, "Open Copies", false, Hit::BkOpenDest);
            self.draw_button(c, pal, f_btn, Rect { left: rx + bw + 10.0, top: right_r.bottom - 46.0, right: rr_x, bottom: right_r.bottom - 12.0 }, "Start Backup", true, Hit::BkStart);
        } else {
            self.draw_button(c, pal, f_btn, Rect { left: rx, top: right_r.bottom - 46.0, right: rr_x, bottom: right_r.bottom - 12.0 }, "Start Backup", true, Hit::BkStart);
        }
    }

    fn paint_qr(&mut self, c: &Canvas, pal: &Palette, f_sec: &Font, f_body: &Font, f_sub: &Font, f_btn: &Font, f_ico: &Font) {
        let pad = 22.0;
        let max_w = (self.w - pad * 2.0).min(960.0);
        let x0 = (self.w - max_w) * 0.5;
        let y0 = chrome::TITLE_H + 18.0;
        let y1 = self.h - 22.0;
        let gap = 16.0;
        let half = (max_w - gap) * 0.5;
        let left_r = Rect { left: x0, top: y0, right: x0 + half, bottom: y1 };
        let right_r = Rect { left: x0 + half + gap, top: y0, right: x0 + max_w, bottom: y1 };

        chrome::draw_card(c, left_r, 12.0, self.dark, pal.card, pal.border);
        let lx = left_r.left + 18.0;
        let lr = left_r.right - 18.0;
        c.text("Create QR Code", f_sec, Rect { left: lx, top: left_r.top + 16.0, right: lr - 150.0, bottom: left_r.top + 38.0 }, pal.text);

        let sw_r = Rect { left: lr - 144.0, top: left_r.top + 14.0, right: lr, bottom: left_r.top + 40.0 };
        c.fill(sw_r, 8.0, pal.sub_card);
        c.stroke(sw_r, 8.0, pal.border_soft, 1.0);
        let sw_t = Rect { left: sw_r.left + 2.0, top: sw_r.top + 2.0, right: sw_r.left + 76.0, bottom: sw_r.bottom - 2.0 };
        let sw_w = Rect { left: sw_t.right, top: sw_r.top + 2.0, right: sw_r.right - 2.0, bottom: sw_r.bottom - 2.0 };
        let on_acc = on_accent(self.accent);
        let t_on = self.qr_mode == QrMode::Text;
        let t_hov = self.hover == Hit::QrModeBtn(QrMode::Text);
        let w_hov = self.hover == Hit::QrModeBtn(QrMode::Wifi);
        if t_on {
            c.fill(sw_t, 6.0, self.accent);
            c.stroke(sw_t, 6.0, Color { a: 0.22, ..on_acc }, 1.0);
        } else if t_hov {
            c.fill(sw_t, 6.0, pal.control_hov);
        }
        if !t_on {
            c.fill(sw_w, 6.0, self.accent);
            c.stroke(sw_w, 6.0, Color { a: 0.22, ..on_acc }, 1.0);
        } else if w_hov {
            c.fill(sw_w, 6.0, pal.control_hov);
        }
        c.text("Text / Link", f_btn, sw_t, if t_on { on_acc } else if t_hov { pal.text } else { pal.sub });
        c.text("Wi-Fi", f_btn, sw_w, if !t_on { on_acc } else if w_hov { pal.text } else { pal.sub });
        self.hits.push((sw_t, Hit::QrModeBtn(QrMode::Text)));
        self.hits.push((sw_w, Hit::QrModeBtn(QrMode::Wifi)));
        c.line(lx, left_r.top + 48.0, lr, left_r.top + 48.0, pal.border_soft, 1.0);

        let mut qy = left_r.top + 56.0;
        match self.qr_mode {
            QrMode::Wifi => {
                c.text("Network Name (SSID)", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let ssid = self.qr_ssid.clone();
                self.draw_text_box(c, pal, f_body, Rect { left: lx, top: qy, right: lr, bottom: qy + 34.0 }, "qr_ssid", &ssid, "e.g. Home_5G", self.focus == Focus::QrWifiSsid, false, 0.0, Hit::QrFocus(Focus::QrWifiSsid));
                qy += 44.0;

                c.text("Password", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let pass = self.qr_pass.clone();
                let pr = Rect { left: lx, top: qy, right: lr - 36.0, bottom: qy + 34.0 };
                self.draw_text_box(c, pal, f_body, pr, "qr_pass", &pass, "Leave blank for open network", self.focus == Focus::QrWifiPass, !self.qr_show_pass, 0.0, Hit::QrFocus(Focus::QrWifiPass));
                self.draw_icon_btn(c, pal, f_ico, Rect { left: lr - 30.0, top: qy + 2.0, right: lr, bottom: qy + 32.0 }, if self.qr_show_pass { "\u{ED1A}" } else { "\u{E7B3}" }, self.qr_show_pass, Hit::QrTogglePass);
                qy += 44.0;

                c.text("Security", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let sr = Rect { left: lx, top: qy, right: lr, bottom: qy + 30.0 };
                c.fill(sr, 8.0, pal.sub_card);
                c.stroke(sr, 8.0, pal.border_soft, 1.0);
                let seg_w = (lr - lx - 4.0) / 3.0;
                for (i, (sec, lbl)) in [(WifiSec::Wpa, "WPA2 / WPA3"), (WifiSec::Wep, "WEP"), (WifiSec::Open, "Open")].into_iter().enumerate() {
                    let b = Rect { left: sr.left + 2.0 + i as f32 * seg_w, top: sr.top + 2.0, right: sr.left + 2.0 + (i + 1) as f32 * seg_w, bottom: sr.bottom - 2.0 };
                    let active = self.qr_sec == sec;
                    let hov = self.hover == Hit::QrSecBtn(sec);
                    if active {
                        c.fill(b, 6.0, Color { a: if self.dark { 0.24 } else { 0.14 }, ..self.accent });
                        c.stroke(b, 6.0, self.accent, 1.0);
                    } else if hov {
                        c.fill(b, 6.0, pal.control_hov);
                    }
                    c.text(lbl, f_btn, b, if active || hov { pal.text } else { pal.sub });
                    self.hits.push((b, Hit::QrSecBtn(sec)));
                }
            }
            QrMode::Text => {
                c.text("Text or URL", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let txt = self.qr_text.clone();
                self.draw_text_box(c, pal, f_body, Rect { left: lx, top: qy, right: lr, bottom: qy + 38.0 }, "qr_text", &txt, "https://example.com or any text", self.focus == Focus::QrText, false, 0.0, Hit::QrFocus(Focus::QrText));
            }
        }

        let sep_y = left_r.bottom - 146.0;
        c.line(lx, sep_y, lr, sep_y, pal.border_soft, 1.0);
        let qsize = 110.0;
        let qbox = Rect { left: lx, top: sep_y + 16.0, right: lx + qsize, bottom: sep_y + 16.0 + qsize };
        c.fill(qbox, 10.0, if self.qr_preview.is_some() { rgba(255, 255, 255, 1.0) } else { pal.sub_card });
        if let Some(ref im) = self.qr_preview {
            c.image(&im.px, im.w as i32, im.h as i32, Rect { left: qbox.left + 6.0, top: qbox.top + 6.0, right: qbox.right - 6.0, bottom: qbox.bottom - 6.0 }, false, false);
        } else {
            c.stroke(qbox, 10.0, pal.border, 1.0);
            c.text("\u{ED14}", &Font::new("Segoe Fluent Icons", 26.0, 400, true, self.scale), qbox, pal.muted);
        }

        let px = qbox.right + 16.0;
        let pay_txt = if self.qr_payload.is_empty() { "Live preview updates as you type" } else { crate::lang::keep(&self.qr_payload) };
        wrapped(c, pay_txt, f_sub, Rect { left: px, top: qbox.top + 4.0, right: lr, bottom: qbox.top + 56.0 }, if self.qr_payload.is_empty() { pal.muted } else { pal.sub });
        if self.qr_preview.is_some() {
            let bw = ((lr - px - 6.0) * 0.5).max(58.0);
            self.draw_button(c, pal, f_btn, Rect { left: px, top: qbox.bottom - 68.0, right: px + bw, bottom: qbox.bottom - 38.0 }, "Save PNG", true, Hit::QrSavePng);
            self.draw_button(c, pal, f_btn, Rect { left: px + bw + 6.0, top: qbox.bottom - 68.0, right: lr, bottom: qbox.bottom - 38.0 }, "Copy PNG", false, Hit::QrCopyImage);
            self.draw_button(c, pal, f_btn, Rect { left: px, top: qbox.bottom - 32.0, right: lr, bottom: qbox.bottom - 2.0 }, "Copy Payload", false, Hit::QrCopyPayload);
        }

        // Right Card: Read QR Code (Dropzone)
        chrome::draw_card(c, right_r, 12.0, self.dark, pal.card, pal.border);
        let rx = right_r.left + 18.0;
        let rr_x = right_r.right - 18.0;
        c.text("Read QR Code", f_sec, Rect { left: rx, top: right_r.top + 16.0, right: rr_x, bottom: right_r.top + 38.0 }, pal.text);
        c.line(rx, right_r.top + 46.0, rr_x, right_r.top + 46.0, pal.border_soft, 1.0);

        let drop_r = Rect { left: rx, top: right_r.top + 54.0, right: rr_x, bottom: right_r.bottom - 118.0 };
        c.fill(drop_r, 10.0, pal.well);
        c.stroke(drop_r, 10.0, pal.border, 1.0);
        let d_mid = (drop_r.top + drop_r.bottom) * 0.5;
        c.text("\u{ED14}", &Font::new("Segoe Fluent Icons", 26.0, 400, true, self.scale), Rect { left: drop_r.left, top: d_mid - 52.0, right: drop_r.right, bottom: d_mid - 16.0 }, pal.muted);
        c.text(if self.qr_busy { "Scanning image..." } else { "Drop image, open, paste, or scan screen" }, &Font::new("Segoe UI Variable Text", 12.0, 400, true, self.scale), Rect { left: drop_r.left + 14.0, top: d_mid - 12.0, right: drop_r.right - 14.0, bottom: d_mid + 12.0 }, pal.sub);

        let btn_w = ((drop_r.right - drop_r.left - 44.0) / 3.0).clamp(72.0, 110.0);
        let total_bw = btn_w * 3.0 + 16.0;
        let bx0 = drop_r.left + (drop_r.right - drop_r.left - total_bw) * 0.5;
        let by0 = d_mid + 20.0;
        self.draw_button(c, pal, f_btn, Rect { left: bx0, top: by0, right: bx0 + btn_w, bottom: by0 + 30.0 }, "Open Image", false, Hit::QrScanFile);
        self.draw_button(c, pal, f_btn, Rect { left: bx0 + btn_w + 8.0, top: by0, right: bx0 + btn_w * 2.0 + 8.0, bottom: by0 + 30.0 }, "Paste", false, Hit::QrScanClipboard);
        self.draw_button(c, pal, f_btn, Rect { left: bx0 + btn_w * 2.0 + 16.0, top: by0, right: bx0 + total_bw, bottom: by0 + 30.0 }, "Scan Screen", true, Hit::QrScanScreen);

        c.text("Decoded Result", f_sub, Rect { left: rx, top: drop_r.bottom + 14.0, right: rr_x, bottom: drop_r.bottom + 32.0 }, pal.sub);
        let res_r = Rect { left: rx, top: drop_r.bottom + 34.0, right: rr_x, bottom: right_r.bottom - 38.0 };
        c.fill(res_r, 9.0, pal.sub_card);
        c.stroke(res_r, 9.0, pal.border_soft, 1.0);
        let has_dec = !self.qr_decoded.is_empty();
        let copy_w = if has_dec { 66.0 } else { 0.0 };
        if has_dec {
            c.text(crate::lang::keep(&self.qr_decoded), f_body, Rect { left: res_r.left + 12.0, top: res_r.top, right: res_r.right - copy_w - 14.0, bottom: res_r.bottom }, pal.text);
            self.draw_button(c, pal, f_btn, Rect { left: res_r.right - copy_w - 6.0, top: res_r.top + 8.0, right: res_r.right - 6.0, bottom: res_r.bottom - 8.0 }, "Copy", false, Hit::QrCopyDecoded);
        } else {
            c.text("Result will appear here", f_body, Rect { left: res_r.left + 12.0, top: res_r.top, right: res_r.right - 12.0, bottom: res_r.bottom }, pal.muted);
        }

        if self.qr_decoded.starts_with("http://") || self.qr_decoded.starts_with("https://") {
            self.draw_button(c, pal, f_btn, Rect { left: rr_x - 94.0, top: right_r.bottom - 32.0, right: rr_x, bottom: right_r.bottom - 8.0 }, "Open Link", true, Hit::QrOpenLink);
        }
        self.draw_status_line(c, pal, f_sub, Rect { left: rx, top: right_r.bottom - 30.0, right: rr_x - 104.0, bottom: right_r.bottom - 10.0 });
    }

    fn hit_at(&self, x: f32, y: f32) -> Hit {
        for &(r, h) in self.hits.iter().rev() {
            if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                return h;
            }
        }
        Hit::None
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        STATE.with(|c| {
            if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                st.dark = want_dark();
                st.accent = accent_color();
                apply_frame(h, st.dark, true);
                let _ = InvalidateRect(Some(h), None, false);
            }
        });
        return LRESULT(0);
    }

    match msg {
        WM_NCCALCSIZE | WM_NCHITTEST | WM_NCMOUSEMOVE | 0x02A2 | WM_NCLBUTTONDOWN => {
            if msg == WM_NCHITTEST {
                let over_tabs = STATE.with(|c| {
                    c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| {
                        let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
                        let _ = ScreenToClient(h, &mut pt);
                        let (dx, dy) = (pt.x as f32 / st.scale.max(0.5), pt.y as f32 / st.scale.max(0.5));
                        dx >= st.tabs_rect.left && dx <= st.tabs_rect.right && dy >= st.tabs_rect.top && dy <= st.tabs_rect.bottom
                    })
                });
                if over_tabs {
                    return LRESULT(HTCLIENT as isize);
                }
            }
            let mut handled = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    handled = chrome::handle_nc_msg(h, msg, wp, lp, st.scale, st.w, st.h, 0.0, st.w - chrome::STRIP_W, &mut st.cap_hot);
                } else if msg == WM_NCCALCSIZE {
                    handled = Some(chrome::nc_calc_size(h, wp, lp));
                }
            });
            if let Some(res) = handled {
                return res;
            }
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                let cursor_id = state(|st| st.desired_cursor(st.hover_pos.0, st.hover_pos.1)).unwrap_or(IDC_ARROW);
                if let Ok(cur) = LoadCursorW(None, cursor_id) {
                    SetCursor(Some(cur));
                    return LRESULT(1);
                }
            }
        }
        WM_TIMER => {
            if wp.0 == TIMER_CARET {
                state(|st| st.caret_on = !st.caret_on);
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        WM_KILLFOCUS => {
            state(|st| {
                st.set_focus(Focus::None);
                st.pdf_dragging_sel = false;
                st.pdf_dragging_sb = false;
            });
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wp.0 as *mut _);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len > 0 {
                    let mut buf = vec![0u16; len as usize + 1];
                    DragQueryFileW(hdrop, i, Some(&mut buf));
                    let s = String::from_utf16_lossy(&buf[..len as usize]);
                    paths.push(PathBuf::from(s));
                }
            }
            DragFinish(hdrop);
            state(|st| st.handle_dropped_files(paths));
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            state(|st| {
                st.w = (pw / st.scale).max(1.0);
                st.h = (ph / st.scale).max(1.0);
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            state(|st| st.scale = (dpi.max(96) as f32) / 96.0);
            let _ = SetWindowPos(h, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            crate::app_frame::keep_min_size(h, lp, 560.0, 440.0);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(h, &mut ps);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_WORKER => {
            state(|st| st.drain_messages());
            if let Some(path) = state(|st| st.pdf_locked.take()).flatten() {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if let Some(p) = prompt_text(h, &name, &crate::lang::tr("Password of this PDF:"), "").filter(|p| !p.is_empty()) {
                    state(|st| st.open_pdf(path, Some(p)));
                }
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if !st.tracking {
                        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let (dx, dy) = (px / st.scale, py / st.scale);
                    st.hover_pos = (dx, dy);

                    // Dragging PDF scrollbar thumb
                    if st.pdf_dragging_sb && st.scroll_most > 0.0 {
                        let th = (st.pdf_sb_thumb.bottom - st.pdf_sb_thumb.top).max(20.0);
                        let travel = (st.pdf_sb_track.bottom - st.pdf_sb_track.top - th).max(1.0);
                        let frac = ((dy - st.pdf_sb_drag_off - st.pdf_sb_track.top) / travel).clamp(0.0, 1.0);
                        st.scroll = frac * st.scroll_most;
                        let _ = InvalidateRect(Some(h), None, false);
                        return;
                    }
                    // Dragging PDF markup / redaction / ink stroke
                    if let Some(draw_slot) = st.pdf_draw_slot {
                        if let Some((slot, _, nx, ny)) = st.pdf_canvas_point_at(dx, dy) {
                            if slot == draw_slot {
                                st.pdf_draw_cur = (nx, ny);
                                if st.pdf_tool == PdfTool::Ink {
                                    let push = st.pdf_draw_ink.last().is_none_or(|&(lx, ly)| (lx - nx).hypot(ly - ny) > 0.003);
                                    if push {
                                        st.pdf_draw_ink.push((nx, ny));
                                    }
                                }
                                let _ = InvalidateRect(Some(h), None, false);
                            }
                        }
                        return;
                    }
                    // Dragging PDF text selection
                    if st.pdf_dragging_sel {
                        if let Some((pg, wi)) = st.pdf_word_hit_at(dx, dy, true) {
                            if let Some(ref mut sel) = st.pdf_sel {
                                if sel.page == pg && sel.focus != wi {
                                    sel.focus = wi;
                                    let _ = InvalidateRect(Some(h), None, false);
                                }
                            }
                        }
                        return;
                    }

                    let cap_changed = chrome::update_client_caption_hover(dx, dy, st.w, &mut st.cap_hot);
                    let hit = st.hit_at(dx, dy);
                    if hit != st.hover || cap_changed {
                        st.hover = hit;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            state(|st| {
                st.tracking = false;
                st.hover = Hit::None;
                st.cap_hot = None;
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = f32::from((wp.0 >> 16) as u16 as i16) / 120.0;
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = ScreenToClient(h, &mut pt);
            if wp.0 & 8 != 0 {
                handle_click(h, if delta > 0.0 { Hit::PdfZoomIn } else { Hit::PdfZoomOut });
            } else {
                state(|st| {
                    let (dx, dy) = (pt.x as f32 / st.scale.max(0.5), pt.y as f32 / st.scale.max(0.5));
                    if st.tab == Tab::Pdf && st.pdf_meta.is_some() && st.pdf_sidebar
                        && dx >= st.pdf_side_rect.left && dx <= st.pdf_side_rect.right && dy >= st.pdf_side_rect.top
                    {
                        st.pdf_side_scroll = (st.pdf_side_scroll - delta * 68.0).clamp(0.0, st.pdf_side_scroll_most);
                    } else if st.tab == Tab::Backup
                        && dx >= st.bk_list_rect.left && dx <= st.bk_list_rect.right
                        && dy >= st.bk_list_rect.top && dy <= st.bk_list_rect.bottom
                    {
                        st.bk_scroll = (st.bk_scroll - delta * 54.0).clamp(0.0, st.bk_scroll_most);
                    } else {
                        st.scroll = (st.scroll - delta * 88.0).clamp(0.0, st.scroll_most);
                    }
                });
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            state(|st| {
                let (dx, dy) = (px / st.scale, py / st.scale);
                let hit = st.hit_at(dx, dy);
                match hit {
                    Hit::PdfSearchBox => {
                        st.set_focus(Focus::PdfSearch);
                        text_edit::key("pdf_search", &mut st.pdf_search_text, 0x41, 128);
                    }
                    Hit::None if st.tab == Tab::Pdf && st.pdf_meta.is_some() => {
                        if let Some((pg, wi)) = st.pdf_word_hit_at(dx, dy, false) {
                            st.pdf_sel = Some(PdfTextSel { page: pg, anchor: wi, focus: wi });
                        }
                    }
                    _ => {}
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let (dx, dy) = state(|st| (px / st.scale, py / st.scale)).unwrap_or((px, py));
            let cap_consumed = state(|st| chrome::handle_client_caption_click(h, dx, dy, st.w)).unwrap_or(false);
            if cap_consumed {
                return LRESULT(0);
            }

            // Close context menu on any outside click
            let hit = state(|st| st.hit_at(dx, dy)).unwrap_or(Hit::None);
            if !matches!(hit, Hit::PdfCtxItem(_)) {
                state(|st| st.pdf_ctx = None);
            }

            // Check PDF draggable scrollbar click/drag first
            let sb_started = state(|st| {
                if st.tab == Tab::Pdf && st.pdf_meta.is_some() && st.scroll_most > 0.0
                    && dx >= st.pdf_sb_track.left - 5.0 && dx <= st.pdf_sb_track.right + 4.0
                    && dy >= st.pdf_sb_track.top && dy <= st.pdf_sb_track.bottom
                {
                    if dy >= st.pdf_sb_thumb.top && dy <= st.pdf_sb_thumb.bottom {
                        st.pdf_sb_drag_off = dy - st.pdf_sb_thumb.top;
                    } else {
                        let th = (st.pdf_sb_thumb.bottom - st.pdf_sb_thumb.top).max(20.0);
                        st.pdf_sb_drag_off = th * 0.5;
                        let travel = (st.pdf_sb_track.bottom - st.pdf_sb_track.top - th).max(1.0);
                        st.scroll = (((dy - st.pdf_sb_drag_off - st.pdf_sb_track.top) / travel).clamp(0.0, 1.0)) * st.scroll_most;
                    }
                    st.pdf_dragging_sb = true;
                    SetCapture(h);
                    true
                } else {
                    false
                }
            }).unwrap_or(false);
            if sb_started {
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }

            // Check PDF markup/redaction/ink or drag text selection when clicking directly on PDF canvas
            if hit == Hit::None && state(|st| st.tab == Tab::Pdf && st.pdf_meta.is_some()) == Some(true) {
                let tool = state(|st| st.pdf_tool).unwrap_or(PdfTool::Select);
                if tool == PdfTool::Note {
                    if let Some((_, src, nx, ny)) = state(|st| st.pdf_canvas_point_at(dx, dy)).flatten() {
                        if let Some(note) = prompt_text(h, &crate::lang::tr("Sticky Note"), &crate::lang::tr("Note text:"), "").filter(|s| !s.trim().is_empty()) {
                            state(|st| {
                                st.pdf_anns.entry(src).or_default().push(pdf::PdfAnnotation::Note { x: nx, y: ny, text: note.trim().to_string() });
                                st.pdf_dirty = true;
                                st.flash_status("Note added (Ctrl+S to save)");
                            });
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return LRESULT(0);
                    }
                } else if tool == PdfTool::Text {
                    if let Some((_, src, nx, ny)) = state(|st| st.pdf_canvas_point_at(dx, dy)).flatten() {
                        if let Some(txt) = prompt_text(h, &crate::lang::tr("Fill Text"), &crate::lang::tr("Text to place on page:"), "").filter(|s| !s.trim().is_empty()) {
                            state(|st| {
                                st.pdf_anns.entry(src).or_default().push(pdf::PdfAnnotation::Text {
                                    x: nx,
                                    y: ny,
                                    text: txt.trim().to_string(),
                                    color: 0x000F_172A,
                                });
                                st.pdf_dirty = true;
                                st.flash_status("Text added (Ctrl+S to save)");
                            });
                        }
                        let _ = InvalidateRect(Some(h), None, false);
                        return LRESULT(0);
                    }
                } else if tool == PdfTool::StampSig {
                    if let Some((_, src, nx, ny)) = state(|st| st.pdf_canvas_point_at(dx, dy)).flatten() {
                        state(|st| {
                            if st.pdf_saved_sig.len() < 2 {
                                st.flash_status("Draw with Sign first, then More -> Save Last Ink as My Signature");
                            } else {
                                let w_sig = 0.18f32;
                                let h_sig = 0.065f32;
                                let pts: Vec<(f32, f32)> = st
                                    .pdf_saved_sig
                                    .iter()
                                    .map(|&(sx, sy)| ((nx + (sx - 0.5) * w_sig).clamp(0.01, 0.99), (ny + (sy - 0.5) * h_sig).clamp(0.01, 0.99)))
                                    .collect();
                                st.pdf_anns.entry(src).or_default().push(pdf::PdfAnnotation::Ink { pts, color: 0x001E_40AF });
                                st.pdf_dirty = true;
                                st.flash_status("Stamped saved signature (Ctrl+S to save)");
                            }
                        });
                        let _ = InvalidateRect(Some(h), None, false);
                        return LRESULT(0);
                    }
                } else if tool != PdfTool::Select {
                    let started = state(|st| {
                        st.set_focus(Focus::None);
                        st.pdf_more_open = false;
                        if let Some((slot, _, nx, ny)) = st.pdf_canvas_point_at(dx, dy) {
                            st.pdf_draw_slot = Some(slot);
                            st.pdf_draw_start = (nx, ny);
                            st.pdf_draw_cur = (nx, ny);
                            st.pdf_draw_ink.clear();
                            if st.pdf_tool == PdfTool::Ink {
                                st.pdf_draw_ink.push((nx, ny));
                            }
                            SetCapture(h);
                            true
                        } else {
                            false
                        }
                    }).unwrap_or(false);
                    if started {
                        let _ = InvalidateRect(Some(h), None, false);
                        return LRESULT(0);
                    }
                }
                state(|st| {
                    st.set_focus(Focus::None);
                    st.pdf_more_open = false;
                    if let Some((pg, wi)) = st.pdf_word_hit_at(dx, dy, false) {
                        st.pdf_sel = Some(PdfTextSel { page: pg, anchor: wi, focus: wi });
                        st.pdf_dragging_sel = true;
                        SetCapture(h);
                    } else {
                        st.pdf_sel = None;
                    }
                });
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }

            handle_click(h, hit);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let was = state(|st| {
                let mut w = st.pdf_dragging_sel || st.pdf_dragging_sb;
                if let Some(slot) = st.pdf_draw_slot.take() {
                    w = true;
                    let (src, _) = st.slot_source(slot);
                    match st.pdf_tool {
                        PdfTool::Ink => {
                            if st.pdf_draw_ink.len() >= 2 {
                                let pts = std::mem::take(&mut st.pdf_draw_ink);
                                st.pdf_anns.entry(src).or_default().push(pdf::PdfAnnotation::Ink { pts, color: 0x001E_40AF });
                                st.pdf_dirty = true;
                            }
                        }
                        PdfTool::Highlight | PdfTool::Underline | PdfTool::Redact => {
                            let x0 = st.pdf_draw_start.0.min(st.pdf_draw_cur.0);
                            let y0 = st.pdf_draw_start.1.min(st.pdf_draw_cur.1);
                            let rw = (st.pdf_draw_start.0 - st.pdf_draw_cur.0).abs();
                            let rh = (st.pdf_draw_start.1 - st.pdf_draw_cur.1).abs();
                            if rw > 0.008 && rh > 0.005 {
                                let ann = match st.pdf_tool {
                                    PdfTool::Highlight => pdf::PdfAnnotation::Highlight { x: x0, y: y0, w: rw, h: rh, color: 0x00FA_CC15 },
                                    PdfTool::Underline => pdf::PdfAnnotation::Underline { x: x0, y: y0, w: rw, h: rh, color: 0x00EF_4444 },
                                    _ => pdf::PdfAnnotation::Redact { x: x0, y: y0, w: rw, h: rh },
                                };
                                st.pdf_anns.entry(src).or_default().push(ann);
                                st.pdf_dirty = true;
                            }
                        }
                        _ => {}
                    }
                    st.pdf_draw_ink.clear();
                }
                st.pdf_dragging_sel = false;
                st.pdf_dragging_sb = false;
                w
            }).unwrap_or(false);
            if was {
                let _ = ReleaseCapture();
                let _ = InvalidateRect(Some(h), None, false);
                return LRESULT(0);
            }
        }
        WM_RBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            state(|st| {
                let (dx, dy) = (px / st.scale, py / st.scale);
                if st.tab == Tab::Pdf && st.pdf_meta.is_some() && dy > chrome::TITLE_H + 40.0 + st.pdf_subbar_h() {
                    st.pdf_more_open = false;
                    st.pdf_ctx = Some((dx, dy));
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_CHAR => {
            let unit = wp.0 as u16;
            let changed = state(|st| match st.focus {
                Focus::PdfSearch => {
                    let ch = text_edit::typed("pdf_search", &mut st.pdf_search_text, unit, 128);
                    if ch {
                        st.caret_on = true;
                        st.update_live_hits();
                    }
                    ch
                }
                Focus::QrText => {
                    let ch = text_edit::typed("qr_text", &mut st.qr_text, unit, 400);
                    if ch { st.caret_on = true; st.rebuild_qr(); }
                    ch
                }
                Focus::QrWifiSsid => {
                    let ch = text_edit::typed("qr_ssid", &mut st.qr_ssid, unit, 64);
                    if ch { st.caret_on = true; st.rebuild_qr(); }
                    ch
                }
                Focus::QrWifiPass => {
                    let ch = text_edit::typed_secret("qr_pass", &mut st.qr_pass, unit, 128);
                    if ch { st.caret_on = true; st.rebuild_qr(); }
                    ch
                }
                Focus::None => false,
            }).unwrap_or(false);
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            // SAFETY: reads this thread's keyboard state.
            let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
            let ctrl = held(VK_CONTROL);
            let shift = held(VK_SHIFT);
            let focus = state(|st| st.focus).unwrap_or(Focus::None);

            if focus != Focus::None {
                if vk == VK_ESCAPE {
                    state(|st| st.set_focus(Focus::None));
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                if vk == VK_RETURN {
                    if focus == Focus::PdfSearch {
                        state(|st| st.run_pdf_search());
                    } else {
                        state(|st| st.rebuild_qr());
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                if vk == VK_F3 && focus == Focus::PdfSearch {
                    state(|st| st.step_match(if shift { -1 } else { 1 }));
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                if vk == VK_TAB && matches!(focus, Focus::QrWifiSsid | Focus::QrWifiPass) {
                    state(|st| st.set_focus(if focus == Focus::QrWifiSsid { Focus::QrWifiPass } else { Focus::QrWifiSsid }));
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                let handled = state(|st| match st.focus {
                    Focus::PdfSearch => {
                        let ch = text_edit::key("pdf_search", &mut st.pdf_search_text, vk.0, 128);
                        if ch { st.caret_on = true; st.update_live_hits(); }
                        ch
                    }
                    Focus::QrText => {
                        let ch = text_edit::key("qr_text", &mut st.qr_text, vk.0, 400);
                        if ch { st.caret_on = true; st.rebuild_qr(); }
                        ch
                    }
                    Focus::QrWifiSsid => {
                        let ch = text_edit::key("qr_ssid", &mut st.qr_ssid, vk.0, 64);
                        if ch { st.caret_on = true; st.rebuild_qr(); }
                        ch
                    }
                    Focus::QrWifiPass => {
                        let ch = text_edit::key_secret("qr_pass", &mut st.qr_pass, vk.0, 128);
                        if ch { st.caret_on = true; st.rebuild_qr(); }
                        ch
                    }
                    Focus::None => false,
                }).unwrap_or(false);
                if handled {
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
            }

            let cur_tab = state(|st| st.tab).unwrap_or(Tab::Pdf);
            let pdf = cur_tab == Tab::Pdf;
            let hit = match vk {
                VK_ESCAPE => {
                    state(|st| {
                        st.pdf_more_open = false;
                        st.pdf_ctx = None;
                        st.pdf_sel = None;
                        st.pdf_tool = PdfTool::Select;
                        st.pdf_draw_slot = None;
                        st.pdf_draw_ink.clear();
                    });
                    Hit::None
                }
                VIRTUAL_KEY(0x4E) if ctrl && pdf => Hit::PdfFromClipboard,
                VIRTUAL_KEY(0x4E) if ctrl && cur_tab == Tab::Scanner => Hit::ScanClipboard,
                VIRTUAL_KEY(0x53) if ctrl && pdf => Hit::PdfSaveEdited,
                VIRTUAL_KEY(0x42) if ctrl && pdf => Hit::PdfBookmarkToggle,
                VIRTUAL_KEY(0x57) if ctrl && pdf => {
                    state(|st| {
                        if !st.pdf_tabs.is_empty() {
                            let idx = st.pdf_tab_idx;
                            st.close_pdf_tab(idx);
                        }
                    });
                    Hit::None
                }
                VK_TAB if ctrl && pdf => {
                    state(|st| {
                        if st.pdf_tabs.len() > 1 {
                            let next = (st.pdf_tab_idx + 1) % st.pdf_tabs.len();
                            st.switch_pdf_tab(next);
                        }
                    });
                    Hit::None
                }
                VIRTUAL_KEY(0x43) if ctrl && pdf => {
                    state(|st| st.copy_selected_pdf_text());
                    Hit::None
                }
                VIRTUAL_KEY(0x41) if ctrl && pdf => {
                    state(|st| st.select_all_on_pdf_page());
                    Hit::None
                }
                VIRTUAL_KEY(0x43) if ctrl && cur_tab == Tab::Scanner => Hit::ScanCopyOcr,
                VK_F3 if pdf => {
                    state(|st| st.step_match(if shift { -1 } else { 1 }));
                    Hit::None
                }
                VK_LEFT | VK_PRIOR if pdf => {
                    state(|st| st.jump_to_page(st.pdf_page.saturating_sub(1)));
                    Hit::None
                }
                VK_RIGHT | VK_NEXT if pdf => {
                    state(|st| st.jump_to_page(st.pdf_page + 1));
                    Hit::None
                }
                VK_LEFT if cur_tab == Tab::Scanner => Hit::ScanPrev,
                VK_RIGHT if cur_tab == Tab::Scanner => Hit::ScanNext,
                VK_UP | VK_DOWN => {
                    let by = if vk == VK_UP { -72.0 } else { 72.0 };
                    state(|st| st.scroll = (st.scroll + by).clamp(0.0, st.scroll_most));
                    Hit::None
                }
                VK_HOME if pdf => {
                    state(|st| st.jump_to_page(0));
                    Hit::None
                }
                VK_END if pdf => {
                    state(|st| st.jump_to_page(u32::MAX));
                    Hit::None
                }
                VIRTUAL_KEY(0x4F) if ctrl => Hit::PdfOpen,
                VIRTUAL_KEY(0x46) if ctrl && pdf => Hit::PdfSearchBox,
                VIRTUAL_KEY(0x50) if ctrl && pdf => Hit::PdfPrint,
                VK_OEM_PLUS | VK_ADD if ctrl && pdf => Hit::PdfZoomIn,
                VK_OEM_MINUS | VK_SUBTRACT if ctrl && pdf => Hit::PdfZoomOut,
                _ => Hit::None,
            };
            if hit == Hit::PdfOpen {
                state(|st| st.tab = Tab::Pdf);
            }
            // A key without a command is no click beside the boxes: that would take the focus from the box before the
            // letter (`WM_CHAR`) arrives.
            if hit != Hit::None {
                handle_click(h, hit);
            }
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_CLOSE => {
            state(|st| st.set_focus(Focus::None));
            save_window(h, "ToolsWindow", None);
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

fn wrapped(c: &Canvas, s: &str, f: &Font, r: Rect, ink: Color) {
    let s = crate::lang::tr(s);
    let mut line = String::new();
    let mut y = r.top;
    let mut put = |line: &str| {
        if !line.is_empty() && y + 18.0 <= r.bottom + 2.0 {
            c.text(crate::lang::keep(line), f, Rect { left: r.left, top: y, right: r.right, bottom: y + 18.0 }, ink);
            y += 19.0;
        }
    };
    for part in s.split_inclusive('\n') {
        for w in part.split_whitespace() {
            let longer = if line.is_empty() { w.to_string() } else { format!("{line} {w}") };
            if !line.is_empty() && c.text_w(crate::lang::keep(&longer), f) > r.right - r.left {
                put(&line);
                line = w.to_string();
            } else {
                line = longer;
            }
        }
        if part.ends_with('\n') {
            put(&line);
            line.clear();
        }
    }
    put(&line);
}

fn state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|c| c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()).map(|st| f(st)))
}

fn written((pages, pictures): pdf::Written) -> String {
    match (pages, pictures) {
        (_, true) => "Saved. One of the files could not be copied, so its pages are pictures now and their text cannot be selected".into(),
        (1, _) => "Saved 1 page".into(),
        (n, _) => format!("Saved {n} pages"),
    }
}

fn handle_click(h: HWND, hit: Hit) {
    if !matches!(
        hit,
        Hit::PdfMoreToggle
            | Hit::PdfSplit
            | Hit::PdfMerge
            | Hit::PdfSaveEdited
            | Hit::PdfSaveSig
            | Hit::PdfStampDate
            | Hit::PdfSetWatermark
            | Hit::PdfTogglePageNums
            | Hit::PdfFromClipboard
            | Hit::PdfBookmarkToggle
            | Hit::PdfCompress(_)
            | Hit::PdfProtect
    ) {
        state(|st| st.pdf_more_open = false);
    }
    if !matches!(hit, Hit::PdfSearchBox | Hit::PdfSearchRun | Hit::PdfSearchClear | Hit::PdfMatchPrev | Hit::PdfMatchNext | Hit::QrFocus(_)) {
        state(|st| st.set_focus(Focus::None));
    }

    match hit {
        Hit::None => {}
        Hit::Tab(t) => {
            state(|st| {
                st.tab = t;
                st.scroll = 0.0;
                st.scroll_most = 0.0;
                st.status.clear();
                st.status_until = None;
                st.pdf_ctx = None;
                match t {
                    Tab::Scanner => st.load_scanners(false),
                    Tab::Backup => st.load_backup(false),
                    Tab::Qr => st.rebuild_qr(),
                    Tab::Pdf => {}
                }
            });
        }
        Hit::PdfSidebarToggle => { state(|st| st.pdf_sidebar = !st.pdf_sidebar); }
        Hit::PdfSideTab(t) => {
            state(|st| {
                st.pdf_side_tab = t;
                st.pdf_side_scroll = 0.0;
            });
        }
        Hit::PdfOpen => {
            if let Some(p) = img::open_file_dialog(h, "PDF files (*.pdf)", "*.pdf") {
                state(|st| st.open_pdf(p, None));
            }
        }
        Hit::PdfTabSelect(idx) => { state(|st| st.switch_pdf_tab(idx)); }
        Hit::PdfTabClose(idx) => { state(|st| st.close_pdf_tab(idx)); }
        Hit::PdfFromClipboard => {
            state(|st| st.pdf_more_open = false);
            match pdf::clipboard_image_bgra() {
                Ok(im) => {
                    let dir = std::env::temp_dir().join("AetherRS");
                    let _ = std::fs::create_dir_all(&dir);
                    let tmp = dir.join(format!(
                        "clipboard-{}.pdf",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs())
                    ));
                    match pdf::write_images_as_pdf(&[im], &tmp) {
                        Ok(()) => {
                            state(|st| {
                                st.tab = Tab::Pdf;
                                st.open_pdf(tmp, None);
                                st.flash_status("Created PDF from clipboard");
                            });
                        }
                        Err(e) => { state(|st| st.flash_status(e)); }
                    }
                }
                Err(e) => { state(|st| st.flash_status(e)); }
            }
        }
        Hit::PdfViewModeBtn(vm) => {
            state(|st| {
                st.pdf_view_mode = vm;
                let pg = st.pdf_page;
                st.jump_to_page(pg);
            });
        }
        Hit::PdfToolBtn(tool) => {
            state(|st| {
                st.pdf_tool = if st.pdf_tool == tool && tool != PdfTool::Select { PdfTool::Select } else { tool };
                st.pdf_sel = None;
                st.pdf_draw_slot = None;
                st.pdf_draw_ink.clear();
            });
        }
        Hit::PdfSaveEdited => {
            state(|st| st.pdf_more_open = false);
            let Some((m, order, anns, opts)) = state(|st| {
                let m = st.pdf_meta.clone()?;
                let mut ord = st.pdf_order.clone();
                if ord.is_empty() {
                    ord = (0..m.page_count).map(|p| (p, 0)).collect();
                }
                let global_deg = (st.pdf_rot as u16) * 90;
                if global_deg != 0 {
                    for (_, deg) in &mut ord {
                        *deg = (*deg + global_deg) % 360;
                    }
                }
                let opts = pdf::SavePdfOptions {
                    watermark: (!st.pdf_watermark.trim().is_empty()).then(|| st.pdf_watermark.trim().to_string()),
                    page_numbers: st.pdf_page_nums,
                };
                Some((m, ord, st.pdf_anns.clone(), opts))
            }).flatten() else { return };
            let stem = m.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Document".into());
            if let Some(out) = img::save_file_dialog(h, &format!("{stem} (Edited).pdf"), "PDF files (*.pdf)", "*.pdf") {
                state(|st| {
                    st.status = "Saving edited PDF...".into();
                    st.pdf_dirty = false;
                    st.spawn_job(move || Msg::PdfOpDone(pdf::save_edited_pdf_with_opts(&m, &order, &anns, &opts, &out).map(written)));
                });
            }
        }
        Hit::PdfSaveSig => {
            state(|st| {
                st.pdf_more_open = false;
                let (cur_src, _) = st.slot_source(st.pdf_page as usize);
                let found = st
                    .pdf_anns
                    .get(&cur_src)
                    .and_then(|list| {
                        list.iter().rev().find_map(|a| match a {
                            pdf::PdfAnnotation::Ink { pts, .. } if pts.len() >= 2 => Some(pts.clone()),
                            _ => None,
                        })
                    })
                    .or_else(|| {
                        st.pdf_anns.values().flat_map(|list| list.iter().rev()).find_map(|a| match a {
                            pdf::PdfAnnotation::Ink { pts, .. } if pts.len() >= 2 => Some(pts.clone()),
                            _ => None,
                        })
                    });
                match found {
                    Some(pts) => match pdf::save_signature_strokes(&pts) {
                        Ok(norm) => {
                            st.pdf_saved_sig = norm;
                            st.flash_status("Saved personal signature (ready for 1-click Stamp)");
                        }
                        Err(e) => st.flash_status(e),
                    },
                    None => st.flash_status("Draw a signature with Sign tool first"),
                }
            });
        }
        Hit::PdfStampDate => {
            state(|st| {
                st.pdf_more_open = false;
                let (src, _) = st.slot_source(st.pdf_page as usize);
                let date = pdf::today_date_string();
                st.pdf_anns.entry(src).or_default().push(pdf::PdfAnnotation::Text {
                    x: 0.72,
                    y: 0.88,
                    text: date.clone(),
                    color: 0x001E_40AF,
                });
                st.pdf_dirty = true;
                st.flash_status(format!("Stamped date {date} on page {}", st.pdf_page + 1));
            });
        }
        Hit::PdfSetWatermark => {
            state(|st| st.pdf_more_open = false);
            let cur = state(|st| st.pdf_watermark.clone()).unwrap_or_default();
            if let Some(txt) = prompt_text(h, &crate::lang::tr("PDF Watermark"), &crate::lang::tr("Diagonal watermark text (leave empty to clear):"), &cur) {
                state(|st| {
                    st.pdf_watermark = txt.trim().to_string();
                    st.pdf_dirty = true;
                    if st.pdf_watermark.is_empty() {
                        st.flash_status("Watermark cleared");
                    } else {
                        st.flash_status(format!("Watermark set: {} (applied on Ctrl+S)", st.pdf_watermark));
                    }
                });
            }
        }
        Hit::PdfTogglePageNums => {
            state(|st| {
                st.pdf_more_open = false;
                st.pdf_page_nums = !st.pdf_page_nums;
                st.pdf_dirty = true;
                st.flash_status(if st.pdf_page_nums {
                    "Page numbers (1 / N) will be burned on Save"
                } else {
                    "Page numbers on Save disabled"
                });
            });
        }
        Hit::PdfCompress(preset) => {
            state(|st| st.pdf_more_open = false);
            let Some(m) = state(|st| st.pdf_meta.clone()).flatten() else { return };
            let stem = m.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Document".into());
            if let Some(out) = img::save_file_dialog(h, &format!("{stem} (Compressed).pdf"), "PDF files (*.pdf)", "*.pdf") {
                state(|st| {
                    st.status = format!("Compressing ({})...", preset.label());
                    st.spawn_job(move || {
                        Msg::PdfOpDone(pdf::compress_pdf(&m, preset, &out).map(|(old_b, new_b)| {
                            format!(
                                "Compressed {} → {}",
                                aether_core::fmt::fmt_bytes(old_b),
                                aether_core::fmt::fmt_bytes(new_b),
                            )
                        }))
                    });
                });
            }
        }
        Hit::PdfProtect => {
            state(|st| st.pdf_more_open = false);
            let Some(m) = state(|st| st.pdf_meta.clone()).flatten() else { return };
            let Some(pw) = prompt_text(h, &crate::lang::tr("Protect PDF"), &crate::lang::tr("Set password to encrypt this PDF:"), "").filter(|s| !s.is_empty()) else { return };
            let stem = m.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Document".into());
            if let Some(out) = img::save_file_dialog(h, &format!("{stem} (Protected).pdf"), "PDF files (*.pdf)", "*.pdf") {
                state(|st| {
                    st.status = "Encrypting PDF...".into();
                    st.spawn_job(move || Msg::PdfOpDone(pdf::encrypt_pdf_file(&m, &pw, &out).map(|()| "PDF encrypted with password".into())));
                });
            }
        }
        Hit::PdfBookmarkToggle => {
            state(|st| {
                st.pdf_more_open = false;
                let (src, _) = st.slot_source(st.pdf_page as usize);
                if st.pdf_bookmarks.remove(&src) {
                    st.flash_status("Bookmark removed");
                } else {
                    st.pdf_bookmarks.insert(src);
                    st.flash_status(format!("Bookmarked page {}", st.pdf_page + 1));
                }
            });
        }
        Hit::PdfPageUp(slot) => {
            state(|st| {
                if slot > 0 && slot < st.pdf_order.len() {
                    st.pdf_order.swap(slot - 1, slot);
                    st.pdf_page = (slot - 1) as u32;
                    st.pdf_dirty = true;
                }
            });
        }
        Hit::PdfPageDown(slot) => {
            state(|st| {
                if slot + 1 < st.pdf_order.len() {
                    st.pdf_order.swap(slot, slot + 1);
                    st.pdf_page = (slot + 1) as u32;
                    st.pdf_dirty = true;
                }
            });
        }
        Hit::PdfPageRot(slot) => {
            state(|st| {
                if let Some((_, deg)) = st.pdf_order.get_mut(slot) {
                    *deg = (*deg + 90) % 360;
                    st.pdf_dirty = true;
                }
            });
        }
        Hit::PdfPageDel(slot) => {
            state(|st| {
                if st.pdf_order.len() <= 1 {
                    st.flash_status("Cannot delete the last page");
                } else if slot < st.pdf_order.len() {
                    st.pdf_order.remove(slot);
                    if st.pdf_page as usize >= st.pdf_order.len() {
                        st.pdf_page = st.pdf_order.len().saturating_sub(1) as u32;
                    }
                    st.pdf_dirty = true;
                }
            });
        }
        Hit::PdfPageStar(slot) => {
            state(|st| {
                let (src, _) = st.slot_source(slot);
                if !st.pdf_bookmarks.remove(&src) {
                    st.pdf_bookmarks.insert(src);
                }
            });
        }
        Hit::PdfOutlineJump(idx) => {
            state(|st| {
                if let Some(pg) = st.pdf_outline.get(idx).map(|e| e.page as u32) {
                    let slot = st.slot_for_source(pg) as u32;
                    st.jump_to_page(slot);
                }
            });
        }
        Hit::PdfAnnRemove(src_pg, idx) => {
            state(|st| {
                if let Some(v) = st.pdf_anns.get_mut(&src_pg) {
                    if idx < v.len() {
                        v.remove(idx);
                        st.pdf_dirty = true;
                    }
                }
            });
        }
        Hit::PdfGridPick(slot) => {
            state(|st| {
                st.pdf_view_mode = PdfViewMode::Single;
                st.jump_to_page(slot as u32);
            });
        }
        Hit::PdfPrevPage => { state(|st| st.jump_to_page(st.pdf_page.saturating_sub(1))); }
        Hit::PdfNextPage => { state(|st| st.jump_to_page(st.pdf_page + 1)); }
        Hit::PdfZoomOut => {
            state(|st| {
                let p = st.effective_zoom_pct().saturating_sub(25).clamp(50, 300);
                st.pdf_zoom = ZoomMode::Custom(p);
            });
        }
        Hit::PdfZoomIn => {
            state(|st| {
                let p = (st.effective_zoom_pct() + 25).clamp(50, 300);
                st.pdf_zoom = ZoomMode::Custom(p);
            });
        }
        Hit::PdfZoomReset => {
            state(|st| {
                st.pdf_zoom = match st.pdf_zoom {
                    ZoomMode::FitWidth => ZoomMode::FitPage,
                    ZoomMode::FitPage => ZoomMode::Custom(100),
                    ZoomMode::Custom(_) => ZoomMode::FitWidth,
                };
            });
        }
        Hit::PdfRotate => { state(|st| st.pdf_rot = (st.pdf_rot + 1) % 4); }
        Hit::PdfSearchBox => { state(|st| st.set_focus(Focus::PdfSearch)); }
        Hit::PdfSearchRun => { state(|st| st.run_pdf_search()); }
        Hit::PdfSearchClear => {
            state(|st| {
                st.new_search_stop();
                st.pdf_search_text.clear();
                st.pdf_search_last.clear();
                st.pdf_hits.clear();
                st.pdf_active_hit = None;
                st.pdf_side_tab = SidebarTab::Pages;
                st.status.clear();
            });
        }
        Hit::PdfMatchPrev => { state(|st| st.step_match(-1)); }
        Hit::PdfMatchNext => { state(|st| st.step_match(1)); }
        Hit::PdfPrint => {
            let Some(m) = state(|st| st.pdf_meta.clone()).flatten() else { return };
            if let Some(job) = img::ask_printer(h, m.page_count) {
                state(|st| {
                    st.status = "Printing...".into();
                    st.spawn_job(move || {
                        let title = m.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "PDF".into());
                        Msg::PdfOpDone(pdf::print(&m, job, &title).map(|()| "Sent to the printer".into()))
                    });
                });
            }
        }
        Hit::PdfMoreToggle => { state(|st| st.pdf_more_open = !st.pdf_more_open); }
        Hit::PdfMerge => {
            state(|st| st.pdf_more_open = false);
            let mut inputs = img::open_multi_files_dialog(h, "PDF files (*.pdf)", "*.pdf");
            if inputs.len() == 1 {
                state(|st| st.flash_status("Choose two or more PDF files: hold Ctrl and click them"));
            }
            if inputs.len() < 2 {
                return;
            }
            inputs.sort_few_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
            if let Some(out) = img::save_file_dialog(h, &format!("{}.pdf", crate::lang::tr("Joined")), "PDF files (*.pdf)", "*.pdf") {
                state(|st| {
                    st.status = "Joining the files...".into();
                    st.spawn_job(move || Msg::PdfOpDone(pdf::merge_pdfs(&inputs, &out).map(written)));
                });
            }
        }
        Hit::PdfSplit => {
            state(|st| st.pdf_more_open = false);
            let Some(m) = state(|st| st.pdf_meta.clone()).flatten() else { return };
            let page = state(|st| st.pdf_page).unwrap_or(0) + 1;
            let Some(spec) = prompt_text(h, &crate::lang::tr("Extract Pages"), &crate::lang::tr("Pages for the new file (e.g. 1-3, 5):"), &page.to_string()) else { return };
            if let Err(e) = pdf::parse_page_range(&spec, m.page_count) {
                state(|st| st.flash_status(e));
                return;
            }
            let stem = m.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(out) = img::save_file_dialog(h, &format!("{stem} ({}).pdf", spec.trim()), "PDF files (*.pdf)", "*.pdf") {
                state(|st| {
                    st.status = "Saving the pages...".into();
                    st.spawn_job(move || Msg::PdfOpDone(pdf::split_pdf(&m, &spec, &out).map(written)));
                });
            }
        }
        Hit::PdfThumb(pg) => { state(|st| st.jump_to_page(pg)); }
        Hit::PdfSearchJump(idx) => { state(|st| st.jump_to_hit(idx)); }
        Hit::PdfCtxItem(act) => {
            state(|st| st.pdf_ctx = None);
            match act {
                CtxAction::CopySelection => { state(|st| { st.copy_selected_pdf_text(); }); }
                CtxAction::SelectAllPage => { state(|st| st.select_all_on_pdf_page()); }
                CtxAction::CopyPageImage => {
                    let im = state(|st| st.rotated_page(st.pdf_page)).flatten();
                    if let Some(im) = im {
                        let ok = img::copy_bgra_to_clipboard(h, &im);
                        state(|st| st.flash_status(if ok { "Page copied as image" } else { "The picture could not be copied" }));
                    }
                }
                CtxAction::Rotate => handle_click(h, Hit::PdfRotate),
                CtxAction::FitWidth => { state(|st| st.pdf_zoom = ZoomMode::FitWidth); }
                CtxAction::FitPage => { state(|st| st.pdf_zoom = ZoomMode::FitPage); }
                CtxAction::Extract => handle_click(h, Hit::PdfSplit),
                CtxAction::Print => handle_click(h, Hit::PdfPrint),
            }
        }
        Hit::ScanRefresh => { state(|st| st.load_scanners(true)); }
        Hit::ScanDevice(i) => {
            state(|st| { if i < st.scanners.len() { st.scanner_idx = i; } });
        }
        Hit::ScanAcquire => {
            let dev_id = state(|s| s.scanners.get(s.scanner_idx).map(|d| d.device_id.clone())).flatten();
            match scanner::scan_with_wia(h, dev_id.as_deref()) {
                Ok(new_pages) if !new_pages.is_empty() => {
                    state(|st| {
                        st.scan_pages.extend(new_pages.into_iter().map(Arc::new));
                        st.scan_idx = st.scan_pages.len().saturating_sub(1);
                        st.status.clear();
                    });
                }
                Ok(_) => {}
                Err(e) => { state(|st| st.status = e); }
            }
        }
        Hit::ScanImport => {
            let files = img::open_multi_files_dialog(h, "Pictures", "*.png;*.jpg;*.jpeg;*.bmp;*.tif;*.tiff;*.webp;*.heic");
            if !files.is_empty() {
                state(|st| {
                    st.status = "Opening...".into();
                    st.spawn_many(move |tell| {
                        for p in files {
                            tell(Msg::SheetAdded(img::decode_file_bgra(&p).and_then(|im| img::Sheet::new(&im)).map(Arc::new)));
                        }
                    });
                });
            }
        }
        Hit::ScanClipboard => {
            match pdf::clipboard_image_bgra() {
                Ok(im) => {
                    match img::Sheet::new(&im) {
                        Ok(sheet) => {
                            state(|st| {
                                st.scan_pages.push(Arc::new(sheet));
                                st.scan_idx = st.scan_pages.len() - 1;
                                st.flash_status("Added page from clipboard");
                            });
                        }
                        Err(e) => { state(|st| st.flash_status(e)); }
                    }
                }
                Err(e) => { state(|st| st.flash_status(e)); }
            }
        }
        Hit::ScanAutoCrop => {
            let page = state(|st| st.scan_pages.get(st.scan_idx).cloned()).flatten();
            if let Some(sheet) = page {
                match sheet.full() {
                    Ok(full) => {
                        let cropped = scanner::auto_crop_document(&full);
                        let changed = cropped.w != full.w || cropped.h != full.h;
                        match img::Sheet::new(&cropped) {
                            Ok(new_sheet) => {
                                state(|st| {
                                    if let Some(slot) = st.scan_pages.get_mut(st.scan_idx) {
                                        *slot = Arc::new(new_sheet);
                                    }
                                    st.flash_status(if changed { "Auto-cropped document edges" } else { "Edges already clean" });
                                });
                            }
                            Err(e) => { state(|st| st.flash_status(e)); }
                        }
                    }
                    Err(e) => { state(|st| st.flash_status(e)); }
                }
            }
        }
        Hit::ScanPrev => { state(|st| st.scan_idx = st.scan_idx.saturating_sub(1)); }
        Hit::ScanNext => { state(|st| { if st.scan_idx + 1 < st.scan_pages.len() { st.scan_idx += 1; } }); }
        Hit::ScanDeletePage => {
            state(|st| {
                if st.scan_idx < st.scan_pages.len() {
                    st.scan_pages.remove(st.scan_idx);
                    if st.scan_idx >= st.scan_pages.len() && st.scan_idx > 0 { st.scan_idx -= 1; }
                }
            });
        }
        Hit::ScanSavePdf => {
            let pages = state(|st| st.scan_pages.clone()).unwrap_or_default();
            if pages.is_empty() { return; }
            if let Some(out) = img::save_file_dialog(h, &format!("{}.pdf", crate::lang::tr("Scan")), "PDF files (*.pdf)", "*.pdf") {
                state(|st| st.spawn_job(move || Msg::PdfOpDone(pdf::write_sheets_as_pdf(&pages, &out).map(|()| "Saved".into()))));
            }
        }
        Hit::ScanSavePng => {
            let Some(page) = state(|st| st.scan_pages.get(st.scan_idx).cloned()).flatten() else { return };
            if let Some(out) = img::save_file_dialog(h, &format!("{}.png", crate::lang::tr("Scan")), "PNG picture (*.png)", "*.png") {
                state(|st| st.spawn_job(move || Msg::PdfOpDone(page.full().and_then(|im| img::encode_png_file(&out, &im)).map(|()| "Saved".into()))));
            }
        }
        Hit::ScanOcr => {
            state(|st| {
                if let Some(im) = st.scan_pages.get(st.scan_idx).cloned() {
                    st.scan_ocr_busy = true;
                    st.status = "Reading text...".into();
                    st.spawn_job(move || Msg::OcrDone(im.full().and_then(|im| scanner::ocr_image(&im))));
                }
            });
        }
        Hit::ScanCopyOcr => {
            let txt = state(|s| s.scan_ocr_text.clone()).unwrap_or_default();
            if !txt.is_empty() {
                aether_core::clipboard::set_text(h, &txt);
                state(|st| st.flash_status("Copied"));
            }
        }
        Hit::ScanSaveOcr => {
            let txt = state(|s| s.scan_ocr_text.clone()).unwrap_or_default();
            if !txt.is_empty() {
                if let Some(out) = img::save_file_dialog(h, &format!("{}.txt", crate::lang::tr("Scan")), "Text (*.txt)", "*.txt") {
                    let ok = aether_core::save::write(std::path::Path::new(&out), txt.as_bytes()).is_ok();
                    state(|st| st.flash_status(if ok { "Saved" } else { "The file could not be saved there" }));
                }
            }
        }
        Hit::BkRefresh => { state(|st| st.load_backup(true)); }
        Hit::BkDrive(i) => {
            state(|st| {
                st.bk_drive_idx = Some(i);
                st.bk_custom_dest = None;
            });
        }
        Hit::BkPickDest => {
            if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Choose backup destination"), "") {
                state(|st| st.bk_custom_dest = Some(p.into()));
            }
        }
        Hit::BkFolderToggle(i) => {
            state(|st| { if let Some(f) = st.bk_folders.get_mut(i) { f.checked = !f.checked; } });
        }
        Hit::BkFolderRemove(i) => {
            state(|st| {
                if i < st.bk_folders.len() {
                    let removed = st.bk_folders.remove(i);
                    st.bk_custom_folders.remove(&removed.path);
                }
            });
        }
        Hit::BkAddFolder => {
            if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Add folder to back up"), "") {
                state(|st| st.spawn_job(move || Msg::FolderAdded(backup::BackupFolder::of(PathBuf::from(p), true))));
            }
        }
        Hit::BkStart => {
            state(|st| {
                let Some(dest) = st.active_backup_dest() else {
                    st.flash_status("Choose a target drive or folder first");
                    return;
                };
                if !st.bk_folders.iter().any(|f| f.checked) {
                    st.flash_status("Select at least one folder");
                    return;
                }
                st.bk_running = true;
                st.bk_cancel.store(false, Ordering::Relaxed);
                st.status = "Copying...".into();
                let folders = st.bk_folders.clone();
                let cancel = Arc::clone(&st.bk_cancel);
                let (tx, rx) = channel();
                let (ptx, prx) = channel();
                st.rx_list.push(rx);
                let raw = st.hwnd.0 as usize;
                std::thread::spawn(move || {
                    backup::run_backup(folders, dest, cancel, ptx, || {
                        while let Ok(p) = prx.try_recv() { let _ = tx.send(Msg::BackupTick(p)); }
                        unsafe { let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_WORKER, WPARAM(0), LPARAM(0)); }
                    });
                    while let Ok(p) = prx.try_recv() { let _ = tx.send(Msg::BackupTick(p)); }
                    unsafe { let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_WORKER, WPARAM(0), LPARAM(0)); }
                });
            });
        }
        Hit::BkCancel => {
            state(|st| {
                st.bk_cancel.store(true, Ordering::Relaxed);
                st.status = "Stopping...".into();
            });
        }
        Hit::BkOpenDest => {
            let dest = state(|s| s.bk_progress.as_ref().map(|p| p.destination.clone())).flatten();
            if let Some(p) = dest {
                let _ = aether_shell_core::files::file_ops::open_folder_window(&p);
            }
        }
        Hit::QrModeBtn(m) => {
            state(|st| {
                st.qr_mode = m;
                st.set_focus(match m { QrMode::Wifi => Focus::QrWifiSsid, QrMode::Text => Focus::QrText });
                st.rebuild_qr();
            });
        }
        Hit::QrSecBtn(s) => { state(|st| { st.qr_sec = s; st.rebuild_qr(); }); }
        Hit::QrFocus(f) => { state(|st| st.set_focus(f)); }
        Hit::QrTogglePass => { state(|st| st.qr_show_pass = !st.qr_show_pass); }
        Hit::QrCopyPayload => {
            let p = state(|s| s.qr_payload.clone()).unwrap_or_default();
            if !p.is_empty() {
                aether_core::clipboard::set_text(h, &p);
                state(|st| st.flash_status("Payload copied"));
            }
        }
        Hit::QrCopyImage => {
            let im = state(|s| s.qr_preview.clone()).flatten();
            if let Some(im) = im {
                let ok = img::copy_bgra_to_clipboard(h, &im);
                state(|st| st.flash_status(if ok { "Image copied" } else { "The picture could not be copied" }));
            }
        }
        Hit::QrSavePng => {
            let im = state(|s| s.qr_preview.clone()).flatten();
            if let Some(im) = im {
                if let Some(out) = img::save_file_dialog(h, "QR.png", "PNG picture (*.png)", "*.png") {
                    let r = img::encode_png_file(&out, &im);
                    state(|st| st.flash_status(r.map_or_else(|e| e, |()| "Saved PNG".into())));
                }
            }
        }
        Hit::QrScanFile => {
            if let Some(p) = img::open_file_dialog(h, "Pictures", "*.png;*.jpg;*.jpeg;*.bmp;*.webp") {
                state(|st| {
                    st.qr_busy = true;
                    st.status = "Scanning image...".into();
                    st.spawn_job(move || Msg::QrDecoded(img::decode_file_bgra(&p).and_then(|im| qr::decode_qr(&im))));
                });
            }
        }
        Hit::QrScanClipboard => {
            match img::paste_bgra_from_clipboard(h) {
                Some(im) => {
                    state(|st| {
                        st.qr_busy = true;
                        st.status = "Scanning clipboard...".into();
                        st.spawn_job(move || Msg::QrDecoded(qr::decode_qr(&im)));
                    });
                }
                None => { state(|st| st.flash_status("No image on clipboard")); }
            }
        }
        Hit::QrScanScreen => {
            unsafe { let _ = ShowWindow(h, SW_MINIMIZE); }
            std::thread::sleep(Duration::from_millis(220));
            let shot = img::capture_screen_bgra();
            unsafe {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
            match shot {
                Some(im) => {
                    state(|st| {
                        st.qr_busy = true;
                        st.status = "Scanning screen...".into();
                        st.spawn_job(move || Msg::QrDecoded(qr::decode_qr(&im)));
                    });
                }
                None => { state(|st| st.flash_status("The screen could not be read")); }
            }
        }
        Hit::QrCopyDecoded => {
            let txt = state(|s| s.qr_decoded.clone()).unwrap_or_default();
            if !txt.is_empty() {
                aether_core::clipboard::set_text(h, &txt);
                state(|st| st.flash_status("Copied"));
            }
        }
        Hit::QrOpenLink => {
            let url = state(|s| s.qr_decoded.clone()).unwrap_or_default();
            if url.starts_with("http://") || url.starts_with("https://") {
                let uw = to_wide_z(&url);
                unsafe {
                    ShellExecuteW(Some(h), windows::core::w!("open"), pcw(&uw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
            }
        }
    }
}

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let mut start_tab = Tab::Pdf;
    let mut initial_pdf: Option<PathBuf> = None;
    for a in std::env::args().skip(1) {
        if a.eq_ignore_ascii_case("--page=pdf") {
            start_tab = Tab::Pdf;
        } else if a.eq_ignore_ascii_case("--page=scan") || a.eq_ignore_ascii_case("--page=scanner") {
            start_tab = Tab::Scanner;
        } else if a.eq_ignore_ascii_case("--page=backup") {
            start_tab = Tab::Backup;
        } else if a.eq_ignore_ascii_case("--page=qr") {
            start_tab = Tab::Qr;
        } else if !a.starts_with('-') {
            let p = PathBuf::from(&a);
            if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                initial_pdf = Some(p);
                start_tab = Tab::Pdf;
            }
        }
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);
    let (big, small) = crate::app_frame::load_app_icons();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        hIcon: big,
        hIconSm: small,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let dpi = aether_core::screens::cursor_dpi();
    let scale = dpi as f32 / 96.0;
    let title_w = to_wide_z(&crate::lang::tr("Daily Tools"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1040.0 * scale).round() as i32,
            (700.0 * scale).round() as i32,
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
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        chrome::apply_borderless_frame(hwnd);
        DragAcceptFiles(hwnd, true);
    }

    let mut cr = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut cr); }
    let wdpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;

    let mut st = Box::new(AppState {
        hwnd,
        dark,
        accent: accent_color(),
        scale: wdpi,
        w: (cr.right as f32 / wdpi).max(1.0),
        h: (cr.bottom as f32 / wdpi).max(1.0),
        tab: start_tab,
        status: String::new(),
        status_until: None,
        scroll: 0.0,
        scroll_most: 0.0,
        hover: Hit::None,
        hover_pos: (0.0, 0.0),
        cap_hot: None,
        hits: Vec::new(),
        tabs_rect: Rect::default(),
        tracking: false,
        msg_settings: settings_msg(),
        rx_list: Vec::new(),
        focus: Focus::None,
        caret_on: true,
        caret_timer: false,
        pdf_gen: 0,
        pdf_meta: None,
        pdf_page: 0,
        pdf_zoom: ZoomMode::FitWidth,
        pdf_rot: 0,
        pdf_sidebar: true,
        pdf_side_tab: SidebarTab::Pages,
        pdf_side_scroll: 0.0,
        pdf_side_scroll_most: 0.0,
        pdf_side_rect: Rect::default(),
        pdf_more_open: false,
        pdf_ctx: None,
        pdf_pages: HashMap::new(),
        pdf_rot_pages: HashMap::new(),
        pdf_thumbs: HashMap::new(),
        pdf_rot_thumbs: HashMap::new(),
        pdf_words: HashMap::new(),
        pdf_ocr_pending: HashSet::new(),
        pdf_ocr_failed: None,
        pdf_pending: HashSet::new(),
        pdf_failed: HashSet::new(),
        pdf_thumb_pending: HashSet::new(),
        pdf_stop: Arc::new(AtomicBool::new(false)),
        pdf_search_stop: Arc::new(AtomicBool::new(false)),
        pdf_search_text: String::new(),
        pdf_search_last: String::new(),
        pdf_hits: Vec::new(),
        pdf_active_hit: None,
        pdf_searching: false,
        pdf_busy: false,
        pdf_locked: None,
        pdf_tabs: Vec::new(),
        pdf_tab_idx: 0,
        pdf_view_mode: PdfViewMode::Single,
        pdf_tool: PdfTool::Select,
        pdf_order: Vec::new(),
        pdf_outline: Vec::new(),
        pdf_bookmarks: HashSet::new(),
        pdf_anns: HashMap::new(),
        pdf_dirty: false,
        pdf_watermark: String::new(),
        pdf_page_nums: false,
        pdf_saved_sig: pdf::load_signature_strokes(),
        pdf_draw_slot: None,
        pdf_draw_start: (0.0, 0.0),
        pdf_draw_cur: (0.0, 0.0),
        pdf_draw_ink: Vec::new(),
        pdf_sel: None,
        pdf_dragging_sel: false,
        pdf_sb_track: Rect::default(),
        pdf_sb_thumb: Rect::default(),
        pdf_dragging_sb: false,
        pdf_sb_drag_off: 0.0,
        scanners: Vec::new(),
        scanner_idx: 0,
        scanners_loaded: false,
        scan_pages: Vec::new(),
        scan_idx: 0,
        scan_ocr_text: String::new(),
        scan_ocr_busy: false,
        bk_loaded: false,
        bk_scanning: false,
        bk_drives: Vec::new(),
        bk_drive_idx: None,
        bk_custom_dest: None,
        bk_folders: Vec::new(),
        bk_custom_folders: HashSet::new(),
        bk_scroll: 0.0,
        bk_scroll_most: 0.0,
        bk_list_rect: Rect::default(),
        bk_running: false,
        bk_cancel: Arc::new(AtomicBool::new(false)),
        bk_progress: None,
        qr_mode: QrMode::Wifi,
        qr_ssid: String::new(),
        qr_pass: String::new(),
        qr_show_pass: false,
        qr_sec: WifiSec::Wpa,
        qr_text: String::new(),
        qr_payload: String::new(),
        qr_preview: None,
        qr_decoded: String::new(),
        qr_busy: false,
    });

    if let Some(p) = initial_pdf {
        st.open_pdf(p, None);
    }
    match start_tab {
        Tab::Scanner => st.load_scanners(false),
        Tab::Backup => st.load_backup(false),
        Tab::Qr => st.rebuild_qr(),
        Tab::Pdf => {}
    }

    STATE.with(|c| *c.borrow_mut() = Some(st));
    crate::app_frame::follow_title(hwnd, "Daily Tools");
    aether_shell_core::guide::on(hwnd, "tools");
    if !restore_window(hwnd, "ToolsWindow") {
        crate::app_frame::show_first(hwnd);
    }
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
