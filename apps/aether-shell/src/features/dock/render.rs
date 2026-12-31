//! Drawing one window of the taskbar, and telling screen readers what is on it.

use aether_shell_rt::bar::{ITEMS, WG_HOVER, WG_PILL, layer_present};
use aether_shell_rt::drawing::{MEMDC, TF_GLYPH_SM, create_target, ensure_mem};
use aether_shell_rt::mica::{mica_begin, mica_fill, surface};
use aether_shell_rt::prelude::*;
use aether_shell_rt::widgets::widget_draw;
use crate::features::dock::state::DOCK_HX;

/// The widget being pressed or dragged; -1 = none.
use aether_core::few::SortFew;
use crate::bar_fields::{shape, Look};
use aether_shell_rt::prefs::look;
use windows::Win32::Foundation::{HWND, RECT};
use aether_shell_rt::win::sf;
use aether_shell_rt::bar::{G_COUNT, NITEMS};
use aether_shell_rt::prefs::MODE;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::battery::BAT;
use aether_shell_rt::volume::{MUTE, VOL};
use aether_shell_rt::bar::{IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN, IT_MEDIA_NEXT, IT_MEDIA_PLAY, IT_MEDIA_PREV, IT_NET, IT_SEARCH, IT_START, IT_TASKVIEW, IT_TCLOCK, IT_USB, IT_VOL, MODE_CLASSIC, MODE_SEGMENTED, NBOTTOM, P_TOP};
use aether_shell_rt::clock::TIME;
use windows::core::w;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use aether_shell_rt::win::w12_invalidate;
use crate::features::dock::state::{DRAG_ITEM, DRAG_ON};
use aether_shell_rt::drawing::{fill_rr, glyph, rf, rgba};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::theme::LIGHT;
use aether_shell_rt::drawing::RT;

/// draws one pill (bar, dock, top pill or widget) on its layered window.
pub fn render_pill(h: HWND, pi: i32) {
    unsafe {
        let _ = RemovePropW(h, w!("w12p"));
    }
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut wr);
    }
    let w = wr.right - wr.left;
    let ht = wr.bottom - wr.top;
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if w <= 0 || ht <= 0 || !unsafe { IsWindowVisible(h) }.as_bool() {
        return;
    }
    ensure_mem(w, ht);
    let brc = RECT { left: 0, top: 0, right: w, bottom: ht };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    let fw = w as f32;
    let fh = ht as f32;
    let widget = crate::features::bar_place::wg_idx(pi) >= 0;
    // Dock and Segmented pills are rounded by about 1/3 of their height; Classic stays a straight bar without
    // corners, and so does an upper bar in one piece that touches the edges.
    let classic = MODE.get() == MODE_CLASSIC && pi == 0 || crate::features::bar_place::split() && pi == 2 && crate::features::bar_place::top_gap() == 0 && !crate::features::bar_place::top_groups();
    let ws = if widget { crate::features::bar_place::wg_scale(pi) } else { 1.0 };
    let wg_st = if widget { crate::shell::widgets::wg_style(pi) } else { Default::default() };
    let mac_lay = if !widget && !classic && pi < NBOTTOM {
        super::magnify::compute_mac_dock_layout(pi, fw, fh)
    } else {
        None
    };
    let bar_h_vis = mac_lay.as_ref().map_or(fh, |m| m.bar.bottom - m.bar.top);
    let bar_w_vis = mac_lay.as_ref().map_or(fw, |m| m.bar.right - m.bar.left);
    let rad = if widget {
        sf(wg_st.corners.radius_dips()) * ws
    } else if pi >= P_TOP {
        sf(18.0)
    } else if classic {
        0.0
    } else {
        // The upper bar gets the same corners as the dock, as far as its height allows.
        let of = if crate::features::bar_place::split() && pi == 2 { crate::features::bar_place::bar_h() as f32 } else { bar_h_vis.min(bar_w_vis) };
        (of * 0.5 * aether_shell_rt::prefs::BAR_ROUND.get() as f32 / 100.0).min(bar_h_vis * 0.5).round()
    };
    mica_begin(h, &wr);
    let pal = *PALETTE.borrow();
    if classic {
        let tb_fill = crate::features::glass::taskbar_backdrop_fill();
        if look(Look::Behind) == 0 && !crate::features::wallpaper::programs::wallapps_live_here() {
            crate::features::glass::live_glass_capture(false);
            crate::features::glass::live_glass_fill(0.0, 0.0, fw, fh, 0.0);
        } else if crate::features::glass::taskbar_wants_static_mica() {
            mica_fill(0.0, 0.0, fw, fh, 0.0);
        }
        if tb_fill.a > 0.005 {
            fill_rr(0.0, 0.0, fw, fh, 0.0, tb_fill, 1.0);
        }
        let line = if !LIGHT.get() { rgba(255, 255, 255, 0.14) } else { pal.line };
        let ly = if crate::features::bar_place::bar_on_top() { fh - 1.0 } else { 0.0 }; // the line faces the desktop
        match crate::features::bar_place::side_of(pi) {
            0 => fill_rr(0.0, ly, fw, ly + 1.0, 0.0, line, 1.0),
            1 => fill_rr(fw - 1.0, 0.0, fw, fh, 0.0, line, 1.0),
            _ => fill_rr(0.0, 0.0, 1.0, fh, 0.0, line, 1.0),
        }
    } else if widget {
        crate::shell::widgets::widget_draw_backdrop(pi, fw, fh, rad, WG_HOVER.get() == pi || WG_PILL.get() == pi);
    } else if let Some(ref ml) = mac_lay {
        let on_it: Vec<(i32, f32, f32)> = {
            let v = ITEMS.borrow();
            ml.items.iter().filter_map(|(i, g)| v.get(*i as usize).map(|it| (it.ty, g.at, g.len))).collect()
        };
        super::surface::bar_shape(pi, ml.bar, rad, &on_it);
    } else if pi < NBOTTOM {
        let mut on_it: Vec<(i32, f32, f32)> = {
            let v = ITEMS.borrow();
            v.iter().take(NITEMS.get().max(0) as usize).filter(|i| i.pill == pi).map(|i| (i.ty, i.dx, i.w)).collect()
        };
        on_it.sort_few_by(|a, b| a.1.total_cmp(&b.1));
        super::surface::bar_shape(pi, rf(0.0, 0.0, fw, fh), rad, &on_it);
    } else {
        surface(0.0, 0.0, fw, fh, rad, pal.veil);
    }
    if widget {
        // The content is drawn at its basic size and scaled by a Direct2D transform: DirectWrite text stays sharp.
        let sc = Matrix3x2 { M11: ws, M12: 0.0, M21: 0.0, M22: ws, M31: 0.0, M32: 0.0 };
        let id = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
        unsafe { rt.SetTransform(&sc) };
        widget_draw(pi, fw / ws, fh / ws);
        unsafe { rt.SetTransform(&id) };
        if crate::shell::widgets::wg_is_edit_mode() {
            // In Desktop Edit Mode: always show accent corner resize grip, plus the buttons at the top right.
            let gx = fw - sf(9.0);
            let gy = fh - sf(9.0);
            for k in 0..3 {
                for j in 0..=k {
                    let dx = gx - (k - j) as f32 * sf(4.5);
                    let dy = gy - j as f32 * sf(4.5);
                    fill_rr(dx - sf(1.4), dy - sf(1.4), dx + sf(1.4), dy + sf(1.4), sf(1.4), pal.accent, 0.95);
                }
            }
            // Options, copy, remove. A soft disc keeps them readable on pictures.
            for (r, g) in crate::shell::widgets::wg_tool_rects(fw).iter().zip([0xE713u16, 0xE8C8, 0xE711]) {
                let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
                fill_rr(r.left, r.top, r.right, r.bottom, (r.right - r.left) * 0.5, if LIGHT.get() { rgba(255, 255, 255, 0.94) } else { rgba(44, 46, 56, 0.94) }, 1.0);
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(7.5), pal.text, 1.0);
            }
        }
    } else if let Some(ref ml) = mac_lay {
        let lies = crate::features::bar_place::side_of(pi) == 0;
        let b = ml.bar;
        let one = |i: i32, g: &crate::dock_wave::Grown| {
            if lies {
                super::draw_item::draw_item_at_ex(i, g.at, g.len, b.top, b.bottom, Some(g.by));
            } else {
                super::draw_item::draw_item_at_ex(i, b.left, b.right - b.left, g.at, g.at + g.len, Some(g.by));
            }
        };
        let held = |i: i32| DRAG_ON.get() && i == DRAG_ITEM.get();
        ml.items.iter().filter(|(i, _)| !held(*i)).for_each(|(i, g)| one(*i, g));
        // The one that is dragged lies on top.
        ml.items.iter().filter(|(i, _)| held(*i)).for_each(|(i, g)| one(*i, g));
        if pi < NBOTTOM && crate::shell::widgets::wg_is_edit_mode() {
            crate::shell::widgets::bar_edit_overlay(pi, fw, fh);
        }
        if (pi == 0 && crate::features::bar_place::dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let (bw, bh) = (b.right - b.left, b.bottom - b.top);
            for x in ml.sep.iter().take(super::place::NSEP.get().clamp(0, G_COUNT) as usize) {
                let x = x.round();
                if lies {
                    fill_rr(x, b.top + (bh * 0.24).round(), x + 1.0, b.top + (bh * 0.76).round(), 0.0, pal.sep, 1.0);
                } else {
                    fill_rr(b.left + (bw * 0.24).round(), x, b.left + (bw * 0.76).round(), x + 1.0, 0.0, pal.sep, 1.0);
                }
            }
        }
    } else {
        let n = NITEMS.get();
        let pills: Vec<i32> = {
            let v = ITEMS.borrow();
            (0..n).map(|i| v.get(i as usize).map_or(-1, |it| it.pill)).collect()
        };
        for i in 0..n {
            if pills[i as usize] == pi && !(DRAG_ON.get() && i == DRAG_ITEM.get()) {
                super::draw_item::draw_item_in(i, fw, fh);
            }
        }
        if DRAG_ON.get() && super::drag::DRAG_PILL.get() == pi && DRAG_ITEM.get() >= 0 {
            super::draw_item::draw_item_in(DRAG_ITEM.get(), fw, fh); // the dragged icon goes on top
        }
        if pi < NBOTTOM && crate::shell::widgets::wg_is_edit_mode() {
            crate::shell::widgets::bar_edit_overlay(pi, fw, fh);
        }
        if (pi == 0 && crate::features::bar_place::dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let sep = super::place::SEP_X.get();
            for s in 0..super::place::NSEP.get() {
                let sx = sep[s as usize].round();
                if crate::features::bar_place::side_of(pi) != 0 {
                    fill_rr((fw * 0.24).round(), sx, (fw * 0.76).round(), sx + 1.0, 0.0, pal.sep, 1.0);
                    continue;
                }
                fill_rr(sx, (fh * 0.24).round(), sx + 1.0, (fh * 0.76).round(), 0.0, pal.sep, 1.0);
            }
        }
        if ((pi == 0 && crate::features::bar_place::dock_look()) || (pi < NBOTTOM && MODE.get() == MODE_SEGMENTED))
            && crate::features::dock::state::DOCK_HPILL.get() == pi
            && DOCK_HX.get() >= 0.0
            && crate::features::bar_place::side_of(pi) == 0
            && look(Look::Shape) == shape::CAPSULE
        {
            super::surface::dock_rim(fw, fh, rad);
        }
    }
    if let Err(e) = unsafe { rt.EndDraw(None, None) } {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            w12_invalidate(h, None, false);
            return;
        }
    }
    layer_present(h, &wr, if widget { wg_st.window_alpha() } else { 255 });
    if widget {
        crate::shell::widgets::widget_tell(h, pi);
    } else {
        aether_shell_rt::win::tell(h, || taskbar_uia_items(pi, fw, fh));
    }
    if pi < NBOTTOM {
        super::mirror::show(pi, &wr, 255);
    }
}

/// Exposes interactive taskbar pill buttons to Windows UI Automation (Narrator / NVDA).
/// Zero cost while `!aether_core::uia::asked()`.
fn taskbar_uia_items(pi: i32, fw: f32, fh: f32) -> Vec<aether_core::uia::Item> {
    use aether_core::uia::{id_of, Item as UiaItem, Role};
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let apps = APPS.borrow();
    let side = crate::features::bar_place::side_of(pi);
    let amount = |name: &str, v: i32| {
        let name = crate::lang::tr(name);
        if v < 0 { name.into_owned() } else { format!("{name}, {v}%") }
    };
    let mut out = Vec::new();
    for (idx, it) in items.iter().take(n).enumerate() {
        if it.pill != pi || it.w <= 1.0 {
            continue;
        }
        let area = if side == 2 || side == 3 {
            [0.0, it.x, fw, it.x + it.w]
        } else {
            [it.x, 0.0, it.x + it.w, fh]
        };
        let label: String = match it.ty {
            IT_START => "Start".into(),
            IT_SEARCH => "Search".into(),
            IT_TASKVIEW => "Task View".into(),
            IT_APP => apps
                .get(it.app as usize)
                .map(|a| {
                    if a.name.is_empty() { "Application".to_string() } else { a.name.clone() }
                })
                .unwrap_or_else(|| "Application".into()),
            IT_VOL if MUTE.get() => format!("{}, {}", crate::lang::tr("Volume"), crate::lang::tr("Muted")),
            IT_VOL => amount("Volume", VOL.get()),
            IT_NET => "Network".into(),
            IT_BAT => amount("Battery", BAT.get()),
            IT_BELL => "Notifications".into(),
            IT_CHEV => "System tray overflow".into(),
            IT_USB => "Safely remove hardware".into(),
            IT_CLOCK | IT_TCLOCK => {
                let t = TIME.borrow();
                if t.is_empty() { "Clock".into() } else { format!("Clock, {t}") }
            }
            IT_MEDIA_MAIN => "Now Playing".into(),
            IT_MEDIA_PREV => "Previous track".into(),
            IT_MEDIA_PLAY => "Play or pause".into(),
            IT_MEDIA_NEXT => "Next track".into(),
            _ => String::new(),
        };
        let item = UiaItem::new(id_of(&("tb", pi, idx, it.ty, it.app)), Role::Button, area);
        // A clock, a song or a widget reads best as it is written; on the others there is at most a small number.
        let written = label.is_empty() || matches!(it.ty, IT_CLOCK | IT_TCLOCK | IT_MEDIA_MAIN);
        out.push(if written { item.named(&label) } else { item.called(&label) });
    }
    out
}
