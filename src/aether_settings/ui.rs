//! AetherRS Settings window: navigation + search on the left, grouped settings cards on the right,
//! drawn by the graphics card (`gpu.rs`), with the sky and the small desktop from `scene.rs`. Changes are saved to settings.ini immediately and the shell is asked to reload.

use aether_core::uia;
use super::gpu::{Canvas, Font};
use super::model::setup::Step;
use super::model::{self, Item, Kind, Look, ModuleId, Page, Store};
use super::scene::{self, Backdrop, Hero, Wallpaper, GROUND};
use std::cell::RefCell;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmGetColorizationColor, DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, MonitorFromRect, FW_NORMAL, FW_SEMIBOLD, MONITOR_DEFAULTTONULL, PAINTSTRUCT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[path = "nearby.rs"]
mod nearby;

const CLASS: PCWSTR = w!("AetherRSSettings");
const NAV_W: f32 = 240.0;
/// Compact icon-rail width when Settings is narrower than `NAV_COMPACT_BELOW` (half-screen / compact mode).
const NAV_SLIM: f32 = 56.0;
const NAV_COMPACT_BELOW: f32 = 740.0;
/// Height of the window buttons; the window is moved by the free space beside them.
const TITLE_H: f32 = 36.0;
const ROW_H: f32 = 64.0;
const HEAD_H: f32 = 46.0;
const RESET_H: f32 = 64.0;
const MORE_H: f32 = 78.0;
/// A theme with its small picture: height of the row, width of the picture, and how wide the desktop on it is.
const LOOK_H: f32 = 96.0;
const LOOK_W: f32 = 128.0;
const LOOK_DESK: f32 = 640.0;
const HERO_H: f32 = 238.0;
const STAGE_H: f32 = 214.0;
const MODES_H: f32 = 152.0;
const TILE_H: f32 = 84.0;
const DROP_ROW: f32 = 36.0;
const SECTION_GAP: f32 = 10.0;
/// The least room for one page in the list on the left.
const NAV_STEP_MIN: f32 = 29.0;
/// Where the rows of a page begin; on Home they begin under the sky and move over it.
const CONTENT_TOP: f32 = 116.0;
/// How long a page or a list takes to come in.
const COME_IN_MS: f32 = 240.0;
/// How an AetherRS module lives next to its Windows counterpart (index = `ModuleMode::as_index`).
const MODE_LABELS: [&str; 2] = ["Replaces Windows", "Side by side"];
/// Pages that show the small desktop.
const STAGED: [&str; 6] = ["appearance", "background", "themes", "dock", "notch", "widgets"];
/// One picture of the gallery, and the room between two.
const PIC_H: f32 = 78.0;
const PIC_GAP: f32 = 12.0;
/// Mode cards on Home (index = Smart RAM preset): title, description.
const MODE_CARDS: [(&str, &str); 4] = [
    ("AetherRS only", "Replaces the desktop. Uses the least memory."),
    ("Side by side", "AetherRS and the Windows desktop run together."),
    ("Apps only", "Keep the Windows desktop; use AetherRS apps."),
    ("Windows only", "Turns AetherRS off and brings Windows back."),
];
const STEP_BACK: usize = 0;
const STEP_NEXT: usize = 1;
const STEP_SKIP: usize = 2;
const STEP_UNDO: usize = 3;
/// Height of the bar with these buttons.
const STEPS_H: f32 = 68.0;
const T_STATUS: usize = 1;
const T_CARET: usize = 3;
const T_ARM: usize = 4;
const T_TRIM: usize = 5;
const T_LIVE: usize = 6;
const T_SKY: usize = 7;
/// How often it looks whether the sky may move.
const SKY_MS: u32 = 250;
/// So long the kite flies when Home appears; later only under the mouse.
const SKY_FLIES: std::time::Duration = std::time::Duration::from_secs(4);
const COPY_PAGE: usize = 0x5047; // 'PG': --page from a second instance
const REG_PAGE: &str = "SettingsPage";
const REG_RECT: &str = "SettingsWindow";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Nav(usize),
    /// Toggle expanded navigation drawer when the window is narrow.
    NavToggle,
    /// Click outside the expanded narrow navigation drawer to close it.
    NavClose,
    /// Click the `...` breadcrumb overflow button (Part H1).
    CrumbOverflow,
    /// Click outside the breadcrumb overflow dropdown to close it.
    CrumbClose,
    Search,
    Row(usize),
    Opt(usize, usize),
    Slider(usize, f32, f32),
    /// Numeric stepper decrement/increment/manual-edit/reset on a `Kind::Slider` row.
    NumStep(usize, i32),
    NumEdit(usize),
    NumReset(usize),
    /// Inline Mobile Hotspot card interactive controls (never opens Photos or popup dialogs).
    HotspotField(u8),
    HotspotEye,
    HotspotBand(u8),
    HotspotSave,
    HotspotRefresh,
    /// Docked bottom Guide controls.
    GuidePrev,
    GuideNext,
    GuideClose,
    /// Dropdown button of an entry.
    Drop(usize),
    /// Option in the open dropdown.
    DropItem(usize),
    /// Anywhere outside the open dropdown.
    DropClose,
    /// Button on Home that opens a page.
    Link(usize),
    /// "Check for updates" on Home.
    Update,
    /// Something in a list of networks or devices: row of the page, and line * 8 + part.
    Near(usize, usize),
    More,
    Reset,
    /// The question mark beside the title.
    Help,
    /// While AetherRS is set up: see `STEP_BACK` and its friends.
    Step(usize),
    Min,
    Max,
    Close,
    /// Scrollbar.
    Bar,
    /// State of AetherRS at the lower left.
    Status,
    Toast,
}

/// What an eased value belongs to: a kind, and up to two numbers.
type Key = (u8, usize, usize);
const HOT: u8 = 1;
const NAV: u8 = 2;
const CHOICE: u8 = 3;
const SWITCH: u8 = 4;
const KNOB: u8 = 5;
const ROW: u8 = 6;
const TOAST: u8 = 7;
const CARD: u8 = 8;
const BAR: u8 = 9;

/// One display row: the sky on Home, the small desktop, subheading, setting (page, item), or the page reset button.
#[derive(Clone, PartialEq)]
enum Entry {
    Hero,
    Stage,
    Head(String),
    Row(usize, usize),
    /// "More settings": the number of rows that wait, and whether they are shown.
    More(usize, bool),
    Reset,
    /// The bar at the lower edge while AetherRS is set up. Always the last one; it stands still.
    Steps,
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
    /// What is chosen or on: from the first colour to the second.
    glow: [D2D1_COLOR_F; 2],
}

struct Fonts {
    big: Font,
    title: Font,
    h: Font,
    body: Font,
    small: Font,
    group: Font,
    icon: Font,
    icon_s: Font,
    cap: Font,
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
    /// How far the list of pages is scrolled, and the page it was last moved for.
    nav_scroll: std::cell::Cell<f32>,
    nav_for: std::cell::Cell<usize>,
    /// True when the user toggled the full sidebar drawer open in narrow (< 740 DIP) mode.
    nav_expanded: bool,
    /// Breadcrumb `...` overflow dropdown open state and anchor rect (Part H1).
    crumb_open: bool,
    crumb_at: std::cell::Cell<D2D_RECT_F>,
    crumb_hidden: RefCell<Vec<usize>>,
    anim_t: Option<std::time::Instant>,
    page_t0: Option<std::time::Instant>,
    /// Something moves: pictures follow one another as fast as the screen shows them.
    running: bool,
    /// Values on their way to where they should be, by what they belong to. See `ease`.
    eased: RefCell<std::collections::HashMap<Key, f32>>,
    /// One of them has not arrived yet.
    moving: std::cell::Cell<bool>,
    /// Time since the last picture (s).
    dt: std::cell::Cell<f32>,
    painted: std::time::Instant,
    /// The scrollbar is held at this distance from its upper end.
    drag_bar: Option<f32>,
    /// Upper end of the scrollbar's way, and how long the way is.
    bar_at: std::cell::Cell<(f32, f32)>,
    focus: Option<usize>,
    kb_focus: bool,
    hot: Option<Hit>,
    drag_slider: Option<(usize, f32, f32)>,
    /// Live preview value while dragging a slider so `WM_MOUSEMOVE` stays 120fps without blocking broadcasts.
    drag_val: Option<(usize, i32)>,
    /// Active inline numeric edit on a `Kind::Slider` row: `(entry_idx, buffer)`.
    num_edit: Option<(usize, String)>,
    /// Inline Mobile Hotspot editor state (synced with `qs_link::hotspot()`).
    hs_ssid: String,
    hs_pass: String,
    hs_band: u8,
    hs_show_pass: bool,
    hs_field: u8, // 0=none, 1=ssid, 2=password
    hs_dirty: bool,
    hs_synced: (String, String, u8),
    /// Docked bottom Guide panel state (replaces floating popup guide).
    guide_open: bool,
    guide_step: usize,
    status: String,
    status_ok: bool,
    /// The message is on screen, or coming; false = going.
    toast_on: bool,
    toast_at: std::time::Instant,
    reset_armed: bool,
    /// Pages whose "More settings" are open.
    more: std::collections::HashSet<&'static str>,
    /// "Set up AetherRS": where it is, and how everything was before.
    step: Step,
    before: Option<model::setup::Before>,
    /// The terms of the other apps are accepted too, until the window closes.
    terms_ok: bool,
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
    /// Memory AetherRS uses (MB).
    mem: u32,
    back: Option<Backdrop>,
    /// The sky, while Home is on screen.
    hero: Option<Hero>,
    wallpaper: Wallpaper,
    /// Settings > Background: the pictures, and which one is on the desktop.
    gallery: Vec<std::path::PathBuf>,
    videos: Vec<std::path::PathBuf>,
    /// The networks and Bluetooth devices around, while their page is open.
    near: nearby::Near,
    /// What Bluetooth said last.
    near_said: String,
    /// Row whose shortcut is being pressed now.
    recording: Option<usize>,
    in_use: Option<usize>,
    thumbs: scene::Thumbs,
    /// The theme the small desktop is drawn with just now; None = the settings as they are.
    over: RefCell<Option<std::sync::Arc<model::ThemeLook>>>,
    /// A theme that was just opened from a file: it stays on the small desktop until it is used.
    shown: Option<usize>,
    /// The part of the window the page may draw on.
    page_clip: std::cell::Cell<D2D_RECT_F>,
    /// Wallpaper and accent color (light, dark), looked up once for every picture of the window.
    stage_pic: RefCell<Option<Option<std::sync::Arc<scene::Small>>>>,
    stage_accent: std::cell::Cell<[Option<D2D1_COLOR_F>; 2]>,
    /// The sky may move now.
    flies: bool,
    /// It has not come to rest.
    sky_moving: bool,
    /// Since when Home is in front.
    sky_since: Option<std::time::Instant>,
    active: bool,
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

fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, k: f32) -> D2D1_COLOR_F {
    let m = |x: f32, y: f32| x + (y - x) * k;
    D2D1_COLOR_F { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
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

/// The colours of the logo. Settings always wears them; the desktop and the other apps follow the wallpaper.
fn palette(dark: bool) -> Pal {
    let white = |a: f32| D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a };
    let ink = |a: f32| D2D1_COLOR_F { r: 0.13, g: 0.10, b: 0.36, a };
    let hex = |c: u32| rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    let glow = [hex(0x7B4DF3), hex(0x4B5FEC)];
    if dark {
        Pal {
            bg: hex(GROUND[0]),
            nav_sel: white(0.07),
            card: white(0.055),
            card_hot: white(0.085),
            hover: white(0.05),
            btn: white(0.085),
            btn_hot: white(0.14),
            menu: hex(0x1E1B35),
            track: white(0.20),
            knob: hex(0x3A3560),
            field: white(0.07),
            text: hex(0xF4F2FF),
            sub: hex(0xB7B1D3),
            faint: hex(0x837DA3),
            line: white(0.085),
            accent: hex(0x9A7BFF),
            on_accent: white(1.0),
            ok: hex(0x6FDC8C),
            bad: hex(0xFF8FA3),
            glow,
        }
    } else {
        Pal {
            bg: hex(GROUND[1]),
            nav_sel: ink(0.06),
            card: white(0.82),
            card_hot: white(1.0),
            hover: ink(0.04),
            btn: ink(0.055),
            btn_hot: ink(0.10),
            menu: white(1.0),
            track: ink(0.18),
            knob: white(1.0),
            field: ink(0.055),
            text: hex(0x1B1838),
            sub: hex(0x5C577C),
            faint: hex(0x8E89AC),
            line: ink(0.10),
            accent: hex(0x6E45E8),
            on_accent: white(1.0),
            ok: hex(0x12853A),
            bad: hex(0xC22B47),
            glow,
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

fn make_fonts() -> Fonts {
    let (ui, disp, ic) = (w!("Segoe UI Variable Text"), w!("Segoe UI Variable Display"), w!("Segoe Fluent Icons"));
    let (n, sb) = (FW_NORMAL.0 as i32, FW_SEMIBOLD.0 as i32);
    Fonts {
        big: Font::new(disp, 33.0, sb, false),
        title: Font::new(disp, 30.0, sb, false),
        h: Font::new(disp, 19.0, sb, false),
        body: Font::new(ui, 14.0, n, false),
        small: Font::new(ui, 12.0, n, false),
        group: Font::new(ui, 14.0, sb, false),
        icon: Font::new(ic, 16.0, n, true),
        icon_s: Font::new(ic, 12.0, n, true),
        cap: Font::new(ic, 10.0, n, true),
        center: Font::new(ui, 13.0, n, true),
        pill: Font::new(ui, 12.5, sb, true),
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
        let corner: u32 = if aether_core::corners::part() == 0 { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const u32 as _, 4);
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

    /// True when the active search results include at least one row from page `id`.
    fn search_has_page(&self, id: &str) -> bool {
        self.searching()
            && self
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Row(p, _) if self.pages.get(*p).is_some_and(|pg| pg.id == id)))
    }

    /// Lazily initialize page-backed state (gallery, themes, installed apps) when their rows
    /// become visible through Search, matching normal page navigation.
    fn sync_search_pages(&mut self) {
        if !self.searching() {
            return;
        }
        if self.search_has_page("background") && self.gallery.is_empty() && self.videos.is_empty() {
            self.background_opened();
        }
        if self.search_has_page("themes") {
            if let Some(p) = self.pages.iter().position(|p| p.id == "themes") {
                if self.pages[p].items.is_empty() {
                    self.themes_opened();
                    self.entries = self.arranged();
                }
            }
        }
        if (self.search_has_page("installed") || self.search_has_page("updates"))
            && crate::updates::installed::list().is_none()
        {
            crate::updates::installed::look();
        }
    }

    /// Rebuild the row list for the active page or the search results.
    fn rebuild(&mut self) {
        if self.searching() || self.pages[self.page].id == model::winlist::PAGE {
            model::winlist::start(self.h);
        }
        self.entries = self.arranged();
        self.sync_search_pages();
        self.near_measure();
        self.measure();
        self.drop = None;
        self.recording = None;
        self.arm = None;
        self.eased.borrow_mut().retain(|k, _| matches!(k.0, NAV | TOAST));
        self.focus = None;
        self.reset_armed = false;
        self.scroll = 0.0;
        self.scroll_to = 0.0;
    }

    /// "Set up AetherRS" is open.
    fn setting_up(&self) -> bool {
        self.pages[self.page].id == model::setup::PAGE && !self.searching()
    }

    fn apps_only(&self) -> bool {
        model::smart_preset_state(&self.store) == 2
    }

    /// The page was opened: from its beginning, and it is not opened by itself again.
    fn setup_opened(&mut self) {
        crate::reg::delete_value(crate::reg::OUR_KEY, model::setup::PENDING);
        self.step = Step::How;
        if self.before.is_none() {
            self.before = Some(model::setup::Before::now(&self.store));
        }
        self.themes_opened();
        self.background_opened();
        self.pages[self.page].items = model::setup::setup_items();
        if crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
        }
    }

    /// A button of the bar below.
    fn step_to(&mut self, n: usize) {
        if n == STEP_UNDO {
            if self.arm.take() != Some((usize::MAX, STEP_UNDO)) {
                self.arm = Some((usize::MAX, STEP_UNDO));
                self.set_status("Click again to put everything back as it was before".into(), false);
                // SAFETY: timer owned by this window.
                unsafe {
                    let _ = SetTimer(Some(self.h), T_ARM, 4000, None);
                }
                return;
            }
            let Some(b) = self.before.take() else { return };
            let ok = b.bring_back(&self.store);
            self.before = Some(b);
            self.themes_opened();
            self.background_opened();
            self.changed(if ok { "Everything is as it was" } else { "Not everything could be put back" });
            self.rebuild_keep_scroll();
            return;
        }
        let all = Step::all(self.apps_only());
        let at = all.iter().position(|s| *s == self.step).unwrap_or(0);
        let next = match n {
            STEP_BACK if at > 0 => at - 1,
            STEP_BACK => return,
            STEP_NEXT if at + 1 < all.len() => at + 1,
            _ => {
                // Done or skipped; what was chosen stays.
                self.before = None;
                let home = self.pages.iter().position(|p| p.id == "home").unwrap_or(0);
                return self.set_page(home);
            }
        };
        self.step = all[next];
        self.shown = None;
        self.rebuild();
        if self.kb_focus {
            self.focus = self.entries.len().checked_sub(1); // Enter goes on
        }
        self.hot = None;
        self.page_t0 = Some(std::time::Instant::now());
        self.kick_anim();
    }

    /// Back, how far it is, and the way on: always in sight.
    fn draw_bottom_guide(&self, x0: f32, x1: f32, h: f32) {
        let p = self.pal;
        let gh = 128.0;
        let top = h - gh;
        let bg = if self.dark {
            D2D1_COLOR_F { r: 0.105, g: 0.115, b: 0.142, a: 0.98 }
        } else {
            D2D1_COLOR_F { r: 0.965, g: 0.975, b: 0.992, a: 0.98 }
        };
        self.fill(rf(self.rail_w(), top, x1 + 32.0, h), 0.0, bg);
        self.line(self.rail_w(), top, x1 + 32.0, top, p.line, 1.0);

        let steps = self.guide_steps();
        let total = steps.len().max(1);
        let idx = self.guide_step.min(total - 1);
        let (_, ref st_title, ref st_desc) = steps[idx];

        let card_r = rf(x0, top + 10.0, x1, h - 10.0);
        self.fill(card_r, 12.0, p.card);
        self.stroke(card_r, 12.0, alpha(p.accent, 0.45), 1.2);

        // Header row: Guide badge + step title + step counter + Prev / Next / Close
        let hy0 = card_r.top + 8.0;
        let hy1 = hy0 + 26.0;
        let badge_r = rf(card_r.left + 12.0, hy0 + 2.0, card_r.left + 74.0, hy1 - 2.0);
        self.fill(badge_r, 11.0, alpha(p.accent, if self.dark { 0.24 } else { 0.14 }));
        self.text("GUIDE", &self.fonts.small, rf(badge_r.left + 14.0, badge_r.top + 2.0, badge_r.right, badge_r.bottom), p.accent);

        // Right action buttons: Close | Next | Prev | counter
        let close_r = rf(card_r.right - 74.0, hy0, card_r.right - 10.0, hy1);
        self.fill(close_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::GuideClose)));
        self.stroke(close_r, 7.0, p.line, 1.0);
        self.text("Close", &self.fonts.center, close_r, p.text);
        self.push_hit(Hit::GuideClose, close_r);

        let next_r = rf(close_r.left - 68.0, hy0, close_r.left - 6.0, hy1);
        self.fill(next_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::GuideNext)));
        self.text("Next \u{203A}", &self.fonts.center, next_r, p.text);
        self.push_hit(Hit::GuideNext, next_r);

        let prev_r = rf(next_r.left - 68.0, hy0, next_r.left - 6.0, hy1);
        self.fill(prev_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::GuidePrev)));
        self.text("\u{2039} Prev", &self.fonts.center, prev_r, p.text);
        self.push_hit(Hit::GuidePrev, prev_r);

        let cnt = format!("{} / {}", idx + 1, total);
        let cnt_r = rf(prev_r.left - 54.0, hy0, prev_r.left - 6.0, hy1);
        self.text(&cnt, &self.fonts.center, cnt_r, p.sub);

        let title_r = rf(badge_r.right + 10.0, hy0, cnt_r.left - 8.0, hy1);
        self.text(st_title, &self.fonts.group, title_r, p.text);

        // Body guidance text (2 wrapped lines)
        let bw = (card_r.right - card_r.left - 24.0).max(120.0);
        let (l1, l2) = self.wrap2(st_desc, &self.fonts.body, bw);
        self.text(&l1, &self.fonts.body, rf(card_r.left + 12.0, hy1 + 8.0, card_r.right - 12.0, hy1 + 30.0), p.sub);
        if let Some(l2) = l2 {
            self.text(&l2, &self.fonts.body, rf(card_r.left + 12.0, hy1 + 30.0, card_r.right - 12.0, hy1 + 52.0), p.sub);
        }
    }

    /// Inline Mobile Hotspot card: local Wi-Fi QR (~25% left) + inline editable SSID, Password, Band & Save (~75% right).
    /// Windows 11-style Account Profile Hero Card inside `Accounts > Your info`.
    fn draw_account_hero(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let rh = self.heights[e];
        let card_r = rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0);
        self.fill(card_r, 12.0, p.card);
        self.stroke(card_r, 12.0, p.line, 1.0);

        let acc = model::win_parity::query_account();
        let initial: String = acc
            .username
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "U".into());

        // Circular Fluent avatar on the left
        let av_s = 68.0;
        let av_l = card_r.left + 20.0;
        let av_t = card_r.top + (card_r.bottom - card_r.top - av_s) * 0.5;
        let av_r = rf(av_l, av_t, av_l + av_s, av_t + av_s);
        self.fill(av_r, av_s * 0.5, alpha(p.accent, 0.92));
        self.stroke(av_r, av_s * 0.5, alpha(p.accent, 0.35), 2.5);
        self.text(&initial, &self.fonts.title, rf(av_l + 22.0, av_t + 16.0, av_l + av_s - 4.0, av_t + av_s - 10.0), D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });

        // Identity details on the right
        let tx = av_l + av_s + 20.0;
        let tr = card_r.right - 20.0;
        self.text(&acc.username, &self.fonts.title, rf(tx, card_r.top + 18.0, tr, card_r.top + 50.0), p.text);
        let sub = format!("{} \\ {}  \u{00B7}  Local account", acc.computer, acc.username);
        self.text(&sub, &self.fonts.small, rf(tx, card_r.top + 50.0, tr, card_r.top + 70.0), p.sub);

        // Privilege badge pill (Administrator vs Standard user)
        let (role_lbl, role_col) = if acc.is_admin {
            ("Administrator", rgb(34, 158, 92))
        } else {
            ("Standard user", p.accent)
        };
        let bw = 108.0;
        let br = rf(tx, card_r.top + 74.0, tx + bw, card_r.top + 96.0);
        self.fill(br, 6.0, alpha(role_col, 0.14));
        self.text(role_lbl, &self.fonts.center, br, role_col);
    }

    fn draw_hotspot_card(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let rh = self.heights[e];
        let card_r = rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0);
        self.fill(card_r, 12.0, p.card);
        if self.guide_target_entry() == Some(e) {
            self.stroke(card_r, 12.0, p.accent, 2.0);
        } else {
            self.stroke(card_r, 12.0, p.line, 1.0);
        }

        let h = crate::shell::qs_link::hotspot();
        let busy = crate::shell::qs_link::hotspot_busy();
        let ssid_val = if self.hs_dirty { &self.hs_ssid } else if !h.name.is_empty() { &h.name } else { &self.hs_ssid };
        let pass_val = if self.hs_dirty { &self.hs_pass } else if !h.password.is_empty() { &h.password } else { &self.hs_pass };
        let band_val = if self.hs_dirty { self.hs_band } else { h.band };

        let pad = 14.0f32;
        let inner_w = (card_r.right - card_r.left - pad * 2.0).max(240.0);
        // Left QR pane: ~25% of available content width, clamped to remain scannable without dominating.
        let qr_pane_w = (inner_w * 0.25).clamp(150.0, 204.0);
        let qr_l = card_r.left + pad;
        let qr_t = card_r.top + pad;
        let qr_box_s = (qr_pane_w - 8.0).min(rh - 58.0).max(120.0);
        let qr_r = rf(qr_l, qr_t, qr_l + qr_box_s, qr_t + qr_box_s);

        // Local QR generation directly onto the Direct2D canvas — never opens Photos, never writes password to disk/log.
        let qr_ssid = h.name.trim();
        let qr_pass = h.password.as_str();
        let have_creds = !qr_ssid.is_empty() && !qr_pass.is_empty();
        self.fill(qr_r, 10.0, if have_creds { rgb(255, 255, 255) } else { p.btn });
        self.stroke(qr_r, 10.0, p.line, 1.0);
        if have_creds {
            let payload = crate::tools::qr::wifi_payload(qr_ssid, qr_pass, false);
            if let Ok(mat) = crate::tools::qr::encode_qr(&payload) {
                let quiet = 3.0f32;
                let total_m = mat.size as f32 + quiet * 2.0;
                let cell = (qr_box_s - 10.0) / total_m;
                let ox = qr_r.left + 5.0 + quiet * cell;
                let oy = qr_r.top + 5.0 + quiet * cell;
                let dark_mod = rgb(14, 18, 26);
                for row in 0..mat.size {
                    for col in 0..mat.size {
                        if mat.modules[row * mat.size + col] {
                            let ml = ox + col as f32 * cell;
                            let mt = oy + row as f32 * cell;
                            self.fill(rf(ml, mt, ml + cell + 0.35, mt + cell + 0.35), 0.0, dark_mod);
                        }
                    }
                }
            }
        } else {
            let mid = (qr_r.top + qr_r.bottom) * 0.5;
            self.text(
                "Turn on or save",
                &self.fonts.center,
                rf(qr_r.left + 8.0, mid - 18.0, qr_r.right - 8.0, mid),
                p.sub,
            );
            self.text(
                "hotspot first",
                &self.fonts.center,
                rf(qr_r.left + 8.0, mid, qr_r.right - 8.0, mid + 18.0),
                p.sub,
            );
        }
        let qr_cap = if !have_creds {
            "QR unavailable"
        } else if self.hs_dirty {
            "Shows active config (save to update)"
        } else if h.on {
            "Scan to join active hotspot"
        } else {
            "Scan once hotspot is turned on"
        };
        self.text(qr_cap, &self.fonts.small, rf(qr_l, qr_r.bottom + 5.0, qr_l + qr_box_s + 24.0, qr_r.bottom + 24.0), p.sub);

        // Right pane (~75%): Status + Inline SSID + Password (Show/Hide) + Band + Save / Refresh
        let rx0 = qr_l + qr_box_s + 18.0;
        let rx1 = card_r.right - pad;
        let mut ry = card_r.top + pad;

        // Status line
        let st_badge = if busy {
            ("Updating\u{2026}", rgb(230, 165, 45))
        } else if h.on {
            ("Active", rgb(36, 184, 108))
        } else if h.able {
            ("Ready (Off)", p.sub)
        } else {
            ("Unavailable", rgb(224, 92, 92))
        };
        let b_r = rf(rx0, ry, rx0 + 82.0, ry + 22.0);
        self.fill(b_r, 11.0, alpha(st_badge.1, 0.18));
        self.text(st_badge.0, &self.fonts.center, b_r, st_badge.1);
        let status_info = if !h.said.is_empty() {
            format!("{} connected · {}", h.guests, h.said)
        } else if h.on {
            format!("{} device(s) connected", h.guests)
        } else {
            "Edit credentials below and click Save changes".into()
        };
        self.text(&status_info, &self.fonts.small, rf(b_r.right + 10.0, ry + 2.0, rx1, ry + 22.0), p.sub);
        ry += 30.0;

        // Network name (SSID)
        self.text("Network name (SSID)", &self.fonts.small, rf(rx0, ry, rx0 + 180.0, ry + 16.0), p.sub);
        ry += 17.0;
        let ssid_r = rf(rx0, ry, rx1, ry + 30.0);
        let ssid_hot = self.hs_field == 1;
        self.fill(ssid_r, 7.0, p.btn);
        self.stroke(ssid_r, 7.0, if ssid_hot { p.accent } else { p.line }, if ssid_hot { 1.5 } else { 1.0 });
        let ssid_disp = if ssid_hot {
            format!("{ssid_val}|")
        } else if ssid_val.is_empty() {
            "Enter hotspot network name (1–32 chars)".into()
        } else {
            ssid_val.to_string()
        };
        self.text(&ssid_disp, &self.fonts.body, rf(ssid_r.left + 10.0, ssid_r.top + 4.0, ssid_r.right - 10.0, ssid_r.bottom - 4.0), if ssid_val.is_empty() && !ssid_hot { p.sub } else { p.text });
        self.push_hit(Hit::HotspotField(1), ssid_r);
        ry += 36.0;

        // Password + Show/Hide toggle
        self.text("Network password (8–63 characters)", &self.fonts.small, rf(rx0, ry, rx0 + 240.0, ry + 16.0), p.sub);
        ry += 17.0;
        let eye_w = 72.0;
        let pass_r = rf(rx0, ry, rx1 - eye_w - 6.0, ry + 30.0);
        let eye_r = rf(pass_r.right + 6.0, ry, rx1, ry + 30.0);
        let pass_hot = self.hs_field == 2;
        self.fill(pass_r, 7.0, p.btn);
        self.stroke(pass_r, 7.0, if pass_hot { p.accent } else { p.line }, if pass_hot { 1.5 } else { 1.0 });
        let pass_disp = if self.hs_show_pass {
            if pass_hot { format!("{pass_val}|") } else if pass_val.is_empty() { "Enter password".into() } else { pass_val.to_string() }
        } else if pass_val.is_empty() {
            if pass_hot { "|".into() } else { "Enter password".into() }
        } else {
            let dots = "\u{2022}".repeat(pass_val.chars().count().min(32));
            if pass_hot { format!("{dots}|") } else { dots }
        };
        self.text(&pass_disp, &self.fonts.body, rf(pass_r.left + 10.0, pass_r.top + 4.0, pass_r.right - 10.0, pass_r.bottom - 4.0), if pass_val.is_empty() && !pass_hot { p.sub } else { p.text });
        self.push_hit(Hit::HotspotField(2), pass_r);

        self.fill(eye_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::HotspotEye)));
        self.stroke(eye_r, 7.0, p.line, 1.0);
        self.text(if self.hs_show_pass { "Hide" } else { "Show" }, &self.fonts.center, eye_r, p.text);
        self.push_hit(Hit::HotspotEye, eye_r);
        ry += 38.0;

        // Network band (only show supported bands!) + Save / Refresh actions on the bottom row
        let mut bx = rx0;
        let mut bands: Vec<(u8, &str)> = vec![(0, "Auto")];
        if h.band_24_ok {
            bands.push((1, "2.4 GHz"));
        }
        if h.band_5_ok {
            bands.push((2, "5 GHz"));
        }
        for (bid, blbl) in bands {
            let bw = (self.text_w(blbl, &self.fonts.small) + 20.0).max(52.0);
            let br = rf(bx, ry + 2.0, bx + bw, ry + 30.0);
            let sel = band_val == bid;
            self.fill(br, 7.0, if sel { alpha(p.accent, 0.22) } else { mix(p.btn, p.btn_hot, self.heat(Hit::HotspotBand(bid))) });
            self.stroke(br, 7.0, if sel { p.accent } else { p.line }, if sel { 1.3 } else { 1.0 });
            self.text(blbl, &self.fonts.center, br, if sel { p.accent } else { p.text });
            self.push_hit(Hit::HotspotBand(bid), br);
            bx += bw + 6.0;
        }

        let save_w = 112.0;
        let ref_w = 78.0;
        let save_r = rf(rx1 - save_w, ry + 2.0, rx1, ry + 30.0);
        let ref_r = rf(save_r.left - ref_w - 6.0, ry + 2.0, save_r.left - 6.0, ry + 30.0);
        self.fill(ref_r, 7.0, mix(p.btn, p.btn_hot, self.heat(Hit::HotspotRefresh)));
        self.stroke(ref_r, 7.0, p.line, 1.0);
        self.text("Refresh", &self.fonts.center, ref_r, p.text);
        self.push_hit(Hit::HotspotRefresh, ref_r);

        self.fill(save_r, 7.0, p.accent);
        self.text("Save changes", &self.fonts.center, save_r, p.on_accent);
        self.push_hit(Hit::HotspotSave, save_r);
    }

    fn draw_steps(&self, x0: f32, x1: f32, h: f32) {
        let p = self.pal;
        let top = h - STEPS_H;
        self.fill(rf(self.rail_w(), top, x1 + 32.0, h), 0.0, p.bg);
        self.line(x0, top, x1, top, p.line, 1.0);
        let all = Step::all(self.apps_only());
        let at = all.iter().position(|s| *s == self.step).unwrap_or(0);
        let (t, b) = (top + 16.0, top + 52.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Steps);
        let button = |hit: usize, label: &str, x: f32, from_right: bool, main: bool| {
            let w = (self.text_w(label, &self.fonts.pill) + 40.0).max(92.0);
            let r = if from_right { rf(x - w, t, x, b) } else { rf(x, t, x + w, b) };
            let k = self.heat(Hit::Step(hit));
            if main {
                self.glow(r, 9.0, 1.0);
                self.fill(r, 9.0, D2D1_COLOR_F { a: 0.12 * k, ..p.on_accent });
            } else {
                self.fill(r, 9.0, mix(p.btn, p.btn_hot, k));
            }
            if main && focused {
                self.stroke(rf(r.left - 3.0, r.top - 3.0, r.right + 3.0, r.bottom + 3.0), 11.0, p.accent, 2.0);
            }
            self.text(label, &self.fonts.pill, r, if main { p.on_accent } else { p.text });
            self.push_hit(Hit::Step(hit), r);
            r
        };
        let last = at + 1 == all.len();
        let next = button(STEP_NEXT, if last { "Done" } else { "Next" }, x1, true, true);
        let mut left = next.left - 10.0;
        if !last {
            left = button(STEP_SKIP, "Skip", left, true, false).left - 10.0;
        }
        let mut x = x0;
        if at > 0 {
            x = button(STEP_BACK, "Back", x, false, false).right + 18.0;
        }
        for n in 0..all.len() {
            let k = self.ease((CHOICE, usize::MAX, n), f32::from(n == at), 14.0);
            let r = rf(x, (t + b) * 0.5 - 4.0, x + 8.0 + 14.0 * k, (t + b) * 0.5 + 4.0);
            self.fill(r, 4.0, mix(p.track, p.accent, k));
            x = r.right + 7.0;
        }
        let undo = "Undo everything";
        let w = self.text_w(undo, &self.fonts.small) + 24.0;
        if x + 10.0 + w < left {
            let r = rf(x + 10.0, t + 4.0, x + 10.0 + w, b - 4.0);
            self.fill(r, 8.0, alpha(p.btn_hot, self.heat(Hit::Step(STEP_UNDO))));
            self.text(undo, &self.fonts.small, rf(r.left + 12.0, (t + b) * 0.5 - 9.0, r.right, (t + b) * 0.5 + 9.0), p.sub);
            self.push_hit(Hit::Step(STEP_UNDO), r);
        }
    }

    /// Install an app after its terms were shown, or the apps of another PC.
    fn get_app(&mut self, a: model::Act) {
        use crate::updates::{bundle, with, Step as Now};
        let tr = crate::lang::tr;
        let line = |a: &str, b: &str| format!("{}\n{}", tr(a), tr(b));
        let model::Act::GetApp(i) = a else {
            let Some(file) = model::choose_backup(self.h) else { return };
            let Some(list) = model::apps_in_backup(&file) else {
                return self.set_status("This file has no list of apps. Back up the settings on the old PC again".into(), false);
            };
            let rows = bundle::take_over(&list);
            self.pages[self.page].items = model::setup::setup_items();
            self.rebuild_keep_scroll();
            if rows.is_empty() {
                return self.set_status("All apps in this list are on this PC already".into(), true);
            }
            let names: Vec<String> = rows.iter().filter_map(|i| bundle::at(*i)).map(|a| a.1).collect();
            let more = names.len().saturating_sub(12);
            let shown = names.iter().take(12).cloned().collect::<Vec<_>>().join(", ") + &if more > 0 { format!(" + {more}") } else { String::new() };
            let text = format!(
                "{shown}\n\n{}",
                tr("Passwords, accounts, and the files inside the apps do not come along. Each app has terms of its maker; by installing it you accept them.")
            );
            let title = tr("Install {} apps?").replace("{}", &names.len().to_string());
            let buttons = [
                (100, line("Install them all", "One after the other. You can go on working, and stop each of them")),
                (101, line("I choose myself", "They are listed here, each with a button")),
            ];
            if crate::to_windows::dialog(&title, &text, &buttons, None).0 == 100 {
                bundle::get(&rows);
                self.set_status("Your apps are being installed".into(), true);
            }
            return;
        };
        let Some((id, name)) = bundle::at(i) else { return };
        // Pausing, going on, and trying again need no question.
        if with(|s| s.step(&id).is_some_and(|s| !matches!(s, Now::Done { .. }))) {
            return self.set_status(model::run_action(a), true);
        }
        let offer = bundle::OFFERS.get(i);
        let title = tr("Install {}?").replace("{}", &name);
        let text = tr("It comes from its maker, through the Windows Package Manager. By installing it you accept its terms.");
        // Several apps in a row: one click each, once the user has said so.
        while !(self.terms_ok && offer.is_some()) {
            let mut buttons = vec![(100, tr("Install").into_owned())];
            if offer.is_some() {
                buttons.push((101, tr("Read the terms first").into_owned()));
            }
            let (pressed, same) = crate::to_windows::dialog(&title, &text, &buttons, Some(&tr("The same for the other apps in this list")));
            match pressed {
                100 => {
                    self.terms_ok = same;
                    break;
                }
                101 => {
                    model::open(offer.map_or("", |o| o.terms));
                }
                _ => return,
            }
        }
        let said = model::run_action(a);
        self.set_status(said, true);
    }

    /// Settings > Workspaces.
    fn space(&mut self, a: model::Act) {
        use model::{spaces, Act};
        let tr = crate::lang::tr;
        let here = spaces::now(&self.store);
        let mine = here.clone().unwrap_or_default();
        let ask = |now: &str| crate::app_frame::prompt_text(self.h, &tr("Workspace"), &tr("Name"), now).map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let r = match a {
            Act::SpaceGo(i) => match spaces::names().get(i) {
                Some(n) => spaces::go(&self.store, n),
                None => return,
            },
            Act::SpaceReady(i) => match spaces::READY.get(i) {
                Some((n, colors, _)) => spaces::add(&self.store, &tr(n), colors),
                None => return,
            },
            Act::SpaceNew => match ask("") {
                Some(n) => spaces::add(&self.store, &n, ""),
                None => return,
            },
            Act::SpaceName => match ask(&mine) {
                Some(n) => spaces::rename(&self.store, &n),
                None => return,
            },
            Act::SpaceDelete => {
                let others: Vec<String> = spaces::names().into_iter().filter(|n| Some(n) != here.as_ref()).collect();
                let buttons: Vec<(i32, String)> = others.iter().enumerate().map(|(i, n)| (100 + i as i32, n.clone())).collect();
                let pressed = crate::to_windows::dialog(&tr("Which workspace shall be deleted?"), &tr("Its look, widgets, and list of apps are gone then. Your files and the apps themselves stay."), &buttons, None).0;
                match others.get(usize::try_from(pressed - 100).unwrap_or(usize::MAX)) {
                    Some(n) if spaces::delete(&self.store, n) => Ok(format!("Deleted: {n}")),
                    Some(_) => Err("The workspace could not be deleted".into()),
                    None => return,
                }
            }
            Act::SpaceApp => match model::pick_program(self.h) {
                Some(p) if spaces::add_app(&mine, &p) => Ok("It opens with this workspace from now on".into()),
                Some(_) => Err("It is on the list already, or the list is full".into()),
                None => return,
            },
            Act::SpaceAppRemove(i) => {
                spaces::remove_app(&mine, i);
                Ok("Removed from the list".into())
            }
            _ => {
                spaces::set_opens_apps(&mine, !spaces::opens_apps(&mine));
                Ok(String::new())
            }
        };
        self.store.clear_cache();
        if let Some(p) = self.pages.iter().position(|p| p.id == "workspaces") {
            self.pages[p].items = spaces::items();
        }
        match r {
            Ok(s) if s.is_empty() => {}
            Ok(s) => self.changed(&s),
            Err(s) => self.set_status(s, false),
        }
        self.wallpaper.invalidate();
        self.rebuild_keep_scroll();
    }

    /// Open or close the rest of the page.
    fn toggle_more(&mut self) {
        let id = self.pages[self.page].id;
        if !self.more.remove(id) {
            self.more.insert(id);
        }
        self.rebuild_keep_scroll();
    }

    /// The rows of the page, or what the search found.
    fn arranged(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut last = String::new();
        if self.searching() {
            for (p, pg) in self.pages.iter().enumerate().filter(|(_, pg)| !model::HUBS.iter().any(|h| h.id == pg.id)) {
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
            if self.setting_up() {
                let only = self.apps_only();
                if self.step.staged(only) {
                    out.push(Entry::Stage);
                }
                for (p, i) in self.step.entries(only, &self.pages) {
                    let g = self.pages[p].items[i].group;
                    if self.step == Step::Apps && g != last {
                        last = g.to_string();
                        out.push(Entry::Head(last.clone()));
                    }
                    out.push(Entry::Row(p, i));
                }
                out.push(Entry::Steps);
                return out;
            }
            if pg.id == "home" {
                out.push(Entry::Hero);
            } else if STAGED.contains(&pg.id) {
                out.push(Entry::Stage);
            }
            let all = self.store.get("shell", "advanced").is_some_and(|v| v.trim() == "1");
            let wait = if all { Vec::new() } else { model::simple::waiting(pg, |it| self.store.req_ok(it)) };
            let mut rows = |out: &mut Vec<Entry>, later: bool| {
                last.clear();
                for (i, it) in pg.items.iter().enumerate().filter(|(i, _)| wait.contains(i) == later) {
                    if !it.group.is_empty() && it.group != last {
                        last = it.group.to_string();
                        out.push(Entry::Head(last.clone()));
                    }
                    out.push(Entry::Row(self.page, i));
                }
            };
            rows(&mut out, false);
            if !wait.is_empty() {
                let open = self.more.contains(pg.id);
                out.push(Entry::More(wait.len(), open));
                if open {
                    rows(&mut out, true);
                }
            }
            if pg.items.iter().any(Item::resettable) {
                out.push(Entry::Reset);
            }
        }
        out
    }

    /// Where every row stands, and how high it is.
    fn measure(&mut self) {
        // A page whose first rows have no heading needs some room under the small desktop.
        let pg_starts_plain = matches!(self.entries.get(1), Some(Entry::Row(..)));
        let mut y = 0.0;
        let mut tops = Vec::with_capacity(self.entries.len());
        let mut heights = Vec::with_capacity(self.entries.len());
        for (n, e) in self.entries.iter().enumerate() {
            let (h, after) = match e {
                Entry::Hero => (HERO_H - 14.0, 0.0),
                Entry::Stage => (STAGE_H, if pg_starts_plain { 14.0 } else { 0.0 }),
                // The first heading sits right under the page title.
                Entry::Head(_) => (if n == 0 { HEAD_H - 12.0 } else { HEAD_H }, 0.0),
                Entry::Row(p, i) => {
                    let it = &self.pages[*p].items[*i];
                    match (&it.kind, it.look) {
                        (Kind::SmartPreset, _) => (MODES_H, 0.0),
                        (Kind::HotspotCard, _) => (258.0, 0.0),
                        (Kind::AccountHero, _) => (116.0, 0.0),
                        (_, Look::SwitchTiles) => (ROW_H + TILE_H + 42.0, 0.0),
                        (Kind::Action(model::Act::ApplyTheme(_)), _) => (LOOK_H, 0.0),
                        (k @ (Kind::Gallery | Kind::Videos), _) => (ROW_H + self.shelf(k).len().div_ceil(model::gallery::ACROSS) as f32 * (PIC_H + PIC_GAP) + 8.0, 0.0),
                        (k, _) if nearby::in_list(k) && self.near_page() => (self.near.height(k), 0.0),
                        _ => (ROW_H, 0.0),
                    }
                }
                Entry::More(..) => (MORE_H, 0.0),
                Entry::Reset => (RESET_H, 0.0),
                Entry::Steps => (0.0, 0.0),
            };
            tops.push(y);
            heights.push(h);
            y += h + after;
        }
        self.tops = tops;
        self.heights = heights;
        self.total_h = y;
    }

    /// Something changed in Settings > Updates: new rows, same place on the page.
    /// The list of all settings of Windows is there (model::winlist).
    fn windows_list_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == model::winlist::PAGE) else { return };
        self.pages[p].items = model::winlist::items();
        if self.page != p && !self.searching() {
            return;
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    fn updates_changed(&mut self) {
        let mut need_rebuild = false;
        if let Some(p) = self.pages.iter().position(|p| p.id == "updates") {
            let items = model::update_items();
            let old = &self.pages[p].items;
            let act = |i: &Item| if let Kind::Action(a) = i.kind { Some(a) } else { None };
            let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && act(a) == act(b));
            self.pages[p].items = items;
            if !same && (self.page == p || self.searching()) {
                need_rebuild = true;
            }
        }
        if let Some(p) = self.pages.iter().position(|p| p.id == "update_history") {
            let items = model::update_history_items();
            let old = &self.pages[p].items;
            let same = old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.title == b.title && a.desc == b.desc);
            self.pages[p].items = items;
            if !same && (self.page == p || self.searching()) {
                need_rebuild = true;
            }
        }
        if !need_rebuild {
            return;
        }
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// Keys pressed while a shortcut is being chosen. true = used.
    fn record_keys(&mut self, vk: u16) -> bool {
        use crate::shell::personal::{keys_allowed, keys_text};
        let Some(e) = self.recording else { return false };
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        if matches!(VIRTUAL_KEY(vk), VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN) {
            return true; // more is coming
        }
        self.recording = None;
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return true };
        let it = self.item(p, i);
        let (sec, key, title) = (it.sec, it.key, it.title);
        let mods = [(VK_LWIN, 8), (VK_RWIN, 8), (VK_CONTROL, 2), (VK_MENU, 1), (VK_SHIFT, 4)].into_iter().filter(|k| held(k.0)).fold(0u32, |m, k| m | k.1);
        if mods == 0 && VIRTUAL_KEY(vk) == VK_ESCAPE {
            return true;
        }
        let value = if mods == 0 && matches!(VIRTUAL_KEY(vk), VK_BACK | VK_DELETE) {
            None
        } else {
            match keys_text(mods, u32::from(vk)).filter(|_| keys_allowed(mods, u32::from(vk))) {
                Some(t) => Some(t),
                None => {
                    self.set_status("Use the Windows key, or two of Ctrl, Alt, and Shift with another key".into(), false);
                    return true;
                }
            }
        };
        // The same keys can only do one thing.
        let twin = value.as_ref().and_then(|v| {
            self.pages.iter().flat_map(|p| &p.items).find(|o| matches!(o.kind, Kind::Keys) && o.key != key && self.store.get(o.sec, o.key).as_deref() == Some(v)).map(|o| o.title)
        });
        if let Some(o) = twin {
            self.set_status(format!("Already used for: {}", crate::lang::tr(o)), false);
            return true;
        }
        if value.is_some() {
            if let Some(msg) = crate::shell::personal::shortcut_conflict(mods, u32::from(vk)) {
                self.set_status(msg, false);
                return true;
            }
        }
        if self.store.set(sec, key, value.as_deref()) {
            self.changed(&format!("{title}: {}", value.unwrap_or_else(|| "None".into())));
        }
        true
    }

    /// Settings > Windows & shortcuts, and the accent color: rows that need a dialog or the list of rules.
    fn own(&mut self, a: model::Act) {
        use crate::shell::personal::{rules_load, rules_save};
        match a {
            model::Act::ConvertIconTheme => match model::themes::convert_icon_theme_dialog(self.h) {
                Ok(msg) if !msg.is_empty() => {
                    self.set_status(msg, true);
                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "themes") {
                        self.pages[pg].items = model::themes::theme_items();
                    }
                    self.rebuild();
                }
                Ok(_) => {}
                Err(e) => self.set_status(e, false),
            },
            model::Act::AddonRemove(i) => {
                let file = crate::addons::file();
                let all = crate::addons::programs(&file);
                if let Some(p) = all.get(i) {
                    let _ = crate::addons::remove(&file, &p.path);
                    let _ = self.store.set(crate::addons::SECTION, &p.key(), None);
                    self.changed(&format!("Removed add-on: {}", p.name));
                }
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                    self.pages[pg].items = model::addon_items();
                }
                self.rebuild();
            }
            model::Act::StoreInstallCatalog(i) => {
                if let Some(item) = crate::addon_store::STORE_CATALOG.get(i) {
                    match crate::addon_store::apply_catalog_item(item) {
                        Ok(res) if res.starts_with("theme:") => {
                            let name = &res["theme:".len()..];
                            match model::themes::apply_theme_by_name(&self.store, name) {
                                Ok(say) if !say.is_empty() => self.changed(&say),
                                Ok(_) => {}
                                Err(e) => self.set_status(e, false),
                            }
                        }
                        Ok(msg) => {
                            self.store.clear_cache();
                            self.changed(&msg);
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::StoreInstallFile => {
                use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
                use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
                use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
                let picked: Option<std::path::PathBuf> = unsafe {
                    let dlg: IFileOpenDialog = match CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                        Ok(d) => d,
                        Err(_) => {
                            self.set_status("Could not open file picker".into(), false);
                            return;
                        }
                    };
                    let _ = dlg.SetOptions(FOS_FORCEFILESYSTEM);
                    let _ = dlg.SetTitle(w!("Install AetherRS Add-on (.aetheraddon)"));
                    let spec = [
                        COMDLG_FILTERSPEC { pszName: w!("AetherRS Add-on (*.aetheraddon)"), pszSpec: w!("*.aetheraddon") },
                        COMDLG_FILTERSPEC { pszName: w!("All files (*.*)"), pszSpec: w!("*.*") },
                    ];
                    let _ = dlg.SetFileTypes(&spec);
                    if dlg.Show(Some(self.h)).is_ok() {
                        dlg.GetResult().ok().and_then(|it| {
                            let p = it.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                            let s = p.to_string().ok();
                            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
                            s.map(std::path::PathBuf::from)
                        })
                    } else {
                        None
                    }
                };
                if let Some(path) = picked {
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            match crate::addon_store::install_package_into(&bytes, &crate::addon_store::addons_root(), false) {
                                Ok(m) => {
                                    self.changed(&format!("Installed {} v{} ({})", m.name, m.version, m.kind.label()));
                                    if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                        self.pages[pg].items = model::addon_items();
                                    }
                                    self.rebuild();
                                }
                                Err(e) => self.set_status(e, false),
                            }
                        }
                        Err(e) => self.set_status(format!("Cannot read package: {e}"), false),
                    }
                }
            }
            model::Act::StoreUninstallPkg(i) => {
                let root = crate::addon_store::addons_root();
                let list = crate::addon_store::list_installed_in(&root);
                if let Some((m, _)) = list.get(i) {
                    match crate::addon_store::uninstall_addon_in(&m.id, &root) {
                        Ok(()) => {
                            self.changed(&format!("Uninstalled {}", m.name));
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::StoreRollbackPkg(i) => {
                let root = crate::addon_store::addons_root();
                let list = crate::addon_store::list_installed_in(&root);
                if let Some((m, _)) = list.get(i) {
                    match crate::addon_store::rollback_addon_in(&m.id, &root) {
                        Ok(prev) => {
                            self.changed(&format!("Rolled back {} to v{}", prev.name, prev.version));
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                                self.pages[pg].items = model::addon_items();
                            }
                            self.rebuild();
                        }
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::StoreReportPkg(i) => {
                let root = crate::addon_store::addons_root();
                let list = crate::addon_store::list_installed_in(&root);
                if let Some((m, _)) = list.get(i) {
                    let url = crate::addon_store::report_issue_url(&m.id, &m.version);
                    let wurl = crate::wide::to_wide_z(&url);
                    unsafe {
                        let _ = windows::Win32::UI::Shell::ShellExecuteW(
                            Some(self.h),
                            w!("open"),
                            PCWSTR(wurl.as_ptr()),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            SW_SHOWNORMAL,
                        );
                    }
                    self.set_status("Opened report page in your browser (no personal data sent)".into(), true);
                }
            }
            model::Act::RuleToggle(i) => {
                let path = crate::addon_store::rules_path();
                let rules = crate::addon_store::load_rules(&path);
                if let Some(r) = rules.get(i) {
                    if let Some(on) = crate::addon_store::toggle_rule(&r.id) {
                        self.changed(&format!("{}: {}", r.name, if on { "Active" } else { "Off" }));
                        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                            self.pages[pg].items = model::addon_items();
                        }
                        self.rebuild();
                    }
                }
            }
            model::Act::AddonSafeModeToggle => {
                let next = !crate::addons::is_safe_mode();
                let _ = crate::addons::set_safe_mode(next);
                self.changed(if next {
                    "Add-ons Safe Mode enabled — all external add-ons paused"
                } else {
                    "Add-ons Safe Mode disabled — external add-ons resumed"
                });
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
                    self.pages[pg].items = model::addon_items();
                }
                self.rebuild();
            }
            model::Act::AddonSandboxProbe => {
                let p = crate::addon_sandbox::probe_appcontainer();
                self.set_status(
                    format!(
                        "AppContainer sandbox: {} ({})",
                        if p.supported && p.profile_created && p.sid_derived { "Available" } else { "Unavailable" },
                        p.notes
                    ),
                    p.supported && p.profile_created,
                );
            }
            model::Act::KeysReset => {
                for (id, _) in crate::shell::personal::ACTIONS {
                    let _ = self.store.set("keys", id, None);
                }
                for n in 1..=crate::shell::personal::APP_SLOTS {
                    let _ = self.store.set("keys", &format!("app{n}"), None);
                }
                self.changed("All custom shortcuts reset to default");
            }
            model::Act::RuleRemove(i) => {
                let mut r = rules_load();
                if i < r.len() {
                    let name = r.remove(i).exe;
                    if rules_save(&r) {
                        self.changed(&format!("Removed: {name}"));
                    }
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "windows") {
                    self.pages[p].items = model::window_items();
                }
                self.rebuild();
            }
            model::Act::NeverSlowAdd | model::Act::NeverSlowRemove(_) => {
                let mut v = model::never_slow();
                if let model::Act::NeverSlowRemove(i) = a {
                    if i < v.len() {
                        v.remove(i);
                    }
                } else if let Some(p) = model::pick_program(self.h) {
                    let link = p.to_ascii_lowercase().ends_with(".lnk");
                    let p = if link { crate::shell::core_c1::shell_link_target(&p).unwrap_or_default() } else { p };
                    let n = crate::gov_logic::never_name(&p);
                    if !n.is_empty() && !v.contains(&n) {
                        v.push(n);
                    }
                } else {
                    return;
                }
                if self.store.set("governor", "never", Some(&v.join("|"))) {
                    self.changed("Saved");
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "performance") {
                    self.pages[p].items = model::performance_items();
                }
                self.rebuild();
            }
            model::Act::WindowsAppRemove(i) => {
                if let Some(t) = crate::to_windows::always_list().get(i) {
                    if crate::to_windows::set_always(t, false) {
                        self.changed(&format!("Removed: {}", crate::to_windows::always_name(t)));
                    }
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "windows") {
                    self.pages[p].items = model::window_items();
                }
                self.rebuild();
            }
            model::Act::KeyApp(n) => {
                if let Some(p) = model::pick_program(self.h) {
                    if self.store.set("keys", &format!("app{n}path"), Some(&p)) {
                        self.changed(&format!("App {n}: {}", p.rsplit('\\').next().unwrap_or(&p)));
                    }
                }
            }
            model::Act::NetForgetProfile(idx) => {
                let profiles = model::net_info::snapshot().wifi_known;
                let Some(p) = profiles.get(idx) else {
                    self.set_status("Wi-Fi profile list changed — refreshing".into(), true);
                    model::net_info::refresh_async(true);
                    return;
                };
                match model::net_info::forget_wifi_profile(p) {
                    Ok(msg) => {
                        self.set_status(msg, true);
                        for id in ["net_wifi", "net_wifi_known"] {
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == id) {
                                self.pages[pg].items = if id == "net_wifi" {
                                    model::wifi_page_items()
                                } else {
                                    model::wifi_known_items()
                                };
                            }
                        }
                        self.rebuild();
                        self.near_opened();
                    }
                    Err(e) => self.set_status(e, false),
                }
            }
            model::Act::EthEditIp => {
                let s = model::net_info::snapshot();
                let cur = if s.ethernet_dhcp || s.ethernet_ipv4.is_empty() {
                    "dhcp".to_string()
                } else {
                    format!("{} {} {}", s.ethernet_ipv4, s.ethernet_subnet, s.ethernet_gateway).trim().to_string()
                };
                if let Some(spec) = crate::app_frame::prompt_text(
                    self.h,
                    "Edit IP assignment",
                    "Enter \"dhcp\" for Automatic, or \"<IPv4> <SubnetMask> [Gateway]\":",
                    &cur,
                ) {
                    let msg = model::net_info::apply_ethernet_ip(&spec);
                    self.set_status(msg, true);
                }
            }
            model::Act::EthEditDns => {
                let s = model::net_info::snapshot();
                let cur = if s.ethernet_dns.is_empty() { "dhcp".to_string() } else { s.ethernet_dns };
                if let Some(spec) = crate::app_frame::prompt_text(
                    self.h,
                    "Edit DNS server assignment",
                    "Enter \"dhcp\" for Automatic, or \"<PrimaryDNS> [SecondaryDNS]\" (e.g. 1.1.1.1 1.0.0.1):",
                    &cur,
                ) {
                    let msg = model::net_info::apply_ethernet_dns(&spec);
                    self.set_status(msg, true);
                }
            }
            model::Act::NetForgetWifi => {
                let profiles = model::net_info::snapshot().wifi_known;
                if profiles.is_empty() {
                    self.set_status("No saved Wi-Fi network profiles found".into(), true);
                    return;
                }
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (i, p) in profiles.iter().enumerate() {
                    let w = crate::wide::to_wide_z(&format!("Forget {p}"));
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + i, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(p) = cmd.checked_sub(1).and_then(|i| profiles.get(i)) {
                    match model::net_info::forget_wifi_profile(p) {
                        Ok(msg) => self.set_status(msg, true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::HotspotConfig => {
                let h = crate::shell::qs_link::hotspot();
                let Some(ssid) = crate::app_frame::prompt_text(
                    self.h,
                    "Mobile Hotspot network name",
                    "Enter Wi-Fi hotspot SSID (1–32 characters):",
                    &h.name,
                ) else {
                    return;
                };
                let Some(pass) = crate::app_frame::prompt_text(
                    self.h,
                    "Mobile Hotspot password",
                    "Enter Wi-Fi hotspot password (8–63 characters):",
                    &h.password,
                ) else {
                    return;
                };
                crate::shell::qs_link::hotspot_name(ssid, pass);
                self.set_status("Updating Mobile Hotspot credentials\u{2026}".into(), true);
            }
            model::Act::ProxySetScript => {
                let cur = model::net_info::snapshot().proxy_script;
                if let Some(url) = crate::app_frame::prompt_text(
                    self.h,
                    "Proxy setup script",
                    "Enter PAC script URL (leave empty to clear):",
                    &cur,
                ) {
                    let msg = model::net_info::set_proxy_script(&url);
                    self.set_status(msg, true);
                }
            }
            model::Act::ProxySetManual => {
                let cur = model::net_info::snapshot().proxy_server;
                if let Some(srv) = crate::app_frame::prompt_text(
                    self.h,
                    "Manual proxy server",
                    "Enter proxy address and port (e.g. 127.0.0.1:8080):",
                    &cur,
                ) {
                    let on = !srv.trim().is_empty();
                    let msg = model::net_info::set_proxy_manual(on, Some(&srv), None);
                    self.set_status(msg, true);
                }
            }
            model::Act::ProxySetBypass => {
                let cur = model::net_info::snapshot().proxy_bypass;
                if let Some(list) = crate::app_frame::prompt_text(
                    self.h,
                    "Proxy bypass list",
                    "Semicolon-separated hosts to bypass proxy (e.g. localhost;127.0.0.1;<local>):",
                    &cur,
                ) {
                    let on = model::net_info::snapshot().proxy_manual_on;
                    let msg = model::net_info::set_proxy_manual(on, None, Some(&list));
                    self.set_status(msg, true);
                }
            }
            model::Act::AboutRenamePc => {
                let cur = model::about_info::snapshot()
                    .map(|s| s.device_name)
                    .unwrap_or_default();
                if let Some(name) = crate::app_frame::prompt_text(
                    self.h,
                    "Rename this PC",
                    "Enter a new PC name (1–15 letters, numbers, or hyphens; restart required):",
                    &cur,
                ) {
                    match model::about_info::rename_pc(self.h, &name) {
                        Ok(msg) => self.set_status(msg, true),
                        Err(e) => self.set_status(e, false),
                    }
                }
            }
            model::Act::AboutCopy => {
                if let Some(s) = model::about_info::snapshot() {
                    let net = model::net_info::snapshot().adapters_short;
                    let text = model::about_info::copyable_summary(&s, &net);
                    if model::about_info::copy_to_clipboard(&text) {
                        self.set_status("Copied device and Windows specifications to clipboard".into(), true);
                    } else {
                        self.set_status("Could not copy specifications to clipboard".into(), false);
                    }
                } else {
                    model::about_info::refresh_async(true);
                    self.set_status("Still loading device specifications\u{2026}".into(), true);
                }
            }
            model::Act::InstallAppWinget => {
                if let Some(pkg) = crate::app_frame::prompt_text(
                    self.h,
                    "Install application (WinGet)",
                    "Enter an exact WinGet package ID (e.g. Mozilla.Firefox, 7zip.7zip, Git.Git):",
                    "",
                ) {
                    let pkg = pkg.trim().to_string();
                    if !pkg.is_empty() {
                        let ask = crate::wide::to_wide_z(&format!(
                            "Install '{pkg}' from Windows Package Manager (WinGet)?\n\nBy continuing you accept the publisher's package terms."
                        ));
                        let yes = unsafe {
                            MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("Aether App Manager"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2)
                        } == IDYES;
                        if yes {
                            self.set_status(format!("Installing {pkg} via WinGet\u{2026}"), true);
                            crate::updates::installed::install_winget(pkg, |said| crate::log::log(&format!("app manager: {said}")));
                        }
                    }
                }
            }
            model::Act::Uninstall(name) => {
                use crate::updates::installed;
                let Some(app) = installed::list().and_then(|l| l.into_iter().find(|a| a.name == name)) else { return };
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                const CMD_UNINST: usize = 1;
                const CMD_MODIFY: usize = 2;
                const CMD_REPAIR: usize = 3;
                const CMD_TERM: usize = 4;
                const CMD_LOC: usize = 5;
                const CMD_WIN_ADV: usize = 6;
                let add = |id: usize, txt: &str| {
                    let w = crate::wide::to_wide_z(&crate::lang::tr(txt));
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, id, crate::wide::pcw(&w)) };
                };
                if app.modify_cmd.is_some() {
                    add(CMD_MODIFY, "Modify");
                }
                if app.can_repair {
                    add(CMD_REPAIR, if app.is_packaged() { "Repair / Reset (Windows Settings)" } else { "Repair" });
                }
                if app.is_running() {
                    add(CMD_TERM, "Terminate running process");
                }
                if !app.location.is_empty() && std::path::Path::new(&app.location).is_dir() {
                    add(CMD_LOC, "Open installation location");
                }
                if app.is_packaged() {
                    add(CMD_WIN_ADV, "Advanced options / Move / Background permissions");
                }
                add(CMD_UNINST, "Uninstall");
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                match cmd {
                    CMD_UNINST => {
                        let ask = crate::wide::to_wide_z(&crate::lang::tr("Remove {}?\n\nIts own uninstaller does the work. Save your work in the app first.").replace("{}", name));
                        let yes = unsafe { MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("AetherRS"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) } == IDYES;
                        if yes {
                            self.set_status(crate::lang::tr("Removing: {}").replace("{}", name), true);
                            installed::remove(app, |said| crate::log::log(&format!("installed apps: {said}")));
                        }
                    }
                    CMD_MODIFY => {
                        self.set_status(crate::lang::tr("Starting Modify for {}\u{2026}").replace("{}", name), true);
                        installed::modify(app, |said| crate::log::log(&format!("installed apps: {said}")));
                    }
                    CMD_REPAIR => {
                        self.set_status(crate::lang::tr("Starting Repair for {}\u{2026}").replace("{}", name), true);
                        installed::repair(app, |said| crate::log::log(&format!("installed apps: {said}")));
                    }
                    CMD_TERM => {
                        let ask = crate::wide::to_wide_z(&format!("Terminate running processes for {name}? Unsaved work in the app may be lost."));
                        let yes = unsafe { MessageBoxW(Some(self.h), PCWSTR(ask.as_ptr()), w!("Aether App Manager"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) } == IDYES;
                        if yes {
                            match installed::terminate(&app) {
                                Ok(n) => self.set_status(format!("Terminated {n} process(es) for {name}"), true),
                                Err(e) => self.set_status(e, false),
                            }
                        }
                    }
                    CMD_LOC => {
                        model::open(&app.location);
                        self.set_status(format!("Opened folder for {name}"), true);
                    }
                    CMD_WIN_ADV => {
                        model::open("ms-settings:appsfeatures");
                        self.set_status(format!("Opened Windows Settings for {name}"), true);
                    }
                    _ => {}
                }
            }
            model::Act::NotchAccent | model::Act::NotchColor => {
                let ground = a == model::Act::NotchColor;
                let key = if ground { "notchcolor" } else { "notchaccent" };
                let now = self.store.get("shell", key).unwrap_or_default();
                if let Some(c) = model::pick_color(self.h, &now) {
                    // A background of one's own also needs the style that uses it.
                    let ok = self.store.set("shell", key, Some(&c)) && (!ground || self.store.set("shell", "notchstyle", Some("4")));
                    if ok {
                        self.changed(&format!("Notch: {c}"));
                    }
                }
            }
            model::Act::AddPrinterScan => {
                self.trigger_printer_scan();
                self.set_status("Searching USB, Wi-Fi, Bluetooth, and 3D printers…".into(), true);
            }
            model::Act::AddPrinterIp => {
                if let Some(ip) = crate::app_frame::prompt_text(
                    self.h,
                    "Add printer by IP address",
                    "Enter the printer's IP address (for example 192.168.1.50)",
                    "",
                ) {
                    let ip = ip.trim().to_string();
                    if !ip.is_empty() {
                        match crate::printers::add_network_printer_ip(&ip, "") {
                            Ok(msg) => {
                                self.refresh_printers_now();
                                self.set_status(msg, true);
                            }
                            Err(e) => self.set_status(e, false),
                        }
                    }
                }
            }
            model::Act::ToggleWinWidgets => {
                use crate::win_widgets_policy::{self, PolicyState};
                match win_widgets_policy::state() {
                    PolicyState::ManagedByOrg(_) => {
                        self.set_status("Windows Widgets is managed by your administrator or organization.".into(), false);
                    }
                    PolicyState::TurnedOffByAether => match win_widgets_policy::set_via_uac(self.h, false) {
                        Ok(()) => self.set_status("Windows built-in widgets turned back on (sign out and back in if needed)".into(), true),
                        Err(e) => self.set_status(e, false),
                    },
                    PolicyState::WindowsOn => match win_widgets_policy::set_via_uac(self.h, true) {
                        Ok(()) => self.set_status("Windows built-in widgets turned off for all accounts on this PC".into(), true),
                        Err(e) => self.set_status(e, false),
                    },
                }
            }
            model::Act::PrinterVendorApps => {
                let apps = crate::printers::detect_vendor_apps();
                let prev = crate::printers::list_previous_printers();
                if apps.is_empty() && prev.is_empty() {
                    self.set_status("No printer vendor apps (Epson, HP, Canon, Brother) or disconnected printers detected".into(), true);
                } else if !apps.is_empty() {
                    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                    for (idx, (name, _)) in apps.iter().enumerate() {
                        let w = crate::wide::to_wide_z(name);
                        let _ = unsafe { AppendMenuW(menu, MF_STRING, idx + 1, crate::wide::pcw(&w)) };
                    }
                    if !prev.is_empty() {
                        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
                        let lbl = crate::wide::to_wide_z(&format!("Previously used (disconnected): {}", prev.len()));
                        let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 900, crate::wide::pcw(&lbl)) };
                        for (p_name, p_mfg) in prev.iter().take(6) {
                            let txt = if p_mfg.is_empty() { p_name.clone() } else { format!("{p_name} ({p_mfg})") };
                            let w = crate::wide::to_wide_z(&txt);
                            let _ = unsafe { AppendMenuW(menu, MF_STRING | MF_GRAYED, 901, crate::wide::pcw(&w)) };
                        }
                    }
                    let mut pt = POINT::default();
                    let _ = unsafe { GetCursorPos(&mut pt) };
                    let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                    let _ = unsafe { DestroyMenu(menu) };
                    if cmd >= 1 && cmd <= apps.len() {
                        let (ref name, ref path) = apps[cmd - 1];
                        let pw = crate::wide::to_wide_z(&path.to_string_lossy());
                        let _ = unsafe {
                            windows::Win32::UI::Shell::ShellExecuteW(
                                Some(self.h),
                                w!("open"),
                                crate::wide::pcw(&pw),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_SHOWNORMAL,
                            )
                        };
                        self.set_status(format!("Opened {name}"), true);
                    }
                } else {
                    let names: Vec<String> = prev.iter().take(5).map(|(n, _)| n.clone()).collect();
                    self.set_status(format!("Previously used (disconnected): {}", names.join(", ")), true);
                }
            }
            model::Act::TaskMgrIfeo => {
                let dir = model::install_dir();
                let said = crate::apps_triggers::toggle_taskmgr_ifeo_with_uac(self.h, &dir);
                let ok = !said.starts_with("Cancelled") && !said.starts_with("Administrator permission was");
                self.set_status(said, ok);
            }
            model::Act::PickDefaultTerminal => {
                let list = crate::terminal_shell::detect_all();
                let cur = crate::terminal_shell::selected_external_id();
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                let auto_w = crate::wide::to_wide_z(&crate::lang::tr("Automatic"));
                let auto_f = if cur.is_empty() { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = unsafe { crate::lang::AppendMenuW(menu, auto_f, 1, crate::wide::pcw(&auto_w)) };
                for (i, t) in list.iter().enumerate() {
                    let w = crate::wide::to_wide_z(&t.label);
                    let f = if cur.eq_ignore_ascii_case(&t.id) { MF_STRING | MF_CHECKED } else { MF_STRING };
                    let _ = unsafe { AppendMenuW(menu, f, 2 + i, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe {
                    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None)
                };
                let _ = unsafe { DestroyMenu(menu) };
                if cmd.0 == 1 {
                    let _ = self.store.set("files", "ext_terminal", None);
                    self.changed(&format!("Default terminal: {}", crate::terminal_shell::selected_external_label()));
                } else if cmd.0 >= 2 {
                    if let Some(t) = list.get((cmd.0 - 2) as usize) {
                        let _ = self.store.set("files", "ext_terminal", Some(&t.id));
                        self.changed(&format!("Default terminal: {}", t.label));
                    }
                }
            }
            model::Act::AddCustomTerminal => {
                if let Some(exe) = model::pick_program(self.h) {
                    let def_name = std::path::Path::new(&exe)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Custom Terminal")
                        .to_string();
                    if let Some(name) = crate::app_frame::prompt_text(
                        self.h,
                        "Add custom terminal",
                        "Display name for this terminal:",
                        &def_name,
                    ) {
                        let args = crate::app_frame::prompt_text(
                            self.h,
                            "Terminal arguments (optional)",
                            "Optional startup arguments (use {dir} for the folder path):",
                            "",
                        )
                        .unwrap_or_default();
                        match crate::terminal_shell::add_custom_terminal(&name, &exe, &args) {
                            Ok(id) => {
                                let _ = self.store.set("files", "ext_terminal", Some(&id));
                                self.changed(&format!("Default terminal: {}", name.trim()));
                            }
                            Err(e) => self.set_status(e, false),
                        }
                    }
                }
            }
            model::Act::NotchEditEnter => {
                model::notch_editor::begin_edit(&self.store);
                let _ = model::notch_editor::trigger_live_edit();
                if let Some(p) = self.pages.iter().position(|p| p.id == "notch_edit") {
                    self.set_page(p);
                }
                self.set_status("Notch Edit Mode active (click Apply to save or Cancel to restore)".into(), true);
            }
            model::Act::NotchEditApply => {
                model::notch_editor::apply_edit();
                self.changed("Notch configuration saved");
                if let Some(p) = self.pages.iter().position(|p| p.id == "notch") {
                    self.set_page(p);
                }
            }
            model::Act::NotchEditCancel => {
                let reverted = model::notch_editor::discard_edit(&self.store);
                self.store.clear_cache();
                if reverted {
                    self.changed("Preview cancelled — previous Notch configuration restored");
                } else {
                    self.set_status("No unsaved Notch preview changes to cancel".into(), true);
                }
                if let Some(p) = self.pages.iter().position(|p| p.id == "notch") {
                    self.set_page(p);
                }
            }
            model::Act::NotchPageReorder => {
                let order = model::notch_editor::page_order(&self.store);
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (idx, id) in order.iter().enumerate() {
                    let lbl = model::notch_editor::PAGE_IDS.iter().find(|(k, _)| k == id).map_or(id.as_str(), |(_, l)| *l);
                    let up = crate::wide::to_wide_z(&format!("Move '{lbl}' earlier"));
                    let dn = crate::wide::to_wide_z(&format!("Move '{lbl}' later"));
                    if idx > 0 {
                        let _ = unsafe { AppendMenuW(menu, MF_STRING, 100 + idx, crate::wide::pcw(&up)) };
                    }
                    if idx + 1 < order.len() {
                        let _ = unsafe { AppendMenuW(menu, MF_STRING, 200 + idx, crate::wide::pcw(&dn)) };
                    }
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if cmd >= 100 && cmd < 100 + order.len() {
                    let id = &order[cmd - 100];
                    if model::notch_editor::move_page(&self.store, id, -1).is_some() {
                        self.changed("Moved Notch page earlier");
                    }
                } else if cmd >= 200 && cmd < 200 + order.len() {
                    let id = &order[cmd - 200];
                    if model::notch_editor::move_page(&self.store, id, 1).is_some() {
                        self.changed("Moved Notch page later");
                    }
                }
            }
            model::Act::NotchPageRename => {
                let names = model::notch_editor::parse_page_names(&self.store.get("shell", "notchpage_names").unwrap_or_default());
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (idx, &(id, def)) in model::notch_editor::PAGE_IDS.iter().enumerate() {
                    let cur = names.get(id).map(String::as_str).unwrap_or(def);
                    let w = crate::wide::to_wide_z(cur);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + idx, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(&(id, def)) = cmd.checked_sub(1).and_then(|i| model::notch_editor::PAGE_IDS.get(i)) {
                    let cur = names.get(id).map(String::as_str).unwrap_or(def);
                    if let Some(new_name) = crate::app_frame::prompt_text(
                        self.h,
                        "Rename Notch page",
                        "Enter a new tab label (leave empty to restore default):",
                        cur,
                    ) {
                        if model::notch_editor::rename_page(&self.store, id, &new_name) {
                            self.changed("Updated Notch page name");
                        }
                    }
                }
            }
            model::Act::NotchPageAdd | model::Act::NotchPageRemove => {
                let want_enable = a == model::Act::NotchPageAdd;
                let candidates: Vec<(&str, &str)> = model::notch_editor::PAGE_IDS
                    .iter()
                    .copied()
                    .filter(|(id, _)| {
                        let on = self.store.get("shell", &format!("npage_{id}")).map_or(true, |v| v.trim() != "0");
                        if want_enable { !on } else { on }
                    })
                    .collect();
                if candidates.is_empty() {
                    self.set_status(
                        if want_enable { "All Notch pages are already enabled".into() } else { "No removable Notch pages left".into() },
                        true,
                    );
                    return;
                }
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (idx, &(_, lbl)) in candidates.iter().enumerate() {
                    let w = crate::wide::to_wide_z(lbl);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + idx, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe { TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None) }.0 as usize;
                let _ = unsafe { DestroyMenu(menu) };
                if let Some(&(id, lbl)) = cmd.checked_sub(1).and_then(|i| candidates.get(i)) {
                    let val = if want_enable { "1" } else { "0" };
                    if self.store.set("shell", &format!("npage_{id}"), Some(val)) {
                        self.changed(&format!("{lbl}: {}", if want_enable { "added" } else { "removed" }));
                    }
                }
            }
            model::Act::NotchResetDefault => {
                model::notch_editor::reset_defaults(&self.store);
                self.store.clear_cache();
                self.changed("Notch settings reset to defaults");
                self.rebuild();
            }
            model::Act::DefaultAppsPick(target) => {
                if target.starts_with('.') {
                    match model::default_apps::show_default_app_picker(self.h, target) {
                        Ok(Some(msg)) => {
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                                self.pages[pg].items = model::default_apps_items();
                            }
                            self.rebuild();
                            self.set_status(msg, true);
                        }
                        Ok(None) => {}
                        Err(e) => self.set_status(e, false),
                    }
                } else if target.eq_ignore_ascii_case("https") || target.eq_ignore_ascii_case("http") {
                    match model::default_apps::show_default_browser_picker(self.h) {
                        Ok(Some(msg)) => {
                            if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                                self.pages[pg].items = model::default_apps_items();
                            }
                            self.rebuild();
                            self.set_status(msg, true);
                        }
                        Ok(None) => {}
                        Err(e) => self.set_status(e, false),
                    }
                } else {
                    if !crate::shell_ipc::ask_shell_open("ms-settings:defaultapps") {
                        let wuri = crate::wide::to_wide_z("ms-settings:defaultapps");
                        unsafe {
                            let _ = windows::Win32::UI::Shell::ShellExecuteW(
                                Some(self.h),
                                w!("open"),
                                PCWSTR(wuri.as_ptr()),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_SHOWNORMAL,
                            );
                        }
                    }
                    self.set_status(format!("Opened Windows Default Apps to change {target}"), true);
                }
            }
            model::Act::DefaultAppsCustomExt => {
                if let Some(raw) = crate::app_frame::prompt_text(
                    self.h,
                    "Choose file extension",
                    "Enter a file extension (for example .md, .svg, .log, .docx):",
                    ".md",
                ) {
                    let ext = model::default_apps::normalize_ext(&raw);
                    if ext.len() >= 2 && ext[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                        match model::default_apps::show_default_app_picker(self.h, &ext) {
                            Ok(Some(msg)) => {
                                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "default_apps") {
                                    self.pages[pg].items = model::default_apps_items();
                                }
                                self.rebuild();
                                self.set_status(msg, true);
                            }
                            Ok(None) => {}
                            Err(e) => self.set_status(e, false),
                        }
                    } else {
                        self.set_status("Please enter a valid extension such as .md or .svg".into(), false);
                    }
                }
            }
            model::Act::UpdHistoryRefresh => {
                crate::updates::refresh_history();
                self.set_status("Refreshing Windows Update history\u{2026}".into(), true);
            }
            model::Act::UpdHistoryItem(idx) => {
                let info = crate::updates::with(|s| s.win_history.get(idx).cloned());
                if let Some(h) = info {
                    let details = format!(
                        "{}\n\nDate: {}\nStatus: {}",
                        h.title,
                        if h.date.is_empty() { "Unknown" } else { h.date.as_str() },
                        h.status
                    );
                    let w_msg = crate::wide::to_wide_z(&details);
                    unsafe {
                        let _ = MessageBoxW(Some(self.h), PCWSTR(w_msg.as_ptr()), w!("Update details"), MB_OK | MB_ICONINFORMATION);
                    }
                }
            }
            model::Act::NotifSoundPick => {
                use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
                use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
                use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
                let mut picked: Option<String> = None;
                // SAFETY: standard COM FileOpenDialog on STA UI thread.
                unsafe {
                    if let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) {
                        let filt = [COMDLG_FILTERSPEC { pszName: w!("WAV audio (*.wav)"), pszSpec: w!("*.wav") }];
                        let _ = dlg.SetFileTypes(&filt);
                        let _ = dlg.SetTitle(w!("Choose notification sound (.wav)"));
                        if dlg.Show(Some(self.h)).is_ok() {
                            if let Ok(si) = dlg.GetResult() {
                                if let Ok(p) = si.GetDisplayName(SIGDN_FILESYSPATH) {
                                    if !p.0.is_null() {
                                        let mut n = 0usize;
                                        while *p.0.add(n) != 0 {
                                            n += 1;
                                        }
                                        picked = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n)));
                                        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(path) = picked {
                    let valid = std::fs::read(&path).ok().and_then(|b| crate::tones::quieter(b, 100)).is_some();
                    if !valid {
                        self.set_status("Could not read WAV file (only valid PCM WAV files are supported).".into(), false);
                        return;
                    }
                    if self.store.set("shell", "notifsound_custom", Some(&path)) {
                        let name = path.rsplit('\\').next().unwrap_or(&path);
                        self.changed(&format!("Custom notification sound: {name}"));
                    }
                }
            }
            model::Act::NotifSoundReset => {
                crate::tones::stop();
                let _ = self.store.set("shell", "notifsound", Some("1"));
                let _ = self.store.set("shell", "soundvol", Some("60"));
                let _ = self.store.set("shell", "sounds", Some("windows"));
                for k in ["notifsound_general", "notifsound_msg", "notifsound_mail", "notifsound_alert", "notifsound_custom"] {
                    let _ = self.store.set("shell", k, None);
                }
                self.changed("Notification sounds reset to defaults");
            }
            model::Act::StorageOverview(1) => {
                if let Some(p) = self.pages.iter().position(|p| p.id == "installed") {
                    self.set_page(p);
                }
            }
            model::Act::StorageClean => {
                let Some((cnt, bytes, files, summary)) = model::storage::preview_selected() else {
                    self.set_status("Scan storage and select at least one cleanup category first.".into(), false);
                    return;
                };
                let est = crate::cleanup::scan::fmt_bytes(bytes);
                let ask = format!(
                    "Clean {cnt} selected categories (~{est} across {files} files)?\n\n{summary}\n\nPersonal documents, photos, and application configurations are never deleted. Files currently in use will be skipped safely."
                );
                let ask_w = crate::wide::to_wide_z(&ask);
                // SAFETY: our own window; text lives for the duration of MessageBoxW.
                let yes = unsafe {
                    MessageBoxW(
                        Some(self.h),
                        PCWSTR(ask_w.as_ptr()),
                        w!("Storage & Disk Cleanup"),
                        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                    )
                } == IDYES;
                if yes {
                    if model::storage::clean_confirmed_async() {
                        self.set_status("Cleaning selected temporary files\u{2026}".into(), true);
                    } else {
                        self.set_status("A storage scan or cleanup is already running.".into(), false);
                    }
                }
            }
            model::Act::RemoveCustomTerminal => {
                let custom = crate::terminal_shell::load_custom_terminals();
                if custom.is_empty() {
                    self.set_status("No custom terminals have been added yet.".into(), false);
                    return;
                }
                let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
                for (i, t) in custom.iter().enumerate() {
                    let w = crate::wide::to_wide_z(&t.label);
                    let _ = unsafe { AppendMenuW(menu, MF_STRING, 1 + i, crate::wide::pcw(&w)) };
                }
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let cmd = unsafe {
                    TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, Some(0), self.h, None)
                };
                let _ = unsafe { DestroyMenu(menu) };
                if cmd.0 >= 1 {
                    if let Some(t) = custom.get((cmd.0 - 1) as usize) {
                        if crate::terminal_shell::remove_custom_terminal(&t.label) {
                            if crate::terminal_shell::selected_external_id().eq_ignore_ascii_case(&t.id) {
                                let _ = self.store.set("files", "ext_terminal", None);
                            }
                            self.changed(&format!("Removed custom terminal: {}", t.label));
                        }
                    }
                }
            }
            _ => {
                let now = self.store.get("shell", "accent").unwrap_or_default();
                if let Some(c) = model::pick_color(self.h, &now) {
                    if self.store.set("shell", "accent", Some(&c)) {
                        self.changed(&format!("Accent color: {c}"));
                    }
                }
            }
        }
    }

    /// Use, save, or open a theme, then show the list as it is now.
    fn theme(&mut self, a: model::Act) {
        self.shown = None;
        let r = match a {
            model::Act::ApplyTheme(i) if self.setting_up() => model::themes::use_whole(&self.store, i),
            model::Act::ApplyTheme(i) => model::apply_theme(&self.store, i),
            model::Act::SaveTheme => model::save_theme(&self.store),
            model::Act::ExportThemePreset => model::themes::export_current_preset(&self.store),
            model::Act::DuplicateThemePreset => model::themes::duplicate_preset_dialog(self.h),
            model::Act::DeleteThemePreset => model::themes::delete_preset_dialog(self.h),
            model::Act::RestorePrevTheme => model::themes::restore_previous_look(&self.store),
            model::Act::ResetThemeDefault => model::themes::reset_to_default_look(&self.store),
            _ => {
                match model::open_theme() {
                    Ok(None) => {}
                    Ok(Some((said, i))) => {
                        self.themes_opened();
                        self.rebuild(); // from the top: that is where it is seen
                        self.shown = Some(i);
                        self.set_status(said, true);
                    }
                    Err(s) => self.set_status(s, false),
                }
                return;
            }
        };
        match r {
            Ok(s) if s.is_empty() => {} // the file dialog was closed
            Ok(s) => self.changed(&s),
            Err(s) => self.set_status(s, false),
        }
        self.thumbs.forget(); // "Previous look" may have another picture now
        self.themes_opened();
        if let Some(pg) = self.pages.iter().position(|pg| pg.id == "addons") {
            self.pages[pg].items = model::addon_items();
        }
        self.rebuild();
        self.scroll = self.scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = self.focus.filter(|&f| f < self.entries.len());
    }

    /// The rows of the Themes page come from files.
    fn themes_opened(&mut self) {
        if let Some(p) = self.pages.iter().position(|p| p.id == "themes") {
            self.pages[p].items = model::theme_items();
        }
    }

    /// The list of apps came, or is sorted in another way.
    fn installed_changed(&mut self) {
        let Some(p) = self.pages.iter().position(|p| p.id == "installed") else { return };
        let items = model::installed_items();
        let same = items.len() == self.pages[p].items.len() && items.iter().zip(&self.pages[p].items).all(|(a, b)| a.title == b.title && a.desc == b.desc);
        self.pages[p].items = items;
        if !same && (self.page == p || self.searching()) {
            let at = self.scroll;
            self.rebuild();
            self.scroll = at.min(self.max_scroll());
            self.scroll_to = self.scroll;
        }
    }

    /// The Updates page was opened: look once, without a click.
    fn updates_opened(&mut self) {
        if matches!(self.pages[self.page].id, "installed" | "updates") && crate::updates::installed::list().is_none() {
            crate::updates::installed::look();
        }
        if self.pages[self.page].id == "update_history" {
            crate::updates::load_history();
            if let Some(p) = self.pages.iter().position(|p| p.id == "update_history") {
                self.pages[p].items = model::update_history_items();
            }
        }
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
        let (w, h) = (rc.right.max(1), rc.bottom.max(1));
        let fits = self.cv.as_mut().is_some_and(|c| (c.w == w && c.h == h) || c.resize(w, h));
        if !fits {
            self.cv = None;
            self.cv = Canvas::new(self.h, w, h, self.scale);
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
        let bottom_bar = if self.setting_up() {
            STEPS_H
        } else if self.guide_open {
            132.0
        } else {
            0.0
        };
        (self.size().1 - self.top0() - 16.0 - bottom_bar).max(1.0)
    }

    fn at_home(&self) -> bool {
        self.pages[self.page].id == "home" && !self.searching()
    }

    /// Where the first entry begins when nothing is scrolled.
    fn top0(&self) -> f32 {
        if self.at_home() { 0.0 } else { CONTENT_TOP }
    }

    /// Someone can see the sky: Home, in front, not scrolled away.
    fn sky_seen(&self) -> bool {
        self.at_home() && self.active && self.scroll < HERO_H - TITLE_H && self.cv.is_some()
    }

    /// Start or stop looking after the sky, and let it go when Home is left.
    fn sky_clock(&mut self) {
        let home = self.at_home() && self.active;
        if !self.at_home() {
            self.hero = None;
        }
        self.sky_since = match self.sky_since {
            t @ Some(_) if home => t,
            _ => home.then(std::time::Instant::now),
        };
        if !home {
            (self.flies, self.sky_moving) = (false, false);
        }
        // SAFETY: timer owned by this window.
        unsafe {
            if home {
                let _ = SetTimer(Some(self.h), T_SKY, SKY_MS, None);
            } else {
                let _ = KillTimer(Some(self.h), T_SKY);
            }
        }
    }

    fn sky_check(&mut self) {
        // The cheap questions first: this is asked four times a second.
        self.flies = self.shell_ok
            && self.sky_seen()
            && aether_core::anim::is_enabled()
            && (self.sky_since.is_some_and(|t| t.elapsed() < SKY_FLIES) || self.mouse_in_sky())
            && scene::may_move();
    }

    /// True when the window is narrow (half-screen or smaller) so the sidebar collapses to an icon rail.
    fn narrow(&self) -> bool {
        self.size().0 < NAV_COMPACT_BELOW
    }

    /// Layout gutter reserved for the sidebar (`NAV_SLIM` when narrow, `NAV_W` when wide).
    fn rail_w(&self) -> f32 {
        if self.narrow() { NAV_SLIM } else { NAV_W }
    }

    /// Drawn sidebar width (`NAV_W` when wide or expanded overlay drawer, `NAV_SLIM` when collapsed).
    fn nav_w(&self) -> f32 {
        if self.narrow() && !self.nav_expanded { NAV_SLIM } else { NAV_W }
    }

    fn mouse_in_sky(&self) -> bool {
        let mut p = POINT::default();
        // SAFETY: a local variable and our own window.
        let there = unsafe { GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == self.h && windows::Win32::Graphics::Gdi::ScreenToClient(self.h, &mut p).as_bool() };
        there && p.x as f32 / self.scale > self.rail_w() && (p.y as f32 / self.scale) < HERO_H - self.scroll
    }

    /// Whether the next picture is wanted right away: `Some(true)` as fast as the screen, `Some(false)` for the sky alone.
    fn wants_picture(&self) -> Option<bool> {
        if self.cv.is_none() {
            None
        } else if self.running {
            Some(true)
        } else {
            (self.sky_moving || self.flies).then_some(false)
        }
    }

    /// The next picture of what moves.
    fn picture(&mut self) {
        let more = self.anim_step();
        self.paint();
        self.running = more || self.moving.get();
    }

    /// A value that glides to `to`; `rate` = how briskly. The first time it is there at once.
    fn ease(&self, key: Key, to: f32, rate: f32) -> f32 {
        self.ease_from(key, to, to, rate)
    }

    /// The same, coming from `start` the first time.
    fn ease_from(&self, key: Key, start: f32, to: f32, rate: f32) -> f32 {
        if !aether_core::anim::is_enabled() {
            return to;
        }
        let mut all = self.eased.borrow_mut();
        let v = all.entry(key).or_insert(start);
        *v = aether_core::anim::exp_smooth(*v, to, rate, self.dt.get());
        // Half a hundredth is less than anyone sees, also of a position on the screen.
        if (*v - to).abs() < 0.005 * to.abs().max(1.0).min(40.0) {
            *v = to;
        } else {
            self.moving.set(true);
        }
        *v
    }

    /// 0..1: how much something is lit by the pointer.
    fn heat(&self, h: Hit) -> f32 {
        let (a, b) = match h {
            Hit::Nav(i) => (i, 1),
            Hit::NavToggle => (0, 19),
            Hit::NavClose => (0, 20),
            Hit::CrumbOverflow => (0, 21),
            Hit::CrumbClose => (0, 22),
            Hit::Link(i) => (i, 2),
            Hit::Drop(e) => (e, 3),
            Hit::DropItem(o) => (o, 4),
            Hit::Slider(e, ..) => (e, 5),
            Hit::Opt(e, o) => (e, 100 + o),
            Hit::Search => (0, 6),
            Hit::Update => (0, 7),
            Hit::Reset => (0, 8),
            Hit::More => (0, 15),
            Hit::Step(n) => (n, 17),
            Hit::Help => (0, 18),
            Hit::Min => (0, 9),
            Hit::Max => (0, 10),
            Hit::Close => (0, 11),
            Hit::Bar => (0, 12),
            Hit::Status => (0, 13),
            Hit::Toast => (0, 14),
            Hit::Row(e) => (e, 15),
            Hit::DropClose => (0, 16),
            Hit::Near(e, id) => (e, 1000 + id),
            Hit::NumStep(e, dir) => (e, if dir < 0 { 2001 } else { 2002 }),
            Hit::NumEdit(e) => (e, 2003),
            Hit::NumReset(e) => (e, 2004),
            Hit::HotspotField(f) => (f as usize, 2010),
            Hit::HotspotEye => (0, 2011),
            Hit::HotspotBand(b) => (b as usize, 2012),
            Hit::HotspotSave => (0, 2013),
            Hit::HotspotRefresh => (0, 2014),
            Hit::GuidePrev => (0, 2015),
            Hit::GuideNext => (0, 2016),
            Hit::GuideClose => (0, 2017),
        };
        let on = match (h, self.hot) {
            (Hit::Slider(e, ..), Some(Hit::Slider(j, ..))) => e == j,
            (h, hot) => hot == Some(h),
        };
        self.ease((HOT, a, b), f32::from(on), 20.0)
    }

    /// Things start to move.
    fn kick_anim(&mut self) {
        if !aether_core::anim::is_enabled() {
            self.scroll = self.scroll_to;
            self.page_t0 = None;
            self.drop_t = None;
            redraw_soon(self.h);
            return;
        }
        self.running = true;
    }

    fn max_scroll(&self) -> f32 {
        (self.total_h + 40.0 - self.view_h()).max(0.0)
    }

    fn scroll_by(&mut self, d: f32) {
        self.drop = None;
        self.scroll_to = (self.scroll_to + d).clamp(0.0, self.max_scroll());
        self.kick_anim();
    }

    /// Scrolling and what comes in, one step on. Returns false when it has arrived.
    fn anim_step(&mut self) -> bool {
        let now = std::time::Instant::now();
        // After a pause the first step is a small one.
        let dt = self.anim_t.map_or(1.0, |p| now.duration_since(p).as_secs_f32());
        let dt = if dt > 0.12 { 0.008 } else { dt.clamp(0.001, 0.05) };
        self.anim_t = Some(now);
        let mut active = false;
        let d = self.scroll_to - self.scroll;
        if d.abs() < 0.25 {
            self.scroll = self.scroll_to;
        } else {
            self.scroll = aether_core::anim::exp_smooth(self.scroll, self.scroll_to, 14.0, dt);
            active = true;
        }
        for t in [&mut self.page_t0, &mut self.drop_t] {
            if t.is_some_and(|t0| now.duration_since(t0).as_secs_f32() * 1000.0 >= COME_IN_MS) {
                *t = None;
            }
            active |= t.is_some();
        }
        // The tick of a message is drawn while one watches.
        active |= self.toast_on && now.duration_since(self.toast_at).as_secs_f32() < 0.8;
        let flies = self.flies && self.sky_seen();
        self.sky_moving = self.hero.as_mut().is_some_and(|k| k.tick(flies, dt));
        active
    }

    fn set_page(&mut self, i: usize) {
        if i >= self.pages.len() {
            return;
        }
        let changed = i != self.page || self.searching();
        self.page = i;
        self.shown = None;
        match self.pages[i].id {
            "themes" => self.themes_opened(),
            "background" => self.background_opened(),
            "performance" => {
                crate::gamebar::refresh_async();
                model::perf_stats::refresh_async();
            }
            "notch_edit" => {
            model::notch_editor::begin_edit(&self.store);
        }
        "storage" => {
                model::storage::ensure_drives();
                if !model::storage::snapshot().scanned {
                    model::storage::scan_async();
                }
            }
            "network" | "net_wifi" | "net_wifi_known" | "net_ethernet" | "net_bluetooth" | "net_vpn" | "net_hotspot" | "net_proxy" => {
                model::net_info::refresh_async(true);
                crate::shell::qs_link::hotspot_refresh();
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "net_wifi") {
                    self.pages[pg].items = model::wifi_page_items();
                }
                if let Some(pg) = self.pages.iter().position(|pg| pg.id == "net_wifi_known") {
                    self.pages[pg].items = model::wifi_known_items();
                }
            }
            "about" => {
                model::about_info::refresh_async(false);
                model::net_info::refresh_async(false);
            }
            model::setup::PAGE => self.setup_opened(),
            _ => self.thumbs.forget(),
        }
        self.search.clear();
        self.caret_on = false;
        self.crumb_open = false;
        if changed {
            self.rebuild();
            self.hot = None;
            self.page_t0 = Some(std::time::Instant::now());
            self.kick_anim();
            self.sky_clock();
            self.updates_opened();
            self.near_opened();
        }
    }

    fn set_status(&mut self, s: String, ok: bool) {
        if s.is_empty() {
            return; // a dialog was closed: nothing happened
        }
        // A slider says the same thing with another number many times: the message stays and only its number changes.
        let same = self.toast_on && self.status_ok == ok && s.split(": ").next() == self.status.split(": ").next();
        self.status = s;
        self.status_ok = ok;
        self.toast_on = true;
        if !same {
            self.toast_at = std::time::Instant::now();
            self.eased.borrow_mut().retain(|k, _| k.0 != TOAST);
        }
        // SAFETY: timer owned by this window.
        unsafe {
            let _ = SetTimer(Some(self.h), T_STATUS, if ok { 3600 } else { 7000 }, None);
        }
        self.kick_anim();
    }

    /// Rebuild the active page while keeping the current scroll offset and focus when possible.
    fn rebuild_keep_scroll(&mut self) {
        let (scroll, focus) = (self.scroll, self.focus);
        self.rebuild();
        self.scroll = scroll.min(self.max_scroll());
        self.scroll_to = self.scroll;
        self.focus = focus.filter(|&f| f < self.entries.len());
    }

    /// Refresh gallery items, thumbnail cache, and desktop preview immediately after any background change.
    fn refresh_background(&mut self, forget_thumbs: bool) {
        self.store.clear_cache();
        self.wallpaper.invalidate();
        let next_gallery = model::gallery();
        let next_in_use = next_gallery.iter().position(|p| model::in_use(p));
        let next_videos = model::videos();
        let changed = next_gallery != self.gallery || next_in_use != self.in_use || next_videos != self.videos;
        self.videos = next_videos;
        if forget_thumbs || changed {
            if forget_thumbs {
                self.thumbs.forget();
            }
            self.gallery = next_gallery;
            self.in_use = next_in_use;
            self.measure();
            self.scroll = self.scroll.min(self.max_scroll());
            self.scroll_to = self.scroll;
        }
    }

    /// After writing settings.ini: apply live locally and notify the shell and all open AetherRS apps.
    fn changed(&mut self, what: &str) {
        self.changed_from(None, what);
    }

    /// Like `changed()`, but also knows the owning page of the modified item (essential when
    /// editing a setting from Search while `self.page` still points to another page).
    fn changed_from(&mut self, source_page: Option<&str>, what: &str) {
        if let Some(ap) = self.store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        let old_corners = aether_core::corners::part();
        aether_core::corners::set_str(&self.store.get("shell", "corners").unwrap_or_default());
        let corners_changed = aether_core::corners::part() != old_corners;
        crate::app_frame::publish_accent_choice(&self.store.get("shell", "accent").unwrap_or_default());
        let lang_changed = crate::lang::start();
        if lang_changed {
            crate::lang::title(self.h, "AetherRS");
            self.rebuild_keep_scroll();
        }
        let active_id = self.pages[self.page].id;
        let touch_installed = active_id == "installed" || source_page == Some("installed") || self.search_has_page("installed");
        let touch_bg = active_id == "background" || source_page == Some("background") || self.search_has_page("background");
        let touch_themes = active_id == "themes" || source_page == Some("themes") || self.search_has_page("themes");
        if touch_installed {
            self.installed_changed();
        }
        if touch_bg {
            self.refresh_background(false);
        }
        if touch_themes {
            self.themes_opened();
        }
        model::sync_apps_only_runtime(&self.store);
        self.shell_ok = model::notify_shell();
        let msg = if self.shell_ok || crate::apps::apps_only_mode() {
            crate::lang::tr(what).into_owned()
        } else {
            format!("{}. {}", crate::lang::tr(what), crate::lang::tr("Takes effect when AetherRS is running"))
        };
        self.set_status(msg, true);
        let dark = want_dark(&self.store);
        if dark != self.dark || corners_changed {
            self.dark = dark;
            self.pal = palette(dark);
            apply_frame(self.h, dark, &self.pal);
        }
        // Rows that only now do something come, others go.
        if self.arranged() != self.entries {
            self.rebuild_keep_scroll();
        }
    }

    /// Why a row is locked, e.g. "Only applies when Notch is on".
    fn req_reason(&self, it: &Item) -> String {
        let Some(r) = it.req else { return String::new() };
        let dep = self.pages.iter().flat_map(|p| p.items.iter()).find(|d| d.sec == r.sec && d.key == r.key);
        match dep {
            Some(d) => match &d.kind {
                Kind::Choice { opts, .. } => {
                    if let Some(not) = r.want.strip_prefix('!') {
                        let label = opts.iter().find(|(v, _)| *v == not).map_or(not, |(_, l)| *l);
                        return format!("Not used while {} is {}", d.title, label);
                    }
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
            Some(Entry::More(..)) => return self.toggle_more(),
            Some(Entry::Steps) => return self.step_to(STEP_NEXT),
            _ => return,
        };
        if self.store.req_ok(self.item(p, i)) && !self.confirmed(e, p, i, opt) {
            return;
        }
        let target_page_id = self.pages[p].id;
        let was_on = self.switch_on(p, i);
        let mut bg_refresh: Option<bool> = None;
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
                            let (msg, ok) = model::set_live_switch(*sw, next);
                            Err((msg, ok))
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
                        let next = opt.unwrap_or((cur + 1) % MODE_CARDS.len());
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
                    Kind::Place { .. } | Kind::Zone => return self.open_picker(e),
                    // Found by the search: the list itself is on its page.
                    Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList | Kind::PrinterList | Kind::PrinterFoundList => return self.set_page(p),
                    Kind::Videos => {
                        let Some(file) = opt.and_then(|o| self.videos.get(o)).cloned() else { return };
                        let (said, ok) = (model::use_video(&file), file.is_file());
                        self.refresh_background(false);
                        self.shell_ok = model::shell_running();
                        if self.arranged() != self.entries {
                            self.rebuild_keep_scroll();
                        }
                        return self.set_status(said, ok);
                    }
                    Kind::Gallery => {
                        let Some(file) = opt.and_then(|o| self.gallery.get(o)).cloned() else { return };
                        let said = model::use_gallery_picture(&file);
                        let ok = file.is_file();
                        // The order stays while the page is open, so nothing jumps under the mouse.
                        self.wallpaper.invalidate();
                        if !ok {
                            self.refresh_background(true);
                        } else {
                            self.in_use = self.gallery.iter().position(|p| model::in_use(p));
                        }
                        self.shell_ok = model::shell_running();
                        if self.arranged() != self.entries {
                            self.rebuild_keep_scroll();
                        }
                        return self.set_status(said, ok);
                    }
                    Kind::LiveChoice { id, opts } => {
                        let id = *id;
                        let cur = model::live_choice_state(id);
                        let next = opt.unwrap_or((cur + 1) % opts.len());
                        let said = model::set_live_choice(id, next);
                        if matches!(
                            id,
                            model::LiveChoiceId::BackgroundType
                                | model::LiveChoiceId::WallpaperFit
                                | model::LiveChoiceId::SolidBgColor
                                | model::LiveChoiceId::SlideshowInterval
                        ) {
                            bg_refresh = Some(false);
                        }
                        let ok = !said.starts_with("Invalid ") && !said.starts_with("Could not ");
                        Err((if matches!(id, model::LiveChoiceId::Power(_)) { format!("{title}: {said}") } else { said }, ok))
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
                    Kind::Action(model::Act::OpenPage(id)) => {
                        let id = *id;
                        if let Some(p) = self.pages.iter().position(|p| p.id == id) {
                            self.set_page(p);
                        }
                        return;
                    }
                    Kind::Action(a @ (model::Act::ApplyTheme(_) | model::Act::SaveTheme | model::Act::OpenTheme | model::Act::ExportThemePreset | model::Act::DuplicateThemePreset | model::Act::DeleteThemePreset | model::Act::RestorePrevTheme | model::Act::ResetThemeDefault)) => return self.theme(*a),
                    Kind::Action(a @ (model::Act::KeyApp(_) | model::Act::RuleRemove(_) | model::Act::WindowsAppRemove(_) | model::Act::NeverSlowAdd | model::Act::NeverSlowRemove(_) | model::Act::AccentPick | model::Act::NotchAccent | model::Act::NotchColor | model::Act::Uninstall(_) | model::Act::AddPrinterScan | model::Act::AddPrinterIp | model::Act::TaskMgrIfeo | model::Act::ToggleWinWidgets | model::Act::PrinterVendorApps | model::Act::PickDefaultTerminal | model::Act::AddCustomTerminal | model::Act::RemoveCustomTerminal | model::Act::StorageClean | model::Act::StorageOverview(1) | model::Act::NotifSoundPick | model::Act::NotifSoundReset | model::Act::NotchEditEnter | model::Act::NotchEditApply | model::Act::NotchEditCancel | model::Act::NotchPageReorder | model::Act::NotchPageRename | model::Act::NotchPageAdd | model::Act::NotchPageRemove | model::Act::NotchResetDefault | model::Act::DefaultAppsPick(_) | model::Act::DefaultAppsCustomExt | model::Act::UpdHistoryRefresh | model::Act::UpdHistoryItem(_) | model::Act::InstallAppWinget | model::Act::NetForgetWifi | model::Act::NetForgetProfile(_) | model::Act::EthEditIp | model::Act::EthEditDns | model::Act::HotspotConfig | model::Act::ProxySetScript | model::Act::ProxySetManual | model::Act::ProxySetBypass | model::Act::AboutRenamePc | model::Act::AboutCopy | model::Act::KeysReset | model::Act::AddonRemove(_) | model::Act::ConvertIconTheme | model::Act::StoreInstallCatalog(_) | model::Act::StoreInstallFile | model::Act::StoreUninstallPkg(_) | model::Act::StoreRollbackPkg(_) | model::Act::StoreReportPkg(_) | model::Act::RuleToggle(_) | model::Act::AddonSafeModeToggle | model::Act::AddonSandboxProbe)) => return self.own(*a),
                    Kind::Action(a @ (model::Act::GetApp(_) | model::Act::OldApps)) if opt != Some(CANCEL) => return self.get_app(*a),
                    Kind::Action(a @ (model::Act::SpaceGo(_) | model::Act::SpaceReady(_) | model::Act::SpaceNew | model::Act::SpaceName | model::Act::SpaceDelete | model::Act::SpaceApp | model::Act::SpaceAppRemove(_) | model::Act::SpaceOpens)) => return self.space(*a),
                    Kind::Action(model::Act::ShowGuide(i)) => {
                        if let Some(g) = crate::guide::ALL.get(*i) {
                            crate::guide::show(self.h, g.id);
                        }
                        return;
                    }
                    Kind::Keys => {
                        // The next keys pressed are the shortcut (`key`). A second click gives up.
                        self.recording = if self.recording == Some(e) { None } else { Some(e) };
                        return;
                    }
                    Kind::HotspotCard | Kind::AccountHero => Ok(None),
                    Kind::Action(a) => {
                        let act = if opt == Some(CANCEL) { cancel_of(*a).unwrap_or(*a) } else { *a };
                        let said = model::run_action(act);
                        if matches!(
                            act,
                            model::Act::ChooseWallpaper
                                | model::Act::ChooseSlideshowFolder
                                | model::Act::ChooseLiveVideo
                                | model::Act::NextBackground
                                | model::Act::NextVideo
                        ) {
                            bg_refresh = Some(true);
                        }
                        let ok = !said.starts_with("Could not ")
                            && !said.starts_with("Windows Security blocks")
                            && !said.contains("did not open")
                            && !said.starts_with("Windows could not ")
                            && !said.starts_with("Switch background to ")
                            && !said.starts_with("Turn on the AetherRS desktop");
                        Err((said, ok))
                    }
                }
            }
        };
        if let Some(forget_thumbs) = bg_refresh {
            self.refresh_background(forget_thumbs);
        }
        match res {
            Ok(Some(s)) => self.changed_from(Some(target_page_id), &s),
            Ok(None) => {}
            Err((s, ok)) => {
                self.store.clear_cache();
                if ok && bg_refresh.is_none() && (target_page_id == "background" || self.search_has_page("background")) {
                    self.refresh_background(false);
                }
                let dark = want_dark(&self.store);
                if dark != self.dark {
                    self.dark = dark;
                    self.pal = palette(dark);
                    apply_frame(self.h, dark, &self.pal);
                }
                self.shell_ok = model::shell_running();
                if matches!(self.item(p, i).kind, Kind::SmartPreset | Kind::SmartModule(ModuleId::Shell)) {
                    self.rebuild();
                } else if self.arranged() != self.entries {
                    self.rebuild_keep_scroll();
                }
                self.set_status(s, ok);
            }
        }
        if was_on.is_some() && self.switch_on(p, i) != was_on {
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
                let next = opt.unwrap_or((cur + 1) % MODE_CARDS.len());
                if next != 3 || cur == 3 {
                    self.arm = None;
                    return true;
                }
                ((e, 3), "Click again to turn AetherRS off")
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
        let (def, off, zones) = match self.item(p, i).kind {
            Kind::Place { def, off } => (def, off, false),
            Kind::Zone => ("", false, true),
            _ => return,
        };
        if self.drop.is_some_and(|d| d.0 == e) {
            self.drop = None;
            self.picker = None;
            return;
        }
        let it = self.item(p, i);
        let now = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        let now = if zones { model::clock::zone_key() } else { now };
        let mut pk = Picker { q: String::new(), off, now, rows: Vec::new(), zones, all: if zones { None } else { crate::places::Places::load() } };
        pk.fill();
        self.picker = Some(pk);
        self.drop = Some((e, 0));
        self.drop_t = Some(std::time::Instant::now());
        self.kick_anim();
    }

    /// `WM_WIFI`: other networks, or an attempt to join has ended.
    fn wifi_changed(&mut self) {
        use crate::wifi::Outcome::*;
        match crate::wifi::take_outcome() {
            Some(Connected(n)) => self.set_status(format!("Connected: {n}"), true),
            Some(WrongPassword(n)) => self.set_status(format!("Wrong password: {n}"), false),
            Some(Failed(n)) => self.set_status(format!("Could not connect: {n}"), false),
            None => {}
        }
        self.near_changed();
    }

    fn pick_place(&mut self, o: usize) {
        let zones = self.picker.as_ref().is_some_and(|p| p.zones);
        let Some((e, _)) = self.drop.take() else { return };
        let Some(value) = self.picker.take().and_then(|p| p.rows.into_iter().nth(o)).map(|r| r.value) else { return };
        if zones {
            let said = model::clock::set_zone(&value);
            return self.set_status(said, true);
        }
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
        if matches!(self.entries.get(e), Some(Entry::Row(p, i)) if matches!(self.item(*p, *i).kind, Kind::Place { .. } | Kind::Zone)) {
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
        if self.entries.get(e) == Some(&Entry::Steps) {
            return self.step_to(if delta < 0 { STEP_BACK } else { STEP_NEXT });
        }
        let Some(Entry::Row(p, i)) = self.entries.get(e).cloned() else { return };
        match &self.item(p, i).kind {
            Kind::Choice { opts, .. } => {
                if opts.is_empty() { return; }
                let n = opts.len() as i32;
                let cur = self.store.choice(self.item(p, i)) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::LiveChoice { id, opts } => {
                if opts.is_empty() { return; }
                let n = opts.len() as i32;
                let cur = model::live_choice_state(*id) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, n - 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartModule(m) => {
                let (_, mode) = model::module_state(&self.store, *m);
                let next = aether_core::clamp_i32_safe(mode.as_index() as i32 + delta, 0, 1) as usize;
                self.activate(e, Some(next));
            }
            Kind::SmartPreset => {
                if MODE_CARDS.is_empty() { return; }
                let cur = model::smart_preset_state(&self.store) as i32;
                let next = aether_core::clamp_i32_safe(cur + delta, 0, (MODE_CARDS.len() - 1) as i32) as usize;
                self.activate(e, Some(next));
            }
            Kind::Slider { min, max, .. } => {
                let cur = self.store.slider(self.item(p, i));
                let next = aether_core::clamp_i32_safe(cur + delta * 5, *min, *max) as usize;
                self.activate(e, Some(next));
            }
            _ => {}
        }
    }

    fn focusable(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(..) | Entry::More(..) | Entry::Reset | Entry::Steps))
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
        if let Some((e, ref mut buf)) = self.num_edit {
            let ch = char::from_u32(unit as u32).unwrap_or('\0');
            if ch.is_ascii_digit() || (ch == '-' && buf.is_empty()) {
                if buf.len() < 6 {
                    buf.push(ch);
                }
            }
            let _ = e;
            return;
        }
        if self.hs_field != 0 {
            let ch = char::from_u32(unit as u32).unwrap_or('\0');
            if !ch.is_control() {
                if self.hs_field == 1 && self.hs_ssid.chars().count() < 32 {
                    self.hs_ssid.push(ch);
                    self.hs_dirty = true;
                } else if self.hs_field == 2 && self.hs_pass.chars().count() < 63 {
                    self.hs_pass.push(ch);
                    self.hs_dirty = true;
                }
            }
            return;
        }
        if let (Some((e, _)), Some(pk)) = (self.drop, &mut self.picker) {
            if crate::text_edit::typed(PLACE_BOX, &mut pk.q, unit, 60) {
                pk.fill();
                self.drop = Some((e, 0));
            }
            return;
        }
        if self.near_types() {
            return self.near_char(unit);
        }
        self.set_caret(true);
        if !(unit == b' ' as u16 && self.search.is_empty()) && crate::text_edit::typed("settings", &mut self.search, unit, SEARCH_MAX) {
            self.rebuild();
        }
    }

    /// The pages in the sidebar, and the one of them that is open or holds the open page.
    /// In `Apps only` mode, desktop-shell-only hubs/pages stay hidden while Personalization, Apps, and Files stay accessible.
    fn nav(&self) -> (Vec<usize>, usize) {
        let apps_only = model::smart_preset_state(&self.store) == 2;
        let hide_in_apps_only = |id: &str| matches!(id, "dock" | "notch" | "widgets");
        let all: Vec<usize> = (0..self.pages.len())
            .filter(|i| model::hub_of(self.pages[*i].id).is_none() && !(apps_only && hide_in_apps_only(self.pages[*i].id)))
            .collect();
        let here = model::sidebar_root(self.pages[self.page].id);
        let at = all.iter().position(|i| self.pages[*i].id == here).unwrap_or(0);
        (all, at)
    }

    /// Full ancestor page-index chain from top-level sidebar category down to current page (Part H1).
    fn breadcrumb_chain(&self) -> Vec<usize> {
        if self.searching() {
            return Vec::new();
        }
        let mut chain = vec![self.page];
        let mut cur = self.pages[self.page].id;
        for _ in 0..6 {
            let Some(parent) = model::hub_of(cur) else { break };
            if let Some(pi) = self.pages.iter().position(|p| p.id == parent) {
                chain.push(pi);
                cur = parent;
            } else {
                break;
            }
        }
        chain.reverse();
        chain
    }

    /// The page this one was opened from.
    fn up(&self) -> Option<usize> {
        let hub = model::hub_of(self.pages[self.page].id).filter(|_| !self.searching())?;
        self.pages.iter().position(|p| p.id == hub)
    }

    /// F1, or the question mark beside the title: toggle the docked bottom Guide panel.
    fn help(&mut self) {
        self.guide_open = !self.guide_open;
        if self.guide_open {
            self.guide_step = 0;
            if let Some(e) = self.guide_target_entry() {
                self.reveal(e);
            }
        }
        self.kick_anim();
    }

    /// Guide steps built from the real controls on the active Settings page so highlights always match live controls.
    fn guide_steps(&self) -> Vec<(usize, String, String)> {
        let mut steps = Vec::new();
        for (idx, ent) in self.entries.iter().enumerate() {
            let Entry::Row(p, i) = *ent else { continue };
            let it = self.item(p, i);
            let title = crate::lang::tr(it.title).into_owned();
            let desc = {
                let d = self.row_desc(it);
                let t = d.trim();
                if t.is_empty() {
                    format!("Use this control to configure {title} directly from Settings.")
                } else if t.ends_with('.') || t.ends_with('!') || t.ends_with('?') {
                    t.to_string()
                } else {
                    format!("{t}.")
                }
            };
            let action_hint = match &it.kind {
                Kind::Toggle { .. } | Kind::LiveToggle(_) | Kind::ListMember { .. } => "Toggle the switch on or off to apply immediately.",
                Kind::Slider { min, max, unit, .. } => {
                    steps.push((
                        idx,
                        title,
                        format!("{desc} Use − / +, click the number to type directly ({min}–{max}{unit}), or drag the slider."),
                    ));
                    continue;
                }
                Kind::Choice { .. } | Kind::LiveChoice { .. } => "Choose an option from the selector to switch modes immediately.",
                Kind::HotspotCard => "Scan the QR code on the left, or edit Network name, Password, and Band on the right then click Save changes.",
                Kind::AccountHero => "Displays your active Windows user identity, computer name, and privilege level.",
                _ => "Click this row to open or run the corresponding action.",
            };
            steps.push((idx, title, format!("{desc} {action_hint}")));
            if steps.len() >= 8 {
                break;
            }
        }
        if steps.is_empty() {
            let pg = &self.pages[self.page];
            steps.push((usize::MAX, crate::lang::tr(pg.title).into_owned(), crate::lang::tr(pg.subtitle).into_owned()));
        }
        steps
    }

    fn guide_target_entry(&self) -> Option<usize> {
        if !self.guide_open {
            return None;
        }
        let steps = self.guide_steps();
        let idx = self.guide_step.min(steps.len().saturating_sub(1));
        let e = steps[idx].0;
        (e != usize::MAX && e < self.entries.len()).then_some(e)
    }

    fn commit_num_edit(&mut self) {
        let Some((e, raw)) = self.num_edit.take() else { return };
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, unit, .. } = self.item(p, i).kind else { return };
        let title = self.item(p, i).title;
        match raw.trim().parse::<i32>() {
            Ok(v) => {
                let clamped = v.clamp(min, max);
                self.activate(e, Some(clamped as usize));
                if clamped != v {
                    self.set_status(format!("{title} clamped to valid range ({min}–{max}{unit}): {clamped}{unit}"), true);
                }
            }
            Err(_) => {
                self.set_status(format!("Invalid number for {title} (expected {min}–{max}{unit})"), false);
            }
        }
    }

    fn sync_hotspot_draft(&mut self) {
        let h = crate::shell::qs_link::hotspot();
        let key = (h.name.clone(), h.password.clone(), h.band);
        if !self.hs_dirty || self.hs_synced != key {
            if !self.hs_dirty {
                self.hs_ssid = h.name;
                self.hs_pass = h.password;
                self.hs_band = h.band;
            }
            self.hs_synced = key;
        }
    }

    fn save_hotspot_draft(&mut self) {
        let ssid = self.hs_ssid.trim().to_string();
        let pass = self.hs_pass.clone();
        if ssid.is_empty() || ssid.len() > 32 {
            self.set_status("Network name (SSID) must be 1 to 32 characters.".into(), false);
            return;
        }
        if !(8..=63).contains(&pass.chars().count()) {
            self.set_status("Hotspot password must be 8 to 63 characters.".into(), false);
            return;
        }
        self.hs_dirty = false;
        self.hs_field = 0;
        crate::shell::qs_link::hotspot_configure(ssid, pass, Some(self.hs_band));
        self.set_status("Saving Mobile Hotspot configuration\u{2026}".into(), true);
    }

    /// Space goes to the search box or inline text fields while typing.
    fn space_types(&self) -> bool {
        self.hs_field != 0 || self.num_edit.is_some() || (self.caret_on && self.searching()) || self.near_types() || (self.drop.is_some() && self.picker.is_some())
    }

    fn key(&mut self, vk: u16) -> bool {
        // SAFETY: GetKeyState has no side effects.
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        self.kb_focus = true;
        if let Some((_, ref mut buf)) = self.num_edit {
            match VIRTUAL_KEY(vk) {
                VK_RETURN => { self.commit_num_edit(); return true; }
                VK_ESCAPE => { self.num_edit = None; return true; }
                VK_BACK => { buf.pop(); return true; }
                _ => return false,
            }
        }
        if self.hs_field != 0 {
            match VIRTUAL_KEY(vk) {
                VK_RETURN => { self.save_hotspot_draft(); return true; }
                VK_ESCAPE => { self.hs_field = 0; return true; }
                VK_TAB => { self.hs_field = if self.hs_field == 1 { 2 } else { 1 }; return true; }
                VK_BACK => {
                    if self.hs_field == 1 { self.hs_ssid.pop(); self.hs_dirty = true; }
                    else if self.hs_field == 2 { self.hs_pass.pop(); self.hs_dirty = true; }
                    return true;
                }
                _ => return false,
            }
        }
        if self.drop.is_some() && self.picker.is_some() {
            return self.picker_key(vk);
        }
        if self.near_types() && self.near_key(vk) {
            return true;
        }
        if let Some(e) = self.focus.filter(|_| self.drop.is_none() && !self.caret_on) {
            if self.near_walk(e, vk) {
                return true;
            }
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
        if ctrl && !shift && !edits && vk == b'Z' as u16 {
            if let Some((sec, key, _)) = self.store.undo_last() {
                let _ = model::notify_shell();
                self.rebuild();
                self.set_status(format!("Undid change to {sec}.{key}"), true);
                return true;
            }
        }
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
            VK_F1 => self.help(),
            VK_TAB if ctrl => {
                let (all, at) = self.nav();
                let n = all.len();
                self.set_page(all[if shift { at + n - 1 } else { at + 1 } % n]);
            }
            VK_PRIOR if ctrl => {
                let (all, at) = self.nav();
                self.set_page(all[at.saturating_sub(1)]);
            }
            VK_NEXT if ctrl => {
                let (all, at) = self.nav();
                self.set_page(all[(at + 1).min(all.len() - 1)]);
            }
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
                } else if let Some(up) = self.up() {
                    self.set_page(up);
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
        if !matches!(h, Some(Hit::NumEdit(_))) && self.num_edit.is_some() {
            self.commit_num_edit();
        }
        if !matches!(h, Some(Hit::HotspotField(_))) {
            self.hs_field = 0;
        }
        match h {
            Some(Hit::Nav(i) | Hit::Link(i)) => {
                if self.narrow() {
                    self.nav_expanded = false;
                }
                self.crumb_open = false;
                self.set_page(i);
            }
            Some(Hit::CrumbOverflow) => {
                self.crumb_open = !self.crumb_open;
                self.kick_anim();
            }
            Some(Hit::CrumbClose) => {
                self.crumb_open = false;
                self.kick_anim();
            }
            Some(Hit::NavToggle) => {
                self.nav_expanded = !self.nav_expanded;
                self.kick_anim();
            }
            Some(Hit::NavClose) => {
                self.nav_expanded = false;
                self.kick_anim();
            }
            Some(Hit::Drop(e)) => {
                self.focus = Some(e);
                self.open_drop(e);
            }
            Some(Hit::DropItem(o)) => self.pick_drop(o),
            Some(Hit::Near(e, id)) => self.near_click(e, id),
            Some(Hit::DropClose) => self.drop = None,
            Some(Hit::Search) if self.picker.is_some() && self.drop.is_some() => {}
            Some(Hit::Search) => {
                if self.narrow() && !self.nav_expanded {
                    self.nav_expanded = true;
                }
                self.set_caret(true);
            }
            Some(Hit::Opt(e, o)) => {
                self.focus = Some(e);
                self.activate(e, Some(o));
            }
            Some(Hit::Slider(e, l, r)) => {
                self.focus = Some(e);
                self.drag_slider = Some((e, l, r));
                self.preview_slider_x(e, l, r, x);
                // SAFETY: capture mouse while dragging slider.
                unsafe { let _ = SetCapture(self.h); }
            }
            Some(Hit::NumStep(e, dir)) => {
                self.focus = Some(e);
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if let Kind::Slider { min, max, .. } = self.item(p, i).kind {
                        let cur = self.store.slider(self.item(p, i));
                        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                        let span = (max - min).max(1);
                        let step = if shift {
                            if span >= 80 { 10 } else { 5 }
                        } else if span >= 80 {
                            5
                        } else {
                            1
                        };
                        let next = (cur + dir * step).clamp(min, max);
                        self.activate(e, Some(next as usize));
                    }
                }
            }
            Some(Hit::NumEdit(e)) => {
                self.focus = Some(e);
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if matches!(self.item(p, i).kind, Kind::Slider { .. }) {
                        let cur = self.store.slider(self.item(p, i));
                        self.num_edit = Some((e, cur.to_string()));
                    }
                }
            }
            Some(Hit::NumReset(e)) => {
                self.focus = Some(e);
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if let Kind::Slider { def, .. } = self.item(p, i).kind {
                        self.activate(e, Some(def as usize));
                    }
                }
            }
            Some(Hit::HotspotField(f)) => {
                self.sync_hotspot_draft();
                self.hs_field = f;
            }
            Some(Hit::HotspotEye) => {
                self.hs_show_pass = !self.hs_show_pass;
            }
            Some(Hit::HotspotBand(b)) => {
                self.sync_hotspot_draft();
                self.hs_band = b;
                self.hs_dirty = true;
            }
            Some(Hit::HotspotSave) => {
                self.sync_hotspot_draft();
                self.save_hotspot_draft();
            }
            Some(Hit::HotspotRefresh) => {
                self.hs_dirty = false;
                crate::shell::qs_link::hotspot_refresh();
                self.set_status("Refreshing Mobile Hotspot status\u{2026}".into(), true);
            }
            Some(Hit::GuidePrev) => {
                let n = self.guide_steps().len().max(1);
                self.guide_step = if self.guide_step == 0 { n - 1 } else { self.guide_step - 1 };
                if let Some(e) = self.guide_target_entry() {
                    self.reveal(e);
                }
                self.kick_anim();
            }
            Some(Hit::GuideNext) => {
                let n = self.guide_steps().len().max(1);
                self.guide_step = (self.guide_step + 1) % n;
                if let Some(e) = self.guide_target_entry() {
                    self.reveal(e);
                }
                self.kick_anim();
            }
            Some(Hit::GuideClose) => {
                self.guide_open = false;
                self.kick_anim();
            }
            Some(Hit::Row(e)) => {
                self.focus = Some(e);
                let run = matches!(self.entries.get(e), Some(Entry::Row(p, i)) if row_clickable(self.item(*p, *i)));
                if run {
                    self.activate(e, None);
                }
            }
            Some(Hit::Reset) => self.reset(),
            Some(Hit::More) => self.toggle_more(),
            Some(Hit::Step(n)) => self.step_to(n),
            Some(Hit::Help) => self.help(),
            Some(Hit::Status) => {
                if let Some(i) = self.pages.iter().position(|p| p.id == "home") {
                    self.set_page(i);
                }
                self.scroll_by(-1.0e6);
            }
            Some(Hit::Toast) => {
                self.toast_on = false;
                self.kick_anim();
            }
            Some(Hit::Bar) => {
                let (base, way) = self.bar_at.get();
                let ty = base + way * (self.scroll / self.max_scroll().max(1.0));
                // Beside the bar: it comes to the pointer.
                let thumb = self.view_h() - 8.0 - (base - self.top0()) - way;
                self.drag_bar = Some(if y >= ty && y <= ty + thumb { y - ty } else { thumb * 0.5 });
                self.drag_to(y);
                // SAFETY: released when the button goes up.
                unsafe { let _ = SetCapture(self.h); }
            }
            Some(Hit::Update) => {
                let of = |e: &Entry| matches!(e, Entry::Row(p, i) if matches!(self.item(*p, *i).kind, Kind::Action(model::Act::CheckUpdates)));
                if let Some(e) = self.entries.iter().position(of) {
                    self.activate(e, None);
                }
            }
            // The window buttons act when the button is released.
            Some(Hit::Min | Hit::Max | Hit::Close) | None => {}
        }
    }

    /// The scrollbar follows the pointer.
    fn drag_to(&mut self, y: f32) {
        let (Some(grab), (base, way)) = (self.drag_bar, self.bar_at.get()) else { return };
        self.scroll = ((y - grab - base) / way.max(1.0)).clamp(0.0, 1.0) * self.max_scroll();
        self.scroll_to = self.scroll;
    }

    fn preview_slider_x(&mut self, e: usize, l: f32, r: f32, x: f32) {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return };
        let t = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
        let val = (min as f32 + t * (max - min) as f32).round() as i32;
        self.drag_val = Some((e, val.clamp(min, max)));
    }

    fn commit_slider_drag(&mut self) {
        if let Some((e, val)) = self.drag_val.take() {
            self.activate(e, Some(val as usize));
        }
    }

    fn wheel_slider(&mut self, e: usize, dir: i32, shift: bool) -> bool {
        let Some(&Entry::Row(p, i)) = self.entries.get(e) else { return false };
        let Kind::Slider { min, max, .. } = self.item(p, i).kind else { return false };
        let cur = self.store.slider(self.item(p, i));
        let span = (max - min).max(1);
        let step = if shift {
            if span >= 80 { 10 } else { 5 }
        } else if span >= 80 {
            5
        } else {
            1
        };
        let next = (cur + dir * step).clamp(min, max);
        if next != cur {
            self.activate(e, Some(next as usize));
        }
        true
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

    /// What is chosen or on.
    fn glow(&self, r: D2D_RECT_F, rad: f32, a: f32) {
        if let Some(cv) = &self.cv {
            let [from, to] = self.pal.glow;
            cv.fill_across(r, rad, alpha(from, a), alpha(to, a));
        }
    }

    fn push_hit(&self, h: Hit, r: D2D_RECT_F) {
        self.hits.borrow_mut().push((h, r));
    }

    fn paint(&mut self) {
        self.ensure_canvas();
        let (w, h) = self.size();
        self.hits.borrow_mut().clear();
        uia::begin();
        self.moving.set(false);
        let dt = self.painted.elapsed().as_secs_f32();
        self.painted = std::time::Instant::now();
        self.dt.set(if dt > 0.12 { 0.008 } else { dt.max(0.001) });
        let Some((cw, ch)) = self.cv.as_ref().map(|c| (c.w, c.h)) else { return };
        let (r, g, b) = self.pages[self.page].tint;
        let tint = (!self.at_home() && !self.searching()).then(|| (r as u32) << 16 | (g as u32) << 8 | b as u32);
        let Some(cv) = &self.cv else { return };
        // Its pixels are only here until the graphics card has them; a new canvas needs them again.
        let old = self.back.take().filter(|b| !b.px.is_empty() || cv.has(b.id));
        let mut back = Backdrop::get(old, cw, ch, self.scale, self.dark, tint);
        cv.begin();
        cv.cover_kept(back.id, &back.px, cw, ch, rf(0.0, 0.0, w, h), 0.0);
        if cv.has(back.id) {
            back.px = Vec::new();
        }
        self.back = Some(back);
        self.draw_sky();
        let overlay_nav = self.narrow() && self.nav_expanded;
        if !overlay_nav {
            self.draw_nav(h);
        }
        self.draw_content(w, h);
        if overlay_nav {
            // Dim content slightly and render the expanded sidebar as a drawer over content.
            self.fill(rf(0.0, 0.0, w, h), 0.0, alpha(rgb(0, 0, 0), if self.dark { 0.32 } else { 0.16 }));
            self.push_hit(Hit::NavClose, rf(NAV_W, 0.0, w, h));
            self.draw_nav(h);
        }
        self.draw_buttons(w);
        self.draw_drop(h);
        self.draw_picker(h);
        self.draw_status(w, h);
        uia::present(self.h, true, self.rail_w(), self.scale, || self.spoken());
        if cfg!(debug_assertions) {
            // For tests: how many pictures there were.
            // SAFETY: own window, a number nobody else uses.
            unsafe { SetWindowLongPtrW(self.h, GWLP_USERDATA, GetWindowLongPtrW(self.h, GWLP_USERDATA) + 1) };
        }
        // The graphics card was reset: everything it held is made again with the next picture.
        if self.cv.as_ref().is_some_and(|cv| !cv.end()) {
            self.cv = None;
            redraw_soon(self.h);
        }
    }

    /// What a screen reader is told: every place that can be used, with its state.
    fn spoken(&self) -> Vec<uia::Item> {
        use uia::{id_of, Item as Said, Role};
        let mut out: Vec<Said> = Vec::new();
        for (h, r) in self.hits.borrow().iter() {
            let row = |e: usize| match self.entries.get(e) {
                Some(Entry::Row(p, i)) => Some((*p, *i, self.item(*p, *i))),
                _ => None,
            };
            let here = |e: usize| self.kb_focus && self.focus == Some(e);
            let mut one = Said::new(id_of(h), Role::Button, [r.left, r.top, r.right, r.bottom]);
            match *h {
                Hit::Nav(i) => one.role = Role::Tab(self.nav().0.get(self.nav().1) == Some(&i)),
                Hit::Search => (one.role, one.focused) = (Role::Edit, self.caret_on),
                Hit::Row(e) => {
                    let Some((p, i, it)) = row(e) else { continue };
                    if matches!(it.kind, Kind::Slider { .. }) {
                        continue;
                    }
                    if let Some(on) = self.switch_on(p, i) {
                        one.role = Role::Switch(on);
                    }
                    if let Kind::Action(a) = it.kind {
                        if let Some(word @ ("Pause" | "Resume")) = action_label(a) {
                            one = one.named(&format!("{}: {}", crate::lang::tr(word), it.title));
                        }
                    }
                    (one.focused, one.enabled) = (here(e), self.store.req_ok(it));
                }
                Hit::Opt(_, 100 | 101) => continue, // the row is the switch
                Hit::Opt(e, CANCEL) => {
                    let Some((_, _, it)) = row(e) else { continue };
                    one = one.named(&format!("{}: {}", crate::lang::tr("Cancel"), it.title));
                }
                Hit::Opt(e, o) => {
                    let Some((_, _, it)) = row(e) else { continue };
                    let now = match &it.kind {
                        Kind::Choice { .. } => Some(self.store.choice(it)),
                        Kind::LiveChoice { id, .. } => Some(model::live_choice_state(*id)),
                        Kind::SmartPreset => Some(model::smart_preset_state(&self.store)),
                        Kind::Gallery => self.in_use,
                        _ => None,
                    };
                    one.role = Role::Choice(now == Some(o));
                }
                Hit::Slider(e, ..) => {
                    let Some((_, _, it)) = row(e) else { continue };
                    let Kind::Slider { min, max, .. } = it.kind else { continue };
                    one = Said { id: id_of(&("slider", e)), ..one }.named(it.title);
                    one.role = Role::Slider(f64::from(self.store.slider(it)), f64::from(min), f64::from(max));
                    (one.focused, one.enabled) = (here(e), self.store.req_ok(it));
                }
                Hit::Near(e, id) => {
                    let Some((role, name)) = self.near_said_of(e, id) else { continue };
                    one.role = role;
                    one.name = name; // names of networks are not translated
                    one.focused = here(e);
                }
                Hit::Min => one = one.named("Minimize"),
                Hit::Max => one = one.named("Maximize"),
                Hit::Close => one = one.named("Close"),
                Hit::NavToggle => one = one.named("Toggle navigation"),
                Hit::Bar | Hit::DropClose | Hit::NavClose | Hit::CrumbClose | Hit::Toast => continue,
                Hit::Drop(_) | Hit::DropItem(_) | Hit::Link(_) | Hit::CrumbOverflow | Hit::Update | Hit::More | Hit::Reset | Hit::Step(_) | Hit::Help | Hit::Status => {}
                Hit::NumStep(_, dir) => one = one.named(if dir < 0 { "Decrease value" } else { "Increase value" }),
                Hit::NumEdit(_) => one = one.named("Edit numeric value"),
                Hit::NumReset(_) => one = one.named("Reset to default"),
                Hit::HotspotField(1) => one = one.named("Hotspot network name"),
                Hit::HotspotField(_) => one = one.named("Hotspot password"),
                Hit::HotspotEye => one = one.named("Show or hide password"),
                Hit::HotspotBand(_) => one = one.named("Network band"),
                Hit::HotspotSave => one = one.named("Save hotspot changes"),
                Hit::HotspotRefresh => one = one.named("Refresh hotspot status"),
                Hit::GuidePrev => one = one.named("Previous guide step"),
                Hit::GuideNext => one = one.named("Next guide step"),
                Hit::GuideClose => one = one.named("Close guide"),
            }
            out.push(one);
        }
        out
    }

    /// A screen reader used something (`uia::WM_USE`).
    fn used(&mut self, id: i32, what: isize) {
        let found = self.hits.borrow().iter().copied().find(|(h, _)| match h {
            Hit::Slider(e, ..) => uia::id_of(&("slider", *e)) == id,
            h => uia::id_of(h) == id,
        });
        let Some((h, r)) = found else { return };
        match (h, what) {
            (Hit::Row(e) | Hit::Slider(e, ..), 1) => (self.focus, self.kb_focus) = (Some(e), true),
            (Hit::Search, 1) => self.set_caret(true),
            (_, 1) => {}
            (Hit::Slider(e, ..), n) if n >= 2 => {
                if let Some(&Entry::Row(p, i)) = self.entries.get(e) {
                    if let Kind::Slider { min, max, .. } = self.item(p, i).kind {
                        let v = f64::from(min) + (n - 2) as f64 / 1000.0 * f64::from(max - min);
                        self.activate(e, Some((v.round() as i32).clamp(min, max) as usize));
                    }
                }
            }
            (Hit::Slider(..), _) => {}
            // A choice goes to the next one; everything else is a click.
            (Hit::Row(e), _) => {
                self.focus = Some(e);
                self.activate(e, None);
            }
            // SAFETY: our own window, as with its buttons.
            (Hit::Min, _) => unsafe { let _ = ShowWindow(self.h, SW_MINIMIZE); },
            (Hit::Max, _) => unsafe { let _ = ShowWindow(self.h, if IsZoomed(self.h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); },
            (Hit::Close, _) => unsafe { let _ = PostMessageW(Some(self.h), WM_CLOSE, WPARAM(0), LPARAM(0)); },
            _ => self.click((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0),
        }
        self.kick_anim();
    }

    fn draw_sky(&mut self) {
        let seen = HERO_H - self.scroll;
        if !self.at_home() || seen <= 0.0 {
            return;
        }
        let rail = self.rail_w();
        if let Some(cv) = &self.cv {
            self.hero.get_or_insert_default().draw(cv, rail, HERO_H, seen, self.dark, !self.shell_ok);
        }
    }

    /// Minimize, maximize, close — unified AetherRS hover palette (`-` amber-orange, `[]` green, `x` red).
    fn draw_buttons(&self, w: f32) {
        let p = self.pal;
        // SAFETY: valid window handle.
        let max = unsafe { IsZoomed(self.h) }.as_bool();
        for (i, (hit, glyph, accent_rgb)) in [
            (Hit::Min, "\u{E921}", aether_ui::caption::MIN_HOVER_RGB),
            (Hit::Max, if max { "\u{E923}" } else { "\u{E922}" }, aether_ui::caption::MAX_HOVER_RGB),
            (Hit::Close, "\u{E8BB}", aether_ui::caption::CLOSE_HOVER_RGB),
        ]
        .into_iter()
        .enumerate()
        {
            let r = rf(w - 138.0 + 46.0 * i as f32, 0.0, w - 92.0 + 46.0 * i as f32, TITLE_H);
            let k = self.heat(hit);
            let hl = rgb(accent_rgb.0, accent_rgb.1, accent_rgb.2);
            let c = if self.active { p.text } else { p.faint };
            self.text(glyph, &self.fonts.cap, r, mix(c, hl, k));
            self.push_hit(hit, r);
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
        let narrow = self.narrow();
        let slim = narrow && !self.nav_expanded;
        let nw = if slim { NAV_SLIM } else { NAV_W };
        let bg_a = if narrow && self.nav_expanded { if self.dark { 0.96 } else { 0.97 } } else if self.dark { 0.5 } else { 0.6 };
        self.fill(rf(0.0, 0.0, nw, h), 0.0, alpha(p.card, bg_a));
        self.line(nw - 0.5, 0.0, nw - 0.5, h, p.line, 1.0);
        if narrow {
            // Hamburger button to expand/collapse the sidebar in half-screen / compact mode.
            let tr = rf(if slim { 10.0 } else { nw - 44.0 }, 12.0, if slim { nw - 10.0 } else { nw - 10.0 }, 44.0);
            self.fill(tr, 8.0, alpha(p.nav_sel, self.heat(Hit::NavToggle)));
            self.text("\u{E700}", &self.fonts.icon, tr, p.text);
            self.push_hit(Hit::NavToggle, tr);
        }
        if !slim {
            let logo = self.logo_icon(28.0);
            if let (Some(cv), false) = (&self.cv, logo.0.is_null()) {
                cv.icon(logo, 22.0, 15.0, 28.0, 1.0);
            }
            self.text("AetherRS", &self.fonts.h, rf(60.0, 12.0, if narrow { nw - 48.0 } else { nw - 10.0 }, 46.0), p.text);
            // Search box.
            let sr = rf(14.0, 58.0, nw - 14.0, 94.0);
            let active = self.caret_on || self.searching();
            self.fill(sr, 18.0, p.field);
            self.stroke(sr, 18.0, if active { p.accent } else { mix(p.line, p.faint, self.heat(Hit::Search)) }, if active { 1.6 } else { 1.0 });
            self.text("\u{E721}", &self.fonts.icon_s, rf(sr.left + 10.0, sr.top, sr.left + 34.0, sr.bottom), p.sub);
            let tx = rf(sr.left + 40.0, sr.top, sr.right - 12.0, sr.bottom);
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
        } else {
            // Compact search icon button (expands drawer and focuses search).
            let sr = rf(10.0, 56.0, nw - 10.0, 90.0);
            let active = self.caret_on || self.searching();
            self.fill(sr, 10.0, if active { alpha(p.accent, 0.16) } else { alpha(p.nav_sel, self.heat(Hit::Search)) });
            self.text("\u{E721}", &self.fonts.icon_s, sr, if active { p.accent } else { p.sub });
            self.push_hit(Hit::Search, sr);
        }

        // Pages; on a short window they move closer together, then the list scrolls.
        let (nav, chosen) = self.nav();
        let apart = |n: usize| n > 0 && self.pages[nav[n - 1]].section != self.pages[nav[n]].section;
        let gaps = (0..nav.len()).filter(|n| apart(*n)).count() as f32 * SECTION_GAP;
        let top = 108.0;
        let step = ((h - top - 76.0 - gaps) / nav.len().max(1) as f32).clamp(NAV_STEP_MIN, 38.0);
        let row_h = step - 2.0;
        // The light under the chosen page glides to the next one.
        let mut at = top;
        for n in 1..=chosen {
            at += step + if apart(n) { SECTION_GAP } else { 0.0 };
        }
        let shown = self.ease((NAV, 0, 0), f32::from(!self.searching()), 16.0);
        // Without room for all pages: keep the chosen one in sight, the wheel moves the rest.
        let end = h - 72.0;
        let over = (top + step * nav.len() as f32 + gaps - 2.0 - end).max(0.0);
        let mut want = self.nav_scroll.get();
        if self.nav_for.replace(self.page) != self.page {
            want = want.clamp(at + row_h + step - end, (at - step - top).max(0.0).max(at + row_h + step - end));
        }
        let want = want.clamp(0.0, over);
        self.nav_scroll.set(want);
        let by = self.ease((NAV, 2, 0), want, 19.0);
        let view = rf(0.0, top - 4.0, nw - 1.0, if over > 0.0 { end } else { h });
        if let Some(cv) = &self.cv {
            cv.set_clip(Some(view));
        }
        let at = self.ease((NAV, 1, h.to_bits() as usize), at, 19.0) - by;
        let pad_x = if slim { 8.0 } else { 12.0 };
        let lamp = rf(pad_x, at, nw - pad_x, at + row_h);
        for g in [6.0f32, 4.0, 2.0] {
            self.glow(rf(lamp.left - g * 0.5, lamp.top + 3.0, lamp.right + g * 0.5, lamp.bottom + g), 9.0 + g, 0.09 * shown);
        }
        self.glow(lamp, 9.0, shown);
        let mut y = top - by;
        for (n, i) in nav.iter().copied().enumerate() {
            let pg = &self.pages[i];
            if apart(n) {
                y += SECTION_GAP;
            }
            let r = rf(pad_x, y, nw - pad_x, y + row_h);
            let sel = n == chosen && !self.searching();
            // As much as the light covers the row, its words are white.
            let k = (1.0 - (at - y).abs() / row_h).clamp(0.0, 1.0) * shown;
            self.fill(r, 9.0, alpha(p.nav_sel, self.heat(Hit::Nav(i)) * (1.0 - k)));
            if slim {
                self.text(&pg.icon.to_string(), &self.fonts.icon, r, mix(p.sub, p.on_accent, k));
            } else {
                self.text(&pg.icon.to_string(), &self.fonts.icon, rf(22.0, y, 46.0, y + row_h), mix(p.sub, p.on_accent, k));
                self.text(pg.title, if sel { &self.fonts.group } else { &self.fonts.body }, rf(57.0, y, nw - 16.0, y + row_h), mix(p.text, p.on_accent, k));
            }
            if r.bottom > view.top + 4.0 && r.top < view.bottom - 4.0 {
                self.push_hit(Hit::Nav(i), rf(r.left, r.top.max(view.top), r.right, r.bottom.min(view.bottom)));
            }
            y += step;
        }
        if over > 0.0 {
            let (room, len) = (end - top, (end - top) * (end - top) / (end - top + over));
            let t = top + (room - len) * by / over;
            self.fill(rf(nw - 7.0, t, nw - 4.0, t + len), 1.5, alpha(p.sub, 0.45));
        }
        if let Some(cv) = &self.cv {
            cv.set_clip(None);
        }

        if slim {
            let r = rf(8.0, h - 54.0, nw - 8.0, h - 12.0);
            let k = self.heat(Hit::Status);
            self.fill(r, 11.0, mix(p.card, p.card_hot, k));
            let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
            let on = self.ease((CARD, 0, 0), f32::from(self.shell_ok), 6.0);
            let c = mix(p.faint, p.ok, on);
            if let Some(cv) = &self.cv {
                cv.circle(cx, cy, 8.0, alpha(c, 0.18));
                cv.circle(cx, cy, 4.5, c);
            }
            self.push_hit(Hit::Status, r);
        } else {
            self.draw_state(rf(12.0, h - 66.0, nw - 12.0, h - 12.0));
        }
    }

    /// How AetherRS is doing, at the lower left. A click leads to Home.
    fn draw_state(&self, r: D2D_RECT_F) {
        let p = self.pal;
        let k = self.heat(Hit::Status);
        self.fill(r, 13.0, mix(p.card, p.card_hot, k));
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 12.5, mix(p.line, alpha(p.accent, 0.55), k), 1.0);
        let (cx, cy) = (r.left + 25.0, (r.top + r.bottom) * 0.5);
        let on = self.ease((CARD, 0, 0), f32::from(self.shell_ok), 6.0);
        let c = mix(p.faint, p.ok, on);
        if let Some(cv) = &self.cv {
            // A light that breathes as long as the sky moves, too.
            let breath = self.hero.as_ref().map_or(0.5, |m| 0.5 + 0.5 * (m.moment.time * 1.9).sin()) * on;
            cv.circle(cx, cy, 12.5, alpha(c, 0.10 + 0.07 * breath));
            cv.circle(cx, cy, 8.0, alpha(c, 0.18 + 0.10 * breath));
            cv.circle(cx, cy, 4.5, c);
            cv.circle(cx - 1.2, cy - 1.4, 1.5, D2D1_COLOR_F { a: 0.55 * on, ..p.on_accent });
        }
        self.text(if self.shell_ok { "Running" } else { "Not running" }, &self.fonts.group, rf(r.left + 47.0, cy - 19.0, r.right - 24.0, cy + 1.0), p.text);
        let ver = crate::version::display_short();
        let about = if self.shell_ok { format!("{} MB · {ver}", self.mem) } else { ver };
        self.text(&about, &self.fonts.small, rf(r.left + 47.0, cy, r.right - 12.0, cy + 18.0), p.sub);
        self.text("\u{E76C}", &self.fonts.cap, rf(r.right - 28.0 + 3.0 * k, r.top, r.right - 10.0 + 3.0 * k, r.bottom), alpha(p.sub, k));
        self.push_hit(Hit::Status, r);
    }

    fn content_x(&self, w: f32) -> (f32, f32) {
        let rail = self.rail_w();
        let pad = if w < NAV_COMPACT_BELOW { 14.0 } else { 32.0 };
        let avail = (w - rail - pad * 2.0).max(260.0);
        // Cards stretch with the window like Windows 11 Settings (cap only for ultrawide screens).
        let col_w = avail.min(1600.0);
        let x0 = rail + pad + (avail - col_w) * 0.5;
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
            if self.setting_up() { (self.step.title(), self.step.about().to_string()) } else { (pg.title, pg.subtitle.to_string()) }
        };
        if !self.at_home() {
            // Single-line interactive hierarchical breadcrumb with `...` overflow dropdown (Part H1).
            let mut x = match self.up() {
                Some(up) => {
                    let r = rf(x0, 38.0, x0 + 34.0, 72.0);
                    let k = self.heat(Hit::Link(up));
                    self.fill(r, 17.0, mix(p.btn, p.btn_hot, k));
                    self.text("\u{E76B}", &self.fonts.icon_s, rf(r.left + 9.0 - 1.5 * k, r.top, r.right, r.bottom), p.text);
                    self.push_hit(Hit::Link(up), r);
                    r.right + 12.0
                }
                None => x0 + 2.0,
            };
            let chain = self.breadcrumb_chain();
            let max_end = (x1 - 44.0).max(x + 120.0);
            let mut hidden_ancestors: Vec<usize> = Vec::new();
            if chain.len() > 1 && !self.setting_up() {
                let chev_w = 18.0;
                let widths: Vec<f32> = chain.iter().map(|&pi| self.text_w(self.pages[pi].title, &self.fonts.title)).collect();
                let mut total: f32 = widths.iter().sum::<f32>() + (chain.len() - 1) as f32 * chev_w;
                let avail = max_end - x;
                let mut start = 0usize;
                if total > avail && chain.len() >= 2 {
                    let dots_w = 34.0 + chev_w;
                    while start + 1 < chain.len() && total + if start > 0 { dots_w } else { 0.0 } > avail {
                        hidden_ancestors.push(chain[start]);
                        total -= widths[start] + chev_w;
                        start += 1;
                    }
                }
                if !hidden_ancestors.is_empty() {
                    let dr = rf(x, 40.0, x + 32.0, 70.0);
                    let k = self.heat(Hit::CrumbOverflow);
                    self.fill(dr, 8.0, mix(p.btn, p.btn_hot, k));
                    self.text("\u{2026}", &self.fonts.group, rf(dr.left + 8.0, dr.top, dr.right, dr.bottom), p.text);
                    self.push_hit(Hit::CrumbOverflow, dr);
                    self.crumb_at.set(dr);
                    x = dr.right + 2.0;
                    self.text("\u{E76C}", &self.fonts.icon_s, rf(x + 3.0, 40.0, x + chev_w, 70.0), p.sub);
                    x += chev_w;
                }
                for (k_i, &pi) in chain.iter().enumerate().skip(start) {
                    let is_last = k_i + 1 == chain.len();
                    let seg_title = self.pages[pi].title;
                    let tw = widths[k_i].min((max_end - x).max(40.0));
                    let sr = rf(x, 34.0, (x + tw + 6.0).min(max_end), 76.0);
                    if is_last {
                        self.text(seg_title, &self.fonts.title, sr, p.text);
                    } else {
                        let hk = self.heat(Hit::Link(pi));
                        if hk > 0.01 {
                            self.fill(rf(sr.left - 4.0, 40.0, sr.right, 70.0), 7.0, alpha(p.btn_hot, hk * 0.8));
                        }
                        self.text(seg_title, &self.fonts.title, sr, mix(p.sub, p.text, hk));
                        self.push_hit(Hit::Link(pi), rf(sr.left - 4.0, 40.0, sr.right, 70.0));
                    }
                    x = sr.right;
                    if !is_last && x + chev_w < max_end {
                        self.text("\u{E76C}", &self.fonts.icon_s, rf(x + 3.0, 40.0, x + chev_w, 70.0), p.sub);
                        x += chev_w;
                    }
                }
            } else {
                self.text(title, &self.fonts.title, rf(x, 34.0, max_end, 76.0), p.text);
                x = (x + self.text_w(title, &self.fonts.title) + 6.0).min(max_end);
            }
            *self.crumb_hidden.borrow_mut() = hidden_ancestors;
            let l = (x + 8.0).min(x1 - 32.0);
            let r = rf(l, 42.0, l + 30.0, 72.0);
            let k = self.heat(Hit::Help);
            self.fill(r, 15.0, alpha(p.btn_hot, k));
            self.text("\u{E897}", &self.fonts.icon_s, r, mix(p.faint, p.text, k));
            self.push_hit(Hit::Help, r);
            self.text(&sub, &self.fonts.body, rf(x0 + 3.0, 77.0, x1, 101.0), p.sub);
        }
        let top0 = self.top0();

        let come = self.page_t0.map_or(1.0, |t0| aether_core::anim::ease_out_cubic((t0.elapsed().as_secs_f32() * 1000.0 / COME_IN_MS).clamp(0.0, 1.0)));
        let slide = (1.0 - come) * 22.0;
        // Whole pixels, so words stay sharp on the way.
        let scroll = (self.scroll * self.scale).round() / self.scale;
        let Some(cv) = &self.cv else { return };
        // On Home the rows pass under the window buttons once the sky is gone.
        let bottom_reserve = if self.setting_up() { STEPS_H } else if self.guide_open { 132.0 } else { 0.0 };
        let clip = rf(x0 - 4.0, if !self.at_home() { CONTENT_TOP - 4.0 } else if self.scroll > HERO_H - TITLE_H - 16.0 { TITLE_H } else { 0.0 }, w, h - bottom_reserve);
        cv.faded(clip, come, || self.draw_rows(x0, x1, h, clip, top0 - scroll, slide));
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
        if self.setting_up() {
            self.draw_steps(x0, x1, h);
        } else if self.guide_open {
            self.draw_bottom_guide(x0, x1, h);
        }
        // Breadcrumb `...` overflow dropdown (Part H1) — rendered above content within window bounds.
        if self.crumb_open {
            let hidden = self.crumb_hidden.borrow().clone();
            if !hidden.is_empty() {
                self.push_hit(Hit::CrumbClose, rf(0.0, 0.0, w, h));
                let anchor = self.crumb_at.get();
                let mw = 230.0f32.min((w - 24.0).max(160.0));
                let mh = hidden.len() as f32 * 34.0 + 10.0;
                let ml = anchor.left.clamp(12.0, (w - mw - 12.0).max(12.0));
                let mt = (anchor.bottom + 4.0).clamp(12.0, (h - mh - 12.0).max(12.0));
                let mr = rf(ml, mt, ml + mw, mt + mh);
                self.fill(mr, 10.0, if self.dark { D2D1_COLOR_F { r: 0.125, g: 0.133, b: 0.165, a: 0.98 } } else { D2D1_COLOR_F { r: 0.988, g: 0.992, b: 1.0, a: 0.98 } });
                self.stroke(mr, 10.0, p.line, 1.0);
                for (idx, pi) in hidden.into_iter().enumerate() {
                    let rr = rf(ml + 5.0, mt + 5.0 + idx as f32 * 34.0, ml + mw - 5.0, mt + 37.0 + idx as f32 * 34.0);
                    let hk = self.heat(Hit::Link(pi));
                    if hk > 0.01 {
                        self.fill(rr, 7.0, alpha(p.btn_hot, hk));
                    }
                    self.text(self.pages[pi].title, &self.fonts.body, rf(rr.left + 10.0, rr.top, rr.right - 8.0, rr.bottom), p.text);
                    self.push_hit(Hit::Link(pi), rr);
                }
            }
        }
        // The scrollbar is thin until the pointer comes near.
        let ms = self.max_scroll();
        if ms > 0.0 {
            let vh = self.view_h();
            let base = top0.max(TITLE_H + 4.0);
            let track = vh - 8.0 - (base - top0);
            let thumb = (track * vh / (vh + ms)).max(40.0);
            let ty = base + (track - thumb) * (self.scroll / ms).clamp(0.0, 1.0);
            let k = if self.drag_bar.is_some() { 1.0 } else { self.heat(Hit::Bar) };
            let wide = 4.0 + 4.0 * k;
            self.fill(rf(w - 7.0 - wide, ty, w - 7.0, ty + thumb), wide * 0.5, alpha(mix(p.faint, p.accent, k), 0.6 + 0.35 * k));
            self.bar_at.set((base, track - thumb));
            self.push_hit(Hit::Bar, rf(w - 20.0, base, w, base + track));
        }
    }

    fn draw_rows(&self, x0: f32, x1: f32, h: f32, clip: D2D_RECT_F, from: f32, slide: f32) {
        let p = self.pal;
        let Some(cv) = &self.cv else { return };
        cv.set_clip(Some(clip));
        self.page_clip.set(clip);
        *self.stage_pic.borrow_mut() = None;
        self.stage_accent.set([None; 2]);
        let top = |e: usize| from + self.tops[e] + if matches!(self.entries[e], Entry::Hero) { 0.0 } else { slide };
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
            if r.bottom > clip.top - 4.0 && r.top < h {
                self.fill(r, 14.0, p.card);
                self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
            }
            e += 1;
        }
        for (e, entry) in self.entries.iter().enumerate() {
            let y = top(e);
            if y > h || y + self.heights[e] < clip.top - 4.0 {
                continue;
            }
            match entry {
                Entry::Hero => self.draw_hero(x0, x1, y),
                Entry::Stage => {
                    let r = rf(x0, y, x1, y + STAGE_H);
                    let seen = self.looked_at();
                    *self.over.borrow_mut() = seen.and_then(model::look);
                    self.draw_stage(r, clip);
                    *self.over.borrow_mut() = None;
                    cv.set_clip(Some(clip));
                    if let Some(i) = seen {
                        self.draw_look_name(i, r);
                    }
                }
                Entry::Head(t) => self.text(t, &self.fonts.group, rf(x0 + 4.0, y + self.heights[e] - 30.0, x1, y + self.heights[e] - 4.0), p.text),
                Entry::Row(pi, ii) => {
                    if e > 0 && self.on_card(e) && self.on_card(e - 1) {
                        let theme = matches!(self.item(*pi, *ii).kind, Kind::Action(model::Act::ApplyTheme(_)));
                        self.line(x0 + if theme { LOOK_W + 30.0 } else { 56.0 }, y, x1 - 1.0, y, p.line, 1.0);
                    }
                    self.draw_row(e, *pi, *ii, x0, x1, y);
                }
                Entry::More(n, open) => self.draw_more(*n, *open, x0, x1, y),
                Entry::Reset => self.draw_reset(x0, x1, y),
                Entry::Steps => {} // it does not scroll: `draw_steps`
            }
        }
        cv.set_clip(None);
    }

    /// Rows that sit on a shared card (everything except the mode cards on Home).
    fn on_card(&self, e: usize) -> bool {
        matches!(self.entries.get(e), Some(Entry::Row(p, i)) if !matches!(self.item(*p, *i).kind, Kind::SmartPreset))
    }

    /// Home: a greeting and how AetherRS is doing, on the sky.
    fn draw_hero(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        // SAFETY: only reads the clock.
        let hour = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wHour;
        let hello = match hour {
            5..=10 => "Good morning",
            11..=17 => "Good afternoon",
            _ => "Good evening",
        };
        let (first, second) = match (self.shell_ok, model::smart_preset_state(&self.store)) {
            (false, 2) => (
                "AetherRS apps are active on the Windows desktop",
                if crate::apps_triggers::is_running() {
                    "Desktop, taskbar, and Start stay Windows · triggers active (< 2 MB)".to_string()
                } else {
                    "Desktop, taskbar, and Start stay Windows · zero background shell".to_string()
                },
            ),
            (false, _) => ("AetherRS is off", "You're using the normal Windows desktop".to_string()),
            (true, 1) => ("AetherRS is running next to the Windows desktop", format!("It uses {} MB of memory", self.mem)),
            (true, _) => ("AetherRS is running in place of the Windows desktop", format!("It uses {} MB of memory", self.mem)),
        };
        let x = x0 + 2.0;
        self.text(hello, &self.fonts.big, rf(x, y + 48.0, x1, y + 94.0), p.text);
        self.text(first, &self.fonts.body, rf(x + 1.0, y + 97.0, x1, y + 119.0), p.text);
        self.text(&second, &self.fonts.body, rf(x + 1.0, y + 119.0, x1, y + 141.0), p.sub);
        let look = self.pages.iter().position(|pg| pg.id == "appearance").unwrap_or(0);
        let mut l = x;
        for (hit, label) in [(Hit::Update, "Check for updates"), (Hit::Link(look), "Change the look")] {
            let r = rf(l, y + 157.0, l + self.text_w(label, &self.fonts.pill) + 42.0, y + 195.0);
            let hot = self.heat(hit);
            if hit == Hit::Update {
                for g in [10.0f32, 7.0, 4.0] {
                    self.glow(rf(r.left - g * 0.4, r.top + 5.0, r.right + g * 0.4, r.bottom + g), 9.0 + g, 0.08 + 0.05 * hot);
                }
                self.glow(r, 9.0, 1.0);
                self.fill(r, 9.0, D2D1_COLOR_F { a: 0.12 * hot, ..p.on_accent });
            } else {
                self.fill(r, 9.0, mix(p.btn, p.btn_hot, hot));
            }
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 8.5, if hit == Hit::Update { alpha(p.on_accent, 0.2) } else { p.line }, 1.0);
            self.text(label, &self.fonts.pill, r, if hit == Hit::Update { p.on_accent } else { p.text });
            self.push_hit(hit, r);
            l = r.right + 10.0;
        }
    }

    fn val(&self, key: &str, def: &str) -> String {
        self.val_in("shell", key, def)
    }

    /// A setting as the small desktop shows it: from the theme that is looked at, or as it is.
    fn val_in(&self, sec: &str, key: &str, def: &str) -> String {
        if let Some(v) = self.over.borrow().as_ref().and_then(|t| t.value(&self.store, sec, key).map(|v| v.unwrap_or(def).to_string())) {
            return v;
        }
        self.store.get(sec, key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| def.to_string())
    }

    /// Theme under the mouse or the keyboard on this page, or the one that was opened.
    fn looked_at(&self) -> Option<usize> {
        if self.searching() || self.pages[self.page].id != "themes" && !(self.setting_up() && self.step == Step::Look) {
            return None;
        }
        let row = match self.hot {
            Some(Hit::Row(e) | Hit::Opt(e, _)) => Some(e),
            _ => self.focus.filter(|_| self.kb_focus),
        };
        let of = |e: usize| match self.entries.get(e) {
            Some(Entry::Row(p, i)) => match self.item(*p, *i).kind {
                Kind::Action(model::Act::ApplyTheme(n)) => Some(n),
                _ => None,
            },
            _ => None,
        };
        row.and_then(of).or(self.shown)
    }

    /// The whole desktop of a theme as a small picture.
    fn draw_look(&self, i: usize, x: f32, y: f32) {
        let (Some(cv), Some(look)) = (&self.cv, model::look(i)) else { return };
        let k = LOOK_W / LOOK_DESK;
        let clip = self.page_clip.get();
        *self.over.borrow_mut() = Some(look);
        let r = rf(0.0, 0.0, LOOK_DESK, LOOK_DESK * 9.0 / 16.0);
        // Its words are part of a picture.
        cv.scaled(k, x, y, || self.draw_stage(r, rf(0.0, (clip.top - y) / k, r.right, r.bottom)));
        *self.over.borrow_mut() = None;
        cv.set_clip(Some(clip));
    }

    /// A name on the small desktop, so that nobody takes a preview for the look of now.
    fn draw_look_name(&self, i: usize, r: D2D_RECT_F) {
        let Some(look) = model::look(i) else { return };
        let w = self.text_w(&look.name, &self.fonts.pill).min(260.0) + 44.0;
        let q = rf(r.right - w - 12.0, r.top + 8.0, r.right - 12.0, r.top + 32.0);
        self.fill(q, 12.0, D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.09, a: 0.78 });
        let c = rgb(243, 244, 250);
        self.text("\u{E7B3}", &self.fonts.icon_s, rf(q.left + 6.0, q.top, q.left + 30.0, q.bottom), c);
        self.text(&look.name, &self.fonts.pill, rf(q.left + 28.0, q.top, q.right - 8.0, q.bottom), c);
    }

    /// The desktop as it looks with these settings: background, taskbar, notch, widgets, and a window in the theme.
    fn draw_stage(&self, r: D2D_RECT_F, clip: D2D_RECT_F) {
        let Some(cv) = &self.cv else { return };
        let theme = self.over.borrow().clone();
        // Settings follows the look that is in use; the small desktop has the one of the theme.
        let dark = match (&theme, self.val("theme", "dark").as_str()) {
            (None, _) => self.dark,
            (_, "light") => false,
            (_, "system") => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
            _ => true,
        };
        let p = self.pal;
        let on = |key: &str, def: &str| self.val(key, def) == "1";
        for i in (1..=5).rev() {
            let g = i as f32 * 2.0;
            self.fill(rf(r.left - g * 0.5, r.top + g, r.right + g * 0.5, r.bottom + g), 14.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.05, a: if self.dark { 0.06 } else { 0.022 } });
        }
        let own = theme.as_ref().and_then(|t| self.thumbs.get_wide(t.picture(&self.store)?, self.h, 640.0));
        let pic = own.or_else(|| self.stage_pic.borrow_mut().get_or_insert_with(|| self.wallpaper.picture(self.h)).clone());
        if let Some(pic) = pic {
            cv.cover(pic.id, &pic.px, pic.w, pic.h, r, 14.0);
        } else {
            let plain = crate::reg::get_string(r"Control Panel\Colors", "Background").filter(|c| !c.trim().is_empty());
            match plain {
                Some(c) => self.fill(r, 14.0, parse_color(&c)),
                None => self.glow(r, 14.0, 1.0),
            }
        }
        cv.set_clip(Some(rf(r.left.max(clip.left), r.top.max(clip.top), r.right, r.bottom)));
        let (dark_ui, light_ui) = (rgb(22, 22, 32), rgb(243, 244, 250));
        let (ui, ink) = if dark { (dark_ui, light_ui) } else { (light_ui, dark_ui) };
        let chosen = self.val("accent", "");
        let accent = if theme.is_some() && chosen.len() == 6 {
            parse_color(&chosen)
        } else {
            let mut known = self.stage_accent.get();
            let a = *known[dark as usize].get_or_insert_with(|| accent(dark));
            self.stage_accent.set(known);
            a
        };
        let cx = (r.left + r.right) * 0.5;
        // SAFETY: only reads the clock.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let time = format!("{:02}:{:02}", t.wHour, t.wMinute);
        let _own = crate::lang::raw();

        // A taskbar at the top moves the notch and the widgets down.
        let push = if self.val("mode", "1") == "3" || on("barpos", "0") { if self.val("mode", "1") == "1" || self.val("mode", "1") == "0" { 56.0 } else { 40.0 } } else { 0.0 };
        if on("widgets", "1") {
            let aside = if self.val("barpos", "0") == "2" && self.val("mode", "1") != "3" { 52.0 } else { 0.0 };
            let c = rf(r.left + 18.0 + aside, r.top + 18.0 + push, r.left + 138.0 + aside, r.top + 82.0 + push);
            self.fill(c, 12.0, alpha(ui, 0.74));
            self.text(&time, &self.fonts.title, rf(c.left + 14.0, c.top + 4.0, c.right, c.top + 42.0), ink);
            self.fill(rf(c.left + 15.0, c.bottom - 17.0, c.left + 74.0, c.bottom - 12.0), 2.5, alpha(ink, 0.45));
            let c = rf(c.right + 10.0, c.top, c.right + 86.0, c.bottom);
            self.fill(c, 12.0, alpha(ui, 0.74));
            for i in 0..15 {
                let (x, y) = (c.left + 15.0 + (i % 5) as f32 * 11.5, c.top + 18.0 + (i / 5) as f32 * 14.0);
                self.circle(x, y, if i == 8 { 5.0 } else { 2.4 }, if i == 8 { accent } else { alpha(ink, 0.5) });
            }
        }
        let page = self.pages[self.page].id;
        if matches!(page, "appearance" | "themes") {
            let c = rf(r.right - 246.0, r.top + 30.0 + push, r.right - 30.0, r.top + push + if page == "themes" { 116.0 } else { 138.0 });
            if c.left > cx + 70.0 {
                for i in (1..=4).rev() {
                    let g = i as f32 * 2.0;
                    self.fill(rf(c.left - g, c.top - g + 4.0, c.right + g, c.bottom + g + 4.0), 10.0 + g, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.06 });
                }
                let see = match self.val_in("files", "surface", "mica").as_str() {
                    "glass" => self.val_in("files", "opacity", "100").parse::<f32>().unwrap_or(100.0).clamp(40.0, 100.0) / 100.0,
                    _ => 1.0,
                };
                self.fill(c, 10.0, alpha(if dark { rgb(32, 31, 46) } else { rgb(252, 252, 255) }, see));
                for i in 0..3 {
                    self.circle(c.right - 14.0 - i as f32 * 12.0, c.top + 13.0, 2.4, alpha(ink, 0.4));
                }
                self.fill(rf(c.left + 14.0, c.top + 11.0, c.left + 62.0, c.top + 16.0), 2.5, alpha(ink, 0.75));
                for (i, w) in [120.0f32, 160.0, 92.0].into_iter().enumerate() {
                    let y = c.top + 38.0 + i as f32 * 14.0;
                    self.fill(rf(c.left + 14.0, y, c.left + 14.0 + w, y + 5.0), 2.5, alpha(ink, 0.26));
                }
                self.fill(rf(c.right - 74.0, c.bottom - 26.0, c.right - 14.0, c.bottom - 10.0), 5.0, accent);
            }
        }
        if on("notch", "1") {
            let nt = r.top + push;
            let c = match self.val("notchstyle", "0").as_str() {
                "1" => alpha(ui, 0.30),
                "2" => rgb(10, 10, 16),
                "3" => accent,
                "4" => parse_color(&self.val("notchcolor", "141828")),
                _ => rgb(14, 14, 22),
            };
            let a = self.val("notchopacity", "84").parse::<f32>().unwrap_or(84.0) / 100.0;
            let light = c.r + c.g + c.b > 1.8;
            let c = alpha(c, if c.a < 1.0 { 1.0 } else { a.clamp(0.2, 1.0) });
            self.fill(rf(cx - 82.0, nt - if push > 0.0 { 0.0 } else { 20.0 }, cx + 82.0, nt + 25.0), 13.0, c);
            let on_c = if light { dark_ui } else { light_ui };
            self.text("\u{E8D6}", &self.fonts.icon_s, rf(cx - 74.0, nt, cx - 50.0, nt + 24.0), on_c);
            self.fill(rf(cx - 44.0, nt + 9.5, cx + 28.0, nt + 14.5), 2.5, alpha(on_c, 0.65));
            for (i, high) in [4.0f32, 8.0, 5.5, 9.0].into_iter().enumerate() {
                let x = cx + 48.0 + i as f32 * 6.0;
                self.fill(rf(x, nt + 12.0 - high * 0.5, x + 3.0, nt + 12.0 + high * 0.5), 1.5, accent);
            }
        }

        // The taskbar.
        let plain = if dark { dark_ui } else { light_ui };
        let base = match self.val("tbcolormode", "0").as_str() {
            "1" => plain,
            "2" => parse_color(&self.val("tbcolor", "12162E")),
            _ => mix(plain, accent, if dark { 0.30 } else { 0.22 }),
        };
        let see = on("glass", "1") && self.val("tbstyle", "0") != "3";
        let a = if see { (self.val("tbopacity", "70").parse::<f32>().unwrap_or(70.0) / 100.0).clamp(0.06, 1.0) } else { 1.0 };
        let bar = alpha(base, a);
        // What stands on the bar has to stand out from it.
        let on_bar = if base.r * 0.3 + base.g * 0.6 + base.b * 0.1 > 0.55 && a > 0.35 { dark_ui } else if a > 0.35 { light_ui } else { ink };
        let icon = if on("small", "0") { 18.0 } else { 23.0 } * (self.val("barsize", "100").parse::<f32>().unwrap_or(100.0) / 100.0).clamp(0.8, 1.4);
        if matches!(page, "themes" | "notch") {
            self.draw_pops(r, ui, ink, accent, push);
        }
        // Left edge of a taskbar that is `w` wide.
        let side = |w: f32| match self.val("baralign", "0").as_str() {
            "1" => r.left + 16.0,
            "2" => r.right - 16.0 - w,
            _ => cx - w * 0.5,
        };
        let (step, high) = (icon + 11.0, icon + 17.0);
        let search = on("search", "1");
        let apps = ["aetherfiles.exe", "aetherphotos.exe", "aethermedia.exe", "aethernotepad.exe", "aethercalc.exe"];
        let clock = on("trayclock", "1");
        let first = step * if search { 2.0 } else { 1.0 };
        let mid = step * apps.len() as f32;
        let last = if clock { 50.0 } else { 0.0 };
        let mode = self.val("mode", "1");
        let split = mode == "3";
        let up = split || on("barpos", "0"); // on(..) = the value is 1
        let bottom = match (up, mode.as_str()) {
            (true, "2" | "3") => r.top + high,
            (true, _) => r.top + 12.0 + high,
            (_, "2") => r.bottom,
            _ => r.bottom - 12.0,
        };
        let stands = match self.val("barpos", "0").as_str() {
            "2" => 1,
            "3" => 2,
            _ => 0,
        };
        if stands != 0 && !split {
            // At the side: everything in one column.
            let n = 1 + search as usize + apps.len() + clock as usize;
            let step = step.min((r.bottom - r.top - 24.0) / n as f32);
            let icon = icon.min(step - 6.0);
            let len = step * n as f32 + 10.0;
            let full = mode == "2";
            let edge = if full { 0.0 } else { 10.0 };
            let l = if stands == 1 { r.left + edge } else { r.right - edge - high };
            let t = match self.val("baralign", "0").as_str() {
                _ if full && !on("iconsleft", "0") => (r.top + r.bottom - len) * 0.5,
                "1" if !full => r.top + 10.0,
                "2" if !full => r.bottom - 10.0 - len,
                _ if full => r.top + 6.0,
                _ => (r.top + r.bottom - len) * 0.5,
            };
            if full {
                self.fill(rf(l, r.top, l + high, r.bottom), 0.0, bar);
            } else {
                self.fill(rf(l, t, l + high, t + len), 12.0, bar);
                self.stroke(rf(l + 0.5, t + 0.5, l + high - 0.5, t + len - 0.5), 11.5, alpha(on_bar, 0.14), 1.0);
            }
            let mid = l + high * 0.5;
            let row = |i: usize| t + 5.0 + step * (i as f32 + 0.5);
            let half = icon * 0.43;
            for (i, c) in [rgb(76, 206, 255), rgb(36, 178, 255), rgb(18, 150, 245), rgb(0, 120, 212)].into_iter().enumerate() {
                let (x, y) = (mid - half + (i % 2) as f32 * (half + 0.8), row(0) - half + (i / 2) as f32 * (half + 0.8));
                self.fill(rf(x, y, x + half - 0.8, y + half - 0.8), 1.5, c);
            }
            if search {
                self.text("\u{E721}", &self.fonts.icon_s, rf(l, row(1) - 14.0, l + high, row(1) + 14.0), on_bar);
            }
            for (i, exe) in apps.into_iter().enumerate() {
                let h = self.app_icon(exe, icon);
                if !h.0.is_null() {
                    cv.icon(h, mid - icon * 0.5, row(1 + search as usize + i) - icon * 0.5, icon, 1.0);
                }
            }
            if clock {
                self.text(&time, &self.fonts.pill, rf(l, row(n - 1) - 12.0, l + high, row(n - 1) + 12.0), on_bar);
            }
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
            return;
        }
        let (top, cy) = (bottom - high, bottom - high * 0.5);
        let pill = |l: f32, w: f32| {
            let q = rf(l - 7.0, top, l + w + 7.0, bottom);
            self.fill(q, 12.0, bar);
            self.stroke(rf(q.left + 0.5, q.top + 0.5, q.right - 0.5, q.bottom - 0.5), 11.5, alpha(on_bar, 0.14), 1.0);
        };
        // Where the three groups begin.
        let (x_start, x_apps, x_clock) = match mode.as_str() {
            "0" => {
                let all = first + mid + last + if clock { 48.0 } else { 24.0 };
                let l = side(all);
                pill(l, first);
                pill(l + first + 24.0, mid);
                if clock {
                    pill(l + first + mid + 48.0, last);
                }
                (l, l + first + 24.0, l + first + mid + 48.0)
            }
            "2" => {
                self.fill(rf(r.left, if up { top - 16.0 } else { top }, r.right, if up { bottom } else { bottom + 16.0 }), 0.0, bar);
                let l = cx - (first + mid) * 0.5;
                (l, l + first, r.right - last - 16.0)
            }
            "3" => {
                self.fill(rf(r.left, top - 16.0, r.right, bottom), 0.0, bar);
                let l = side(mid);
                let (t, b) = (r.bottom - 12.0 - high, r.bottom - 12.0);
                self.fill(rf(l - 7.0, t, l + mid + 7.0, b), 12.0, bar);
                self.stroke(rf(l - 6.5, t + 0.5, l + mid + 6.5, b - 0.5), 11.5, alpha(on_bar, 0.14), 1.0);
                (r.left + 12.0, l, r.right - last - 16.0)
            }
            _ => {
                let l = side(first + mid + last);
                pill(l, first + mid + last);
                (l, l + first, l + first + mid)
            }
        };
        let (sx, half) = (x_start + step * 0.5, icon * 0.43);
        for (i, c) in [rgb(76, 206, 255), rgb(36, 178, 255), rgb(18, 150, 245), rgb(0, 120, 212)].into_iter().enumerate() {
            let (dx, dy) = ((i % 2) as f32, (i / 2) as f32);
            let (l, t) = (sx - half + dx * (half + 0.8), cy - half + dy * (half + 0.8));
            self.fill(rf(l, t, l + half - 0.8, t + half - 0.8), 1.5, c);
        }
        if search {
            self.text("\u{E721}", &self.fonts.icon_s, rf(x_start + step, top, x_start + step * 2.0, bottom), on_bar);
        }
        for (i, exe) in apps.into_iter().enumerate() {
            let h = self.app_icon(exe, icon);
            if !h.0.is_null() {
                let ay = if split { r.bottom - 12.0 - high * 0.5 } else { cy };
                cv.icon(h, x_apps + step * (i as f32 + 0.5) - icon * 0.5, ay - icon * 0.5, icon, 1.0);
            }
        }
        if clock {
            self.text(&time, &self.fonts.pill, rf(x_clock, top, x_clock + last, bottom), on_bar);
        }
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, p.line, 1.0);
    }

    /// Split `s` into at most two lines that fit `w` (the second line gets an ellipsis if still too long).
    fn wrap2(&self, s: &str, f: &Font, w: f32) -> (String, Option<String>) {
        // In the language on screen first: half a sentence has no translation.
        let s = &*crate::lang::tr(s);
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

    /// A notification and the volume on the small desktop, where the settings put them outside the notch.
    fn draw_pops(&self, r: D2D_RECT_F, ui: D2D1_COLOR_F, ink: D2D1_COLOR_F, accent: D2D1_COLOR_F, push: f32) {
        let on = |key: &str, def: &str| self.val(key, def) == "1";
        let notch = on("notch", "1");
        let (back, ink, fill) = match self.val("poplook", "0").as_str() {
            "1" => (ui, ink, accent),
            "2" => {
                let c = if accent.r * 0.3 + accent.g * 0.6 + accent.b * 0.1 > 0.55 { rgb(22, 22, 32) } else { rgb(243, 244, 250) };
                (accent, c, c)
            }
            _ => (alpha(ui, 0.78), ink, accent),
        };
        let side = self.val("barpos", "0");
        // The room between the taskbars.
        let low = if matches!(side.as_str(), "1" | "2" | "3") && self.val("mode", "1") != "3" { 10.0 } else { 58.0 };
        let (top, bottom) = (r.top + push + 10.0, r.bottom - low);
        if on("notchnotif", "1") && (on("notifstyle", "0") || !notch) {
            let at = self.val("notifpos", "0");
            let (w, h) = (136.0, 36.0);
            let l = if matches!(at.as_str(), "2" | "3") { r.left + 14.0 + if side == "2" { 46.0 } else { 0.0 } } else { r.right - 14.0 - w - if side == "3" { 46.0 } else { 0.0 } };
            let t = if matches!(at.as_str(), "1" | "3") { top } else { bottom - h };
            self.fill(rf(l, t, l + w, t + h), 9.0, back);
            self.stroke(rf(l + 0.5, t + 0.5, l + w - 0.5, t + h - 0.5), 8.5, alpha(ink, 0.12), 1.0);
            self.fill(rf(l + 9.0, t + 9.0, l + 27.0, t + 27.0), 5.0, alpha(fill, 0.9));
            self.fill(rf(l + 35.0, t + 11.0, l + 92.0, t + 15.5), 2.2, alpha(ink, 0.8));
            self.fill(rf(l + 35.0, t + 21.0, l + 120.0, t + 25.0), 2.0, alpha(ink, 0.36));
        }
        let hud = self.val("hudstyle", "0");
        if !on("notchhud", "1") || hud == "0" && notch {
            return;
        }
        let cx = (r.left + r.right) * 0.5;
        let track = alpha(ink, 0.2);
        match hud.as_str() {
            "2" => {
                let (l, m) = (r.right - 40.0 - if side == "3" { 46.0 } else { 0.0 }, (top + bottom) * 0.5 - 14.0);
                self.fill(rf(l, m - 34.0, l + 20.0, m + 34.0), 10.0, back);
                self.fill(rf(l + 8.0, m - 25.0, l + 12.0, m + 25.0), 2.0, track);
                self.fill(rf(l + 8.0, m - 5.0, l + 12.0, m + 25.0), 2.0, fill);
            }
            "3" => {
                let t = bottom - 66.0;
                self.fill(rf(cx - 30.0, t, cx + 30.0, t + 60.0), 9.0, back);
                self.text("\u{E767}", &self.fonts.icon, rf(cx - 13.0, t + 10.0, cx + 13.0, t + 36.0), ink);
                self.fill(rf(cx - 21.0, t + 45.0, cx + 21.0, t + 49.0), 1.0, track);
                self.fill(rf(cx - 21.0, t + 45.0, cx + 6.0, t + 49.0), 1.0, fill);
            }
            _ => {
                let t = bottom - 22.0;
                self.fill(rf(cx - 52.0, t, cx + 52.0, t + 20.0), 10.0, back);
                self.fill(rf(cx - 42.0, t + 6.0, cx - 34.0, t + 14.0), 4.0, alpha(ink, 0.8));
                self.fill(rf(cx - 26.0, t + 8.5, cx + 40.0, t + 11.5), 1.5, track);
                self.fill(rf(cx - 26.0, t + 8.5, cx + 14.0, t + 11.5), 1.5, fill);
            }
        }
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
                cv.icon(h, x, cy - 13.0, 26.0, if enabled { 1.0 } else { 0.45 });
                return;
            }
        }
        // The app's own icon, once it was read.
        if let (Kind::Action(model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::Uninstall(_)), Some(cv)) = (&it.kind, &self.cv) {
            if let Some(h) = crate::updates::installed::icon(it.title) {
                cv.icon(h, x - 1.0, cy - 14.0, 28.0, if enabled { 1.0 } else { 0.45 });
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
        if matches!(it.kind, Kind::HotspotCard) {
            return self.draw_hotspot_card(e, x0, x1, y);
        }
        if matches!(it.kind, Kind::AccountHero) {
            return self.draw_account_hero(e, x0, x1, y);
        }
        if nearby::in_list(&it.kind) && self.near_page() {
            return self.draw_near(e, &it.kind, x0, x1, y);
        }
        let rh = self.heights[e];
        let enabled = self.store.req_ok(it);
        let hot = enabled && matches!(self.hot, Some(Hit::Row(j)) | Some(Hit::Opt(j, _)) | Some(Hit::Drop(j)) if j == e);
        let warm = self.ease((ROW, e, 0), f32::from(hot && row_clickable(it)), 18.0);
        self.fill(rf(x0 + 4.0, y + 4.0, x1 - 4.0, y + rh - 4.0), 10.0, alpha(p.hover, warm));
        if self.guide_target_entry() == Some(e) {
            self.fill(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 10.0, alpha(p.accent, if self.dark { 0.14 } else { 0.09 }));
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 10.0, p.accent, 2.0);
        } else if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 + 3.0, y + 3.0, x1 - 3.0, y + rh - 3.0), 8.0, p.accent, 2.0);
        }
        self.push_hit(Hit::Row(e), rf(x0, y, x1, y + rh));

        let gallery = matches!(it.kind, Kind::Gallery | Kind::Videos);
        let tiles = it.look == Look::SwitchTiles || gallery;
        let cy = y + if tiles { ROW_H * 0.5 } else { rh * 0.5 };
        let right = x1 - 18.0;
        let look = if let Kind::Action(model::Act::ApplyTheme(i)) = it.kind { Some(i) } else { None };
        match look {
            Some(i) => self.draw_look(i, x0 + 14.0, y + (rh - LOOK_W * 9.0 / 16.0) * 0.5),
            None => self.row_icon(it, x0 + 16.0, cy, enabled),
        }

        // The control is drawn first so the text knows how much room is left.
        let left = if tiles { right } else { self.draw_control(e, it, right, cy, enabled, hot) };
        let tx0 = x0 + if look.is_some() { LOOK_W + 32.0 } else { 58.0 };
        let tw = (left - 16.0 - tx0).max(60.0);
        let (tc, dc) = if enabled { (p.text, p.sub) } else { (p.faint, p.faint) };
        let desc = if enabled { self.row_desc(it) } else { self.req_reason(it) };
        let (d1, d2) = self.wrap2(&desc, &self.fonts.small, tw);
        let bar = if d2.is_none() { update_part(it) } else { None };
        let ty = cy - if d2.is_some() { 28.0 } else if bar.is_some() { 25.0 } else if d1.is_empty() { 11.0 } else { 20.0 };
        // Names of apps and Windows updates stay as they are.
        let name = matches!(it.kind, Kind::Action(model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::SpaceGo(_) | model::Act::SpaceAppRemove(_) | model::Act::UpdInfo | model::Act::Uninstall(_))).then(crate::lang::raw);
        self.text(it.title, &self.fonts.group, rf(tx0, ty, tx0 + tw, ty + 21.0), tc);
        drop(name);
        if enabled && self.store.is_custom(it) {
            // "Changed from default" marker.
            let w = self.text_w(it.title, &self.fonts.group);
            if w + 14.0 < tw {
                self.circle(tx0 + w + 9.0, ty + 11.0, 2.5, p.accent);
            }
        }
        if let Some(look) = look.and_then(model::look) {
            // How much it asks of the PC, beside its name.
            let (word, c) = match look.weight {
                0 => ("Light on the PC", rgb(46, 176, 110)),
                1 => ("Medium", p.sub),
                _ => ("Heavy on the PC", rgb(224, 138, 40)),
            };
            let l = tx0 + self.text_w(it.title, &self.fonts.group) + 12.0;
            let w = self.text_w(word, &self.fonts.small) + 16.0;
            if l + w < tx0 + tw {
                self.fill(rf(l, ty + 2.0, l + w, ty + 20.0), 9.0, alpha(c, 0.16));
                self.text(word, &self.fonts.small, rf(l + 8.0, ty + 2.0, l + w, ty + 20.0), c);
            }
        }
        self.text(&d1, &self.fonts.small, rf(tx0, ty + 21.0, tx0 + tw, ty + 38.0), dc);
        if let Some(d2) = d2 {
            self.text(&d2, &self.fonts.small, rf(tx0, ty + 37.0, tx0 + tw, ty + 54.0), dc);
        }
        if let Some((part, paused)) = bar {
            // The bar glides from one report to the next.
            let part = self.ease_from((BAR, e, 0), 0.0, part, 7.0);
            let (l, r, t) = (tx0, tx0 + tw - 8.0, ty + 43.0);
            self.fill(rf(l, t, r, t + 4.0), 2.0, p.track);
            let done = rf(l, t, l + ((r - l) * part).max(4.0), t + 4.0);
            let live = self.ease((BAR, e, 1), f32::from(!paused), 8.0);
            self.fill(done, 2.0, alpha(p.faint, 1.0 - live));
            self.glow(done, 2.0, live);
        }
        if gallery {
            self.draw_gallery(e, &it.kind, tx0, right, y + ROW_H);
        } else if tiles {
            self.draw_tiles(e, it, tx0, right, y + ROW_H, enabled);
        }
    }

    /// Row description; a few rows show their live value instead.
    fn row_desc(&self, it: &Item) -> String {
        match it.kind {
            Kind::Place { .. } if self.store.get(it.sec, it.key).is_some_and(|v| v.trim() == crate::places::AUTO) => {
                match crate::places::last() {
                    Some((p, crate::places::From::Position)) => format!("{} \u{2014} from Windows Location", p.name),
                    Some((p, crate::places::From::TimeZone)) => {
                        if crate::places::location_consent_off() {
                            format!("Estimated from time zone ({}) \u{2014} Windows Location is off in Privacy. Turn it on or pick your city.", p.name)
                        } else {
                            format!("Estimated from time zone ({}) \u{2014} Windows gave no position. Pick your city or enable Location.", p.name)
                        }
                    }
                    None => "Looking for where you are\u{2026}".into(),
                }
            }
            Kind::Action(model::Act::ChooseScreenshotFolder) => {
                crate::snip::screenshot_dir(&self.store.get("capture", "folder").unwrap_or_default())
            }
            Kind::Action(model::Act::KeyApp(n)) => {
                let p = self.store.get("keys", &format!("app{n}path")).unwrap_or_default();
                p.rsplit('\\').next().filter(|n| !n.is_empty()).map_or_else(|| it.desc.to_string(), str::to_string)
            }
            Kind::Action(model::Act::LaunchTarget("ms-settings:display")) => model::display_text(),
            Kind::Action(model::Act::LaunchTarget("ms-settings:batterysaver-usagedetails")) => crate::battery::health().map(|h| h.text()).unwrap_or_default(),
            Kind::LiveChoice { id: model::LiveChoiceId::PowerPlan, .. } => {
                model::battery_text().map_or_else(|| it.desc.to_string(), |b| format!("Battery: {b}"))
            }
            Kind::LiveToggle(sw) if model::locked(sw) => "Your organization or this PC's administrator decides this".to_string(),
            Kind::Action(model::Act::UpdWindowsCheck) => {
                let restart = crate::updates::pending::ready();
                crate::updates::with(|s| crate::updates::win_text(s, restart))
            }
            Kind::Action(model::Act::UpdInfo) => crate::updates::with(|s| crate::updates::win_item_text(s, it.title, it.desc)),
            Kind::Action(model::Act::UpdAppsCheck) => crate::updates::with(|s| crate::updates::apps_text(s)),
            Kind::Action(model::Act::UpdApp(i)) => {
                crate::updates::with(|s| s.app_list.get(i).map(|a| crate::updates::app_text(s, a)).unwrap_or_default())
            }
            Kind::Action(model::Act::GetApp(i)) => crate::updates::bundle::text(i),
            Kind::Action(model::Act::GameBarAction) => {
                if crate::gamebar::is_repairing() {
                    "Registering Game Bar for this account\u{2026}".into()
                } else {
                    match crate::gamebar::cached() {
                        crate::gamebar::Status::Installed(_) if crate::gamebar::is_enabled() => {
                            "Ready \u{2014} press Win+G to open the overlay".into()
                        }
                        crate::gamebar::Status::Installed(_) => {
                            "Installed, currently disabled \u{2014} click Enable to turn on Win+G".into()
                        }
                        crate::gamebar::Status::NeedsRegistration(_) => {
                            "Installed on this PC, but not registered for this account".into()
                        }
                        crate::gamebar::Status::NotInstalled => "Not installed \u{2014} get it from Microsoft Store".into(),
                    }
                }
            }
            Kind::Action(model::Act::GameBarToggle) => {
                if crate::gamebar::is_enabled() {
                    "Enabled \u{2014} Win+G and Game Bar capture are allowed".into()
                } else {
                    "Disabled \u{2014} Game Bar is turned off in Windows settings".into()
                }
            }
            Kind::Action(model::Act::ToggleWinWidgets) => match crate::win_widgets_policy::state() {
                crate::win_widgets_policy::PolicyState::WindowsOn => {
                    "On \u{2014} Windows' own Widgets panel is allowed".into()
                }
                crate::win_widgets_policy::PolicyState::TurnedOffByAether => {
                    "Off \u{2014} Turned off by AetherRS policy (all accounts)".into()
                }
                crate::win_widgets_policy::PolicyState::ManagedByOrg(_) => {
                    "Managed by your administrator or organization (not modified by AetherRS)".into()
                }
            },
            Kind::Action(model::Act::CheckUpdates) => {
                format!("{} \u{00B7} {}", crate::version::display_full(), crate::lang::tr("Check for a newer release on GitHub"))
            }
            Kind::Action(model::Act::PerfMetric(k)) => match model::perf_stats::snapshot() {
                Some(s) => match k {
                    0 => s.cpu_text,
                    1 => s.ram_text,
                    2 => s.gpu_text,
                    3 => s.disk_text,
                    4 => s.procs_text,
                    5 => s.startup_text,
                    6 => s.aether_text,
                    _ => it.desc.to_string(),
                },
                None => {
                    model::perf_stats::refresh_async();
                    it.desc.to_string()
                }
            },
            Kind::Action(model::Act::NetInfo(k)) => {
                let s = model::net_info::snapshot();
                match k {
                    0 => s.wifi_summary,
                    1 => format!("{} \u{00B7} {}", s.ethernet_summary, s.ethernet_details),
                    2 => match s.flight_mode {
                        Some(true) => "On \u{2014} Wireless radios disabled (click to manage in Windows Settings)".into(),
                        Some(false) => "Off \u{2014} Normal wireless operation (click to toggle in Windows Settings)".into(),
                        None => "Status unavailable on this PC (click to open Windows Flight Mode)".into(),
                    },
                    3 => {
                        if s.dialup_profiles.is_empty() {
                            "No dial-up connections configured (click to open Dial-up)".into()
                        } else {
                            format!("{} profile(s): {}", s.dialup_profiles.len(), s.dialup_profiles.join(", "))
                        }
                    }
                    5 => it.desc.to_string(),
                    6 => format!("{} \u{00B7} {}", s.wifi_summary, s.ethernet_summary),
                    7 => {
                        let a = model::privacy_activity::query_active_media();
                        model::privacy_activity::format_activity_summary(&a)
                    }
                    8 => {
                        let mut p = Vec::new();
                        if !s.ethernet_desc.is_empty() { p.push(s.ethernet_desc); }
                        if !s.ethernet_ipv4.is_empty() { p.push(format!("IPv4 {}", s.ethernet_ipv4)); }
                        if !s.ethernet_gateway.is_empty() { p.push(format!("GW {}", s.ethernet_gateway)); }
                        if !s.ethernet_dns.is_empty() { p.push(format!("DNS {}", s.ethernet_dns)); }
                        if !s.ethernet_mac.is_empty() { p.push(format!("MAC {}", s.ethernet_mac)); }
                        if p.is_empty() { "No active Ethernet adapter properties".into() } else { p.join(" · ") }
                    }
                    _ => model::net_info::proxy_summary(&s),
                }
            }
            Kind::Action(model::Act::EthToggleProfile) => {
                if model::net_info::snapshot().ethernet_private_profile {
                    "Private network (discoverable on trusted LAN) · Click to switch to Public".into()
                } else {
                    "Public network (recommended, hidden from other devices) · Click to switch to Private".into()
                }
            }
            Kind::Action(model::Act::EthEditIp) => {
                let s = model::net_info::snapshot();
                if s.ethernet_dhcp {
                    format!("Automatic (DHCP){}", if s.ethernet_ipv4.is_empty() { String::new() } else { format!(" · {}", s.ethernet_ipv4) })
                } else {
                    format!("Manual · {}", s.ethernet_ipv4)
                }
            }
            Kind::Action(model::Act::EthEditDns) => {
                let s = model::net_info::snapshot();
                if s.ethernet_dns.is_empty() {
                    "Automatic (DHCP) · Click to configure custom DNS".into()
                } else {
                    format!("Current DNS: {} · Click to edit", s.ethernet_dns)
                }
            }
            Kind::Action(model::Act::Parity(key)) => {
                use model::win_parity as wp;
                if let Some(cap) = key.strip_prefix("cap:") {
                    if wp::consent_allowed(cap) { "Allowed · Click to deny".into() } else { "Denied · Click to allow".into() }
                } else {
                    match key {
                        "defender" => wp::defender_summary(),
                        "account_info" => {
                            let a = wp::query_account();
                            format!("{} · {} · {}", a.username, a.computer, if a.is_admin { "Administrator" } else { "Standard user" })
                        }
                        "dynamic_lock" => if wp::query_account().dynamic_lock { "On".into() } else { "Off".into() },
                        "game_mode" => if wp::game_mode_on() { "On — PC optimised for play".into() } else { "Off".into() },
                        "game_bar" => if wp::game_bar_on() { "On".into() } else { "Off".into() },
                        "captures" => wp::captures_folder_summary(),
                        "hags" => wp::hags_status().into(),
                        "autoplay" => if wp::autoplay_on() { "On".into() } else { "Off".into() },
                        "usb_notify" => if wp::usb_notify_on() { "On".into() } else { "Off".into() },
                        "ad_id" => if wp::advertising_id_on() { "On".into() } else { "Off".into() },
                        "track_apps" => if wp::track_app_launches_on() { "On".into() } else { "Off".into() },
                        "text_scale" => format!("{}% · Click to cycle", wp::text_scale_pct()),
                        "scrollbars" => if wp::always_show_scrollbars_on() { "On".into() } else { "Off".into() },
                        "mono_audio" => if wp::mono_audio_on() { "On".into() } else { "Off".into() },
                        "cursor_size" => format!("{} px · Click to cycle", wp::cursor_size_px()),
                        "wu_active_hours" => wp::wu_active_hours_summary(),
                        "wu_pause" => wp::wu_pause_summary(),
                        "wu_delivery" => wp::wu_delivery_opt_summary(),
                        _ => it.desc.to_string(),
                    }
                }
            }
            Kind::Action(model::Act::HotspotConfig) => model::net_info::hotspot_summary(),
            Kind::Action(model::Act::ProxyToggleAuto) => {
                if model::net_info::snapshot().proxy_auto_detect { "On — WPAD automatic detection enabled".into() } else { "Off".into() }
            }
            Kind::Action(model::Act::ProxySetScript) => {
                let u = model::net_info::snapshot().proxy_script;
                if u.is_empty() { "Not configured (click to set a PAC script URL)".into() } else { u }
            }
            Kind::Action(model::Act::ProxyToggleManual) => {
                let s = model::net_info::snapshot();
                if s.proxy_manual_on {
                    if s.proxy_server.is_empty() { "On (no server address set)".into() } else { format!("On — {}", s.proxy_server) }
                } else {
                    "Off".into()
                }
            }
            Kind::Action(model::Act::ProxySetBypass) => {
                let b = model::net_info::snapshot().proxy_bypass;
                if b.is_empty() { "None (click to add exceptions)".into() } else { b }
            }
            Kind::Action(model::Act::AboutField(k)) => {
                if let Some(s) = model::about_info::snapshot() {
                    match k {
                        0 => s.card_cpu,
                        1 => s.card_ram,
                        2 => s.card_gpu,
                        3 => s.card_storage,
                        4 => s.device_name,
                        5 => s.device_id_masked,
                        6 => s.product_id_masked,
                        7 => s.system_type,
                        8 => s.pen_and_touch,
                        9 => s.win_edition,
                        10 => s.win_version,
                        11 => s.win_installed_on,
                        12 => s.win_os_build,
                        13 => s.win_experience_pack,
                        14 => s.bios_uefi,
                        15 => s.motherboard,
                        16 => s.manufacturer,
                        17 => s.system_model,
                        18 => s.disks,
                        19 => model::net_info::snapshot().adapters_short,
                        20 => s.display_adapters,
                        21 => s.display_info,
                        22 => s.directx_version,
                        23 => s.tpm_status,
                        24 => s.secure_boot,
                        _ => s.activation_status,
                    }
                } else {
                    it.desc.to_string()
                }
            }
            Kind::Action(model::Act::NotchPageReorder) => model::notch_editor::pages_summary(&self.store),
            Kind::Action(model::Act::NotchEditCancel) if model::notch_editor::is_editing() => {
                "Preview snapshot active — restores your previous Notch configuration safely".into()
            }
            Kind::Action(model::Act::NotifSoundPick) => {
                let p = self.store.get("shell", "notifsound_custom").unwrap_or_default();
                let trimmed = p.trim();
                if trimmed.is_empty() {
                    it.desc.to_string()
                } else {
                    let name = trimmed.rsplit('\\').next().unwrap_or(trimmed);
                    format!("Active custom file: {name}")
                }
            }
            Kind::Action(model::Act::StorageNextDrive) => model::storage::overview_drive_text(),
            Kind::Action(model::Act::StorageOverview(0)) => model::storage::buckets_summary_text(),
            Kind::Action(model::Act::StorageOverview(1)) => model::storage::apps_summary_text(),
            Kind::Action(model::Act::StorageClean) => model::storage::clean_button_text(),
            Kind::Action(model::Act::StorageToggle(id)) => model::storage::category_row_text(id),
            Kind::Action(model::Act::TaskMgrIfeo) => {
                if crate::apps_triggers::taskmgr_ifeo_enabled() {
                    "Active — Ctrl+Shift+Esc opens AetherRS Task Manager (click to restore Windows)".into()
                } else {
                    it.desc.to_string()
                }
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
                        (Kind::LiveChoice { id: model::LiveChoiceId::Power(v), .. }, None) => model::power_label(*v),
                        _ => "Choose".into(),
                    };
                    self.draw_combo(e, &own, &labels, right, cy, enabled)
                } else {
                    self.draw_segments(e, &labels, cur, right, cy, enabled)
                }
            }
            Kind::Zone => {
                let name = model::clock::zone_name();
                let _own = crate::lang::raw(); // Windows has it in its own language
                self.draw_combo(e, &name, &[], right, cy, enabled)
            }
            Kind::Place { def, .. } => {
                let v = self.store.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
                self.draw_combo(e, &place_label(&v), &[], right, cy, enabled)
            }
            Kind::Gallery | Kind::Videos => right,
            Kind::Keys => {
                let v = self.store.get(it.sec, it.key).filter(|v| !v.trim().is_empty());
                let live = self.recording == Some(e);
                let _own = v.as_ref().filter(|_| !live).map(|_| crate::lang::raw());
                let label = if live { "Press the keys\u{2026}" } else { v.as_deref().unwrap_or("None") };
                let w = (self.text_w(label, &self.fonts.center) + 32.0).max(96.0);
                let r = rf(right - w, cy - 16.0, right, cy + 16.0);
                self.fill(r, 8.0, mix(p.btn, p.btn_hot, self.ease((ROW, e, 1), f32::from(hot || live), 18.0)));
                if live {
                    self.stroke(r, 8.0, p.accent, 1.5);
                }
                self.text(label, &self.fonts.center, r, if v.is_some() || live { p.text } else { p.sub });
                r.left
            }
            Kind::WifiList | Kind::BtList | Kind::VpnList | Kind::OutList | Kind::PrinterList | Kind::PrinterFoundList => right,
            Kind::Slider { def, min, max, unit } => {
                let val = match self.drag_val {
                    Some((j, v)) if j == e => v,
                    _ => self.store.slider(it),
                };
                let frac = ((val - *min) as f32 / (*max - *min).max(1) as f32).clamp(0.0, 1.0);

                // Precision Numeric Stepper stays right-anchored so dragging NEVER shifts the track!
                let btn_w = 26.0;
                let val_w = 64.0;
                let plus_r = rf(right - btn_w, cy - 14.0, right, cy + 14.0);
                let box_r = rf(plus_r.left - val_w, cy - 14.0, plus_r.left, cy + 14.0);
                let minus_r = rf(box_r.left - btn_w, cy - 14.0, box_r.left, cy + 14.0);
                let pill_r = rf(minus_r.left, cy - 14.0, plus_r.right, cy + 14.0);
                let editing = matches!(self.num_edit, Some((j, _)) if j == e);
                self.fill(pill_r, 7.0, p.btn);
                self.stroke(pill_r, 7.0, if editing { p.accent } else { p.line }, if editing { 1.5 } else { 1.0 });

                let mk = if enabled && val > *min { self.heat(Hit::NumStep(e, -1)) } else { 0.0 };
                if mk > 0.01 { self.fill(minus_r, 6.0, alpha(p.btn_hot, mk)); }
                self.text("\u{2212}", &self.fonts.center, minus_r, if enabled && val > *min { p.text } else { p.faint });
                if enabled && val > *min { self.push_hit(Hit::NumStep(e, -1), minus_r); }

                let pk = if enabled && val < *max { self.heat(Hit::NumStep(e, 1)) } else { 0.0 };
                if pk > 0.01 { self.fill(plus_r, 6.0, alpha(p.btn_hot, pk)); }
                self.text("+", &self.fonts.center, plus_r, if enabled && val < *max { p.text } else { p.faint });
                if enabled && val < *max { self.push_hit(Hit::NumStep(e, 1), plus_r); }

                let disp = if let Some((j, ref buf)) = self.num_edit {
                    if j == e { format!("{buf}|") } else { format!("{val}{unit}") }
                } else {
                    format!("{val}{unit}")
                };
                self.text(&disp, &self.fonts.center, box_r, if enabled { p.text } else { p.faint });
                if enabled { self.push_hit(Hit::NumEdit(e), box_r); }

                // Companion visual slider to the left of the stepper (fixed coordinates during drag!)
                let track_r = minus_r.left - 12.0;
                let track_l = track_r - 128.0;
                let kx = track_l + (track_r - track_l) * frac;
                self.fill(rf(track_l, cy - 2.0, track_r, cy + 2.0), 2.0, p.track);
                let done = rf(track_l, cy - 2.0, kx.max(track_l + 4.0), cy + 2.0);
                if enabled {
                    self.glow(done, 2.0, 1.0);
                } else {
                    self.fill(done, 2.0, p.faint);
                }
                let live = enabled
                    && (matches!(self.hot, Some(Hit::Slider(j, _, _)) if j == e)
                        || matches!(self.drag_slider, Some((j, _, _)) if j == e));
                self.circle(kx, cy, 9.0, p.knob);
                let big = 5.0 + 1.8 * self.ease((KNOB, e, 0), f32::from(live), 20.0);
                self.circle(kx, cy, big, if enabled { p.accent } else { p.faint });
                if enabled {
                    self.push_hit(Hit::Slider(e, track_l, track_r), rf(track_l - 8.0, cy - 16.0, track_r + 8.0, cy + 16.0));
                }

                // Reset-to-default micro button sits to the LEFT of the slider track so it never shifts the track!
                let mut left_edge = track_l - 8.0;
                if enabled && val != *def {
                    let rst_r = rf(left_edge - 26.0, cy - 13.0, left_edge, cy + 13.0);
                    let hk = self.heat(Hit::NumReset(e));
                    self.fill(rst_r, 6.0, mix(p.btn, p.btn_hot, hk));
                    self.text("\u{E72C}", &self.fonts.icon_s, rst_r, mix(p.sub, p.text, hk));
                    self.push_hit(Hit::NumReset(e), rst_r);
                    left_edge = rst_r.left - 6.0;
                }
                left_edge
            }
            Kind::HotspotCard | Kind::AccountHero => right,
            Kind::Action(a) => {
                let label = if self.arm == Some((e, 0)) { Some("Click again") } else { action_label(*a) };
                let Some(label) = label else {
                    if matches!(a, model::Act::Tell | model::Act::SpaceGo(_) | model::Act::UpdInfo | model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::UpdWindowsCheck | model::Act::UpdAppsCheck) {
                        return right; // only information, or already at work
                    }
                    // Rows that only open something get a quiet arrow instead of a button.
                    let r = rf(right - 24.0, cy - 12.0, right, cy + 12.0);
                    let sign = if matches!(a, model::Act::OpenPage(_)) { "\u{E76C}" } else { "\u{E8A7}" };
                    self.text(sign, &self.fonts.icon_s, r, mix(p.sub, p.text, self.ease((ROW, e, 1), f32::from(hot), 18.0)));
                    return r.left;
                };
                let (mut right, mut hot) = (right, hot);
                if cancel_of(*a).is_some() {
                    let r = rf(right - 32.0, cy - 16.0, right, cy + 16.0);
                    self.fill(r, 8.0, mix(p.btn, p.btn_hot, self.heat(Hit::Opt(e, CANCEL))));
                    self.text("\u{E711}", &self.fonts.icon_s, r, if enabled { p.text } else { p.faint });
                    self.push_hit(Hit::Opt(e, CANCEL), r);
                    right = r.left - 8.0;
                    hot &= self.hot != Some(Hit::Opt(e, CANCEL));
                }
                // As on every player: two bars and a triangle say it in any language.
                let sign = match label {
                    "Pause" => Some("\u{E769}"),
                    "Resume" => Some("\u{E768}"),
                    _ => None,
                };
                let w = if sign.is_some() { 32.0 } else { (self.text_w(label, &self.fonts.center) + 32.0).max(84.0) };
                let br = rf(right - w, cy - 16.0, right, cy + 16.0);
                self.fill(br, 8.0, mix(p.btn, p.btn_hot, self.ease((ROW, e, 1), f32::from(hot), 18.0)));
                let font = if sign.is_some() { &self.fonts.icon_s } else { &self.fonts.center };
                self.text(sign.unwrap_or(label), font, br, if enabled { p.text } else { p.faint });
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
        // 0 = off, 1 = on, and between them on the way.
        let k = self.ease((SWITCH, e, 0), f32::from(on), 17.0);
        if k < 1.0 {
            self.fill(r, 11.0, p.field);
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 10.5, alpha(p.faint, 1.0 - k), 1.2);
        }
        if k > 0.0 {
            if enabled {
                self.glow(r, 11.0, k);
            } else {
                self.fill(r, 11.0, alpha(p.faint, 0.45));
            }
        }
        let kx = r.left + 11.0 + (r.right - r.left - 22.0) * k;
        let kc = if !enabled { p.faint } else { mix(p.sub, p.on_accent, k) };
        // It stretches a little while it moves, and grows under the pointer.
        let (big, long) = (6.3 + 0.7 * k + 0.9 * self.ease((KNOB, e, 0), f32::from(hot), 20.0), 2.6 * (1.0 - (2.0 * k - 1.0).abs()));
        self.fill(rf(kx - big - long, cy - big, kx + big + long, cy + big), big, kc);
        // As wide as the longer of the two words, whatever the language.
        let word = self.text_w("On", &self.fonts.center).max(self.text_w("Off", &self.fonts.center));
        let l = r.left - 10.0 - (word + 2.0).max(24.0);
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
        self.fill(rf(left, cy - 17.0, right, cy + 17.0), 10.0, p.field);
        x += 3.0;
        if cur < labels.len() {
            // The light glides from one choice to the next.
            let to = widths[..cur].iter().sum::<f32>();
            let l = x + self.ease((CHOICE, e, 0), to, 19.0);
            let lamp = rf(l, cy - 14.0, l + self.ease((CHOICE, e, 1), widths[cur], 19.0), cy + 14.0);
            if enabled {
                self.glow(rf(lamp.left - 0.5, lamp.top + 1.5, lamp.right + 0.5, lamp.bottom + 2.5), 8.0, 0.16);
                self.glow(lamp, 7.0, 1.0);
            } else {
                self.fill(lamp, 7.0, alpha(p.faint, 0.35));
            }
        }
        for (o, label) in labels.iter().enumerate() {
            let r = rf(x, cy - 14.0, x + widths[o], cy + 14.0);
            let sel = self.ease((CHOICE, e, 10 + o), f32::from(o == cur), 19.0);
            if enabled {
                self.fill(r, 7.0, alpha(p.hover, self.heat(Hit::Opt(e, o)) * (1.0 - sel)));
            }
            self.text(label, &self.fonts.center, r, if enabled { mix(p.text, p.on_accent, sel) } else { p.faint });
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
        let hot = if open { 1.0 } else if enabled { self.heat(Hit::Drop(e)) } else { 0.0 };
        self.fill(r, 8.0, mix(p.btn, p.btn_hot, hot));
        if open {
            self.stroke(r, 8.0, p.accent, 1.0);
        }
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

    /// The backgrounds to choose from; the one in use has a frame.
    fn draw_gallery(&self, e: usize, kind: &Kind, x0: f32, x1: f32, y: f32) {
        let (Some(cv), p) = (&self.cv, self.pal) else { return };
        let n = model::gallery::ACROSS;
        let w = (x1 - x0 - PIC_GAP * (n - 1) as f32) / n as f32;
        let films = matches!(kind, Kind::Videos);
        for (o, file) in self.shelf(kind).iter().enumerate() {
            let (l, t) = (x0 + (o % n) as f32 * (w + PIC_GAP), y + (o / n) as f32 * (PIC_H + PIC_GAP));
            let r = rf(l, t, l + w, t + PIC_H);
            // What is not to be seen is not read: a collection can be long.
            if r.top > self.size().1 || r.bottom < 0.0 {
                continue;
            }
            let small = self.thumbs.get(file, self.h);
            match &small {
                Some(s) => cv.cover(s.id, &s.px, s.w, s.h, r, 9.0),
                None => self.fill(r, 9.0, p.field),
            }
            if films {
                // Which video this is: its name, and how long and large it is.
                let c = rgb(243, 244, 250);
                self.fill(rf(r.left, r.bottom - 36.0, r.right, r.bottom), 9.0, D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.09, a: 0.72 });
                let _own = crate::lang::raw();
                let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.text(&name, &self.fonts.small, rf(r.left + 8.0, r.bottom - 35.0, r.right - 6.0, r.bottom - 19.0), c);
                self.text(small.as_ref().map_or("", |s| &s.note), &self.fonts.small, rf(r.left + 8.0, r.bottom - 19.0, r.right - 6.0, r.bottom - 2.0), alpha(c, 0.75));
            }
            let warm = self.heat(Hit::Opt(e, o));
            if if films { model::video_in_use(file) } else { self.in_use == Some(o) } {
                self.stroke(rf(r.left - 2.0, r.top - 2.0, r.right + 2.0, r.bottom + 2.0), 11.0, p.accent, 2.5);
            } else {
                self.stroke(r, 9.0, mix(p.line, p.text, warm), 1.0 + warm);
            }
            self.push_hit(Hit::Opt(e, o), r);
        }
    }

    /// The files a gallery shows.
    fn shelf(&self, kind: &Kind) -> &[std::path::PathBuf] {
        if matches!(kind, Kind::Videos) { &self.videos } else { &self.gallery }
    }

    /// The picture or video at this place, for the right mouse button.
    fn shelf_at(&self, x: f32, y: f32) -> Option<(crate::wall_library::Of, std::path::PathBuf)> {
        let Some(Hit::Opt(e, o)) = self.hit(x, y) else { return None };
        let Some(Entry::Row(p, i)) = self.entries.get(e) else { return None };
        let kind = &self.item(*p, *i).kind;
        let of = match kind {
            Kind::Gallery => crate::wall_library::Of::Pictures,
            Kind::Videos => crate::wall_library::Of::Videos,
            _ => return None,
        };
        Some((of, self.shelf(kind).get(o)?.clone()))
    }

    /// The Background page was opened, or another picture is on the desktop.
    fn background_opened(&mut self) {
        self.videos = model::videos();
        self.gallery = model::gallery();
        self.in_use = self.gallery.iter().position(|p| model::in_use(p));
    }

    /// Previews under the row text.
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
            self.switch_preview(v, r);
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
            "2" | "5" => {
                // The reel, at the left or the right edge.
                let (x, l) = if v == "2" { (r.left + 8.0 + w * 0.15, r.left + 6.0) } else { (r.right - 8.0 - w * 0.15, r.right - 10.0 - w * 0.30) };
                self.fill(rf(l, r.top + 5.0, l + 4.0 + w * 0.30, r.bottom - 5.0), 5.0, panel);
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

    /// A desktop with the bar of AetherRS, both bars, apps-only on Windows, or Windows only.
    fn mode_picture(&self, o: usize, r: D2D_RECT_F) {
        let Some(cv) = &self.cv else { return };
        let (a, b) = match (o, self.dark) {
            (3, _) => (rgb(14, 82, 156), rgb(110, 184, 250)),
            (2, _) => (rgb(22, 92, 148), rgb(114, 102, 224)),
            (_, true) => (rgb(44, 34, 106), rgb(146, 92, 184)),
            _ => (rgb(150, 134, 240), rgb(246, 176, 176)),
        };
        cv.fill_across(r, 9.0, a, b);
        let cx = (r.left + r.right) * 0.5;
        let dots = |x: f32, y: f32, c: D2D1_COLOR_F| (0..5).for_each(|i| self.circle(x + i as f32 * 9.0, y, 1.9, if i == 0 { rgb(255, 154, 124) } else { c }));
        if o == 2 {
            // Two floating AetherRS app windows over the normal Windows taskbar.
            let win_bg = if self.dark { rgb(24, 22, 42) } else { rgb(248, 249, 255) };
            self.fill(rf(cx - 38.0, r.top + 10.0, cx + 6.0, r.bottom - 18.0), 5.0, alpha(win_bg, 0.92));
            self.fill(rf(cx - 8.0, r.top + 18.0, cx + 38.0, r.bottom - 14.0), 5.0, win_bg);
        } else if o < 2 {
            let y = r.bottom - if o == 0 { 14.0 } else { 26.0 };
            self.fill(rf(cx - 38.0, y - 6.0, cx + 38.0, y + 6.0), 6.0, rgb(16, 13, 34));
            dots(cx - 18.0, y, rgb(236, 234, 250));
        }
        if o > 0 {
            let (bar, dot) = if o >= 2 { (rgb(232, 242, 255), rgb(60, 110, 170)) } else { (rgb(30, 25, 62), rgb(170, 164, 206)) };
            cv.clipped(rf(r.left, r.bottom - 11.0, r.right, r.bottom), || self.fill(rf(r.left, r.bottom - 28.0, r.right, r.bottom), 9.0, bar));
            dots(r.left + 10.0, r.bottom - 5.5, dot);
        }
    }

    /// Home: the ways AetherRS can run, as cards.
    fn draw_mode_cards(&self, e: usize, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let cur = model::smart_preset_state(&self.store);
        let gap = 10.0;
        let n = MODE_CARDS.len() as f32;
        let w = (x1 - x0 - gap * (n - 1.0)) / n;
        for (o, (title, desc)) in MODE_CARDS.iter().enumerate() {
            let l = x0 + o as f32 * (w + gap);
            let r = rf(l, y, l + w, y + MODES_H);
            let sel = o == cur;
            self.fill(r, 14.0, mix(p.card, p.card_hot, self.heat(Hit::Opt(e, o))));
            let k = self.ease((CHOICE, e, o), f32::from(sel), 12.0);
            self.glow(r, 14.0, k * if self.dark { 0.22 } else { 0.10 });
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, alpha(p.line, 1.0 - k), 1.0);
            self.stroke(rf(r.left + 1.0, r.top + 1.0, r.right - 1.0, r.bottom - 1.0), 13.0, alpha(p.accent, k), 2.0);
            self.mode_picture(o, rf(l + 11.0, y + 11.0, r.right - 11.0, y + 79.0));
            let armed = self.arm == Some((e, o));
            self.text(title, &self.fonts.group, rf(l + 14.0, y + 87.0, r.right - 10.0, y + 108.0), p.text);
            let (d, c) = if armed { ("Click again to turn AetherRS off", p.bad) } else { (*desc, p.sub) };
            let (d1, d2) = self.wrap2(d, &self.fonts.small, w - 26.0);
            self.text(&d1, &self.fonts.small, rf(l + 14.0, y + 107.0, r.right - 10.0, y + 124.0), c);
            if let Some(d2) = d2 {
                self.text(&d2, &self.fonts.small, rf(l + 14.0, y + 123.0, r.right - 10.0, y + 140.0), c);
            }
            self.push_hit(Hit::Opt(e, o), r);
        }
        if self.kb_focus && self.focus == Some(e) {
            self.stroke(rf(x0 - 3.0, y - 3.0, x1 + 3.0, y + MODES_H + 3.0), 16.0, p.accent, 2.0);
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
        let r = rf((a.right - 420.0).max(self.rail_w() + 8.0), top, a.right, top + mh);
        self.push_hit(Hit::DropClose, rf(0.0, 0.0, 1.0e5, 1.0e5));
        self.push_hit(Hit::Search, r); // clicks between the rows keep it open
        self.shade(r, 12.0);
        self.fill(r, 12.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 11.5, p.line, 1.0);
        // Search box
        let (glyph, hint, id) = ("\u{E721}", if pk.zones { "Search for a time zone" } else { "Search for a city" }, PLACE_BOX);
        self.text(glyph, &self.fonts.icon_s, rf(r.left + 10.0, r.top, r.left + 36.0, r.top + BOX), p.sub);
        let tx = rf(r.left + 40.0, r.top + 2.0, r.right - 12.0, r.top + BOX);
        let (caret, sel) = crate::text_edit::view(id, &pk.q);
        let x_of = |at: usize| tx.left + if at == 0 { 0.0 } else { self.text_w(crate::lang::keep(&pk.q[..at]), &self.fonts.body) };
        if !sel.is_empty() {
            self.fill(rf(x_of(sel.start), tx.top + 9.0, x_of(sel.end).min(tx.right), tx.bottom - 9.0), 3.0, alpha(p.accent, 0.4));
        }
        if pk.q.is_empty() {
            self.text(hint, &self.fonts.body, tx, p.faint);
        } else {
            self.text(crate::lang::keep(&pk.q), &self.fonts.body, tx, p.text);
        }
        if sel.is_empty() {
            let cx = x_of(caret).min(tx.right) + 1.0;
            self.line(cx, tx.top + 11.0, cx, tx.bottom - 11.0, p.text, 1.0);
        }
        self.line(r.left + 1.0, r.top + BOX, r.right - 1.0, r.top + BOX, p.line, 1.0);
        if pk.rows.is_empty() {
            let t = if pk.zones { "No time zone found" } else if pk.all.is_some() { "No city found" } else { "The list of places is missing. Install AetherRS again" };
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
            // Names of places are never translated.
            let place = pk.zones || row.value.starts_with('@');
            let name: &str = if place { crate::lang::keep(&row.name) } else { &row.name };
            let nw = self.text_w(name, &self.fonts.body).min(if pk.zones { 380.0 } else { 240.0 });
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
        // It comes from the button.
        let come = self.drop_t.map_or(1.0, |t0| aether_core::anim::ease_out_cubic((t0.elapsed().as_secs_f32() * 1000.0 / COME_IN_MS).clamp(0.0, 1.0)));
        let off = (1.0 - come) * if top > a.top { -10.0 } else { 10.0 };
        let r = rf(r.left, r.top + off, r.right, r.bottom + off);
        let Some(cv) = &self.cv else { return };
        cv.faded(rf(r.left - 20.0, r.top - 20.0, r.right + 20.0, r.bottom + 24.0), come, || self.draw_list(r, &labels, cur, focus));
    }

    fn draw_list(&self, r: D2D_RECT_F, labels: &[&'static str], cur: usize, focus: usize) {
        let p = self.pal;
        self.shade(r, 12.0);
        self.fill(r, 12.0, p.menu);
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 11.5, p.line, 1.0);
        for (o, label) in labels.iter().enumerate() {
            let y = r.top + 4.0 + o as f32 * DROP_ROW;
            let ir = rf(r.left + 4.0, y + 1.0, r.right - 4.0, y + DROP_ROW - 1.0);
            let k = if self.kb_focus && o == focus { 1.0 } else { self.heat(Hit::DropItem(o)) };
            self.fill(ir, 8.0, alpha(p.btn_hot, k));
            self.text(label, if o == cur { &self.fonts.group } else { &self.fonts.body }, rf(ir.left + 10.0, y, ir.right - 26.0, y + DROP_ROW), p.text);
            if o == cur {
                self.tick(ir.right - 16.0, y + DROP_ROW * 0.5, 0.82, 1.0, p.accent);
            }
            self.push_hit(Hit::DropItem(o), ir);
        }
    }

    /// The way to the rest of the page: a card of its own, so that it is not taken for a setting.
    fn draw_more(&self, n: usize, open: bool, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let r = rf(x0, y + 16.0, x1, y + MORE_H - 4.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)).is_some_and(|e| matches!(e, Entry::More(..)));
        self.fill(r, 14.0, mix(p.card, p.card_hot, self.heat(Hit::More)));
        self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 13.5, if focused { p.accent } else { p.line }, if focused { 2.0 } else { 1.0 });
        self.text("\u{E713}", &self.fonts.icon_s, rf(r.left + 20.0, r.top, r.left + 44.0, r.bottom), p.text);
        let (title, about) = if open {
            ("Fewer settings", "Shows only what is needed most".to_string())
        } else {
            ("More settings", format!("{n} more, to set everything the way you like it"))
        };
        self.text(title, &self.fonts.body, rf(r.left + 56.0, r.top + 9.0, r.right - 50.0, r.top + 30.0), p.text);
        self.text(&about, &self.fonts.small, rf(r.left + 56.0, r.top + 29.0, r.right - 50.0, r.bottom - 7.0), p.sub);
        self.text(if open { "\u{E70E}" } else { "\u{E70D}" }, &self.fonts.icon_s, rf(r.right - 40.0, r.top, r.right - 16.0, r.bottom), p.sub);
        self.push_hit(Hit::More, r);
    }

    fn draw_reset(&self, x0: f32, x1: f32, y: f32) {
        let p = self.pal;
        let label = if self.reset_armed { "Click again to reset this page" } else { "Reset this page" };
        let r = rf(x0, y + 16.0, (x0 + self.text_w(label, &self.fonts.body) + 52.0).min(x1), y + 48.0);
        let focused = self.kb_focus && self.focus.and_then(|f| self.entries.get(f)) == Some(&Entry::Reset);
        self.fill(r, 8.0, if self.reset_armed { alpha(p.bad, 0.15) } else { mix(p.btn, p.btn_hot, self.heat(Hit::Reset)) });
        self.stroke(r, 8.0, if focused { p.accent } else { p.line }, if focused { 2.0 } else { 1.0 });
        let c = if self.reset_armed { p.bad } else { p.text };
        self.text("\u{E72C}", &self.fonts.icon_s, rf(r.left + 10.0, r.top, r.left + 32.0, r.bottom), c);
        self.text(label, &self.fonts.body, rf(r.left + 38.0, r.top, r.right, r.bottom), c);
        self.push_hit(Hit::Reset, r);
    }

    /// The soft shadow of what lies above the page.
    fn shade(&self, r: D2D_RECT_F, rad: f32) {
        let c = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.05, a: if self.dark { 0.055 } else { 0.022 } };
        for i in (1..=8).rev() {
            let g = i as f32 * 2.0;
            self.fill(rf(r.left - g, r.top - g + 5.0, r.right + g, r.bottom + g + 5.0), rad + g, c);
        }
    }

    /// A tick, drawn up to `part` (0..1) of its way.
    fn tick(&self, x: f32, y: f32, size: f32, part: f32, c: D2D1_COLOR_F) {
        let p = [(-5.2f32, 0.3f32), (-1.6, 3.9), (5.4, -3.9)].map(|(a, b)| (x + a * size, y + b * size));
        let first = (part / 0.38).min(1.0);
        let second = ((part - 0.38) / 0.62).clamp(0.0, 1.0);
        let to = |a: (f32, f32), b: (f32, f32), k: f32| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
        let thick = 2.1 * size;
        let (a, b) = (to(p[0], p[1], first), to(p[1], p[2], second));
        if part > 0.0 {
            self.line(p[0].0, p[0].1, a.0, a.1, c, thick);
            self.circle(p[0].0, p[0].1, thick * 0.5, c);
            self.circle(a.0, a.1, thick * 0.5, c);
        }
        if second > 0.0 {
            self.line(p[1].0, p[1].1, b.0, b.1, c, thick);
            self.circle(b.0, b.1, thick * 0.5, c);
        }
    }

    /// What just happened, at the bottom of the page. It rises, its sign is drawn, and it sinks again.
    fn draw_status(&self, w: f32, h: f32) {
        if self.status.is_empty() {
            return;
        }
        let k = self.ease_from((TOAST, 0, 0), 0.0, f32::from(self.toast_on), if self.toast_on { 11.0 } else { 15.0 });
        if k <= 0.01 {
            return;
        }
        let p = self.pal;
        // In the chosen language first; then what it is about, and what it is now.
        let all = crate::lang::tr(&self.status).into_owned();
        let _own = crate::lang::raw();
        let (head, tail) = match all.split_once(": ").or_else(|| all.split_once(". ")) {
            Some((a, b)) if a.chars().count() < 60 => (a.to_string(), Some(b.to_string())),
            _ => (all, None),
        };
        // A window that is being minimized is far narrower than the side bar.
        let rail = self.rail_w();
        let max = (w - rail - 120.0).clamp(110.0, 520.0);
        let (l1, l2) = match tail {
            Some(t) => (head, Some(t)),
            None => self.wrap2(&head, &self.fonts.group, max),
        };
        let second = &self.fonts.body;
        let tw = self.text_w(&l1, &self.fonts.group).max(l2.as_ref().map_or(0.0, |s| self.text_w(s, second))).clamp(110.0, max);
        let high = if l2.is_some() { 58.0 } else { 46.0 };
        let cx = (rail + w) * 0.5;
        let y = h - 22.0 - high + (1.0 - k) * 26.0;
        let r = rf(cx - (tw + 76.0) * 0.5, y, cx + (tw + 76.0) * 0.5, y + high);
        let Some(cv) = &self.cv else { return };
        cv.faded(rf(r.left - 24.0, r.top - 24.0, r.right + 24.0, h), k, || {
            self.shade(r, 17.0);
            self.fill(r, 17.0, p.menu);
            let (from, to) = if self.status_ok { (rgb(74, 214, 140), rgb(32, 164, 118)) } else { (rgb(255, 138, 128), rgb(226, 66, 104)) };
            cv.fill_across(r, 17.0, alpha(to, if self.dark { 0.20 } else { 0.13 }), alpha(to, 0.0));
            self.stroke(rf(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5), 16.5, mix(p.line, alpha(from, 0.6), 0.45), 1.0);
            // The sign: a ring runs out from it, then it is drawn.
            let t = self.toast_at.elapsed().as_secs_f32();
            let still = !aether_core::anim::is_enabled();
            let (bx, by) = (r.left + 31.0, (r.top + r.bottom) * 0.5);
            let out = if still { 1.0 } else { aether_core::anim::ease_out_cubic((t / 0.7).clamp(0.0, 1.0)) };
            cv.ring(bx, by, 13.0 + 13.0 * out, alpha(from, 0.55 * (1.0 - out)), 2.0);
            let grow = if still { 1.0 } else { aether_core::anim::ease_out_cubic((t / 0.28).clamp(0.0, 1.0)) };
            let b = 14.0 * (0.55 + 0.45 * grow);
            cv.fill_across(rf(bx - b, by - b, bx + b, by + b), b, from, to);
            let part = if still { 1.0 } else { ((t - 0.16) / 0.34).clamp(0.0, 1.0) };
            if self.status_ok {
                self.tick(bx, by + 0.4, 1.05, part, p.on_accent);
            } else {
                let end = by - 6.0 + 7.5 * part;
                self.line(bx, by - 6.0, bx, end, p.on_accent, 2.4);
                self.circle(bx, by - 6.0, 1.2, p.on_accent);
                self.circle(bx, end, 1.2, p.on_accent);
                self.circle(bx, by + 6.0, 1.5 * part, p.on_accent);
            }
            let x = r.left + 57.0;
            let (y1, y2) = if l2.is_some() { (by - 21.0, by + 1.0) } else { (by - 11.0, by + 11.0) };
            self.text(&l1, &self.fonts.group, rf(x, y1, r.right - 14.0, y1 + 22.0), p.text);
            if let Some(l2) = &l2 {
                self.text(l2, second, rf(x, y2 - 1.0, r.right - 14.0, y2 + 19.0), p.sub);
            }
        });
        self.push_hit(Hit::Toast, r);
    }
}

/// Button text of an action, or `None` for rows that simply open something.
fn action_label(a: model::Act) -> Option<&'static str> {
    use model::Act::*;
    Some(match a {
        CheckUpdates => "Check now",
        UpdWindowsCheck => {
            return crate::updates::with(|s| match &s.win_step {
                Some(_) if s.win_paused => Some("Resume"),
                Some(w) => w.can_pause.then_some("Pause"),
                None => Some("Check now"),
            })
        }
        UpdAppsCheck => {
            return crate::updates::with(|s| if !s.busy() { Some("Check now") } else { (!s.pausable().is_empty()).then_some("Pause") })
        }
        UpdWindowsInstall => "Install",
        UpdRestart => "Restart",
        UpdAppsAll => "Update all",
        UpdApp(i) => {
            use crate::updates::Step;
            return crate::updates::with(|s| {
                let id = s.app_list.get(i).map(|a| a.id.clone()).unwrap_or_default();
                match s.step(&id) {
                    Some(Step::Working(w)) => w.can_pause.then_some("Pause"),
                    Some(Step::Paused(_)) => Some("Resume"),
                    Some(Step::Done { .. }) => None,
                    Some(Step::Failed(_)) if s.can_close(&id) => Some("Close & retry"),
                    Some(Step::Failed(_)) => Some("Try again"),
                    None => Some("Update"),
                }
            });
        }
        GetApp(i) => {
            use crate::updates::{bundle, with, Step};
            if bundle::done(i) {
                return None;
            }
            let id = bundle::at(i).map(|a| a.0).unwrap_or_default();
            return with(|s| match s.step(&id) {
                Some(Step::Working(w)) => w.can_pause.then_some("Pause"),
                Some(Step::Paused(_)) => Some("Resume"),
                Some(Step::Failed(_)) => Some("Try again"),
                _ => Some("Install"),
            });
        }
        OldApps => "Open",
        SpaceGo(model::spaces::HERE_NOW) => return None,
        SpaceGo(_) => "Go there",
        SpaceReady(_) | SpaceApp | SpaceNew => "Add",
        SpaceName => "Rename",
        SpaceDelete => "Delete",
        SpaceAppRemove(_) => "Remove",
        SpaceOpens => "Change",
        ApplyTheme(_) => "Use",
        KeyApp(_) | AccentPick | NotchAccent | NotchColor => "Choose",
        RuleRemove(_) | WindowsAppRemove(_) | NeverSlowRemove(_) => "Remove",
        NeverSlowAdd => "Add",
        SwitchToWindows => "Switch",
        SaveTheme => "Save",
        OpenTheme => "Open",
        ExportBackup => "Back up",
        ImportBackup => "Restore",
        ClearRunHistory => "Clear",
        InstalledCheck => "Show",
        Uninstall(_) => "Uninstall",
        SetPowerPlan(_) | ApplyWidgetPreset(_) => "Apply",
        GovApplyNow => "Run now",
        GovRestore => "Undo",
        CalSignInGoogle | CalSignInMicrosoft => "Sign in",
        CalSignOut => "Sign out",
        OpenCalendarFeeds => "Add",
        SyncCalendars => "Sync",
        EditDesktopWidgets | ArrangeTaskbar => "Arrange",
        StartPicture | ChooseWallpaper | ChooseSlideshowFolder | ChooseLiveVideo | ChoosePhotoFolder => "Browse",
        ChooseScreenshotFolder => "Change",
        NextBackground | NextVideo => "Next",
        ResetScreenshotFolder => "Reset",
        DefaultApps(_) => "Set default",
        DefaultAppsPick(_) => "Change",
        DefaultAppsCustomExt => "Choose",
        DefaultAppsResetOverrides => "Reset",
        UpdHistoryRefresh => "Refresh",
        UpdHistoryItem(_) => "Details",
        NotchResetDefault => "Reset",
        DuplicateThemePreset => "Duplicate",
        DeleteThemePreset => "Delete",
        ConvertIconTheme => "Import",
        AddPrinterScan => "Search",
        AddPrinterIp => "Add by IP",
        WindowsAddPrinter | OpenDevicesDrivers => "Open",
        AddMiniPaper(_) => "Add size",
        TaskMgrIfeo => if crate::apps_triggers::taskmgr_ifeo_enabled() { "Restore" } else { "Enable" },
        ToggleWinWidgets => match crate::win_widgets_policy::state() {
            crate::win_widgets_policy::PolicyState::ManagedByOrg(_) => "Managed",
            crate::win_widgets_policy::PolicyState::TurnedOffByAether => "Turn on",
            crate::win_widgets_policy::PolicyState::WindowsOn => "Turn off",
        },
        PrinterServerProps => "Open",
        PrinterVendorApps => "Show",
        StoreInstallCatalog(_) => "Install",
        StoreInstallFile => "Browse",
        StoreUninstallPkg(_) | AddonRemove(_) => "Remove",
        StoreRollbackPkg(_) => "Roll back",
        StoreReportPkg(_) => "Report",
        RuleToggle(_) => "Toggle",
        AddonSafeModeToggle => if crate::addons::is_safe_mode() { "Resume" } else { "Pause all" },
        AddonSandboxProbe => "Check",
        GameBarToggle => if crate::gamebar::is_enabled() { "Disable" } else { "Enable" },
        GameBarAction => {
            if crate::gamebar::is_repairing() {
                return None;
            }
            match crate::gamebar::cached() {
                crate::gamebar::Status::Installed(_) if crate::gamebar::is_enabled() => "Open",
                crate::gamebar::Status::Installed(_) => "Enable",
                crate::gamebar::Status::NeedsRegistration(_) => "Repair",
                crate::gamebar::Status::NotInstalled => "Get from Store",
            }
        }
        _ => return None,
    })
}

/// The X beside the button of an app that downloads or is paused.
const CANCEL: usize = 90;

/// What that X does, while there is something to cancel.
fn cancel_of(a: model::Act) -> Option<model::Act> {
    crate::updates::with(|s| match a {
        model::Act::UpdApp(i) => s.app_list.get(i).is_some_and(|a| s.can_cancel(&a.id)).then_some(model::Act::UpdCancel(i)),
        model::Act::GetApp(i) => crate::updates::bundle::at(i).is_some_and(|a| s.can_cancel(&a.0)).then_some(model::Act::GetCancel(i)),
        model::Act::UpdAppsCheck => (s.busy() && !s.pausable().is_empty()).then_some(model::Act::UpdCancelAll),
        _ => None,
    })
}

/// How far the update of this row is (0..1), and whether it is paused.
fn update_part(it: &Item) -> Option<(f32, bool)> {
    use crate::updates::{with, Step};
    let Kind::Action(a) = it.kind else { return None };
    let of = |s: Option<&Step>| match s {
        Some(Step::Working(w)) => w.part.map(|p| (p as f32 / 1000.0, false)),
        Some(Step::Paused(p)) => p.map(|p| (p as f32 / 1000.0, true)),
        _ => None,
    };
    with(|s| match a {
        model::Act::UpdWindowsCheck => s.win_step.as_ref().and_then(|w| w.part).map(|p| (p as f32 / 1000.0, s.win_paused)),
        model::Act::UpdInfo => of(s.win_step_of(it.title)),
        model::Act::UpdApp(i) => of(s.app_list.get(i).and_then(|a| s.step(&a.id))),
        model::Act::GetApp(i) => of(crate::updates::bundle::at(i).and_then(|a| s.step(&a.0))),
        _ => None,
    })
}

/// The progress of all updates on the button of Settings on the taskbar, so it can be seen while the window is away.
fn show_on_taskbar(h: HWND) {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED};
    thread_local! {
        static BAR: RefCell<(Option<ITaskbarList3>, Option<(u64, bool)>)> = const { RefCell::new((None, None)) };
    }
    let now = crate::updates::with(|s| s.overall()).map(|(p, paused)| ((p * 100.0).round() as u64, paused));
    BAR.with(|b| {
        let mut b = b.borrow_mut();
        if b.1 == now {
            return;
        }
        b.1 = now;
        // SAFETY: COM runs on this thread; the window is ours.
        unsafe {
            if b.0.is_none() {
                b.0 = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok().filter(|t| t.HrInit().is_ok());
            }
            let Some(t) = &b.0 else { return };
            let _ = match now {
                None => t.SetProgressState(h, TBPF_NOPROGRESS),
                Some((p, paused)) => t.SetProgressState(h, if paused { TBPF_PAUSED } else { TBPF_NORMAL }).and_then(|_| t.SetProgressValue(h, p.max(1), 100)),
            };
        }
    });
}

/// Actions that remove or overwrite something ask for a second click.
fn needs_confirm(a: model::Act) -> bool {
    use model::Act::*;
    matches!(a, UpdRestart | UpdAppsAll | ImportBackup | ClearRunHistory | CalSignOut | ApplyWidgetPreset(_))
}

/// Whether a click anywhere on the row does something (not just on its control).
fn row_clickable(it: &Item) -> bool {
    if let Kind::Action(a @ (model::Act::Tell | model::Act::SpaceGo(_) | model::Act::UpdInfo | model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::UpdWindowsCheck | model::Act::UpdAppsCheck)) = it.kind {
        return action_label(a).is_some();
    }
    matches!(it.kind, Kind::Toggle { .. } | Kind::ListMember { .. } | Kind::LiveToggle(_) | Kind::Action(_) | Kind::Keys) || nearby::in_list(&it.kind)
}

/// Box id of the place search for `text_edit`.
const PLACE_BOX: &str = "settings-place";
/// The same for a Wi-Fi password: nothing is copied out of it.
const WIFI_BOX: &str = "settings-wifi";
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
    /// Time zones instead of places.
    zones: bool,
}

impl Picker {
    /// Rows for the typed text. Without one: automatic, off, and the large cities of this country.
    fn fill(&mut self) {
        use crate::places::{country, last, AUTO};
        const MOST: usize = 8;
        self.rows.clear();
        if self.zones {
            let q = self.q.trim().to_lowercase();
            let all = model::clock::zones();
            let at = all.iter().position(|z| z.key == self.now).unwrap_or(0);
            // Without a word: the one in use and its neighbours.
            let from = if q.is_empty() { at.saturating_sub(3) } else { 0 };
            let hits = all.iter().skip(from).filter(|z| q.is_empty() || z.name.to_lowercase().contains(&q) || z.key.to_lowercase().contains(&q));
            self.rows = hits.take(MOST).map(|z| PlaceRow { name: z.name.clone(), sub: String::new(), value: z.key.clone() }).collect();
            return;
        }
        let q = self.q.trim().to_string();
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

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    // try_borrow_mut: ShellExecute can pump messages while App is borrowed; those messages are skipped.
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// Paint again when everything else is done; also while the state is in use.
fn redraw_soon(h: HWND) {
    // SAFETY: repainting a window that is gone does nothing.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn redraw(h: HWND) {
    // While pictures follow one another, the next one shows it anyway.
    if with_app(|a| a.wants_picture().is_some()) == Some(true) {
        return;
    }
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
    // SAFETY: a local struct.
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

/// Test builds only, `--aside=x,y,w,h`: the window is shown there and never takes the keyboard.
fn aside(h: HWND) -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    let Some(v) = std::env::args().find_map(|a| a.strip_prefix("--aside=").map(|v| v.split(',').filter_map(|n| n.parse::<i32>().ok()).collect::<Vec<_>>())) else {
        return false;
    };
    let [x, y, w, hi] = v[..] else { return false };
    // SAFETY: own window.
    unsafe {
        SetWindowLongPtrW(h, GWL_EXSTYLE, (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize);
        let _ = SetWindowPos(h, None, x, y, w, hi, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    true
}

/// Width of the borders Windows keeps for resizing.
fn frame_xy(h: HWND) -> (i32, i32) {
    use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
    // SAFETY: system metrics only.
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad)
    }
}

fn trim_self() {
    crate::log::trim_heaps();
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        uia::WM_USE => {
            with_app(|a| a.used(wp.0 as u32 as i32, lp.0));
            redraw_soon(h);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            with_app(|a| {
                a.paint();
                a.running |= a.moving.get();
            });
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            let minimized = wp.0 as u32 == SIZE_MINIMIZED;
            with_app(|a| {
                if minimized {
                    // Minimized: release the pixel buffers; recreated when shown again.
                    a.cv = None;
                    a.back = None;
                    a.hero = None;
                    a.running = false;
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
                    a.preview_slider_x(e, l, r, x);
                    return true;
                }
                if a.drag_bar.is_some() {
                    a.drag_to(y);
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
        WM_RBUTTONUP => {
            let at = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.shelf_at(x, y)
            })
            .flatten();
            if let Some((of, file)) = at {
                // The menu runs its own loop; the window is not held meanwhile.
                if let Some(said) = model::gallery::menu(h, of, &file) {
                    with_app(|a| {
                        // Groups may have come or gone: the page is made again.
                        if let Some(p) = a.pages.iter().position(|p| p.id == "background") {
                            if let Some(new) = model::pages().into_iter().find(|n| n.id == "background") {
                                a.pages[p].items = new.items;
                            }
                        }
                        a.refresh_background(false);
                        a.rebuild_keep_scroll();
                        a.set_status(said, true);
                    });
                    redraw(h);
                }
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_LBUTTONUP => {
            let was = with_app(|a| {
                let s = a.drag_slider.take().is_some();
                if s {
                    a.commit_slider_drag();
                }
                s | a.drag_bar.take().is_some()
            })
            .unwrap_or(false);
            if was {
                let _ = ReleaseCapture();
                redraw(h);
                return LRESULT(0);
            }
            let hit = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.hit(x, y)
            });
            match hit.flatten() {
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
        // The page reaches to the top edge; borders and shadow still come from Windows.
        WM_NCCALCSIZE if wp.0 != 0 => {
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
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
            if !IsZoomed(h).as_bool() && pt.y < frame_xy(h).1 {
                return LRESULT(HTTOP as isize);
            }
            let ht = with_app(|a| {
                let (x, y) = (pt.x as f32 / a.scale, pt.y as f32 / a.scale);
                if y >= TITLE_H {
                    return HTCLIENT;
                }
                match a.hit(x, y) {
                    // Windows shows its snap layouts over the maximize button.
                    Some(Hit::Max) => HTMAXBUTTON,
                    Some(_) => HTCLIENT,
                    None => HTCAPTION,
                }
            });
            LRESULT(ht.unwrap_or(HTCLIENT) as isize)
        }
        WM_NCMOUSEMOVE => {
            let want = (wp.0 as u32 == HTMAXBUTTON).then_some(Hit::Max);
            let changed = with_app(|a| std::mem::replace(&mut a.hot, want) != want).unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                redraw(h);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        0x02A2 => {
            // WM_NCMOUSELEAVE
            if with_app(|a| a.hot == Some(Hit::Max) && a.hot.take().is_some()).unwrap_or(false) {
                redraw(h);
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
            let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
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
            let mut at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut at);
            let dpi_s = GetDpiForWindow(h).max(96) as f32 / 96.0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            with_app(|a| {
                // Mouse wheel over ANY slider or numeric stepper adjusts its value directly!
                let (hx, hy) = (at.x as f32 / a.scale, at.y as f32 / a.scale);
                let dir = if delta > 0.0 { 1 } else { -1 };
                match a.hit(hx, hy) {
                    Some(Hit::Slider(e, ..)) | Some(Hit::NumEdit(e)) | Some(Hit::NumStep(e, _)) => {
                        if a.wheel_slider(e, dir, shift) {
                            return;
                        }
                    }
                    _ => {}
                }
                let on_nav = (at.x as f32) < a.nav_w() * dpi_s && lp.0 != 0;
                if on_nav {
                    a.nav_scroll.set((a.nav_scroll.get() - delta / 120.0 * 58.0).max(0.0)); // the end is known when drawing
                    a.kick_anim();
                } else {
                    a.scroll_by(-delta / 120.0 * 104.0);
                }
            });
            redraw(h);
            LRESULT(0)
        }
        WM_SYSKEYDOWN if with_app(|a| a.recording.is_some()).unwrap_or(false) => {
            with_app(|a| a.record_keys(wp.0 as u16));
            redraw(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if with_app(|a| a.record_keys(wp.0 as u16) || a.key(wp.0 as u16)).unwrap_or(false) {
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
                    with_app(|a| {
                        a.toast_on = false;
                        a.kick_anim();
                    });
                }
                T_SKY => {
                    with_app(App::sky_check);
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
                    with_app(|a| {
                        if let Some(cv) = &a.cv {
                            cv.rest();
                        }
                    });
                    trim_self();
                    return LRESULT(0);
                }
                nearby::T_NEAR => {
                    with_app(|a| a.near_tick());
                }
                T_LIVE => {
                    let changed = with_app(|a| {
                        let mut dirty = false;
                        if let Some((msg, ok)) = crate::gamebar::take_done() {
                            a.set_status(msg, ok);
                            dirty = true;
                        }
                        let pid = a.pages[a.page].id;
                        // Wi-Fi, Bluetooth, and sound are read in the background, which repaints when they change
                        match pid {
                            "network" => {
                                static LAST_NET_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                let _ = model::quick_state(model::LiveSwitch::Wifi);
                                model::net_info::refresh_async(false);
                                let nv = model::net_info::version();
                                if LAST_NET_VER.swap(nv, std::sync::atomic::Ordering::Relaxed) != nv {
                                    dirty = true;
                                }
                            }
                            "display" => drop(model::quick_state(model::LiveSwitch::Sound)),
                            "storage" => {
                                static LAST_STORAGE_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                let sv = model::storage::version();
                                if LAST_STORAGE_VER.swap(sv, std::sync::atomic::Ordering::Relaxed) != sv {
                                    dirty = true;
                                }
                            }
                            "performance" => {
                                static LAST_PERF_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                crate::gamebar::refresh_async();
                                model::perf_stats::refresh_async();
                                let pv = model::perf_stats::version();
                                if LAST_PERF_VER.swap(pv, std::sync::atomic::Ordering::Relaxed) != pv {
                                    dirty = true;
                                }
                                dirty |= crate::gamebar::is_repairing();
                            }
                            "about" => {
                                static LAST_ABOUT_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                static LAST_ABOUT_NET_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                model::about_info::refresh_async(false);
                                model::net_info::refresh_async(false);
                                let av = model::about_info::version();
                                let nv = model::net_info::version();
                                if LAST_ABOUT_VER.swap(av, std::sync::atomic::Ordering::Relaxed) != av
                                    || LAST_ABOUT_NET_VER.swap(nv, std::sync::atomic::Ordering::Relaxed) != nv
                                {
                                    dirty = true;
                                }
                            }
                            _ => {}
                        }
                        let sig = model::live_status_signature();
                        // Only Home shows it.
                        let mem = if a.at_home() { scene::own_memory() } else { a.mem };
                        let mem_new = mem != a.mem;
                        if sig != a.live_sig || mem_new || dirty {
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
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize / 2).min(4000));
                crate::updates::on_progress(&String::from_utf16_lossy(units));
                show_on_taskbar(h);
                redraw(h);
            }
            if cds.dwData == crate::updates::COPY_APP_PROGRESS && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize / 2).min(4000));
                crate::updates::on_app_progress(&String::from_utf16_lossy(units));
                show_on_taskbar(h);
                redraw(h);
            }
            LRESULT(1)
        }
        crate::wifi::WM_WIFI => {
            with_app(|a| a.wifi_changed());
            redraw(h);
            LRESULT(0)
        }
        model::winlist::WM_WINLIST => {
            with_app(|a| a.windows_list_changed());
            redraw(h);
            LRESULT(0)
        }
        crate::updates::WM_UPDATES => {
            with_app(|a| {
                a.updates_changed();
                a.installed_changed();
                if let Some((said, ok)) = crate::updates::bundle::said() {
                    a.set_status(said, ok);
                }
            });
            show_on_taskbar(h);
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
                if active && crate::nl_json::refresh_installed() {
                    if let Some(pg) = a.pages.iter_mut().find(|p| p.id == "search") {
                        if let Some(fresh) = model::pages().into_iter().find(|p| p.id == "search") {
                            pg.items = fresh.items;
                        }
                    }
                    a.rebuild_keep_scroll();
                }
                if active && a.pages[a.page].id == "default_apps" {
                    a.pages[a.page].items = model::default_apps_items();
                    a.rebuild_keep_scroll();
                }
                let sig = model::live_status_signature();
                a.live_sig = sig;
                a.shell_ok = sig.0;
                a.mem = scene::own_memory();
                a.active = active;
                a.sky_clock();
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
            // Allow half-screen and compact narrow layouts on all display sizes and DPI scales.
            crate::app_frame::keep_min_size(h, lp, 460.0, 400.0);
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(id) = with_app(|a| {
                // Hide immediately and release D2D/WARP targets while the HWND is still valid so
                // software-rendered PCs (no GPU) exit in milliseconds instead of 4-6 s (R3).
                let id = a.pages[a.page].id;
                a.cv = None;
                a.back = None;
                a.hero = None;
                a.icons.borrow_mut().clear();
                a.thumbs = Default::default();
                id
            }) {
                save_window(h, id);
            }
            let _ = ShowWindow(h, SW_HIDE);
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        // Also sent by other AetherRS components (or themes/trials): sync language, theme, corners, and assets live.
        _ if m == crate::app_frame::settings_msg() => {
            with_app(|a| {
                a.store.clear_cache();
                if let Some(ap) = a.store.get("shell", "animpreset") {
                    aether_core::anim::set_preset_str(&ap);
                }
                let old_corners = aether_core::corners::part();
                aether_core::corners::set_str(&a.store.get("shell", "corners").unwrap_or_default());
                let corners_changed = aether_core::corners::part() != old_corners;
                let lang_changed = crate::lang::start();
                let dark = want_dark(&a.store);
                if dark != a.dark || corners_changed {
                    a.dark = dark;
                    a.pal = palette(dark);
                    apply_frame(h, dark, &a.pal);
                }
                if lang_changed {
                    crate::lang::title(h, "AetherRS");
                    a.rebuild_keep_scroll();
                }
                if a.pages[a.page].id == "background" || a.search_has_page("background") {
                    a.refresh_background(false);
                }
                if a.pages[a.page].id == "themes" || a.search_has_page("themes") {
                    a.themes_opened();
                }
                if a.pages[a.page].id == "installed" || a.search_has_page("installed") {
                    a.installed_changed();
                }
                if crate::nl_json::refresh_installed() {
                    if let Some(pg) = a.pages.iter_mut().find(|p| p.id == "search") {
                        if let Some(fresh) = model::pages().into_iter().find(|p| p.id == "search") {
                            pg.items = fresh.items;
                        }
                    }
                    a.rebuild_keep_scroll();
                }
                if a.arranged() != a.entries {
                    a.rebuild_keep_scroll();
                }
                a.shell_ok = model::shell_running();
            });
            redraw(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Send `--page` to the already open instance, then activate its window.
/// Messages, and pictures between them while something moves. A picture waits for the screen, so there are as many as
/// it can show: 60 a second, or 120, or more.
fn run_window() {
    use std::time::{Duration, Instant};
    let mut msg = MSG::default();
    let dispatch = |msg: &MSG| {
        // SAFETY: a message of this thread.
        unsafe {
            let _ = TranslateMessage(msg);
            DispatchMessageW(msg);
        }
    };
    loop {
        let Some(fast) = with_app(|a| a.wants_picture()).flatten() else {
            // SAFETY: waits for the next message.
            if !unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                return;
            }
            dispatch(&msg);
            continue;
        };
        // SAFETY: takes what is there.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            dispatch(&msg);
        }
        let begun = Instant::now();
        let hidden = with_app(|a| {
            let hidden = a.cv.as_ref().is_some_and(Canvas::hidden);
            a.picture();
            hidden
        });
        // Until the desktop has shown it: 60, 120 or more times a second.
        // SAFETY: only waits.
        let waited = hidden == Some(false) && unsafe { DwmFlush() }.is_ok();
        // The sky alone is content with 30 pictures: clouds and light move slowly. What nobody sees needs hardly any.
        let least = match (hidden, fast) {
            (Some(true), _) => Duration::from_millis(100),
            (_, true) => Duration::from_millis(if waited { 2 } else { 8 }),
            _ => Duration::from_millis(33),
        };
        let left = least.saturating_sub(begun.elapsed()).as_millis() as u32;
        if left > 0 {
            // SAFETY: wakes up early for a message.
            unsafe { MsgWaitForMultipleObjectsEx(None, left, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
}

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
        "wifi" | "bluetooth" | "internet" => "network",
        "bars" | "desk" | "personalization" => "personal",
        "work" | "sys" => "pc",
        "taskbar" | "topbar" => "dock",
        "island" => "notch",
        "multitasking" => "windows",
        "cleanup" => "storage",
        "system-apps" => "apps",
        id => id,
    }
}

/// Entry point. `--page=<id>` opens a specific page; the ids are in `model::pages`.
pub fn run() -> i32 {
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--demo-updates") {
        crate::updates::demo();
    }
    let _ = crate::log::cleanup_prev_binaries();
    crate::profile::settle();
    let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
    let mut args = std::env::args().skip_while(|a| a != crate::updates::ARG_INSTALL);
    if args.next().is_some() {
        return crate::updates::run_install(args.next().and_then(|a| a.parse().ok()).unwrap_or(0));
    }
    let mut args = std::env::args().skip_while(|a| a != crate::updates::ARG_INSTALL_APP);
    if args.next().is_some() {
        return crate::updates::run_install_app(&args.collect::<Vec<_>>());
    }
    let mut args = std::env::args().skip_while(|a| a != model::clock::ARG_ADMIN);
    if args.next().is_some() {
        return model::clock::run_admin(&args.collect::<Vec<_>>());
    }
    let mut args = std::env::args().skip_while(|a| a != model::about_info::ARG_RENAME_PC);
    if args.next().is_some() {
        return model::about_info::run_rename_pc_cli(&args.collect::<Vec<_>>());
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
        // Without the title bar of Windows (WM_NCCALCSIZE).
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let fonts = make_fonts();
        let store = Store::new();
        if let Some(ap) = store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        aether_core::corners::set_str(&store.get("shell", "corners").unwrap_or_default());
        let dark = want_dark(&store);
        let pages = model::pages();
        let wifi = want.as_deref() == Some("wifi");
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
                nav_scroll: std::cell::Cell::new(0.0),
                nav_for: std::cell::Cell::new(0),
                nav_expanded: false,
                crumb_open: false,
                crumb_at: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                crumb_hidden: RefCell::new(Vec::new()),
                anim_t: None,
                page_t0: None,
                running: false,
                eased: RefCell::default(),
                moving: std::cell::Cell::new(false),
                dt: std::cell::Cell::new(0.008),
                painted: std::time::Instant::now(),
                drag_bar: None,
                bar_at: std::cell::Cell::new((0.0, 1.0)),
                focus: None,
                kb_focus: false,
                hot: None,
                drag_slider: None,
                drag_val: None,
                num_edit: None,
                hs_ssid: String::new(),
                hs_pass: String::new(),
                hs_band: 0,
                hs_show_pass: false,
                hs_field: 0,
                hs_dirty: false,
                hs_synced: (String::new(), String::new(), 0),
                guide_open: false,
                guide_step: 0,
                status: String::new(),
                status_ok: true,
                toast_on: false,
                toast_at: std::time::Instant::now(),
                reset_armed: false,
                more: Default::default(),
                step: Step::How,
                before: None,
                terms_ok: false,
                arm: None,
                drop: None,
                picker: None,
                near: Default::default(),
                near_said: String::new(),
                drop_t: None,
                drop_at: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                mem: scene::own_memory(),
                back: None,
                hero: None,
                wallpaper: Wallpaper::default(),
                gallery: Vec::new(),
                videos: Vec::new(),
                recording: None,
                in_use: None,
                thumbs: Default::default(),
                over: RefCell::new(None),
                shown: None,
                page_clip: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                stage_pic: RefCell::new(None),
                stage_accent: std::cell::Cell::new([None; 2]),
                flies: false,
                sky_moving: false,
                sky_since: None,
                active: true,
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
            app.themes_opened();
            app.background_opened();
            match app.pages[app.page].id {
                "performance" => {
                    crate::gamebar::refresh_async();
                    model::perf_stats::refresh_async();
                }
                "notch_edit" => {
                    model::notch_editor::begin_edit(&app.store);
                }
                "storage" => {
                    model::storage::ensure_drives();
                    if !model::storage::snapshot().scanned {
                        model::storage::scan_async();
                    }
                }
                "network" => {
                    model::net_info::refresh_async(true);
                    crate::shell::qs_link::hotspot_refresh();
                }
                "about" => {
                    model::about_info::refresh_async(false);
                    model::net_info::refresh_async(false);
                }
                id if id == model::setup::PAGE => {
                    app.setup_opened();
                }
                _ => {}
            }
            app.rebuild();
            app.sky_clock();
            crate::updates::set_window(h);
            app.updates_opened();
            app.near_opened();
            *a.borrow_mut() = Some(app);
        });
        // T_CARET is started on demand by App::set_caret(true) so idle CPU stays ~0%.
        let _ = SetTimer(Some(h), T_LIVE, 2000, None);
        model::quick_window(h);
        if aside(h) {
            // A test looks at it.
        } else if !restore_window(h) {
            // Initial size 1120x760 DIP centered in the work area.
            let (ww, wh) = ((1120.0 * scale) as i32, (760.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            crate::app_frame::show_first(h);
        }
        if wifi {
            // Once the window has its size: a new size closes open lists.
            let _ = PostMessageW(Some(h), crate::wifi::WM_WIFI, WPARAM(1), LPARAM(0));
        }
        run_window();
        // Window state and settings are already persisted in WM_CLOSE / on change. When no in-process
        // download or disk cleanup is running, terminate directly so software-rendered D3D11/WARP
        // teardown on GPU-less PCs does not stall exit for 4-6 seconds (R3).
        let busy = crate::updates::with(|s| s.busy()) || model::storage::snapshot().cleaning;
        if !busy {
            let _ = windows::Win32::System::Threading::TerminateProcess(
                windows::Win32::System::Threading::GetCurrentProcess(),
                0,
            );
        }
        APP.with(|a| a.borrow_mut().take());
        0
    }
}

