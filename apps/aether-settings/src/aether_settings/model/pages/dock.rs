//! Taskbar, dock, and top bar.

use crate::aether_settings::model::kinds::{act, Act, item, Kind, Look, Page, t};

/// The screens there are now, to choose the one with the taskbar. Only the first line when there is nothing to choose.
fn screens() -> &'static [(&'static str, &'static str)] {
    use aether_core::screens;
    type Opts = Vec<(&'static str, &'static str)>;
    static LAST: std::sync::Mutex<(Vec<(i32, String)>, &'static [(&'static str, &'static str)])> = std::sync::Mutex::new((Vec::new(), &[]));
    screens::forget();
    let all = screens::all();
    let now: i32 = aether_core::ini::IniStore::new().get("shell", "monitor").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let chosen = screens::find(&all, now);
    let size = |s: &screens::Screen| (s.monitor.right - s.monitor.left, s.monitor.bottom - s.monitor.top);
    let mut names: Vec<(i32, String)> = all.iter().enumerate().map(|(n, s)| {
        let (w, h) = size(s);
        // An older setting names the screen by its place: it stays as it is until something else is chosen.
        let value = if chosen == Some(*s) { now } else { screens::note(&all, n) };
        (value, crate::lang::tr(&format!("Screen {} · {w} × {h}", n + 1)).into_owned())
    }).collect();
    match now {
        // Not offered: the taskbar only moves there when something else changes too.
        -1 => names.push((now, crate::lang::tr("Screen with the pointer").into_owned())),
        1.. if chosen.is_none() => names.push((now, crate::lang::tr("A screen that isn't connected").into_owned())),
        0 if all.len() == 1 => names.clear(),
        _ => {}
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.0 != names || last.1.is_empty() {
        let mut opts: Opts = vec![("0", "Main screen")];
        // Kept for good, and only when something about the screens has changed.
        opts.extend(names.iter().map(|(v, name)| (&*v.to_string().leak(), &*name.clone().leak())));
        *last = (names, opts.leak());
    }
    last.1
}

pub(crate) fn page_dock() -> Page {
    let screens = screens();
    let mut page = Page {
        id: "dock",
        icon: '\u{E90E}',
        tint: (14, 165, 183),
        section: 1,
        title: "Taskbar, dock & top bar",
        subtitle: "Shape, color, position, and what the taskbar shows",
        items: vec![
            act(Act::ArrangeTaskbar, "Arrange the taskbar", "Drag things onto it, along it, or off it, right on the taskbar").i('\u{E70F}'),
            item("shell", "mode", "Style", "Classic fills the whole edge like in Windows, a dock is only as long as your apps", Kind::Choice {
                def: "1",
                opts: &[("0", "Segmented"), ("1", "Dock"), ("2", "Classic"), ("3", "Top bar and dock")],
            })
            .i('\u{E90E}'),
            item("shell", "barpos", "Position", "Which edge of the screen the taskbar is on", Kind::Choice {
                def: "0",
                opts: &[("0", "Bottom"), ("1", "Top"), ("2", "Left"), ("3", "Right")],
            })
            .i('\u{E74A}')
            .req("shell", "mode", "!3", "1"),
            item("shell", "dockside", "Position of the dock", "Which edge the dock is at while a bar is at the top", Kind::Choice {
                def: "0",
                opts: &[("0", "Bottom"), ("1", "Left"), ("2", "Right")],
            })
            .i('\u{E74A}')
            .req("shell", "mode", "3", "1"),
            item("shell", "barhide", "Visibility mode", "Always visible, Auto hide, Dodge windows (stays visible on empty desktop), or Windows can cover", Kind::Choice {
                def: "0",
                opts: &[("0", "Always visible"), ("1", "Auto hide"), ("2", "Dodge windows"), ("3", "Windows can cover")],
            })
            .i('\u{E73F}'),
            item("shell", "barhidedelay", "Hide delay", "Milliseconds before the taskbar hides or drops behind windows after interaction ends", Kind::Slider { def: 500, min: 100, max: 2000, unit: "ms" })
                .i('\u{E823}')
                .req("shell", "barhide", "!0", "0"),
            item("shell", "barshowdelay", "Show delay", "Milliseconds the pointer rests on the screen edge before revealing the taskbar (0 is instant)", Kind::Slider { def: 0, min: 0, max: 1000, unit: "ms" })
                .i('\u{E916}')
                .req("shell", "barhide", "!0", "0"),
            t("shell", "baredge", "Edge activation", "Reveal or raise the taskbar when the pointer touches its screen edge", true)
                .i('\u{E74A}')
                .req("shell", "barhide", "!0", "0"),
            item("shell", "topbarhide", "Top bar visibility", "Independent visibility mode for the Top bar (preserved when switching taskbar styles)", Kind::Choice {
                def: "0",
                opts: &[("0", "Always visible"), ("1", "Auto hide"), ("2", "Dodge windows"), ("3", "Windows can cover")],
            })
            .i('\u{E73F}')
            .req("shell", "mode", "3", "1"),
            item("shell", "topbarhidedelay", "Top bar hide delay", "Milliseconds before the Top bar hides after interaction ends", Kind::Slider { def: 500, min: 100, max: 2000, unit: "ms" })
                .i('\u{E823}')
                .req("shell", "mode", "3", "1"),
            item("shell", "topbarshowdelay", "Top bar show delay", "Milliseconds the pointer rests on the top edge before revealing the Top bar", Kind::Slider { def: 0, min: 0, max: 1000, unit: "ms" })
                .i('\u{E916}')
                .req("shell", "mode", "3", "1"),
            t("shell", "topbaredge", "Top bar edge activation", "Reveal or raise the Top bar when the pointer touches the top screen edge", true)
                .i('\u{E74A}')
                .req("shell", "mode", "3", "1"),
            item("shell", "barsize", "Thickness", "Also makes the app icons larger or smaller", Kind::Slider { def: 100, min: 80, max: 140, unit: "%" }).i('\u{E740}'),
            item("shell", "segspace", "Space between the groups", "In the segmented style", Kind::Slider { def: 8, min: 0, max: 48, unit: "" }).i('\u{E8AB}').req("shell", "mode", "0", "1"),
            item("shell", "barspace", "Space between things on the taskbar", "0 is as usual", Kind::Slider { def: 0, min: 0, max: 24, unit: "" }).i('\u{E8AB}'),
            item("shell", "topsize", "Height of the top bar", "Apart from the dock, which follows Thickness", Kind::Slider { def: 100, min: 80, max: 140, unit: "%" })
                .i('\u{E740}')
                .req("shell", "mode", "3", "1"),
            item("shell", "topgap", "Distance of the top bar from the edge", "0 fills the screen from side to side", Kind::Slider { def: 0, min: 0, max: 24, unit: "" })
                .i('\u{E8AB}')
                .req("shell", "mode", "3", "1"),
            t("shell", "topgroups", "Top bar in groups", "What stands together gets a plate of its own, and the wallpaper is between them", false)
                .i('\u{E8D7}')
                .req("shell", "mode", "3", "1"),
            item("shell", "barlen", "Length", "How much of the screen it fills. 0 is as long as needed", Kind::Slider { def: 0, min: 0, max: 100, unit: "%" })
                .i('\u{E8AB}')
                .req("shell", "mode", "!2", "1"),
            item("shell", "barcorners", "Corners of the taskbar", "0 is square, 100 is fully round", Kind::Slider { def: 70, min: 0, max: 100, unit: "%" })
                .i('\u{E8D7}')
                .req("shell", "mode", "!2", "1"),
            item("shell", "baralign", "Side", "Where a taskbar that doesn't fill the screen stands", Kind::Choice {
                def: "0",
                opts: &[("0", "Middle"), ("1", "Left"), ("2", "Right")],
            })
            .i('\u{E8E4}')
            .req("shell", "mode", "!2", "1"),
            item("shell", "bar2", "Second taskbar", "Appears as soon as something is on it. Choose Arrange to drag things there", Kind::Choice {
                def: "0",
                opts: &[("0", "Off"), ("1", "Top"), ("2", "Left"), ("3", "Right"), ("4", "Bottom")],
            })
            .i('\u{E90D}'),
            item("shell", "barzoom", "Dock magnification", "Disabled, Subtle (single icon lift, fixed dock), or Full (a wave across the neighbors)", Kind::Choice {
                def: "1",
                opts: &[("0", "Disabled"), ("1", "Subtle"), ("2", "Full")],
            })
            .i('\u{E8A3}')
            .g("Dock magnification"),
            item("shell", "bariconsize", "Base icon size", "Adjust Dock and taskbar icon size independently of bar thickness", Kind::Slider { def: 100, min: 70, max: 150, unit: "%" })
                .i('\u{E740}')
                .g("Dock magnification"),
            item("shell", "barzoom_max", "Maximum magnification", "Peak icon scale under the pointer (Subtle clamps safely up to 145%)", Kind::Slider { def: 160, min: 110, max: 200, unit: "%" })
                .i('\u{E71E}')
                .g("Dock magnification")
                .req("shell", "barzoom", "!0", "1"),
            item("shell", "barzoom_lift", "Vertical lift", "How far magnified icons rise outward from the Dock edge", Kind::Slider { def: 0, min: 0, max: 24, unit: "px" })
                .i('\u{E74A}')
                .g("Dock magnification")
                .req("shell", "barzoom", "!0", "1"),
            item("shell", "barzoom_speed", "Animation speed", "Transition responsiveness when hovering across Dock icons", Kind::Slider { def: 100, min: 50, max: 200, unit: "%" })
                .i('\u{E945}')
                .g("Dock magnification")
                .req("shell", "barzoom", "!0", "1"),
            item("shell", "barzoom_len", "Dock length behavior", "Fixed keeps the Dock footprint constant; Dynamic grows smoothly with the wave", Kind::Choice {
                def: "1",
                opts: &[("0", "Fixed"), ("1", "Dynamic")],
            })
            .i('\u{E8AB}')
            .g("Dock magnification")
            .req("shell", "barzoom", "2", "1"),
            item("shell", "barzoom_radius", "Magnification radius", "How many neighboring icon slots participate in the wave (in tenths of a slot)", Kind::Slider { def: 26, min: 15, max: 40, unit: "" })
                .i('\u{E809}')
                .g("Dock magnification")
                .req("shell", "barzoom", "2", "1"),
            item("shell", "barzoom_curve", "Magnification curve", "Interpolation profile for neighboring icon falloff", Kind::Choice {
                def: "0",
                opts: &[("0", "Smooth"), ("1", "Gaussian"), ("2", "Linear")],
            })
            .i('\u{E9D9}')
            .g("Dock magnification")
            .req("shell", "barzoom", "2", "1"),
            item("shell", "barzoom_neighbor", "Neighbor scaling", "How strongly neighboring icons grow relative to the hovered icon", Kind::Slider { def: 100, min: 20, max: 100, unit: "%" })
                .i('\u{E740}')
                .g("Dock magnification")
                .req("shell", "barzoom", "2", "1"),
            item("shell", "barzoom_sens", "Hover sensitivity", "Cursor tracking responsiveness along the Dock", Kind::Slider { def: 100, min: 50, max: 150, unit: "%" })
                .i('\u{E962}')
                .g("Dock magnification")
                .req("shell", "barzoom", "2", "1"),
            act(Act::Parity("reset_dock_mag"), "Reset magnification to defaults", "Restore default Subtle/Full magnification scale, curve, lift, and Dock length")
                .i('\u{E777}')
                .g("Dock magnification")
                .req("shell", "barzoom", "!0", "1"),
            t("shell", "volsound", "Volume change sound", "Play a soft tick when raising or lowering volume", true).i('\u{E767}'),
            t("shell", "applabels", "App names", "Show the name of running apps next to their icon", false).i('\u{E8D2}'),
            item("shell", "tbcolormode", "Color", "Match your wallpaper, stay neutral, or pick your own", Kind::Choice {
                def: "0",
                opts: &[("0", "Wallpaper"), ("1", "Neutral"), ("2", "Custom")],
            })
            .i('\u{E790}')
            .g("Color & transparency"),
            item("shell", "tbcolor", "Custom color", "The tint used when Color is set to Custom", Kind::Choice {
                def: "12162E",
                opts: &[("12162E", "Midnight"), ("0B0D14", "Obsidian"), ("1E1B4B", "Indigo"), ("064E3B", "Emerald"), ("3B0764", "Violet"), ("F8FAFC", "Snow")],
            })
            .look(Look::Swatches)
            .i('\u{E771}')
            .g("Color & transparency")
            .req("shell", "tbcolormode", "2", "0"),
            item("shell", "tbopacity", "Opacity", "Lower is more see-through", Kind::Slider { def: 70, min: 0, max: 100, unit: "%" })
                .i('\u{EB42}')
                .g("Color & transparency"),
            item("shell", "tbstyle", "What shows through", "Automatic follows live wallpapers when one is running", Kind::Choice {
                def: "0",
                opts: &[("0", "Automatic"), ("1", "Live screen"), ("2", "Wallpaper only"), ("3", "Nothing (solid)")],
            })
            .i('\u{E7F4}')
            .g("Color & transparency"),
            item("shell", "alttab", "Alt+Tab style", "How open windows look while you switch", Kind::Choice {
                def: "0",
                opts: &[("0", "Previews"), ("1", "App icons"), ("2", "Left reel"), ("5", "Right reel"), ("3", "Carousel"), ("4", "List")],
            })
            .look(Look::SwitchTiles)
            .i('\u{E7C4}')
            .g("Switching windows"),
            item("shell", "alttabanim", "Alt+Tab transition", "Automatic picks the one that suits the style", Kind::Choice {
                def: "0",
                opts: &[("0", "Automatic"), ("1", "Fade"), ("2", "Slide"), ("3", "Zoom"), ("4", "None")],
            })
            .i('\u{E8B1}')
            .g("Switching windows"),
            item("shell", "monitor", "Screen of the taskbar", "It is known again after it was unplugged. Until then the main screen takes over", Kind::Choice { def: "0", opts: screens })
                .i('\u{E7F4}'),
            t("shell", "allscreens", "On every screen", "The same taskbar on all connected screens", false).i('\u{E7F9}'),
            item("shell", "tb_midclick", "Middle-click on taskbar apps", "Choose what happens when you middle-click an app icon on the taskbar", Kind::Choice {
                def: "new",
                opts: &[("new", "Open new window"), ("close", "Close window"), ("minimize", "Minimize window")],
            }).i('\u{E962}').g("Switching windows"),
            t("shell", "tb_previews", "Taskbar window previews", "Show live window thumbnails with quick close buttons when hovering running apps", true).i('\u{E7C4}').g("Switching windows"),
            t("shell", "capslock_osd", "Caps Lock indicator", "Show a native keyboard indicator when Caps Lock is toggled", true).i('\u{E765}').g("Items"),
            item("shell", "start_size", "Start menu size", "Choose a compact, standard, or wide Start menu layout", Kind::Choice {
                def: "default",
                opts: &[("compact", "Compact"), ("default", "Standard"), ("wide", "Wide")],
            }).i('\u{E740}').g("Items"),
            item("shell", "barstart", "Start button", "What it shows", Kind::Choice { def: "1", opts: &[("1", "AetherRS logo"), ("0", "Grid"), ("2", "Your picture")] }).i('\u{E8FC}').g("Items"),
            act(Act::StartPicture, "Picture for the Start button", "A PNG, icon, or photo of yours. A simple shape without a background looks best").i('\u{EB9F}').g("Items"),
            t("shell", "iconsleft", "Icons on the left", "Start and your apps begin at the left edge", false).i('\u{E8E4}').g("Items").req("shell", "mode", "2", "1"),
            t("shell", "taskview", "All windows button", "Shows all open windows and desktops", true).i('\u{E7C4}').g("Items"),
            t("shell", "barstat", "Processor and memory", "Small numbers next to the tray", false).i('\u{E9D9}').g("Items"),
            t("shell", "barweather", "Weather", "For the city chosen under Widgets", false).i('\u{E753}').g("Items"),
            t("shell", "search", "Search button", "Show search on the taskbar", true).i('\u{E721}').g("Items"),
            t("shell", "trayclock", "Clock", "Show the time and date in the corner", true).i('\u{E917}').g("Items"),
            t("shell", "small", "Small icons", "Fit more on the taskbar", false).i('\u{E73F}').g("Items"),
            item("shell", "batstyle", "Battery icon style", "Choose how battery level appears on the taskbar", Kind::Choice {
                def: "0",
                opts: &[("0", "Icon and percent"), ("1", "Percent inside"), ("2", "Icon only"), ("3", "Percent only")],
            })
            .i('\u{E83F}')
            .g("Items"),
            t("shell", "dockrun", "Separate running apps", "Put a divider before apps that aren't pinned", true)
                .i('\u{E746}')
                .g("Items")
                .req("shell", "mode", "1", "1"),
            t("shell", "segrun", "Separate pills for running apps", "Give apps that aren't pinned their own pill", true)
                .i('\u{E746}')
                .g("Items")
                .req("shell", "mode", "0", "1"),
            item("shell", "clockfmt", "Time format", "24-hour, 12-hour, or whatever Windows uses", Kind::Choice {
                def: "0",
                opts: &[("0", "Windows"), ("1", "24-hour"), ("2", "12-hour")],
            })
            .i('\u{E823}')
            .g("Clock & date"),
            item("shell", "clockdate", "Date format", "Short is numbers only, ISO is year-month-day", Kind::Choice {
                def: "0",
                opts: &[("0", "Windows"), ("1", "Short"), ("2", "ISO")],
            })
            .i('\u{E787}')
            .g("Clock & date"),
            t("shell", "clocksec", "Show seconds", "On the taskbar and the desktop clock", false).i('\u{E916}').g("Clock & date"),
            item("shell", "clocktz", "Time zone", "Show your zone's name (such as WIB) or its UTC offset", Kind::Choice {
                def: "0",
                opts: &[("0", "Name"), ("1", "UTC offset"), ("2", "Hidden")],
            })
            .i('\u{E909}')
            .g("Clock & date"),
            act(Act::OpenPage("time"), "Date & time", "Time zone, 12 or 24 hours, and setting the clock").i('\u{E823}').g("Clock & date"),
        ],
    };
    if screens.len() == 1 {
        page.items.retain(|i| i.key != "monitor");
    }
    page
}
