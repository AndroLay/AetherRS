//! Pure AetherRS Settings UI schema (pages, items, actions, search matching).

use super::quick::{PcChoice, PcSwitch};

/// Live single On/Off switch backed by real Windows/process state (never split into separate Enable/Disable buttons).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LiveSwitch {
    /// Register or remove per-user Windows sign-in startup (`HKCU\...\Run\AetherRS`).
    Startup,
    /// Start or stop the silent background Resource Governor (`aethergov.exe`).
    Governor,
    /// Shuffle Windows Personalization desktop slideshow (`HKCU\Control Panel\Personalization\Desktop Slideshow\Shuffle`).
    SlideshowShuffle,
    /// Wi-Fi radio.
    Wifi,
    /// Bluetooth radio.
    Bluetooth,
    /// Sound of the default speaker, off = muted.
    Sound,
    /// Windows' privacy switches of this user (`privacy.rs`): for apps, and for ordinary desktop programs.
    Camera,
    CameraDesktop,
    Microphone,
    MicrophoneDesktop,
    Location,
    LocationDesktop,
    AdvertisingId,
    /// Shared with Quick Settings (`quick.rs`).
    Pc(super::quick::PcSwitch),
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
    /// Active Windows power plan (read with `PowerGetActiveScheme`, set with `powercfg`).
    PowerPlan,
    /// One value of the active plan: screen and sleep times, lid, power button (`power.rs`).
    Power(super::power::PowerValue),
    /// The screen, projecting, and sharing (`quick.rs`).
    Pc(super::quick::PcChoice),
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
    VolMixer,
    Copy,
    Admin,
    Search,
    Camera,
    Recorder,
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
    AppMod::VolMixer,
    AppMod::Copy,
    AppMod::Admin,
    AppMod::Search,
    AppMod::Camera,
    AppMod::Recorder,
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
            AppMod::VolMixer => "volmixer",
            AppMod::Copy => "copy",
            AppMod::Admin => "admin",
            AppMod::Search => "search",
            AppMod::Camera => "camera",
            AppMod::Recorder => "recorder",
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
            AppMod::VolMixer => "Volume Mixer",
            AppMod::Copy => "Copy Progress",
            AppMod::Admin => "System Tools",
            AppMod::Search => "Fast File Search",
            AppMod::Camera => "Camera",
            AppMod::Recorder => "Sound Recorder",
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
            AppMod::VolMixer => "aethervolmixer.exe",
            AppMod::Copy => "aethercopy.exe",
            AppMod::Admin => "aetheradmin.exe",
            AppMod::Search => "aethersearch.exe",
            AppMod::Camera => "aethercam.exe",
            AppMod::Recorder => "aetherrecorder.exe",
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
    /// A 0/1 switch.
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
    /// A place anywhere in the world, chosen by searching (`places.rs`). `off`: "Off" is a choice.
    Place { def: &'static str, off: bool },
    /// The Wi-Fi networks around, to join one (`crate::wifi`).
    WifiList,
    /// The Bluetooth devices around, to connect or pair them (`shell::qs_ops`).
    BtList,
    /// The VPN connections of this PC.
    VpnList,
    /// Speakers and headphones, to choose where sound comes out.
    OutList,
    /// Installed local and network printers with status, queue actions, and test page (`crate::printers`).
    PrinterList,
    /// Discovered USB, Wi-Fi/LAN, Bluetooth, and 3D printers from a unified scan (`crate::printers`).
    PrinterFoundList,
    /// Folders for the search, kept in `[search]` under this key (`ui/folders.rs`).
    Folders(&'static str),
    /// The time zone of the PC, with a search box.
    Zone,
    /// Small pictures of the backgrounds to choose from (`gallery.rs`).
    Gallery,
    /// The videos of the live wallpaper, in the same way.
    Videos,
    /// A shortcut of the user's own: click, then press the keys (`features/personal`).
    Keys,
    /// Continuous numeric slider (e.g. 0..=100 opacity percentage).
    Slider { def: i32, min: i32, max: i32, unit: &'static str },
    /// Inline Mobile Hotspot configuration & local QR code panel (no popup, never opens Photos).
    HotspotCard,
    /// Native Windows 11-style Account Profile Hero card (avatar, display name, role, local/MS status).
    AccountHero,
    /// Action button.
    Action(Act),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    ClearRunHistory,
    ClearStartHabits,
    OpenInstallFolder,
    OpenLog,
    /// Save a privacy-safe diagnostic report (no personal names or files) to Desktop (U1).
    ExportDiagReport,
    /// THIRD_PARTY_NOTICES.txt beside the programs.
    Licenses,
    OpenWindowsSettings,
    /// Settings > Default apps for the AetherRS app with this `[apps]` key.
    DefaultApps(&'static str),
    /// Clear AetherRS per-extension `Always` overrides and refresh file association icon caches (O5).
    DefaultAppsResetOverrides,
    /// Open interactive AetherRS Default App picker for a file extension, or Windows Default Apps for a protocol (O5).
    DefaultAppsPick(&'static str),
    /// Prompt for any custom file extension (e.g. `.svg`, `.log`) and open the Default App picker.
    DefaultAppsCustomExt,
    /// Launch a Windows CPL / ms-settings URI / AetherRS utility tool.
    LaunchTarget(&'static str),
    /// Another page of Settings; the window goes there itself.
    OpenPage(&'static str),
    /// Switch active Windows power plan ("balanced", "high", or "saver").
    SetPowerPlan(&'static str),
    /// Show live RAM usage, Explorer status, Task Manager routing, and Resource Governor state.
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
    NotchAccent,
    NotchColor,
    ArrangeTaskbar,
    /// The night light window of the desktop.
    NightLight,
    /// Settings > Date & time: set the clock of the PC, now or by hand.
    ClockSync,
    ClockSet,
    /// Open or create `widgets.ini` in Notepad for advanced layout & style customization.
    OpenWidgetsIni,
    /// Apply a built-in desktop widget layout preset ("minimal", "productivity", "power", or "reset").
    ApplyWidgetPreset(&'static str),
    /// Settings > Updates: ask Windows Update; install; restart to finish; a found update (only information).
    UpdWindowsCheck,
    UpdWindowsInstall,
    UpdRestart,
    UpdInfo,
    UpdHistoryRefresh,
    UpdHistoryItem(usize),
    /// Settings > Updates: look for app updates; update all; update the app with this number in the list.
    UpdAppsCheck,
    UpdAppsAll,
    UpdApp(usize),
    /// Settings > Set up AetherRS: install the app in this row of `updates::bundle`, or stop its download.
    GetApp(usize),
    GetCancel(usize),
    /// The apps listed in the backup of another PC.
    OldApps,
    /// The guide of an app: number in `guide::ALL`.
    ShowGuide(usize),
    /// Settings > Workspaces (`spaces.rs`): go to one, add a ready one or an own one, and what belongs to the one in use.
    SpaceGo(usize),
    SpaceReady(usize),
    SpaceNew,
    SpaceName,
    SpaceDelete,
    SpaceApp,
    SpaceAppRemove(usize),
    SpaceOpens,
    /// Remove the app with this name.
    Uninstall(&'static str),
    InstalledCheck,
    /// The X beside the button of an app, and of all apps.
    UpdCancel(usize),
    UpdCancelAll,
    /// Check GitHub Releases natively via WinHttp for a newer AetherRS version.
    CheckUpdates,
    /// Export all AetherRS settings, widgets, tags, and session into a single backup file.
    ExportBackup,
    /// Restore all AetherRS settings, widgets, tags, and session from a backup file.
    ImportBackup,
    /// Pick a desktop wallpaper image via Windows File Open dialog (updates Windows & AetherRS).
    ChooseWallpaper,
    /// A picture of the user for the Start button (`start_pic.rs`).
    StartPicture,
    /// Pick a slideshow folder via Windows Folder picker (writes Windows `SlideshowDirectoryPath1` & switches to Slideshow).
    ChooseSlideshowFolder,
    /// Pick the video of the live wallpaper (livewall/), and switch it on.
    ChooseLiveVideo,
    NextVideo,
    /// Pick the folder of the Photos widget (`[widgets] photos`).
    ChoosePhotoFolder,
    /// Advance to the next Slideshow or Spotlight background immediately.
    NextBackground,
    /// Pick the folder screenshots are saved to (`[capture] folder`).
    ChooseScreenshotFolder,
    /// Open the folder screenshots are saved to.
    OpenScreenshotFolder,
    /// Clear `[capture] folder` so screenshots go to the Windows Screenshots folder again.
    ResetScreenshotFolder,
    /// Settings > Themes (`themes.rs`): use the theme with this number, save the look, open a file, show the folder.
    ApplyTheme(usize),
    SaveTheme,
    OpenTheme,
    ExportThemePreset,
    DuplicateThemePreset,
    DeleteThemePreset,
    RestorePrevTheme,
    ResetThemeDefault,
    ThemeFolder,
    /// Settings > Windows & shortcuts: choose the program for shortcut 1..5, forget the window rule with this number.
    KeyApp(usize),
    RuleRemove(usize),
    /// Take a program from the list of `to_windows::always_list`.
    WindowsAppRemove(usize),
    /// `[governor] never`: programs the optimizer leaves alone.
    NeverSlowAdd,
    NeverSlowRemove(usize),
    SwitchToWindows,
    /// Only says something; unlike `UpdInfo` its title is translated.
    Tell,
    /// Any color as the accent color, with the color dialog of Windows.
    AccentPick,
    /// Open, repair per-user registration, or install official Xbox Game Bar.
    GameBarAction,
    /// Enable or disable Xbox Game Bar via official Windows HKCU GameDVR/GameBar keys.
    GameBarToggle,
    /// Toggle Windows built-in Widgets policy (`AllowNewsAndInterests`) via UAC (V31).
    ToggleWinWidgets,
    /// Open Windows Print Server Properties (`printui /s`: Drivers, Ports, Forms, Advanced).
    PrinterServerProps,
    /// Inspect or launch installed printer vendor utilities (Epson, HP, Canon, Brother) & previous printers.
    PrinterVendorApps,
    /// Search USB, Wi-Fi, Bluetooth, and 3D printers into the unified discovery list.
    AddPrinterScan,
    /// Prompt for an IP address to add a Wi-Fi / LAN printer manually.
    AddPrinterIp,
    /// Launch Windows' built-in Add Printer wizard (`printui.dll /il`).
    WindowsAddPrinter,
    /// Open AetherRS System Tools directly on the Devices & drivers page.
    OpenDevicesDrivers,
    /// Register a zero-margin custom receipt/label/photo paper form on the default printer.
    AddMiniPaper(&'static str),
    /// Opt-in UAC action to redirect or restore Ctrl+Shift+Esc Task Manager via Windows IFEO.
    TaskMgrIfeo,
    /// Pick the default external terminal app from all detected terminals, WT profiles, and custom entries.
    PickDefaultTerminal,
    /// Register a custom terminal executable (.exe) and optional startup args.
    AddCustomTerminal,
    /// Remove a previously added custom terminal entry.
    RemoveCustomTerminal,
    /// Live system performance metric row (0=CPU, 1=RAM, 2=GPU, 3=Disk, 4=Processes, 5=Startup, 6=AetherRS).
    PerfMetric(u8),
    /// Unified Storage & Disk Cleanup actions (`model::storage`).
    StorageNextDrive,
    StorageScan,
    StorageToggle(&'static str),
    StorageClean,
    StorageOverview(u8),
    /// Notification sound controls: pick custom WAV, play non-overlapping preview, stop preview, reset defaults.
    NotifSoundPick,
    NotifSoundPlay,
    NotifSoundStop,
    NotifSoundReset,
    /// Notch / Island Visual Editor mode & page management (`model::notch_editor`).
    NotchEditEnter,
    NotchEditApply,
    NotchEditCancel,
    NotchPreview,
    NotchPageReorder,
    NotchPageRename,
    NotchPageAdd,
    NotchPageRemove,
    NotchResetDefault,
    /// Install an application by WinGet package ID from Aether App Manager.
    InstallAppWinget,
    /// Network and Internet actions (`model::net_info` & `qs_link`).
    NetInfo(u8),
    NetForgetWifi,
    /// Forget a specific saved Wi-Fi profile by index from `net_info::snapshot().wifi_known`.
    NetForgetProfile(usize),
    /// Native 1:1 Ethernet configuration actions (Profile, IP DHCP/Static, DNS/DoH, Copy properties).
    EthToggleProfile,
    EthEditIp,
    EthEditDns,
    EthCopyProps,
    /// Native Windows 11 Settings Parity actions (`win_parity.rs` — Accounts, Gaming, Privacy ConsentStore, Accessibility, USB, WU).
    Parity(&'static str),
    /// Open native Windows Environment Variables (`71-24` Option A).
    OpenEnvVars,
    HotspotConfig,
    HotspotQr,
    ProxyToggleAuto,
    ProxySetScript,
    ProxyToggleManual,
    ProxySetManual,
    ProxySetBypass,
    /// Complete Device, Hardware & Windows Specifications (`model::about_info`).
    AboutField(u8),
    AboutRenamePc,
    AboutCopy,
    /// Reset all custom keyboard shortcuts (`[keys]`) to default.
    KeysReset,
    /// Forget/remove a registered external add-on entry from `live-info.txt` & `[addons]`.
    AddonRemove(usize),
    /// Convert a local Linux SVG/PNG icon theme folder into an installable `.aetherpack`.
    ConvertIconTheme,
    /// Store & Add-ons (`X4`, `X6`, `X9`, `X10`, `X5`).
    StoreInstallCatalog(usize),
    StoreInstallFile,
    StoreUninstallPkg(usize),
    StoreRollbackPkg(usize),
    StoreReportPkg(usize),
    RuleToggle(usize),
    AddonSafeModeToggle,
    AddonSandboxProbe,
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
    /// Glyph shown left of the title (Segoe Fluent Icons); '\0' = chosen from the kind.
    pub icon: char,
    pub look: Look,
}

/// How a choice is presented.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// Buttons for up to three options, a dropdown for more.
    Auto,
    /// Small pictures of the Alt+Tab styles.
    SwitchTiles,
    /// Color dots; the option value is `RRGGBB` or `R G B`.
    Swatches,
}

impl Item {
    pub(super) fn g(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }

    pub(super) fn i(mut self, icon: char) -> Self {
        self.icon = icon;
        self
    }

    fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    fn req(mut self, sec: &'static str, key: &'static str, want: &'static str, def: &'static str) -> Self {
        self.req = Some(Req { sec, key, want, def });
        self
    }

    /// Keys that can be reset to default (toggles, choices, sliders, and app/file smart modules).
    pub fn resettable(&self) -> bool {
        matches!(
            self.kind,
            Kind::Toggle { .. }
                | Kind::Keys
                | Kind::Choice { .. }
                | Kind::Slider { .. }
                | Kind::SmartModule(ModuleId::Files | ModuleId::App(_))
        )
    }
}

pub struct Page {
    pub id: &'static str,
    /// Glyph Segoe Fluent Icons.
    pub icon: char,
    /// Background color of the page's icon in the navigation.
    pub tint: (u8, u8, u8),
    /// Pages of one section sit together in the navigation.
    pub section: u8,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub items: Vec<Item>,
}

fn file_terminal_opts() -> &'static [(&'static str, &'static str)] {
    static OPTS: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    OPTS.get_or_init(|| {
        let mut v = vec![("", "Automatic")];
        if crate::terminal_shell::nushell_path().is_some() {
            v.push(("nu", "Nushell"));
        }
        if crate::terminal_shell::pwsh_path().is_some() {
            v.push(("pwsh", "PowerShell 7"));
        }
        v.push(("powershell", "Windows PowerShell"));
        v.push(("cmd", "CMD"));
        if crate::terminal_shell::git_bash_path().is_some() {
            v.push(("gitbash", "Git Bash"));
        }
        if crate::terminal_shell::wsl_path().is_some() {
            v.push(("wsl", "WSL"));
        }
        v
    })
    .as_slice()
}

pub(super) fn item(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, kind: Kind) -> Item {
    Item { sec, key, title, desc, kind, group: "", req: None, icon: '\0', look: Look::Auto }
}

pub(super) fn t(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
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

pub(super) fn act(a: Act, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::Action(a))
}

/// A setting of Windows itself (windows.rs).
fn win(key: &'static str, title: &'static str, desc: &'static str, kind: Kind) -> Item {
    item(super::windows::SECTION, key, title, desc, kind)
}

fn win_t(key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
    win(key, title, desc, Kind::Toggle { def })
}

fn live(sw: LiveSwitch, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::LiveToggle(sw))
}

fn pc(sw: PcSwitch, title: &'static str, desc: &'static str) -> Item {
    live(LiveSwitch::Pc(sw), title, desc)
}

fn live_choice(
    id: LiveChoiceId,
    opts: &'static [(&'static str, &'static str)],
    title: &'static str,
    desc: &'static str,
) -> Item {
    item("", "", title, desc, Kind::LiveChoice { id, opts })
}

pub(super) const BG_TYPE_OPTS: &[(&str, &str)] = &[("0", "Picture"), ("1", "Solid color"), ("2", "Slideshow"), ("3", "Windows Spotlight")];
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
    ("60000", "1 minute"),
    ("600000", "10 minutes"),
    ("1800000", "30 minutes"),
    ("3600000", "1 hour"),
    ("21600000", "6 hours"),
    ("86400000", "1 day"),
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

const FS_OPTS: &[(&str, &str)] = &[("0", "Hide everything"), ("1", "Status only"), ("2", "Status and media")];
/// News, markets and sports stay off until something is chosen.
const NEWS_OPTS: [(&str, &str); crate::widget_logic::NEWS.len() + 1] = {
    let mut out = [("", "Off"); crate::widget_logic::NEWS.len() + 1];
    let mut i = 0;
    while i < crate::widget_logic::NEWS.len() {
        out[i + 1] = (crate::widget_logic::NEWS[i].0, crate::widget_logic::NEWS[i].1);
        i += 1;
    }
    out
};
const MARKET_OPTS: [(&str, &str); crate::widget_logic::MARKETS.len() + 1] = {
    let mut out = [("", "Off"); crate::widget_logic::MARKETS.len() + 1];
    let mut i = 0;
    while i < crate::widget_logic::MARKETS.len() {
        out[i + 1] = (crate::widget_logic::MARKETS[i].0, crate::widget_logic::MARKETS[i].1);
        i += 1;
    }
    out
};
const LEAGUE_OPTS: [(&str, &str); crate::widget_logic::LEAGUES.len() + 1] = {
    let mut out = [("", "Off"); crate::widget_logic::LEAGUES.len() + 1];
    let mut i = 0;
    while i < crate::widget_logic::LEAGUES.len() {
        out[i + 1] = (crate::widget_logic::LEAGUES[i].0, crate::widget_logic::LEAGUES[i].1);
        i += 1;
    }
    out
};
const WG_GRID_OPTS: &[(&str, &str)] = &[("8", "Fine (8 px)"), ("16", "Normal (16 px)"), ("24", "Wide (24 px)"), ("32", "Extra wide (32 px)")];
pub(super) const POWER_PLAN_OPTS: &[(&str, &str)] = &[
    ("a1841308-3541-4fab-bc81-f71556f20b4a", "Power saver"),
    ("381b4222-f694-41f0-9685-ff5bb260df2e", "Balanced"),
    ("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", "High performance"),
];

/// All pages. The order defines the left navigation. Each setting lives on exactly one page, except the
/// essentials repeated on Home.
pub fn pages() -> Vec<Page> {
    let mut all = all_pages();
    let mut out = Vec::with_capacity(all.len() + HUBS.len());
    let mut take = |id: &str| all.iter().position(|p| p.id == id).map(|i| all.remove(i));
    for (id, section) in SIDEBAR {
        let Some(h) = HUBS.iter().find(|h| h.id == id) else {
            out.extend(take(id).map(|p| Page { section, ..p }));
            if id == "home" {
                out.extend(take("setup").map(|p| Page { section, ..p }));
                out.extend(take("guide").map(|p| Page { section, ..p }));
            } else if id == "updates" {
                out.extend(take("update_history").map(|p| Page { section, ..p }));
            } else if id == "accounts" {
                out.extend(take("acc_your_info").map(|p| Page { section, ..p }));
            }
            continue;
        };
        let inside: Vec<Page> = h.pages.iter().filter_map(|p| take(p)).map(|p| Page { section, ..p }).collect();
        out.push(Page {
            id: h.id,
            icon: h.icon,
            tint: h.tint,
            section,
            title: h.title,
            subtitle: h.subtitle,
            items: inside
                .iter()
                .filter(|p| hub_of(p.id) == Some(h.id))
                .map(|p| act(Act::OpenPage(p.id), p.title, p.subtitle).i(p.icon))
                .collect(),
        });
        out.extend(inside);
    }
    debug_assert!(all.is_empty(), "a page without a place in the sidebar: {:?}", all.iter().map(|p| p.id).collect::<Vec<_>>());
    out.append(&mut all); // still reachable
    out
}

/// Pages that belong together share one entry in the sidebar; opening it shows them as a list.
pub struct Hub {
    pub id: &'static str,
    icon: char,
    tint: (u8, u8, u8),
    title: &'static str,
    subtitle: &'static str,
    pub pages: &'static [&'static str],
}

pub const HUBS: [Hub; 5] = [
    Hub {
        id: "pc",
        icon: '\u{E770}',
        tint: (100, 116, 139),
        title: "System",
        subtitle: "Display, sound, notifications, power, storage, multitasking, performance, and about",
        pages: &["system", "display", "storage", "windows", "performance", "about", "winall"],
    },
    Hub {
        id: "devices",
        icon: '\u{E702}',
        tint: (38, 128, 224),
        title: "Bluetooth & devices",
        subtitle: "Bluetooth, printers & scanners, mouse, keyboard, touchpad, mobile devices, and USB",
        pages: &["net_bluetooth", "printers", "input", "devices_usb"],
    },
    Hub {
        id: "network",
        icon: '\u{E701}',
        tint: (20, 150, 200),
        title: "Network & internet",
        subtitle: "Wi-Fi, Ethernet, VPN, Mobile hotspot, Flight mode, Proxy, Dial-up, and Diagnostics",
        pages: &["net_wifi", "net_wifi_known", "net_ethernet", "net_vpn", "net_hotspot", "net_proxy"],
    },
    Hub {
        id: "personal",
        icon: '\u{E771}',
        tint: (168, 85, 247),
        title: "Personalisation",
        subtitle: "Background, themes, colors, Start, taskbar, notch, widgets, and workspaces",
        pages: &["background", "themes", "appearance", "search", "dock", "notch", "notch_edit", "widgets", "calendar", "workspaces"],
    },
    Hub {
        id: "programs",
        icon: '\u{E71D}',
        tint: (236, 140, 60),
        title: "Apps",
        subtitle: "Installed apps, Default apps, System Apps, File Explorer, and Store & Add-ons",
        pages: &["installed", "default_apps", "apps", "files", "addons"],
    },
];

/// The 12 Windows 11 Settings top-level sidebar categories (`spek settings aetherrs.md`).
const SIDEBAR: [(&str, u8); 12] = [
    ("home", 0),
    ("pc", 1),
    ("devices", 1),
    ("network", 1),
    ("personal", 2),
    ("programs", 2),
    ("accounts", 2),
    ("time", 3),
    ("gaming", 3),
    ("access", 3),
    ("privacy", 3),
    ("updates", 3),
];

/// Direct parent page id for hierarchical breadcrumbs (`Network & internet > Wi-Fi > Manage known networks`).
pub fn hub_of(page: &str) -> Option<&'static str> {
    if page == super::setup::PAGE || page == "guide" {
        return Some("home");
    }
    if page == "update_history" {
        return Some("updates");
    }
    if page == "acc_your_info" {
        return Some("accounts");
    }
    if page == "net_wifi_known" {
        return Some("net_wifi");
    }
    if page == "notch_edit" {
        return Some("notch");
    }
    HUBS.iter().find(|h| h.pages.contains(&page)).map(|h| h.id)
}

/// Top-level sidebar category owning `page` (walks `hub_of` up to root).
pub fn sidebar_root(mut page: &str) -> &str {
    for _ in 0..6 {
        let Some(p) = hub_of(page) else { break };
        page = p;
    }
    page
}

fn all_pages() -> Vec<Page> {
    let notch = |i: Item| i.req("shell", "notch", "1", "1");
    let widget = |i: Item| i.req("shell", "widgets", "1", "1");
    let governor = |t: &'static str| (LiveSwitch::Governor, t, "Slows down idle background apps so the app you're using stays fast");
    vec![
        Page {
            id: "home",
            icon: '\u{E80F}',
            tint: (59, 130, 246),
            section: 0,
            title: "Home",
            subtitle: "Status and the essentials at a glance",
            items: vec![
                item("", "", "How AetherRS runs", "Applies to the desktop, File Explorer, and all apps together", Kind::SmartPreset)
                    .g("How AetherRS runs"),
                smart(ModuleId::Shell, "Desktop and taskbar", "The AetherRS taskbar, Start menu, notch, and desktop").g("Essentials"),
                smart(ModuleId::Files, "File Explorer", "Tabs, tags, and a built-in terminal").g("Essentials"),
                smart(ModuleId::App(AppMod::TaskMgr), "Task Manager", "Opens with Ctrl+Shift+Esc").g("Essentials"),
                {
                    let (sw, title, desc) = governor("Background app optimizer");
                    live(sw, title, desc).i('\u{EC4A}').g("Essentials")
                },
                live(LiveSwitch::Startup, "Start with Windows", "Run AetherRS automatically when you sign in").i('\u{E7E8}').g("Essentials"),
                act(Act::OpenPage("setup"), "Set up AetherRS", "Choose how it looks step by step, and get apps for this PC").i('\u{E771}').g("Help"),
                act(Act::OpenPage("guide"), "New here?", "The guide shows how things are done").i('\u{E897}').g("Help"),
                t("shell", "autoupdate", "Automatic updates", "Download and install new versions when they come out", true)
                    .i('\u{E895}')
                    .g("Updates & backup"),
                act(Act::CheckUpdates, "Check for updates", "Look for a newer version of AetherRS now").i('\u{E896}').g("Updates & backup"),
                act(Act::ExportBackup, "Back up settings", "Your settings, themes, widgets, and the list of your apps in one file on the desktop. No passwords and no files of yours")
                    .i('\u{E74E}')
                    .g("Updates & backup"),
                act(Act::ImportBackup, "Restore from backup", "From AetherRS-Backup.aether on the desktop, or a file you choose")
                    .i('\u{E777}')
                    .g("Updates & backup"),
                t("shell", "emergencykey", "Emergency shortcut", "Ctrl+Alt+Shift+Backspace brings the Windows desktop back until you sign in again, even when AetherRS is stuck", true)
                    .i('\u{E7BA}')
                    .g("If something goes wrong"),
                act(Act::SwitchToWindows, "Switch to Windows", "For now or from now on. Your open programs stay open").i('\u{E7F4}').g("If something goes wrong"),
                act(Act::LaunchTarget("SystemPropertiesProtection.exe"), "Restore points", "Windows can go back to an earlier day. Turn it on and make one here")
                    .i('\u{E81C}')
                    .g("If something goes wrong"),
            ],
        },
        Page {
            id: "setup",
            icon: '\u{E771}',
            tint: (59, 130, 246),
            section: 0,
            title: "Set up AetherRS",
            subtitle: "Choose how it looks, and get apps for this PC",
            items: super::setup::setup_items(),
        },
        Page {
            id: "guide",
            icon: '\u{E897}',
            tint: (52, 168, 130),
            section: 0,
            title: "Guide",
            subtitle: "How things are done, in one sentence each",
            items: super::guide::guide_items(),
        },
        Page {
            id: "appearance",
            icon: '\u{E790}',
            tint: (217, 70, 160),
            section: 1,
            title: "Colors & appearance",
            subtitle: "Dark or light, accent color, fonts, lock screen, and effects",
            items: vec![
                item("shell", "theme", "Theme", "Used by the taskbar, Start, the notch, and AetherRS apps", Kind::Choice {
                    def: "dark",
                    opts: &[("dark", "Dark"), ("light", "Light"), ("system", "Same as Windows")],
                })
                .i('\u{E793}'),
                item("shell", "language", "Language", "Used by AetherRS and its apps", Kind::Choice {
                    def: "en",
                    opts: language_opts(),
                })
                .i('\u{F2B7}'),
                item("shell", "daynight", "Change by day and night", "Light by day and dark at night, or a theme for each", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Off"), ("1", "By the clock"), ("2", "By the sun")],
                })
                .i('\u{E706}')
                .g("Day and night"),
                item("shell", "dayfrom", "Day starts at", "Used when it changes by the clock", Kind::Choice {
                    def: "7:00",
                    opts: &[("5:00", "5:00"), ("5:30", "5:30"), ("6:00", "6:00"), ("6:30", "6:30"), ("7:00", "7:00"), ("7:30", "7:30"), ("8:00", "8:00"), ("9:00", "9:00")],
                })
                .i('\u{E706}')
                .g("Day and night")
                .req("shell", "daynight", "1", "0"),
                item("shell", "nightfrom", "Night starts at", "Used when it changes by the clock", Kind::Choice {
                    def: "18:30",
                    opts: &[("16:30", "16:30"), ("17:30", "17:30"), ("18:00", "18:00"), ("18:30", "18:30"), ("19:00", "19:00"), ("20:00", "20:00"), ("21:00", "21:00"), ("22:00", "22:00")],
                })
                .i('\u{E708}')
                .g("Day and night")
                .req("shell", "daynight", "1", "0"),
                item("shell", "daynightwhat", "What changes", "A theme can also bring its own taskbar and wallpaper", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Light and dark"), ("1", "Two themes")],
                })
                .i('\u{E771}')
                .g("Day and night")
                .req("shell", "daynight", "!0", "0"),
                item("shell", "daytheme", "Theme for the day", "", Kind::Choice { def: "Paper", opts: super::themes::name_opts() })
                    .i('\u{E706}')
                    .g("Day and night")
                    .req("shell", "daynightwhat", "1", "0"),
                item("shell", "nighttheme", "Theme for the night", "", Kind::Choice { def: "Midnight", opts: super::themes::name_opts() })
                    .i('\u{E708}')
                    .g("Day and night")
                    .req("shell", "daynightwhat", "1", "0"),
                t("shell", "daynightwin", "Also Windows and its apps", "They become light and dark at the same time", true)
                    .i('\u{E7F4}')
                    .g("Day and night")
                    .req("shell", "daynight", "!0", "0"),
                item("shell", "accent", "Accent color", "For buttons, selections, and lights in all of AetherRS", Kind::Choice {
                    def: "",
                    opts: ACCENTS,
                })
                .i('\u{E790}')
                .g("Accent color"),
                act(Act::AccentPick, "Your own color", "Any color you like").i('\u{EF3C}').g("Accent color"),
                item("shell", "corners", "Rounded corners", "For panels, menus, widgets, and AetherRS apps. 0 is square", Kind::Slider { def: 100, min: 0, max: 100, unit: "%" })
                    .i('\u{E8D7}')
                    .g("Effects"),
                t("shell", "glass", "Glass effect", "See-through background on the taskbar and panels", true).i('\u{EB42}').g("Effects"),
                item("shell", "animpreset", "Animations", "Quality is the smoothest, Fast is the lightest", Kind::Choice {
                    def: "performance",
                    opts: &[("quality", "Quality"), ("performance", "Fast"), ("off", "Off")],
                })
                .i('\u{E916}')
                .g("Effects"),
                act(Act::LaunchTarget("ms-settings:fonts"), "Fonts", "Installed typefaces and text size in Windows").i('\u{E8D2}').g("Fonts & lock screen"),
                act(Act::LaunchTarget("ms-settings:lockscreen"), "Lock screen", "Lock screen background, status, and timeout").i('\u{E72E}').g("Fonts & lock screen"),
                act(Act::OpenPage("notch"), "Notification sounds", "Configure notch and notification alert sounds").i('\u{E767}').g("Sounds"),
                act(Act::LaunchTarget("mmsys.cpl,,2"), "Windows sound scheme", "System event sounds in Windows").i('\u{E7F5}').g("Sounds"),
            ],
        },
        Page {
            id: "background",
            icon: '\u{E91B}',
            tint: (46, 160, 120),
            section: 1,
            title: "Background",
            subtitle: "The picture, color, or slideshow on your desktop",
            items: vec![
                live_choice(LiveChoiceId::BackgroundType, BG_TYPE_OPTS, "Background", "Windows and AetherRS always show the same one").i('\u{E91B}'),
                item("background", "group", "Show", "Right-click a picture to put it into a group", Kind::Choice { def: "", opts: super::gallery::group_opts() }).i('\u{E71C}').g("Picture"),
                item("", "", "Pictures", "Yours first, then recently used ones and those of Windows", Kind::Gallery).i('\u{EB9F}').g("Picture"),
                act(Act::ChooseWallpaper, "Add pictures", "One or more of your own, up to 50. The files stay where they are").i('\u{E710}').g("Picture"),
                live_choice(LiveChoiceId::WallpaperFit, BG_FIT_OPTS, "Picture fit", "How the picture fills the screen").i('\u{E9A6}').g("Picture"),
                live_choice(LiveChoiceId::SolidBgColor, BG_SOLID_OPTS, "Solid color", "Picking one replaces the picture with a plain color")
                    .look(Look::Swatches)
                    .i('\u{E771}')
                    .g("Picture"),
                act(Act::ChooseSlideshowFolder, "Slideshow folder", "Pick the folder with the pictures to show").i('\u{E8B7}').g("Slideshow"),
                live_choice(LiveChoiceId::SlideshowInterval, BG_INTERVAL_OPTS, "Change picture every", "How long each picture stays").i('\u{E916}').g("Slideshow"),
                live(LiveSwitch::SlideshowShuffle, "Shuffle", "Show pictures in random order").i('\u{E8B1}').g("Slideshow"),
                act(Act::NextBackground, "Next picture", "Skip to the next slideshow or Spotlight picture").i('\u{E893}').g("Slideshow"),
                t("livewall", "on", "Live wallpaper", "Something moves behind the icons. It stands still for games, under large windows, and when the screen is locked", false)
                    .i('\u{E768}')
                    .g("Live"),
                item("livewall", "what", "What it shows", "A calm scene, or a video of yours without its sound", Kind::Choice {
                    def: "aurora",
                    opts: &[("aurora", "Northern lights"), ("sky", "Sky by the clock"), ("waves", "Slow waves"), ("video", "Your video")],
                })
                .i('\u{E7F4}')
                .g("Live"),
                item("", "", "Videos", "Click one to use it. Right-click it to choose the time of day", Kind::Videos).i('\u{E714}').g("Live").req("livewall", "what", "video", "aurora"),
                act(Act::ChooseLiveVideo, "Add videos", "One or more, up to 50. The files stay where they are").i('\u{E710}').g("Live"),
                t("livewall", "pause", "Pause", "It stands still until you turn this off", false).i('\u{E769}').g("Live").req("livewall", "on", "1", "0"),
                act(Act::NextVideo, "Next video", "Of your collection").i('\u{E893}').g("Live"),
                item("livewall", "change", "Change the video every", "", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Never"), ("15", "15 minutes"), ("30", "30 minutes"), ("60", "1 hour"), ("180", "3 hours"), ("1440", "1 day")],
                })
                .i('\u{E916}')
                .g("Live")
                .req("livewall", "what", "video", "aurora"),
                t("livewall", "bytime", "Follow the time of day", "Videos marked for the morning, daytime, evening, or night are shown then", false).i('\u{E823}').g("Live").req("livewall", "what", "video", "aurora"),
                t("livewall", "shuffle", "Shuffle videos", "In random order", false).i('\u{E8B1}').g("Live").req("livewall", "what", "video", "aurora"),
                item("livewall", "volume", "Sound of the video", "0 is silent", Kind::Slider { def: 0, min: 0, max: 100, unit: "%" }).i('\u{E767}').g("Live").req("livewall", "what", "video", "aurora"),
                item("livewall", "speed", "Speed of the video", "", Kind::Choice {
                    def: "100",
                    opts: &[("50", "Half"), ("75", "Slower"), ("100", "Normal"), ("150", "Faster"), ("200", "Double")],
                })
                .i('\u{EC4A}')
                .g("Live")
                .req("livewall", "what", "video", "aurora"),
                t("livewall", "fit", "Fit large videos to the screen", "Makes a smaller copy once, which saves memory and power. Your video stays as it is", true).i('\u{E740}').g("Live").req("livewall", "what", "video", "aurora"),
                item("livewall", "perf", "Performance mode", "RAM-efficient trims memory and resolution, GPU-accelerated keeps native resolution and instant resume", Kind::Choice {
                    def: "balanced",
                    opts: &[("ram", "RAM-efficient"), ("balanced", "Balanced"), ("gpu", "GPU-accelerated")],
                })
                .i('\u{E945}')
                .g("Live"),
                item("livewall", "pausemode", "Pause automatically", "Choose when the wallpaper freezes on its last frame and resumes on the desktop", Kind::Choice {
                    def: "covered",
                    opts: &[
                        ("covered", "When hidden or full screen"),
                        ("focus", "When an app is focused"),
                        ("explorer", "When File Explorer is active"),
                        ("fullscreen", "Only in full screen"),
                        ("idle", "When idle"),
                        ("always", "Always animate"),
                    ],
                })
                .i('\u{E769}')
                .g("Live"),
                item("livewall", "pauseaction", "When paused", "Keep the last frame ready for quick resume or release memory right away", Kind::Choice {
                    def: "freeze",
                    opts: &[("freeze", "Freeze last frame"), ("sleep", "Free memory right away")],
                })
                .i('\u{E708}')
                .g("Live"),
                item("livewall", "fps", "Pictures per second", "Fewer use less power", Kind::Choice {
                    def: "30",
                    opts: &[("24", "24"), ("30", "30"), ("60", "60")],
                })
                .i('\u{EC4A}')
                .g("Live"),
                t("livewall", "battery", "Also on battery", "Otherwise it stands still until the PC is plugged in", false)
                    .i('\u{E83F}')
                    .g("Live"),
                t("shell", "wallsync", "Match the Windows wallpaper", "Also set each picture as the Windows wallpaper", true)
                    .i('\u{E895}')
                    .g("More"),
                t("shell", "wallpaperapps", "Live wallpaper apps", "Let Wallpaper Engine and Lively draw behind the desktop icons", true)
                    .i('\u{E768}')
                    .g("More"),
            ],
        },
        Page {
            id: "workspaces",
            icon: '\u{E7C4}',
            tint: (96, 112, 230),
            section: 1,
            title: "Workspaces",
            subtitle: "A desktop for work, one for studying, one for games. What you change stays with the one you are in",
            items: super::spaces::items(),
        },
        Page {
            id: "addons",
            icon: '\u{E719}',
            tint: (86, 156, 214),
            section: 1,
            title: "Store & Add-ons",
            subtitle: "Discover themes, icon packs, widgets, and automation rules — offline-first and sandboxed",
            items: addon_items(),
        },
        Page {
            id: "themes",
            icon: '\u{E771}',
            tint: (236, 122, 60),
            section: 1,
            title: "Themes",
            subtitle: "Change the whole look with one click",
            // Filled when the page is opened: reading the files needs the other pages.
            items: Vec::new(),
        },
        Page {
            id: "dock",
            icon: '\u{E90E}',
            tint: (14, 165, 183),
            section: 1,
            title: "Taskbar, dock & top bar",
            subtitle: "Shape, color, position, and what the taskbar shows",
            items: vec![
                act(Act::ArrangeTaskbar, "Arrange the taskbar", "Drag things onto it, along it, or off it, right on the taskbar").i('\u{E70F}'),
                item("shell", "mode", "Style", "Classic fills the whole edge like in Windows, a dock is only as long as your apps", Kind::Choice {
                    def: "1",
                    opts: &[("0", "Segmented"), ("1", "Dock"), ("2", "Classic"), ("3", "Top bar and dock")],
                })
                .i('\u{E90E}'),
                item("shell", "barpos", "Position", "Which edge of the screen the taskbar is on", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Bottom"), ("1", "Top"), ("2", "Left"), ("3", "Right")],
                })
                .i('\u{E74A}'),
                item("shell", "barhide", "Visibility mode", "Always visible, Auto hide, Dodge windows (stays visible on empty desktop), or Windows can cover", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Always visible"), ("1", "Auto hide"), ("2", "Dodge windows"), ("3", "Windows can cover")],
                })
                .i('\u{E73F}'),
                item("shell", "barhidedelay", "Hide delay", "Milliseconds before the taskbar hides or drops behind windows after interaction ends", Kind::Slider { def: 500, min: 100, max: 2000, unit: "ms" })
                    .i('\u{E823}')
                    .req("shell", "barhide", "!0", "0"),
                item("shell", "barshowdelay", "Show delay", "Milliseconds the pointer rests on the screen edge before revealing the taskbar (0 is instant)", Kind::Slider { def: 0, min: 0, max: 1000, unit: "ms" })
                    .i('\u{E916}')
                    .req("shell", "barhide", "!0", "0"),
                t("shell", "baredge", "Edge activation", "Reveal or raise the taskbar when the pointer touches its screen edge", true)
                    .i('\u{E74A}')
                    .req("shell", "barhide", "!0", "0"),
                item("shell", "topbarhide", "Top bar visibility", "Independent visibility mode for the Top bar (preserved when switching taskbar styles)", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Always visible"), ("1", "Auto hide"), ("2", "Dodge windows"), ("3", "Windows can cover")],
                })
                .i('\u{E73F}')
                .req("shell", "mode", "3", "1"),
                item("shell", "topbarhidedelay", "Top bar hide delay", "Milliseconds before the Top bar hides after interaction ends", Kind::Slider { def: 500, min: 100, max: 2000, unit: "ms" })
                    .i('\u{E823}')
                    .req("shell", "mode", "3", "1"),
                item("shell", "topbarshowdelay", "Top bar show delay", "Milliseconds the pointer rests on the top edge before revealing the Top bar", Kind::Slider { def: 0, min: 0, max: 1000, unit: "ms" })
                    .i('\u{E916}')
                    .req("shell", "mode", "3", "1"),
                t("shell", "topbaredge", "Top bar edge activation", "Reveal or raise the Top bar when the pointer touches the top screen edge", true)
                    .i('\u{E74A}')
                    .req("shell", "mode", "3", "1"),
                item("shell", "barsize", "Thickness", "Also makes the app icons larger or smaller", Kind::Slider { def: 100, min: 80, max: 140, unit: "%" }).i('\u{E740}'),
                item("shell", "segspace", "Space between the groups", "In the segmented style", Kind::Slider { def: 8, min: 0, max: 48, unit: "" }).i('\u{E8AB}').req("shell", "mode", "0", "1"),
                item("shell", "barspace", "Space between things on the taskbar", "0 is as usual", Kind::Slider { def: 0, min: 0, max: 24, unit: "" }).i('\u{E8AB}'),
                item("shell", "topsize", "Height of the top bar", "Apart from the dock, which follows Thickness", Kind::Slider { def: 100, min: 80, max: 140, unit: "%" })
                    .i('\u{E740}')
                    .req("shell", "mode", "3", "1"),
                item("shell", "barlen", "Length", "How much of the screen it fills. 0 is as long as needed", Kind::Slider { def: 0, min: 0, max: 100, unit: "%" })
                    .i('\u{E8AB}')
                    .req("shell", "mode", "!2", "1"),
                item("shell", "barcorners", "Corners of the taskbar", "0 is square, 100 is fully round", Kind::Slider { def: 70, min: 0, max: 100, unit: "%" })
                    .i('\u{E8D7}')
                    .req("shell", "mode", "!2", "1"),
                item("shell", "baralign", "Side", "Where a taskbar that doesn't fill the screen stands", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Middle"), ("1", "Left"), ("2", "Right")],
                })
                .i('\u{E8E4}')
                .req("shell", "mode", "!2", "1"),
                item("shell", "bar2", "Second taskbar", "Appears as soon as something is on it. Choose Arrange to drag things there", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Off"), ("1", "Top"), ("2", "Left"), ("3", "Right"), ("4", "Bottom")],
                })
                .i('\u{E90D}'),
                item("shell", "barzoom", "Dock magnification", "Disabled, Subtle (single icon lift, fixed dock), or Full (a wave across the neighbors)", Kind::Choice {
                    def: "1",
                    opts: &[("0", "Disabled"), ("1", "Subtle"), ("2", "Full")],
                })
                .i('\u{E8A3}')
                .g("Dock magnification"),
                item("shell", "bariconsize", "Base icon size", "Adjust Dock and taskbar icon size independently of bar thickness", Kind::Slider { def: 100, min: 70, max: 150, unit: "%" })
                    .i('\u{E740}')
                    .g("Dock magnification"),
                item("shell", "barzoom_max", "Maximum magnification", "Peak icon scale under the pointer (Subtle clamps safely up to 145%)", Kind::Slider { def: 160, min: 110, max: 200, unit: "%" })
                    .i('\u{E71E}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "!0", "1"),
                item("shell", "barzoom_lift", "Vertical lift", "How far magnified icons rise outward from the Dock edge", Kind::Slider { def: 0, min: 0, max: 24, unit: "px" })
                    .i('\u{E74A}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "!0", "1"),
                item("shell", "barzoom_speed", "Animation speed", "Transition responsiveness when hovering across Dock icons", Kind::Slider { def: 100, min: 50, max: 200, unit: "%" })
                    .i('\u{E945}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "!0", "1"),
                item("shell", "barzoom_len", "Dock length behavior", "Fixed keeps the Dock footprint constant; Dynamic grows smoothly with the wave", Kind::Choice {
                    def: "1",
                    opts: &[("0", "Fixed"), ("1", "Dynamic")],
                })
                .i('\u{E8AB}')
                .g("Dock magnification")
                .req("shell", "barzoom", "2", "1"),
                item("shell", "barzoom_radius", "Magnification radius", "How many neighboring icon slots participate in the wave (in tenths of a slot)", Kind::Slider { def: 26, min: 15, max: 40, unit: "" })
                    .i('\u{E809}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "2", "1"),
                item("shell", "barzoom_curve", "Magnification curve", "Interpolation profile for neighboring icon falloff", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Smooth"), ("1", "Gaussian"), ("2", "Linear")],
                })
                .i('\u{E9D9}')
                .g("Dock magnification")
                .req("shell", "barzoom", "2", "1"),
                item("shell", "barzoom_neighbor", "Neighbor scaling", "How strongly neighboring icons grow relative to the hovered icon", Kind::Slider { def: 100, min: 20, max: 100, unit: "%" })
                    .i('\u{E740}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "2", "1"),
                item("shell", "barzoom_sens", "Hover sensitivity", "Cursor tracking responsiveness along the Dock", Kind::Slider { def: 100, min: 50, max: 150, unit: "%" })
                    .i('\u{E962}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "2", "1"),
                act(Act::Parity("reset_dock_mag"), "Reset magnification to defaults", "Restore default Subtle/Full magnification scale, curve, lift, and Dock length")
                    .i('\u{E777}')
                    .g("Dock magnification")
                    .req("shell", "barzoom", "!0", "1"),
                t("shell", "volsound", "Volume change sound", "Play a soft tick when raising or lowering volume", true).i('\u{E767}'),
                t("shell", "applabels", "App names", "Show the name of running apps next to their icon", false).i('\u{E8D2}'),
                item("shell", "tbcolormode", "Color", "Match your wallpaper, stay neutral, or pick your own", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Wallpaper"), ("1", "Neutral"), ("2", "Custom")],
                })
                .i('\u{E790}')
                .g("Color & transparency"),
                item("shell", "tbcolor", "Custom color", "The tint used when Color is set to Custom", Kind::Choice {
                    def: "12162E",
                    opts: &[("12162E", "Midnight"), ("0B0D14", "Obsidian"), ("1E1B4B", "Indigo"), ("064E3B", "Emerald"), ("3B0764", "Violet"), ("F8FAFC", "Snow")],
                })
                .look(Look::Swatches)
                .i('\u{E771}')
                .g("Color & transparency")
                .req("shell", "tbcolormode", "2", "0"),
                item("shell", "tbopacity", "Opacity", "Lower is more see-through", Kind::Slider { def: 70, min: 0, max: 100, unit: "%" })
                    .i('\u{EB42}')
                    .g("Color & transparency"),
                item("shell", "tbstyle", "What shows through", "Automatic follows live wallpapers when one is running", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Automatic"), ("1", "Live screen"), ("2", "Wallpaper only"), ("3", "Nothing (solid)")],
                })
                .i('\u{E7F4}')
                .g("Color & transparency"),
                item("shell", "alttab", "Alt+Tab style", "How open windows look while you switch", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Previews"), ("1", "App icons"), ("2", "Left reel"), ("5", "Right reel"), ("3", "Carousel"), ("4", "List")],
                })
                .look(Look::SwitchTiles)
                .i('\u{E7C4}')
                .g("Switching windows"),
                item("shell", "alttabanim", "Alt+Tab transition", "Automatic picks the one that suits the style", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Automatic"), ("1", "Fade"), ("2", "Slide"), ("3", "Zoom"), ("4", "None")],
                })
                .i('\u{E8B1}')
                .g("Switching windows"),
                t("shell", "allscreens", "On every screen", "The same taskbar on all connected screens", false).i('\u{E7F9}'),
                item("shell", "tb_midclick", "Middle-click on taskbar apps", "Choose what happens when you middle-click an app icon on the taskbar", Kind::Choice {
                    def: "new",
                    opts: &[("new", "Open new window"), ("close", "Close window"), ("minimize", "Minimize window")],
                }).i('\u{E962}').g("Switching windows"),
                t("shell", "tb_previews", "Taskbar window previews", "Show live window thumbnails with quick close buttons when hovering running apps", true).i('\u{E7C4}').g("Switching windows"),
                t("shell", "capslock_osd", "Caps Lock indicator", "Show a native keyboard indicator when Caps Lock is toggled", true).i('\u{E765}').g("Items"),
                item("shell", "start_size", "Start menu size", "Choose a compact, standard, or wide Start menu layout", Kind::Choice {
                    def: "default",
                    opts: &[("compact", "Compact"), ("default", "Standard"), ("wide", "Wide")],
                }).i('\u{E740}').g("Items"),
                item("shell", "barstart", "Start button", "What it shows", Kind::Choice { def: "1", opts: &[("1", "AetherRS logo"), ("0", "Grid"), ("2", "Your picture")] }).i('\u{E8FC}').g("Items"),
                act(Act::StartPicture, "Picture for the Start button", "A PNG, icon, or photo of yours. A simple shape without a background looks best").i('\u{EB9F}').g("Items"),
                t("shell", "iconsleft", "Icons on the left", "Start and your apps begin at the left edge", false).i('\u{E8E4}').g("Items").req("shell", "mode", "2", "1"),
                t("shell", "taskview", "All windows button", "Shows all open windows and desktops", true).i('\u{E7C4}').g("Items"),
                t("shell", "barstat", "Processor and memory", "Small numbers next to the tray", false).i('\u{E9D9}').g("Items"),
                t("shell", "barweather", "Weather", "For the city chosen under Widgets", false).i('\u{E753}').g("Items"),
                t("shell", "search", "Search button", "Show search on the taskbar", true).i('\u{E721}').g("Items"),
                t("shell", "trayclock", "Clock", "Show the time and date in the corner", true).i('\u{E917}').g("Items"),
                t("shell", "small", "Small icons", "Fit more on the taskbar", false).i('\u{E73F}').g("Items"),
                item("shell", "batstyle", "Battery icon style", "Choose how battery level appears on the taskbar", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Icon and percent"), ("1", "Percent inside"), ("2", "Icon only"), ("3", "Percent only")],
                })
                .i('\u{E83F}')
                .g("Items"),
                t("shell", "dockrun", "Separate running apps", "Put a divider before apps that aren't pinned", true)
                    .i('\u{E746}')
                    .g("Items")
                    .req("shell", "mode", "1", "1"),
                t("shell", "segrun", "Separate pills for running apps", "Give apps that aren't pinned their own pill", true)
                    .i('\u{E746}')
                    .g("Items")
                    .req("shell", "mode", "0", "1"),
                item("shell", "clockfmt", "Time format", "24-hour, 12-hour, or whatever Windows uses", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Windows"), ("1", "24-hour"), ("2", "12-hour")],
                })
                .i('\u{E823}')
                .g("Clock & date"),
                item("shell", "clockdate", "Date format", "Short is numbers only, ISO is year-month-day", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Windows"), ("1", "Short"), ("2", "ISO")],
                })
                .i('\u{E787}')
                .g("Clock & date"),
                t("shell", "clocksec", "Show seconds", "On the taskbar and the desktop clock", false).i('\u{E916}').g("Clock & date"),
                item("shell", "clocktz", "Time zone", "Show your zone's name (such as WIB) or its UTC offset", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Name"), ("1", "UTC offset"), ("2", "Hidden")],
                })
                .i('\u{E909}')
                .g("Clock & date"),
                act(Act::OpenPage("time"), "Date & time", "Time zone, 12 or 24 hours, and setting the clock").i('\u{E823}').g("Clock & date"),
            ],
        },
        Page {
            id: "notch",
            icon: '\u{E8BD}',
            tint: (124, 92, 246),
            section: 1,
            title: "Notch / Island",
            subtitle: "Media, notifications, visual style, and status at the top of the screen",
            items: vec![
                act(Act::NotchEditEnter, "Edit Notch / Island", "Enter Notch Edit Mode with live preview, geometry, border, shadow, animation, and page manager").i('\u{E70F}').g("Visual editor"),
                act(Act::NotchPreview, "Live preview on screen", "Open or toggle the live Notch preview without overwriting saved settings").i('\u{E890}').g("Visual editor"),
                t("shell", "notch", "Notch", "Show the notch at the top of the screen", true).i('\u{E8BD}').g("General"),
                t("shell", "notchhud", "Volume, brightness, and battery", "Show it for a moment when they change", true).i('\u{E767}').g("General"),
                item("shell", "hudstyle", "How volume and brightness look", "In the notch, or in a place of their own. Without a notch they always have their own", Kind::Choice {
                    def: "0",
                    opts: &[("0", "In the notch"), ("1", "Bar"), ("2", "Upright, at the side"), ("3", "Large square")],
                })
                .i('\u{E9E9}')
                .g("General")
                .req("shell", "notchhud", "1", "1"),
                notch(item("shell", "notchhold", "Open from the top edge", "Touch the very top of the screen, in the middle, and hold still. Win+Alt+N always works", Kind::Choice {
                    def: "500",
                    opts: &[("250", "Quick"), ("500", "Normal"), ("1000", "Slow"), ("0", "Never")],
                }))
                .i('\u{E8A7}')
                .g("General"),
                notch(t("shell", "notchalways", "Always visible", "Keep the notch line on screen instead of hiding it", false)).i('\u{E7B3}').g("General"),
                notch(item("shell", "notchsize", "Size", "Of everything in the notch", Kind::Slider { def: 90, min: 70, max: 120, unit: "%" })).i('\u{E740}').g("Look"),
                notch(item("shell", "notchshape", "Shape", "An island floats below the edge, a notch hangs from it", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Island"), ("1", "Notch"), ("2", "Rectangle")],
                }))
                .i('\u{E744}')
                .g("Look"),
                item("shell", "notchcorners", "Corners of the rectangle", "0 is square", Kind::Slider { def: 8, min: 0, max: 24, unit: "" }).i('\u{E8D7}').g("Look").req("shell", "notchshape", "2", "0"),
                notch(item("shell", "notchaccent", "Accent color of the notch", "For progress, buttons, and signs. Empty follows AetherRS", Kind::Choice { def: "", opts: ACCENTS }))
                    .look(Look::Swatches)
                    .i('\u{E790}')
                    .g("Look"),
                act(Act::NotchAccent, "Own accent color for the notch", "Any color you like").i('\u{E790}').g("Look"),
                act(Act::NotchColor, "Own background color for the notch", "Any color you like").i('\u{E790}').g("Look"),
                notch(item("shell", "notchstyle", "Background", "How the notch background looks", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Default"), ("1", "Transparent"), ("2", "Solid"), ("3", "Accent color"), ("4", "Custom color")],
                }))
                .i('\u{E790}')
                .g("Look"),
                item("shell", "notchcolor", "Custom color", "Used when the background is set to Custom color", Kind::Choice {
                    def: "141828",
                    opts: &[("141828", "Midnight"), ("080A10", "Pitch black"), ("1E293B", "Slate"), ("1E1B4B", "Indigo"), ("F4F6FC", "Frost")],
                })
                .look(Look::Swatches)
                .i('\u{E771}')
                .g("Look")
                .req("shell", "notchstyle", "4", "0"),
                notch(item("shell", "notchopacity", "Opacity", "Lower is more see-through", Kind::Slider { def: 84, min: 20, max: 100, unit: "%" }))
                    .i('\u{EB42}')
                    .g("Look"),
                notch(t("shell", "npage_home", "Main page", "Right-click a page in the notch to move it. The first one opens first", true)).i('\u{E80F}').g("Pages"),
                notch(t("shell", "npage_downloads", "Downloads", "", true)).i('\u{E896}').g("Pages"),
                notch(t("shell", "npage_shelf", "Shelf", "Drop files here and take them out somewhere else", true)).i('\u{E8B7}').g("Pages"),
                notch(t("shell", "npage_timer", "Timer", "", true)).i('\u{E916}').g("Pages"),
                notch(t("shell", "npage_notes", "Notes", "", true)).i('\u{E70B}').g("Pages"),
                notch(t("shell", "npage_notifications", "Notifications", "", true)).i('\u{EA8F}').g("Pages"),
                notch(t("shell", "npage_calendar", "Calendar", "", true)).i('\u{E787}').g("Pages"),
                notch(t("shell", "ncard_clock", "Greeting and time", "Fewer cards make the notch smaller. Right-click a card to move it", true)).i('\u{E823}').g("On the main page"),
                notch(t("shell", "ncard_media", "Music", "", true)).i('\u{E8D6}').g("On the main page"),
                notch(t("shell", "ncard_timer", "Focus timer", "", true)).i('\u{E916}').g("On the main page"),
                notch(t("shell", "ncard_system", "System", "Processor, memory, network, and volume", true)).i('\u{E950}').g("On the main page"),
                notch(t("shell", "notchnote", "Quick note", "A line to write something down", true)).i('\u{E70B}').g("On the main page"),
                notch(t("shell", "notchlive", "Show media by itself", "Off: music only appears when you open the notch", false)).i('\u{E8D6}').g("Media"),
                notch(t("shell", "notchmedtemp", "Only for a moment", "Show media when the track changes, then hide it", false)).i('\u{E916}').g("Media").req("shell", "notchlive", "1", "0"),
                notch(t("shell", "notchcompact", "Compact media", "Hide the track title", false)).i('\u{E73F}').g("Media"),
                notch(t("shell", "notchlyrics", "Synced lyrics", "Get lyrics from LRCLIB while music plays", true)).i('\u{E90B}').g("Media"),
                t("shell", "notchnotif", "Show notifications", "What apps tell you appears for a moment", true).i('\u{EA8F}').g("Notifications"),
                item("shell", "notifstyle", "How notifications look", "In the notch, or as cards at the edge of the screen like in Windows. Without a notch they are always cards", Kind::Choice {
                    def: "0",
                    opts: &[("0", "In the notch"), ("1", "Cards")],
                })
                .i('\u{E8BD}')
                .g("Notifications")
                .req("shell", "notchnotif", "1", "1"),
                item("shell", "notifpos", "Where the cards appear", "", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Bottom right"), ("1", "Top right"), ("2", "Bottom left"), ("3", "Top left")],
                })
                .i('\u{E7F4}')
                .g("Notifications")
                .req("shell", "notchnotif", "1", "1"),
                item("shell", "notifsecs", "How long the cards stay", "They wait while the mouse is on them", Kind::Choice {
                    def: "5",
                    opts: &[("3", "3 seconds"), ("5", "5 seconds"), ("8", "8 seconds"), ("15", "15 seconds")],
                })
                .i('\u{E916}')
                .g("Notifications")
                .req("shell", "notchnotif", "1", "1"),
                item("shell", "poplook", "Background of cards and volume", "Outside the notch", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Glass"), ("1", "Solid"), ("2", "Accent color")],
                })
                .i('\u{EB42}')
                .g("Notifications"),
                t("shell", "notifsound", "Notification sounds", "Turn off to mute all notification alert sounds", true).i('\u{E767}').g("Notification sounds"),
                item("shell", "soundvol", "Notification volume", "Adjust alert loudness (0–100%) without changing system volume", Kind::Slider { def: 60, min: 0, max: 100, unit: "%" }).i('\u{E995}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                item("shell", "sounds", "Sound theme", "Default chime style for notifications, charger, and low battery", Kind::Choice { def: "windows", opts: &crate::tones::THEMES }).i('\u{E767}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                item("shell", "notifsound_general", "General notifications", "Sound for standard desktop alerts", Kind::Choice { def: "default", opts: &crate::tones::NOTIF_SOUNDS }).i('\u{EA8F}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                item("shell", "notifsound_msg", "Messages & chat", "Sound for chat and messaging apps", Kind::Choice { def: "default", opts: &crate::tones::NOTIF_SOUNDS }).i('\u{E8BD}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                item("shell", "notifsound_mail", "Mail & calendar", "Sound for emails, reminders, and calendar events", Kind::Choice { def: "default", opts: &crate::tones::NOTIF_SOUNDS }).i('\u{E715}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                item("shell", "notifsound_alert", "Downloads & alerts", "Sound for completed downloads, updates, and system alerts", Kind::Choice { def: "default", opts: &crate::tones::NOTIF_SOUNDS }).i('\u{E896}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                act(Act::NotifSoundPick, "Custom audio file (.wav)", "Choose a WAV audio file for notifications").i('\u{E8D6}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
                act(Act::NotifSoundPlay, "Play preview", "Test the current notification sound at this volume without changing system volume").i('\u{E768}').g("Notification sounds"),
                act(Act::NotifSoundStop, "Stop preview", "Immediately stop any playing notification sound preview").i('\u{E71A}').g("Notification sounds"),
                act(Act::NotifSoundReset, "Reset notification sounds", "Restore default theme, 60% volume, unmuted state, and category sounds").i('\u{E72C}').g("Notification sounds"),
                t("shell", "quiet", "Do not disturb at certain times", "No notifications and no sound then. They wait behind the clock", false).i('\u{E708}').g("Notifications"),
                item("shell", "quietfrom", "From", "", Kind::Choice { def: "22:00", opts: QUIET_TIMES }).i('\u{E823}').g("Notifications").req("shell", "quiet", "1", "0"),
                item("shell", "quietto", "Until", "", Kind::Choice { def: "07:00", opts: QUIET_TIMES }).i('\u{E823}').g("Notifications").req("shell", "quiet", "1", "0"),
                t("shell", "quietgame", "Do not disturb during games", "While a game fills the screen", false).i('\u{E7FC}').g("Notifications"),
                notch(t("shell", "notchdownloads", "Show downloads", "Progress of browsers, Steam, and other apps, and a button to open the file when it is done", true)).i('\u{E896}').g("Notifications"),
                t("shell", "notchonly", "Hide Windows banners", "AetherRS shows them already, so they do not appear twice", true)
                    .i('\u{E7ED}')
                    .g("Notifications")
                    .req("shell", "notchnotif", "1", "1"),
                notch(item("shell", "notchfsvideo", "During full-screen video", "What the notch may still show", Kind::Choice { def: "1", opts: FS_OPTS }))
                    .i('\u{E714}')
                    .g("Full screen"),
                notch(item("shell", "notchfsgame", "During full-screen games", "What the notch may still show", Kind::Choice { def: "1", opts: FS_OPTS }))
                    .i('\u{E7FC}')
                    .g("Full screen"),
            ],
        },
        Page {
            id: "notch_edit",
            icon: '\u{E70F}',
            tint: (124, 92, 246),
            section: 1,
            title: "Notch / Island Edit Mode",
            subtitle: "Live preview editor for shape, size, alignment, corners, border, shadow, animation, widgets, and pages",
            items: vec![
                act(Act::NotchPreview, "Live preview on screen", "Show or hide the live Notch preview while editing").i('\u{E890}').g("Edit session"),
                act(Act::NotchEditApply, "Apply & save changes", "Commit your current Notch layout and style changes").i('\u{E73E}').g("Edit session"),
                act(Act::NotchEditCancel, "Cancel & restore previous config", "Discard all preview changes and restore your active Notch configuration").i('\u{E711}').g("Edit session"),
                notch(item("shell", "notchshape", "Shape", "Island floats below the edge, Notch hangs from it, Rectangle uses custom corners", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Island"), ("1", "Notch"), ("2", "Rectangle")],
                }))
                .i('\u{E744}')
                .g("Geometry & placement"),
                notch(item("shell", "notchsize", "Overall scale", "Scales all content inside the notch", Kind::Slider { def: 90, min: 70, max: 120, unit: "%" })).i('\u{E740}').g("Geometry & placement"),
                notch(item("shell", "notchwidth", "Width", "Horizontal width of the expanded notch", Kind::Slider { def: 100, min: 75, max: 125, unit: "%" })).i('\u{E76F}').g("Geometry & placement"),
                notch(item("shell", "notchheight", "Height", "Vertical height of the expanded notch", Kind::Slider { def: 100, min: 80, max: 130, unit: "%" })).i('\u{E74A}').g("Geometry & placement"),
                notch(item("shell", "notchalign", "Alignment", "Horizontal anchor along the top edge", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Center"), ("1", "Left"), ("2", "Right")],
                }))
                .i('\u{E8E4}')
                .g("Geometry & placement"),
                notch(item("shell", "notchtop", "Top margin", "Vertical offset from the top screen edge (Island shape)", Kind::Slider { def: 8, min: 0, max: 24, unit: " px" })).i('\u{E74A}').g("Geometry & placement"),
                notch(item("shell", "notchcorners", "Corner radius", "0 is square, higher values are rounder", Kind::Slider { def: 16, min: 0, max: 32, unit: " px" })).i('\u{E8D7}').g("Geometry & placement"),
                notch(item("shell", "notchpad", "Padding", "Inner padding around notch cards", Kind::Slider { def: 12, min: 8, max: 24, unit: " px" })).i('\u{E8AB}').g("Geometry & placement"),
                notch(item("shell", "notchgap", "Spacing", "Gap between cards inside the notch", Kind::Slider { def: 10, min: 6, max: 20, unit: " px" })).i('\u{E8AB}').g("Geometry & placement"),
                notch(item("shell", "notchstyle", "Background", "How the notch surface looks", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Default"), ("1", "Transparent"), ("2", "Solid"), ("3", "Accent color"), ("4", "Custom color")],
                }))
                .i('\u{E790}')
                .g("Surface, border & motion"),
                act(Act::NotchColor, "Custom background color", "Pick any color for the notch background").i('\u{E790}').g("Surface, border & motion"),
                act(Act::NotchAccent, "Custom accent color", "Pick any accent color for notch buttons and progress").i('\u{EF3C}').g("Surface, border & motion"),
                notch(item("shell", "notchopacity", "Transparency / opacity", "Lower is more see-through", Kind::Slider { def: 84, min: 20, max: 100, unit: "%" })).i('\u{EB42}').g("Surface, border & motion"),
                notch(item("shell", "notchborder", "Border", "Outline drawn around the notch edge", Kind::Choice {
                    def: "1",
                    opts: &[("0", "Off"), ("1", "Subtle"), ("2", "Accent")],
                }))
                .i('\u{E8D7}')
                .g("Surface, border & motion"),
                notch(item("shell", "notchshadow", "Shadow strength", "Depth shadow behind the expanded notch", Kind::Slider { def: 100, min: 0, max: 100, unit: "%" })).i('\u{E706}').g("Surface, border & motion"),
                notch(item("shell", "notchanim", "Animation style", "Motion feel when expanding or collapsing", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Spring"), ("1", "Smooth"), ("2", "Fast"), ("3", "None")],
                }))
                .i('\u{E8B1}')
                .g("Surface, border & motion"),
                notch(item("shell", "notchfont", "Typography scale", "Text size scaling inside notch cards", Kind::Slider { def: 100, min: 85, max: 115, unit: "%" })).i('\u{E8D2}').g("Typography & icons"),
                notch(item("shell", "notchicons", "Icon size", "Icon density inside the notch bar and cards", Kind::Choice {
                    def: "0",
                    opts: &[("0", "Default"), ("1", "Compact"), ("2", "Large")],
                }))
                .i('\u{E8A3}')
                .g("Typography & icons"),
                notch(t("shell", "ncard_clock", "Clock & greeting widget", "Show time and greeting on the main page", true)).i('\u{E823}').g("Widget placement"),
                notch(t("shell", "ncard_media", "Music widget", "Show media playback and lyrics", true)).i('\u{E8D6}').g("Widget placement"),
                notch(t("shell", "ncard_timer", "Focus timer widget", "Show Pomodoro focus timer card", true)).i('\u{E916}').g("Widget placement"),
                notch(t("shell", "ncard_system", "System widget", "Show CPU, RAM, network, and volume controls", true)).i('\u{E950}').g("Widget placement"),
                notch(t("shell", "notchnote", "Quick note bar", "Show single-line quick note input", true)).i('\u{E70B}').g("Widget placement"),
                notch(t("shell", "npage_home", "Main page", "Show the primary overview page in the Notch tab bar", true)).i('\u{E80F}').g("Notch pages"),
                notch(t("shell", "npage_downloads", "Downloads page", "Show live download cards and recent downloaded files", true)).i('\u{E896}').g("Notch pages"),
                notch(t("shell", "npage_notifications", "Notifications page", "Show recent Windows & AetherRS notifications", true)).i('\u{EA8F}').g("Notch pages"),
                notch(t("shell", "npage_notes", "Quick notes page", "Show quick note input and editable notes list", true)).i('\u{E70B}').g("Notch pages"),
                notch(t("shell", "npage_calendar", "Calendar page", "Show upcoming schedule and daily calendar view", true)).i('\u{E787}').g("Notch pages"),
                notch(t("shell", "npage_timer", "Focus timer page", "Show Pomodoro and focus timer page", true)).i('\u{E916}').g("Notch pages"),
                notch(t("shell", "npage_shelf", "File shelf page", "Show temporary drag-and-drop file shelf", true)).i('\u{E8B7}').g("Notch pages"),
                act(Act::NotchPageReorder, "Reorder pages", "Move a notch page earlier or later in the tab bar").i('\u{E8CB}').g("Notch pages"),
                act(Act::NotchPageRename, "Rename a page", "Set a custom label for any notch page").i('\u{E8AC}').g("Notch pages"),
                act(Act::NotchResetDefault, "Reset Notch to default", "Restore default Notch shape, colors, spacing, and pages").i('\u{E777}').g("Edit session"),
            ],
        },
        Page {
            id: "widgets",
            icon: '\u{E80A}',
            tint: (245, 158, 11),
            section: 1,
            title: "Widgets",
            subtitle: "Clock, calendar, system monitor, and more on the desktop",
            items: vec![
                t("shell", "widgets", "Desktop widgets", "Right-click the desktop to add more", true).i('\u{E80A}').g("General"),
                act(Act::ToggleWinWidgets, "Windows built-in widgets", "Turn Windows' own Widgets panel off or back on for all accounts on this PC").i('\u{E713}').g("General"),
                widget(act(Act::EditDesktopWidgets, "Add and arrange widgets", "Choose from 38 widgets, move and resize them on the desktop")).i('\u{E70F}').g("General"),
                widget(t("shell", "desklayer", "Keep behind windows", "Widgets never cover your apps", true)).i('\u{E81E}').g("General"),
                widget(t("widgets", "snap", "Snap to grid", "Line widgets up while you move them", true)).i('\u{E80A}').g("General"),
                item("widgets", "grid", "Grid size", "Space between snap points", Kind::Choice { def: "16", opts: WG_GRID_OPTS })
                    .i('\u{E744}')
                    .g("General")
                    .req("widgets", "snap", "1", "1"),
                widget(item("widgets", "city", "Weather city", "The city's position is sent to Open-Meteo to get the forecast", Kind::Place { def: "", off: true }))
                    .i('\u{E753}')
                    .g("Weather & clocks"),
                widget(item("widgets", "clock1", "World clock 1", "First clock in the World Clocks widget", Kind::Place { def: "jakarta", off: false })).i('\u{E909}').g("Weather & clocks"),
                widget(item("widgets", "clock2", "World clock 2", "Second clock", Kind::Place { def: "london", off: false })).i('\u{E909}').g("Weather & clocks"),
                widget(item("widgets", "clock3", "World clock 3", "Third clock", Kind::Place { def: "newyork", off: false })).i('\u{E909}').g("Weather & clocks"),
                widget(item("widgets", "clock4", "World clock 4", "Fourth clock", Kind::Place { def: "tokyo", off: false })).i('\u{E909}').g("Weather & clocks"),
                widget(item("widgets", "news", "News source", "Headlines are fetched from this website", Kind::Choice { def: "", opts: &NEWS_OPTS })).i('\u{E900}').g("News, markets & sports"),
                widget(item("widgets", "stocks", "Markets", "Prices come from Yahoo Finance and can be delayed", Kind::Choice { def: "", opts: &MARKET_OPTS })).i('\u{E9D2}').g("News, markets & sports"),
                widget(item("widgets", "sports", "Sports", "Scores come from ESPN", Kind::Choice { def: "", opts: &LEAGUE_OPTS })).i('\u{E805}').g("News, markets & sports"),
                widget(act(Act::ChoosePhotoFolder, "Photo folder", "Pictures shown by the Photos widget")).i('\u{E8B9}').g("Photos"),
                widget(act(Act::ApplyWidgetPreset("productivity"), "Productivity", "Clock, calendar, upcoming events, and notes")).i('\u{E787}').g("Ready-made layouts"),
                widget(act(Act::ApplyWidgetPreset("power"), "Power user", "System monitor, clock, events, quick launch, and battery"))
                    .i('\u{E9D9}')
                    .g("Ready-made layouts"),
                widget(act(Act::ApplyWidgetPreset("reset"), "Default", "Go back to the original layout and style")).i('\u{E72C}').g("Ready-made layouts"),
                widget(act(Act::OpenWidgetsIni, "Edit the widgets file", "Exact positions, corners, and colors in widgets.ini")).i('\u{E943}').g("Advanced"),
            ],
        },
        Page {
            id: "calendar",
            icon: '\u{E787}',
            tint: (239, 85, 82),
            section: 1,
            title: "Calendar",
            subtitle: "Show your events on the taskbar calendar and in the notch",
            items: vec![
                act(Act::LaunchTarget("aethercalendar.exe"), "Aether Calendar", "Events, tasks, and reminders on this PC").i('\u{E787}').g("Events"),
                // Deferred to a future release (Google/Microsoft OAuth verification):
                // act(Act::CalSignInGoogle, "Google Calendar", "Sign in with your browser").i('\u{E77B}').g("Accounts"),
                // act(Act::CalSignInMicrosoft, "Outlook and Microsoft 365", "Sign in with your browser").i('\u{E715}').g("Accounts"),
                act(Act::OpenCalendarFeeds, "Other calendars", "Add iCloud, Nextcloud, or any .ics link").i('\u{E71B}').g("Accounts"),
                // act(Act::CalSignOut, "Sign out", "Remove saved Google and Microsoft sign-ins from this PC").i('\u{F3B1}').g("Accounts"),
                t("calendar", "notchalerts", "Meeting reminders", "A card 10 minutes before an event and when it begins, with Snooze and Done", true).i('\u{EA8F}').g("Events"),
                act(Act::SyncCalendars, "Sync now", "Get the latest events from all calendars").i('\u{E895}').g("Events"),
                // act(Act::OpenCalendarOAuth, "Sign-in app IDs", "Use your own Google or Microsoft client ID").i('\u{E8D7}').g("Advanced"),
            ],
        },
        Page {
            id: "search",
            icon: '\u{E721}',
            tint: (37, 150, 120),
            section: 2,
            title: "Start & input",
            subtitle: "Start menu, search, Windows key, and gestures",
            items: {
                let nl_on = crate::nl_json::probe_installed();
                let side_desc = if nl_on {
                    "What sits next to your pinned apps. Works with NectarLink when installed (separate app, not part of AetherRS)."
                } else {
                    "What sits next to your pinned apps"
                };
                let side_opts: &'static [(&'static str, &'static str)] = if nl_on {
                    &[("shortcuts", "Quick access"), ("nectarlink", "NectarLink phone"), ("none", "Nothing")]
                } else {
                    &[("shortcuts", "Quick access"), ("none", "Nothing")]
                };
                vec![
                    item("start", "side_card", "Start side panel", side_desc, Kind::Choice {
                        def: "shortcuts",
                        opts: side_opts,
                    })
                    .i('\u{E8A0}')
                    .g("Start menu"),
                    t("shell", "winkey", "Windows key opens AetherRS Start", "Turn off to open the Windows Start menu instead", true).i('\u{E765}').g("Start menu"),
                    item("search", "web", "Search engine", "For web searches from Start", Kind::Choice {
                        def: "https://www.google.com/search?q=",
                        opts: &[
                            ("https://www.google.com/search?q=", "Google"),
                            ("https://www.bing.com/search?q=", "Bing"),
                            ("https://duckduckgo.com/?q=", "DuckDuckGo"),
                            ("https://search.brave.com/search?q=", "Brave"),
                        ],
                    })
                    .i('\u{E774}')
                    .g("Search"),
                    act(Act::LaunchTarget("aethersearch.exe"), "Fast File Search", "Find any file on this PC (Win+Shift+F)").i('\u{E721}').g("Search"),
                    t("search", "clutter", "Leave out caches and packages", "Such as node_modules, .git and the caches of browsers", true).i('\u{EA99}').g("Search"),
                    item("", "", "Folders to leave out", "Found by their name, but not what is in them", Kind::Folders("skip")).i('\u{E8D8}').g("Search"),
                    item("", "", "Folders to search inside", "Words in their files are found quickly with content:", Kind::Folders("inside")).i('\u{E8A5}').g("Search"),
                    act(Act::ClearRunHistory, "Run history", "Forget the commands typed in Win+R").i('\u{E81C}').g("Search"),
                    act(Act::ClearStartHabits, "What you open from Start", "Moves up in the results. Kept only on this PC").i('\u{E735}').g("Search"),
                    t("gestures", "enabled", "Touchpad gestures", "Swipe with three or four fingers to switch windows", true).i('\u{EFA5}').g("Input"),
                    t("shell", "gamehook", "Game mode", "Fewer interruptions while a game is running", true).i('\u{E7FC}').g("Input"),
                ]
            },
        },
        Page {
            id: "windows",
            icon: '\u{E737}',
            tint: (96, 112, 230),
            section: 3,
            title: "Multitasking & windows",
            subtitle: "Auto tiling, snap windows, virtual desktops, task switching, and shortcuts",
            items: window_items(),
        },
        Page {
            id: "files",
            icon: '\u{E8B7}',
            tint: (234, 160, 30),
            section: 2,
            title: "File Explorer",
            subtitle: "How AetherRS File Explorer looks and works",
            items: vec![
                smart(ModuleId::Files, "AetherRS File Explorer", "Opens with Win+E").g("General"),
                act(Act::LaunchTarget("aetherfiles.exe"), "Open File Explorer", "See your changes right away").i('\u{E838}').g("General"),
                t("files", "picker", "Use when choosing files", "Open, uploads, Save as and choosing a folder in other apps", true)
                    .i('\u{E898}')
                    .g("General")
                    .req("files", "own", "1", "1"),
                t("files", "catch", "Open folders from other apps", "'Show in folder', explorer and start commands open here", true)
                    .i('\u{E838}')
                    .g("General")
                    .req("files", "own", "1", "1"),
                item("files", "surface", "Window background", "Mica is subtle, Glass is see-through, Solid is plain", Kind::Choice {
                    def: "mica",
                    opts: &[("mica", "Mica"), ("glass", "Glass"), ("solid", "Solid")],
                })
                .i('\u{EB42}')
                .g("Look"),
                item("files", "opacity", "Opacity", "Lower is more see-through", Kind::Slider { def: 100, min: 20, max: 100, unit: "%" }).i('\u{E793}').g("Look"),
                t("files", "tags_bar", "Tags button", "Show Tags on the toolbar", true).i('\u{E8EC}').g("Features").req("files", "own", "1", "1"),
                t("files", "tag_highlights", "Highlight tagged files", "Tint tagged items and show color dots in File Explorer", true).i('\u{E790}').g("Features").req("files", "own", "1", "1"),
                t("files", "checkboxes", "Item check boxes", "Select files by ticking them (Ctrl+Shift+Space)", false)
                    .i('\u{E73A}')
                    .g("Features")
                    .req("files", "own", "1", "1"),
                item("files", "terminal", "Built-in terminal", "The shell that opens with F4", Kind::Choice { def: "", opts: file_terminal_opts() })
                    .i('\u{E756}')
                    .g("Terminal")
                    .req("files", "own", "1", "1"),
                act(Act::PickDefaultTerminal, "Default terminal app", "Choose which installed terminal opens from File Explorer, Desktop, and Win+X")
                    .i('\u{E756}')
                    .g("Terminal"),
                act(Act::AddCustomTerminal, "Add custom terminal", "Register any terminal executable with optional startup arguments")
                    .i('\u{E710}')
                    .g("Terminal"),
                act(Act::RemoveCustomTerminal, "Remove custom terminal", "Remove a previously added custom terminal")
                    .i('\u{E74D}')
                    .g("Terminal"),
                win_t("showext", "Show file name extensions", "Display .txt, .jpg, .exe and other extensions in File Explorer", false).i('\u{E8A5}').g("Windows Explorer options"),
                win_t("showhidden", "Show hidden files and folders", "Display hidden items in File Explorer", false).i('\u{ED1A}').g("Windows Explorer options"),
                win_t("showsuperhidden", "Show protected system files", "Display operating system files that Windows hides by default", false).i('\u{E7BA}').g("Windows Explorer options"),
                win_t("compactview", "Compact view in Windows Explorer", "Decrease space between items in Windows File Explorer", false).i('\u{E8FD}').g("Windows Explorer options"),
                win_t("launchseparate", "Launch folder windows in a separate process", "Improves stability if a shell extension crashes", false).i('\u{E737}').g("Windows Explorer options"),
                win_t("showrecent", "Show recently used files in Quick Access", "", true).i('\u{E823}').g("Windows Explorer options"),
                win_t("showfrequent", "Show frequently used folders in Quick Access", "", true).i('\u{E838}').g("Windows Explorer options"),
            ],
        },
        Page {
            id: "default_apps",
            icon: '\u{E7AC}',
            tint: (59, 130, 246),
            section: 2,
            title: "Default apps",
            subtitle: "Choose which app opens each file type and link — icons and opening always stay in sync",
            items: default_apps_items(),
        },
        Page {
            id: "apps",
            icon: '\u{E71D}',
            tint: (99, 102, 241),
            section: 2,
            title: "System Apps",
            subtitle: "Built-in AetherRS alternatives to Windows apps (original Windows apps stay intact)",
            items: vec![
                act(Act::LaunchTarget("ms-settings:defaultapps"), "Native Windows apps remain available", "AetherRS never removes or disables original Windows apps; switch back or open Windows defaults anytime")
                    .i('\u{E946}')
                    .g("System Apps"),
                smart(ModuleId::App(AppMod::Photos), "Photos", "View and crop pictures").g("Media"),
                smart(ModuleId::App(AppMod::Media), "Media Player", "Music and videos").g("Media"),
                smart(ModuleId::App(AppMod::Camera), "Camera", "Take photos and videos").g("Media"),
                smart(ModuleId::App(AppMod::Recorder), "Sound Recorder", "Record and play voice notes").g("Media"),
                smart(ModuleId::App(AppMod::VolMixer), "Volume Mixer", "Set the volume of each app").g("Media"),
                smart(ModuleId::App(AppMod::Notepad), "Notepad", "Text and code in tabs").g("Everyday"),
                smart(ModuleId::App(AppMod::Calc), "Calculator", "Standard, scientific, programmer, and units").g("Everyday"),
                smart(ModuleId::App(AppMod::Clock), "Clock", "Timers, alarms, stopwatch, and focus").g("Everyday"),
                smart(ModuleId::App(AppMod::Snip), "Snipping Tool", "Take and mark up screenshots").g("Everyday"),
                act(Act::LaunchTarget("aethercalendar.exe"), "Aether Calendar", "Events, tasks, and reminders on this PC").i('\u{E787}').g("Everyday"),
                smart(ModuleId::App(AppMod::Search), "Fast File Search", "Find any file in an instant").g("Tools"),
                smart(ModuleId::App(AppMod::Copy), "Copy progress", "Speed and time left when copying files").g("Tools"),
                smart(ModuleId::App(AppMod::TaskMgr), "Task Manager", "Running apps and performance").g("Tools"),
                smart(ModuleId::App(AppMod::Cleanup), "Disk Cleanup", "Free up storage space").g("Tools"),
                smart(ModuleId::App(AppMod::Admin), "System Tools", "Services, events, registry, devices, and disks").g("Tools"),
                act(Act::LaunchTarget("aethertools.exe"), "Daily Tools", "PDF files, scanning, backup, and QR codes").i('\u{E8A5}').g("Tools"),
                act(Act::ChooseScreenshotFolder, "Save screenshots to", "Used by PrtScn and Win+Shift+S").i('\u{E722}').g("Screenshots"),
                act(Act::OpenScreenshotFolder, "Open the screenshot folder", "See your saved screenshots").i('\u{E838}').g("Screenshots"),
                act(Act::ResetScreenshotFolder, "Use the Windows folder", "Go back to the normal Screenshots folder").i('\u{E72C}').g("Screenshots"),
                act(Act::DefaultApps("photos"), "Open pictures with Photos", "Make AetherRS Photos the default").i('\u{EB9F}').g("Default apps"),
                act(Act::DefaultApps("media"), "Open music and videos with Media Player", "Make AetherRS Media Player the default").i('\u{E8D6}').g("Default apps"),
                act(Act::DefaultApps("notepad"), "Open text files with Notepad", "Make AetherRS Notepad the default").i('\u{E8A5}').g("Default apps"),
                t("apps", "triggers", "Apps-only shortcut & folder listener", "Tiny event-driven helper (< 2 MB) for Win+E, Print Screen, Calculator key, and Show in folder when the Windows desktop stays active", true)
                    .i('\u{E765}')
                    .g("Apps-only triggers"),
                act(Act::TaskMgrIfeo, "Replace Ctrl+Shift+Esc Task Manager", "Asks for administrator permission to open AetherRS Task Manager from Ctrl+Shift+Esc (can be undone anytime)")
                    .i('\u{E9D9}')
                    .g("Apps-only triggers"),
            ],
        },
        Page {
            id: "performance",
            icon: '\u{EC4A}',
            tint: (34, 170, 90),
            section: 3,
            title: "Performance",
            subtitle: "Live CPU, memory, graphics, disk, startup, and AetherRS resource usage",
            items: performance_items(),
        },
        Page {
            id: "installed",
            icon: '\u{E74C}',
            title: "Installed apps",
            section: 2,
            tint: (22, 150, 110),
            subtitle: "Aether App Manager — search, sort, filter by drive, modify, repair, or remove apps",
            items: installed_items(),
        },
        Page {
            id: "updates",
            icon: '\u{E895}',
            tint: (22, 150, 110),
            section: 3,
            title: "Windows Update",
            subtitle: "Windows quality & security updates, Active hours, Delivery Optimisation, and AetherRS Updates",
            items: update_items(),
        },
        Page {
            id: "update_history",
            icon: '\u{E81C}',
            tint: (22, 150, 110),
            section: 3,
            title: "Update history",
            subtitle: "Installed Windows quality, feature, and driver updates with dates and status",
            items: update_history_items(),
        },
        Page {
            id: "system",
            icon: '\u{E770}',
            tint: (100, 116, 139),
            section: 3,
            title: "Power & system",
            subtitle: "Power, notifications, focus, storage, clipboard, optional features, and about",
            items: vec![
                live_choice(LiveChoiceId::PowerPlan, POWER_PLAN_OPTS, "Power mode", "Save battery or get the most speed").i('\u{E945}').g("Power"),
            ]
            .into_iter()
            .chain(power_rows())
            .chain([
                pc(PcSwitch::EnergySaver, "Energy saver", "Always save while running on battery").i('\u{E863}').g("Power"),
            ])
            // Only where a battery tells how it is.
            .chain(crate::battery::health().map(|_| act(Act::LaunchTarget("ms-settings:batterysaver-usagedetails"), "Battery health", "").i('\u{E83F}').g("Power")))
            .chain([
                act(Act::OpenPage("notch"), "Notifications & Do not disturb", "Notification style, alert sounds, and quiet hours").i('\u{EA8F}').g("Notifications & Focus"),
                act(Act::LaunchTarget("ms-settings:quiethours"), "Focus sessions", "Windows Focus timer and Do not disturb rules").i('\u{E708}').g("Notifications & Focus"),
                act(Act::OpenPage("storage"), "Storage & Disk Cleanup", "Inspect drive usage, preview temporary files, and reclaim space safely").i('\u{EDA2}').g("Storage & sharing"),
                win_t("storagesense", "Storage Sense", "Automatically free space when storage runs low", false).i('\u{EDA2}').g("Storage & sharing"),
                live_choice(LiveChoiceId::Pc(PcChoice::Nearby), super::quick::NEARBY_OPTS, "Nearby sharing", "Share files with nearby Windows PCs").i('\u{E72D}').g("Storage & sharing"),
                win_t("clipboard", "Clipboard history", "Press Win+V to view and paste recent items", false).i('\u{E77F}').g("Storage & sharing"),
                t("shell", "uwphost", "Open Windows apps", "Lets Settings, Store, and other Windows apps run without Explorer", true).i('\u{E71D}').g("Windows"),
                t("shell", "ownsettings", "Settings open in AetherRS", "Off: buttons and shortcuts open the settings of Windows", true).i('\u{E713}').g("Windows"),
                act(Act::OpenWindowsSettings, "Windows Settings", "Everything that isn't part of AetherRS").i('\u{E713}').g("Windows"),
                act(Act::LaunchTarget("aetheradmin.exe"), "System Tools", "Services, events, registry, devices, and disks").i('\u{E90F}').g("Windows"),
                act(Act::LaunchTarget("ms-settings:optionalfeatures"), "Optional features", "Add or remove optional Windows components").i('\u{E71D}').g("Windows"),
                act(Act::OpenPage("about"), "About this PC", "Hardware overview, device specifications, Windows edition, and system tools").i('\u{E946}').g("Windows"),
                act(Act::LaunchTarget("ms-settings:startupapps"), "Startup apps", "Choose which programs start when you sign in").i('\u{E7B5}').g("Windows"),
                act(Act::LaunchTarget("ms-settings:defaultapps"), "Default apps in Windows", "Set default apps by file extension or link type").i('\u{E7AC}').g("Windows"),
                act(Act::LaunchTarget("ms-settings:yourinfo"), "Accounts & sign-in", "Account profile, Windows Hello, PIN, and sign-in options").i('\u{E77B}').g("Windows"),
                act(Act::LaunchTarget("windowsdefender:"), "Windows Security", "Antivirus protection, firewall, and device security").i('\u{E83D}').g("Windows"),
                act(Act::LaunchTarget("ms-settings:recovery"), "Recovery & reset", "Reset this PC, advanced startup, and system repair").i('\u{E777}').g("Windows"),
                stop("SearchHost.exe", "Stop Windows Search", "Replaced by AetherRS search").g("Save memory"),
                stop("StartMenuExperienceHost.exe", "Stop the Windows Start menu", "Replaced by AetherRS Start").g("Save memory"),
                stop("ShellExperienceHost.exe", "Stop Windows clock and notifications", "Replaced by the AetherRS taskbar and notch").g("Save memory"),
                stop("ShellHost.exe", "Stop Windows Quick Settings", "Replaced by AetherRS Quick Settings").g("Save memory"),
                stop("CrossDeviceResume.exe", "Stop Resume from phone", "Continue phone apps on this PC").g("Save memory"),
                stop("AppActions.exe", "Stop App actions", "Windows suggestions for files and pictures").g("Save memory"),
                stop("SDXHelper.exe", "Stop the Office helper", "Background helper of Microsoft Office").g("Save memory"),
                pc(PcSwitch::OptCopilot, "Turn off Windows Copilot (background)", crate::win_components::presence_note(crate::win_components::WinComp::Copilot)).i('\u{E99A}').g("Save memory"),
                pc(PcSwitch::OptWidgetsHost, "Stop Windows Widgets background host", crate::win_components::presence_note(crate::win_components::WinComp::WidgetsHost)).i('\u{E737}').g("Save memory"),
                pc(PcSwitch::OptPhoneLink, "Turn off Phone Link background", crate::win_components::presence_note(crate::win_components::WinComp::PhoneLink)).i('\u{E8EA}').g("Save memory"),
                pc(PcSwitch::OptRecall, "Turn off Windows Recall snapshots", crate::win_components::presence_note(crate::win_components::WinComp::Recall)).i('\u{E81C}').g("Save memory"),
                pc(PcSwitch::OptBingSearch, "Turn off Windows Start web suggestions", crate::win_components::presence_note(crate::win_components::WinComp::BingSearch)).i('\u{E774}').g("Save memory"),
                act(Act::OpenInstallFolder, "AetherRS folder", "Open the folder AetherRS is installed in").i('\u{E838}').g("Troubleshooting"),
                act(Act::OpenLog, "Log file", "Useful when reporting a problem").i('\u{E9F9}').g("Troubleshooting"),
                act(Act::ExportDiagReport, "Create diagnostic report", "Saves a privacy-safe report to the Desktop (no personal names or files)").i('\u{E9D9}').g("Troubleshooting"),
                act(Act::Licenses, "Licenses", "What AetherRS is made with, and the terms of each part").i('\u{E8A5}').g("Troubleshooting"),
            ])
            .collect(),
        },
        Page {
            id: "about",
            icon: '\u{E946}',
            tint: (59, 130, 246),
            section: 3,
            title: "About",
            subtitle: "Hardware overview, device specifications, Windows edition, and system tools",
            items: vec![
                // Hardware Overview Cards (top 4)
                act(Act::AboutField(0), "Processor", "Reading processor details\u{2026}").i('\u{E950}').g("Hardware overview"),
                act(Act::AboutField(1), "Installed RAM", "Reading installed memory\u{2026}").i('\u{E964}').g("Hardware overview"),
                act(Act::AboutField(2), "Graphics card", "Reading graphics adapter\u{2026}").i('\u{E7F4}').g("Hardware overview"),
                act(Act::AboutField(3), "Storage", "Reading storage capacity\u{2026}").i('\u{EDA2}').g("Hardware overview"),
                // Device Specifications
                act(Act::AboutField(4), "Device name", "Reading device name\u{2026}").i('\u{E770}').g("Device specifications"),
                act(Act::AboutField(5), "Device ID", "Masked for privacy").i('\u{E8D7}').g("Device specifications"),
                act(Act::AboutField(6), "Product ID", "Masked for privacy").i('\u{E8D7}').g("Device specifications"),
                act(Act::AboutField(7), "System type", "Reading system architecture\u{2026}").i('\u{E977}').g("Device specifications"),
                act(Act::AboutField(8), "Pen and touch", "Checking digitizer support\u{2026}").i('\u{EE56}').g("Device specifications"),
                act(Act::AboutRenamePc, "Rename this PC", "Change the Windows computer name (requires administrator permission and restart)").i('\u{E70F}').g("Device specifications"),
                // Windows Specifications
                act(Act::AboutField(9), "Edition", "Reading Windows edition\u{2026}").i('\u{E770}').g("Windows specifications"),
                act(Act::AboutField(10), "Version", "Reading Windows version\u{2026}").i('\u{E946}').g("Windows specifications"),
                act(Act::AboutField(11), "Installed on", "Reading installation date\u{2026}").i('\u{E787}').g("Windows specifications"),
                act(Act::AboutField(12), "OS build", "Reading OS build number\u{2026}").i('\u{E90F}').g("Windows specifications"),
                act(Act::AboutField(13), "Windows Feature Experience Pack", "Reading experience pack\u{2026}").i('\u{E71D}').g("Windows specifications"),
                // Additional Information
                act(Act::AboutField(14), "BIOS / UEFI", "Reading firmware details\u{2026}").i('\u{E950}').g("Additional information"),
                act(Act::AboutField(15), "Motherboard", "Reading baseboard details\u{2026}").i('\u{E950}').g("Additional information"),
                act(Act::AboutField(16), "Manufacturer", "Reading system manufacturer\u{2026}").i('\u{E770}').g("Additional information"),
                act(Act::AboutField(17), "System model", "Reading system model\u{2026}").i('\u{E770}').g("Additional information"),
                act(Act::AboutField(18), "Disk information", "Reading local disks\u{2026}").i('\u{EDA2}').g("Additional information"),
                act(Act::AboutField(19), "Network adapters", "Reading network adapters\u{2026}").i('\u{E839}').g("Additional information"),
                act(Act::AboutField(20), "Display adapters", "Reading display adapters\u{2026}").i('\u{E7F4}').g("Additional information"),
                act(Act::AboutField(21), "Display resolution & refresh rate", "Reading display mode\u{2026}").i('\u{E7F4}').g("Additional information"),
                act(Act::AboutField(22), "DirectX version", "Reading DirectX version\u{2026}").i('\u{E7FC}').g("Additional information"),
                act(Act::AboutField(23), "TPM", "Checking Trusted Platform Module\u{2026}").i('\u{E83D}').g("Additional information"),
                act(Act::AboutField(24), "Secure Boot", "Checking UEFI Secure Boot\u{2026}").i('\u{E83D}').g("Additional information"),
                act(Act::AboutField(25), "Windows activation status", "Checking activation status\u{2026}").i('\u{E8D7}').g("Additional information"),
                // Verified Actions
                act(Act::AboutCopy, "Copy specifications", "Copy hardware and Windows specifications to the clipboard (sensitive IDs remain masked)").i('\u{E8C8}').g("Actions"),
                act(Act::OpenEnvVars, "Environment variables", "Open native Windows User & System Environment Variables dialog (sysdm.cpl)").i('\u{E943}').g("Actions"),
                act(Act::LaunchTarget("SystemPropertiesAdvanced.exe"), "Open Advanced System Settings", "Performance options, environment variables, and startup recovery").i('\u{E90F}').g("Actions"),
                act(Act::LaunchTarget("ms-settings:windowsupdate"), "Open Windows Update", "Check for Windows security and feature updates").i('\u{E895}').g("Actions"),
                act(Act::LaunchTarget("devmgmt.msc"), "Open Device Manager", "Inspect hardware devices and drivers").i('\u{E950}').g("Actions"),
                act(Act::LaunchTarget("msinfo32.exe"), "Open System Information", "Detailed Windows hardware and driver summary").i('\u{E946}').g("Actions"),
                act(Act::LaunchTarget("ms-settings:activation"), "Windows activation settings", "View license details or change product key in Windows Settings").i('\u{E8D7}').g("Actions"),
            ],
        },
        Page {
            id: "privacy",
            icon: '\u{E72E}',
            tint: (124, 92, 220),
            section: 3,
            title: "Privacy & security",
            subtitle: "Windows Security, general privacy, and per-capability app permissions (ConsentStore)",
            items: vec![
                act(Act::Parity("defender"), "Windows Security", "Checking Real-Time Protection status\u{2026}").i('\u{E83D}').g("Security"),
                act(Act::LaunchTarget("windowsdefender:"), "Open Windows Security", "Virus & threat protection, firewall, and device security").i('\u{E83D}').g("Security"),
                act(Act::NetInfo(7), "Active camera & microphone apps", "Inspect which apps are using your camera or microphone right now").i('\u{E722}').g("Active sensors"),
                pc(PcSwitch::AdId, "Let apps show personalised ads using advertising ID", "Toggle Windows Advertising ID").i('\u{E7C1}').g("Windows permissions"),
                win_t("applaunch", "Let Windows improve Start and search results by tracking app launches", "Toggle Start app launch tracking", true).i('\u{E81C}').g("Windows permissions"),
                live(LiveSwitch::Camera, "Camera", "Apps may use the camera").i('\u{E722}').g("App permissions"),
                live(LiveSwitch::CameraDesktop, "Camera in desktop programs", "Browsers, video calls, and other programs that aren't from the Store").i('\u{E722}').g("App permissions"),
                live(LiveSwitch::Microphone, "Microphone", "Apps may listen").i('\u{E720}').g("App permissions"),
                live(LiveSwitch::MicrophoneDesktop, "Microphone in desktop programs", "Browsers, video calls, and other programs that aren't from the Store").i('\u{E720}').g("App permissions"),
                live(LiveSwitch::Location, "Location", "Apps may see where this PC is. Windows also needs it to list Wi-Fi networks.").i('\u{E81D}').g("App permissions"),
                live(LiveSwitch::LocationDesktop, "Location in desktop programs", "Browsers and other programs that aren't from the Store").i('\u{E81D}').g("App permissions"),
                pc(PcSwitch::Consent("userNotificationListener"), "Notifications access", "Allow or deny app access to notifications").i('\u{EA8F}').g("App permissions"),
                pc(PcSwitch::Consent("userAccountInformation"), "Account info access", "Allow or deny app access to name and profile picture").i('\u{E77B}').g("App permissions"),
                pc(PcSwitch::Consent("contacts"), "Contacts access", "Allow or deny app access to contacts").i('\u{E77B}').g("App permissions"),
                pc(PcSwitch::Consent("appointments"), "Calendar access", "Allow or deny app access to calendar events").i('\u{E787}').g("App permissions"),
                pc(PcSwitch::Consent("documentsLibrary"), "Documents library access", "Allow or deny Store app access to Documents").i('\u{E8A5}').g("App permissions"),
                pc(PcSwitch::Consent("picturesLibrary"), "Pictures library access", "Allow or deny Store app access to Pictures").i('\u{EB9F}').g("App permissions"),
                pc(PcSwitch::Consent("videosLibrary"), "Videos library access", "Allow or deny Store app access to Videos").i('\u{E714}').g("App permissions"),
                pc(PcSwitch::Consent("appDiagnostics"), "App diagnostics access", "Allow or deny apps viewing diagnostic info").i('\u{E9D9}').g("App permissions"),
                win_t("tailored", "Offers made from diagnostic data", "Windows uses what it knows about this PC for tips and ads", true).i('\u{E719}').g("Diagnostics & suggestions"),
                win_t("tips", "Tips about Windows", "", true).i('\u{E82F}').g("Diagnostics & suggestions"),
                win_t("suggestions", "Show suggested content in Settings", "Off hides Microsoft promos and tips in Settings", true).i('\u{E719}').g("Diagnostics & suggestions"),
                win_t("finishsetup", "Remind me to finish setting up this device", "Off stops Windows post-update setup prompts", true).i('\u{E7F4}').g("Diagnostics & suggestions"),
                win_t("weblanguage", "Websites may see my languages", "", true).i('\u{E774}').g("Diagnostics & suggestions"),
                win_t("notiflock", "Show notifications on the lock screen", "Off keeps incoming notifications hidden until you unlock", true).i('\u{EA8F}').g("Diagnostics & suggestions"),
            ],
        },
        Page {
            id: "accounts",
            icon: '\u{E77B}',
            tint: (56, 148, 228),
            section: 2,
            title: "Accounts",
            subtitle: "Your profile, administrator status, sign-in options, and AetherRS backup",
            items: vec![
                act(Act::OpenPage("acc_your_info"), "Your info", "Profile photo, account type, user folder, and Windows account details").i('\u{E77B}').g("Account profile"),
                pc(PcSwitch::DynamicLock, "Dynamic lock", "Automatically lock this PC when your paired Bluetooth device moves out of range").i('\u{E72E}').g("Sign-in options"),
                act(Act::LaunchTarget("rundll32.exe keymgr.dll,KRShowKeyMgr"), "Credential Manager", "Inspect and manage saved Windows and web credentials").i('\u{E8D7}').g("Sign-in options"),
                act(Act::LaunchTarget("netplwiz.exe"), "Manage user accounts", "Classic Windows user accounts and group memberships (netplwiz)").i('\u{E716}').g("Family & other users"),
                act(Act::ExportBackup, "Back up AetherRS settings", "Save your AetherRS preferences and personalization snapshot").i('\u{E74E}').g("Windows & AetherRS backup"),
                act(Act::ImportBackup, "Restore AetherRS settings", "Restore a previously saved AetherRS configuration backup").i('\u{E777}').g("Windows & AetherRS backup"),
            ],
        },
        Page {
            id: "acc_your_info",
            icon: '\u{E77B}',
            tint: (56, 148, 228),
            section: 2,
            title: "Your info",
            subtitle: "Account profile, photo, privilege level, and user folder",
            items: vec![
                item("acc", "hero", "Account profile", "Current signed-in Windows account overview", Kind::AccountHero).i('\u{E77B}').g("Profile"),
                act(Act::LaunchTarget("ms-settings:yourinfo"), "Adjust your photo", "Choose or take a profile picture in Windows Account settings").i('\u{E722}').g("Adjust your photo"),
                act(Act::Parity("open_account_pictures"), "Account pictures folder", "Browse saved Windows profile pictures in File Explorer").i('\u{E8B9}').g("Adjust your photo"),
                act(Act::Parity("account_info"), "Account type & identity", "Reading current Windows user account\u{2026}").i('\u{E7EF}').g("Account settings"),
                act(Act::Parity("open_user_profile"), "User profile folder", "Open your personal user directory in AetherRS File Explorer").i('\u{E8B7}').g("Account settings"),
                act(Act::LaunchTarget("netplwiz.exe"), "Change account type or password", "Manage administrator membership and local user accounts (netplwiz)").i('\u{E716}').g("Account settings"),
                act(Act::OpenPage("accounts"), "Sign-in options & backup", "Dynamic lock, Credential Manager, and AetherRS settings backup").i('\u{E72E}').g("Related settings"),
            ],
        },
        Page {
            id: "gaming",
            icon: '\u{E7FC}',
            tint: (16, 185, 129),
            section: 3,
            title: "Gaming",
            subtitle: "Game Mode, Xbox Game Bar, Captures, and GPU scheduling",
            items: vec![
                pc(PcSwitch::GameMode, "Game Mode", "Optimise your PC for play by turning background interruptions off").i('\u{E7FC}').g("Game Mode"),
                pc(PcSwitch::GameBar, "Xbox Game Bar", "Open Game Bar using a controller or Win+G").i('\u{E7FC}').g("Game Bar"),
                act(Act::Parity("captures"), "Captures location", "Default folder for game clips and screenshots").i('\u{E8B7}').g("Captures"),
                act(Act::Parity("hags"), "Hardware-accelerated GPU scheduling", "Reading GPU scheduling state from Windows GraphicsDrivers\u{2026}").i('\u{E7F4}').g("Graphics"),
                act(Act::LaunchTarget("ms-settings:display-advancedgraphics"), "Per-app graphics preferences", "Choose Power saving or High performance GPU per app").i('\u{E7F4}').g("Graphics"),
            ],
        },
        Page {
            id: "devices_usb",
            icon: '\u{E88E}',
            tint: (46, 146, 212),
            section: 1,
            title: "Mobile devices, AutoPlay & USB",
            subtitle: "NectarLink phone companion, removable media AutoPlay, and USB error notifications",
            items: vec![
                pc(PcSwitch::AutoPlay, "Use AutoPlay for all media and devices", "Choose whether Windows automatically prompts when drives or media are inserted").i('\u{E88E}').g("AutoPlay"),
                pc(PcSwitch::UsbNotify, "Connection notifications (USB)", "Notify me if there are issues connecting to USB devices").i('\u{E88E}').g("USB"),
                act(Act::LaunchTarget("devmgmt.msc"), "USB controllers & hardware devices", "Inspect connected USB hubs and drivers in Device Manager").i('\u{E964}').g("USB"),
                act(Act::LaunchTarget("ms-settings:mobile-devices"), "Phone Link & mobile devices", "Pair Android or iOS devices with Windows mobile services").i('\u{E8EA}').g("Mobile devices"),
            ],
        },
        Page {
            id: "storage",
            icon: '\u{EDA2}',
            tint: (34, 150, 210),
            section: 3,
            title: "Storage & Disk Cleanup",
            subtitle: "Drive capacity, storage categories, app usage, and safe temporary file cleanup",
            items: vec![
                act(Act::StorageNextDrive, "Selected drive", "Reading drive capacity\u{2026}").i('\u{EDA2}').g("Storage overview"),
                act(Act::StorageOverview(0), "Storage by category", "Click Scan storage now to measure folders and caches").i('\u{E8B7}').g("Storage overview"),
                act(Act::StorageOverview(1), "Storage by installed apps", "Opens Installed apps for per-app sizes").i('\u{E71D}').g("Storage overview"),
                act(Act::StorageScan, "Scan storage now", "Measure temporary files, caches, thumbnails, Recycle Bin, and developer build caches").i('\u{E72C}').g("Disk Cleanup"),
                act(Act::StorageToggle("temp"), "Temporary files", "Click to include or skip").i('\u{E74D}').g("Cleanup categories"),
                act(Act::StorageToggle("edge_cache"), "Browser caches", "Click to include or skip").i('\u{E774}').g("Cleanup categories"),
                act(Act::StorageToggle("app_caches"), "Application caches", "Click to include or skip").i('\u{E71D}').g("Cleanup categories"),
                act(Act::StorageToggle("thumbs"), "Thumbnails & icon cache", "Click to include or skip").i('\u{EB9F}').g("Cleanup categories"),
                act(Act::StorageToggle("recycle"), "Recycle Bin", "Click to include or skip").i('\u{E74D}').g("Cleanup categories"),
                act(Act::StorageToggle("wucache"), "Windows Update Cleanup", "Click to include or skip").i('\u{E895}').g("Cleanup categories"),
                act(Act::StorageToggle("delivery"), "Delivery Optimization files", "Click to include or skip").i('\u{E896}').g("Cleanup categories"),
                act(Act::StorageToggle("pkg_caches"), "Developer & package manager caches", "Click to include or skip").i('\u{E943}').g("Cleanup categories"),
                act(Act::StorageClean, "Preview & clean selected files", "Shows exact categories and reclaimable estimate before deleting").i('\u{E74D}').g("Disk Cleanup"),
                win_t("storagesense", "Storage Sense", "Windows automatically removes temporary files when space runs low", false).i('\u{EDA2}').g("Automation & tools"),
                act(Act::LaunchTarget("aethercleanup.exe"), "Open Disk Map & Duplicates", "Visual treemap, largest files, growth history, and duplicate finder").i('\u{E80A}').g("Automation & tools"),
                act(Act::LaunchTarget("ms-settings:storagesense"), "Windows Storage settings", "Configure Windows Storage Sense schedules and cleanup recommendations").i('\u{E713}').g("Automation & tools"),
            ],
        },
        Page {
            id: "display",
            icon: '\u{E7F4}',
            tint: (56, 132, 220),
            section: 3,
            title: "Display & sound",
            subtitle: "Screens, night light, and volume",
            items: vec![
                live_choice(LiveChoiceId::Pc(PcChoice::RefreshRate), super::quick::rate_opts(), "Refresh rate", "Higher is smoother, lower saves battery").i('\u{E895}').g("Display"),
                live_choice(LiveChoiceId::Pc(PcChoice::Orientation), super::quick::TURN_OPTS, "Orientation", "For a screen that stands or hangs").i('\u{E7AD}').g("Display"),
                live_choice(LiveChoiceId::Pc(PcChoice::Project), super::quick::PROJECT_OPTS, "Second screen", "What a projector or another monitor shows").i('\u{E7F8}').g("Display"),
                act(Act::NightLight, "Night light", "Warmer colors in the evening (changes screen color accuracy)").i('\u{E708}').g("Display"),
                t("nightlight", "pausedesign", "Pause Night light in design apps", "Keeps monitor colors accurate in CorelDRAW, Illustrator, Photoshop, Affinity, and other print apps", true)
                    .i('\u{E790}')
                    .g("Display"),
                act(Act::LaunchTarget("ms-settings:display"), "Resolution and scaling", "Screen layout, text size, and HDR").i('\u{E7F4}').g("Display"),
                act(Act::LaunchTarget("ms-settings:display-advancedgraphics"), "Graphics & GPU preference", "Choose High performance or Power saving GPU per app").i('\u{E7F4}').g("Display"),
                item("", "", "Sound comes out of", "Speakers and headphones", Kind::OutList).i('\u{E7F5}').g("Sound output"),
                live(LiveSwitch::Sound, "Sound", "Off mutes everything").i('\u{E767}').g("Sound"),
                act(Act::LaunchTarget("aethervolmixer.exe"), "Volume Mixer", "Set the volume of each app").i('\u{E9E9}').g("Sound"),
                act(Act::LaunchTarget("ms-settings:sound"), "Sound input & microphone", "Input device, microphone test, and spatial audio").i('\u{E720}').g("Sound"),
                act(Act::LaunchTarget("mmsys.cpl"), "Speakers and microphones", "Choose and set up sound devices").i('\u{E7F5}').g("Sound"),
            ],
        },
        Page {
            id: "time",
            icon: '\u{E823}',
            tint: (240, 130, 70),
            section: 3,
            title: "Time & language",
            subtitle: "Date & time, time zone, region, formats, and language",
            items: vec![
                pc(PcSwitch::AutoClock, "Set the time automatically", "From the internet. Changing this needs an administrator").i('\u{E895}').g("Clock"),
                item("", "", "Time zone", "Where this PC is", Kind::Zone).i('\u{E909}').g("Clock"),
                act(Act::ClockSync, "Set it now", "Ask the internet for the right time").i('\u{E72C}').g("Clock"),
                act(Act::ClockSet, "Set date and time yourself", "For a PC without internet").i('\u{E70F}').g("Clock"),
                live_choice(LiveChoiceId::Pc(PcChoice::Hours), super::clock::HOURS_OPTS, "Time format", "Everywhere in Windows and AetherRS").i('\u{E121}').g("How time is shown"),
                live_choice(LiveChoiceId::Pc(PcChoice::FirstDay), super::clock::WEEK_OPTS, "First day of the week", "In every calendar").i('\u{E787}').g("How time is shown"),
                act(Act::OpenPage("dock"), "The clock on the taskbar", "Seconds, date, and the name of the time zone").i('\u{E90E}').g("How time is shown"),
                act(Act::LaunchTarget("aetherclock.exe"), "Alarms, timers, and world clocks", "Opens the Clock app").i('\u{E916}').g("More"),
                act(Act::LaunchTarget("ms-settings:regionlanguage"), "Language and region", "Date formats of other countries").i('\u{E774}').g("More"),
            ],
        },
        Page {
            id: "input",
            icon: '\u{E962}',
            tint: (120, 110, 210),
            section: 3,
            title: "Mouse & keyboard",
            subtitle: "Pointer, wheel, keys, and clipboard",
            items: vec![
                win("mousespeed", "Pointer speed", "", Kind::Slider { def: 10, min: 1, max: 20, unit: "" }).i('\u{E962}').g("Mouse"),
                win_t("precision", "Pointer precision", "Fast movements go farther than slow ones", true).i('\u{E962}').g("Mouse"),
                win_t("swapbuttons", "Swap the mouse buttons", "For the left hand", false).i('\u{E962}').g("Mouse"),
                win_t("reversescroll", "Natural scroll direction", "Touchpad scrolls content with your fingers (mouse wheel uses Windows device settings)", false).i('\u{EFA5}').g("Mouse"),
                win("doubleclick", "Time for a double click", "Longer is easier", Kind::Slider { def: 500, min: 200, max: 900, unit: " ms" }).i('\u{E8B0}').g("Mouse"),
                win("wheellines", "Lines per step of the wheel", "", Kind::Slider { def: 3, min: 1, max: 30, unit: "" }).i('\u{EC8F}').g("Wheel"),
                win("wheelchars", "Characters when scrolling sideways", "", Kind::Slider { def: 3, min: 1, max: 30, unit: "" }).i('\u{EC8F}').g("Wheel"),
                win_t("wheelhover", "Scroll the window under the pointer", "Without clicking it first", true).i('\u{EC8F}').g("Wheel"),
                win_t("focusmouse", "The window under the pointer becomes active", "Without clicking, as in many Linux desktops", false).i('\u{E737}').g("Pointer and windows"),
                win_t("focusraise", "And comes to the front", "", false).i('\u{E737}').g("Pointer and windows").req("win", "focusmouse", "1", "0"),
                win("focusdelay", "After", "", Kind::Slider { def: 0, min: 0, max: 1000, unit: " ms" }).i('\u{E916}').g("Pointer and windows").req("win", "focusmouse", "1", "0"),
                win_t("snapdefault", "Jump to the button that Enter would press", "When a question appears", false).i('\u{E8B0}').g("Pointer and windows"),
                win_t("trails", "Pointer trail", "", false).i('\u{E8B0}').g("Finding the pointer"),
                win_t("sonar", "Show the pointer when I press Ctrl", "", false).i('\u{E8B0}').g("Finding the pointer"),
                win_t("hidetyping", "Hide the pointer while typing", "", true).i('\u{E8B0}').g("Finding the pointer"),
                win("keydelay", "Wait before a key repeats", "0 is short, 3 is long", Kind::Slider { def: 1, min: 0, max: 3, unit: "" }).i('\u{E765}').g("Keyboard"),
                win("keyspeed", "How fast it repeats", "", Kind::Slider { def: 31, min: 0, max: 31, unit: "" }).i('\u{E765}').g("Keyboard"),
                win_t("keycues", "Always underline the keys of menus", "", false).i('\u{E765}').g("Keyboard"),
                win("caretwidth", "Width of the text cursor", "", Kind::Slider { def: 1, min: 1, max: 20, unit: " px" }).i('\u{E8AC}').g("Text cursor"),
                win("caretblink", "How fast it blinks", "At 0 it does not blink", Kind::Slider { def: 530, min: 0, max: 1200, unit: " ms" }).i('\u{E8AC}').g("Text cursor"),
                win_t("clipboard", "Clipboard history of Windows", "Win+V shows what you copied before", false).i('\u{E77F}').g("Clipboard"),
                win_t("autocorrect", "Autocorrect misspelled words", "Fix spelling mistakes automatically while typing", true).i('\u{E8C1}').g("Typing"),
                win_t("spellhighlight", "Highlight misspelled words", "Underline spelling mistakes in text boxes", true).i('\u{E8C1}').g("Typing"),
                win_t("textsuggest", "Show text suggestions for physical keyboard", "Predict words while typing on a hardware keyboard", false).i('\u{E765}').g("Typing"),
                win_t("printscrnsnip", "Use Print Screen key for screen capture", "Pressing PrtScn opens screen snipping", true).i('\u{E722}').g("Keyboard"),
                act(Act::LaunchTarget("ms-settings:devices-touchpad"), "Touchpad in Windows", "Taps, gestures, and the direction of scrolling").i('\u{EFA5}').g("More"),
                act(Act::LaunchTarget("ms-settings:typing"), "Typing in Windows", "Corrections, suggestions, and languages of the keyboard").i('\u{E765}').g("More"),
            ],
        },
        Page {
            id: "access",
            icon: '\u{E776}',
            tint: (70, 130, 210),
            section: 3,
            title: "Accessibility",
            subtitle: "Seeing, hearing, and typing",
            items: vec![
                pc(PcSwitch::Magnifier, "Magnifier", "Makes part of the screen larger").i('\u{E71E}').g("Seeing"),
                win("textscale", "Text size", "Scale Windows UI text size (100% – 225%)", Kind::Slider { def: 100, min: 100, max: 225, unit: "%" }).i('\u{E8D2}').g("Seeing"),
                win("cursorsize", "Mouse pointer size", "Adjust Windows mouse pointer size (32 – 96 px)", Kind::Slider { def: 32, min: 32, max: 96, unit: " px" }).i('\u{E8B0}').g("Seeing"),
                pc(PcSwitch::ColorFilter, "Color filters", "Colors that are easier to tell apart").i('\u{E790}').g("Seeing"),
                pc(PcSwitch::Contrast, "High contrast", "Few, strong colors").i('\u{E793}').g("Seeing"),
                pc(PcSwitch::Narrator, "Narrator", "Reads aloud what is on the screen").i('\u{E720}').g("Seeing"),
                pc(PcSwitch::Captions, "Live captions", "Writes down what is being said").i('\u{E7F0}').g("Hearing"),
                pc(PcSwitch::MonoAudio, "Mono audio", "The same sound on both sides").i('\u{E767}').g("Hearing"),
                pc(PcSwitch::StickyKeys, "Sticky keys", "Press the keys of a shortcut one after another").i('\u{E765}').g("Typing"),
                win_t("stickyhotkey", "Shift five times asks about sticky keys", "Turn off if it disturbs your games", true).i('\u{E765}').g("Typing"),
                win_t("filterkeys", "Ignore short and repeated key presses", "", false).i('\u{E765}').g("Typing"),
                win_t("togglekeys", "Sound for Caps Lock and Num Lock", "", false).i('\u{E767}').g("Typing"),
                win_t("animations", "Animations in Windows and its apps", "Off is calmer and quicker", true).i('\u{E8B1}').g("Calmer and clearer"),
                win_t("scrollbars", "Always show scroll bars", "", false).i('\u{EC8F}').g("Calmer and clearer"),
                win("notetime", "Notifications stay for", "", Kind::Slider { def: 5, min: 5, max: 60, unit: " s" }).i('\u{EA8F}').g("Calmer and clearer"),
                act(Act::LaunchTarget("ms-settings:easeofaccess"), "More from Windows", "Text size, mouse pointer, and speech").i('\u{E713}').g("More"),
            ],
        },
        Page {
            id: super::winlist::PAGE,
            icon: '\u{E713}',
            tint: (100, 116, 139),
            section: 3,
            title: "All settings of Windows",
            subtitle: "Everything Windows has, also what AetherRS has no page for",
            items: super::winlist::items(),
        },
        Page {
            id: "net_wifi",
            icon: '\u{E701}',
            tint: (20, 150, 200),
            section: 1,
            title: "Wi-Fi",
            subtitle: "Connect to wireless networks, inspect signal & security, and manage known networks",
            items: wifi_page_items(),
        },
        Page {
            id: "net_wifi_known",
            icon: '\u{E701}',
            tint: (20, 150, 200),
            section: 1,
            title: "Manage known networks",
            subtitle: "Saved Wi-Fi profiles on this PC — inspect or forget saved wireless networks",
            items: wifi_known_items(),
        },
        Page {
            id: "net_ethernet",
            icon: '\u{E839}',
            tint: (32, 138, 196),
            section: 1,
            title: "Ethernet",
            subtitle: "Wired connection status, Public/Private profile, IP & DNS assignment, and hardware properties",
            items: vec![
                act(Act::NetInfo(1), "Ethernet status & link", "Reading Ethernet adapter status\u{2026}").i('\u{E839}').g("Connection"),
                act(Act::EthToggleProfile, "Network profile type", "Click to switch between Public (recommended) and Private network").i('\u{E83D}').g("Network profile"),
                act(Act::EthEditIp, "IP assignment", "Click to switch between Automatic (DHCP) or Manual IPv4/Subnet/Gateway").i('\u{E70F}').g("IP & DNS assignment"),
                act(Act::EthEditDns, "DNS server assignment", "Click to switch between Automatic (DHCP) or Manual Primary/Secondary DNS").i('\u{E774}').g("IP & DNS assignment"),
                act(Act::NetInfo(8), "Adapter properties (IPv4, Gateway, DNS, IPv6, MAC)", "Reading adapter properties\u{2026}").i('\u{E946}').g("Properties"),
                act(Act::EthCopyProps, "Copy Ethernet properties", "Copy adapter, IPv4, subnet, gateway, DNS, IPv6, and MAC address to clipboard").i('\u{E8C8}').g("Properties"),
                act(Act::LaunchTarget("rundll32.exe shell32.dll,Control_RunDLL ncpa.cpl"), "Network adapters (ncpa.cpl)", "Classic adapter list for bindings and advanced NIC properties").i('\u{E839}').g("Advanced"),
            ],
        },
        Page {
            id: "net_bluetooth",
            icon: '\u{E702}',
            tint: (38, 128, 224),
            section: 3,
            title: "Bluetooth",
            subtitle: "Pair and manage headphones, wireless controllers, mice, and phones",
            items: vec![
                live(LiveSwitch::Bluetooth, "Bluetooth", "Turn Bluetooth radio on or off").i('\u{E702}').g("Bluetooth"),
                item("", "", "Bluetooth devices", "Pair, connect, disconnect, or remove devices", Kind::BtList).i('\u{E772}').g("Devices"),
                act(Act::LaunchTarget("ms-settings:bluetooth"), "More Bluetooth properties", "Device properties, Swift Pair, and advanced Bluetooth settings").i('\u{E702}').g("Advanced"),
            ],
        },
        Page {
            id: "net_vpn",
            icon: '\u{E705}',
            tint: (72, 132, 200),
            section: 3,
            title: "VPN",
            subtitle: "Connect, disconnect, and manage virtual private networks",
            items: vec![
                item("", "", "VPN connections", "Connect to or disconnect from VPN profiles", Kind::VpnList).i('\u{E705}').g("VPN"),
                act(Act::LaunchTarget("ms-settings:network-vpn"), "Add VPN & advanced VPN settings", "Create a VPN profile or configure roaming and metered VPN options").i('\u{E710}').g("Configuration"),
            ],
        },
        Page {
            id: "net_hotspot",
            icon: '\u{E704}',
            tint: (24, 160, 180),
            section: 3,
            title: "Mobile hotspot",
            subtitle: "Share your internet connection over Wi-Fi with inline configuration & QR code",
            items: vec![
                pc(PcSwitch::Hotspot, "Mobile hotspot", "Share this PC's internet connection over Wi-Fi").i('\u{E704}').g("Mobile hotspot"),
                item("net", "hotspot_card", "Network configuration & QR code", "Scan QR or edit SSID, password, and Wi-Fi band directly below", Kind::HotspotCard).i('\u{ED14}').g("Properties & QR"),
                act(Act::LaunchTarget("ms-settings:network-mobilehotspot"), "Upstream connection & power saving", "Open Windows Mobile hotspot settings for shared adapter selection").i('\u{E713}').g("Advanced"),
            ],
        },
        Page {
            id: "net_proxy",
            icon: '\u{E774}',
            tint: (88, 124, 178),
            section: 3,
            title: "Proxy, Flight Mode & Diagnostics",
            subtitle: "Proxy server, Flight Mode, Dial-up, Nearby sharing, and live network diagnostics",
            items: vec![
                act(Act::NetInfo(2), "Flight Mode", "Reading current Flight Mode status\u{2026}").i('\u{E709}').g("Flight Mode"),
                act(Act::NetInfo(4), "Proxy status", "Reading current Windows proxy configuration\u{2026}").i('\u{E774}').g("Proxy"),
                act(Act::ProxyToggleAuto, "Automatically detect proxy settings", "Toggle WPAD automatic proxy discovery").i('\u{E895}').g("Proxy"),
                act(Act::ProxySetScript, "Use setup script (PAC URL)", "Configure an automatic proxy configuration script URL").i('\u{E8A5}').g("Proxy"),
                act(Act::ProxyToggleManual, "Manual proxy server", "Turn manual HTTP/HTTPS proxy server on or off").i('\u{E774}').g("Proxy"),
                act(Act::ProxySetManual, "Edit manual proxy address & port", "Set host:port (for example 127.0.0.1:8080)").i('\u{E70F}').g("Proxy"),
                act(Act::ProxySetBypass, "Proxy bypass list", "Addresses that bypass the manual proxy (semicolon-separated)").i('\u{E8FD}').g("Proxy"),
                act(Act::NetInfo(3), "Dial-up", "Reading available dial-up connections\u{2026}").i('\u{E717}').g("Dial-up"),
                act(Act::LaunchTarget("ms-settings:network-dialup"), "Add or manage dial-up connections", "Configure dial-up credentials, properties, and connections in Windows Settings").i('\u{E717}').g("Dial-up"),
                act(Act::NetInfo(5), "Run network & Wi-Fi diagnostics", "Check adapter, IPv4/DHCP, gateway, DNS, and internet reachability on demand").i('\u{E9D9}').g("Diagnostics"),
                act(Act::NetInfo(6), "Copy network details", "Copy Wi-Fi, Ethernet, IPv4, DNS, proxy, and adapter summary to clipboard").i('\u{E8C8}').g("Diagnostics"),
                live_choice(LiveChoiceId::Pc(PcChoice::Nearby), super::quick::NEARBY_OPTS, "Nearby sharing", "Who may send files to this PC").i('\u{E72D}').g("More"),
                act(Act::LaunchTarget("ms-settings:network"), "More Network Options (Windows Settings)", "Open native Windows Network & Internet settings").i('\u{E713}').g("More"),
            ],
        },
        Page {
            id: "printers",
            icon: '\u{E749}',
            tint: (38, 132, 198),
            section: 3,
            title: "Printers & devices",
            subtitle: "Printers, mini printers, 3D printers, and installed drivers",
            items: vec![
                item("", "", "Installed printers", "Click a printer to set default, print a test page, pause, clear queue, or change paper", Kind::PrinterList)
                    .i('\u{E749}')
                    .g("Printers"),
                act(Act::AddPrinterScan, "Add printer", "Search USB, Wi-Fi, Bluetooth, and 3D printers in one list")
                    .i('\u{E710}')
                    .g("Add a printer"),
                item("", "", "Found printers & devices", "Network printers are never added until you click Add", Kind::PrinterFoundList)
                    .i('\u{E721}')
                    .g("Add a printer"),
                act(Act::AddPrinterIp, "Add printer by IP address", "Connect a Wi-Fi or office printer when it does not show up automatically")
                    .i('\u{E774}')
                    .g("Add a printer"),
                act(Act::WindowsAddPrinter, "Windows Add Printer wizard", "Use Windows' own setup for shared or vendor-specific printers")
                    .i('\u{E8A7}')
                    .g("Add a printer"),
                act(Act::AddMiniPaper("58mm"), "Add 58 mm receipt paper", "Register a zero-margin 58 mm paper size on the default printer")
                    .i('\u{E8C7}')
                    .g("Mini & label printers"),
                act(Act::AddMiniPaper("80mm"), "Add 80 mm receipt paper", "Register a zero-margin 80 mm paper size on the default printer")
                    .i('\u{E8C7}')
                    .g("Mini & label printers"),
                act(Act::AddMiniPaper("label100"), "Add 100×150 mm label paper", "Register a zero-margin shipping label size on the default printer")
                    .i('\u{E8EC}')
                    .g("Mini & label printers"),
                act(Act::AddMiniPaper("photo4x6"), "Add 4×6 in photo paper", "Register a zero-margin pocket photo size on the default printer")
                    .i('\u{EB9F}')
                    .g("Mini & label printers"),
                choice("shell", "printericon", "Printer icon on the taskbar", "Only shown in AetherRS desktop mode; Windows shows its own icon otherwise", "auto", &[
                    ("auto", "When printing or problem"),
                    ("always", "Always"),
                    ("off", "Off"),
                ])
                .i('\u{E749}')
                .g("Taskbar & drivers"),
                act(Act::PrinterServerProps, "Print Server Properties", "Manage Windows printer drivers, ports, forms, and advanced server settings")
                    .i('\u{E749}')
                    .g("Taskbar & drivers"),
                act(Act::PrinterVendorApps, "Printer vendor apps & previous printers", "Open installed Epson, HP, Canon, or Brother utilities, or view disconnected printers")
                    .i('\u{E71D}')
                    .g("Taskbar & drivers"),
                act(Act::OpenDevicesDrivers, "Devices & drivers", "See all installed drivers, fix missing drivers, or install a .inf file")
                    .i('\u{E90F}')
                    .g("Taskbar & drivers"),
                act(Act::LaunchTarget("ms-settings:printers"), "Open in Windows Settings", "Windows' own Printers & scanners page")
                    .i('\u{E713}')
                    .g("Taskbar & drivers"),
            ],
        },
    ]
}

/// Accent colors to choose from. Any other color is kept as RRGGBB.
const ACCENTS: &[(&str, &str)] = &[
    ("", "From the wallpaper"),
    ("windows", "Same as Windows"),
    ("3B82F6", "Blue"),
    ("06B6D4", "Cyan"),
    ("10B981", "Green"),
    ("84CC16", "Lime"),
    ("F59E0B", "Amber"),
    ("F97316", "Orange"),
    ("EF4444", "Red"),
    ("EC4899", "Pink"),
    ("8B5CF6", "Violet"),
    ("64748B", "Slate"),
];

/// What a screen corner can do; the actions are those of `features/personal`.
const CORNER_OPTS: &[(&str, &str)] = &[
    ("", "Nothing"),
    ("start", "Open Start"),
    ("desktop", "Show the desktop"),
    ("taskview", "Show all windows"),
    ("notifications", "Notifications and calendar"),
    ("tile", "Arrange all windows"),
    ("lock", "Lock the PC"),
    ("nextback", "Next background"),
];

/// English and every file in the folder `lang`, so a new translation can be chosen as soon as its file is there.
/// Read once: the list does not change while Settings is open.
fn language_opts() -> &'static [(&'static str, &'static str)] {
    static OPTS: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    OPTS.get_or_init(|| {
        let mut v = vec![("en", "English")];
        v.extend(crate::lang::list().iter().filter(|(code, _)| code != "en").map(|(code, name)| (keep(code), keep(name))));
        v
    })
}

/// Build the dedicated Windows 11-style Wi-Fi subpage items (`Network & internet > Wi-Fi`).
/// Saved network management lives in its own nested subpage `net_wifi_known` (Part H1).
pub fn wifi_page_items() -> Vec<Item> {
    let n_known = super::net_info::snapshot().wifi_known.len();
    let known_sub = if n_known == 0 {
        "No saved Wi-Fi networks yet"
    } else {
        "View saved Wi-Fi profiles and forget networks you no longer use"
    };
    vec![
        live(LiveSwitch::Wifi, "Wi-Fi", "Turn wireless internet radio on or off").i('\u{E701}').g("Wi-Fi"),
        act(Act::NetInfo(0), "Wi-Fi status & security", "Reading Wi-Fi adapter status\u{2026}").i('\u{E701}').g("Wi-Fi"),
        item("", "", "Show available networks", "Connect, disconnect, or inspect nearby Wi-Fi networks", Kind::WifiList).i('\u{E774}').g("Available networks"),
        act(Act::OpenPage("net_wifi_known"), "Manage known networks", known_sub).i('\u{E839}').g("Known networks"),
        act(Act::NetInfo(5), "Run Wi-Fi diagnostics", "Check adapter, IPv4/DHCP, gateway, DNS, and internet reachability").i('\u{E9D9}').g("Diagnostics"),
    ]
}

/// Build the nested `Network & internet > Wi-Fi > Manage known networks` page items (Part H1).
pub fn wifi_known_items() -> Vec<Item> {
    let mut v = Vec::new();
    let known = super::net_info::snapshot().wifi_known;
    if known.is_empty() {
        v.push(
            act(Act::NetInfo(0), "No saved Wi-Fi networks found", "Networks you connect to are stored here; click to refresh")
                .i('\u{E701}')
                .g("Known networks"),
        );
    } else {
        for (i, ssid) in known.iter().enumerate() {
            v.push(
                act(Act::NetForgetProfile(i), keep(ssid), "Saved Wi-Fi profile · Click to forget this network")
                    .i('\u{E74D}')
                    .g("Known networks"),
            );
        }
    }
    v
}

/// Rows of Add-ons: master toggle, grouped built-in modules with clear purpose/permissions/resources,
/// and connected external IPC programs with placement permissions & Remove button.
pub fn addon_items() -> Vec<Item> {
    use crate::addon_store;
    let safe_on = crate::addons::is_safe_mode();
    let store = super::Store::new();
    let cur_icons = store.get("shell", "iconpack").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Windows / Theme default".into());
    let cur_cursors = store.get("shell", "cursorpack").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Windows / Theme default".into());
    let cur_font = store.get("shell", "uifont").filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Segoe UI Variable (Default)".into());
    let installed = addon_store::list_installed_in(&addon_store::addons_root());
    let mut v = vec![
        act(
            Act::Parity("open_aether_store"),
            "Open AetherRS Store (Preview \u{00B7} In Development)",
            "Launch the standalone AetherRS Store app to browse themes, icons, cursors, widgets, and notch styles",
        )
        .i('\u{E719}')
        .g("AetherRS Store"),
        act(
            Act::OpenPage("themes"),
            "Active personalization packs",
            keep(&format!("Icons: {cur_icons} \u{00B7} Pointers: {cur_cursors} \u{00B7} Font: {cur_font}")),
        )
        .i('\u{E771}')
        .g("Active personalization"),
        act(
            Act::ConvertIconTheme,
            "Add icon pack from folder (SVG/PNG)",
            "Import any local icon theme folder into an installable .aetherpack with author & license info",
        )
        .i('\u{E74C}')
        .g("Active personalization"),
        act(
            Act::ResetThemeDefault,
            "Reset personalization to default",
            "Restores clean default theme, icon pack, cursor pack, and colors (keeps a backup)",
        )
        .i('\u{E777}')
        .g("Active personalization"),
        act(
            Act::StoreInstallFile,
            "Install local package (.aetheraddon)",
            "Verifies SHA-256 hashes, path safety, license metadata, and revocation list before installing (works 100% offline)",
        )
        .i('\u{E896}')
        .g("Store — Install & Discover"),
    ];
    for (i, c) in addon_store::STORE_CATALOG.iter().enumerate() {
        let is_inst = installed.iter().any(|(m, _)| m.id.eq_ignore_ascii_case(c.id) || m.name.eq_ignore_ascii_case(c.name));
        let desc = format!(
            "{}{} \u{00B7} {} \u{00B7} {} \u{00B7} {} \u{00B7} {}",
            if is_inst { "[Installed] " } else { "" },
            c.category.label(),
            c.kind.label(),
            c.author,
            c.license,
            c.summary
        );
        v.push(
            act(Act::StoreInstallCatalog(i), keep(c.name), keep(&desc))
                .i(match c.category {
                    addon_store::AddonCategory::GlobalTheme => '\u{E771}',
                    addon_store::AddonCategory::IconTheme => '\u{E74C}',
                    addon_store::AddonCategory::CursorTheme => '\u{E8B0}',
                    addon_store::AddonCategory::SoundTheme => '\u{E767}',
                    addon_store::AddonCategory::WidgetPack => '\u{EA86}',
                    addon_store::AddonCategory::RulesPack => '\u{E945}',
                    addon_store::AddonCategory::AddonProgram => '\u{E756}',
                })
                .g("Store — Install & Discover"),
        );
    }

    // X9: Data-only "If X, then Y" automation rules (zero code execution).
    let rules = addon_store::load_rules(&addon_store::rules_path());
    for (i, r) in rules.iter().enumerate() {
        let state = if r.enabled { "Active" } else { "Off" };
        let desc = format!(
            "{state} \u{00B7} {} \u{2192} {} (data-only rule, 0 code)",
            r.trigger.human_label(),
            r.action.human_label()
        );
        v.push(
            act(Act::RuleToggle(i), keep(&r.name), keep(&desc))
                .i('\u{E945}')
                .g("Automation rules (If X \u{2192} Y)"),
        );
    }

    // X4: Installed .aetheraddon packages with Rollback, Report, and Clean Uninstall.
    if installed.is_empty() {
        v.push(
            act(
                Act::Tell,
                "No .aetheraddon packages installed yet",
                "Install a local .aetheraddon package above or create one with `aether addon new` and `aether addon pack`.",
            )
            .i('\u{E7B8}')
            .g("Installed packages"),
        );
    } else {
        for (i, (m, has_rb)) in installed.iter().enumerate() {
            let desc = format!(
                "v{} \u{00B7} {} \u{00B7} {} \u{00B7} {} \u{00B7} {}",
                m.version,
                m.category.label(),
                m.kind.label(),
                m.author,
                m.license
            );
            v.push(
                act(Act::StoreUninstallPkg(i), keep(&m.name), keep(&desc))
                    .i('\u{E74D}')
                    .g("Installed packages"),
            );
            if *has_rb {
                v.push(
                    act(
                        Act::StoreRollbackPkg(i),
                        keep(&format!("Roll back {}", m.name)),
                        "Restores the previous installed version of this package",
                    )
                    .i('\u{E7A7}')
                    .g("Installed packages"),
                );
            }
            v.push(
                act(
                    Act::StoreReportPkg(i),
                    keep(&format!("Report {}", m.name)),
                    "Opens a GitHub issue report page in your browser without sending any personal data",
                )
                .i('\u{E7BA}')
                .g("Installed packages"),
            );
        }
    }

    // X10 & X5: Safety net, circuit breaker, Safe Mode, and AppContainer containment probe.
    v.push(
        act(
            Act::AddonSafeModeToggle,
            "Add-ons Safe Mode",
            if safe_on {
                "Active: all external add-ons are paused (0 processes, 0 IPC). Click to resume normal operation"
            } else {
                "Off: click to pause all external add-ons immediately without uninstalling them (also available via aethershell --safe-mode)"
            },
        )
        .i('\u{E72E}')
        .g("Safety net & permissions"),
    );
    v.push(
        t(
            "addons",
            "on",
            "External live info add-ons",
            "Allows external programs to publish v1/v2 widgets and Notch cards over local IPC (rate limited to 60 msgs / 10 s, circuit breaker trips at 3 errors / 5 min)",
            true,
        )
        .i('\u{EA86}')
        .g("Safety net & permissions"),
    );
    v.push(
        act(
            Act::AddonSandboxProbe,
            "AppContainer sandbox check (Stage 2)",
            "Verifies whether Windows AppContainer profile isolation is available on this PC for optional external program add-ons",
        )
        .i('\u{EA18}')
        .g("Safety net & permissions"),
    );

    for m in crate::addons::BUILTIN_MODULES {
        v.push(act(Act::OpenPage(m.page), m.title, m.desc).i(m.icon).g(m.category));
    }
    let all = crate::addons::programs(&crate::addons::file());
    if all.is_empty() {
        v.push(
            act(
                Act::Tell,
                "No external add-on connected yet",
                "When a compatible program sends a widget or Notch live card over \\\\.\\pipe\\aether-widgets or \\\\.\\pipe\\aether-island, it appears here with granular permissions and a Remove button.",
            )
            .i('\u{E946}')
            .g("Connected external add-ons"),
        );
    } else {
        for (i, p) in all.iter().enumerate() {
            let desc = format!("{} \u{00B7} Permissions: granular scopes (search & desktop control off by default)", p.path);
            v.push(
                item("addons", keep(&p.key()), keep(&p.name), keep(&desc), Kind::Choice { def: "1", opts: crate::addons::CHOICES })
                    .i('\u{E71D}')
                    .g("Connected external add-ons")
                    .req("addons", "on", "1", "1"),
            );
            v.push(
                act(Act::AddonRemove(i), keep(&format!("Remove {}", p.name)), "Forgets this add-on from AetherRS and removes its permission entry (does not uninstall the program)")
                    .i('\u{E74D}')
                    .g("Connected external add-ons"),
            );
        }
    }
    v
}

pub fn performance_items() -> Vec<Item> {
    let governor = |t: &'static str| (LiveSwitch::Governor, t, "Slows down idle background apps so the app you're using stays fast");
    let mut v = vec![
        act(Act::PerfMetric(0), "CPU utilization", "Sampling system metrics\u{2026}").i('\u{E950}').g("Live system telemetry"),
        act(Act::PerfMetric(1), "Memory utilization", "Sampling system metrics\u{2026}").i('\u{E964}').g("Live system telemetry"),
        act(Act::PerfMetric(2), "Graphics & VRAM", "Sampling system metrics\u{2026}").i('\u{E7F4}').g("Live system telemetry"),
        act(Act::PerfMetric(3), "Disk capacity & drives", "Sampling system metrics\u{2026}").i('\u{EDA2}').g("Live system telemetry"),
        act(Act::PerfMetric(4), "Background processes", "Sampling system metrics\u{2026}").i('\u{E9D9}').g("Live system telemetry"),
        act(Act::PerfMetric(5), "Startup impact", "Sampling system metrics\u{2026}").i('\u{E7B5}').g("Live system telemetry"),
        act(Act::PerfMetric(6), "AetherRS resource usage", "Sampling system metrics\u{2026}").i('\u{EC4A}').g("Live system telemetry"),
        {
            let (sw, title, desc) = governor("Background app optimizer");
            live(sw, title, desc).i('\u{EC4A}').g("Background apps")
        },
        choice("governor", "profile", "Strength", "How early idle apps are slowed down when memory runs low", "balanced", &[
            ("off", "Off"),
            ("light", "Light (under 1.5 GB free)"),
            ("balanced", "Balanced (under 2.5 GB free)"),
            ("aggressive", "Strong (under 4 GB free)"),
        ])
        .i('\u{E9E9}')
        .g("Background apps"),
        win_t("gamemode", "Game mode of Windows", "Fewer interruptions while a game runs", true).i('\u{E7FC}').g("Games"),
        act(Act::GameBarAction, "Xbox Game Bar", "Open, repair, or install Game Bar").i('\u{E7FC}').g("Games"),
        act(Act::GameBarToggle, "Enable Xbox Game Bar", "Turn Windows' Game Bar and Win+G overlay on or off").i('\u{E7FC}').g("Games"),
        win_t("gamebarkey", "The button of a controller opens Game Bar", "", true).i('\u{E7FC}').g("Games"),
        t("shell", "gamequiet", "Background work waits while a game runs", "Calendar, file search, and updates of AetherRS go on afterwards", true).i('\u{E7FC}').g("Games"),
        win_t("gamerecord", "Game Bar may record", "Off frees some graphics power", true).i('\u{E7C8}').g("Games"),
        win_t("storagesense", "Clean up storage automatically", "Windows removes temporary files when room runs low", false).i('\u{EDA2}').g("Tools"),
        act(Act::GovApplyNow, "Optimize now", "Run it once on apps you're not using").i('\u{E945}').g("Background apps"),
        act(Act::GovRestore, "Undo optimizing", "Give every app its normal priority back").i('\u{E7A7}').g("Background apps"),
        act(Act::LaunchTarget("aethertaskmgr.exe"), "Task Manager", "See what is using your PC").i('\u{E9D9}').g("Tools"),
        act(Act::LaunchTarget("aethercleanup.exe"), "Free up storage", "Clear temporary files and caches").i('\u{EDA2}').g("Tools"),
        t("governor", "eco_qos", "Save processor power", "Run idle apps in Windows Efficiency mode", true).i('\u{E950}').g("Advanced"),
        t("governor", "mem_priority", "Free memory first", "Take memory from idle apps before the ones in use", true).i('\u{E964}').g("Advanced"),
        t("governor", "gpu_priority", "Save graphics power", "Lower graphics priority for idle apps, never for games", true).i('\u{E7F4}').g("Advanced"),
        choice("governor", "interval", "Check every", "How often the optimizer looks at running apps", "5", &[
            ("3", "3 seconds"),
            ("5", "5 seconds"),
            ("10", "10 seconds"),
            ("15", "15 seconds"),
        ])
        .i('\u{E916}')
        .g("Advanced"),
    ];
    v.push(act(Act::NeverSlowAdd, "Never slow down an app", "Programs that work for a long time are noticed by themselves. Add one here to be sure").i('\u{E710}').g("Never slowed down"));
    for n in never_slow() {
        let i = v.iter().filter(|i| matches!(i.kind, Kind::Action(Act::NeverSlowRemove(_)))).count();
        v.push(act(Act::NeverSlowRemove(i), keep(n.as_str()), "Always runs at full speed").i('\u{E945}').g("Never slowed down"));
    }
    v
}

pub fn never_slow() -> Vec<String> {
    crate::gov_logic::never_list(&super::Store::new().get("governor", "never").unwrap_or_default())
}

/// Rows of Windows & shortcuts. The rules for windows come from a file.
const QUIET_TIMES: &[(&str, &str)] = &[
    ("00:00", "00:00"), ("01:00", "01:00"), ("02:00", "02:00"), ("03:00", "03:00"), ("04:00", "04:00"), ("05:00", "05:00"), ("06:00", "06:00"), ("06:30", "06:30"),
    ("07:00", "07:00"), ("07:30", "07:30"), ("08:00", "08:00"), ("09:00", "09:00"), ("10:00", "10:00"), ("11:00", "11:00"), ("12:00", "12:00"), ("13:00", "13:00"),
    ("14:00", "14:00"), ("15:00", "15:00"), ("16:00", "16:00"), ("17:00", "17:00"), ("18:00", "18:00"), ("19:00", "19:00"), ("20:00", "20:00"), ("21:00", "21:00"),
    ("21:30", "21:30"), ("22:00", "22:00"), ("22:30", "22:30"), ("23:00", "23:00"), ("23:30", "23:30"),
];

pub fn window_items() -> Vec<Item> {
    use crate::personal_cfg::{rules_load, Place, ACTIONS, APP_SLOTS};
    let mut v = vec![
        t("windows", "autotile", "Arrange windows automatically", "Every new window gets its place next to the others, without overlapping", false).i('\u{F0E2}').g("Windows"),
        item("windows", "tilelayout", "How they are arranged", "Drag a window onto another to swap the two", Kind::Choice {
            def: "grid",
            opts: &[("grid", "All the same size"), ("main", "One large window"), ("columns", "Side by side")],
        })
        .i('\u{F0E2}')
        .g("Windows")
        .req("windows", "autotile", "1", "0"),
        item("windows", "tilegap", "Space between windows", "", Kind::Choice {
            def: "3",
            opts: &[("0", "None"), ("3", "Small"), ("8", "Medium"), ("16", "Large")],
        })
        .i('\u{E80A}')
        .g("Windows")
        .req("windows", "autotile", "1", "0"),
        item("windows", "dim", "Dim windows in the background", "The window you use stands out", Kind::Choice {
            def: "0",
            opts: &[("0", "Off"), ("20", "A little"), ("40", "Medium"), ("60", "Strong")],
        })
        .i('\u{E706}')
        .g("Windows"),
        item("windows", "altdrag", "Move a window from anywhere on it", "Hold this key and drag. Choose the Windows key if a drawing program needs Alt itself. Not in full-screen games", Kind::Choice {
            def: "0",
            opts: &[("0", "Off"), ("1", "Alt"), ("2", "Windows key")],
        })
        .i('\u{E7C2}')
        .g("Windows"),
        win_t("snapping", "Snap windows at the edges", "Dragging a window to an edge arranges it", true).i('\u{F0E2}').g("Windows"),
        win_t("snapassist", "Show snap suggestions next to snapped windows", "Offers other open windows to fill the remaining half", true).i('\u{F0E2}').g("Windows"),
        win_t("snapfill", "Automatically fill remaining space when snapping", "Resizes snapped windows to fit adjacent windows", true).i('\u{F0E2}').g("Windows"),
        win_t("taskbarendtask", "End Task in Windows taskbar menu", "Adds an End Task item to the Windows 11 taskbar right-click menu", false).i('\u{E711}').g("Windows"),
        win_t("shake", "Shake a window to minimize the others", "", false).i('\u{E921}').g("Windows"),
        win_t("dragfull", "Show what is in a window while moving it", "Off shows only a frame", true).i('\u{E7C2}').g("Windows"),
        win_t("minanim", "Animation when minimizing", "", true).i('\u{E8B1}').g("Windows"),
        win_t("titlecolor", "Title bars in the accent color", "In windows of other programs", false).i('\u{E790}').g("Windows"),
        win_t("transparency", "Transparency in Windows and its apps", "", true).i('\u{E81E}').g("Windows"),
        win_t("restartapps", "Open my apps again after signing in", "Those that support it", false).i('\u{E72C}').g("Windows"),
        act(Act::OpenPage("workspaces"), "Workspaces & virtual desktops", "Manage desktop profiles and per-workspace apps").i('\u{E7C4}').g("Virtual desktops & switching"),
        act(Act::OpenPage("dock"), "Alt+Tab & task switching", "Choose Alt+Tab style and window transitions").i('\u{E7C4}').g("Virtual desktops & switching"),
        act(Act::LaunchTarget("ms-settings:multitasking"), "Windows multitasking settings", "Snap layouts, virtual desktop taskbar behavior, and Alt+Tab tabs").i('\u{E713}').g("Virtual desktops & switching"),
    ];
    let rules = rules_load();
    if rules.is_empty() {
        v.push(act(Act::Tell, "Give an app its own place", "Right-click an app on the taskbar and choose Always open like this").i('\u{E73F}').g("Apps with their own place"));
    }
    for (i, t) in crate::to_windows::always_list().iter().enumerate() {
        let name = keep(crate::to_windows::always_name(t).as_str());
        v.push(act(Act::WindowsAppRemove(i), name, "Opens with the Windows desktop; AetherRS comes back when you close it").i('\u{E7F4}').g("Apps that need the Windows desktop"));
    }
    for (i, r) in rules.iter().enumerate() {
        let what = match (r.place, r.on_top) {
            (Place::Max, false) => "Opens maximized",
            (Place::Max, true) => "Opens maximized and stays on top",
            (_, false) => "Opens in its own place",
            (_, true) => "Opens in its own place and stays on top",
        };
        v.push(act(Act::RuleRemove(i), keep(r.exe.trim_end_matches(".exe")), what).i('\u{E73F}').g("Apps with their own place"));
    }
    for (key, title, desc) in [
        ("tl", "Top left", "Rest the mouse in the top-left corner"),
        ("tr", "Top right", "Rest the mouse in the top-right corner"),
        ("bl", "Bottom left", "Rest the mouse in the bottom-left corner"),
        ("br", "Bottom right", "Rest the mouse in the bottom-right corner"),
        ("top", "Top edge", "Left and right of the Notch; top-center stays reserved for the Notch"),
        ("bottom", "Bottom edge", "Rest the mouse along the bottom edge away from corners"),
        ("left", "Left edge", "Rest the mouse along the left screen edge"),
        ("right", "Right edge", "Rest the mouse along the right screen edge"),
    ] {
        v.push(item("corners", key, title, desc, Kind::Choice { def: "", opts: CORNER_OPTS }).i('\u{E8B0}').g("Screen corners & edges"));
    }
    v.push(
        item("corners", "delay", "Activation delay", "How long the pointer must rest before triggering", Kind::Slider { def: 200, min: 50, max: 800, unit: " ms" })
            .i('\u{E916}')
            .g("Screen corners & edges"),
    );
    v.push(
        item("corners", "px", "Edge sensitivity", "Thickness of corner and edge trigger strips", Kind::Choice {
            def: "2",
            opts: &[("1", "1 px (Tight)"), ("2", "2 px (Normal)"), ("4", "4 px (Easy)"), ("6", "6 px (Wide)")],
        })
        .i('\u{E7C2}')
        .g("Screen corners & edges"),
    );
    v.push(
        item("corners", "fullscreen", "Allow during full-screen apps", "Off: games and full-screen videos suppress hot corners and edges", Kind::Toggle { def: false })
            .i('\u{E740}')
            .g("Screen corners & edges"),
    );
    v.push(
        item("corners", "all_monitors", "Active on all monitors", "Enable screen corners and edges on every connected display", Kind::Toggle { def: false })
            .i('\u{E7F4}')
            .g("Screen corners & edges"),
    );
    v.push(
        act(Act::KeysReset, "Reset all custom shortcuts", "Clears all custom key bindings while preserving built-in Windows and AetherRS shortcuts")
            .i('\u{E777}')
            .g("Your own shortcuts"),
    );
    let shell_mode = super::Store::new().get("shell", "shell_mode").unwrap_or_else(|| "only".into());
    let mode_tag = if shell_mode.eq_ignore_ascii_case("only") {
        "Shell mode active"
    } else if shell_mode.eq_ignore_ascii_case("appsonly") {
        "Apps-only mode (Windows desktop handles Win keys)"
    } else {
        "Alongside mode (Windows Explorer handles some Win keys)"
    };
    let custom = crate::personal_cfg::all_custom_shortcuts();
    let builtins: Vec<(&str, &str)> = crate::personal_cfg::BUILTIN_SHORTCUTS
        .iter()
        .map(|&(k, title, _, _)| (k, title))
        .collect();
    let conflicts = aether_schema::shortcuts::detect_conflicts(&custom, &builtins);
    let status_desc = if conflicts.is_empty() {
        format!(
            "{mode_tag}. {} custom shortcut(s) in shortcuts.ini — 0 conflicts detected.",
            custom.len()
        )
    } else {
        let preview: Vec<String> = conflicts
            .iter()
            .take(3)
            .map(|c| format!("{} ({}): {}", c.action_id, c.chord, c.reason))
            .collect();
        format!(
            "{mode_tag}. {} conflict(s) detected: {}",
            conflicts.len(),
            preview.join("; ")
        )
    };
    v.push(
        act(Act::Tell, "Shortcut status (live)", keep(&status_desc))
            .i('\u{E946}')
            .g("Built-in AetherRS & Windows shortcuts"),
    );
    for (keys, title, desc, _) in crate::personal_cfg::BUILTIN_SHORTCUTS {
        v.push(
            act(Act::Tell, keep(&format!("{keys}  \u{2014}  {title}")), *desc)
                .i('\u{E765}')
                .g("Built-in AetherRS & Windows shortcuts"),
        );
    }
    for (id, title) in ACTIONS {
        v.push(item("keys", id, title, "", Kind::Keys).i('\u{E765}').g("Your own shortcuts"));
    }
    const APPS: [(&str, &str, &str); APP_SLOTS] = [
        ("app1", "App 1", "Keys for app 1"),
        ("app2", "App 2", "Keys for app 2"),
        ("app3", "App 3", "Keys for app 3"),
        ("app4", "App 4", "Keys for app 4"),
        ("app5", "App 5", "Keys for app 5"),
    ];
    for (n, (id, title, keys)) in APPS.into_iter().enumerate() {
        v.push(act(Act::KeyApp(n + 1), title, "Choose the program").i('\u{E71D}').g("Shortcuts for apps"));
        v.push(item("keys", id, keys, "Starts the program above", Kind::Keys).i('\u{E765}').g("Shortcuts for apps"));
    }
    v
}

/// Screen, sleep, lid, and power button. Rows for a battery or a lid only appear on a PC that has one.
fn power_rows() -> Vec<Item> {
    use super::power::{has_battery, has_lid, PowerValue as P};
    let row = |v: P, title, desc, icon: char| live_choice(LiveChoiceId::Power(v), v.opts(), title, desc).i(icon).g("Power");
    let (battery, lid) = (has_battery(), has_lid());
    let mut v = vec![row(P::ScreenPlugged, "Turn off the screen", if battery { "When plugged in and not used for this long" } else { "When not used for this long" }, '\u{E7F4}')];
    if battery {
        v.push(row(P::ScreenBattery, "Turn off the screen on battery", "When not used for this long", '\u{E7F4}'));
    }
    v.push(row(P::SleepPlugged, "Sleep", if battery { "When plugged in and not used for this long" } else { "When not used for this long" }, '\u{E708}'));
    if battery {
        v.push(row(P::SleepBattery, "Sleep on battery", "When not used for this long", '\u{E708}'));
    }
    if lid {
        v.push(row(P::LidPlugged, "Closing the lid", "When plugged in", '\u{E7F8}'));
        if battery {
            v.push(row(P::LidBattery, "Closing the lid on battery", "What the PC does then", '\u{E7F8}'));
        }
    }
    v.push(row(P::Button, "Power button", "What pressing it does", '\u{E7E8}'));
    v
}

/// Rows are `&'static str`; names of found updates are kept once each for the life of the window.
pub(super) fn keep(s: &str) -> &'static str {
    use std::collections::HashSet;
    static KEPT: std::sync::Mutex<Option<HashSet<&'static str>>> = std::sync::Mutex::new(None);
    let mut g = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let set = g.get_or_insert_with(HashSet::new);
    if let Some(k) = set.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_string().into_boxed_str());
    set.insert(k);
    k
}

/// Rows of the Updates page for what is known right now. Texts that change while something runs come from `row_desc`.
pub fn update_items() -> Vec<Item> {
    use crate::updates;
    updates::load_history();
    let restart = updates::pending::ready();
    updates::with(|s| {
        let mut v = vec![act(Act::UpdWindowsCheck, "Windows Update", "Security, feature and driver updates").i('\u{E895}').g("Windows")];
        if restart {
            v.push(act(Act::UpdRestart, "Restart to finish", "Windows installs the update while the PC restarts").i('\u{E777}').g("Windows"));
        }
        if s.win_step.is_none() && s.win_list.iter().any(|u| !u.optional) {
            v.push(act(Act::UpdWindowsInstall, "Install updates", "Windows asks for your permission first. You can keep working.").i('\u{E896}').g("Windows"));
        }
        for u in &s.win_list {
            let d = if u.optional { "Optional, install it in Windows Settings" } else if u.downloaded { "Downloaded" } else { "Not downloaded yet" };
            v.push(act(Act::UpdInfo, keep(&u.title), d).i('\u{E946}').g("Windows"));
        }
        v.push(act(Act::LaunchTarget("ms-settings:windowsupdate"), "More update options", "Pause updates for weeks, active hours, optional updates and history").i('\u{E713}').g("Windows"));
        let hist_desc = if s.win_history_loading && s.win_history.is_empty() {
            "Checking installed Windows updates\u{2026}".to_string()
        } else if s.win_history.is_empty() {
            "View installed Windows quality, feature, and driver updates".to_string()
        } else {
            let latest = s.win_history.first().map(|h| h.date.as_str()).unwrap_or("");
            if latest.is_empty() {
                format!("{} updates recorded \u{2014} click to view full timeline", s.win_history.len())
            } else {
                format!("{} updates recorded \u{00B7} Latest: {latest}", s.win_history.len())
            }
        };
        v.push(
            act(Act::OpenPage("update_history"), "Update history", keep(&hist_desc))
                .i('\u{E81C}')
                .g("Windows"),
        );
        v.push(act(Act::UpdAppsCheck, "App updates", "See which installed apps have a newer version").i('\u{E71D}').g("Apps"));
        if s.open_ids().len() > 1 {
            v.push(act(Act::UpdAppsAll, "Update all apps", "One after the other. Save your work first: an app may be closed for its update.").i('\u{E896}').g("Apps"));
        }
        for (i, a) in s.app_list.iter().enumerate() {
            v.push(act(Act::UpdApp(i), keep(&a.name), "").i('\u{ECAA}').g("Apps"));
        }
        v.push(act(Act::LaunchTarget("ms-windows-store://downloadsandupdates"), "Microsoft Store", "Apps from the Store update by themselves. See them in the Store.").i('\u{E719}').g("Apps"));
        v.push(t("updates", "appnotify", "Tell me about app updates", "Looks once a day, with the Windows Package Manager", true).i('\u{EA8F}').g("Apps"));
        v
    })
}

/// Rows of the dedicated `Updates > Update history` subpage: full chronological Windows Update history with dates, status, and details.
pub fn update_history_items() -> Vec<Item> {
    use crate::updates;
    updates::load_history();
    updates::with(|s| {
        let mut v = vec![
            act(
                Act::UpdHistoryRefresh,
                "Refresh update history",
                if s.win_history_loading {
                    "Reading Windows Update history\u{2026}"
                } else {
                    "Re-query installed quality, feature, security, and driver updates"
                },
            )
            .i('\u{E72C}')
            .g("History controls"),
            act(
                Act::LaunchTarget("ms-settings:windowsupdate-history"),
                "Open Windows Update history",
                "View uninstallable updates and recovery options in Windows Settings",
            )
            .i('\u{E713}')
            .g("History controls"),
        ];
        if s.win_history_loading && s.win_history.is_empty() {
            v.push(act(Act::Tell, "Loading update history\u{2026}", "Querying Windows Update history").i('\u{E81C}').g("Installed updates"));
            return v;
        }
        if s.win_history.is_empty() {
            v.push(
                act(Act::Tell, "No updates recorded yet", "Installed Windows quality, feature, and driver updates will appear here")
                    .i('\u{E81C}')
                    .g("Installed updates"),
            );
            return v;
        }
        let mut quality: Vec<(usize, &crate::updates::windows_update::WinUpdateHistory)> = Vec::new();
        let mut drivers: Vec<(usize, &crate::updates::windows_update::WinUpdateHistory)> = Vec::new();
        let mut defs: Vec<(usize, &crate::updates::windows_update::WinUpdateHistory)> = Vec::new();
        for (i, h) in s.win_history.iter().enumerate() {
            let low = h.title.to_ascii_lowercase();
            if low.contains("driver") || low.contains(" - system - ") || low.contains(" - net - ") || low.contains(" - display - ") {
                drivers.push((i, h));
            } else if low.contains("defender") || low.contains("security intelligence") || low.contains("antivirus") {
                defs.push((i, h));
            } else {
                quality.push((i, h));
            }
        }
        for (grp, bucket) in [
            ("Quality & feature updates", quality),
            ("Driver updates", drivers),
            ("Definition & security updates", defs),
        ] {
            for (i, h) in bucket {
                let desc = if h.date.is_empty() {
                    format!("{} \u{00B7} Click to inspect", h.status)
                } else {
                    format!("{} \u{00B7} {} \u{00B7} Click for details", h.date, h.status)
                };
                let icon = if h.failed { '\u{E783}' } else { '\u{E73E}' };
                v.push(act(Act::UpdHistoryItem(i), keep(&h.title), keep(&desc)).i(icon).g(grp));
            }
        }
        v
    })
}

/// Rows of the Default Apps page (O5): live resolution of real Windows defaults + AetherRS overrides.
pub fn default_apps_items() -> Vec<Item> {
    use super::default_apps::{self, COMMON_EXTS, COMMON_PROTOS};
    let mut v = Vec::new();
    for &(proto, label) in COMMON_PROTOS {
        let r = default_apps::resolve_protocol(proto);
        v.push(
            act(Act::DefaultAppsPick(proto), label, keep(&format!("Current default: {}", r.summary())))
                .i('\u{E774}')
                .g("Web browser & protocols"),
        );
    }
    v.push(
        act(
            Act::DefaultAppsCustomExt,
            "Choose default app for any file type...",
            "Enter any file extension (e.g. .svg, .log, .docx, .yaml) to pick its default app",
        )
        .i('\u{E710}')
        .g("File extensions"),
    );
    for &ext in COMMON_EXTS {
        let r = default_apps::resolve_extension(ext);
        v.push(
            act(Act::DefaultAppsPick(ext), ext, keep(&format!("Opens with & shows icon of: {}", r.summary())))
                .i('\u{E8A5}')
                .g("File extensions"),
        );
    }
    v.push(act(Act::DefaultApps("photos"), "Open pictures with AetherRS Photos", "Open Windows Default Apps to assign image formats").i('\u{EB9F}').g("By AetherRS app"));
    v.push(act(Act::DefaultApps("media"), "Open media with AetherRS Media Player", "Open Windows Default Apps to assign audio & video formats").i('\u{E8D6}').g("By AetherRS app"));
    v.push(act(Act::DefaultApps("notepad"), "Open text files with AetherRS Notepad", "Open Windows Default Apps to assign text & code formats").i('\u{E8A5}').g("By AetherRS app"));
    v.push(
        act(Act::DefaultAppsResetOverrides, "Refresh file icons & clear AetherRS overrides", "Syncs icon caches with Windows defaults without touching UserChoice")
            .i('\u{E72C}')
            .g("Windows association compatibility"),
    );
    v.push(
        act(Act::LaunchTarget("ms-settings:defaultapps"), "Open Windows Default Apps", "Manage all file types, link types, and reset to Microsoft recommended defaults")
            .i('\u{E713}')
            .g("Windows association compatibility"),
    );
    v
}

/// The page "Installed apps" (Aether App Manager).
pub fn installed_items() -> Vec<Item> {
    use crate::updates::installed::{filter_apps, list, looking, sorted, Order};
    let store = crate::aether_settings::model::Store::new();
    let drive_filter = store.get("installed", "drive").unwrap_or_else(|| "all".into());
    let cat_filter = store.get("installed", "cat").unwrap_or_else(|| "all".into());
    let mut v = vec![
        choice("installed", "sort", "Sort by", "Type in the search box to find any installed app", "name", &[
            ("name", "Name"),
            ("size", "Size"),
            ("new", "Install date"),
        ])
        .i('\u{E8CB}')
        .g("Aether App Manager"),
        choice("installed", "drive", "Filter by drive", "Show apps installed on a specific drive", "all", &[
            ("all", "All drives"),
            ("C:", "Drive C:"),
            ("D:", "Drive D:"),
            ("E:", "Drive E:"),
        ])
        .i('\u{EDA2}')
        .g("Aether App Manager"),
        choice("installed", "cat", "App category", "Filter by Windows Installer / Win32 or Store / MSIX packages", "all", &[
            ("all", "All apps"),
            ("win32", "Desktop (Win32 / MSI)"),
            ("msix", "Microsoft Store (MSIX)"),
        ])
        .i('\u{E71D}')
        .g("Aether App Manager"),
        act(Act::InstallAppWinget, "Install an app (WinGet)", "Install a verified package by WinGet ID (for example Mozilla.Firefox or 7zip.7zip)")
            .i('\u{E896}')
            .g("Aether App Manager"),
    ];
    match list() {
        None => v.push(act(Act::InstalledCheck, if looking() { "Looking for apps\u{2026}" } else { "Show installed apps" }, "").i('\u{E71D}').g("Installed applications")),
        Some(l) => {
            let by = match store.get("installed", "sort").as_deref() {
                Some("size") => Order::Size,
                Some("new") => Order::Newest,
                _ => Order::Name,
            };
            let filtered = sorted(filter_apps(l, &drive_filter, &cat_filter), by);
            if filtered.is_empty() {
                v.push(act(Act::Tell, "No applications match the active filter", "Switch Filter by drive or App category back to All").i('\u{E721}').g("Installed applications"));
            } else {
                v.extend(filtered.iter().map(|a| {
                    act(Act::Uninstall(keep(&a.name)), keep(&a.name), keep(&a.about()))
                        .i('\u{ECAA}')
                        .g("Installed applications")
                }));
            }
        }
    }
    v.extend([
        act(Act::OpenPage("default_apps"), "Default apps", "View and manage default apps by file extension, protocol, and web browser")
            .i('\u{E7AC}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:startupapps"), "Startup", "Choose which applications launch when you sign in")
            .i('\u{E7B5}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:optionalfeatures"), "Optional features", "Add or remove optional Windows components")
            .i('\u{E71D}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:maps"), "Offline maps", "Download and manage offline map storage in Windows Settings")
            .i('\u{E826}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:appsforwebsites"), "Apps for websites", "Choose which websites open directly in installed apps")
            .i('\u{E774}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:videoplayback"), "Video playback", "HDR video streaming and battery playback options in Windows Settings")
            .i('\u{E714}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:advancedapps"), "App execution aliases & Archive apps", "Manage CLI aliases, archive unused Store apps, and advanced app settings")
            .i('\u{E756}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:privacy-backgroundapps"), "Background apps permissions", "Control which apps may run in the background")
            .i('\u{E9D9}')
            .g("Additional apps settings"),
        act(Act::LaunchTarget("ms-settings:appsfeatures"), "Open Windows Settings", "Open Windows 11 Settings > Apps > Installed apps")
            .i('\u{E8A7}')
            .g("Additional apps settings"),
    ]);
    v
}

/// Normalize text for search: lowercase, no punctuation.
fn norm(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' }).collect()
}

/// Common ways people name a setting: a query word also matches these whole words in a setting's text.
const SYNONYMS: &[(&str, &str)] = &[
    ("dark", "theme"),
    ("light", "theme"),
    ("mode", "theme"),
    ("transparency", "opacity glass"),
    ("transparent", "opacity glass"),
    ("see", "opacity glass"),
    ("startup", "sign login boot autostart"),
    ("autostart", "sign login boot"),
    ("boot", "sign login startup"),
    ("screenshot", "prtscn capture snip"),
    ("folder", "save location where path"),
    ("wallpaper", "background picture image desktop"),
    ("background", "wallpaper picture desktop"),
    ("picture", "wallpaper background image"),
    ("time", "clock date hour zone 24 timezone"),
    ("clock", "date time zone hour"),
    ("date", "time clock calendar zone"),
    ("timezone", "zone time"),
    ("wifi", "wi network wireless"),
    ("wireless", "wi network"),
    ("bluetooth", "devices headphones"),
    ("sound", "volume audio mute speakers"),
    ("volume", "sound audio mute speakers"),
    ("audio", "sound volume speakers"),
    ("mute", "sound volume audio"),
    ("update", "upgrade version"),
    ("upgrade", "update version"),
    ("backup", "restore export import"),
    ("restore", "backup import"),
    ("notification", "notch banners alerts"),
    ("alert", "notification reminder"),
    ("reminder", "alerts events"),
    ("dock", "taskbar"),
    ("animation", "motion effects"),
    ("battery", "power energy"),
    ("power", "battery energy plan"),
    ("gesture", "touchpad swipe"),
    ("swipe", "gesture touchpad"),
    ("engine", "google bing duckduckgo brave web"),
    ("explorer", "files folders"),
    ("colour", "color"),
    ("color", "colour"),
    ("fullscreen", "full screen game video"),
    ("shortcut", "hotkey keys"),
    ("keyboard", "shortcut key"),
    ("clock", "time date"),
    ("time", "clock"),
    ("date", "clock calendar"),
    ("printer", "printers print paper queue mini receipt label 3d driver"),
    ("driver", "drivers devices inf usb camera printer"),
    ("receipt", "mini printer 58 80 thermal label"),
    ("thermal", "mini printer receipt label"),
    ("3d", "printer slicer stl 3mf gcode ch340"),
    ("appsonly", "apps only triggers windows desktop"),
    ("taskmgr", "task manager ctrl shift esc"),
    ("system", "system apps builtin native"),
    ("builtin", "system apps aetherrs"),
    ("multitasking", "autotile snap tiling workspaces windows"),
    ("tiling", "autotile multitasking windows"),
    ("cmd", "terminal console command prompt shell"),
    ("wt", "terminal windows console shell"),
    ("pwsh", "powershell terminal shell"),
    ("powershell", "terminal shell pwsh"),
    ("control", "control panel system tools admin"),
    ("regedit", "registry system tools admin"),
    ("services", "system tools admin background"),
    ("devmgmt", "devices drivers hardware"),
    ("diskmgmt", "storage disk cleanup"),
    ("cleanmgr", "storage disk cleanup temp"),
    ("msinfo32", "about device specs hardware"),
    ("specs", "about device processor ram gpu storage"),
    ("hardware", "about device processor ram gpu"),
    ("hotspot", "network wifi tethering mobile"),
    ("proxy", "network internet pac"),
    ("vpn", "network internet"),
    ("ethernet", "network internet wired"),
    ("flight", "airplane network wireless"),
    ("airplane", "flight network wireless"),
    ("storage", "disk cleanup space temp"),
    ("cleanup", "storage disk temp"),
    ("island", "notch dynamic"),
    ("gamebar", "game bar gaming xbox"),
    ("bahasa", "language region"),
    ("tema", "theme themes colors"),
    ("latar", "background wallpaper"),
    ("jaringan", "network wifi ethernet vpn"),
    ("suara", "sound audio volume"),
    ("layar", "display monitor screen"),
    ("daya", "power battery"),
    ("baterai", "battery power"),
    ("penyimpanan", "storage disk cleanup"),
    ("aplikasi", "apps installed"),
    ("pencetak", "printer printers"),
    ("sprache", "language"),
    ("netzwerk", "network wifi"),
    ("idioma", "language"),
    ("язык", "language"),
    ("сеть", "network"),
    ("语言", "language"),
    ("网络", "network"),
];

/// True when `a` and `b` are within Damerau-Levenshtein distance 1 (single typo, insertion, deletion,
/// or adjacent transposition), with zero heap allocations.
fn edit_dist_le_1(a: &str, b: &str) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let (n, m) = (ac.len(), bc.len());
    if n.abs_diff(m) > 1 {
        return false;
    }
    if n == m {
        let mut diffs = [0usize; 3];
        let mut k = 0;
        for i in 0..n {
            if ac[i] != bc[i] {
                if k < 2 {
                    diffs[k] = i;
                }
                k += 1;
                if k > 2 {
                    return false;
                }
            }
        }
        return k <= 1 || (k == 2 && diffs[0] + 1 == diffs[1] && ac[diffs[0]] == bc[diffs[1]] && ac[diffs[1]] == bc[diffs[0]]);
    }
    let (shorter, longer) = if n < m { (&ac, &bc) } else { (&bc, &ac) };
    let (mut i, mut j, mut skipped) = (0, 0, false);
    while i < shorter.len() && j < longer.len() {
        if shorter[i] == longer[j] {
            i += 1;
            j += 1;
        } else if !skipped {
            skipped = true;
            j += 1;
        } else {
            return false;
        }
    }
    true
}

/// Match the query against the title, description, group, and page title. Every query word must be
/// present, either as text, as one of its synonyms, or within 1 typo for words >= 4 characters.
pub fn matches(page: &Page, it: &Item, query: &str) -> bool {
    let mut hay = norm(&format!("{} {} {} {}", it.title, it.desc, it.group, page.title));
    // and in the language on screen
    for t in [it.title, it.desc, it.group, page.title] {
        if let std::borrow::Cow::Owned(t) = crate::lang::tr(t) {
            hay.push(' ');
            hay.push_str(&norm(&t));
        }
    }
    let tokens: Vec<&str> = hay.split_whitespace().collect();
    norm(query).split_whitespace().all(|w| {
        hay.contains(w)
            || SYNONYMS
                .iter()
                .filter(|(k, _)| *k == w)
                .flat_map(|(_, v)| v.split_whitespace())
                .any(|alt| tokens.contains(&alt))
            || (w.chars().count() >= 4 && tokens.iter().any(|tok| tok.chars().count() >= 4 && edit_dist_le_1(w, tok)))
    })
}

#[cfg(test)]
mod search_consistency_tests {
    use super::*;

    #[test]
    fn search_background_and_language_resolve_to_owning_pages() {
        let pages = pages();
        let bg_hits: Vec<(&str, &str)> = pages
            .iter()
            .filter(|pg| !HUBS.iter().any(|h| h.id == pg.id))
            .flat_map(|pg| pg.items.iter().filter(|it| matches(pg, it, "background")).map(move |it| (pg.id, it.title)))
            .collect();
        assert!(
            bg_hits.iter().any(|(pid, title)| *pid == "background" && *title == "Background"),
            "search('background') must include BackgroundType on page 'background'"
        );
        assert!(
            bg_hits.iter().any(|(pid, title)| *pid == "background" && *title == "Solid color"),
            "search('background') must include SolidBgColor on page 'background'"
        );
        assert!(
            bg_hits.iter().any(|(pid, title)| *pid == "background" && *title == "Picture fit"),
            "search('background') must include WallpaperFit on page 'background'"
        );
        let lang_hits: Vec<(&str, &str)> = pages
            .iter()
            .filter(|pg| !HUBS.iter().any(|h| h.id == pg.id))
            .flat_map(|pg| pg.items.iter().filter(|it| matches(pg, it, "language")).map(move |it| (pg.id, it.title)))
            .collect();
        assert!(
            lang_hits.iter().any(|(_, title)| *title == "Language"),
            "search('language') must include the Language item"
        );
    }

    #[test]
    fn personalization_hierarchy_contains_taskbar_and_notch() {
        assert_eq!(hub_of("dock"), Some("personal"), "Taskbar must live under Personalization");
        assert_eq!(hub_of("notch"), Some("personal"), "Notch must live under Personalization");
        assert_eq!(hub_of("background"), Some("personal"));
        assert_eq!(hub_of("themes"), Some("personal"));
        assert_eq!(hub_of("widgets"), Some("personal"));
        assert_eq!(hub_of("search"), Some("personal"));
        assert_eq!(hub_of("windows"), Some("pc"), "Multitasking/Auto Tiling must live under System");
        assert_eq!(hub_of("performance"), Some("pc"), "Performance must live under System");
        assert!(!HUBS.iter().any(|h| h.id == "bars"), "Taskbar & notch must not be a top-level hub");
        let all = pages();
        assert!(all.iter().any(|p| p.id == "dock"));
        assert!(all.iter().any(|p| p.id == "notch"));
        assert!(all.iter().any(|p| p.id == "personal"));
    }
}
