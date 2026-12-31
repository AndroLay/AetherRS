//! This PC: power, display, storage, performance, about, and all pages of Windows.

use crate::aether_settings::model::kinds::{
    act, Act, choice, item, Item, keep, Kind, live, live_choice, LiveChoiceId, LiveSwitch, Page, pc, stop, t, win_t,
};
use crate::aether_settings::model::quick::{PcChoice, PcSwitch};
use crate::aether_settings::model::win_bg::POWER_PLAN_OPTS;

pub(crate) fn page_performance() -> Page {
    Page {
        id: "performance",
        icon: '\u{EC4A}',
        tint: (34, 170, 90),
        section: 3,
        title: "Performance",
        subtitle: "Live CPU, memory, graphics, disk, startup, and AetherRS resource usage",
        items: performance_items(),
    }
}

pub(crate) fn page_system() -> Page {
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
        .chain(aether_shell_core::devices::battery::health().map(|_| act(Act::LaunchTarget("ms-settings:batterysaver-usagedetails"), "Battery health", "").i('\u{E83F}').g("Power")))
        .chain([
            act(Act::OpenPage("notch"), "Notifications & Do not disturb", "Notification style, alert sounds, and quiet hours").i('\u{EA8F}').g("Notifications & Focus"),
            act(Act::LaunchTarget("ms-settings:quiethours"), "Focus sessions", "Windows Focus timer and Do not disturb rules").i('\u{E708}').g("Notifications & Focus"),
            act(Act::OpenPage("storage"), "Storage & Disk Cleanup", "Inspect drive usage, preview temporary files, and reclaim space safely").i('\u{EDA2}').g("Storage & sharing"),
            win_t("storagesense", "Storage Sense", "Automatically free space when storage runs low", false).i('\u{EDA2}').g("Storage & sharing"),
            live_choice(LiveChoiceId::Pc(PcChoice::Nearby), crate::aether_settings::model::quick::NEARBY_OPTS, "Nearby sharing", "Share files with nearby Windows PCs").i('\u{E72D}').g("Storage & sharing"),
            win_t("clipboard", "Clipboard history", "Press Win+V to view and paste recent items", false).i('\u{E77F}').g("Storage & sharing"),
            t("shell", "uwphost", "Open Windows apps", "Lets Settings, Store, and other Windows apps run without Explorer", true).i('\u{E71D}').g("Windows"),
            t("shell", "ownsettings", "Settings open in AetherRS", "Off: buttons and shortcuts open the settings of Windows", true).i('\u{E713}').g("Windows"),
            act(Act::OpenWindowsSettings, "Windows Settings", "Everything that isn't part of AetherRS").i('\u{E713}').g("Windows"),
            pc(PcSwitch::DeveloperMode, "Developer Mode", "Install and test apps that are not from a store. Changing this needs an administrator").i('\u{E943}').g("Windows"),
            act(Act::LaunchTarget("compmgmt.msc"), "Computer Management", "Devices, disks, services, events, and shared folders in one window of Windows").i('\u{E90F}').g("Windows"),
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
            pc(PcSwitch::OptCopilot, "Turn off Windows Copilot (background)", aether_shell_core::takeover::win_components::presence_note(aether_shell_core::takeover::win_components::WinComp::Copilot)).i('\u{E99A}').g("Save memory"),
            pc(PcSwitch::OptWidgetsHost, "Stop Windows Widgets background host", aether_shell_core::takeover::win_components::presence_note(aether_shell_core::takeover::win_components::WinComp::WidgetsHost)).i('\u{E737}').g("Save memory"),
            pc(PcSwitch::OptPhoneLink, "Turn off Phone Link background", aether_shell_core::takeover::win_components::presence_note(aether_shell_core::takeover::win_components::WinComp::PhoneLink)).i('\u{E8EA}').g("Save memory"),
            pc(PcSwitch::OptRecall, "Turn off Windows Recall snapshots", aether_shell_core::takeover::win_components::presence_note(aether_shell_core::takeover::win_components::WinComp::Recall)).i('\u{E81C}').g("Save memory"),
            pc(PcSwitch::OptBingSearch, "Turn off Windows Start web suggestions", aether_shell_core::takeover::win_components::presence_note(aether_shell_core::takeover::win_components::WinComp::BingSearch)).i('\u{E774}').g("Save memory"),
            act(Act::OpenInstallFolder, "AetherRS folder", "Open the folder AetherRS is installed in").i('\u{E838}').g("Troubleshooting"),
            act(Act::OpenLog, "Log file", "Useful when reporting a problem").i('\u{E9F9}').g("Troubleshooting"),
            act(Act::OpenPage(crate::aether_settings::model::crashes::PAGE), "Problem reports", "What was written down when a program of AetherRS ended by a fault").i('\u{E7BA}').g("Troubleshooting"),
            act(Act::ExportDiagReport, "Create diagnostic report", "Saves a privacy-safe report to the Desktop (no personal names or files)").i('\u{E9D9}').g("Troubleshooting"),
            act(Act::Licenses, "Licenses", "What AetherRS is made with, and the terms of each part").i('\u{E8A5}').g("Troubleshooting"),
        ])
        .collect(),
    }
}

pub(crate) fn page_about() -> Page {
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
            act(Act::LaunchTarget("rundll32.exe sysdm.cpl,EditEnvironmentVariables"), "Environment variables", "Open native Windows User & System Environment Variables dialog (sysdm.cpl)").i('\u{E943}').g("Actions"),
            act(Act::LaunchTarget("SystemPropertiesAdvanced.exe"), "Open Advanced System Settings", "Performance options, environment variables, and startup recovery").i('\u{E90F}').g("Actions"),
            act(Act::LaunchTarget("ms-settings:windowsupdate"), "Open Windows Update", "Check for Windows security and feature updates").i('\u{E895}').g("Actions"),
            act(Act::LaunchTarget("devmgmt.msc"), "Open Device Manager", "Inspect hardware devices and drivers").i('\u{E950}').g("Actions"),
            act(Act::LaunchTarget("msinfo32.exe"), "Open System Information", "Detailed Windows hardware and driver summary").i('\u{E946}').g("Actions"),
            act(Act::LaunchTarget("ms-settings:activation"), "Windows activation settings", "View license details or change product key in Windows Settings").i('\u{E8D7}').g("Actions"),
        ],
    }
}

pub(crate) fn page_storage() -> Page {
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
    }
}

pub(crate) fn page_display() -> Page {
    Page {
        id: "display",
        icon: '\u{E7F4}',
        tint: (56, 132, 220),
        section: 3,
        title: "Display & sound",
        subtitle: "Screens, night light, and volume",
        items: vec![
            live_choice(LiveChoiceId::Pc(PcChoice::RefreshRate), crate::aether_settings::model::quick::rate_opts(), "Refresh rate", "Higher is smoother, lower saves battery").i('\u{E895}').g("Display"),
            live_choice(LiveChoiceId::Pc(PcChoice::Orientation), crate::aether_settings::model::quick::TURN_OPTS, "Orientation", "For a screen that stands or hangs").i('\u{E7AD}').g("Display"),
            live_choice(LiveChoiceId::Pc(PcChoice::Project), crate::aether_settings::model::quick::PROJECT_OPTS, "Second screen", "What a projector or another monitor shows").i('\u{E7F8}').g("Display"),
            pc(PcSwitch::Hdr, "HDR", "Brighter light and richer colors, on screens that can show them").i('\u{E706}').g("Display"),
            act(Act::ShowScreens, "Show the numbers of the screens", "Each screen shows its number for a few seconds").i('\u{E7F4}').g("Display"),
            act(Act::NightLight, "Night light", "Warmer colors in the evening (changes screen color accuracy)").i('\u{E708}').g("Display"),
            t("nightlight", "pausedesign", "Pause Night light in design apps", "Keeps monitor colors accurate in CorelDRAW, Illustrator, Photoshop, Affinity, and other print apps", true)
                .i('\u{E790}')
                .g("Display"),
            act(Act::LaunchTarget("ms-settings:display"), "Resolution and scaling", "Screen layout and text size").i('\u{E7F4}').g("Display"),
            act(Act::LaunchTarget("ms-settings:display-advancedgraphics"), "Graphics & GPU preference", "Choose High performance or Power saving GPU per app").i('\u{E7F4}').g("Display"),
            item("", "", "Sound comes out of", "Speakers and headphones", Kind::OutList).i('\u{E7F5}').g("Sound output"),
            live(LiveSwitch::Sound, "Sound", "Off mutes everything").i('\u{E767}').g("Sound"),
            act(Act::LaunchTarget("aethervolmixer.exe"), "Volume Mixer", "Set the volume of each app").i('\u{E9E9}').g("Sound"),
            act(Act::LaunchTarget("ms-settings:sound"), "Sound input & microphone", "Input device, microphone test, and spatial audio").i('\u{E720}').g("Sound"),
            act(Act::LaunchTarget("mmsys.cpl"), "Speakers and microphones", "Choose and set up sound devices").i('\u{E7F5}').g("Sound"),
        ],
    }
}

pub(crate) fn page_winall() -> Page {
    Page {
        id: crate::aether_settings::model::winlist::PAGE,
        icon: '\u{E713}',
        tint: (100, 116, 139),
        section: 3,
        title: "All settings of Windows",
        subtitle: "Everything Windows has, also what AetherRS has no page for",
        items: crate::aether_settings::model::winlist::items(),
    }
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
        act(Act::OpenPage(crate::aether_settings::model::cost::PAGE), "What AetherRS uses", "Processor time and memory of every program and part, counted when you ask").i('\u{E916}').g("Live system telemetry"),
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
    crate::gov_logic::never_list(&crate::aether_settings::model::store::Store::new().get("governor", "never").unwrap_or_default())
}

/// Rows of Windows & shortcuts. The rules for windows come from a file.
pub(crate) const QUIET_TIMES: &[(&str, &str)] = &[
    ("00:00", "00:00"), ("01:00", "01:00"), ("02:00", "02:00"), ("03:00", "03:00"), ("04:00", "04:00"), ("05:00", "05:00"), ("06:00", "06:00"), ("06:30", "06:30"),
    ("07:00", "07:00"), ("07:30", "07:30"), ("08:00", "08:00"), ("09:00", "09:00"), ("10:00", "10:00"), ("11:00", "11:00"), ("12:00", "12:00"), ("13:00", "13:00"),
    ("14:00", "14:00"), ("15:00", "15:00"), ("16:00", "16:00"), ("17:00", "17:00"), ("18:00", "18:00"), ("19:00", "19:00"), ("20:00", "20:00"), ("21:00", "21:00"),
    ("21:30", "21:30"), ("22:00", "22:00"), ("22:30", "22:30"), ("23:00", "23:00"), ("23:30", "23:30"),
];

/// Screen, sleep, lid, and power button. Rows for a battery or a lid only appear on a PC that has one.
fn power_rows() -> Vec<Item> {
    use crate::aether_settings::model::power::{has_battery, has_lid, PowerValue as P};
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
