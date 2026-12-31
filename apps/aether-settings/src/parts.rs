//! The parts of AetherRS that can be left out. The setup offers them, and Settings adds one that is missing.

/// A part that can be left out.
pub struct Program {
    pub exes: &'static [&'static str],
    /// Where settings.ini says whether AetherRS uses it.
    pub switch: (&'static str, &'static str),
    pub name: &'static str,
    pub about: &'static str,
    /// The switch on the simple page: 0 notch, 1 widgets, 2 File Explorer, 3 apps.
    pub group: u8,
    /// Takes the place of a part of Windows that doesn't run when AetherRS is the only desktop. Leaving it out is
    /// possible, but then something is missing.
    pub recommended: bool,
}

const fn app(exes: &'static [&'static str], key: &'static str, name: &'static str, about: &'static str) -> Program {
    Program { exes, switch: ("apps", key), name, about, group: 3, recommended: false }
}

/// Small extras: they have a switch of their own on the simple page.
const fn extra(exes: &'static [&'static str], key: &'static str, name: &'static str, about: &'static str) -> Program {
    Program { exes, switch: ("apps", key), name, about, group: 4, recommended: false }
}

pub const PROGRAMS: [Program; 19] = [
    Program { exes: &["aetherisland.exe", "aether-island-ctl.exe"], switch: ("shell", "notch"), name: "Aether Island", about: "Music and quick news at the top of the screen", group: 0, recommended: true },
    Program { exes: &["aetherwidgets.exe"], switch: ("shell", "widgets"), name: "Widgets", about: "Weather, calendar and more on the desktop", group: 1, recommended: true },
    Program { exes: &["aetherfiles.exe"], switch: ("files", "own"), name: "File Explorer", about: "Tabs, tags, fast search, and Windows shell namespace compatibility", group: 2, recommended: true },
    Program { exes: &["aethersearch.exe"], switch: ("apps", "search"), name: "Fast File Search", about: "Find any file in an instant", group: 2, recommended: true },
    Program { exes: &["aethercopy.exe"], switch: ("apps", "copy"), name: "Copy progress", about: "Speed and time left when copying files", group: 2, recommended: true },
    app(&["aethertaskmgr.exe"], "taskmgr", "Task Manager", "Running apps and performance"),
    app(&["aethercleanup.exe"], "cleanup", "Disk Cleanup", "Free up storage space"),
    app(&["aethernotepad.exe"], "notepad", "Notepad", "Text and code in tabs"),
    extra(&["aethercalc.exe"], "calc", "Calculator", "Standard, scientific, programmer, and units"),
    app(&["aetherclock.exe"], "clock", "Clock", "Timers, alarms, stopwatch, and focus"),
    app(&["aethercalendar.exe"], "calendar", "Aether Calendar", "Events, tasks, and reminders on this PC"),
    Program { recommended: true, ..app(&["aethersnip.exe"], "snip", "Snipping Tool", "Take and mark up screenshots") },
    app(&["aetherphotos.exe"], "photos", "Photos", "View and crop pictures"),
    app(&["aethermedia.exe"], "media", "Media Player", "Music and videos"),
    extra(&["aethercam.exe"], "camera", "Camera", "Take photos and videos"),
    extra(&["aetherrecorder.exe"], "recorder", "Sound Recorder", "Record and play voice notes"),
    Program { recommended: true, ..app(&["aethervolmixer.exe"], "volmixer", "Volume Mixer", "Set the volume of each app") },
    extra(&["aethertools.exe"], "tools", "Daily Tools", "PDF files, scanning, backup, and QR codes"),
    // Its switch only says that it is there; whether something moves is set under Background, and off at first.
    extra(&["aetherwall.exe"], "livewall", "Live wallpaper", "A video or a calm scene behind the icons"),
];

/// The part with this name: its key in settings.ini, or its program with or without "aether" and ".exe".
pub fn part(n: &str) -> Option<usize> {
    PROGRAMS.iter().position(|p| {
        let exe = p.exes[0].trim_start_matches("aether").trim_end_matches(".exe");
        n.eq_ignore_ascii_case(p.switch.1) || n.eq_ignore_ascii_case(exe) || n.eq_ignore_ascii_case(p.exes[0])
    })
}
