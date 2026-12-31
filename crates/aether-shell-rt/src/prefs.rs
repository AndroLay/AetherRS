//! The user's settings while the shell runs, and how one setting is read or written.

use crate::bar::MODE_SEGMENTED;
use crate::bar_fields::{FIELDS, LOOKS, Look, Looks, usual_looks};
use crate::prelude::*;
use crate::session::INI;

// Not Windows' own profile functions: they write in the ANSI code page and turn other letters into "?".
pub(super) fn ini_store() -> aether_core::ini::IniStore {
    aether_core::ini::IniStore::from_path(INI.borrow().as_str())
}

/// A number from settings.ini.
pub fn ini_int(section: &str, key: &str, default: i32) -> i32 {
    ini_store().profile_int(section, key, default)
}

/// What is chosen for the notch, inside the limits written down in `aether_schema::notch_look`.
pub fn notch_num(n: &aether_schema::notch_look::Num) -> i32 {
    n.fit(ini_int("shell", n.key, n.first))
}

pub fn notch_pick(p: &aether_schema::notch_look::Pick) -> i32 {
    p.fit(ini_int("shell", p.key, p.start()))
}

pub fn notch_flag(f: &aether_schema::notch_look::Flag) -> bool {
    ini_int("shell", f.key, f.first as i32) != 0
}

/// A text of at most `cap - 1` UTF-16 units.
pub fn ini_string(section: &str, key: &str, default: &str, cap: usize) -> String {
    let v = ini_store().profile_string(section, key).unwrap_or_else(|| default.to_string());
    let most = cap.saturating_sub(1);
    if v.len() <= most {
        return v; // never more units than bytes
    }
    String::from_utf16_lossy(&v.encode_utf16().take(most).collect::<Vec<_>>())
}

/// Saves a value.
pub fn ini_write(section: &str, key: &str, value: &str) -> bool {
    ini_store().set(section, key, value).is_ok()
}

/// Deletes a key.
pub fn ini_delete(section: &str, key: &str) -> bool {
    ini_store().delete(section, key).is_ok()
}

/// `[shell] search`: the search button is on the bar.
pub static SEARCH: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `[shell] trayclock`: the clock is on the bar.
pub static TRAY_CLOCK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static MODE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(MODE_SEGMENTED));
pub static SMALL: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] barpos=1`: the taskbar is at the top of the screen.
pub static BAR_TOP: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `barpos=2` / `3`: it stands at the left (1) or right (2) side; 0 = neither.
pub static BAR_SIDE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barstat=1`, `barweather=1`, `taskview=0`, `iconsleft=1`: what is on the taskbar and where it begins.
pub static BAR_STAT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static BAR_WEATHER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static BAR_TASKVIEW: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `[shell] barorder`: what is on the taskbar from left to right, and which parts are switched on (`bar_plan`).
pub static BAR_ORDER: SyncCell<RefCell<Vec<crate::bar_plan::Part>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static BAR_ON: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
/// `[shell] barcorners`: how round the ends of a floating taskbar are. 0 = square, 100 = half circles.
pub static BAR_ROUND: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(crate::bar_plan::ROUND));
/// `[shell] bar2`: the second taskbar. 0 off, 1 top, 2 left, 3 right, 4 bottom.
pub static BAR2: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barsize`, `bariconsize`, `barlen`, `baralign`: thickness, base icon size, length in percent, and the side it is on.
pub static BAR_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] bariconsize`: independent Dock/taskbar base icon size percentage (70..=150, default 100).
pub static BAR_ICON_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] topsize`: height of the bar at the top in percent, when there is a dock below.
pub static TOP_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] segspace`: room between the groups of the segmented taskbar. `[shell] barspace`: more room for each thing on
/// every taskbar. Both in units of 1/96 inch.
pub static SEG_SPACE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(8));
pub static BAR_SPACE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] notchcorners`: of the rectangular notch, in DIP. `notchaccent`: its own accent color, `u32::MAX` = as everywhere.
pub static NOTCH_CORNERS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(8));
pub static NOTCH_ACCENT: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
pub static BAR_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static BAR_ALIGN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] allscreens`: the taskbar is on every screen (`dock/mirror.rs`).
pub static ALL_SCREENS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] barstart`: what Start shows, 0 = four panes, 1 = the logo of AetherRS, 2 = a picture of the user.
pub static BAR_START: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barstartpic`: another number with every picture that is chosen.
pub static BAR_START_PIC: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ICONS_LEFT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `[shell] applabels=1`: running apps show their name next to the icon.
/// `[shell] barzoom`: 0 = Disabled, 1 = Subtle (single icon, fixed dock length), 2 = Full (a wave).
pub static BAR_ZOOM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
/// `[shell] barzoom_max`: peak icon scale percentage (115..=200; default 160 for Full, clamped to <=145 for Subtle).
pub static BAR_ZOOM_MAX: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(160));
/// `[shell] barzoom_radius`: neighbor influence radius in tenths of a slot (15..=40 => 1.5..=4.0 slots, default 26).
pub static BAR_ZOOM_RADIUS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(26));
/// `[shell] barzoom_curve`: 0 = Smooth (raised cosine), 1 = Gaussian, 2 = Linear.
pub static BAR_ZOOM_CURVE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barzoom_speed`: transition speed percentage (50..=200, default 100).
pub static BAR_ZOOM_SPEED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] barzoom_lift`: upward vertical lift in DIP at peak magnification (0..=24, default 0: the icons stay on the ground).
pub static BAR_ZOOM_LIFT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barzoom_neighbor`: neighbor scaling strength in Full mode (20..=100%, default 100).
pub static BAR_ZOOM_NEIGHBOR: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] barzoom_len`: 0 = Fixed Dock Length, 1 = Dynamic Dock Length (default 1 in Full mode).
pub static BAR_ZOOM_LEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
/// `[shell] barzoom_sens`: hover cursor tracking sensitivity percentage (50..=150, default 100).
pub static BAR_ZOOM_SENS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
/// `[shell] topbarhide`: independent Top Bar visibility mode in `Top bar and dock` (0=Always, 1=AutoHide, 2=Dodge, 3=WindowsCanCover).
pub static BAR_HIDE_TOP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] barhidedelay`: hide delay in ms for main taskbar / Dock (100..=2000, default 500).
pub static BAR_HIDE_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(500));
/// `[shell] topbarhidedelay`: hide delay in ms for Top Bar in `Top bar and dock` (100..=2000, default 500).
pub static TOP_BAR_HIDE_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(500));
/// `[shell] barshowdelay`: edge-reveal show delay in ms for main taskbar / Dock (0..=1000, default 0).
pub static BAR_SHOW_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// `[shell] topbarshowdelay`: edge-reveal show delay in ms for Top Bar in `Top bar and dock` (0..=1000, default 0).
pub static TOP_BAR_SHOW_DELAY: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
/// `[shell] baredge`: enable 2px screen-edge reveal strip for main taskbar / Dock (default true).
pub static BAR_EDGE_ACT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// `[shell] topbaredge`: enable 2px top-edge reveal strip for Top Bar in `Top bar and dock` (default true).
pub static TOP_BAR_EDGE_ACT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static WIDGETS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// Glass behind the bars, panels, and widgets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Glass {
    Off,
    On,
    /// `[shell] glasslight`: dark glass is a clear grey that lets more of the wallpaper through.
    Light,
}
pub static GLASS: SyncCell<Cell<Glass>> = SyncCell::new(Cell::new(Glass::On));
pub static DESK_LAYER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static NOTCH_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// [shell] alttab / alttabanim: Alt+Tab style and opening transition (`switcher_logic`).
pub static ALT_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static ALT_ANIM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// [shell] notchhold: ms the pointer must rest on the top edge before the notch opens; 0 = never (Win+Alt+N only).
pub static NOTCH_HOLD: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(300));
pub static NOTCH_HUD: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// [shell] notchlive: the media view stays while something plays
pub static NOTCH_LIVE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
// [shell] notchalways: 1 = the notch always shows as a thin line at the top center edge; 0 = it hides (default).
pub static NOTCH_ALWAYS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// [shell] notchlyrics: 1 = a synchronized line of the lyrics (LRCLIB) instead of the artist (on by default).
pub static NOTCH_LYRICS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
// [shell] notchmedtemp: 1 = media only appears for a while (3 s on a new song or play/pause); 0 = it stays while
// something plays (default).
pub static NOTCH_MEDIA_TEMP: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// [shell] notchcompact: 1 = small media view (cover + bar, no title). Default 0: title, artist and controls are shown
// while something plays.
pub static NOTCH_COMPACT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Notch appearance: 0=Default(theme), 1=Transparent, 2=Solid, 3=Accent, 4=Custom color.
/// `[shell] notchshape`: 0 = an island below the edge, 1 = hangs from the edge or the bar there, 3 = lies in the upper bar.
pub static NOTCH_SHAPE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// `[shell] notchsize` in percent.
pub static NOTCH_SIZE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(90));
/// `[shell] notchnote`: the line for a quick note on the main page.
pub static NOTCH_NOTE_ROW: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
/// Pages of the open notch and cards of its main page: those that are shown, in their order (names of `notch::PAGES`
/// and `notch::CARDS`, by place).
pub static NOTCH_PAGES: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static NOTCH_CARDS: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static NOTCH_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Notch opacity percentage (20..=100).
pub static NOTCH_OPACITY: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(84));
/// Notch custom RGB color (0xRRGGBB).
pub static NOTCH_COLOR: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0x141828));
/// Notch Visual Editor geometry & styling controls.
pub static NOTCH_WIDTH: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_HEIGHT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_ALIGN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0)); // 0=Center, 1=Left, 2=Right
pub static NOTCH_TOP_OFFSET: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(8));
pub static NOTCH_PAD: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(12));
pub static NOTCH_GAP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(10));
pub static NOTCH_BORDER: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1)); // 0=Off, 1=Subtle, 2=Accent
pub static NOTCH_SHADOW: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_ANIM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0)); // 0=Spring, 1=Smooth, 2=Fast, 3=None
pub static NOTCH_FONT_SCALE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));
pub static NOTCH_ICON_STYLE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

pub static NOTCH_PAGE_NAMES: SyncCell<RefCell<std::collections::BTreeMap<String, String>>> =
    SyncCell::new(RefCell::new(std::collections::BTreeMap::new()));

pub static NOTCH_MAIN_PAGE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
pub static NOTCH_CUSTOM_CARDS: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Uniform fallback icon frame for apps not in the active icon pack (0=Off, 1=Soft squircle, 2=Rounded tile, 3=Circle).
pub static ICON_FRAME: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
// The notch during full screen: [shell] notchfsvideo / notchfsgame. 0 = hidden (do not disturb), 1 = notifications &
// status (volume, brightness, battery), 2 = also media and the pointer zone.
pub static NOTCH_FS_VIDEO: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(1));
pub static NOTCH_FS_GAME: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(1));
pub static FILES_OWN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
pub static THEME_PREF: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
/// User's saved `[shell] animpreset` so automatic battery-saver overrides never clobber `settings.ini`.
pub static USER_ANIM_PRESET: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
/// Everything in `bar_fields::Look`, in one list. Filled by `load_settings` before anything is drawn.
pub(super) static LOOK_NOW: [std::sync::atomic::AtomicI32; LOOKS] = [const { std::sync::atomic::AtomicI32::new(0) }; LOOKS];

pub fn look(l: Look) -> i32 {
    LOOK_NOW[l as usize].load(std::sync::atomic::Ordering::Relaxed)
}

/// Is this switch on?
pub fn look_on(l: Look) -> bool {
    look(l) != 0
}

/// The group a part has besides the usual ones on both sides of the apps: `G_TITLE`, `G_MIDDLE`, or 0 for none.
pub fn own_group(p: crate::bar_plan::Part) -> i32 {
    use crate::bar_plan::Part;
    let split = MODE.get() == crate::bar::MODE_SPLIT;
    match p {
        Part::Title => crate::bar::G_TITLE,
        Part::Desks if split => crate::bar::G_TITLE,
        Part::Start if split && look_on(Look::StartTop) => crate::bar::G_TITLE,
        Part::Clock if split && look_on(Look::ClockMiddle) => crate::bar::G_MIDDLE,
        Part::Weather if MODE.get() == crate::bar::MODE_CLASSIC && look_on(Look::WeatherLeft) => crate::bar::G_TITLE,
        _ => 0,
    }
}

pub fn look_set(l: Look, v: i32) {
    LOOK_NOW[l as usize].store(v, std::sync::atomic::Ordering::Relaxed);
}

pub fn looks_now() -> Looks {
    Looks(std::array::from_fn(|i| LOOK_NOW[i].load(std::sync::atomic::Ordering::Relaxed)))
}

pub fn looks_use(to: &Looks) {
    for (slot, v) in LOOK_NOW.iter().zip(to.0) {
        slot.store(v, std::sync::atomic::Ordering::Relaxed);
    }
}

/// From settings.ini.
pub fn looks_load() {
    let mut out = usual_looks();
    for f in &FIELDS {
        if let Some(l) = f.as_look() {
            out.set(l, f.read(&crate::prefs::ini_string("shell", f.key, "", 16)));
        }
    }
    looks_use(&out);
}
