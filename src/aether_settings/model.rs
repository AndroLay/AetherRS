//! AetherRS Settings model: page schema, reading/writing the shell's `settings.ini`, and the reload signal.
//!
//! This app only touches AetherRS configuration files (`settings.ini` in the shell folder and the
//! `HKCU\Software\AetherRS` key). Windows settings (ms-settings) are never changed from here.

use crate::wide::{from_wide, pcw, to_wide_z};
use std::path::{Path, PathBuf};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, PostMessageW, RegisterWindowMessageW, HWND_MESSAGE};

#[link(name = "kernel32")]
extern "system" {
    fn GetPrivateProfileStringW(app: *const u16, key: *const u16, def: *const u16, out: *mut u16, n: u32, file: *const u16) -> u32;
    fn WritePrivateProfileStringW(app: *const u16, key: *const u16, val: *const u16, file: *const u16) -> i32;
}

/// Control type of one settings row.
pub enum Kind {
    /// Sakelar 0/1.
    Toggle { def: bool },
    /// Choose one of several values (the value is stored, the label is shown).
    Choice { def: &'static str, opts: &'static [(&'static str, &'static str)] },
    /// Membership of a name in a comma-separated list (e.g. stopHosts).
    ListMember { item: &'static str },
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
    /// Start AetherRS shell cleanly (side-by-side with Explorer).
    StartShell,
    /// Gracefully stop all related AetherRS processes (except this window) and ensure Explorer desktop stays active.
    StopAllAether,
    /// Enable AetherRS startup at Windows sign-in (`HKCU\...\Run\AetherRS`).
    EnableStartup,
    /// Disable AetherRS startup at Windows sign-in (remove `HKCU\...\Run\AetherRS`).
    DisableStartup,
    /// Show live RAM usage, Explorer status, Task Manager routing, and Resource Governor state.
    ShowSystemMode,
    /// Keep Windows Explorer active (`true`) or disable Explorer into Full Shell mode (`false`).
    ExplorerMode(bool),
    /// Quick toggle between AetherRS File Explorer and Windows File Explorer (`[files] own`).
    ToggleFileExplorer,
    /// Quick toggle between AetherRS Task Manager and Windows Task Manager (`[apps] taskmgr`).
    ToggleTaskMgr,
    /// Run one Resource Governor optimization pass now (`aethergov.exe apply`).
    GovApplyNow,
    /// Start or stop the background Resource Governor daemon (`aethergov.exe run --tersembunyi`).
    GovToggleDaemon,
    /// Restore normal EcoQoS / RAM / GPU priority on all user processes (`aethergov.exe restore`).
    GovRestore,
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

    /// Keys that can be reset to default (toggles and choices).
    pub fn resettable(&self) -> bool {
        matches!(self.kind, Kind::Toggle { .. } | Kind::Choice { .. })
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

fn stop(name: &'static str, title: &'static str, desc: &'static str) -> Item {
    item("shell", "stopHosts", title, desc, Kind::ListMember { item: name })
}

const FS_OPTS: &[(&str, &str)] = &[("0", "Hide"), ("1", "Status"), ("2", "All")];

/// All pages. The order defines the left navigation.
pub fn pages() -> Vec<Page> {
    let notch = |i: Item| i.req("shell", "notch", "1", "1");
    vec![
        Page {
            id: "home",
            icon: '\u{E80F}',
            title: "Home",
            subtitle: "Start or stop AetherRS cleanly, manage Windows sign-in startup, and check live status",
            items: vec![
                act(
                    Act::StartShell,
                    "Start AetherRS",
                    "Replace Windows Explorer with AetherRS Full Shell and stop extra Windows background hosts for much lower RAM usage",
                )
                .g("AetherRS Control"),
                act(
                    Act::StopAllAether,
                    "Stop AetherRS (all related processes)",
                    "Restore normal Windows 11 desktop & taskbar first, then cleanly stop all running AetherRS processes",
                )
                .g("AetherRS Control"),
                act(
                    Act::ShowSystemMode,
                    "Check live status",
                    "Inspect AetherRS shell state, Windows startup setting, Explorer mode, Task Manager, RAM usage, and Governor",
                )
                .g("AetherRS Control"),
                act(
                    Act::EnableStartup,
                    "Enable startup at Windows sign-in",
                    "Register AetherRS to start automatically when you sign in to Windows (per-user HKCU Run)",
                )
                .g("Startup"),
                act(
                    Act::DisableStartup,
                    "Disable startup at Windows sign-in",
                    "Remove AetherRS from Windows sign-in startup so it only runs when you start it from this app",
                )
                .g("Startup"),
                t(
                    "shell",
                    "startup_full",
                    "Use Full Shell mode at sign-in",
                    "When startup is enabled, replace Windows Explorer with lightweight AetherRS Full Shell at sign-in",
                    true,
                )
                .g("Startup"),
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
                t("shell", "glass", "Glass effect", "Mica/glass background on the dock and panels (also off while Windows Transparency effects is off)", true).g("Effects"),
                t("shell", "small", "Small icons", "More compact dock and pills", false).g("Effects"),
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
                t("shell", "search", "Search button", "Show the search button on the bar", true).g("Bar"),
                t("shell", "trayclock", "Tray clock", "Time and date in the right corner of the bar", true).g("Bar"),
                t("shell", "dockrun", "Separate running apps", "Unpinned apps are separated by a divider", true)
                    .g("Running apps")
                    .req("shell", "mode", "1", "1"),
                t("shell", "segrun", "Running app pills", "Unpinned apps get their own pill", true)
                    .g("Running apps")
                    .req("shell", "mode", "0", "1"),
                t("shell", "widgets", "Desktop widgets", "Clock, weather, and media widgets on the desktop", true).g("Desktop"),
                t("shell", "desklayer", "Widgets below windows", "Widgets stay on the desktop layer and never cover apps", true)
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
            subtitle: "The File Explorer used for folders, Win+E, Start, and Win+X",
            items: vec![
                item("files", "own", "File Explorer to use", "Folders, Win+E, Start, Win+X, and folder shortcuts", Kind::Choice {
                    def: "1",
                    opts: &[("1", "Enhanced File Explorer (tabs, terminal, Dolphin features)"), ("0", "Windows File Explorer")],
                })
                .g("File manager"),
                item("files", "terminal", "Built-in terminal (Ctrl+Shift+`)", "Shell that runs in the terminal panel", Kind::Choice {
                    def: "",
                    opts: &[("", "Automatic"), ("pwsh", "PowerShell 7"), ("powershell", "Windows PowerShell"), ("cmd", "CMD")],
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
            subtitle: "AetherRS versions of Windows apps. Turn one off to use the Windows app again",
            items: vec![
                t(
                    "apps",
                    "photos",
                    "Photos",
                    "Pictures you open from AetherRS open in AetherRS Photos. It is also offered in Open with and Default apps",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "media",
                    "Media Player",
                    "Music and videos you open from AetherRS play in AetherRS Media Player. It also controls media keys and the lock screen while it plays",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "taskmgr",
                    "Task Manager",
                    "Route Ctrl+Shift+Esc, Win+X, taskbar menu, notch, and Startup apps to AetherRS Task Manager",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "cleanup",
                    "Disk Cleanup & Storage",
                    "Route Disk Cleanup (cleanmgr) and Storage settings to AetherRS Disk Cleanup",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "notepad",
                    "Notepad",
                    "Open text, config, and code files from AetherRS in multi-tab AetherRS Notepad",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "calc",
                    "Calculator",
                    "Route Calculator launches (calc.exe / Start) to AetherRS Calculator",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "clock",
                    "Clock",
                    "Route Clock & Alarms launches to AetherRS Clock (Focus, Timer, Alarms, Stopwatch, World Clock)",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "snip",
                    "Snipping Tool",
                    "Route Snipping Tool launches to AetherRS Snipping Tool editor",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "paint",
                    "Paint",
                    "Route Paint (mspaint) launches to AetherRS Paint",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "volmixer",
                    "Volume Mixer",
                    "Route Volume Mixer (sndvol / apps-volume) to AetherRS Volume Mixer",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "copy",
                    "Copy / Move Progress Dialog",
                    "Use AetherRS Copy/Move dialog with real-time throughput graph for File Explorer paste operations",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "admin",
                    "System & MMC Tools",
                    "Route Services, Event Viewer, Registry Editor, Device Manager, and Disk Management to AetherRS System Tools",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "search",
                    "Fast File Search",
                    "Use AetherRS Fast File Search for instant indexed disk-wide filename search",
                    true,
                )
                .g("AetherRS apps"),
                t(
                    "apps",
                    "camera",
                    "Camera",
                    "Route Windows Camera launches to AetherRS Camera",
                    true,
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
            subtitle: "Explorer mode (active or disabled), AetherRS Task Manager, and RAM Resource Governor",
            items: vec![
                act(
                    Act::ShowSystemMode,
                    "Live RAM, Explorer & Task Manager status",
                    "Check current memory usage, Explorer shell mode, Task Manager routing, and Resource Governor state",
                )
                .g("Explorer & Shell Mode"),
                act(
                    Act::ExplorerMode(true),
                    "Keep Windows Explorer active",
                    "Run AetherRS side-by-side with Windows Explorer (restarts Explorer or exits Full Shell mode safely)",
                )
                .g("Explorer & Shell Mode"),
                act(
                    Act::ExplorerMode(false),
                    "Disable Windows Explorer (Full Shell mode)",
                    "Switch to Full Shell mode via aetherboot to stop Explorer taskbar and save RAM (reversible anytime)",
                )
                .g("Explorer & Shell Mode"),
                act(
                    Act::ToggleFileExplorer,
                    "Switch File Explorer (AetherRS / Windows)",
                    "Toggle between AetherRS File Explorer and stock Windows File Explorer for Win+E and folder opens",
                )
                .g("Explorer & Shell Mode"),
                act(
                    Act::LaunchTarget("aethertaskmgr.exe"),
                    "Open AetherRS Task Manager",
                    "Launch AetherRS Task Manager to monitor CPU, RAM, GPU, disk, network, processes, and startup apps",
                )
                .g("Task Manager"),
                act(
                    Act::ToggleTaskMgr,
                    "Switch Task Manager (AetherRS / Windows)",
                    "Toggle Ctrl+Shift+Esc, Win+X, notch, and dock routing between AetherRS Task Manager and Windows Task Manager",
                )
                .g("Task Manager"),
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
                    Act::GovToggleDaemon,
                    "Start / Stop Resource Governor",
                    "Start the silent background Resource Governor, or stop it and restore normal process priorities",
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

/// AetherRS file location: the exe folder when it contains settings.ini or aethershell.exe; otherwise the folder
/// of the running aethershell.exe; finally the exe folder.
pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("aethershell.exe").is_file() {
        return own;
    }
    running_shell_dir().unwrap_or(own)
}

fn running_shell_dir() -> Option<PathBuf> {
    // SAFETY: snapshot and process handles are closed; local buffer.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case("aethershell.exe") {
                    if let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pe.th32ProcessID) {
                        let mut buf = [0u16; 1024];
                        let mut n = buf.len() as u32;
                        if QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                            found = Path::new(&String::from_utf16_lossy(&buf[..n as usize])).parent().map(Path::to_path_buf);
                        }
                        let _ = CloseHandle(hp);
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// settings.ini access.
pub struct Store {
    pub ini: PathBuf,
}

impl Store {
    pub fn new() -> Self {
        Store { ini: install_dir().join("settings.ini") }
    }

    pub fn get(&self, sec: &str, key: &str) -> Option<String> {
        let (s, k, f) = (to_wide_z(sec), to_wide_z(key), to_wide_z(&self.ini.to_string_lossy()));
        let marker = to_wide_z("\u{1}");
        let mut buf = vec![0u16; 2048];
        // SAFETY: all strings are NUL-terminated; buffer sized to n.
        let n = unsafe { GetPrivateProfileStringW(s.as_ptr(), k.as_ptr(), marker.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, f.as_ptr()) };
        let v = String::from_utf16_lossy(&buf[..n as usize]);
        (v != "\u{1}").then_some(v)
    }

    pub fn set(&self, sec: &str, key: &str, val: Option<&str>) -> bool {
        let (s, k, f) = (to_wide_z(sec), to_wide_z(key), to_wide_z(&self.ini.to_string_lossy()));
        let v = val.map(to_wide_z);
        // SAFETY: NUL-terminated strings; a null value deletes the key.
        unsafe { WritePrivateProfileStringW(s.as_ptr(), k.as_ptr(), v.as_ref().map_or(std::ptr::null(), |x| x.as_ptr()), f.as_ptr()) != 0 }
    }

    /// Whether the row's condition is met (no condition = always).
    pub fn req_ok(&self, it: &Item) -> bool {
        let Some(r) = it.req else { return true };
        let v = self.get(r.sec, r.key).unwrap_or_else(|| r.def.to_string());
        let v = v.trim();
        // Toggle values: any non-zero number counts as "1".
        if r.want == "1" || r.want == "0" {
            if let Ok(n) = v.parse::<i32>() {
                return (n != 0) == (r.want == "1");
            }
        }
        v.eq_ignore_ascii_case(r.want)
    }

    pub fn toggle(&self, it: &Item) -> bool {
        match it.kind {
            Kind::Toggle { def } => match self.get(it.sec, it.key) {
                Some(v) => v.trim().parse::<i32>().map(|n| n != 0).unwrap_or(def),
                None => def,
            },
            Kind::ListMember { item } => self.list(it).iter().any(|x| x.eq_ignore_ascii_case(item)),
            _ => false,
        }
    }

    fn list(&self, it: &Item) -> Vec<String> {
        self.get(it.sec, it.key)
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn set_toggle(&self, it: &Item, on: bool) -> bool {
        match it.kind {
            Kind::Toggle { .. } => self.set(it.sec, it.key, Some(if on { "1" } else { "0" })),
            Kind::ListMember { item } => {
                let mut l = self.list(it);
                l.retain(|x| !x.eq_ignore_ascii_case(item));
                if on {
                    l.push(item.to_string());
                }
                self.set(it.sec, it.key, Some(&l.join(",")))
            }
            _ => false,
        }
    }

    /// Index of the active option for `Choice` (unknown value = default).
    pub fn choice(&self, it: &Item) -> usize {
        let Kind::Choice { def, opts } = &it.kind else { return 0 };
        let cur = self.get(it.sec, it.key).unwrap_or_else(|| def.to_string());
        opts.iter()
            .position(|(v, _)| v.eq_ignore_ascii_case(cur.trim()))
            .or_else(|| opts.iter().position(|(v, _)| v == def))
            .unwrap_or(0)
    }

    pub fn set_choice(&self, it: &Item, idx: usize) -> bool {
        let Kind::Choice { opts, .. } = &it.kind else { return false };
        let Some((v, _)) = opts.get(idx) else { return false };
        // Empty value = delete the key so the shell uses its automatic behavior.
        self.set(it.sec, it.key, (!v.is_empty()).then_some(*v))
    }

    /// Whether the row's value differs from its default.
    pub fn is_custom(&self, it: &Item) -> bool {
        match &it.kind {
            Kind::Toggle { def } => self.toggle(it) != *def,
            Kind::Choice { def, opts } => opts.get(self.choice(it)).is_some_and(|(v, _)| v != def),
            _ => false,
        }
    }

    /// Reset all toggles and choices on a page to default. Returns how many changed.
    pub fn reset_page(&self, page: &Page) -> usize {
        let mut n = 0;
        for it in page.items.iter().filter(|i| i.resettable()) {
            if self.is_custom(it) {
                let ok = match &it.kind {
                    Kind::Toggle { def } => self.set(it.sec, it.key, Some(if *def { "1" } else { "0" })),
                    Kind::Choice { def, .. } => self.set(it.sec, it.key, (!def.is_empty()).then_some(*def)),
                    _ => false,
                };
                n += ok as usize;
            }
        }
        n
    }
}

/// The shell's message window (class `AetherRSShellMsg`), if the shell is running.
fn shell_window() -> Option<HWND> {
    // SAFETY: only looks up a window by class name.
    unsafe {
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowW(w!("AetherRSShellMsg"), PCWSTR::null()).unwrap_or_default();
        (!h.0.is_null()).then_some(h)
    }
}

pub fn shell_running() -> bool {
    shell_window().is_some()
}

/// Ask the running shell to reload settings.ini. Returns false when the shell is not found.
pub fn notify_shell() -> bool {
    let Some(h) = shell_window() else { return false };
    // SAFETY: static message name; PostMessageW does not wait.
    unsafe {
        let msg = RegisterWindowMessageW(w!("AetherRS.SettingsChanged"));
        msg != 0 && PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0)).is_ok()
    }
}

/// Run a button action. Returns a status message to display.
pub fn run_action(a: Act) -> String {
    let dir = install_dir();
    match a {
        Act::ClearRunHistory => {
            if crate::reg::delete_value(crate::reg::OUR_KEY, "RunHistory") {
                "Run history cleared".into()
            } else {
                "Run history is already empty".into()
            }
        }
        Act::OpenInstallFolder => {
            open(&dir.to_string_lossy());
            "Install folder opened".into()
        }
        Act::OpenLog => {
            let log = dir.join("boot.log");
            if log.is_file() {
                open(&log.to_string_lossy());
                "boot.log opened".into()
            } else {
                "boot.log not found".into()
            }
        }
        Act::DefaultApps(key) => {
            crate::apps::sync();
            let app = crate::apps::APPS.iter().copied().find(|a| a.key == key).unwrap_or(&crate::apps::PHOTOS);
            let uri = crate::apps::default_apps_uri(app);
            if !crate::shell_ipc::ask_shell_open(&uri) {
                open(&uri);
            }
            "Default apps opened".into()
        }
        Act::OpenWindowsSettings => {
            // In full shell mode only the shell can open the Settings app (through its UWP host).
            if !crate::shell_ipc::ask_shell_open("ms-settings:") {
                open("ms-settings:");
            }
            "Windows Settings opened".into()
        }
        Act::LaunchTarget(target) => {
            if target.ends_with(".exe") {
                let exe = dir.join(target);
                if exe.is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                    return format!("Opened {target}");
                }
            }
            if !crate::shell_ipc::ask_shell_open(target) {
                open(target);
            }
            format!("Opened {target}")
        }
        Act::ShowDisplayInfo => query_display_info(),
        Act::ToggleMasterMute => toggle_master_mute(),
        Act::ToggleRadio(kind) => toggle_radio(kind),
        Act::ShowPowerStatus => query_power_status(),
        Act::SetPowerPlan(plan) => set_power_plan(plan),
        Act::StartShell => start_aether_shell(&dir),
        Act::StopAllAether => stop_all_aether_safely(&dir),
        Act::EnableStartup => set_startup_enabled(true, &dir),
        Act::DisableStartup => set_startup_enabled(false, &dir),
        Act::ShowSystemMode => query_system_mode(&dir),
        Act::ExplorerMode(keep_active) => set_explorer_mode(keep_active, &dir),
        Act::ToggleFileExplorer => toggle_ini_flag("files", "own", true, "File Explorer", "AetherRS File Explorer", "Windows File Explorer", false),
        Act::ToggleTaskMgr => toggle_ini_flag("apps", "taskmgr", true, "Task Manager", "AetherRS Task Manager", "Windows Task Manager", true),
        Act::GovApplyNow => gov_apply_now(&dir),
        Act::GovToggleDaemon => gov_toggle_daemon(&dir),
        Act::GovRestore => gov_restore_now(&dir),
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL: &str = "AetherRS";

/// Pure helper: build the per-user `HKCU\...\Run\AetherRS` startup command line.
pub fn startup_command_for(dir: &Path, full_shell: bool) -> String {
    if full_shell {
        format!("\"{}\" --switch --login", dir.join("aetherboot.exe").display())
    } else {
        format!("\"{}\"", dir.join("aethershell.exe").display())
    }
}

/// Sync the existing `Run\AetherRS` startup entry when the user flips `[shell] startup_full`.
pub fn sync_startup_if_enabled() {
    if crate::reg::get_string(RUN_KEY, RUN_VAL).is_some() {
        let dir = install_dir();
        let _ = set_startup_enabled(true, &dir);
    }
}

fn startup_enabled() -> bool {
    crate::reg::get_string(RUN_KEY, RUN_VAL).is_some_and(|v| !v.trim().is_empty())
}

fn set_startup_enabled(enable: bool, dir: &Path) -> String {
    if !enable {
        if crate::reg::delete_value(RUN_KEY, RUN_VAL) {
            return "Startup disabled — AetherRS will only run when you start it here".into();
        }
        return "Startup is already disabled".into();
    }
    let store = Store::new();
    let full = store
        .get("shell", "startup_full")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map(|n| n != 0)
        .unwrap_or(true);
    let exe = dir.join(if full { "aetherboot.exe" } else { "aethershell.exe" });
    if !exe.is_file() {
        return format!("{} not found in {}", exe.file_name().and_then(|n| n.to_str()).unwrap_or("AetherRS"), dir.display());
    }
    let cmd = startup_command_for(dir, full);
    if crate::reg::set_string(RUN_KEY, RUN_VAL, &cmd) {
        if full {
            "Startup enabled (Full Shell mode at Windows sign-in)".into()
        } else {
            "Startup enabled (side-by-side mode at Windows sign-in)".into()
        }
    } else {
        "Could not update Windows sign-in startup entry".into()
    }
}

fn start_aether_shell(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DEFAULT_STOP_HOSTS: &str = "SearchHost.exe,StartMenuExperienceHost.exe,ShellExperienceHost.exe,ShellHost.exe,CrossDeviceResume.exe,AppActions.exe";

    if (shell_running() || is_process_running("aethershell.exe")) && !is_explorer_shell() {
        return "AetherRS Full Shell is already running".into();
    }

    // Seed lightweight Windows background host trimming on first run (honors explicit user edits).
    let store = Store::new();
    if store.get("shell", "stopHosts").is_none() {
        let _ = store.set("shell", "stopHosts", Some(DEFAULT_STOP_HOSTS));
    }
    let _ = crate::reg::delete_value(crate::reg::OUR_KEY, "StopRequested");

    // Start background Resource Governor if configured and not already running.
    let gov_exe = dir.join("aethergov.exe");
    let gov_cfg = crate::gov_logic::GovernorConfig::load_from_ini(&dir.join("settings.ini"));
    if gov_exe.is_file()
        && gov_cfg.profile != crate::gov_logic::GovernorProfile::Off
        && !is_process_running("aethergov.exe")
    {
        let _ = std::process::Command::new(&gov_exe)
            .args(["run", "--tersembunyi"])
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    // Prefer aetherboot.exe in Full Shell mode so Explorer and redundant Windows background hosts
    // are replaced cleanly for maximum RAM savings.
    let boot_exe = dir.join("aetherboot.exe");
    if boot_exe.is_file() {
        let arg = if is_explorer_shell() { "--switch" } else { "--no-startup" };
        return match std::process::Command::new(&boot_exe).arg(arg).current_dir(dir).spawn() {
            Ok(_) => "Starting AetherRS Full Shell (stopping Windows Explorer & background hosts)...".into(),
            Err(_) => "Could not launch aetherboot.exe".into(),
        };
    }

    let shell_exe = dir.join("aethershell.exe");
    if !shell_exe.is_file() {
        return format!("aethershell.exe not found in {}", dir.display());
    }
    match std::process::Command::new(&shell_exe).current_dir(dir).spawn() {
        Ok(_) => "AetherRS started".into(),
        Err(_) => "Could not launch aethershell.exe".into(),
    }
}

fn explorer_taskbar_ready() -> bool {
    if !is_explorer_shell() {
        return false;
    }
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).unwrap_or_default() };
    !tray.0.is_null()
}

fn terminate_by_name(exe_name: &str) -> usize {
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    let mut n = 0usize;
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                        if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pe.th32ProcessID) {
                            if TerminateProcess(hp, 0).is_ok() {
                                n += 1;
                            }
                            let _ = CloseHandle(hp);
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    n
}

/// Restore normal Windows 11 desktop & taskbar FIRST, and only then cleanly stop all
/// running AetherRS processes (keeping this control window alive when `keep_self` is true).
pub fn stop_all_aether_processes(dir: &Path, keep_self: bool) -> (usize, bool) {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let my_pid = std::process::id();
    let mut stopped = 0usize;

    // Signal aetherboot.exe that this is an intentional stop so it immediately restores
    // Windows 11 Explorer instead of treating a short session as a crash-restart.
    let _ = crate::reg::set_our_dword("StopRequested", 1);

    // 1. Release AetherRS shell cleanly first so "Progman" is freed for Windows 11 explorer.exe
    //    (and aetherboot.exe immediately starts explorer.exe & waits for Shell_TrayWnd).
    let shell_exe = dir.join("aethershell.exe");
    if is_process_running("aethershell.exe") {
        if shell_exe.is_file() {
            if let Ok(mut child) = std::process::Command::new(&shell_exe)
                .arg("--exit")
                .current_dir(dir)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
            {
                let _ = child.wait();
            }
            for _ in 0..25 {
                if !is_process_running("aethershell.exe") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        // Only if aethershell.exe hung while holding Progman, terminate it so explorer.exe can claim the desktop.
        if is_process_running("aethershell.exe") && !explorer_taskbar_ready() {
            let _ = terminate_by_name("aethershell.exe");
        }
        stopped += 1;
    }

    // 2. Restore normal Windows 11 Explorer & wait until desktop + taskbar (Shell_TrayWnd) are visibly back
    //    BEFORE stopping any remaining AetherRS background processes.
    if !explorer_taskbar_ready() {
        if is_process_running("aetherboot.exe") {
            for _ in 0..15 {
                if explorer_taskbar_ready() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        if !explorer_taskbar_ready() {
            let exp_path = std::env::var("SystemRoot")
                .map(|r| PathBuf::from(r).join("explorer.exe"))
                .ok()
                .filter(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from("explorer.exe"));
            let _ = std::process::Command::new(&exp_path).spawn();
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if explorer_taskbar_ready() {
                    break;
                }
            }
        }
    }
    let explorer_ok = explorer_taskbar_ready() || is_explorer_shell() || is_process_running("explorer.exe");

    // 3. Now that Windows 11 normal desktop & taskbar are back, let aetherboot finish exiting cleanly,
    //    restore normal process priorities from Resource Governor, and stop all remaining AetherRS processes.
    for _ in 0..10 {
        if !is_process_running("aetherboot.exe") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    let gov_exe = dir.join("aethergov.exe");
    if is_process_running("aethergov.exe") && gov_exe.is_file() {
        let _ = std::process::Command::new(&gov_exe)
            .arg("restore")
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    const RELATED: &[&str] = &[
        "aetherboot.exe",
        "aethershell.exe",
        "aetherguard.exe",
        "aethergov.exe",
        "aetherfiles.exe",
        "aethertaskmgr.exe",
        "aetherphotos.exe",
        "aethermedia.exe",
        "aethercleanup.exe",
        "aethernotepad.exe",
        "aethercalc.exe",
        "aetherclock.exe",
        "aethersnip.exe",
        "aetherpaint.exe",
        "aethervolmixer.exe",
        "aethercopy.exe",
        "aetheradmin.exe",
        "aethersearch.exe",
        "aethercam.exe",
        "aethersettings.exe",
    ];
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    let name = from_wide(&pe.szExeFile);
                    let skip = keep_self && pid == my_pid;
                    if !skip && RELATED.iter().any(|r| name.eq_ignore_ascii_case(r)) {
                        if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            if TerminateProcess(hp, 0).is_ok() {
                                stopped += 1;
                            }
                            let _ = CloseHandle(hp);
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }

    let _ = crate::reg::delete_value(crate::reg::OUR_KEY, "StopRequested");
    (stopped, explorer_ok)
}

fn stop_all_aether_safely(dir: &Path) -> String {
    let (stopped, explorer_ok) = stop_all_aether_processes(dir, true);
    let desk = if explorer_ok {
        "Windows 11 desktop & taskbar restored first"
    } else {
        "started Windows 11 Explorer"
    };
    if stopped == 0 {
        format!("{desk} · AetherRS is already stopped")
    } else {
        format!("{desk} · stopped {stopped} AetherRS process(es)")
    }
}

fn is_process_running(exe_name: &str) -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case(exe_name) {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

fn is_explorer_shell() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    unsafe {
        let sw = GetShellWindow();
        if sw.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(sw, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(hp);
        if !ok {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        path.rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case("explorer.exe"))
    }
}

fn query_system_mode(dir: &Path) -> String {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut ms = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let ram = if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() && ms.ullTotalPhys > 0 {
        let total = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
        let used = (ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys)) as f64 / (1024.0 * 1024.0 * 1024.0);
        format!("{used:.1}/{total:.1} GB ({}%)", ms.dwMemoryLoad)
    } else {
        "n/a".into()
    };
    let exp = if is_explorer_shell() {
        "Active"
    } else if is_process_running("explorer.exe") {
        "Running (background)"
    } else {
        "Disabled (Full Shell)"
    };
    let store = Store::new();
    let fe = if store.get("files", "own").and_then(|v| v.trim().parse::<i32>().ok()).map(|n| n != 0).unwrap_or(true) {
        "AetherRS"
    } else {
        "Windows"
    };
    let tm = if store.get("apps", "taskmgr").and_then(|v| v.trim().parse::<i32>().ok()).map(|n| n != 0).unwrap_or(true) {
        "AetherRS"
    } else {
        "Windows"
    };
    let gov_cfg = crate::gov_logic::GovernorConfig::load_from_ini(&dir.join("settings.ini"));
    let gov = if is_process_running("aethergov.exe") {
        format!("Running ({})", gov_cfg.profile.label())
    } else {
        format!("Stopped ({})", gov_cfg.profile.label())
    };
    let st_lbl = if startup_enabled() { "On" } else { "Off" };
    format!("RAM: {ram} | Explorer: {exp} | Startup: {st_lbl} | Files: {fe} | TaskMgr: {tm} | Governor: {gov}")
}

fn toggle_ini_flag(
    sec: &str,
    key: &str,
    default_on: bool,
    what: &str,
    on_label: &str,
    off_label: &str,
    sync_apps: bool,
) -> String {
    let store = Store::new();
    let cur = store
        .get(sec, key)
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map(|n| n != 0)
        .unwrap_or(default_on);
    let next = !cur;
    if !store.set(sec, key, Some(if next { "1" } else { "0" })) {
        return format!("Could not update {what} in settings.ini");
    }
    if sync_apps {
        crate::apps::sync();
    }
    let _ = notify_shell();
    format!("{what} switched to {}", if next { on_label } else { off_label })
}

fn set_explorer_mode(keep_active: bool, dir: &Path) -> String {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO};
    if keep_active {
        if is_explorer_shell() {
            return "Windows Explorer is already active (side-by-side mode)".into();
        }
        if crate::shell_ipc::ask_shell_open("aether:switch-explorer") {
            return "Switching back to Windows Explorer (side-by-side mode)...".into();
        }
        let _ = std::process::Command::new("explorer.exe").spawn();
        return "Started Windows Explorer (explorer.exe)".into();
    }
    if !is_explorer_shell() {
        return "Windows Explorer is already disabled (Full Shell mode active)".into();
    }
    let boot = dir.join("aetherboot.exe");
    if !boot.is_file() {
        return "aetherboot.exe not found in install folder".into();
    }
    let text = to_wide_z(
        "Disable Windows Explorer and switch to AetherRS Full Shell mode?\n\n\
         Open File Explorer windows will close; all other app windows stay open.\n\
         You can restore Windows 11 desktop anytime from AetherRS > Home > Stop.",
    );
    let caption = to_wide_z("AetherRS — Full Shell Mode");
    let r = unsafe { MessageBoxW(None, pcw(&text), pcw(&caption), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TOPMOST) };
    if r != IDYES {
        return "Cancelled — Windows Explorer remains active".into();
    }
    let _ = std::process::Command::new(&boot).arg("--switch").current_dir(dir).spawn();
    "Switching to Full Shell mode (disabling Windows Explorer)...".into()
}

fn gov_apply_now(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    match std::process::Command::new(&gov).arg("apply").current_dir(dir).creation_flags(CREATE_NO_WINDOW).output() {
        Ok(o) => {
            let line = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("RAM optimization pass finished").trim().to_string();
            if line.is_empty() { "RAM optimization pass finished".into() } else { line }
        }
        Err(_) => "Could not run aethergov.exe".into(),
    }
}

fn gov_restore_now(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    let ok = std::process::Command::new(&gov).arg("restore").current_dir(dir).creation_flags(CREATE_NO_WINDOW).status().is_ok_and(|s| s.success());
    if ok {
        "Restored normal EcoQoS, RAM, and GPU priorities for all user processes".into()
    } else {
        "Could not run aethergov.exe restore".into()
    }
}

fn gov_toggle_daemon(dir: &Path) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let gov = dir.join("aethergov.exe");
    if !gov.is_file() {
        return "aethergov.exe not found in install folder".into();
    }
    if is_process_running("aethergov.exe") {
        let _ = std::process::Command::new("taskkill")
            .args(["/IM", "aethergov.exe", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = std::process::Command::new(&gov).arg("restore").current_dir(dir).creation_flags(CREATE_NO_WINDOW).output();
        "Resource Governor stopped and process priorities restored".into()
    } else {
        match std::process::Command::new(&gov)
            .args(["run", "--tersembunyi"])
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(_) => "Resource Governor started in background".into(),
            Err(_) => "Could not start aethergov.exe".into(),
        }
    }
}

/// Extract the human-readable active power scheme name from `powercfg /getactivescheme` output.
pub fn parse_active_power_plan(raw: &str) -> Option<String> {
    let start = raw.find('(')?;
    let end = raw[start + 1..].find(')')?;
    let name = raw[start + 1..start + 1 + end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn query_power_status() -> String {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut sps = SYSTEM_POWER_STATUS::default();
    let bat = if unsafe { GetSystemPowerStatus(&mut sps) }.is_ok() {
        if sps.BatteryFlag == 128 || sps.BatteryLifePercent == 255 {
            "AC power (desktop / no battery)".to_string()
        } else {
            let ac = if sps.ACLineStatus == 1 { "charging / plugged in" } else { "on battery" };
            format!("{}% ({ac})", sps.BatteryLifePercent)
        }
    } else {
        "Power status unavailable".to_string()
    };

    let plan = std::process::Command::new("powercfg")
        .args(["/getactivescheme"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .and_then(|o| parse_active_power_plan(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_else(|| "Unknown".into());

    format!("Power: {bat} | Plan: {plan}")
}

fn set_power_plan(plan: &str) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (guid, label) = match plan {
        "high" => ("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", "High performance"),
        "saver" => ("a1841308-3541-4fab-bc81-f71556f20b4a", "Power saver"),
        _ => ("381b4222-f694-41f0-9685-ff5bb260df2e", "Balanced"),
    };
    let ok = std::process::Command::new("powercfg")
        .args(["/setactive", guid])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        format!("Active power plan set to {label}")
    } else {
        format!("Could not activate {label} (plan may be disabled by Modern Standby)")
    }
}

fn query_display_info() -> String {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool();
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let pct = (dpi * 100) / 96;
    if ok {
        format!("Primary display: {}x{} @ {} Hz ({pct}% DPI)", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency)
    } else {
        format!("Display DPI scaling: {pct}%")
    }
}

fn toggle_master_mute() -> String {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return "Audio endpoint enumerator unavailable".into();
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return "No default audio output device".into();
        };
        let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return "Audio volume control unavailable".into();
        };
        let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let next = !muted;
        let _ = vol.SetMute(next, std::ptr::null());
        let pct = (vol.GetMasterVolumeLevelScalar().unwrap_or(0.0) * 100.0).round() as i32;
        if next {
            format!("Audio muted (level {pct}%)")
        } else {
            format!("Audio unmuted (level {pct}%)")
        }
    }
}

fn toggle_radio(kind: &str) -> String {
    use windows::Devices::Radios::{Radio, RadioKind, RadioState};
    let want = if kind == "wifi" { RadioKind::WiFi } else { RadioKind::Bluetooth };
    let Ok(op) = Radio::GetRadiosAsync() else {
        return format!("Could not query {kind} radios");
    };
    let Ok(list) = op.get() else {
        return format!("Could not read {kind} radio list");
    };
    let n = list.Size().unwrap_or(0);
    for i in 0..n {
        if let Ok(r) = list.GetAt(i) {
            if r.Kind().ok() == Some(want) {
                let on = r.State().ok() == Some(RadioState::On);
                let next = if on { RadioState::Off } else { RadioState::On };
                if let Ok(set_op) = r.SetStateAsync(next) {
                    let _ = set_op.get();
                    let lbl = if kind == "wifi" { "Wi-Fi" } else { "Bluetooth" };
                    return format!("{lbl} turned {}", if on { "off" } else { "on" });
                }
            }
        }
    }
    format!("No {kind} radio adapter found")
}

fn open(target: &str) {
    let f = to_wide_z(target);
    // SAFETY: NUL-terminated strings live for the duration of the call.
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None::<HWND>,
            w!("open"),
            pcw(&f),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}
