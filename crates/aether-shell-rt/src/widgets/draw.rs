//! One picture of a widget: which face draws it.

use aether_widget_sdk::{WidgetNode, WidgetStyle, WidgetSurface};
use crate::drawing::{BR, RT, fill_rr, rgba, set_color};
use crate::prelude::*;
use crate::sys_metrics::{CPU, GPU, RAM};
use crate::theme::{LIGHT, PALETTE};
use crate::win::sf;
use super::backdrop::{rgb_to_d2d, wg_rrect, widget_accent_colors};
use super::board::{PREVIEW_SLOT, ensure_slot_vecs, wg_id_for_pill, wg_slot_idx, wg_style};
use super::designs::draw_design;
use super::face_calendar::{x_agenda, x_month, x_nextup, x_today, x_week, x_year};
use super::face_clock::{x_analog, x_clock, x_flipclock, x_timer, x_world};
use super::face_controls::{draw_media_widget, slim_hidden, x_launch, x_mini, x_notifs, x_search, x_sound, x_toggles};
use super::face_files::{x_bin, x_folders, x_photo, x_recent};
use super::face_lines::x_busy;
use super::face_notes::{x_notes, x_sticky, x_todo};
use super::face_online::{x_moon, x_news, x_quote, x_sports, x_stocks, x_weather};
use super::face_pc::{x_battery, x_devinfo, x_load, x_network, x_pc, x_power, x_storage, x_system};
use super::history::wg_kind;
use super::ink::widget_palette;
use super::kit::{BLUE, Cx, GREEN, VIOLET};
use super::moving::wg_is_edit_mode;
use super::nodes::draw_nodes;
use super::state::WG;

/// Draw widget contents inside base (unscaled) coordinates. Called from `render_pill` (`dock/render.rs`).
pub fn widget_draw(pi: i32, w: f32, h: f32) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let slot = k as usize;
    ensure_slot_vecs();
    WG.hits.borrow_mut()[slot].clear();
    WG.background_acts.borrow_mut()[slot] = None;

    let Some(id) = wg_id_for_pill(pi) else { return };
    let style = wg_style(pi);
    if slim_hidden(&id, style) {
        return;
    }
    widget_draw_id(&id, slot, style, w, h);
    // Subtle top specular highlight rim across Glass/Tinted/Solid cards for cohesive v0.8.0 polish.
    if style.surface != WidgetSurface::Transparent && style.border {
        let spec_a = if LIGHT.get() { 0.55 } else { 0.12 };
        let rad = sf(style.corners.radius_dips());
        let ins = (rad * 0.55).clamp(sf(8.0), (w * 0.25).max(sf(8.0)));
        fill_rr(ins, sf(1.0), w - ins, sf(2.0), sf(0.5), rgba(255, 255, 255, spec_a), 1.0);
    }
    if wg_is_edit_mode() {
        // Pictures and coloured cards cover the outline of the backdrop: draw it again on top.
        let pal = *PALETTE.borrow();
        if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
            set_color(widget_accent_colors(style, &pal).0, 0.8);
            let rad = (sf(style.corners.radius_dips()) - 1.0).max(0.0);
            unsafe { rt.DrawRoundedRectangle(&wg_rrect(1.0, 1.0, w - 1.0, h - 1.0, rad), br, sf(2.0).max(1.5), None::<&ID2D1StrokeStyle>) };
        }
    }
}

/// Draw widget `id` at base size `w` x `h`. The gallery uses `PREVIEW_SLOT`, whose clicks go nowhere.
pub(super) fn widget_draw_id(id: &str, slot: usize, style: WidgetStyle, w: f32, h: f32) {
    let (pal, shadow) = widget_palette(slot, style);
    let acc = widget_accent_colors(style, &pal).0;
    let mut cx = Cx {
        acc,
        custom_acc: style.accent_rgb.map(|rgb| rgb_to_d2d(rgb, 1.0)),
        style,
        fscale: (style.font_scale.clamp(80, 130) as f32) / 100.0,
        pal,
        shadow,
        rad: sf(style.corners.radius_dips()),
        w,
        h,
        preview: slot == PREVIEW_SLOT,
        clear: style.surface == WidgetSurface::Transparent,
        hits: Vec::new(),
        bg: None,
    };
    let id = wg_kind(id);
    if id == "system" && !cx.preview {
        super::samples::system_drawn(style.design == 0);
    }
    WG.letters.set(style.letters);
    let done = draw_design(id, &mut cx) || draw_extra(id, &mut cx);
    WG.letters.set(0);
    if done {
        WG.hits.borrow_mut()[slot] = cx.hits;
        WG.background_acts.borrow_mut()[slot] = cx.bg;
        return;
    }
    match id {
        "media" => draw_media_widget(slot, style, w, h),
        ext_id => {
            let spec_opt = WG.external.borrow().iter().find(|sp| sp.id == ext_id).cloned();
            if let Some(spec) = spec_opt {
                WG.background_acts.borrow_mut()[slot] = spec.click_action.clone();
                let nodes = if spec.nodes.is_empty() {
                    vec![WidgetNode::header(&spec.title, Some("External widget"), None)]
                } else {
                    spec.nodes
                };
                draw_nodes(slot, &nodes, style, w, h);
            }
        }
    }
}

/// Draw widget `id`; false when it isn't one of the extras.
fn draw_extra(id: &str, c: &mut Cx) -> bool {
    match id {
        "clock" => x_clock(c),
        "flipclock" => x_flipclock(c),
        "calendar" => x_month(c),
        "agenda" => x_agenda(c),
        "system" => x_system(c),
        "battery" => x_power(c),
        "notes" => x_notes(c),
        "shortcuts" => x_launch(c),
        "analog" => x_analog(c),
        "worldclock" => x_world(c),
        "timer" => x_timer(c),
        "today" => x_today(c),
        "week" => x_week(c),
        "nextup" => x_nextup(c),
        "year" => x_year(c),
        "cpu" => x_load(c, 0, "CPU", CPU.get(), BLUE),
        "memory" => x_load(c, 1, "Memory", RAM.get(), GREEN),
        "gpu" => x_load(c, 2, "GPU", GPU.get(), VIOLET),
        "topapps" => x_busy(c),
        "network" => x_network(c),
        "storage" => x_storage(c),
        "pc" => x_pc(c),
        "devinfo" => x_devinfo(c),
        "batteryring" => x_battery(c),
        "todo" => x_todo(c),
        "search" => x_search(c),
        "sticky" => x_sticky(c),
        "folders" => x_folders(c),
        "recent" => x_recent(c),
        "bin" => x_bin(c),
        "photo" => x_photo(c),
        "mini" => x_mini(c),
        "sound" => x_sound(c),
        "toggles" => x_toggles(c),
        "weather" => x_weather(c),
        "news" => x_news(c),
        "stocks" => x_stocks(c),
        "sports" => x_sports(c),
        "moon" => x_moon(c),
        "quote" => x_quote(c),
        "notifs" => x_notifs(c),
        _ => return false,
    }
    true
}
