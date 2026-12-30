//! "Set up AetherRS": the few choices that matter most, one after the other, right after AetherRS was installed for the
//! first time. Every row is one of the other pages, so there is no second set of settings. All of it can be skipped,
//! nothing is asked again after an update, and everything can be put back at once.

use std::path::PathBuf;

use crate::aether_settings::model::kinds::{act, Act, Item, keep, Page};
use crate::aether_settings::model::store::{install_dir, notify_shell, Store};
use crate::updates::bundle;

pub const PAGE: &str = "setup";
/// Set by the installer after the first installation; whoever sees it first opens this page once.
pub const PENDING: &str = "SetupPending";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    How,
    Look,
    Bar,
    Colors,
    Apps,
    Tips,
}

/// What a step shows: rows of other pages, by the key of the setting or the title of the row.
type Rows = &'static [(&'static str, &'static str)];

impl Step {
    /// With only the apps of AetherRS there is no taskbar, notch, or desktop to choose.
    pub fn all(apps_only: bool) -> &'static [Step] {
        if apps_only { &[Step::How, Step::Colors, Step::Apps, Step::Tips] } else { &[Step::How, Step::Look, Step::Bar, Step::Colors, Step::Apps, Step::Tips] }
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::How => "Welcome to AetherRS",
            Step::Look => "Choose a style",
            Step::Bar => "Your taskbar",
            Step::Colors => "Colors and background",
            Step::Apps => "Apps for this PC",
            Step::Tips => "Good to know",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Step::How => "How much of Windows shall it replace? You can change this at any time",
            Step::Look => "Point at one to see it. Everything can be changed later",
            Step::Bar => "The picture shows how it will look",
            Step::Colors => "Light or dark, the color of buttons, and your picture",
            Step::Apps => "Take what you need. Nothing is installed by itself",
            Step::Tips => "The guide in Settings has more, and F1 helps in every app of AetherRS",
        }
    }

    /// With the small desktop above the rows?
    pub fn staged(self, apps_only: bool) -> bool {
        !apps_only && matches!(self, Step::Look | Step::Bar | Step::Colors)
    }

    fn rows(self, apps_only: bool) -> Rows {
        match self {
            Step::How => &[("home", "How AetherRS runs"), ("appearance", "language"), ("home", "Start with Windows")],
            Step::Look => &[("themes", "*"), ("themes", "Open a theme file")],
            Step::Bar => &[("dock", "mode"), ("dock", "barpos"), ("dock", "barsize"), ("dock", "barhide"), ("dock", "iconsleft"), ("dock", "baralign")],
            Step::Colors if apps_only => &[("appearance", "theme"), ("appearance", "accent")],
            Step::Colors => &[
                ("appearance", "theme"),
                ("appearance", "daynight"),
                ("appearance", "accent"),
                ("notch", "notch"),
                ("widgets", "widgets"),
                ("background", "Pictures"),
                ("background", "Add pictures"),
            ],
            Step::Apps => &[(PAGE, "*")],
            Step::Tips if apps_only => &[("guide", "Go back to Windows"), ("guide", "Start over with the settings")],
            Step::Tips => &[
                ("guide", "Open an app or a file"),
                ("guide", "Calendar and notifications"),
                ("guide", "The notch at the top"),
                ("guide", "Go back to Windows"),
            ],
        }
    }

    /// Page and row of everything this step shows.
    pub fn entries(self, apps_only: bool, pages: &[Page]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (id, what) in self.rows(apps_only) {
            let Some(p) = pages.iter().position(|p| p.id == *id) else { continue };
            for (i, it) in pages[p].items.iter().enumerate() {
                let wanted = match *what {
                    // All looks, but not the one from before: "Undo everything" is there for that.
                    "*" if *id == "themes" => matches!(it.kind, crate::aether_settings::model::kinds::Kind::Action(Act::ApplyTheme(_))) && it.title != super::themes::PREVIOUS,
                    "*" => true,
                    w => it.title == w || !it.key.is_empty() && it.key == w,
                };
                if wanted {
                    out.push((p, i));
                    if *what != "*" {
                        break;
                    }
                }
            }
        }
        out
    }
}

/// Rows of the page itself: the apps.
pub fn setup_items() -> Vec<Item> {
    let mut v = vec![
        act(Act::OldApps, "Bring the apps of my old PC", "Back up settings on the old PC writes a file with your apps, settings, and themes. Open it here").i('\u{E8B7}').g("From another PC"),
        act(Act::OpenDevicesDrivers, "Missing drivers", "Look for devices of this PC that don't work yet").i('\u{E772}').g("This PC"),
    ];
    let offer = |i: usize, name: &str, group: &'static str| act(Act::GetApp(i), keep(name), "").i('\u{ECAA}').g(group);
    v.extend(bundle::old_names().iter().enumerate().map(|(n, name)| offer(bundle::OFFERS.len() + n, name, "From your old PC")));
    v.extend(bundle::OFFERS.iter().enumerate().map(|(i, o)| offer(i, o.name, o.group)));
    v
}

/// How everything was when the page was opened.
pub struct Before {
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    mode: usize,
    picture: Option<String>,
}

impl Before {
    pub fn now(store: &Store) -> Self {
        let files = ["settings.ini", "widgets.ini"].map(|n| install_dir().join(n)).map(|p| (p.clone(), std::fs::read(p).ok())).into();
        Self { files, mode: crate::aether_settings::model::modules::smart_preset_state(store), picture: super::win_bg::current_picture() }
    }

    /// Everything as it was, except apps that were installed.
    pub fn bring_back(&self, store: &Store) -> bool {
        if crate::aether_settings::model::modules::smart_preset_state(store) != self.mode {
            crate::aether_settings::model::modules::apply_smart_preset(store, self.mode);
        }
        let mut ok = true;
        for (p, was) in &self.files {
            ok &= match was {
                Some(b) => {
                    let new = p.with_extension("ini.new");
                    std::fs::write(&new, b).and_then(|()| std::fs::rename(&new, p)).is_ok()
                }
                None => !p.exists() || std::fs::remove_file(p).is_ok(),
            };
        }
        store.clear_cache();
        if let Some(p) = self.picture.as_deref().filter(|p| super::win_bg::current_picture().as_deref() != Some(*p)) {
            super::win_bg::use_picture(p);
        }
        notify_shell();
        ok
    }
}

/// Opens the page once after the first installation. Called when the desktop starts, or the helper of "Apps only".
pub fn open_if_new() {
    if crate::reg::our_dword(PENDING) == 0 {
        return;
    }
    let wait = || {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        std::thread::sleep(std::time::Duration::from_secs(4));
        // The installer still says that it is done; its button opens the page too.
        // SAFETY: only looks for a window by its class.
        while unsafe { FindWindowW(w!("AetherRSSetup"), PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null()) {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        if crate::reg::our_dword(PENDING) != 0 {
            let _ = std::process::Command::new(install_dir().join("aethersettings.exe")).arg("--page=setup").spawn();
        }
    };
    let _ = std::thread::Builder::new().name("first-setup".into()).stack_size(128 * 1024).spawn(wait);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_finds_its_rows() {
        let pages = super::super::pages();
        for only in [false, true] {
            for s in Step::all(only).iter().filter(|s| **s != Step::Look) {
                assert!(s.entries(only, &pages).len() >= s.rows(only).len(), "{s:?}");
            }
        }
    }
}
