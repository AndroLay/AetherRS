//! What the parts in `aether-shell-rt` call in the full shell.

use aether_shell_rt::bar::PAN;
use aether_shell_rt::win::w12_invalidate;
use crate::features::windows_compat;
use crate::features::panel::{panel_close, panel_toggle};

/// What the parts in `aether-shell-rt` call in the full shell.
static SHELL_CALLS: super::hooks::Table = super::hooks::Table {
    shell: super::hooks::ShellCalls {
        shell_open: super::open::shell_open,
        activate_window: super::other_windows::activate_window,
        relayout: crate::features::dock::place::relayout,
        create_pill: crate::features::dock::pills::create_pill,
        render_pill: crate::features::dock::render::render_pill,
        reserved: crate::features::bar_place::reserved,
        reserved_sides: crate::features::bar_place::reserved_sides,
        bar_h: crate::features::bar_place::bar_h,
        mica_load: aether_shell_rt::mica::mica_load,
        media_apply: crate::features::dock::media::media_apply,
        panel_toggle,
        panel_close,
        hk_toast: super::toast::hk_toast,
        wallapps_live_here: crate::features::wallpaper::programs::wallapps_live_here,
        action_run: crate::features::hotkeys::action_run,
        app_menu: crate::features::dock::menus::app_menu,
        winx_menu: crate::features::winx::menu,
        rad_bt_get: crate::features::quick_settings::radio::bluetooth,
        rad_start: crate::features::quick_settings::radio::start,
        toggle_dark: || {
            crate::features::quick_settings::note_dark(super::theme_fade::dark_now().0);
            crate::features::quick_settings::toggle_dark();
        },
        bar_hide_get: || crate::features::dock::hide::BAR_HIDE.get(),
        bar_hide_set: |v| crate::features::dock::hide::BAR_HIDE.set(v),
        kbd_shown: crate::features::kbd::shown,
        balloon_click: windows_compat::taskbar_api::balloon_click,
        printer_click: crate::features::printers::on_notif_click,
        button_hidden: windows_compat::taskbar_api::button_hidden,
        all_progress: windows_compat::taskbar_api::all_progress,
        program_path: windows_compat::taskbar_api::program_path,
        app_name_of: windows_compat::taskbar_api::app_name_of,
        reload_icons: super::icon_worker::reload_icons_full,
        power_saver_set: windows_compat::store_watch::set_power_saver,
        wall_flags_set: |sync, apps| {
            crate::features::wallpaper::slideshow::set_wall_sync(sync);
            crate::features::wallpaper::host::set_allowed(apps);
        },
        pack_icon: crate::features::look::icon_pack::icon,
        pack_frame_fallback: crate::features::look::icon_pack::frame_fallback,
        desk_menu_close: crate::features::desktop::menu::desk_menu_close,
        slideshow_current: crate::features::wallpaper::slideshow::slideshow_current,
        bat_hist_note: crate::features::power::note,
        invalidate_pills: crate::features::dock::pills::invalidate_pills,
        apply_pills: crate::features::dock::pills::apply_pills,
        refresh_windows: crate::features::dock::programs::refresh_windows,
        start_lists_changed: crate::features::start::lists_changed,
        explorer_changed: |up| if up { crate::features::dock::room::app_bar_register_new_explorer() } else { crate::features::dock::room::app_bar_after_explorer() },
        main_menu: crate::features::dock::menus::main_menu,
        track_menu: super::menu::track_menu,
        bar_live: super::widgets::bar_live,
    },
    taskbar: super::hooks::TaskbarHooks {
        bar_on: crate::features::bar_place::bar_on,
        tray_w: crate::features::bar_place::tray_w,
        along: crate::features::bar_place::along,
        side_of: crate::features::bar_place::side_of,
        bar_side: crate::features::bar_place::bar_side,
        second_edge: crate::features::bar_place::second_edge,
        bar_part: crate::features::dock::parts::bar_part,
        hit_item: crate::features::dock::clicks::hit_item,
        app_bar_set_pos: crate::features::dock::room::app_bar_set_pos,
        set_mode: super::settings_reload::set_mode,
        start_anim: crate::features::dock::anim::start_anim,
        tip_hide: crate::features::dock::tooltip::tip_hide,
        draw_net: crate::features::dock::icons::draw_net,
        draw_task_view: crate::features::dock::icons::draw_task_view,
        bar_rect: crate::features::bar_place::pill_bar_rect,
        draw_part: crate::features::dock::draw_item::draw_part_alone,
    },
    notch: super::notch::NOTCH_CALLS,
    widgets: super::widgets::WIDGET_CALLS,
};

/// Connects the shell to the parts that call it. Before anything else runs.
pub(super) fn install() {
    super::hooks::install(&SHELL_CALLS);
    aether_shell_core::addons::set_notify_hook(|app, title, body, t| {
        super::notifications::push(crate::shell::notifications::NtNotif {
            app: app.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            t,
            ..Default::default()
        });
    });
    aether_shell_core::devices::printers::set_bt_devices_hook(|| {
        aether_shell_core::quick::bluetooth::bt_devices()
            .into_iter()
            .map(|d| aether_shell_core::devices::printers::BtDeviceLite {
                name: d.name,
                address: d.address,
                cod: d.cod,
                connected: d.connected,
                remembered: d.remembered,
            })
            .collect()
    });
    aether_shell_core::quick::panel::set_panel_repaint_hook(|| {
        let h = PAN.get();
        if !h.0.is_null() {
            w12_invalidate(h, None, false);
            true
        } else {
            false
        }
    });
    aether_shell_core::quick::switches::set_dnd_flush_hook(super::popups::flush_dnd_digest);
}
