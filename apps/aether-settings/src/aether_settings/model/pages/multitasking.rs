//! Arranging windows, corners of the screen, and virtual desktops.

use crate::aether_settings::model::kinds::{act, Act, Item, item, keep, Kind, Page, t, win_t};

pub(crate) fn page_windows() -> Page {
    Page {
        id: "windows",
        icon: '\u{E737}',
        tint: (96, 112, 230),
        section: 3,
        title: "Multitasking & windows",
        subtitle: "Auto tiling, snap windows, virtual desktops, task switching, and shortcuts",
        items: window_items(),
    }
}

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

pub fn window_items() -> Vec<Item> {
    use aether_shell_core::personal_cfg::{ACTIONS, APP_SLOTS, Place, rules_load};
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
    for (i, t) in aether_shell_core::takeover::to_windows::always_list().iter().enumerate() {
        let name = keep(aether_shell_core::takeover::to_windows::always_name(t).as_str());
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
    let shell_mode = crate::aether_settings::model::store::Store::new().get("shell", "shell_mode").unwrap_or_else(|| "only".into());
    let mode_tag = if shell_mode.eq_ignore_ascii_case("only") {
        "Shell mode active"
    } else if shell_mode.eq_ignore_ascii_case("appsonly") {
        "Apps-only mode (Windows desktop handles Win keys)"
    } else {
        "Alongside mode (Windows Explorer handles some Win keys)"
    };
    let custom = aether_shell_core::personal_cfg::all_custom_shortcuts();
    let builtins: Vec<(&str, &str)> = aether_shell_core::personal_cfg::BUILTIN_SHORTCUTS
        .iter()
        .filter(|b| !aether_shell_core::personal_cfg::builtin_off(b.0))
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
    v.push(
        act(Act::Tell, "Another tool needs one of these?", "Switch it off here, and its keys go to that tool or to Windows")
            .i('\u{E946}')
            .g("Built-in AetherRS & Windows shortcuts"),
    );
    for (keys, title, desc, _) in aether_shell_core::personal_cfg::BUILTIN_SHORTCUTS {
        let title = keep(&format!("{keys}  \u{2014}  {}", crate::lang::tr(title)));
        v.push(
            if aether_shell_core::personal_cfg::builtin_stays(keys) {
                act(Act::Tell, title, *desc)
            } else {
                item(aether_shell_core::personal_cfg::BUILTIN_SEC, keys, title, *desc, Kind::Toggle { def: true })
            }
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
