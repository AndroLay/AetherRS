//! AetherRS Task Manager window: state, window procedure, input, and the sampling timer.
//! Drawing lives in `draw.rs`, table contents and actions in `rows.rs`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::model::Model;
use super::{startup, svc};
use crate::aether_settings::canvas::{Canvas, Font};
use crate::aether_settings::ui::{accent, rgb};

pub(super) const CLASS: PCWSTR = w!("AetherRSTaskManager");
pub(super) const NAV_W: f32 = 48.0;
pub(super) const NAV_WIDE: f32 = 220.0;
/// Height of the custom-drawn title bar (icon, name, search box, window buttons).
pub(super) const TITLE_H: f32 = 48.0;
pub(super) const ROW_H: f32 = 28.0;
pub(super) const HEAD_H: f32 = 54.0;
const T_SAMPLE: usize = 1;
const T_STATUS: usize = 2;
const T_INIT: usize = 3;
const T_HEAVY: usize = 4;
const WM_TRAY: u32 = WM_APP + 10;
/// Posted by End task when Windows processes are selected; wparam = 1 for the tree.
pub(super) const WM_END_CONFIRM: u32 = WM_APP + 11;
const TRAY_ID: u32 = 1;
const ID_SEARCH: usize = 100;
const ID_RUN: usize = 101;
const REG_SPEED: &str = "TaskMgrSpeed";
const REG_PAGE: &str = "TaskMgrPage";
const REG_TOP: &str = "TaskMgrTop";
const REG_RECT: &str = "TaskMgrWindow";
pub(super) const REG_THEME: &str = "TaskMgrTheme";
pub(super) const REG_MIN_USE: &str = "TaskMgrMinOnUse";
pub(super) const REG_HIDE_MIN: &str = "TaskMgrHideMin";
pub(super) const REG_FULL_ACCT: &str = "TaskMgrFullAcct";
pub(super) const REG_ALL_HIST: &str = "TaskMgrAllHist";
pub(super) const REG_EFF_CONFIRM: &str = "TaskMgrEffConfirm";
pub(super) const REG_PROC_COLS: &str = "TaskMgrProcCols";

pub(super) const COL_PID: u32 = 1 << 0;
pub(super) const COL_STATUS: u32 = 1 << 1;
pub(super) const COL_CPU: u32 = 1 << 2;
pub(super) const COL_MEM: u32 = 1 << 3;
pub(super) const COL_DISK: u32 = 1 << 4;
pub(super) const COL_NET: u32 = 1 << 5;
pub(super) const COL_GPU: u32 = 1 << 6;
pub(super) const COL_GPU_ENG: u32 = 1 << 7;
pub(super) const COL_POWER: u32 = 1 << 8;
pub(super) const DEFAULT_PROC_COLS: u32 = COL_STATUS | COL_CPU | COL_MEM | COL_DISK | COL_NET | COL_GPU;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Page {
    Procs,
    Perf,
    AppHistory,
    Startup,
    Users,
    Details,
    Services,
    Settings,
}

pub(super) const PAGES: [(Page, &str, char, &str); 8] = [
    (Page::Procs, "Processes", '\u{E71D}', "procs"),
    (Page::Perf, "Performance", '\u{E9D9}', "perf"),
    (Page::AppHistory, "App history", '\u{E81C}', "history"),
    (Page::Startup, "Startup apps", '\u{E7B5}', "startup"),
    (Page::Users, "Users", '\u{E716}', "users"),
    (Page::Details, "Details", '\u{E8FD}', "details"),
    (Page::Services, "Services", '\u{E912}', "services"),
    (Page::Settings, "Settings", '\u{E713}', "settings"),
];

pub(super) fn page_index(p: Page) -> usize {
    PAGES.iter().position(|x| x.0 == p).unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Btn {
    RunTask,
    EndTask,
    Efficiency,
    CopyPerf,
    ResMon,
    ToggleCore,
    ClearHist,
    Enable,
    Disable,
    SvcStart,
    SvcStop,
    SvcRestart,
    Admin,
    /// "See more" overflow (View options), the last command bar button.
    More,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Hit {
    Nav(usize),
    NavToggle,
    Search,
    SearchClear,
    Btn(Btn),
    Head(usize),
    ColSplit(usize),
    Section(String),
    Row(String),
    Expand(String),
    ScrollThumb,
    ScrollTrack,
    PerfItem(usize),
    PerfGraph,
    SettingDrop(usize),
    SettingToggle(usize),
    SettingRadio(u8),
    SettingAdmin,
    SettingReset,
    RunOk,
    RunCancel,
    RunAdmin,
    Min,
    Max,
    Close,
}

#[derive(Clone, Copy)]
pub(super) struct Pal {
    pub bg: D2D1_COLOR_F,
    pub surf: D2D1_COLOR_F,
    pub nav_sel: D2D1_COLOR_F,
    pub card: D2D1_COLOR_F,
    pub header: D2D1_COLOR_F,
    pub btn: D2D1_COLOR_F,
    pub hot: D2D1_COLOR_F,
    pub sel: D2D1_COLOR_F,
    pub field: D2D1_COLOR_F,
    pub text: D2D1_COLOR_F,
    pub sub: D2D1_COLOR_F,
    pub faint: D2D1_COLOR_F,
    pub line: D2D1_COLOR_F,
    pub row_line: D2D1_COLOR_F,
    pub card_stroke: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub on_accent: D2D1_COLOR_F,
    pub ok: D2D1_COLOR_F,
    pub bad: D2D1_COLOR_F,
    pub leaf: D2D1_COLOR_F,
    /// Cell heat color (CPU/Memory/... columns): blended by tiered usage thresholds.
    pub heat: D2D1_COLOR_F,
}

pub(super) fn palette(dark: bool) -> Pal {
    let a = accent(dark);
    // Every gray belongs to the accent color.
    let t = |lift: f32| aether_core::canvas::tint(dark, lift);
    if dark {
        Pal {
            bg: t(0.0),
            surf: t(0.035),
            nav_sel: t(0.09),
            card: t(0.065),
            header: t(0.045),
            btn: t(0.095),
            hot: t(0.085),
            sel: t(0.12),
            field: t(0.06),
            text: rgb(255, 255, 255),
            sub: rgb(198, 198, 198),
            faint: rgb(120, 120, 120),
            line: t(0.11),
            row_line: t(0.075),
            card_stroke: t(0.10),
            accent: a,
            on_accent: rgb(0, 0, 0),
            ok: rgb(108, 203, 95),
            bad: rgb(255, 153, 164),
            leaf: rgb(108, 203, 95),
            heat: a,
        }
    } else {
        Pal {
            bg: t(0.0),
            surf: t(0.06),
            nav_sel: rgb(233, 233, 233),
            card: rgb(255, 255, 255),
            header: t(0.06),
            btn: rgb(253, 253, 253),
            hot: rgb(240, 240, 240),
            sel: rgb(232, 240, 250),
            field: rgb(255, 255, 255),
            text: rgb(26, 26, 26),
            sub: rgb(96, 96, 96),
            faint: rgb(156, 156, 156),
            line: rgb(229, 229, 229),
            row_line: rgb(237, 237, 237),
            card_stroke: rgb(232, 232, 232),
            accent: a,
            on_accent: rgb(255, 255, 255),
            ok: rgb(15, 123, 15),
            bad: rgb(196, 43, 28),
            leaf: rgb(16, 124, 16),
            heat: a,
        }
    }
}

pub(super) struct Fonts {
    pub title: Font,
    pub h: Font,
    pub body: Font,
    pub small: Font,
    pub tiny: Font,
    pub semi: Font,
    /// Group headers in the Processes list ("Apps (3)"): BodyLarge, regular weight.
    pub sec: Font,
    pub big: Font,
    pub kpi: Font,
    pub col_num: Font,
    pub icon: Font,
    pub icon_s: Font,
    pub icon_xs: Font,
    /// Window button glyphs (10 DIP like Windows 11).
    pub cap: Font,
}

fn make_fonts(scale: f32) -> Fonts {
    let (ui, disp, ic) = ("Segoe UI Variable Text", "Segoe UI Variable Display", "Segoe Fluent Icons");
    let (n, med, sb) = (FW_NORMAL.0 as i32, FW_MEDIUM.0 as i32, FW_SEMIBOLD.0 as i32);
    Fonts {
        title: Font::new(disp, 15.0, sb, false, scale),
        h: Font::new(disp, 14.0, sb, false, scale),
        body: Font::new(ui, 12.5, n, false, scale),
        small: Font::new(ui, 11.5, n, false, scale),
        tiny: Font::new(ui, 11.0, n, false, scale),
        semi: Font::new(ui, 12.5, sb, false, scale),
        sec: Font::new(ui, 17.0, n, false, scale),
        big: Font::new(disp, 24.0, sb, false, scale),
        kpi: Font::new(disp, 20.0, med, false, scale),
        col_num: Font::new(disp, 19.0, n, false, scale),
        icon: Font::new(ic, 16.0, n, true, scale),
        icon_s: Font::new(ic, 13.0, n, true, scale),
        icon_xs: Font::new(ic, 9.0, n, true, scale),
        cap: Font::new(ic, 10.0, n, true, scale),
    }
}

pub(super) struct App {
    pub h: HWND,
    pub search: HWND,
    pub run_edit: HWND,
    edit_font: HFONT,
    field_brush: HBRUSH,
    pub scale: f32,
    pub dark: bool,
    pub pal: Pal,
    pub fonts: Fonts,
    pub cv: Option<Canvas>,
    pub m: Model,
    pub page: Page,
    pub nav_wide: bool,
    pub filter: String,
    pub sel: [String; 8],
    pub scroll: [f32; 8],
    pub scroll_to: [f32; 8],
    pub scroll_t: Option<std::time::Instant>,
    pub sort: [(usize, bool); 8],
    pub expanded: HashSet<String>,
    pub collapsed_sections: HashSet<String>,
    /// User-resized column widths per page (0.0 = default width).
    pub col_widths: [Vec<f32>; 8],
    /// Active column resize drag: (col index, start mouse x DIP, start width DIP).
    pub col_drag: Option<(usize, f32, f32)>,
    /// Active scrollbar drag: (start mouse y DIP, start scroll DIP).
    pub sb_drag: Option<(f32, f32)>,
    /// Scrollbar geometry (track_top, track_h, thumb_top, thumb_h) in DIP.
    pub sb_geom: std::cell::Cell<(f32, f32, f32, f32)>,
    pub perf_sel: usize,
    pub per_core: bool,
    pub show_kernel: bool,
    pub tray_added: bool,
    pub startup: Vec<startup::Entry>,
    pub services: Vec<svc::Service>,
    svc_at: Option<Instant>,
    pub sessions: Vec<(u32, String, bool)>,
    pub hits: RefCell<Vec<(Hit, D2D_RECT_F)>>,
    /// Order of visible row ids (for arrow navigation) and the table area height.
    pub order: RefCell<Vec<String>>,
    /// (view height, content height) in DIP, for scroll limits (active table or Settings).
    pub table_h: std::cell::Cell<(f32, f32)>,
    pub hot: Option<Hit>,
    pub status: String,
    pub status_ok: bool,
    pub speed: u32,
    /// 0 = system, 1 = light, 2 = dark.
    pub theme_mode: u8,
    pub admin: bool,
    pub eff: HashSet<u32>,
    pub run_open: bool,
    pub run_admin: bool,
    pub top: bool,
    pub min_on_use: bool,
    pub hide_when_min: bool,
    pub full_acct: bool,
    pub show_all_hist: bool,
    pub eff_confirm: bool,
    pub proc_cols: u32,
    /// By file; None: it has none.
    pub icons: RefCell<HashMap<String, Option<HICON>>>,
    /// When looking for icons began in this picture, and whether some are left for the next one.
    /// Looks for the icons, on a thread of its own.
    pub finder: super::icons::Finder,
    pub app_icon: HICON,
    pub active: bool,
    pub search_focused: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub(super) fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub(super) fn resolve_dark(theme_mode: u8) -> bool {
    match theme_mode {
        1 => false,
        2 => true,
        _ => {
            let st = crate::aether_settings::model::Store::new();
            match st.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
                "light" => false,
                "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
                _ => true,
            }
        }
    }
}

fn apply_frame(h: HWND, dark: bool) {
    let d = BOOL(dark as i32);
    let mica: i32 = 2;
    let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    // SAFETY: DWM attributes and margins with pointers to local values.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mica as *const i32 as _, 4);
        let _ = DwmExtendFrameIntoClientArea(h, &margins);
    }
    crate::app_frame::menu_theme(dark);
}

fn colorref(c: D2D1_COLOR_F) -> COLORREF {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    COLORREF(b(c.r) | (b(c.g) << 8) | (b(c.b) << 16))
}

pub(super) fn redraw(h: HWND) {
    // SAFETY: valid window handle.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn trim_working_set() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    // SAFETY: compact freed heap blocks without forcing active pages into Windows Memory Compression.
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

impl App {
    pub fn set_status(&mut self, s: impl Into<String>, ok: bool) {
        self.status = s.into();
        self.status_ok = ok;
        // SAFETY: timer on a window owned by this thread.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, 6000, None);
        }
    }

    pub fn report(&mut self, r: Result<(), String>, ok_msg: &str) {
        match r {
            Ok(()) => self.set_status(ok_msg, true),
            Err(e) => self.set_status(e, false),
        }
    }

    pub fn size(&self) -> (f32, f32) {
        let mut r = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.h, &mut r);
        }
        (r.right as f32 / self.scale, r.bottom as f32 / self.scale)
    }

    /// Search box centered in the title bar (like Windows 11 Task Manager).
    pub fn search_rect(&self) -> D2D_RECT_F {
        let (w, _) = self.size();
        let sw = (w * 0.4).clamp(180.0, 480.0).min(w - 2.0 * 170.0).max(120.0);
        let l = ((w - sw) / 2.0).max(170.0);
        D2D_RECT_F { left: l, top: 8.0, right: l + sw, bottom: TITLE_H - 8.0 }
    }

    pub fn search_visible(&self) -> bool {
        !self.run_open && !matches!(self.page, Page::Perf | Page::Settings)
    }

    pub fn zoomed(&self) -> bool {
        // SAFETY: window owned by this thread.
        unsafe { IsZoomed(self.h).as_bool() }
    }

    pub fn nav_w(&self) -> f32 {
        if self.nav_wide { NAV_WIDE } else { NAV_W }
    }

    fn ensure_canvas(&mut self) {
        let mut r = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.h, &mut r);
        }
        let ok = self.cv.as_ref().is_some_and(|c| c.w == r.right.max(1) && c.h == r.bottom.max(1));
        if !ok {
            self.cv = Canvas::new(r.right, r.bottom, self.scale);
            if let Some(cv) = &self.cv {
                cv.set_mica(true);
            }
        }
    }

    pub fn paint_to(&mut self, dc: HDC) {
        // SAFETY: window owned by this thread.
        if unsafe { IsIconic(self.h).as_bool() } {
            return;
        }
        let mut r = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.h, &mut r);
        }
        if r.right <= 2 || r.bottom <= 2 {
            return;
        }
        self.ensure_canvas();
        self.layout_children();
        self.draw();
        if let Some(cv) = &self.cv {
            aether_core::uia::present(self.h, false, self.nav_w(), self.scale, || self.spoken());
            cv.blit(dc);
        }
    }

    /// What a screen reader is told: every place that can be used. Using one is a click on it.
    fn spoken(&self) -> Vec<aether_core::uia::Item> {
        use aether_core::uia::{id_of, Item, Role};
        let one = |(h, r): &(Hit, D2D_RECT_F)| {
            let (role, name) = match h {
                Hit::ScrollThumb | Hit::ScrollTrack | Hit::ColSplit(_) => return None,
                Hit::Nav(i) => (Role::Tab(PAGES.get(*i).is_some_and(|p| p.0 == self.page)), ""),
                Hit::Search => (Role::Edit, "Search"),
                Hit::NavToggle => (Role::Button, "Show or hide the names of the pages"),
                Hit::SearchClear => (Role::Button, "Clear"),
                Hit::Expand(_) => (Role::Button, "Show the parts of this app"),
                Hit::Min => (Role::Button, "Minimize"),
                Hit::Max => (Role::Button, "Maximize"),
                Hit::Close => (Role::Button, "Close"),
                _ => (Role::Button, ""),
            };
            Some(Item::new(id_of(h), role, [r.left, r.top, r.right, r.bottom]).named(name))
        };
        self.hits.borrow().iter().filter_map(one).collect()
    }

    /// The search box (top) and the "Run new task" box (dialog) follow the layout.
    fn layout_children(&self) {
        let (w, h) = self.size();
        let s = self.scale;
        let sr = self.search_rect();
        let show_search = self.search_visible();
        // SAFETY: child windows owned by this thread.
        unsafe {
            let _ = SetWindowPos(
                self.search,
                None,
                ((sr.left + 38.0) * s) as i32,
                ((sr.top + 7.0) * s) as i32,
                ((sr.right - sr.left - 72.0).max(40.0) * s) as i32,
                (20.0 * s) as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.search, if show_search { SW_SHOW } else { SW_HIDE });
            let (dw, dh) = (440.0f32, 200.0f32);
            let (dx, dy) = ((w - dw) / 2.0, (h - dh) / 2.0);
            let _ = SetWindowPos(
                self.run_edit,
                None,
                ((dx + 32.0) * s) as i32,
                ((dy + 86.0) * s) as i32,
                ((dw - 64.0) * s) as i32,
                (20.0 * s) as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.run_edit, if self.run_open { SW_SHOW } else { SW_HIDE });
        }
    }

    pub fn set_page(&mut self, p: Page) {
        self.page = p;
        self.hot = None;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_PAGE, PAGES[page_index(p)].3);
        self.refresh_lists(true);
        redraw(self.h);
    }

    /// Startup/service/session lists are re-read when their page opens (services also every 5 s for svchost names).
    pub fn refresh_lists(&mut self, force: bool) {
        if self.page == Page::Startup && (force || self.startup.is_empty()) {
            self.startup = startup::list();
        }
        let stale = self.svc_at.is_none_or(|t| t.elapsed().as_secs() >= 5);
        if stale || (force && self.page == Page::Services) {
            self.services = svc::list();
            self.svc_at = Some(Instant::now());
            let mut map: HashMap<u32, Vec<String>> = HashMap::new();
            for s in self.services.iter().filter(|s| s.pid != 0) {
                map.entry(s.pid).or_default().push(s.display.clone());
            }
            self.m.svc_by_pid = map;
        }
        if self.page == Page::Users {
            self.sessions = super::users::sessions();
        }
    }

    pub fn tick(&mut self) {
        // Skip sampling & redraw while minimized (unless updating tray tooltip) to keep idle CPU 0% and RAM trimmed.
        if !self.tray_added && unsafe { IsIconic(self.h).as_bool() } {
            return;
        }
        self.refresh_lists(false);
        let need_pdh = matches!(self.page, Page::Procs | Page::Perf) && !self.tray_added;
        self.m.sample_for(need_pdh);
        if self.tray_added {
            self.tray_update_tip();
        } else {
            redraw(self.h);
        }
    }

    pub fn tray_show(&mut self, on: bool) {
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.app_icon,
            ..Default::default()
        };
        let tip = format!("Task Manager · CPU: {:.0}%", self.m.cpu);
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        // SAFETY: local NOTIFYICONDATAW with valid window and icon handles.
        unsafe {
            if on && !self.tray_added {
                if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                    self.tray_added = true;
                }
            } else if !on && self.tray_added {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                self.tray_added = false;
            }
        }
    }

    fn tray_update_tip(&self) {
        use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_TIP, NIM_MODIFY, NOTIFYICONDATAW};
        let used = self.m.mem.total.saturating_sub(self.m.mem.avail) as f64;
        let mp = 100.0 * used / self.m.mem.total.max(1) as f64;
        let tip = format!("Task Manager · CPU: {:.0}% · Memory: {:.0}%", self.m.cpu, mp);
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.h,
            uID: TRAY_ID,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        // SAFETY: local NOTIFYICONDATAW for active tray icon.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn set_speed(&mut self, ms: u32) {
        self.speed = ms;
        let _ = crate::reg::set_our_dword(REG_SPEED, if ms == 0 { 1 } else { ms });
        // SAFETY: timer on a window owned by this thread.
        unsafe {
            let _ = KillTimer(Some(self.h), T_SAMPLE);
            if ms > 0 {
                let _ = SetTimer(Some(self.h), T_SAMPLE, ms, None);
            }
        }
    }

    pub fn set_top(&mut self, on: bool) {
        self.top = on;
        let _ = crate::reg::set_our_dword(REG_TOP, on as u32);
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = SetWindowPos(self.h, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        }
    }

    pub fn set_theme_mode(&mut self, mode: u8) {
        self.theme_mode = mode.min(2);
        let name = ["system", "light", "dark"][self.theme_mode as usize];
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_THEME, name);
        self.apply_theme();
    }

    pub fn apply_theme(&mut self) {
        self.dark = resolve_dark(self.theme_mode);
        self.pal = palette(self.dark);
        apply_frame(self.h, self.dark);
        // SAFETY: owned GDI brush replaced atomically.
        unsafe {
            let _ = DeleteObject(self.field_brush.into());
            self.field_brush = CreateSolidBrush(colorref(self.pal.field));
        }
        redraw(self.h);
    }

    pub fn reset_settings(&mut self) {
        self.set_speed(1000);
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_PAGE, "procs");
        self.set_theme_mode(0);
        self.set_top(false);
        self.min_on_use = false;
        self.hide_when_min = false;
        self.full_acct = false;
        self.show_all_hist = false;
        self.eff_confirm = true;
        self.proc_cols = DEFAULT_PROC_COLS;
        for w in self.col_widths.iter_mut() {
            w.clear();
        }
        let _ = crate::reg::set_our_dword(REG_MIN_USE, 0);
        let _ = crate::reg::set_our_dword(REG_HIDE_MIN, 0);
        let _ = crate::reg::set_our_dword(REG_FULL_ACCT, 0);
        let _ = crate::reg::set_our_dword(REG_ALL_HIST, 0);
        let _ = crate::reg::set_our_dword(REG_EFF_CONFIRM, 1);
        let _ = crate::reg::set_our_dword(REG_PROC_COLS, DEFAULT_PROC_COLS);
        self.set_status("Settings reset to defaults", true);
        redraw(self.h);
    }

    pub fn open_run(&mut self, on: bool) {
        self.run_open = on;
        self.layout_children();
        // SAFETY: edit box owned by this window.
        unsafe {
            if on {
                let e = crate::wide::to_wide_z("");
                let _ = SetWindowTextW(self.run_edit, crate::wide::pcw(&e));
                let _ = SetFocus(Some(self.run_edit));
            } else {
                let _ = SetFocus(Some(self.h));
            }
        }
        redraw(self.h);
    }

    pub fn run_submit(&mut self) {
        let text = window_text(self.run_edit);
        let r = super::actions::run_task(&text, self.run_admin);
        if r.is_ok() {
            self.open_run(false);
            if self.min_on_use {
                // SAFETY: window owned by this thread.
                unsafe {
                    let _ = ShowWindow(self.h, SW_MINIMIZE);
                }
            }
        }
        self.report(r, "Task started");
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let hits = self.hits.borrow();
        // Topmost is drawn last.
        hits.iter().rev().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(h, _)| h.clone())
    }

    /// The icon of a program; `None` when it has none, or not yet. A new one is looked for beside this thread: Windows can
    /// take seconds for the picture of an app from the Store.
    pub fn icon_for(&self, path: Option<&str>) -> Option<HICON> {
        let path = path.filter(|p| !p.is_empty())?;
        let key = path.to_ascii_lowercase();
        // This Task Manager itself: same icon as the title bar (the exe embeds no icon).
        if key.ends_with("\\aethertaskmgr.exe") && !self.app_icon.is_invalid() {
            return Some(self.app_icon);
        }
        if let Some(h) = self.icons.borrow().get(&key) {
            return *h;
        }
        self.finder.ask(&key, path, self.m.store_apps.get(&key).cloned());
        self.icons.borrow_mut().insert(key, None);
        None
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // SAFETY: GDI objects/icons owned by this app.
        unsafe {
            let mut seen = HashSet::new();
            for h in self.icons.borrow().values().flatten() {
                if !h.is_invalid() && seen.insert(h.0 as usize) {
                    let _ = DestroyIcon(*h);
                }
            }
            let _ = DeleteObject(self.edit_font.into());
            let _ = DeleteObject(self.field_brush.into());
        }
    }
}

pub(super) fn window_text(h: HWND) -> String {
    // SAFETY: a local buffer.
    unsafe {
        let n = GetWindowTextLengthW(h);
        let mut buf = vec![0u16; n.max(0) as usize + 1];
        let k = GetWindowTextW(h, &mut buf);
        String::from_utf16_lossy(&buf[..k.max(0) as usize])
    }
}

fn mouse_xy(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

fn save_window(h: HWND) {
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: a local struct.
    if unsafe { GetWindowPlacement(h, &mut wp) }.is_ok() {
        let r = wp.rcNormalPosition;
        let max = (wp.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_RECT, &format!("{},{},{},{},{}", r.left, r.top, r.right, r.bottom, max));
    }
}

fn restore_window(h: HWND) -> bool {
    let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, REG_RECT) else { return false };
    let v: Vec<i32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 5 || v[2] - v[0] < 400 || v[3] - v[1] < 300 {
        return false;
    }
    let r = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] };
    // SAFETY: local rect; window owned by this process.
    unsafe {
        if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).0.is_null() {
            return false;
        }
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if v[4] != 0 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: r,
            ..Default::default()
        };
        crate::app_frame::show_placed(h, &wp)
    }
}

/// System border thickness (for resize edges and maximized inset without calling DefWindowProc on NCCALCSIZE).
fn frame_xy(h: HWND) -> (i32, i32) {
    // SAFETY: system metrics only.
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (
            GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad,
            GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad,
        )
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCCALCSIZE if wp.0 != 0 => {
            // Compute client borders directly (without DefWindowProcW) so DWM never paints duplicate native caption glyphs over Mica.
            let p = lp.0 as *mut NCCALCSIZE_PARAMS;
            let (fx, fy) = frame_xy(h);
            (*p).rgrc[0].left += fx;
            (*p).rgrc[0].right -= fx;
            (*p).rgrc[0].bottom -= fy;
            if IsZoomed(h).as_bool() {
                (*p).rgrc[0].top += fy;
            }
            LRESULT(0)
        }
        WM_NCACTIVATE => DefWindowProcW(h, m, wp, LPARAM(-1)),
        WM_NCHITTEST => {
            let r = DefWindowProcW(h, m, wp, lp);
            if r.0 != HTCLIENT as isize {
                return r;
            }
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = ScreenToClient(h, &mut pt);
            if !IsZoomed(h).as_bool() && pt.y < frame_xy(h).1 {
                return LRESULT(HTTOP as isize);
            }
            let ht = with_app(|a| {
                let (x, y) = (pt.x as f32 / a.scale, pt.y as f32 / a.scale);
                if y >= TITLE_H {
                    return HTCLIENT;
                }
                match a.hit(x, y) {
                    // Maximize: HTMAXBUTTON so Windows 11 Snap Layouts appear on hover.
                    Some(Hit::Max) => HTMAXBUTTON,
                    Some(_) => HTCLIENT,
                    None => HTCAPTION,
                }
            })
            .unwrap_or(HTCLIENT);
            LRESULT(ht as isize)
        }
        WM_NCMOUSEMOVE => {
            let on_max = wp.0 as u32 == HTMAXBUTTON;
            let changed = with_app(|a| {
                let want = on_max.then_some(Hit::Max);
                let c = a.hot != want;
                a.hot = want;
                c
            })
            .unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                redraw(h);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        0x02A2 => {
            // WM_NCMOUSELEAVE
            with_app(|a| {
                if a.hot == Some(Hit::Max) {
                    a.hot = None;
                }
            });
            redraw(h);
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
            let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let was_drag = with_app(|a| {
                let d = a.col_drag.take().is_some() | a.sb_drag.take().is_some();
                d
            })
            .unwrap_or(false);
            if was_drag {
                let _ = ReleaseCapture();
                redraw(h);
                return LRESULT(0);
            }
            let hit = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.hit(x, y)
            })
            .flatten();
            match hit {
                Some(Hit::Min) => {
                    let _ = ShowWindow(h, SW_MINIMIZE);
                }
                Some(Hit::Close) => {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_app(|a| {
                a.col_drag = None;
                a.sb_drag = None;
            });
            redraw(h);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT {
                let resize = with_app(|a| a.col_drag.is_some() || matches!(a.hot, Some(Hit::ColSplit(_)))).unwrap_or(false);
                if resize {
                    if let Ok(cur) = LoadCursorW(None, IDC_SIZEWE) {
                        SetCursor(Some(cur));
                        return LRESULT(1);
                    }
                }
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_ACTIVATE => {
            with_app(|a| a.active = (wp.0 & 0xFFFF) != 0);
            redraw(h);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with_app(|a| a.paint_to(dc));
            let _ = EndPaint(h, &ps);
            // Scrolling goes on with the screen, picture by picture, whatever its speed is. Painting comes after input,
            // so the mouse and the keyboard never wait for it.
            if with_app(|a| a.scroll_t.is_some() && a.scroll_step()).unwrap_or(false) {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
                redraw(h);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if wp.0 as u32 == SIZE_MINIMIZED {
                let mut hide_to_tray = false;
                with_app(|a| {
                    a.cv = None;
                    if a.hide_when_min {
                        a.tray_show(true);
                        hide_to_tray = true;
                    }
                });
                if hide_to_tray {
                    let _ = ShowWindow(h, SW_HIDE);
                }
                trim_working_set();
                return LRESULT(0);
            }
            with_app(|a| {
                if a.tray_added {
                    a.tray_show(false);
                }
                let (w, _) = a.size();
                if w > 0.0 && w < 900.0 {
                    a.nav_wide = false;
                }
            });
            redraw(h);
            LRESULT(0)
        }
        super::icons::WM_FOUND => {
            // SAFETY: made by the finder for this message and taken back once.
            let f = unsafe { Box::from_raw(lp.0 as *mut super::icons::Found) };
            if with_app(|a| a.icons.borrow_mut().insert(f.key.clone(), Some(f.icon()))).is_some() {
                redraw(h);
            } else {
                f.give_back();
            }
            return LRESULT(0);
        }
        WM_END_CONFIRM => {
            // Shown here, outside any app borrow, because the modal dialog pumps messages.
            let msg = crate::wide::to_wide_z("Ending a Windows process can make Windows unstable or shut it down, and unsaved data may be lost.\n\nEnd this process anyway?");
            let cap = crate::wide::to_wide_z("Task Manager");
            // SAFETY: local strings live for the duration of the dialog.
            let r = unsafe { crate::lang::MessageBoxW(Some(h), crate::wide::pcw(&msg), crate::wide::pcw(&cap), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
            if r == IDYES {
                let tree = wp.0 != 0;
                with_app(|a| a.end_task_confirmed(tree));
            }
            redraw(h);
            LRESULT(0)
        }
        WM_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                with_app(|a| a.tray_show(false));
                let _ = ShowWindow(h, SW_SHOW);
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                redraw(h);
            } else if ev == WM_RBUTTONUP {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(h);
                if let Ok(menu) = CreatePopupMenu() {
                    let top_on = with_app(|a| a.top).unwrap_or(false);
                    for (id, lbl, fl) in [
                        (1usize, "Restore", MENU_ITEM_FLAGS(0)),
                        (2, "Always on top", if top_on { MF_CHECKED } else { MENU_ITEM_FLAGS(0) }),
                        (3, "Exit", MENU_ITEM_FLAGS(0)),
                    ] {
                        let t = crate::wide::to_wide_z(lbl);
                        let _ = crate::lang::AppendMenuW(menu, MF_STRING | fl, id, crate::wide::pcw(&t));
                    }
                    let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, h, None).0 as usize;
                    let _ = DestroyMenu(menu);
                    match id {
                        1 => {
                            with_app(|a| a.tray_show(false));
                            let _ = ShowWindow(h, SW_SHOW);
                            let _ = ShowWindow(h, SW_RESTORE);
                            let _ = SetForegroundWindow(h);
                        }
                        2 => {
                            with_app(|a| a.set_top(!a.top));
                        }
                        3 => {
                            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as f32;
            with_app(|a| {
                a.scale = dpi / 96.0;
                a.cv = None;
                a.fonts = make_fonts(a.scale);
            });
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(h);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as _);
            let r = with_app(|a| {
                SetTextColor(dc, colorref(a.pal.text));
                SetBkColor(dc, colorref(a.pal.field));
                a.field_brush
            });
            LRESULT(r.map_or(0, |b| b.0 as isize))
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            let code = (wp.0 >> 16) as u32;
            if id == ID_SEARCH && (code == EN_SETFOCUS || code == EN_KILLFOCUS) {
                with_app(|a| a.search_focused = code == EN_SETFOCUS);
                redraw(h);
            }
            if id == ID_SEARCH && code == EN_CHANGE {
                with_app(|a| {
                    a.filter = window_text(a.search);
                    let i = page_index(a.page);
                    a.scroll[i] = 0.0;
                    a.scroll_to[i] = 0.0;
                });
                redraw(h);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let changed = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                if let Some((ci, sx, sw)) = a.col_drag {
                    let pi = page_index(a.page);
                    if a.col_widths[pi].len() <= ci {
                        a.col_widths[pi].resize(ci + 1, 0.0);
                    }
                    a.col_widths[pi][ci] = (sw + (x - sx)).clamp(54.0, 560.0);
                    return true;
                }
                if let Some((sy, sscroll)) = a.sb_drag {
                    let (view, content) = a.table_h.get();
                    let (_, track_h, _, thumb_h) = a.sb_geom.get();
                    let span = (track_h - thumb_h).max(1.0);
                    let max_s = (content - view).max(0.0);
                    let pi = page_index(a.page);
                    a.scroll[pi] = (sscroll + (y - sy) * max_s / span).clamp(0.0, max_s);
                    a.scroll_to[pi] = a.scroll[pi];
                    return true;
                }
                let hot = a.hit(x, y);
                let c = hot != a.hot;
                a.hot = hot;
                c
            })
            .unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                redraw(h);
            }
            LRESULT(0)
        }
        0x02A3 => {
            with_app(|a| a.hot = None);
            redraw(h);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let dbl = m == WM_LBUTTONDBLCLK;
            let _ = SetFocus(Some(h));
            let mut open_drop: Option<(usize, POINT)> = None;
            let mut need_capture = false;
            with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                let hit = a.hit(x, y);
                match hit {
                    Some(Hit::ColSplit(ci)) => {
                        let pi = page_index(a.page);
                        if dbl {
                            if ci < a.col_widths[pi].len() {
                                a.col_widths[pi][ci] = 0.0;
                            }
                        } else {
                            let cur_w = a.hits.borrow().iter().rev().find_map(|(hh, r)| if *hh == Hit::Head(ci) { Some(r.right - r.left) } else { None }).unwrap_or(100.0);
                            a.col_drag = Some((ci, x, cur_w));
                            need_capture = true;
                        }
                        return;
                    }
                    Some(Hit::ScrollThumb) => {
                        let pi = page_index(a.page);
                        a.sb_drag = Some((y, a.scroll[pi]));
                        need_capture = true;
                        return;
                    }
                    Some(Hit::ScrollTrack) => {
                        let (view, content) = a.table_h.get();
                        let (track_top, track_h, _, thumb_h) = a.sb_geom.get();
                        let max_s = (content - view).max(0.0);
                        let span = (track_h - thumb_h).max(1.0);
                        let pi = page_index(a.page);
                        let frac = ((y - track_top - thumb_h / 2.0) / span).clamp(0.0, 1.0);
                        a.scroll[pi] = frac * max_s;
                        a.scroll_to[pi] = a.scroll[pi];
                        a.sb_drag = Some((y, a.scroll[pi]));
                        need_capture = true;
                        return;
                    }
                    Some(Hit::Btn(Btn::More)) => {
                        if let Some((_, rr)) = a.hits.borrow().iter().rev().find(|(hh, _)| *hh == Hit::Btn(Btn::More)) {
                            let mut pt = POINT { x: (rr.right * a.scale).round() as i32, y: (rr.bottom * a.scale).round() as i32 };
                            let _ = ClientToScreen(h, &mut pt);
                            open_drop = Some((usize::MAX, pt));
                        }
                        return;
                    }
                    Some(Hit::SettingDrop(idx)) => {
                        if let Some((_, rr)) = a.hits.borrow().iter().rev().find(|(hh, _)| *hh == Hit::SettingDrop(idx)) {
                            let mut pt = POINT { x: (rr.left * a.scale).round() as i32, y: (rr.bottom * a.scale).round() as i32 };
                            let _ = ClientToScreen(h, &mut pt);
                            open_drop = Some((idx, pt));
                        }
                        return;
                    }
                    _ => {}
                }
                a.click(x, y, dbl);
            });
            if need_capture {
                let _ = SetCapture(h);
            }
            redraw(h);
            if let Some((idx, pt)) = open_drop {
                if idx == usize::MAX {
                    super::rows::more_menu(h, pt);
                } else {
                    super::rows::settings_dropdown(h, idx, pt);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let mut on_head = false;
            let mut on_perf = false;
            let pos = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                match a.hit(x, y) {
                    Some(Hit::Head(_)) | Some(Hit::ColSplit(_)) if a.page == Page::Procs => {
                        on_head = true;
                    }
                    Some(Hit::PerfGraph) if a.page == Page::Perf => {
                        on_perf = true;
                    }
                    Some(Hit::Row(id)) => {
                        let i = page_index(a.page);
                        a.sel[i] = id;
                    }
                    _ => {}
                }
                (x, y)
            });
            redraw(h);
            if pos.is_some() {
                let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
                let _ = ClientToScreen(h, &mut pt);
                if on_head {
                    super::rows::column_menu(h, pt);
                } else if on_perf {
                    super::rows::perf_menu(h, pt);
                } else {
                    super::rows::context_menu(h, pt);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|a| a.scroll_by(-delta / 120.0 * 3.0 * ROW_H));
            redraw(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if with_app(|a| a.key(wp.0 as u16)).unwrap_or(false) {
                redraw(h);
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_TIMER => {
            match wp.0 {
                T_INIT => {
                    let _ = KillTimer(Some(h), T_INIT);
                    with_app(|a| {
                        a.m.sample_for(false);
                    });
                    redraw(h);
                }
                T_HEAVY => {
                    let _ = KillTimer(Some(h), T_HEAVY);
                    with_app(|a| {
                        a.m.init_heavy();
                        a.refresh_lists(true);
                        let need_pdh = matches!(a.page, Page::Procs | Page::Perf) && !a.tray_added;
                        a.m.sample_for(need_pdh);
                    });
                    redraw(h);
                }
                T_SAMPLE => {
                    with_app(|a| a.tick());
                }
                T_STATUS => {
                    let _ = KillTimer(Some(h), T_STATUS);
                    with_app(|a| a.status.clear());
                    redraw(h);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE | 0x0320 /* WM_DWMCOLORIZATIONCOLORCHANGED */ => {
            with_app(|a| a.apply_theme());
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            crate::app_frame::keep_min_size(h, lp, 640.0, 420.0);
            LRESULT(0)
        }
        WM_CLOSE => {
            save_window(h);
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            with_app(|a| a.tray_show(false));
            PostQuitMessage(0);
            LRESULT(0)
        }
        // AetherRS Settings changed something: theme, accent color or language.
        _ if m == settings_msg() => {
            crate::lang::start();
            with_app(|a| {
                a.apply_theme();
                set_cue(a.search, SEARCH_CUE);
            });
            redraw(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn settings_msg() -> u32 {
    thread_local! { static ID: u32 = crate::app_frame::settings_msg(); }
    ID.with(|x| *x)
}

/// Edit box subclass: Enter/Esc/arrows are forwarded to the main window, and WM_PAINT fixes alpha=255
/// so GDI ClearType text renders crisply over a DWM Mica (`DwmExtendFrameIntoClientArea`) window.
unsafe extern "system" fn edit_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let prev = GetWindowLongPtrW(h, GWLP_USERDATA);
    if m == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(h, &mut rc);
        let (w, hh) = (rc.right.max(1), rc.bottom.max(1));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -hh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mem = CreateCompatibleDC(Some(dc));
        let mut bits = std::ptr::null_mut();
        if !mem.is_invalid() {
            if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old = SelectObject(mem, bmp.into());
                // Pre-fill DIB with the field background color (alpha 0xFF) so un-erased regions never go black.
                if !bits.is_null() {
                    let bg = with_app(|a| {
                        let c = a.pal.field;
                        0xFF00_0000u32
                            | (((c.r * 255.0).round() as u32 & 0xFF) << 16)
                            | (((c.g * 255.0).round() as u32 & 0xFF) << 8)
                            | ((c.b * 255.0).round() as u32 & 0xFF)
                    })
                    .unwrap_or(0xFF202020);
                    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * hh) as usize);
                    px.fill(bg);
                }
                // Call the original EDIT proc to paint into our 32-bit DIB, then force alpha = 0xFF.
                CallWindowProcW(
                    std::mem::transmute::<isize, WNDPROC>(prev),
                    h,
                    WM_PRINTCLIENT,
                    WPARAM(mem.0 as usize),
                    LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize),
                );
                crate::app_frame::draw_cue(h, mem);
                if !bits.is_null() {
                    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * hh) as usize);
                    for p in px.iter_mut() {
                        *p |= 0xFF00_0000;
                    }
                }
                let _ = BitBlt(dc, 0, 0, w, hh, Some(mem), 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(bmp.into());
            }
            let _ = DeleteDC(mem);
        }
        let _ = EndPaint(h, &ps);
        return LRESULT(0);
    }
    if m == WM_KEYDOWN {
        let vk = wp.0 as u16;
        let id = GetDlgCtrlID(h) as usize;
        if id == ID_RUN && vk == VK_RETURN.0 {
            with_app(|a| a.run_submit());
            return LRESULT(0);
        }
        if vk == VK_ESCAPE.0 || (id == ID_SEARCH && (vk == VK_DOWN.0 || vk == VK_UP.0 || vk == VK_RETURN.0)) {
            let parent = GetParent(h).unwrap_or_default();
            let handled = with_app(|a| {
                if id == ID_RUN {
                    a.open_run(false);
                    return true;
                }
                if vk == VK_ESCAPE.0 && !a.filter.is_empty() {
                    let e = crate::wide::to_wide_z("");
                    let _ = SetWindowTextW(a.search, crate::wide::pcw(&e));
                    return true;
                }
                let _ = SetFocus(Some(a.h));
                a.key(vk)
            })
            .unwrap_or(false);
            redraw(parent);
            if handled {
                return LRESULT(0);
            }
        }
    }
    if m == WM_CHAR && (wp.0 == 13 || wp.0 == 27) {
        return LRESULT(0);
    }
    // SAFETY: the original procedure was stored when the subclass was installed.
    let res = CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(prev), h, m, wp, lp);
    // Win32 EDIT updates selection highlights (double-click, drag, Ctrl+A, focus, typing) directly via GetDC,
    // which zeroes alpha on DWM Mica surfaces and turns selection into an opaque black block over text.
    // Force an immediate alpha-clean WM_PAINT right after any selection/text/focus event.
    if matches!(
        m,
        WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_MOUSEMOVE
            | WM_KEYDOWN
            | WM_KEYUP
            | WM_CHAR
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_PASTE
            | WM_CUT
            | WM_CLEAR
            | 0x00B1 // EM_SETSEL
    ) {
        let _ = InvalidateRect(Some(h), None, false);
        let _ = UpdateWindow(h);
    }
    res
}

const SEARCH_CUE: &str = "Type a name, publisher, or PID to search";

fn set_cue(edit: HWND, cue: &str) {
    let c = crate::wide::to_wide_z(&crate::lang::tr(cue));
    // SAFETY: our own text box copies the text during the call.
    unsafe {
        let _ = SendMessageW(edit, 0x1501 /* EM_SETCUEBANNER */, Some(WPARAM(1)), Some(LPARAM(c.as_ptr() as isize)));
        let _ = InvalidateRect(Some(edit), None, true);
    }
}

fn make_edit(parent: HWND, id: usize, cue: &str, font: HFONT) -> HWND {
    // SAFETY: child window of the main window; the subclass stores the original procedure in GWLP_USERDATA.
    unsafe {
        // WS_EX_LAYERED (+ LWA_ALPHA 255, Windows 8+ child layering): the edit gets its own opaque surface, so
        // GDI selection highlights and the caret, drawn outside WM_PAINT with alpha 0, can no longer punch a
        // black hole into the Mica window.
        let e = CreateWindowExW(
            WS_EX_LAYERED,
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            10,
            10,
            Some(parent),
            Some(HMENU(id as _)),
            GetModuleHandleW(None).ok().map(|m| m.into()),
            None,
        )
        .unwrap_or_default();
        let _ = SetLayeredWindowAttributes(e, COLORREF(0), 255, LWA_ALPHA);
        let _ = windows::Win32::UI::Controls::SetWindowTheme(e, w!("DarkMode_Explorer"), PCWSTR::null());
        let _ = SendMessageW(e, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        set_cue(e, cue);
        let old = SetWindowLongPtrW(e, GWLP_WNDPROC, edit_proc as *const () as isize);
        SetWindowLongPtrW(e, GWLP_USERDATA, old);
        e
    }
}

/// Entry point. `--page=<id>` opens a specific page (procs, perf, startup, users, details, services, settings).
pub fn run() -> i32 {
    let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
    // SAFETY: standard Win32 process and window initialization.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        if let Ok(prev) = FindWindowW(CLASS, PCWSTR::null()) {
            if !prev.0.is_null() {
                if IsIconic(prev).as_bool() {
                    let _ = ShowWindow(prev, SW_RESTORE);
                }
                let _ = SetForegroundWindow(prev);
                return 0;
            }
        }
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        let (big, small) = crate::app_frame::load_app_icons();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: big,
            hIconSm: small,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let admin = super::actions::is_admin();
        let title = if admin { w!("Task Manager (Administrator)") } else { w!("Task Manager") };
        // Omit WS_SYSMENU so DWM renders pure Mica behind our custom 48 DIP caption buttons without ghost native glyphs,
        // while preserving rounded corners, drop shadow, resize borders, and HTMAXBUTTON Snap Layouts.
        let style = WS_OVERLAPPED | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN;
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            title,
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return 1;
        };
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        // The system title bar is removed (WM_NCCALCSIZE); borders and shadow still come from DWM.
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let theme_mode = match crate::reg::get_string(crate::reg::OUR_KEY, REG_THEME).unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "light" => 1,
            "dark" => 2,
            _ => 0,
        };
        let dark = resolve_dark(theme_mode);
        let pal = palette(dark);
        apply_frame(h, dark);
        let face = crate::wide::to_wide_z("Segoe UI Variable Text");
        let edit_font = CreateFontW(-((13.0 * scale) as i32), 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, PCWSTR(face.as_ptr()));
        let search = make_edit(h, ID_SEARCH, SEARCH_CUE, edit_font);
        let run_edit = make_edit(h, ID_RUN, "Program, folder, document, or Internet resource", edit_font);
        let wanted = want.or_else(|| crate::reg::get_string(crate::reg::OUR_KEY, REG_PAGE));
        let page = wanted.and_then(|id| PAGES.iter().find(|p| p.3.eq_ignore_ascii_case(id.trim())).map(|p| p.0)).unwrap_or(Page::Procs);
        let speed = match crate::reg::our_dword(REG_SPEED) {
            0 => 1000,
            1 => 0,
            v => v.clamp(250, 10_000),
        };
        let top = crate::reg::our_dword(REG_TOP) != 0;
        let min_on_use = crate::reg::our_dword(REG_MIN_USE) != 0;
        let hide_when_min = crate::reg::our_dword(REG_HIDE_MIN) != 0;
        let full_acct = crate::reg::our_dword(REG_FULL_ACCT) != 0;
        let show_all_hist = crate::reg::our_dword(REG_ALL_HIST) != 0;
        let eff_confirm = crate::reg::get_dword(crate::reg::OUR_KEY, REG_EFF_CONFIRM).map_or(true, |v| v != 0);
        let proc_cols = crate::reg::get_dword(crate::reg::OUR_KEY, REG_PROC_COLS).filter(|&v| v != 0).unwrap_or(DEFAULT_PROC_COLS);
        APP.with(|a| {
            let app = App {
                h,
                search,
                run_edit,
                edit_font,
                field_brush: CreateSolidBrush(colorref(pal.field)),
                scale,
                dark,
                pal,
                fonts: make_fonts(scale),
                cv: None,
                m: Model::new(),
                page,
                nav_wide: false,
                filter: String::new(),
                sel: Default::default(),
                scroll: [0.0; 8],
                scroll_to: [0.0; 8],
                scroll_t: None,
                sort: [(0, false); 8],
                expanded: HashSet::new(),
                collapsed_sections: HashSet::new(),
                col_widths: Default::default(),
                col_drag: None,
                sb_drag: None,
                sb_geom: std::cell::Cell::new((0.0, 0.0, 0.0, 0.0)),
                perf_sel: 0,
                per_core: false,
                show_kernel: false,
                tray_added: false,
                startup: Vec::new(),
                services: Vec::new(),
                svc_at: None,
                sessions: Vec::new(),
                hits: RefCell::new(Vec::new()),
                order: RefCell::new(Vec::new()),
                table_h: std::cell::Cell::new((0.0, 0.0)),
                hot: None,
                status: String::new(),
                status_ok: true,
                speed,
                theme_mode,
                admin,
                eff: HashSet::new(),
                run_open: false,
                run_admin: false,
                top,
                min_on_use,
                hide_when_min,
                full_acct,
                show_all_hist,
                eff_confirm,
                proc_cols,
                icons: RefCell::new(HashMap::new()),
                finder: super::icons::Finder::new(h),
                app_icon: small,
                active: true,
                search_focused: false,
            };
            *a.borrow_mut() = Some(app);
        });
        crate::guide::on(h, "taskmgr");
        if !restore_window(h) {
            let (ww, wh) = ((1000.0 * scale) as i32, (680.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            crate::app_frame::show_first(h);
        }
        let _ = UpdateWindow(h);
        let _ = SetTimer(Some(h), T_INIT, 15, None);
        let _ = SetTimer(Some(h), T_HEAVY, 150, None);
        if speed > 0 {
            let _ = SetTimer(Some(h), T_SAMPLE, speed, None);
        }
        if top {
            with_app(|a| a.set_top(true));
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
        let _ = DestroyIcon(big);
        let _ = DestroyIcon(small);
        0
    }
}
