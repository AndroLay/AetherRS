//! AetherRS Settings window: navigation + search on the left, grouped settings cards on the right,
//! drawn with Direct2D/DirectWrite. Changes are saved to settings.ini immediately and the shell is asked to reload.

use super::canvas::{Canvas, Font};
use super::model::{self, Item, Kind, Look, ModuleId, Page, Store};
use std::cell::RefCell;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Dwm::{DwmGetColorizationColor, DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, MonitorFromRect, FW_NORMAL, FW_SEMIBOLD, HDC, MONITOR_DEFAULTTONULL, PAINTSTRUCT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("AetherRSSettings");
const NAV_W: f32 = 268.0;
const ROW_H: f32 = 64.0;
const HEAD_H: f32 = 46.0;
const RESET_H: f32 = 64.0;
const HERO_H: f32 = 96.0;
const LINKS_H: f32 = 60.0;
const MODES_H: f32 = 112.0;
const TILE_H: f32 = 84.0;
const DROP_ROW: f32 = 36.0;
const SECTION_GAP: f32 = 10.0;
const CONTENT_TOP: f32 = 96.0;
const TOGGLE_MS: f32 = 150.0;
const DROP_MS: f32 = 130.0;
const VERSION: &str = concat!("version ", env!("CARGO_PKG_VERSION"));
/// How an AetherRS module lives next to its Windows counterpart (index = `ModuleMode::as_index`).
const MODE_LABELS: [&str; 2] = ["Replaces Windows", "Side by side"];
/// Home shortcuts: page id and label.
const LINKS: [(&str, &str); 4] = [("appearance", "Theme"), ("dock", "Taskbar"), ("widgets", "Widgets"), ("apps", "Apps")];
/// Mode cards on Home (index = Smart RAM preset): glyph, title, description.
const MODE_CARDS: [(char, &str, &str); 3] = [
    ('\u{E945}', "AetherRS only", "Uses the least memory. Replaces the desktop."),
    ('\u{E89F}', "Side by side", "AetherRS and the Windows desktop run together."),
    ('\u{E977}', "Windows only", "Turns AetherRS off and brings Windows back."),
];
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
    /// Dropdown button of an entry.
    Drop(usize),
    /// Option in the open dropdown.
    DropItem(usize),
    /// Anywhere outside the open dropdown.
    DropClose,
    /// Home shortcut to a page.
    Link(usize),
    Reset,
}

/// One display row: Home status, Home shortcuts, subheading, setting (page, item), or the page reset button.
#[derive(Clone, PartialEq)]
enum Entry {
    Hero,
    Links,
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
    /// Overlay under the pointer on a card.
    hover: D2D1_COLOR_F,
    btn: D2D1_COLOR_F,
    btn_hot: D2D1_COLOR_F,
    menu: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    knob: D2D1_COLOR_F,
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
    heights: Vec<f32>,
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
    /// Entry and option waiting for a confirming second click.
    arm: Option<(usize, usize)>,
    /// Open dropdown: entry and keyboard-highlighted option.
    drop: Option<(usize, usize)>,
    /// The search list of a place, while `drop` points at its row.
    picker: Option<Picker>,
    /// When the dropdown was opened, while it unfolds.
    drop_t: Option<std::time::Instant>,
    /// Dropdown button of the open list, set while painting.
    drop_at: std::cell::Cell<D2D_RECT_F>,
    /// Switch being animated: entry and start time.
    tog: Option<(usize, std::time::Instant)>,
    /// Memory in use and installed (GB).
    mem: (f32, f32),
    /// Folder with the AetherRS programs, for their icons.
    dir: std::path::PathBuf,
    icons: RefCell<std::collections::HashMap<(&'static str, i32), HICON>>,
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

/// Longest text in the search box.
const SEARCH_MAX: usize = 40;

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
    let white = |a: f32| D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a };
    let ink = |a: f32| D2D1_COLOR_F { r: 0.06, g: 0.09, b: 0.16, a };
    if dark {
        Pal {
            bg: rgb(28, 29, 33),
            nav_sel: white(0.085),
            card: rgb(39, 40, 46),
            card_hot: rgb(47, 48, 55),
            hover: white(0.05),
            btn: rgb(54, 56, 63),
            btn_hot: rgb(64, 66, 74),
            menu: rgb(46, 48, 55),
            track: rgb(84, 87, 97),
            knob: rgb(68, 71, 80),
            field: rgb(31, 32, 37),
            text: rgb(246, 247, 250),
            sub: rgb(174, 180, 192),
            faint: rgb(122, 128, 142),
            line: white(0.075),
            accent: a,
            on_accent: on_a,
            ok: rgb(108, 203, 95),
            bad: rgb(255, 148, 160),
        }
    } else {
        Pal {
            bg: rgb(243, 244, 248),
            nav_sel: ink(0.07),
            card: rgb(255, 255, 255),
            card_hot: rgb(249, 250, 252),
            hover: ink(0.035),
            btn: rgb(250, 250, 252),
            btn_hot: rgb(240, 242, 246),
            menu: rgb(255, 255, 255),
            track: rgb(196, 201, 212),
            knob: rgb(255, 255, 255),
            field: rgb(247, 248, 251),
            text: rgb(22, 26, 34),
            sub: rgb(88, 97, 113),
            faint: rgb(140, 148, 162),
            line: ink(0.10),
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
        h: Font::new(disp, 19.0, sb, false, scale),
        body: Font::new(ui, 14.0, n, false, scale),
        small: Font::new(ui, 12.0, n, false, scale),
        group: Font::new(ui, 14.0, sb, false, scale),
        icon: Font::new(ic, 16.0, n, true, scale),
        icon_s: Font::new(ic, 12.0, n, true, scale),
        center: Font::new(ui, 13.0, n, true, scale),
        pill: Font::new(ui, 12.5, sb, true, scale),
    }
}

/// Title bar in the same color as the page, so the window reads as one surface.
fn apply_frame(h: HWND, dark: bool, p: &Pal) {
    let d = BOOL(dark as i32);
    let cr = |c: D2D1_COLOR_F| {
        let b = |v: f32| (v * 255.0 + 0.5) as u32;
        b(c.r) | (b(c.g) << 8) | (b(c.b) << 16)
    };
    let (cap, txt) = (cr(p.bg), cr(p.sub));
    // SAFETY: DWM attributes with pointers to local values.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &cap as *const u32 as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_TEXT_COLOR, &txt as *const u32 as _, 4);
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
            if pg.id == "home" {
                out.push(Entry::Hero);
                out.push(Entry::Links);
            }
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
        let mut heights = Vec::with_capacity(out.len());
        for (n, e) in out.iter().enumerate() {
            let (h, after) = match e {
                Entry::Hero => (HERO_H, 8.0),
                Entry::Links => (LINKS_H, 0.0),
                // The first heading sits right under the page title.
                Entry::Head(_) => (if n == 0 { HEAD_H - 12.0 } else { HEAD_H }, 0.0),
                Entry::Row(p, i) => {
                    let it = &self.pages[*p].items[*i];
                    match (&it.kind, it.look) {
                        (Kind::SmartPreset, _) => (MODES_H, 0.0),
                        (_, Look::ThemeTiles | Look::BarTiles | Look::SwitchTiles) => (ROW_H + TILE_H + 42.0, 0.0),
                        _ => (ROW_H, 0.0),
                    }
                }
                Entry::Reset => (RESET_H, 0.0),
            };
            tops.push(y);
            heights.push(h);
            y += h + after;
        }
        self.entries = out;
        self.tops = tops;
        self.heights = heights;
        self.drop = None;
        self.arm = None;
        self.tog = None;
        self.total_h = y;
        self.focus = None;
        self.reset_armed = false;
        self.scroll = 0.0;
        self.scroll_to = 0.0;
    }

    /// Something changed in Settings > Updates: new rows, same place on the page.
    fn updates_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == "updates") else { return };
        let items = model::update_items();
        let old = &self.pages[p].items;
        let act = |i: &Item| if let Kind::Action(a) = i.kind { Some(a) } else { None };
        let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && act(a) == act(b));
        self.pages[p].items = items;
        if same || (self.page != p && !self.searching()) {
            return; // only texts changed; they are read while painting
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// The Updates page was opened: look once, without a click.
    fn updates_opened(&self) {
        if self.pages[self.page].id == "updates" {
            use crate::updates::{check_apps, check_windows, with, Phase};
            let (apps, win) = with(|s| (s.apps == Phase::Idle, s.win == Phase::Idle && s.win_result.is_none()));
            if apps {
                check_apps();
            }
            if win {
                check_windows();
            }
        }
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
        (self.total_h + 40.0 - self.view_h()).max(0.0)
    }

    fn kick_anim(&mut self) {
        if !aether_core::anim::is_enabled() {
            self.scroll = self.scroll_to;
            self.page_t0 = None;
            self.tog = None;
            self.drop_t = None;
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
        self.drop = None;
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
        if let Some(t0) = self.drop_t {
            if now.duration_since(t0).as_secs_f32() * 1000.0 < DROP_MS {
                active = true;
            } else {
                self.drop_t = None;
            }
        }
        if let Some((_, t0)) = self.tog {
            if now.duration_since(t0).as_secs_f32() * 1000.0 < TOGGLE_MS {
                active = true;
            } else {
                self.tog = None;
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
            self.updates_opened();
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
        let msg = if self.shell_ok { format!("{what}") } else { format!("{what}. Takes effect when AetherRS is running") };
        self.set_status(msg, true);
        let dark = want_dark(&self.store);
        if dark != self.dark {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark, &self.pal);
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
                    format!("Set {} to {} to use this", d.title, label)
                }
                _ => format!("Turn {} {} to use this", if r.want == "1" { "on" } else { "off" }, d.title),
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
        if self.store.req_ok(self.item(p, i)) && !self.confirmed(e, p, i, opt) {
            return;
        }
        let was_on = self.switch_on(p, i);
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
                            Ok(Some(format!("{title}: {}", if on { "on" } else { "off" })))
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
                    Kind::Place { .. } => return self.open_picker(e),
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
        if was_on.is_some() && self.switch_on(p, i) != was_on {
            self.tog = Some((e, std::time::Instant::now()));
            self.kick_anim();
        }
    }

    /// State of the row's On/Off switch, if it has one.
    fn switch_on(&self, p: usize, i: usize) -> Option<bool> {
        let it = self.item(p, i);
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => Some(self.store.toggle(it)),
            Kind::LiveToggle(sw) => Some(model::live_switch_state(*sw)),
            Kind::SmartModule(m) => Some(model::module_state(&self.store, *m).0),
            _ => None,
        }
    }

    /// Turning AetherRS off, and actions that remove something, need a second click within 4 seconds.
    fn confirmed(&mut self, e: usize, p: usize, i: usize, opt: Option<usize>) -> bool {
        let (key, msg) = match &self.item(p, i).kind {
            Kind::Action(a) if needs_confirm(*a) => ((e, 0), "Click again to confirm"),
            Kind::SmartPreset => {
                let cur = model::smart_preset_state(&self.store);
                let next = opt.unwrap_or((cur + 1) % 3);
                if next != 2 || cur == 2 {
                    self.arm = None;
                    return true;
                }
                ((e, 2), "Click again to turn AetherRS off")
            }
            Kind::SmartModule(ModuleId::Shell) if !matches!(opt, Some(0 | 1 | 100)) && self.switch_on(p, i) == Some(true) => {
                ((e, 101), "Click again to turn the AetherRS desktop off")
            }
            _ => {
                self.arm = None;
                return true;
            }
        };
        if self.arm.take() == Some(key) {
            return true;
        }
        self.arm = Some(key);
        self.set_status(msg.into(), false);
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
        }
        false
    }

    /// Open the search list of a place row; a second click closes it.
    fn open_picker(&mut self, e: usize) {
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        let Kind::Place { def, off } = self.item(p, i).kind else { return };
        if self.drop.is_some_and(|d| d.0 == e) {
            self.drop = None;
            self.picker = None;
            return;
        }
        let it = self.item(p, i);
        let now = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        let mut pk = Picker { q: String::new(), off, now, rows: Vec::new(), all: crate::places::Places::load() };
        pk.fill();
        self.picker = Some(pk);
        self.drop = Some((e, 0));
        self.drop_t = Some(std::time::Instant::now());
        self.kick_anim();
    }

    fn pick_place(&mut self, o: usize) {
        let Some((e, _)) = self.drop.take() else { return };
        let Some(value) = self.picker.take().and_then(|p| p.rows.into_iter().nth(o)).map(|r| r.value) else { return };
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        let it = self.item(p, i);
        let title = it.title;
        if !self.store.set(it.sec, it.key, (!value.is_empty()).then_some(value.as_str())) {
            let msg = format!("Could not write {}", self.store.ini.display());
            self.set_status(msg, false);
            return;
        }
        self.changed(&format!("{title}: {}", place_label(&value)));
        if value == crate::places::AUTO {
            // Look right away, so the row can show the place.
            let h = self.h.0 as isize;
            let _ = std::thread::Builder::new().name("locate".into()).spawn(move || {
                crate::places::locate();
                redraw(HWND(h as *mut _));
            });
        }
    }

    fn picker_key(&mut self, vk: u16) -> bool {
        let Some((e, o)) = self.drop else { return false };
        let Some(pk) = &mut self.picker else { return false };
        let n = pk.rows.len();
        match VIRTUAL_KEY(vk) {
            VK_DOWN => self.drop = Some((e, (o + 1).min(n.saturating_sub(1)))),
            VK_UP => self.drop = Some((e, o.saturating_sub(1))),
            VK_RETURN if n > 0 => self.pick_place(o),
            VK_ESCAPE | VK_TAB => {
                self.drop = None;
                self.picker = None;
            }
            _ => {
                let old = pk.q.clone();
                let used = crate::text_edit::key(PLACE_BOX, &mut pk.q, vk, 60);
                if pk.q != old {
                    pk.fill();
                    self.drop = Some((e, 0));
                }
                return used;
            }
        }
        true
    }

    fn open_drop(&mut self, e: usize) {
        if matches!(self.entries.get(e), Some(Entry::Row(p, i)) if matches!(self.item(*p, *i).kind, Kind::Place { .. })) {
            return self.open_picker(e);
        }
        self.picker = None;
        self.drop = match self.drop {
            Some((j, _)) if j == e => None,
            _ => self.drop_items(e).map(|(l, cur)| (e, cur.min(l.len() - 1))),
        };
        if self.drop.is_some() {
            self.drop_t = Some(std::time::Instant::now());
            self.kick_anim();
        }
    }

    fn pick_drop(&mut self, o: usize) {
        if self.picker.is_some() {
            return self.pick_place(o);
        }
        if let Some((e, _)) = self.drop.take() {
            self.activate(e, Some(o));
        }
    }

    /// Reset the page to defaults: the first click asks for confirmation, the second click (<= 4 s) runs it.
    fn reset(&mut self) {
        let pg = &self.pages[self.page];
        let title = pg.title;
        let custom = pg.items.iter().filter(|it| self.store.is_custom(it)).count();
        if custom == 0 {
            self.reset_armed = false;
            self.set_status(format!("{title} is already set to defaults"), true);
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
        self.changed(&format!("{title} was reset ({n} changed)"));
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
        let bottom = top + self.heights[e];
        let vh = self.view_h();
        let mut s = self.scroll_to;
        if top < s {
            s = (top - HEAD_H).max(0.0);
        } else if bottom > s + vh {
            s = bottom - vh + 8.0;
        }
        self.scroll_by(s - self.scroll_to);
    }

    fn type_char(&mut self, unit: u16) {
        if let (Some((e, _)), Some(pk)) = (self.drop, &mut self.picker) {
            if crate::text_edit::typed(PLACE_BOX, &mut pk.q, unit, 60) {
                pk.fill();
                self.drop = Some((e, 0));
            }
            return;
        }
        self.set_caret(true);
        if !(unit == b' ' as u16 && self.search.is_empty()) && crate::text_edit::typed("settings", &mut self.search, unit, SEARCH_MAX) {
            self.rebuild();
        }
    }

    /// Space goes to the search box only while typing a query.
    fn space_types(&self) -> bool {
        (self.caret_on && self.searching()) || (self.drop.is_some() && self.picker.is_some())
    }

    fn key(&mut self, vk: u16) -> bool {
        // SAFETY: GetKeyState has no side effects.
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let np = self.pages.len();
        self.kb_focus = true;
        if self.drop.is_some() && self.picker.is_some() {
            return self.picker_key(vk);
        }
        if let Some((e, o)) = self.drop {
            let n = self.drop_items(e).map_or(1, |(l, _)| l.len());
            match VIRTUAL_KEY(vk) {
                VK_DOWN => self.drop = Some((e, (o + 1).min(n - 1))),
                VK_UP => self.drop = Some((e, o.saturating_sub(1))),
                VK_RETURN | VK_SPACE => self.pick_drop(o),
                _ => self.drop = None,
            }
            return true;
        }
        let edits = self.caret_on
            || (ctrl && vk == b'V' as u16)
            || (self.searching() && (VIRTUAL_KEY(vk) == VK_BACK || (ctrl && vk == b'A' as u16)));
        if edits {
            let old = self.search.clone();
            if crate::text_edit::key("settings", &mut self.search, vk, SEARCH_MAX) {
                self.set_caret(true);
                if self.search != old {
                    self.rebuild();
                }
                return true;
            }
        }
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
                Some(f) if !self.caret_on => {
                    let combo = matches!(self.entries.get(f), Some(Entry::Row(p, i)) if uses_dropdown(self.item(*p, *i)) && self.store.req_ok(self.item(*p, *i)));
                    if combo { self.open_drop(f) } else { self.activate(f, None) }
                }
                _ if self.searching() => self.move_focus(true),
                _ => return false,
            },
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
            Some(Hit::Nav(i) | Hit::Link(i)) => self.set_page(i),
            Some(Hit::Drop(e)) => {
                self.focus = Some(e);
                self.open_drop(e);
            }
            Some(Hit::DropItem(o)) => self.pick_drop(o),
            Some(Hit::DropClose) => self.drop = None,
            Some(Hit::Search) if self.picker.is_some() && self.drop.is_some() => {}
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
                let run = matches!(self.entries.get(e), Some(Entry::Row(p, i)) if row_clickable(self.item(*p, *i)));
                if run {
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
                Some(Entry::Row(p, i)) if row_clickable(self.item(*p, *i)) && self.store.req_ok(self.item(*p, *i))
            ),
            Some(Hit::Search | Hit::DropClose) | None => false,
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
        // Opaque surface: crisp ClearType text everywhere.
        cv.set_mica(false);
        cv.set_clip(None);
        cv.clear(self.pal.bg);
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

    /// Icon for navigation tiles and hero elements: white glyph on a colored rounded square.
    fn badge(&self, glyph: char, tint: D2D1_COLOR_F, x: f32, y: f32, size: f32) {
        self.fill(rf(x, y, x + size, y + size), size * 0.28, tint);
        let f = if size >= 32.0 { &self.fonts.icon } else { &self.fonts.icon_s };
        self.text(&glyph.to_string(), f, rf(x, y, x + size, y + size), rgb(255, 255, 255));
    }

    /// The real icon of an AetherRS app, extracted at the exact pixel size and cached. Null when unavailable.
    fn app_icon(&self, exe: &'static str, dip: f32) -> HICON {
        let px = (dip * self.scale).round() as i32;
        if let Some(h) = self.icons.borrow().get(&(exe, px)) {
            return *h;
        }
        let mut path = [0u16; 260];
        let full: Vec<u16> = self.dir.join(exe).to_string_lossy().encode_utf16().collect();
        let mut out = [HICON::default(); 1];
        if full.len() < path.len() {
            path[..full.len()].copy_from_slice(&full);
            // SAFETY: fixed-size, zero-terminated path buffer; the icon is destroyed in `drop_icons`.
            unsafe {
                let _ = PrivateExtractIconsW(&path, 0, px, px, Some(&mut out), None, 0);
            }
        }
        self.icons.borrow_mut().insert((exe, px), out[0]);
        out[0]
    }

    fn drop_icons(&self) {
        for (_, h) in self.icons.borrow_mut().drain() {
            if !h.0.is_null() {
                // SAFETY: icons owned by this cache.
                unsafe {
                    let _ = DestroyIcon(h);
                }
            }
        }
    }

    fn draw_nav(&self, h: f32) {
        let p = self.pal;
        // Search box.
        let sr = rf(16.0, 14.0, NAV_W - 12.0, 50.0);
        let s_hot = self.hot == Some(Hit::Search);
        let active = self.caret_on || self.searching();
        self.fill(sr, 8.0, p.field);
        self.stroke(sr, 8.0, if active { p.accent } else if s_hot { p.faint } else { p.line }, if active { 1.6 } else { 1.0 });
        self.text("\u{E721}", &self.fonts.icon_s, rf(sr.left + 8.0, sr.top, sr.left + 32.0, sr.bottom), p.sub);
        let tx = rf(sr.left + 38.0, sr.top, sr.right - 12.0, sr.bottom);
        if self.search.is_empty() {
            self.text("Find a setting", &self.fonts.body, tx, p.faint);
        }
        let (caret, sel) = crate::text_edit::view("settings", &self.search);
        let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(&self.search[..at], &self.fonts.body) };
        if self.caret_on && !sel.is_empty() {
            self.fill(rf(x_of(sel.start), sr.top + 8.0, x_of(sel.end).min(tx.right), sr.bottom - 8.0), 3.0, alpha(p.accent, 0.4));
        }
        if !self.search.is_empty() {
            self.text(&self.search, &self.fonts.body, tx, p.text);
        }
        if self.caret_on && self.caret_vis && sel.is_empty() {
            let cx = x_of(caret).min(tx.right) + 1.0;
            self.line(cx, sr.top + 10.0, cx, sr.bottom - 10.0, p.text, 1.0);
        }
        self.push_hit(Hit::Search, sr);

        // Pages; spacing tightens on short windows so every page stays visible.
        let gaps = self.pages.windows(2).filter(|w| w[0].section != w[1].section).count() as f32 * SECTION_GAP;
        let top = 64.0;
        let step = ((h - top - 52.0 - gaps) / self.pages.len().max(1) as f32).clamp(26.0, 40.0);
        let row_h = step - 3.0;
        let mut y = top;
        for (i, pg) in self.pages.iter().enumerate() {
            if i > 0 && self.pages[i - 1].section != pg.section {
                y += SECTION_GAP;
            }
            let r = rf(12.0, y, NAV_W - 8.0, y + row_h);
            let sel = i == self.page && !self.searching();
            if sel || self.hot == Some(Hit::Nav(i)) {
                self.fill(r, 7.0, if sel { p.nav_sel } else { alpha(p.nav_sel, 0.5) });
            }
            let b = (row_h - 10.0).clamp(18.0, 24.0);
            let (tr, tg, tb) = pg.tint;
            self.badge(pg.icon, rgb(tr, tg, tb), 22.0, y + (row_h - b) * 0.5, b);
            self.text(pg.title, if sel { &self.fonts.group } else { &self.fonts.body }, rf(58.0, y, NAV_W - 14.0, y + row_h), p.text);
            self.push_hit(Hit::Nav(i), r);
            y += step;
        }

        // Running state and version.
        let fy = h - 38.0;
        self.circle(28.0, fy + 12.0, 4.0, if self.shell_ok { p.ok } else { p.faint });
        let s = format!("{} · {}", if self.shell_ok { "Running" } else { "Not running" }, VERSION);
        self.text(&s, &self.fonts.small, rf(42.0, fy, NAV_W - 14.0, fy + 24.0), p.sub);
    }

    fn content_x(&self, w: f32) -> (f32, f32) {
        let avail = (w - NAV_W - 52.0).max(260.0);
        // Cards stretch with the window like Windows 11 Settings (cap only for ultrawide screens).
        let col_w = avail.min(1600.0);
        let x0 = NAV_W + 24.0 + (avail - col_w) * 0.5;
        (x0, x0 + col_w)
    }

    fn draw_content(&self, w: f32, h: f32) {
        let p = self.pal;
        let (x0, x1) = self.content_x(w);
        let (title, sub) = if self.searching() {
            let n = self.entries.iter().filter(|e| matches!(e, Entry::Row(..))).count();
            let q = self.search.trim();
            let sub = match n {
                0 => format!("No matches for \"{q}\""),
                1 => format!("1 setting for \"{q}\""),
                _ => format!("{n} settings for \"{q}\""),
            };
            ("Search results", sub)
        } else {
            let pg = &self.pages[self.page];
            (pg.title, pg.subtitle.to_string())
        };
        self.text(title, &self.fonts.title, rf(x0, 14.0, x1, 54.0), p.text);
        self.text(&sub, &self.fonts.body, rf(x0, 54.0, x1, 78.0), p.sub);

        let slide = self.page_t0.map_or(0.0, |t0| {
            let k = (t0.elapsed().as_secs_f32() * 1000.0 / 160.0).clamp(0.0, 1.0);
            (1.0 - aether_core::anim::ease_out_cubic(k)) * 14.0
        });
        let Some(cv) = &self.cv else { return };
        cv.set_clip(Some(rf(x0 - 4.0, CONTENT_TOP - 4.0, w, h)));
        let top = |e: usize| CONTENT_TOP + self.tops[e] - self.scroll + slide;
        // One continuous surface behind each run of rows.
        let mut e = 0;
        while e < self.entries.len() {
            if !self.on_card(e) {
                e += 1;
                continue;
            }
            let first = e;
            while e + 1 < self.entries.len() && self.on_card(e + 1) {
                e += 1;
            }
            let r = rf(x0, top(first), x1, top(e) + self.heights[e]);
            if r.bottom > CONTENT_TOP - 8.0 && r.top < h {
                self.fill(r, 10.0, p.card);
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.0, p.line, 1.0);
            }
            e += 1;
        }
        for (e, entry) in self.entries.iter().enumerate() {
            let y = top(e);
            if y > h || y + self.heights[e] < CONTENT_TOP - 8.0 {
                continue;
            }
            match entry {
                Entry::Hero => self.draw_hero(x0, x1, y),
                Entry::Links => self.draw_links(x0, x1, y),
                Entry::Head(t) => self.text(t, &self.fonts.group, rf(x0 + 4.0, y + self.heights[e] - 30.0, x1, y + self.heights[e] - 4.0), p.text),
                Entry::Row(pi, ii) => {
                    if e > 0 && self.on_card(e) && self.on_card(e - 1) {
                        self.line(x0 + 56.0, y, x1 - 1.0, y, p.line, 1.0);
                    }
                    self.draw_row(e, *pi, *ii, x0, x1, y);
                }
                Entry::Reset => self.draw_reset(x0, x1, y),
            }
        }
        if self.searching() && !self.entries.iter().any(|e| matches!(e, Entry::Row(..))) {
            let cy = CONTENT_TOP + 56.0;
            self.text("No settings match your search", &self.fonts.group, rf(x0, cy, x1, cy + 28.0), p.text);
            self.text(
                "Try other words, such as \"theme\", \"sound\", or \"startup\". Press Esc to clear.",
                &self.fonts.body,
                rf(x0, cy + 32.0, x1, cy + 60.0),
                p.sub,
            );
        }
        cv.set_clip(None);

        // Thin scrollbar when the content is taller than the view.
        let ms = self.max_scroll();
        if ms > 0.0 {
            let vh = self.view_h();
            let track = vh - 8.0;
            let thumb = (track * vh / (vh + ms)).max(32.0);
            let ty = CONTENT_TOP + (track - thumb) * (self.scroll / ms);
            self.fill(rf(w - 11.0, ty, w - 7.0, ty + thumb), 2.0, alpha(p.faint, 0.7));
        }
        self.draw_drop(h);
        self.draw_picker(h);
    }

    /// Rows that sit on a shared card (everything except the mode cards on Home).
    fn on_card(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(p, i)) if !matches!(self.item(*p, *i).kind, Kind::SmartPreset))
    }

    /// Home: logo, running state, and memory in use.
    fn draw_hero(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let r = rf(x0, y, x1, y + HERO_H);
        self.fill(r, 12.0, p.card);
        self.fill(r, 12.0, alpha(p.accent, if self.dark { 0.10 } else { 0.08 }));
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 12.0, p.line, 1.0);
        let cy = y + HERO_H * 0.5;
        let logo = self.logo_icon(48.0);
        if let (Some(cv), false) = (&self.cv, logo.0.is_null()) {
            cv.icon(logo, x0 + 22.0, cy - 24.0, 48.0);
        }
        let mem_w = 220.0;
        let tx1 = x1 - mem_w - 44.0;
        let (head, sub) = match (self.shell_ok, model::smart_preset_state(&self.store)) {
            (false, _) => ("AetherRS is off", "You're using the normal Windows desktop"),
            (true, 1) => ("AetherRS is running", "Side by side mode"),
            (true, _) => ("AetherRS is running", "Full desktop mode"),
        };
        self.text(head, &self.fonts.h, rf(x0 + 88.0, cy - 25.0, tx1, cy + 1.0), p.text);
        self.circle(x0 + 93.0, cy + 13.0, 4.0, if self.shell_ok { p.ok } else { p.faint });
        self.text(sub, &self.fonts.body, rf(x0 + 104.0, cy + 2.0, tx1, cy + 24.0), p.sub);

        let (used, total) = self.mem;
        if total > 0.0 {
            let (l, rr) = (x1 - mem_w - 24.0, x1 - 24.0);
            self.text("Memory in use", &self.fonts.small, rf(l, cy - 26.0, rr, cy - 8.0), p.sub);
            let v = format!("{used:.1} of {total:.1} GB");
            let vw = self.text_w(&v, &self.fonts.small);
            self.text(&v, &self.fonts.small, rf(rr - vw - 1.0, cy - 26.0, rr + 2.0, cy - 8.0), p.text);
            let k = (used / total).clamp(0.02, 1.0);
            self.fill(rf(l, cy + 2.0, rr, cy + 10.0), 4.0, p.track);
            self.fill(rf(l, cy + 2.0, l + (rr - l) * k, cy + 10.0), 4.0, if k > 0.9 { p.bad } else { p.accent });
        }
    }

    /// Home: large shortcuts to the most used pages.
    fn draw_links(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let gap = 8.0;
        let n = LINKS.len() as f32;
        let w = (x1 - x0 - gap * (n - 1.0)) / n;
        for (k, (id, label)) in LINKS.iter().enumerate() {
            let Some(i) = self.pages.iter().position(|pg| pg.id == *id) else { continue };
            let l = x0 + k as f32 * (w + gap);
            let r = rf(l, y, l + w, y + LINKS_H);
            let hot = self.hot == Some(Hit::Link(i));
            self.fill(r, 10.0, if hot { p.card_hot } else { p.card });
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.0, p.line, 1.0);
            let (tr, tg, tb) = self.pages[i].tint;
            self.badge(self.pages[i].icon, rgb(tr, tg, tb), l + 14.0, y + (LINKS_H - 32.0) * 0.5, 32.0);
            self.text(label, &self.fonts.group, rf(l + 56.0, y, r.right - 8.0, y + LINKS_H), p.text);
            self.push_hit(Hit::Link(i), r);
        }
    }

    /// Split `s` into at most two lines that fit `w` (the second line gets an ellipsis if still too long).
    fn wrap2(&self, s: &str, f: &Font, w: f32) -> (String, Option<String>) {
        if self.text_w(s, f) <= w {
            return (s.to_string(), None);
        }
        let mut cut = 0;
        for (i, _) in s.match_indices(' ') {
            if self.text_w(&s[..i], f) > w {
                break;
            }
            cut = i;
        }
        if cut == 0 {
            return (s.to_string(), None);
        }
        (s[..cut].to_string(), Some(s[cut + 1..].to_string()))
    }

    fn row_icon(&self, it: &Item, x: f32, cy: f32, enabled: bool) {
        let exe = match it.kind {
            Kind::SmartModule(ModuleId::Shell) => Some("aethershell.exe"),
            Kind::SmartModule(ModuleId::Files) => Some("aetherfiles.exe"),
            Kind::SmartModule(ModuleId::App(a)) => Some(a.aether_exe()),
            _ => None,
        };
        if let (Some(exe), Some(cv)) = (exe, &self.cv) {
            let h = self.app_icon(exe, 26.0);
            if !h.0.is_null() {
                cv.icon(h, x, cy - 13.0, 26.0);
                return;
            }
        }
        let glyph = match (it.icon, &it.kind) {
            ('\0', Kind::SmartModule(_)) => '\u{E71D}',
            ('\0', Kind::ListMember { .. }) => '\u{E7E8}',
            ('\0', _) => '\u{E713}',
            (c, _) => c,
        };
        let c = if enabled { self.pal.text } else { self.pal.faint };
        self.text(&glyph.to_string(), &self.fonts.icon, rf(x, cy - 13.0, x + 26.0, cy + 13.0), c);
    }

    fn draw_row(&self, e: usize, pi: usize, ii: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let it = self.item(pi, ii);
        if matches!(it.kind, Kind::SmartPreset) {
            return self.draw_mode_cards(e, x0, x1, y);
        }
        let rh = self.heights[e];
        let enabled = self.store.req_ok(it);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) | Some(Hit::Drop(j)) if j == e);
        if hot && row_clickable(it) {
            self.fill(rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0), 7.0, p.hover);
        }
        if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 8.0, p.accent, 2.0);
        }
        self.push_hit(Hit::Row(e), rf(x0, y, x1, y + rh));

        let tiles = matches!(it.look, Look::ThemeTiles | Look::BarTiles | Look::SwitchTiles);
        let cy = y + if tiles { ROW_H * 0.5 } else { rh * 0.5 };
        let right = x1 - 18.0;
        self.row_icon(it, x0 + 16.0, cy, enabled);

        // The control is drawn first so the text knows how much room is left.
        let left = if tiles { right } else { self.draw_control(e, it, right, cy, enabled, hot) };
        let tx0 = x0 + 58.0;
        let tw = (left - 16.0 - tx0).max(60.0);
        let (tc, dc) = if enabled { (p.text, p.sub) } else { (p.faint, p.faint) };
        let desc = if enabled { self.row_desc(it) } else { self.req_reason(it) };
        let (d1, d2) = self.wrap2(&desc, &self.fonts.small, tw);
        let ty = cy - if d2.is_some() { 28.0 } else { 20.0 };
        // Names of apps and Windows updates stay as they are.
        let name = matches!(it.kind, Kind::Action(model::Act::UpdApp(_) | model::Act::UpdInfo)).then(crate::lang::raw);
        self.text(it.title, &self.fonts.body, rf(tx0, ty, tx0 + tw, ty + 21.0), tc);
        drop(name);
        if enabled && self.store.is_custom(it) {
            // "Changed from default" marker.
            let w = self.text_w(it.title, &self.fonts.body);
            if w + 14.0 < tw {
                self.circle(tx0 + w + 9.0, ty + 11.0, 2.5, p.accent);
            }
        }
        self.text(&d1, &self.fonts.small, rf(tx0, ty + 21.0, tx0 + tw, ty + 38.0), dc);
        if let Some(d2) = d2 {
            self.text(&d2, &self.fonts.small, rf(tx0, ty + 37.0, tx0 + tw, ty + 54.0), dc);
        }
        if tiles {
            self.draw_tiles(e, it, tx0, right, y + ROW_H, enabled);
        }
    }

    /// Row description; a few rows show their live value instead.
    fn row_desc(&self, it: &Item) -> String {
        match it.kind {
            Kind::Place { .. } if self.store.get(it.sec, it.key).is_some_and(|v| v.trim() == crate::places::AUTO) => {
                match crate::places::last() {
                    Some((_, crate::places::From::Position)) => "Follows this PC, with the location from Windows".into(),
                    Some(_) => "Windows' location is off, so this is a guess from your time zone and region".into(),
                    None => "Looking for where you are\u{2026}".into(),
                }
            }
            Kind::Action(model::Act::ChooseScreenshotFolder) => {
                crate::snip::screenshot_dir(&self.store.get("capture", "folder").unwrap_or_default())
            }
            Kind::Action(model::Act::LaunchTarget("ms-settings:display")) => model::display_text(),
            Kind::Action(model::Act::LaunchTarget("ms-settings:powersleep")) => {
                model::battery_text().unwrap_or_else(|| it.desc.to_string())
            }
            Kind::Action(model::Act::UpdWindowsCheck) => {
                let restart = crate::updates::pending::ready();
                crate::updates::with(|s| crate::updates::win_text(s, restart))
            }
            Kind::Action(model::Act::UpdAppsCheck) => crate::updates::with(|s| crate::updates::apps_text(s)),
            Kind::Action(model::Act::UpdApp(i)) => {
                crate::updates::with(|s| s.app_list.get(i).map(|a| crate::updates::app_text(s, a)).unwrap_or_default())
            }
            Kind::LiveToggle(sw) if model::quick_state(sw) == Some(model::Quick::Missing) => "Not found on this PC".to_string(),
            _ => it.desc.to_string(),
        }
    }

    /// Draw the control at the right edge. Returns its left edge.
    fn draw_control(&self, e: usize, it: &Item, right: f32, cy: f32, enabled: bool, hot: bool) -> f32 {
        let p = self.pal;
        match &it.kind {
            Kind::Toggle { .. } | Kind::ListMember { .. } => self.draw_switch(e, self.store.toggle(it), enabled, right, cy),
            Kind::LiveToggle(sw) => self.draw_switch(e, model::live_switch_state(*sw), enabled, right, cy),
            Kind::SmartModule(m) => {
                let (on, mode) = model::module_state(&self.store, *m);
                let l = self.draw_switch(e, on, enabled, right, cy);
                if on {
                    self.draw_combo(e, MODE_LABELS[mode.as_index()], &MODE_LABELS, l - 14.0, cy, enabled)
                } else {
                    l
                }
            }
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
                let cur = self.cur_choice(it);
                if it.look == Look::Swatches {
                    return self.draw_swatches(e, opts, cur, right, cy, enabled);
                }
                let labels: Vec<&'static str> = opts.iter().map(|(_, l)| *l).collect();
                if uses_dropdown(it) {
                    let own = match (&it.kind, labels.get(cur)) {
                        (_, Some(l)) => l.to_string(),
                        (Kind::LiveChoice { id: model::LiveChoiceId::PowerPlan, .. }, None) => model::active_power_plan_name(),
                        _ => "Choose".into(),
                    };
                    self.draw_combo(e, &own, &labels, right, cy, enabled)
                } else {
                    self.draw_segments(e, &labels, cur, right, cy, enabled)
                }
            }
            Kind::Place { def, .. } => {
                let v = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
                self.draw_combo(e, &place_label(&v), &[], right, cy, enabled)
            }
            Kind::Slider { min, max, unit, .. } => {
                let val = self.store.slider(it);
                let frac = ((val - *min) as f32 / (*max - *min).max(1) as f32).clamp(0.0, 1.0);
                let lbl_w = 46.0;
                let (track_l, track_r) = (right - lbl_w - 168.0, right - lbl_w - 8.0);
                let kx = track_l + (track_r - track_l) * frac;
                self.fill(rf(track_l, cy - 2.0, track_r, cy + 2.0), 2.0, p.track);
                self.fill(rf(track_l, cy - 2.0, kx.max(track_l + 4.0), cy + 2.0), 2.0, if enabled { p.accent } else { p.faint });
                let live = enabled
                    && (matches!(self.hot, Some(Hit::Slider(j, _, _)) if j == e)
                        || matches!(self.drag_slider, Some((j, _, _)) if j == e));
                self.circle(kx, cy, 10.0, p.knob);
                self.circle(kx, cy, if live { 7.0 } else { 5.5 }, if enabled { p.accent } else { p.faint });
                self.text(&format!("{val}{unit}"), &self.fonts.center, rf(right - lbl_w, cy - 12.0, right + 4.0, cy + 12.0), if enabled { p.text } else { p.faint });
                if enabled {
                    self.push_hit(Hit::Slider(e, track_l, track_r), rf(track_l - 10.0, cy - 16.0, track_r + 10.0, cy + 16.0));
                }
                track_l - 6.0
            }
            Kind::Action(a) => {
                let label = if self.arm == Some((e, 0)) { Some("Click again") } else { action_label(*a) };
                let Some(label) = label else {
                    if matches!(a, model::Act::UpdInfo | model::Act::UpdApp(_)) {
                        return right; // only information, or already at work
                    }
                    // Rows that only open something get a quiet arrow instead of a button.
                    let r = rf(right - 24.0, cy - 12.0, right, cy + 12.0);
                    self.text("\u{E8A7}", &self.fonts.icon_s, r, if hot { p.text } else { p.sub });
                    return r.left;
                };
                let w = (self.text_w(label, &self.fonts.center) + 32.0).max(84.0);
                let br = rf(right - w, cy - 16.0, right, cy + 16.0);
                self.fill(br, 6.0, if hot { p.btn_hot } else { p.btn });
                self.stroke(br, 6.0, p.line, 1.0);
                self.text(label, &self.fonts.center, br, if enabled { p.text } else { p.faint });
                br.left
            }
            Kind::SmartPreset => right,
        }
    }

    fn cur_choice(&self, it: &Item) -> usize {
        match &it.kind {
            Kind::LiveChoice { id, .. } => model::live_choice_state(*id),
            _ => self.store.choice(it),
        }
    }

    fn draw_switch(&self, e: usize, on: bool, enabled: bool, right: f32, cy: f32) -> f32 {
        let p = self.pal;
        let r = rf(right - 42.0, cy - 11.0, right, cy + 11.0);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, 100 | 101)) if j == e);
        // 0 = off, 1 = on; animated right after a change.
        let k = match self.tog {
            Some((j, t0)) if j == e => {
                let t = aether_core::anim::ease_out_cubic((t0.elapsed().as_secs_f32() * 1000.0 / TOGGLE_MS).clamp(0.0, 1.0));
                if on { t } else { 1.0 - t }
            }
            _ => on as u8 as f32,
        };
        if k < 1.0 {
            self.fill(r, 11.0, p.field);
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.5, p.faint, 1.2);
        }
        if k > 0.0 {
            self.fill(r, 11.0, if enabled { alpha(p.accent, k) } else { alpha(p.faint, 0.45) });
        }
        let kx = r.left + 11.0 + (r.right - r.left - 22.0) * k;
        let kc = if !enabled { p.faint } else if on { p.on_accent } else { p.sub };
        self.circle(kx, cy, if hot { 7.5 } else { 6.5 }, kc);
        let l = r.left - 34.0;
        self.text(if on { "On" } else { "Off" }, &self.fonts.center, rf(l, cy - 12.0, r.left - 6.0, cy + 12.0), if enabled { p.sub } else { p.faint });
        if enabled {
            self.push_hit(Hit::Opt(e, if on { 101 } else { 100 }), rf(l, cy - 16.0, r.right, cy + 16.0));
        }
        l
    }

    fn draw_segments(&self, e: usize, labels: &[&'static str], cur: usize, right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let widths: Vec<f32> = labels.iter().map(|l| (self.text_w(l, &self.fonts.center) + 26.0).max(56.0)).collect();
        let mut x = right - widths.iter().sum::<f32>() - 6.0;
        let left = x;
        self.fill(rf(left, cy - 17.0, right, cy + 17.0), 8.0, p.field);
        self.stroke(rf(left, cy - 17.0, right, cy + 17.0), 8.0, p.line, 1.0);
        x += 3.0;
        for (o, label) in labels.iter().enumerate() {
            let r = rf(x, cy - 14.0, x + widths[o], cy + 14.0);
            let sel = o == cur;
            if sel {
                self.fill(r, 6.0, if enabled { p.accent } else { alpha(p.faint, 0.35) });
            } else if enabled && self.hot == Some(Hit::Opt(e, o)) {
                self.fill(r, 6.0, p.hover);
            }
            self.text(label, &self.fonts.center, r, if !enabled { p.faint } else if sel { p.on_accent } else { p.text });
            if enabled {
                self.push_hit(Hit::Opt(e, o), r);
            }
            x += widths[o];
        }
        left
    }

    /// Dropdown button. Its rectangle anchors the open list.
    fn draw_combo(&self, e: usize, label: &str, labels: &[&'static str], right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let widest = labels.iter().map(|l| self.text_w(l, &self.fonts.body)).fold(self.text_w(label, &self.fonts.body), f32::max).min(240.0);
        let r = rf(right - (widest + 52.0).max(120.0), cy - 16.0, right, cy + 16.0);
        let open = self.drop.is_some_and(|d| d.0 == e);
        let hot = enabled && self.hot == Some(Hit::Drop(e));
        self.fill(r, 6.0, if hot || open { p.btn_hot } else { p.btn });
        self.stroke(r, 6.0, if open { p.accent } else { p.line }, 1.0);
        self.text(label, &self.fonts.body, rf(r.left + 12.0, r.top, r.right - 30.0, r.bottom), if enabled { p.text } else { p.faint });
        self.text("\u{E70D}", &self.fonts.icon_s, rf(r.right - 30.0, r.top, r.right - 6.0, r.bottom), p.sub);
        if open {
            self.drop_at.set(r);
        }
        if enabled {
            self.push_hit(Hit::Drop(e), r);
        }
        r.left
    }

    fn draw_swatches(&self, e: usize, opts: &'static [(&'static str, &'static str)], cur: usize, right: f32, cy: f32, enabled: bool) -> f32 {
        let p = self.pal;
        let step = 36.0;
        let left = right - step * opts.len() as f32;
        // The hovered (or selected) color is named left of the dots.
        let named = match self.hot {
            Some(Hit::Opt(j, o)) if j == e => o,
            _ => cur,
        };
        for (o, (v, _)) in opts.iter().enumerate() {
            let cx = left + step * (o as f32 + 0.5);
            let c = parse_color(v);
            self.circle(cx, cy, 13.0, p.line);
            self.circle(cx, cy, 12.0, if enabled { c } else { alpha(c, 0.35) });
            if o == cur && enabled {
                self.stroke(rf(cx - 15.5, cy - 15.5, cx + 15.5, cy + 15.5), 15.5, p.accent, 2.0);
            }
            if enabled {
                self.push_hit(Hit::Opt(e, o), rf(cx - step * 0.5, cy - 18.0, cx + step * 0.5, cy + 18.0));
            }
        }
        let name = opts.get(named).map_or("", |(_, l)| *l);
        let nw = opts.iter().map(|(_, l)| self.text_w(l, &self.fonts.small)).fold(0.0, f32::max);
        let w = self.text_w(name, &self.fonts.small);
        self.text(name, &self.fonts.small, rf(left - 10.0 - w, cy - 10.0, left - 6.0, cy + 10.0), if enabled { p.sub } else { p.faint });
        left - nw - 12.0
    }

    /// Previews under the row text: theme or taskbar shape.
    fn draw_tiles(&self, e: usize, it: &Item, x0: f32, x1: f32, y: f32, enabled: bool) {
        let p = self.pal;
        let Kind::Choice { opts, .. } = &it.kind else { return };
        let cur = self.store.choice(it);
        let gap = 14.0;
        let n = opts.len() as f32;
        let w = ((x1 - x0 - gap * (n - 1.0)) / n).min(212.0);
        for (o, (v, label)) in opts.iter().enumerate() {
            let l = x0 + o as f32 * (w + gap);
            let r = rf(l, y, l + w, y + TILE_H);
            let sel = o == cur;
            match it.look {
                Look::ThemeTiles => self.theme_preview(v, r),
                Look::SwitchTiles => self.switch_preview(v, r),
                _ => self.bar_preview(v, r),
            }
            let hot = enabled && self.hot == Some(Hit::Opt(e, o));
            if sel {
                self.stroke(rf(r.left - 2.0, r.top - 2.0, r.right + 2.0, r.bottom + 2.0), 11.0, p.accent, 2.5);
            } else {
                self.stroke(r, 9.0, if hot { p.sub } else { p.line }, 1.0);
            }
            let f = if sel { &self.fonts.pill } else { &self.fonts.center };
            self.text(label, f, rf(r.left, r.bottom + 6.0, r.right, r.bottom + 28.0), if sel || hot { p.text } else { p.sub });
            if enabled {
                self.push_hit(Hit::Opt(e, o), rf(r.left, r.top, r.right, r.bottom + 28.0));
            }
        }
    }

    fn theme_preview(&self, v: &str, r: D2D_RECT_F) {
        let (desk_d, win_d, ink_d) = (rgb(28, 32, 48), rgb(44, 48, 62), rgb(120, 128, 150));
        let (desk_l, win_l, ink_l) = (rgb(206, 218, 238), rgb(250, 251, 253), rgb(170, 178, 196));
        let mid = (r.left + r.right) * 0.5;
        let half = |desk: D2D1_COLOR_F, win: D2D1_COLOR_F, ink: D2D1_COLOR_F, a: f32, b: f32| {
            // A desktop slice from x = a to b with its part of a window and the taskbar.
            self.fill(rf(a, r.top, b, r.bottom), 9.0, desk);
            let (wl, wr) = (a.max(r.left + (r.right - r.left) * 0.18), b.min(r.right - (r.right - r.left) * 0.18));
            self.fill(rf(wl, r.top + 14.0, wr, r.bottom - 22.0), 5.0, win);
            self.fill(rf(wl + 8.0, r.top + 22.0, (wl + 44.0).min(wr - 6.0), r.top + 26.0), 2.0, self.pal.accent);
            self.fill(rf(wl + 8.0, r.top + 32.0, (wl + 66.0).min(wr - 6.0), r.top + 35.0), 1.5, ink);
            self.fill(rf(a + 8.0, r.bottom - 14.0, b - 8.0, r.bottom - 6.0), 4.0, win);
        };
        match v {
            "dark" => half(desk_d, win_d, ink_d, r.left, r.right),
            "light" => half(desk_l, win_l, ink_l, r.left, r.right),
            _ => {
                half(desk_l, win_l, ink_l, r.left, mid - 1.0);
                half(desk_d, win_d, ink_d, mid + 1.0, r.right);
            }
        }
    }

    /// A tiny Alt+Tab panel: the selected card in the accent color.
    fn switch_preview(&self, v: &str, r: D2D_RECT_F) {
        let (desk, panel, card) = if self.dark {
            (rgb(44, 52, 80), rgb(24, 27, 38), rgb(92, 102, 128))
        } else {
            (rgb(196, 210, 236), rgb(250, 251, 253), rgb(172, 182, 204))
        };
        let on = self.pal.accent;
        self.fill(r, 9.0, desk);
        let (w, cx, cy) = (r.right - r.left, (r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let boxed = |x: f32, y: f32, hw: f32, hh: f32, rad: f32, c: D2D1_COLOR_F| self.fill(rf(x - hw, y - hh, x + hw, y + hh), rad, c);
        match v {
            "0" => {
                boxed(cx, cy, w * 0.40, 28.0, 5.0, panel);
                for (i, dy) in [(0, -12.5f32), (1, -12.5), (2, -12.5), (3, 12.5), (4, 12.5)] {
                    let x = cx + if i < 3 { (i as f32 - 1.0) * w * 0.25 } else { (i as f32 - 3.5) * w * 0.25 };
                    boxed(x, cy + dy, w * 0.105, 9.5, 2.5, if i == 1 { on } else { card });
                }
            }
            "1" => {
                boxed(cx, cy, w * 0.40, 15.0, 8.0, panel);
                for i in 0..5 {
                    boxed(cx + (i as f32 - 2.0) * w * 0.155, cy, 5.5, 5.5, 3.0, if i == 1 { on } else { card });
                }
            }
            "2" => {
                let x = r.left + 8.0 + w * 0.15;
                self.fill(rf(r.left + 6.0, r.top + 5.0, r.left + 10.0 + w * 0.30, r.bottom - 5.0), 5.0, panel);
                for (dy, k) in [(-25.0f32, 0.78f32), (0.0, 1.0), (25.0, 0.78)] {
                    boxed(x, cy + dy, w * 0.125 * k, 11.0 * k, 2.5, if dy == 0.0 { on } else { card });
                }
            }
            "3" => {
                boxed(cx, cy, w * 0.44, 24.0, 7.0, panel);
                boxed(cx, cy, w * 0.17, 18.0, 3.0, on);
                for d in [-1.0f32, 1.0] {
                    boxed(cx + d * w * 0.31, cy, w * 0.10, 11.0, 2.5, card);
                }
            }
            _ => {
                boxed(cx, cy, w * 0.33, 29.0, 5.0, panel);
                for i in 0..4 {
                    let y = cy + (i as f32 - 1.5) * 13.0;
                    boxed(cx, y, w * 0.29, 4.5, 2.5, if i == 1 { on } else { card });
                }
            }
        }
    }

    fn bar_preview(&self, v: &str, r: D2D_RECT_F) {
        let (desk, bar, dot) = if self.dark {
            (rgb(44, 52, 80), rgb(20, 22, 32), rgb(196, 204, 222))
        } else {
            (rgb(196, 210, 236), rgb(250, 251, 253), rgb(104, 114, 138))
        };
        self.fill(r, 9.0, desk);
        let cx = (r.left + r.right) * 0.5;
        let (t, b) = (r.bottom - 22.0, r.bottom - 8.0);
        let dots = |c: f32, n: i32| {
            for i in 0..n {
                let x = c + (i as f32 - (n - 1) as f32 * 0.5) * 10.0;
                self.fill(rf(x - 3.0, t + 4.0, x + 3.0, b - 4.0), 2.0, if i == 0 { self.pal.accent } else { dot });
            }
        };
        match v {
            // Separate pills.
            "0" => {
                for (c, n) in [(cx - 40.0, 1), (cx, 4), (cx + 40.0, 1)] {
                    let hw = n as f32 * 5.0 + 5.0;
                    self.fill(rf(c - hw, t, c + hw, b), 7.0, bar);
                    dots(c, n);
                }
            }
            // One floating dock.
            "1" => {
                self.fill(rf(cx - 40.0, t, cx + 40.0, b), 7.0, bar);
                dots(cx, 6);
            }
            // Full-width bar attached to the bottom edge.
            _ => {
                self.fill(rf(r.left, r.bottom - 18.0, r.right, r.bottom), 9.0, bar);
                self.fill(rf(r.left, r.bottom - 18.0, r.right, r.bottom - 8.0), 0.0, bar);
                for i in 0..6 {
                    let x = cx + (i as f32 - 2.5) * 10.0;
                    self.fill(rf(x - 3.0, r.bottom - 12.0, x + 3.0, r.bottom - 6.0), 2.0, if i == 0 { self.pal.accent } else { dot });
                }
            }
        }
    }

    /// Home: the three ways AetherRS can run, as cards.
    fn draw_mode_cards(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let cur = model::smart_preset_state(&self.store);
        let gap = 8.0;
        let w = (x1 - x0 - gap * 2.0) / 3.0;
        for (o, (glyph, title, desc)) in MODE_CARDS.iter().enumerate() {
            let l = x0 + o as f32 * (w + gap);
            let r = rf(l, y, l + w, y + MODES_H);
            let sel = o == cur;
            let hot = self.hot == Some(Hit::Opt(e, o));
            self.fill(r, 10.0, if hot { p.card_hot } else { p.card });
            if sel {
                self.fill(r, 10.0, alpha(p.accent, 0.10));
                self.stroke(rf(r.left + 1.0, r.top + 1.0, r.right - 1.0, r.bottom - 1.0), 9.5, p.accent, 2.0);
            } else {
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.0, p.line, 1.0);
            }
            self.text(&glyph.to_string(), &self.fonts.icon, rf(l + 14.0, y + 14.0, l + 38.0, y + 38.0), if sel { p.accent } else { p.text });
            // Radio mark.
            let (rx, ry) = (r.right - 24.0, y + 26.0);
            if sel {
                self.circle(rx, ry, 8.0, p.accent);
                self.circle(rx, ry, 3.2, p.on_accent);
            } else {
                self.stroke(rf(rx - 8.0, ry - 8.0, rx + 8.0, ry + 8.0), 8.0, p.faint, 1.2);
            }
            let armed = self.arm == Some((e, o));
            self.text(title, &self.fonts.group, rf(l + 16.0, y + 44.0, r.right - 12.0, y + 66.0), p.text);
            let (d, c) = if armed { ("Click again to turn AetherRS off", p.bad) } else { (*desc, p.sub) };
            let (d1, d2) = self.wrap2(d, &self.fonts.small, w - 30.0);
            self.text(&d1, &self.fonts.small, rf(l + 16.0, y + 66.0, r.right - 12.0, y + 83.0), c);
            if let Some(d2) = d2 {
                self.text(&d2, &self.fonts.small, rf(l + 16.0, y + 82.0, r.right - 12.0, y + 99.0), c);
            }
            self.push_hit(Hit::Opt(e, o), r);
        }
        if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 - 3.0, y - 3.0, x1 + 3.0, y + MODES_H + 3.0), 13.0, p.accent, 2.0);
        }
    }

    /// Labels and selected index of the row whose dropdown is `e`.
    fn drop_items(&self, e: usize) -> Option<(Vec<&'static str>, usize)> {
        let Some(Entry::Row(p, i)) = self.entries.get(e) else { return None };
        let it = self.item(*p, *i);
        match &it.kind {
            Kind::SmartModule(m) => Some((MODE_LABELS.to_vec(), model::module_state(&self.store, *m).1.as_index())),
            Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } if uses_dropdown(it) => {
                Some((opts.iter().map(|(_, l)| *l).collect(), self.cur_choice(it)))
            }
            _ => None,
        }
    }

    /// The list for choosing a place: a search box, then what was found.
    fn draw_picker(&self, h: f32) {
        let (Some((_, focus)), Some(pk)) = (self.drop, &self.picker) else { return };
        let p = self.pal;
        let a = self.drop_at.get();
        const BOX: f32 = 44.0;
        const ROW: f32 = 40.0;
        let mh = BOX + pk.rows.len().max(1) as f32 * ROW + 8.0;
        let top = if a.bottom + 4.0 + mh <= h - 8.0 { a.bottom + 4.0 } else { (a.top - 4.0 - mh).max(8.0) };
        let r = rf((a.right - 420.0).max(NAV_W + 8.0), top, a.right, top + mh);
        self.push_hit(Hit::DropClose, rf(0.0, 0.0, 1.0e5, 1.0e5));
        self.push_hit(Hit::Search, r); // clicks between the rows keep it open
        for i in (1..=6).rev() {
            let g = i as f32 * 1.5;
            self.fill(rf(r.left - g, r.top - g + 3.0, r.right + g, r.bottom + g + 3.0), 8.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.045 });
        }
        self.fill(r, 8.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 8.0, p.line, 1.0);
        // Search box
        self.text("\u{E721}", &self.fonts.icon_s, rf(r.left + 10.0, r.top, r.left + 36.0, r.top + BOX), p.sub);
        let tx = rf(r.left + 40.0, r.top + 2.0, r.right - 12.0, r.top + BOX);
        let (caret, sel) = crate::text_edit::view(PLACE_BOX, &pk.q);
        let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(crate::lang::keep(&pk.q[..at]), &self.fonts.body) };
        if !sel.is_empty() {
            self.fill(rf(x_of(sel.start), tx.top + 9.0, x_of(sel.end).min(tx.right), tx.bottom - 9.0), 3.0, alpha(p.accent, 0.4));
        }
        if pk.q.is_empty() {
            self.text("Search for a city", &self.fonts.body, tx, p.faint);
        } else {
            self.text(crate::lang::keep(&pk.q), &self.fonts.body, tx, p.text);
        }
        if sel.is_empty() {
            let cx = x_of(caret).min(tx.right) + 1.0;
            self.line(cx, tx.top + 11.0, cx, tx.bottom - 11.0, p.text, 1.0);
        }
        self.line(r.left + 1.0, r.top + BOX, r.right - 1.0, r.top + BOX, p.line, 1.0);
        if pk.rows.is_empty() {
            let t = if pk.all.is_some() { "No city found" } else { "The list of places is missing. Install AetherRS again" };
            self.text(t, &self.fonts.body, rf(r.left + 14.0, r.top + BOX + 4.0, r.right - 12.0, r.top + BOX + 4.0 + ROW), p.sub);
        }
        for (o, row) in pk.rows.iter().enumerate() {
            let y = r.top + BOX + 4.0 + o as f32 * ROW;
            let ir = rf(r.left + 4.0, y + 1.0, r.right - 4.0, y + ROW - 1.0);
            if self.hot == Some(Hit::DropItem(o)) || o == focus {
                self.fill(ir, 5.0, p.hover);
            }
            if row.value == pk.now {
                self.fill(rf(ir.left, y + 11.0, ir.left + 3.0, y + ROW - 11.0), 1.5, p.accent);
            }
            let place = row.value.starts_with('@');
            let name: &str = if place { crate::lang::keep(&row.name) } else { &row.name };
            let nw = self.text_w(name, &self.fonts.body).min(240.0);
            let name: &str = if place { crate::lang::keep(&row.name) } else { &row.name };
            self.text(name, &self.fonts.body, rf(ir.left + 10.0, y, ir.left + 12.0 + nw, y + ROW), p.text);
            let sub: &str = if place { crate::lang::keep(&row.sub) } else { &row.sub };
            self.text(sub, &self.fonts.small, rf(ir.left + 22.0 + nw, y + 1.0, ir.right - 8.0, y + ROW), p.sub);
            self.push_hit(Hit::DropItem(o), ir);
        }
    }

    /// The open dropdown list, above everything else.
    fn draw_drop(&self, h: f32) {
        let Some((e, focus)) = self.drop else { return };
        let Some((labels, cur)) = self.drop_items(e) else { return };
        let p = self.pal;
        let a = self.drop_at.get();
        let mh = labels.len() as f32 * DROP_ROW + 8.0;
        let top = if a.bottom + 4.0 + mh <= h - 8.0 { a.bottom + 4.0 } else { (a.top - 4.0 - mh).max(8.0) };
        let r = rf(a.left, top, a.right, top + mh);
        // Any click outside the list closes it.
        self.push_hit(Hit::DropClose, rf(0.0, 0.0, 1.0e5, 1.0e5));
        // Unfold away from the button.
        if let (Some(t0), Some(cv)) = (self.drop_t, &self.cv) {
            let k = aether_core::anim::ease_out_cubic((t0.elapsed().as_secs_f32() * 1000.0 / DROP_MS).clamp(0.0, 1.0));
            let shown = mh * (0.35 + 0.65 * k);
            let clip = if top > a.top { rf(r.left - 12.0, r.top - 12.0, r.right + 12.0, r.top + shown) } else { rf(r.left - 12.0, r.bottom - shown, r.right + 12.0, r.bottom + 14.0) };
            cv.set_clip(Some(clip));
        }
        for i in (1..=6).rev() {
            let g = i as f32 * 1.5;
            self.fill(rf(r.left - g, r.top - g + 3.0, r.right + g, r.bottom + g + 3.0), 8.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.045 });
        }
        self.fill(r, 8.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 8.0, p.line, 1.0);
        for (o, label) in labels.iter().enumerate() {
            let y = r.top + 4.0 + o as f32 * DROP_ROW;
            let ir = rf(r.left + 4.0, y + 1.0, r.right - 4.0, y + DROP_ROW - 1.0);
            if self.hot == Some(Hit::DropItem(o)) || (self.kb_focus && o == focus) {
                self.fill(ir, 5.0, p.hover);
            }
            if o == cur {
                self.fill(rf(ir.left, y + 10.0, ir.left + 3.0, y + DROP_ROW - 10.0), 1.5, p.accent);
            }
            self.text(label, &self.fonts.body, rf(ir.left + 10.0, y, ir.right - 6.0, y + DROP_ROW), p.text);
            self.push_hit(Hit::DropItem(o), ir);
        }
        if let Some(cv) = &self.cv {
            cv.set_clip(None);
        }
    }

    fn draw_reset(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let label = if self.reset_armed { "Click again to reset this page" } else { "Reset this page" };
        let r = rf(x0, y + 16.0, (x0 + self.text_w(label, &self.fonts.body) + 52.0).min(x1), y + 48.0);
        let hot = self.hot == Some(Hit::Reset);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Reset);
        self.fill(r, 6.0, if self.reset_armed { alpha(p.bad, 0.15) } else if hot { p.btn_hot } else { p.btn });
        self.stroke(r, 6.0, if focused { p.accent } else { p.line }, if focused { 2.0 } else { 1.0 });
        let c = if self.reset_armed { p.bad } else { p.text };
        self.text("\u{E72C}", &self.fonts.icon_s, rf(r.left + 10.0, r.top, r.left + 32.0, r.bottom), c);
        self.text(label, &self.fonts.body, rf(r.left + 38.0, r.top, r.right, r.bottom), c);
        self.push_hit(Hit::Reset, r);
    }

    /// Short confirmation at the bottom center of the content area.
    fn draw_status(&self, w: f32, h: f32) {
        if self.status.is_empty() {
            return;
        }
        let p = self.pal;
        let max = w - NAV_W - 140.0;
        let (l1, l2) = self.wrap2(&self.status, &self.fonts.body, max);
        let tw = l2.iter().map(|s| self.text_w(s, &self.fonts.body)).fold(self.text_w(&l1, &self.fonts.body), f32::max).min(max);
        let bh = if l2.is_some() { 58.0 } else { 40.0 };
        let cx = (NAV_W + w) * 0.5;
        let r = rf(cx - (tw + 60.0) * 0.5, h - 20.0 - bh, cx + (tw + 60.0) * 0.5, h - 20.0);
        for i in (1..=5).rev() {
            let g = i as f32 * 1.5;
            self.fill(rf(r.left - g, r.top - g + 3.0, r.right + g, r.bottom + g + 3.0), 10.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.05 });
        }
        self.fill(r, 10.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.0, p.line, 1.0);
        let (glyph, c) = if self.status_ok { ("\u{E73E}", p.ok) } else { ("\u{E7BA}", p.bad) };
        self.text(glyph, &self.fonts.icon_s, rf(r.left + 14.0, r.top, r.left + 34.0, r.bottom), c);
        let ty = r.top + 9.0;
        self.text(&l1, &self.fonts.body, rf(r.left + 42.0, ty, r.right - 8.0, ty + 22.0), p.text);
        if let Some(l2) = l2 {
            self.text(&l2, &self.fonts.body, rf(r.left + 42.0, ty + 19.0, r.right - 8.0, ty + 41.0), p.text);
        }
    }
}

/// Button text of an action, or `None` for rows that simply open something.
fn action_label(a: model::Act) -> Option<&'static str> {
    use model::Act::*;
    Some(match a {
        CheckUpdates | UpdWindowsCheck | UpdAppsCheck => "Check now",
        UpdWindowsInstall => "Install",
        UpdRestart => "Restart",
        UpdAppsAll => "Update all",
        UpdApp(i) => {
            use crate::updates::Step;
            return crate::updates::with(|s| {
                let id = s.app_list.get(i).map(|a| a.id.clone()).unwrap_or_default();
                match s.step(&id) {
                    Some(Step::Working(_) | Step::Done { .. }) => None,
                    Some(Step::Failed(_)) => Some("Try again"),
                    None => Some("Update"),
                }
            });
        }
        ExportBackup => "Back up",
        ImportBackup => "Restore",
        ClearRunHistory => "Clear",
        ShowSystemMode => "Show",
        SetPowerPlan(_) | ApplyWidgetPreset(_) => "Apply",
        GovApplyNow => "Run now",
        GovRestore => "Undo",
        CalSignInGoogle | CalSignInMicrosoft => "Sign in",
        CalSignOut => "Sign out",
        OpenCalendarFeeds => "Add",
        SyncCalendars => "Sync",
        EditDesktopWidgets => "Arrange",
        ChooseWallpaper | ChooseSlideshowFolder | ChoosePhotoFolder => "Browse",
        ChooseScreenshotFolder => "Change",
        NextBackground => "Next",
        ResetScreenshotFolder => "Reset",
        DefaultApps(_) => "Set default",
        _ => return None,
    })
}

/// Actions that remove or overwrite something ask for a second click.
fn needs_confirm(a: model::Act) -> bool {
    use model::Act::*;
    matches!(a, UpdRestart | UpdAppsAll | ImportBackup | ClearRunHistory | CalSignOut | ApplyWidgetPreset(_))
}

/// Whether a click anywhere on the row does something (not just on its control).
fn row_clickable(it: &Item) -> bool {
    if let Kind::Action(a @ (model::Act::UpdInfo | model::Act::UpdApp(_))) = it.kind {
        return action_label(a).is_some();
    }
    matches!(it.kind, Kind::Toggle { .. } | Kind::ListMember { .. } | Kind::LiveToggle(_) | Kind::Action(_))
}

/// Box id of the place search for `text_edit`.
const PLACE_BOX: &str = "settings-place";

struct PlaceRow {
    name: String,
    sub: String,
    /// What is stored; "" = off.
    value: String,
}

struct Picker {
    q: String,
    off: bool,
    now: String,
    rows: Vec<PlaceRow>,
    all: Option<crate::places::Places>,
}

impl Picker {
    /// Rows for the typed text. Without one: automatic, off, and the large cities of this country.
    fn fill(&mut self) {
        use crate::places::{country, last, AUTO};
        const MOST: usize = 8;
        let q = self.q.trim().to_string();
        self.rows.clear();
        if q.is_empty() {
            let here = last().map_or(String::new(), |(p, _)| p.name);
            self.rows.push(PlaceRow { name: "Automatic".into(), sub: if here.is_empty() { "Where this PC is".into() } else { here }, value: AUTO.into() });
            if self.off {
                self.rows.push(PlaceRow { name: "Off".into(), sub: String::new(), value: String::new() });
            }
            if let Some(p) = crate::places::Place::from_setting(&self.now) {
                self.rows.push(PlaceRow { name: p.name, sub: p.region, value: self.now.clone() });
            }
        }
        let Some(all) = &self.all else { return };
        let home = country();
        let found = if q.is_empty() { all.of_country(&home, MOST) } else { all.search(&q, &home, MOST) };
        for p in found {
            if self.rows.len() < MOST && !self.rows.iter().any(|r| r.name == p.name && r.sub == p.region) {
                self.rows.push(PlaceRow { value: p.to_setting(), name: p.name, sub: p.region });
            }
        }
    }
}

/// What the button of a place row shows.
fn place_label(value: &str) -> String {
    use crate::places::{last, Place, AUTO};
    let v = value.trim();
    if v == AUTO {
        let word = crate::lang::tr("Automatic");
        return last().map_or(word.to_string(), |(p, _)| format!("{word} \u{B7} {}", p.name));
    }
    Place::from_setting(v).map_or_else(|| if v.is_empty() { "Off".into() } else { "Choose".into() }, |p| p.name)
}

/// Choices with many or long options use a dropdown so the row text keeps its room.
fn uses_dropdown(it: &Item) -> bool {
    match &it.kind {
        Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
            it.look == Look::Auto && (opts.len() > 3 || opts.iter().map(|(_, l)| l.len()).sum::<usize>() > 34)
        }
        _ => false,
    }
}

/// `RRGGBB` or `R G B`.
fn parse_color(v: &str) -> D2D1_COLOR_F {
    let dec: Vec<u8> = v.split(' ').filter_map(|x| x.parse().ok()).collect();
    if let [r, g, b] = dec[..] {
        return rgb(r, g, b);
    }
    let n = u32::from_str_radix(v, 16).unwrap_or(0);
    rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

/// Physical memory in use and installed, in GB.
fn memory_gb() -> (f32, f32) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: local struct with its size set.
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_err() {
        return (0.0, 0.0);
    }
    let gb = |b: u64| (b as f64 / (1u64 << 30) as f64) as f32;
    (gb(ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys)), gb(ms.ullTotalPhys))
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
        crate::app_frame::show_placed(h, &wp)
    }
}

fn trim_self() {
    crate::log::trim_heaps();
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
                a.drop = None;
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
                a.drop_icons();
                a.drop = None;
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
            let c = char::from_u32(wp.0 as u32).unwrap_or('?'); // half of an emoji counts as text
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let space_ok = c != ' ' || with_app(|a| a.space_types()).unwrap_or(false);
            if !c.is_control() && !ctrl && space_ok {
                with_app(|a| a.type_char(wp.0 as u16));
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
                    with_app(|a| {
                        a.reset_armed = false;
                        a.arm = None;
                    });
                }
                T_TRIM => {
                    let _ = KillTimer(Some(h), T_TRIM);
                    trim_self();
                    return LRESULT(0);
                }
                T_LIVE => {
                    let changed = with_app(|a| {
                        let pid = a.pages[a.page].id;
                        // Wi-Fi, Bluetooth, and sound are read in the background, which repaints when they change
                        match pid {
                            "network" => drop(model::quick_state(model::LiveSwitch::Wifi)),
                            "display" => drop(model::quick_state(model::LiveSwitch::Sound)),
                            _ => {}
                        }
                        if pid != "home" && pid != "performance" && !a.searching() {
                            return false;
                        }
                        let sig = model::live_status_signature();
                        let mem = memory_gb();
                        // Redraw only when something visible changed (memory shows one decimal).
                        let mem_new = pid == "home" && (mem.0 * 10.0).round() != (a.mem.0 * 10.0).round();
                        if sig != a.live_sig || mem_new {
                            a.live_sig = sig;
                            a.shell_ok = sig.0;
                            a.mem = mem;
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
                    if let Some(i) = a.pages.iter().position(|p| p.id.eq_ignore_ascii_case(page_id(&id))) {
                        a.set_page(i);
                    }
                });
                redraw(h);
            }
            if cds.dwData == crate::updates::COPY_PROGRESS && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize / 2).min(400));
                crate::updates::on_progress(String::from_utf16_lossy(units));
                redraw(h);
            }
            LRESULT(1)
        }
        crate::updates::WM_UPDATES => {
            with_app(|a| a.updates_changed());
            redraw(h);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | 0x0320 /* WM_DWMCOLORIZATIONCOLORCHANGED */ => {
            with_app(|a| {
                a.dark = want_dark(&a.store);
                a.pal = palette(a.dark);
                apply_frame(a.h, a.dark, &a.pal);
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
                a.mem = memory_gb();
                if !active {
                    a.drop = None;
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
            mi.ptMinTrackSize.y = 560 * s / 96;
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

/// Page ids from older versions keep working.
fn page_id(id: &str) -> &str {
    match id.trim() {
        "input" => "search",
        id => id,
    }
}

/// Entry point. `--page=<id>` opens a specific page; the ids are in `model::pages`.
pub fn run() -> i32 {
    let _ = crate::log::cleanup_prev_binaries();
    let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
    let mut args = std::env::args().skip_while(|a| a != crate::updates::ARG_INSTALL);
    if args.next().is_some() {
        return crate::updates::run_install(args.next().and_then(|a| a.parse().ok()).unwrap_or(0));
    }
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
            w!("AetherRS Settings"),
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
        let page = wanted.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(page_id(&id)))).unwrap_or(0);
        apply_frame(h, dark, &palette(dark));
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
                heights: Vec::new(),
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
                arm: None,
                drop: None,
                picker: None,
                drop_t: None,
                drop_at: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                tog: None,
                mem: memory_gb(),
                dir: model::install_dir(),
                icons: RefCell::new(Default::default()),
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
            crate::updates::set_window(h);
            app.updates_opened();
            *a.borrow_mut() = Some(app);
        });
        // T_CARET is started on demand by App::set_caret(true) so idle CPU stays ~0%.
        let _ = SetTimer(Some(h), T_LIVE, 2000, None);
        model::quick_window(h);
        if !restore_window(h) {
            // Initial size 1080x740 DIP centered in the work area.
            let (ww, wh) = ((1080.0 * scale) as i32, (740.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            crate::app_frame::show_first(h);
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

