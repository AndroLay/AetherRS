//! The guide in Settings: how things are done, and the way to them.

use crate::aether_settings::model::kinds::{act, Act, Item};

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
    v.extend(aether_shell_core::guide::ALL.iter().enumerate().map(|(i, g)| act(Act::ShowGuide(i), g.name, g.what).i(g.icon).g("Every app")));
    v
}
