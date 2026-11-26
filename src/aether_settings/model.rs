//! AetherRS Settings model: page schema, reading/writing the shell's `settings.ini`, and the reload signal.
//!
//! This app only touches AetherRS configuration files (`settings.ini` in the shell folder and the
//! `HKCU\Software\Win12Shell` key). Windows settings (ms-settings) are never changed from here.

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
                act(Act::DefaultApps("photos"), "Default apps for Photos", "Choose AetherRS Photos as the default for picture files in Windows Settings")
                    .g("Defaults"),
                act(
                    Act::DefaultApps("media"),
                    "Default apps for Media Player",
                    "Choose AetherRS Media Player as the default for music and video files in Windows Settings",
                )
                .g("Defaults"),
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
                act(Act::OpenInstallFolder, "Install folder", "Open the folder where AetherRS is installed").g("Files & diagnostics"),
                act(Act::OpenLog, "Shell log", "Open boot.log for diagnostics").g("Files & diagnostics"),
                act(Act::OpenWindowsSettings, "Windows Settings", "Open the built-in Windows Settings (separate from AetherRS)").g("Files & diagnostics"),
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

/// AetherRS file location: the exe folder when it contains settings.ini or win12shell.exe; otherwise the folder
/// of the running win12shell.exe; finally the exe folder.
pub fn install_dir() -> PathBuf {
    let own = crate::log::exe_dir();
    if own.join("settings.ini").is_file() || own.join("win12shell.exe").is_file() {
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
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case("win12shell.exe") {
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

/// The shell's message window (class `Win12ShellMsg`), if the shell is running.
fn shell_window() -> Option<HWND> {
    // SAFETY: only looks up a window by class name.
    unsafe {
        let h = FindWindowExW(Some(HWND_MESSAGE), None, w!("Win12ShellMsg"), PCWSTR::null()).unwrap_or_default();
        if !h.0.is_null() {
            return Some(h);
        }
        let h = FindWindowW(w!("Win12ShellMsg"), PCWSTR::null()).unwrap_or_default();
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
    }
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
