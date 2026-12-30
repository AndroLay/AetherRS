//! Privacy, accounts, games, time and language, accessibility.

use crate::aether_settings::model::kinds::{
    act, Act, item, Kind, live, live_choice, LiveChoiceId, LiveSwitch, Page, pc, win, win_t,
};
use crate::aether_settings::model::quick::{PcChoice, PcSwitch};

pub(crate) fn page_privacy() -> Page {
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
    }
}

pub(crate) fn page_accounts() -> Page {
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
    }
}

pub(crate) fn page_acc_your_info() -> Page {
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
    }
}

pub(crate) fn page_gaming() -> Page {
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
    }
}

pub(crate) fn page_time() -> Page {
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
            live_choice(LiveChoiceId::Pc(PcChoice::Hours), crate::aether_settings::model::clock::HOURS_OPTS, "Time format", "Everywhere in Windows and AetherRS").i('\u{E121}').g("How time is shown"),
            live_choice(LiveChoiceId::Pc(PcChoice::FirstDay), crate::aether_settings::model::clock::WEEK_OPTS, "First day of the week", "In every calendar").i('\u{E787}').g("How time is shown"),
            act(Act::OpenPage("dock"), "The clock on the taskbar", "Seconds, date, and the name of the time zone").i('\u{E90E}').g("How time is shown"),
            act(Act::LaunchTarget("aetherclock.exe"), "Alarms, timers, and world clocks", "Opens the Clock app").i('\u{E916}').g("More"),
            act(Act::LaunchTarget("ms-settings:regionlanguage"), "Language and region", "Date formats of other countries").i('\u{E774}').g("More"),
        ],
    }
}

pub(crate) fn page_access() -> Page {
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
    }
}
