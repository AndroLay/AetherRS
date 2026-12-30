//! Setting up a new PC: apps people often want, and the apps of the old PC. Everything is installed by the Windows
//! Package Manager from its own catalog; the queue, the downloads, and pausing are those of the app updates. Nothing
//! is chosen beforehand, nobody pays to be listed, and an app is only offered when the catalog has it.

use std::sync::Mutex;

use crate::updates::kinds::{Step, Work};
use crate::updates::state::with;
use super::{apps, fetch};
use super::fetch::Stop;
use crate::updates::kinds;

/// One app of the list. `known`: how its name begins among the installed programs.
pub struct Offer {
    pub group: &'static str,
    pub name: &'static str,
    pub id: &'static str,
    known: &'static str,
    pub license: &'static str,
    /// Page with the terms of its maker.
    pub terms: &'static str,
}

const fn o(group: &'static str, name: &'static str, id: &'static str, known: &'static str, license: &'static str, terms: &'static str) -> Offer {
    Offer { group, name, id, known, license, terms }
}

const DAILY: &str = "Every day";
const WORK: &str = "School and office";
const PLAY: &str = "Games";
const MAKE: &str = "Design and video";

/// Ids, names, and terms as the catalog has them.
pub const OFFERS: &[Offer] = &[
    o(DAILY, "Mozilla Firefox", "Mozilla.Firefox", "mozilla firefox", "MPL-2.0", "https://www.mozilla.org/MPL/2.0"),
    o(DAILY, "Google Chrome", "Google.Chrome", "google chrome", "Freeware", "https://www.google.com/chrome/terms/"),
    o(DAILY, "Brave", "Brave.Brave", "brave", "MPL-2.0", "https://brave.com/terms-of-use"),
    o(DAILY, "VLC media player", "VideoLAN.VLC", "vlc media player", "GPL-2.0", "https://code.videolan.org/videolan/vlc/-/blob/HEAD/COPYING"),
    o(DAILY, "7-Zip", "7zip.7zip", "7-zip", "LGPL-2.1", "https://7-zip.org/license.txt"),
    o(DAILY, "Telegram Desktop", "Telegram.TelegramDesktop", "telegram", "GPL-3.0", "https://raw.githubusercontent.com/telegramdesktop/tdesktop/master/LICENSE"),
    o(DAILY, "Discord", "Discord.Discord", "discord", "Proprietary", "https://discord.com/terms"),
    o(DAILY, "Spotify", "Spotify.Spotify", "spotify", "Proprietary", "https://www.spotify.com/legal/end-user-agreement/"),
    o(DAILY, "Google Drive", "Google.GoogleDrive", "google drive", "Proprietary", "https://www.google.com/drive/terms-of-service/"),
    o(DAILY, "Bitwarden", "Bitwarden.Bitwarden", "bitwarden", "GPL-3.0", "https://github.com/bitwarden/clients/blob/HEAD/LICENSE.txt"),
    o(WORK, "LibreOffice", "TheDocumentFoundation.LibreOffice", "libreoffice", "MPL-2.0", "https://www.libreoffice.org/licenses/"),
    o(WORK, "ONLYOFFICE Desktop Editors", "ONLYOFFICE.DesktopEditors", "onlyoffice", "AGPL-3.0", "https://github.com/ONLYOFFICE/DesktopEditors/blob/HEAD/LICENSE"),
    o(WORK, "Adobe Acrobat Reader", "Adobe.Acrobat.Reader.64-bit", "adobe acrobat", "Proprietary", "https://www.adobe.com/legal/terms.html"),
    o(WORK, "Zoom Workplace", "Zoom.Zoom", "zoom", "Proprietary", "https://explore.zoom.us/en/terms/"),
    o(WORK, "Microsoft Teams", "Microsoft.Teams", "microsoft teams", "Proprietary", "https://www.microsoft.com/legal/terms-of-use"),
    o(WORK, "Notion", "Notion.Notion", "notion", "Proprietary", "https://www.notion.so/Terms-Conditions-4e1c5dd3e3de45dfa4a8ed60f1a43da0"),
    o(WORK, "Obsidian", "Obsidian.Obsidian", "obsidian", "Proprietary", "https://obsidian.md/terms"),
    o(WORK, "Zotero", "DigitalScholar.Zotero", "zotero", "AGPL-3.0", "https://www.zotero.org/support/licensing"),
    o(WORK, "Anki", "Anki.Anki", "anki", "AGPL-3.0", "https://github.com/ankitects/anki/blob/HEAD/LICENSE"),
    o(WORK, "GeoGebra Classic", "GeoGebra.Classic", "geogebra", "Proprietary", "https://www.geogebra.org/license"),
    o(PLAY, "Steam", "Valve.Steam", "steam", "Proprietary", "https://store.steampowered.com/subscriber_agreement/"),
    o(PLAY, "Epic Games Launcher", "EpicGames.EpicGamesLauncher", "epic games launcher", "Proprietary", "https://epicgames.com/eula"),
    o(PLAY, "GOG Galaxy", "GOG.Galaxy", "gog galaxy", "Proprietary", "https://www.gog.com/galaxy"),
    o(PLAY, "Playnite", "Playnite.Playnite", "playnite", "MIT", "https://github.com/JosefNemec/Playnite/blob/HEAD/LICENSE.md"),
    o(MAKE, "GIMP", "GIMP.GIMP", "gimp", "GPL-3.0", "https://www.gimp.org/about/COPYING"),
    o(MAKE, "Inkscape", "Inkscape.Inkscape", "inkscape", "GPL-2.0", "https://inkscape.org/about/license/"),
    o(MAKE, "Krita", "KDE.Krita", "krita", "GPL-3.0", "https://krita.org/en/about/license/"),
    o(MAKE, "Blender", "BlenderFoundation.Blender", "blender", "GPL-3.0", "https://www.blender.org/about/license/"),
    o(MAKE, "Kdenlive", "KDE.Kdenlive", "kdenlive", "GPL-3.0", "https://invent.kde.org/multimedia/kdenlive/-/blob/HEAD/COPYING"),
    o(MAKE, "Audacity", "Audacity.Audacity", "audacity", "GPL-3.0", "https://github.com/audacity/audacity/blob/HEAD/LICENSE.txt"),
    o(MAKE, "HandBrake", "HandBrake.HandBrake", "handbrake", "GPL-2.0", "https://github.com/HandBrake/HandBrake/blob/HEAD/LICENSE"),
    o(MAKE, "OBS Studio", "OBSProject.OBSStudio", "obs studio", "GPL-2.0", "https://github.com/obsproject/obs-studio/blob/HEAD/COPYING"),
    o(MAKE, "Figma", "Figma.Figma", "figma", "Proprietary", "https://www.figma.com/tos/"),
    o(MAKE, "Canva", "Canva.Canva", "canva", "Proprietary", "https://www.canva.com/policies/terms-of-use/"),
];

/// Apps of the old PC that are not in `OFFERS`: id and name. They stay while Settings is open.
static OLD: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
const MOST: usize = 400;

fn old<R>(f: impl FnOnce(&mut Vec<(String, String)>) -> R) -> R {
    f(&mut OLD.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn old_names() -> Vec<String> {
    old(|v| v.iter().map(|a| a.1.clone()).collect())
}

/// Id and name of row `i`: first the offers, then the apps of the old PC.
pub fn at(i: usize) -> Option<(String, String)> {
    match OFFERS.get(i) {
        Some(o) => Some((o.id.into(), o.name.into())),
        None => old(|v| v.get(i - OFFERS.len()).cloned()),
    }
}

fn is_here(i: usize) -> bool {
    match OFFERS.get(i) {
        Some(o) => super::installed::has(o.known),
        None => at(i).is_some_and(|a| super::installed::has(&a.1)),
    }
}

/// On this PC already, or installed a moment ago.
pub fn done(i: usize) -> bool {
    at(i).is_some_and(|a| match with(|s| s.step(&a.0).cloned()) {
        Some(Step::Done { .. }) => true,
        Some(_) => false,
        None => is_here(i),
    })
}

/// Text under the name.
pub fn text(i: usize) -> String {
    let Some((id, _)) = at(i) else { return String::new() };
    match with(|s| s.step(&id).cloned()) {
        Some(Step::Working(w)) => w.text,
        Some(Step::Paused(p)) => crate::updates::texts::paused_text(p),
        Some(Step::Done { restart: true }) => "Installed. Restart the PC to finish.".into(),
        Some(Step::Done { .. }) => "Installed".into(),
        Some(Step::Failed(e)) => e,
        None if is_here(i) => "On this PC already".into(),
        None => OFFERS.get(i).map_or_else(|| "Was on your old PC".into(), |o| if o.license == "Proprietary" { "Free to install. The terms of its maker apply".into() } else { format!("License: {}", o.license) }),
    }
}

/// Install these, one after the other. Those in work or already here are left out.
pub fn get(rows: &[usize]) {
    let list: Vec<String> = rows.iter().filter(|i| !done(**i)).filter_map(|i| at(*i)).map(|a| a.0).collect();
    let list: Vec<String> = with(|s| {
        let new: Vec<String> = list.into_iter().filter(|id| !matches!(s.step(id), Some(Step::Working(_)))).collect();
        for id in &new {
            let part = if let Some(Step::Paused(p)) = s.step(id) { *p } else { None };
            s.set_step(id, Step::Working(Work { can_pause: true, part, ..Work::from("Waiting\u{2026}") }));
        }
        new
    });
    if list.is_empty() {
        return;
    }
    crate::updates::state::tell();
    crate::updates::state::worker("app-install", move || {
        // A second request waits for the first.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        for id in &list {
            if with(|s| s.begin(id)) {
                let out = one(id);
                if let Err(e) = &out {
                    crate::log::log(&format!("app install: {id}: {e}"));
                }
                with(|s| s.finish(id, &out));
                crate::updates::state::tell();
            }
        }
        super::installed::look();
    });
}

fn one(id: &str) -> kinds::Outcome {
    let say = |w: Work| {
        if with(|s| s.progress(id, w)) {
            crate::updates::state::tell();
        }
    };
    let wish = || with(|s| s.wish(id));
    let store = apps::is_store_id(id);
    if !store {
        say(Work { can_pause: true, ..Work::from("Preparing\u{2026}") });
        let Some(version) = fetch::newest(id) else {
            return Err("It could not be found. Check your internet connection.".into());
        };
        let mut part = |have: u64, all: u64, speed: f64| {
            let p = if all == 0 { 0 } else { (have as f64 / all as f64 * 1000.0) as u16 };
            say(Work { text: crate::updates::texts::speed_text(p, all, speed), part: Some(p), can_pause: true });
        };
        match fetch::get(id, &version, "", &wish, &mut part) {
            fetch::Got::Stopped(s) => return Ok(kinds::End::Stopped(s)),
            fetch::Got::Leave(why) => crate::log::log(&format!("app install: {id} is left to the package manager: {why}")),
            fetch::Got::Ready => {}
        }
    }
    let _one = apps::INSTALLS.lock().unwrap_or_else(|e| e.into_inner());
    // From here on it can't be stopped any more: half an installation would be worse.
    if let Some(s) = wish() {
        return Ok(kinds::End::Stopped(s));
    }
    say(Work::from("Installing\u{2026}"));
    let Some(code) = fetch::install(id, store) else {
        return Err("The Windows Package Manager isn't available. Update \"App Installer\" in the Microsoft Store.".into());
    };
    result(code)
}

/// What the end of `winget install` means.
fn result(code: u32) -> kinds::Outcome {
    Err(match code {
        // Also when it was here already.
        0 | 0x8A15_010D | 0x8A15_0061 | 0x8A15_002B => return Ok(kinds::End::Done { restart: false }),
        0x8A15_0109 => return Ok(kinds::End::Done { restart: true }),
        0x8A15_010C | 0x8007_04C7 => return Ok(kinds::End::Stopped(Stop::Cancel)),
        0x8A15_0101 | 0x8A15_0103 => "The app is open. Close it and try again.".into(),
        0x8A15_0102 => "Another installation is running. Try again when it is done.".into(),
        0x8A15_0105 => "There is not enough room on the disk.".into(),
        0x8A15_0107 | 0x8A15_0008 => "The download failed. Check your internet connection.".into(),
        0x8A15_010A => "Restart the PC first, then try again.".into(),
        0x8A15_010F => "Blocked by a rule on this PC".into(),
        0x8A15_0010 => "It doesn't work on this PC.".into(),
        0x8A15_0006 => "Its installer failed. Try again, or get it from the page of its maker.".into(),
        c => format!("It could not be installed (0x{c:08X})"),
    })
}

// ---------------------------------------------------------------- the list of apps in a backup

/// The apps of this PC the catalog knows, as lines of a backup: id, tab, name.
pub fn written() -> Option<String> {
    let v = apps::known().ok().filter(|v| !v.is_empty())?;
    Some(v.iter().filter(|a| !a.0.starts_with("AetherRS")).map(|(i, n)| format!("{i}\t{}\n", n.replace(['\t', '\r', '\n'], " "))).collect())
}

/// The other way round. The file may come from anywhere: only ids that can be ids are taken.
fn parse(text: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for l in text.lines().take(MOST) {
        let Some((id, name)) = l.split_once('\t') else { continue };
        let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
        if fetch::plain(id) && !name.trim().is_empty() && !v.iter().any(|a| a.0.eq_ignore_ascii_case(id)) {
            v.push((id.into(), name.trim().into()));
        }
    }
    v
}

/// Shows the apps of the old PC. Rows of those that are not here yet.
pub fn take_over(text: &str) -> Vec<usize> {
    let list = parse(text);
    let rest: Vec<_> = list.iter().filter(|a| !OFFERS.iter().any(|o| o.id.eq_ignore_ascii_case(&a.0))).cloned().collect();
    old(|v| *v = rest);
    let n = OFFERS.len() + old(|v| v.len());
    (0..n).filter(|&i| at(i).is_some_and(|a| list.iter().any(|l| l.0.eq_ignore_ascii_case(&a.0))) && !done(i)).collect()
}

/// Something a worker wants to say in the window: the text, and whether it is good news.
static SAID: Mutex<Option<(String, bool)>> = Mutex::new(None);

pub fn said() -> Option<(String, bool)> {
    SAID.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Does `work` beside the window and shows what it says.
pub fn beside(work: impl FnOnce() -> (String, bool) + Send + 'static) {
    crate::updates::state::worker("beside", move || {
        let s = work();
        *SAID.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_from_a_stranger_is_only_a_list() {
        let v = parse("Mozilla.Firefox\tFirefox\n--help\tBad\nA B\tBad\nx.y\t\nMozilla.firefox\tTwice\nno tab\n");
        assert_eq!(v, [("Mozilla.Firefox".to_string(), "Firefox".to_string())]);
    }

    #[test]
    fn every_offer_has_what_its_question_needs() {
        for o in OFFERS {
            assert!(fetch::plain(o.id) && o.terms.starts_with("https://") && !o.license.is_empty(), "{}", o.id);
            assert_eq!(o.known, o.known.to_lowercase());
            assert_eq!(OFFERS.iter().filter(|x| x.id == o.id).count(), 1);
        }
    }

    #[test]
    fn a_no_to_windows_is_no_failure() {
        assert_eq!(result(0x8A15_010C), Ok(kinds::End::Stopped(Stop::Cancel)));
        assert!(result(0x8A15_0107).is_err() && result(5).is_err());
        assert_eq!(result(0), Ok(kinds::End::Done { restart: false }));
    }
}
