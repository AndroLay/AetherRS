//! Bluetooth, printers, mouse and keyboard, USB.

use crate::aether_settings::model::kinds::{act, Act, Item, choice, item, Kind, live, LiveSwitch, Page, pc, win, win_t};
use crate::aether_settings::model::quick::PcSwitch;

pub(crate) fn page_devices_usb() -> Page {
    Page {
        id: "devices_usb",
        icon: '\u{E88E}',
        tint: (46, 146, 212),
        section: 1,
        title: "Mobile devices, AutoPlay & USB",
        subtitle: "NectarLink phone companion, removable media AutoPlay, and USB error notifications",
        items: vec![
            pc(PcSwitch::AutoPlay, "Use AutoPlay for all media and devices", "Choose whether Windows automatically prompts when drives or media are inserted").i('\u{E88E}').g("AutoPlay"),
            pc(PcSwitch::UsbNotify, "Connection notifications (USB)", "Notify me if there are issues connecting to USB devices").i('\u{E88E}').g("USB"),
            act(Act::LaunchTarget("devmgmt.msc"), "USB controllers & hardware devices", "Inspect connected USB hubs and drivers in Device Manager").i('\u{E964}').g("USB"),
            act(Act::LaunchTarget("ms-settings:mobile-devices"), "Phone Link & mobile devices", "Pair Android or iOS devices with Windows mobile services").i('\u{E8EA}').g("Mobile devices"),
        ],
    }
}

pub(crate) fn page_input() -> Page {
    input_page(crate::aether_settings::model::touchpad::there())
}

/// The page on a PC with or without a touchpad.
pub(super) fn input_page(touchpad: bool) -> Page {
    Page {
        id: "input",
        icon: '\u{E962}',
        tint: (120, 110, 210),
        section: 3,
        title: "Mouse & keyboard",
        subtitle: "Pointer, wheel, keys, and clipboard",
        items: with_touchpad(touchpad, vec![
            win("mousespeed", "Pointer speed", "", Kind::Slider { def: 10, min: 1, max: 20, unit: "" }).i('\u{E962}').g("Mouse"),
            win_t("precision", "Pointer precision", "Fast movements go farther than slow ones", true).i('\u{E962}').g("Mouse"),
            win_t("swapbuttons", "Swap the mouse buttons", "For the left hand", false).i('\u{E962}').g("Mouse"),
            win_t("reversescroll", "Natural scroll direction", "Touchpad scrolls content with your fingers (mouse wheel uses Windows device settings)", true).i('\u{EFA5}').g("Mouse"),
            win("doubleclick", "Time for a double click", "Longer is easier", Kind::Slider { def: 500, min: 200, max: 900, unit: " ms" }).i('\u{E8B0}').g("Mouse"),
            win("wheellines", "Lines per step of the wheel", "", Kind::Slider { def: 3, min: 1, max: 30, unit: "" }).i('\u{EC8F}').g("Wheel"),
            win("wheelchars", "Characters when scrolling sideways", "", Kind::Slider { def: 3, min: 1, max: 30, unit: "" }).i('\u{EC8F}').g("Wheel"),
            win_t("wheelhover", "Scroll the window under the pointer", "Without clicking it first", true).i('\u{EC8F}').g("Wheel"),
            win_t("focusmouse", "The window under the pointer becomes active", "Without clicking, as in many Linux desktops", false).i('\u{E737}').g("Pointer and windows"),
            win_t("focusraise", "And comes to the front", "", false).i('\u{E737}').g("Pointer and windows").req("win", "focusmouse", "1", "0"),
            win("focusdelay", "After", "", Kind::Slider { def: 0, min: 0, max: 1000, unit: " ms" }).i('\u{E916}').g("Pointer and windows").req("win", "focusmouse", "1", "0"),
            win_t("snapdefault", "Jump to the button that Enter would press", "When a question appears", false).i('\u{E8B0}').g("Pointer and windows"),
            win_t("trails", "Pointer trail", "", false).i('\u{E8B0}').g("Finding the pointer"),
            win_t("sonar", "Show the pointer when I press Ctrl", "", false).i('\u{E8B0}').g("Finding the pointer"),
            win_t("hidetyping", "Hide the pointer while typing", "", true).i('\u{E8B0}').g("Finding the pointer"),
            win("keydelay", "Wait before a key repeats", "0 is short, 3 is long", Kind::Slider { def: 1, min: 0, max: 3, unit: "" }).i('\u{E765}').g("Keyboard"),
            win("keyspeed", "How fast it repeats", "", Kind::Slider { def: 31, min: 0, max: 31, unit: "" }).i('\u{E765}').g("Keyboard"),
            win_t("keycues", "Always underline the keys of menus", "", false).i('\u{E765}').g("Keyboard"),
            win("caretwidth", "Width of the text cursor", "", Kind::Slider { def: 1, min: 1, max: 20, unit: " px" }).i('\u{E8AC}').g("Text cursor"),
            win("caretblink", "How fast it blinks", "At 0 it does not blink", Kind::Slider { def: 530, min: 0, max: 1200, unit: " ms" }).i('\u{E8AC}').g("Text cursor"),
            win_t("clipboard", "Clipboard history of Windows", "Win+V shows what you copied before", false).i('\u{E77F}').g("Clipboard"),
            win_t("autocorrect", "Autocorrect misspelled words", "Fix spelling mistakes automatically while typing", true).i('\u{E8C1}').g("Typing"),
            win_t("spellhighlight", "Highlight misspelled words", "Underline spelling mistakes in text boxes", true).i('\u{E8C1}').g("Typing"),
            win_t("textsuggest", "Show text suggestions for physical keyboard", "Predict words while typing on a hardware keyboard", false).i('\u{E765}').g("Typing"),
            win_t("printscrnsnip", "Use Print Screen key for screen capture", "Pressing PrtScn opens screen snipping", true).i('\u{E722}').g("Keyboard"),
            act(Act::LaunchTarget("ms-settings:devices-touchpad"), "Touchpad in Windows", "Gestures with three and four fingers").i('\u{EFA5}').g("More"),
            act(Act::LaunchTarget("ms-settings:typing"), "Typing in Windows", "Corrections, suggestions, and languages of the keyboard").i('\u{E765}').g("More"),
        ]),
    }
}

/// The rows of the touchpad go before the last group, on a PC that has one.
fn with_touchpad(there: bool, mut items: Vec<Item>) -> Vec<Item> {
    const TOUCH: &[(&str, &str)] = &[("0", "Most sensitive"), ("1", "High"), ("2", "Medium"), ("3", "Low"), ("4", "Least sensitive")];
    if !there {
        return items;
    }
    let rows = [
        win("padspeed", "Speed of the pointer on the touchpad", "", Kind::Slider { def: 10, min: 1, max: 20, unit: "" }),
        win("padtouch", "Sensitivity", "Lower helps when your hand moves the pointer while you type", Kind::Choice { def: "2", opts: TOUCH }),
        win_t("padtap", "Tap with one finger to click", "", true),
        win_t("padtwo", "Tap with two fingers to right-click", "", true),
        win_t("paddrag", "Tap twice and drag to select", "", true),
        win_t("padcorner", "Press the lower right corner to right-click", "", true),
        win_t("padscroll", "Scroll with two fingers", "", true),
        win_t("padzoom", "Pinch to zoom", "", true),
        win_t("padmouse", "Keep the touchpad on when a mouse is connected", "", true),
    ];
    let at = items.iter().position(|i| i.group == "More").unwrap_or(items.len());
    items.splice(at..at, rows.map(|r| r.i('\u{EFA5}').g("Touchpad")));
    items
}

pub(crate) fn page_net_bluetooth() -> Page {
    Page {
        id: "net_bluetooth",
        icon: '\u{E702}',
        tint: (38, 128, 224),
        section: 3,
        title: "Bluetooth",
        subtitle: "Pair and manage headphones, wireless controllers, mice, and phones",
        items: vec![
            live(LiveSwitch::Bluetooth, "Bluetooth", "Turn Bluetooth radio on or off").i('\u{E702}').g("Bluetooth"),
            item("", "", "Bluetooth devices", "Pair, connect, disconnect, or remove devices", Kind::BtList).i('\u{E772}').g("Devices"),
            act(Act::LaunchTarget("ms-settings:bluetooth"), "More Bluetooth properties", "Device properties, Swift Pair, and advanced Bluetooth settings").i('\u{E702}').g("Advanced"),
        ],
    }
}

pub(crate) fn page_printers() -> Page {
    Page {
        id: "printers",
        icon: '\u{E749}',
        tint: (38, 132, 198),
        section: 3,
        title: "Printers & devices",
        subtitle: "Printers, mini printers, 3D printers, and installed drivers",
        items: vec![
            item("", "", "Installed printers", "Click a printer to set default, print a test page, pause, clear queue, or change paper", Kind::PrinterList)
                .i('\u{E749}')
                .g("Printers"),
            act(Act::AddPrinterScan, "Add printer", "Search USB, Wi-Fi, Bluetooth, and 3D printers in one list")
                .i('\u{E710}')
                .g("Add a printer"),
            item("", "", "Found printers & devices", "Network printers are never added until you click Add", Kind::PrinterFoundList)
                .i('\u{E721}')
                .g("Add a printer"),
            act(Act::AddPrinterIp, "Add printer by IP address", "Connect a Wi-Fi or office printer when it does not show up automatically")
                .i('\u{E774}')
                .g("Add a printer"),
            act(Act::WindowsAddPrinter, "Windows Add Printer wizard", "Use Windows' own setup for shared or vendor-specific printers")
                .i('\u{E8A7}')
                .g("Add a printer"),
            act(Act::AddMiniPaper("58mm"), "Add 58 mm receipt paper", "Register a zero-margin 58 mm paper size on the default printer")
                .i('\u{E8C7}')
                .g("Mini & label printers"),
            act(Act::AddMiniPaper("80mm"), "Add 80 mm receipt paper", "Register a zero-margin 80 mm paper size on the default printer")
                .i('\u{E8C7}')
                .g("Mini & label printers"),
            act(Act::AddMiniPaper("label100"), "Add 100×150 mm label paper", "Register a zero-margin shipping label size on the default printer")
                .i('\u{E8EC}')
                .g("Mini & label printers"),
            act(Act::AddMiniPaper("photo4x6"), "Add 4×6 in photo paper", "Register a zero-margin pocket photo size on the default printer")
                .i('\u{EB9F}')
                .g("Mini & label printers"),
            choice("shell", "printericon", "Printer icon on the taskbar", "Only shown in AetherRS desktop mode; Windows shows its own icon otherwise", "auto", &[
                ("auto", "When printing or problem"),
                ("always", "Always"),
                ("off", "Off"),
            ])
            .i('\u{E749}')
            .g("Taskbar & drivers"),
            act(Act::PrinterServerProps, "Print Server Properties", "Manage Windows printer drivers, ports, forms, and advanced server settings")
                .i('\u{E749}')
                .g("Taskbar & drivers"),
            act(Act::PrinterVendorApps, "Printer vendor apps & previous printers", "Open installed Epson, HP, Canon, or Brother utilities, or view disconnected printers")
                .i('\u{E71D}')
                .g("Taskbar & drivers"),
            act(Act::OpenDevicesDrivers, "Devices & drivers", "See all installed drivers, fix missing drivers, or install a .inf file")
                .i('\u{E90F}')
                .g("Taskbar & drivers"),
            act(Act::LaunchTarget("ms-settings:printers"), "Open in Windows Settings", "Windows' own Printers & scanners page")
                .i('\u{E713}')
                .g("Taskbar & drivers"),
        ],
    }
}
