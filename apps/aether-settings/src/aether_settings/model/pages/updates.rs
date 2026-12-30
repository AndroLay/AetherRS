//! Updates and what was installed.

use crate::aether_settings::model::kinds::{act, Act, Item, keep, Page, t};

pub(crate) fn page_updates() -> Page {
    Page {
        id: "updates",
        icon: '\u{E895}',
        tint: (22, 150, 110),
        section: 3,
        title: "Windows Update",
        subtitle: "Windows quality & security updates, Active hours, Delivery Optimisation, and AetherRS Updates",
        items: update_items(),
    }
}

pub(crate) fn page_update_history() -> Page {
    Page {
        id: "update_history",
        icon: '\u{E81C}',
        tint: (22, 150, 110),
        section: 3,
        title: "Update history",
        subtitle: "Installed Windows quality, feature, and driver updates with dates and status",
        items: update_history_items(),
    }
}

/// Rows of the Updates page for what is known right now. Texts that change while something runs come from `row_desc`.
pub fn update_items() -> Vec<Item> {
    use crate::updates;
    updates::system::load_history();
    let restart = updates::pending::ready();
    updates::state::with(|s| {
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
    updates::system::load_history();
    updates::state::with(|s| {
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
        let mut quality: Vec<(usize, &crate::updates::kinds::WinUpdateHistory)> = Vec::new();
        let mut drivers: Vec<(usize, &crate::updates::kinds::WinUpdateHistory)> = Vec::new();
        let mut defs: Vec<(usize, &crate::updates::kinds::WinUpdateHistory)> = Vec::new();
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
