//! What a page of Settings shows at first. Most people need a handful of rows; the others stand behind "More settings"
//! at the end of the page and are always found by the search. A row that was not placed here lands behind "More
//! settings" on pages with `Only`, and in front on pages with `Except`. Nothing is ever taken away.

use super::schema::{act, t, Act, Item, Kind, Page};

enum Show {
    /// Titles of the rows shown at first.
    Only(&'static [&'static str]),
    /// Titles of the rows that wait.
    Except(&'static [&'static str]),
}
use Show::{Except, Only};

const RULES: &[(&str, Show)] = &[
    ("appearance", Only(&[
        "Theme", "Language", "Change by day and night", "Day starts at", "Night starts at", "What changes", "Theme for the day", "Theme for the night", "Accent color",
        "Rounded corners", "Animations", "Fonts", "Lock screen", "Notification sounds",
    ])),
    ("background", Only(&["Background", "Show", "Pictures", "Add pictures", "Picture fit", "Solid color", "Slideshow folder", "Live wallpaper", "What it shows", "Videos", "Add videos", "Pause", "Next video", "Change the video every", "Performance mode", "Pause automatically"])),
    ("themes", Except(&[
        "Colors and effects", "Shape of the taskbar", "Colors of the taskbar", "Ask before the taskbar changes its shape", "Notch, notifications, and volume", "Widgets and window gaps", "Background", "Icons and pointers", "Include my wallpaper", "Themes folder",
    ])),
    ("dock", Only(&["Arrange the taskbar", "Style", "Position", "Hide the taskbar", "Thickness", "Color", "Custom color", "Opacity"])),
    ("notch", Only(&["Edit Notch / Island", "Live preview on screen", "Notch", "Volume, brightness, and battery", "How volume and brightness look", "Open from the top edge", "Size", "Shape", "Show media by itself", "Show notifications", "How notifications look", "Notification sounds", "Notification volume", "Sound theme", "Play preview", "Stop preview", "Do not disturb at certain times", "From", "Until", "Show downloads"])),
    ("widgets", Only(&["Desktop widgets", "Windows built-in widgets", "Add and arrange widgets", "Weather city", "Photo folder", "Productivity", "Power user", "Default"])),
    ("windows", Only(&[
        "Snap windows at the edges", "Arrange windows automatically", "How they are arranged", "Space between windows",
        "Workspaces & virtual desktops", "Alt+Tab & task switching", "Windows multitasking settings",
        "Open my apps again after signing in",
    ])),
    ("files", Except(&["Use when choosing files", "Open folders from other apps", "Opacity", "Item check boxes", "Built-in terminal"])),
    ("performance", Except(&[
        "Strength", "The button of a controller opens Game Bar", "Game Bar may record", "Undo optimizing", "Save processor power", "Free memory first", "Save graphics power", "Check every",
    ])),
    ("system", Except(&["Open Windows apps", "Settings open in AetherRS", "AetherRS folder", "Log file"])),
    ("input", Only(&[
        "Pointer speed", "Swap the mouse buttons", "Time for a double click", "Lines per step of the wheel", "Show the pointer when I press Ctrl", "Clipboard history of Windows",
        "Touchpad in Windows", "Typing in Windows",
    ])),
];

/// Which rows of a page wait behind "More settings". Empty = the page is short enough as it is. `usable`: the setting a
/// row depends on is on.
pub fn waiting(pg: &Page, usable: impl Fn(&Item) -> bool) -> Vec<usize> {
    let Some((_, rule)) = RULES.iter().find(|r| r.0 == pg.id) else { return Vec::new() };
    let first = |it: &Item| {
        // What the user made or installed is never hidden.
        if matches!(it.kind, Kind::Action(Act::ApplyTheme(_) | Act::RuleRemove(_) | Act::WindowsAppRemove(_) | Act::NeverSlowRemove(_) | Act::UpdInfo | Act::Tell)) {
            return true;
        }
        match rule {
            Only(l) => l.contains(&it.title),
            Except(l) => !l.contains(&it.title),
        }
    };
    if pg.items.iter().filter(|i| !first(i)).count() <= 2 {
        return Vec::new();
    }
    // A row that would do nothing now comes to the front as soon as it does.
    (0..pg.items.len()).filter(|&i| !first(&pg.items[i]) || !usable(&pg.items[i])).collect()
}

/// `[shell] advanced`: everything is shown at once, on every page.
pub fn everything() -> Item {
    t("shell", "advanced", "Always show all settings", "For those who like to set everything themselves. Otherwise they are under More settings on each page", false)
        .i('\u{E713}')
}

/// Settings > Guide: how things are done, and the way to them.
pub fn guide_items() -> Vec<Item> {
    let page = |id: &'static str, title: &'static str, how: &'static str| act(Act::OpenPage(id), title, how);
    let tell = |title: &'static str, how: &'static str| act(Act::Tell, title, how);
    let mut v = vec![
        tell("Open an app or a file", "Press the Windows key and type its name").i('\u{E721}').g("Every day"),
        tell("Switch between windows", "Alt+Tab goes to the next one, Win+Tab shows all of them").i('\u{E7C4}').g("Every day"),
        page("network", "Wi-Fi, sound, and battery", "Click them on the taskbar, or open the network page here").i('\u{E701}').g("Every day"),
        tell("Calendar and notifications", "Click the clock on the taskbar").i('\u{E787}').g("Every day"),
        page("notch", "The notch at the top", "It shows music, downloads, and messages. Hold the mouse at the very top in the middle, or press Win+Alt+N").i('\u{E8BD}').g("Every day"),
        page("themes", "Change the whole look", "Choose a theme. Previous look brings yours back").i('\u{E771}').g("Make it yours"),
        page("workspaces", "A desktop for work, one for games", "Each workspace keeps its look, widgets, and apps. Change it with a right-click on the taskbar").i('\u{E7C4}').g("Make it yours"),
        page("background", "Change the picture on the desktop", "Your own picture, a slideshow, or something that moves").i('\u{E91B}').g("Make it yours"),
        page("dock", "Choose the shape of the taskbar", "Classic fills the whole edge, a dock is as long as your apps, Segmented has a group for each thing").i('\u{E90E}').g("Make it yours"),
        act(Act::ArrangeTaskbar, "Move things on the taskbar", "Drag them along it or off it, then choose Done. Undo takes the last step back").i('\u{E70F}').g("Make it yours"),
        act(Act::EditDesktopWidgets, "Put widgets on the desktop", "A clock, the weather, notes, and more. Drag them where you like").i('\u{E80A}').g("Make it yours"),
        tell("An app does not open", "Right-click it on the taskbar and choose Open with the Windows desktop").i('\u{E7BA}').g("If something goes wrong"),
        act(Act::SwitchToWindows, "Go back to Windows", "For now or from now on. Your open programs stay open").i('\u{E7F4}').g("If something goes wrong"),
        tell("Nothing reacts any more", "Press Ctrl+Alt+Shift+Backspace. The Windows desktop comes back until you sign in again").i('\u{E765}').g("If something goes wrong"),
        page("home", "Start over with the settings", "Reset this page is at the end of each page. Back up settings on Home keeps yours first").i('\u{E72C}').g("If something goes wrong"),
    ];
    // Where these are in the list: with the questions, not at its end.
    let more = [
        act(Act::OpenPage("setup"), "Set up everything once more", "The steps from the beginning. What you have stays until you choose something else").i('\u{E771}').g("Make it yours"),
        page("home", "Three ways to use AetherRS", "Instead of the Windows desktop, beside it, or only its apps").i('\u{E737}').g("Make it yours"),
        page("printers", "Add a printer or a driver", "Printers & devices finds them. Drivers only come from Windows or their maker").i('\u{E749}').g("Every day"),
    ];
    for it in more {
        let at = v.iter().rposition(|i| i.group == it.group).map_or(v.len(), |i| i + 1);
        v.insert(at, it);
    }
    v.extend(crate::guide::ALL.iter().enumerate().map(|(i, g)| act(Act::ShowGuide(i), g.name, g.what).i(g.icon).g("Every app")));
    v
}
