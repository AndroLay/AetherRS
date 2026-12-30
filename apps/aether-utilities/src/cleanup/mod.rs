//! AetherRS Disk Cleanup & Storage (`aethercleanup.exe`).
//! Replaces Windows `cleanmgr.exe` and Storage usage with a Win11 Mica UI, live background scan,
//! mandatory confirmation modal before any deletion, and drive storage breakdown.

pub mod apps_size;
pub mod devclean;
pub mod disk;
pub mod growth;
pub mod map;
pub use aether_shell_core::files::cleanup_scan as scan;
pub mod twins;
use aether_shell_core::files::cleanup_walk as walk;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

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
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_F5,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

use aether_ui::caption::CaptionButton;
use crate::canvas::{Canvas, Color, Font, Rect};
use crate::chrome;
use crate::app_frame::{apply_frame, restore_window, save_window, settings_msg, want_dark};
use crate::wide::{pcw, to_wide_z};
use scan::{CleanCategory, CleanReport, DriveInfo, StorageBucket};

/// A finished reading: its number, what was found, and what changed since the earlier one.
type MapRead = (u64, map::Found, (Option<u64>, Vec<growth::Change>));

const SCANNING: &str = "Scanning drive...";
const CLASS: &str = "AetherRSCleanup";
const WM_SCAN_CATS: u32 = WM_APP + 1;
const WM_SCAN_STORAGE: u32 = WM_APP + 2;
const WM_CLEAN_DONE: u32 = WM_APP + 3;
const WM_MAP: u32 = WM_APP + 4;
/// Equal files were found, or moved.
const WM_TWINS: u32 = WM_APP + 5;
const WM_SCAN_DEV: u32 = WM_APP + 6;
const WM_SCAN_APPS: u32 = WM_APP + 7;
const WM_CLEAN_DEV_DONE: u32 = WM_APP + 8;
/// While the disk is read, the number in the text goes on.
const T_MAP: usize = 7;
/// Reading of the map with this number may go on.
static MAP_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn accent_color() -> Color {
    let (r, g, b) = crate::app_frame::adaptive_accent(want_dark());
    rgba(r, g, b, 1.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Cleanup,
    Developer,
    Apps,
    Storage,
    Map,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Drive(usize),
    Tab(Tab),
    Row(usize),
    DevRow(usize),
    DevOpen(usize),
    DevPickRoot,
    DevSelectStale,
    DevSelectNone,
    AppOpen(usize),
    AppUninstall(usize),
    OpenBucket(usize),
    /// A box of the disk map; one folder up; show the folder in File Explorer.
    MapBox(usize),
    MapUp,
    MapShow,
    /// The other ways to look at the disk: which one, a row, forget the search, choose a folder.
    DiskView(disk::View),
    DiskRow(usize),
    DiskClear,
    DiskPick,
    DiskSave,
    /// Equal files: the tick of a row, choose all extra copies or none, move the chosen ones.
    TwinMark(usize),
    TwinsExtra,
    TwinsNone,
    TwinsGo,
    SelectAll,
    SelectNone,
    Rescan,
    CleanBtn,
    ConfirmCancel,
    ConfirmDelete,
}

struct CatsPayload {
    gen: u64,
    cats: Vec<CleanCategory>,
}

struct StoragePayload {
    gen: u64,
    buckets: Vec<StorageBucket>,
}

struct AppState {
    hwnd: HWND,
    dark: bool,
    accent: Color,
    scale: f32,
    w: f32,
    h: f32,
    tab: Tab,
    drives: Vec<DriveInfo>,
    drive_idx: usize,
    cats: Vec<CleanCategory>,
    buckets: Vec<StorageBucket>,
    scanning: bool,
    cleaning: bool,
    confirm_open: bool,
    confirm_dev: bool,
    /// The categories this window was opened with, when it goes on as administrator.
    select: Option<Vec<String>>,
    status: String,
    scroll: f32,
    hover: Hit,
    cap_hot: Option<CaptionButton>,
    hits: Vec<(Rect, Hit)>,
    scan_gen: u64,
    dry_run: bool,
    sandbox: Option<PathBuf>,
    cats_out: Arc<Mutex<Option<CatsPayload>>>,
    storage_out: Arc<Mutex<Option<StoragePayload>>>,
    clean_out: Arc<Mutex<Option<CleanReport>>>,
    dev_targets: Vec<devclean::DevTarget>,
    dev_root: Option<PathBuf>,
    dev_loaded: bool,
    dev_scanning: bool,
    dev_gen: u64,
    dev_out: Arc<Mutex<Option<(u64, Vec<devclean::DevTarget>)>>>,
    apps: Vec<apps_size::InstalledAppSize>,
    apps_loaded: bool,
    apps_scanning: bool,
    apps_gen: u64,
    apps_out: Arc<Mutex<Option<(u64, Vec<apps_size::InstalledAppSize>)>>>,
    /// The disk map: what was read, of which drive, and the folder shown.
    map: Option<map::Node>,
    map_drive: Option<usize>,
    map_way: Vec<usize>,
    big: Vec<(u64, String)>,
    kinds: Vec<map::Kind>,
    /// When the earlier reading was, and what changed since then.
    grown: (Option<u64>, Vec<growth::Change>),
    disk: disk::DiskView,
    /// Files of the same size, then the equal ones among them. None = not compared yet.
    same: Vec<(u64, Vec<String>)>,
    twins: Option<Vec<twins::Group>>,
    twins_busy: bool,
    recycling: bool,
    twins_out: Arc<Mutex<Option<(u64, Vec<twins::Group>)>>>,
    gone_out: Arc<Mutex<Option<(u64, u64)>>>,
    map_out: Arc<Mutex<Option<MapRead>>>,
    tracking: bool,
    msg_settings: u32,
}

thread_local! {
    static STATE: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

impl AppState {
    fn selected_totals(&self) -> (u64, u64, usize) {
        let mut bytes = 0u64;
        let mut files = 0u64;
        let mut count = 0usize;
        for c in &self.cats {
            if c.checked {
                bytes = bytes.saturating_add(c.bytes);
                files = files.saturating_add(c.files);
                count += 1;
            }
        }
        (bytes, files, count)
    }

    fn selected_dev_totals(&self) -> (u64, u64, usize) {
        let mut bytes = 0u64;
        let mut files = 0u64;
        let mut count = 0usize;
        for t in &self.dev_targets {
            if t.checked {
                bytes = bytes.saturating_add(t.bytes);
                files = files.saturating_add(t.files);
                count += 1;
            }
        }
        (bytes, files, count)
    }

    fn start_dev_scan(&mut self, force: bool) {
        if self.dev_loaded && !force {
            return;
        }
        self.dev_loaded = true;
        self.dev_scanning = true;
        self.dev_gen += 1;
        let gen = self.dev_gen;
        let root = self.dev_root.clone();
        let out = Arc::clone(&self.dev_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let items = devclean::scan_dev_targets(root.as_deref());
            if let Ok(mut g) = out.lock() {
                *g = Some((gen, items));
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_DEV, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn start_dev_clean(&mut self) {
        if self.cleaning || self.dev_scanning {
            return;
        }
        self.confirm_open = false;
        self.confirm_dev = false;
        self.cleaning = true;
        self.status = if self.dry_run {
            "Simulating cleanup (dry run)...".into()
        } else {
            "Cleaning developer build folders...".into()
        };
        let targets = self.dev_targets.clone();
        let dry = self.dry_run;
        let out = Arc::clone(&self.clean_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let rep = devclean::clean_dev_targets(&targets, dry);
            if let Ok(mut g) = out.lock() {
                *g = Some(rep);
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_CLEAN_DEV_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn start_apps_scan(&mut self, force: bool) {
        if self.apps_loaded && !force {
            return;
        }
        self.apps_loaded = true;
        self.apps_scanning = true;
        self.apps_gen += 1;
        let gen = self.apps_gen;
        let out = Arc::clone(&self.apps_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let items = apps_size::scan_installed_apps();
            if let Ok(mut g) = out.lock() {
                *g = Some((gen, items));
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_APPS, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn start_scan(&mut self) {
        if self.drives.is_empty() {
            return;
        }
        self.scan_gen += 1;
        let gen = self.scan_gen;
        self.scanning = true;
        self.status = SCANNING.into();
        let drive = self.drives[self.drive_idx].clone();
        let sandbox = self.sandbox.clone();
        let cats_out = Arc::clone(&self.cats_out);
        let storage_out = Arc::clone(&self.storage_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let cats = scan::scan_categories(&drive.root, sandbox.as_deref());
            let temp_bytes: u64 = cats.iter().map(|c| c.bytes).sum();
            if let Ok(mut g) = cats_out.lock() {
                *g = Some(CatsPayload { gen, cats });
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_CATS, WPARAM(0), LPARAM(0));
            }
            let buckets = if sandbox.is_some() {
                vec![StorageBucket {
                    name: "Sandbox Temporary & Cache".into(),
                    path: sandbox.clone(),
                    bytes: temp_bytes,
                    rgb: (56, 152, 236),
                }]
            } else {
                scan::scan_storage(&drive, temp_bytes)
            };
            if let Ok(mut g) = storage_out.lock() {
                *g = Some(StoragePayload { gen, buckets });
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_SCAN_STORAGE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn start_clean(&mut self) {
        if self.cleaning || self.scanning {
            return;
        }
        self.confirm_open = false;
        self.cleaning = true;
        self.status = if self.dry_run { "Simulating cleanup (dry run)...".into() } else { "Cleaning selected files...".into() };
        let cats = self.cats.clone();
        let dry = self.dry_run;
        let out = Arc::clone(&self.clean_out);
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            let rep = scan::clean_selected(&cats, dry);
            if let Ok(mut g) = out.lock() {
                *g = Some(rep);
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_CLEAN_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    /// Read the chosen drive for the map, unless that has been done. Only when the tab is opened: it takes a while.
    fn start_map(&mut self, again: bool) {
        use std::sync::atomic::Ordering::SeqCst;
        let Some(d) = self.drives.get(self.drive_idx) else { return };
        if self.map_drive == Some(self.drive_idx) && !again {
            return;
        }
        self.map_drive = Some(self.drive_idx);
        self.map = None;
        self.map_way.clear();
        (self.big, self.kinds, self.grown) = Default::default();
        (self.same, self.twins, self.twins_busy) = Default::default();
        self.disk.said.clear();
        self.disk.open.clear();
        self.disk.rows = None;
        self.disk.top = 0.0;
        let gen = MAP_GEN.fetch_add(1, SeqCst) + 1;
        let root = self.sandbox.clone().or_else(|| self.disk.folder.clone()).unwrap_or_else(|| PathBuf::from(&d.root));
        let (out, raw) = (Arc::clone(&self.map_out), self.hwnd.0 as usize);
        std::thread::spawn(move || {
            let n = map::read_all(&root, &|| MAP_GEN.load(SeqCst) == gen);
            if MAP_GEN.load(SeqCst) == gen {
                let grown = growth::follow(&root, &n.root);
                if let Ok(mut g) = out.lock() {
                    *g = Some((gen, n, grown));
                }
                // SAFETY: a window that is gone makes the call fail.
                let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), WM_MAP, WPARAM(0), LPARAM(0)) };
            }
        });
        // SAFETY: timer of our own window.
        unsafe { SetTimer(Some(self.hwnd), T_MAP, 400, None) };
    }

    fn paint_map(&mut self, c: &Canvas, r: Rect, text: Color, sub: Color, btn: (Color, Color)) {
        let f_body = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
        let f_small = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale);
        let Some(root) = &self.map else {
            let got = scan::fmt_bytes(map::BYTES.load(std::sync::atomic::Ordering::Relaxed));
            let line = Rect { left: r.left + 16.0, top: r.top + 14.0, right: r.right - 16.0, bottom: r.top + 40.0 };
            return c.text(&format!("Reading the disk: {got} so far"), &f_body, line, sub);
        };
        let Some(n) = map::at(root, &self.map_way) else { return };
        // Where we are, and the ways out.
        let row = Rect { left: r.left + 12.0, top: r.top + 10.0, right: r.right - 12.0, bottom: r.top + 38.0 };
        let mut x = row.left;
        if !self.map_way.is_empty() {
            let b = Rect { left: x, top: row.top, right: x + 64.0, bottom: row.bottom };
            c.fill(b, 6.0, if self.hover == Hit::MapUp { btn.1 } else { btn.0 });
            c.text("Back", &f_btn, b, text);
            self.hits.push((b, Hit::MapUp));
            x = b.right + 12.0;
        }
        let show = Rect { left: row.right - 132.0, top: row.top, right: row.right, bottom: row.bottom };
        c.fill(show, 6.0, if self.hover == Hit::MapShow { btn.1 } else { btn.0 });
        c.text("Open folder", &f_btn, show, text);
        self.hits.push((show, Hit::MapShow));
        let place = map::path(root, &self.map_way).to_string_lossy().into_owned();
        let size = scan::fmt_bytes(n.bytes);
        let sw = c.text_w(&size, &f_body) + 6.0;
        c.text(&size, &f_body, Rect { left: show.left - 14.0 - sw, top: row.top + 4.0, right: show.left - 10.0, bottom: row.bottom }, text);
        c.text(crate::lang::keep(&place), &f_body, Rect { left: x, top: row.top + 4.0, right: show.left - 24.0 - sw, bottom: row.bottom }, text);
        // The box under the mouse is named below the map: small boxes have no room for a name.
        let foot = Rect { left: row.left, top: r.bottom - 26.0, right: row.right, bottom: r.bottom - 6.0 };
        let hint = match self.hover {
            Hit::MapBox(i) if n.kids.get(i).is_some() => {
                let k = &n.kids[i];
                let part = k.bytes as f64 * 100.0 / n.bytes.max(1) as f64;
                format!("{}: {} ({part:.0}%)", k.name, scan::fmt_bytes(k.bytes))
            }
            _ => "Click a folder to look inside. Nothing can be deleted here.".into(),
        };
        c.text(&hint, &f_small, foot, sub);
        let m = [row.left, row.bottom + 10.0, row.right, foot.top - 6.0];
        let sizes: Vec<u64> = n.kids.iter().map(|k| k.bytes).collect();
        for (i, (k, b)) in n.kids.iter().zip(map::boxes(&sizes, m)).enumerate() {
            let q = Rect { left: b[0] + 1.0, top: b[1] + 1.0, right: b[2] - 1.0, bottom: b[3] - 1.0 };
            let (w, h) = (q.right - q.left, q.bottom - q.top);
            if w < 2.0 || h < 2.0 {
                continue;
            }
            let (cr, cg, cb) = map::tone(k);
            c.fill(q, 5.0_f32.min(w * 0.25).min(h * 0.25), rgba(cr, cg, cb, if self.hover == Hit::MapBox(i) { 1.0 } else { 0.82 }));
            let white = rgba(255, 255, 255, 1.0);
            if w > 62.0 && h > 24.0 {
                c.text(crate::lang::keep(&k.name), &f_body, Rect { left: q.left + 8.0, top: q.top + 5.0, right: q.right - 6.0, bottom: q.top + 24.0 }, white);
            }
            if w > 62.0 && h > 44.0 {
                c.text(&scan::fmt_bytes(k.bytes), &f_small, Rect { left: q.left + 8.0, top: q.top + 23.0, right: q.right - 6.0, bottom: q.top + 40.0 }, rgba(255, 255, 255, 0.86));
            }
            self.hits.push((q, Hit::MapBox(i)));
        }
    }

    fn map_click(&mut self, h: Hit) {
        match h {
            Hit::MapUp => {
                self.map_way.pop();
            }
            Hit::MapBox(i) => {
                let inside = self.map.as_ref().and_then(|r| map::at(r, &self.map_way)).and_then(|n| n.kids.get(i)).is_some_and(|k| k.folder && !k.kids.is_empty());
                if inside {
                    self.map_way.push(i);
                }
            }
            Hit::MapShow => {
                if let Some(r) = &self.map {
                    let target = map::path(r, &self.map_way);
                    if target.is_file() && aether_shell_core::files::file_ops::activate_file_smart(HWND::default(), &target) {
                        // Opened via universal activator.
                    } else {
                        let p = to_wide_z(&target.to_string_lossy());
                        // SAFETY: the text lives for the call.
                        unsafe { ShellExecuteW(None, windows::core::w!("open"), pcw(&p), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                    }
                }
            }
            _ => {}
        }
        self.hover = Hit::None;
    }

    fn max_scroll(&self) -> f32 {
        let list_h = (self.h - 280.0).max(120.0);
        let content_h = match self.tab {
            Tab::Cleanup => self.cats.len() as f32 * 60.0 + 48.0,
            Tab::Developer => self.dev_targets.len() as f32 * 62.0 + 54.0,
            Tab::Apps => self.apps.len() as f32 * 58.0 + 50.0,
            Tab::Storage => self.buckets.len() as f32 * 56.0 + 80.0,
            Tab::Map => 0.0,
        };
        (content_h - list_h).max(0.0)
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
        let card = if dark { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.82) };
        let row_hov = if dark { rgba(255, 255, 255, 0.06) } else { rgba(0, 0, 0, 0.04) };
        let border = if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) };
        let btn_bg = if dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.90) };
        let btn_hov = if dark { rgba(255, 255, 255, 0.14) } else { rgba(242, 242, 246, 0.98) };

        let f_h1 = Font::new("Segoe UI Variable Display", 17.5, 600, false, self.scale);
        let f_sec = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
        let f_body = Font::new("Segoe UI Variable Text", 13.0, 500, false, self.scale);
        let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale);
        let f_ico = Font::new("Segoe Fluent Icons", 13.0, 400, true, self.scale);

        let pad = 20.0f32;
        let title_str = if self.sandbox.is_some() {
            "Disk Cleanup & Storage (Sandbox)"
        } else if self.dry_run {
            "Disk Cleanup & Storage (Dry Run)"
        } else {
            "Disk Cleanup & Storage"
        };
        chrome::draw_titlebar(
            c,
            self.hwnd,
            self.w,
            self.scale,
            dark,
            self.accent,
            Some("\u{E74D}"),
            title_str,
            self.cap_hot,
        );

        // Subheader row + Drive selector pills cleanly below the borderless Mica title strip.
        let hdr_y = 44.0f32;
        c.text("Drives & Storage", &f_h1, Rect { left: pad, top: hdr_y, right: 240.0, bottom: hdr_y + 28.0 }, text);
        let mut dx = self.w - pad;
        for (i, d) in self.drives.iter().enumerate().rev() {
            let lbl = format!("{} {}", d.root.trim_end_matches('\\'), d.label);
            let tw = c.text_w(&lbl, &f_sub).min(130.0) + 26.0;
            let r = Rect { left: dx - tw, top: hdr_y + 1.0, right: dx, bottom: hdr_y + 28.0 };
            let active = i == self.drive_idx;
            let bg = if active {
                self.accent
            } else if self.hover == Hit::Drive(i) {
                btn_hov
            } else {
                btn_bg
            };
            c.fill(r, 13.5, bg);
            if !active {
                c.stroke(r, 13.5, border, 1.0);
            }
            c.text(&lbl, &f_btn, r, if active { rgba(255, 255, 255, 1.0) } else { text });
            self.hits.push((r, Hit::Drive(i)));
            dx -= tw + 8.0;
        }

        // Drive capacity summary card (modern rounded glass card with specular rim & percentage pill).
        let cap_r = Rect { left: pad, top: 82.0, right: self.w - pad, bottom: 148.0 };
        chrome::draw_card(c, cap_r, 12.0, dark, card, border);
        if let Some(d) = self.drives.get(self.drive_idx) {
            let frac = (d.used() as f64 / d.total.max(1) as f64).clamp(0.0, 1.0) as f32;
            let bar_col = if frac > 0.90 {
                rgba(224, 78, 78, 1.0)
            } else if frac > 0.78 {
                rgba(235, 168, 52, 1.0)
            } else {
                self.accent
            };
            let ico_r = Rect { left: cap_r.left + 14.0, top: cap_r.top + 11.0, right: cap_r.left + 34.0, bottom: cap_r.top + 31.0 };
            c.fill(ico_r, 6.0, Color { a: if dark { 0.18 } else { 0.13 }, ..bar_col });
            c.text("\u{EDA2}", &f_ico, ico_r, bar_col);

            let head = format!("{} ({})", d.label, d.root.trim_end_matches('\\'));
            let hw = c.text_w(&head, &f_sec).min(240.0) + 4.0;
            c.text(&head, &f_sec, Rect { left: ico_r.right + 10.0, top: cap_r.top + 11.0, right: ico_r.right + 10.0 + hw, bottom: cap_r.top + 31.0 }, text);

            let pct_s = format!("{}% used", (frac * 100.0).round() as u32);
            let pw = c.text_w(&pct_s, &f_sub) + 14.0;
            let pr = Rect { left: ico_r.right + 18.0 + hw, top: cap_r.top + 12.0, right: ico_r.right + 18.0 + hw + pw, bottom: cap_r.top + 30.0 };
            c.fill(pr, 9.0, Color { a: if dark { 0.22 } else { 0.14 }, ..bar_col });
            c.text(&pct_s, &f_sub, Rect { left: pr.left + 7.0, top: pr.top + 1.0, right: pr.right - 4.0, bottom: pr.bottom }, bar_col);

            let stats = format!(
                "{} used  \u{b7}  {} free  of  {}",
                scan::fmt_bytes(d.used()),
                scan::fmt_bytes(d.free),
                scan::fmt_bytes(d.total)
            );
            let sw = c.text_w(&stats, &f_sub) + 8.0;
            c.text(&stats, &f_sub, Rect { left: cap_r.right - 14.0 - sw, top: cap_r.top + 13.0, right: cap_r.right - 14.0, bottom: cap_r.top + 31.0 }, sub);

            let bar_r = Rect { left: cap_r.left + 14.0, top: cap_r.top + 43.0, right: cap_r.right - 14.0, bottom: cap_r.top + 54.0 };
            c.fill(bar_r, 5.5, if dark { rgba(255, 255, 255, 0.085) } else { rgba(0, 0, 0, 0.075) });
            let fill_w = (bar_r.right - bar_r.left) * frac;
            if fill_w > 2.0 {
                c.fill(Rect { left: bar_r.left, top: bar_r.top, right: bar_r.left + fill_w, bottom: bar_r.bottom }, 5.5, bar_col);
            }
        }

        // Tabs: Disk Cleanup | Developer | Applications | Storage Usage | Disk map inside a subtle pill strip.
        let tab_y = 158.0f32;
        let wide = |s: &str, least: f32| (c.text_w(s, &f_btn) + 22.0).max(least);
        let tabs = [
            (Tab::Cleanup, "Disk Cleanup"),
            (Tab::Developer, "Developer"),
            (Tab::Apps, "Applications"),
            (Tab::Storage, "Storage Usage"),
            (Tab::Map, "Disk map"),
        ];
        let tabs_total_w: f32 = tabs.iter().map(|(_, l)| wide(l, 78.0) + 4.0).sum::<f32>() + 4.0;
        let strip_r = Rect { left: pad, top: tab_y - 2.0, right: (pad + tabs_total_w).min(self.w - pad - 108.0), bottom: tab_y + 34.0 };
        c.fill(strip_r, 10.0, if dark { rgba(255, 255, 255, 0.04) } else { rgba(0, 0, 0, 0.04) });
        c.stroke(strip_r, 10.0, border, 1.0);
        let mut left = pad + 4.0;
        for (t, label) in tabs {
            let r = Rect { left, top: tab_y + 1.0, right: left + wide(label, 78.0), bottom: tab_y + 31.0 };
            left = r.right + 4.0;
            let active = self.tab == t;
            if active || self.hover == Hit::Tab(t) {
                c.fill(r, 7.5, if active { btn_hov } else { row_hov });
            }
            c.text(label, &f_btn, r, if active { text } else { sub });
            if active {
                c.fill(Rect { left: r.left + 16.0, top: r.bottom - 2.5, right: r.right - 16.0, bottom: r.bottom }, 1.25, self.accent);
            }
            self.hits.push((r, Hit::Tab(t)));
        }

        // Right-aligned toolbar action on tab row.
        let tab_busy = match self.tab {
            Tab::Developer => self.dev_scanning,
            Tab::Apps => self.apps_scanning,
            _ => self.scanning,
        };
        let rescan = if tab_busy { "Scanning..." } else { "Re-scan" };
        let rescan_r = Rect { left: self.w - pad - wide(rescan, 86.0), top: tab_y, right: self.w - pad, bottom: tab_y + 32.0 };
        c.fill(rescan_r, 8.0, if self.hover == Hit::Rescan { btn_hov } else { btn_bg });
        c.stroke(rescan_r, 8.0, border, 1.0);
        c.text(rescan, &f_btn, rescan_r, text);
        self.hits.push((rescan_r, Hit::Rescan));

        // Main scrollable content card.
        let list_r = Rect { left: pad, top: 202.0, right: self.w - pad, bottom: self.h - 70.0 };
        chrome::draw_card(c, list_r, 12.0, dark, card, border);
        c.set_clip(Some(list_r));

        match self.tab {
            Tab::Map => self.paint_disk(c, list_r, text, sub, (btn_bg, btn_hov)),
            Tab::Cleanup => {
                // Compact top selection bar inside the card so all 5 tabs have clean room above.
                let bar_h = 38.0;
                let bar_b = list_r.top + bar_h;
                c.fill(Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b }, 0.0, if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) });
                let none_r = Rect { left: list_r.right - 12.0 - wide("Select none", 78.0), top: list_r.top + 5.0, right: list_r.right - 12.0, bottom: bar_b - 5.0 };
                c.fill(none_r, 5.0, if self.hover == Hit::SelectNone { btn_hov } else { btn_bg });
                c.stroke(none_r, 5.0, border, 1.0);
                c.text("Select none", &f_btn, none_r, text);
                if !self.confirm_open {
                    self.hits.push((none_r, Hit::SelectNone));
                }
                let all_r = Rect { left: none_r.left - 8.0 - wide("Select all", 76.0), top: list_r.top + 5.0, right: none_r.left - 8.0, bottom: bar_b - 5.0 };
                c.fill(all_r, 5.0, if self.hover == Hit::SelectAll { btn_hov } else { btn_bg });
                c.stroke(all_r, 5.0, border, 1.0);
                c.text("Select all", &f_btn, all_r, text);
                if !self.confirm_open {
                    self.hits.push((all_r, Hit::SelectAll));
                }
                c.text("Review items carefully before deleting.", &f_sub, Rect { left: list_r.left + 14.0, top: list_r.top + 10.0, right: all_r.left - 12.0, bottom: bar_b - 6.0 }, sub);
                c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

                let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
                c.set_clip(Some(rows_r));
                let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
                for (i, cat) in self.cats.iter().enumerate() {
                    let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 54.0 };
                    if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                        if self.hover == Hit::Row(i) {
                            c.fill(rr, 6.0, row_hov);
                        }
                        // Checkbox
                        let cb = Rect { left: rr.left + 10.0, top: rr.top + 17.0, right: rr.left + 30.0, bottom: rr.top + 37.0 };
                        if cat.checked {
                            c.fill(cb, 4.0, self.accent);
                            c.text("\u{E73E}", &f_ico, cb, rgba(255, 255, 255, 1.0));
                        } else {
                            c.stroke(cb, 4.0, sub, 1.3);
                        }
                        // Name + admin badge + description
                        let title = if cat.needs_admin { format!("{} (Admin)", cat.name) } else { cat.name.to_string() };
                        c.text(&title, &f_body, Rect { left: rr.left + 42.0, top: rr.top + 7.0, right: rr.right - 130.0, bottom: rr.top + 27.0 }, text);
                        c.text(cat.desc, &f_sub, Rect { left: rr.left + 42.0, top: rr.top + 28.0, right: rr.right - 130.0, bottom: rr.top + 48.0 }, sub);
                        // Right-aligned size & file count
                        let sz_s = if self.scanning { "...".into() } else { scan::fmt_bytes(cat.bytes) };
                        let sz_w = c.text_w(&sz_s, &f_sec) + 4.0;
                        c.text(&sz_s, &f_sec, Rect { left: rr.right - 12.0 - sz_w, top: rr.top + 8.0, right: rr.right - 12.0, bottom: rr.top + 28.0 }, text);
                        let fc_s = format!("{} items", cat.files);
                        let fc_w = c.text_w(&fc_s, &f_sub) + 4.0;
                        c.text(&fc_s, &f_sub, Rect { left: rr.right - 12.0 - fc_w, top: rr.top + 29.0, right: rr.right - 12.0, bottom: rr.top + 47.0 }, sub);

                        if !self.confirm_open {
                            self.hits.push((rr, Hit::Row(i)));
                        }
                    }
                    y += 60.0;
                }
            }
            Tab::Developer => {
                let bar_h = 40.0;
                let bar_b = list_r.top + bar_h;
                c.fill(Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b }, 0.0, if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) });
                let none_r = Rect { left: list_r.right - 12.0 - wide("Select none", 76.0), top: list_r.top + 6.0, right: list_r.right - 12.0, bottom: bar_b - 6.0 };
                c.fill(none_r, 5.0, if self.hover == Hit::DevSelectNone { btn_hov } else { btn_bg });
                c.stroke(none_r, 5.0, border, 1.0);
                c.text("Select none", &f_btn, none_r, text);
                if !self.confirm_open {
                    self.hits.push((none_r, Hit::DevSelectNone));
                }
                let stale_r = Rect { left: none_r.left - 8.0 - wide("Select stale (>14d)", 120.0), top: list_r.top + 6.0, right: none_r.left - 8.0, bottom: bar_b - 6.0 };
                c.fill(stale_r, 5.0, if self.hover == Hit::DevSelectStale { btn_hov } else { btn_bg });
                c.stroke(stale_r, 5.0, border, 1.0);
                c.text("Select stale (>14d)", &f_btn, stale_r, text);
                if !self.confirm_open {
                    self.hits.push((stale_r, Hit::DevSelectStale));
                }
                let pick_r = Rect { left: stale_r.left - 8.0 - wide("Pick folder...", 92.0), top: list_r.top + 6.0, right: stale_r.left - 8.0, bottom: bar_b - 6.0 };
                c.fill(pick_r, 5.0, if self.hover == Hit::DevPickRoot { btn_hov } else { btn_bg });
                c.stroke(pick_r, 5.0, border, 1.0);
                c.text("Pick folder...", &f_btn, pick_r, text);
                if !self.confirm_open {
                    self.hits.push((pick_r, Hit::DevPickRoot));
                }
                let scope_lbl = match &self.dev_root {
                    Some(p) => format!("Folder: {}", p.to_string_lossy()),
                    None => "Default developer folders (validated per project)".into(),
                };
                c.text(&scope_lbl, &f_sub, Rect { left: list_r.left + 14.0, top: list_r.top + 11.0, right: pick_r.left - 12.0, bottom: bar_b - 6.0 }, sub);
                c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

                let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
                c.set_clip(Some(rows_r));
                if self.dev_scanning {
                    c.text("Scanning developer build folders...", &f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
                } else if self.dev_targets.is_empty() {
                    c.text("No rebuildable developer build folders found. Click Pick folder... to scan another directory.", &f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
                } else {
                    let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
                    let amber_bg = if dark { rgba(245, 166, 35, 0.22) } else { rgba(217, 119, 6, 0.16) };
                    let amber_fg = if dark { rgba(255, 200, 90, 1.0) } else { rgba(161, 82, 0, 1.0) };
                    let pill_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
                    for (i, t) in self.dev_targets.iter().enumerate() {
                        let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 56.0 };
                        if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                            if self.hover == Hit::DevRow(i) {
                                c.fill(rr, 6.0, row_hov);
                            }
                            let cb = Rect { left: rr.left + 10.0, top: rr.top + 18.0, right: rr.left + 30.0, bottom: rr.top + 38.0 };
                            if t.checked {
                                c.fill(cb, 4.0, self.accent);
                                c.text("\u{E73E}", &f_ico, cb, rgba(255, 255, 255, 1.0));
                            } else {
                                c.stroke(cb, 4.0, sub, 1.3);
                            }
                            let folder_name = t.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            let title = format!("{} / {}", t.project, folder_name);
                            let tw = c.text_w(&title, &f_body).min((rr.right - rr.left - 340.0).max(120.0));
                            c.text(crate::lang::keep(&title), &f_body, Rect { left: rr.left + 42.0, top: rr.top + 7.0, right: rr.left + 44.0 + tw, bottom: rr.top + 27.0 }, text);

                            let mut px = rr.left + 52.0 + tw;
                            let eco_w = c.text_w(t.ecosystem, &f_sub) + 14.0;
                            let eco_r = Rect { left: px, top: rr.top + 8.0, right: (px + eco_w).min(rr.right - 220.0), bottom: rr.top + 26.0 };
                            if eco_r.right > eco_r.left + 20.0 {
                                c.fill(eco_r, 4.0, pill_bg);
                                c.text(crate::lang::keep(t.ecosystem), &f_sub, Rect { left: eco_r.left + 7.0, top: eco_r.top + 1.0, right: eco_r.right - 4.0, bottom: eco_r.bottom }, sub);
                                px = eco_r.right + 6.0;
                            }
                            if t.active_project {
                                let aw = c.text_w("Active", &f_sub) + 14.0;
                                let ar = Rect { left: px, top: rr.top + 8.0, right: (px + aw).min(rr.right - 165.0), bottom: rr.top + 26.0 };
                                if ar.right > ar.left + 24.0 {
                                    c.fill(ar, 4.0, amber_bg);
                                    c.text("Active", &f_sub, Rect { left: ar.left + 7.0, top: ar.top + 1.0, right: ar.right - 4.0, bottom: ar.bottom }, amber_fg);
                                }
                            }

                            let age_s = if t.age_days == 0 {
                                "Modified today".into()
                            } else {
                                format!("Modified {}d ago", t.age_days)
                            };
                            let detail = format!("{} \u{b7} {} \u{b7} {}", t.kind_label, age_s, t.path.to_string_lossy());
                            c.text(crate::lang::keep(&detail), &f_sub, Rect { left: rr.left + 42.0, top: rr.top + 30.0, right: rr.right - 190.0, bottom: rr.top + 49.0 }, sub);

                            let ob = Rect { left: rr.right - 66.0, top: rr.top + 14.0, right: rr.right - 10.0, bottom: rr.top + 42.0 };
                            c.fill(ob, 5.0, if self.hover == Hit::DevOpen(i) { btn_hov } else { btn_bg });
                            c.stroke(ob, 5.0, border, 1.0);
                            c.text("Open", &f_btn, ob, text);

                            let sz_s = scan::fmt_bytes(t.bytes);
                            let sz_w = c.text_w(&sz_s, &f_sec) + 4.0;
                            c.text(&sz_s, &f_sec, Rect { left: ob.left - 12.0 - sz_w, top: rr.top + 9.0, right: ob.left - 12.0, bottom: rr.top + 28.0 }, text);
                            let fc_s = format!("{} items", t.files);
                            let fc_w = c.text_w(&fc_s, &f_sub) + 4.0;
                            c.text(&fc_s, &f_sub, Rect { left: ob.left - 12.0 - fc_w, top: rr.top + 30.0, right: ob.left - 12.0, bottom: rr.top + 48.0 }, sub);

                            if !self.confirm_open {
                                self.hits.push((rr, Hit::DevRow(i)));
                                self.hits.push((ob, Hit::DevOpen(i)));
                            }
                        }
                        y += 62.0;
                    }
                }
            }
            Tab::Apps => {
                let bar_h = 36.0;
                let bar_b = list_r.top + bar_h;
                c.fill(Rect { left: list_r.left, top: list_r.top, right: list_r.right, bottom: bar_b }, 0.0, if dark { rgba(255, 255, 255, 0.025) } else { rgba(0, 0, 0, 0.02) });
                let head_lbl = if self.apps_scanning {
                    "Scanning installed applications and measuring disk usage...".into()
                } else {
                    format!("{} installed apps \u{b7} Actual disk usage vs Windows Installer reported size", self.apps.len())
                };
                c.text(&head_lbl, &f_sub, Rect { left: list_r.left + 14.0, top: list_r.top + 9.0, right: list_r.right - 14.0, bottom: bar_b - 6.0 }, sub);
                c.line(list_r.left, bar_b, list_r.right, bar_b, border, 1.0);

                let rows_r = Rect { left: list_r.left, top: bar_b + 1.0, right: list_r.right, bottom: list_r.bottom };
                c.set_clip(Some(rows_r));
                if self.apps_scanning {
                    c.text("Measuring installed applications...", &f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
                } else if self.apps.is_empty() {
                    c.text("No installed applications detected.", &f_body, Rect { left: rows_r.left + 18.0, top: rows_r.top + 18.0, right: rows_r.right - 18.0, bottom: rows_r.top + 44.0 }, sub);
                } else {
                    let mut y = rows_r.top + 6.0 - c.glide(1, self.scroll);
                    let pill_bg = if dark { rgba(255, 255, 255, 0.09) } else { rgba(0, 0, 0, 0.06) };
                    for (i, app) in self.apps.iter().enumerate() {
                        let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 52.0 };
                        if rr.bottom >= rows_r.top && rr.top <= rows_r.bottom {
                            if self.hover == Hit::AppOpen(i) || self.hover == Hit::AppUninstall(i) {
                                c.fill(rr, 6.0, row_hov);
                            }
                            let un_w = wide("Uninstall", 78.0);
                            let un_r = Rect { left: rr.right - 10.0 - un_w, top: rr.top + 12.0, right: rr.right - 10.0, bottom: rr.top + 40.0 };
                            c.fill(un_r, 5.0, if self.hover == Hit::AppUninstall(i) { btn_hov } else { btn_bg });
                            c.stroke(un_r, 5.0, border, 1.0);
                            c.text("Uninstall", &f_btn, un_r, text);
                            self.hits.push((un_r, Hit::AppUninstall(i)));

                            let mut right_edge = un_r.left - 8.0;
                            if app.location.is_some() {
                                let ob_w = wide("Open", 58.0);
                                let ob = Rect { left: right_edge - ob_w, top: rr.top + 12.0, right: right_edge, bottom: rr.top + 40.0 };
                                c.fill(ob, 5.0, if self.hover == Hit::AppOpen(i) { btn_hov } else { btn_bg });
                                c.stroke(ob, 5.0, border, 1.0);
                                c.text("Open", &f_btn, ob, text);
                                self.hits.push((ob, Hit::AppOpen(i)));
                                right_edge = ob.left - 12.0;
                            }

                            // Size column clearly distinguishing Actual vs Reported
                            let (top_sz, bot_sz) = match (app.actual_bytes, app.reported_bytes) {
                                (Some(a), Some(r)) => (format!("Actual: {}", scan::fmt_bytes(a)), format!("Reported: {}", scan::fmt_bytes(r))),
                                (Some(a), None) => (format!("Actual: {}", scan::fmt_bytes(a)), "Measured on disk".into()),
                                (None, Some(r)) => (format!("Reported: {}", scan::fmt_bytes(r)), "Installer estimate".into()),
                                (None, None) => ("Size unavailable".into(), String::new()),
                            };
                            let sz_w = c.text_w(&top_sz, &f_sec).max(c.text_w(&bot_sz, &f_sub)) + 8.0;
                            let sz_left = (right_edge - sz_w).max(rr.left + 220.0);
                            c.text(&top_sz, &f_sec, Rect { left: sz_left, top: rr.top + 8.0, right: right_edge, bottom: rr.top + 27.0 }, text);
                            if !bot_sz.is_empty() {
                                c.text(&bot_sz, &f_sub, Rect { left: sz_left, top: rr.top + 28.0, right: right_edge, bottom: rr.top + 46.0 }, sub);
                            }

                            let name_max = (sz_left - rr.left - 76.0).max(110.0);
                            let nw = c.text_w(&app.name, &f_body).min(name_max);
                            c.text(crate::lang::keep(&app.name), &f_body, Rect { left: rr.left + 12.0, top: rr.top + 7.0, right: rr.left + 14.0 + nw, bottom: rr.top + 26.0 }, text);

                            let tw = c.text_w(app.install_type, &f_sub) + 12.0;
                            let tr = Rect { left: rr.left + 22.0 + nw, top: rr.top + 7.0, right: (rr.left + 22.0 + nw + tw).min(sz_left - 8.0), bottom: rr.top + 25.0 };
                            if tr.right > tr.left + 20.0 {
                                c.fill(tr, 4.0, pill_bg);
                                c.text(crate::lang::keep(app.install_type), &f_sub, Rect { left: tr.left + 6.0, top: tr.top + 1.0, right: tr.right - 4.0, bottom: tr.bottom }, sub);
                            }

                            let mut meta = Vec::new();
                            if !app.publisher.is_empty() {
                                meta.push(app.publisher.as_str());
                            }
                            if !app.version.is_empty() {
                                meta.push(app.version.as_str());
                            }
                            let loc_s = app.location.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                            let sub_line = if !loc_s.is_empty() {
                                if meta.is_empty() { loc_s } else { format!("{} \u{b7} {}", meta.join(" \u{b7} "), loc_s) }
                            } else if meta.is_empty() {
                                "Install folder not reported".into()
                            } else {
                                meta.join(" \u{b7} ")
                            };
                            c.text(crate::lang::keep(&sub_line), &f_sub, Rect { left: rr.left + 12.0, top: rr.top + 28.0, right: sz_left - 10.0, bottom: rr.top + 46.0 }, sub);
                        }
                        y += 58.0;
                    }
                }
            }
            Tab::Storage => {
                let mut y = list_r.top + 14.0 - c.glide(1, self.scroll);
                // Segmented color bar for storage categories
                let seg_r = Rect { left: list_r.left + 16.0, top: y, right: list_r.right - 16.0, bottom: y + 18.0 };
                c.fill(seg_r, 6.0, if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) });
                let total_used: u64 = self.buckets.iter().map(|b| b.bytes).sum::<u64>().max(1);
                let mut sx = seg_r.left;
                let seg_w = seg_r.right - seg_r.left;
                for b in &self.buckets {
                    let w = seg_w * (b.bytes as f64 / total_used as f64) as f32;
                    if w >= 2.0 {
                        c.fill(Rect { left: sx, top: seg_r.top, right: (sx + w - 1.0).min(seg_r.right), bottom: seg_r.bottom }, 3.0, rgba(b.rgb.0, b.rgb.1, b.rgb.2, 1.0));
                        sx += w;
                    }
                }
                y += 34.0;

                for (i, b) in self.buckets.iter().enumerate() {
                    let rr = Rect { left: list_r.left + 10.0, top: y, right: list_r.right - 14.0, bottom: y + 50.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                        if self.hover == Hit::OpenBucket(i) {
                            c.fill(rr, 6.0, row_hov);
                        }
                        c.circle(rr.left + 16.0, rr.top + 25.0, 6.0, rgba(b.rgb.0, b.rgb.1, b.rgb.2, 1.0));
                        c.text(crate::lang::keep(&b.name), &f_body, Rect { left: rr.left + 32.0, top: rr.top + 7.0, right: rr.right - 180.0, bottom: rr.top + 27.0 }, text);
                        let sub_s = b.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "Operating system, installed apps, and uncategorized files".into());
                        c.text(&sub_s, &f_sub, Rect { left: rr.left + 32.0, top: rr.top + 27.0, right: rr.right - 180.0, bottom: rr.top + 45.0 }, sub);
                        let sz = scan::fmt_bytes(b.bytes);
                        let sw = c.text_w(&sz, &f_sec) + 4.0;
                        let right_edge = if b.path.is_some() { rr.right - 78.0 } else { rr.right - 12.0 };
                        c.text(&sz, &f_sec, Rect { left: right_edge - sw, top: rr.top + 14.0, right: right_edge, bottom: rr.top + 36.0 }, text);
                        if b.path.is_some() {
                            let ob = Rect { left: rr.right - 68.0, top: rr.top + 11.0, right: rr.right - 10.0, bottom: rr.top + 39.0 };
                            c.fill(ob, 5.0, if self.hover == Hit::OpenBucket(i) { btn_hov } else { btn_bg });
                            c.stroke(ob, 5.0, border, 1.0);
                            c.text("Open", &f_btn, ob, text);
                            if !self.confirm_open {
                                self.hits.push((ob, Hit::OpenBucket(i)));
                            }
                        }
                    }
                    y += 56.0;
                }
            }
        }
        c.set_clip(None);

        if self.tab == Tab::Map {
            return; // nothing can be deleted there
        }
        // Footer bar: status + Clean up selected button
        let (sel_bytes, sel_files, sel_count) = if self.tab == Tab::Developer {
            self.selected_dev_totals()
        } else {
            self.selected_totals()
        };
        let footer_msg = if !self.status.is_empty() {
            self.status.clone()
        } else if self.tab == Tab::Developer {
            format!("Selected: {} ({} items across {} build folders)", scan::fmt_bytes(sel_bytes), sel_files, sel_count)
        } else if self.tab == Tab::Apps {
            let total_actual: u64 = self.apps.iter().filter_map(|a| a.actual_bytes).sum();
            format!("{} apps detected \u{b7} Measured folder total: {}", self.apps.len(), scan::fmt_bytes(total_actual))
        } else {
            format!("Selected: {} ({} items across {} categories)", scan::fmt_bytes(sel_bytes), sel_files, sel_count)
        };
        c.text(&footer_msg, &f_sub, Rect { left: pad, top: self.h - 48.0, right: self.w - 250.0, bottom: self.h - 20.0 }, sub);

        let can_clean = match self.tab {
            Tab::Cleanup => !self.scanning && !self.cleaning && sel_count > 0,
            Tab::Developer => !self.dev_scanning && !self.cleaning && sel_count > 0,
            _ => false,
        };
        let clean_lbl = if self.cleaning {
            "Cleaning...".into()
        } else {
            format!("Clean up ({})", scan::fmt_bytes(sel_bytes))
        };
        let clean_r = Rect { left: self.w - pad - 210.0, top: self.h - 54.0, right: self.w - pad, bottom: self.h - 16.0 };
        let clean_bg = if can_clean {
            self.accent
        } else if dark {
            rgba(255, 255, 255, 0.08)
        } else {
            rgba(0, 0, 0, 0.08)
        };
        c.fill(clean_r, 8.0, clean_bg);
        if !can_clean {
            c.stroke(clean_r, 8.0, border, 1.0);
        }
        c.text(&clean_lbl, &f_btn, clean_r, if can_clean { rgba(255, 255, 255, 1.0) } else { sub });
        if can_clean && !self.confirm_open {
            self.hits.push((clean_r, Hit::CleanBtn));
        }

        // Mandatory confirmation modal overlay before any file deletion!
        if self.confirm_open {
            self.hits.clear();
            c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: self.h }, 0.0, rgba(0, 0, 0, 0.56));
            let mw = 460.0f32.min(self.w - 40.0);
            let rows_preview: Vec<(String, u64)> = if self.confirm_dev {
                self.dev_targets
                    .iter()
                    .filter(|x| x.checked)
                    .map(|t| {
                        let leaf = t.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        (format!("{} / {}", t.project, leaf), t.bytes)
                    })
                    .collect()
            } else {
                self.cats.iter().filter(|x| x.checked).map(|x| (x.name.to_string(), x.bytes)).collect()
            };
            let has_active_dev = self.confirm_dev && self.dev_targets.iter().any(|x| x.checked && x.active_project);
            let extra_h = if has_active_dev { 26.0 } else { 0.0 };
            let mh = (186.0 + extra_h + (rows_preview.len().min(7) as f32 * 24.0)).min(self.h - 40.0);
            let mx = (self.w - mw) * 0.5;
            let my = (self.h - mh) * 0.5;
            let mr = Rect { left: mx, top: my, right: mx + mw, bottom: my + mh };
            chrome::draw_card(
                c,
                mr,
                14.0,
                dark,
                if dark { crate::canvas::tint(true, 0.09) } else { rgba(250, 250, 252, 0.98) },
                border,
            );

            c.text(
                if self.dry_run { "Confirm Dry-Run Cleanup" } else { "Permanently delete these files?" },
                &f_h1,
                Rect { left: mx + 20.0, top: my + 16.0, right: mx + mw - 20.0, bottom: my + 44.0 },
                text,
            );
            c.text(
                &format!("Total to free: {} ({} items). This cannot be undone.", scan::fmt_bytes(sel_bytes), sel_files),
                &f_sub,
                Rect { left: mx + 20.0, top: my + 48.0, right: mx + mw - 20.0, bottom: my + 68.0 },
                sub,
            );

            let mut cy = my + 74.0;
            if has_active_dev {
                let warn_col = if dark { rgba(255, 200, 90, 1.0) } else { rgba(161, 82, 0, 1.0) };
                c.text(
                    "Warning: includes active project folders modified recently.",
                    &f_sub,
                    Rect { left: mx + 20.0, top: cy, right: mx + mw - 20.0, bottom: cy + 20.0 },
                    warn_col,
                );
                cy += 24.0;
            }
            for (name, bytes) in rows_preview.iter().take(7) {
                c.text(crate::lang::keep(name), &f_body, Rect { left: mx + 24.0, top: cy, right: mx + mw - 120.0, bottom: cy + 20.0 }, text);
                let sz = scan::fmt_bytes(*bytes);
                let sw = c.text_w(&sz, &f_sub) + 4.0;
                c.text(&sz, &f_sub, Rect { left: mx + mw - 24.0 - sw, top: cy + 1.0, right: mx + mw - 24.0, bottom: cy + 20.0 }, sub);
                cy += 24.0;
            }

            let cancel_r = Rect { left: mx + 20.0, top: my + mh - 52.0, right: mx + mw * 0.5 - 6.0, bottom: my + mh - 16.0 };
            let del_r = Rect { left: mx + mw * 0.5 + 6.0, top: my + mh - 52.0, right: mx + mw - 20.0, bottom: my + mh - 16.0 };
            c.fill(cancel_r, 6.0, if self.hover == Hit::ConfirmCancel { btn_hov } else { btn_bg });
            c.stroke(cancel_r, 6.0, border, 1.0);
            c.text("Cancel", &f_btn, cancel_r, text);
            self.hits.push((cancel_r, Hit::ConfirmCancel));

            let del_bg = if self.dry_run { self.accent } else { rgba(196, 43, 28, 1.0) };
            c.fill(del_r, 6.0, del_bg);
            c.text(if self.dry_run { "Run dry-run" } else { "Delete files" }, &f_btn, del_r, rgba(255, 255, 255, 1.0));
            self.hits.push((del_r, Hit::ConfirmDelete));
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

fn launch_uninstall(hwnd: HWND, cmd: &str) {
    let (exe, args) = aether_core::proc::split_command(cmd);
    if exe.is_empty() {
        return;
    }
    let Err(code) = aether_core::proc::open(hwnd, &exe, &args, "") else { return };
    if code == aether_core::proc::CANCELLED {
        return;
    }
    crate::log::log(&format!("cleanup: the uninstaller did not start, error {code}"));
    let text = match code {
        2 | 3 => crate::lang::tr("The uninstaller of this app is missing. Remove the app in Windows Settings, under Installed apps.").into_owned(),
        _ => crate::lang::tr("The uninstaller could not be started (error {})").replace("{}", &code.to_string()),
    };
    let (a, b) = (to_wide_z(&text), to_wide_z(&crate::lang::tr("Applications")));
    // SAFETY: both texts end with a zero and live until the message is closed.
    unsafe { crate::lang::MessageBoxW(Some(hwnd), pcw(&a), pcw(&b), MB_OK | MB_ICONWARNING) };
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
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
                    st.scroll = st.scroll.clamp(0.0, st.max_scroll());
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
            crate::app_frame::keep_min_size(h, lp, 780.0, 480.0);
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
        WM_SCAN_CATS => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let payload = st.cats_out.lock().ok().and_then(|mut g| g.take());
                    if let Some(p) = payload {
                        if p.gen == st.scan_gen {
                            // What was chosen stays chosen; at first it is what the window was opened with.
                            let before = std::mem::replace(&mut st.cats, p.cats);
                            for c in &mut st.cats {
                                if let Some(b) = before.iter().find(|b| b.id == c.id) {
                                    c.checked = b.checked;
                                } else if let Some(all) = &st.select {
                                    c.checked = all.iter().any(|s| s == c.id);
                                }
                            }
                            st.scanning = false;
                            if st.status == SCANNING {
                                st.status.clear();
                            }
                            st.scroll = 0.0;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_SCAN_STORAGE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let payload = st.storage_out.lock().ok().and_then(|mut g| g.take());
                    if let Some(p) = payload {
                        if p.gen == st.scan_gen {
                            st.buckets = p.buckets;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MAP => {
            let _ = KillTimer(Some(h), T_MAP);
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let got = st.map_out.lock().ok().and_then(|mut g| g.take());
                    if let Some((_, n, grown)) = got.filter(|g| g.0 == MAP_GEN.load(std::sync::atomic::Ordering::SeqCst)) {
                        (st.map, st.big, st.kinds, st.grown, st.same) = (Some(n.root), n.big, n.kinds, grown, n.same);
                        st.start_twins();
                    }
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_TWINS => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.twins_news();
                    if !st.twins_busy && st.map.is_some() {
                        let _ = KillTimer(Some(h), T_MAP);
                    }
                }
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_MAP => {
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_SCAN_DEV => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let payload = st.dev_out.lock().ok().and_then(|mut g| g.take());
                    if let Some((gen, items)) = payload {
                        if gen == st.dev_gen {
                            st.dev_targets = items;
                            st.dev_scanning = false;
                            st.scroll = 0.0;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_SCAN_APPS => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    let payload = st.apps_out.lock().ok().and_then(|mut g| g.take());
                    if let Some((gen, items)) = payload {
                        if gen == st.apps_gen {
                            st.apps = items;
                            st.apps_scanning = false;
                            st.scroll = 0.0;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLEAN_DEV_DONE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.cleaning = false;
                    let rep = st.clean_out.lock().ok().and_then(|mut g| g.take());
                    if let Some(r) = rep {
                        let prefix = if r.dry_run { "Dry run complete: would free" } else { "Freed" };
                        let skip = if r.skipped_files > 0 { format!(" ({} in-use skipped)", r.skipped_files) } else { String::new() };
                        st.status = format!("{prefix} {} ({} items){skip}", scan::fmt_bytes(r.freed_bytes), r.deleted_files);
                    }
                    st.drives = scan::list_drives();
                    if st.drive_idx >= st.drives.len() {
                        st.drive_idx = 0;
                    }
                    if !st.dry_run {
                        let said = std::mem::take(&mut st.status);
                        st.start_dev_scan(true);
                        st.status = said;
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_CLEAN_DONE => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.cleaning = false;
                    let rep = st.clean_out.lock().ok().and_then(|mut g| g.take());
                    if let Some(r) = rep {
                        let prefix = if r.dry_run { "Dry run complete: would free" } else { "Freed" };
                        let skip = if r.skipped_files > 0 { format!(" ({} in-use skipped)", r.skipped_files) } else { String::new() };
                        st.status = format!("{prefix} {} ({} items){skip}", scan::fmt_bytes(r.freed_bytes), r.deleted_files);
                        if let Some((_, now)) = r.free {
                            st.status += &format!(" \u{b7} {} free now", scan::fmt_bytes(now));
                        }
                    }
                    st.drives = scan::list_drives();
                    if st.drive_idx >= st.drives.len() {
                        st.drive_idx = 0;
                    }
                    if !st.dry_run {
                        // The report stays while the list is measured again.
                        let said = std::mem::take(&mut st.status);
                        st.start_scan();
                        st.status = said;
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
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
                    if st.hover != Hit::None || st.cap_hot.is_some() {
                        st.hover = Hit::None;
                        st.cap_hot = None;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if st.tab == Tab::Map {
                        st.disk.top = (st.disk.top - delta * 68.0).max(0.0); // the end is known when drawing
                        let _ = InvalidateRect(Some(h), None, false);
                    } else if !st.confirm_open {
                        st.scroll = (st.scroll - delta * 48.0).clamp(0.0, st.max_scroll());
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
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
            let mut open_path: Option<PathBuf> = None;
            let mut reveal: Option<PathBuf> = None;
            let mut pick = false;
            let mut pick_dev = false;
            let mut uninstall_req: Option<(String, String)> = None;
            let mut save = None;
            let mut rights: Option<String> = None;
            let mut ask = None;
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    match st.hit_at(px / st.scale, py / st.scale) {
                        Hit::Drive(i) => {
                            if (i != st.drive_idx || st.disk.folder.is_some()) && i < st.drives.len() {
                                st.drive_idx = i;
                                st.disk.folder = None;
                                st.start_scan();
                                if st.tab == Tab::Map {
                                    st.start_map(true);
                                }
                            }
                        }
                        Hit::Tab(t) => {
                            st.tab = t;
                            st.scroll = 0.0;
                            st.status.clear();
                            match t {
                                Tab::Map => st.start_map(false),
                                Tab::Developer => st.start_dev_scan(false),
                                Tab::Apps => st.start_apps_scan(false),
                                _ => {}
                            }
                        }
                        Hit::Row(i) => {
                            if let Some(cat) = st.cats.get_mut(i) {
                                cat.checked = !cat.checked;
                                st.status.clear();
                            }
                        }
                        Hit::DevRow(i) => {
                            if let Some(t) = st.dev_targets.get_mut(i) {
                                t.checked = !t.checked;
                                st.status.clear();
                            }
                        }
                        Hit::DevOpen(i) => {
                            open_path = st.dev_targets.get(i).map(|t| t.path.clone());
                        }
                        Hit::DevPickRoot => pick_dev = true,
                        Hit::DevSelectStale => {
                            for t in &mut st.dev_targets {
                                t.checked = !t.active_project && t.age_days >= 14;
                            }
                            st.status.clear();
                        }
                        Hit::DevSelectNone => {
                            for t in &mut st.dev_targets {
                                t.checked = false;
                            }
                            st.status.clear();
                        }
                        Hit::AppOpen(i) => {
                            open_path = st.apps.get(i).and_then(|a| a.location.clone());
                        }
                        Hit::AppUninstall(i) => {
                            if let Some(app) = st.apps.get(i) {
                                uninstall_req = Some((app.name.clone(), app.uninstall_cmd.clone()));
                            }
                        }
                        Hit::OpenBucket(i) => {
                            open_path = st.buckets.get(i).and_then(|b| b.path.clone());
                        }
                        Hit::SelectAll => {
                            for cat in &mut st.cats {
                                cat.checked = true;
                            }
                            st.status.clear();
                        }
                        Hit::SelectNone => {
                            for cat in &mut st.cats {
                                cat.checked = false;
                            }
                            st.status.clear();
                        }
                        Hit::Rescan if st.tab == Tab::Map => st.start_map(true),
                        Hit::Rescan if st.tab == Tab::Developer => st.start_dev_scan(true),
                        Hit::Rescan if st.tab == Tab::Apps => st.start_apps_scan(true),
                        h @ (Hit::MapBox(_) | Hit::MapUp | Hit::MapShow) => st.map_click(h),
                        Hit::DiskPick => pick = true,
                        Hit::DiskSave => save = st.disk_table(),
                        Hit::TwinsGo => ask = st.twins_question(),
                        h @ (Hit::DiskView(_) | Hit::DiskRow(_) | Hit::DiskClear | Hit::TwinMark(_) | Hit::TwinsExtra | Hit::TwinsNone) => reveal = st.disk_click(h),
                        Hit::Rescan => st.start_scan(),
                        // Some places belong to Windows: this window goes on as administrator.
                        Hit::CleanBtn if st.tab == Tab::Cleanup && st.sandbox.is_none() && st.cats.iter().any(|c| c.checked && c.needs_admin && c.files > 0) && !crate::taskmgr::actions::is_admin() => {
                            let ids: Vec<&str> = st.cats.iter().filter(|c| c.checked).map(|c| c.id).collect();
                            let drive = st.drives.get(st.drive_idx).map_or("C", |d| &d.root[..1]);
                            rights = Some(format!("--drive={drive} --select={}", ids.join(",")));
                        }
                        Hit::CleanBtn => {
                            st.confirm_dev = st.tab == Tab::Developer;
                            st.confirm_open = true;
                            st.hover = Hit::None;
                        }
                        Hit::ConfirmCancel => {
                            st.confirm_open = false;
                            st.confirm_dev = false;
                            st.hover = Hit::None;
                        }
                        Hit::ConfirmDelete => {
                            if st.confirm_dev {
                                st.start_dev_clean();
                            } else {
                                st.start_clean();
                            }
                        }
                        Hit::None => {}
                    }
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            if let (Some(args), Ok(exe)) = (rights, std::env::current_exe()) {
                let (f, a) = (to_wide_z(&exe.to_string_lossy()), to_wide_z(&args));
                // Windows asks for permission itself. The new window takes the place of this one.
                if ShellExecuteW(Some(h), windows::core::w!("runas"), pcw(&f), pcw(&a), PCWSTR::null(), SW_SHOWNORMAL).0 as usize > 32 {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                } else {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.cats.iter_mut().filter(|c| c.needs_admin).for_each(|c| c.checked = false);
                            st.status = "Permission was not given. What needs it is left out now.".into();
                        }
                    });
                    let _ = InvalidateRect(Some(h), None, false);
                }
            }
            if let Some(p) = reveal {
                let _ = aether_shell_core::files::file_ops::reveal_path(&p);
            }
            if let Some(q) = ask {
                let (a, b) = (to_wide_z(&crate::lang::tr(&q)), to_wide_z(&crate::lang::tr("Disk Cleanup")));
                if crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.recycle_twins();
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
            }
            if let Some((name, table)) = save {
                if let Some(p) = crate::dialogs::save_file_dialog(h, &name) {
                    if std::fs::write(&p, table).is_err() {
                        let (a, b) = (to_wide_z(&crate::lang::tr("The file could not be written")), to_wide_z(&crate::lang::tr("Disk Cleanup")));
                        let _ = crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OK);
                    }
                }
            }
            if pick_dev {
                if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Choose a developer folder"), "") {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.dev_root = Some(p.into());
                            st.start_dev_scan(true);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
            }
            if let Some((app_name, cmd)) = uninstall_req {
                let q = crate::lang::tr("Run the uninstaller for {}?").replace("{}", &app_name);
                let (a, b) = (to_wide_z(&q), to_wide_z(&crate::lang::tr("Applications")));
                if crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                    launch_uninstall(h, &cmd);
                }
            }
            if pick {
                if let Some(p) = crate::dialogs::pick_folder(&crate::lang::tr("Choose a folder"), "") {
                    STATE.with(|c| {
                        if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                            st.disk.folder = Some(p.into());
                            st.start_map(true);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
            }
            if let Some(p) = open_path {
                let files_exe = aether_core::ini::install_dir().join("aetherfiles.exe");
                if files_exe.is_file() {
                    let _ = std::process::Command::new(files_exe).arg(&p).spawn();
                } else {
                    let pw = to_wide_z(&p.to_string_lossy());
                    let _ = ShellExecuteW(None, PCWSTR::null(), pcw(&pw), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            STATE.with(|c| {
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if char::from_u32(wp.0 as u32).is_some_and(|k| st.disk_type(k)) {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if st.confirm_open {
                            st.confirm_open = false;
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            } else if vk == VK_F5.0 {
                STATE.with(|c| {
                    if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                        if !st.confirm_open {
                            match st.tab {
                                Tab::Developer => st.start_dev_scan(true),
                                Tab::Apps => st.start_apps_scan(true),
                                Tab::Map => st.start_map(true),
                                _ => st.start_scan(),
                            }
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    }
                });
                return LRESULT(0);
            }
        }
        WM_CLOSE => {
            save_window(h, "CleanupWindow", None);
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

    let mut start_tab = Tab::Cleanup;
    let mut want_drive: Option<String> = None;
    let mut dry_run = false;
    let mut sandbox: Option<PathBuf> = None;
    let mut select: Option<Vec<String>> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ai = 0;
    while ai < args.len() {
        let a = &args[ai];
        if a.eq_ignore_ascii_case("--tab=storage") {
            start_tab = Tab::Storage;
        } else if a.eq_ignore_ascii_case("--tab=developer") {
            start_tab = Tab::Developer;
        } else if a.eq_ignore_ascii_case("--tab=apps") {
            start_tab = Tab::Apps;
        } else if a.eq_ignore_ascii_case("--dry-run") {
            dry_run = true;
        } else if let Some(sb) = a.strip_prefix("--sandbox=") {
            sandbox = Some(PathBuf::from(sb));
        } else if let Some(s) = a.strip_prefix("--select=") {
            select = Some(s.split(',').map(str::to_string).collect());
        } else if let Some(dr) = a.strip_prefix("--drive=") {
            want_drive = Some(dr.to_ascii_uppercase());
        } else if (a.eq_ignore_ascii_case("/d") || a.eq_ignore_ascii_case("-d")) && ai + 1 < args.len() {
            want_drive = Some(args[ai + 1].to_ascii_uppercase());
            ai += 1;
        }
        ai += 1;
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(CLASS);

    // Single instance (skip when --sandbox is passed for isolated tests).
    if sandbox.is_none() && select.is_none() {
        if let Ok(prev) = unsafe { FindWindowW(pcw(&cls_w), PCWSTR::null()) } {
            if !prev.0.is_null() {
                unsafe {
                    if IsIconic(prev).as_bool() {
                        let _ = ShowWindow(prev, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(prev);
                }
                return 0;
            }
        }
    }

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
    let title_w = to_wide_z(&crate::lang::tr("Disk Cleanup"));
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            pcw(&title_w),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (860.0 * scale).round() as i32,
            (620.0 * scale).round() as i32,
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

    let drives = scan::list_drives();
    let drive_idx = want_drive
        .as_deref()
        .and_then(|wd| drives.iter().position(|d| d.root.to_ascii_uppercase().starts_with(wd)))
        .unwrap_or(0);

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
        drives,
        drive_idx,
        cats: Vec::new(),
        buckets: Vec::new(),
        scanning: false,
        cleaning: false,
        confirm_open: false,
        confirm_dev: false,
        select,
        status: String::new(),
        scroll: 0.0,
        hover: Hit::None,
        cap_hot: None,
        hits: Vec::new(),
        scan_gen: 0,
        dry_run,
        sandbox,
        cats_out: Arc::new(Mutex::new(None)),
        storage_out: Arc::new(Mutex::new(None)),
        clean_out: Arc::new(Mutex::new(None)),
        dev_targets: Vec::new(),
        dev_root: None,
        dev_loaded: false,
        dev_scanning: false,
        dev_gen: 0,
        dev_out: Arc::new(Mutex::new(None)),
        apps: Vec::new(),
        apps_loaded: false,
        apps_scanning: false,
        apps_gen: 0,
        apps_out: Arc::new(Mutex::new(None)),
        map: None,
        map_drive: None,
        map_way: Vec::new(),
        big: Vec::new(),
        kinds: Vec::new(),
        grown: Default::default(),
        disk: disk::DiskView::default(),
        same: Vec::new(),
        twins: None,
        twins_busy: false,
        recycling: false,
        twins_out: Arc::new(Mutex::new(None)),
        gone_out: Arc::new(Mutex::new(None)),
        map_out: Arc::new(Mutex::new(None)),
        tracking: false,
        msg_settings: settings_msg(),
    });
    st.start_scan();
    if start_tab == Tab::Developer {
        st.start_dev_scan(false);
    } else if start_tab == Tab::Apps {
        st.start_apps_scan(false);
    }
    STATE.with(|c| *c.borrow_mut() = Some(st));

    crate::app_frame::follow_title(hwnd, "Disk Cleanup");
    aether_shell_core::guide::on(hwnd, "cleanup");
    if !restore_window(hwnd, "CleanupWindow") {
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
