//! AetherRS Disk Cleanup & Storage (`aethercleanup.exe`).
//! Replaces Windows `cleanmgr.exe` and Storage usage with a Win11 Mica UI, live background scan,
//! mandatory confirmation modal before any deletion, and drive storage breakdown.

pub mod disk;
pub mod growth;
pub mod map;
pub mod scan;
pub mod twins;
mod walk;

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
use windows::Win32::UI::Shell::{ExtractIconExW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aether_settings::canvas::{Canvas, Color, Font, Rect};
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
    Storage,
    Map,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Drive(usize),
    Tab(Tab),
    Row(usize),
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
    /// The categories this window was opened with, when it goes on as administrator.
    select: Option<Vec<String>>,
    status: String,
    scroll: f32,
    hover: Hit,
    hits: Vec<(Rect, Hit)>,
    scan_gen: u64,
    dry_run: bool,
    sandbox: Option<PathBuf>,
    cats_out: Arc<Mutex<Option<CatsPayload>>>,
    storage_out: Arc<Mutex<Option<StoragePayload>>>,
    clean_out: Arc<Mutex<Option<CleanReport>>>,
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
                    let p = to_wide_z(&map::path(r, &self.map_way).to_string_lossy());
                    // SAFETY: the text lives for the call.
                    unsafe { ShellExecuteW(None, windows::core::w!("open"), pcw(&p), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                }
            }
            _ => {}
        }
        self.hover = Hit::None;
    }

    fn max_scroll(&self) -> f32 {
        let list_h = (self.h - 240.0).max(120.0);
        let content_h = match self.tab {
            Tab::Cleanup => self.cats.len() as f32 * 60.0 + 12.0,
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

        let f_h1 = Font::new("Segoe UI Variable Display", 20.0, 600, false, self.scale);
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
        c.text(title_str, &f_h1, Rect { left: pad, top: 14.0, right: self.w - 180.0, bottom: 44.0 }, text);

        // Drive selector pills on the top right.
        let mut dx = self.w - pad;
        for (i, d) in self.drives.iter().enumerate().rev() {
            let lbl = format!("{} {}", d.root.trim_end_matches('\\'), d.label);
            let tw = c.text_w(&lbl, &f_sub).min(120.0) + 22.0;
            let r = Rect { left: dx - tw, top: 16.0, right: dx, bottom: 42.0 };
            let active = i == self.drive_idx;
            let bg = if active {
                self.accent
            } else if self.hover == Hit::Drive(i) {
                btn_hov
            } else {
                btn_bg
            };
            c.fill(r, 6.0, bg);
            if !active {
                c.stroke(r, 6.0, border, 1.0);
            }
            c.text(&lbl, &f_btn, r, if active { rgba(255, 255, 255, 1.0) } else { text });
            self.hits.push((r, Hit::Drive(i)));
            dx -= tw + 8.0;
        }

        // Drive capacity summary card.
        let cap_r = Rect { left: pad, top: 52.0, right: self.w - pad, bottom: 112.0 };
        c.fill(cap_r, 8.0, card);
        c.stroke(cap_r, 8.0, border, 1.0);
        if let Some(d) = self.drives.get(self.drive_idx) {
            let head = format!("{} ({})", d.label, d.root.trim_end_matches('\\'));
            c.text(&head, &f_sec, Rect { left: cap_r.left + 14.0, top: cap_r.top + 10.0, right: cap_r.left + 320.0, bottom: cap_r.top + 30.0 }, text);
            let stats = format!(
                "{} used  /  {} free  of  {}",
                scan::fmt_bytes(d.used()),
                scan::fmt_bytes(d.free),
                scan::fmt_bytes(d.total)
            );
            let sw = c.text_w(&stats, &f_sub) + 8.0;
            c.text(&stats, &f_sub, Rect { left: cap_r.right - 14.0 - sw, top: cap_r.top + 12.0, right: cap_r.right - 14.0, bottom: cap_r.top + 30.0 }, sub);

            let bar_r = Rect { left: cap_r.left + 14.0, top: cap_r.top + 38.0, right: cap_r.right - 14.0, bottom: cap_r.top + 48.0 };
            c.fill(bar_r, 5.0, if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) });
            let frac = (d.used() as f64 / d.total.max(1) as f64).clamp(0.0, 1.0) as f32;
            let fill_w = (bar_r.right - bar_r.left) * frac;
            if fill_w > 2.0 {
                let bar_col = if frac > 0.90 { rgba(224, 78, 78, 1.0) } else { self.accent };
                c.fill(Rect { left: bar_r.left, top: bar_r.top, right: bar_r.left + fill_w, bottom: bar_r.bottom }, 5.0, bar_col);
            }
        }

        // Tabs: Disk Cleanup | Storage
        let tab_y = 122.0f32;
        // As wide as their words, which are longer in some languages.
        let wide = |s: &str, least: f32| (c.text_w(s, &f_btn) + 24.0).max(least);
        let mut left = pad;
        for (t, label) in [(Tab::Cleanup, "Disk Cleanup"), (Tab::Storage, "Storage Usage"), (Tab::Map, "Disk map")] {
            let r = Rect { left, top: tab_y, right: left + wide(label, 104.0), bottom: tab_y + 32.0 };
            left = r.right + 6.0;
            let active = self.tab == t;
            if active || self.hover == Hit::Tab(t) {
                c.fill(r, 6.0, if active { btn_hov } else { row_hov });
            }
            c.text(label, &f_btn, r, if active { text } else { sub });
            if active {
                c.fill(Rect { left: r.left + 20.0, top: r.bottom - 3.0, right: r.right - 20.0, bottom: r.bottom }, 1.5, self.accent);
            }
            self.hits.push((r, Hit::Tab(t)));
        }

        // Right-aligned toolbar actions on tab row.
        let rescan = if self.scanning { "Scanning..." } else { "Re-scan" };
        let rescan_r = Rect { left: self.w - pad - wide(rescan, 84.0), top: tab_y, right: self.w - pad, bottom: tab_y + 30.0 };
        c.fill(rescan_r, 6.0, if self.hover == Hit::Rescan { btn_hov } else { btn_bg });
        c.stroke(rescan_r, 6.0, border, 1.0);
        c.text(rescan, &f_btn, rescan_r, text);
        self.hits.push((rescan_r, Hit::Rescan));

        if self.tab == Tab::Cleanup {
            let none_r = Rect { left: rescan_r.left - 8.0 - wide("Select none", 70.0), top: tab_y, right: rescan_r.left - 8.0, bottom: tab_y + 30.0 };
            c.fill(none_r, 6.0, if self.hover == Hit::SelectNone { btn_hov } else { btn_bg });
            c.stroke(none_r, 6.0, border, 1.0);
            c.text("Select none", &f_btn, none_r, text);
            self.hits.push((none_r, Hit::SelectNone));

            let all_r = Rect { left: none_r.left - 8.0 - wide("Select all", 84.0), top: tab_y, right: none_r.left - 8.0, bottom: tab_y + 30.0 };
            c.fill(all_r, 6.0, if self.hover == Hit::SelectAll { btn_hov } else { btn_bg });
            c.stroke(all_r, 6.0, border, 1.0);
            c.text("Select all", &f_btn, all_r, text);
            self.hits.push((all_r, Hit::SelectAll));
        }

        // Main scrollable content card.
        let list_r = Rect { left: pad, top: 162.0, right: self.w - pad, bottom: self.h - 70.0 };
        c.fill(list_r, 8.0, card);
        c.stroke(list_r, 8.0, border, 1.0);
        c.set_clip(Some(list_r));

        match self.tab {
            Tab::Map => self.paint_disk(c, list_r, text, sub, (btn_bg, btn_hov)),
            Tab::Cleanup => {
                let mut y = list_r.top + 8.0 - c.glide(1, self.scroll);
                for (i, cat) in self.cats.iter().enumerate() {
                    let rr = Rect { left: list_r.left + 8.0, top: y, right: list_r.right - 14.0, bottom: y + 54.0 };
                    if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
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
        let (sel_bytes, sel_files, sel_count) = self.selected_totals();
        let footer_msg = if !self.status.is_empty() {
            self.status.clone()
        } else {
            format!("Selected: {} ({} items across {} categories)", scan::fmt_bytes(sel_bytes), sel_files, sel_count)
        };
        c.text(&footer_msg, &f_sub, Rect { left: pad, top: self.h - 48.0, right: self.w - 250.0, bottom: self.h - 20.0 }, sub);

        let can_clean = self.tab == Tab::Cleanup && !self.scanning && !self.cleaning && sel_count > 0;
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
        c.fill(clean_r, 6.0, clean_bg);
        c.text(&clean_lbl, &f_btn, clean_r, if can_clean { rgba(255, 255, 255, 1.0) } else { sub });
        if can_clean && !self.confirm_open {
            self.hits.push((clean_r, Hit::CleanBtn));
        }

        // Mandatory confirmation modal overlay before any file deletion!
        if self.confirm_open {
            self.hits.clear();
            c.fill(Rect { left: 0.0, top: 0.0, right: self.w, bottom: self.h }, 0.0, rgba(0, 0, 0, 0.56));
            let mw = 440.0f32.min(self.w - 40.0);
            let checked: Vec<&CleanCategory> = self.cats.iter().filter(|x| x.checked).collect();
            let mh = (186.0 + (checked.len().min(7) as f32 * 24.0)).min(self.h - 40.0);
            let mx = (self.w - mw) * 0.5;
            let my = (self.h - mh) * 0.5;
            let mr = Rect { left: mx, top: my, right: mx + mw, bottom: my + mh };
            c.fill(mr, 10.0, if dark { crate::aether_settings::canvas::tint(true, 0.09) } else { rgba(250, 250, 252, 0.98) });
            c.stroke(mr, 10.0, border, 1.2);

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

            let mut cy = my + 78.0;
            for cat in checked.iter().take(7) {
                c.text(cat.name, &f_body, Rect { left: mx + 24.0, top: cy, right: mx + mw - 120.0, bottom: cy + 20.0 }, text);
                let sz = scan::fmt_bytes(cat.bytes);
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
                if let Some(st) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    st.tracking = false;
                    if st.hover != Hit::None {
                        st.hover = Hit::None;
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
            let mut open_path: Option<PathBuf> = None;
            let mut reveal: Option<PathBuf> = None;
            let mut pick = false;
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
                            if t == Tab::Map {
                                st.start_map(false);
                            }
                        }
                        Hit::Row(i) => {
                            if let Some(cat) = st.cats.get_mut(i) {
                                cat.checked = !cat.checked;
                                st.status.clear();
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
                        h @ (Hit::MapBox(_) | Hit::MapUp | Hit::MapShow) => st.map_click(h),
                        Hit::DiskPick => pick = true,
                        Hit::DiskSave => save = st.disk_table(),
                        Hit::TwinsGo => ask = st.twins_question(),
                        h @ (Hit::DiskView(_) | Hit::DiskRow(_) | Hit::DiskClear | Hit::TwinMark(_) | Hit::TwinsExtra | Hit::TwinsNone) => reveal = st.disk_click(h),
                        Hit::Rescan => st.start_scan(),
                        // Some places belong to Windows: this window goes on as administrator.
                        Hit::CleanBtn if st.sandbox.is_none() && st.cats.iter().any(|c| c.checked && c.needs_admin && c.files > 0) && !crate::taskmgr::actions::is_admin() => {
                            let ids: Vec<&str> = st.cats.iter().filter(|c| c.checked).map(|c| c.id).collect();
                            let drive = st.drives.get(st.drive_idx).map_or("C", |d| &d.root[..1]);
                            rights = Some(format!("--drive={drive} --select={}", ids.join(",")));
                        }
                        Hit::CleanBtn => {
                            st.confirm_open = true;
                            st.hover = Hit::None;
                        }
                        Hit::ConfirmCancel => {
                            st.confirm_open = false;
                            st.hover = Hit::None;
                        }
                        Hit::ConfirmDelete => st.start_clean(),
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
                let _ = crate::agent::actions::reveal(&[p.to_string_lossy().into_owned()]);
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
                if let Some(p) = crate::admin::save_dialog(h, &name) {
                    if std::fs::write(&p, table).is_err() {
                        let (a, b) = (to_wide_z(&crate::lang::tr("The file could not be written")), to_wide_z(&crate::lang::tr("Disk Cleanup")));
                        let _ = crate::lang::MessageBoxW(Some(h), pcw(&a), pcw(&b), MB_OK);
                    }
                }
            }
            if pick {
                if let Some(p) = crate::aether_settings::model::proc_ctrl::pick_folder(&crate::lang::tr("Choose a folder"), "") {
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
                let files_exe = crate::aether_settings::model::install_dir().join("aetherfiles.exe");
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
                            st.start_scan();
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
        select,
        status: String::new(),
        scroll: 0.0,
        hover: Hit::None,
        hits: Vec::new(),
        scan_gen: 0,
        dry_run,
        sandbox,
        cats_out: Arc::new(Mutex::new(None)),
        storage_out: Arc::new(Mutex::new(None)),
        clean_out: Arc::new(Mutex::new(None)),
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
    STATE.with(|c| *c.borrow_mut() = Some(st));

    crate::app_frame::follow_title(hwnd, "Disk Cleanup");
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
