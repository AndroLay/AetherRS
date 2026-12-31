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
        ("shell", "accent", "5BC8F5"),
        ("shell", "mode", "2"),
        ("shell", "searchform", "1"),
        ("shell", "barweather", "1"),
        ("shell", "bardesktop", "1"),
        ("shell", "desktopform", "1"),
        ("shell", "barmark", "2"),
        ("shell", "glasslight", "1"),
        ("shell", "tbopacity", "80"),
        ("shell", "barzoom", "0"),
        ("shell", "corners", "80"),
        ("shell", "notchshape", "0"),
        ("shell", "searchwidth", "216"),
        ("shell", "weatherleft", "1"),
        ("shell", "stackdots", "0"),
        ("shell", "barsize", "94"),
        ("shell", "bariconsize", "108"),
        ("shell", "taskview", "1"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "left top 68 118", "design=2 surface=transparent border=0 shadow=0"),
        ("agenda", "right top 23 118", "design=1 corners=medium"),
        ("network", "right top 23 430", "design=2 corners=medium"),
        ("cpu", "left top 75 458", "design=2 corners=medium"),
        ("memory", "left top 267 458", "design=1 corners=medium"),
        ("storage", "left top 75 594", "design=1 corners=medium"),
        ("batteryring", "left top 267 594", "design=1 corners=medium"),
    ],
};

const MIST: Preset = Preset {
    name: "Aether Mist",
    about: "Top bar, floating dock & airy glass",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "5BC8F5"),
        ("shell", "mode", "3"),
        ("shell", "barcorners", "62"),
        ("shell", "corners", "100"),
        ("shell", "glasslight", "1"),
        ("shell", "tbopacity", "58"),
        ("shell", "barzoom", "2"),
        ("shell", "barmark", "1"),
        ("shell", "notchshape", "3"),
        ("shell", "notchopacity", "82"),
        ("shell", "notchcompact", "1"),
        ("shell", "barsize", "112"),
        ("shell", "bariconsize", "106"),
        ("shell", "bardist", "4"),
        ("shell", "topsize", "84"),
        ("shell", "starttop", "1"),
        ("shell", "search", "0"),
        ("shell", "taskview", "0"),
        ("files", "surface", "glass"),
        ("files", "opacity", "86"),
    ],
    widgets: &[
        ("today", "left top 110 145", "design=2 letters=narrow surface=transparent border=0 shadow=0"),
        ("calendar", "right top 114 106", "design=2 corners=medium"),
        ("system", "left top 110 448", "design=4 surface=transparent border=0 shadow=0"),
        ("todo", "right top 114 419", "design=1 corners=medium"),
        ("mini", "right top 114 592", "design=2 corners=medium"),
    ],
};

const STRATOS: Preset = Preset {
    name: "Aether Stratos",
    about: "Dual floating panels & live telemetry",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "5BC8F5"),
        ("shell", "mode", "3"),
        ("shell", "topgap", "8"),
        ("shell", "bardist", "8"),
        ("shell", "barcorners", "36"),
        ("shell", "corners", "85"),
        ("shell", "glasslight", "1"),
        ("shell", "tbopacity", "76"),
        ("shell", "barframe", "2"),
        ("shell", "barzoom", "0"),
        ("shell", "barmark", "2"),
        ("shell", "barmarkside", "1"),
        ("shell", "bardesks", "1"),
        ("shell", "barspeed", "1"),
        ("shell", "notchcompact", "1"),
        ("shell", "notchshape", "3"),
        ("shell", "barsize", "92"),
        ("shell", "bariconsize", "112"),
        ("shell", "barspace", "4"),
        ("shell", "desksadd", "0"),
        ("shell", "desksform", "3"),
        ("shell", "search", "0"),
        ("shell", "taskview", "0"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "center top 0 160", "design=3 surface=transparent border=0 shadow=0"),
        ("cpu", "left top 23 110", "design=3 corners=medium"),
        ("calendar", "right top 23 110", "design=3 corners=medium"),
        ("network", "left top 23 323", "design=3 corners=medium"),
        ("toggles", "right top 23 480", "design=1 corners=medium"),
        ("memory", "left top 23 523", "design=2 corners=medium"),
        ("mini", "center top 0 442", "design=3 corners=medium"),
    ],
};

const DUSK: Preset = Preset {
    name: "Aether Dusk",
    about: "Left vertical dock & calm focus",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "5BC8F5"),
        ("shell", "mode", "3"),
        ("shell", "dockside", "1"),
        ("shell", "topsize", "84"),
        ("shell", "glasslight", "1"),
        ("shell", "tbopacity", "64"),
        ("shell", "barzoom", "0"),
        ("shell", "barmark", "1"),
        ("shell", "barglow", "0"),
        ("shell", "bardesks", "1"),
        ("shell", "desksform", "1"),
        ("shell", "desksadd", "0"),
        ("shell", "notchcompact", "1"),
        ("shell", "notchshape", "3"),
        ("shell", "topgap", "7"),
        ("shell", "barcorners", "47"),
        ("shell", "bardist", "7"),
        ("shell", "barspace", "2"),
        ("shell", "clockmiddle", "1"),
        ("shell", "search", "0"),
        ("shell", "taskview", "0"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "center top 0 278", "design=4 surface=transparent border=0 shadow=0"),
        ("system", "center top 0 482", "design=5 surface=transparent border=0 shadow=0"),
        ("todo", "right top 19 420", "design=2 corners=medium"),
        ("timer", "right top 19 234", "design=1 corners=medium"),
    ],
};

const AURORA: Preset = Preset {
    name: "Aether Aurora",
    about: "Segmented top pills & command bar",
    values: &[
        ("shell", "theme", "system"),
        ("shell", "accent", "1EE5F0"),
        ("shell", "mode", "3"),
        ("shell", "topgap", "13"),
        ("shell", "topgroups", "1"),
        ("shell", "barframe", "6"),
        ("shell", "barcorners", "40"),
        ("shell", "corners", "85"),
        ("shell", "glasslight", "1"),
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
        ("shell", "notchcompact", "1"),
        ("shell", "notchshape", "3"),
        ("shell", "framecolor", "4A67B5"),
        ("shell", "topsize", "84"),
        ("shell", "barhide", "1"),
        ("shell", "starttop", "1"),
        ("shell", "clockmiddle", "2"),
        ("shell", "bartitle", "0"),
        ("shell", "desksform", "2"),
        ("shell", "desksadd", "0"),
        ("shell", "barweather", "1"),
        ("shell", "stackdots", "0"),
        ("shell", "gapwidth", "26"),
        ("shell", "taskview", "0"),
        ("shell", "barorder", "start,search,tasks,apps,music,event,timer,stat,speed,bin,hidden,keyboard,net,sound,battery,usb,printer,bell,gap,weather,clock,desktop,desks,title,second"),
        ("files", "surface", "mica"),
    ],
    widgets: &[
        ("clock", "left top 104 172", "design=5 letters=mono surface=transparent border=0 shadow=0"),
        ("calendar", "right top 420 182", "design=4 letters=mono corners=medium border_color=4A67B5"),
        ("system", "left top 110 415", "design=6 letters=mono corners=medium border_color=4A67B5"),
        ("network", "right top 110 182", "design=4 letters=mono corners=medium border_color=4A67B5"),
        ("todo", "left top 420 415", "design=1 box=291x181 letters=mono corners=medium border_color=4A67B5"),
        ("topapps", "right top 110 415", "design=1 letters=mono corners=medium border_color=4A67B5"),
        ("search", "center bottom 0 71", "design=1 letters=mono corners=medium border_color=1EE5F0"),
        ("shortcuts", "center bottom 0 30", "design=1 letters=mono surface=transparent border=0 shadow=0"),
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
            let (id, more) = if id == "batteryring" && !battery { ("gpu", more) } else { (id, more) };
            out += &format!("[widget:{id}]\nenabled=1\nat={at}\nfit=1\n");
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
