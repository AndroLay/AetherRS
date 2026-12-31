//! What a page is made of: a page, its rows, the kinds of rows, and what a row can do; and short functions that write a row.

use crate::aether_settings::model::quick::PcSwitch;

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
    Pc(crate::aether_settings::model::quick::PcSwitch),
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
    Power(crate::aether_settings::model::power::PowerValue),
    /// The screen, projecting, and sharing (`quick.rs`).
    Pc(crate::aether_settings::model::quick::PcChoice),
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
    /// The Wi-Fi networks around, to join one (`aether_shell_core::devices::wifi`).
    WifiList,
    /// The Bluetooth devices around, to connect or pair them (`aether_shell_core::quick`).
    BtList,
    /// The VPN connections of this PC.
    VpnList,
    /// Speakers and headphones, to choose where sound comes out.
    OutList,
    /// Installed local and network printers with status, queue actions, and test page (`aether_shell_core::devices::printers`).
    PrinterList,
    /// Discovered USB, Wi-Fi/LAN, Bluetooth, and 3D printers from a unified scan (`aether_shell_core::devices::printers`).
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
    /// Settings > What changed: put back the change of this moment.
    HistoryUndo(u64),
    /// Settings > What AetherRS uses: count for a while.
    CostStart,
    /// Settings > Problem reports: copy, read, report, and delete what was written down about crashes.
    CrashCopy,
    CrashShow,
    CrashSend,
    CrashClear,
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
    /// The numbers of the screens, on the screens.
    ShowScreens,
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
    /// Network and Internet actions (`model::net_info` & `quick::hotspot`).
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
    /// Complete Device, Hardware & Windows Specifications (`crate::about_info`).
    AboutField(u8),
    AboutRenamePc,
    AboutCopy,
    /// Reset all custom keyboard shortcuts (`[keys]`) to default.
    KeysReset,
    /// Forget/remove a registered external add-on entry from `live-info.txt` & `[addons]`.
    AddonRemove(usize),
    /// Convert a local Linux SVG/PNG icon theme folder into an installable `.aetherpack`.
    ConvertIconTheme,
    /// The icons chosen in the menus of programs, as a pack.
    ExportOwnIcons,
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
    pub(crate) fn g(mut self, group: &'static str) -> Self {
        self.group = group;
        self
    }

    pub(crate) fn i(mut self, icon: char) -> Self {
        self.icon = icon;
        self
    }

    pub(crate) fn look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    pub(crate) fn req(mut self, sec: &'static str, key: &'static str, want: &'static str, def: &'static str) -> Self {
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

pub(crate) fn item(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, kind: Kind) -> Item {
    Item { sec, key, title, desc, kind, group: "", req: None, icon: '\0', look: Look::Auto }
}

pub(crate) fn t(sec: &'static str, key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
    item(sec, key, title, desc, Kind::Toggle { def })
}

pub(crate) fn choice(
    sec: &'static str,
    key: &'static str,
    title: &'static str,
    desc: &'static str,
    def: &'static str,
    opts: &'static [(&'static str, &'static str)],
) -> Item {
    item(sec, key, title, desc, Kind::Choice { def, opts })
}

pub(crate) fn act(a: Act, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::Action(a))
}

/// A setting of Windows itself (windows.rs).
pub(crate) fn win(key: &'static str, title: &'static str, desc: &'static str, kind: Kind) -> Item {
    item(crate::aether_settings::model::windows::SECTION, key, title, desc, kind)
}

pub(crate) fn win_t(key: &'static str, title: &'static str, desc: &'static str, def: bool) -> Item {
    win(key, title, desc, Kind::Toggle { def })
}

pub(crate) fn live(sw: LiveSwitch, title: &'static str, desc: &'static str) -> Item {
    item("", "", title, desc, Kind::LiveToggle(sw))
}

pub(crate) fn pc(sw: PcSwitch, title: &'static str, desc: &'static str) -> Item {
    live(LiveSwitch::Pc(sw), title, desc)
}

pub(crate) fn live_choice(
    id: LiveChoiceId,
    opts: &'static [(&'static str, &'static str)],
    title: &'static str,
    desc: &'static str,
) -> Item {
    item("", "", title, desc, Kind::LiveChoice { id, opts })
}

pub(crate) fn smart(m: ModuleId, title: &'static str, desc: &'static str) -> Item {
    let (sec, key) = match m {
        ModuleId::Shell => ("shell", "shell_mode"),
        ModuleId::Files => ("files", "own"),
        ModuleId::App(a) => ("apps", a.key()),
    };
    item(sec, key, title, desc, Kind::SmartModule(m))
}

pub(crate) fn stop(name: &'static str, title: &'static str, desc: &'static str) -> Item {
    item("shell", "stopHosts", title, desc, Kind::ListMember { item: name })
}

/// Rows are `&'static str`; names of found updates are kept once each for the life of the window.
pub(crate) fn keep(s: &str) -> &'static str {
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
