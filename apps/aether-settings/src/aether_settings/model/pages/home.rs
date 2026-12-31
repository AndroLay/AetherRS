//! Home, the first setup, and the guide.

use crate::aether_settings::model::kinds::{
    act, Act, AppMod, item, Kind, live, LiveSwitch, ModuleId, Page, smart, t,
};

/// The switch of the governor, which has another name on each page.
pub(crate) fn governor(t: &'static str) -> (LiveSwitch, &'static str, &'static str) {
    (LiveSwitch::Governor, t, "Slows down idle background apps so the app you're using stays fast")
}

pub(crate) fn page_home() -> Page {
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
            act(Act::OpenPage("news"), "What's new", "The most important changes of this version").i('\u{E8F1}').g("Updates & backup"),
            act(Act::CheckUpdates, "Check for updates", "Look for a newer version of AetherRS now").i('\u{E896}').g("Updates & backup"),
            act(Act::ExportBackup, "Back up settings", "Your settings, themes, widgets, and the list of your apps in one file on the desktop. No passwords and no files of yours")
                .i('\u{E74E}')
                .g("Updates & backup"),
            act(Act::ImportBackup, "Restore from backup", "From AetherRS-Backup.aether on the desktop, or a file you choose")
                .i('\u{E777}')
                .g("Updates & backup"),
            act(Act::OpenPage(crate::aether_settings::model::history::PAGE), "What changed", "Every setting that changed, with a way back")
                .i('\u{E81C}')
                .g("Updates & backup"),
            t("shell", "emergencykey", "Emergency shortcut", "Ctrl+Alt+Shift+Backspace brings the Windows desktop back until you sign in again, even when AetherRS is stuck", true)
                .i('\u{E7BA}')
                .g("If something goes wrong"),
            act(Act::SwitchToWindows, "Switch to Windows", "For now or from now on. Your open programs stay open").i('\u{E7F4}').g("If something goes wrong"),
            act(Act::LaunchTarget("SystemPropertiesProtection.exe"), "Restore points", "Windows can go back to an earlier day. Turn it on and make one here")
                .i('\u{E81C}')
                .g("If something goes wrong"),
        ],
    }
}

pub(crate) fn page_setup() -> Page {
    Page {
        id: "setup",
        icon: '\u{E771}',
        tint: (59, 130, 246),
        section: 0,
        title: "Set up AetherRS",
        subtitle: "Choose how it looks, and get apps for this PC",
        items: crate::aether_settings::model::setup::setup_items(),
    }
}

pub(crate) fn page_news() -> Page {
    use crate::updates::news::{ALL, POINTS};
    let mut items: Vec<_> = POINTS.iter().map(|(icon, name, about)| act(Act::Tell, name, about).i(*icon)).collect();
    items.push(act(Act::LaunchTarget(ALL), "All changes", "The full list on GitHub").i('\u{E8A7}'));
    Page {
        id: "news",
        icon: '\u{E8F1}',
        tint: (123, 85, 245),
        section: 0,
        title: "What's new",
        subtitle: "The most important changes of this version",
        items,
    }
}

pub(crate) fn page_guide() -> Page {
    Page {
        id: "guide",
        icon: '\u{E897}',
        tint: (52, 168, 130),
        section: 0,
        title: "Guide",
        subtitle: "How things are done, in one sentence each",
        items: crate::aether_settings::model::guide::guide_items(),
    }
}
