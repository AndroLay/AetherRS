//! What can be chosen for the notch, written down once: names, choices, limits and first values.
//!
//! The Edit panel and the page with its settings in the notch (`aether-shell-rt`) and the Settings app read it from
//! here, so a choice has the same name and the same limits wherever it is found. All keys are in `[shell]`.

/// A number between two limits.
pub struct Num {
    pub key: &'static str,
    pub name: &'static str,
    pub first: i32,
    pub min: i32,
    pub max: i32,
    /// How much one press on minus or plus changes it.
    pub step: i32,
    pub unit: &'static str,
}

impl Num {
    /// `v` inside the limits.
    pub fn fit(&self, v: i32) -> i32 {
        v.clamp(self.min, self.max)
    }

    /// One press further, up or down.
    pub fn next(&self, v: i32, up: bool) -> i32 {
        self.fit(v + if up { self.step } else { -self.step })
    }
}

/// One of a few: what settings.ini says, and its name. Shown in this order.
pub struct Pick {
    pub key: &'static str,
    pub name: &'static str,
    pub first: &'static str,
    pub opts: &'static [(&'static str, &'static str)],
}

impl Pick {
    /// The number of choice `i`.
    pub fn value(&self, i: usize) -> i32 {
        self.opts.get(i).and_then(|o| o.0.parse().ok()).unwrap_or(0)
    }

    /// Which choice `v` is; for a value that isn't in the list the first value.
    pub fn at(&self, v: i32) -> usize {
        let find = |v: i32| (0..self.opts.len()).find(|i| self.value(*i) == v);
        find(v).or_else(|| find(self.start())).unwrap_or(0)
    }

    pub fn start(&self) -> i32 {
        self.first.parse().unwrap_or(0)
    }

    /// `v` if it can be chosen, or the first value.
    pub fn fit(&self, v: i32) -> i32 {
        self.value(self.at(v))
    }
}

/// On or off.
pub struct Flag {
    pub key: &'static str,
    pub name: &'static str,
    pub first: bool,
}

const fn num(key: &'static str, name: &'static str, first: i32, min: i32, max: i32, step: i32, unit: &'static str) -> Num {
    Num { key, name, first, min, max, step, unit }
}

const fn pick(key: &'static str, name: &'static str, first: &'static str, opts: &'static [(&'static str, &'static str)]) -> Pick {
    Pick { key, name, first, opts }
}

const fn flag(key: &'static str, name: &'static str, first: bool) -> Flag {
    Flag { key, name, first }
}

// ---- how it looks: the pencil in the notch, "Notch look" in Settings

pub const SHAPE: Pick = pick("notchshape", "Shape", "0", &[("0", "Floating"), ("1", "Attached"), ("2", "Flat")]);
pub const ALIGN: Pick = pick("notchalign", "Alignment", "0", &[("1", "Left"), ("0", "Center"), ("2", "Right")]);
pub const SIZE: Num = num("notchsize", "Size", 90, 70, 120, 5, "%");
pub const WIDTH: Num = num("notchwidth", "Width", 100, 75, 125, 5, "%");
pub const HEIGHT: Num = num("notchheight", "Height", 100, 80, 130, 5, "%");
pub const TOP: Num = num("notchtop", "Top margin", 8, 0, 24, 2, " px");
pub const CORNERS: Num = num("notchcorners", "Corner radius", 8, 0, 32, 2, " px");
pub const PAD: Num = num("notchpad", "Padding", 12, 8, 24, 2, " px");
pub const GAP: Num = num("notchgap", "Spacing", 10, 6, 20, 2, " px");
pub const STYLE: Pick = pick(
    "notchstyle",
    "Background",
    "0",
    &[("0", "Default"), ("1", "Glass"), ("2", "Solid"), ("3", "Accent"), ("4", "Custom")],
);
pub const OPACITY: Num = num("notchopacity", "Opacity", 84, 20, 100, 5, "%");
pub const BORDER: Pick = pick("notchborder", "Border", "1", &[("0", "Off"), ("1", "Subtle"), ("2", "Accent")]);
pub const SHADOW: Num = num("notchshadow", "Shadow strength", 100, 0, 100, 10, "%");
pub const MOTION: Pick =
    pick("notchanim", "Animation style", "0", &[("0", "Spring"), ("1", "Smooth"), ("2", "Fast"), ("3", "Off")]);
pub const TEXT: Num = num("notchfont", "Text size", 100, 85, 115, 5, "%");
pub const ICONS: Pick = pick("notchicons", "Icon size", "0", &[("1", "Compact"), ("0", "Default"), ("2", "Large")]);
pub const NOTE: Flag = flag("notchnote", "Quick note", true);

/// Background colors to choose from; any other color is kept as RRGGBB.
pub const BACKS: Pick = pick(
    "notchcolor",
    "Custom color",
    "141828",
    &[("141828", "Midnight"), ("080A10", "Pitch black"), ("1E293B", "Slate"), ("1E1B4B", "Indigo"), ("F4F6FC", "Frost")],
);
/// Its own accent color; empty is the one of AetherRS.
pub const ACCENTS: Pick = pick(
    "notchaccent",
    "Accent color",
    "",
    &[
        ("", "Same as AetherRS"),
        ("3B82F6", "Blue"),
        ("06B6D4", "Cyan"),
        ("10B981", "Green"),
        ("F59E0B", "Amber"),
        ("F97316", "Orange"),
        ("EF4444", "Red"),
        ("EC4899", "Pink"),
        ("8B5CF6", "Violet"),
    ],
);

/// "RRGGBB" as a number.
pub fn rgb(hex: &str) -> Option<u32> {
    u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).ok().map(|v| v & 0x00FF_FFFF)
}

/// Pages, in the order they have at first: `npage_<name>`, and what they are called.
pub const PAGES: [(&str, &str); 8] = [
    ("home", "Home"),
    ("downloads", "Downloads"),
    ("shelf", "Shelf"),
    ("timer", "Timer"),
    ("notes", "Notes"),
    ("notifications", "Notifications"),
    ("calendar", "Calendar"),
    ("custom", "Custom"),
];

/// Cards of the main page, in the order they have at first: `ncard_<name>`, and what they are called.
pub const CARDS: [(&str, &str); 4] = [("clock", "Greeting and time"), ("media", "Music"), ("timer", "Focus timer"), ("system", "System")];

/// Everything that arranging the notch can change. Reset, Undo and Cancel work with this list.
pub const KEYS: &[&str] = &[
    "notchshape",
    "notchsize",
    "notchwidth",
    "notchheight",
    "notchalign",
    "notchtop",
    "notchcorners",
    "notchpad",
    "notchgap",
    "notchstyle",
    "notchcolor",
    "notchaccent",
    "notchopacity",
    "notchborder",
    "notchshadow",
    "notchanim",
    "notchfont",
    "notchicons",
    "notchpages",
    "notchpage_names",
    "notchmain",
    "notchcards",
    "notchcustom_cards",
    "npage_home",
    "npage_downloads",
    "npage_shelf",
    "npage_timer",
    "npage_notes",
    "npage_notifications",
    "npage_calendar",
    "npage_custom",
    "ncard_clock",
    "ncard_media",
    "ncard_timer",
    "ncard_system",
    "notchnote",
];

// ---- how it behaves: the gear in the notch, "Notch" in Settings

pub const ALWAYS: Flag = flag("notchalways", "Always visible", false);
/// Rest time of the pointer on the top edge in ms; 0 = the edge doesn't open it.
pub const HOLD: Pick =
    pick("notchhold", "Open from the top edge", "500", &[("250", "Quick"), ("500", "Normal"), ("1000", "Slow"), ("0", "Never")]);
pub const HUD: Flag = flag("notchhud", "Volume, brightness, and battery", true);
pub const LIVE: Flag = flag("notchlive", "Show media by itself", false);
pub const BRIEF: Flag = flag("notchmedtemp", "Only for a moment", false);
pub const COMPACT: Flag = flag("notchcompact", "Compact media", false);
pub const LYRICS: Flag = flag("notchlyrics", "Synced lyrics", true);
pub const ALERTS: Flag = flag("notchnotif", "Show notifications", true);
pub const ONLY: Flag = flag("notchonly", "Hide Windows banners", true);
pub const SOUND: Flag = flag("notifsound", "Notification sounds", true);
pub const DOWNLOADS: Flag = flag("notchdownloads", "Show downloads", true);
const DURING: &[(&str, &str)] = &[("0", "Hide everything"), ("1", "Status only"), ("2", "Status and media")];
pub const VIDEO: Pick = pick("notchfsvideo", "During full-screen video", "1", DURING);
pub const GAME: Pick = pick("notchfsgame", "During full-screen games", "1", DURING);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_cannot_be_chosen_becomes_the_first_one() {
        assert_eq!(SHAPE.fit(2), 2);
        assert_eq!(SHAPE.fit(99), 0);
        assert_eq!(BORDER.fit(-4), 1);
        assert_eq!(ALIGN.at(0), 1, "the middle one is the center");
        assert_eq!(HOLD.at(700), 1, "a rest time of one's own shows as Normal");
        assert_eq!(SIZE.next(118, true), 120);
        assert_eq!(SIZE.next(70, false), 70);
        assert_eq!(rgb("#0a0B10"), Some(0x0A0B10));
        assert_eq!(rgb(""), None);
    }

    #[test]
    fn every_look_can_be_reset() {
        for k in [SHAPE.key, ALIGN.key, STYLE.key, BORDER.key, MOTION.key, ICONS.key, BACKS.key, ACCENTS.key, NOTE.key] {
            assert!(KEYS.contains(&k), "{k}");
        }
        for n in [&SIZE, &WIDTH, &HEIGHT, &TOP, &CORNERS, &PAD, &GAP, &OPACITY, &SHADOW, &TEXT] {
            assert!(KEYS.contains(&n.key), "{}", n.key);
            assert_eq!(n.fit(n.first), n.first, "{}", n.key);
        }
        for (p, _) in PAGES {
            assert!(KEYS.contains(&format!("npage_{p}").as_str()), "{p}");
        }
        for (c, _) in CARDS {
            assert!(KEYS.contains(&format!("ncard_{c}").as_str()), "{c}");
        }
        for k in [ALWAYS.key, HOLD.key, HUD.key, LIVE.key, ALERTS.key, VIDEO.key] {
            assert!(!KEYS.contains(&k), "{k} is not a look");
        }
    }
}
