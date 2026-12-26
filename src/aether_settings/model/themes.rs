//! Settings > Themes: the whole look of AetherRS as one file that can be kept, switched, and given to others.
//!
//! A theme only holds appearance settings, and optionally a picture for the desktop. Opening somebody else's file is
//! safe: a line counts only when it names a setting from `LOOK` with a value that setting really has. Everything else is
//! ignored, so a theme can never start a program, name a file, or change how Windows works.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::proc_ctrl::{install_dir, Store};
use super::schema::{act, pages, t, Act, Item, Kind, Page};

/// Everything a theme may set.
pub const LOOK: &[(&str, &str)] = &[
    ("shell", "theme"),
    ("shell", "accent"),
    ("shell", "glass"),
    ("shell", "animpreset"),
    ("shell", "mode"),
    ("shell", "barpos"),
    ("shell", "barsize"),
    ("shell", "barlen"),
    ("shell", "baralign"),
    ("shell", "applabels"),
    ("shell", "iconsleft"),
    ("shell", "tbcolormode"),
    ("shell", "tbcolor"),
    ("shell", "tbopacity"),
    ("shell", "tbstyle"),
    ("shell", "small"),
    ("shell", "dockrun"),
    ("shell", "segrun"),
    ("shell", "alttab"),
    ("shell", "alttabanim"),
    ("shell", "notchstyle"),
    ("shell", "notchopacity"),
    ("files", "surface"),
    ("files", "opacity"),
    ("shell", "corners"),
    ("shell", "barcorners"),
    ("shell", "barhide"),
    ("shell", "bar2"),
    ("shell", "topsize"),
    ("shell", "search"),
    ("shell", "taskview"),
    ("shell", "trayclock"),
    ("shell", "barstat"),
    ("shell", "barweather"),
    ("shell", "allscreens"),
    ("shell", "clockfmt"),
    ("shell", "clockdate"),
    ("shell", "clocksec"),
    ("shell", "notch"),
    ("shell", "notchshape"),
    ("shell", "notchcorners"),
    ("shell", "notchcolor"),
    ("shell", "notchaccent"),
    ("shell", "notchcompact"),
    ("shell", "notchalways"),
    ("shell", "notchhud"),
    ("shell", "widgets"),
    ("windows", "tilelayout"),
    ("windows", "tilegap"),
    ("livewall", "on"),
    ("livewall", "what"),
    ("shell", "notifstyle"),
    ("shell", "notifpos"),
    ("shell", "hudstyle"),
    ("shell", "poplook"),
    ("shell", "segspace"),
    ("shell", "barspace"),
    ("shell", "barzoom"),
    ("shell", "notchsize"),
    ("shell", "notchnote"),
    ("shell", "npage_home"),
    ("shell", "npage_downloads"),
    ("shell", "npage_shelf"),
    ("shell", "npage_timer"),
    ("shell", "npage_notes"),
    ("shell", "npage_notifications"),
    ("shell", "npage_calendar"),
    ("shell", "ncard_clock"),
    ("shell", "ncard_media"),
    ("shell", "ncard_timer"),
    ("shell", "ncard_system"),
    ("shell", "sounds"),
    ("shell", "barstart"),
    ("shell", "iconpack"),
    ("shell", "cursorpack"),
    ("shell", "iconframe"),
    ("shell", "notchwidth"),
    ("shell", "notchheight"),
    ("shell", "notchalign"),
    ("shell", "notchpad"),
    ("shell", "notchgap"),
    ("shell", "notchborder"),
    ("shell", "notchshadow"),
    ("shell", "notchanim"),
    ("shell", "notchmain"),
    ("shell", "npage_custom"),
];

/// Also part of a look, but without a row of their own in Settings: they are changed on the taskbar or in the notch itself.
const MORE_LOOK: &[(&str, &str)] = &[
    ("shell", "barorder"),
    ("shell", "barmusic"),
    ("shell", "barevent"),
    ("shell", "bartimer"),
    ("shell", "barspeed"),
    ("shell", "barbin"),
    ("shell", "bartray"),
    ("shell", "barnet"),
    ("shell", "barsound"),
    ("shell", "barbattery"),
    ("shell", "barusb"),
    ("shell", "barbell"),
    ("shell", "bardesktop"),
    ("shell", "bartitle"),
    ("shell", "kbdlang"),
    ("shell", "notchpages"),
    ("shell", "notchcards"),
];

/// How many settings a theme had before 0.7: older files say nothing about the rest, so it stays as it is.
const FIRST_LOOK: usize = 24;

/// Habits rather than looks. A theme that does not name them leaves them alone.
const HABITS: &[&str] = &["clockfmt", "clockdate", "clocksec", "allscreens", "on", "what"];

fn whole_look() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    LOOK.iter().chain(MORE_LOOK)
}

/// Parts of a look that can be left out when a theme is used: key in `[themes]`, title, what it is.
const PARTS: &[(&str, &str, &str)] = &[
    ("p_colors", "Colors and effects", "Dark or light, accent color, corners, glass, animations, and File Explorer"),
    (SHAPE, "Shape of the taskbar", "Dock or full bar, where it is, what is on it, and Alt+Tab"),
    ("p_barlook", "Colors of the taskbar", "Its color, glass, and corners. They suit every shape"),
    ("p_notch", "Notch, notifications, and volume", "Whether there is a notch, its shape and colors, and how messages look"),
    ("p_desktop", "Widgets and window gaps", "Which widgets there are and where"),
    ("p_background", "Background", "The wallpaper, when the theme has one"),
    ("p_icons", "Icons and pointers", "When the theme has its own"),
];

/// The part of a theme most people have made their own already.
const SHAPE: &str = "p_bar";

fn part_of(sec: &str, key: &str) -> &'static str {
    match (sec, key) {
        ("livewall", _) => "p_background",
        ("windows", _) | (_, "widgets") => "p_desktop",
        ("files", _) | (_, "theme" | "accent" | "glass" | "animpreset" | "corners") => "p_colors",
        (_, k) if k.starts_with("notch") || k.starts_with("npage_") || k.starts_with("ncard_") || matches!(k, "sounds" | "notifstyle" | "notifpos" | "hudstyle" | "poplook") => "p_notch",
        (_, "iconpack" | "cursorpack" | "iconframe") => "p_icons",
        (_, k) if k.starts_with("tb") || k == "barcorners" => "p_barlook",
        _ => SHAPE,
    }
}

const FIRST_LINE: &str = "AetherRS theme 1";
pub const EXTENSION: &str = "aethertheme";
/// The look before the last theme, to go back.
pub const PREVIOUS: &str = "Previous look";
const MOST_PICTURE: usize = 20 << 20;
const MOST_THEMES: usize = 40;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Theme {
    pub name: String,
    pub about: String,
    pub values: Vec<(&'static str, &'static str, String)>,
    /// Its folder with icons and pointers (crate::themepack).
    pub pack: Option<String>,
    /// File ending and content.
    pub picture: Option<(&'static str, Vec<u8>)>,
    /// Says something about every part: what it does not name gets its usual value.
    pub whole: bool,
    /// `widgets.ini`: which widgets there are, where, and how they look. Nothing they show.
    pub widgets: Option<String>,
    /// The pack it wants, when that is not here, and the lines this version does not know.
    pub lost_pack: Option<String>,
    pub unknown: usize,
}

/// What comes with AetherRS. A setting that isn't listed gets its default.
fn built_in() -> Vec<Theme> {
    let th = |name: &str, about: &str, v: &[(&'static str, &'static str, &str)]| Theme {
        name: name.into(),
        about: about.into(),
        values: v.iter().map(|(s, k, v)| (*s, *k, v.to_string())).collect(),
        whole: true,
        ..Default::default()
    };
    vec![
        th("Aether", "The look AetherRS comes with", &[]),
        // All of these are our own; nothing is named after or copied from another system.
        th("Familiar", "Taskbar along the bottom and no notch", &[
            ("shell", "theme", "system"), ("shell", "mode", "2"), ("shell", "barpos", "0"), ("shell", "iconsleft", "0"), ("shell", "tbopacity", "82"),
            ("shell", "corners", "60"), ("shell", "notch", "0"), ("shell", "widgets", "0"), ("shell", "alttab", "0"),
            ("shell", "notifstyle", "1"), ("shell", "hudstyle", "1"), ("shell", "kbdlang", "1"), ("shell", "barzoom", "0"), ("files", "surface", "mica"), ("shell", "bardesktop", "1"),
        ]),
        th("Morning", "Light and warm, with a dock of glass", &[
            ("shell", "theme", "light"), ("shell", "accent", "F97316"), ("shell", "mode", "1"), ("shell", "corners", "80"), ("shell", "tbcolormode", "2"),
            ("shell", "tbcolor", "FFE7D1"), ("shell", "tbopacity", "62"), ("shell", "barcorners", "85"), ("shell", "notchshape", "1"), ("shell", "hudstyle", "1"), ("files", "surface", "mica"),
        ]),
        th("Plain", "Square, solid, and with the names of apps", &[
            ("shell", "theme", "system"), ("shell", "mode", "2"), ("shell", "iconsleft", "1"), ("shell", "applabels", "1"), ("shell", "corners", "0"),
            ("shell", "glass", "0"), ("shell", "tbstyle", "3"), ("shell", "tbcolormode", "1"), ("shell", "notch", "0"), ("shell", "widgets", "0"),
            ("shell", "alttab", "1"), ("shell", "notifstyle", "1"), ("shell", "hudstyle", "1"), ("shell", "poplook", "1"), ("shell", "kbdlang", "1"), ("shell", "barzoom", "0"), ("files", "surface", "solid"), ("shell", "bardesktop", "1"),
        ]),
        th("Top bar and dock", "Apps below, everything else above", &[
            ("shell", "mode", "3"), ("shell", "barcorners", "70"), ("shell", "notchshape", "1"), ("shell", "tbopacity", "60"),
        ]),
        th("Game", "Dark and small, and out of the way", &[
            ("shell", "theme", "dark"), ("shell", "mode", "1"), ("shell", "small", "1"), ("shell", "barhide", "2"), ("shell", "glass", "0"),
            ("shell", "animpreset", "off"), ("shell", "tbstyle", "3"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "0B0D14"), ("shell", "widgets", "0"),
            ("shell", "notchcompact", "1"), ("shell", "hudstyle", "2"), ("shell", "poplook", "1"), ("files", "surface", "solid"),
        ]),
        th("Midnight", "Dark, calm, and almost solid", &[
            ("shell", "theme", "dark"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "12162E"), ("shell", "tbopacity", "92"), ("shell", "notchopacity", "95"),
        ]),
        th("Paper", "Light, with a classic taskbar", &[
            ("shell", "theme", "light"), ("shell", "mode", "2"), ("shell", "tbcolormode", "1"), ("shell", "tbopacity", "88"),
            ("shell", "notifstyle", "1"), ("shell", "notifpos", "1"), ("shell", "poplook", "1"),
        ]),
        th("Clear glass", "Lets your wallpaper shine through", &[
            ("shell", "theme", "dark"), ("shell", "mode", "0"), ("shell", "tbcolormode", "0"), ("shell", "tbopacity", "35"), ("shell", "notchopacity", "60"),
            ("shell", "animpreset", "quality"), ("files", "surface", "glass"), ("files", "opacity", "80"), ("shell", "hudstyle", "1"),
        ]),
        th("Light on memory", "No glass and no animations, for slower PCs", &[
            ("shell", "theme", "dark"), ("shell", "glass", "0"), ("shell", "animpreset", "off"), ("shell", "tbcolormode", "1"), ("shell", "tbstyle", "3"), ("shell", "poplook", "1"), ("files", "surface", "solid"),
        ]),
        th("Breeze Glass", "Luminous top bar, floating dock, cool slate-blue accents, and crisp glass Explorer", &[
            ("shell", "theme", "light"), ("shell", "accent", "2563EB"), ("shell", "mode", "3"), ("shell", "barcorners", "85"),
            ("shell", "corners", "80"), ("shell", "tbopacity", "56"), ("shell", "notchshape", "0"), ("shell", "notchstyle", "1"),
            ("shell", "notchopacity", "78"), ("shell", "iconframe", "1"), ("files", "surface", "glass"), ("files", "opacity", "86"),
        ]),
        th("Velvet Dusk", "Soft indigo and lavender dark palette with rounded dock and warm tinted notch", &[
            ("shell", "theme", "dark"), ("shell", "accent", "A78BFA"), ("shell", "mode", "1"), ("shell", "barcorners", "90"),
            ("shell", "corners", "85"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "1E1B2E"), ("shell", "tbopacity", "76"),
            ("shell", "notchstyle", "3"), ("shell", "notchopacity", "84"), ("shell", "iconframe", "1"), ("files", "surface", "mica"),
        ]),
        th("Neon Pulse", "High-contrast midnight surface with vivid cyan accents and snappy dock motion", &[
            ("shell", "theme", "dark"), ("shell", "accent", "06B6D4"), ("shell", "mode", "1"), ("shell", "barcorners", "60"),
            ("shell", "corners", "55"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "0B0F1A"), ("shell", "tbopacity", "86"),
            ("shell", "notchstyle", "4"), ("shell", "notchcolor", "0B0F1A"), ("shell", "notchborder", "2"), ("shell", "animpreset", "quality"),
            ("shell", "iconframe", "2"), ("files", "surface", "glass"), ("files", "opacity", "84"),
        ]),
        th("Nordic Mist", "Calm frosted arctic slate palette with balanced taskbar and subtle surfaces", &[
            ("shell", "theme", "dark"), ("shell", "accent", "60A5FA"), ("shell", "mode", "2"), ("shell", "barcorners", "40"),
            ("shell", "corners", "50"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "1F2937"), ("shell", "tbopacity", "84"),
            ("shell", "notchstyle", "0"), ("shell", "notchopacity", "86"), ("shell", "iconframe", "1"), ("files", "surface", "mica"),
        ]),
    ]
}

/// A theme as the small desktop in Settings shows it, without using it.
pub struct Look {
    values: Vec<(&'static str, &'static str, String)>,
    whole: bool,
    back: bool,
    pub name: String,
    pub picture: Option<PathBuf>,
    /// How much it asks of the PC: 0 little, 1 medium, 2 much.
    pub weight: u8,
}

impl Look {
    fn of(t: &Theme, picture: Option<PathBuf>) -> Look {
        let is = |s: &str, k: &str, v: &str, usual: bool| t.values.iter().find(|x| x.0 == s && x.1 == k).map_or(usual, |x| x.2 == v);
        // What is drawn again and again, or keeps pictures in memory. An order of size, nothing that was measured.
        let glass = is("shell", "glass", "1", true) && !is("shell", "tbstyle", "3", false);
        let points = i32::from(glass)
            + if is("shell", "animpreset", "quality", false) { 2 } else { i32::from(!is("shell", "animpreset", "off", false)) }
            + i32::from(is("files", "surface", "glass", false))
            + i32::from(is("shell", "widgets", "1", true))
            + if is("livewall", "on", "1", false) && picture.is_none() { 3 } else { 0 };
        let weight = match points {
            ..=1 => 0,
            2..=4 => 1,
            _ => 2,
        };
        Look { values: t.values.clone(), whole: t.whole, back: t.name == PREVIOUS, name: t.name.clone(), picture, weight }
    }

    fn changes(&self, store: &Store, part: &str) -> bool {
        self.back || store.get("themes", part).as_deref() != Some("0")
    }

    /// What this theme makes of a setting. None = it stays as it is now, Some(None) = its usual value.
    pub fn value(&self, store: &Store, sec: &str, key: &str) -> Option<Option<&str>> {
        let at = whole_look().position(|(s, k)| *s == sec && *k == key)?;
        if !self.changes(store, part_of(sec, key)) {
            return None;
        }
        let v = self.values.iter().find(|x| x.0 == sec && x.1 == key).map(|x| x.2.as_str());
        if v.is_none() && (!self.whole && at >= FIRST_LOOK || HABITS.contains(&key)) {
            return None; // the same rule as `put`
        }
        Some(v)
    }

    pub fn picture(&self, store: &Store) -> Option<&Path> {
        self.picture.as_deref().filter(|_| self.changes(store, "p_background"))
    }
}

static LOOKS: Mutex<Vec<std::sync::Arc<Look>>> = Mutex::new(Vec::new());

/// How theme number `i` looks.
pub fn look(i: usize) -> Option<std::sync::Arc<Look>> {
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).get(i).cloned()
}

/// Would the page of this setting offer `value`?
pub fn fits(all: &[Page], sec: &str, key: &str, value: &str) -> bool {
    if sec == "shell" && matches!(key, "barorder" | "notchpages" | "notchcards") {
        // `bar_plan::read_order` and `notch::chosen` leave out names they do not know.
        return value.len() <= 400 && value.bytes().all(|b| b.is_ascii_lowercase() || b == b',');
    }
    let Some(it) = all.iter().flat_map(|p| &p.items).find(|i| i.sec == sec && i.key == key) else {
        return sec == "shell" && matches!(value, "0" | "1") && crate::bar_plan::PARTS.iter().any(|p| !p.key.is_empty() && p.key == key);
    };
    match &it.kind {
        Kind::Toggle { .. } => matches!(value, "0" | "1"),
        Kind::Choice { opts, .. } => opts.iter().any(|(v, _)| *v == value) || matches!(key, "tbcolor" | "accent" | "notchcolor" | "notchaccent") && value.len() == 6 && value.bytes().all(|b| b.is_ascii_hexdigit()),
        Kind::Slider { min, max, .. } => value.parse::<i32>().is_ok_and(|n| (*min..=*max).contains(&n)),
        _ => false,
    }
}

/// The value a setting has when nobody chose one.
fn usual(all: &[Page], sec: &str, key: &str) -> Option<String> {
    let it = all.iter().flat_map(|p| &p.items).find(|i| i.sec == sec && i.key == key)?;
    Some(match &it.kind {
        Kind::Toggle { def } => u8::from(*def).to_string(),
        Kind::Choice { def, .. } => def.to_string(),
        Kind::Slider { def, .. } => def.to_string(),
        _ => return None,
    })
}

/// The ending that belongs to the content; the name of a file proves nothing.
pub fn picture_kind(b: &[u8]) -> Option<&'static str> {
    if b.len() > MOST_PICTURE {
        None
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else {
        None
    }
}

/// One line, no control characters, not endless.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_string()
}

pub fn write(t: &Theme) -> String {
    let mut o = format!("{FIRST_LINE}\nname = {}\n", clean(&t.name));
    if t.whole {
        o.push_str("whole = 1\n");
    }
    for (s, k, v) in &t.values {
        o.push_str(&format!("{s}.{k} = {v}\n"));
    }
    if let Some(p) = &t.pack {
        o.push_str(&format!("pack = {p}\n"));
    }
    if let Some(w) = &t.widgets {
        o.push_str(&format!("widgets = {}\n", super::win_bg::base64_encode(w.as_bytes())));
    }
    if let Some((_, b)) = &t.picture {
        o.push_str(&format!("picture = {}\n", super::win_bg::base64_encode(b)));
    }
    o
}

/// `None` when it isn't a theme. Lines that don't fit are left out.
pub fn read(text: &str) -> Option<Theme> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next()?.trim() != FIRST_LINE {
        return None;
    }
    let all = pages();
    let mut t = Theme::default();
    for l in lines {
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "name" => t.name = clean(v),
            // Only a pack that is here already.
            "pack" => match crate::themepack::folder_of(&folder(), v) {
                Some(_) => t.pack = Some(v.to_string()),
                None => t.lost_pack = Some(clean(v)).filter(|v| !v.is_empty()),
            },
            "whole" => t.whole = v == "1",
            "widgets" if v.len() <= 90_000 => {
                // Read and written again: only what a layout can say comes through.
                t.widgets = crate::shell::slideshow::base64_decode(v.as_bytes())
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|s| aether_widget_sdk::WidgetBoard::parse_ini(&s).format_ini());
            }
            "picture" if v.len() <= MOST_PICTURE / 3 * 4 + 4 => {
                t.picture = crate::shell::slideshow::base64_decode(v.as_bytes()).and_then(|b| picture_kind(&b).map(|e| (e, b)));
            }
            _ => {
                let known = whole_look().find(|(s, n)| k.strip_prefix(s).and_then(|r| r.strip_prefix('.')) == Some(*n));
                if let Some((s, n)) = known.filter(|(s, n)| fits(&all, s, n, v)) {
                    if !t.values.iter().any(|x| x.0 == *s && x.1 == *n) {
                        t.values.push((s, n, v.to_string()));
                    }
                } else if !k.starts_with('#') {
                    t.unknown += 1;
                }
            }
        }
    }
    Some(t)
}

/// The look as it is now.
pub(super) fn current(store: &Store, name: &str, picture: bool) -> Theme {
    let all = pages();
    let value = |s: &str, k: &str| {
        let v = store.get(s, k).filter(|v| fits(&all, s, k, v));
        // What a theme would leave alone has to be named.
        if v.is_none() && HABITS.contains(&k) { usual(&all, s, k) } else { v }
    };
    let values = whole_look().filter_map(|(s, k)| value(s, k).map(|v| (*s, *k, v))).collect();
    let widgets = std::fs::read_to_string(widgets_file()).ok().map(|s| aether_widget_sdk::WidgetBoard::parse_ini(&s).format_ini());
    let picture = picture.then(super::win_bg::current_picture).flatten().and_then(|p| std::fs::read(p).ok()).and_then(|b| picture_kind(&b).map(|e| (e, b)));
    let pack = store.get("shell", "pack").filter(|p| !p.is_empty());
    Theme { name: name.into(), values, picture, pack, whole: true, widgets, ..Default::default() }
}

/// A file name Windows accepts, made from any text.
pub fn file_name(name: &str) -> String {
    let s: String = clean(name).chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect();
    let s = s.trim_end_matches(['.', ' ']).to_string();
    // CON, NUL and friends are devices, with any ending.
    let stem = s.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "" | "CON" | "PRN" | "AUX" | "NUL") || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"));
    if device { format!("Theme {s}").trim().to_string() } else { s }
}

fn widgets_file() -> PathBuf {
    install_dir().join("widgets.ini")
}

pub fn folder() -> PathBuf {
    install_dir().join("themes")
}

static LIST: Mutex<Vec<(Theme, Option<PathBuf>)>> = Mutex::new(Vec::new());

/// Read the folder again: what comes with AetherRS first, then the user's own. Pictures stay on the disk.
pub fn refresh() {
    let mut own: Vec<(Theme, Option<PathBuf>, Option<PathBuf>)> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        // A plain theme, or the folder of a pack.
        .filter_map(|p| if p.is_dir() { Some(p.join(crate::themepack::LOOK_FILE)).filter(|f| f.is_file()) } else { Some(p).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION))) })
        .take(MOST_THEMES)
        .filter_map(|p| {
            let mut t = load(&p)?;
            t.about = if t.name == PREVIOUS { "Before you chose the last theme" } else if t.pack.is_some() { "With its own icons or pointers" } else if t.picture.is_some() { "With its own wallpaper" } else { "Your theme" }.into();
            let seen = picture_beside(&t, &p);
            t.picture = None;
            Some((t, Some(p), seen))
        })
        .collect();
    own.sort_by_key(|(t, ..)| (t.name != PREVIOUS, t.name.to_lowercase()));
    let mut all: Vec<_> = built_in().into_iter().map(|t| (t, None, None)).collect();
    all.append(&mut own);
    let looks = all.iter().map(|(t, _, seen)| std::sync::Arc::new(Look::of(t, seen.clone()))).collect();
    *LOOKS.lock().unwrap_or_else(|e| e.into_inner()) = looks;
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = all.into_iter().map(|(t, p, _)| (t, p)).collect();
}

/// The wallpaper of a theme as a file of its own, for the preview. Inside a theme file it is text; it is written where
/// it goes when the theme is used.
fn picture_beside(t: &Theme, file: &Path) -> Option<PathBuf> {
    let (ext, b) = t.picture.as_ref()?;
    if t.pack.is_some() && file.file_name().is_some_and(|n| n == crate::themepack::LOOK_FILE) {
        return Some(file.with_file_name(format!("wallpaper.{ext}"))).filter(|p| p.is_file());
    }
    let p = folder().join(format!("{}.{ext}", file_name(&t.name)));
    let same = std::fs::metadata(&p).is_ok_and(|m| m.len() == b.len() as u64);
    (same || std::fs::write(&p, b).is_ok()).then_some(p)
}

fn load(p: &Path) -> Option<Theme> {
    if std::fs::metadata(p).ok()?.len() > (MOST_PICTURE / 3 * 4 + 10_000) as u64 {
        return None;
    }
    let mut t = read(&std::fs::read_to_string(p).ok()?)?;
    let pack = p.file_name().is_some_and(|n| n == crate::themepack::LOOK_FILE).then(|| p.parent()?.file_name()).flatten();
    if let Some(dir) = pack {
        t.pack = Some(dir.to_string_lossy().into_owned());
        t.picture = ["jpg", "png"].iter().find_map(|e| std::fs::read(p.with_file_name(format!("wallpaper.{e}"))).ok()).and_then(|b| picture_kind(&b).map(|e| (e, b)));
    }
    if t.name.is_empty() {
        t.name = clean(&pack.or(p.file_stem())?.to_string_lossy());
    }
    Some(t)
}

/// Rows of the page.
pub fn theme_items() -> Vec<Item> {
    refresh();
    let list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = Vec::new();
    for (i, (th, own)) in list.iter().enumerate() {
        v.push(act(Act::ApplyTheme(i), super::schema::keep(&th.name), super::schema::keep(&th.about)).i('\u{E771}').g(if own.is_some() { "Yours" } else { "Included" }));
    }
    // P1: independent icon pack & pointer pack pickers from installed .aetherpack folders
    let packs = crate::themepack::list_packs(&folder());
    let mut icon_opts: Vec<(&'static str, &'static str)> = vec![("", "Follow theme / Windows default"), ("none", "Windows default")];
    let mut cur_opts: Vec<(&'static str, &'static str)> = vec![("", "Follow theme / Windows default"), ("none", "Windows default")];
    for (name, has_i, has_c) in &packs {
        let s = super::schema::keep(name);
        if *has_i {
            icon_opts.push((s, s));
        }
        if *has_c {
            cur_opts.push((s, s));
        }
    }
    let icon_slice: &'static [(&'static str, &'static str)] = Box::leak(icon_opts.into_boxed_slice());
    let cur_slice: &'static [(&'static str, &'static str)] = Box::leak(cur_opts.into_boxed_slice());
    v.push(
        super::schema::item("shell", "iconpack", "Icon pack", "Use icons from any installed pack independently of your active theme", Kind::Choice { def: "", opts: icon_slice })
            .i('\u{E74C}')
            .g("Icons & pointers"),
    );
    v.push(
        super::schema::item("shell", "cursorpack", "Pointer pack", "Use cursors from any installed pack independently of your active theme", Kind::Choice { def: "", opts: cur_slice })
            .i('\u{E8B0}')
            .g("Icons & pointers"),
    );
    v.push(
        super::schema::item("shell", "iconframe", "Uniform icon frame", "Wraps apps missing from an icon pack inside a cohesive frame", Kind::Choice {
            def: "0",
            opts: &[("0", "Off"), ("1", "Soft squircle"), ("2", "Rounded tile"), ("3", "Circle")],
        })
        .i('\u{E8D7}')
        .g("Icons & pointers"),
    );
    v.push(
        act(Act::ConvertIconTheme, "Convert Linux icon theme (SVG folder)", "Turns a local Freedesktop SVG/PNG icon folder into an installable .aetherpack with author & license notes")
            .i('\u{E8B5}')
            .g("Icons & pointers"),
    );
    for (key, title, what) in PARTS {
        v.push(t("themes", key, title, what, true).i('\u{E73E}').g("What a theme changes"));
    }
    v.push(t("themes", "askbar", "Ask before the taskbar changes its shape", "You choose each time whether your own stays", true).i('\u{E90E}').g("What a theme changes"));
    v.push(act(Act::SaveTheme, "Save my look", "Keeps your colors, taskbar, notch, widgets, and effects as a theme, also to give to others").i('\u{E74E}').g("Save and share"));
    v.push(t("themes", "picture", "Include my wallpaper", "Anyone you give the theme to gets your picture too", false).i('\u{EB9F}').g("Save and share"));
    v.push(act(Act::OpenTheme, "Open a theme file", "You see it here first. A theme can only change the look, nothing else").i('\u{E8E5}').g("Save and share"));
    v.push(act(Act::ThemeFolder, "Themes folder", "Delete or rename your themes here").i('\u{E838}').g("Save and share"));
    v
}

/// Use theme number `i`. The look until now is kept as "Previous look".
pub fn apply_theme(store: &Store, i: usize) -> Result<String, String> {
    let (listed, path) = LIST.lock().unwrap_or_else(|e| e.into_inner()).get(i).cloned().ok_or("This theme no longer exists")?;
    let th = match &path {
        Some(p) => load(p).ok_or("This theme no longer exists")?,
        None => listed,
    };
    if !ask_about_missing(&th) {
        return Ok(String::new());
    }
    // Lost parts may be back.
    let th = match &path {
        Some(p) if th.pack.is_some() || th.lost_pack.is_some() => load(p).unwrap_or(th),
        _ => th,
    };
    // "Previous look" brings everything back, whatever a theme may change.
    let back = th.name == PREVIOUS;
    let Some(keep_shape) = (if back { Some(false) } else { ask_about_shape(store, &th) }) else { return Ok(String::new()) };
    let on = |part: &str| back || !(keep_shape && part == SHAPE) && store.get("themes", part).as_deref() != Some("0");
    let before = current(store, PREVIOUS, th.picture.is_some() && on("p_background"));
    let _ = std::fs::create_dir_all(folder());
    if std::fs::write(folder().join(format!("{PREVIOUS}.{EXTENSION}")), write(&before)).is_err() {
        return Err("The look of now could not be kept, so nothing was changed".into());
    }
    if path.is_some() {
        // Somebody else's look, or an old one: the shell asks whether to keep it, and goes back by itself.
        crate::reg::set_our_dword(TRIAL, 1);
    }
    if !put(store, &th, on) {
        crate::reg::delete_value(crate::reg::OUR_KEY, TRIAL);
        put(store, &before, |_| true);
        return Err(format!("Could not write {}", store.ini.display()));
    }
    Ok(format!("Theme: {}", th.name))
}

/// A theme brings the shape of the taskbar it looks best with. Somebody who arranged their own may keep it: the colors
/// suit every shape. Some(true) = keep it, None = the theme is not used after all.
fn ask_about_shape(store: &Store, th: &Theme) -> Option<bool> {
    if store.get("themes", SHAPE).as_deref() == Some("0") || store.get("themes", "askbar").as_deref() == Some("0") {
        return Some(false); // decided earlier; `SHAPE` says how
    }
    let all = pages();
    let value = |s: &str, k: &str, v: Option<String>| v.or_else(|| usual(&all, s, k)).unwrap_or_default();
    let differs = ["mode", "barpos", "barhide", "bar2", "iconsleft", "baralign", "barorder"].into_iter().any(|k| {
        let new = th.values.iter().find(|x| x.0 == "shell" && x.1 == k).map(|x| x.2.clone());
        (new.is_some() || th.whole) && value("shell", k, new) != value("shell", k, store.get("shell", k))
    });
    if !differs {
        return Some(false);
    }
    let tr = crate::lang::tr;
    let link = |a: &str, b: &str| format!("{}\n{}", tr(a), tr(b));
    let (pressed, always) = crate::to_windows::dialog(
        &tr("Change the shape of the taskbar too?"),
        &tr("This theme has a taskbar of its own. Its colors and everything else are used either way."),
        &[
            (100, link("Use the whole theme", "The taskbar looks as it was meant for this theme")),
            (101, link("Keep the shape of my taskbar", "It stays where it is, with the same things on it")),
        ],
        Some(&tr("Do not ask again")),
    );
    let keep = match pressed {
        100 => false,
        101 => true,
        _ => return None,
    };
    if always {
        store.set("themes", "askbar", Some("0"));
        store.set("themes", SHAPE, Some(if keep { "0" } else { "1" }));
    }
    Some(keep)
}

/// Writes a look, all in one go; the shell reads it once afterwards, so nothing is half changed. `on`: which parts.
pub(super) fn put(store: &Store, th: &Theme, on: impl Fn(&str) -> bool) -> bool {
    let mut ok = true;
    for (i, (s, k)) in whole_look().enumerate() {
        let v = th.values.iter().find(|x| x.0 == *s && x.1 == *k).map(|x| x.2.as_str());
        // Its own picture is to be seen, not a live wallpaper above it.
        let v = if *s == "livewall" && *k == "on" && th.picture.is_some() { Some("0") } else { v };
        let silent = v.is_none() && (!th.whole && i >= FIRST_LOOK || HABITS.contains(k));
        if silent || !on(part_of(s, k)) {
            continue;
        }
        if store.get(s, k).as_deref() != v {
            ok &= store.set(s, k, v);
        }
    }
    if on("p_icons") {
        store.set("shell", "pack", th.pack.as_deref());
    }
    if let Some(w) = th.widgets.as_ref().filter(|_| on("p_desktop")) {
        ok &= std::fs::write(widgets_file(), w).is_ok();
    }
    if on("p_background") {
        use_picture_of(th);
    }
    ok
}

/// Says what a theme needs that is not here, what that changes, and what is used instead. false = do not use it.
fn ask_about_missing(th: &Theme) -> bool {
    let tr = crate::lang::tr;
    let mut lines: Vec<String> = Vec::new();
    let mut repair = None;
    if let Some(p) = &th.lost_pack {
        lines.push(tr("Its icons and pointers are not on this PC ({}). Those of Windows are used.").replace("{}", p));
        repair = Some(p.clone());
    } else if let Some(p) = &th.pack {
        for what in crate::themepack::folder_of(&folder(), p).map(|d| crate::themepack::lost(&d)).unwrap_or_default() {
            lines.push(match what {
                "icons" => tr("Icons of this theme were deleted or are damaged. Those apps show their own icons.").into_owned(),
                "cursors" => tr("Pointers of this theme were deleted or are damaged. The pointers of Windows are used.").into_owned(),
                _ => tr("The wallpaper of this theme was deleted. Your wallpaper stays.").into_owned(),
            });
            repair = Some(p.clone());
        }
    }
    if th.unknown > 0 {
        lines.push(tr("Settings this version of AetherRS does not know: {}. They are left out; an update may bring them.").replace("{}", &th.unknown.to_string()));
    }
    if lines.is_empty() {
        return true;
    }
    let source_url = repair
        .as_ref()
        .and_then(|p| crate::themepack::folder_of(&folder(), p))
        .and_then(|d| crate::themepack::read_source_url(&d));
    let kept = repair.as_ref().filter(|p| kept_pack(p).is_file()).cloned();
    let mut buttons = Vec::new();
    if kept.is_some() {
        buttons.push((100, tr("Restore missing assets").into_owned()));
    }
    buttons.push((102, tr("Download / Import again").into_owned()));
    buttons.push((101, tr("Apply with fallback").into_owned()));
    let more = if kept.is_none() && th.unknown == 0 {
        format!("\n\n{}", tr("Other theme settings will stay intact. You can re-import the .aetherpack file at any time."))
    } else {
        String::new()
    };
    let title = tr("A part of {} is missing").replace("{}", &th.name);
    match crate::to_windows::dialog(&title, &format!("{}{more}", lines.join("\n\n")), &buttons, None).0 {
        101 => true,
        100 => {
            let p = kept.unwrap_or_default();
            let back = std::fs::read(kept_pack(&p)).ok().and_then(|b| crate::themepack::read(&b).ok());
            back.is_some_and(|b| crate::themepack::install(&b, &folder().join(&p)).is_ok())
        }
        102 => {
            if let Some(url) = source_url {
                let _ = super::proc_ctrl::run_action(Act::LaunchTarget(super::schema::keep(&url)));
                false
            } else {
                open_theme().ok().flatten().is_some()
            }
        }
        _ => false,
    }
}

/// The file a pack came from, kept so that lost parts can be brought back.
fn kept_pack(name: &str) -> PathBuf {
    folder().join(".packs").join(format!("{}.{}", file_name(name), crate::themepack::EXTENSION))
}

/// Names of all themes, for choosing one for the day and one for the night. Only their first lines are read.
pub fn names() -> Vec<String> {
    use std::io::Read;
    let mut v: Vec<String> = built_in().into_iter().map(|t| t.name).collect();
    for e in std::fs::read_dir(folder()).into_iter().flatten().flatten().take(MOST_THEMES) {
        let p = e.path();
        let f = if p.is_dir() { p.join(crate::themepack::LOOK_FILE) } else { p.clone() };
        if !p.is_dir() && !p.extension().is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION)) {
            continue;
        }
        let mut b = Vec::new();
        if std::fs::File::open(&f).and_then(|f| f.take(400).read_to_end(&mut b)).is_err() {
            continue;
        }
        let head = String::from_utf8_lossy(&b).into_owned();
        let named = head.lines().skip(1).find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == "name").map(|(_, v)| clean(v)));
        let name = named.filter(|n| !n.is_empty()).or_else(|| p.file_stem().map(|s| clean(&s.to_string_lossy())));
        if let Some(n) = name.filter(|n| n != PREVIOUS && !v.contains(n)) {
            v.push(n);
        }
    }
    v
}

/// The names as choices. Asked with every page, so the folder is only read again when it changed.
pub fn name_opts() -> &'static [(&'static str, &'static str)] {
    type Kept = (Option<std::time::SystemTime>, &'static [(&'static str, &'static str)]);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let at = std::fs::metadata(folder()).and_then(|m| m.modified()).ok();
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = k.filter(|(t, _)| *t == at) {
        return v;
    }
    let v: Vec<_> = names().iter().map(|n| super::schema::keep(n)).map(|n| (n, n)).collect();
    let v: &'static [(&str, &str)] = Box::leak(v.into_boxed_slice());
    *k = Some((at, v));
    v
}

/// Use a theme by its name, without a question: chosen for the day or the night. Nothing is asked and "Previous look"
/// stays what it was.
pub fn use_named(store: &Store, name: &str) -> bool {
    refresh();
    let found = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(t, _)| t.name == name).cloned();
    let Some((listed, path)) = found else { return false };
    let Some(th) = path.map_or(Some(listed), |p| load(&p)) else { return false };
    put(store, &th, |part| store.get("themes", part).as_deref() != Some("0"))
}

/// Use theme number `i` as a whole and without a question: while AetherRS is set up nothing is arranged yet, and
/// "Undo everything" brings back what was.
pub fn use_whole(store: &Store, i: usize) -> Result<String, String> {
    let gone = "This theme no longer exists";
    let (listed, path) = LIST.lock().unwrap_or_else(|e| e.into_inner()).get(i).cloned().ok_or(gone)?;
    let th = path.map_or(Some(listed), |p| load(&p)).ok_or(gone)?;
    if put(store, &th, |_| true) { Ok(format!("Theme: {}", th.name)) } else { Err(format!("Could not write {}", store.ini.display())) }
}

/// The colors of a theme that comes with AetherRS on top of another look: for a workspace that shall feel different, with
/// the taskbar and widgets where they were.
pub(super) fn take_colors(th: &mut Theme, from: &str) {
    let Some(t) = built_in().into_iter().find(|t| t.name == from) else { return };
    let color = |s: &str, k: &str| matches!(part_of(s, k), "p_colors" | "p_barlook");
    th.values.retain(|v| !color(v.0, v.1));
    th.values.extend(t.values.into_iter().filter(|v| color(v.0, v.1)));
}

/// Set while a look is being tried. When the shell finds it at its start, the trial never ended: it goes back.
pub const TRIAL: &str = "LookTrial";

/// The look before the last theme, exactly as it was.
pub fn go_back(store: &Store) -> bool {
    let Some(th) = load(&folder().join(format!("{PREVIOUS}.{EXTENSION}"))) else { return false };
    put(store, &th, |_| true)
}

fn use_picture_of(th: &Theme) {
    if let Some((ext, b)) = &th.picture {
        let p = folder().join(format!("{}.{ext}", file_name(&th.name)));
        if std::fs::write(&p, b).is_ok() {
            super::win_bg::use_picture(&p.to_string_lossy());
        }
    }
}

pub fn save_theme(store: &Store) -> Result<String, String> {
    let _ = std::fs::create_dir_all(folder());
    // With icons or pointers of its own the look is a pack: everything in one file, also for others.
    let pack = store.get("shell", "pack").and_then(|n| crate::themepack::folder_of(&folder(), n.trim()));
    let Some(p) = super::win_bg::theme_dialog(true, pack.is_some(), &folder()) else { return Ok(String::new()) };
    let name = clean(&p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let mut th = current(store, &name, store.get("themes", "picture").as_deref() == Some("1"));
    let failed = |_| "The theme could not be saved there".to_string();
    let Some(from) = pack else {
        std::fs::write(&p, write(&th)).map_err(failed)?;
        return Ok(format!("Theme saved: {name}"));
    };
    let picture = th.picture.take();
    th.pack = None; // the pack is this file itself
    let file = crate::themepack::write(&write(&th), &from, picture.as_ref().map(|(e, b)| (*e, b.as_slice()))).map_err(failed)?;
    std::fs::write(&p, &file).map_err(failed)?;
    // Beside the other themes too, as if it had been opened.
    let read = crate::themepack::read(&file)?;
    let own = file_name(&name);
    crate::themepack::install(&read, &folder().join(&own)).map_err(failed)?;
    let _ = std::fs::create_dir_all(folder().join(".packs"));
    let _ = std::fs::write(kept_pack(&own), &file);
    Ok(format!("Theme saved with its icons and pointers: {name}"))
}

/// Check a pack and put it beside the other themes.
fn open_pack(p: &Path) -> Result<Option<(String, usize)>, String> {
    if std::fs::metadata(p).map_or(true, |m| m.len() > 90 << 20) {
        return Err("This theme is too large".into());
    }
    let pack = crate::themepack::read(&std::fs::read(p).map_err(|_| "The file could not be read")?)?;
    let look = read(&pack.look).ok_or("This file is not an AetherRS theme")?;
    let name = file_name(if look.name.is_empty() { p.file_stem().and_then(|s| s.to_str()).unwrap_or("Theme") } else { &look.name });
    let to = folder().join(&name);
    let _ = std::fs::create_dir_all(folder().join(".packs"));
    let _ = std::fs::copy(p, kept_pack(&name));
    crate::themepack::install(&pack, &to).map_err(|_| "The theme could not be saved there".to_string())?;
    refresh();
    let at = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().position(|(_, x)| x.as_deref() == Some(&to.join(crate::themepack::LOOK_FILE)));
    let said = if pack.left_out == 0 { ADDED.into() } else { format!("Files that were left out: {}", pack.left_out) };
    Ok(Some((said, at.ok_or("This theme no longer exists")?)))
}

const ADDED: &str = "Added. Look at it, then choose Use";

/// P2: Ask user for a local Linux SVG/PNG icon theme folder, convert it into `.aetherpack`, and install it.
pub fn convert_icon_theme_dialog(owner: windows::Win32::Foundation::HWND) -> Result<String, String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    // SAFETY: standard COM IFileOpenDialog folder picker.
    let picked = unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(|_| "Could not open folder picker")?;
        if let Ok(opts) = dlg.GetOptions() {
            let _ = dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        }
        if dlg.Show(Some(owner)).is_err() {
            return Ok(String::new());
        }
        let item = dlg.GetResult().map_err(|_| "No folder selected")?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(|_| "Invalid folder path")?;
        let path = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0 as *const _));
        PathBuf::from(path)
    };
    if !picked.is_dir() {
        return Ok(String::new());
    }
    let stem = file_name(picked.file_name().and_then(|s| s.to_str()).unwrap_or("ConvertedIcons"));
    let _ = std::fs::create_dir_all(folder().join(".packs"));
    let pack_out = kept_pack(&stem);
    let rep = crate::icon_convert::convert_linux_icon_theme(&picked, &pack_out, None, None)?;
    let _ = open_pack(&pack_out)?;
    Ok(format!(
        "Converted '{}' ({} icons: {} SVG, {} PNG) — Author: {}, License: {}",
        rep.name, rep.icons_converted, rep.svg_rendered, rep.png_copied, rep.creator, rep.license
    ))
}

/// Copies a theme file to the others; it is looked at before it is used. The message, and its number in the list.
pub fn open_theme() -> Result<Option<(String, usize)>, String> {
    let _ = std::fs::create_dir_all(folder());
    let Some(p) = super::win_bg::theme_dialog(false, false, &folder()) else { return Ok(None) };
    if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(crate::themepack::EXTENSION)) {
        return open_pack(&p);
    }
    let th = load(&p).ok_or("This file is not an AetherRS theme")?;
    let to = folder().join(format!("{}.{EXTENSION}", file_name(&th.name)));
    if to != p {
        std::fs::write(&to, write(&th)).map_err(|_| "The theme could not be saved there".to_string())?;
    }
    refresh();
    let at = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().position(|(_, x)| x.as_deref() == Some(&to));
    Ok(Some((ADDED.into(), at.ok_or("This theme no longer exists")?)))
}
