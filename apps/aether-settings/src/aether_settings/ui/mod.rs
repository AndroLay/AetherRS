//! AetherRS Settings window: navigation + search on the left, grouped settings cards on the right,
//! drawn by the graphics card (`gpu.rs`), with the sky and the small desktop from `scene.rs`. Changes are saved to settings.ini immediately and the shell is asked to reload.

use aether_core::uia;
use super::gpu::{rgb, Canvas, Font};
use super::model::setup::Step;
use super::model::{self, Item, Kind, Look, ModuleId, Page, Store};
use super::scene::{self, Backdrop, Hero, Wallpaper, GROUND};
use aether_core::contrast;
use std::cell::RefCell;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, FW_NORMAL, FW_SEMIBOLD, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

mod acts;
mod cards;
mod choose;
mod folders;
mod guide;
mod hotspot;
mod input;
mod list;
mod looks;
mod motion;
mod nearby;
mod paint;
mod pen;
mod pick;
mod place;
mod row;
mod setup;
mod window;

use choose::*;
use pick::*;
use row::*;
use window::*;
pub use window::run;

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
/// A theme with its small picture: height of the row, width of the picture, and how wide the desktop on it is.
const LOOK_H: f32 = 96.0;
const LOOK_W: f32 = 128.0;
const LOOK_DESK: f32 = 640.0;
const HERO_H: f32 = 238.0;
const STAGE_H: f32 = 214.0;
const MODES_H: f32 = 152.0;
const TILE_H: f32 = 84.0;
const DROP_ROW: f32 = 36.0;
const SECTION_GAP: f32 = 12.0;
/// Quick search terms suggested when a query returns zero matches.
const SEARCH_SUGGESTIONS: [&str; 4] = ["theme", "taskbar", "sound", "startup"];
/// The least room for one page in the list on the left.
const NAV_STEP_MIN: f32 = 29.0;
/// Where the rows of a page begin; on Home they begin under the sky and move over it.
const CONTENT_TOP: f32 = 116.0;
/// How long a page or a list takes to come in.
const COME_IN_MS: f32 = 240.0;
/// How an AetherRS module lives next to its Windows counterpart (index = `ModuleMode::as_index`).
const MODE_LABELS: [&str; 2] = ["Replaces Windows", "Side by side"];
/// Pages that show the small desktop.
const STAGED: [&str; 7] = ["appearance", "background", "themes", "dock", "notch", "notch_edit", "widgets"];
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
    /// Clear the active search query (`false` = inline search box button, `true` = empty-state card CTA).
    SearchClear(bool),
    /// Quick suggestion chip in the empty search state.
    SearchSuggest(usize),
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
    /// Interactive Taskbar Live Preview scenario pill (0=Empty, 1=Normal, 2=Max, 3=Snapped, 4=Edge, 5=Hover).
    StageScene(u8),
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
    /// "Customize desktop" on Home (launches Desktop Studio).
    Studio,
    /// Compact 4-column Aether App Manager toolbar pill (`col`: 0=Sort, 1=Drive, 2=Category, 3=WinGet Install; `opt`: option index).
    AppMgrOpt(u8, u8),
    /// Something in a list of networks or devices: row of the page, and line * 8 + part.
    Near(usize, usize),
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
    /// Compact 4-column Aether App Manager toolbar directly above Installed applications.
    AppMgrBar,
    /// Crisp table column header row for Installed applications (`Application | Version | Size | Drive | Type | Action`).
    AppTableHead,
    Head(String),
    Row(usize, usize),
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
    /// Inline Mobile Hotspot editor state (synced with `quick::hotspot::hotspot()`).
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
    /// Interactive Taskbar Live Preview state (zero permanent config writes).
    stage_scene: u8,
    stage_mouse: std::cell::Cell<Option<(f32, f32)>>,
    stage_rect: std::cell::Cell<D2D_RECT_F>,
    status: String,
    status_ok: bool,
    /// The message is on screen, or coming; false = going.
    toast_on: bool,
    toast_at: std::time::Instant,
    reset_armed: bool,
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
    /// Those of them whose file is not there.
    videos_gone: Vec<std::path::PathBuf>,
    /// What the live wallpaper is doing, as it was last looked at.
    live_note: Option<&'static str>,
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
    if let Some(c) = contrast::now() {
        return Pal {
            bg: c.ground,
            nav_sel: c.chosen(),
            card: c.ground,
            card_hot: c.soft(0.12),
            hover: c.soft(0.12),
            btn: c.soft(0.12),
            btn_hot: c.soft(0.2),
            menu: c.ground,
            track: c.faint,
            knob: c.ground,
            field: c.soft(0.12),
            text: c.ink,
            sub: c.ink,
            faint: c.faint,
            line: c.ink,
            accent: c.mark,
            on_accent: c.on_mark,
            ok: c.readable(hex(0x6FDC8C)),
            bad: c.readable(hex(0xFF8FA3)),
            glow: [c.mark; 2],
        };
    }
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
    if let Some(dark) = contrast::dark() {
        return dark;
    }
    match store.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "light" => false,
        "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        _ => true,
    }
}

fn make_fonts() -> Fonts {
    let (ui, disp, ic) = (
        w!("Segoe UI Variable Text"),
        w!("Segoe UI Variable Display"),
        aether_core::glyphs::icon_font_family_pcwstr(),
    );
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
