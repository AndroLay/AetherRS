//! `settings.ini` was written: what changed is read again and rebuilt, without a restart of the shell.

use aether_shell_rt::bar::{GLOW_DIRTY, PAN, PANEL_OPEN, PN_CAL};
use aether_shell_rt::clock::clock_update;
use aether_shell_rt::icons::src_px;
use aether_shell_rt::ids::{T_MEDIA, T_MEDIA_FAST};
use aether_shell_rt::prefs::{GLASS, MODE, NOTCH_ON, SMALL, THEME_PREF, WIDGETS};
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::reload_icons;
use aether_shell_rt::session::{DESK, DESK_Z_DIRTY, DIR, INI, SHELL_MODE};
use aether_shell_rt::settings::{load_settings, save_settings};
use aether_shell_rt::theme::{LIGHT, apply_wallpaper_surface_tint, load_accent_colors, load_theme};
use aether_shell_rt::win::{MSG, kill_timer, set_timer, w12_invalidate};
use crate::features::panel::panel_close;
use super::hooks::arm_clock;

// ---------------------------------------------------------------- mode taskbar
/// Stores the mode, hides the Windows taskbar, registers the app bar and arranges everything again.
pub fn set_mode(m: i32) {
    MODE.set(m);
    save_settings();
    crate::features::explorer_bar::hide_native_taskbar();
    crate::features::dock::place::relayout();
    crate::features::dock::room::app_bar_register();
    crate::features::dock::room::app_bar_set_pos_force();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsDiff {
    Unchanged,
    WidgetsOnly,
    CalendarsOnly,
    RulesOnly,
    BarOnly,
    Full,
}

pub(crate) fn file_stamp(path: &str) -> (u64, u64) {
    let Ok(m) = std::fs::metadata(path) else { return (0, 0) };
    let secs = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() ^ ((d.subsec_nanos() as u64) << 32));
    (m.len(), secs)
}

/// Compare `settings.ini`, `widgets.ini`, `calendars.txt`, and Windows theme/wallpaper against the previous reload.
/// When nothing changed (e.g. a stray `0xC124` broadcast when hidden Explorer starts), skip the 0.7-1.8 s rebuild.
fn diff_settings() -> SettingsDiff {
    #[derive(Default)]
    struct Prev {
        lines: Vec<String>,
        widgets: (u64, u64),
        calendars: (u64, u64),
        rules: (u64, u64),
        win_wall: String,
        win_light: Option<u32>,
        win_bg_type: Option<u32>,
        win_wall_style: String,
        win_wall_tile: String,
        win_bg_color: String,
        win_slide_interval: Option<u32>,
        win_slide_shuffle: Option<u32>,
    }
    static LAST: SyncCell<RefCell<Prev>> = SyncCell::new(RefCell::new(Prev {
        lines: Vec::new(),
        widgets: (0, 0),
        calendars: (0, 0),
        rules: (0, 0),
        win_wall: String::new(),
        win_light: None,
        win_bg_type: None,
        win_wall_style: String::new(),
        win_wall_tile: String::new(),
        win_bg_color: String::new(),
        win_slide_interval: None,
        win_slide_shuffle: None,
    }));
    // `[section] key=value` for every line, so the same key in two sections stays apart.
    let text = std::fs::read(INI.borrow().as_str()).unwrap_or_default();
    let mut section = String::new();
    let mut now: Vec<String> = Vec::new();
    for l in String::from_utf8_lossy(&text).lines().map(str::trim) {
        if l.starts_with('[') {
            section = l.to_ascii_lowercase();
        } else if !l.is_empty() {
            now.push(format!("{section}{l}"));
        }
    }
    let dir = DIR.borrow();
    let w_stamp = file_stamp(&format!("{}\\widgets.ini", dir.as_str()));
    let c_stamp = file_stamp(&format!("{}\\calendars.txt", dir.as_str()));
    drop(dir);
    let r_stamp = file_stamp(&aether_shell_core::personal_cfg::rules_file().to_string_lossy());
    let win_wall = crate::reg::get_string(r"Control Panel\Desktop", "WallPaper").unwrap_or_default();
    let win_light = crate::reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    );
    let win_bg_type = crate::reg::get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers",
        "BackgroundType",
    );
    let win_wall_style = crate::reg::get_string(r"Control Panel\Desktop", "WallpaperStyle").unwrap_or_default();
    let win_wall_tile = crate::reg::get_string(r"Control Panel\Desktop", "TileWallpaper").unwrap_or_default();
    let win_bg_color = crate::reg::get_string(r"Control Panel\Colors", "Background").unwrap_or_default();
    let win_slide_interval = crate::reg::get_dword(r"Control Panel\Personalization\Desktop Slideshow", "Interval");
    let win_slide_shuffle = crate::reg::get_dword(r"Control Panel\Personalization\Desktop Slideshow", "Shuffle");

    let mut prev = LAST.borrow_mut();
    let first = prev.lines.is_empty();
    let old_lines = std::mem::replace(&mut prev.lines, now.clone());
    let w_changed = prev.widgets != w_stamp;
    let c_changed = prev.calendars != c_stamp;
    let r_changed = prev.rules != r_stamp;
    prev.rules = r_stamp;
    let ext_changed = prev.win_wall != win_wall
        || prev.win_light != win_light
        || prev.win_bg_type != win_bg_type
        || prev.win_wall_style != win_wall_style
        || prev.win_wall_tile != win_wall_tile
        || prev.win_bg_color != win_bg_color
        || prev.win_slide_interval != win_slide_interval
        || prev.win_slide_shuffle != win_slide_shuffle;
    prev.widgets = w_stamp;
    prev.calendars = c_stamp;
    prev.win_wall = win_wall;
    prev.win_light = win_light;
    prev.win_bg_type = win_bg_type;
    prev.win_wall_style = win_wall_style;
    prev.win_wall_tile = win_wall_tile;
    prev.win_bg_color = win_bg_color;
    prev.win_slide_interval = win_slide_interval;
    prev.win_slide_shuffle = win_slide_shuffle;
    drop(prev);

    if first || now.is_empty() || ext_changed {
        return SettingsDiff::Full;
    }
    // What pictures, icons, colors, and the calendar depend on. Everything else is there without reading them again,
    // which took up to two seconds on a busy PC, with every step of a slider.
    let bar = |l: &String| {
        const HEAVY: [&str; 22] = [
            "theme", "accent", "glass", "wall", "pack", "small", "icon", "tint", "opac", "mica", "blur", "slide", "spot", "cal", "lang", "app", "monitor", "color",
            "night", "backg", "files", "start",
        ];
        let l = l.split('=').next().unwrap_or("").to_ascii_lowercase();
        let light = ["[shell]bar", "[shell]topbar", "[shell]notch", "[shell]clock", "[shell]tb", "[shell]iconsleft", "[shell]applabels", "[shell]alttab"].iter().any(|k| l.starts_with(k));
        light || !HEAVY.iter().any(|h| l.contains(h))
    };
    let mut ini_any = false;
    for l in now.iter().filter(|l| !old_lines.contains(l)).chain(old_lines.iter().filter(|l| !now.contains(l))) {
        if !bar(l) {
            return SettingsDiff::Full;
        }
        ini_any = true;
    }
    if ini_any {
        if w_changed || c_changed {
            SettingsDiff::Full
        } else {
            SettingsDiff::BarOnly
        }
    } else if w_changed && !c_changed {
        SettingsDiff::WidgetsOnly
    } else if c_changed && !w_changed {
        SettingsDiff::CalendarsOnly
    } else if w_changed && c_changed {
        SettingsDiff::Full
    } else if r_changed {
        SettingsDiff::RulesOnly
    } else {
        SettingsDiff::Unchanged
    }
}

/// AetherRS Settings writes `settings.ini` and sends `AetherRS.SettingsChanged`: load it again and use it without
/// restarting the shell. Only what changed is rebuilt (bar mode, icon size, theme). Returns false when nothing changed.
pub fn settings_reload() -> bool {
    let diff = diff_settings();
    match diff {
        SettingsDiff::Unchanged => return false,
        SettingsDiff::WidgetsOnly => {
            crate::log::timed("widgets", super::widgets::widgets_load);
            crate::features::dock::pills::invalidate_pills(true, true);
            return true;
        }
        SettingsDiff::CalendarsOnly => {
            super::calendar_sync::sync_async();
            return true;
        }
        SettingsDiff::RulesOnly => {
            crate::features::personal::reload();
            return true;
        }
        SettingsDiff::BarOnly | SettingsDiff::Full => {}
    }
    let only_bar = diff == SettingsDiff::BarOnly;
    let (old_mode, old_small, old_theme, old_light) = (MODE.get(), SMALL.get(), THEME_PREF.get(), LIGHT.get());
    let (old_bar_top, old_bar_side, old_bar_hide, old_bar_hide_top, old_bar_zoom, old_bar_zoom_len, old_bar_icon_sz, old_edge, old_top_edge) = (
        aether_shell_rt::prefs::BAR_TOP.get(),
        aether_shell_rt::prefs::BAR_SIDE.get(),
        crate::features::dock::hide::BAR_HIDE.get(),
        aether_shell_rt::prefs::BAR_HIDE_TOP.get(),
        aether_shell_rt::prefs::BAR_ZOOM.get(),
        aether_shell_rt::prefs::BAR_ZOOM_LEN.get(),
        aether_shell_rt::prefs::BAR_ICON_SIZE.get(),
        aether_shell_rt::prefs::BAR_EDGE_ACT.get(),
        aether_shell_rt::prefs::TOP_BAR_EDGE_ACT.get(),
    );
    let old_glass = GLASS.get();
    let old_icon = src_px();
    let old_room = crate::features::bar_place::dock_mag_pad(i32::from(!crate::features::bar_place::dock_look()));
    let old_notch = NOTCH_ON.get();
    let old_lang = crate::lang::version();
    let old_sync = crate::features::wallpaper::slideshow::wall_sync();
    let old_apps = crate::features::wallpaper::host::allowed();
    crate::log::timed("settings.ini", load_settings);
    let lang_changed = crate::lang::version() != old_lang;
    let bar_geometry_changed = MODE.get() != old_mode
        || aether_shell_rt::prefs::BAR_TOP.get() != old_bar_top
        || aether_shell_rt::prefs::BAR_SIDE.get() != old_bar_side
        || crate::features::dock::hide::BAR_HIDE.get() != old_bar_hide
        || aether_shell_rt::prefs::BAR_HIDE_TOP.get() != old_bar_hide_top
        || aether_shell_rt::prefs::BAR_ZOOM.get() != old_bar_zoom
        || aether_shell_rt::prefs::BAR_ZOOM_LEN.get() != old_bar_zoom_len
        || crate::features::bar_place::dock_mag_pad(i32::from(!crate::features::bar_place::dock_look())) != old_room
        || aether_shell_rt::prefs::BAR_ICON_SIZE.get() != old_bar_icon_sz
        || aether_shell_rt::prefs::BAR_EDGE_ACT.get() != old_edge
        || aether_shell_rt::prefs::TOP_BAR_EDGE_ACT.get() != old_top_edge
        || SMALL.get() != old_small;
    if GLASS.get() != old_glass {
        crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, false);
    }
    if crate::features::wallpaper::slideshow::wall_sync() && !old_sync {
        crate::features::wallpaper::slideshow::slideshow_refresh(); // brings the Windows wallpaper up to date
    }
    if crate::features::wallpaper::host::allowed() != old_apps {
        crate::features::wallpaper::host::wallapps_settings_changed();
    }
    super::notch::notch_cfg_reset();
    if NOTCH_ON.get() != old_notch {
        // Themes with and without a notch follow each other without a restart.
        if NOTCH_ON.get() {
            super::notch::notch_create();
        } else {
            super::notch::notch_destroy();
        }
        DESK_Z_DIRTY.set(true);
    }
    aether_shell_rt::shell_downloads::follow(NOTCH_ON.get());
    super::popups::reload();
    super::notifications::apply_settings();
    super::nightlight::reload_design_pause();
    crate::features::personal::reload();
    let pack_changed = crate::features::look::icon_pack::reload_only();
    if MODE.get() != old_mode {
        crate::features::explorer_bar::hide_native_taskbar();
    }
    if bar_geometry_changed && PANEL_OPEN.get() >= 0 {
        // Avoid leaving an open panel anchored to the previous taskbar edge/size after a theme switch.
        panel_close();
    }
    // Always sync theme/palette on Full reloads (handles `theme=system` + Windows light/dark switches too).
    if !only_bar || THEME_PREF.get() != old_theme || lang_changed {
        load_theme();
        if LIGHT.get() != old_light || THEME_PREF.get() != old_theme || lang_changed {
            crate::features::dock::menus::menu_icons();
        }
    }
    load_accent_colors();
    // Single icon reload per settings change so rapid theme switches never flood the icon worker twice.
    if pack_changed || !only_bar || src_px() != old_icon {
        crate::log::timed("icons", reload_icons);
    }
    if pack_changed || !only_bar || lang_changed {
        crate::features::start::start_icons_invalidate();
    }
    if lang_changed {
        crate::features::start::lists_changed(true);
    }
    clock_update();
    arm_clock();
    crate::log::timed("widgets", super::widgets::widgets_load);
    GLOW_DIRTY.set(true);
    crate::log::timed("layout", crate::features::dock::place::relayout);
    if bar_geometry_changed {
        crate::features::dock::room::app_bar_register();
    }
    crate::features::dock::room::app_bar_set_pos_force();
    crate::features::dock::pills::invalidate_pills(true, true);
    if PANEL_OPEN.get() >= 0 && !PAN.get().0.is_null() {
        if PANEL_OPEN.get() == PN_CAL {
            crate::features::calendar::show_today();
        }
        let _ = w12_invalidate(PAN.get(), None, false);
    }
    if !DESK.get().0.is_null() && (!only_bar || lang_changed) {
        let _ = w12_invalidate(DESK.get(), None, false);
    }
    if only_bar {
        apply_wallpaper_surface_tint();
        crate::features::dock::pills::invalidate_pills(true, true);
    } else {
        crate::features::wallpaper::slideshow::slideshow_refresh();
        crate::features::wallpaper::picture::desk_wall_load();
        crate::features::wallpaper::glass_picture::mica_reload_wallpaper_if_changed(true, true);
        super::calendar_sync::sync_async();
    }
    super::notch::notch_ensure();
    super::notch::notch_invalidate();
    crate::features::wallpaper::live::sync();
    crate::features::look::day_night::look(true);
    log("settings: settings.ini reloaded");
    true
}

/// `AetherRS.SettingsChanged`: the settings were changed, or one of the commands in `wp`.
pub(super) fn message(wp: WPARAM, lp: LPARAM) -> LRESULT {
    if lp.0 == crate::app_frame::ACCENT_ONLY {
        // The colors are loaded already. Everything again took up to two seconds, whenever a hidden Explorer started.
        GLOW_DIRTY.set(true);
        apply_wallpaper_surface_tint();
        crate::features::dock::pills::invalidate_pills(true, true);
        super::notch::notch_invalidate();
        return LRESULT(1);
    }
    if wp.0 == 0x5242 {
        // Store live Look preview started: arm 15-second auto-rollback timer in Shell.
        set_timer(aether_shell_rt::ids::T_LOOK_ROLLBACK, 15_000);
        super::popups::message("Previewing look — reverts in 15s unless kept", 0xE790, false, 3000);
        // Fall through so normal settings reload applies the previewed look immediately.
    }
    if wp.0 == 0x4B50 {
        // User confirmed Keep on Look preview: disarm 15-second rollback timer.
        kill_timer(aether_shell_rt::ids::T_LOOK_ROLLBACK);
        let pending = crate::ini::install_dir().join("store").join("pending_look_rollback.flag");
        let _ = std::fs::remove_file(pending);
        return LRESULT(1);
    }
    if wp.0 == 0x5747 {
        super::widgets::wg_toggle_edit_mode();
        return LRESULT(1);
    }
    if wp.0 == 0x5749 {
        super::nightlight::open_settings();
        return LRESULT(1);
    }
    if wp.0 == 0x5748 {
        super::widgets::wg_edit_taskbar();
        return LRESULT(1);
    }
    if wp.0 == 0x4347 {
        super::calendar_sync::sign_in_async(super::calendar_sync::CalProvider::Google);
        return LRESULT(1);
    }
    if wp.0 == 0x434D {
        super::calendar_sync::sign_in_async(super::calendar_sync::CalProvider::Microsoft);
        return LRESULT(1);
    }
    if wp.0 == 0x4E50 {
        super::notch::notch_ensure();
        super::notch::notch_hotkey();
        return LRESULT(1);
    }
    if wp.0 == 0x4E45 {
        super::notch::notch_ensure();
        super::notch::notch_enter_edit();
        return LRESULT(1);
    }
    if wp.0 == 0x4358 {
        super::calendar_sync::sign_out_all();
        return LRESULT(1);
    }
    if wp.0 == 0x4359 {
        super::calendar_sync::sync_async();
        return LRESULT(1);
    }
    if let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, "SpaceSaid") {
        crate::reg::delete_value(crate::reg::OUR_KEY, "SpaceSaid");
        if !s.is_empty() {
            super::toast::hk_toast(&s, 0xE7C4);
        }
    }
    if !super::settings_reload::settings_reload() {
        return LRESULT(1);
    }
    let ring2_on = NOTCH_ON.get() || WIDGETS.get();
    if ring2_on {
        set_timer(T_MEDIA, 3000);
        crate::features::dock::media::media_tick();
        super::calendar_sync::init_and_sync();
    } else {
        kill_timer(T_MEDIA);
        kill_timer(T_MEDIA_FAST);
    }
    if NOTCH_ON.get() {
        super::notifications::start(MSG.get());
    }
    crate::features::look::trial::begin();
    super::island_host::drop_switched_off();
    super::widgets::widgets_drop_switched_off();
    let desktop = SHELL_MODE.get();
    aether_core::background::aside("handlers", move || crate::handlers::sync(desktop));
    return LRESULT(1);
}
