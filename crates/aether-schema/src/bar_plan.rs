//! What is on the taskbar and in which order. One list holds everything: what stands before `Apps` is at the left, what
//! stands after it is next to the tray. Whether a part is shown is a switch of its own in settings.ini, so the switches
//! in Settings and arranging on the taskbar itself always say the same.
//! Pure logic without a window.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Part {
    Start,
    Search,
    Tasks,
    Apps,
    Gap,
    Line,
    Music,
    Event,
    Timer,
    Speed,
    Stat,
    Weather,
    Bin,
    Hidden,
    /// Keyboard language.
    Keyboard,
    Net,
    Sound,
    Battery,
    Usb,
    Printer,
    Bell,
    Clock,
    Desktop,
    /// The virtual desktops, one number for each.
    Desks,
    /// Name of the app in front, at the left of the upper bar in "Top bar and dock".
    Title,
    /// Not a thing to see: what stands after it is on the second taskbar.
    Second,
}

pub struct Info {
    pub part: Part,
    /// Name in `barorder`.
    pub name: &'static str,
    /// Its switch in `[shell]`; empty = always there (or as often as it is in the list).
    pub key: &'static str,
    pub on: bool,
    pub title: &'static str,
}

const fn i(part: Part, name: &'static str, key: &'static str, on: bool, title: &'static str) -> Info {
    Info { part, name, key, on, title }
}

/// Every part, in the order of the enum. This is also the order when nobody has changed it (without gaps and lines).
pub const PARTS: [Info; 26] = [
    i(Part::Start, "start", "", true, "Start"),
    i(Part::Search, "search", "search", true, "Search"),
    i(Part::Tasks, "tasks", "taskview", true, "All windows"),
    i(Part::Apps, "apps", "", true, "Apps"),
    i(Part::Gap, "gap", "", true, "Space"),
    i(Part::Line, "line", "", true, "Line"),
    i(Part::Music, "music", "barmusic", false, "Music"),
    i(Part::Event, "event", "barevent", false, "Next event"),
    i(Part::Timer, "timer", "bartimer", false, "Focus timer"),
    i(Part::Speed, "speed", "barspeed", false, "Network speed"),
    i(Part::Stat, "stat", "barstat", false, "Processor and memory"),
    i(Part::Weather, "weather", "barweather", false, "Weather"),
    i(Part::Bin, "bin", "barbin", false, "Recycle Bin"),
    i(Part::Hidden, "hidden", "bartray", true, "Hidden icons"),
    i(Part::Keyboard, "keyboard", "kbdlang", true, "Keyboard language"),
    i(Part::Net, "net", "barnet", true, "Network"),
    i(Part::Sound, "sound", "barsound", true, "Volume"),
    i(Part::Battery, "battery", "barbattery", true, "Battery"),
    i(Part::Usb, "usb", "barusb", true, "USB drives"),
    i(Part::Printer, "printer", "barprinter", true, "Printers"),
    i(Part::Bell, "bell", "barbell", true, "Notifications"),
    i(Part::Clock, "clock", "trayclock", true, "Clock"),
    i(Part::Desktop, "desktop", "bardesktop", false, "Show desktop"),
    i(Part::Desks, "desks", "bardesks", false, "Virtual desktops"),
    i(Part::Title, "title", "bartitle", true, "Active app"),
    i(Part::Second, "second", "", true, "Second taskbar"),
];

/// Most gaps and lines together.
const MOST_SPACERS: usize = 12;
pub const SIZES: (i32, i32) = (80, 140);
/// Most room between the groups, and most extra room for each thing.
pub const SPACES: (i32, i32) = (48, 24);
/// Usual roundness of a floating taskbar.
pub const ROUND: i32 = 70;

impl Part {
    pub fn info(self) -> &'static Info {
        &PARTS[self as usize]
    }
    pub fn bit(self) -> u32 {
        1 << self as u32
    }
    /// Can be there more than once.
    pub fn spacer(self) -> bool {
        matches!(self, Part::Gap | Part::Line)
    }
    /// In "Top bar and dock" it stands at the left end of the upper bar, wherever it is in the order.
    pub fn beside_title(self) -> bool {
        matches!(self, Part::Title | Part::Desks)
    }
    /// Start and the apps can be moved, but a taskbar without them would leave you stuck.
    pub fn stays(self) -> bool {
        matches!(self, Part::Start | Part::Apps | Part::Second)
    }
}

pub fn default_order() -> Vec<Part> {
    PARTS.iter().map(|i| i.part).filter(|p| !p.spacer()).collect()
}

/// The order from settings.ini. Unknown names and repeats are left out; a part that is missing (a new version has more)
/// goes where it stands by default.
pub fn read_order(text: &str) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    for name in text.split(',') {
        let Some(p) = PARTS.iter().find(|i| i.name == name.trim()).map(|i| i.part) else { continue };
        let full = if p.spacer() { out.iter().filter(|o| o.spacer()).count() >= MOST_SPACERS } else { out.contains(&p) };
        if !full {
            out.push(p);
        }
    }
    // The apps are always on the first taskbar.
    let at = |p: Part| out.iter().position(|o| *o == p);
    if at(Part::Second).is_some_and(|s| at(Part::Apps).is_none_or(|a| a > s)) {
        out.retain(|p| *p != Part::Second);
    }
    if !out.contains(&Part::Second) {
        out.push(Part::Second);
    }
    let usual = default_order();
    for (n, p) in usual.iter().enumerate() {
        if out.contains(p) {
            continue;
        }
        let at = usual[..n].iter().rev().find_map(|q| out.iter().position(|o| o == q)).map_or(0, |at| at + 1);
        out.insert(at, *p);
    }
    out
}

/// Text for settings.ini; empty when nothing was moved.
pub fn write_order(order: &[Part]) -> String {
    if order == default_order() {
        return String::new();
    }
    order.iter().map(|p| p.info().name).collect::<Vec<_>>().join(",")
}

/// One more gap or line can be added.
pub fn room_for_spacer(order: &[Part]) -> bool {
    order.iter().filter(|p| p.spacer()).count() < MOST_SPACERS
}

/// Everything that arranging the taskbar can change; undo goes back to one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub order: Vec<Part>,
    /// One bit per part (`Part::bit`).
    pub on: u32,
    /// Thickness in percent.
    pub size: i32,
    /// Length in percent of the screen; 0 = as long as what is on it.
    pub len: i32,
    /// 0 = middle, 1 = left, 2 = right.
    pub align: i32,
    pub mode: i32,
    /// Roundness of the ends, 0 to 100.
    pub round: i32,
    /// `barpos`: 0 bottom, 1 top, 2 left, 3 right.
    pub edge: i32,
    /// `bar2`: the second taskbar. 0 off, 1 top, 2 left, 3 right, 4 bottom.
    pub second: i32,
    /// Classic style: apps begin at the left.
    pub icons_left: bool,
    /// `segspace` and `barspace`: room between the groups, and extra room for each thing.
    pub spread: (i32, i32),
    /// `topsize`: height of the bar at the top in percent, when there is a dock below.
    pub top: i32,
    /// `barhide`: 0 always visible, 1 auto hide, 2 dodge windows, 3 windows can cover.
    pub hide: i32,
    /// `barhidedelay`: hide delay in ms (100..=2000).
    pub hide_delay: i32,
    /// `barshowdelay`: edge-reveal show delay in ms (0..=1000).
    pub show_delay: i32,
    /// `baredge`: enable 2px edge-activation reveal strip for main bar/dock.
    pub edge_act: bool,
    /// `topbarhide`: independent Top bar visibility mode in Split (`Top bar and dock`) mode (0..=3).
    pub top_hide: i32,
    /// `topbarhidedelay`: independent Top bar hide delay in ms (100..=2000).
    pub top_hide_delay: i32,
    /// `topbarshowdelay`: independent Top bar show delay in ms (0..=1000).
    pub top_show_delay: i32,
    /// `topbaredge`: enable top edge-activation reveal strip for Top bar.
    pub top_edge_act: bool,
    /// `bariconsize`: independent Dock/taskbar base icon size percentage (70..=150).
    pub icon_size: i32,
    /// `barzoom`: 0 Off, 1 Subtle, 2 Full magnification.
    pub zoom: i32,
    /// `barzoom_max`: peak magnification scale percentage (110..=200).
    pub zoom_max: i32,
    /// `barzoom_radius`: neighbor influence radius in tenths of a slot (15..=40).
    pub zoom_radius: i32,
    /// `barzoom_curve`: 0 Smooth, 1 Gaussian, 2 Linear.
    pub zoom_curve: i32,
    /// `barzoom_speed`: animation speed percentage (50..=200).
    pub zoom_speed: i32,
    /// `barzoom_lift`: upward vertical lift in DIP (0..=24).
    pub zoom_lift: i32,
    /// `barzoom_neighbor`: neighbor scaling strength percentage (20..=100).
    pub zoom_neighbor: i32,
    /// `barzoom_len`: 0 Fixed dock length, 1 Dynamic dock length.
    pub zoom_len: i32,
    /// `barzoom_sens`: hover tracking sensitivity percentage (50..=150).
    pub zoom_sens: i32,
    /// Everything that only changes how the parts are drawn (`bar_fields::Look`).
    pub looks: crate::bar_fields::Looks,
}

/// Which edge the second taskbar gets (0 bottom, 1 top, 2 left, 3 right): the chosen one, or the next one that is free.
/// `taken` = edges of the first taskbar.
pub fn second_edge(second: i32, taken: &[i32]) -> Option<i32> {
    let want = match second {
        1..=3 => second,
        4 => 0,
        _ => return None,
    };
    [want, 1, 0, 2, 3].into_iter().find(|e| !taken.contains(e))
}

/// Where a part lands when it is held at `x`. `shown` = middle and place in the order of every other part on screen,
/// from left to right. The result is a place in the order.
pub fn landing(shown: &[(f32, usize)], x: f32) -> usize {
    match shown.iter().find(|(mid, _)| x < *mid) {
        Some(&(_, at)) => at,
        None => shown.last().map_or(0, |&(_, at)| at + 1),
    }
}
