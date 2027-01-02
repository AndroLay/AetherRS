//! AetherRS Disk Cleanup & Storage (`aethercleanup.exe`).
//! Replaces Windows `cleanmgr.exe` and Storage usage with a Win11 Mica UI, live background scan,
//! mandatory confirmation modal before any deletion, and drive storage breakdown.

mod act;
pub mod apps_size;
pub mod devclean;
pub mod disk;
pub mod growth;
pub mod map;
pub use aether_shell_core::files::cleanup_scan as scan;
pub mod twins;
mod view;
mod work;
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
enum AppSort {
    ActualDesc,
    NameAsc,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    None,
    Drive(usize),
    DriveAll,
    Tab(Tab),
    Row(usize),
    DevRow(usize),
    DevOpen(usize),
    DevPickRoot,
    DevSelectStale,
    DevSelectNone,
    AppOpen(usize),
    AppUninstall(usize),
    AppSortToggle,
    AppFilterClear,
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
    /// True = show developer projects across all drives; false = filter to active drive.
    dev_all_drives: bool,
    dev_loaded: bool,
    dev_scanning: bool,
    dev_gen: u64,
    dev_out: Arc<Mutex<Option<(u64, Vec<devclean::DevTarget>)>>>,
    apps: Vec<apps_size::InstalledAppSize>,
    app_filter: String,
    app_sort: AppSort,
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

    fn dev_visible_indices(&self) -> Vec<usize> {
        if self.dev_all_drives || self.dev_root.is_some() {
            return (0..self.dev_targets.len()).collect();
        }
        let Some(dr) = self.drives.get(self.drive_idx) else {
            return (0..self.dev_targets.len()).collect();
        };
        let pfx = dr.root.to_ascii_lowercase();
        self.dev_targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.path.to_string_lossy().to_ascii_lowercase().starts_with(&pfx))
            .map(|(i, _)| i)
            .collect()
    }

    fn apps_visible_indices(&self) -> Vec<usize> {
        let q = self.app_filter.trim().to_ascii_lowercase();
        let mut out: Vec<usize> = self
            .apps
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                q.is_empty()
                    || a.name.to_ascii_lowercase().contains(&q)
                    || a.publisher.to_ascii_lowercase().contains(&q)
                    || a.install_type.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        match self.app_sort {
            AppSort::ActualDesc => out.sort_by(|&a, &b| {
                let ka = self.apps[a].actual_bytes.or(self.apps[a].reported_bytes).unwrap_or(0);
                let kb = self.apps[b].actual_bytes.or(self.apps[b].reported_bytes).unwrap_or(0);
                kb.cmp(&ka).then_with(|| self.apps[a].name.to_ascii_lowercase().cmp(&self.apps[b].name.to_ascii_lowercase()))
            }),
            AppSort::NameAsc => out.sort_by(|&a, &b| {
                self.apps[a].name.to_ascii_lowercase().cmp(&self.apps[b].name.to_ascii_lowercase())
            }),
        }
        out
    }

    fn selected_dev_totals(&self) -> (u64, u64, usize) {
        let mut bytes = 0u64;
        let mut files = 0u64;
        let mut count = 0usize;
        for i in self.dev_visible_indices() {
            let t = &self.dev_targets[i];
            if t.checked {
                bytes = bytes.saturating_add(t.bytes);
                files = files.saturating_add(t.files);
                count += 1;
            }
        }
        (bytes, files, count)
    }

    fn max_scroll(&self) -> f32 {
        let list_h = (self.h - 280.0).max(120.0);
        let content_h = match self.tab {
            Tab::Cleanup => self.cats.len() as f32 * 60.0 + 48.0,
            Tab::Developer => self.dev_visible_indices().len() as f32 * 62.0 + 54.0,
            Tab::Apps => self.apps_visible_indices().len() as f32 * 58.0 + 54.0,
            Tab::Storage => self.buckets.len() as f32 * 56.0 + 64.0,
            Tab::Map => 0.0,
        };
        (content_h - list_h).max(0.0)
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

/// The window's state, unless a message came in while it is in use: then nothing is done.
fn with<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(|st| f(st))))
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows can send a message while an earlier one is still using the state (a resize that repaints a
    // child, for example). It gets the default handling instead of ending the app.
    if STATE.with(|c| c.try_borrow().is_err()) {
        return crate::app_frame::busy_message(h, msg, wp, lp);
    }
    let settings_m = STATE.with(|c| c.try_borrow().ok().as_ref().and_then(|g| g.as_ref()).map_or(0, |s| s.msg_settings));
    if settings_m != 0 && msg == settings_m {
        with(|st| {
            st.dark = want_dark();
            st.accent = accent_color();
            apply_frame(h, st.dark, true);
            let _ = InvalidateRect(Some(h), None, false);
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
            with(|st| {
                st.w = (pw / st.scale).max(1.0);
                st.h = (ph / st.scale).max(1.0);
                st.scroll = st.scroll.clamp(0.0, st.max_scroll());
            });
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let rc = *(lp.0 as *const RECT);
            with(|st| {
                st.scale = (dpi.max(96) as f32) / 96.0;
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
            with(|st| {
                st.paint(hdc);
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_SCAN_CATS => {
            with(|st| st.cats_came());
            return LRESULT(0);
        }
        WM_SCAN_STORAGE => {
            with(|st| st.storage_came());
            return LRESULT(0);
        }
        WM_MAP => {
            with(|st| st.map_came());
            return LRESULT(0);
        }
        WM_TWINS => {
            with(|st| st.twins_came());
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_MAP => {
            let _ = InvalidateRect(Some(h), None, false);
            return LRESULT(0);
        }
        WM_SCAN_DEV => {
            with(|st| st.dev_came());
            return LRESULT(0);
        }
        WM_SCAN_APPS => {
            with(|st| st.apps_came());
            return LRESULT(0);
        }
        WM_CLEAN_DEV_DONE => {
            with(|st| st.dev_cleaned());
            return LRESULT(0);
        }
        WM_CLEAN_DONE => {
            with(|st| st.cleaned());
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            with(|st| {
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
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|st| {
                st.tracking = false;
                if st.hover != Hit::None || st.cap_hot.is_some() {
                    st.hover = Hit::None;
                    st.cap_hot = None;
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as i16) as f32 / 120.0;
            with(|st| {
                if st.tab == Tab::Map {
                    st.disk.top = (st.disk.top - delta * 68.0).max(0.0); // the end is known when drawing
                    let _ = InvalidateRect(Some(h), None, false);
                } else if !st.confirm_open {
                    st.scroll = (st.scroll - delta * 48.0).clamp(0.0, st.max_scroll());
                    let _ = InvalidateRect(Some(h), None, false);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            act::click(h, px, py);
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            act::dblclick(h, px, py);
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            act::right_click(h, px, py);
            return LRESULT(0);
        }
        WM_CHAR => {
            with(|st| {
                if let Some(k) = char::from_u32(wp.0 as u32) {
                    let changed = if st.tab == Tab::Apps && !st.confirm_open {
                        match k {
                            '\u{8}' => st.app_filter.pop().is_some(),
                            c if c.is_control() || st.app_filter.chars().count() >= 50 || (c == ' ' && st.app_filter.is_empty()) => false,
                            c => {
                                st.app_filter.push(c);
                                true
                            }
                        }
                    } else {
                        st.disk_type(k)
                    };
                    if changed {
                        st.scroll = 0.0;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                with(|st| {
                    if st.confirm_open {
                        st.confirm_open = false;
                        let _ = InvalidateRect(Some(h), None, false);
                    } else if st.tab == Tab::Apps && !st.app_filter.is_empty() {
                        st.app_filter.clear();
                        st.scroll = 0.0;
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                });
                return LRESULT(0);
            } else if vk == VK_F5.0 {
                with(|st| st.again());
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
        dev_all_drives: true,
        dev_loaded: false,
        dev_scanning: false,
        dev_gen: 0,
        dev_out: Arc::new(Mutex::new(None)),
        apps: Vec::new(),
        app_filter: String::new(),
        app_sort: AppSort::ActualDesc,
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
