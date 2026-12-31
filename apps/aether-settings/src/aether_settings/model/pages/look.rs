//! Colors, background, themes, and workspaces.

use crate::aether_settings::model::kinds::{
    act, Act, item, keep, Kind, live, live_choice, LiveChoiceId, LiveSwitch, Look, Page, t,
};
use crate::aether_settings::model::screens;
use crate::aether_settings::model::win_bg::{BG_FIT_OPTS, BG_INTERVAL_OPTS, BG_SOLID_OPTS, BG_TYPE_OPTS};

pub(crate) fn page_appearance() -> Page {
    Page {
        id: "appearance",
        icon: '\u{E790}',
        tint: (217, 70, 160),
        section: 1,
        title: "Colors & appearance",
        subtitle: "Dark or light, accent color, fonts, lock screen, and effects",
        items: vec![
            item("shell", "theme", "Theme", "Used by the taskbar, Start, the notch, and AetherRS apps", Kind::Choice {
                def: "dark",
                opts: &[("dark", "Dark"), ("light", "Light"), ("system", "Same as Windows")],
            })
            .i('\u{E793}'),
            item("shell", "language", "Language", "Used by AetherRS and its apps", Kind::Choice {
                def: "en",
                opts: language_opts(),
            })
            .i('\u{F2B7}'),
            item("shell", "daynight", "Change by day and night", "Light by day and dark at night, or a theme for each", Kind::Choice {
                def: "0",
                opts: &[("0", "Off"), ("1", "By the clock"), ("2", "By the sun")],
            })
            .i('\u{E706}')
            .g("Day and night"),
            item("shell", "dayfrom", "Day starts at", "Used when it changes by the clock", Kind::Choice {
                def: "7:00",
                opts: &[("5:00", "5:00"), ("5:30", "5:30"), ("6:00", "6:00"), ("6:30", "6:30"), ("7:00", "7:00"), ("7:30", "7:30"), ("8:00", "8:00"), ("9:00", "9:00")],
            })
            .i('\u{E706}')
            .g("Day and night")
            .req("shell", "daynight", "1", "0"),
            item("shell", "nightfrom", "Night starts at", "Used when it changes by the clock", Kind::Choice {
                def: "18:30",
                opts: &[("16:30", "16:30"), ("17:30", "17:30"), ("18:00", "18:00"), ("18:30", "18:30"), ("19:00", "19:00"), ("20:00", "20:00"), ("21:00", "21:00"), ("22:00", "22:00")],
            })
            .i('\u{E708}')
            .g("Day and night")
            .req("shell", "daynight", "1", "0"),
            item("shell", "daynightwhat", "What changes", "A theme can also bring its own taskbar and wallpaper", Kind::Choice {
                def: "0",
                opts: &[("0", "Light and dark"), ("1", "Two themes")],
            })
            .i('\u{E771}')
            .g("Day and night")
            .req("shell", "daynight", "!0", "0"),
            item("shell", "daytheme", "Theme for the day", "", Kind::Choice { def: "Paper", opts: crate::aether_settings::model::themes::name_opts() })
                .i('\u{E706}')
                .g("Day and night")
                .req("shell", "daynightwhat", "1", "0"),
            item("shell", "nighttheme", "Theme for the night", "", Kind::Choice { def: "Midnight", opts: crate::aether_settings::model::themes::name_opts() })
                .i('\u{E708}')
                .g("Day and night")
                .req("shell", "daynightwhat", "1", "0"),
            t("shell", "daynightwin", "Also Windows and its apps", "They become light and dark at the same time", true)
                .i('\u{E7F4}')
                .g("Day and night")
                .req("shell", "daynight", "!0", "0"),
            item("shell", "accent", "Accent color", "For buttons, selections, and lights in all of AetherRS", Kind::Choice {
                def: "",
                opts: ACCENTS,
            })
            .i('\u{E790}')
            .g("Accent color"),
            act(Act::AccentPick, "Your own color", "Any color you like").i('\u{EF3C}').g("Accent color"),
            item("shell", "corners", "Rounded corners", "For panels, menus, widgets, and AetherRS apps. 0 is square", Kind::Slider { def: 100, min: 0, max: 100, unit: "%" })
                .i('\u{E8D7}')
                .g("Effects"),
            t("shell", "glass", "Glass effect", "See-through background on the taskbar and panels", true).i('\u{EB42}').g("Effects"),
            t("shell", "glasslight", "Light glass", "Clearer and greyer glass for the taskbar, panels, and widgets in dark mode", false)
                .i('\u{EB42}')
                .g("Effects")
                .req("shell", "glass", "1", "1"),
            item("shell", "animpreset", "Animations", "Quality is the smoothest, Fast is the lightest", Kind::Choice {
                def: "performance",
                opts: &[("quality", "Quality"), ("performance", "Fast"), ("off", "Off")],
            })
            .i('\u{E916}')
            .g("Effects"),
            act(Act::LaunchTarget("ms-settings:fonts"), "Fonts", "Installed typefaces and text size in Windows").i('\u{E8D2}').g("Fonts & lock screen"),
            act(Act::LaunchTarget("ms-settings:lockscreen"), "Lock screen", "Lock screen background, status, and timeout").i('\u{E72E}').g("Fonts & lock screen"),
            act(Act::OpenPage("notch"), "Notification sounds", "Configure notch and notification alert sounds").i('\u{E767}').g("Sounds"),
            act(Act::LaunchTarget("mmsys.cpl,,2"), "Windows sound scheme", "System event sounds in Windows").i('\u{E7F5}').g("Sounds"),
        ],
    }
}

pub(crate) fn page_background() -> Page {
    let screens = screens::opts(("0", "All screens"), screens::number("background", "screen"));
    let mut page = Page {
        id: "background",
        icon: '\u{E91B}',
        tint: (46, 160, 120),
        section: 1,
        title: "Background",
        subtitle: "The picture, color, or slideshow on your desktop",
        items: vec![
            live_choice(LiveChoiceId::BackgroundType, BG_TYPE_OPTS, "Background", "Windows and AetherRS always show the same one").i('\u{E91B}'),
            item("background", "screen", "Choose for", "A picture for every screen, or for one of them", Kind::Choice { def: "0", opts: screens }).i('\u{E7F4}').g("Picture"),
            item("background", "group", "Show", "Right-click a picture to put it into a group", Kind::Choice { def: "", opts: crate::aether_settings::model::gallery::group_opts() }).i('\u{E71C}').g("Picture"),
            item("", "", "Pictures", "Yours first, then recently used ones and those of Windows", Kind::Gallery).i('\u{EB9F}').g("Picture"),
            act(Act::ChooseWallpaper, "Add pictures", "One or more of your own, up to 50. The files stay where they are").i('\u{E710}').g("Picture"),
            live_choice(LiveChoiceId::WallpaperFit, BG_FIT_OPTS, "Picture fit", "How the picture fills the screen").i('\u{E9A6}').g("Picture"),
            live_choice(LiveChoiceId::SolidBgColor, BG_SOLID_OPTS, "Solid color", "Picking one replaces the picture with a plain color")
                .look(Look::Swatches)
                .i('\u{E771}')
                .g("Picture"),
            act(Act::ChooseSlideshowFolder, "Slideshow folder", "Pick the folder with the pictures to show").i('\u{E8B7}').g("Slideshow"),
            live_choice(LiveChoiceId::SlideshowInterval, BG_INTERVAL_OPTS, "Change picture every", "How long each picture stays").i('\u{E916}').g("Slideshow"),
            live(LiveSwitch::SlideshowShuffle, "Shuffle", "Show pictures in random order").i('\u{E8B1}').g("Slideshow"),
            act(Act::NextBackground, "Next picture", "Skip to the next slideshow or Spotlight picture").i('\u{E893}').g("Slideshow"),
            t("livewall", "on", "Live wallpaper", "Something moves behind the icons. It stands still for games, under large windows, and when the screen is locked", false)
                .i('\u{E768}')
                .g("Live"),
            item("livewall", "what", "What it shows", "A calm scene, or a video of yours without its sound", Kind::Choice {
                def: "aurora",
                opts: &[("aurora", "Northern lights"), ("sky", "Sky by the clock"), ("waves", "Slow waves"), ("video", "Your video")],
            })
            .i('\u{E7F4}')
            .g("Live"),
            item("", "", "Videos", "Click one to use it. Right-click it to choose the time of day", Kind::Videos).i('\u{E714}').g("Live").req("livewall", "what", "video", "aurora"),
            act(Act::ChooseLiveVideo, "Add videos", "One or more, up to 50. The files stay where they are").i('\u{E710}').g("Live"),
            t("livewall", "pause", "Pause", "It stands still until you turn this off", false).i('\u{E769}').g("Live").req("livewall", "on", "1", "0"),
            act(Act::NextVideo, "Next video", "Of your collection").i('\u{E893}').g("Live"),
            item("livewall", "change", "Change the video every", "", Kind::Choice {
                def: "0",
                opts: &[("0", "Never"), ("15", "15 minutes"), ("30", "30 minutes"), ("60", "1 hour"), ("180", "3 hours"), ("1440", "1 day")],
            })
            .i('\u{E916}')
            .g("Live")
            .req("livewall", "what", "video", "aurora"),
            t("livewall", "bytime", "Follow the time of day", "Videos marked for the morning, daytime, evening, or night are shown then", false).i('\u{E823}').g("Live").req("livewall", "what", "video", "aurora"),
            t("livewall", "shuffle", "Shuffle videos", "In random order", false).i('\u{E8B1}').g("Live").req("livewall", "what", "video", "aurora"),
            item("livewall", "volume", "Sound of the video", "0 is silent", Kind::Slider { def: 0, min: 0, max: 100, unit: "%" }).i('\u{E767}').g("Live").req("livewall", "what", "video", "aurora"),
            item("livewall", "speed", "Speed of the video", "", Kind::Choice {
                def: "100",
                opts: &[("50", "Half"), ("75", "Slower"), ("100", "Normal"), ("150", "Faster"), ("200", "Double")],
            })
            .i('\u{EC4A}')
            .g("Live")
            .req("livewall", "what", "video", "aurora"),
            t("livewall", "fit", "Fit large videos to the screen", "Makes a smaller copy once, which saves memory and power. Your video stays as it is", true).i('\u{E740}').g("Live").req("livewall", "what", "video", "aurora"),
            item("livewall", "perf", "Performance mode", "RAM-efficient trims memory and resolution, GPU-accelerated keeps native resolution and instant resume", Kind::Choice {
                def: "balanced",
                opts: &[("ram", "RAM-efficient"), ("balanced", "Balanced"), ("gpu", "GPU-accelerated")],
            })
            .i('\u{E945}')
            .g("Live"),
            item("livewall", "pausemode", "Pause automatically", "Choose when the wallpaper freezes on its last frame and resumes on the desktop", Kind::Choice {
                def: "covered",
                opts: &[
                    ("covered", "When hidden or full screen"),
                    ("focus", "When an app is focused"),
                    ("explorer", "When File Explorer is active"),
                    ("fullscreen", "Only in full screen"),
                    ("idle", "When idle"),
                    ("always", "Always animate"),
                ],
            })
            .i('\u{E769}')
            .g("Live"),
            item("livewall", "pauseaction", "When paused", "Keep the last frame ready for quick resume or release memory right away", Kind::Choice {
                def: "freeze",
                opts: &[("freeze", "Freeze last frame"), ("sleep", "Free memory right away")],
            })
            .i('\u{E708}')
            .g("Live"),
            item("livewall", "fps", "Pictures per second", "Fewer use less power", Kind::Choice {
                def: "30",
                opts: &[("24", "24"), ("30", "30"), ("60", "60")],
            })
            .i('\u{EC4A}')
            .g("Live"),
            t("livewall", "battery", "Also on battery", "Otherwise it stands still until the PC is plugged in", false)
                .i('\u{E83F}')
                .g("Live"),
            t("shell", "wallsync", "Match the Windows wallpaper", "Also set each picture as the Windows wallpaper", true)
                .i('\u{E895}')
                .g("More"),
            t("shell", "wallpaperapps", "Live wallpaper apps", "Let Wallpaper Engine and Lively draw behind the desktop icons", true)
                .i('\u{E768}')
                .g("More"),
        ],
    };
    if screens.len() == 1 {
        page.items.retain(|i| i.key != "screen");
    }
    page
}

pub(crate) fn page_workspaces() -> Page {
    Page {
        id: "workspaces",
        icon: '\u{E7C4}',
        tint: (96, 112, 230),
        section: 1,
        title: "Workspaces",
        subtitle: "A desktop for work, one for studying, one for games. What you change stays with the one you are in",
        items: crate::aether_settings::model::spaces::items(),
    }
}

pub(crate) fn page_themes() -> Page {
    Page {
        id: "themes",
        icon: '\u{E771}',
        tint: (236, 122, 60),
        section: 1,
        title: "Themes",
        subtitle: "Change the whole look with one click",
        // Filled when the page is opened: reading the files needs the other pages.
        items: Vec::new(),
    }
}

/// Accent colors to choose from. Any other color is kept as RRGGBB.
pub(crate) const ACCENTS: &[(&str, &str)] = &[
    ("", "From the wallpaper"),
    ("windows", "Same as Windows"),
    ("3B82F6", "Blue"),
    ("06B6D4", "Cyan"),
    ("10B981", "Green"),
    ("84CC16", "Lime"),
    ("F59E0B", "Amber"),
    ("F97316", "Orange"),
    ("EF4444", "Red"),
    ("EC4899", "Pink"),
    ("8B5CF6", "Violet"),
    ("64748B", "Slate"),
];

/// English and every file in the folder `lang`, so a new translation can be chosen as soon as its file is there.
/// Read once: the list does not change while Settings is open.
fn language_opts() -> &'static [(&'static str, &'static str)] {
    static OPTS: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();
    OPTS.get_or_init(|| {
        let mut v = vec![("en", "English")];
        v.extend(crate::lang::list().iter().filter(|(code, _)| code != "en").map(|(code, name)| (keep(code), keep(name))));
        v
    })
}
