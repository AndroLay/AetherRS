//! The notch: what it does, and how it looks.

use aether_schema::notch_look;
use crate::aether_settings::model::kinds::{act, Act, Item, item, Kind, Look, Page, t};
use crate::aether_settings::model::pages::pc::QUIET_TIMES;

/// The choices for the notch: what they are called and may be is written once, for the notch itself too.
fn notch_num(n: &'static notch_look::Num, desc: &'static str) -> Item {
    item("shell", n.key, n.name, desc, Kind::Slider { def: n.first, min: n.min, max: n.max, unit: n.unit })
}

fn notch_pick(p: &'static notch_look::Pick, desc: &'static str) -> Item {
    item("shell", p.key, p.name, desc, Kind::Choice { def: p.first, opts: p.opts })
}

fn notch_flag(f: &'static notch_look::Flag, desc: &'static str) -> Item {
    item("shell", f.key, f.name, desc, Kind::Toggle { def: f.first })
}

/// Counts only while the notch is on.
pub(crate) fn notch(i: Item) -> Item {
    i.req("shell", "notch", "1", "1")
}

pub(crate) fn page_notch() -> Page {
    Page {
        id: "notch",
        icon: '\u{E8BD}',
        tint: (124, 92, 246),
        section: 1,
        title: "Notch",
        subtitle: "What it shows by itself, notifications, music, and full screen",
        items: vec![
            act(Act::OpenPage("notch_edit"), "Notch look", "Shape, size, colors, animation, pages, and cards").i('\u{E790}').g("Look"),
            act(Act::NotchEditEnter, "Edit Notch", "Change it on the screen itself, and drag its pages and cards").i('\u{E70F}').g("Look"),
            t("shell", "notch", "Notch", "Show the notch at the top of the screen", true).i('\u{E8BD}').g("General"),
            notch_flag(&notch_look::HUD, "Show it for a moment when they change").i('\u{E767}').g("General"),
            item("shell", "hudstyle", "How volume and brightness look", "In the notch, or in a place of their own. Without a notch they always have their own", Kind::Choice {
                def: "0",
                opts: &[("0", "In the notch"), ("1", "Bar"), ("2", "Upright, at the side"), ("3", "Large square")],
            })
            .i('\u{E9E9}')
            .g("General")
            .req("shell", "notchhud", "1", "1"),
            notch(notch_pick(&notch_look::HOLD, "Touch the very top of the screen, in the middle, and hold still. Win+Alt+N always works"))
            .i('\u{E8A7}')
            .g("General"),
            notch(notch_flag(&notch_look::ALWAYS, "Keep the notch line on screen instead of hiding it")).i('\u{E7B3}').g("General"),
            notch(notch_flag(&notch_look::LIVE, "Off: music only appears when you open the notch")).i('\u{E8D6}').g("Media"),
            notch(notch_flag(&notch_look::BRIEF, "Show media when the track changes, then hide it")).i('\u{E916}').g("Media").req("shell", "notchlive", "1", "0"),
            notch(notch_pick(&notch_look::COMPACT, "Size while music plays")).i('\u{E73F}').g("Media"),
            notch(notch_flag(&notch_look::LYRICS, "Get lyrics from LRCLIB while music plays")).i('\u{E90B}').g("Media"),
            notch_flag(&notch_look::ALERTS, "What apps tell you appears for a moment").i('\u{EA8F}').g("Notifications"),
            item("shell", "notifstyle", "How notifications look", "In the notch, or as cards at the edge of the screen like in Windows. Without a notch they are always cards", Kind::Choice {
                def: "0",
                opts: &[("0", "In the notch"), ("1", "Cards")],
            })
            .i('\u{E8BD}')
            .g("Notifications")
            .req("shell", "notchnotif", "1", "1"),
            item("shell", "notifpos", "Where the cards appear", "", Kind::Choice {
                def: "0",
                opts: &[("0", "Bottom right"), ("1", "Top right"), ("2", "Bottom left"), ("3", "Top left")],
            })
            .i('\u{E7F4}')
            .g("Notifications")
            .req("shell", "notchnotif", "1", "1"),
            item("shell", "notifsecs", "How long the cards stay", "They wait while the mouse is on them", Kind::Choice {
                def: "5",
                opts: &[("3", "3 seconds"), ("5", "5 seconds"), ("8", "8 seconds"), ("15", "15 seconds")],
            })
            .i('\u{E916}')
            .g("Notifications")
            .req("shell", "notchnotif", "1", "1"),
            item("shell", "notifprivate", "Hide notifications from recordings", "Programs that record or share the screen don't get to see them. Your own screenshots don't show them either", Kind::Toggle { def: false })
                .i('\u{E72E}')
                .g("Notifications"),
            item("shell", "poplook", "Background of cards and volume", "Outside the notch", Kind::Choice {
                def: "0",
                opts: &[("0", "Glass"), ("1", "Solid"), ("2", "Accent color")],
            })
            .i('\u{EB42}')
            .g("Notifications"),
            notch_flag(&notch_look::SOUND, "Turn off to mute all notification alert sounds").i('\u{E767}').g("Notification sounds"),
            item("shell", "soundvol", "Notification volume", "Adjust alert loudness (0–100%) without changing system volume", Kind::Slider { def: 60, min: 0, max: 100, unit: "%" }).i('\u{E995}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            item("shell", "sounds", "Sound theme", "Default chime style for notifications, charger, and low battery", Kind::Choice { def: "windows", opts: &aether_shell_core::media::tones::THEMES }).i('\u{E767}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            item("shell", "notifsound_general", "General notifications", "Sound for standard desktop alerts", Kind::Choice { def: "default", opts: &aether_shell_core::media::tones::NOTIF_SOUNDS }).i('\u{EA8F}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            item("shell", "notifsound_msg", "Messages & chat", "Sound for chat and messaging apps", Kind::Choice { def: "default", opts: &aether_shell_core::media::tones::NOTIF_SOUNDS }).i('\u{E8BD}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            item("shell", "notifsound_mail", "Mail & calendar", "Sound for emails, reminders, and calendar events", Kind::Choice { def: "default", opts: &aether_shell_core::media::tones::NOTIF_SOUNDS }).i('\u{E715}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            item("shell", "notifsound_alert", "Downloads & alerts", "Sound for completed downloads, updates, and system alerts", Kind::Choice { def: "default", opts: &aether_shell_core::media::tones::NOTIF_SOUNDS }).i('\u{E896}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            act(Act::NotifSoundPick, "Custom audio file (.wav)", "Choose a WAV audio file for notifications").i('\u{E8D6}').g("Notification sounds").req("shell", "notifsound", "1", "1"),
            act(Act::NotifSoundPlay, "Play preview", "Test the current notification sound at this volume without changing system volume").i('\u{E768}').g("Notification sounds"),
            act(Act::NotifSoundStop, "Stop preview", "Immediately stop any playing notification sound preview").i('\u{E71A}').g("Notification sounds"),
            act(Act::NotifSoundReset, "Reset notification sounds", "Restore default theme, 60% volume, unmuted state, and category sounds").i('\u{E72C}').g("Notification sounds"),
            t("shell", "quiet", "Do not disturb at certain times", "No notifications and no sound then. They wait behind the clock", false).i('\u{E708}').g("Notifications"),
            item("shell", "quietfrom", "From", "", Kind::Choice { def: "22:00", opts: QUIET_TIMES }).i('\u{E823}').g("Notifications").req("shell", "quiet", "1", "0"),
            item("shell", "quietto", "Until", "", Kind::Choice { def: "07:00", opts: QUIET_TIMES }).i('\u{E823}').g("Notifications").req("shell", "quiet", "1", "0"),
            t("shell", "quietgame", "Do not disturb during games", "While a game fills the screen", false).i('\u{E7FC}').g("Notifications"),
            notch(notch_flag(&notch_look::DOWNLOADS, "Progress of browsers, Steam, and other apps, and a button to open the file when it is done")).i('\u{E896}').g("Notifications"),
            notch_flag(&notch_look::ONLY, "AetherRS shows them already, so they do not appear twice")
                .i('\u{E7ED}')
                .g("Notifications")
                .req("shell", "notchnotif", "1", "1"),
            notch(notch_pick(&notch_look::VIDEO, "What the notch may still show"))
                .i('\u{E714}')
                .g("Full screen"),
            notch(notch_pick(&notch_look::GAME, "What the notch may still show"))
                .i('\u{E7FC}')
                .g("Full screen"),
        ],
    }
}

pub(crate) fn page_notch_edit() -> Page {
    Page {
        id: "notch_edit",
        icon: '\u{E790}',
        tint: (124, 92, 246),
        section: 1,
        title: "Notch look",
        subtitle: "Shape, size, colors, animation, pages, and cards",
        items: vec![
            act(Act::NotchEditEnter, "Edit Notch", "Change it on the screen itself, and drag its pages and cards").i('\u{E70F}').g("On the screen"),
            act(Act::NotchPreview, "Show the notch", "Opens or closes it, to see what changes").i('\u{E890}').g("On the screen"),
            notch(notch_pick(&notch_look::SHAPE, "How it sits at the top of the screen")).i('\u{E744}').g("Shape and place"),
            notch_flag(&notch_look::CURVE, "Small curves where the notch begins, instead of straight corners").i('\u{E744}').g("Shape and place").req("shell", "notchshape", "!0", "0"),
            notch_pick(&notch_look::THICK, "Of the notch while it isn't open").i('\u{E8E3}').g("Shape and place").req("shell", "notchshape", "!3", "0"),
            notch(notch_pick(&notch_look::ALIGN, "Where along the top edge")).i('\u{E8E4}').g("Shape and place"),
            notch(notch_num(&notch_look::SIZE, "Of everything in the notch")).i('\u{E740}').g("Shape and place"),
            notch(notch_num(&notch_look::WIDTH, "Of the open notch")).i('\u{E76F}').g("Shape and place"),
            notch(notch_num(&notch_look::HEIGHT, "Of the open notch")).i('\u{E74A}').g("Shape and place"),
            notch_num(&notch_look::TOP, "Distance of a floating notch to the edge").i('\u{E74A}').g("Shape and place").req("shell", "notchshape", "0", "0"),
            notch(notch_num(&notch_look::CORNERS, "0 is square, higher values are rounder")).i('\u{E8D7}').g("Shape and place"),
            notch(notch_num(&notch_look::PAD, "Between the edge and the cards")).i('\u{E8AB}').g("Shape and place"),
            notch(notch_num(&notch_look::GAP, "From card to card")).i('\u{E8AB}').g("Shape and place"),
            notch(notch_pick(&notch_look::STYLE, "How the notch background looks")).i('\u{E790}').g("Colors and motion"),
            notch_pick(&notch_look::BACKS, "Used when the background is set to Custom")
                .look(Look::Swatches)
                .i('\u{E771}')
                .g("Colors and motion")
                .req("shell", "notchstyle", "4", "0"),
            act(Act::NotchColor, "Own background color for the notch", "Any color you like").i('\u{E790}').g("Colors and motion"),
            notch(notch_num(&notch_look::OPACITY, "Lower is more see-through. Where text would be hard to read, the notch is drawn a little stronger")).i('\u{EB42}').g("Colors and motion"),
            notch(notch_pick(&notch_look::ACCENTS, "For progress, buttons, and signs")).look(Look::Swatches).i('\u{EF3C}').g("Colors and motion"),
            act(Act::NotchAccent, "Own accent color for the notch", "Any color you like").i('\u{EF3C}').g("Colors and motion"),
            notch(notch_pick(&notch_look::BORDER, "A line around the notch")).i('\u{E8D7}').g("Colors and motion"),
            notch(notch_num(&notch_look::SHADOW, "Behind the open notch")).i('\u{E706}').g("Colors and motion"),
            notch(notch_pick(&notch_look::MOTION, "How it opens and closes")).i('\u{E8B1}').g("Colors and motion"),
            notch(notch_num(&notch_look::TEXT, "Of all text in the notch")).i('\u{E8D2}').g("Text and icons"),
            notch(notch_pick(&notch_look::ICONS, "Of the signs in the bar and on the cards")).i('\u{E8A3}').g("Text and icons"),
            notch(t("shell", "ncard_clock", "Greeting and time", "Fewer cards make the notch smaller. Right-click a card to move it", true)).i('\u{E823}').g("On the main page"),
            notch(t("shell", "ncard_media", "Music", "", true)).i('\u{E8D6}').g("On the main page"),
            notch(t("shell", "ncard_timer", "Focus timer", "", true)).i('\u{E916}').g("On the main page"),
            notch(t("shell", "ncard_system", "System", "Processor, memory, network, and volume", true)).i('\u{E950}').g("On the main page"),
            notch(notch_flag(&notch_look::NOTE, "A line to write something down")).i('\u{E70B}').g("On the main page"),
            notch(t("shell", "npage_home", "Home", "Right-click a page in the notch to move it. The first one opens first", true)).i('\u{E80F}').g("Pages"),
            notch(t("shell", "npage_downloads", "Downloads", "", true)).i('\u{E896}').g("Pages"),
            notch(t("shell", "npage_shelf", "Shelf", "Drop files here and take them out somewhere else", true)).i('\u{E8B7}').g("Pages"),
            notch(t("shell", "npage_timer", "Timer", "", true)).i('\u{E916}').g("Pages"),
            notch(t("shell", "npage_notes", "Notes", "", true)).i('\u{E70B}').g("Pages"),
            notch(t("shell", "npage_notifications", "Notifications", "", true)).i('\u{EA8F}').g("Pages"),
            notch(t("shell", "npage_calendar", "Calendar", "", true)).i('\u{E787}').g("Pages"),
            notch(t("shell", "npage_custom", "Custom", "A page with the cards you choose in Edit Notch", false)).i('\u{E710}').g("Pages"),
            act(Act::NotchPageReorder, "Reorder pages", "Move a notch page earlier or later in the tab bar").i('\u{E8CB}').g("Pages"),
            act(Act::NotchPageRename, "Rename a page", "Set a custom label for any notch page").i('\u{E8AC}').g("Pages"),
            act(Act::NotchEditApply, "Keep the changes", "They are saved already; this closes the page").i('\u{E73E}').g("When you are done"),
            act(Act::NotchEditCancel, "Undo the changes", "Back to how the notch was when you opened this page").i('\u{E711}').g("When you are done"),
            act(Act::NotchResetDefault, "Reset Notch to default", "Restore default Notch shape, colors, spacing, and pages").i('\u{E777}').g("When you are done"),
        ],
    }
}
