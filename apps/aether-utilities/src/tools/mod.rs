//! AetherRS Daily Tools (`aethertools.exe`):
//! (a) Lightweight PDF Reader, Text Search, Print, Merge & Split (`Windows.Data.Pdf`)
//! (b) Document Scanner (WIA 2.0) + Offline OCR (`src/snip/ocr.rs`)
//! (c) Safe Incremental Personal File Backup to External Drives
//! (d) Pure-Rust QR Code Generator & Decoder (File, Clipboard, Screen)

pub mod backup;
use aether_core::few::SortFew;
pub use aether_shell_core::img;
pub mod pdf;
pub mod pdfcopy;
pub use aether_shell_core::qr;
pub mod scanner;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_ADD, VK_CONTROL, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_ui::caption::CaptionButton;
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::chrome;
use crate::app_frame::{apply_frame, prompt_text, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use img::BgraImage;

const CLASS: &str = "AetherRSTools";
const WM_WORKER: u32 = WM_APP + 1;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Pdf,
    Scanner,
    Backup,
    Qr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Tab(Tab),
    // PDF
    PdfOpen,
    PdfPrev,
    PdfNext,
    PdfZoomOut,
    PdfZoomIn,
    PdfSearch,
    PdfSearchJump(u32),
    PdfPrint,
    PdfMerge,
    PdfSplit,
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
    QrEditText,
    QrWifiPreset,
    QrCopyImage,
    QrSavePng,
    QrScanFile,
    QrScanClipboard,
    QrScanScreen,
    QrCopyDecoded,
    QrOpenLink,
}

enum Msg {
    PdfOpened(PathBuf, Result<(pdf::PdfMeta, BgraImage), String>),
    PdfRendered(u32, Result<BgraImage, String>),
    /// Page, all pages, what was found there.
    PdfSearched(u32, u32, Option<pdf::PdfSearchHit>),
    PdfSearchDone(Result<(), String>),
    SheetAdded(Result<Arc<img::Sheet>, String>),
    FolderAdded(backup::BackupFolder),
    PdfOpDone(Result<String, String>),
    ScannersListed(Vec<scanner::ScannerInfo>),
    OcrDone(Result<String, String>),
    BackupScanDone(Vec<backup::BackupDrive>, Vec<backup::BackupFolder>),
    BackupTick(backup::BackupProgress),
    QrDecoded(Result<String, String>),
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
    /// How far the page can be scrolled, from the last time it was drawn.
    scroll_most: f32,
    /// Button that the keyboard is on.
    focus: Option<usize>,
    hover: Hit,
    cap_hot: Option<CaptionButton>,
    hits: Vec<(Rect, Hit)>,
    tracking: bool,
    msg_settings: u32,
    rx_list: Vec<Receiver<Msg>>,

    // PDF state
    pdf_meta: Option<pdf::PdfMeta>,
    pdf_page: u32,
    pdf_zoom: f32,
    pdf_img: Option<BgraImage>,
    pdf_busy: bool,
    pdf_hits: Vec<pdf::PdfSearchHit>,
    pdf_searching: bool,
    /// Ends the search that runs now.
    pdf_stop: Arc<AtomicBool>,
    /// A file that wants a password, asked for when the window is not busy.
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

    // QR state
    qr_input: String,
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

    /// Work beside the window that has more than one thing to tell.
    fn spawn_many(&mut self, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        let (tx, rx) = channel();
        self.rx_list.push(rx);
        let raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            f(&|m| {
                if tx.send(m).is_ok() {
                    // SAFETY: a message without pointers; a window that is gone does not get it.
                    let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_WORKER, WPARAM(0), LPARAM(0)) };
                }
            });
        });
    }

    fn new_search(&mut self) -> Arc<AtomicBool> {
        self.pdf_stop.store(true, Ordering::Relaxed);
        self.pdf_searching = false;
        self.pdf_stop = Arc::new(AtomicBool::new(false));
        self.pdf_stop.clone()
    }

    /// As many pixels as the page has on the screen.
    fn pdf_wide(&self) -> u32 {
        (960.0 * self.pdf_zoom * self.scale).round() as u32
    }

    fn open_pdf(&mut self, path: PathBuf, password: Option<String>) {
        self.new_search();
        self.pdf_busy = true;
        self.pdf_hits.clear();
        self.status = "Opening...".into();
        let wide = self.pdf_wide();
        self.spawn_job(move || {
            let res = pdf::inspect_pdf(&path, password.as_deref()).and_then(|meta| {
                let first = pdf::render_pdf_page(&meta, 0, wide)?;
                Ok((meta, first))
            });
            Msg::PdfOpened(path, res)
        });
    }

    fn render_current_pdf_page(&mut self) {
        let Some(meta) = self.pdf_meta.clone() else { return };
        let (page, wide) = (self.pdf_page, self.pdf_wide());
        self.pdf_busy = true;
        self.spawn_job(move || Msg::PdfRendered(page, pdf::render_pdf_page(&meta, page, wide)));
    }

    fn go_to_page(&mut self, page: u32) {
        let last = self.pdf_meta.as_ref().map_or(0, |m| m.page_count - 1);
        if self.pdf_meta.is_some() && page.min(last) != self.pdf_page {
            self.pdf_page = page.min(last);
            self.scroll = 0.0;
            self.render_current_pdf_page();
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
        self.status = "Looking for drives...".into();
        self.spawn_job(|| Msg::BackupScanDone(backup::list_external_drives(), backup::default_personal_folders()));
    }

    fn rebuild_qr(&mut self) {
        match qr::encode_qr(&self.qr_input) {
            Ok(m) => {
                self.qr_preview = Some(m.render_bgra(8));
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
        for m in arrived {
            match m {
                Msg::PdfOpened(_, Ok((meta, bmp))) => {
                    self.pdf_busy = false;
                    self.status = crate::lang::keep(&meta.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).to_string();
                    self.pdf_meta = Some(meta);
                    self.pdf_page = 0;
                    self.pdf_img = Some(bmp);
                    self.scroll = 0.0;
                }
                Msg::PdfOpened(path, Err(e)) => {
                    self.pdf_busy = false;
                    if e == pdf::PASSWORD {
                        self.status = "This PDF has a password".into();
                        self.pdf_locked = Some(path);
                    } else {
                        self.status = e;
                    }
                }
                Msg::PdfRendered(page, Ok(bmp)) => {
                    self.pdf_busy = false;
                    if page == self.pdf_page {
                        self.pdf_img = Some(bmp);
                    }
                }
                Msg::PdfRendered(_, Err(e)) => {
                    self.pdf_busy = false;
                    self.status = e;
                }
                Msg::PdfSearched(page, all, hit) => {
                    // What an older search still says does not count.
                    if self.pdf_searching {
                        self.pdf_hits.extend(hit);
                        self.status = format!("Searching page {} of {all}", page + 1);
                    }
                }
                Msg::PdfSearchDone(r) => {
                    self.pdf_searching = false;
                    self.status = match (r, self.pdf_hits.len()) {
                        (Err(e), _) => e,
                        (_, 0) => "Not found in this PDF".into(),
                        (_, 1) => "Found on 1 page".into(),
                        (_, n) => format!("Found on {n} pages"),
                    };
                }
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
                    self.status = if self.scanners.is_empty() {
                        "No scanner was found. Connect one, or open a picture".into()
                    } else {
                        String::new()
                    };
                }
                Msg::OcrDone(Ok(text)) => {
                    self.scan_ocr_busy = false;
                    self.scan_ocr_text = text;
                    self.status = if self.scan_ocr_text.is_empty() {
                        "No text was found on this page".into()
                    } else {
                        "Done".into()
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
                    self.status = if self.bk_drives.is_empty() {
                        "No other drive was found. Connect one, or choose a folder".into()
                    } else {
                        String::new()
                    };
                }
                Msg::BackupTick(prog) => {
                    if prog.done {
                        self.bk_running = false;
                        self.status = match &prog.error {
                            Some(e) => e.clone(),
                            None if prog.cancelled => "Stopped. The next backup goes on from here".into(),
                            None if prog.failed_files > 0 => "Done, but some files could not be copied".into(),
                            None => "Done. Everything is copied".into(),
                        };
                    }
                    self.bk_progress = Some(prog);
                }
                Msg::QrDecoded(Ok(text)) => {
                    self.qr_busy = false;
                    self.qr_decoded = text;
                    self.status = "Done".into();
                }
                Msg::QrDecoded(Err(e)) => {
                    self.qr_busy = false;
                    self.status = e;
                }
            }
        }
    }

    fn active_backup_dest(&self) -> Option<PathBuf> {
        if let Some(ref p) = self.bk_custom_dest {
            return Some(p.clone());
        }
        self.bk_drive_idx.and_then(|i| self.bk_drives.get(i)).map(|d| d.root.clone())
    }

    fn paint(&mut self, hdc: HDC) {
        let pw = (self.w * self.scale).round().max(1.0) as i32;
        let ph = (self.h * self.scale).round().max(1.0) as i32;
        Canvas::with_cached(pw, ph, self.scale, |c| {
            self.paint_inner(c);
            c.blit_with(hdc, &self.hits);
        });
    }

    fn paint_inner(&mut self, c: &Canvas) {
        c.set_mica(true);
        c.backdrop(self.dark);
        self.hits.clear();

        let dark = self.dark;
        let text = if dark { rgba(244, 244, 246, 1.0) } else { rgba(24, 24, 28, 1.0) };
        let sub = if dark { rgba(168, 172, 182, 1.0) } else { rgba(96, 100, 110, 1.0) };
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.86) };
        let row_hov = if dark { rgba(255, 255, 255, 0.06) } else { rgba(0, 0, 0, 0.04) };
        let border = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.09) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.92) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.15) } else { rgba(240, 240, 245, 0.98) };

        let f_h1 = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 400, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 13.0, 400, true, self.scale);

        let pad = 18.0f32;
        chrome::draw_titlebar(
            c,
            self.hwnd,
            self.w,
            self.scale,
            dark,
            self.accent,
            Some("\u{E90F}"),
            "Daily Tools",
            self.cap_hot,
        );

        // Top segmented pill tabs cleanly below the borderless Mica title strip.
        let wide = |s: &str, least: f32| (c.text_w(s, &f_btn) + 22.0).max(least);
        let ty = 44.0;
        let tabs = [
            (Tab::Pdf, "PDF"),
            (Tab::Scanner, "Scan"),
            (Tab::Backup, "Backup"),
            (Tab::Qr, "QR Code"),
        ];
        let tabs_w: f32 = tabs.iter().map(|(_, l)| wide(l, 96.0) + 6.0).sum::<f32>() + 2.0;
        let strip_r = Rect { left: pad, top: ty - 2.0, right: (pad + tabs_w).min(self.w - pad), bottom: ty + 34.0 };
        c.fill(strip_r, 10.0, if dark { rgba(255, 255, 255, 0.04) } else { rgba(0, 0, 0, 0.04) });
        c.stroke(strip_r, 10.0, border, 1.0);
        let mut tx = pad + 4.0;
        for (tab, lbl) in tabs {
            let r = Rect { left: tx, top: ty + 1.0, right: tx + wide(lbl, 96.0), bottom: ty + 31.0 };
            tx = r.right + 6.0;
            let active = self.tab == tab;
            if active || self.hover == Hit::Tab(tab) {
                c.fill(r, 7.5, if active { btn_hov } else { row_hov });
            }
            c.text(lbl, &f_btn, r, if active { text } else { sub });
            if active {
                c.fill(Rect { left: r.left + 16.0, top: r.bottom - 2.5, right: r.right - 16.0, bottom: r.bottom }, 1.25, self.accent);
            }
            self.hits.push((r, Hit::Tab(tab)));
        }

        let main_r = Rect { left: pad, top: 88.0, right: self.w - pad, bottom: self.h - 36.0 };
        chrome::draw_card(c, main_r, 12.0, dark, card, border);

        let hover = self.hover;
        let accent = self.accent;
        let draw_btn = |hits: &mut Vec<(Rect, Hit)>, x: f32, y: f32, lbl: &str, primary: bool, hit: Hit| -> f32 {
            let bw = wide(lbl, 68.0);
            let r = Rect { left: x, top: y, right: x + bw, bottom: y + 30.0 };
            let bg = if primary {
                accent
            } else if hover == hit {
                btn_hov
            } else {
                btn_bg
            };
            c.fill(r, 7.0, bg);
            if !primary {
                c.stroke(r, 7.0, border, 1.0);
            }
            c.text(lbl, &f_btn, r, if primary { rgba(255, 255, 255, 1.0) } else { text });
            hits.push((r, hit));
            r.right + 6.0
        };

        match self.tab {
            Tab::Pdf => {
                let mut x = main_r.left + 12.0;
                let y = main_r.top + 10.0;
                x = draw_btn(&mut self.hits, x, y, "Open PDF", true, Hit::PdfOpen);
                if self.pdf_meta.is_some() {
                    x = draw_btn(&mut self.hits, x, y, "Prev", false, Hit::PdfPrev);
                    x = draw_btn(&mut self.hits, x, y, "Next", false, Hit::PdfNext);
                    x = draw_btn(&mut self.hits, x, y, "-", false, Hit::PdfZoomOut);
                    x = draw_btn(&mut self.hits, x, y, "+", false, Hit::PdfZoomIn);
                    x = draw_btn(&mut self.hits, x, y, "Search...", false, Hit::PdfSearch);
                    x = draw_btn(&mut self.hits, x, y, "Print...", false, Hit::PdfPrint);
                    x = draw_btn(&mut self.hits, x, y, "Take out pages...", false, Hit::PdfSplit);
                }
                let _ = draw_btn(&mut self.hits, x, y, "Join PDFs...", false, Hit::PdfMerge);

                let sep_y = y + 38.0;
                c.line(main_r.left, sep_y, main_r.right, sep_y, border, 1.0);

                let side_w = if self.pdf_hits.is_empty() { 0.0 } else { 220.0 };
                let view_r = Rect { left: main_r.left + 10.0, top: sep_y + 8.0, right: main_r.right - 10.0 - side_w, bottom: main_r.bottom - 10.0 };
                c.set_clip(Some(view_r));
                if let Some(ref bmp) = self.pdf_img {
                    let vw = (view_r.right - view_r.left - 16.0).max(100.0);
                    let vh = (view_r.bottom - view_r.top - 28.0).max(100.0);
                    let base_scale = (vw / bmp.w.max(1) as f32).min(vh / bmp.h.max(1) as f32);
                    let draw_w = bmp.w as f32 * base_scale * self.pdf_zoom;
                    let draw_h = bmp.h as f32 * base_scale * self.pdf_zoom;
                    let ix = view_r.left + ((view_r.right - view_r.left) - draw_w).max(8.0) * 0.5;
                    self.scroll_most = (draw_h + 30.0 - (view_r.bottom - view_r.top)).max(0.0);
                    self.scroll = self.scroll.min(self.scroll_most);
                    let iy = view_r.top + 22.0 - self.scroll;
                    if let Some(ref m) = self.pdf_meta {
                        let pg_lbl = format!("Page {} of {}  ({}%)", self.pdf_page + 1, m.page_count, (self.pdf_zoom * 100.0).round() as u32);
                        c.text(&pg_lbl, &f_sub, Rect { left: view_r.left + 6.0, top: view_r.top, right: view_r.right - 6.0, bottom: view_r.top + 18.0 }, sub);
                    }
                    c.image(&bmp.px, bmp.w as i32, bmp.h as i32, Rect { left: ix, top: iy, right: ix + draw_w, bottom: iy + draw_h }, false, true);
                } else {
                    let hint = if self.pdf_busy { "Opening..." } else { "Open a PDF to read, search, or print it, or to take out pages. Join PDFs makes one file out of several." };
                    wrapped(c, hint, &f_body, Rect { left: view_r.left + 16.0, top: view_r.top + 20.0, right: view_r.right - 16.0, bottom: view_r.top + 90.0 }, sub);
                }
                c.set_clip(None);

                if !self.pdf_hits.is_empty() {
                    let sr = Rect { left: view_r.right + 8.0, top: sep_y + 8.0, right: main_r.right - 10.0, bottom: main_r.bottom - 10.0 };
                    c.line(sr.left - 4.0, sr.top, sr.left - 4.0, sr.bottom, border, 1.0);
                    c.text("Search matches", &f_sec, Rect { left: sr.left + 4.0, top: sr.top, right: sr.right, bottom: sr.top + 22.0 }, text);
                    let mut hy = sr.top + 26.0;
                    for hit in self.pdf_hits.iter().take(18) {
                        let rr = Rect { left: sr.left + 2.0, top: hy, right: sr.right - 2.0, bottom: hy + 42.0 };
                        if rr.bottom > sr.bottom {
                            break;
                        }
                        if self.hover == Hit::PdfSearchJump(hit.page_index) {
                            c.fill(rr, 5.0, row_hov);
                        }
                        c.text(&format!("Page {}", hit.page_index + 1), &f_sec, Rect { left: rr.left + 6.0, top: rr.top + 2.0, right: rr.right - 4.0, bottom: rr.top + 19.0 }, accent);
                        c.text(crate::lang::keep(&hit.snippet), &f_sub, Rect { left: rr.left + 6.0, top: rr.top + 20.0, right: rr.right - 4.0, bottom: rr.bottom - 2.0 }, sub);
                        self.hits.push((rr, Hit::PdfSearchJump(hit.page_index)));
                        hy += 46.0;
                    }
                }
            }
            Tab::Scanner => {
                let mut x = main_r.left + 12.0;
                let y = main_r.top + 10.0;
                x = draw_btn(&mut self.hits, x, y, "Scan", true, Hit::ScanAcquire);
                x = draw_btn(&mut self.hits, x, y, "Open picture...", false, Hit::ScanImport);
                x = draw_btn(&mut self.hits, x, y, "Look again", false, Hit::ScanRefresh);
                if !self.scan_pages.is_empty() {
                    x = draw_btn(&mut self.hits, x, y, "Read text", false, Hit::ScanOcr);
                    x = draw_btn(&mut self.hits, x, y, "Save PDF", false, Hit::ScanSavePdf);
                    let _ = draw_btn(&mut self.hits, x, y, "Save PNG", false, Hit::ScanSavePng);
                }
                let sep_y = y + 38.0;
                c.line(main_r.left, sep_y, main_r.right, sep_y, border, 1.0);

                // Left column: scanners + scanned page preview; Right column: extracted OCR text
                let split_x = main_r.left + (main_r.right - main_r.left) * 0.56;
                let mut sy = sep_y + 10.0;
                let dev_hdr = if self.scanners.is_empty() {
                    "No scanner was found. Connect one, or open a picture".to_string()
                } else {
                    "Scanners".to_string()
                };
                c.text(&dev_hdr, &f_sub, Rect { left: main_r.left + 14.0, top: sy, right: split_x - 10.0, bottom: sy + 18.0 }, sub);
                sy += 22.0;
                for (i, sc) in self.scanners.iter().take(3).enumerate() {
                    let rr = Rect { left: main_r.left + 14.0, top: sy, right: split_x - 12.0, bottom: sy + 28.0 };
                    let sel = i == self.scanner_idx;
                    c.fill(rr, 5.0, if sel { btn_hov } else if self.hover == Hit::ScanDevice(i) { row_hov } else { btn_bg });
                    c.stroke(rr, 5.0, if sel { accent } else { border }, if sel { 1.4 } else { 1.0 });
                    c.text(crate::lang::keep(&sc.name), &f_body, Rect { left: rr.left + 8.0, top: rr.top + 4.0, right: rr.right - 8.0, bottom: rr.bottom - 2.0 }, text);
                    self.hits.push((rr, Hit::ScanDevice(i)));
                    sy += 32.0;
                }

                if !self.scan_pages.is_empty() {
                    let mut px = main_r.left + 14.0;
                    px = draw_btn(&mut self.hits, px, sy + 2.0, "Prev", false, Hit::ScanPrev);
                    px = draw_btn(&mut self.hits, px, sy + 2.0, "Next", false, Hit::ScanNext);
                    px = draw_btn(&mut self.hits, px, sy + 2.0, "Remove page", false, Hit::ScanDeletePage);
                    let pg_s = format!("Page {} of {}", self.scan_idx + 1, self.scan_pages.len());
                    c.text(&pg_s, &f_sub, Rect { left: px + 6.0, top: sy + 9.0, right: split_x - 10.0, bottom: sy + 28.0 }, sub);
                    sy += 38.0;
                    if let Some(im) = self.scan_pages.get(self.scan_idx).map(|s| &s.view) {
                        let box_r = Rect { left: main_r.left + 14.0, top: sy, right: split_x - 12.0, bottom: main_r.bottom - 12.0 };
                        let s = ((box_r.right - box_r.left) / im.w.max(1) as f32).min((box_r.bottom - box_r.top) / im.h.max(1) as f32).max(0.05);
                        let dw = im.w as f32 * s;
                        let dh = im.h as f32 * s;
                        let ix = box_r.left + ((box_r.right - box_r.left) - dw) * 0.5;
                        let iy = box_r.top + ((box_r.bottom - box_r.top) - dh) * 0.5;
                        c.image(&im.px, im.w as i32, im.h as i32, Rect { left: ix, top: iy, right: ix + dw, bottom: iy + dh }, false, true);
                    }
                } else {
                    wrapped(c, "Your pages appear here. Scan as many as you like and save them as one PDF.", &f_body, Rect { left: main_r.left + 14.0, top: sy + 16.0, right: split_x - 14.0, bottom: sy + 72.0 }, sub);
                }

                // Right column: OCR output
                c.line(split_x, sep_y + 8.0, split_x, main_r.bottom - 8.0, border, 1.0);
                let rx = split_x + 14.0;
                c.text("Text on this page", &f_sec, Rect { left: rx, top: sep_y + 10.0, right: main_r.right - 14.0, bottom: sep_y + 30.0 }, text);
                if !self.scan_ocr_text.is_empty() {
                    let nx = draw_btn(&mut self.hits, rx, sep_y + 34.0, "Copy text", false, Hit::ScanCopyOcr);
                    let _ = draw_btn(&mut self.hits, nx, sep_y + 34.0, "Save .txt", false, Hit::ScanSaveOcr);
                }
                let ocr_r = Rect { left: rx, top: sep_y + 72.0, right: main_r.right - 14.0, bottom: main_r.bottom - 12.0 };
                c.set_clip(Some(ocr_r));
                if self.scan_ocr_busy {
                    c.text("Reading...", &f_body, ocr_r, sub);
                } else if self.scan_ocr_text.is_empty() {
                    wrapped(c, "Read text turns the words on a page into text you can copy. Nothing leaves this PC.", &f_body, ocr_r, sub);
                } else {
                    self.scroll_most = (self.scan_ocr_text.lines().count() as f32 * 19.0 - (ocr_r.bottom - ocr_r.top)).max(0.0);
                    self.scroll = self.scroll.min(self.scroll_most);
                    let mut ly = ocr_r.top - self.scroll;
                    for line in self.scan_ocr_text.lines() {
                        if ly + 18.0 >= ocr_r.top && ly <= ocr_r.bottom {
                            c.text(crate::lang::keep(line), &f_body, Rect { left: ocr_r.left, top: ly, right: ocr_r.right, bottom: ly + 19.0 }, text);
                        }
                        ly += 19.0;
                    }
                }
                c.set_clip(None);
            }
            Tab::Backup => {
                let mut x = main_r.left + 12.0;
                let y = main_r.top + 10.0;
                if self.bk_running {
                    x = draw_btn(&mut self.hits, x, y, "Stop", true, Hit::BkCancel);
                } else {
                    x = draw_btn(&mut self.hits, x, y, "Start backup", true, Hit::BkStart);
                    x = draw_btn(&mut self.hits, x, y, "Add folder...", false, Hit::BkAddFolder);
                    x = draw_btn(&mut self.hits, x, y, "Other place...", false, Hit::BkPickDest);
                    x = draw_btn(&mut self.hits, x, y, "Look again", false, Hit::BkRefresh);
                }
                if self.bk_progress.as_ref().is_some_and(|p| p.done && p.error.is_none()) {
                    let _ = draw_btn(&mut self.hits, x, y, "Open the copies", false, Hit::BkOpenDest);
                }
                let sep_y = y + 38.0;
                c.line(main_r.left, sep_y, main_r.right, sep_y, border, 1.0);

                let split_x = main_r.left + (main_r.right - main_r.left) * 0.54;
                // Left: personal folders to back up
                c.text("Folders to copy. Your files stay as they are", &f_sec, Rect { left: main_r.left + 14.0, top: sep_y + 10.0, right: split_x - 10.0, bottom: sep_y + 30.0 }, text);
                let mut fy = sep_y + 36.0;
                for (i, f) in self.bk_folders.iter().enumerate() {
                    let rr = Rect { left: main_r.left + 12.0, top: fy, right: split_x - 12.0, bottom: fy + 48.0 };
                    if rr.bottom > main_r.bottom - 10.0 {
                        break;
                    }
                    if self.hover == Hit::BkFolderToggle(i) {
                        c.fill(rr, 6.0, row_hov);
                    }
                    let cb = Rect { left: rr.left + 8.0, top: rr.top + 14.0, right: rr.left + 28.0, bottom: rr.top + 34.0 };
                    if f.checked {
                        c.fill(cb, 4.0, accent);
                        c.text("\u{E73E}", &f_ico, cb, rgba(255, 255, 255, 1.0));
                    } else {
                        c.stroke(cb, 4.0, sub, 1.3);
                    }
                    c.text(crate::lang::keep(&f.name), &f_body, Rect { left: rr.left + 38.0, top: rr.top + 6.0, right: rr.right - 110.0, bottom: rr.top + 25.0 }, text);
                    c.text(crate::lang::keep(&f.path.to_string_lossy()), &f_sub, Rect { left: rr.left + 38.0, top: rr.top + 26.0, right: rr.right - 110.0, bottom: rr.top + 44.0 }, sub);
                    let sz = aether_core::fmt::fmt_bytes(f.bytes);
                    let sw = c.text_w(&sz, &f_sec) + 4.0;
                    c.text(&sz, &f_sec, Rect { left: rr.right - 8.0 - sw, top: rr.top + 7.0, right: rr.right - 8.0, bottom: rr.top + 25.0 }, text);
                    let fc = format!("{} files", f.files);
                    let fw = c.text_w(&fc, &f_sub) + 4.0;
                    c.text(&fc, &f_sub, Rect { left: rr.right - 8.0 - fw, top: rr.top + 27.0, right: rr.right - 8.0, bottom: rr.top + 44.0 }, sub);
                    if !self.bk_running {
                        self.hits.push((rr, Hit::BkFolderToggle(i)));
                    }
                    fy += 52.0;
                }

                // Right: destination drives + progress
                c.line(split_x, sep_y + 8.0, split_x, main_r.bottom - 8.0, border, 1.0);
                let rx = split_x + 14.0;
                c.text("Where the copies go", &f_sec, Rect { left: rx, top: sep_y + 10.0, right: main_r.right - 14.0, bottom: sep_y + 30.0 }, text);
                let mut dy = sep_y + 36.0;
                if self.bk_scanning {
                    c.text("Looking for drives...", &f_body, Rect { left: rx, top: dy, right: main_r.right - 14.0, bottom: dy + 22.0 }, sub);
                    dy += 28.0;
                } else if self.bk_drives.is_empty() && self.bk_custom_dest.is_none() {
                    wrapped(c, "Connect a USB drive, or choose another folder.", &f_body, Rect { left: rx, top: dy, right: main_r.right - 14.0, bottom: dy + 44.0 }, sub);
                    dy += 50.0;
                } else {
                    for (i, d) in self.bk_drives.iter().enumerate() {
                        let rr = Rect { left: rx, top: dy, right: main_r.right - 14.0, bottom: dy + 46.0 };
                        let active = self.bk_custom_dest.is_none() && self.bk_drive_idx == Some(i);
                        c.fill(rr, 6.0, if active { btn_hov } else if self.hover == Hit::BkDrive(i) { row_hov } else { btn_bg });
                        c.stroke(rr, 6.0, if active { accent } else { border }, if active { 1.5 } else { 1.0 });
                        let head = format!("{} ({})", d.label, d.root.to_string_lossy().trim_end_matches('\\'));
                        c.text(crate::lang::keep(&head), &f_body, Rect { left: rr.left + 10.0, top: rr.top + 6.0, right: rr.right - 10.0, bottom: rr.top + 24.0 }, text);
                        let cap = format!("{} free of {}", aether_core::fmt::fmt_bytes(d.free_bytes), aether_core::fmt::fmt_bytes(d.total_bytes));
                        c.text(&cap, &f_sub, Rect { left: rr.left + 10.0, top: rr.top + 25.0, right: rr.right - 10.0, bottom: rr.top + 42.0 }, sub);
                        if !self.bk_running {
                            self.hits.push((rr, Hit::BkDrive(i)));
                        }
                        dy += 52.0;
                    }
                    if let Some(ref p) = self.bk_custom_dest {
                        c.text(&format!("Folder: {}", p.to_string_lossy()), &f_sub, Rect { left: rx, top: dy, right: main_r.right - 14.0, bottom: dy + 24.0 }, accent);
                        dy += 28.0;
                    }
                }

                if let Some(ref prog) = self.bk_progress {
                    dy += 8.0;
                    let pr = Rect { left: rx, top: dy, right: main_r.right - 14.0, bottom: (dy + 110.0).min(main_r.bottom - 12.0) };
                    c.fill(pr, 6.0, if dark { rgba(255, 255, 255, 0.04) } else { rgba(0, 0, 0, 0.03) });
                    c.stroke(pr, 6.0, border, 1.0);
                    let done = format!("Copied: {} ({})", prog.copied_files, aether_core::fmt::fmt_bytes(prog.copied_bytes));
                    c.text(&done, &f_body, Rect { left: pr.left + 10.0, top: pr.top + 8.0, right: pr.right - 10.0, bottom: pr.top + 28.0 }, text);
                    c.text(&format!("Already there: {}", prog.skipped_files), &f_sub, Rect { left: pr.left + 10.0, top: pr.top + 28.0, right: pr.right - 10.0, bottom: pr.top + 46.0 }, sub);
                    let left = match (prog.failed_files, prog.cloud_files) {
                        (0, 0) => String::new(),
                        (n, 0) => format!("Could not be read: {n}"),
                        (0, n) => format!("Only in the cloud, not copied: {n}"),
                        (n, m) => format!("Could not be read: {n}. Only in the cloud: {m}"),
                    };
                    c.text(&left, &f_sub, Rect { left: pr.left + 10.0, top: pr.top + 46.0, right: pr.right - 10.0, bottom: pr.top + 64.0 }, if prog.failed_files > 0 { rgba(224, 138, 40, 1.0) } else { sub });
                    c.text(crate::lang::keep(&prog.destination.to_string_lossy()), &f_sub, Rect { left: pr.left + 10.0, top: pr.top + 66.0, right: pr.right - 10.0, bottom: pr.top + 84.0 }, sub);
                    if !prog.current_file.is_empty() {
                        c.text(crate::lang::keep(&prog.current_file), &f_sub, Rect { left: pr.left + 10.0, top: pr.top + 86.0, right: pr.right - 10.0, bottom: pr.top + 104.0 }, sub);
                    }
                }
            }
            Tab::Qr => {
                let split_x = main_r.left + (main_r.right - main_r.left) * 0.50;
                // Left: QR Generator
                let lx = main_r.left + 14.0;
                let mut ly = main_r.top + 12.0;
                c.text("Make a QR code", &f_sec, Rect { left: lx, top: ly, right: split_x - 14.0, bottom: ly + 22.0 }, text);
                ly += 28.0;
                let mut bx = lx;
                bx = draw_btn(&mut self.hits, bx, ly, "Text or link...", true, Hit::QrEditText);
                bx = draw_btn(&mut self.hits, bx, ly, "Wi-Fi...", false, Hit::QrWifiPreset);
                if self.qr_preview.is_some() {
                    bx = draw_btn(&mut self.hits, bx, ly, "Copy image", false, Hit::QrCopyImage);
                    let _ = draw_btn(&mut self.hits, bx, ly, "Save PNG", false, Hit::QrSavePng);
                }
                ly += 38.0;
                c.text(if self.qr_input.is_empty() { "Choose Text or link, or Wi-Fi so guests can join by pointing their phone at it" } else { crate::lang::keep(&self.qr_input) }, &f_sub, Rect { left: lx, top: ly, right: split_x - 14.0, bottom: ly + 20.0 }, sub);
                ly += 26.0;
                if let Some(ref im) = self.qr_preview {
                    let avail = (split_x - 28.0 - lx).min(main_r.bottom - 18.0 - ly).clamp(120.0, 290.0);
                    let ix = lx + ((split_x - 14.0 - lx) - avail) * 0.5;
                    let card_r = Rect { left: ix - 6.0, top: ly, right: ix + avail + 6.0, bottom: ly + avail + 12.0 };
                    c.fill(card_r, 8.0, rgba(255, 255, 255, 1.0));
                    c.image(&im.px, im.w as i32, im.h as i32, Rect { left: ix, top: ly + 6.0, right: ix + avail, bottom: ly + 6.0 + avail }, false, false);
                }

                // Right: QR Reader
                c.line(split_x, main_r.top + 10.0, split_x, main_r.bottom - 10.0, border, 1.0);
                let rx = split_x + 14.0;
                let mut ry = main_r.top + 12.0;
                c.text("Read a QR code", &f_sec, Rect { left: rx, top: ry, right: main_r.right - 14.0, bottom: ry + 22.0 }, text);
                ry += 28.0;
                let mut rx_btn = rx;
                rx_btn = draw_btn(&mut self.hits, rx_btn, ry, "Open image...", true, Hit::QrScanFile);
                rx_btn = draw_btn(&mut self.hits, rx_btn, ry, "Paste image", false, Hit::QrScanClipboard);
                let _ = draw_btn(&mut self.hits, rx_btn, ry, "Scan screen", false, Hit::QrScanScreen);
                ry += 42.0;

                let res_r = Rect { left: rx, top: ry, right: main_r.right - 14.0, bottom: main_r.bottom - 52.0 };
                c.fill(res_r, 6.0, if dark { rgba(255, 255, 255, 0.04) } else { rgba(0, 0, 0, 0.03) });
                c.stroke(res_r, 6.0, border, 1.0);
                if self.qr_busy {
                    c.text("Looking...", &f_body, Rect { left: res_r.left + 12.0, top: res_r.top + 12.0, right: res_r.right - 12.0, bottom: res_r.top + 36.0 }, sub);
                } else if self.qr_decoded.is_empty() {
                    wrapped(c, "Open or paste a picture, or let AetherRS look for a code on your screen.", &f_body, Rect { left: res_r.left + 12.0, top: res_r.top + 12.0, right: res_r.right - 12.0, bottom: res_r.top + 56.0 }, sub);
                } else {
                    wrapped(c, crate::lang::keep(&self.qr_decoded), &f_body, Rect { left: res_r.left + 12.0, top: res_r.top + 12.0, right: res_r.right - 12.0, bottom: res_r.bottom - 12.0 }, text);
                }

                if !self.qr_decoded.is_empty() {
                    let ay = res_r.bottom + 10.0;
                    let ax = draw_btn(&mut self.hits, rx, ay, "Copy result", false, Hit::QrCopyDecoded);
                    if self.qr_decoded.starts_with("http://") || self.qr_decoded.starts_with("https://") {
                        let _ = draw_btn(&mut self.hits, ax, ay, "Open link", true, Hit::QrOpenLink);
                    }
                }
            }
        }

        if let Some((q, _)) = self.focus.and_then(|i| self.hits.get(i)) {
            c.stroke(Rect { left: q.left - 2.0, top: q.top - 2.0, right: q.right + 2.0, bottom: q.bottom + 2.0 }, 7.0, accent, 2.0);
        }

        // Bottom status bar
        c.text(&self.status, &f_sub, Rect { left: pad, top: self.h - 28.0, right: self.w - pad, bottom: self.h - 8.0 }, sub);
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
            let mut handled = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    handled = chrome::handle_nc_msg(
                        h,
                        msg,
                        wp,
                        lp,
                        st.scale,
                        st.w,
                        st.h,
                        0.0,
                        st.w - chrome::STRIP_W,
                        &mut st.cap_hot,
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
            crate::app_frame::keep_min_size(h, lp, 480.0, 400.0);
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
            if wp.0 & 8 != 0 {
                // With Ctrl: larger or smaller.
                handle_click(h, if delta > 0.0 { Hit::PdfZoomIn } else { Hit::PdfZoomOut });
            } else {
                state(|st| {
                    let to = st.scroll - delta * 60.0;
                    // Past the end of a page comes the next one.
                    if st.tab == Tab::Pdf && delta < 0.0 && st.scroll >= st.scroll_most {
                        st.go_to_page(st.pdf_page + 1);
                    } else if st.tab == Tab::Pdf && delta > 0.0 && st.scroll <= 0.0 {
                        st.go_to_page(st.pdf_page.saturating_sub(1));
                    } else {
                        st.scroll = to.clamp(0.0, st.scroll_most);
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
            state(|st| st.focus = None);
            handle_click(h, hit);
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            // SAFETY: a plain question about the keyboard.
            let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
            let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
            let pdf = state(|st| st.tab == Tab::Pdf).unwrap_or(false);
            let hit = match vk {
                VK_TAB => {
                    state(|st| {
                        let n = st.hits.len().max(1);
                        st.focus = Some(match st.focus {
                            None if shift => n - 1,
                            None => 0,
                            Some(i) => (i + if shift { n - 1 } else { 1 }) % n,
                        });
                    });
                    Hit::None
                }
                VK_RETURN | VK_SPACE => state(|st| st.focus.and_then(|i| st.hits.get(i)).map(|h| h.1)).flatten().unwrap_or(Hit::None),
                VK_LEFT | VK_PRIOR if pdf => Hit::PdfPrev,
                VK_RIGHT | VK_NEXT if pdf => Hit::PdfNext,
                VK_LEFT if state(|st| st.tab == Tab::Scanner) == Some(true) => Hit::ScanPrev,
                VK_RIGHT if state(|st| st.tab == Tab::Scanner) == Some(true) => Hit::ScanNext,
                VK_UP | VK_DOWN => {
                    let by = if vk == VK_UP { -60.0 } else { 60.0 };
                    state(|st| st.scroll = (st.scroll + by).clamp(0.0, st.scroll_most));
                    Hit::None
                }
                VK_HOME if pdf => Hit::PdfSearchJump(0),
                VK_END if pdf => Hit::PdfSearchJump(u32::MAX),
                VIRTUAL_KEY(0x4F) if ctrl => Hit::PdfOpen,
                VIRTUAL_KEY(0x46) if ctrl && pdf => Hit::PdfSearch,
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

/// Text over several lines, from the top of `r`.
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

/// Change something in the window. None while it is being drawn or used already.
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
    match hit {
        Hit::None => {}
        Hit::Tab(t) => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tab = t;
                    st.scroll = 0.0;
                    st.scroll_most = 0.0;
                    st.status.clear();
                    match t {
                        Tab::Scanner => st.load_scanners(false),
                        Tab::Backup => st.load_backup(false),
                        _ => {}
                    }
                }
            });
        }
        Hit::PdfOpen => {
            if let Some(p) = img::open_file_dialog(h, "PDF files (*.pdf)", "*.pdf") {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.open_pdf(p, None);
                    }
                });
            }
        }
        Hit::PdfPrev => {
            state(|st| st.go_to_page(st.pdf_page.saturating_sub(1)));
        }
        Hit::PdfNext => {
            state(|st| st.go_to_page(st.pdf_page + 1));
        }
        Hit::PdfZoomOut => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.pdf_zoom = (st.pdf_zoom - 0.25).clamp(0.5, 2.5);
                    st.render_current_pdf_page();
                }
            });
        }
        Hit::PdfZoomIn => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.pdf_zoom = (st.pdf_zoom + 0.25).clamp(0.5, 2.5);
                    st.render_current_pdf_page();
                }
            });
        }
        Hit::PdfSearch => {
            if state(|st| st.pdf_meta.is_none()).unwrap_or(true) {
                return;
            }
            let Some(q) = prompt_text(h, &crate::lang::tr("Search PDF"), &crate::lang::tr("Find text in pages:"), "").filter(|q| !q.trim().is_empty()) else { return };
            state(|st| {
                let Some(m) = st.pdf_meta.clone() else { return };
                let stop = st.new_search();
                st.pdf_searching = true;
                st.pdf_hits.clear();
                st.status = "Searching...".into();
                st.spawn_many(move |tell| {
                    let r = pdf::search_pdf_pages(&m, &q, |page, hit| {
                        if stop.load(Ordering::Relaxed) {
                            return false;
                        }
                        tell(Msg::PdfSearched(page, m.page_count, hit));
                        true
                    });
                    if !stop.load(Ordering::Relaxed) {
                        tell(Msg::PdfSearchDone(r));
                    }
                });
            });
        }
        Hit::PdfSearchJump(pg) => {
            state(|st| st.go_to_page(pg));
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
        Hit::PdfMerge => {
            let mut inputs = img::open_multi_files_dialog(h, "PDF files (*.pdf)", "*.pdf");
            if inputs.len() == 1 {
                state(|st| st.status = "Choose two or more PDF files: hold Ctrl and click them".into());
            }
            if inputs.len() < 2 {
                return;
            }
            // The dialog gives them in an order of its own.
            inputs.sort_few_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
            if let Some(out) = img::save_file_dialog(h, &format!("{}.pdf", crate::lang::tr("Joined")), "PDF files (*.pdf)", "*.pdf") {
                state(|st| {
                    st.status = "Joining the files...".into();
                    st.spawn_job(move || Msg::PdfOpDone(pdf::merge_pdfs(&inputs, &out).map(written)));
                });
            }
        }
        Hit::PdfSplit => {
            let Some(m) = state(|st| st.pdf_meta.clone()).flatten() else { return };
            let page = state(|st| st.pdf_page).unwrap_or(0) + 1;
            let Some(spec) = prompt_text(h, &crate::lang::tr("Take out pages"), &crate::lang::tr("Pages for the new file, like 1-3, 5:"), &page.to_string()) else { return };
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
        Hit::ScanRefresh => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.load_scanners(true);
                }
            });
        }
        Hit::ScanDevice(i) => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if i < st.scanners.len() {
                        st.scanner_idx = i;
                    }
                }
            });
        }
        Hit::ScanAcquire => {
            let dev_id = STATE.with(|c| {
                c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).and_then(|s| s.scanners.get(s.scanner_idx).map(|d| d.device_id.clone()))
            });
            match scanner::scan_with_wia(h, dev_id.as_deref()) {
                Ok(new_pages) if !new_pages.is_empty() => {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.scan_pages.extend(new_pages.into_iter().map(Arc::new));
                            st.scan_idx = st.scan_pages.len().saturating_sub(1);
                            st.status = String::new();
                        }
                    });
                }
                Ok(_) => {}
                Err(e) => {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.status = e;
                        }
                    });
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
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.scan_idx > 0 {
                        st.scan_idx -= 1;
                    }
                }
            });
        }
        Hit::ScanNext => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.scan_idx + 1 < st.scan_pages.len() {
                        st.scan_idx += 1;
                    }
                }
            });
        }
        Hit::ScanDeletePage => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.scan_idx < st.scan_pages.len() {
                        st.scan_pages.remove(st.scan_idx);
                        if st.scan_idx >= st.scan_pages.len() && st.scan_idx > 0 {
                            st.scan_idx -= 1;
                        }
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
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(im) = st.scan_pages.get(st.scan_idx).cloned() {
                        st.scan_ocr_busy = true;
                        st.status = "Reading...".into();
                        st.spawn_job(move || Msg::OcrDone(im.full().and_then(|im| scanner::ocr_image(&im))));
                    }
                }
            });
        }
        Hit::ScanCopyOcr => {
            let txt = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.scan_ocr_text.clone()).unwrap_or_default());
            if !txt.is_empty() {
                aether_core::clipboard::set_text(h, &txt);
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.status = "Copied".into();
                    }
                });
            }
        }
        Hit::ScanSaveOcr => {
            let txt = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.scan_ocr_text.clone()).unwrap_or_default());
            if !txt.is_empty() {
                if let Some(out) = img::save_file_dialog(h, &format!("{}.txt", crate::lang::tr("Scan")), "Text (*.txt)", "*.txt") {
                    let ok = std::fs::write(&out, txt).is_ok();
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.status = if ok { "Saved".into() } else { "The file could not be saved there".into() };
                        }
                    });
                }
            }
        }
        Hit::BkRefresh => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.load_backup(true);
                }
            });
        }
        Hit::BkDrive(i) => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.bk_drive_idx = Some(i);
                    st.bk_custom_dest = None;
                }
            });
        }
        Hit::BkPickDest => {
            if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Choose backup destination"), "") {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.bk_custom_dest = Some(p.into());
                    }
                });
            }
        }
        Hit::BkFolderToggle(i) => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if let Some(f) = st.bk_folders.get_mut(i) {
                        f.checked = !f.checked;
                    }
                }
            });
        }
        Hit::BkAddFolder => {
            if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Add folder to back up"), "") {
                state(|st| st.spawn_job(move || Msg::FolderAdded(backup::BackupFolder::of(PathBuf::from(p), true))));
            }
        }
        Hit::BkStart => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let Some(dest) = st.active_backup_dest() else {
                        st.status = "Choose where the copies go first".into();
                        return;
                    };
                    if !st.bk_folders.iter().any(|f| f.checked) {
                        st.status = "Choose at least one folder".into();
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
                }
            });
        }
        Hit::BkCancel => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.bk_cancel.store(true, Ordering::Relaxed);
                    st.status = "Stopping...".into();
                }
            });
        }
        Hit::BkOpenDest => {
            let dest = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).and_then(|s| s.bk_progress.as_ref().map(|p| p.destination.clone())));
            if let Some(p) = dest {
                let _ = crate::file_ops::open_folder_window(&p);
            }
        }
        Hit::QrEditText => {
            let cur = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.qr_input.clone()).unwrap_or_default());
            if let Some(t) = prompt_text(h, &crate::lang::tr("Make a QR code"), &crate::lang::tr("Text or URL:"), &cur) {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.qr_input = t;
                        st.rebuild_qr();
                        st.status = "".into();
                    }
                });
            }
        }
        Hit::QrWifiPreset => {
            if let Some(ssid) = prompt_text(h, &crate::lang::tr("Wi-Fi QR"), &crate::lang::tr("Wi-Fi network name (SSID):"), "") {
                if !ssid.trim().is_empty() {
                    let pass = prompt_text(h, &crate::lang::tr("Wi-Fi QR"), &crate::lang::tr("Password (leave blank for open network):"), "").unwrap_or_default();
                    let payload = qr::wifi_payload(ssid.trim(), &pass, pass.is_empty());
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.qr_input = payload;
                            st.rebuild_qr();
                            st.status = "".into();
                        }
                    });
                }
            }
        }
        Hit::QrCopyImage => {
            let im = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).and_then(|s| s.qr_preview.clone()));
            if let Some(im) = im {
                let ok = img::copy_bgra_to_clipboard(h, &im);
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.status = if ok { "Copied".into() } else { "The picture could not be copied".into() };
                    }
                });
            }
        }
        Hit::QrSavePng => {
            let im = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).and_then(|s| s.qr_preview.clone()));
            if let Some(im) = im {
                if let Some(out) = img::save_file_dialog(h, "QR.png", "PNG picture (*.png)", "*.png") {
                    let r = img::encode_png_file(&out, &im);
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.status = r.map_or_else(|e| e, |()| "Saved".into());
                        }
                    });
                }
            }
        }
        Hit::QrScanFile => {
            if let Some(p) = img::open_file_dialog(h, "Pictures", "*.png;*.jpg;*.jpeg;*.bmp;*.webp") {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.qr_busy = true;
                        st.status = "Looking...".into();
                        st.spawn_job(move || {
                            Msg::QrDecoded(img::decode_file_bgra(&p).and_then(|im| qr::decode_qr(&im)))
                        });
                    }
                });
            }
        }
        Hit::QrScanClipboard => {
            match img::paste_bgra_from_clipboard(h) {
                Some(im) => {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.qr_busy = true;
                            st.status = "Looking...".into();
                            st.spawn_job(move || Msg::QrDecoded(qr::decode_qr(&im)));
                        }
                    });
                }
                None => {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.status = "There is no picture on the clipboard".into();
                        }
                    });
                }
            }
        }
        Hit::QrScanScreen => {
            // Briefly hide our own window so a QR code underneath can be scanned cleanly.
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
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.qr_busy = true;
                            st.status = "Looking...".into();
                            st.spawn_job(move || Msg::QrDecoded(qr::decode_qr(&im)));
                        }
                    });
                }
                None => {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.status = "The screen could not be read".into();
                        }
                    });
                }
            }
        }
        Hit::QrCopyDecoded => {
            let txt = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.qr_decoded.clone()).unwrap_or_default());
            if !txt.is_empty() {
                aether_core::clipboard::set_text(h, &txt);
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        st.status = "Copied".into();
                    }
                });
            }
        }
        Hit::QrOpenLink => {
            let url = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map(|s| s.qr_decoded.clone()).unwrap_or_default());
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
            (980.0 * scale).round() as i32,
            (660.0 * scale).round() as i32,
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
        focus: None,
        hover: Hit::None,
        cap_hot: None,
        hits: Vec::new(),
        tracking: false,
        msg_settings: settings_msg(),
        rx_list: Vec::new(),
        pdf_meta: None,
        pdf_page: 0,
        pdf_zoom: 1.0,
        pdf_img: None,
        pdf_busy: false,
        pdf_hits: Vec::new(),
        pdf_searching: false,
        pdf_stop: Arc::new(AtomicBool::new(false)),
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
        qr_input: String::new(),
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
        Tab::Qr | Tab::Pdf => {}
    }

    STATE.with(|c| *c.borrow_mut() = Some(st));
    crate::app_frame::follow_title(hwnd, "Daily Tools");
    crate::guide::on(hwnd, "tools");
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
