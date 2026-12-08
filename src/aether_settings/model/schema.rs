//! Pure AetherRS Settings UI schema (pages, items, actions, search matching).

/// Live single On/Off switch backed by real Windows/process state (never split into separate Enable/Disable buttons).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LiveSwitch {
    /// Register or remove per-user Windows sign-in startup (`HKCU\...\Run\AetherRS`).
    Startup,
    /// Start or stop the silent background Resource Governor (`aethergov.exe`).
    Governor,
    /// Shuffle Windows Personalization desktop slideshow (`HKCU\Control Panel\Personalization\Desktop Slideshow\Shuffle`).
    SlideshowShuffle,
}

/// Live segmented choice backed directly by Windows HKCU Personalization Registry (2-way synced, 0 extra RAM).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LiveChoiceId {
    /// `HKCU\...\Explorer\Wallpapers\BackgroundType` (Picture / Solid color / Slideshow / Spotlight).
    BackgroundType,
    /// `HKCU\Control Panel\Desktop\WallpaperStyle` + `TileWallpaper` (Fill / Fit / Stretch / Tile / Center / Span).
    WallpaperFit,
    /// `HKCU\Control Panel\Colors\Background` solid color preset synced with `SetSysColors(COLOR_DESKTOP)`.
    SolidBgColor,
    /// `HKCU\Control Panel\Personalization\Desktop Slideshow\Interval` (ms).
    SlideshowInterval,
}

/// How an enabled AetherRS module coexists with its built-in Windows counterpart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModuleMode {
    /// Replace & stop/suppress the built-in Windows counterpart for maximum RAM savings.
    Replace,
    /// Run alongside the built-in Windows counterpart without closing it.
    SideBySide,
}

impl ModuleMode {
    pub fn as_index(self) -> usize {
        match self {
            ModuleMode::Replace => 0,
            ModuleMode::SideBySide => 1,
        }
    }

    pub fn from_index(i: usize) -> Self {
        if i == 1 { ModuleMode::SideBySide } else { ModuleMode::Replace }
    }

    pub fn as_ini(self) -> &'static str {
        match self {
            ModuleMode::Replace => "replace",
            ModuleMode::SideBySide => "sidebyside",
        }
    }

    pub fn from_ini(s: Option<&str>) -> Self {
        match s.map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("sidebyside") => ModuleMode::SideBySide,
            _ => ModuleMode::Replace,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ModuleMode::Replace => "AetherRS only",
            ModuleMode::SideBySide => "Side by Side",
        }
    }
}

/// Built-in AetherRS replacement app with smart bidirectional Windows counterpart handling.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppMod {
    Photos,
    Media,
    TaskMgr,
    Cleanup,
    Notepad,
    Calc,
    Clock,
    Snip,
    Paint,
    VolMixer,
    Copy,
    Admin,
    Search,
    Camera,
}

pub const ALL_APP_MODS: &[AppMod] = &[
    AppMod::Photos,
    AppMod::Media,
    AppMod::TaskMgr,
    AppMod::Cleanup,
    AppMod::Notepad,
    AppMod::Calc,
    AppMod::Clock,
    AppMod::Snip,
    AppMod::Paint,
    AppMod::VolMixer,
    AppMod::Copy,
    AppMod::Admin,
    AppMod::Search,
    AppMod::Camera,
];

impl AppMod {
    pub fn key(self) -> &'static str {
        match self {
            AppMod::Photos => "photos",
            AppMod::Media => "media",
            AppMod::TaskMgr => "taskmgr",
            AppMod::Cleanup => "cleanup",
            AppMod::Notepad => "notepad",
            AppMod::Calc => "calc",
            AppMod::Clock => "clock",
            AppMod::Snip => "snip",
            AppMod::Paint => "paint",
            AppMod::VolMixer => "volmixer",
            AppMod::Copy => "copy",
            AppMod::Admin => "admin",
            AppMod::Search => "search",
            AppMod::Camera => "camera",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AppMod::Photos => "Photos",
            AppMod::Media => "Media Player",
            AppMod::TaskMgr => "Task Manager",
            AppMod::Cleanup => "Disk Cleanup",
            AppMod::Notepad => "Notepad",
            AppMod::Calc => "Calculator",
            AppMod::Clock => "Clock",
            AppMod::Snip => "Snipping Tool",
            AppMod::Paint => "Paint",
            AppMod::VolMixer => "Volume Mixer",
            AppMod::Copy => "Copy Progress",
            AppMod::Admin => "System Tools",
            AppMod::Search => "Fast File Search",
            AppMod::Camera => "Camera",
        }
    }

    pub fn aether_exe(self) -> &'static str {
        match self {
            AppMod::Photos => "aetherphotos.exe",
            AppMod::Media => "aethermedia.exe",
            AppMod::TaskMgr => "aethertaskmgr.exe",
            AppMod::Cleanup => "aethercleanup.exe",
            AppMod::Notepad => "aethernotepad.exe",
            AppMod::Calc => "aethercalc.exe",
            AppMod::Clock => "aetherclock.exe",
            AppMod::Snip => "aethersnip.exe",
            AppMod::Paint => "aetherpaint.exe",
            AppMod::VolMixer => "aethervolmixer.exe",
            AppMod::Copy => "aethercopy.exe",
            AppMod::Admin => "aetheradmin.exe",
            AppMod::Search => "aethersearch.exe",
            AppMod::Camera => "aethercam.exe",
        }
    }

    /// Stock Windows counterparts to close gracefully when switching this app to `AetherRS only`.
    pub fn win_exes(self) -> &'static [&'static str] {
        match self {
            AppMod::Photos => &["Photos.exe", "Microsoft.Photos.exe"],
            AppMod::Media => &["Microsoft.Media.Player.exe", "Music.UI.exe", "Video.UI.exe"],
            AppMod::TaskMgr => &["Taskmgr.exe"],
            AppMod::Cleanup => &["cleanmgr.exe"],
            AppMod::Notepad => &["Notepad.exe"],
            AppMod::Calc => &["CalculatorApp.exe"],
            AppMod::Clock => &["Time.exe"],
            AppMod::Snip => &["SnippingTool.exe", "ScreenClippingHost.exe"],
            AppMod::Paint => &["mspaint.exe"],
            AppMod::VolMixer => &["SndVol.exe"],
            AppMod::Copy => &[],
            AppMod::Admin => &["mmc.exe", "regedit.exe"],
            AppMod::Search => &["SearchHost.exe"],
            AppMod::Camera => &["WindowsCamera.exe"],
        }
    }
}

/// A smart AetherRS module with a left-hand `[ AetherRS only | Side by Side ]` selector
/// and a right-hand unified `On / Off` switch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModuleId {
    /// AetherRS desktop shell vs Windows Explorer shell (`explorer.exe` + Windows hosts).
    Shell,
    /// AetherRS File Explorer (`aetherfiles.exe`) vs Windows File Explorer (`CabinetWClass`).
    Files,
    /// Any built-in AetherRS replacement app vs its built-in Windows counterpart.
    App(AppMod),
}

/// Control type of one settings row.
pub enum Kind {
    /// Sakelar 0/1.
    Toggle { def: bool },
    /// Choose one of several values (the value is stored, the label is shown).
    Choice { def: &'static str, opts: &'static [(&'static str, &'static str)] },
    /// Membership of a name in a comma-separated list (e.g. stopHosts).
    ListMember { item: &'static str },
    /// Unified single On/Off switch backed by live runtime/registry state.
    LiveToggle(LiveSwitch),
    /// Segmented choice backed live by Windows Personalization HKCU Registry (2-way sync).
    LiveChoice { id: LiveChoiceId, opts: &'static [(&'static str, &'static str)] },
    /// Unified smart module: `[ AetherRS only | Side by Side ]` on the left + `On / Off` switch on the right.
    SmartModule(ModuleId),
    /// 1-click Smart RAM Preset bar (`Max RAM Saver` | `Side by Side` | `Windows 11 Only`).
    SmartPreset,
    /// Continuous numeric slider (e.g. 0..=100 opacity percentage).
    Slider { def: i32, min: i32, max: i32, unit: &'static str },
    /// Action button.
    Action(Act),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    ClearRunHistory,
    OpenInstallFolder,
    OpenLog,
    OpenWindowsSettings,
    /// Settings > Default apps for the AetherRS app with this `[apps]` key.
    DefaultApps(&'static str),
    /// Launch a Windows CPL / ms-settings URI / AetherRS utility tool.
    LaunchTarget(&'static str),
    /// Show live primary display resolution, refresh rate, and DPI scaling.
    ShowDisplayInfo,
    /// Toggle system master audio mute via Core Audio and report current level.
    ToggleMasterMute,
    /// Toggle a Windows radio ("wifi" or "bluetooth") via WinRT Radio API.
    ToggleRadio(&'static str),
    /// Inspect live battery status and active Windows power plan.
    ShowPowerStatus,
    /// Switch active Windows power plan ("balanced", "high", or "saver").
    SetPowerPlan(&'static str),
    /// Show live RAM usage, Explorer status, Task Manager routing, and Resource Governor state.
    ShowSystemMode,
    /// Run one Resource Governor optimization pass now (`aethergov.exe apply`).
    GovApplyNow,
    /// Restore normal EcoQoS / RAM / GPU priority on all user processes (`aethergov.exe restore`).
    GovRestore,
    /// Sign in to Google Calendar via browser OAuth 2.0 PKCE (DPAPI encrypted local token).
    CalSignInGoogle,
    /// Sign in to Microsoft Outlook / 365 via browser OAuth 2.0 PKCE (DPAPI encrypted local token).
    CalSignInMicrosoft,
    /// Open or create `calendar-login.ini` to configure Google / Microsoft OAuth Desktop Client IDs.
    OpenCalendarOAuth,
    /// Sign out all connected Google / Microsoft OAuth calendar accounts.
    CalSignOut,
    /// Open or create `calendars.txt` for Google Calendar, Microsoft Outlook/365, Apple iCloud, or local `.ics` feeds.
    OpenCalendarFeeds,
    /// Ask the running shell to refresh all synced iCal feeds immediately.
    SyncCalendars,
    /// Toggle Desktop Widget Edit Mode on the running shell/widgets host (widgets stay locked outside Edit Mode).
    EditDesktopWidgets,
    /// Open or create `widgets.ini` in Notepad for advanced layout & style customization.
    OpenWidgetsIni,
    /// Apply a built-in desktop widget layout preset ("minimal", "productivity", "power", or "reset").
    ApplyWidgetPreset(&'static str),
    /// Check GitHub Releases natively via WinHttp for a newer AetherRS version.
    CheckUpdates,
    /// Export all AetherRS settings, widgets, tags, and session into a single backup file.
    ExportBackup,
    /// Restore all AetherRS settings, widgets, tags, and session from a backup file.
    ImportBackup,
    /// Pick a desktop wallpaper image via Windows File Open dialog (updates Windows & AetherRS).
    ChooseWallpaper,
    /// Pick a slideshow folder via Windows Folder picker (writes Windows `SlideshowDirectoryPath1` & switches to Slideshow).
    ChooseSlideshowFolder,
    /// Advance to the next Slideshow or Spotlight background immediately.
    NextBackground,
}

/// Enable condition: the row is editable only when `[sec] key` equals `want` (default `def` when the key is missing).
#[derive(Clone, Copy)]
pub struct Req {
    pub sec: &'static str,
    pub key: &'static str,
    pub want: &'static str,
    pub def: &'static str,
}

pub struct Item {
    pub sec: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub kind: Kind,
    /// Group subheading; consecutive rows with the same group appear under one subheading.
    pub group: &'static str,
    pub req: Option<Req>,
}

impl Item {
    fn g(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }

    fn req(mut self, sec: &'static str, key: &'static str, want: &'static str, def: &'static str) -> Self {
        self.req = Some(Req { sec, key, want, def });
        self
    }

    /// Keys that can be reset to default (toggles, choices, and app/file smart modules).
    pub fn resettable(&self) -> bool {
        matches!(
            self.kind,
            Kind::Toggle { .. }
                | Kind::Choice { .. }
                | Kind::SmartModule(ModuleId::Files | ModuleId::App(_))
        )
    }
}

pub struct Page {
    pub id: &'static str,
    /// Glyph Segoe Fluent Icons.
    pub icon: char,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub items: Vec<Item>,
}

const FILE_TERMINAL_OPTS: &[(&str, &str)] = &[
    ("", "Automatic"),
    ("powershell", "Windows PowerShell"),
    ("cmd", "CMD"),
];
const FILE_TERMINAL_OPTS_WITH_PWSH: &[(&str, &str)] = &[
    ("", "Automatic"),
    ("pwsh", "PowerShell 7"),
    ("powershell", "Windows PowerShell"),
    ("cmd", "CMD"),
];
const FILE_TERMINAL_OPTS_WITH_NU: &[(&str, &str)] = &[
    ("", "Automatic (Nushell if installed)"),
    ("nu", "Nushell"),
    ("powershell", "Windows PowerShell"),
    ("cmd", "CMD"),
];
const FILE_TERMINAL_OPTS_WITH_NU_AND_PWSH: &[(&str, &str)] = &[
    ("", "Automatic (Nushell if installed)"),
    ("nu", "Nushell"),
    ("pwsh", "PowerShell 7"),
    ("powershell", "Windows PowerShell"),
    ("cmd", "CMD"),
];

fn file_terminal_opts() -> &'static [(&'static str, &'static str)] {
    match (
        crate::terminal_shell::nushell_path().is_some(),
        crate::terminal_shell::find_program("pwsh.exe").is_some(),
    ) {
        (true, true) => FILE_TERMINAL_OPTS_WITH_NU_AND_PWSH,
        (true, false) => FILE_TERMINAL_OPTS_WITH_NU,
        (false, true) => FILE_TERMINAL_OPTS_WITH_PWSH,
        (false, false) => FILE_TERMINAL_OPTS,
    }
}

fn item(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, kind: Kind) -> Item {
    Item { sec, key, title, desc, kind, group: "", req: None }
}

fn t(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
    item(sec, key, title, desc, Kind::Toggle { def })
}

fn choice(
    sec: &'static str,
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    def: &'static str,
    opts: &'static [(&'static str, &'static str)],
) -> Item {
    item(sec, key, title, desc, Kind::Choice { def, opts })
}

fn act(a: Act, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::Action(a))
}

fn live(sw: LiveSwitch, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::LiveToggle(sw))
}

fn live_choice(
    id: LiveChoiceId,
    opts: &'static [(&'static str, &'static str)],
    title: &'static str,
    desc: &'static str,
) -> Item {
    item("", "", title, desc, Kind::LiveChoice { id, opts })
}

pub(super) const BG_TYPE_OPTS: &[(&str, &str)] = &[("0", "Picture"), ("1", "Solid"), ("2", "Slideshow"), ("3", "Spotlight")];
pub(super) const BG_FIT_OPTS: &[(&str, &str)] = &[("10", "Fill"), ("6", "Fit"), ("2", "Stretch"), ("-1", "Tile"), ("0", "Center"), ("22", "Span")];
pub(super) const BG_SOLID_OPTS: &[(&str, &str)] = &[
    ("15 17 23", "Obsidian"),
    ("19 34 56", "Midnight"),
    ("30 41 59", "Slate"),
    ("13 43 36", "Emerald"),
    ("35 22 51", "Plum"),
    ("48 18 28", "Crimson"),
];
pub(super) const BG_INTERVAL_OPTS: &[(&str, &str)] = &[
    ("60000", "1m"),
    ("600000", "10m"),
    ("1800000", "30m"),
    ("3600000", "1h"),
    ("21600000", "6h"),
    ("86400000", "1d"),
];

fn smart(m: ModuleId, title: &'static str, desc: &'static str) -> Item {
    let (sec, key) = match m {
        ModuleId::Shell => ("shell", "shell_mode"),
        ModuleId::Files => ("files", "own"),
        ModuleId::App(a) => ("apps", a.key()),
    };
    item(sec, key, title, desc, Kind::SmartModule(m))
}

fn stop(name: &'static str, title: &'static str, desc: &'static str) -> Item {
    item("shell", "stopHosts", title, desc, Kind::ListMember { item: name })
}

const FS_OPTS: &[(&str, &str)] = &[("0", "Hide"), ("1", "Status"), ("2", "All")];
const WG_GRID_OPTS: &[(&str, &str)] = &[("8", "8 px"), ("16", "16 px"), ("24", "24 px"), ("32", "32 px")];

/// All pages. The order defines the left navigation.
pub fn pages() -> Vec<Page> {
    let notch = |i: Item| i.req("shell", "notch", "1", "1");
    vec![
        Page {
            id: "home",
            icon: '\u{E80F}',
            title: "Home",
            subtitle: "One-switch On/Off control, smart Windows replacement vs Side by Side, and maximum RAM savings",
            items: vec![
                smart(
                    ModuleId::Shell,
                    "AetherRS Desktop Shell",
                    "AetherRS only stops Explorer & background hosts (max RAM savings); Off restores Windows 11 first",
                )
                .g("AetherRS Control"),
                live(
                    LiveSwitch::Startup,
                    "Start with Windows",
                    "Run AetherRS automatically at Windows sign-in using your selected Shell mode above",
                )
                .g("AetherRS Control"),
                item(
                    "",
                    "",
                    "Smart RAM Preset",
                    "One-click mode for Shell, File Explorer, and all apps: max RAM savings, Side by Side, or Windows 11 only",
                    Kind::SmartPreset,
                )
                .g("AetherRS Control"),
                act(
                    Act::ShowSystemMode,
                    "Check live status",
                    "Inspect live RAM usage, Explorer mode, startup status, active apps, and Resource Governor",
                )
                .g("AetherRS Control"),
                smart(
                    ModuleId::Files,
                    "File Explorer",
                    "AetherRS only closes Windows Explorer windows to save RAM; Off closes AetherRS Files",
                )
                .g("Core Modules"),
                smart(
                    ModuleId::App(AppMod::TaskMgr),
                    "Task Manager",
                    "AetherRS only replaces Taskmgr.exe for lower RAM; Side by Side keeps both usable",
                )
                .g("Core Modules"),
                live(
                    LiveSwitch::Governor,
                    "Resource Governor (RAM optimizer)",
                    "Automatically trim idle background apps via EcoQoS & working-set optimization",
                )
                .g("Core Modules"),
                act(
                    Act::LaunchTarget("aetherfiles.exe"),
                    "Open AetherRS File Explorer",
                    "Open tabbed AetherRS File Explorer with embedded ConPTY terminal",
                )
                .g("Quick Launch"),
                act(
                    Act::LaunchTarget("aethertaskmgr.exe"),
                    "Open AetherRS Task Manager",
                    "Inspect live CPU, RAM, GPU, disk, network, processes, and startup apps",
                )
                .g("Quick Launch"),
                t(
                    "shell",
                    "autoupdate",
                    "Automatic updates",
                    "Automatically check GitHub Releases on startup and download/install newer AetherRS versions",
                    true,
                )
                .g("Backup & Updates"),
                act(
                    Act::CheckUpdates,
                    "Check & install updates",
                    "Query GitHub Releases natively via WinHttp and download/launch AetherRS-Setup.exe if a newer version exists",
                )
                .g("Backup & Updates"),
                act(
                    Act::ExportBackup,
                    "Export settings backup",
                    "Save settings.ini, widgets.ini, file-tags.ini, and shortcuts into AetherRS-Backup.aether on Desktop",
                )
                .g("Backup & Updates"),
                act(
                    Act::ImportBackup,
                    "Import settings backup",
                    "Restore all AetherRS configuration files from Desktop\\AetherRS-Backup.aether",
                )
                .g("Backup & Updates"),
            ],
        },
        Page {
            id: "appearance",
            icon: '\u{E790}',
            title: "Appearance",
            subtitle: "Theme, glass, background, and AetherRS icon size",
            items: vec![
                item("shell", "theme", "Theme", "Colors of the dock, Start, panels, notch, and this app", Kind::Choice {
                    def: "dark",
                    opts: &[("dark", "Dark"), ("light", "Light"), ("system", "Follow Windows")],
                })
                .g("Colors"),
                item("files", "surface", "File Explorer surface", "Choose Mica, Glassmorphism (Acrylic), or Solid backdrop for AetherRS File Explorer", Kind::Choice {
                    def: "mica",
                    opts: &[("mica", "Mica"), ("glass", "Glassmorphism"), ("solid", "Solid")],
                })
                .g("File Explorer"),
                item("files", "opacity", "File Explorer opacity", "Drag freely from 20% translucent glass to 100% solid", Kind::Slider {
                    def: 100,
                    min: 20,
                    max: 100,
                    unit: "%",
                })
                .g("File Explorer"),
                t(
                    "files",
                    "tags_bar",
                    "Top toolbar Tags button",
                    "Show a synced Tags dropdown button on the File Explorer top toolbar (can be turned on/off)",
                    true,
                )
                .g("File Explorer"),
                t("shell", "glass", "Glass effect", "Mica/glass background on the dock and panels (also off while Windows Transparency effects is off)", true).g("Effects"),
                t("shell", "small", "Small icons", "More compact dock and pills", false).g("Effects"),
                live_choice(
                    LiveChoiceId::BackgroundType,
                    BG_TYPE_OPTS,
                    "Personalize your background",
                    "2-way synced directly with Windows Personalization > Background (zero extra RAM)",
                )
                .g("Background"),
                act(
                    Act::ChooseWallpaper,
                    "Choose a picture",
                    "Browse for an image file and set it as both the Windows and AetherRS wallpaper",
                )
                .g("Background"),
                live_choice(
                    LiveChoiceId::WallpaperFit,
                    BG_FIT_OPTS,
                    "Choose a fit for your desktop image",
                    "Synced directly with Windows Personalization wallpaper fit style",
                )
                .g("Background"),
                live_choice(
                    LiveChoiceId::SolidBgColor,
                    BG_SOLID_OPTS,
                    "Solid background color",
                    "Switch to Solid color and sync directly with Windows desktop color",
                )
                .g("Background"),
                act(
                    Act::ChooseSlideshowFolder,
                    "Choose a picture album for slideshow",
                    "Pick a folder and write it directly to Windows Slideshow settings",
                )
                .g("Background"),
                live_choice(
                    LiveChoiceId::SlideshowInterval,
                    BG_INTERVAL_OPTS,
                    "Change picture every",
                    "Slideshow interval synced with Windows Personalization > Background",
                )
                .g("Background"),
                live(
                    LiveSwitch::SlideshowShuffle,
                    "Shuffle the picture order",
                    "Play slideshow pictures in random order (synced with Windows Personalization)",
                )
                .g("Background"),
                act(
                    Act::NextBackground,
                    "Next desktop background",
                    "Advance immediately to the next Slideshow or Windows Spotlight picture",
                )
                .g("Background"),
                act(
                    Act::LaunchTarget("ms-settings:personalization-background"),
                    "Windows Personalization > Background",
                    "Open Windows Background settings directly (changes sync automatically both ways)",
                )
                .g("Background"),
                t(
                    "shell",
                    "wallsync",
                    "Update the Windows wallpaper",
                    "Each slideshow or Spotlight picture AetherRS shows also becomes the Windows wallpaper",
                    true,
                )
                .g("Background"),
                t(
                    "shell",
                    "wallpaperapps",
                    "Live wallpaper apps",
                    "Let Wallpaper Engine, Lively, and similar apps draw behind the desktop icons",
                    true,
                )
                .g("Background"),
            ],
        },
        Page {
            id: "dock",
            icon: '\u{E75B}',
            title: "Dock & taskbar",
            subtitle: "Bottom bar style and contents",
            items: vec![
                item("shell", "mode", "Bar style", "Shape of the app bar at the bottom of the screen", Kind::Choice {
                    def: "1",
                    opts: &[("0", "Segmented"), ("1", "Dock"), ("2", "Classic")],
                })
                .g("Bar"),
                item("shell", "tbstyle", "Taskbar translucency", "Auto uses live transparency over Wallpaper Engine / live wallpapers and Mica over static wallpapers", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Auto"), ("1", "Live screen"), ("2", "Static wallpaper"), ("3", "Solid")],
                })
                .g("Appearance"),
                item("shell", "tbopacity", "Taskbar opacity", "Drag freely from 0% clear glass to 100% solid opaque", Kind::Slider {
                    def: 70,
                    min: 0,
                    max: 100,
                    unit: "%",
                })
                .g("Appearance"),
                item("shell", "tbcolormode", "Taskbar color", "Adapt color from wallpaper, keep neutral theme surface, or pick a custom solid tint", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Adaptive"), ("1", "Neutral"), ("2", "Custom")],
                })
                .g("Appearance"),
                item("shell", "tbcolor", "Custom taskbar tint", "Custom color used when Taskbar color is set to Custom", Kind::Choice {
                    def: "12162E",
                    opts: &[("12162E", "Midnight"), ("0B0D14", "Obsidian"), ("1E1B4B", "Indigo"), ("064E3B", "Emerald"), ("3B0764", "Violet"), ("F8FAFC", "Snow")],
                })
                .g("Appearance")
                .req("shell", "tbcolormode", "2", "0"),
                item("shell", "animpreset", "Animation preset", "Quality adds satisfying spring transitions at native monitor Hz; Performance keeps fast crisp animations; Off disables animations", Kind::Choice {
                    def: "performance",
                    opts: &[("quality", "Quality"), ("performance", "Performance"), ("off", "Off")],
                })
                .g("Motion & animations"),
                t("shell", "search", "Search button", "Show the search button on the bar", true).g("Bar"),
                t("shell", "trayclock", "Tray clock", "Time and date in the right corner of the bar", true).g("Bar"),
                item("shell", "clockfmt", "Clock format", "Follow Windows regional time or force 24-hour / 12-hour", Kind::Choice {
                    def: "0",
                    opts: &[("0", "System"), ("1", "24-hour"), ("2", "12-hour")],
                })
                .g("Clock & date"),
                t("shell", "clocksec", "Show seconds", "Display live seconds on the taskbar and desktop clock", false)
                    .g("Clock & date"),
                item("shell", "clocktz", "Time zone label", "Auto adapts globally (WIB/WITA/WIT, JST, EST, CET...), or show UTC offset / hide", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Auto"), ("1", "UTC offset"), ("2", "Hidden")],
                })
                .g("Clock & date"),
                item("shell", "clockdate", "Date format", "Follow your Windows locale or pick a compact numeric/ISO date", Kind::Choice {
                    def: "0",
                    opts: &[("0", "System"), ("1", "Short date"), ("2", "ISO")],
                })
                .g("Clock & date"),
                act(Act::LaunchTarget("ms-settings:dateandtime"), "Windows date & time", "Change system clock, time zone, or region (taskbar updates instantly)")
                    .g("Clock & date"),
                t("calendar", "notchalerts", "Notch calendar alerts & countdown", "Show imminent meetings in the Notch peek and alert 10 minutes before start", true)
                    .g("Calendar sync"),
                act(Act::CalSignInGoogle, "Sign in with Google Calendar", "Browser OAuth 2.0 PKCE sign-in — syncs Google Calendar directly to Notch & Taskbar (encrypted locally)")
                    .g("Calendar sync"),
                act(Act::CalSignInMicrosoft, "Sign in with Microsoft Outlook", "Browser OAuth 2.0 PKCE sign-in — syncs Outlook / Microsoft 365 directly to Notch & Taskbar")
                    .g("Calendar sync"),
                act(Act::OpenCalendarOAuth, "Configure OAuth Client IDs", "Open calendar-login.ini to set your Google or Microsoft Desktop OAuth Client ID")
                    .g("Calendar sync"),
                act(Act::CalSignOut, "Sign out calendar accounts", "Remove saved Google & Microsoft OAuth tokens from this PC")
                    .g("Calendar sync"),
                act(Act::OpenCalendarFeeds, "Connect iCal feeds (.ics)", "Optional: paste Apple iCloud, Nextcloud, or private .ics URLs in calendars.txt")
                    .g("Calendar sync"),
                act(Act::SyncCalendars, "Sync calendars now", "Fetch all signed-in accounts and iCal feeds immediately and refresh Taskbar Calendar + Notch")
                    .g("Calendar sync"),
                t("shell", "dockrun", "Separate running apps", "Unpinned apps are separated by a divider", true)
                    .g("Running apps")
                    .req("shell", "mode", "1", "1"),
                t("shell", "segrun", "Running app pills", "Unpinned apps get their own pill", true)
                    .g("Running apps")
                    .req("shell", "mode", "0", "1"),
                t("shell", "widgets", "Desktop widgets", "Modular native widgets on the desktop (right-click desktop or any widget to add & customize)", true).g("Desktop"),
                t("shell", "desklayer", "Widgets below windows", "Widgets stay on the desktop layer and never cover apps", true)
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                t("widgets", "snap", "Snap widgets to grid", "Align dragged widgets cleanly to an invisible desktop grid", true)
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                item("widgets", "grid", "Widget grid spacing", "Grid step size used when snap-to-grid is enabled", Kind::Choice { def: "16", opts: WG_GRID_OPTS })
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                act(Act::EditDesktopWidgets, "Edit desktop widgets", "Enter desktop Edit Mode to drag or resize widgets; widgets stay locked outside Edit Mode")
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                act(Act::ApplyWidgetPreset("productivity"), "Apply Productivity widget layout", "Enable Digital Clock, Calendar, Upcoming Agenda, and Quick Notes")
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                act(Act::ApplyWidgetPreset("power"), "Apply Power widget layout", "Enable System Monitor, Clock, Upcoming Agenda, Quick Launch, and Battery")
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                act(Act::OpenWidgetsIni, "Edit widgets.ini (advanced)", "Customize exact coordinates, surface style, opacity, corners, and custom #RRGGBB accents")
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
                act(Act::ApplyWidgetPreset("reset"), "Reset desktop widget layout", "Restore default System Monitor + Calendar placement and visual styles")
                    .g("Desktop")
                    .req("shell", "widgets", "1", "1"),
            ],
        },
        Page {
            id: "notch",
            icon: '\u{E8BD}',
            title: "Notch",
            subtitle: "Media island, HUD, lyrics, and notifications at the top edge",
            items: vec![
                t("shell", "notch", "Notch", "Enable the notch at the top center of the screen", true).g("General"),
                item("shell", "notchstyle", "Notch appearance", "Follow default shell theme, clear transparent glass, solid surface, wallpaper accent, or custom color", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Default"), ("1", "Transparent"), ("2", "Solid"), ("3", "Accent"), ("4", "Custom")],
                })
                .g("Appearance"),
                item("shell", "notchopacity", "Notch opacity", "Drag freely from 0% clear glass to 100% solid opaque (synced with Notch)", Kind::Slider {
                    def: 84,
                    min: 0,
                    max: 100,
                    unit: "%",
                })
                .g("Appearance"),
                item("shell", "notchcolor", "Notch custom color", "Color tint when Notch appearance is set to Custom", Kind::Choice {
                    def: "141828",
                    opts: &[("141828", "Midnight"), ("080A10", "Pitch Black"), ("1E293B", "Slate"), ("1E1B4B", "Indigo"), ("F4F6FC", "Frost")],
                })
                .g("Appearance")
                .req("shell", "notchstyle", "4", "0"),
                notch(t("shell", "notchhud", "System HUD", "Volume, brightness, battery, and messages appear in the notch", true)).g("General"),
                notch(t("shell", "notchalways", "Always show the notch line", "Do not auto-hide", false)).g("General"),
                notch(t("shell", "notchlive", "Persistent media island", "Media stays visible instead of only peeking when the track changes", false)).g("Media"),
                notch(t("shell", "notchcompact", "Compact island", "Hide the track title in the media island", false)).g("Media"),
                notch(t("shell", "notchlyrics", "Synced lyrics", "Fetch lyrics from LRCLIB while music plays", true)).g("Media"),
                notch(t("shell", "notchmedtemp", "Temporary media", "The media island only appears briefly", false)).g("Media"),
                notch(t("shell", "notchnotif", "Notifications in the notch", "Show app notifications in the notch", true)).g("Notifications"),
                t("shell", "notchonly", "Notch only", "Hide Windows notification banners (restored when turned off)", false)
                    .g("Notifications")
                    .req("shell", "notchnotif", "1", "1"),
                notch(item("shell", "notchfsvideo", "During full-screen video", "Hide completely, status only, or media too", Kind::Choice { def: "1", opts: FS_OPTS }))
                    .g("Full screen"),
                notch(item("shell", "notchfsgame", "During full-screen games", "Hide completely, status only, or media too", Kind::Choice { def: "1", opts: FS_OPTS }))
                    .g("Full screen"),
            ],
        },
        Page {
            id: "input",
            icon: '\u{E765}',
            title: "Input & shortcuts",
            subtitle: "Windows key, gestures, and game detection",
            items: vec![
                t("shell", "winkey", "Windows key", "The Windows key opens AetherRS Start", true).g("Keyboard"),
                t("gestures", "enabled", "Touchpad gestures", "Three/four-finger gestures for Task View and the desktop", true).g("Touchpad"),
                t("shell", "gamehook", "Game mode", "Reduce distractions while a game is running", true).g("Games"),
            ],
        },
        Page {
            id: "search",
            icon: '\u{E721}',
            title: "Search & Run",
            subtitle: "Start search and Run mode (Win+R)",
            items: vec![
                item("start", "side_card", "Start side panel", "Right-hand card in Start menu: customizable Quick access (default), NectarLink phone companion, or hidden", Kind::Choice {
                    def: "shortcuts",
                    opts: &[
                        ("shortcuts", "Quick access (customizable)"),
                        ("nectarlink", "NectarLink (phone link)"),
                        ("none", "Hidden (wider Pinned grid)"),
                    ],
                })
                .g("Start menu"),
                item("search", "web", "Web search engine", "Used by the \"Search the web\" row in Start", Kind::Choice {
                    def: "https://www.google.com/search?q=",
                    opts: &[
                        ("https://www.google.com/search?q=", "Google"),
                        ("https://www.bing.com/search?q=", "Bing"),
                        ("https://duckduckgo.com/?q=", "DuckDuckGo"),
                        ("https://search.brave.com/search?q=", "Brave"),
                    ],
                })
                .g("Web"),
                act(Act::ClearRunHistory, "Clear Run history", "Clear the Win+R command history (up/down arrows)").g("Run"),
                act(Act::LaunchTarget("aethersearch.exe"), "Fast File Search (Win+Shift+F)", "Open instant file search across your user folder or C:\\ NTFS index").g("Fast File Search"),
            ],
        },
        Page {
            id: "files",
            icon: '\u{E8B7}',
            title: "File Explorer",
            subtitle: "Smart switch between AetherRS File Explorer and Windows File Explorer (replace or side-by-side)",
            items: vec![
                smart(
                    ModuleId::Files,
                    "AetherRS File Explorer",
                    "AetherRS only replaces Win+E & closes Windows Explorer folders; Side by Side keeps both; Off closes AetherRS Files",
                )
                .g("File manager"),
                item("files", "terminal", "Built-in terminal (Ctrl+Shift+`)", "Optional shells appear here when installed; reopen Settings after installing one", Kind::Choice {
                    def: "",
                    opts: file_terminal_opts(),
                })
                .g("File manager")
                .req("files", "own", "1", "1"),
                t("files", "checkboxes", "Item check boxes", "Select items with check boxes, like Dolphin's selection mode (Ctrl+Shift+Space)", false)
                    .g("File manager")
                    .req("files", "own", "1", "1"),
            ],
        },
        Page {
            id: "apps",
            icon: '\u{E71D}',
            title: "Apps",
            subtitle: "Turn each lightweight AetherRS app On/Off and pick AetherRS only (stops Windows app for RAM) or Side by Side",
            items: vec![
                smart(
                    ModuleId::App(AppMod::Photos),
                    "Photos",
                    "Fast D2D image viewer (~30 MB on 4K, ~2 MB idle vs ~200 MB Windows Photos)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Media),
                    "Media Player",
                    "Lightweight music & video player (~12 MB vs ~150 MB Windows Media Player)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::TaskMgr),
                    "Task Manager",
                    "Ctrl+Shift+Esc, Win+X, dock & startup monitor (~12 MB vs ~60 MB Taskmgr)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Cleanup),
                    "Disk Cleanup & Storage",
                    "Clean temporary files, caches & inspect storage usage",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Notepad),
                    "Notepad",
                    "Multi-tab native text & code editor (~6 MB vs ~70 MB WinUI Notepad)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Calc),
                    "Calculator",
                    "Standard, Scientific, Programmer & unit converter (~5 MB vs ~55 MB Windows Calc)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Clock),
                    "Clock",
                    "Focus, Timer, Alarms, Stopwatch & World Clock (~5 MB vs ~50 MB Windows Clock)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Snip),
                    "Snipping Tool",
                    "Instant screenshot & annotation editor (~8 MB vs ~85 MB Windows Snipping Tool)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Paint),
                    "Paint",
                    "Fast raster image editor (~9 MB vs ~80 MB Windows Paint)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::VolMixer),
                    "Volume Mixer",
                    "Master & per-app audio sliders via Core Audio",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Copy),
                    "Copy / Move Progress Dialog",
                    "Real-time throughput graph for File Explorer transfers",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Admin),
                    "System & MMC Tools",
                    "Services, Event Viewer, Registry, Device Manager & Disk Management",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Search),
                    "Fast File Search",
                    "Indexed disk-wide search (AetherRS only also stops heavy SearchHost.exe)",
                )
                .g("AetherRS apps"),
                smart(
                    ModuleId::App(AppMod::Camera),
                    "Camera",
                    "Lightweight Media Foundation webcam & photo capture (~12 MB vs ~90 MB)",
                )
                .g("AetherRS apps"),
                act(Act::DefaultApps("photos"), "Default apps for Photos", "Choose AetherRS Photos as the default for picture files in Windows Settings")
                    .g("Defaults"),
                act(
                    Act::DefaultApps("media"),
                    "Default apps for Media Player",
                    "Choose AetherRS Media Player as the default for music and video files in Windows Settings",
                )
                .g("Defaults"),
                act(
                    Act::DefaultApps("notepad"),
                    "Default apps for Notepad",
                    "Choose AetherRS Notepad as the default for text files in Windows Settings",
                )
                .g("Defaults"),
            ],
        },
        Page {
            id: "performance",
            icon: '\u{E9D9}',
            title: "Performance & RAM",
            subtitle: "Smart RAM presets, Shell & Explorer replacement, and background Resource Governor",
            items: vec![
                item(
                    "",
                    "",
                    "Smart RAM Preset",
                    "Switch all modules together: Max RAM Saver (replace Windows), Side by Side, or Windows 11 Only",
                    Kind::SmartPreset,
                )
                .g("Explorer & Shell Mode"),
                act(
                    Act::ShowSystemMode,
                    "Live RAM, Explorer & Task Manager status",
                    "Check current memory usage, Explorer shell mode, active modules, and Resource Governor state",
                )
                .g("Explorer & Shell Mode"),
                smart(
                    ModuleId::Shell,
                    "AetherRS Desktop Shell",
                    "AetherRS only stops Explorer & Windows hosts (~250-450 MB saved); Off restores Windows 11 first",
                )
                .g("Explorer & Shell Mode"),
                smart(
                    ModuleId::Files,
                    "AetherRS File Explorer",
                    "AetherRS only closes Windows Explorer windows; Side by Side keeps both; Off closes AetherRS Files",
                )
                .g("Explorer & Shell Mode"),
                smart(
                    ModuleId::App(AppMod::TaskMgr),
                    "AetherRS Task Manager",
                    "AetherRS only replaces Taskmgr.exe; Side by Side keeps both; Off closes AetherRS Task Manager",
                )
                .g("Explorer & Shell Mode"),
                live(
                    LiveSwitch::Governor,
                    "Resource Governor",
                    "Run silent background RAM & EcoQoS optimizer (Off stops it and restores normal Windows priorities)",
                )
                .g("RAM & Resource Governor"),
                choice(
                    "governor",
                    "profile",
                    "RAM optimization profile",
                    "Set how early the Resource Governor trims idle background apps under RAM pressure (Off disables throttling)",
                    "balanced",
                    &[
                        ("off", "Off"),
                        ("light", "Light (1.5 GB)"),
                        ("balanced", "Balanced (2.5 GB)"),
                        ("aggressive", "Aggressive (4.0 GB)"),
                    ],
                )
                .g("RAM & Resource Governor"),
                t(
                    "governor",
                    "eco_qos",
                    "EcoQoS background CPU throttling",
                    "Place idle background processes into Windows Efficiency Mode (EcoQoS) to save CPU and battery",
                    true,
                )
                .g("RAM & Resource Governor"),
                t(
                    "governor",
                    "mem_priority",
                    "Background RAM priority trimming",
                    "Lower memory page priority for inactive background apps when RAM gets tight",
                    true,
                )
                .g("RAM & Resource Governor"),
                t(
                    "governor",
                    "gpu_priority",
                    "Background GPU priority throttling",
                    "Lower GPU scheduling priority for background apps (games, launchers, and anti-cheat stay exempt)",
                    true,
                )
                .g("RAM & Resource Governor"),
                choice(
                    "governor",
                    "interval",
                    "Governor check interval",
                    "How often the background Resource Governor checks available RAM and active windows",
                    "5",
                    &[("3", "3 s"), ("5", "5 s"), ("10", "10 s"), ("15", "15 s")],
                )
                .g("RAM & Resource Governor"),
                act(
                    Act::GovApplyNow,
                    "Optimize background RAM now",
                    "Run one immediate Resource Governor pass on inactive background processes",
                )
                .g("RAM & Resource Governor"),
                act(
                    Act::GovRestore,
                    "Restore normal process priorities",
                    "Reset EcoQoS, RAM, and GPU priorities of all user processes back to Windows defaults",
                )
                .g("RAM & Resource Governor"),
                act(
                    Act::LaunchTarget("aethercleanup.exe"),
                    "Open Disk Cleanup & Storage",
                    "Inspect storage usage and clean caches or temporary files",
                )
                .g("RAM & Resource Governor"),
            ],
        },
        Page {
            id: "system",
            icon: '\u{E770}',
            title: "System",
            subtitle: "Windows apps, background processes that are stopped, and AetherRS files",
            items: vec![
                t(
                    "shell",
                    "uwphost",
                    "Open Windows apps seamlessly",
                    "Settings, Camera, Calculator, and other built-in Windows apps open in full shell mode. Explorer runs hidden only while one is open",
                    true,
                )
                .g("Windows apps"),
                stop("SearchHost.exe", "Stop SearchHost", "Windows Search (replaced by AetherRS search)").g("Windows background processes"),
                stop("StartMenuExperienceHost.exe", "Stop Windows Start", "Built-in Start (replaced by AetherRS Start)").g("Windows background processes"),
                stop("ShellExperienceHost.exe", "Stop ShellExperienceHost", "Built-in Windows panels (clock, notifications)").g("Windows background processes"),
                stop("ShellHost.exe", "Stop ShellHost", "Built-in Windows Quick Settings").g("Windows background processes"),
                stop("CrossDeviceResume.exe", "Stop CrossDeviceResume", "Resume from your phone").g("Windows background processes"),
                stop("AppActions.exe", "Stop AppActions", "Windows app actions").g("Windows background processes"),
                stop("SDXHelper.exe", "Stop SDXHelper", "Office helper").g("Windows background processes"),
                stop("SpotifyLauncher.exe", "Stop SpotifyLauncher", "Spotify background launcher").g("Windows background processes"),
                act(Act::ShowPowerStatus, "Battery & active power plan", "Inspect AC/battery percentage and current Windows power scheme").g("Power & Battery"),
                act(Act::SetPowerPlan("balanced"), "Balanced power plan", "Switch Windows power scheme to Balanced (recommended)").g("Power & Battery"),
                act(Act::SetPowerPlan("high"), "High performance plan", "Switch Windows power scheme to High performance").g("Power & Battery"),
                act(Act::SetPowerPlan("saver"), "Power saver plan", "Switch Windows power scheme to Power saver for longer battery life").g("Power & Battery"),
                act(Act::OpenInstallFolder, "Install folder", "Open the folder where AetherRS is installed").g("Files & diagnostics"),
                act(Act::OpenLog, "Shell log", "Open boot.log for diagnostics").g("Files & diagnostics"),
                act(Act::OpenWindowsSettings, "Windows Settings", "Open the built-in Windows Settings (separate from AetherRS)").g("Files & diagnostics"),
            ],
        },
        Page {
            id: "display",
            icon: '\u{E7F4}',
            title: "Display & Sound",
            subtitle: "Monitors, scaling, output devices, and per-app audio levels",
            items: vec![
                act(Act::ShowDisplayInfo, "Current display mode", "Inspect active monitor resolution, refresh rate, and DPI scaling").g("Display"),
                act(Act::LaunchTarget("ms-settings:display"), "Display resolution & scaling", "Adjust monitor layout, refresh rate, HDR, and DPI scaling").g("Display"),
                act(Act::LaunchTarget("ms-settings:nightlight"), "Night light", "Reduce blue light in the evening").g("Display"),
                act(Act::ToggleMasterMute, "Toggle master mute", "Mute or unmute the default audio output device directly via Core Audio").g("Sound"),
                act(Act::LaunchTarget("aethervolmixer.exe"), "Volume Mixer", "Open AetherRS Volume Mixer for master and per-app volume sliders").g("Sound"),
                act(Act::LaunchTarget("mmsys.cpl"), "Sound devices (Win32)", "Manage playback, recording devices, and spatial audio").g("Sound"),
            ],
        },
        Page {
            id: "network",
            icon: '\u{E839}',
            title: "Network & Bluetooth",
            subtitle: "Wi-Fi, Ethernet adapters, VPN, proxy, and paired Bluetooth devices",
            items: vec![
                act(Act::ToggleRadio("wifi"), "Toggle Wi-Fi radio", "Turn the wireless adapter on or off directly via Windows Radio API").g("Network"),
                act(Act::LaunchTarget("ms-settings:network-wifi"), "Wi-Fi networks", "Connect to wireless networks and manage saved profiles").g("Network"),
                act(Act::LaunchTarget("ncpa.cpl"), "Network adapters (Win32)", "Configure IPv4/IPv6, DNS, and Ethernet/Wi-Fi adapters").g("Network"),
                act(Act::ToggleRadio("bluetooth"), "Toggle Bluetooth radio", "Turn the Bluetooth adapter on or off directly via Windows Radio API").g("Bluetooth"),
                act(Act::LaunchTarget("ms-settings:bluetooth"), "Bluetooth & devices", "Pair headphones, controllers, phones, and keyboards").g("Bluetooth"),
                act(Act::CheckUpdates, "Check for AetherRS updates", "Check GitHub Releases natively via WinHttp for newer AetherRS builds").g("Updates"),
                act(Act::LaunchTarget("ms-settings:windowsupdate"), "Windows Update", "Check for OS security and driver updates").g("Updates"),
                act(Act::LaunchTarget("aethercleanup.exe"), "Disk Cleanup & Storage", "Inspect storage usage and clean temporary files").g("Storage"),
                act(Act::LaunchTarget("aetheradmin.exe"), "System Tools (Services / Events / Devices)", "Open AetherRS System Tools for Services, Event Viewer, Registry, Devices, and Disks").g("Administration"),
            ],
        },
    ]
}

/// Normalize text for search: lowercase, no punctuation.
fn norm(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect()
}

/// Match the query against the title, description, group, or page title. Every query word must be present.
pub fn matches(page: &Page, it: &Item, query: &str) -> bool {
    let hay = norm(&format!("{} {} {} {}", it.title, it.desc, it.group, page.title));
    norm(query).split_whitespace().all(|w| hay.contains(w))
}

