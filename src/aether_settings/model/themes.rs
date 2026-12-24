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
];

const FIRST_LINE: &str = "AetherRS theme 1";
pub const EXTENSION: &str = "aethertheme";
/// The look before the last theme, to go back.
const PREVIOUS: &str = "Previous look";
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
}

/// What comes with AetherRS. A setting that isn't listed gets its default.
fn built_in() -> Vec<Theme> {
    let th = |name: &str, about: &str, v: &[(&'static str, &'static str, &str)]| Theme {
        name: name.into(),
        about: about.into(),
        values: v.iter().map(|(s, k, v)| (*s, *k, v.to_string())).collect(),
        picture: None,
        pack: None,
    };
    vec![
        th("Aether", "The look AetherRS comes with", &[]),
        th("Midnight", "Dark, calm, and almost solid", &[
            ("shell", "theme", "dark"), ("shell", "tbcolormode", "2"), ("shell", "tbcolor", "12162E"), ("shell", "tbopacity", "92"), ("shell", "notchopacity", "95"),
        ]),
        th("Paper", "Light, with a classic taskbar", &[
            ("shell", "theme", "light"), ("shell", "mode", "2"), ("shell", "tbcolormode", "1"), ("shell", "tbopacity", "88"),
        ]),
        th("Clear glass", "Lets your wallpaper shine through", &[
            ("shell", "theme", "dark"), ("shell", "mode", "0"), ("shell", "tbcolormode", "0"), ("shell", "tbopacity", "35"), ("shell", "notchopacity", "60"),
            ("shell", "animpreset", "quality"), ("files", "surface", "glass"), ("files", "opacity", "80"),
        ]),
        th("Light on memory", "No glass and no animations, for slower PCs", &[
            ("shell", "theme", "dark"), ("shell", "glass", "0"), ("shell", "animpreset", "off"), ("shell", "tbcolormode", "1"), ("shell", "tbstyle", "3"), ("files", "surface", "solid"),
        ]),
    ]
}

/// Would the page of this setting offer `value`?
pub fn fits(all: &[Page], sec: &str, key: &str, value: &str) -> bool {
    let Some(it) = all.iter().flat_map(|p| &p.items).find(|i| i.sec == sec && i.key == key) else { return false };
    match &it.kind {
        Kind::Toggle { .. } => matches!(value, "0" | "1"),
        Kind::Choice { opts, .. } => opts.iter().any(|(v, _)| *v == value) || matches!(key, "tbcolor" | "accent") && value.len() == 6 && value.bytes().all(|b| b.is_ascii_hexdigit()),
        Kind::Slider { min, max, .. } => value.parse::<i32>().is_ok_and(|n| (*min..=*max).contains(&n)),
        _ => false,
    }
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
    for (s, k, v) in &t.values {
        o.push_str(&format!("{s}.{k} = {v}\n"));
    }
    if let Some(p) = &t.pack {
        o.push_str(&format!("pack = {p}\n"));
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
            "pack" => t.pack = crate::themepack::folder_of(&folder(), v).map(|_| v.to_string()),
            "picture" if v.len() <= MOST_PICTURE / 3 * 4 + 4 => {
                t.picture = crate::shell::slideshow::base64_decode(v.as_bytes()).and_then(|b| picture_kind(&b).map(|e| (e, b)));
            }
            _ => {
                let known = LOOK.iter().find(|(s, n)| k.strip_prefix(s).and_then(|r| r.strip_prefix('.')) == Some(*n));
                if let Some((s, n)) = known.filter(|(s, n)| fits(&all, s, n, v)) {
                    if !t.values.iter().any(|x| x.0 == *s && x.1 == *n) {
                        t.values.push((s, n, v.to_string()));
                    }
                }
            }
        }
    }
    Some(t)
}

/// The look as it is now.
fn current(store: &Store, name: &str, picture: bool) -> Theme {
    let all = pages();
    let values = LOOK.iter().filter_map(|(s, k)| store.get(s, k).filter(|v| fits(&all, s, k, v)).map(|v| (*s, *k, v))).collect();
    let picture = picture.then(super::win_bg::current_picture).flatten().and_then(|p| std::fs::read(p).ok()).and_then(|b| picture_kind(&b).map(|e| (e, b)));
    let pack = store.get("shell", "pack").filter(|p| !p.is_empty());
    Theme { name: name.into(), about: String::new(), values, picture, pack }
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

pub fn folder() -> PathBuf {
    install_dir().join("themes")
}

static LIST: Mutex<Vec<(Theme, Option<PathBuf>)>> = Mutex::new(Vec::new());

/// Read the folder again: what comes with AetherRS first, then the user's own. Pictures stay on the disk.
pub fn refresh() {
    let mut own: Vec<(Theme, Option<PathBuf>)> = std::fs::read_dir(folder())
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
            t.picture = None;
            Some((t, Some(p)))
        })
        .collect();
    own.sort_by_key(|(t, _)| (t.name != PREVIOUS, t.name.to_lowercase()));
    let mut all: Vec<_> = built_in().into_iter().map(|t| (t, None)).collect();
    all.append(&mut own);
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = all;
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
    v.push(act(Act::SaveTheme, "Save my look", "Keeps your colors, taskbar, and effects as a theme, also to give to others").i('\u{E74E}').g("Save and share"));
    v.push(t("themes", "picture", "Include my wallpaper", "Anyone you give the theme to gets your picture too", false).i('\u{EB9F}').g("Save and share"));
    v.push(act(Act::OpenTheme, "Open a theme file", "A theme can only change the look, nothing else").i('\u{E8E5}').g("Save and share"));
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
    let before = current(store, PREVIOUS, th.picture.is_some());
    let _ = std::fs::create_dir_all(folder());
    let _ = std::fs::write(folder().join(format!("{PREVIOUS}.{EXTENSION}")), write(&before));
    for (s, k) in LOOK {
        let v = th.values.iter().find(|x| x.0 == *s && x.1 == *k).map(|x| x.2.as_str());
        if store.get(s, k).as_deref() != v && !store.set(s, k, v) {
            return Err(format!("Could not write {}", store.ini.display()));
        }
    }
    store.set("shell", "pack", th.pack.as_deref());
    if path.is_some() {
        // Somebody else's look, or an old one: the shell asks whether to keep it, and goes back by itself.
        crate::reg::set_our_dword(TRIAL, 1);
    }
    use_picture_of(&th);
    Ok(format!("Theme: {}", th.name))
}

/// Set while a look is being tried. When the shell finds it at its start, the trial never ended: it goes back.
pub const TRIAL: &str = "LookTrial";

/// The look before the last theme, exactly as it was.
pub fn go_back(store: &Store) -> bool {
    let Some(th) = load(&folder().join(format!("{PREVIOUS}.{EXTENSION}"))) else { return false };
    for (s, k) in LOOK {
        let v = th.values.iter().find(|x| x.0 == *s && x.1 == *k).map(|x| x.2.as_str());
        if store.get(s, k).as_deref() != v {
            store.set(s, k, v);
        }
    }
    store.set("shell", "pack", th.pack.as_deref());
    use_picture_of(&th);
    true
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
    let Some(p) = super::win_bg::theme_dialog(true, &folder()) else { return Ok(String::new()) };
    let name = clean(&p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let th = current(store, &name, store.get("themes", "picture").as_deref() == Some("1"));
    std::fs::write(&p, write(&th)).map_err(|_| "The theme could not be saved there".to_string())?;
    Ok(format!("Theme saved: {name}"))
}

/// Copies the file to the themes folder and uses it.
/// Check a pack, put it beside the other themes, and use it.
fn open_pack(store: &Store, p: &Path) -> Result<String, String> {
    if std::fs::metadata(p).map_or(true, |m| m.len() > 90 << 20) {
        return Err("This theme is too large".into());
    }
    let pack = crate::themepack::read(&std::fs::read(p).map_err(|_| "The file could not be read")?)?;
    let look = read(&pack.look).ok_or("This file is not an AetherRS theme")?;
    let name = file_name(if look.name.is_empty() { p.file_stem().and_then(|s| s.to_str()).unwrap_or("Theme") } else { &look.name });
    let to = folder().join(&name);
    crate::themepack::install(&pack, &to).map_err(|_| "The theme could not be saved there".to_string())?;
    refresh();
    let at = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().position(|(_, x)| x.as_deref() == Some(&to.join(crate::themepack::LOOK_FILE)));
    let said = apply_theme(store, at.ok_or("This theme no longer exists")?)?;
    Ok(if pack.left_out == 0 { said } else { format!("{said}. Files that were left out: {}", pack.left_out) })
}

pub fn open_theme(store: &Store) -> Result<String, String> {
    let _ = std::fs::create_dir_all(folder());
    let Some(p) = super::win_bg::theme_dialog(false, &folder()) else { return Ok(String::new()) };
    if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(crate::themepack::EXTENSION)) {
        return open_pack(store, &p);
    }
    let th = load(&p).ok_or("This file is not an AetherRS theme")?;
    let to = folder().join(format!("{}.{EXTENSION}", file_name(&th.name)));
    if to != p {
        std::fs::write(&to, write(&th)).map_err(|_| "The theme could not be saved there".to_string())?;
    }
    refresh();
    let at = LIST.lock().unwrap_or_else(|e| e.into_inner()).iter().position(|(_, x)| x.as_deref() == Some(&to));
    apply_theme(store, at.ok_or("This theme no longer exists")?)
}
