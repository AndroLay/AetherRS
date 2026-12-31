//! What the installer can decide: the parts of AetherRS, how it runs, and a first look.
//! A new installation starts from the defaults. An update starts from what is set on this PC and changes only what was touched.

use std::path::{Path, PathBuf};

use super::InstallModules;
use crate::ini::IniStore;
use crate::wide::{pcw, to_wide_z};

/// A part that can be left out.
pub struct Program {
    pub exes: &'static [&'static str],
    /// Where settings.ini says whether AetherRS uses it.
    pub switch: (&'static str, &'static str),
    pub name: &'static str,
    pub about: &'static str,
    /// The switch on the simple page: 0 notch, 1 widgets, 2 File Explorer, 3 apps.
    pub group: u8,
    /// True when this component integrates with Windows Explorer / shell namespace components (O2).
    pub explorer_dep: bool,
}

const fn app(exes: &'static [&'static str], key: &'static str, name: &'static str, about: &'static str) -> Program {
    Program { exes, switch: ("apps", key), name, about, group: 3, explorer_dep: false }
}

/// Tier 3 Optional Extras (frozen utilities, unchecked by default on fresh install).
const fn extra(exes: &'static [&'static str], key: &'static str, name: &'static str, about: &'static str) -> Program {
    Program { exes, switch: ("apps", key), name, about, group: 4, explorer_dep: false }
}

pub const PROGRAMS: [Program; 20] = [
    Program { exes: &["aetherisland.exe", "aether-island-ctl.exe"], switch: ("shell", "notch"), name: "Aether Island", about: "Music and quick news at the top of the screen", group: 0, explorer_dep: false },
    Program { exes: &["aetherwidgets.exe"], switch: ("shell", "widgets"), name: "Widgets", about: "Weather, calendar and more on the desktop", group: 1, explorer_dep: false },
    Program { exes: &["aetherfiles.exe"], switch: ("files", "own"), name: "File Explorer", about: "Tabs, tags, fast search, and Windows shell namespace compatibility", group: 2, explorer_dep: true },
    Program { exes: &["aethersearch.exe"], switch: ("apps", "search"), name: "Fast File Search", about: "Find any file in an instant", group: 2, explorer_dep: false },
    Program { exes: &["aethercopy.exe"], switch: ("apps", "copy"), name: "Copy progress", about: "Speed and time left when copying files", group: 2, explorer_dep: false },
    app(&["aethertaskmgr.exe"], "taskmgr", "Task Manager", "Running apps and performance"),
    app(&["aetheradmin.exe"], "admin", "System Tools", "Services, events, registry, devices, and disks"),
    app(&["aethercleanup.exe"], "cleanup", "Disk Cleanup", "Free up storage space"),
    app(&["aethernotepad.exe"], "notepad", "Notepad", "Text and code in tabs"),
    extra(&["aethercalc.exe"], "calc", "Calculator", "Standard, scientific, programmer, and units"),
    app(&["aetherclock.exe"], "clock", "Clock", "Timers, alarms, stopwatch, and focus"),
    app(&["aethercalendar.exe"], "calendar", "Aether Calendar", "Events, tasks, and reminders on this PC"),
    app(&["aethersnip.exe"], "snip", "Snipping Tool", "Take and mark up screenshots"),
    app(&["aetherphotos.exe"], "photos", "Photos", "View and crop pictures"),
    app(&["aethermedia.exe"], "media", "Media Player", "Music and videos"),
    extra(&["aethercam.exe"], "camera", "Camera", "Take photos and videos"),
    extra(&["aetherrecorder.exe"], "recorder", "Sound Recorder", "Record and play voice notes"),
    app(&["aethervolmixer.exe"], "volmixer", "Volume Mixer", "Set the volume of each app"),
    extra(&["aethertools.exe"], "tools", "Daily Tools", "PDF files, scanning, backup, and QR codes"),
    // Its switch only says that it is there; whether something moves is set under Background, and off at first.
    extra(&["aetherwall.exe"], "livewall", "Live wallpaper", "A video or a calm scene behind the icons"),
];

/// A value in settings.ini that can be chosen before AetherRS starts for the first time.
pub struct Setting {
    /// The tab of the advanced page.
    pub tab: u8,
    pub key: (&'static str, &'static str),
    pub name: &'static str,
    pub about: &'static str,
    /// What a new installation has.
    pub def: u8,
    /// (value, label). Without labels it is a switch: off, on.
    pub opts: &'static [(&'static str, &'static str)],
}

const SWITCH: &[(&str, &str)] = &[("0", ""), ("1", "")];

impl Setting {
    pub fn is_switch(&self) -> bool {
        self.opts[0].1.is_empty()
    }
}

const fn on(tab: u8, sect: &'static str, key: &'static str, name: &'static str, about: &'static str) -> Setting {
    Setting { tab, key: (sect, key), name, about, def: 1, opts: SWITCH }
}

/// How AetherRS runs: the first of `SETTINGS`.
pub const MODE: usize = 0;

pub const SETTINGS: [Setting; 13] = [
    Setting {
        tab: 0, key: ("shell", "shell_mode"), name: "How it runs", about: "Full desktop, alongside Windows, or only AetherRS apps without replacing the desktop", def: 0,
        opts: &[("replace", "Only AetherRS"), ("sidebyside", "Alongside Windows"), ("appsonly", "Apps only")],
    },
    Setting {
        tab: 2, key: ("shell", "theme"), name: "Theme", about: "For AetherRS and its apps", def: 2,
        opts: &[("dark", "Dark"), ("light", "Light"), ("system", "Same as Windows")],
    },
    Setting {
        tab: 2, key: ("shell", "mode"), name: "Taskbar", about: "The shape of the taskbar", def: 1,
        opts: &[("0", "Segmented"), ("1", "Dock"), ("2", "Classic"), ("3", "Top bar and dock")],
    },
    Setting {
        tab: 2, key: ("shell", "tbcolormode"), name: "Taskbar color", about: "Follows your wallpaper or stays neutral", def: 0,
        opts: &[("0", "Wallpaper"), ("1", "Neutral")],
    },
    Setting {
        tab: 2, key: ("shell", "alttab"), name: "Alt+Tab style", about: "How open windows look while you switch", def: 0,
        opts: &[("0", "Previews"), ("1", "App icons"), ("2", "Left reel"), ("3", "Carousel"), ("4", "List")],
    },
    Setting {
        tab: 2, key: ("shell", "animpreset"), name: "Animations", about: "Quality is the smoothest, Fast is the lightest", def: 1,
        opts: &[("quality", "Quality"), ("performance", "Fast"), ("off", "Off")],
    },
    on(2, "shell", "glass", "Glass effect", "See-through background on the taskbar and panels"),
    on(3, "shell", "winkey", "Windows key opens AetherRS Start", "Turn off to open the Windows Start menu instead"),
    on(3, "shell", "notchonly", "Hide Windows banners", "Show notifications only in the notch"),
    on(3, "shell", "notchdownloads", "Show downloads", "Progress of browsers, Steam, and other apps, and a button to open the file when it is done"),
    on(3, "shell", "notchlyrics", "Synced lyrics", "Get lyrics from LRCLIB while music plays"),
    on(3, "calendar", "notchalerts", "Meeting reminders", "A card 10 minutes before an event and when it begins, with Snooze and Done"),
    on(3, "shell", "uwphost", "Open Windows apps", "Lets Settings, Store, and other Windows apps run without Explorer"),
];

/// No option fits: settings.ini has a value that is only offered in Settings.
pub const OTHER: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub mods: InstallModules,
    /// Per setting: which option is chosen.
    pub picks: [u8; SETTINGS.len()],
    /// Settings chosen by hand. Only these are written.
    touched: u32,
    pub with_windows: bool,
    pub shortcut: bool,
    pub restore_point: bool,
    /// V31: Turn off Windows built-in Widgets via official HKLM policy (default ON on fresh install,
    /// preserved on upgrades).
    pub disable_win_widgets: bool,
    /// AetherRS starts with Windows already.
    started: bool,
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

impl Default for Plan {
    fn default() -> Self {
        Self {
            mods: InstallModules::default(),
            picks: std::array::from_fn(|i| SETTINGS[i].def),
            touched: 0,
            with_windows: false,
            shortcut: true,
            restore_point: false,
            disable_win_widgets: true,
            started: false,
        }
    }
}

impl Plan {
    /// What an update starts from: the parts and settings as they are now.
    pub fn of(dir: &Path) -> Self {
        let ini = IniStore::from_path(dir.join("settings.ini"));
        let started = crate::reg::get_string(RUN, "AetherRS").is_some_and(|v| !v.trim().is_empty());
        let shortcut = super::start_menu_dir().is_some_and(|d| d.join("AetherRS.lnk").is_file());
        // Preserve existing user choice on upgrades: never re-disable if the user turned Windows Widgets back on.
        let disable_win_widgets = crate::win_widgets_policy::owned_by_aether();
        Self { with_windows: started, started, shortcut, disable_win_widgets, ..Self::read(dir, &ini) }
    }

    fn read(dir: &Path, ini: &IniStore) -> Self {
        let mut p = Self::default();
        for (i, a) in PROGRAMS.iter().enumerate() {
            let off = ini.get(a.switch.0, a.switch.1).is_some_and(|v| v.trim() == "0");
            let present = a.exes.iter().any(|e| dir.join(e).is_file());
            if a.group == 4 {
                // Tier 3 Optional Extras: preserve installed extras on upgrade without marking user-touched.
                if present && !off {
                    p.mods.set_initial(i, true);
                }
            } else if off && !present {
                // Left out on purpose: switched off and not there. A part that is new in this version comes along.
                p.mods.set_initial(i, false);
            }
        }
        for (i, s) in SETTINGS.iter().enumerate() {
            if let Some(v) = ini.get(s.key.0, s.key.1).filter(|v| !v.trim().is_empty()) {
                p.picks[i] = s.opts.iter().position(|o| o.0.eq_ignore_ascii_case(v.trim())).map_or(OTHER, |n| n as u8);
            }
        }
        p
    }

    pub fn pick(&mut self, setting: usize, option: u8) {
        self.picks[setting] = option;
        self.touched |= 1 << setting;
    }

    pub fn flip(&mut self, setting: usize) {
        self.pick(setting, u8::from(self.picks[setting] != 1));
    }

    /// Full: Windows' own desktop is not started.
    pub fn full_shell(&self) -> bool {
        self.picks[MODE] == 0
    }

    /// Apps only: Windows keeps desktop, taskbar, and Start; only AetherRS apps stand in for Windows apps.
    pub fn apps_only(&self) -> bool {
        self.picks[MODE] == 2
    }

    /// `section.key=value` from the command line; false when the installer doesn't offer it.
    pub fn set_text(&mut self, s: &str) -> bool {
        let Some((key, value)) = s.split_once('=') else { return false };
        for (i, a) in SETTINGS.iter().enumerate() {
            if key.trim().eq_ignore_ascii_case(&format!("{}.{}", a.key.0, a.key.1)) {
                let found = a.opts.iter().position(|o| o.0.eq_ignore_ascii_case(value.trim()));
                if let Some(n) = found {
                    self.pick(i, n as u8);
                }
                return found.is_some();
            }
        }
        false
    }

    /// `calc,notepad` from the command line: parts to leave out. False when one is unknown.
    pub fn leave_out(&mut self, names: &str) -> bool {
        names.split(',').map(str::trim).filter(|n| !n.is_empty()).all(|n| {
            let i = PROGRAMS.iter().position(|p| {
                let exe = p.exes[0].trim_start_matches("aether").trim_end_matches(".exe");
                n.eq_ignore_ascii_case(p.switch.1) || n.eq_ignore_ascii_case(exe) || n.eq_ignore_ascii_case(p.exes[0])
            });
            if let Some(i) = i {
                self.mods.set(i, false);
            }
            i.is_some()
        })
    }

    /// After the files are in place.
    pub fn apply(&self, dir: &Path) {
        self.write(dir);
        if self.apps_only() {
            crate::reg::delete_value(RUN, "AetherRS");
            aether_shell_core::takeover::logon_task::remove();
            aether_shell_core::programs::apps::sync();
            aether_shell_core::takeover::handlers::sync(false);
            aether_shell_core::takeover::apps_triggers::sync(dir, self.with_windows);
        } else {
            aether_shell_core::takeover::apps_triggers::remove_all();
            if self.with_windows {
                super::start_with_windows(dir, self.full_shell());
            } else if self.started {
                crate::reg::delete_value(RUN, "AetherRS");
                aether_shell_core::takeover::logon_task::remove();
            }
            aether_shell_core::programs::apps::sync();
        }
        if !self.shortcut {
            super::remove_start_menu_shortcuts();
        }
    }

    fn write(&self, dir: &Path) {
        let ini = IniStore::from_path(dir.join("settings.ini"));
        let before = Self::read(dir, &ini);
        for (i, a) in PROGRAMS.iter().enumerate() {
            if !self.mods.has(i) {
                if before.mods.has(i) || a.exes.iter().any(|e| dir.join(e).is_file()) {
                    let _ = ini.set(a.switch.0, a.switch.1, "0");
                    for e in a.exes {
                        put_away(&dir.join(e));
                    }
                }
            } else if self.mods.woken(i) || !before.mods.has(i) {
                let _ = ini.set(a.switch.0, a.switch.1, "1");
            }
        }
        for (i, s) in SETTINGS.iter().enumerate() {
            if self.touched & (1 << i) != 0 {
                if let Some(o) = s.opts.get(self.picks[i] as usize) {
                    let _ = ini.set(s.key.0, s.key.1, o.0);
                }
            }
        }
    }
}

/// Remove a program. One that runs right now is only renamed; the next update clears it.
fn put_away(exe: &Path) {
    if exe.is_file() && std::fs::remove_file(exe).is_err() {
        let old = exe.with_extension("exe.prev");
        let _ = std::fs::remove_file(&old);
        aether_core::save::noted("installer: put away", std::fs::rename(exe, &old));
    }
}

/// The folder AetherRS goes to when `chosen` was picked, or why it can't.
pub fn folder(chosen: &Path) -> Result<PathBuf, &'static str> {
    const NO: &str = "Windows does not allow AetherRS in this folder. Pick another one.";
    const DRIVE: &str = "Pick a folder on a drive that is always connected.";
    let named = chosen.file_name().is_some_and(|n| n.eq_ignore_ascii_case("AetherRS"));
    let dir = if named { chosen.to_path_buf() } else { chosen.join("AetherRS") };
    let text = dir.to_string_lossy().to_string();
    // A letter and a colon: not a network folder.
    if text.as_bytes().get(1) != Some(&b':') {
        return Err(DRIVE);
    }
    let root = to_wide_z(&format!("{}\\", &text[..2]));
    // DRIVE_FIXED
    if unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(pcw(&root)) } != 3 {
        return Err(DRIVE);
    }
    if let Some(win) = std::env::var_os("SystemRoot") {
        if text.to_ascii_lowercase().starts_with(&win.to_string_lossy().to_ascii_lowercase()) {
            return Err(NO);
        }
    }
    let there = dir.is_dir();
    let probe = dir.join(".aetherrs-write-check");
    let ok = std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    if !there {
        let _ = std::fs::remove_dir(&dir);
    }
    if ok { Ok(dir) } else { Err(NO) }
}

/// Free bytes on the drive of `dir`.
pub fn free_space(dir: &Path) -> Option<u64> {
    let there = dir.ancestors().find(|d| d.is_dir())?;
    let mut free = 0u64;
    let path = to_wide_z(&there.to_string_lossy());
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(pcw(&path), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aether_plan_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every program belongs to exactly one part, and the core belongs to none.
    #[test]
    fn parts_are_whole() {
        let mut seen: Vec<&str> = PROGRAMS.iter().flat_map(|p| p.exes.iter().copied()).collect();
        assert!(seen.iter().all(|e| super::super::PAYLOAD_EXES.contains(e)));
        seen.sort_unstable();
        let n = seen.len();
        seen.dedup();
        assert_eq!(n, seen.len());
        for core in ["aethershell.exe", "aetherboot.exe", "aetherguard.exe", "aethersettings.exe", "aethersetup.exe", "aether.exe"] {
            assert!(!seen.contains(&core), "{core} must always be installed");
        }
        assert!(SETTINGS.iter().all(|s| (s.def as usize) < s.opts.len()));
        assert_eq!(SETTINGS[MODE].key.1, "shell_mode");
    }

    #[test]
    fn an_update_changes_only_what_was_touched() {
        let d = place("touch");
        std::fs::write(d.join("settings.ini"), "[shell]\r\ntheme=light\r\ntbcolormode=2\r\nmine=7\r\n").unwrap();
        for p in &PROGRAMS {
            std::fs::write(d.join(p.exes[0]), b"x").unwrap();
        }
        let ini = IniStore::from_path(d.join("settings.ini"));
        let mut p = Plan::read(&d, &ini);
        assert_eq!((p.picks[1], p.picks[3]), (1, OTHER));
        let before = std::fs::read_to_string(&ini.path).unwrap();
        p.write(&d);
        assert_eq!(std::fs::read_to_string(&ini.path).unwrap(), before, "nothing touched, nothing written");

        assert!(p.set_text("shell.alttab=3") && !p.set_text("shell.alttab=99") && !p.set_text("shell.nothing=1"));
        assert!(p.leave_out("calc, notepad") && !p.leave_out("minesweeper"));
        p.write(&d);
        assert_eq!(ini.get("shell", "alttab").as_deref(), Some("3"));
        assert_eq!(ini.get("shell", "tbcolormode").as_deref(), Some("2"), "a value the installer doesn't know stays");
        assert_eq!(ini.get("shell", "mine").as_deref(), Some("7"));
        assert_eq!(ini.get("apps", "calc").as_deref(), Some("0"));
        assert!(!d.join("aethercalc.exe").exists() && d.join("aetherclock.exe").exists());

        // The next update keeps it out, and brings it back when it is switched on.
        let mut q = Plan::read(&d, &ini);
        let calc = PROGRAMS.iter().position(|p| p.switch.1 == "calc").unwrap();
        assert!(!q.mods.has(calc) && !q.mods.includes("aethercalc.exe") && q.mods.group(3));
        q.mods.set(calc, true);
        q.write(&d);
        assert_eq!(ini.get("apps", "calc").as_deref(), Some("1"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn folders_are_checked() {
        let d = place("folder");
        assert_eq!(folder(&d).unwrap(), d.join("AetherRS"));
        assert!(!d.join("AetherRS").exists(), "looking leaves nothing behind");
        assert_eq!(folder(&d.join("aetherrs")).unwrap(), d.join("aetherrs"));
        assert!(folder(Path::new(r"\\server\share")).is_err());
        assert!(folder(&PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("Temp")).is_err());
        assert!(free_space(&d.join("not").join("yet")).unwrap() > 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
