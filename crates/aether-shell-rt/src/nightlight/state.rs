//! What Night Light knows and decides, without Windows: the settings, the schedule, the pause for design programs, the colour
//! of a warmth, and the record in which Windows keeps its own night light.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub enabled: bool,
    /// 0..=100 (0 = 6500K neutral daylight, 100 = 1500K deep warm amber).
    pub strength: i32,
    pub schedule: bool,
    pub start_hour: i32,
    pub end_hour: i32,
    /// Last schedule window state so manual toggles aren't immediately overridden.
    pub last_in_window: Option<bool>,
    /// Pause warm color tint while color-critical design/print apps are in the foreground.
    pub pause_design: bool,
}

impl Config {
    pub const NEW: Config = Config {
        enabled: false,
        strength: 48,
        schedule: false,
        start_hour: 21,
        end_hour: 7,
        last_in_window: None,
        pause_design: true,
    };
}

/// What the screens have to show: the tint on or off, and its strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Now(bool, i32),
    Fade(bool, i32),
}

pub struct State {
    pub cfg: Config,
    /// The design program in front that wants true colours.
    pub paused_for: Option<String>,
    /// Empty until the settings were read; then the well-known programs and those of the person.
    pause_list: Vec<String>,
}

impl State {
    pub const NEW: State = State { cfg: Config::NEW, paused_for: None, pause_list: Vec::new() };

    /// The settings as they were saved. On a schedule, the hours decide; outside them a light that was left on stays on.
    pub fn start(&mut self, mut c: Config, hour: i32) {
        if c.schedule {
            let inside = in_schedule_window(c.start_hour, c.end_hour, hour);
            c.last_in_window = Some(inside);
            if inside {
                c.enabled = true;
            }
        }
        self.cfg = c;
    }

    /// Each minute. Only the moment the hours begin or end changes something, so what was switched by hand stays.
    /// True = switched; the settings are to be saved and the screens to follow.
    pub fn tick(&mut self, hour: i32) -> bool {
        let c = &mut self.cfg;
        if !c.schedule {
            c.last_in_window = None;
            return false;
        }
        let inside = in_schedule_window(c.start_hour, c.end_hour, hour);
        if c.last_in_window == Some(inside) {
            return false;
        }
        c.last_in_window = Some(inside);
        if c.enabled == inside {
            return false;
        }
        c.enabled = inside;
        true
    }

    /// The programs that pause the tint, `custom` with commas between them. True = a pause has ended with this.
    pub fn set_pause(&mut self, on: bool, custom: &str) -> bool {
        let mut list: Vec<String> = DEFAULT_DESIGN_APPS.iter().map(|s| s.to_string()).collect();
        for item in custom.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
            if !list.iter().any(|x| x == &item) {
                list.push(item);
            }
        }
        self.pause_list = list;
        self.cfg.pause_design = on;
        !on && self.paused_for.take().is_some()
    }

    /// Another program is in front. The saved settings stay as they are.
    pub fn foreground(&mut self, exe_name: &str) -> Option<Tint> {
        let c = self.cfg;
        if !c.enabled || !c.pause_design {
            let was = self.paused_for.take().is_some();
            return (was && c.enabled).then_some(Tint::Fade(true, c.strength));
        }
        let low = exe_name.trim().to_ascii_lowercase();
        let matched = !low.is_empty()
            && if self.pause_list.is_empty() {
                DEFAULT_DESIGN_APPS.iter().any(|a| *a == low)
            } else {
                self.pause_list.iter().any(|a| a == &low)
            };
        if matched {
            if self.paused_for.as_deref() == Some(exe_name) {
                return None;
            }
            self.paused_for = Some(exe_name.to_string());
            return Some(Tint::Now(false, c.strength));
        }
        self.paused_for.take().map(|_| Tint::Fade(true, c.strength))
    }
}

const DEFAULT_DESIGN_APPS: &[&str] = &[
    "coreldrw.exe",
    "illustrator.exe",
    "photoshop.exe",
    "indesign.exe",
    "designer.exe",
    "photo.exe",
    "affinitydesigner2.exe",
    "affinityphoto2.exe",
    "affinitypublisher2.exe",
    "inkscape.exe",
    "krita.exe",
    "gimp-2.10.exe",
    "gimp-3.exe",
    "lightroom.exe",
    "captureone.exe",
    "davinciresolve.exe",
];

/// Map strength (0..=100) to color temperature in Kelvin (6500K..=1500K).
pub fn strength_to_kelvin(strength: i32) -> i32 {
    let s = strength.clamp(0, 100);
    6500 - s * 50
}

/// Planckian locus RGB multipliers (Tanner Helland approximation) in `(0.0..=1.0]`.
pub fn kelvin_rgb(kelvin: i32) -> (f32, f32, f32) {
    let k = kelvin.clamp(1500, 6500) as f64;
    if k >= 6480.0 {
        return (1.0, 1.0, 1.0);
    }
    let temp = k / 100.0;
    let r = 1.0f64;
    let g = (99.4708025861 * temp.ln() - 161.1195681661).clamp(60.0, 255.0) / 255.0;
    let b = if temp <= 19.0 {
        46.0 / 255.0
    } else {
        (138.5177312231 * (temp - 10.0).ln() - 305.0447927307).clamp(46.0, 255.0) / 255.0
    };
    (r as f32, g as f32, b as f32)
}

fn in_schedule_window(start_h: i32, end_h: i32, h: i32) -> bool {
    if start_h == end_h {
        return false;
    }
    if start_h < end_h {
        h >= start_h && h < end_h
    } else {
        h >= start_h || h < end_h
    }
}

// ---------------------------------------------------------------- Windows' own night light
// Windows keeps whether its night light is on in a small record. Two of them would tint the screen twice and each would say
// something else, so there is one state: when it is switched on in Windows' Settings, this one takes it over.

pub const WIN_STATE: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const REC_HEAD: [u8; 10] = [0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06];
const REC_MARK: [u8; 4] = [0x43, 0x42, 0x01, 0x00];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinNight {
    On,
    Off,
    /// The length in the record does not fit what is in it. An early AetherRS version wrote such records.
    Broken,
}

/// Reads the record; `None` = it has a form that is not known here and is left alone.
pub fn win_night(d: &[u8]) -> Option<WinNight> {
    if d.len() < 24 || d[..10] != REC_HEAD || d[15..18] != [0x2A, 0x2B, 0x0E] || d[19..23] != REC_MARK {
        return None;
    }
    let on = d.get(23..25) == Some(&[0x10, 0x00]);
    if d.len() != 19 + d[18] as usize + 3 {
        return Some(WinNight::Broken);
    }
    Some(if on { WinNight::On } else { WinNight::Off })
}

/// The same record switched off, with the time of the change (seconds since 1970).
pub fn win_night_off(d: &[u8], now: u32) -> Option<Vec<u8>> {
    let was = win_night(d)?;
    if was == WinNight::Off {
        return None;
    }
    let on = d.get(23..25) == Some(&[0x10, 0x00]);
    let end = d.len() - 3;
    let mut inner = REC_MARK.to_vec();
    inner.extend_from_slice(&d[if on { 25 } else { 23 }..end]);
    let mut out = REC_HEAD.to_vec();
    let mut t = now;
    for i in 0..5 {
        out.push((t & 0x7F) as u8 | if i < 4 { 0x80 } else { 0 });
        t >>= 7;
    }
    out.extend_from_slice(&[0x2A, 0x2B, 0x0E, u8::try_from(inner.len()).ok()?]);
    out.extend_from_slice(&inner);
    out.extend_from_slice(&[0, 0, 0]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_a_schedule(start_hour: i32, end_hour: i32, hour: i32) -> State {
        let mut s = State::NEW;
        s.start(Config { schedule: true, start_hour, end_hour, ..Config::NEW }, hour);
        s
    }

    #[test]
    fn the_schedule_goes_over_midnight() {
        let mut s = on_a_schedule(21, 7, 20);
        assert!(!s.cfg.enabled);
        assert!(s.tick(21) && s.cfg.enabled);
        assert!(!s.tick(23) && !s.tick(0) && !s.tick(6) && s.cfg.enabled);
        assert!(s.tick(7) && !s.cfg.enabled);
        assert!(on_a_schedule(21, 7, 3).cfg.enabled);
    }

    #[test]
    fn a_schedule_within_a_day_and_one_without_length() {
        assert!(on_a_schedule(8, 17, 8).cfg.enabled);
        assert!(!on_a_schedule(8, 17, 17).cfg.enabled);
        assert!(!on_a_schedule(9, 9, 9).cfg.enabled);
    }

    #[test]
    fn what_was_switched_by_hand_stays_until_the_hours_change() {
        let mut s = on_a_schedule(21, 7, 12);
        s.cfg.enabled = true;
        assert!(!s.tick(13) && s.cfg.enabled);
        assert!(!s.tick(21) && s.cfg.enabled);
        s.cfg.enabled = false;
        assert!(!s.tick(22) && !s.cfg.enabled);
        assert!(!s.tick(7) && !s.cfg.enabled);
    }

    #[test]
    fn a_design_program_pauses_the_tint_and_not_the_setting() {
        let mut s = State::NEW;
        s.cfg.enabled = true;
        s.set_pause(true, " MyTool.exe ,,krita.exe");
        assert_eq!(s.foreground("Photoshop.exe"), Some(Tint::Now(false, 48)));
        assert_eq!(s.foreground("Photoshop.exe"), None);
        assert!(s.cfg.enabled);
        assert_eq!(s.foreground("mytool.exe"), Some(Tint::Now(false, 48)));
        assert_eq!(s.foreground("notepad.exe"), Some(Tint::Fade(true, 48)));
        assert_eq!(s.foreground("notepad.exe"), None);
        assert_eq!(s.foreground(""), None);
    }

    #[test]
    fn a_pause_ends_with_its_setting_and_with_the_light() {
        let mut s = State::NEW;
        s.cfg.enabled = true;
        s.foreground("gimp-3.exe");
        assert!(s.set_pause(false, ""));
        assert!(!s.set_pause(false, ""));
        assert_eq!(s.foreground("gimp-3.exe"), None);

        s.set_pause(true, "");
        s.foreground("gimp-3.exe");
        s.cfg.enabled = false;
        assert_eq!(s.foreground("notepad.exe"), None);
        assert_eq!(s.paused_for, None);
    }

    #[test]
    fn warmth_goes_from_daylight_to_amber() {
        assert_eq!((strength_to_kelvin(0), strength_to_kelvin(100), strength_to_kelvin(500)), (6500, 1500, 1500));
        assert_eq!(kelvin_rgb(6500), (1.0, 1.0, 1.0));
        let (r, g, b) = kelvin_rgb(1500);
        assert!(r == 1.0 && g < r && b < g);
    }
}
