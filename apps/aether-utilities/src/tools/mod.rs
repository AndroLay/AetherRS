//! AetherRS Daily Tools (`aethertools.exe`) — Obsidian / macOS Preview Standard:
//! (a) Lightweight PDF Reader with continuous vertical scroll, thumbnail sidebar, zero-flicker async cache,
//!     inline text search, rotation, print, merge & extract pages (`Windows.Data.Pdf`)
//! (b) Document Scanner (WIA 2.0) + Offline OCR
//! (c) Safe Incremental Personal File Backup to External Drives
//! (d) Pure-Rust QR Code Generator (inline Text / Wi-Fi form) & Decoder (File, Clipboard, Screen)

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
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_ADD, VK_CONTROL,
    VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_TAB, VK_SUBTRACT, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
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
}

impl Palette {
    fn of(dark: bool) -> Self {
        if dark {
            // Deep violet-black matching the AetherRS logo (#0C0B19 ground, #7F52F7 tint) & aether-ui
            Self {
                well: rgba(8, 7, 18, 1.0),           // #080712 SurfaceWell
                bar: rgba(19, 16, 37, 0.96),         // #131025 Header/toolbar (matches theme bg_top)
                sidebar: rgba(18, 16, 34, 1.0),      // #121022 SurfaceSidebar (matches sidebar_bg)
                card: rgba(26, 23, 46, 1.0),         // #1a172e SurfaceCard (matches glass_bg)
                sub_card: rgba(15, 13, 30, 1.0),     // #0f0d1e Inner row (matches input_bg)
                control: rgba(35, 32, 58, 1.0),      // #23203a SurfaceControl
                control_hov: rgba(46, 42, 76, 1.0),  // #2e2a4c Hover
                border: rgba(255, 255, 255, 0.09),
                border_soft: rgba(255, 255, 255, 0.06),
                text: rgba(244, 242, 255, 1.0),      // #f4f2ff
                sub: rgba(183, 177, 211, 1.0),       // #b7b1d3
                muted: rgba(131, 125, 163, 1.0),     // #837da3
                pill_bg: rgba(18, 16, 34, 0.94),
            }
        } else {
            // Soft cool blue matching the AetherRS logo (#EEF3FD ground, #3B7BFF tint) & aether-ui
            Self {
                well: rgba(220, 230, 250, 1.0),      // #dce6fa SurfaceWell (frames white PDF sheets)
                bar: rgba(229, 237, 253, 0.97),      // #e5edfd Header/toolbar (matches theme bg_top)
                sidebar: rgba(232, 239, 252, 1.0),   // #e8effc SurfaceSidebar
                card: rgba(255, 255, 255, 0.96),     // Crisp elevated card over blue ground
                sub_card: rgba(242, 246, 254, 1.0),  // #f2f6fe Inner row
                control: rgba(234, 240, 252, 1.0),   // #eaf0fc SurfaceControl
                control_hov: rgba(220, 230, 249, 1.0), // #dce6f9 Hover
                border: rgba(20, 34, 68, 0.11),
                border_soft: rgba(20, 34, 68, 0.07),
                text: rgba(19, 27, 46, 1.0),         // #131b2e
                sub: rgba(78, 93, 123, 1.0),         // #4e5d7b
                muted: rgba(116, 132, 163, 1.0),     // #7484a3
                pill_bg: rgba(244, 248, 255, 0.95),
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
    Custom(u32), // percentage, e.g. 100
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SidebarTab {
    Pages,
    Matches,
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
enum Hit {
    None,
    Tab(Tab),
    // PDF
    PdfSidebarToggle,
    PdfSideTab(SidebarTab),
    PdfOpen,
    PdfZoomOut,
    PdfZoomReset,
    PdfZoomIn,
    PdfRotate,
    PdfSearchBox,
    PdfSearchRun,
    PdfPrint,
    PdfMoreToggle,
    PdfSplit,
    PdfMerge,
    PdfThumb(u32),
    PdfSearchJump(u32),
    // Scanner
    ScanRefresh,
    ScanDevice(usize),
    ScanAcquire,
    ScanImport,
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

enum Msg {
    PdfOpened(PathBuf, u64, Result<(pdf::PdfMeta, BgraImage), String>),
    PdfPageReady(u64, u32, u32, Result<BgraImage, String>),
    PdfThumbReady(u64, u32, Result<BgraImage, String>),
    PdfSearched(u64, u32, u32, Option<pdf::PdfSearchHit>),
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

struct PdfLayout {
    view: Rect,
    /// `(top_y, height, width)` in canvas coordinates relative to scroll=0.
    pages: Vec<(f32, f32, f32)>,
    total_h: f32,
    /// Target raster width in physical pixels for crisp rendering.
    render_px: u32,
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
    scroll: f32,
    scroll_most: f32,
    hover: Hit,
    cap_hot: Option<CaptionButton>,
    hits: Vec<(Rect, Hit)>,
    tabs_rect: Rect,
    tracking: bool,
    msg_settings: u32,
    rx_list: Vec<Receiver<Msg>>,
    focus: Focus,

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
    pdf_pages: HashMap<u32, (u32, BgraImage)>,
    pdf_rot_pages: HashMap<(u32, u8), (u32, BgraImage)>,
    pdf_thumbs: HashMap<u32, BgraImage>,
    pdf_rot_thumbs: HashMap<(u32, u8), BgraImage>,
    pdf_pending: HashSet<u32>,
    pdf_thumb_pending: HashSet<u32>,
    pdf_stop: Arc<AtomicBool>,
    pdf_search_stop: Arc<AtomicBool>,
    pdf_search_text: String,
    pdf_hits: Vec<pdf::PdfSearchHit>,
    pdf_searching: bool,
    pdf_busy: bool,
    pdf_locked: Option<PathBuf>,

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
                    // SAFETY: a message without pointers; ignored if window is gone.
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
        self.pdf_thumb_pending.clear();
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

    fn pdf_view_rect(&self) -> Rect {
        let top = chrome::TITLE_H + 40.0;
        let side = if self.pdf_meta.is_some() && self.pdf_sidebar { PDF_SIDEBAR_W } else { 0.0 };
        Rect { left: side, top, right: self.w, bottom: self.h }
    }

    fn page_pt_size(&self, idx: u32) -> (f32, f32) {
        let (pw, ph) = self
            .pdf_meta
            .as_ref()
            .and_then(|m| m.page_sizes.get(idx as usize).copied())
            .unwrap_or((595.0, 842.0));
        if self.pdf_rot % 2 == 1 { (ph, pw) } else { (pw, ph) }
    }

    fn compute_pdf_layout(&self) -> PdfLayout {
        let view = self.pdf_view_rect();
        let vw = (view.right - view.left - PDF_PAD_H * 2.0).max(160.0);
        let vh = (view.bottom - view.top - PDF_PAD_V * 2.0 - 28.0).max(160.0);
        let Some(ref meta) = self.pdf_meta else {
            return PdfLayout { view, pages: Vec::new(), total_h: 0.0, render_px: (vw * self.scale) as u32 };
        };
        let mut pages = Vec::with_capacity(meta.page_count as usize);
        let mut y = PDF_PAD_V;
        let mut max_w = 0.0f32;
        for i in 0..meta.page_count {
            let (pw, ph) = self.page_pt_size(i);
            let dw = match self.pdf_zoom {
                ZoomMode::FitWidth => vw.min(820.0),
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
            pages.push((y, dh, dw));
            y += dh + PDF_GAP;
        }
        let total_h = (y - PDF_GAP + PDF_PAD_V + 44.0).max(0.0);
        let render_px = ((max_w * self.scale).round() as u32).clamp(320, 2800);
        PdfLayout { view, pages, total_h, render_px }
    }

    fn open_pdf(&mut self, path: PathBuf, password: Option<String>) {
        self.new_search_stop();
        self.cancel_pdf_workers();
        self.pdf_gen = self.pdf_gen.wrapping_add(1);
        let gen = self.pdf_gen;
        self.pdf_busy = true;
        self.pdf_more_open = false;
        self.pdf_hits.clear();
        self.pdf_side_tab = SidebarTab::Pages;
        self.pdf_zoom = ZoomMode::FitWidth;
        self.pdf_rot = 0;
        self.status = "Opening...".into();
        let view = self.pdf_view_rect();
        let wide = (((view.right - view.left - PDF_PAD_H * 2.0).min(820.0).max(320.0)) * self.scale).round() as u32;
        self.spawn_job(move || {
            let res = pdf::inspect_pdf(&path, password.as_deref()).and_then(|meta| {
                let first = pdf::render_pdf_page(&meta, 0, wide.clamp(480, 1800))?;
                Ok((meta, first))
            });
            Msg::PdfOpened(path, gen, res)
        });
    }

    fn schedule_pdf_renders(&mut self, layout: &PdfLayout) {
        let Some(meta) = self.pdf_meta.clone() else { return };
        let gen = self.pdf_gen;
        let stop = self.pdf_stop.clone();
        let view_h = (layout.view.bottom - layout.view.top).max(1.0);
        let req_w = if self.pdf_rot % 2 == 1 {
            // When rotated, render slightly adjusted width so sharp edges hold
            layout.render_px.clamp(360, 2200)
        } else {
            layout.render_px.clamp(360, 2400)
        };

        // Visible pages + 1 neighbor above/below
        let mut wanted = Vec::new();
        let mut first_vis: Option<u32> = None;
        let mut last_vis: Option<u32> = None;
        for (idx, &(py, ph, _)) in layout.pages.iter().enumerate() {
            let p = idx as u32;
            if py + ph >= self.scroll - 120.0 && py <= self.scroll + view_h + 120.0 {
                if first_vis.is_none() {
                    first_vis = Some(p);
                }
                last_vis = Some(p);
            }
        }
        let lo = first_vis.unwrap_or(self.pdf_page).saturating_sub(1);
        let hi = (last_vis.unwrap_or(self.pdf_page) + 2).min(meta.page_count);
        for p in lo..hi {
            let needs = match self.pdf_pages.get(&p) {
                Some(&(cw, _)) => cw + 140 < req_w || cw > req_w + 520,
                None => true,
            };
            if needs && self.pdf_pending.insert(p) {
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

        // Thumbnails batch (lightweight, rendered once per open PDF)
        let mut thumbs_todo = Vec::new();
        let thumb_px = ((108.0 * self.scale).round() as u32).clamp(240, 320);
        let max_t = meta.page_count.min(PDF_MAX_THUMBS as u32);
        for p in 0..max_t {
            if !self.pdf_thumbs.contains_key(&p) && self.pdf_thumb_pending.insert(p) {
                thumbs_todo.push((p, thumb_px));
                if thumbs_todo.len() >= 12 {
                    break;
                }
            }
        }
        // Also ensure active page thumbnail exists if doc > 64 pages
        if self.pdf_page >= max_t && !self.pdf_thumbs.contains_key(&self.pdf_page) && self.pdf_thumb_pending.insert(self.pdf_page) {
            thumbs_todo.push((self.pdf_page, thumb_px));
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

    fn rotated_page(&mut self, page: u32) -> Option<BgraImage> {
        let rot = self.pdf_rot;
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

    fn rotated_thumb(&mut self, page: u32) -> Option<BgraImage> {
        let rot = self.pdf_rot;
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

    fn jump_to_page(&mut self, page: u32) {
        let Some(ref meta) = self.pdf_meta else { return };
        let target = page.min(meta.page_count.saturating_sub(1));
        self.pdf_page = target;
        let layout = self.compute_pdf_layout();
        if let Some(&(py, _, _)) = layout.pages.get(target as usize) {
            let max_s = (layout.total_h - (layout.view.bottom - layout.view.top)).max(0.0);
            self.scroll_most = max_s;
            self.scroll = (py - PDF_PAD_V).clamp(0.0, max_s);
        }
        // Keep active thumbnail visible in sidebar
        let ty = target as f32 * 148.0;
        let side_h = (self.pdf_side_rect.bottom - self.pdf_side_rect.top - 40.0).max(120.0);
        if ty < self.pdf_side_scroll {
            self.pdf_side_scroll = ty.max(0.0);
        } else if ty + 140.0 > self.pdf_side_scroll + side_h {
            self.pdf_side_scroll = (ty + 148.0 - side_h).clamp(0.0, self.pdf_side_scroll_most);
        }
        let layout = self.compute_pdf_layout();
        self.schedule_pdf_renders(&layout);
    }

    fn sync_page_from_scroll(&mut self, layout: &PdfLayout) {
        if layout.pages.is_empty() {
            return;
        }
        let probe = self.scroll + (layout.view.bottom - layout.view.top) * 0.30;
        let mut best = 0u32;
        for (i, &(py, ph, _)) in layout.pages.iter().enumerate() {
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

    fn run_pdf_search(&mut self) {
        let q = self.pdf_search_text.trim().to_string();
        if q.is_empty() {
            self.pdf_hits.clear();
            self.pdf_side_tab = SidebarTab::Pages;
            self.status.clear();
            return;
        }
        let Some(m) = self.pdf_meta.clone() else { return };
        let gen = self.pdf_gen;
        let stop = self.new_search_stop();
        self.pdf_searching = true;
        self.pdf_hits.clear();
        self.pdf_sidebar = true;
        self.pdf_side_tab = SidebarTab::Matches;
        self.status = "Searching...".into();
        self.spawn_many(move |tell| {
            let r = pdf::search_pdf_pages(&m, &q, |page, hit| {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                tell(Msg::PdfSearched(gen, page, m.page_count, hit));
                true
            });
            if !stop.load(Ordering::Relaxed) {
                tell(Msg::PdfSearchDone(gen, r));
            }
        });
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
        // Status shown inside Target Drive card only (no duplicate text)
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
                self.status.clear();
            }
            Err(e) => {
                self.qr_preview = None;
                self.status = e;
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
        for m in arrived {
            match m {
                Msg::PdfOpened(_, gen, Ok((meta, bmp))) if gen == self.pdf_gen => {
                    self.pdf_busy = false;
                    self.pdf_pages.clear();
                    self.pdf_rot_pages.clear();
                    self.pdf_thumbs.clear();
                    self.pdf_rot_thumbs.clear();
                    self.pdf_pending.clear();
                    self.pdf_thumb_pending.clear();
                    let w = bmp.w;
                    self.pdf_pages.insert(0, (w, bmp));
                    self.pdf_meta = Some(meta);
                    self.pdf_page = 0;
                    self.scroll = 0.0;
                    self.pdf_side_scroll = 0.0;
                    self.status.clear();
                    need_schedule = true;
                }
                Msg::PdfOpened(path, gen, Err(e)) if gen == self.pdf_gen => {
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
                    self.pdf_pages.insert(page, (tw, bmp));
                    self.pdf_rot_pages.retain(|&(p, _), _| p != page);
                    self.evict_far_pages();
                }
                Msg::PdfPageReady(gen, page, _, Err(_)) if gen == self.pdf_gen => {
                    self.pdf_pending.remove(&page);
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
                Msg::PdfSearched(gen, page, all, hit) if gen == self.pdf_gen && self.pdf_searching => {
                    self.pdf_hits.extend(hit);
                    self.status = format!("Searching page {} of {all}", page + 1);
                }
                Msg::PdfSearched(..) => {}
                Msg::PdfSearchDone(gen, r) if gen == self.pdf_gen => {
                    self.pdf_searching = false;
                    self.status = match (r, self.pdf_hits.len()) {
                        (Err(e), _) => e,
                        (_, 0) => "Not found in this PDF".into(),
                        (_, 1) => "Found on 1 page".into(),
                        (_, n) => format!("Found on {n} pages"),
                    };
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
                        self.bk_folders.push(f);
                    }
                }
                Msg::PdfOpDone(r) => self.status = r.unwrap_or_else(|e| e),
                Msg::ScannersListed(list) => {
                    self.scanners = list;
                    self.scanner_idx = 0;
                    self.status.clear();
                }
                Msg::OcrDone(Ok(text)) => {
                    self.scan_ocr_busy = false;
                    self.scan_ocr_text = text;
                    self.status = if self.scan_ocr_text.is_empty() {
                        "No text was found on this page".into()
                    } else {
                        "Text extracted".into()
                    };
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
                    self.status = "QR code decoded".into();
                }
                Msg::QrDecoded(Err(e)) => {
                    self.qr_busy = false;
                    self.status = e;
                }
            }
        }
        if need_schedule {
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

    fn active_backup_drive(&self) -> Option<&backup::BackupDrive> {
        if self.bk_custom_dest.is_some() {
            return None;
        }
        self.bk_drive_idx.and_then(|i| self.bk_drives.get(i))
    }

    fn selected_backup_bytes(&self) -> u64 {
        self.bk_folders.iter().filter(|f| f.checked).map(|f| f.bytes).fold(0u64, u64::saturating_add)
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn draw_button(&mut self, c: &Canvas, pal: &Palette, f: &Font, r: Rect, label: &str, primary: bool, hit: Hit) {
        let hov = self.hover == hit;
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
        if !primary {
            c.stroke(r, 7.0, pal.border, 1.0);
        }
        c.text(label, f, r, if primary { rgba(255, 255, 255, 1.0) } else { pal.text });
        self.hits.push((r, hit));
    }

    fn draw_icon_btn(&mut self, c: &Canvas, pal: &Palette, f_ico: &Font, r: Rect, glyph: &str, active: bool, hit: Hit) {
        let hov = self.hover == hit;
        let bg = if active {
            Color { a: if self.dark { 0.24 } else { 0.16 }, ..self.accent }
        } else if hov {
            pal.control_hov
        } else {
            pal.control
        };
        c.fill(r, 7.0, bg);
        c.stroke(r, 7.0, if active { self.accent } else { pal.border }, 1.0);
        c.text(glyph, f_ico, r, if active { self.accent } else { pal.text });
        self.hits.push((r, hit));
    }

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
        hit: Hit,
    ) {
        c.fill(r, 8.0, pal.control);
        c.stroke(r, 8.0, if focused { self.accent } else { pal.border }, if focused { 1.4 } else { 1.0 });
        let pad_x = 10.0;
        let inner = Rect { left: r.left + pad_x, top: r.top, right: r.right - pad_x, bottom: r.bottom };
        let shown: String = if secret { "\u{2022}".repeat(value.chars().count()) } else { value.to_string() };
        c.set_clip(Some(inner));
        if shown.is_empty() {
            c.text(placeholder, f, inner, pal.muted);
            if focused {
                c.text_cursor(inner.left + 1.0, r.top + 7.0, r.bottom - 7.0);
            }
        } else {
            let (caret_b, _sel) = text_edit::view(id, value);
            let prefix_chars = if secret {
                value[..caret_b.min(value.len())].chars().count()
            } else {
                0
            };
            let prefix = if secret {
                "\u{2022}".repeat(prefix_chars)
            } else {
                value[..caret_b.min(value.len())].to_string()
            };
            let cx_off = c.text_w(crate::lang::keep(&prefix), f);
            let avail_w = (inner.right - inner.left).max(20.0);
            let scroll_x = if focused && cx_off > avail_w - 6.0 { cx_off - avail_w + 6.0 } else { 0.0 };
            let text_r = Rect { left: inner.left - scroll_x, top: inner.top, right: inner.right + scroll_x + 200.0, bottom: inner.bottom };
            c.text(crate::lang::keep(&shown), f, text_r, pal.text);
            if focused {
                c.text_cursor(inner.left + cx_off - scroll_x + 0.5, r.top + 7.0, r.bottom - 7.0);
            }
        }
        c.set_clip(None);
        self.hits.push((r, hit));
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
            c,
            self.hwnd,
            self.w,
            self.scale,
            self.dark,
            self.accent,
            Some("\u{E90F}"),
            "Daily Tools",
            self.cap_hot,
        );
        // Header bottom hairline
        c.line(0.0, chrome::TITLE_H - 0.5, self.w, chrome::TITLE_H - 0.5, pal.border_soft, 1.0);

        let tabs = [
            (Tab::Pdf, "PDF"),
            (Tab::Scanner, "Scan"),
            (Tab::Backup, "Backup"),
            (Tab::Qr, "QR Code"),
        ];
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
            for (tab, lbl) in tabs {
                let r = Rect { left: x, top: strip_r.top + 2.5, right: x + iw, bottom: strip_r.bottom - 2.5 };
                x += iw;
                let active = self.tab == tab;
                let hov = self.hover == Hit::Tab(tab);
                if active {
                    c.fill(r, 6.0, Color { a: if self.dark { 0.88 } else { 1.0 }, ..self.accent });
                } else if hov {
                    c.fill(r, 6.0, pal.control_hov);
                }
                c.text(lbl, &f_btn, r, if active { rgba(255, 255, 255, 1.0) } else { pal.sub });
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
        f_sec: &Font,
        f_body: &Font,
        f_sub: &Font,
        f_tiny: &Font,
        f_btn: &Font,
        f_ico: &Font,
    ) {
        // Unified 40px macOS Preview Toolbar
        let tb_top = chrome::TITLE_H;
        let tb_bot = tb_top + 40.0;
        let tb_r = Rect { left: 0.0, top: tb_top, right: self.w, bottom: tb_bot };
        c.fill(tb_r, 0.0, pal.bar);
        c.line(0.0, tb_bot - 0.5, self.w, tb_bot - 0.5, pal.border_soft, 1.0);

        let by = tb_top + 6.0;
        let bh = 28.0;
        let has_pdf = self.pdf_meta.is_some();

        // Left group: Sidebar toggle + Open
        if has_pdf {
            self.draw_icon_btn(
                c, pal, f_ico,
                Rect { left: 12.0, top: by, right: 42.0, bottom: by + bh },
                "\u{EA49}",
                self.pdf_sidebar,
                Hit::PdfSidebarToggle,
            );
        }
        let open_x = if has_pdf { 48.0 } else { 12.0 };
        let open_r = Rect { left: open_x, top: by, right: open_x + 76.0, bottom: by + bh };
        c.fill(open_r, 7.0, if self.hover == Hit::PdfOpen { pal.control_hov } else { pal.control });
        c.stroke(open_r, 7.0, pal.border, 1.0);
        c.text("\u{E8E5}", f_ico, Rect { left: open_r.left + 6.0, top: open_r.top, right: open_r.left + 26.0, bottom: open_r.bottom }, self.accent);
        c.text("Open", f_btn, Rect { left: open_r.left + 22.0, top: open_r.top, right: open_r.right - 4.0, bottom: open_r.bottom }, pal.text);
        self.hits.push((open_r, Hit::PdfOpen));

        // Center group: [- | Fit Width | +] + [Rotate]
        if has_pdf {
            let z_lbl = self.zoom_label();
            let grp_w = 28.0 + 74.0 + 28.0;
            let gx = ((self.w - grp_w - 34.0) * 0.5).max(open_r.right + 12.0);
            let grp_r = Rect { left: gx, top: by, right: gx + grp_w, bottom: by + bh };
            if grp_r.right + 36.0 < self.w - 230.0 || self.w < 740.0 {
                c.fill(grp_r, 7.0, pal.card);
                c.stroke(grp_r, 7.0, pal.border, 1.0);
                let out_r = Rect { left: gx, top: by, right: gx + 28.0, bottom: by + bh };
                let mid_r = Rect { left: gx + 28.0, top: by, right: gx + 102.0, bottom: by + bh };
                let in_r = Rect { left: gx + 102.0, top: by, right: gx + 130.0, bottom: by + bh };
                if self.hover == Hit::PdfZoomOut {
                    c.fill(out_r, 6.0, pal.control_hov);
                }
                if self.hover == Hit::PdfZoomReset {
                    c.fill(mid_r, 0.0, pal.control_hov);
                }
                if self.hover == Hit::PdfZoomIn {
                    c.fill(in_r, 6.0, pal.control_hov);
                }
                c.line(mid_r.left, by + 4.0, mid_r.left, by + bh - 4.0, pal.border_soft, 1.0);
                c.line(in_r.left, by + 4.0, in_r.left, by + bh - 4.0, pal.border_soft, 1.0);
                c.text("\u{E738}", f_ico, out_r, pal.text);
                c.text(&z_lbl, f_btn, mid_r, pal.text);
                c.text("\u{E710}", f_ico, in_r, pal.text);
                self.hits.push((out_r, Hit::PdfZoomOut));
                self.hits.push((mid_r, Hit::PdfZoomReset));
                self.hits.push((in_r, Hit::PdfZoomIn));

                let rot_r = Rect { left: grp_r.right + 6.0, top: by, right: grp_r.right + 34.0, bottom: by + bh };
                self.draw_icon_btn(c, pal, f_ico, rot_r, "\u{E7AD}", self.pdf_rot != 0, Hit::PdfRotate);
            }
        }

        // Right group: Inline Search + Print + More
        let more_r = Rect { left: self.w - 40.0, top: by, right: self.w - 12.0, bottom: by + bh };
        self.draw_icon_btn(c, pal, f_ico, more_r, "\u{E712}", self.pdf_more_open, Hit::PdfMoreToggle);
        if has_pdf {
            let print_r = Rect { left: more_r.left - 34.0, top: by, right: more_r.left - 6.0, bottom: by + bh };
            self.draw_icon_btn(c, pal, f_ico, print_r, "\u{E749}", false, Hit::PdfPrint);

            if self.w >= 640.0 {
                let sw = if self.w >= 860.0 { 168.0 } else { 126.0 };
                let sr = Rect { left: print_r.left - sw - 8.0, top: by, right: print_r.left - 8.0, bottom: by + bh };
                let q = self.pdf_search_text.clone();
                self.draw_text_box(
                    c, pal, f_sub, sr, "pdf_search", &q, "Search PDF...",
                    self.focus == Focus::PdfSearch, false, Hit::PdfSearchBox,
                );
                let go_r = Rect { left: sr.right - 26.0, top: sr.top, right: sr.right, bottom: sr.bottom };
                c.text("\u{E721}", f_ico, go_r, if self.hover == Hit::PdfSearchRun { self.accent } else { pal.muted });
                self.hits.push((go_r, Hit::PdfSearchRun));
            }
        }

        // Main PDF area
        let view_top = tb_bot;
        let layout = self.compute_pdf_layout();

        // Empty State when no PDF is open
        let Some(meta) = self.pdf_meta.clone() else {
            let well = Rect { left: 0.0, top: view_top, right: self.w, bottom: self.h };
            c.fill(well, 0.0, pal.well);
            let cw = 360.0f32.min(self.w - 48.0);
            let ch = 210.0;
            let card_r = Rect {
                left: (self.w - cw) * 0.5,
                top: view_top + ((self.h - view_top) - ch) * 0.44,
                right: (self.w + cw) * 0.5,
                bottom: view_top + ((self.h - view_top) + ch) * 0.44,
            };
            chrome::draw_card(c, card_r, 14.0, self.dark, pal.card, pal.border);
            let icon_box = Rect { left: card_r.left + cw * 0.5 - 24.0, top: card_r.top + 28.0, right: card_r.left + cw * 0.5 + 24.0, bottom: card_r.top + 76.0 };
            c.fill(icon_box, 12.0, Color { a: if self.dark { 0.20 } else { 0.14 }, ..self.accent });
            c.text("\u{EA90}", &Font::new("Segoe Fluent Icons", 22.0, 400, true, self.scale), icon_box, self.accent);
            c.text(
                if self.pdf_busy { "Opening PDF..." } else { "Open a PDF Document" },
                &Font::new("Segoe UI Variable Text", 15.0, 600, true, self.scale),
                Rect { left: card_r.left + 16.0, top: icon_box.bottom + 14.0, right: card_r.right - 16.0, bottom: icon_box.bottom + 36.0 },
                pal.text,
            );
            c.text(
                if self.status.is_empty() { "Read, search, rotate, print, extract or merge PDFs" } else { crate::lang::keep(&self.status) },
                &Font::new("Segoe UI Variable Text", 11.5, 400, true, self.scale),
                Rect { left: card_r.left + 20.0, top: icon_box.bottom + 36.0, right: card_r.right - 20.0, bottom: icon_box.bottom + 58.0 },
                pal.sub,
            );
            let bw = 114.0;
            let bx0 = card_r.left + (cw - bw * 2.0 - 10.0) * 0.5;
            let by0 = card_r.bottom - 52.0;
            self.draw_button(c, pal, f_btn, Rect { left: bx0, top: by0, right: bx0 + bw, bottom: by0 + 32.0 }, "Open PDF", true, Hit::PdfOpen);
            self.draw_button(c, pal, f_btn, Rect { left: bx0 + bw + 10.0, top: by0, right: bx0 + bw * 2.0 + 10.0, bottom: by0 + 32.0 }, "Merge PDFs...", false, Hit::PdfMerge);
            self.paint_pdf_more_menu(c, pal, f_body, more_r, false);
            return;
        };

        // Collapsible Left Thumbnail / Matches Sidebar
        if self.pdf_sidebar {
            let sr = Rect { left: 0.0, top: view_top, right: PDF_SIDEBAR_W, bottom: self.h };
            self.pdf_side_rect = sr;
            c.fill(sr, 0.0, pal.sidebar);
            c.line(sr.right - 0.5, sr.top, sr.right - 0.5, sr.bottom, pal.border_soft, 1.0);

            let mut list_top = sr.top + 10.0;
            if !self.pdf_hits.is_empty() || self.pdf_searching {
                let sw_r = Rect { left: 10.0, top: list_top, right: sr.right - 10.0, bottom: list_top + 26.0 };
                c.fill(sw_r, 6.0, pal.card);
                c.stroke(sw_r, 6.0, pal.border_soft, 1.0);
                let hw = (sw_r.right - sw_r.left - 4.0) * 0.5;
                let p_r = Rect { left: sw_r.left + 2.0, top: sw_r.top + 2.0, right: sw_r.left + 2.0 + hw, bottom: sw_r.bottom - 2.0 };
                let m_r = Rect { left: p_r.right, top: sw_r.top + 2.0, right: sw_r.right - 2.0, bottom: sw_r.bottom - 2.0 };
                if self.pdf_side_tab == SidebarTab::Pages {
                    c.fill(p_r, 5.0, pal.control_hov);
                } else {
                    c.fill(m_r, 5.0, pal.control_hov);
                }
                c.text("Pages", f_tiny, p_r, if self.pdf_side_tab == SidebarTab::Pages { pal.text } else { pal.sub });
                c.text(&format!("Hits ({})", self.pdf_hits.len()), f_tiny, m_r, if self.pdf_side_tab == SidebarTab::Matches { pal.text } else { pal.sub });
                self.hits.push((p_r, Hit::PdfSideTab(SidebarTab::Pages)));
                self.hits.push((m_r, Hit::PdfSideTab(SidebarTab::Matches)));
                list_top += 34.0;
            } else {
                let hdr = format!("THUMBNAILS ({})", meta.page_count);
                c.text(&hdr, f_tiny, Rect { left: 10.0, top: list_top, right: sr.right - 10.0, bottom: list_top + 16.0 }, pal.muted);
                list_top += 22.0;
            }

            let clip_r = Rect { left: 0.0, top: list_top, right: sr.right - 1.0, bottom: sr.bottom };
            c.set_clip(Some(clip_r));
            if self.pdf_side_tab == SidebarTab::Matches && (!self.pdf_hits.is_empty() || self.pdf_searching) {
                let total_mh = self.pdf_hits.len() as f32 * 56.0 + 12.0;
                self.pdf_side_scroll_most = (total_mh - (clip_r.bottom - clip_r.top)).max(0.0);
                self.pdf_side_scroll = self.pdf_side_scroll.clamp(0.0, self.pdf_side_scroll_most);
                let mut hy = list_top + 4.0 - self.pdf_side_scroll;
                for hit in self.pdf_hits.clone() {
                    let rr = Rect { left: 10.0, top: hy, right: sr.right - 10.0, bottom: hy + 50.0 };
                    if rr.bottom >= clip_r.top && rr.top <= clip_r.bottom {
                        let hov = self.hover == Hit::PdfSearchJump(hit.page_index);
                        c.fill(rr, 7.0, if hov { pal.control_hov } else { pal.card });
                        c.stroke(rr, 7.0, if hit.page_index == self.pdf_page { self.accent } else { pal.border_soft }, 1.0);
                        c.text(&format!("Page {}", hit.page_index + 1), f_tiny, Rect { left: rr.left + 8.0, top: rr.top + 5.0, right: rr.right - 8.0, bottom: rr.top + 20.0 }, self.accent);
                        c.text(crate::lang::keep(&hit.snippet), f_sub, Rect { left: rr.left + 8.0, top: rr.top + 22.0, right: rr.right - 8.0, bottom: rr.bottom - 6.0 }, pal.sub);
                        self.hits.push((rr, Hit::PdfSearchJump(hit.page_index)));
                    }
                    hy += 56.0;
                }
            } else {
                let item_h = 152.0;
                let total_th = meta.page_count as f32 * item_h + 12.0;
                self.pdf_side_scroll_most = (total_th - (clip_r.bottom - clip_r.top)).max(0.0);
                self.pdf_side_scroll = self.pdf_side_scroll.clamp(0.0, self.pdf_side_scroll_most);
                for i in 0..meta.page_count {
                    let ty = list_top + 6.0 + i as f32 * item_h - self.pdf_side_scroll;
                    if ty + item_h < clip_r.top || ty > clip_r.bottom {
                        continue;
                    }
                    let (pw, ph) = self.page_pt_size(i);
                    let fit = (96.0 / pw).min(118.0 / ph);
                    let (tw, th) = ((pw * fit).max(48.0), (ph * fit).max(48.0));
                    let tx = (sr.right - tw) * 0.5;
                    let box_r = Rect { left: tx, top: ty, right: tx + tw, bottom: ty + th };
                    let active = i == self.pdf_page;
                    let click_r = Rect { left: 10.0, top: ty - 4.0, right: sr.right - 10.0, bottom: ty + th + 24.0 };

                    if let Some(im) = self.rotated_thumb(i) {
                        c.image(&im.px, im.w as i32, im.h as i32, box_r, false, true);
                    } else {
                        c.fill(box_r, 4.0, if self.dark { rgba(35, 32, 58, 1.0) } else { rgba(242, 246, 254, 1.0) });
                        c.text(&format!("{}", i + 1), f_sub, box_r, pal.muted);
                    }
                    c.stroke(
                        Rect { left: box_r.left - 2.0, top: box_r.top - 2.0, right: box_r.right + 2.0, bottom: box_r.bottom + 2.0 },
                        5.0,
                        if active { self.accent } else if self.hover == Hit::PdfThumb(i) { pal.sub } else { pal.border_soft },
                        if active { 2.0 } else { 1.0 },
                    );
                    let badge_r = Rect { left: (sr.right - 28.0) * 0.5, top: box_r.bottom + 5.0, right: (sr.right + 28.0) * 0.5, bottom: box_r.bottom + 22.0 };
                    if active {
                        c.fill(badge_r, 8.5, self.accent);
                    }
                    c.text(&format!("{}", i + 1), f_tiny, badge_r, if active { rgba(255, 255, 255, 1.0) } else { pal.sub });
                    self.hits.push((click_r, Hit::PdfThumb(i)));
                }
            }
            c.set_clip(None);
        }

        // Document Well (Continuous Vertical Scroll + Zero-Flicker Cache)
        let view = layout.view;
        let view_h = (view.bottom - view.top).max(1.0);
        let view_w = (view.right - view.left).max(1.0);
        self.scroll_most = (layout.total_h - view_h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.scroll_most);
        self.sync_page_from_scroll(&layout);
        self.schedule_pdf_renders(&layout);

        c.fill(view, 0.0, pal.well);
        c.set_clip(Some(view));
        for (idx, &(py, ph, pw)) in layout.pages.iter().enumerate() {
            let sy = view.top + py - self.scroll;
            if sy + ph < view.top - 40.0 || sy > view.bottom + 40.0 {
                continue;
            }
            let sx = view.left + ((view_w - pw) * 0.5).max(PDF_PAD_H);
            let page_r = Rect { left: sx, top: sy, right: sx + pw, bottom: sy + ph };

            // Subtle layered drop shadow matching mockup `.pdf-page-sheet`
            let sh_a = if self.dark { 0.42 } else { 0.14 };
            c.fill(Rect { left: page_r.left - 3.0, top: page_r.top + 8.0, right: page_r.right + 3.0, bottom: page_r.bottom + 14.0 }, 7.0, rgba(0, 0, 0, sh_a * 0.45));
            c.fill(Rect { left: page_r.left - 1.0, top: page_r.top + 4.0, right: page_r.right + 1.0, bottom: page_r.bottom + 7.0 }, 5.0, rgba(0, 0, 0, sh_a));

            let p = idx as u32;
            // Zero-flicker fallback order: full-res cached -> thumbnail cached -> dark placeholder (NEVER blank white flash!)
            if let Some(im) = self.rotated_page(p) {
                c.image(&im.px, im.w as i32, im.h as i32, page_r, false, true);
            } else if let Some(th) = self.rotated_thumb(p) {
                c.image(&th.px, th.w as i32, th.h as i32, page_r, false, true);
            } else {
                c.fill(page_r, 4.0, pal.card);
                c.text(&format!("Page {}…", p + 1), f_body, page_r, pal.muted);
            }
            c.stroke(page_r, 3.0, pal.border_soft, 1.0);
        }
        c.set_clip(None);

        // Floating Bottom Status Pill
        let name = meta.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let pill_txt = if !self.status.is_empty() {
            format!("{}  ·  {}", name, self.status)
        } else {
            format!("{}  ·  Page {} / {}  ·  {}", name, self.pdf_page + 1, meta.page_count, self.zoom_label())
        };
        let pill_w = (c.text_w(crate::lang::keep(&pill_txt), f_sub) + 28.0).clamp(160.0, (view_w - 32.0).max(160.0));
        let pill_r = Rect {
            left: view.left + (view_w - pill_w) * 0.5,
            top: view.bottom - 38.0,
            right: view.left + (view_w + pill_w) * 0.5,
            bottom: view.bottom - 12.0,
        };
        c.fill(pill_r, 13.0, pal.pill_bg);
        c.stroke(pill_r, 13.0, pal.border, 1.0);
        c.text(crate::lang::keep(&pill_txt), f_sub, Rect { left: pill_r.left + 12.0, top: pill_r.top, right: pill_r.right - 12.0, bottom: pill_r.bottom }, pal.text);

        // Floating More popover menu (Extract Pages / Merge PDFs)
        self.paint_pdf_more_menu(c, pal, f_body, more_r, true);
        let _ = f_sec;
    }

    fn paint_pdf_more_menu(&mut self, c: &Canvas, pal: &Palette, f_body: &Font, anchor: Rect, has_pdf: bool) {
        if !self.pdf_more_open {
            return;
        }
        let mw = 176.0;
        let rows = if has_pdf { 2.0 } else { 1.0 };
        let mr = Rect {
            left: (anchor.right - mw).max(12.0),
            top: anchor.bottom + 6.0,
            right: anchor.right,
            bottom: anchor.bottom + 14.0 + rows * 32.0,
        };
        c.fill(Rect { left: mr.left - 2.0, top: mr.top + 4.0, right: mr.right + 2.0, bottom: mr.bottom + 8.0 }, 11.0, rgba(0, 0, 0, if self.dark { 0.45 } else { 0.14 }));
        c.fill(mr, 9.0, pal.card);
        c.stroke(mr, 9.0, pal.border, 1.0);
        let mut my = mr.top + 4.0;
        if has_pdf {
            let r1 = Rect { left: mr.left + 4.0, top: my, right: mr.right - 4.0, bottom: my + 30.0 };
            if self.hover == Hit::PdfSplit {
                c.fill(r1, 6.0, pal.control_hov);
            }
            c.text("Extract Pages...", f_body, Rect { left: r1.left + 10.0, top: r1.top, right: r1.right - 8.0, bottom: r1.bottom }, pal.text);
            self.hits.push((r1, Hit::PdfSplit));
            my += 32.0;
        }
        let r2 = Rect { left: mr.left + 4.0, top: my, right: mr.right - 4.0, bottom: my + 30.0 };
        if self.hover == Hit::PdfMerge {
            c.fill(r2, 6.0, pal.control_hov);
        }
        c.text("Merge PDFs...", f_body, Rect { left: r2.left + 10.0, top: r2.top, right: r2.right - 8.0, bottom: r2.bottom }, pal.text);
        self.hits.push((r2, Hit::PdfMerge));
    }

    fn paint_scan(&mut self, c: &Canvas, pal: &Palette, f_sec: &Font, f_body: &Font, f_sub: &Font, f_btn: &Font, f_ico: &Font) {
        let pad = 22.0;
        let max_w = (self.w - pad * 2.0).min(920.0);
        let x0 = (self.w - max_w) * 0.5;
        let y0 = chrome::TITLE_H + 18.0;
        let y1 = self.h - 22.0;
        let gap = 16.0;
        let lw = (max_w * 0.42).clamp(260.0, 350.0);

        let left_r = Rect { left: x0, top: y0, right: x0 + lw, bottom: y1 };
        let right_top_h = ((y1 - y0 - gap) * 0.58).max(160.0);
        let preview_r = Rect { left: left_r.right + gap, top: y0, right: x0 + max_w, bottom: y0 + right_top_h };
        let ocr_r = Rect { left: left_r.right + gap, top: preview_r.bottom + gap, right: x0 + max_w, bottom: y1 };

        // Left Card: Controls & Scanners
        chrome::draw_card(c, left_r, 12.0, self.dark, pal.card, pal.border);
        let lx = left_r.left + 18.0;
        let lr = left_r.right - 18.0;
        let mut sy = left_r.top + 18.0;
        c.text("Document Scanner", f_sec, Rect { left: lx, top: sy, right: lr - 34.0, bottom: sy + 20.0 }, pal.text);
        self.draw_icon_btn(c, pal, f_ico, Rect { left: lr - 28.0, top: sy - 2.0, right: lr, bottom: sy + 26.0 }, "\u{E72C}", false, Hit::ScanRefresh);
        sy += 20.0;
        c.text("Direct WIA 2.0 native capture", f_sub, Rect { left: lx, top: sy, right: lr, bottom: sy + 18.0 }, pal.sub);
        sy += 28.0;

        c.text("Device", f_sub, Rect { left: lx, top: sy, right: lr, bottom: sy + 16.0 }, pal.sub);
        sy += 20.0;
        if self.scanners.is_empty() {
            let empty_d = Rect { left: lx, top: sy, right: lr, bottom: sy + 42.0 };
            c.fill(empty_d, 8.0, pal.sub_card);
            c.stroke(empty_d, 8.0, pal.border_soft, 1.0);
            c.text("No scanner found — open a picture instead", f_sub, Rect { left: empty_d.left + 10.0, top: empty_d.top, right: empty_d.right - 10.0, bottom: empty_d.bottom }, pal.muted);
            sy += 52.0;
        } else {
            for (i, sc) in self.scanners.iter().take(3).enumerate() {
                let rr = Rect { left: lx, top: sy, right: lr, bottom: sy + 36.0 };
                let sel = i == self.scanner_idx;
                c.fill(rr, 8.0, if sel { pal.control_hov } else { pal.sub_card });
                c.stroke(rr, 8.0, if sel { self.accent } else { pal.border_soft }, if sel { 1.4 } else { 1.0 });
                c.text(crate::lang::keep(&sc.name), f_body, Rect { left: rr.left + 10.0, top: rr.top, right: rr.right - 10.0, bottom: rr.bottom }, pal.text);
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
            sy += 38.0;
            let nbw = (lr - lx - 12.0) / 3.0;
            self.draw_button(c, pal, f_btn, Rect { left: lx, top: sy, right: lx + nbw, bottom: sy + 28.0 }, "Prev", false, Hit::ScanPrev);
            self.draw_button(c, pal, f_btn, Rect { left: lx + nbw + 6.0, top: sy, right: lx + nbw * 2.0 + 6.0, bottom: sy + 28.0 }, "Next", false, Hit::ScanNext);
            self.draw_button(c, pal, f_btn, Rect { left: lx + nbw * 2.0 + 12.0, top: sy, right: lr, bottom: sy + 28.0 }, "Remove", false, Hit::ScanDeletePage);
            sy += 34.0;
            c.text(&format!("Page {} of {}", self.scan_idx + 1, self.scan_pages.len()), f_sub, Rect { left: lx, top: sy, right: lr, bottom: sy + 18.0 }, pal.sub);
        }

        if !self.status.is_empty() {
            c.text(crate::lang::keep(&self.status), f_sub, Rect { left: lx, top: left_r.bottom - 104.0, right: lr, bottom: left_r.bottom - 86.0 }, pal.sub);
        }
        self.draw_button(c, pal, f_btn, Rect { left: lx, top: left_r.bottom - 82.0, right: lr, bottom: left_r.bottom - 50.0 }, "Open Picture...", false, Hit::ScanImport);
        self.draw_button(c, pal, f_btn, Rect { left: lx, top: left_r.bottom - 44.0, right: lr, bottom: left_r.bottom - 12.0 }, "Start Scan", true, Hit::ScanAcquire);

        // Right Top: SurfaceWell Preview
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
            let pw = 180.0;
            let ph = ((preview_r.bottom - preview_r.top) - 48.0).clamp(110.0, 210.0);
            let pr = Rect {
                left: (preview_r.left + preview_r.right - pw) * 0.5,
                top: (preview_r.top + preview_r.bottom - ph) * 0.5,
                right: (preview_r.left + preview_r.right + pw) * 0.5,
                bottom: (preview_r.top + preview_r.bottom + ph) * 0.5,
            };
            c.fill(pr, 6.0, pal.card);
            c.stroke(pr, 6.0, pal.border, 1.0);
            c.text("\u{E722}", &Font::new("Segoe Fluent Icons", 24.0, 400, true, self.scale), Rect { left: pr.left, top: pr.top + 20.0, right: pr.right, bottom: pr.top + 60.0 }, pal.muted);
            c.text("Scanned pages appear here", &Font::new("Segoe UI Variable Text", 11.5, 400, true, self.scale), Rect { left: pr.left + 12.0, top: pr.top + 68.0, right: pr.right - 12.0, bottom: pr.top + 92.0 }, pal.sub);
        }

        // Right Bottom: OCR Card
        chrome::draw_card(c, ocr_r, 12.0, self.dark, pal.card, pal.border);
        let ox = ocr_r.left + 16.0;
        let or_ = ocr_r.right - 16.0;
        c.text("Offline OCR Text", f_sec, Rect { left: ox, top: ocr_r.top + 12.0, right: or_ - 150.0, bottom: ocr_r.top + 32.0 }, pal.text);
        if !self.scan_ocr_text.is_empty() {
            self.draw_button(c, pal, f_btn, Rect { left: or_ - 144.0, top: ocr_r.top + 10.0, right: or_ - 76.0, bottom: ocr_r.top + 34.0 }, "Copy", false, Hit::ScanCopyOcr);
            self.draw_button(c, pal, f_btn, Rect { left: or_ - 70.0, top: ocr_r.top + 10.0, right: or_, bottom: ocr_r.top + 34.0 }, "Save .txt", false, Hit::ScanSaveOcr);
        }
        let body_r = Rect { left: ox, top: ocr_r.top + 42.0, right: or_, bottom: ocr_r.bottom - 12.0 };
        c.set_clip(Some(body_r));
        if self.scan_ocr_busy {
            c.text("Reading text from page...", f_body, body_r, pal.sub);
        } else if self.scan_ocr_text.is_empty() {
            wrapped(c, "Click Read text to extract words offline. Nothing leaves this PC.", f_body, body_r, pal.muted);
        } else {
            let lines: Vec<&str> = self.scan_ocr_text.lines().collect();
            self.scroll_most = (lines.len() as f32 * 19.0 - (body_r.bottom - body_r.top)).max(0.0);
            self.scroll = self.scroll.clamp(0.0, self.scroll_most);
            let mut ly = body_r.top - self.scroll;
            for line in lines {
                if ly + 19.0 >= body_r.top && ly <= body_r.bottom {
                    c.text(crate::lang::keep(line), f_body, Rect { left: body_r.left, top: ly, right: body_r.right, bottom: ly + 19.0 }, pal.text);
                }
                ly += 19.0;
            }
        }
        c.set_clip(None);
    }

    fn paint_backup(&mut self, c: &Canvas, pal: &Palette, f_sec: &Font, f_body: &Font, f_sub: &Font, f_btn: &Font, f_ico: &Font) {
        let pad = 22.0;
        let max_w = (self.w - pad * 2.0).min(920.0);
        let x0 = (self.w - max_w) * 0.5;
        let y0 = chrome::TITLE_H + 18.0;
        let y1 = self.h - 22.0;
        let gap = 16.0;
        let half = (max_w - gap) * 0.5;
        let left_r = Rect { left: x0, top: y0, right: x0 + half, bottom: y1 };
        let right_r = Rect { left: x0 + half + gap, top: y0, right: x0 + max_w, bottom: y1 };

        let selected_bytes = self.selected_backup_bytes();

        // Left Card: Source Folders
        chrome::draw_card(c, left_r, 12.0, self.dark, pal.card, pal.border);
        let lx = left_r.left + 18.0;
        let lr = left_r.right - 18.0;
        c.text("Source Folders", f_sec, Rect { left: lx, top: left_r.top + 16.0, right: lr - 96.0, bottom: left_r.top + 38.0 }, pal.text);
        let badge_txt = aether_core::fmt::fmt_bytes(selected_bytes);
        let bw = (c.text_w(&badge_txt, f_btn) + 20.0).max(60.0);
        let badge_r = Rect { left: lr - bw, top: left_r.top + 16.0, right: lr, bottom: left_r.top + 38.0 };
        c.fill(badge_r, 11.0, Color { a: if self.dark { 0.22 } else { 0.14 }, ..self.accent });
        c.text(&badge_txt, f_btn, badge_r, if self.dark { rgba(220, 210, 255, 1.0) } else { self.accent });

        let mut fy = left_r.top + 52.0;
        for (i, f) in self.bk_folders.iter().enumerate() {
            let rr = Rect { left: lx, top: fy, right: lr, bottom: fy + 48.0 };
            if rr.bottom > left_r.bottom - 56.0 {
                break;
            }
            let hov = self.hover == Hit::BkFolderToggle(i);
            c.fill(rr, 9.0, if hov { pal.control_hov } else { pal.sub_card });
            c.stroke(rr, 9.0, if f.checked { Color { a: 0.40, ..self.accent } } else { pal.border_soft }, 1.0);
            let cb = Rect { left: rr.left + 12.0, top: rr.top + 15.0, right: rr.left + 30.0, bottom: rr.top + 33.0 };
            if f.checked {
                c.fill(cb, 5.0, self.accent);
                c.text("\u{E73E}", f_ico, cb, rgba(255, 255, 255, 1.0));
            } else {
                c.stroke(cb, 5.0, pal.muted, 1.3);
            }
            c.text(crate::lang::keep(&f.name), f_body, Rect { left: rr.left + 40.0, top: rr.top + 7.0, right: rr.right - 92.0, bottom: rr.top + 25.0 }, pal.text);
            c.text(crate::lang::keep(&f.path.to_string_lossy()), f_sub, Rect { left: rr.left + 40.0, top: rr.top + 26.0, right: rr.right - 92.0, bottom: rr.top + 43.0 }, pal.muted);
            let sz = aether_core::fmt::fmt_bytes(f.bytes);
            let sw = c.text_w(&sz, f_sub) + 4.0;
            c.text(&sz, f_sub, Rect { left: rr.right - 12.0 - sw, top: rr.top + 8.0, right: rr.right - 12.0, bottom: rr.top + 25.0 }, pal.sub);
            let fc = format!("{} files", f.files);
            let fw = c.text_w(&fc, f_sub) + 4.0;
            c.text(&fc, f_sub, Rect { left: rr.right - 12.0 - fw, top: rr.top + 26.0, right: rr.right - 12.0, bottom: rr.top + 43.0 }, pal.muted);
            if !self.bk_running {
                self.hits.push((rr, Hit::BkFolderToggle(i)));
            }
            fy += 54.0;
        }
        if !self.bk_running {
            self.draw_button(c, pal, f_btn, Rect { left: lx, top: left_r.bottom - 44.0, right: lx + 124.0, bottom: left_r.bottom - 14.0 }, "Add Folder...", false, Hit::BkAddFolder);
        }

        // Right Card: Target Drive + Capacity Ratio Bar + Progress
        chrome::draw_card(c, right_r, 12.0, self.dark, pal.card, pal.border);
        let rx = right_r.left + 18.0;
        let rr_x = right_r.right - 18.0;
        c.text("Target Drive", f_sec, Rect { left: rx, top: right_r.top + 16.0, right: rr_x - 134.0, bottom: right_r.top + 36.0 }, pal.text);
        if !self.bk_running {
            self.draw_button(c, pal, f_btn, Rect { left: rr_x - 128.0, top: right_r.top + 14.0, right: rr_x - 34.0, bottom: right_r.top + 40.0 }, "Other...", false, Hit::BkPickDest);
            self.draw_icon_btn(c, pal, f_ico, Rect { left: rr_x - 28.0, top: right_r.top + 14.0, right: rr_x, bottom: right_r.top + 40.0 }, "\u{E72C}", false, Hit::BkRefresh);
        }
        c.text("Incremental backup — never modifies sources", f_sub, Rect { left: rx, top: right_r.top + 36.0, right: rr_x, bottom: right_r.top + 54.0 }, pal.sub);

        let mut dy = right_r.top + 64.0;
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
                let box_h = if active { 84.0 } else { 52.0 };
                let dr = Rect { left: rx, top: dy, right: rr_x, bottom: dy + box_h };
                c.fill(dr, 10.0, pal.sub_card);
                c.stroke(dr, 10.0, if active { self.accent } else { pal.border_soft }, if active { 1.5 } else { 1.0 });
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
                    if fill_w > 0.0 {
                        c.fill(Rect { right: track.left + fill_w, ..track }, 4.0, if enough { self.accent } else { rgba(239, 108, 72, 1.0) });
                    }
                    let cap_s = format!("{} selected / {} available", aether_core::fmt::fmt_bytes(selected_bytes), aether_core::fmt::fmt_bytes(d.free_bytes));
                    c.text(&cap_s, f_sub, Rect { left: dr.left + 14.0, top: dr.top + 54.0, right: dr.right - 14.0, bottom: dr.top + 74.0 }, pal.sub);
                } else {
                    let cap_s = format!("{} of {} total", aether_core::fmt::fmt_bytes(d.free_bytes), aether_core::fmt::fmt_bytes(d.total_bytes));
                    c.text(&cap_s, f_sub, Rect { left: dr.left + 14.0, top: dr.top + 28.0, right: dr.right - 14.0, bottom: dr.top + 46.0 }, pal.muted);
                }
                if !self.bk_running {
                    self.hits.push((dr, Hit::BkDrive(i)));
                }
                dy += box_h + 10.0;
            }
            if let Some(ref p) = self.bk_custom_dest {
                let cr = Rect { left: rx, top: dy, right: rr_x, bottom: dy + 48.0 };
                c.fill(cr, 10.0, pal.sub_card);
                c.stroke(cr, 10.0, self.accent, 1.4);
                c.text(&format!("Folder: {}", p.to_string_lossy()), f_sub, Rect { left: cr.left + 14.0, top: cr.top + 6.0, right: cr.right - 14.0, bottom: cr.top + 26.0 }, self.accent);
                c.text(&format!("{} selected", aether_core::fmt::fmt_bytes(selected_bytes)), f_sub, Rect { left: cr.left + 14.0, top: cr.top + 26.0, right: cr.right - 14.0, bottom: cr.top + 42.0 }, pal.sub);
                dy += 58.0;
            }
        }

        let _ = self.active_backup_drive();

        if let Some(ref prog) = self.bk_progress {
            let pr = Rect { left: rx, top: dy, right: rr_x, bottom: (dy + 104.0).min(right_r.bottom - 56.0) };
            c.fill(pr, 9.0, pal.sub_card);
            c.stroke(pr, 9.0, pal.border_soft, 1.0);
            c.text(&format!("Copied: {} ({})", prog.copied_files, aether_core::fmt::fmt_bytes(prog.copied_bytes)), f_body, Rect { left: pr.left + 12.0, top: pr.top + 8.0, right: pr.right - 12.0, bottom: pr.top + 26.0 }, pal.text);
            c.text(&format!("Already up-to-date: {}", prog.skipped_files), f_sub, Rect { left: pr.left + 12.0, top: pr.top + 28.0, right: pr.right - 12.0, bottom: pr.top + 46.0 }, pal.sub);
            if prog.failed_files > 0 || prog.cloud_files > 0 {
                c.text(&format!("Skipped: {} unreadable, {} cloud-only", prog.failed_files, prog.cloud_files), f_sub, Rect { left: pr.left + 12.0, top: pr.top + 48.0, right: pr.right - 12.0, bottom: pr.top + 66.0 }, rgba(224, 158, 60, 1.0));
            }
            if !prog.current_file.is_empty() {
                c.text(crate::lang::keep(&prog.current_file), f_sub, Rect { left: pr.left + 12.0, top: pr.bottom - 24.0, right: pr.right - 12.0, bottom: pr.bottom - 6.0 }, pal.muted);
            }
        }

        if !self.status.is_empty() {
            c.text(crate::lang::keep(&self.status), f_sub, Rect { left: rx, top: right_r.bottom - 72.0, right: rr_x, bottom: right_r.bottom - 52.0 }, pal.sub);
        }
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
        let max_w = (self.w - pad * 2.0).min(920.0);
        let x0 = (self.w - max_w) * 0.5;
        let y0 = chrome::TITLE_H + 18.0;
        let y1 = self.h - 22.0;
        let gap = 16.0;
        let half = (max_w - gap) * 0.5;
        let left_r = Rect { left: x0, top: y0, right: x0 + half, bottom: y1 };
        let right_r = Rect { left: x0 + half + gap, top: y0, right: x0 + max_w, bottom: y1 };

        // Left Card: Create QR Code (Inline Obsidian Form — Zero White Win32 Popups!)
        chrome::draw_card(c, left_r, 12.0, self.dark, pal.card, pal.border);
        let lx = left_r.left + 18.0;
        let lr = left_r.right - 18.0;
        c.text("Create QR Code", f_sec, Rect { left: lx, top: left_r.top + 16.0, right: lr - 150.0, bottom: left_r.top + 38.0 }, pal.text);

        // Segmented switch: Text / Link | Wi-Fi
        let sw_r = Rect { left: lr - 144.0, top: left_r.top + 14.0, right: lr, bottom: left_r.top + 40.0 };
        c.fill(sw_r, 8.0, pal.sub_card);
        c.stroke(sw_r, 8.0, pal.border_soft, 1.0);
        let sw_t = Rect { left: sw_r.left + 2.0, top: sw_r.top + 2.0, right: sw_r.left + 76.0, bottom: sw_r.bottom - 2.0 };
        let sw_w = Rect { left: sw_t.right, top: sw_r.top + 2.0, right: sw_r.right - 2.0, bottom: sw_r.bottom - 2.0 };
        if self.qr_mode == QrMode::Text {
            c.fill(sw_t, 6.0, self.accent);
        } else {
            c.fill(sw_w, 6.0, self.accent);
        }
        c.text("Text / Link", f_btn, sw_t, if self.qr_mode == QrMode::Text { rgba(255, 255, 255, 1.0) } else { pal.sub });
        c.text("Wi-Fi", f_btn, sw_w, if self.qr_mode == QrMode::Wifi { rgba(255, 255, 255, 1.0) } else { pal.sub });
        self.hits.push((sw_t, Hit::QrModeBtn(QrMode::Text)));
        self.hits.push((sw_w, Hit::QrModeBtn(QrMode::Wifi)));

        let mut qy = left_r.top + 56.0;
        match self.qr_mode {
            QrMode::Wifi => {
                c.text("Network Name (SSID)", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let ssid = self.qr_ssid.clone();
                self.draw_text_box(c, pal, f_body, Rect { left: lx, top: qy, right: lr, bottom: qy + 34.0 }, "qr_ssid", &ssid, "e.g. Home_5G", self.focus == Focus::QrWifiSsid, false, Hit::QrFocus(Focus::QrWifiSsid));
                qy += 44.0;

                c.text("Password", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let pass = self.qr_pass.clone();
                let pr = Rect { left: lx, top: qy, right: lr - 36.0, bottom: qy + 34.0 };
                self.draw_text_box(c, pal, f_body, pr, "qr_pass", &pass, "Leave blank for open network", self.focus == Focus::QrWifiPass, !self.qr_show_pass, Hit::QrFocus(Focus::QrWifiPass));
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
                    if active {
                        c.fill(b, 6.0, pal.control_hov);
                        c.stroke(b, 6.0, self.accent, 1.0);
                    }
                    c.text(lbl, f_btn, b, if active { pal.text } else { pal.sub });
                    self.hits.push((b, Hit::QrSecBtn(sec)));
                }
            }
            QrMode::Text => {
                c.text("Text or URL", f_sub, Rect { left: lx, top: qy, right: lr, bottom: qy + 16.0 }, pal.sub);
                qy += 18.0;
                let txt = self.qr_text.clone();
                self.draw_text_box(c, pal, f_body, Rect { left: lx, top: qy, right: lr, bottom: qy + 38.0 }, "qr_text", &txt, "https://example.com or any text", self.focus == Focus::QrText, false, Hit::QrFocus(Focus::QrText));
            }
        }

        // Bottom Live QR Preview Area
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

        // Right Card: Read QR Code (Obsidian Dropzone)
        chrome::draw_card(c, right_r, 12.0, self.dark, pal.card, pal.border);
        let rx = right_r.left + 18.0;
        let rr_x = right_r.right - 18.0;
        c.text("Read QR Code", f_sec, Rect { left: rx, top: right_r.top + 16.0, right: rr_x, bottom: right_r.top + 38.0 }, pal.text);

        let drop_r = Rect { left: rx, top: right_r.top + 54.0, right: rr_x, bottom: right_r.bottom - 118.0 };
        c.fill(drop_r, 10.0, pal.well);
        c.stroke(drop_r, 10.0, pal.border, 1.0);
        let d_mid = (drop_r.top + drop_r.bottom) * 0.5;
        c.text("\u{ED14}", &Font::new("Segoe Fluent Icons", 26.0, 400, true, self.scale), Rect { left: drop_r.left, top: d_mid - 52.0, right: drop_r.right, bottom: d_mid - 16.0 }, pal.muted);
        c.text(if self.qr_busy { "Scanning image..." } else { "Open image, paste, or scan screen" }, &Font::new("Segoe UI Variable Text", 12.0, 400, true, self.scale), Rect { left: drop_r.left + 14.0, top: d_mid - 12.0, right: drop_r.right - 14.0, bottom: d_mid + 12.0 }, pal.sub);

        let btn_w = ((drop_r.right - drop_r.left - 44.0) / 3.0).clamp(72.0, 110.0);
        let total_bw = btn_w * 3.0 + 16.0;
        let bx0 = drop_r.left + (drop_r.right - drop_r.left - total_bw) * 0.5;
        let by0 = d_mid + 20.0;
        self.draw_button(c, pal, f_btn, Rect { left: bx0, top: by0, right: bx0 + btn_w, bottom: by0 + 30.0 }, "Open Image", false, Hit::QrScanFile);
        self.draw_button(c, pal, f_btn, Rect { left: bx0 + btn_w + 8.0, top: by0, right: bx0 + btn_w * 2.0 + 8.0, bottom: by0 + 30.0 }, "Paste", false, Hit::QrScanClipboard);
        self.draw_button(c, pal, f_btn, Rect { left: bx0 + btn_w * 2.0 + 16.0, top: by0, right: bx0 + total_bw, bottom: by0 + 30.0 }, "Scan Screen", true, Hit::QrScanScreen);

        // Decoded result bar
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
        if !self.status.is_empty() {
            c.text(crate::lang::keep(&self.status), f_sub, Rect { left: rx, top: right_r.bottom - 30.0, right: rr_x - 104.0, bottom: right_r.bottom - 10.0 }, pal.sub);
        }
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
                        let mut pt = POINT {
                            x: (lp.0 & 0xFFFF) as i16 as i32,
                            y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                        };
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
                    handled = chrome::handle_nc_msg(
                        h, msg, wp, lp, st.scale, st.w, st.h, 0.0, st.w - chrome::STRIP_W, &mut st.cap_hot,
                    );
                } else if msg == WM_NCCALCSIZE {
                    handled = Some(chrome::nc_calc_size(h, wp, lp));
                }
            });
            if let Some(res) = handled {
                return res;
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                Canvas::release_cached_and_trim();
                return LRESULT(0);
            }
            let pw = (lp.0 & 0xFFFF) as u16 as f32;
            let ph = ((lp.0 >> 16) & 0xFFFF) as u16 as f32;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.w = (pw / st.scale).max(1.0);
                    st.h = (ph / st.scale).max(1.0);
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.scale = (dpi.max(96) as f32) / 96.0;
                }
            });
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
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.drain_messages();
                }
            });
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
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                        st.tracking = true;
                    }
                    let (dx, dy) = (px / st.scale, py / st.scale);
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
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    st.hover = Hit::None;
                    st.cap_hot = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = f32::from((wp.0 >> 16) as u16 as i16) / 120.0;
            let mut pt = POINT {
                x: (lp.0 & 0xFFFF) as i16 as i32,
                y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(h, &mut pt);
            if wp.0 & 8 != 0 {
                handle_click(h, if delta > 0.0 { Hit::PdfZoomIn } else { Hit::PdfZoomOut });
            } else {
                state(|st| {
                    let (dx, dy) = (pt.x as f32 / st.scale.max(0.5), pt.y as f32 / st.scale.max(0.5));
                    let in_side = st.tab == Tab::Pdf
                        && st.pdf_meta.is_some()
                        && st.pdf_sidebar
                        && dx >= st.pdf_side_rect.left
                        && dx <= st.pdf_side_rect.right
                        && dy >= st.pdf_side_rect.top;
                    if in_side {
                        st.pdf_side_scroll = (st.pdf_side_scroll - delta * 68.0).clamp(0.0, st.pdf_side_scroll_most);
                    } else {
                        st.scroll = (st.scroll - delta * 84.0).clamp(0.0, st.scroll_most);
                    }
                });
            }
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            let cap_consumed = STATE.with(|c| {
                c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).is_some_and(|st| {
                    chrome::handle_client_caption_click(h, px / st.scale, py / st.scale, st.w)
                })
            });
            if cap_consumed {
                return LRESULT(0);
            }
            let hit = STATE.with(|c| {
                c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(Hit::None, |st| st.hit_at(px / st.scale, py / st.scale))
            });
            handle_click(h, hit);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_CHAR => {
            let unit = wp.0 as u16;
            let changed = state(|st| match st.focus {
                Focus::PdfSearch => text_edit::typed("pdf_search", &mut st.pdf_search_text, unit, 128),
                Focus::QrText => {
                    let ch = text_edit::typed("qr_text", &mut st.qr_text, unit, 400);
                    if ch {
                        st.rebuild_qr();
                    }
                    ch
                }
                Focus::QrWifiSsid => {
                    let ch = text_edit::typed("qr_ssid", &mut st.qr_ssid, unit, 64);
                    if ch {
                        st.rebuild_qr();
                    }
                    ch
                }
                Focus::QrWifiPass => {
                    let ch = text_edit::typed_secret("qr_pass", &mut st.qr_pass, unit, 128);
                    if ch {
                        st.rebuild_qr();
                    }
                    ch
                }
                Focus::None => false,
            })
            .unwrap_or(false);
            if changed {
                let _ = InvalidateRect(Some(h), None, false);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            let focus = state(|st| st.focus).unwrap_or(Focus::None);
            if focus != Focus::None {
                if vk == VK_ESCAPE {
                    state(|st| st.focus = Focus::None);
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                if vk == VK_RETURN && focus == Focus::PdfSearch {
                    state(|st| st.run_pdf_search());
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                if vk == VK_TAB && matches!(focus, Focus::QrWifiSsid | Focus::QrWifiPass) {
                    state(|st| st.focus = if focus == Focus::QrWifiSsid { Focus::QrWifiPass } else { Focus::QrWifiSsid });
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
                let handled = state(|st| match st.focus {
                    Focus::PdfSearch => text_edit::key("pdf_search", &mut st.pdf_search_text, vk.0, 128),
                    Focus::QrText => {
                        let ch = text_edit::key("qr_text", &mut st.qr_text, vk.0, 400);
                        if ch {
                            st.rebuild_qr();
                        }
                        ch
                    }
                    Focus::QrWifiSsid => {
                        let ch = text_edit::key("qr_ssid", &mut st.qr_ssid, vk.0, 64);
                        if ch {
                            st.rebuild_qr();
                        }
                        ch
                    }
                    Focus::QrWifiPass => {
                        let ch = text_edit::key_secret("qr_pass", &mut st.qr_pass, vk.0, 128);
                        if ch {
                            st.rebuild_qr();
                        }
                        ch
                    }
                    Focus::None => false,
                })
                .unwrap_or(false);
                if handled {
                    let _ = InvalidateRect(Some(h), None, false);
                    return LRESULT(0);
                }
            }

            // SAFETY: reads this thread's keyboard state.
            let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
            let ctrl = held(VK_CONTROL);
            let pdf = state(|st| st.tab == Tab::Pdf).unwrap_or(false);
            let hit = match vk {
                VK_ESCAPE => {
                    state(|st| st.pdf_more_open = false);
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
                VK_LEFT if state(|st| st.tab == Tab::Scanner) == Some(true) => Hit::ScanPrev,
                VK_RIGHT if state(|st| st.tab == Tab::Scanner) == Some(true) => Hit::ScanNext,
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
            handle_click(h, hit);
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_CLOSE => {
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
    // Dismiss PDF More menu on any click outside it
    if !matches!(hit, Hit::PdfMoreToggle | Hit::PdfSplit | Hit::PdfMerge) {
        state(|st| st.pdf_more_open = false);
    }
    // Clear text focus when clicking outside text boxes
    if !matches!(hit, Hit::PdfSearchBox | Hit::PdfSearchRun | Hit::QrFocus(_)) {
        state(|st| st.focus = Focus::None);
    }

    match hit {
        Hit::None => {}
        Hit::Tab(t) => {
            state(|st| {
                st.tab = t;
                st.scroll = 0.0;
                st.scroll_most = 0.0;
                st.status.clear();
                match t {
                    Tab::Scanner => st.load_scanners(false),
                    Tab::Backup => st.load_backup(false),
                    Tab::Qr => st.rebuild_qr(),
                    Tab::Pdf => {}
                }
            });
        }
        Hit::PdfSidebarToggle => {
            state(|st| st.pdf_sidebar = !st.pdf_sidebar);
        }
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
        Hit::PdfRotate => {
            state(|st| st.pdf_rot = (st.pdf_rot + 1) % 4);
        }
        Hit::PdfSearchBox => {
            state(|st| st.focus = Focus::PdfSearch);
        }
        Hit::PdfSearchRun => {
            state(|st| st.run_pdf_search());
        }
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
        Hit::PdfMoreToggle => {
            state(|st| st.pdf_more_open = !st.pdf_more_open);
        }
        Hit::PdfMerge => {
            state(|st| st.pdf_more_open = false);
            let mut inputs = img::open_multi_files_dialog(h, "PDF files (*.pdf)", "*.pdf");
            if inputs.len() == 1 {
                state(|st| st.status = "Choose two or more PDF files: hold Ctrl and click them".into());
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
                state(|st| st.status = e);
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
        Hit::PdfThumb(pg) | Hit::PdfSearchJump(pg) => {
            state(|st| st.jump_to_page(pg));
        }
        Hit::ScanRefresh => {
            state(|st| st.load_scanners(true));
        }
        Hit::ScanDevice(i) => {
            state(|st| {
                if i < st.scanners.len() {
                    st.scanner_idx = i;
                }
            });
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
                Err(e) => {
                    state(|st| st.status = e);
                }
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
        Hit::ScanPrev => {
            state(|st| st.scan_idx = st.scan_idx.saturating_sub(1));
        }
        Hit::ScanNext => {
            state(|st| {
                if st.scan_idx + 1 < st.scan_pages.len() {
                    st.scan_idx += 1;
                }
            });
        }
        Hit::ScanDeletePage => {
            state(|st| {
                if st.scan_idx < st.scan_pages.len() {
                    st.scan_pages.remove(st.scan_idx);
                    if st.scan_idx >= st.scan_pages.len() && st.scan_idx > 0 {
                        st.scan_idx -= 1;
                    }
                }
            });
        }
        Hit::ScanSavePdf => {
            let pages = state(|st| st.scan_pages.clone()).unwrap_or_default();
            if pages.is_empty() {
                return;
            }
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
                state(|st| st.status = "Copied".into());
            }
        }
        Hit::ScanSaveOcr => {
            let txt = state(|s| s.scan_ocr_text.clone()).unwrap_or_default();
            if !txt.is_empty() {
                if let Some(out) = img::save_file_dialog(h, &format!("{}.txt", crate::lang::tr("Scan")), "Text (*.txt)", "*.txt") {
                    let ok = std::fs::write(&out, txt).is_ok();
                    state(|st| st.status = if ok { "Saved".into() } else { "The file could not be saved there".into() });
                }
            }
        }
        Hit::BkRefresh => {
            state(|st| st.load_backup(true));
        }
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
            state(|st| {
                if let Some(f) = st.bk_folders.get_mut(i) {
                    f.checked = !f.checked;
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
                    st.status = "Choose a target drive or folder first".into();
                    return;
                };
                if !st.bk_folders.iter().any(|f| f.checked) {
                    st.status = "Select at least one folder".into();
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
                        while let Ok(p) = prx.try_recv() {
                            let _ = tx.send(Msg::BackupTick(p));
                        }
                        unsafe {
                            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_WORKER, WPARAM(0), LPARAM(0));
                        }
                    });
                    while let Ok(p) = prx.try_recv() {
                        let _ = tx.send(Msg::BackupTick(p));
                    }
                    unsafe {
                        let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_WORKER, WPARAM(0), LPARAM(0));
                    }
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
                st.focus = match m {
                    QrMode::Wifi => Focus::QrWifiSsid,
                    QrMode::Text => Focus::QrText,
                };
                st.rebuild_qr();
            });
        }
        Hit::QrSecBtn(s) => {
            state(|st| {
                st.qr_sec = s;
                st.rebuild_qr();
            });
        }
        Hit::QrFocus(f) => {
            state(|st| st.focus = f);
        }
        Hit::QrTogglePass => {
            state(|st| st.qr_show_pass = !st.qr_show_pass);
        }
        Hit::QrCopyPayload => {
            let p = state(|s| s.qr_payload.clone()).unwrap_or_default();
            if !p.is_empty() {
                aether_core::clipboard::set_text(h, &p);
                state(|st| st.status = "Payload copied".into());
            }
        }
        Hit::QrCopyImage => {
            let im = state(|s| s.qr_preview.clone()).flatten();
            if let Some(im) = im {
                let ok = img::copy_bgra_to_clipboard(h, &im);
                state(|st| st.status = if ok { "Image copied".into() } else { "The picture could not be copied".into() });
            }
        }
        Hit::QrSavePng => {
            let im = state(|s| s.qr_preview.clone()).flatten();
            if let Some(im) = im {
                if let Some(out) = img::save_file_dialog(h, "QR.png", "PNG picture (*.png)", "*.png") {
                    let r = img::encode_png_file(&out, &im);
                    state(|st| st.status = r.map_or_else(|e| e, |()| "Saved PNG".into()));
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
                None => {
                    state(|st| st.status = "No image on clipboard".into());
                }
            }
        }
        Hit::QrScanScreen => {
            unsafe {
                let _ = ShowWindow(h, SW_MINIMIZE);
            }
            std::thread::sleep(std::time::Duration::from_millis(220));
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
                None => {
                    state(|st| st.status = "The screen could not be read".into());
                }
            }
        }
        Hit::QrCopyDecoded => {
            let txt = state(|s| s.qr_decoded.clone()).unwrap_or_default();
            if !txt.is_empty() {
                aether_core::clipboard::set_text(h, &txt);
                state(|st| st.status = "Copied".into());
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
    let title_w = to_wide_z(&crate::lang::tr("Daily Tools"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1020.0 * scale).round() as i32,
            (690.0 * scale).round() as i32,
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
    }

    let mut cr = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut cr);
    }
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
        scroll: 0.0,
        scroll_most: 0.0,
        hover: Hit::None,
        cap_hot: None,
        hits: Vec::new(),
        tabs_rect: Rect::default(),
        tracking: false,
        msg_settings: settings_msg(),
        rx_list: Vec::new(),
        focus: Focus::None,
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
        pdf_pages: HashMap::new(),
        pdf_rot_pages: HashMap::new(),
        pdf_thumbs: HashMap::new(),
        pdf_rot_thumbs: HashMap::new(),
        pdf_pending: HashSet::new(),
        pdf_thumb_pending: HashSet::new(),
        pdf_stop: Arc::new(AtomicBool::new(false)),
        pdf_search_stop: Arc::new(AtomicBool::new(false)),
        pdf_search_text: String::new(),
        pdf_hits: Vec::new(),
        pdf_searching: false,
        pdf_busy: false,
        pdf_locked: None,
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
