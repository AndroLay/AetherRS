//! The desktops that come with AetherRS: ways to arrange the same parts. A preset is only data, the settings it chooses
//! and the widgets it puts on the desktop, so everything in it can also be chosen by hand, saved and given to others.
//! Settings and the Store use this one list. Pure data without a window.

/// Settings a preset does not name get their usual value. A preset leaves alone what is a habit and not a look: the Start
/// sign, the format of the time, on which screens the taskbar is.
pub struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    /// Section, key and value in settings.ini.
    pub values: &'static [(&'static str, &'static str, &'static str)],
    /// The widget, where it stands (`at=` in widgets.ini) and the rest of its lines, separated by spaces. The first ones
    /// come first when a screen has no room for all.
    pub widgets: &'static [(&'static str, &'static str, &'static str)],
}

pub const PRESETS: &[Preset] = &[HORIZON, MIST, STRATOS, DUSK, AURORA];

const HORIZON: Preset = Preset {
    name: "Aether Horizon",
    about: "Full bottom taskbar & balanced cards",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "mode", "2"),
        ("shell", "searchform", "1"),
        ("shell", "barweather", "1"),
        ("shell", "bardesktop", "1"),
        ("shell", "desktopform", "1"),
        ("shell", "barmark", "2"),
        ("shell", "tbopacity", "80"),
        ("shell", "barzoom", "0"),
        ("shell", "corners", "60"),
        ("shell", "notchshape", "0"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "left top 24 20", "design=1 weather=1 surface=transparent border=0 shadow=0"),
        ("agenda", "right top 24 20", ""),
        ("cpu", "left bottom 24 190", "size=small"),
        ("memory", "left bottom 190 190", "size=small"),
        ("storage", "left bottom 24 24", "size=small"),
        ("batteryring", "left bottom 190 24", ""),
        ("todo", "right top 24 250", "size=medium"),
        ("network", "right bottom 24 102", "design=1"),
        ("mini", "right bottom 24 24", "design=1 hide_idle=1"),
    ],
};

const MIST: Preset = Preset {
    name: "Aether Mist",
    about: "Top bar, floating dock & airy glass",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "2563EB"),
        ("shell", "mode", "3"),
        ("shell", "barcorners", "88"),
        ("shell", "corners", "80"),
        ("shell", "tbopacity", "58"),
        ("shell", "barzoom", "2"),
        ("shell", "barmark", "1"),
        ("shell", "barweather", "1"),
        ("shell", "notchshape", "3"),
        ("shell", "notchopacity", "82"),
        ("files", "surface", "glass"),
        ("files", "opacity", "86"),
    ],
    widgets: &[
        ("today", "left top 24 20", "design=1 surface=transparent border=0 shadow=0"),
        ("calendar", "right top 24 20", "design=1"),
        ("system", "left top 24 186", "design=1 surface=transparent border=0 shadow=0"),
        ("todo", "right bottom 24 102", "size=medium"),
        ("mini", "right bottom 24 24", "design=1 hide_idle=1"),
    ],
};

const STRATOS: Preset = Preset {
    name: "Aether Stratos",
    about: "Dual floating panels & live telemetry",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "0EA5E9"),
        ("shell", "mode", "3"),
        ("shell", "topgap", "8"),
        ("shell", "bardist", "8"),
        ("shell", "barcorners", "56"),
        ("shell", "corners", "60"),
        ("shell", "tbopacity", "76"),
        ("shell", "barframe", "2"),
        ("shell", "barzoom", "0"),
        ("shell", "barmark", "2"),
        ("shell", "barmarkside", "1"),
        ("shell", "bardesks", "1"),
        ("shell", "barspeed", "1"),
        ("shell", "notchshape", "3"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "center top 0 20", "design=1 surface=transparent border=0 shadow=0"),
        ("cpu", "left top 24 20", "design=1"),
        ("calendar", "right top 24 20", "design=1"),
        ("network", "left top 24 182", "design=1"),
        ("toggles", "right bottom 24 24", ""),
        ("memory", "left top 24 344", "size=small"),
        ("storage", "left top 190 344", "size=small"),
        ("mini", "center top 0 190", "design=1 hide_idle=1"),
    ],
};

const DUSK: Preset = Preset {
    name: "Aether Dusk",
    about: "Left vertical dock & calm focus",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "6D5BD0"),
        ("shell", "mode", "3"),
        ("shell", "dockside", "1"),
        ("shell", "topsize", "90"),
        ("shell", "tbopacity", "64"),
        ("shell", "barzoom", "0"),
        ("shell", "barmark", "1"),
        ("shell", "barglow", "0"),
        ("shell", "bardesks", "1"),
        ("shell", "desksform", "1"),
        ("shell", "desksadd", "0"),
        ("shell", "notchshape", "3"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "center top 0 48", "design=1 surface=transparent border=0 shadow=0"),
        ("system", "center top 0 214", "design=3 surface=transparent border=0 shadow=0"),
        ("todo", "right top 24 186", "size=medium"),
        ("timer", "right top 24 20", ""),
        ("mini", "right top 190 20", ""),
    ],
};

const AURORA: Preset = Preset {
    name: "Aether Aurora",
    about: "Segmented top pills & command bar",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "06B6D4"),
        ("shell", "mode", "3"),
        ("shell", "topgap", "6"),
        ("shell", "topgroups", "1"),
        ("shell", "barframe", "5"),
        ("shell", "barcorners", "44"),
        ("shell", "corners", "40"),
        ("shell", "tbopacity", "82"),
        ("shell", "digits", "1"),
        ("shell", "searchform", "1"),
        ("shell", "searchwidth", "360"),
        ("shell", "barpins", "1"),
        ("shell", "barzoom", "0"),
        ("shell", "barmark", "2"),
        ("shell", "barglow", "0"),
        ("shell", "bardesks", "1"),
        ("shell", "barstat", "1"),
        ("shell", "barspeed", "1"),
        ("shell", "notchshape", "3"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "left top 24 20", "design=1 weather=1 surface=transparent border=0 shadow=0"),
        ("calendar", "right top 24 20", "corners=sharp border_color=06B6D4"),
        ("cpu", "left top 24 190", "design=1 corners=sharp border_color=06B6D4"),
        ("network", "right top 24 266", "design=1 corners=sharp border_color=06B6D4"),
        ("topapps", "right top 24 428", "corners=sharp border_color=06B6D4"),
        ("memory", "left top 24 352", "size=small corners=sharp border_color=06B6D4"),
        ("storage", "left top 190 352", "size=small corners=sharp border_color=06B6D4"),
    ],
};

pub fn preset(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

impl Preset {
    /// Its widgets as `widgets.ini`. A PC without a battery gets the graphics card in the place of the battery.
    pub fn board(&self, battery: bool) -> String {
        // These two are there unless the file says otherwise.
        let mut out: String = ["system", "calendar"]
            .iter()
            .filter(|id| !self.widgets.iter().any(|w| w.0 == **id))
            .map(|id| format!("[widget:{id}]\nenabled=0\n"))
            .collect();
        for &(id, at, more) in self.widgets {
            let (id, more) = if id == "batteryring" && !battery { ("gpu", "size=small") } else { (id, more) };
            out += &format!("[widget:{id}]\nenabled=1\nat={at}\n");
            for line in more.split_whitespace() {
                out += line;
                out.push('\n');
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget_catalog::BUILTIN_IDS;
    use aether_widget_sdk::WidgetBoard;

    #[test]
    fn every_widget_of_a_preset_is_known_and_has_its_place() {
        for p in PRESETS {
            for battery in [true, false] {
                let board = WidgetBoard::parse_ini(&p.board(battery));
                let on: Vec<_> = board.items.iter().filter(|w| w.enabled).collect();
                assert_eq!(on.len(), p.widgets.len(), "{}", p.name);
                for w in on {
                    assert!(BUILTIN_IDS.contains(&w.id.as_str()) && w.gives_way(), "{}: {}", p.name, w.id);
                }
                // Nothing in it that the file does not know: it reads the same after it was written.
                assert_eq!(WidgetBoard::parse_ini(&board.format_ini()).items, board.items);
            }
        }
    }

    #[test]
    fn a_preset_chooses_each_setting_once_and_no_habit() {
        for p in PRESETS {
            for (n, v) in p.values.iter().enumerate() {
                assert!(!p.values[..n].iter().any(|o| (o.0, o.1) == (v.0, v.1)), "{}: {}", p.name, v.1);
                assert!(!["barstart", "clockfmt", "clockdate", "clocksec", "allscreens"].contains(&v.1), "{}: {}", p.name, v.1);
            }
        }
    }
}
