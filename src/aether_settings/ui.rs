//! AetherRS Settings window: navigation + search on the left, grouped settings cards on the right,
//! drawn with Direct2D/DirectWrite. Changes are saved to settings.ini immediately and the shell is asked to reload.

use super::canvas::{Canvas, Font};
use super::model::{self, Item, Kind, Page, Store};
use std::cell::RefCell;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Dwm::{DwmGetColorizationColor, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, MonitorFromRect, FW_NORMAL, FW_SEMIBOLD, HDC, MONITOR_DEFAULTTONULL, PAINTSTRUCT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("AetherRSSettings");
const NAV_W: f32 = 264.0;
const ROW_H: f32 = 70.0;
const HEAD_H: f32 = 42.0;
const RESET_H: f32 = 56.0;
const GAP: f32 = 6.0;
const CONTENT_TOP: f32 = 108.0;
const T_STATUS: usize = 1;
const T_ANIM: usize = 2;
const T_CARET: usize = 3;
const T_ARM: usize = 4;
const T_TRIM: usize = 5;
const T_LIVE: usize = 6;
const COPY_PAGE: usize = 0x5047; // 'PG': --page from a second instance
const REG_PAGE: &str = "SettingsPage";
const REG_RECT: &str = "SettingsWindow";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Nav(usize),
    Search,
    Row(usize),
    Opt(usize, usize),
    Slider(usize, f32, f32),
    Reset,
}

/// One display row: subheading, settings card (page, item), or the page reset button.
#[derive(Clone, PartialEq)]
enum Entry {
    Head(String),
    Row(usize, usize),
    Reset,
}

#[derive(Clone, Copy)]
struct Pal {
    bg: D2D1_COLOR_F,
    nav_sel: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    card_hot: D2D1_COLOR_F,
    field: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    sub: D2D1_COLOR_F,
    faint: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    on_accent: D2D1_COLOR_F,
    ok: D2D1_COLOR_F,
    bad: D2D1_COLOR_F,
}

struct Fonts {
    title: Font,
    h: Font,
    body: Font,
    small: Font,
    group: Font,
    icon: Font,
    icon_s: Font,
    center: Font,
    pill: Font,
}

struct App {
    h: HWND,
    store: Store,
    pages: Vec<Page>,
    page: usize,
    search: String,
    /// The search box is receiving typing.
    caret_on: bool,
    /// Text cursor blink phase.
    caret_vis: bool,
    entries: Vec<Entry>,
    tops: Vec<f32>,
    total_h: f32,
    scroll: f32,
    scroll_to: f32,
    anim_t: Option<std::time::Instant>,
    page_t0: Option<std::time::Instant>,
    anim_boost: bool,
    focus: Option<usize>,
    kb_focus: bool,
    hot: Option<Hit>,
    drag_slider: Option<(usize, f32, f32)>,
    status: String,
    status_ok: bool,
    reset_armed: bool,
    shell_ok: bool,
    live_sig: (bool, bool, bool, bool),
    dark: bool,
    scale: f32,
    pal: Pal,
    /// Pixel canvas; dropped while minimized so RAM usage stays small.
    cv: Option<Canvas>,
    fonts: Fonts,
    /// AetherRS logo for the navigation header: (pixel size, icon loaded at that size).
    logo: std::cell::Cell<(i32, HICON)>,
    hits: RefCell<Vec<(Hit, D2D_RECT_F)>>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub(crate) fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

fn alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a: (c.a * a).clamp(0.0, 1.0), ..c }
}

fn rf(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Unified accent color: follows desktop wallpaper dominant hue when published by AetherShell,
/// otherwise follows Windows AccentPalette / DWM colorization.
pub(crate) fn accent(dark: bool) -> D2D1_COLOR_F {
    let (r, g, b) = crate::app_frame::adaptive_accent(dark);
    rgb(r, g, b)
}

fn palette(dark: bool) -> Pal {
    let (ar, ag, ab) = crate::app_frame::adaptive_accent(dark);
    let (tr, tg, tb) = crate::app_frame::contrast_on_accent(ar, ag, ab);
    let a = rgb(ar, ag, ab);
    let on_a = rgb(tr, tg, tb);
    if dark {
        Pal {
            bg: D2D1_COLOR_F { r: 0.09, g: 0.095, b: 0.11, a: 0.90 },
            nav_sel: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.075 },
            card: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.048 },
            card_hot: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.082 },
            field: D2D1_COLOR_F { r: 0.07, g: 0.075, b: 0.09, a: 0.85 },
            text: rgb(248, 250, 252),
            sub: rgb(168, 176, 190),
            faint: rgb(118, 126, 140),
            line: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.09 },
            accent: a,
            on_accent: on_a,
            ok: rgb(108, 203, 95),
            bad: rgb(255, 148, 160),
        }
    } else {
        Pal {
            bg: D2D1_COLOR_F { r: 0.95, g: 0.96, b: 0.975, a: 0.93 },
            nav_sel: D2D1_COLOR_F { r: 0.06, g: 0.09, b: 0.16, a: 0.065 },
            card: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.86 },
            card_hot: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.98 },
            field: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.94 },
            text: rgb(20, 24, 32),
            sub: rgb(92, 102, 118),
            faint: rgb(148, 156, 170),
            line: D2D1_COLOR_F { r: 0.06, g: 0.09, b: 0.16, a: 0.09 },
            accent: a,
            on_accent: on_a,
            ok: rgb(15, 138, 45),
            bad: rgb(196, 43, 28),
        }
    }
}

/// The app theme follows the AetherRS theme (`[shell] theme`).
fn want_dark(store: &Store) -> bool {
    match store.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "light" => false,
        "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        _ => true,
    }
}

fn make_fonts(scale: f32) -> Fonts {
    let (ui, disp, ic) = ("Segoe UI Variable Text", "Segoe UI Variable Display", "Segoe Fluent Icons");
    let (n, sb) = (FW_NORMAL.0 as i32, FW_SEMIBOLD.0 as i32);
    Fonts {
        title: Font::new(disp, 28.0, sb, false, scale),
        h: Font::new(disp, 15.0, sb, false, scale),
        body: Font::new(ui, 14.0, n, false, scale),
        small: Font::new(ui, 12.0, n, false, scale),
        group: Font::new(ui, 14.0, sb, false, scale),
        icon: Font::new(ic, 16.0, n, true, scale),
        icon_s: Font::new(ic, 12.0, n, true, scale),
        center: Font::new(ui, 13.0, n, true, scale),
        pill: Font::new(ui, 12.5, sb, true, scale),
    }
}

fn apply_frame(h: HWND, dark: bool) {
    let d = BOOL(dark as i32);
    let mica: i32 = 2; // DWMSBT_MAINWINDOW
    let margins = windows::Win32::UI::Controls::MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    // SAFETY: DWM attributes with pointers to local values.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mica as *const i32 as _, 4);
        let _ = windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(h, &margins);
    }
}

// ---------------------------------------------------------------- state and flow

impl App {
    fn item(&self, p: usize, i: usize) -> &Item {
        &self.pages[p].items[i]
    }

    fn searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// Rebuild the row list for the active page or the search results.
    fn rebuild(&mut self) {
        let mut out = Vec::new();
        let mut last = String::new();
        if self.searching() {
            for (p, pg) in self.pages.iter().enumerate() {
                for (i, it) in pg.items.iter().enumerate() {
                    if model::matches(pg, it, &self.search) {
                        if last != pg.title {
                            last = pg.title.to_string();
                            out.push(Entry::Head(last.clone()));
                        }
                        out.push(Entry::Row(p, i));
                    }
                }
            }
        } else {
            let pg = &self.pages[self.page];
            for (i, it) in pg.items.iter().enumerate() {
                if !it.group.is_empty() && it.group != last {
                    last = it.group.to_string();
                    out.push(Entry::Head(last.clone()));
                }
                out.push(Entry::Row(self.page, i));
            }
            if pg.items.iter().any(Item::resettable) {
                out.push(Entry::Reset);
            }
        }
        let mut y = 0.0;
        let mut tops = Vec::with_capacity(out.len());
        for e in &out {
            tops.push(y);
            y += match e {
                Entry::Head(_) => HEAD_H,
                Entry::Row(..) => ROW_H + GAP,
                Entry::Reset => RESET_H,
            };
        }
        self.entries = out;
        self.tops = tops;
        self.total_h = y;
        self.focus = None;
        self.reset_armed = false;
        self.scroll = 0.0;
        self.scroll_to = 0.0;
    }

    /// Make sure the canvas matches the client size.
    fn ensure_canvas(&mut self) {
        let mut rc = RECT::default();
        // SAFETY: the window handle is valid while App lives.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        let ok = self.cv.as_ref().is_some_and(|c| c.w == rc.right.max(1) && c.h == rc.bottom.max(1));
        if !ok {
            self.cv = None;
            self.cv = Canvas::new(rc.right, rc.bottom, self.scale);
        }
    }

    /// Client size in DIP.
    fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        // SAFETY: valid window handle.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        (rc.right as f32 / self.scale, rc.bottom as f32 / self.scale)
    }

    fn view_h(&self) -> f32 {
        (self.size().1 - CONTENT_TOP - 16.0).max(1.0)
    }

    fn max_scroll(&self) -> f32 {
        (self.total_h + 72.0 - self.view_h()).max(0.0)
    }

    fn kick_anim(&mut self) {
        if !aether_core::anim::is_enabled() {
            self.scroll = self.scroll_to;
            self.page_t0 = None;
            return;
        }
        if self.anim_t.is_none() {
            self.anim_t = Some(std::time::Instant::now());
        }
        if !self.anim_boost {
            self.anim_boost = true;
            aether_core::anim::boost_begin();
        }
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_ANIM, aether_core::anim::frame_ms(), None);
        }
    }

    fn stop_anim_boost(&mut self) {
        if self.anim_boost {
            self.anim_boost = false;
            aether_core::anim::boost_end();
        }
    }

    fn scroll_by(&mut self, d: f32) {
        self.scroll_to = (self.scroll_to + d).clamp(0.0, self.max_scroll());
        self.kick_anim();
    }

    /// One scroll & page-transition animation step. Returns false when finished.
    fn anim_step(&mut self) -> bool {
        let now = std::time::Instant::now();
        let dt = self
            .anim_t
            .map(|p| now.duration_since(p).as_secs_f32())
            .unwrap_or(0.008)
            .clamp(0.001, 0.033);
        self.anim_t = Some(now);

        let mut active = false;
        let d = self.scroll_to - self.scroll;
        if d.abs() < 0.35 {
            self.scroll = self.scroll_to;
        } else {
            self.scroll = aether_core::anim::exp_smooth(self.scroll, self.scroll_to, 13.5, dt);
            active = true;
        }
        if let Some(t0) = self.page_t0 {
            if now.duration_since(t0).as_secs_f32() * 1000.0 < 160.0 {
                active = true;
            } else {
                self.page_t0 = None;
            }
        }
        if !active {
            self.stop_anim_boost();
        }
        active
    }

    fn set_page(&mut self, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        let changed = i != self.page || self.searching();
        self.page = i;
        self.search.clear();
        self.caret_on = false;
        if changed {
            self.rebuild();
            self.hot = None;
            self.page_t0 = Some(std::time::Instant::now());
            self.kick_anim();
        }
    }

    fn set_status(&mut self, s: String, ok: bool) {
        self.status = s;
        self.status_ok = ok;
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, 5000, None);
        }
    }

    /// After writing settings.ini: notify the shell and update the app theme if needed.
    fn changed(&mut self, what: &str) {
        if let Some(ap) = self.store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        self.shell_ok = model::notify_shell();
        let msg = if self.shell_ok { format!("{what} · applied") } else { format!("{what} · saved, takes effect when AetherRS is running") };
        self.set_status(msg, true);
        let dark = want_dark(&self.store);
        if dark != self.dark {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark);
        }
    }

    /// Why a row is locked, e.g. "Only applies when Notch is on".
    fn req_reason(&self, it: &Item) -> String {
        let Some(r) = it.req else { return String::new() };
        let dep = self.pages.iter().flat_map(|p| p.items.iter()).find(|d| d.sec == r.sec && d.key == r.key);
        match dep {
            Some(d) => match &d.kind {
                Kind::Choice { opts, .. } => {
                    let label = opts.iter().find(|(v, _)| *v == r.want).map_or(r.want, |(_, l)| *l);
                    format!("Only applies when {}: {}", d.title, label)
                }
                _ => format!("Only applies when {} is {}", d.title, if r.want == "1" { "on" } else { "off" }),
            },
            None => "Not available".into(),
        }
    }

    /// Activate entry `e` (toggle flipped, action run). `opt` = the clicked choice option.
    fn activate(&mut self, e: usize, opt: Option<usize>) {
        let (p, i) = match self.entries.get(e) {
            Some(Entry::Row(p, i)) => (*p, *i),
            Some(Entry::Reset) => return self.reset(),
            _ => return,
        };
        // Ok(Some(text)) = saved; Ok(None) = unchanged; Err((text, ok)) = status only.
        let res: Result<Option<String>, (String, bool)> = {
            let it = self.item(p, i);
            let title = it.title;
            if !self.store.req_ok(it) {
                Err((self.req_reason(it), false))
            } else {
                match &it.kind {
                    Kind::Toggle { .. } | Kind::ListMember { .. } => {
                        let cur = self.store.toggle(it);
                        let on = match opt {
                            Some(100) => true,
                            Some(101) => false,
                            _ => !cur,
                        };
                        if on == cur {
                            Ok(None)
                        } else if self.store.set_toggle(it, on) {
                            if it.sec == "apps" {
                                crate::apps::sync();
                            }
                            Ok(Some(format!("{title} {}", if on { "On" } else { "Off" })))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::LiveToggle(sw) => {
                        let cur = model::live_switch_state(*sw);
                        let next = match opt {
                            Some(100) => true,
                            Some(101) => false,
                            _ => !cur,
                        };
                        if next == cur {
                            Ok(None)
                        } else {
                            Err((model::set_live_switch(*sw, next), true))
                        }
                    }
                    Kind::SmartModule(m) => {
                        let (cur_on, _) = model::module_state(&self.store, *m);
                        match opt {
                            Some(0 | 1) => {
                                let mode = model::ModuleMode::from_index(opt.unwrap_or(0));
                                Err((model::set_module_mode(&self.store, *m, mode), true))
                            }
                            Some(100) => {
                                if cur_on { Ok(None) } else { Err((model::set_module_enabled(&self.store, *m, true), true)) }
                            }
                            Some(101) => {
                                if !cur_on { Ok(None) } else { Err((model::set_module_enabled(&self.store, *m, false), true)) }
                            }
                            _ => Err((model::set_module_enabled(&self.store, *m, !cur_on), true)),
                        }
                    }
                    Kind::SmartPreset => {
                        let cur = model::smart_preset_state(&self.store);
                        let next = opt.unwrap_or((cur + 1) % 3);
                        Err((model::apply_smart_preset(&self.store, next), true))
                    }
                    Kind::Choice { opts, .. } => {
                        let cur = self.store.choice(it);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_choice(it, next) {
                            Ok(Some(format!("{title}: {}", opts[next].1)))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::LiveChoice { id, opts } => {
                        let cur = model::live_choice_state(*id);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        Err((model::set_live_choice(*id, next), true))
                    }
                    Kind::Slider { min, max, unit, .. } => {
                        let cur = self.store.slider(it);
                        let next = opt.map(|v| v as i32).unwrap_or(cur).clamp(*min, *max);
                        if next == cur {
                            Ok(None)
                        } else if self.store.set_slider(it, next) {
                            Ok(Some(format!("{title}: {next}{unit}")))
                        } else {
                            Err((format!("Could not write {}", self.store.ini.display()), false))
                        }
                    }
                    Kind::Action(a) => Err((model::run_action(*a), true)),
                }
            }
        };
        match res {
            Ok(Some(s)) => self.changed(&s),
            Ok(None) => {}
            Err((s, ok)) => {
                self.shell_ok = model::shell_running();
                self.set_status(s, ok);
            }
        }
    }

    /// Reset the page to defaults: the first click asks for confirmation, the second click (<= 4 s) runs it.
    fn reset(&mut self) {
        let pg = &self.pages[self.page];
        let title = pg.title;
        let custom = pg.items.iter().filter(|it| self.store.is_custom(it)).count();
        if custom == 0 {
            self.reset_armed = false;
            self.set_status(format!("{title} already uses the default settings"), true);
            return;
        }
        if !self.reset_armed {
            self.reset_armed = true;
            // SAFETY: timer owned by this window.
            unsafe {
                let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
            }
            return;
        }
        self.reset_armed = false;
        let n = self.store.reset_page(&self.pages[self.page]);
        if self.pages[self.page].id == "apps" {
            crate::apps::sync();
        }
        self.changed(&format!("{n} {title} setting(s) reset to default"));
    }

    fn step_choice(&mut self, e: usize, delta: i32) {
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        match &self.item(p, i).kind {
            Kind::Choice { opts, .. } => {
                let n = opts.len() as i32;
                let cur = self.store.choice(self.item(p, i)) as i32;
                let next = (cur + delta).clamp(0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::LiveChoice { id, opts } => {
                let n = opts.len() as i32;
                let cur = model::live_choice_state(*id) as i32;
                let next = (cur + delta).clamp(0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartModule(m) => {
                let (_, mode) = model::module_state(&self.store, *m);
                let next = (mode.as_index() as i32 + delta).clamp(0, 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartPreset => {
                let cur = model::smart_preset_state(&self.store) as i32;
                let next = (cur + delta).clamp(0, 2) as usize;
                self.activate(e, Some(next));
            }
            Kind::Slider { min, max, .. } => {
                let cur = self.store.slider(self.item(p, i));
                let next = (cur + delta * 5).clamp(*min, *max) as usize;
                self.activate(e, Some(next));
            }
            _ => {}
        }
    }

    fn focusable(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(..)) | Some(Entry::Reset))
    }

    /// Toggle search caret focus and run `T_CARET` only while the search box is actually active.
    fn set_caret(&mut self, on: bool) {
        if self.caret_on == on {
            if on {
                self.caret_vis = true;
            }
            return;
        }
        self.caret_on = on;
        self.caret_vis = on;
        unsafe {
            if on {
                let _ = SetTimer(Some(self.h), T_CARET, 530, None);
            } else {
                let _ = KillTimer(Some(self.h), T_CARET);
            }
        }
    }

    /// Move focus to the next/previous focusable entry.
    fn move_focus(&mut self, down: bool) {
        let n = self.entries.len();
        if n == 0 {
            return;
        }
        self.set_caret(false);
        let mut e = match self.focus {
            None => if down { 0 } else { n - 1 },
            Some(f) if down => (f + 1).min(n - 1),
            Some(f) => f.saturating_sub(1),
        };
        while !self.focusable(e) {
            if down && e + 1 < n {
                e += 1;
            } else if !down && e > 0 {
                e -= 1;
            } else {
                break;
            }
        }
        if self.focusable(e) {
            self.focus = Some(e);
            self.reveal(e);
        }
    }

    /// Scroll so entry `e` is visible.
    fn reveal(&mut self, e: usize) {
        let top = self.tops[e];
        let bottom = top + ROW_H;
        let vh = self.view_h();
        let mut s = self.scroll_to;
        if top < s {
            s = (top - HEAD_H).max(0.0);
        } else if bottom > s + vh {
            s = bottom - vh + 8.0;
        }
        self.scroll_by(s - self.scroll_to);
    }

    fn type_char(&mut self, c: char) {
        self.set_caret(true);
        if self.search.chars().count() < 40 && !(c == ' ' && self.search.is_empty()) {
            self.search.push(c);
            self.rebuild();
        }
    }

    /// Space goes to the search box only while typing a query.
    fn space_types(&self) -> bool {
        self.caret_on && self.searching()
    }

    fn key(&mut self, vk: u16) -> bool {
        // SAFETY: GetKeyState has no side effects.
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let np = self.pages.len();
        self.kb_focus = true;
        match VIRTUAL_KEY(vk) {
            VK_TAB if ctrl => {
                let p = if shift { (self.page + np - 1) % np } else { (self.page + 1) % np };
                self.set_page(p);
            }
            VK_PRIOR if ctrl => self.set_page(self.page.saturating_sub(1)),
            VK_NEXT if ctrl => self.set_page((self.page + 1).min(np - 1)),
            VK_PRIOR => self.scroll_by(-self.view_h() * 0.85),
            VK_NEXT => self.scroll_by(self.view_h() * 0.85),
            VK_DOWN => self.move_focus(true),
            VK_UP => self.move_focus(false),
            VK_TAB => self.move_focus(!shift),
            VK_HOME => {
                self.focus = None;
                self.move_focus(true);
            }
            VK_END => {
                self.focus = None;
                self.move_focus(false);
            }
            VK_LEFT | VK_RIGHT => match self.focus {
                Some(f) if !self.caret_on => self.step_choice(f, if vk == VK_LEFT.0 { -1 } else { 1 }),
                _ => return false,
            },
            VK_SPACE if self.space_types() => return false,
            VK_SPACE | VK_RETURN => match self.focus {
                Some(f) if !self.caret_on => self.activate(f, None),
                _ if self.searching() => self.move_focus(true),
                _ => return false,
            },
            VK_BACK => {
                if self.search.pop().is_none() {
                    return false;
                }
                self.set_caret(true);
                self.rebuild();
            }
            VK_ESCAPE => {
                if self.searching() {
                    self.search.clear();
                    self.set_caret(false);
                    self.rebuild();
                } else if self.caret_on {
                    self.set_caret(false);
                } else {
                    // SAFETY: window owned by this thread.
                    unsafe {
                        let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            _ if ctrl && vk == b'F' as u16 => {
                self.search.clear();
                self.rebuild();
                self.set_caret(true);
            }
            _ => return false,
        }
        true
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        // Choice options are registered after their row, so search from the end.
        self.hits.borrow().iter().rev().find(|(_, r)| inside(r, x, y)).map(|(h, _)| *h)
    }

    fn click(&mut self, x: f32, y: f32) {
        self.kb_focus = false;
        let h = self.hit(x, y);
        if h != Some(Hit::Search) {
            self.set_caret(false);
        }
        match h {
            Some(Hit::Nav(i)) => self.set_page(i),
            Some(Hit::Search) => {
                self.set_caret(true);
            }
            Some(Hit::Opt(e, o)) => {
                self.focus = Some(e);
                self.activate(e, Some(o));
            }
            Some(Hit::Slider(e, l, r)) => {
                self.focus = Some(e);
                self.drag_slider = Some((e, l, r));
                self.apply_slider_x(e, l, r, x);
                // SAFETY: capture mouse while dragging slider.
                unsafe { let _ = SetCapture(self.h); }
            }
            Some(Hit::Row(e)) => {
                self.focus = Some(e);
                let is_choice_only = matches!(
                    self.entries.get(e),
                    Some(Entry::Row(p, i)) if matches!(self.item(*p, *i).kind, Kind::Choice { .. } | Kind::LiveChoice { .. } | Kind::SmartPreset | Kind::Slider { .. })
                );
                if !is_choice_only {
                    self.activate(e, None);
                }
            }
            Some(Hit::Reset) => self.reset(),
            None => {}
        }
    }

    fn apply_slider_x(&mut self, e: usize, l: f32, r: f32, x: f32) {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return };
        let t = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
        let val = (min as f32 + t * (max - min) as f32).round() as i32;
        self.activate(e, Some(val.clamp(min, max) as usize));
    }

    /// Hand cursor only over clickable elements.
    fn hot_clickable(&self) -> bool {
        match self.hot {
            Some(Hit::Row(e)) => matches!(
                self.entries.get(e),
                Some(Entry::Row(p, i)) if !matches!(self.item(*p, *i).kind, Kind::Choice { .. } | Kind::LiveChoice { .. } | Kind::SmartPreset | Kind::Slider { .. }) && self.store.req_ok(self.item(*p, *i))
            ),
            Some(Hit::Search) | None => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- drawing

impl App {
    fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.fill(r, rad, c);
        }
    }

    fn stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.stroke(r, rad, c, w);
        }
    }

    fn circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.circle(cx, cy, rad, c);
        }
    }

    fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.line(x0, y0, x1, y1, c, w);
        }
    }

    fn text(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.text(s, f, r, c);
        }
    }

    fn text_w(&self, s: &str, f: &Font) -> f32 {
        self.cv.as_ref().map_or(s.chars().count() as f32 * 7.0, |cv| cv.text_w(s, f))
    }

    fn push_hit(&self, h: Hit, r: D2D_RECT_F) {
        self.hits.borrow_mut().push((h, r));
    }

    fn paint(&mut self, to: HDC) {
        self.ensure_canvas();
        let (w, h) = self.size();
        self.hits.borrow_mut().clear();
        let Some(cv) = &self.cv else { return };
        cv.set_mica(true);
        cv.set_clip(None);
        cv.fill_clear(self.pal.bg);
        // Subtle elevated sidebar pane + crisp hairline divider
        let nav_tint = if self.dark {
            D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.16 }
        } else {
            D2D1_COLOR_F { r: 0.06, g: 0.09, b: 0.16, a: 0.025 }
        };
        cv.fill(rf(0.0, 0.0, NAV_W, h), 0.0, nav_tint);
        cv.line(NAV_W, 0.0, NAV_W, h, self.pal.line, 1.0);
        self.draw_nav(h);
        self.draw_content(w, h);
        self.draw_status(w, h);
        if let Some(cv) = &self.cv {
            cv.blit(to);
        }
    }

    /// The AetherRS logo at `dip` size for the current DPI, loaded from the exe's icon resource at that exact
    /// pixel size (sharp at every scale) and kept until the scale changes.
    fn logo_icon(&self, dip: f32) -> HICON {
        let px = (dip * self.scale).round() as i32;
        let (have, icon) = self.logo.get();
        if have == px && !icon.0.is_null() {
            return icon;
        }
        // SAFETY: the old icon was loaded below and is not used after this; the new one comes from our own
        // module's resource 1.
        let new = unsafe {
            if !icon.0.is_null() {
                let _ = DestroyIcon(icon);
            }
            let Ok(hinst) = GetModuleHandleW(None) else {
                self.logo.set((0, HICON::default()));
                return HICON::default();
            };
            LoadImageW(Some(hinst.into()), PCWSTR(1 as _), IMAGE_ICON, px, px, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        };
        self.logo.set((px, new));
        new
    }

    fn draw_nav(&self, h: f32) {
        let p = self.pal;
        // AetherRS logo (app icon resource 1); the accent "A" square only if it cannot be loaded.
        let logo = self.logo_icon(22.0);
        match (&self.cv, logo.0.is_null()) {
            (Some(cv), false) => cv.icon(logo, 24.0, 22.0, 22.0),
            _ => {
                self.fill(rf(24.0, 22.0, 46.0, 44.0), 6.0, p.accent);
                self.text("A", &self.fonts.center, rf(24.0, 22.0, 46.0, 44.0), p.on_accent);
            }
        }
        self.text("AetherRS", &self.fonts.h, rf(56.0, 20.0, NAV_W, 46.0), p.text);

        // Search box.
        let sr = rf(16.0, 62.0, NAV_W - 16.0, 96.0);
        let s_hot = self.hot == Some(Hit::Search);
        self.fill(sr, 8.0, p.field);
        self.stroke(sr, 8.0, if self.caret_on || self.searching() { p.accent } else if s_hot { p.faint } else { p.line }, 1.0);
        self.text("\u{E721}", &self.fonts.icon_s, rf(sr.right - 34.0, sr.top, sr.right - 8.0, sr.bottom), p.sub);
        let tx = rf(sr.left + 12.0, sr.top, sr.right - 36.0, sr.bottom);
        if self.search.is_empty() {
            self.text("Search settings...", &self.fonts.body, tx, p.faint);
        } else {
            self.text(&self.search, &self.fonts.body, tx, p.text);
        }
        if self.caret_on && self.caret_vis {
            let cx = tx.left + if self.search.is_empty() { 0.0 } else { self.text_w(&self.search, &self.fonts.body) } + 1.0;
            self.line(cx, sr.top + 9.0, cx, sr.bottom - 9.0, p.text, 1.0);
        }
        self.push_hit(Hit::Search, sr);

        // Pages (dynamically compact spacing if window height is tight so every page stays visible).
        let mut y = 110.0;
        let step = ((h - 166.0) / self.pages.len().max(1) as f32).clamp(28.0, 42.0);
        let row_h = (step - 4.0).max(24.0);
        for (i, pg) in self.pages.iter().enumerate() {
            let r = rf(12.0, y, NAV_W - 12.0, y + row_h);
            let sel = i == self.page && !self.searching();
            let hot = self.hot == Some(Hit::Nav(i));
            if sel || hot {
                self.fill(r, 8.0, if sel { p.nav_sel } else { alpha(p.nav_sel, 0.55) });
            }
            if sel {
                let py = (row_h - 18.0).max(4.0) * 0.5;
                self.fill(rf(14.0, y + py, 17.5, y + row_h - py), 2.0, p.accent);
            }
            self.text(&pg.icon.to_string(), &self.fonts.icon, rf(26.0, y, 52.0, y + row_h), if sel { p.accent } else { p.sub });
            self.text(pg.title, &self.fonts.body, rf(58.0, y, NAV_W - 18.0, y + row_h), if sel { p.text } else { p.sub });
            self.push_hit(Hit::Nav(i), r);
            y += step;
        }

        // Shell status pill at bottom of navigation.
        let fy = h - 46.0;
        let pill_r = rf(14.0, fy, NAV_W - 14.0, fy + 32.0);
        self.fill(pill_r, 8.0, p.card);
        self.stroke(pill_r, 8.0, p.line, 1.0);
        self.circle(28.0, fy + 16.0, 4.0, if self.shell_ok { p.ok } else { p.faint });
        let s = if self.shell_ok { "AetherRS v0.4.2 · Active" } else { "AetherRS v0.4.2 · Standby" };
        self.text(s, &self.fonts.small, rf(40.0, fy, NAV_W - 20.0, fy + 32.0), p.sub);
    }

    fn draw_content(&self, w: f32, h: f32) {
        let p = self.pal;
        let avail = (w - NAV_W - 56.0).max(260.0);
        let col_w = avail.min(980.0);
        let x0 = NAV_W + 28.0 + ((avail - col_w) * 0.5).max(0.0);
        let x1 = x0 + col_w;
        let (title, sub) = if self.searching() {
            let n = self.entries.iter().filter(|e| matches!(e, Entry::Row(..))).count();
            let sub = if n == 0 {
                format!("No settings match \"{}\"", self.search.trim())
            } else {
                format!("{n} setting(s) match \"{}\" · Esc to go back", self.search.trim())
            };
            ("Search results".to_string(), sub)
        } else {
            let pg = &self.pages[self.page];
            (pg.title.to_string(), pg.subtitle.to_string())
        };
        self.text(&title, &self.fonts.title, rf(x0, 22.0, x1, 62.0), p.text);
        self.text(&sub, &self.fonts.body, rf(x0, 64.0, x1, 88.0), p.sub);

        let page_slide = if let Some(t0) = self.page_t0 {
            let p = (t0.elapsed().as_secs_f32() * 1000.0 / 160.0).clamp(0.0, 1.0);
            (1.0 - aether_core::anim::ease_out_cubic(p)) * 14.0
        } else {
            0.0
        };
        let Some(cv) = &self.cv else { return };
        cv.set_clip(Some(rf(x0 - 4.0, CONTENT_TOP - 6.0, w, h)));
        for (e, entry) in self.entries.iter().enumerate() {
            let y = CONTENT_TOP + self.tops[e] - self.scroll + page_slide;
            if y > h || y + ROW_H < CONTENT_TOP - 8.0 {
                continue;
            }
            match entry {
                Entry::Head(t) => self.text(t, &self.fonts.group, rf(x0 + 2.0, y + 12.0, x1, y + HEAD_H - 4.0), p.text),
                Entry::Row(pi, ii) => self.draw_row(e, *pi, *ii, x0, x1, y),
                Entry::Reset => self.draw_reset(x0, x1, y),
            }
        }
        cv.set_clip(None);

        // Thin scrollbar when the content is taller than the view.
        let ms = self.max_scroll();
        if ms > 0.0 {
            let vh = self.view_h();
            let track = vh - 8.0;
            let thumb = (track * vh / (vh + ms)).max(32.0);
            let ty = CONTENT_TOP + (track - thumb) * (self.scroll / ms);
            self.fill(rf(w - 14.0, ty, w - 10.0, ty + thumb), 2.0, alpha(p.faint, 0.7));
        }
    }

    fn draw_row(&self, e: usize, pi: usize, ii: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let it = self.item(pi, ii);
        let enabled = self.store.req_ok(it);
        let r = rf(x0, y, x1, y + ROW_H);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) if j == e);
        self.fill(r, 10.0, if hot { p.card_hot } else { p.card });
        self.stroke(rf(x0 + 0.5, y + 0.5, x1 - 0.5, y + ROW_H - 0.5), 10.0, p.line, 1.0);
        if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 - 2.0, y - 2.0, x1 + 2.0, y + ROW_H + 2.0), 12.0, p.accent, 2.0);
        }
        self.push_hit(Hit::Row(e), r);

        // "Changed from default" marker.
        if enabled && self.store.is_custom(it) {
            self.circle(x0 + 10.0, y + 24.0, 3.0, p.accent);
        }
        let ctrl_w: f32 = match &it.kind {
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
                opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.center) + 20.0).sum::<f32>() + 8.0
            }
            Kind::SmartPreset => {
                ["Max RAM Saver", "Side by Side", "Windows 11 Only"]
                    .iter()
                    .map(|l| self.text_w(l, &self.fonts.center) + 22.0)
                    .sum::<f32>()
                    + 8.0
            }
            Kind::SmartModule(_) => {
                let pill_w = self.text_w("AetherRS only", &self.fonts.center)
                    + self.text_w("Side by Side", &self.fonts.center)
                    + 44.0;
                pill_w + 12.0 + 90.0
            }
            Kind::Slider { .. } => 216.0,
            Kind::Action(_) => 120.0,
            _ => 104.0,
        };
        let tx1 = (x1 - 24.0 - ctrl_w - 14.0).max(x0 + 140.0);
        let (tc, dc) = if enabled { (p.text, p.sub) } else { (p.faint, p.faint) };
        let desc = if enabled { it.desc.to_string() } else { self.req_reason(it) };
        let ty = if self.searching() { y + 6.0 } else { y + 13.0 };
        self.text(it.title, &self.fonts.body, rf(x0 + 20.0, ty, tx1, ty + 22.0), tc);
        self.text(&desc, &self.fonts.small, rf(x0 + 20.0, ty + 22.0, tx1, ty + 42.0), dc);
        if self.searching() {
            // Row location in search results.
            let loc = format!("{} › {}", self.pages[pi].title, if it.group.is_empty() { self.pages[pi].subtitle } else { it.group });
            self.text(&loc, &self.fonts.small, rf(x0 + 20.0, ty + 40.0, tx1, ty + 58.0), alpha(p.accent, 0.9));
        }

        let cy = y + ROW_H / 2.0;
        let right = x1 - 20.0;
        let draw_on_off = |on: bool, sw_enabled: bool, r_edge: f32| {
            // Modern Windows 11 Fluent pill toggle switch + crisp On/Off status label
            let (sw_w, sw_h) = (44.0, 22.0);
            let sw_r = rf(r_edge - sw_w, cy - sw_h / 2.0, r_edge, cy + sw_h / 2.0);
            let lbl_r = rf(sw_r.left - 36.0, cy - 12.0, sw_r.left - 6.0, cy + 12.0);
            let hit_r = rf(lbl_r.left, cy - 16.0, sw_r.right, cy + 16.0);
            let sw_hot = sw_enabled && matches!(self.hot, Some(Hit::Opt(j, 100 | 101)) if j == e);

            let track_col = if on {
                if sw_enabled { p.accent } else { alpha(p.faint, 0.45) }
            } else if sw_hot {
                p.card_hot
            } else {
                p.field
            };
            self.fill(sw_r, sw_h * 0.5, track_col);
            if !on {
                self.stroke(sw_r, sw_h * 0.5, if sw_hot { p.sub } else { p.faint }, 1.2);
            }
            let knob_r = if sw_hot { 7.2 } else { 6.4 };
            let kx = if on { sw_r.right - sw_h * 0.5 } else { sw_r.left + sw_h * 0.5 };
            let knob_col = if on { p.on_accent } else if sw_enabled { p.text } else { p.faint };
            self.circle(kx, cy, knob_r, knob_col);

            let st_txt = if on { "On" } else { "Off" };
            let st_col = if !sw_enabled { p.faint } else if on { p.text } else { p.sub };
            self.text(st_txt, &self.fonts.small, lbl_r, st_col);

            if sw_enabled {
                self.push_hit(Hit::Opt(e, if on { 101 } else { 100 }), hit_r);
            }
        };
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => {
                draw_on_off(self.store.toggle(it), enabled, right);
            }
            Kind::LiveToggle(sw) => {
                draw_on_off(model::live_switch_state(*sw), enabled, right);
            }
            Kind::SmartModule(m) => {
                let (on, mode) = model::module_state(&self.store, *m);
                draw_on_off(on, enabled, right);

                // Left of the On/Off pill: compact segmented mode pill [ AetherRS only | Side by Side ]
                let labels = ["AetherRS only", "Side by Side"];
                let widths: [f32; 2] = [
                    self.text_w(labels[0], &self.fonts.center) + 18.0,
                    self.text_w(labels[1], &self.fonts.center) + 18.0,
                ];
                let total = widths[0] + widths[1] + 8.0;
                let pill_right = right - 98.0;
                let mut x = pill_right - total;
                let box_r = rf(x, cy - 15.0, pill_right, cy + 15.0);
                self.fill(box_r, 6.0, p.field);
                self.stroke(box_r, 6.0, alpha(p.line, if on { 0.85 } else { 0.45 }), 1.0);
                x += 4.0;
                let cur = mode.as_index();
                for (o, label) in labels.iter().enumerate() {
                    let orc = rf(x, cy - 11.5, x + widths[o], cy + 11.5);
                    let sel = o == cur;
                    if sel {
                        let bg = if enabled && on { p.accent } else { alpha(p.faint, 0.45) };
                        self.fill(orc, 4.0, bg);
                    } else if enabled && self.hot == Some(Hit::Opt(e, o)) {
                        self.fill(orc, 4.0, p.card_hot);
                    }
                    let c = if sel {
                        if enabled && on { p.on_accent } else { p.text }
                    } else if on {
                        tc
                    } else {
                        p.faint
                    };
                    self.text(label, &self.fonts.center, orc, c);
                    if enabled {
                        self.push_hit(Hit::Opt(e, o), orc);
                    }
                    x += widths[o];
                }
            }
            Kind::SmartPreset => {
                let opts = ["Max RAM Saver", "Side by Side", "Windows 11 Only"];
                let cur = model::smart_preset_state(&self.store);
                let widths: Vec<f32> = opts.iter().map(|l| self.text_w(l, &self.fonts.center) + 22.0).collect();
                let total: f32 = widths.iter().sum::<f32>() + 8.0;
                let mut x = right - total;
                let box_r = rf(x, cy - 17.0, right, cy + 17.0);
                self.fill(box_r, 6.0, p.field);
                self.stroke(box_r, 6.0, alpha(p.line, 0.8), 1.0);
                x += 4.0;
                for (o, label) in opts.iter().enumerate() {
                    let orc = rf(x, cy - 13.0, x + widths[o], cy + 13.0);
                    let sel = o == cur;
                    if sel {
                        self.fill(orc, 4.0, if enabled { p.accent } else { p.faint });
                    } else if enabled && self.hot == Some(Hit::Opt(e, o)) {
                        self.fill(orc, 4.0, p.card_hot);
                    }
                    let c = if sel { if enabled { p.on_accent } else { p.bg } } else { tc };
                    self.text(label, &self.fonts.center, orc, c);
                    if enabled {
                        self.push_hit(Hit::Opt(e, o), orc);
                    }
                    x += widths[o];
                }
            }
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
                let cur = match &it.kind {
                    Kind::LiveChoice { id, .. } => model::live_choice_state(*id),
                    _ => self.store.choice(it),
                };
                let pad = if opts.len() >= 5 { 18.0 } else { 24.0 };
                let widths: Vec<f32> = opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.center) + pad).collect();
                let total: f32 = widths.iter().sum::<f32>() + 8.0;
                let mut x = right - total;
                let box_r = rf(x, cy - 17.0, right, cy + 17.0);
                self.fill(box_r, 6.0, p.field);
                self.stroke(box_r, 6.0, alpha(p.line, 0.8), 1.0);
                x += 4.0;
                for (o, (_, label)) in opts.iter().enumerate() {
                    let orc = rf(x, cy - 13.0, x + widths[o], cy + 13.0);
                    let sel = o == cur;
                    if sel {
                        self.fill(orc, 4.0, if enabled { p.accent } else { p.faint });
                    } else if enabled && self.hot == Some(Hit::Opt(e, o)) {
                        self.fill(orc, 4.0, p.card_hot);
                    }
                    let c = if sel { if enabled { p.on_accent } else { p.bg } } else { tc };
                    self.text(label, &self.fonts.center, orc, c);
                    if enabled {
                        self.push_hit(Hit::Opt(e, o), orc);
                    }
                    x += widths[o];
                }
            }
            Kind::Slider { min, max, unit, .. } => {
                let val = self.store.slider(it);
                let frac = ((val - *min) as f32 / (*max - *min).max(1) as f32).clamp(0.0, 1.0);
                let lbl_w = 46.0;
                let track_r = right - lbl_w - 8.0;
                let track_l = track_r - 156.0;
                let kx = track_l + (track_r - track_l) * frac;
                let track_bg = rf(track_l, cy - 3.0, track_r, cy + 3.0);
                let track_fg = rf(track_l, cy - 3.0, kx.max(track_l + 4.0), cy + 3.0);
                self.fill(track_bg, 3.0, p.field);
                self.fill(track_fg, 3.0, if enabled { p.accent } else { alpha(p.faint, 0.45) });
                let is_hot = enabled
                    && (matches!(self.hot, Some(Hit::Slider(j, _, _)) if j == e)
                        || matches!(self.drag_slider, Some((j, _, _)) if j == e));
                let kr = if is_hot { 9.0 } else { 7.5 };
                self.circle(kx, cy, kr, if enabled { p.accent } else { p.faint });
                self.circle(kx, cy, kr * 0.48, if enabled { p.on_accent } else { p.bg });
                let vtxt = format!("{val}{unit}");
                self.text(&vtxt, &self.fonts.center, rf(right - lbl_w, cy - 12.0, right, cy + 12.0), tc);
                if enabled {
                    self.push_hit(Hit::Slider(e, track_l, track_r), rf(track_l - 10.0, cy - 16.0, track_r + 10.0, cy + 16.0));
                }
            }
            Kind::Action(a) => {
                let (label, glyph) = match a {
                    model::Act::CheckUpdates => ("Check", '\u{E895}'),
                    model::Act::ExportBackup => ("Export", '\u{E74E}'),
                    model::Act::ImportBackup => ("Import", '\u{E8E5}'),
                    model::Act::ClearRunHistory => ("Clear", '\u{E74D}'),
                    model::Act::ShowDisplayInfo => ("Inspect", '\u{E7F4}'),
                    model::Act::ToggleMasterMute => ("Toggle", '\u{E767}'),
                    model::Act::ToggleRadio(_) => ("Toggle", '\u{E701}'),
                    model::Act::ShowPowerStatus => ("Inspect", '\u{E83F}'),
                    model::Act::SetPowerPlan(_) => ("Apply", '\u{E73E}'),
                    model::Act::ShowSystemMode => ("Check", '\u{E9D9}'),
                    model::Act::GovApplyNow => ("Run now", '\u{E945}'),
                    model::Act::GovRestore => ("Restore", '\u{E777}'),
                    model::Act::CalSignInGoogle => ("Google", '\u{E77B}'),
                    model::Act::CalSignInMicrosoft => ("Outlook", '\u{E77B}'),
                    model::Act::OpenCalendarOAuth => ("Client ID", '\u{E8D7}'),
                    model::Act::CalSignOut => ("Sign out", '\u{F3B1}'),
                    model::Act::OpenCalendarFeeds => ("Feeds", '\u{E787}'),
                    model::Act::SyncCalendars => ("Sync now", '\u{E895}'),
                    model::Act::EditDesktopWidgets => ("Edit", '\u{E70F}'),
                    model::Act::OpenWidgetsIni => ("Edit INI", '\u{E70F}'),
                    model::Act::ApplyWidgetPreset(_) => ("Apply", '\u{E73E}'),
                    model::Act::ChooseWallpaper => ("Browse", '\u{EB9F}'),
                    model::Act::ChooseSlideshowFolder => ("Folder", '\u{E8B7}'),
                    model::Act::NextBackground => ("Next", '\u{E893}'),
                    _ => ("Open", '\u{E8A7}'),
                };
                let br = rf(right - 112.0, cy - 16.0, right, cy + 16.0);
                self.fill(br, 6.0, if hot { p.nav_sel } else { p.field });
                self.stroke(br, 6.0, p.line, 1.0);
                self.text(&glyph.to_string(), &self.fonts.icon_s, rf(br.left + 10.0, br.top, br.left + 30.0, br.bottom), p.text);
                self.text(label, &self.fonts.center, rf(br.left + 24.0, br.top, br.right - 6.0, br.bottom), p.text);
            }
        }
    }

    fn draw_reset(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let label = if self.reset_armed { "Click again to reset this page to defaults" } else { "Reset this page to defaults" };
        let wtxt = self.text_w(label, &self.fonts.body) + 48.0;
        let r = rf(x0, y + 14.0, (x0 + wtxt).min(x1), y + 46.0);
        let hot = self.hot == Some(Hit::Reset);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Reset);
        if hot || self.reset_armed || focused {
            self.fill(r, 6.0, if self.reset_armed { alpha(p.bad, 0.15) } else { p.card_hot });
        }
        if focused {
            self.stroke(r, 6.0, p.text, 2.0);
        }
        let c = if self.reset_armed { p.bad } else { p.accent };
        self.text("\u{E777}", &self.fonts.icon_s, rf(r.left + 8.0, r.top, r.left + 30.0, r.bottom), c);
        self.text(label, &self.fonts.body, rf(r.left + 36.0, r.top, r.right, r.bottom), c);
        self.push_hit(Hit::Reset, r);
    }

    /// Status pill in the bottom right corner.
    fn draw_status(&self, w: f32, h: f32) {
        if self.status.is_empty() {
            return;
        }
        let p = self.pal;
        let tw = self.text_w(&self.status, &self.fonts.small).min(w - NAV_W - 120.0);
        let r = rf(w - tw - 76.0, h - 54.0, w - 28.0, h - 18.0);
        self.fill(rf(r.left, r.top + 2.0, r.right, r.bottom + 2.0), 18.0, alpha(rgb(0, 0, 0), 0.18));
        self.fill(r, 18.0, p.card);
        self.stroke(r, 18.0, p.line, 1.0);
        let (glyph, c) = if self.status_ok { ('\u{E73E}', p.ok) } else { ('\u{E7BA}', p.bad) };
        self.text(&glyph.to_string(), &self.fonts.icon_s, rf(r.left + 12.0, r.top, r.left + 34.0, r.bottom), c);
        self.text(&self.status, &self.fonts.small, rf(r.left + 38.0, r.top, r.right - 12.0, r.bottom), p.text);
    }
}

// ---------------------------------------------------------------- window

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    // try_borrow_mut: ShellExecute can pump messages while App is borrowed; those messages are skipped.
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn redraw(h: HWND) {
    // SAFETY: valid window handle.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn mouse_xy(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

/// Save the window position and the last page.
fn save_window(h: HWND, page: &str) {
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: struktur lokal.
    if unsafe { GetWindowPlacement(h, &mut wp) }.is_ok() {
        let r = wp.rcNormalPosition;
        let max = (wp.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_RECT, &format!("{},{},{},{},{}", r.left, r.top, r.right, r.bottom, max));
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_PAGE, page);
}

/// Restore the saved position if it is still on a monitor. Returns false when there is none.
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
        SetWindowPlacement(h, &wp).is_ok()
    }
}

fn trim_self() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    // SAFETY: compacting freed process heap segments returns memory cleanly without spiking Memory Compression.
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with_app(|a| a.paint(dc));
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            let minimized = wp.0 as u32 == SIZE_MINIMIZED;
            with_app(|a| {
                if minimized {
                    // Minimized: release the pixel buffer; recreated when shown again.
                    a.cv = None;
                }
                let ms = a.max_scroll();
                a.scroll = a.scroll.clamp(0.0, ms);
                a.scroll_to = a.scroll_to.clamp(0.0, ms);
            });
            if minimized {
                let _ = KillTimer(Some(h), T_LIVE);
                trim_self();
            } else {
                let _ = SetTimer(Some(h), T_LIVE, 2000, None);
                redraw(h);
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
        WM_MOUSEMOVE => {
            let changed = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                if let Some((e, l, r)) = a.drag_slider {
                    a.apply_slider_x(e, l, r, x);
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
        WM_LBUTTONUP => {
            let was = with_app(|a| a.drag_slider.take().is_some()).unwrap_or(false);
            if was {
                let _ = ReleaseCapture();
                redraw(h);
            }
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            with_app(|a| a.hot = None);
            redraw(h);
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let (hand, beam) = with_app(|a| (a.hot_clickable(), a.hot == Some(Hit::Search))).unwrap_or((false, false));
            let cur = if hand { IDC_HAND } else if beam { IDC_IBEAM } else { IDC_ARROW };
            let _ = SetCursor(LoadCursorW(None, cur).ok());
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.click(x, y);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            with_app(|a| {
                a.scroll_by(-delta / 120.0 * 96.0);
                let _ = a.anim_step();
            });
            redraw(h);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if with_app(|a| a.key(wp.0 as u16)).unwrap_or(false) {
                redraw(h);
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_CHAR => {
            // Type anywhere to search (control characters are handled by WM_KEYDOWN).
            let c = char::from_u32(wp.0 as u32).unwrap_or('\0');
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let space_ok = c != ' ' || with_app(|a| a.space_types()).unwrap_or(false);
            if !c.is_control() && !ctrl && space_ok {
                with_app(|a| a.type_char(c));
                redraw(h);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                T_STATUS => {
                    let _ = KillTimer(Some(h), T_STATUS);
                    with_app(|a| a.status.clear());
                }
                T_ANIM => {
                    if !with_app(|a| a.anim_step()).unwrap_or(false) {
                        let _ = KillTimer(Some(h), T_ANIM);
                        with_app(|a| a.anim_t = None);
                    }
                    redraw(h);
                    let _ = windows::Win32::Graphics::Gdi::UpdateWindow(h);
                    return LRESULT(0);
                }
                T_CARET => {
                    // Only redraw when the text cursor is actually visible.
                    if !with_app(|a| {
                        a.caret_vis = !a.caret_vis;
                        a.caret_on
                    })
                    .unwrap_or(false)
                    {
                        return LRESULT(0);
                    }
                }
                T_ARM => {
                    let _ = KillTimer(Some(h), T_ARM);
                    with_app(|a| a.reset_armed = false);
                }
                T_TRIM => {
                    let _ = KillTimer(Some(h), T_TRIM);
                    trim_self();
                    return LRESULT(0);
                }
                T_LIVE => {
                    let changed = with_app(|a| {
                        let pid = a.pages[a.page].id;
                        if pid != "home" && pid != "performance" && !a.searching() {
                            return false;
                        }
                        let sig = model::live_status_signature();
                        if sig != a.live_sig {
                            a.live_sig = sig;
                            a.shell_ok = sig.0;
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                    if !changed {
                        return LRESULT(0);
                    }
                }
                _ => {}
            }
            redraw(h);
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = &*(lp.0 as *const COPYDATASTRUCT);
            if cds.dwData == COPY_PAGE && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                let id = String::from_utf16_lossy(units);
                with_app(|a| {
                    if let Some(i) = a.pages.iter().position(|p| p.id.eq_ignore_ascii_case(id.trim())) {
                        a.set_page(i);
                    }
                });
                redraw(h);
            }
            LRESULT(1)
        }
        WM_SETTINGCHANGE | 0x0320 /* WM_DWMCOLORIZATIONCOLORCHANGED */ => {
            with_app(|a| {
                a.dark = want_dark(&a.store);
                a.pal = palette(a.dark);
                apply_frame(a.h, a.dark);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wp.0 & 0xFFFF) != 0;
            with_app(|a| {
                // Back to the window: refresh INI cache and live shell/explorer/startup/governor status.
                a.store.clear_cache();
                let sig = model::live_status_signature();
                a.live_sig = sig;
                a.shell_ok = sig.0;
                if !active {
                    a.set_caret(false);
                }
            });
            if active {
                let _ = KillTimer(Some(h), T_TRIM);
                let _ = SetTimer(Some(h), T_LIVE, 2000, None);
            } else {
                let _ = KillTimer(Some(h), T_LIVE);
                let _ = SetTimer(Some(h), T_TRIM, 3000, None);
            }
            redraw(h);
            DefWindowProcW(h, m, wp, lp)
        }
        WM_GETMINMAXINFO => {
            let mi = &mut *(lp.0 as *mut MINMAXINFO);
            let s = GetDpiForWindow(h).max(96) as i32;
            mi.ptMinTrackSize.x = 880 * s / 96;
            mi.ptMinTrackSize.y = 520 * s / 96;
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(id) = with_app(|a| a.pages[a.page].id) {
                save_window(h, id);
            }
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Send `--page` to the already open instance, then activate its window.
fn forward_to(prev: HWND, page: Option<&str>) {
    // SAFETY: COPYDATA data lives for the duration of SendMessageW.
    unsafe {
        if let Some(id) = page {
            let u: Vec<u16> = id.encode_utf16().collect();
            let cds = COPYDATASTRUCT { dwData: COPY_PAGE, cbData: (u.len() * 2) as u32, lpData: u.as_ptr() as _ };
            let _ = SendMessageW(prev, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
        }
        if IsIconic(prev).as_bool() {
            let _ = ShowWindow(prev, SW_RESTORE);
        }
        let _ = SetForegroundWindow(prev);
    }
}

/// Entry point. `--page=<id>` opens a specific page (appearance, dock, notch, input, search, files, system).
pub fn run() -> i32 {
    let _ = crate::log::cleanup_prev_binaries();
    let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
    let isolated = std::env::args().any(|a| a == "--no-single-instance");
    // SAFETY: standard Win32 process and window initialization.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if !isolated {
            if let Ok(prev) = FindWindowW(CLASS, PCWSTR::null()) {
                if !prev.0.is_null() {
                    forward_to(prev, want.as_deref());
                    return 0;
                }
            }
        }
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        // AetherRS logo, each size loaded from the icon resource so the title bar and taskbar stay sharp.
        let load = |m: SYSTEM_METRICS_INDEX| {
            let s = GetSystemMetrics(m);
            LoadImageW(Some(hinst.into()), PCWSTR(1 as _), IMAGE_ICON, s, s, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: load(SM_CXICON),
            hIconSm: load(SM_CXSMICON),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("AetherRS"),
            WS_OVERLAPPEDWINDOW,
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
        let fonts = make_fonts(scale);
        let store = Store::new();
        if let Some(ap) = store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        let dark = want_dark(&store);
        let pages = model::pages();
        let wanted = want.or_else(|| crate::reg::get_string(crate::reg::OUR_KEY, REG_PAGE));
        let page = wanted.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(id.trim()))).unwrap_or(0);
        apply_frame(h, dark);
        APP.with(|a| {
            let mut app = App {
                h,
                store,
                pages,
                page,
                search: String::new(),
                caret_on: false,
                caret_vis: true,
                entries: Vec::new(),
                tops: Vec::new(),
                total_h: 0.0,
                scroll: 0.0,
                scroll_to: 0.0,
                anim_t: None,
                page_t0: None,
                anim_boost: false,
                focus: None,
                kb_focus: false,
                hot: None,
                drag_slider: None,
                status: String::new(),
                status_ok: true,
                reset_armed: false,
                shell_ok: model::shell_running(),
                live_sig: model::live_status_signature(),
                dark,
                scale,
                pal: palette(dark),
                cv: None,
                fonts,
                hits: RefCell::new(Vec::new()),
                logo: std::cell::Cell::new((0, HICON::default())),
            };
            app.rebuild();
            *a.borrow_mut() = Some(app);
        });
        // T_CARET is started on demand by App::set_caret(true) so idle CPU stays ~0%.
        let _ = SetTimer(Some(h), T_LIVE, 2000, None);
        if !restore_window(h) {
            // Initial size 1080x740 DIP centered in the work area.
            let (ww, wh) = ((1080.0 * scale) as i32, (740.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            let _ = ShowWindow(h, SW_SHOWNORMAL);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| a.borrow_mut().take());
        0
    }
}

