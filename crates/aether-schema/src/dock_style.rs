//! Dock styles: a name and the values of some taskbar settings (`bar_fields`, those with `style`). A style changes how
//! the dock looks, never where it is or what is on it. It is plain data: a small text file `dock.ini` that is read with
//! a fixed list of keys, so a downloaded style can't do anything else.
//! Pure logic without a window.

use crate::bar_fields::{field, shape, Field, FIELDS};
use crate::bar_plan::Setup;

pub const FILE: &str = "dock.ini";
/// More than this is not a dock style.
pub const LARGEST: usize = 8 * 1024;
const LONGEST_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockStyle {
    /// Folder of a downloaded or saved one, name of a built-in one.
    pub id: String,
    pub name: String,
    pub by: String,
    /// Settings that differ from the usual ones.
    pub values: Vec<(&'static str, i32)>,
}

/// One line without control characters, not too long.
fn line_of(t: &str) -> String {
    t.trim().chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect::<String>().trim().to_string()
}

fn styled(key: &str) -> Option<&'static Field> {
    field(key).filter(|f| f.style)
}

/// Reads `dock.ini`. Keys that this version doesn't know are left out, so a style made with a newer version still
/// works; numbers that are too large become the largest one.
pub fn parse(id: &str, text: &str) -> Result<DockStyle, &'static str> {
    if text.len() > LARGEST {
        return Err("This file is too large for a dock style");
    }
    let (mut name, mut by, mut values) = (String::new(), String::new(), Vec::<(&'static str, i32)>::new());
    let mut inside = false;
    for line in text.trim_start_matches('\u{FEFF}').lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.eq_ignore_ascii_case("[dock]");
            continue;
        }
        if !inside || line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        match k.as_str() {
            "name" => name = line_of(v),
            "by" => by = line_of(v),
            _ => {
                let Some(f) = styled(&k) else { continue };
                values.retain(|o| o.0 != f.key);
                values.push((f.key, f.read(v)));
            }
        }
    }
    if name.is_empty() {
        return Err("This dock style has no name");
    }
    if values.is_empty() {
        return Err("This dock style changes nothing");
    }
    Ok(DockStyle { id: id.to_string(), name, by, values })
}

/// Text of `dock.ini`.
pub fn write(s: &DockStyle) -> String {
    let mut out = format!("[dock]\r\nname={}\r\n", line_of(&s.name));
    if !s.by.trim().is_empty() {
        out += &format!("by={}\r\n", line_of(&s.by));
    }
    for (k, v) in &s.values {
        if let Some(f) = styled(k) {
            out += &format!("{k}={}\r\n", f.write(*v));
        }
    }
    out
}

/// How the taskbar looks right now, as a style.
pub fn from_setup(b: &Setup, name: &str) -> DockStyle {
    let values = FIELDS.iter().filter(|f| f.style && f.get(b) != f.usual).map(|f| (f.key, f.get(b))).collect();
    DockStyle { id: String::new(), name: line_of(name), by: String::new(), values }
}

impl DockStyle {
    /// Everything about the look that the style doesn't name is as usual.
    pub fn apply(&self, b: &mut Setup) {
        for f in FIELDS.iter().filter(|f| f.style) {
            let v = self.values.iter().find(|v| v.0 == f.key).map_or(f.usual, |v| v.1);
            f.set(b, v);
        }
        // The straight taskbar has no shape of its own; a style is for a dock.
        const CLASSIC: i32 = 2;
        const DOCK: i32 = 1;
        if b.mode == CLASSIC {
            b.mode = DOCK;
        }
    }

    /// Does the taskbar look like this already?
    pub fn worn(&self, b: &Setup) -> bool {
        let mut then = b.clone();
        self.apply(&mut then);
        then == *b
    }

    /// Folder name for saving: letters and digits of any script, the rest becomes a dash.
    pub fn folder(&self) -> String {
        let mut out = String::new();
        for c in self.name.to_lowercase().chars() {
            if c.is_alphanumeric() {
                out.push(c);
            } else if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        }
        let out = out.trim_end_matches('-');
        // CON, NUL and the like are devices, not folders.
        let device = matches!(out, "con" | "prn" | "aux" | "nul") || (out.len() == 4 && (out.starts_with("com") || out.starts_with("lpt")));
        if out.is_empty() || device { format!("style-{out}").trim_end_matches('-').to_string() } else { out.to_string() }
    }
}

/// The styles that come with AetherRS. Their own names and their own looks.
pub fn built_in() -> Vec<DockStyle> {
    use crate::bar_fields::{frame, mark};
    let s = |id: &str, name: &str, values: &[(&'static str, i32)]| DockStyle {
        id: id.into(),
        name: name.into(),
        by: "AetherRS".into(),
        values: values.to_vec(),
    };
    vec![
        s("aether", "Aether", &[]),
        s("drift", "Drift", &[("barzoom", 2), ("barzoom_max", 175), ("barzoom_radius", 28), ("barcorners", 60), ("tbopacity", 48), ("barmark", mark::DOT), ("bardist", 10)]),
        s("ledge", "Ledge", &[("barshape", shape::SHELF), ("barzoom", 2), ("barzoom_max", 170), ("barcorners", 40), ("bardist", 0), ("barmark", mark::LIGHT), ("tbopacity", 58), ("barframe", frame::BRIGHT)]),
        s("horizon", "Horizon", &[("barshape", shape::LINE), ("barzoom", 2), ("barzoom_lift", 6), ("bardist", 4), ("barmark", mark::NONE), ("barglow", 0), ("bariconsize", 110)]),
        s("tiles", "Tiles", &[("barshape", shape::TILES), ("barspace", 6), ("barcorners", 50), ("barmark", mark::PER_WINDOW), ("barframe", frame::THIN), ("tbopacity", 62), ("barglow", 0)]),
        s("bare", "Bare", &[("barshape", shape::CLEAR), ("barzoom", 2), ("barzoom_max", 150), ("barmark", mark::DOT), ("barglow", 0), ("bardist", 6), ("bariconsize", 115)]),
        s("slate", "Slate", &[("barcorners", 22), ("tbstyle", 3), ("tbcolormode", 1), ("barframe", frame::THIN), ("barmark", mark::WIDE), ("barzoom", 0), ("barglow", 0), ("barsize", 90), ("bardist", 6)]),
        s("ember", "Ember", &[("barcorners", 100), ("tbcolormode", 2), ("tbcolor", 0x3A1410), ("tbopacity", 78), ("barframe", frame::ACCENT), ("barmark", mark::LINE), ("barzoom", 2), ("barzoom_max", 150)]),
        s("feather", "Feather", &[("barsize", 82), ("bariconsize", 90), ("barcorners", 100), ("tbopacity", 30), ("barframe", frame::NONE), ("barmark", mark::DOT), ("barglow", 0)]),
    ]
}

/// The value a style gives a setting, for its picture.
pub fn value(s: &DockStyle, key: &str) -> i32 {
    s.values.iter().find(|v| v.0 == key).map(|v| v.1).or_else(|| field(key).map(|f| f.usual)).unwrap_or(0)
}
