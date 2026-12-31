//! Every setting of the taskbar that can be changed while it is arranged, in one table: its key in settings.ini, its
//! title, what it can be, and which part of the taskbar it belongs to. Edit mode shows the rows from here, undo keeps
//! them, dock styles name them, and loading and saving go through the same list. A new option is one line here and the
//! place where it is drawn.
//! Pure logic without a window.

use crate::bar_plan::{Part, Setup, ROUND, SIZES, SPACES};

/// What a setting can be. Everything is kept as a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 0 or 1.
    Switch,
    /// Which of these words.
    Choice(&'static [&'static str]),
    Range { min: i32, max: i32, step: i32, unit: &'static str },
    /// 0xRRGGBB, written as six hexadecimal digits.
    Color,
}

/// Where a setting is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// Kind of taskbar, edge, and side.
    Place,
    Size,
    Look,
    /// What shows through and in which color.
    Surface,
    Zoom,
    Hide,
    /// The upper bar of "Top bar and dock".
    TopBar,
    Part(Part),
}

/// The settings that only change how things are drawn. They live in one list instead of a field each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Look {
    Shape,
    Frame,
    Mark,
    Glow,
    Dist,
    Behind,
    Opacity,
    Tint,
    Color,
    Labels,
    LabelLen,
    Search,
    GapLen,
    SongArt,
    SongArtist,
    SongTime,
    SongLine,
    SongKeys,
    SongLen,
    EventWhen,
    EventLen,
    Speed,
    StatWhich,
    StatForm,
    Face,
    FaceDots,
    BinCount,
    VolPercent,
    Battery,
    ClockForm,
    ClockSec,
    ClockDay,
    ClockDate,
    ClockZone,
    Corner,
    DeskForm,
    DeskAdd,
    TopGap,
    MarkSide,
    DockSide,
    TopGroups,
    SearchLen,
    Pinned,
    Digits,
    TitleLen,
    FrameColor,
    StartTop,
    ClockMiddle,
    WeatherLeft,
}

pub const LOOKS: usize = Look::WeatherLeft as usize + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Looks(pub [i32; LOOKS]);

impl Looks {
    pub fn get(&self, l: Look) -> i32 {
        self.0[l as usize]
    }
    pub fn set(&mut self, l: Look, v: i32) {
        self.0[l as usize] = v;
    }
}

pub struct Field {
    /// In `[shell]` of settings.ini.
    pub key: &'static str,
    pub title: &'static str,
    pub kind: Kind,
    pub usual: i32,
    pub at: At,
    /// A dock style may set it. Where the taskbar is and what is on it stays as the user has it.
    pub style: bool,
    of: Of,
}

#[derive(Clone, Copy)]
enum Of {
    Own(fn(&Setup) -> i32, fn(&mut Setup, i32)),
    Look(Look),
}

const fn range(min: i32, max: i32, step: i32, unit: &'static str) -> Kind {
    Kind::Range { min, max, step, unit }
}

const fn own(key: &'static str, title: &'static str, at: At, kind: Kind, usual: i32, get: fn(&Setup) -> i32, set: fn(&mut Setup, i32)) -> Field {
    Field { key, title, kind, usual, at, style: false, of: Of::Own(get, set) }
}

const fn look(l: Look, key: &'static str, title: &'static str, at: At, kind: Kind, usual: i32) -> Field {
    Field { key, title, kind, usual, at, style: false, of: Of::Look(l) }
}

const fn styled(f: Field) -> Field {
    Field { style: true, ..f }
}

/// How the bar behind the icons is formed.
pub mod shape {
    pub const CAPSULE: i32 = 0;
    pub const SHELF: i32 = 1;
    pub const LINE: i32 = 2;
    pub const TILES: i32 = 3;
    pub const CLEAR: i32 = 4;
}

/// Its edge.
pub mod frame {
    pub const THEME: i32 = 0;
    pub const NONE: i32 = 1;
    pub const THIN: i32 = 2;
    pub const BRIGHT: i32 = 3;
    pub const ACCENT: i32 = 4;
    /// The same, as thin as the screen allows.
    pub const ACCENT_THIN: i32 = 5;
    /// Thin, in `framecolor`.
    pub const OWN: i32 = 6;
}

/// How a running app is marked.
pub mod mark {
    pub const DOT_LINE: i32 = 0;
    pub const DOT: i32 = 1;
    pub const LINE: i32 = 2;
    pub const WIDE: i32 = 3;
    pub const PER_WINDOW: i32 = 4;
    pub const LIGHT: i32 = 5;
    pub const NONE: i32 = 6;
}

const VISIBLE: Kind = Kind::Choice(&["Always visible", "Auto hide", "Dodge windows", "Windows can cover"]);
const PERCENT: Kind = range(SIZES.0, SIZES.1, 1, "%");

/// The order here is the order on the screen.
pub static FIELDS: [Field; 78] = [
    own("mode", "Kind", At::Place, Kind::Choice(&["Segmented", "Dock", "Classic", "Top bar and dock"]), 1, |b| b.mode, |b, v| b.mode = v),
    own("barpos", "Edge of the screen", At::Place, Kind::Choice(&["Bottom", "Top", "Left", "Right"]), 0, |b| b.edge, |b, v| b.edge = v),
    look(Look::DockSide, "dockside", "Edge of the dock", At::Place, Kind::Choice(&["Bottom", "Left", "Right"]), 0),
    own("baralign", "Side", At::Place, Kind::Choice(&["Middle", "Left", "Right"]), 0, |b| b.align, |b, v| b.align = v),
    own("bar2", "Second taskbar", At::Place, Kind::Choice(&["Off", "Top", "Left", "Right", "Bottom"]), 0, |b| b.second, |b, v| b.second = v),
    own("iconsleft", "Icons on the left", At::Place, Kind::Switch, 0, |b| b.icons_left as i32, |b, v| b.icons_left = v != 0),
    styled(own("barsize", "Thickness", At::Size, PERCENT, 100, |b| b.size, |b, v| b.size = v)),
    styled(own("bariconsize", "Icon size", At::Size, range(70, 150, 1, "%"), 100, |b| b.icon_size, |b, v| b.icon_size = v)),
    own("barlen", "Length", At::Size, range(0, 100, 1, "%"), 0, |b| b.len, |b, v| b.len = v),
    styled(own("barspace", "Space between things", At::Size, range(0, SPACES.1, 1, ""), 0, |b| b.spread.1, |b, v| b.spread.1 = v)),
    own("segspace", "Space between the groups", At::Size, range(0, SPACES.0, 1, ""), 8, |b| b.spread.0, |b, v| b.spread.0 = v),
    styled(look(Look::Dist, "bardist", "Distance from the edge", At::Size, range(0, 32, 1, ""), 12)),
    styled(look(Look::Shape, "barshape", "Shape", At::Look, Kind::Choice(&["Capsule", "Shelf", "Line", "Tiles", "Clear"]), shape::CAPSULE)),
    styled(own("barcorners", "Corners", At::Look, range(0, 100, 1, "%"), ROUND, |b| b.round, |b, v| b.round = v)),
    styled(look(Look::Frame, "barframe", "Frame", At::Look, Kind::Choice(&["Theme", "None", "Thin", "Bright", "Accent", "Thin accent", "Custom color"]), frame::THEME)),
    styled(look(Look::FrameColor, "framecolor", "Color of the frame", At::Look, Kind::Color, 0x4A67B5)),
    styled(look(Look::Mark, "barmark", "Running apps", At::Look, Kind::Choice(&["Dot and line", "Dot", "Line", "Wide line", "Dot per window", "Light", "No mark"]), mark::DOT_LINE)),
    styled(look(Look::MarkSide, "barmarkside", "Side of the mark", At::Look, Kind::Choice(&["Usual", "Opposite"]), 0)),
    look(Look::Digits, "digits", "Numbers", At::Look, Kind::Choice(&["Usual", "Monospace"]), 0),
    styled(look(Look::Glow, "barglow", "Light behind the dock", At::Look, Kind::Switch, 1)),
    styled(look(Look::Behind, "tbstyle", "What shows through", At::Surface, Kind::Choice(&["Automatic", "Live screen", "Wallpaper only", "Nothing (solid)"]), 0)),
    styled(look(Look::Opacity, "tbopacity", "Opacity", At::Surface, range(0, 100, 1, "%"), 70)),
    styled(look(Look::Tint, "tbcolormode", "Color", At::Surface, Kind::Choice(&["Wallpaper", "Neutral", "Custom"]), 0)),
    styled(look(Look::Color, "tbcolor", "Custom color", At::Surface, Kind::Color, 0x12162E)),
    styled(own("barzoom", "Magnification", At::Zoom, Kind::Choice(&["Off", "Subtle", "Full"]), 1, |b| b.zoom, |b, v| b.zoom = v)),
    styled(own("barzoom_max", "Largest icon", At::Zoom, range(110, 200, 1, "%"), 160, |b| b.zoom_max, |b, v| b.zoom_max = v)),
    styled(own("barzoom_radius", "Reach", At::Zoom, range(15, 40, 1, "/10"), 26, |b| b.zoom_radius, |b, v| b.zoom_radius = v)),
    styled(own("barzoom_curve", "Curve", At::Zoom, Kind::Choice(&["Smooth", "Bell", "Straight"]), 0, |b| b.zoom_curve, |b, v| b.zoom_curve = v)),
    styled(own("barzoom_speed", "Speed", At::Zoom, range(50, 200, 5, "%"), 100, |b| b.zoom_speed, |b, v| b.zoom_speed = v)),
    styled(own("barzoom_lift", "Lift", At::Zoom, range(0, 24, 1, ""), 0, |b| b.zoom_lift, |b, v| b.zoom_lift = v)),
    styled(own("barzoom_neighbor", "Icons beside it", At::Zoom, range(20, 100, 1, "%"), 100, |b| b.zoom_neighbor, |b, v| b.zoom_neighbor = v)),
    styled(own("barzoom_len", "The dock grows along", At::Zoom, Kind::Switch, 1, |b| b.zoom_len, |b, v| b.zoom_len = v)),
    own("barzoom_sens", "Sensitivity", At::Zoom, range(50, 150, 5, "%"), 100, |b| b.zoom_sens, |b, v| b.zoom_sens = v),
    own("barhide", "Visibility", At::Hide, VISIBLE, 0, |b| b.hide, |b, v| b.hide = v),
    own("barhidedelay", "Hide after", At::Hide, range(100, 2000, 50, "ms"), 500, |b| b.hide_delay, |b, v| b.hide_delay = v),
    own("barshowdelay", "Show after", At::Hide, range(0, 1000, 50, "ms"), 0, |b| b.show_delay, |b, v| b.show_delay = v),
    own("baredge", "Edge brings it back", At::Hide, Kind::Switch, 1, |b| b.edge_act as i32, |b, v| b.edge_act = v != 0),
    own("topsize", "Height", At::TopBar, PERCENT, 100, |b| b.top, |b, v| b.top = v),
    look(Look::TopGap, "topgap", "Distance from the edge", At::TopBar, range(0, 24, 1, ""), 0),
    look(Look::TopGroups, "topgroups", "A plate for each group", At::TopBar, Kind::Switch, 0),
    own("topbarhide", "Visibility", At::TopBar, VISIBLE, 0, |b| b.top_hide, |b, v| b.top_hide = v),
    own("topbarhidedelay", "Hide after", At::TopBar, range(100, 2000, 50, "ms"), 500, |b| b.top_hide_delay, |b, v| b.top_hide_delay = v),
    own("topbarshowdelay", "Show after", At::TopBar, range(0, 1000, 50, "ms"), 0, |b| b.top_show_delay, |b, v| b.top_show_delay = v),
    own("topbaredge", "Edge brings it back", At::TopBar, Kind::Switch, 1, |b| b.top_edge_act as i32, |b, v| b.top_edge_act = v != 0),
    look(Look::Pinned, "barpins", "Pinned apps", At::Part(Part::Apps), Kind::Choice(&["Always", "Only while open"]), 0),
    look(Look::Labels, "applabels", "Names next to the icons", At::Part(Part::Apps), Kind::Switch, 0),
    look(Look::LabelLen, "labelwidth", "Longest name", At::Part(Part::Apps), range(60, 260, 2, ""), 132),
    look(Look::StartTop, "starttop", "In the upper bar", At::Part(Part::Start), Kind::Switch, 0),
    look(Look::Search, "searchform", "Search", At::Part(Part::Search), Kind::Choice(&["Icon", "Field"]), 0),
    look(Look::SearchLen, "searchwidth", "Width of the field", At::Part(Part::Search), range(120, 420, 4, ""), 168),
    look(Look::GapLen, "gapwidth", "Width", At::Part(Part::Gap), range(6, 80, 1, ""), 18),
    look(Look::SongArt, "musicart", "Cover", At::Part(Part::Music), Kind::Switch, 1),
    look(Look::SongArtist, "musicartist", "Artist", At::Part(Part::Music), Kind::Switch, 1),
    look(Look::SongTime, "musictime", "Time", At::Part(Part::Music), Kind::Switch, 1),
    look(Look::SongLine, "musicbar", "Progress line", At::Part(Part::Music), Kind::Switch, 1),
    look(Look::SongKeys, "musicbuttons", "Buttons", At::Part(Part::Music), Kind::Switch, 0),
    look(Look::SongLen, "musicwidth", "Longest", At::Part(Part::Music), range(70, 360, 2, ""), 186),
    look(Look::EventWhen, "eventwhen", "Time until it starts", At::Part(Part::Event), Kind::Switch, 1),
    look(Look::EventLen, "eventwidth", "Longest", At::Part(Part::Event), range(60, 280, 2, ""), 128),
    look(Look::Speed, "speedshow", "Show", At::Part(Part::Speed), Kind::Choice(&["Both", "Download", "Upload"]), 0),
    look(Look::StatWhich, "statshow", "Show", At::Part(Part::Stat), Kind::Choice(&["Both", "Processor", "Memory"]), 0),
    look(Look::StatForm, "statform", "As", At::Part(Part::Stat), Kind::Choice(&["Numbers", "Bars"]), 0),
    look(Look::Face, "stackface", "Show", At::Part(Part::Weather), Kind::Choice(&["Weather", "Processor", "Network speed", "Next event", "Focus timer", "Music"]), 0),
    look(Look::WeatherLeft, "weatherleft", "At the left end, with words", At::Part(Part::Weather), Kind::Switch, 0),
    look(Look::FaceDots, "stackdots", "Dots below", At::Part(Part::Weather), Kind::Switch, 1),
    look(Look::BinCount, "bincount", "Number of items", At::Part(Part::Bin), Kind::Switch, 0),
    look(Look::VolPercent, "volpercent", "Percent", At::Part(Part::Sound), Kind::Switch, 0),
    look(Look::Battery, "batstyle", "Battery", At::Part(Part::Battery), Kind::Choice(&["Icon and percent", "Percent inside", "Icon only", "Percent only"]), 0),
    look(Look::ClockMiddle, "clockmiddle", "Place", At::Part(Part::Clock), Kind::Choice(&["Usual", "Middle", "Middle, right of the notch"]), 0),
    look(Look::ClockForm, "clockfmt", "Time format", At::Part(Part::Clock), Kind::Choice(&["Windows", "24-hour", "12-hour"]), 0),
    look(Look::ClockSec, "clocksec", "Seconds", At::Part(Part::Clock), Kind::Switch, 0),
    look(Look::ClockDay, "clockday", "Date", At::Part(Part::Clock), Kind::Switch, 1),
    look(Look::ClockDate, "clockdate", "Date format", At::Part(Part::Clock), Kind::Choice(&["Windows", "Short", "ISO"]), 0),
    look(Look::ClockZone, "clocktz", "Time zone", At::Part(Part::Clock), Kind::Choice(&["Name", "UTC offset", "Hidden"]), 0),
    look(Look::Corner, "desktopform", "Button", At::Part(Part::Desktop), Kind::Choice(&["Icon", "Thin strip"]), 0),
    look(Look::DeskForm, "desksform", "As", At::Part(Part::Desks), Kind::Choice(&["Numbers", "Dots", "Roman numerals", "Wide numbers"]), 0),
    look(Look::DeskAdd, "desksadd", "Button for a new desktop", At::Part(Part::Desks), Kind::Switch, 1),
    look(Look::TitleLen, "titlewidth", "Longest", At::Part(Part::Title), range(80, 420, 2, ""), 260),
];

impl Field {
    /// How one part of the taskbar is drawn. In a look these count only when it names them: files made before they
    /// belonged to a look know nothing about them. How the clock tells the time is a habit.
    pub fn of_part(&self) -> bool {
        matches!(self.at, At::Part(_)) && !matches!(self.key, "clockfmt" | "clocksec" | "clockdate" | "clocktz")
    }
}

pub fn field(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

/// The usual value of every look.
pub fn usual_looks() -> Looks {
    let mut out = Looks([0; LOOKS]);
    for f in &FIELDS {
        if let Of::Look(l) = f.of {
            out.set(l, f.usual);
        }
    }
    out
}

impl Field {
    pub fn get(&self, b: &Setup) -> i32 {
        match self.of {
            Of::Own(get, _) => get(b),
            Of::Look(l) => b.looks.get(l),
        }
    }

    pub fn set(&self, b: &mut Setup, v: i32) {
        let v = self.fit(v);
        match self.of {
            Of::Own(_, set) => set(b, v),
            Of::Look(l) => b.looks.set(l, v),
        }
    }

    pub fn as_look(&self) -> Option<Look> {
        match self.of {
            Of::Look(l) => Some(l),
            Of::Own(..) => None,
        }
    }

    /// Smallest and largest value.
    pub fn span(&self) -> (i32, i32) {
        match self.kind {
            Kind::Switch => (0, 1),
            Kind::Choice(names) => (0, names.len() as i32 - 1),
            Kind::Range { min, max, .. } => (min, max),
            Kind::Color => (0, 0xFF_FFFF),
        }
    }

    /// The nearest value that is allowed.
    pub fn fit(&self, v: i32) -> i32 {
        let (a, b) = self.span();
        v.clamp(a, b)
    }

    /// From the text in a file; what makes no sense is the usual value.
    pub fn read(&self, text: &str) -> i32 {
        let t = text.trim();
        let v = match self.kind {
            Kind::Color => i32::from_str_radix(t.trim_start_matches('#'), 16).ok().filter(|v| (0..=0xFF_FFFF).contains(v)),
            _ => t.parse().ok(),
        };
        v.map_or(self.usual, |v| self.fit(v))
    }

    pub fn write(&self, v: i32) -> String {
        match self.kind {
            Kind::Color => format!("{:06X}", self.fit(v)),
            _ => self.fit(v).to_string(),
        }
    }

    /// Does it change anything with the rest as it is? A row that does nothing is not shown.
    pub fn counts(&self, b: &Setup) -> bool {
        const SEGMENTED: i32 = 0;
        const CLASSIC: i32 = 2;
        const SPLIT: i32 = 3;
        let l = |l: Look| b.looks.get(l);
        match self.key {
            "barpos" => b.mode != SPLIT,
            "dockside" => b.mode == SPLIT,
            "baralign" | "barlen" | "bardist" | "barshape" | "barframe" => b.mode != CLASSIC,
            "barcorners" => b.mode != CLASSIC && !matches!(l(Look::Shape), shape::LINE | shape::CLEAR),
            "framecolor" => b.mode != CLASSIC && l(Look::Frame) == frame::OWN,
            "starttop" | "clockmiddle" => b.mode == SPLIT,
            "weatherleft" => b.mode == CLASSIC,
            "barglow" => !matches!(b.mode, CLASSIC | SEGMENTED),
            "iconsleft" => b.mode == CLASSIC,
            "segspace" => b.mode == SEGMENTED,
            "barmarkside" => l(Look::Mark) != mark::NONE,
            "tbopacity" => l(Look::Behind) != 3,
            "tbcolor" => l(Look::Tint) == 2,
            "barzoom_max" => b.zoom != 0,
            "barzoom_radius" | "barzoom_curve" | "barzoom_neighbor" | "barzoom_len" | "barzoom_lift" => b.zoom == 2,
            "barzoom_speed" | "barzoom_sens" => b.zoom != 0,
            "barhidedelay" | "barshowdelay" | "baredge" => b.hide != 0,
            "topbarhidedelay" | "topbarshowdelay" | "topbaredge" => b.top_hide != 0,
            "searchwidth" => l(Look::Search) == 1,
            "labelwidth" => l(Look::Labels) != 0,
            "clockdate" => l(Look::ClockDay) != 0,
            _ => true,
        }
    }
}

impl Setup {
    /// The taskbar as it is when nobody has changed anything.
    pub fn usual() -> Self {
        let mut b = Setup {
            order: crate::bar_plan::default_order(),
            on: crate::bar_plan::PARTS.iter().filter(|i| i.on).fold(0, |a, i| a | i.part.bit()),
            size: 0,
            len: 0,
            align: 0,
            mode: 0,
            round: 0,
            edge: 0,
            second: 0,
            icons_left: false,
            spread: (0, 0),
            top: 0,
            hide: 0,
            hide_delay: 0,
            show_delay: 0,
            edge_act: false,
            top_hide: 0,
            top_hide_delay: 0,
            top_show_delay: 0,
            top_edge_act: false,
            icon_size: 0,
            zoom: 0,
            zoom_max: 0,
            zoom_radius: 0,
            zoom_curve: 0,
            zoom_speed: 0,
            zoom_lift: 0,
            zoom_neighbor: 0,
            zoom_len: 0,
            zoom_sens: 0,
            looks: usual_looks(),
        };
        for f in &FIELDS {
            f.set(&mut b, f.usual);
        }
        b
    }
}
