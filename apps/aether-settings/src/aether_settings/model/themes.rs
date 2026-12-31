//! Settings > Themes: the whole look of AetherRS as one file that can be kept, switched, and given to others.
//!
//! A theme only holds appearance settings, and optionally a picture for the desktop. Opening somebody else's file is
//! safe: a line counts only when it names a setting from `LOOK` with a value that setting really has. Everything else is
//! ignored, so a theme can never start a program, name a file, or change how Windows works.

use aether_core::uia::Role;
use aether_core::few::SortFew;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::aether_settings::model::store::{install_dir, Store};
use crate::aether_settings::model::kinds::{act, Act, Item, Kind, Page, t};
use crate::aether_settings::model::pages::sidebar::pages;

/// Everything a theme may set.
pub const LOOK: &[(&str, &str)] = &[
    ("shell", "theme"),
    ("shell", "accent"),
    ("shell", "glass"),
    ("shell", "glasslight"),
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
    ("shell", "sounds"),
    ("shell", "barstart"),
    ("shell", "notchwidth"),
    ("shell", "notchheight"),
    ("shell", "notchalign"),
    ("shell", "notchpad"),
    ("shell", "notchgap"),
    ("shell", "notchborder"),
    ("shell", "notchshadow"),
    ("shell", "notchanim"),
    ("shell", "topgap"),
    ("shell", "dockside"),
    ("shell", "topgroups"),
];

/// Also part of a look, but without a row of their own in Settings: they are changed on the taskbar, in the notch, or via pickers.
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
    ("shell", "bardesks"),
    ("shell", "bartitle"),
    ("shell", "kbdlang"),
    ("shell", "iconpack"),
    ("shell", "cursorpack"),
    ("shell", "iconframe"),
    ("shell", "uifont"),
    ("shell", "uifontscale"),
    ("shell", "digits"),
    ("shell", "splashstyle"),
    ("shell", "notchcurve"),
    ("shell", "notchthick"),
    ("shell", "notchtop"),
    ("shell", "notchfont"),
    ("shell", "notchicons"),
];

/// How many settings a theme had before 0.7: older files say nothing about the rest, so it stays as it is.
const FIRST_LOOK: usize = 24;

/// Habits rather than looks. A theme that does not name them leaves them alone.
const HABITS: &[&str] = &["clockfmt", "clockdate", "clocksec", "allscreens", "on", "what", "barstart"];

/// Is this left as it is by a theme that does not name it?
fn only_named(key: &str) -> bool {
    HABITS.contains(&key) || aether_schema::bar_fields::field(key).is_some_and(|f| f.of_part())
}

fn whole_look() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    /// With what a dock style decides and how each part of the taskbar is drawn, so a saved look keeps that too.
    static WHOLE: std::sync::LazyLock<Vec<(&str, &str)>> = std::sync::LazyLock::new(|| {
        let mut all: Vec<_> = LOOK.iter().chain(MORE_LOOK).copied().collect();
        for f in aether_schema::bar_fields::FIELDS.iter().filter(|f| f.style || f.of_part()) {
            if !all.contains(&("shell", f.key)) {
                all.push(("shell", f.key));
            }
        }
        all
    });
    WHOLE.iter()
}

/// The independent personalization categories that compose a Global Theme (O3/O4).
pub const PARTS: &[(&str, &str, &str)] = &[
    ("p_icons", "Icon Theme", "App, system, folder, and file icons (reversible presentation layer)"),
    ("p_cursors", "Cursor Theme", "Pointer styles across cursor states"),
    ("p_colors", "Color Scheme", "Dark or light mode, accent color, surfaces, borders, and File Explorer colors"),
    ("p_background", "Wallpaper Theme", "Desktop wallpaper, slideshow, and live wallpaper"),
    (SHAPE, "Desktop & Shell Style", "Taskbar shape and colors, dock/top bar, notifications, and Alt+Tab"),
    (NOTCH, "Notch", "Whether it is shown, its shape, size, and colors. Never its pages, or a notch you changed yourself"),
    ("p_desktop", "Widget Theme & Layout", "Desktop widgets, layout, and window tiling gaps"),
    ("p_typography", "Font & Typography Theme", "UI font family and scale for AetherRS surfaces"),
    ("p_sounds", "Sound Theme", "Notification and interaction audio feedback"),
    ("p_animations", "Animation & Effects Theme", "Glass blur, corner radius, motion presets, and reduced-motion"),
    ("p_splash", "Splash & Startup Theme", "AetherRS startup transition and loading screen"),
];

/// The part of a theme most people have made their own already.
const SHAPE: &str = "p_bar";
const NOTCH: &str = "p_notch";

/// What themes said about the notch before 0.8: its pages and cards, and what it does. That is the user's alone.
fn no_longer(line: &str) -> bool {
    let k = line.strip_prefix("shell.").unwrap_or_default();
    k.starts_with("npage_") || k.starts_with("ncard_")
        || matches!(k, "notchalways" | "notchhud" | "notchnote" | "notchpages" | "notchcards" | "notchmain")
}

/// Whether a theme may change this part when nobody is asked.
fn wants(store: &Store, part: &str) -> bool {
    let own = part == NOTCH && store.get("shell", aether_schema::notch_look::OWN).as_deref() == Some("1");
    !own && store.get("themes", part).as_deref() != Some("0")
}

pub fn part_of(sec: &str, key: &str) -> &'static str {
    match (sec, key) {
        ("shell", k) if k.starts_with("notch") => NOTCH,
        ("livewall", _) => "p_background",
        ("windows", _) | (_, "widgets") => "p_desktop",
        (_, "iconpack" | "iconframe") => "p_icons",
        (_, "cursorpack") => "p_cursors",
        (_, "uifont" | "uifontscale") => "p_typography",
        (_, "sounds") => "p_sounds",
        (_, "splashstyle") => "p_splash",
        (_, "glass" | "glasslight" | "animpreset" | "corners" | "barcorners" | "alttabanim") => "p_animations",
        (_, k) if k.starts_with("barzoom") => "p_animations",
        ("files", _) | (_, "theme" | "accent" | "tbcolormode" | "tbcolor" | "tbopacity") => "p_colors",
        _ => SHAPE,
    }
}

/// True when `th` explicitly includes settings/assets belonging to category `part_key`.
pub fn theme_includes_part(th: &Theme, part_key: &str) -> bool {
    match part_key {
        "p_background" => th.picture.is_some() || th.values.iter().any(|(s, k, _)| part_of(s, k) == "p_background"),
        "p_desktop" => th.widgets.is_some() || th.values.iter().any(|(s, k, _)| part_of(s, k) == "p_desktop"),
        // A whole look also takes away the icons, the frame and the pointers of the theme before it.
        "p_icons" => th.whole || th.pack.is_some() || th.values.iter().any(|(s, k, _)| part_of(s, k) == "p_icons"),
        "p_cursors" => th.whole || th.pack.is_some() || th.values.iter().any(|(s, k, _)| part_of(s, k) == "p_cursors"),
        _ => th.whole || th.values.iter().any(|(s, k, _)| part_of(s, k) == part_key),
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
    /// The notch in it is one the user changed. Only for looks that are kept to go back to, never for others.
    pub own: bool,
    /// The pack it wants, when that is not here, and the lines this version does not know.
    pub lost_pack: Option<String>,
    pub unknown: usize,
}

/// The looks that come with AetherRS: the desktops of `aether_schema::presets`, and others that leave the widgets alone.
/// A setting that isn't listed gets its usual value, so nothing of one look is left in the next.
fn built_in() -> Vec<Theme> {
    use aether_schema::{bar_fields, presets::PRESETS};
    let th = |name: &str, about: &str, v: &[(&'static str, &'static str, &str)]| {
        let mut values: Vec<_> = v.iter().map(|(s, k, v)| (*s, *k, v.to_string())).collect();
        for f in bar_fields::FIELDS.iter().filter(|f| f.of_part() && !v.iter().any(|x| x.1 == f.key)) {
            values.push(("shell", f.key, f.write(f.usual)));
        }
        Theme { name: name.into(), about: about.into(), values, whole: true, ..Default::default() }
    };
    let battery = super::power::has_battery();
    let mut all: Vec<_> = PRESETS.iter().map(|p| Theme { widgets: Some(p.board(battery)), ..th(p.name, p.about, p.values) }).collect();
    all.extend([
        th("Aether Glass", "Signature AetherRS look — balanced floating dock, smooth glass, and adaptive notch", &[
            ("shell", "theme", "system"), ("shell", "mode", "1"), ("shell", "barcorners", "75"),
            ("shell", "corners", "75"), ("shell", "tbopacity", "72"), ("shell", "notchshape", "0"),
            ("shell", "notchstyle", "0"), ("shell", "barzoom", "2"), ("files", "surface", "mica"),
        ]),
        th("Midnight Obsidian", "Deep high-contrast dark surfaces with indigo accents and floating dock", &[
            ("shell", "theme", "dark"), ("shell", "accent", "818CF8"), ("shell", "mode", "1"),
            ("shell", "barcorners", "85"), ("shell", "corners", "80"), ("shell", "tbcolormode", "2"),
            ("shell", "tbcolor", "111424"), ("shell", "tbopacity", "86"), ("shell", "notchstyle", "3"),
            ("shell", "notchopacity", "88"), ("shell", "barzoom", "1"), ("files", "surface", "mica"),
        ]),
        th("Familiar Classic", "Classic bottom taskbar without notch — crisp, fast, and instantly familiar", &[
            ("shell", "theme", "system"), ("shell", "mode", "2"), ("shell", "barpos", "0"),
            ("shell", "iconsleft", "0"), ("shell", "tbopacity", "84"), ("shell", "corners", "60"),
            ("shell", "notch", "0"), ("shell", "widgets", "0"), ("shell", "alttab", "0"),
            ("shell", "notifstyle", "1"), ("shell", "hudstyle", "1"), ("shell", "kbdlang", "1"),
            ("shell", "barzoom", "0"), ("files", "surface", "mica"), ("shell", "bardesktop", "1"),
        ]),
        th("Nordic Calm", "Frosted arctic slate palette with cool sky accents for long focus sessions", &[
            ("shell", "theme", "dark"), ("shell", "accent", "60A5FA"), ("shell", "mode", "2"),
            ("shell", "barcorners", "45"), ("shell", "corners", "55"), ("shell", "tbcolormode", "2"),
            ("shell", "tbcolor", "1E293B"), ("shell", "tbopacity", "84"), ("shell", "notchshape", "0"),
            ("shell", "notchstyle", "0"), ("shell", "notchopacity", "86"), ("shell", "iconframe", "1"),
            ("files", "surface", "mica"),
        ]),
    ]);
    all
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
        self.back || wants(store, part)
    }

    /// What this theme makes of a setting. None = it stays as it is now, Some(None) = its usual value.
    pub fn value(&self, store: &Store, sec: &str, key: &str) -> Option<Option<&str>> {
        let at = whole_look().position(|(s, k)| *s == sec && *k == key)?;
        if !self.changes(store, part_of(sec, key)) {
            return None;
        }
        let v = self.values.iter().find(|x| x.0 == sec && x.1 == key).map(|x| x.2.as_str());
        if v.is_none() && (!self.whole && at >= FIRST_LOOK || only_named(key)) {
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
    if sec == "shell" && key == "barorder" {
        // `bar_plan::read_order` leaves out names it does not know.
        return value.len() <= 400 && value.bytes().all(|b| b.is_ascii_lowercase() || b == b',');
    }
    let Some(it) = all.iter().flat_map(|p| &p.items).find(|i| i.sec == sec && i.key == key) else {
        if let Some(f) = aether_schema::bar_fields::field(key).filter(|f| sec == "shell" && (f.style || f.of_part() || key == "digits")) {
            return f.write(f.read(value)) == value;
        }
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
    let Some(it) = all.iter().flat_map(|p| &p.items).find(|i| i.sec == sec && i.key == key) else {
        return aether_schema::bar_fields::field(key).filter(|_| sec == "shell").map(|f| f.write(f.usual));
    };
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

/// The shapes of the notch have the names of 0.8 (`notch_look::shape_before_0_8`).
const NEW_SHAPES: &str = "#shapes = 2\n";

pub fn write(t: &Theme) -> String {
    let mut o = format!("{FIRST_LINE}\nname = {}\n", clean(&t.name));
    // Lines with # are passed over by versions that don't know them.
    o.push_str(NEW_SHAPES);
    if t.whole {
        o.push_str("whole = 1\n");
    }
    if t.own {
        o.push_str("#own = 1\n");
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
    let (mut old, mut shape) = (true, None);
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
            "#shapes" => old = false,
            "#own" => t.own = v == "1",
            "shell.notchshape" => shape = shape.or(Some(v)),
            "widgets" if v.len() <= 90_000 => {
                // Read and written again: only what a layout can say comes through.
                t.widgets = aether_core::base64::decode(v).ok()
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|s| aether_widget_sdk::WidgetBoard::parse_ini(&s).format_ini());
            }
            "picture" if v.len() <= MOST_PICTURE / 3 * 4 + 4 => {
                t.picture = aether_core::base64::decode(v).ok().and_then(|b| picture_kind(&b).map(|e| (e, b)));
            }
            _ => {
                let known = whole_look().find(|(s, n)| k.strip_prefix(s).and_then(|r| r.strip_prefix('.')) == Some(*n));
                if let Some((s, n)) = known.filter(|(s, n)| fits(&all, s, n, v)) {
                    if !t.values.iter().any(|x| x.0 == *s && x.1 == *n) {
                        t.values.push((s, n, v.to_string()));
                    }
                } else if !k.starts_with('#') && !no_longer(k) {
                    t.unknown += 1;
                }
            }
        }
    }
    if let Some(v) = shape {
        let in_bar = t.values.iter().any(|x| x.1 == "mode" && x.2 == "3");
        let new = aether_schema::notch_look::shape_before_0_8(v, in_bar).filter(|_| old || v == "2");
        if let Some((_, false)) = new {
            t.values.push(("shell", "notchcurve", "0".into()));
        }
        let v = new.map_or(v, |n| n.0);
        if fits(&all, "shell", "notchshape", v) {
            t.values.push(("shell", "notchshape", v.into()));
        } else {
            t.unknown += 1;
        }
    }
    Some(t)
}

/// The look as it is now.
pub(crate) fn current(store: &Store, name: &str, picture: bool) -> Theme {
    let all = pages();
    let value = |s: &str, k: &str| {
        let v = store.get(s, k).filter(|v| fits(&all, s, k, v));
        // What a theme would leave alone has to be named.
        if v.is_none() && only_named(k) { usual(&all, s, k) } else { v }
    };
    let values = whole_look().filter_map(|(s, k)| value(s, k).map(|v| (*s, *k, v))).collect();
    let widgets = match std::fs::read_to_string(widgets_file()) {
        Ok(s) => Some(aether_widget_sdk::WidgetBoard::parse_ini(&s).format_ini()),
        // Nobody arranged any yet: going back to this look has to say so, or those of the next one would stay.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(_) => None,
    };
    let picture = picture.then(super::win_bg::current_picture).flatten().and_then(|p| std::fs::read(p).ok()).and_then(|b| picture_kind(&b).map(|e| (e, b)));
    let pack = store.get("shell", "pack").filter(|p| !p.is_empty());
    let own = store.get("shell", aether_schema::notch_look::OWN).as_deref() == Some("1");
    Theme { name: name.into(), values, picture, pack, whole: true, widgets, own, ..Default::default() }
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
    own.sort_few_by_key(|(t, ..)| (t.name != PREVIOUS, t.name.to_lowercase()));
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
        v.push(act(Act::ApplyTheme(i), crate::aether_settings::model::kinds::keep(&th.name), crate::aether_settings::model::kinds::keep(&th.about)).i('\u{E771}').g(if own.is_some() { "Yours" } else { "Included" }));
    }
    // P1: independent icon pack & pointer pack pickers from installed .aetherpack folders
    let packs = crate::themepack::list_packs(&folder());
    let mut icon_opts: Vec<(&'static str, &'static str)> = vec![("", "Follow theme / Windows default"), ("none", "Windows default")];
    let mut cur_opts: Vec<(&'static str, &'static str)> = vec![("", "Follow theme / Windows default"), ("none", "Windows default")];
    for (name, has_i, has_c) in &packs {
        let s = crate::aether_settings::model::kinds::keep(name);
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
        crate::aether_settings::model::kinds::item("shell", "iconpack", "Icon pack", "Use icons from any installed pack independently of your active theme", Kind::Choice { def: "", opts: icon_slice })
            .i('\u{E74C}')
            .g("Icons & pointers"),
    );
    v.push(
        crate::aether_settings::model::kinds::item("shell", "cursorpack", "Pointer pack", "Use cursors from any installed pack independently of your active theme", Kind::Choice { def: "", opts: cur_slice })
            .i('\u{E8B0}')
            .g("Icons & pointers"),
    );
    v.push(
        crate::aether_settings::model::kinds::item("shell", "iconframe", "Uniform icon frame", "Wraps apps missing from an icon pack inside a cohesive frame", Kind::Choice {
            def: "0",
            opts: &[("0", "Off"), ("1", "Soft squircle"), ("2", "Rounded tile"), ("3", "Circle")],
        })
        .i('\u{E8D7}')
        .g("Icons & pointers"),
    );
    if super::program_icon::count() > 0 {
        v.push(
            act(Act::ExportOwnIcons, "Save your own icons as a pack", "The icons you chose with \"Change icon\" in the menu of a program, in one file")
                .i('\u{E74E}')
                .g("Icons & pointers"),
        );
    }
    v.push(
        act(Act::ConvertIconTheme, "Convert Linux icon theme (SVG folder)", "Turns a local Freedesktop SVG/PNG icon folder into an installable .aetherpack with author & license notes")
            .i('\u{E8B5}')
            .g("Icons & pointers"),
    );
    v.push(
        crate::aether_settings::model::kinds::item("shell", "uifont", "UI font (AetherRS apps)", "Typography for AetherRS panels and surfaces without modifying Windows system fonts", Kind::Choice {
            def: "",
            opts: &[("", "Segoe UI Variable (Default)"), ("Segoe UI", "Segoe UI"), ("Calibri", "Calibri"), ("Consolas", "Consolas (Monospace)")],
        })
        .i('\u{E8D2}')
        .g("Typography & startup"),
    );
    v.push(
        crate::aether_settings::model::kinds::item("shell", "splashstyle", "Startup & splash appearance", "AetherRS desktop initialization transition (never modifies Windows boot/login)", Kind::Choice {
            def: "calm",
            opts: &[("calm", "Calm fade"), ("minimal", "Minimal"), ("off", "Instant (Reduced motion)")],
        })
        .i('\u{E7E8}')
        .g("Typography & startup"),
    );
    for (key, title, what) in PARTS {
        v.push(t("themes", key, title, what, true).i('\u{E73E}').g("What a Global Theme changes"));
    }
    v.push(t("themes", "askbar", "Ask which components to apply before changing a Global Theme", "Shows per-category checkboxes so your individual overrides stay safe", true).i('\u{E90E}').g("What a Global Theme changes"));
    v.push(act(Act::Parity("open_aether_store"), "Get more themes in AetherRS Store (Preview)", "Open AetherRS Store to discover global themes, icon packs, cursor themes, and widgets").i('\u{E719}').g("Presets & backup"));
    v.push(act(Act::SaveTheme, "Save current look as Preset", "Saves your complete personalization configuration as a reusable preset").i('\u{E74E}').g("Presets & backup"));
    v.push(act(Act::DuplicateThemePreset, "Duplicate saved preset", "Create a copy of any saved theme preset to tweak safely").i('\u{E8C8}').g("Presets & backup"));
    v.push(act(Act::DeleteThemePreset, "Delete saved preset", "Remove a custom saved theme or preset without touching built-in themes").i('\u{E74D}').g("Presets & backup"));
    v.push(act(Act::ExportThemePreset, "Export preset to Desktop", "Exports your active personalization preset as a shareable .aethertheme file").i('\u{EDE1}').g("Presets & backup"));
    v.push(t("themes", "picture", "Include my wallpaper in presets", "Embeds your desktop picture inside saved or exported presets", false).i('\u{EB9F}').g("Presets & backup"));
    v.push(act(Act::OpenTheme, "Import theme or preset file", "Preview a .aethertheme or .aetherpack file before applying").i('\u{E8E5}').g("Presets & backup"));
    v.push(act(Act::RestorePrevTheme, "Restore previous look", "Rolls back to the configuration automatically saved before your last theme change").i('\u{E7A7}').g("Presets & backup"));
    v.push(act(Act::ResetThemeDefault, "Reset personalization to default", "Restores all AetherRS personalization categories to clean defaults (saves backup first)").i('\u{E777}').g("Presets & backup"));
    v.push(act(Act::ThemeFolder, "Manage presets & themes folder", "Rename, duplicate, or delete saved themes and presets").i('\u{E838}').g("Presets & backup"));
    v
}

/// Interactive per-component Global Theme confirmation modal (modern borderless glass UI matching AetherRS Store).
/// Lets the user choose which of the personalization categories to apply without overwriting unchecked overrides.
fn confirm_global_theme_dialog(store: &Store, th: &Theme) -> Option<std::collections::HashSet<&'static str>> {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use crate::canvas::{accent, tint, Canvas, Color, Font, Rect as CR};
    use crate::wide::{pcw, to_wide_z};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, VK_ESCAPE, VK_RETURN};
    use windows::Win32::UI::WindowsAndMessaging::*;

    if store.get("themes", "askbar").as_deref() == Some("0") {
        let chosen: HashSet<&'static str> = PARTS
            .iter()
            .filter(|(k, _, _)| wants(store, k))
            .map(|(k, _, _)| *k)
            .collect();
        return Some(chosen);
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Hit {
        Close,
        Check(usize),
        SelectAll,
        ColorsOnly,
        SelectNone,
        Cancel,
        Apply,
    }

    struct DlgState {
        name: String,
        about: String,
        is_light_theme: bool,
        swatches: [Color; 4],
        done: bool,
        accepted: bool,
        checks: [bool; PARTS.len()],
        included: [bool; PARTS.len()],
        labels: [String; PARTS.len()],
        hover: Option<Hit>,
        hits: Vec<(CR, Hit)>,
        dark: bool,
        scale: f32,
    }

    thread_local! {
        static DLG: RefCell<Option<DlgState>> = const { RefCell::new(None) };
    }

    fn in_rect(r: CR, x: f32, y: f32) -> bool {
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }

    fn parse_hex_color(s: &str) -> Option<Color> {
        let clean = s.trim().trim_start_matches('#');
        if clean.len() == 6 {
            let v = u32::from_str_radix(clean, 16).ok()?;
            return Some(Color {
                r: ((v >> 16) & 0xFF) as f32 / 255.0,
                g: ((v >> 8) & 0xFF) as f32 / 255.0,
                b: (v & 0xFF) as f32 / 255.0,
                a: 1.0,
            });
        }
        None
    }

    fn paint_dlg(h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let mut rc = RECT::default();
        let dc = unsafe { BeginPaint(h, &mut ps) };
        let _ = unsafe { GetClientRect(h, &mut rc) };
        let (pw, ph) = ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1));

        DLG.with(|cell| {
            let mut g = cell.borrow_mut();
            let Some(st) = g.as_mut() else { return };
            let k = st.scale.max(0.5);
            let (w, ht) = (pw as f32 / k, ph as f32 / k);
            let Some(c) = Canvas::new(pw, ph, k) else { return };

            let dark = st.dark;
            c.backdrop(dark);
            let acc = accent(dark);
            let on_acc = if 0.299 * acc.r + 0.587 * acc.g + 0.114 * acc.b > 0.60 {
                Color { r: 0.07, g: 0.08, b: 0.11, a: 1.0 }
            } else {
                Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
            };
            let ink = |a: f32| {
                if dark {
                    Color { r: 1.0, g: 1.0, b: 1.0, a }
                } else {
                    Color { r: 0.08, g: 0.09, b: 0.13, a }
                }
            };
            let card = tint(dark, 0.055);
            let card_hov = tint(dark, 0.095);
            let card_sel = Color {
                r: card.r * 0.80 + acc.r * 0.20,
                g: card.g * 0.80 + acc.g * 0.20,
                b: card.b * 0.80 + acc.b * 0.20,
                a: 1.0,
            };
            let border = ink(if dark { 0.12 } else { 0.11 });

            // Subtle outer frame stroke
            c.stroke(CR { left: 0.5, top: 0.5, right: w - 0.5, bottom: ht - 0.5 }, 10.0, border, 1.0);

            let f_title = Font::new("Segoe UI Variable Display", 19.0, 600, false, k);
            let f_sub = Font::new("Segoe UI Variable Text", 11.5, 400, false, k);
            let f_card = Font::new("Segoe UI Variable Text", 12.5, 600, false, k);
            let f_sm = Font::new("Segoe UI Variable Text", 10.5, 400, false, k);
            let f_pill = Font::new("Segoe UI Variable Text", 11.0, 600, true, k);
            let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, k);
            let f_chk = Font::new("Segoe Fluent Icons", 10.0, 600, true, k);
            let f_cap = Font::new("Segoe Fluent Icons", 10.0, 400, true, k);

            let pad = 22.0f32;
            let mut hits: Vec<(CR, Hit)> = Vec::with_capacity(24);
            let tr = crate::lang::tr;

            // Top-right close button (classic red hover #C42B1C + white X)
            let close_r = CR { left: w - 46.0, top: 0.0, right: w, bottom: 36.0 };
            let close_hot = st.hover == Some(Hit::Close);
            if close_hot {
                c.fill(close_r, 0.0, Color { r: 196.0 / 255.0, g: 43.0 / 255.0, b: 28.0 / 255.0, a: 1.0 });
            }
            c.text(
                "\u{E8BB}",
                &f_cap,
                close_r,
                if close_hot { Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } } else { ink(0.75) },
            );
            hits.push((close_r, Hit::Close));

            // Hero header card (Store v2 aesthetic)
            let hero_r = CR { left: pad, top: 20.0, right: w - pad, bottom: 108.0 };
            c.fill(hero_r, 14.0, card);
            c.stroke(hero_r, 14.0, Color { a: 0.35, ..acc }, 1.0);

            // Live 4-swatch palette strip on the left of the hero card
            let sw_box = CR { left: hero_r.left + 14.0, top: hero_r.top + 14.0, right: hero_r.left + 74.0, bottom: hero_r.bottom - 14.0 };
            c.fill(sw_box, 10.0, st.swatches[0]);
            c.stroke(sw_box, 10.0, border, 1.0);
            let pill_y = sw_box.bottom - 15.0;
            c.fill(CR { left: sw_box.left + 8.0, top: pill_y, right: sw_box.right - 8.0, bottom: sw_box.bottom - 5.0 }, 4.0, st.swatches[1]);
            c.circle(sw_box.left + 18.0, sw_box.top + 20.0, 7.0, st.swatches[2]);
            c.circle(sw_box.left + 38.0, sw_box.top + 20.0, 7.0, st.swatches[3]);

            let hx = sw_box.right + 16.0;
            let hr = hero_r.right - 16.0;
            let heading = tr("Apply {}?").replace("{}", &st.name);
            c.text(&heading, &f_title, CR { left: hx, top: hero_r.top + 12.0, right: hr - 72.0, bottom: hero_r.top + 40.0 }, ink(0.97));
            let mode_badge = if st.is_light_theme { "Light" } else { "Dark / Adaptive" };
            let mbw = (c.text_w(mode_badge, &f_pill) + 16.0).min(110.0);
            let mbr = CR { left: hr - mbw, top: hero_r.top + 16.0, right: hr, bottom: hero_r.top + 36.0 };
            c.fill(mbr, 10.0, Color { a: if dark { 0.22 } else { 0.14 }, ..acc });
            c.text(mode_badge, &f_pill, mbr, acc);

            let sub_txt = if st.about.is_empty() {
                tr("Choose which components to update. Unchecked items keep your current settings.").into_owned()
            } else {
                st.about.clone()
            };
            c.text(&sub_txt, &f_sub, CR { left: hx, top: hero_r.top + 44.0, right: hr, bottom: hero_r.bottom - 10.0 }, ink(0.68));

            // Quick-select toolbar row
            let bar_y = hero_r.bottom + 14.0;
            c.text(&tr("Components to apply"), &f_card, CR { left: pad + 2.0, top: bar_y, right: pad + 220.0, bottom: bar_y + 26.0 }, ink(0.90));
            let mut qx = w - pad;
            for (lbl, hit) in [
                ("None", Hit::SelectNone),
                ("Colors & bar", Hit::ColorsOnly),
                ("Select all", Hit::SelectAll),
            ] {
                let bw = c.text_w(lbl, &f_pill) + 20.0;
                let br = CR { left: qx - bw, top: bar_y, right: qx, bottom: bar_y + 26.0 };
                let hot = st.hover == Some(hit);
                c.fill(br, 13.0, if hot { card_hov } else { card });
                c.stroke(br, 13.0, if hot { Color { a: 0.7, ..acc } } else { border }, 1.0);
                c.text(lbl, &f_pill, br, ink(if hot { 0.98 } else { 0.80 }));
                hits.push((br, hit));
                qx = br.left - 8.0;
            }

            // The check-cards in two columns
            let grid_top = bar_y + 34.0;
            let col_gap = 10.0f32;
            let row_gap = 8.0f32;
            let cw = (w - pad * 2.0 - col_gap) * 0.5;
            let ch = 44.0f32;
            for i in 0..PARTS.len() {
                let col = (i % 2) as f32;
                let row = (i / 2) as f32;
                let cx = pad + col * (cw + col_gap);
                let cy = grid_top + row * (ch + row_gap);
                let rr = CR { left: cx, top: cy, right: cx + cw, bottom: cy + ch };
                let inc = st.included[i];
                let on = inc && st.checks[i];
                let hot = inc && st.hover == Some(Hit::Check(i));
                let bg = if !inc {
                    tint(dark, 0.028)
                } else if on {
                    card_sel
                } else if hot {
                    card_hov
                } else {
                    card
                };
                let bd = if on {
                    Color { a: 0.82, ..acc }
                } else if hot {
                    ink(0.24)
                } else {
                    border
                };
                c.fill(rr, 10.0, bg);
                c.stroke(rr, 10.0, bd, if on { 1.3 } else { 1.0 });

                // Left circular check badge
                let bx = rr.left + 19.0;
                let by = (rr.top + rr.bottom) * 0.5;
                if on {
                    c.circle(bx, by, 8.5, acc);
                    c.text("\u{E73E}", &f_chk, CR { left: bx - 8.5, top: by - 8.5, right: bx + 8.5, bottom: by + 8.5 }, on_acc);
                } else {
                    c.stroke(CR { left: bx - 8.0, top: by - 8.0, right: bx + 8.0, bottom: by + 8.0 }, 8.0, ink(if inc { 0.32 } else { 0.16 }), 1.2);
                }

                let tx = rr.left + 36.0;
                if inc {
                    c.text(&st.labels[i], &f_card, CR { left: tx, top: rr.top, right: rr.right - 10.0, bottom: rr.bottom }, ink(0.94));
                    hits.push((rr, Hit::Check(i)));
                } else {
                    c.text(&st.labels[i], &f_card, CR { left: tx, top: rr.top + 4.0, right: rr.right - 10.0, bottom: rr.top + 24.0 }, ink(0.42));
                    c.text("Kept as-is", &f_sm, CR { left: tx, top: rr.top + 23.0, right: rr.right - 10.0, bottom: rr.bottom - 3.0 }, ink(0.36));
                }
            }

            // Honest 1-line summary + Footer bar
            let selected_n = (0..PARTS.len()).filter(|&i| st.included[i] && st.checks[i]).count();
            let included_n = (0..PARTS.len()).filter(|&i| st.included[i]).count();
            let foot_y = ht - 68.0;
            c.line(pad, foot_y - 10.0, w - pad, foot_y - 10.0, border, 1.0);
            let sum = format!("Applies {selected_n} of {included_n} components \u{00B7} Previous look backed up");
            c.text(&sum, &f_sm, CR { left: pad, top: foot_y + 8.0, right: w - pad - 230.0, bottom: foot_y + 38.0 }, ink(0.64));

            // Apply (accent primary) & Cancel (secondary)
            let apply_r = CR { left: w - pad - 122.0, top: foot_y + 6.0, right: w - pad, bottom: foot_y + 42.0 };
            let cancel_r = CR { left: apply_r.left - 10.0 - 94.0, top: foot_y + 6.0, right: apply_r.left - 10.0, bottom: foot_y + 42.0 };

            let c_hot = st.hover == Some(Hit::Cancel);
            c.fill(cancel_r, 9.0, if c_hot { card_hov } else { card });
            c.stroke(cancel_r, 9.0, border, 1.0);
            c.text(&tr("Cancel"), &f_btn, cancel_r, ink(0.88));
            hits.push((cancel_r, Hit::Cancel));

            let can_apply = selected_n > 0;
            let a_hot = can_apply && st.hover == Some(Hit::Apply);
            let a_bg = if !can_apply {
                tint(dark, 0.06)
            } else if a_hot {
                Color { r: (acc.r * 1.08).min(1.0), g: (acc.g * 1.08).min(1.0), b: (acc.b * 1.08).min(1.0), a: 1.0 }
            } else {
                acc
            };
            c.fill(apply_r, 9.0, a_bg);
            c.text(&tr("Apply theme"), &f_btn, apply_r, if can_apply { on_acc } else { ink(0.38) });
            if can_apply {
                hits.push((apply_r, Hit::Apply));
            }

            st.hits = hits;
            c.blit_told(dc, &st.hits, |hit| {
                Some(if let Hit::Check(i) = hit { Role::Switch(st.checks[*i]) } else { Role::Button })
            });
        });
        let _ = unsafe { EndPaint(h, &ps) };
    }

    unsafe extern "system" fn dlg_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_PAINT => {
                paint_dlg(h);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCHITTEST => {
                let mut pt = windows::Win32::Foundation::POINT {
                    x: (lp.0 & 0xFFFF) as i16 as i32,
                    y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
                let drag = DLG.with(|cell| {
                    let g = cell.borrow();
                    let Some(st) = g.as_ref() else { return false };
                    let (x, y) = (pt.x as f32 / st.scale.max(0.5), pt.y as f32 / st.scale.max(0.5));
                    y < 36.0 && !st.hits.iter().any(|(r, _)| in_rect(*r, x, y))
                });
                if drag {
                    return LRESULT(HTCAPTION as isize);
                }
                return LRESULT(HTCLIENT as isize);
            }
            WM_MOUSEMOVE => {
                let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let changed = DLG.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let Some(st) = g.as_mut() else { return false };
                    let (x, y) = (px / st.scale.max(0.5), py / st.scale.max(0.5));
                    let next = st.hits.iter().rev().find(|(r, _)| in_rect(*r, x, y)).map(|(_, ht)| *ht);
                    if st.hover != next {
                        st.hover = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    let _ = InvalidateRect(Some(h), None, false);
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let (px, py) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let mut close = false;
                DLG.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let Some(st) = g.as_mut() else { return };
                    let (x, y) = (px / st.scale.max(0.5), py / st.scale.max(0.5));
                    let hit = st.hits.iter().rev().find(|(r, _)| in_rect(*r, x, y)).map(|(_, ht)| *ht);
                    match hit {
                        Some(Hit::Check(i)) if i < PARTS.len() && st.included[i] => {
                            st.checks[i] = !st.checks[i];
                        }
                        Some(Hit::SelectAll) => {
                            for i in 0..PARTS.len() {
                                st.checks[i] = st.included[i];
                            }
                        }
                        Some(Hit::ColorsOnly) => {
                            for (i, (k, _, _)) in PARTS.iter().enumerate() {
                                st.checks[i] = st.included[i] && matches!(*k, "p_colors" | "p_taskbar" | "p_animations");
                            }
                        }
                        Some(Hit::SelectNone) => {
                            st.checks = [false; PARTS.len()];
                        }
                        Some(Hit::Apply) => {
                            st.accepted = true;
                            st.done = true;
                            close = true;
                        }
                        Some(Hit::Cancel | Hit::Close) => {
                            st.accepted = false;
                            st.done = true;
                            close = true;
                        }
                        _ => {}
                    }
                });
                if close {
                    let _ = DestroyWindow(h);
                } else {
                    let _ = InvalidateRect(Some(h), None, false);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                if vk == VK_ESCAPE.0 {
                    DLG.with(|d| if let Some(st) = d.borrow_mut().as_mut() { st.accepted = false; st.done = true; });
                    let _ = DestroyWindow(h);
                    return LRESULT(0);
                }
                if vk == VK_RETURN.0 {
                    let ok = DLG.with(|d| {
                        let mut g = d.borrow_mut();
                        if let Some(st) = g.as_mut() {
                            if (0..PARTS.len()).any(|i| st.included[i] && st.checks[i]) {
                                st.accepted = true;
                                st.done = true;
                                return true;
                            }
                        }
                        false
                    });
                    if ok {
                        let _ = DestroyWindow(h);
                    }
                    return LRESULT(0);
                }
            }
            WM_CLOSE => {
                DLG.with(|d| if let Some(st) = d.borrow_mut().as_mut() { st.accepted = false; st.done = true; });
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, m, wp, lp)
    }

    let mut init_checks = [false; PARTS.len()];
    let mut init_inc = [false; PARTS.len()];
    let tr = crate::lang::tr;
    let mut labels: [String; PARTS.len()] = std::array::from_fn(|_| String::new());
    for (i, (k, label, _)) in PARTS.iter().enumerate() {
        let inc = theme_includes_part(th, k);
        let pref_on = wants(store, k);
        init_inc[i] = inc;
        init_checks[i] = inc && pref_on;
        labels[i] = tr(label).into_owned();
    }

    let is_light_theme = th.values.iter().any(|(s, k, v)| *s == "shell" && *k == "theme" && v == "light");
    let dark = crate::app_frame::want_dark();
    let acc_default = accent(dark);
    let sw_acc = th
        .values
        .iter()
        .find(|(s, k, _)| *s == "shell" && *k == "accent")
        .and_then(|(_, _, v)| parse_hex_color(v))
        .unwrap_or(acc_default);
    let sw_bar = th
        .values
        .iter()
        .find(|(s, k, _)| *s == "shell" && *k == "tbcolor")
        .and_then(|(_, _, v)| parse_hex_color(v))
        .unwrap_or(if is_light_theme {
            Color { r: 0.92, g: 0.94, b: 0.98, a: 1.0 }
        } else {
            Color { r: 0.14, g: 0.16, b: 0.24, a: 1.0 }
        });
    let sw_bg = if is_light_theme {
        Color { r: 0.94, g: 0.96, b: 0.99, a: 1.0 }
    } else {
        Color { r: 0.08, g: 0.09, b: 0.14, a: 1.0 }
    };
    let sw_sub = Color {
        r: sw_acc.r * 0.65 + 0.35,
        g: sw_acc.g * 0.65 + 0.35,
        b: sw_acc.b * 0.65 + 0.35,
        a: 1.0,
    };

    let cls = to_wide_z("AetherRSGlobalThemeGlassDlg");
    let title = to_wide_z(&tr("Apply {}?").replace("{}", &th.name));
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(dlg_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: pcw(&cls),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let owner = GetActiveWindow();
        let dpi = if !owner.0.is_null() {
            GetDpiForWindow(owner).max(96) as f32
        } else {
            GetDpiForSystem().max(96) as f32
        };
        let scale = dpi / 96.0;
        let (ww, wh) = ((560.0 * scale).round() as i32, (546.0 * scale).round() as i32);
        let mut work = RECT::default();
        if !owner.0.is_null() && GetWindowRect(owner, &mut work).is_ok() {
            // Center over Settings window.
        } else {
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut work).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        let x = work.left + ((work.right - work.left) - ww) / 2;
        let y = work.top + ((work.bottom - work.top) - wh) / 2;
        let Ok(h) = CreateWindowExW(
            WS_EX_TOPMOST,
            pcw(&cls),
            pcw(&title),
            WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE,
            x.max(24),
            y.max(24),
            ww,
            wh,
            (!owner.0.is_null()).then_some(owner),
            None,
            Some(hinst.into()),
            None,
        ) else {
            return None;
        };
        crate::app_frame::apply_frame(h, dark, false);
        DLG.with(|d| {
            *d.borrow_mut() = Some(DlgState {
                name: th.name.clone(),
                about: th.about.clone(),
                is_light_theme,
                swatches: [sw_bg, sw_bar, sw_acc, sw_sub],
                done: false,
                accepted: false,
                checks: init_checks,
                included: init_inc,
                labels,
                hover: None,
                hits: Vec::new(),
                dark,
                scale,
            });
        });
        let _ = InvalidateRect(Some(h), None, false);
        let mut msg = MSG::default();
        while !DLG.with(|d| d.borrow().as_ref().is_none_or(|s| s.done)) {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let res = DLG.with(|d| d.borrow_mut().take())?;
    if !res.accepted {
        return None;
    }
    let mut chosen = HashSet::new();
    for (i, (k, _, _)) in PARTS.iter().enumerate() {
        if res.included[i] && res.checks[i] {
            chosen.insert(*k);
        }
    }
    Some(chosen)
}

/// Export the current complete personalization configuration as a shareable `.aethertheme` preset on Desktop (O4).
pub fn export_current_preset(store: &Store) -> Result<String, String> {
    let name = "AetherRS-Preset";
    let with_pic = store.get("themes", "picture").as_deref() == Some("1");
    let th = Theme { own: false, ..current(store, name, with_pic) };
    let out = crate::aether_settings::model::sys_actions::backup_file_path_desktop(&format!("{name}.{EXTENSION}"));
    std::fs::write(&out, write(&th)).map_err(|e| format!("Could not export preset: {e}"))?;
    Ok(format!("Exported preset to Desktop: {}", out.file_name().unwrap_or_default().to_string_lossy()))
}

/// Restore the automatically saved "Previous look" snapshot (O4).
pub fn restore_previous_look(store: &Store) -> Result<String, String> {
    let p = folder().join(format!("{PREVIOUS}.{EXTENSION}"));
    let Some(th) = load(&p) else {
        return Err("No previous look saved yet".into());
    };
    if !put(store, &th, |_| true) {
        return Err(format!("Could not write {}", store.ini.display()));
    }
    Ok("Restored previous look".into())
}

/// Reset all AetherRS personalization categories to clean defaults (automatically backs up current look first, O4).
pub fn reset_to_default_look(store: &Store) -> Result<String, String> {
    let before = current(store, PREVIOUS, false);
    if !aether_core::save::keep(folder().join(format!("{PREVIOUS}.{EXTENSION}")), write(&before)) {
        return Err("The look of now could not be kept, so nothing was changed".into());
    }
    for &(s, k) in whole_look() {
        let _ = store.set(s, k, None);
    }
    let _ = store.set("shell", "pack", None);
    let _ = store.set("shell", aether_schema::notch_look::OWN, None);
    Ok("Personalization reset to defaults (previous look saved)".into())
}

/// Applies a theme preset by its display name (used by Store & Add-ons catalog).
pub fn apply_theme_by_name(store: &Store, name: &str) -> Result<String, String> {
    refresh();
    let idx = {
        let list = LIST.lock().unwrap_or_else(|e| e.into_inner());
        let named = |name: &str| list.iter().position(|(th, _)| th.name.eq_ignore_ascii_case(name));
        named(name).or_else(|| named(crate::themepack::name_now(name)?))
    };
    match idx {
        Some(i) => apply_theme(store, i),
        None => Err(format!("Theme '{name}' not found")),
    }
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
    // "Previous look" brings everything back; otherwise show the per-component Global Theme dialog (O4).
    let back = th.name == PREVIOUS;
    let selected = if back {
        None
    } else {
        match confirm_global_theme_dialog(store, &th) {
            Some(set) if set.is_empty() => return Ok(String::new()),
            Some(set) => Some(set),
            None => return Ok(String::new()),
        }
    };
    let on = |part: &str| back || selected.as_ref().is_some_and(|s| s.contains(part));
    change_to(store, &th, path.is_some(), on)?;
    Ok(format!("Theme: {}", th.name))
}

/// Uses a look and keeps the one of now as "Previous look". `ask`: the shell asks afterwards whether it can stay; it
/// always does so for a whole other desktop.
fn change_to(store: &Store, th: &Theme, ask: bool, on: impl Fn(&str) -> bool) -> Result<(), String> {
    let before = current(store, PREVIOUS, th.picture.is_some() && on("p_background"));
    let _ = std::fs::create_dir_all(folder());
    if std::fs::write(folder().join(format!("{PREVIOUS}.{EXTENSION}")), write(&before)).is_err() {
        return Err("The look of now could not be kept, so nothing was changed".into());
    }
    if ask || aether_schema::presets::preset(&th.name).is_some() {
        // Somebody else's look, an old one, or a whole other desktop: the shell asks whether to keep it, and goes back by itself.
        crate::reg::set_our_dword(TRIAL, 1);
    }
    if !put(store, th, on) {
        crate::reg::delete_value(crate::reg::OUR_KEY, TRIAL);
        put(store, &before, |_| true);
        return Err(format!("Could not write {}", store.ini.display()));
    }
    Ok(())
}

/// Use a look that comes with AetherRS because somebody chose it in the Store. The parts are those ticked in Settings.
/// None = there is no look of that name.
pub fn try_included(store: &Store, name: &str) -> Option<Result<(), String>> {
    let th = built_in().into_iter().find(|t| t.name.eq_ignore_ascii_case(name))?;
    Some(change_to(store, &th, true, |part| wants(store, part)))
}

/// Writes a look, all in one go; the shell reads it once afterwards, so nothing is half changed. `on`: which parts.
pub(crate) fn put(store: &Store, th: &Theme, on: impl Fn(&str) -> bool) -> bool {
    let mut ok = true;
    for (i, (s, k)) in whole_look().enumerate() {
        let v = th.values.iter().find(|x| x.0 == *s && x.1 == *k).map(|x| x.2.as_str());
        // Its own picture is to be seen, not a live wallpaper above it.
        let v = if *s == "livewall" && *k == "on" && th.picture.is_some() { Some("0") } else { v };
        let silent = v.is_none() && (!th.whole && i >= FIRST_LOOK || only_named(k));
        if silent || !on(part_of(s, k)) {
            continue;
        }
        if store.get(s, k).as_deref() != v {
            ok &= store.set(s, k, v);
        }
    }
    if on(NOTCH) && theme_includes_part(th, NOTCH) {
        // A notch that was taken from a theme is nobody's own; one that comes back is what it was.
        store.set("shell", aether_schema::notch_look::OWN, th.own.then_some("1"));
    }
    // `pack` stands for icons and pointers together: whichever of the two is not to change gets a name of its own.
    let filled = |key: &str| store.get("shell", key).filter(|v| !v.trim().is_empty());
    let before = filled("pack");
    let named = th.values.iter().any(|x| x.0 == "shell" && x.1 == "cursorpack");
    if on("p_icons") {
        if !on("p_cursors") && before != th.pack && filled("cursorpack").is_none() {
            store.set("shell", "cursorpack", Some(before.as_deref().unwrap_or("none")));
        }
        store.set("shell", "pack", th.pack.as_deref());
    } else if on("p_cursors") && before != th.pack && !named && theme_includes_part(th, "p_cursors") {
        store.set("shell", "cursorpack", Some(th.pack.as_deref().unwrap_or("none")));
    }
    if let Some(w) = th.widgets.as_ref().filter(|_| on("p_desktop")) {
        // How widgets are moved (the grid, the lock) is a habit and stays as it is.
        let mut board = aether_widget_sdk::WidgetBoard::parse_ini(w);
        if let Ok(now) = std::fs::read_to_string(widgets_file()) {
            board.config = aether_widget_sdk::WidgetBoard::parse_ini(&now).config;
        }
        ok &= aether_core::save::keep(widgets_file(), board.format_ini());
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
    match aether_shell_core::takeover::to_windows::dialog(&title, &format!("{}{more}", lines.join("\n\n")), &buttons, None).0 {
        101 => true,
        100 => {
            let p = kept.unwrap_or_default();
            let back = std::fs::read(kept_pack(&p)).ok().and_then(|b| crate::themepack::read(&b).ok());
            back.is_some_and(|b| crate::themepack::install(&b, &folder().join(&p)).is_ok())
        }
        102 => {
            if let Some(url) = source_url {
                let _ = super::sys_actions::launch_target(&url);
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
    let v: Vec<_> = names().iter().map(|n| crate::aether_settings::model::kinds::keep(n)).map(|n| (n, n)).collect();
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
    // Nothing is kept to go back to here, so a desktop that comes with AetherRS must not put away anybody's widgets.
    let Some(th) = path.map_or(Some(Theme { widgets: None, ..listed }), |p| load(&p)) else { return false };
    put(store, &th, |part| wants(store, part))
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
pub(crate) fn take_colors(th: &mut Theme, from: &str) {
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
    th.own = false;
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
    aether_core::save::keep(kept_pack(&own), &file);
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
    aether_core::save::noted("theme pack", std::fs::copy(p, kept_pack(&name)));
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
    let rep = aether_shell_core::media::icon_convert::convert_linux_icon_theme(&picked, &pack_out, None, None)?;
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

/// List user-owned presets (saved `.aethertheme` files and `.aetherpack` folders, excluding `.previous`).
pub fn user_presets() -> Vec<(String, PathBuf)> {
    refresh();
    let list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    list.iter()
        .filter_map(|(th, own)| {
            let p = own.as_ref()?;
            if p.file_stem().is_some_and(|s| s == PREVIOUS) {
                return None;
            }
            Some((th.name.clone(), p.clone()))
        })
        .collect()
}

/// Duplicate a user-saved preset via a quick selection prompt directly inside Settings > Themes.
pub fn duplicate_preset_dialog(owner: windows::Win32::Foundation::HWND) -> Result<String, String> {
    let presets = user_presets();
    if presets.is_empty() {
        return Err("No saved presets yet — save your current look as a preset first".into());
    }
    let names: Vec<String> = presets.iter().enumerate().map(|(i, (n, _))| format!("{}. {n}", i + 1)).collect();
    let prompt = format!("Choose preset number or name to duplicate:\n{}", names.join("\n"));
    let default_val = presets[0].0.clone();
    let Some(pick) = crate::app_frame::prompt_text(owner, "Duplicate Saved Preset", &prompt, &default_val) else {
        return Ok(String::new());
    };
    let pick = pick.trim();
    if pick.is_empty() {
        return Ok(String::new());
    }
    let idx = pick
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|&i| i < presets.len())
        .or_else(|| presets.iter().position(|(n, _)| n.eq_ignore_ascii_case(pick)))
        .ok_or_else(|| format!("Preset '{pick}' not found"))?;
    let (orig_name, orig_path) = &presets[idx];
    let Some(new_name) = crate::app_frame::prompt_text(
        owner,
        "Name for duplicated preset",
        &format!("Enter a name for the copy of '{orig_name}':"),
        &format!("{orig_name} Copy"),
    ) else {
        return Ok(String::new());
    };
    let clean_name = clean(new_name.trim());
    if clean_name.is_empty() {
        return Err("Preset name cannot be empty".into());
    }
    let mut th = load(orig_path).ok_or("Could not read the selected preset")?;
    th.name = clean_name.clone();
    let dst = folder().join(format!("{}.{EXTENSION}", file_name(&clean_name)));
    std::fs::write(&dst, write(&th)).map_err(|_| "Could not write duplicated preset")?;
    refresh();
    Ok(format!("Duplicated preset as '{clean_name}'"))
}

/// Delete a user-saved preset directly inside Settings > Themes (never deletes built-in themes).
pub fn delete_preset_dialog(owner: windows::Win32::Foundation::HWND) -> Result<String, String> {
    let presets = user_presets();
    if presets.is_empty() {
        return Err("No saved presets to delete".into());
    }
    let names: Vec<String> = presets.iter().enumerate().map(|(i, (n, _))| format!("{}. {n}", i + 1)).collect();
    let prompt = format!("Choose preset number or name to delete:\n{}", names.join("\n"));
    let default_val = presets[0].0.clone();
    let Some(pick) = crate::app_frame::prompt_text(owner, "Delete Saved Preset", &prompt, &default_val) else {
        return Ok(String::new());
    };
    let pick = pick.trim();
    if pick.is_empty() {
        return Ok(String::new());
    }
    let idx = pick
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|&i| i < presets.len())
        .or_else(|| presets.iter().position(|(n, _)| n.eq_ignore_ascii_case(pick)))
        .ok_or_else(|| format!("Preset '{pick}' not found"))?;
    let (name, path) = &presets[idx];
    if path.file_name().is_some_and(|f| f == crate::themepack::LOOK_FILE) {
        if let Some(pack_dir) = path.parent() {
            let _ = std::fs::remove_dir_all(pack_dir);
        }
    } else {
        std::fs::remove_file(path).map_err(|_| "Could not delete preset file")?;
    }
    refresh();
    Ok(format!("Deleted preset '{name}'"))
}
