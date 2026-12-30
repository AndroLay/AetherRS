//! Start, search, and shortcuts.

use crate::aether_settings::model::kinds::{act, Act, item, Kind, Page, t};

pub(crate) fn page_search() -> Page {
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
    }
}
