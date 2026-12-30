//! Reads all settings at the start and after a change, and writes back the ones the taskbar itself changes.

use crate::bar::{MODE_DOCK, MODE_SEGMENTED};
use crate::battery::apply_effective_power_policy;
use crate::prefs::{
    DESK_LAYER, FILES_OWN, GLASS, MODE, NOTCH_ALWAYS, NOTCH_COMPACT, NOTCH_HUD, NOTCH_LIVE, NOTCH_LYRICS,
    NOTCH_MEDIA_TEMP, NOTCH_ON, SEARCH, SMALL, THEME_PREF, TRAY_CLOCK, WIDGETS, ini_int, ini_string, ini_write,
};
use crate::session::{GAME_HOOK, ORIG_AUTO_HIDE, WIN_KEY};

/// Reads settings.ini.
pub fn load_settings() {
    let mode = ini_int("shell", "mode", MODE_DOCK);
    MODE.set(if (0..=crate::bar::MODE_SPLIT).contains(&mode) { mode } else { MODE_SEGMENTED });
    crate::app_frame::publish_accent_choice(&ini_string("shell", "accent", "", 16));
    let edge = ini_int("shell", "barpos", 0);
    crate::prefs::BAR_TOP.set(edge == 1);
    crate::prefs::BAR_SIDE.set(if (2..=3).contains(&edge) { edge - 1 } else { 0 });
    crate::hooks::bar_hide_set(ini_int("shell", "barhide", 0).clamp(0, 3));
    crate::prefs::BAR_HIDE_TOP.set(ini_int("shell", "topbarhide", 0).clamp(0, 3));
    crate::prefs::BAR_HIDE_DELAY.set(ini_int("shell", "barhidedelay", 500).clamp(100, 2000) as u64);
    crate::prefs::TOP_BAR_HIDE_DELAY.set(ini_int("shell", "topbarhidedelay", 500).clamp(100, 2000) as u64);
    crate::prefs::BAR_SHOW_DELAY.set(ini_int("shell", "barshowdelay", 0).clamp(0, 1000) as u64);
    crate::prefs::TOP_BAR_SHOW_DELAY.set(ini_int("shell", "topbarshowdelay", 0).clamp(0, 1000) as u64);
    crate::prefs::BAR_EDGE_ACT.set(ini_int("shell", "baredge", 1) != 0);
    crate::prefs::TOP_BAR_EDGE_ACT.set(ini_int("shell", "topbaredge", 1) != 0);
    crate::prefs::BAR_ICON_SIZE.set(ini_int("shell", "bariconsize", 100).clamp(70, 150));
    crate::prefs::BAR_STAT.set(ini_int("shell", "barstat", 0) == 1);
    crate::prefs::BAR_WEATHER.set(ini_int("shell", "barweather", 0) == 1);
    crate::prefs::BAR_TASKVIEW.set(ini_int("shell", "taskview", 1) != 0);
    bar_load();
    crate::prefs::ALL_SCREENS.set(ini_int("shell", "allscreens", 0) == 1);
    crate::prefs::BAR_START.set(ini_int("shell", "barstart", 1));
    crate::prefs::BAR_START_PIC.set(ini_int("shell", "barstartpic", 0));
    crate::prefs::ICONS_LEFT.set(ini_int("shell", "iconsleft", 0) == 1);
    crate::prefs::BAR_ZOOM.set(ini_int("shell", "barzoom", 1).clamp(0, 2));
    crate::prefs::BAR_ZOOM_MAX.set(ini_int("shell", "barzoom_max", 160).clamp(110, 200));
    crate::prefs::BAR_ZOOM_RADIUS.set(ini_int("shell", "barzoom_radius", 26).clamp(15, 40));
    crate::prefs::BAR_ZOOM_CURVE.set(ini_int("shell", "barzoom_curve", 0).clamp(0, 2));
    crate::prefs::BAR_ZOOM_SPEED.set(ini_int("shell", "barzoom_speed", 100).clamp(50, 200));
    crate::prefs::BAR_ZOOM_LIFT.set(ini_int("shell", "barzoom_lift", 0).clamp(0, 24));
    crate::prefs::BAR_ZOOM_NEIGHBOR.set(ini_int("shell", "barzoom_neighbor", 100).clamp(20, 100));
    crate::prefs::BAR_ZOOM_LEN.set(ini_int("shell", "barzoom_len", 1).clamp(0, 1));
    crate::prefs::BAR_ZOOM_SENS.set(ini_int("shell", "barzoom_sens", 100).clamp(50, 150));
    crate::prefs::looks_load();
    SMALL.set(ini_int("shell", "small", 0) != 0);
    SEARCH.set(ini_int("shell", "search", 1) != 0);
    TRAY_CLOCK.set(ini_int("shell", "trayclock", 1) != 0);
    WIDGETS.set(ini_int("shell", "widgets", 1) != 0);
    WIN_KEY.set(ini_int("shell", "winkey", 1) != 0);
    GAME_HOOK.set(ini_int("shell", "gamehook", 1) != 0); // only read, not written by save_settings
    FILES_OWN.set(ini_int("files", "own", 1) != 0);
    // Only read (save_settings doesn't write them): both are on without a key in settings.ini.
    GLASS.set(ini_int("shell", "glass", 1) != 0);
    // Background: slideshow/Spotlight pictures also become the Windows wallpaper; live wallpaper apps.
    crate::hooks::wall_flags_set(ini_int("shell", "wallsync", 1) != 0, ini_int("shell", "wallpaperapps", 1) != 0);
    DESK_LAYER.set(ini_int("shell", "desklayer", 1) != 0);
    NOTCH_ON.set(ini_int("shell", "notch", 1) != 0);
    // Default 1: the notch's messages (media, volume, battery) also appear while Explorer runs. notchhud=0 turns them
    // off.
    NOTCH_HUD.set(ini_int("shell", "notchhud", 1) != 0);
    // Default 0: the notch hides by itself. Media only peeks for 3 s when the song changes or on play/pause, then
    // disappears; it comes back when the pointer goes to the top center edge. notchlive=1: media stays.
    crate::prefs::ALT_STYLE.set(ini_int("shell", "alttab", 0).clamp(0, crate::switcher_logic::STYLE_LAST));
    crate::prefs::ALT_ANIM.set(ini_int("shell", "alttabanim", 0).clamp(0, 4));
    crate::prefs::NOTCH_HOLD.set(ini_int("shell", "notchhold", 500).clamp(0, 3000) as u32);
    NOTCH_LIVE.set(ini_int("shell", "notchlive", 0) != 0);
    // notchalways=1: the notch's line stays visible at the top center edge (it doesn't hide).
    NOTCH_ALWAYS.set(ini_int("shell", "notchalways", 0) != 0);
    // notchlyrics=1 (default): synchronized lyrics from LRCLIB; notchmedtemp=1: media only appears for a while.
    NOTCH_LYRICS.set(ini_int("shell", "notchlyrics", 1) != 0);
    crate::shell_downloads::ON.store(ini_int("shell", "notchdownloads", 1) != 0, std::sync::atomic::Ordering::Relaxed);
    NOTCH_MEDIA_TEMP.set(ini_int("shell", "notchmedtemp", 0) != 0);
    // Default 0: media shows title and controls. notchcompact=1 brings back the small version without a title.
    NOTCH_COMPACT.set(ini_int("shell", "notchcompact", 0) != 0);
    crate::prefs::NOTCH_SIZE.set(ini_int("shell", "notchsize", 90).clamp(70, 120));
    crate::prefs::NOTCH_NOTE_ROW.set(ini_int("shell", "notchnote", 1) != 0);
    crate::hooks::notch_pages_load();
    crate::prefs::NOTCH_SHAPE.set(ini_int("shell", "notchshape", 0).clamp(0, 2));
    crate::prefs::NOTCH_CORNERS.set(ini_int("shell", "notchcorners", 8).clamp(0, 32));
    crate::prefs::NOTCH_WIDTH.set(ini_int("shell", "notchwidth", 100).clamp(75, 125));
    crate::prefs::NOTCH_HEIGHT.set(ini_int("shell", "notchheight", 100).clamp(80, 130));
    crate::prefs::NOTCH_ALIGN.set(ini_int("shell", "notchalign", 0).clamp(0, 2));
    crate::prefs::NOTCH_TOP_OFFSET.set(ini_int("shell", "notchtop", 8).clamp(0, 24));
    crate::prefs::NOTCH_PAD.set(ini_int("shell", "notchpad", 12).clamp(8, 24));
    crate::prefs::NOTCH_GAP.set(ini_int("shell", "notchgap", 10).clamp(6, 20));
    crate::prefs::NOTCH_BORDER.set(ini_int("shell", "notchborder", 1).clamp(0, 2));
    crate::prefs::NOTCH_SHADOW.set(ini_int("shell", "notchshadow", 100).clamp(0, 100));
    crate::prefs::NOTCH_ANIM.set(ini_int("shell", "notchanim", 0).clamp(0, 3));
    crate::prefs::NOTCH_FONT_SCALE.set(ini_int("shell", "notchfont", 100).clamp(85, 115));
    crate::prefs::NOTCH_ICON_STYLE.set(ini_int("shell", "notchicons", 0).clamp(0, 2));
    {
        let raw_names = ini_string("shell", "notchpage_names", "", 512);
        let names = aether_schema::parse_notch_page_names(&raw_names);
        crate::prefs::NOTCH_PAGE_NAMES.borrow_mut().clear();
        // Not `collect`: that sorts all of them first, for a handful of names.
        crate::prefs::NOTCH_PAGE_NAMES.borrow_mut().extend(names);
    }
    *crate::prefs::NOTCH_MAIN_PAGE.borrow_mut() = ini_string("shell", "notchmain", "home", 32).trim().to_string();
    crate::prefs::ICON_FRAME.set(ini_int("shell", "iconframe", 0).clamp(0, 3));
    crate::prefs::NOTCH_ACCENT.set(u32::from_str_radix(ini_string("shell", "notchaccent", "", 16).trim(), 16).map_or(u32::MAX, |v| v & 0x00FF_FFFF));
    crate::prefs::NOTCH_STYLE.set(ini_int("shell", "notchstyle", 0).clamp(0, 4));
    crate::prefs::NOTCH_OPACITY.set(ini_int("shell", "notchopacity", 84).clamp(20, 100));
    let nc_hex = ini_string("shell", "notchcolor", "141828", 16);
    if let Ok(v) = u32::from_str_radix(nc_hex.trim().trim_start_matches('#'), 16) {
        crate::prefs::NOTCH_COLOR.set(v & 0x00FF_FFFF);
    }
    let ap = ini_string("shell", "animpreset", "performance", 16);
    *crate::prefs::USER_ANIM_PRESET.borrow_mut() = ap.clone();
    crate::battery::AUTO_POWER_SAVER.set(ini_int("shell", "autopowersaver", 1) != 0);
    aether_core::anim::set_preset_str(&ap);
    apply_effective_power_policy();
    aether_core::corners::set_str(&ini_string("shell", "corners", "", 8));
    crate::lang::follow(&ini_string("shell", "language", "en", 16));
    crate::prefs::NOTCH_FS_VIDEO.set(ini_int("shell", "notchfsvideo", 1).clamp(0, 2) as u8);
    crate::prefs::NOTCH_FS_GAME.set(ini_int("shell", "notchfsgame", 1).clamp(0, 2) as u8);
    let theme = ini_string("shell", "theme", "dark", 16);
    THEME_PREF.set(if theme.eq_ignore_ascii_case("system") {
        0
    } else if theme.eq_ignore_ascii_case("light") {
        2
    } else {
        1
    });
    ORIG_AUTO_HIDE.set(ini_int("state", "OrigAutoHide", -1));
    // v3.1 Watchdog Safe Mode runtime override: force safe default Look in-memory only
    // (never writes back to settings.ini so the user's normal setup is preserved on next launch).
    if aether_shell_core::addons::is_runtime_safe_mode() {
        MODE.set(MODE_DOCK);
        GLASS.set(false);
        WIDGETS.set(false);
        NOTCH_ON.set(false);
    }
}

/// What is on the taskbar, in which order, and how large it is.
pub(super) fn bar_load() {
    use crate::bar_plan::{read_order, PARTS, SIZES};
    *crate::prefs::BAR_ORDER.borrow_mut() = read_order(&ini_string("shell", "barorder", "", 600));
    let on = PARTS.iter().filter(|p| p.key.is_empty() || ini_int("shell", p.key, p.on as i32) != 0).fold(0, |a, p| a | p.part.bit());
    crate::prefs::BAR_ON.set(on);
    crate::prefs::BAR2.set(ini_int("shell", "bar2", 0).clamp(0, 4));
    crate::prefs::BAR_SIZE.set(ini_int("shell", "barsize", 100).clamp(SIZES.0, SIZES.1));
    crate::prefs::SEG_SPACE.set(ini_int("shell", "segspace", 8).clamp(0, crate::bar_plan::SPACES.0));
    crate::prefs::BAR_SPACE.set(ini_int("shell", "barspace", 0).clamp(0, crate::bar_plan::SPACES.1));
    crate::prefs::TOP_SIZE.set(ini_int("shell", "topsize", 100).clamp(SIZES.0, SIZES.1));
    crate::prefs::BAR_ROUND.set(ini_int("shell", "barcorners", crate::bar_plan::ROUND).clamp(0, 100));
    crate::prefs::BAR_LEN.set(ini_int("shell", "barlen", 0).clamp(0, 100));
    crate::prefs::BAR_ALIGN.set(ini_int("shell", "baralign", 0).clamp(0, 2));
}

pub(super) fn bit_str(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// Writes what the shell itself changes to settings.ini.
pub fn save_settings() {
    ini_write("shell", "mode", &MODE.get().to_string());
    ini_write("shell", "small", bit_str(SMALL.get()));
    ini_write("shell", "search", bit_str(SEARCH.get()));
    ini_write("shell", "trayclock", bit_str(TRAY_CLOCK.get()));
    ini_write("shell", "widgets", bit_str(WIDGETS.get()));
    ini_write("shell", "winkey", bit_str(WIN_KEY.get()));
    let theme = match THEME_PREF.get() {
        0 => "system",
        2 => "light",
        _ => "dark",
    };
    ini_write("shell", "theme", theme);
}
