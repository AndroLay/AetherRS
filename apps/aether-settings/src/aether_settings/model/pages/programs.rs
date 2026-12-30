//! Installed and default apps, the programs of AetherRS, and File Explorer.

use crate::aether_settings::model::kinds::{
    act, Act, AppMod, choice, Item, item, keep, Kind, ModuleId, Page, smart, t, win_t,
};

fn file_terminal_opts() -> &'static [(&'static str, &'static str)] {
    static OPTS: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    OPTS.get_or_init(|| {
        let mut v = vec![("", "Automatic")];
        if aether_shell_core::programs::terminal_shell::nushell_path().is_some() {
            v.push(("nu", "Nushell"));
        }
        if aether_shell_core::programs::terminal_shell::pwsh_path().is_some() {
            v.push(("pwsh", "PowerShell 7"));
        }
        v.push(("powershell", "Windows PowerShell"));
        v.push(("cmd", "CMD"));
        if aether_shell_core::programs::terminal_shell::git_bash_path().is_some() {
            v.push(("gitbash", "Git Bash"));
        }
        if aether_shell_core::programs::terminal_shell::wsl_path().is_some() {
            v.push(("wsl", "WSL"));
        }
        v
    })
    .as_slice()
}

pub(crate) fn page_files() -> Page {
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
    }
}

pub(crate) fn page_default_apps() -> Page {
    Page {
        id: "default_apps",
        icon: '\u{E7AC}',
        tint: (59, 130, 246),
        section: 2,
        title: "Default apps",
        subtitle: "Choose which app opens each file type and link — icons and opening always stay in sync",
        items: default_apps_items(),
    }
}

pub(crate) fn page_apps() -> Page {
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
    }
}

pub(crate) fn page_installed() -> Page {
    Page {
        id: "installed",
        icon: '\u{E74C}',
        title: "Installed apps",
        section: 2,
        tint: (22, 150, 110),
        subtitle: "Aether App Manager — search, sort, filter by drive, modify, repair, or remove apps",
        items: installed_items(),
    }
}

/// Rows of the Default Apps page (O5): live resolution of real Windows defaults + AetherRS overrides.
pub fn default_apps_items() -> Vec<Item> {
    use crate::aether_settings::model::default_apps;
    use crate::aether_settings::model::default_apps::{COMMON_EXTS, COMMON_PROTOS};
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
