/// Paint the entire 3-Panel Desktop Studio (Top Bar, Left Widgets/Taskbar Panel, Right Properties Panel,
/// Center-Bottom Stage Frame + Selected Widget Accent Highlight, and Bottom Hint) onto `Canvas`.
fn studio_paint(
    c: &aether_core::canvas::Canvas,
    w_dip: f32,
    h_dip: f32,
    k: f32,
    now: Pose,
    to: Pose,
    mon: RECT,
    leaving: bool,
) {
    use aether_core::canvas::{Color, Font, Rect as CR};

    let dark = !LIGHT.get();
    c.backdrop(dark);

    // Independent open/drawer progress: toggling Library or Inspector NEVER fades or closes the Studio!
    let (left_open, right_open, presets_open, bottom_collapsed, open_a, left_a, right_a) = {
        let st = STUDIO.borrow();
        (st.left_open, st.right_open, st.presets_open, st.bottom_collapsed, st.open_anim, st.left_anim, st.right_anim)
    };
    let ease = if leaving {
        open_a.clamp(0.0, 1.0)
    } else {
        1.0 - (1.0 - open_a.clamp(0.0, 1.0)).powi(3)
    };
    if ease <= 0.01 {
        return;
    }

    let lay = studio_layout_now(w_dip, h_dip);
    let lay_full = studio_compute_layout_ex(w_dip, h_dip, true, true, presets_open, bottom_collapsed);
    let left_ease = 1.0 - (1.0 - left_a.clamp(0.0, 1.0)).powi(3);
    let right_ease = 1.0 - (1.0 - right_a.clamp(0.0, 1.0)).powi(3);
    let pal = *PALETTE.borrow();
    let acc = Color { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 1.0 };
    let on_acc = if 0.299 * acc.r + 0.587 * acc.g + 0.114 * acc.b > 0.62 {
        Color { r: 0.06, g: 0.07, b: 0.10, a: 1.0 }
    } else {
        Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
    };
    let ink = |a: f32| {
        if dark {
            Color { r: 1.0, g: 1.0, b: 1.0, a: a * ease }
        } else {
            Color { r: 0.07, g: 0.09, b: 0.14, a: a * ease }
        }
    };
    let panel_bg = if dark {
        Color { r: 0.105, g: 0.112, b: 0.135, a: 0.94 * ease }
    } else {
        Color { r: 0.975, g: 0.980, b: 0.992, a: 0.95 * ease }
    };
    let card_bg = if dark {
        Color { r: 0.155, g: 0.165, b: 0.198, a: 0.95 * ease }
    } else {
        Color { r: 1.0, g: 1.0, b: 1.0, a: 0.98 * ease }
    };
    let chip_bg = if dark {
        Color { r: 0.185, g: 0.198, b: 0.238, a: 0.95 * ease }
    } else {
        Color { r: 0.915, g: 0.925, b: 0.950, a: 0.98 * ease }
    };
    let chip_hov = if dark {
        Color { r: 0.245, g: 0.262, b: 0.312, a: 0.98 * ease }
    } else {
        Color { r: 0.855, g: 0.870, b: 0.910, a: 0.98 * ease }
    };
    let border_c = ink(if dark { 0.13 } else { 0.12 });
    let acc_a = |a: f32| Color { r: acc.r, g: acc.g, b: acc.b, a: a * ease };

    let f_title = Font::new("Segoe UI Variable Display", 14.5, 600, true, k);
    let f_sec = Font::new("Segoe UI Variable Text", 11.0, 600, true, k);
    let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, k);
    let f_body = Font::new("Segoe UI Variable Text", 11.5, 400, true, k);
    let f_sm = Font::new("Segoe UI Variable Text", 10.5, 400, true, k);
    let f_glyph = Font::new("Segoe Fluent Icons", 13.0, 400, true, k);
    let f_glyph_sm = Font::new("Segoe Fluent Icons", 10.5, 400, true, k);

    let hov = STUDIO.borrow().hover.clone();
    let mut hits: Vec<(CR, StudioHit)> = Vec::with_capacity(96);
    let is_hov = |id: &StudioHit| hov.as_ref() == Some(id);

    // Smooth independent slide-in offsets for Top Bar, Left Library Drawer, and Right Inspector!
    let top_dy = -(1.0 - ease) * 56.0;
    let left_dx = -(1.0 - left_ease) * (lay_full.left.right + 22.0);
    let right_dx = (1.0 - right_ease) * (w_dip - lay_full.right.left + 22.0);
    let bar_mode = GAL_CAT.get() == SEC_BAR;

    // ------------------------------------------------------------------ 1. TOP STUDIO HEADER BAR
    let top_r = studio_offset_rect(lay.top, 0.0, top_dy);
    c.fill(top_r, 0.0, panel_bg);
    c.line(top_r.left, top_r.bottom - 1.0, top_r.right, top_r.bottom - 1.0, border_c, 1.0);

    // Mode segmented switch: Widgets | Taskbar
    let seg_r = CR { left: 14.0, top: top_r.top + 9.0, right: if bar_here() { 216.0 } else { 116.0 }, bottom: top_r.top + 43.0 };
    c.fill(seg_r, 10.0, chip_bg);
    let w_btn = CR { left: seg_r.left + 3.0, top: seg_r.top + 3.0, right: seg_r.left + 99.0, bottom: seg_r.bottom - 3.0 };
    let w_on = !bar_mode;
    if w_on || is_hov(&StudioHit::ModeWidgets) {
        c.fill(w_btn, 8.0, if w_on { acc_a(1.0) } else { chip_hov });
    }
    let w_ink = if w_on { Color { a: ease, ..on_acc } } else { ink(0.92) };
    c.text("\u{F246}", &f_glyph_sm, CR { left: w_btn.left + 10.0, top: w_btn.top, right: w_btn.left + 28.0, bottom: w_btn.bottom }, w_ink);
    c.text(&crate::lang::tr("Widgets"), &f_btn, CR { left: w_btn.left + 30.0, top: w_btn.top, right: w_btn.right - 6.0, bottom: w_btn.bottom }, w_ink);
    hits.push((w_btn, StudioHit::ModeWidgets));

    if bar_here() {
        let t_btn = CR { left: w_btn.right + 4.0, top: seg_r.top + 3.0, right: seg_r.right - 3.0, bottom: seg_r.bottom - 3.0 };
        let t_on = bar_mode;
        if t_on || is_hov(&StudioHit::ModeTaskbar) {
            c.fill(t_btn, 8.0, if t_on { acc_a(1.0) } else { chip_hov });
        }
        let t_ink = if t_on { Color { a: ease, ..on_acc } } else { ink(0.92) };
        c.text("\u{E7C4}", &f_glyph_sm, CR { left: t_btn.left + 10.0, top: t_btn.top, right: t_btn.left + 28.0, bottom: t_btn.bottom }, t_ink);
        c.text(&crate::lang::tr("Taskbar"), &f_btn, CR { left: t_btn.left + 30.0, top: t_btn.top, right: t_btn.right - 6.0, bottom: t_btn.bottom }, t_ink);
        hits.push((t_btn, StudioHit::ModeTaskbar));
    }

    // Right-aligned action buttons: Undo, Redo, Layouts, Cancel, Done
    let (can_undo, can_redo) = {
        let h = HISTORY.borrow();
        (h.can_undo(&desk_now()), h.can_redo())
    };
    let mut rx = w_dip - 14.0;
    let draw_top_btn = |rx: &mut f32, hit: StudioHit, glyph: &str, label: &str, primary: bool, enabled: bool, hits: &mut Vec<(CR, StudioHit)>| {
        let tw = if label.is_empty() { 0.0 } else { c.text_w(&crate::lang::tr(label), &f_btn) };
        let bw = if label.is_empty() { 34.0 } else { tw + if glyph.is_empty() { 24.0 } else { 42.0 } };
        let br = CR { left: *rx - bw, top: top_r.top + 10.0, right: *rx, bottom: top_r.top + 42.0 };
        let hot = enabled && is_hov(&hit);
        let bg = if primary {
            acc_a(if hot { 0.88 } else { 1.0 })
        } else if hot {
            chip_hov
        } else {
            chip_bg
        };
        let fg = if primary {
            Color { a: ease, ..on_acc }
        } else {
            ink(if enabled { 0.92 } else { 0.35 })
        };
        c.fill(br, 8.0, bg);
        if label.is_empty() {
            c.text(glyph, &f_glyph_sm, CR { left: br.left + 11.0, top: br.top, right: br.right, bottom: br.bottom }, fg);
        } else {
            let mut tx = br.left + 12.0;
            if !glyph.is_empty() {
                c.text(glyph, &f_glyph_sm, CR { left: tx, top: br.top, right: tx + 16.0, bottom: br.bottom }, fg);
                tx += 18.0;
            }
            c.text(&crate::lang::tr(label), &f_btn, CR { left: tx, top: br.top, right: br.right - 8.0, bottom: br.bottom }, fg);
        }
        if enabled {
            hits.push((br, hit));
        }
        *rx = br.left - 7.0;
    };
    draw_top_btn(&mut rx, StudioHit::Done, "\u{E73E}", "Done", true, true, &mut hits);
    draw_top_btn(&mut rx, StudioHit::Cancel, "", "Cancel", false, true, &mut hits);
    rx -= 6.0;
    draw_top_btn(&mut rx, StudioHit::Layouts, "\u{F0E2}", "Layouts", false, true, &mut hits);
    draw_top_btn(&mut rx, StudioHit::Redo, "\u{E7A6}", "", false, can_redo, &mut hits);
    draw_top_btn(&mut rx, StudioHit::Undo, "\u{E7A7}", "", false, can_undo, &mut hits);

    // Center live status message in Top Bar
    let note = GAL_NOTE.borrow().clone();
    let status_txt = if let Some(m) = bar_drag_note() {
        m.to_string()
    } else if !note.is_empty() {
        note
    } else if bar_mode {
        crate::lang::tr("Drag parts onto the taskbar or adjust settings on the right").into_owned()
    } else if left_open {
        crate::lang::tr("Studio Mode · Drag widgets onto the Live Desktop").into_owned()
    } else {
        crate::lang::tr("Expanded Canvas · Click Library to add widgets or parts").into_owned()
    };
    let st_l = seg_r.right + 16.0;
    let st_r = (rx - 10.0).max(st_l + 40.0);
    c.text(&status_txt, &f_body, CR { left: st_l, top: top_r.top + 4.0, right: st_r, bottom: top_r.bottom - 4.0 }, ink(0.72));

    // ------------------------------------------------------------------ 2. LEFT PANEL (COLLAPSIBLE LIBRARY DRAWER)
    if left_ease > 0.01 {
    let lp = studio_offset_rect(lay_full.left, left_dx, 0.0);
    c.fill(lp, 16.0, panel_bg);
    c.stroke(lp, 16.0, border_c, 1.0);

    let pad = 12.0;
    let lx0 = lp.left + pad;
    let lx1 = lp.right - pad;
    let mut ly = lp.top + 12.0;

    if bar_mode {
        c.text(&crate::lang::tr("Taskbar Parts"), &f_title, CR { left: lx0, top: ly, right: lx1, bottom: ly + 22.0 }, ink(0.95));
        ly += 24.0;
        c.text(&crate::lang::tr("Click to toggle or drag onto the taskbar"), &f_sm, CR { left: lx0, top: ly, right: lx1, bottom: ly + 16.0 }, ink(0.62));
        ly += 24.0;

        let list_top = ly;
        let list_bot = lp.bottom - 10.0;
        let view_h = (list_bot - list_top).max(40.0);
        let parts = bar_cards();
        let on_bits = bar_setup().on;
        let card_h = 84.0;
        let gap = 8.0;
        let total_h = parts.len() as f32 * (card_h + gap);
        let max_sc = (total_h - view_h).max(0.0);
        let scroll = if let Ok(mut st) = STUDIO.try_borrow_mut() {
            st.left_max = max_sc;
            st.left_scroll = aether_core::clamp_f32_safe(st.left_scroll, 0.0, max_sc);
            st.left_scroll
        } else {
            0.0
        };
        c.set_clip(Some(CR { left: lp.left + 4.0, top: list_top, right: lp.right - 4.0, bottom: list_bot }));
        for (i, part) in parts.iter().enumerate() {
            let cy = list_top + i as f32 * (card_h + gap) - scroll;
            if cy + card_h < list_top - 4.0 || cy > list_bot + 4.0 {
                continue;
            }
            let cr = CR { left: lx0, top: cy, right: lx1 - 6.0, bottom: cy + card_h };
            let active = !part.spacer() && (on_bits & part.bit() != 0);
            let hot = is_hov(&StudioHit::BarPart(i));
            c.fill(cr, 11.0, if hot { chip_hov } else { card_bg });
            c.stroke(cr, 11.0, if active { acc_a(0.9) } else { border_c }, if active { 1.5 } else { 1.0 });

            // Top miniature taskbar strip preview showing EXACTLY what this item looks like when added!
            let pv = CR { left: cr.left + 8.0, top: cr.top + 7.0, right: cr.right - 8.0, bottom: cr.top + 41.0 };
            let strip_bg = if dark {
                Color { r: 0.08, g: 0.09, b: 0.12, a: 0.94 * ease }
            } else {
                Color { r: 0.91, g: 0.93, b: 0.97, a: 0.96 * ease }
            };
            c.fill(pv, 8.0, strip_bg);
            c.stroke(pv, 8.0, if active { acc_a(0.45) } else { ink(0.09) }, 1.0);
            let pmx = (pv.left + pv.right) * 0.5;
            let pmy = (pv.top + pv.bottom) * 0.5;
            let pill_bg = if dark {
                Color { r: 0.18, g: 0.20, b: 0.25, a: 0.95 * ease }
            } else {
                Color { r: 1.0, g: 1.0, b: 1.0, a: 0.96 * ease }
            };
            if part.spacer() {
                let sp = CR { left: pv.left + 18.0, top: pmy - 9.0, right: pv.right - 18.0, bottom: pmy + 9.0 };
                c.stroke(sp, 6.0, acc_a(0.65), 1.2);
                c.text("\u{2190}   Flexible Space   \u{2192}", &f_sm, sp, acc_a(0.95));
            } else {
                match part {
                    bar_plan::Part::Line => {
                        c.fill(CR { left: pmx - 28.0, top: pmy - 8.0, right: pmx - 12.0, bottom: pmy + 8.0 }, 4.0, chip_bg);
                        c.fill(CR { left: pmx - 1.0, top: pv.top + 6.0, right: pmx + 1.0, bottom: pv.bottom - 6.0 }, 1.0, acc_a(0.95));
                        c.fill(CR { left: pmx + 12.0, top: pmy - 8.0, right: pmx + 28.0, bottom: pmy + 8.0 }, 4.0, chip_bg);
                    }
                    bar_plan::Part::Music => {
                        let mp = CR { left: pv.left + 12.0, top: pmy - 11.0, right: pv.right - 12.0, bottom: pmy + 11.0 };
                        c.fill(mp, 6.0, pill_bg);
                        c.fill(CR { left: mp.left + 4.0, top: mp.top + 3.0, right: mp.left + 20.0, bottom: mp.bottom - 3.0 }, 4.0, acc_a(0.85));
                        c.text("Now Playing", &f_sm, CR { left: mp.left + 25.0, top: mp.top, right: mp.right - 34.0, bottom: mp.bottom }, ink(0.92));
                        c.text("\u{E768}", &f_glyph_sm, CR { left: mp.right - 22.0, top: mp.top, right: mp.right - 6.0, bottom: mp.bottom }, acc_a(1.0));
                    }
                    bar_plan::Part::Event => {
                        let ep = CR { left: pv.left + 14.0, top: pmy - 11.0, right: pv.right - 14.0, bottom: pmy + 11.0 };
                        c.fill(ep, 6.0, pill_bg);
                        c.fill(CR { left: ep.left + 6.0, top: ep.top + 5.0, right: ep.left + 9.0, bottom: ep.bottom - 5.0 }, 1.5, acc_a(1.0));
                        c.text("14:00  Team Sync", &f_sm, CR { left: ep.left + 15.0, top: ep.top, right: ep.right - 6.0, bottom: ep.bottom }, ink(0.92));
                    }
                    bar_plan::Part::Timer => {
                        let tp = CR { left: pmx - 46.0, top: pmy - 11.0, right: pmx + 46.0, bottom: pmy + 11.0 };
                        c.fill(tp, 11.0, pill_bg);
                        c.circle(tp.left + 13.0, pmy, 5.0, Color { r: 0.96, g: 0.62, b: 0.14, a: ease });
                        c.text("24:59", &f_sm, CR { left: tp.left + 24.0, top: tp.top, right: tp.right - 8.0, bottom: tp.bottom }, ink(0.95));
                    }
                    bar_plan::Part::Speed => {
                        let sp = CR { left: pv.left + 14.0, top: pmy - 11.0, right: pv.right - 14.0, bottom: pmy + 11.0 };
                        c.fill(sp, 6.0, pill_bg);
                        c.text("\u{2193} 42 MB/s   \u{2191} 12 MB/s", &f_sm, CR { left: sp.left + 8.0, top: sp.top, right: sp.right - 8.0, bottom: sp.bottom }, Color { r: 0.06, g: 0.72, b: 0.50, a: ease });
                    }
                    bar_plan::Part::Stat => {
                        let sp = CR { left: pv.left + 14.0, top: pmy - 11.0, right: pv.right - 14.0, bottom: pmy + 11.0 };
                        c.fill(sp, 6.0, pill_bg);
                        c.text("CPU 34%  ·  RAM 62%", &f_sm, CR { left: sp.left + 8.0, top: sp.top, right: sp.right - 8.0, bottom: sp.bottom }, Color { r: 0.23, g: 0.51, b: 0.96, a: ease });
                    }
                    bar_plan::Part::Weather => {
                        let wp = CR { left: pv.left + 14.0, top: pmy - 11.0, right: pv.right - 14.0, bottom: pmy + 11.0 };
                        c.fill(wp, 6.0, pill_bg);
                        c.circle(wp.left + 14.0, pmy, 6.0, Color { r: 0.98, g: 0.76, b: 0.18, a: ease });
                        c.text("26\u{00B0}C  Partly Sunny", &f_sm, CR { left: wp.left + 26.0, top: wp.top, right: wp.right - 6.0, bottom: wp.bottom }, ink(0.94));
                    }
                    bar_plan::Part::Bin => {
                        let bp = CR { left: pmx - 42.0, top: pmy - 11.0, right: pmx + 42.0, bottom: pmy + 11.0 };
                        c.fill(bp, 6.0, pill_bg);
                        c.text("\u{E74D}", &f_glyph_sm, CR { left: bp.left + 8.0, top: bp.top, right: bp.left + 26.0, bottom: bp.bottom }, acc_a(1.0));
                        c.text("Bin (3)", &f_sm, CR { left: bp.left + 28.0, top: bp.top, right: bp.right - 6.0, bottom: bp.bottom }, ink(0.92));
                    }
                    bar_plan::Part::Desktop => {
                        let dp = CR { left: pv.left + 14.0, top: pmy - 11.0, right: pv.right - 14.0, bottom: pmy + 11.0 };
                        c.fill(dp, 6.0, pill_bg);
                        c.fill(CR { left: dp.right - 10.0, top: dp.top + 3.0, right: dp.right - 4.0, bottom: dp.bottom - 3.0 }, 2.0, acc_a(0.95));
                        c.text("Peek Desktop", &f_sm, CR { left: dp.left + 10.0, top: dp.top, right: dp.right - 16.0, bottom: dp.bottom }, ink(0.90));
                    }
                    _ => {
                        let gp = CR { left: pmx - 16.0, top: pmy - 11.0, right: pmx + 16.0, bottom: pmy + 11.0 };
                        c.fill(gp, 6.0, pill_bg);
                        c.text("\u{E71D}", &f_glyph_sm, gp, acc_a(1.0));
                    }
                }
            }

            let info = part.info();
            let title_str = if matches!(part, bar_plan::Part::Weather) {
                "Smart Widget Slot"
            } else {
                info.title
            };
            let sub_txt = if part.spacer() {
                "Flexible space between items"
            } else if matches!(part, bar_plan::Part::Weather) {
                "Weather, CPU, Net, Timer stack"
            } else if active {
                "Shown on taskbar"
            } else {
                "Click or drag to taskbar"
            };
            c.text(&crate::lang::tr(title_str), &f_btn, CR { left: cr.left + 10.0, top: cr.top + 44.0, right: cr.right - 64.0, bottom: cr.top + 63.0 }, ink(0.95));
            c.text(&crate::lang::tr(sub_txt), &f_sm, CR { left: cr.left + 10.0, top: cr.top + 62.0, right: cr.right - 64.0, bottom: cr.bottom - 4.0 }, ink(0.62));
            let badge = CR { left: cr.right - 58.0, top: cr.top + 51.0, right: cr.right - 8.0, bottom: cr.top + 71.0 };
            c.fill(badge, 9.0, if active { acc_a(0.22) } else { chip_bg });
            let blbl = if active { "Added" } else { "+ Add" };
            c.text(&crate::lang::tr(blbl), &f_sm, CR { left: badge.left + 8.0, top: badge.top, right: badge.right, bottom: badge.bottom }, if active { acc_a(1.0) } else { ink(0.75) });
            hits.push((cr, StudioHit::BarPart(i)));
        }
        c.set_clip(None);
        if max_sc > 1.0 {
            let sb_h = (view_h * view_h / (view_h + max_sc)).clamp(28.0, view_h);
            let sb_y = list_top + (view_h - sb_h) * (scroll / max_sc);
            c.fill(CR { left: lp.right - 7.0, top: sb_y, right: lp.right - 3.5, bottom: sb_y + sb_h }, 2.0, ink(0.28));
        }
    } else {
        let active_n = studio_active_widget_ids().len();
        c.text(&crate::lang::tr("Widgets"), &f_title, CR { left: lx0, top: ly, right: lx1 - 64.0, bottom: ly + 22.0 }, ink(0.95));
        let cnt_txt = format!("{active_n} {}", crate::lang::tr("active"));
        let cnt_w = c.text_w(&cnt_txt, &f_sm) + 14.0;
        let cnt_r = CR { left: lx1 - cnt_w, top: ly + 2.0, right: lx1, bottom: ly + 20.0 };
        c.fill(cnt_r, 9.0, acc_a(0.18));
        c.text(&cnt_txt, &f_sm, CR { left: cnt_r.left + 7.0, top: cnt_r.top, right: cnt_r.right, bottom: cnt_r.bottom }, acc_a(1.0));
        ly += 28.0;

        // Search box
        let sr = CR { left: lx0, top: ly, right: lx1, bottom: ly + 30.0 };
        c.fill(sr, 9.0, chip_bg);
        let find = GAL_FIND.borrow().clone();
        c.stroke(sr, 9.0, if !find.is_empty() { acc_a(0.85) } else { border_c }, 1.0);
        c.text("\u{E721}", &f_glyph_sm, CR { left: sr.left + 9.0, top: sr.top, right: sr.left + 26.0, bottom: sr.bottom }, ink(0.60));
        if find.is_empty() {
            c.text(&crate::lang::tr("Type to search..."), &f_body, CR { left: sr.left + 28.0, top: sr.top, right: sr.right - 8.0, bottom: sr.bottom }, ink(0.50));
        } else {
            c.text(&find, &f_body, CR { left: sr.left + 28.0, top: sr.top, right: sr.right - 8.0, bottom: sr.bottom }, ink(0.95));
        }
        hits.push((sr, StudioHit::Search));
        ly += 38.0;

        // Category filter chips (2 clean wrapped rows of 4)
        let cur_cat = GAL_CAT.get();
        let chip_gap = 5.0;
        let chip_w = ((lx1 - lx0) - 3.0 * chip_gap) / 4.0;
        for (idx, (name, sec_id)) in STUDIO_CATS.iter().enumerate() {
            let row = idx / 4;
            let col = idx % 4;
            let cr = CR {
                left: lx0 + col as f32 * (chip_w + chip_gap),
                top: ly + row as f32 * 26.0,
                right: lx0 + col as f32 * (chip_w + chip_gap) + chip_w,
                bottom: ly + row as f32 * 26.0 + 22.0,
            };
            let on = cur_cat == *sec_id;
            let hot = is_hov(&StudioHit::Cat(*sec_id));
            c.fill(cr, 7.0, if on { acc_a(0.95) } else if hot { chip_hov } else { chip_bg });
            let txt = crate::lang::tr(name);
            let tw = c.text_w(&txt, &f_sm);
            let tx = (cr.left + (chip_w - tw).max(4.0) * 0.5).max(cr.left + 3.0);
            c.text(&txt, &f_sm, CR { left: tx, top: cr.top, right: cr.right - 2.0, bottom: cr.bottom }, if on { Color { a: ease, ..on_acc } } else { ink(0.84) });
            hits.push((cr, StudioHit::Cat(*sec_id)));
        }
        ly += 58.0;

        // Scrollable 2-column visual widget gallery with miniature live previews + Store link footer
        let list_top = ly;
        let list_bot = lp.bottom - 44.0;
        let view_h = (list_bot - list_top).max(40.0);
        let cards = gallery_section(gallery_cards(), cur_cat, &find);
        let sel_id = STUDIO.borrow().selected.clone();
        let cols = 2usize;
        let gap = 8.0;
        let col_w = ((lx1 - lx0 - 8.0) - gap) / cols as f32;
        let card_h = 98.0;
        let rows_n = cards.len().div_ceil(cols);
        let total_h = rows_n as f32 * (card_h + gap);
        let max_sc = (total_h - view_h).max(0.0);
        let scroll = if let Ok(mut st) = STUDIO.try_borrow_mut() {
            st.left_max = max_sc;
            st.left_scroll = aether_core::clamp_f32_safe(st.left_scroll, 0.0, max_sc);
            st.left_scroll
        } else {
            0.0
        };

        c.set_clip(Some(CR { left: lp.left + 4.0, top: list_top, right: lp.right - 4.0, bottom: list_bot }));
        if cards.is_empty() {
            let empty_msg = if find.is_empty() { "No widgets in this group" } else { "No widget found" };
            c.text(&crate::lang::tr(empty_msg), &f_body, CR { left: lx0 + 8.0, top: list_top + 16.0, right: lx1 - 8.0, bottom: list_top + 40.0 }, ink(0.55));
        }
        for (i, card) in cards.iter().enumerate() {
            let row = i / cols;
            let col = i % cols;
            let cx = lx0 + col as f32 * (col_w + gap);
            let cy = list_top + row as f32 * (card_h + gap) - scroll;
            if cy + card_h < list_top - 4.0 || cy > list_bot + 4.0 {
                continue;
            }
            let cr = CR { left: cx, top: cy, right: cx + col_w, bottom: cy + card_h };
            let is_sel = sel_id.as_deref().is_some_and(|s| wg_kind(s) == card.id);
            let hot = is_hov(&StudioHit::LeftCard(i));
            c.fill(cr, 12.0, if hot { chip_hov } else { card_bg });
            c.stroke(cr, 12.0, if is_sel { acc_a(1.0) } else if card.on { acc_a(0.45) } else { border_c }, if is_sel { 1.8 } else { 1.0 });

            // Visual miniature widget preview box (top 58px of tile)
            let pv = CR { left: cr.left + 7.0, top: cr.top + 7.0, right: cr.right - 7.0, bottom: cr.top + 65.0 };
            c.fill(pv, 8.0, if dark { Color { r: 0.08, g: 0.09, b: 0.12, a: 0.90 * ease } } else { Color { r: 0.92, g: 0.94, b: 0.98, a: 0.95 * ease } });
            c.stroke(pv, 8.0, ink(0.08), 1.0);
            let pw = pv.right - pv.left;
            let ph = pv.bottom - pv.top;
            let pmx = (pv.left + pv.right) * 0.5;
            let pmy = (pv.top + pv.bottom) * 0.5;
            match card.id.as_str() {
                "flipclock" => {
                    // Frameless mechanical flip tiles (04 : 11) with center hinge line — no outer box!
                    let b1 = CR { left: pmx - 32.0, top: pmy - 16.0, right: pmx - 4.0, bottom: pmy + 16.0 };
                    let b2 = CR { left: pmx + 4.0, top: pmy - 16.0, right: pmx + 32.0, bottom: pmy + 16.0 };
                    let tile = Color { r: 0.14, g: 0.15, b: 0.19, a: 0.96 * ease };
                    c.fill(b1, 5.0, tile);
                    c.fill(b2, 5.0, tile);
                    c.text("04", &f_btn, b1, Color { r: 0.98, g: 0.98, b: 1.0, a: ease });
                    c.text("11", &f_btn, b2, Color { r: 0.98, g: 0.98, b: 1.0, a: ease });
                    c.line(b1.left, pmy, b1.right, pmy, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.55 * ease }, 1.0);
                    c.line(b2.left, pmy, b2.right, pmy, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.55 * ease }, 1.0);
                }
                "clock" => {
                    // Clean digital clock matching the actual desktop Digital Clock widget
                    c.text("12:45", &f_title, CR { left: pv.left + 8.0, top: pv.top + 8.0, right: pv.right - 8.0, bottom: pmy + 6.0 }, ink(0.96));
                    c.text("Mon, 28 Dec", &f_sm, CR { left: pv.left + 8.0, top: pmy + 5.0, right: pv.right - 8.0, bottom: pv.bottom - 6.0 }, acc_a(0.92));
                }
                "worldclock" => {
                    // Two compact city time rows matching World Clocks
                    c.text("NYC", &f_sm, CR { left: pv.left + 10.0, top: pv.top + 9.0, right: pmx, bottom: pmy - 1.0 }, ink(0.68));
                    c.text("09:45", &f_sm, CR { left: pmx, top: pv.top + 9.0, right: pv.right - 10.0, bottom: pmy - 1.0 }, ink(0.95));
                    c.text("TYO", &f_sm, CR { left: pv.left + 10.0, top: pmy + 2.0, right: pmx, bottom: pv.bottom - 8.0 }, ink(0.68));
                    c.text("23:45", &f_sm, CR { left: pmx, top: pmy + 2.0, right: pv.right - 10.0, bottom: pv.bottom - 8.0 }, acc_a(1.0));
                }
                "analog" => {
                    c.circle(pmx, pmy, 18.0, chip_bg);
                    c.stroke(CR { left: pmx - 18.0, top: pmy - 18.0, right: pmx + 18.0, bottom: pmy + 18.0 }, 18.0, acc_a(0.75), 1.4);
                    c.line(pmx, pmy, pmx, pmy - 11.0, ink(0.94), 1.8);
                    c.line(pmx, pmy, pmx + 9.0, pmy + 3.0, acc_a(1.0), 1.5);
                    c.circle(pmx, pmy, 2.0, acc_a(1.0));
                }
                "system" => {
                    // 3 colored sensor rings (CPU, Memory, GPU) identical to desktop System Monitor
                    let cols = [
                        Color { r: 0.23, g: 0.51, b: 0.96, a: ease },
                        Color { r: 0.06, g: 0.72, b: 0.50, a: ease },
                        Color { r: 0.66, g: 0.33, b: 0.97, a: ease },
                    ];
                    for (ri, col_r) in cols.iter().enumerate() {
                        let cx_r = pmx + (ri as f32 - 1.0) * 26.0;
                        c.stroke(CR { left: cx_r - 10.0, top: pmy - 10.0, right: cx_r + 10.0, bottom: pmy + 10.0 }, 10.0, *col_r, 2.2);
                    }
                }
                "cpu" | "memory" | "gpu" => {
                    let (col_r, pct_s) = match card.id.as_str() {
                        "cpu" => (Color { r: 0.23, g: 0.51, b: 0.96, a: ease }, "34%"),
                        "memory" => (Color { r: 0.06, g: 0.72, b: 0.50, a: ease }, "62%"),
                        _ => (Color { r: 0.66, g: 0.33, b: 0.97, a: ease }, "18%"),
                    };
                    c.stroke(CR { left: pmx - 16.0, top: pmy - 16.0, right: pmx + 16.0, bottom: pmy + 16.0 }, 16.0, col_r, 2.6);
                    c.text(pct_s, &f_sm, CR { left: pmx - 16.0, top: pmy - 8.0, right: pmx + 16.0, bottom: pmy + 8.0 }, ink(0.96));
                }
                "network" => {
                    c.text("\u{2193} 42 MB/s", &f_sm, CR { left: pv.left + 8.0, top: pv.top + 10.0, right: pv.right - 8.0, bottom: pmy }, Color { r: 0.06, g: 0.72, b: 0.50, a: ease });
                    c.text("\u{2191} 12 MB/s", &f_sm, CR { left: pv.left + 8.0, top: pmy + 2.0, right: pv.right - 8.0, bottom: pv.bottom - 8.0 }, Color { r: 0.23, g: 0.51, b: 0.96, a: ease });
                }
                "storage" => {
                    c.text("C:  240 GB free", &f_sm, CR { left: pv.left + 9.0, top: pv.top + 10.0, right: pv.right - 9.0, bottom: pmy }, ink(0.92));
                    let bar = CR { left: pv.left + 10.0, top: pmy + 6.0, right: pv.right - 10.0, bottom: pmy + 14.0 };
                    c.fill(bar, 4.0, chip_bg);
                    c.fill(CR { right: bar.left + (bar.right - bar.left) * 0.62, ..bar }, 4.0, acc_a(0.92));
                }
                "pc" | "devinfo" => {
                    c.text(if card.id == "pc" { "This PC" } else { "Win 11 · x64" }, &f_sm, CR { left: pv.left + 9.0, top: pv.top + 10.0, right: pv.right - 9.0, bottom: pmy }, ink(0.94));
                    c.text(if card.id == "pc" { "16 GB · Online" } else { "Build 26100" }, &f_sm, CR { left: pv.left + 9.0, top: pmy + 1.0, right: pv.right - 9.0, bottom: pv.bottom - 8.0 }, ink(0.65));
                }
                "sound" => {
                    // Warm amber/gold equalizer spectrum bars
                    let heights = [10.0f32, 22.0, 32.0, 18.0, 28.0, 36.0, 16.0, 24.0, 12.0];
                    let bar_w = 5.0;
                    let start_x = pmx - (heights.len() as f32 * 7.0) * 0.5;
                    let gold = Color { r: 0.96, g: 0.72, b: 0.24, a: 0.95 * ease };
                    for (bi, bh) in heights.iter().enumerate() {
                        let bx = start_x + bi as f32 * 7.0;
                        c.fill(CR { left: bx, top: pv.bottom - 10.0 - bh, right: bx + bar_w, bottom: pv.bottom - 10.0 }, 2.0, gold);
                    }
                }
                "weather" => {
                    c.circle(pv.left + 22.0, pmy - 4.0, 9.0, Color { r: 0.98, g: 0.75, b: 0.14, a: 0.92 * ease });
                    c.fill(CR { left: pv.left + 16.0, top: pmy + 1.0, right: pv.left + 40.0, bottom: pmy + 12.0 }, 6.0, ink(0.85));
                    c.text("28\u{00B0}", &f_btn, CR { left: pv.right - 36.0, top: pmy - 10.0, right: pv.right - 4.0, bottom: pmy + 12.0 }, ink(0.95));
                }
                "media" | "mini" => {
                    c.fill(CR { left: pv.left + 8.0, top: pv.top + 10.0, right: pv.left + 34.0, bottom: pv.bottom - 10.0 }, 6.0, acc_a(0.55));
                    c.fill(CR { left: pv.left + 40.0, top: pv.top + 16.0, right: pv.right - 10.0, bottom: pv.top + 22.0 }, 3.0, ink(0.80));
                    c.fill(CR { left: pv.left + 40.0, top: pv.top + 28.0, right: pv.right - 22.0, bottom: pv.top + 33.0 }, 2.5, ink(0.45));
                    c.fill(CR { left: pv.left + 40.0, top: pv.bottom - 14.0, right: pv.right - 10.0, bottom: pv.bottom - 10.0 }, 2.0, acc_a(0.9));
                }
                "sticky" => {
                    let nr = CR { left: pmx - 20.0, top: pv.top + 8.0, right: pmx + 20.0, bottom: pv.bottom - 8.0 };
                    c.fill(nr, 6.0, Color { r: 0.98, g: 0.86, b: 0.36, a: 0.95 * ease });
                    for r in 0..3 {
                        let yy = nr.top + 11.0 + r as f32 * 9.0;
                        c.fill(CR { left: nr.left + 6.0, top: yy, right: nr.right - 6.0 - r as f32 * 4.0, bottom: yy + 3.0 }, 1.5, Color { r: 0.25, g: 0.20, b: 0.05, a: 0.55 * ease });
                    }
                }
                "calendar" => {
                    let gx0 = pmx - 24.0;
                    let gy0 = pv.top + 10.0;
                    c.fill(CR { left: gx0, top: gy0, right: gx0 + 48.0, bottom: gy0 + 8.0 }, 2.0, acc_a(0.75));
                    for row in 0..3 {
                        for col in 0..5 {
                            let dr = CR { left: gx0 + col as f32 * 10.0, top: gy0 + 13.0 + row as f32 * 10.0, right: gx0 + col as f32 * 10.0 + 7.0, bottom: gy0 + 20.0 + row as f32 * 10.0 };
                            c.fill(dr, 2.0, if row == 1 && col == 2 { acc_a(1.0) } else { ink(0.28) });
                        }
                    }
                }
                "today" => {
                    c.text("DEC", &f_sm, CR { left: pv.left + 8.0, top: pv.top + 7.0, right: pv.right - 8.0, bottom: pv.top + 22.0 }, Color { r: 0.94, g: 0.33, b: 0.31, a: ease });
                    c.text("28", &f_title, CR { left: pv.left + 8.0, top: pv.top + 22.0, right: pv.right - 8.0, bottom: pv.bottom - 6.0 }, ink(0.96));
                }
                "week" => {
                    for d in 0..5 {
                        let dx = pv.left + 8.0 + d as f32 * ((pw - 16.0) / 5.0);
                        let br = CR { left: dx, top: pmy - 12.0, right: dx + 14.0, bottom: pmy + 12.0 };
                        c.fill(br, 4.0, if d == 2 { acc_a(0.95) } else { chip_bg });
                    }
                }
                "agenda" | "nextup" => {
                    for r in 0..2 {
                        let yy = pv.top + 11.0 + r as f32 * 20.0;
                        c.fill(CR { left: pv.left + 10.0, top: yy, right: pv.left + 13.0, bottom: yy + 14.0 }, 1.5, acc_a(0.95));
                        c.fill(CR { left: pv.left + 18.0, top: yy + 2.0, right: pv.right - 12.0, bottom: yy + 7.0 }, 2.0, ink(0.78));
                        c.fill(CR { left: pv.left + 18.0, top: yy + 10.0, right: pv.right - 30.0, bottom: yy + 13.0 }, 1.5, ink(0.45));
                    }
                }
                "year" => {
                    c.text("99% of year", &f_sm, CR { left: pv.left + 9.0, top: pv.top + 10.0, right: pv.right - 9.0, bottom: pmy }, ink(0.92));
                    let bar = CR { left: pv.left + 10.0, top: pmy + 6.0, right: pv.right - 10.0, bottom: pmy + 14.0 };
                    c.fill(bar, 4.0, chip_bg);
                    c.fill(CR { right: bar.left + (bar.right - bar.left) * 0.88, ..bar }, 4.0, Color { r: 0.16, g: 0.72, b: 0.50, a: ease });
                }
                "search" => {
                    let sr = CR { left: pv.left + 10.0, top: pmy - 11.0, right: pv.right - 10.0, bottom: pmy + 11.0 };
                    c.fill(sr, 11.0, card_bg);
                    c.stroke(sr, 11.0, border_c, 1.0);
                    c.text("Search\u{2026}", &f_sm, CR { left: sr.left + 10.0, top: sr.top, right: sr.right - 6.0, bottom: sr.bottom }, ink(0.60));
                }
                "shortcuts" | "folders" | "toggles" => {
                    for i2 in 0..4 {
                        let c0 = (i2 % 2) as f32;
                        let r0 = (i2 / 2) as f32;
                        let bw = (pw - 24.0) * 0.5;
                        let bh = (ph - 20.0) * 0.5;
                        let tr = CR { left: pv.left + 9.0 + c0 * (bw + 6.0), top: pv.top + 8.0 + r0 * (bh + 4.0), right: pv.left + 9.0 + c0 * (bw + 6.0) + bw, bottom: pv.top + 8.0 + r0 * (bh + 4.0) + bh };
                        let col = if card.id == "folders" {
                            Color { r: 0.95, g: 0.72, b: 0.22, a: 0.85 * ease }
                        } else if i2 == 0 || (card.id == "toggles" && i2 == 3) {
                            acc_a(0.85)
                        } else {
                            chip_bg
                        };
                        c.fill(tr, 5.0, col);
                    }
                }
                "recent" | "notifs" | "news" | "quote" => {
                    for r in 0..3 {
                        let yy = pv.top + 11.0 + r as f32 * 13.0;
                        c.fill(CR { left: pv.left + 10.0, top: yy, right: pv.right - (12.0 + r as f32 * 12.0).min(pw * 0.42), bottom: yy + 5.0 }, 2.5, if r == 0 { ink(0.82) } else { ink(0.45) });
                    }
                }
                "photo" => {
                    let fr = CR { left: pv.left + 10.0, top: pv.top + 7.0, right: pv.right - 10.0, bottom: pv.bottom - 7.0 };
                    c.fill(fr, 6.0, Color { r: 0.18, g: 0.42, b: 0.72, a: 0.85 * ease });
                    c.circle(fr.left + 14.0, fr.top + 12.0, 5.0, Color { r: 0.99, g: 0.84, b: 0.32, a: 0.95 * ease });
                    c.fill(CR { left: fr.left, top: fr.bottom - 14.0, right: fr.right, bottom: fr.bottom }, 4.0, Color { r: 0.12, g: 0.48, b: 0.34, a: 0.92 * ease });
                }
                "stocks" => {
                    let g_col = Color { r: 0.06, g: 0.75, b: 0.48, a: ease };
                    c.line(pv.left + 10.0, pv.bottom - 14.0, pmx - 8.0, pmy + 2.0, g_col, 2.0);
                    c.line(pmx - 8.0, pmy + 2.0, pmx + 8.0, pmy - 6.0, g_col, 2.0);
                    c.line(pmx + 8.0, pmy - 6.0, pv.right - 10.0, pv.top + 14.0, g_col, 2.0);
                    c.text("+2.4%", &f_sm, CR { left: pv.left + 10.0, top: pv.top + 8.0, right: pv.right - 8.0, bottom: pv.top + 22.0 }, g_col);
                }
                "sports" => {
                    c.text("2  \u{2013}  1", &f_title, CR { left: pv.left + 8.0, top: pmy - 11.0, right: pv.right - 8.0, bottom: pmy + 11.0 }, ink(0.95));
                }
                "moon" => {
                    c.circle(pmx, pmy, 15.0, Color { r: 0.96, g: 0.86, b: 0.46, a: 0.95 * ease });
                    c.circle(pmx + 7.0, pmy - 3.0, 13.0, if dark { Color { r: 0.08, g: 0.09, b: 0.12, a: ease } } else { Color { r: 0.92, g: 0.94, b: 0.98, a: ease } });
                }
                "notes" | "todo" => {
                    let ny = pv.top + 11.0;
                    for r in 0..3 {
                        let yy = ny + r as f32 * 13.0;
                        c.fill(CR { left: pv.left + 10.0, top: yy, right: pv.left + 17.0, bottom: yy + 7.0 }, 2.0, acc_a(0.8));
                        c.fill(CR { left: pv.left + 22.0, top: yy + 1.0, right: pv.right - (12.0 + r as f32 * 10.0).min(pw * 0.4), bottom: yy + 6.0 }, 2.5, ink(0.65));
                    }
                }
                "battery" | "batteryring" | "timer" => {
                    c.stroke(CR { left: pmx - 16.0, top: pmy - 16.0, right: pmx + 16.0, bottom: pmy + 16.0 }, 16.0, Color { r: 0.06, g: 0.72, b: 0.50, a: 0.95 * ease }, 2.8);
                    let lbl = if card.id == "timer" { "25m" } else { "100%" };
                    c.text(lbl, &f_sm, CR { left: pmx - 18.0, top: pmy - 8.0, right: pmx + 18.0, bottom: pmy + 8.0 }, ink(0.95));
                }
                _ => {
                    // Clean glyph badge fallback for Recycle Bin and external SDK widgets
                    let glyph_ch = BUILTIN_WIDGETS
                        .iter()
                        .find(|d| d.id == card.id)
                        .map_or('\u{F246}', |d| char::from_u32(d.glyph as u32).unwrap_or('\u{F246}'));
                    let mut gbuf = [0u8; 4];
                    let gstr = glyph_ch.encode_utf8(&mut gbuf);
                    c.circle(pmx, pmy, (ph * 0.34).min(17.0), if card.on { acc_a(0.22) } else { chip_bg });
                    c.text(gstr, &f_glyph, CR { left: pmx - 7.5, top: pmy - 9.0, right: pmx + 12.0, bottom: pmy + 11.0 }, if card.on { acc_a(1.0) } else { ink(0.88) });
                }
            }

            // Title + active indicator dot/badge below preview
            c.text(&crate::lang::tr(&card.title), &f_sm, CR { left: cr.left + 8.0, top: cr.top + 69.0, right: cr.right - 22.0, bottom: cr.bottom - 5.0 }, ink(0.94));
            if card.on {
                c.circle(cr.right - 13.0, cr.top + 81.0, 4.0, acc_a(1.0));
            } else {
                c.text("+", &f_sm, CR { left: cr.right - 17.0, top: cr.top + 71.0, right: cr.right - 5.0, bottom: cr.bottom - 5.0 }, ink(0.65));
            }
            hits.push((cr, StudioHit::LeftCard(i)));
        }
        c.set_clip(None);
        if max_sc > 1.0 {
            let sb_h = (view_h * view_h / (view_h + max_sc)).clamp(28.0, view_h);
            let sb_y = list_top + (view_h - sb_h) * (scroll / max_sc);
            c.fill(CR { left: lp.right - 7.0, top: sb_y, right: lp.right - 3.5, bottom: sb_y + sb_h }, 2.0, ink(0.28));
        }
        // Bottom AetherRS Store discovery button inside Left Library Drawer
        let st_r = CR { left: lx0, top: lp.bottom - 38.0, right: lx1, bottom: lp.bottom - 10.0 };
        let st_hot = is_hov(&StudioHit::OpenStore);
        c.fill(st_r, 8.0, if st_hot { acc_a(0.24) } else { acc_a(0.14) });
        c.stroke(st_r, 8.0, acc_a(0.45), 1.0);
        c.text("\u{E719}", &f_glyph_sm, CR { left: st_r.left + 10.0, top: st_r.top, right: st_r.left + 26.0, bottom: st_r.bottom }, acc_a(1.0));
        c.text(&crate::lang::tr("Get more in AetherRS Store"), &f_sm, CR { left: st_r.left + 28.0, top: st_r.top, right: st_r.right - 8.0, bottom: st_r.bottom }, acc_a(1.0));
        hits.push((st_r, StudioHit::OpenStore));
    }
    } // end if left_ease > 0.01

    // ------------------------------------------------------------------ 3. RIGHT PANEL (COLLAPSIBLE PROPERTIES INSPECTOR)
    if right_ease > 0.01 {
    let pad = 12.0;
    let rp = studio_offset_rect(lay_full.right, right_dx, 0.0);
    c.fill(rp, 16.0, panel_bg);
    c.stroke(rp, 16.0, border_c, 1.0);

    let rx0 = rp.left + pad;
    let rx1 = rp.right - pad;
    let mut ry = rp.top + 12.0;

    if bar_mode {
        c.text(&crate::lang::tr("Panel Properties"), &f_title, CR { left: rx0, top: ry, right: rx1, bottom: ry + 22.0 }, ink(0.96));
        ry += 26.0;

        let b = bar_setup();
        let edge_name = match b.edge {
            1 => "Top Taskbar",
            2 => "Left Taskbar",
            3 => "Right Taskbar",
            _ => "Bottom Taskbar",
        };
        // Accent pill: Selected: Bottom Taskbar (matching contoh edit desktop.jpeg)
        let sel_r = CR { left: rx0, top: ry, right: rx1, bottom: ry + 28.0 };
        c.fill(sel_r, 9.0, acc_a(0.18));
        c.stroke(sel_r, 9.0, acc_a(0.65), 1.0);
        let sel_txt = format!("Selected: {}", crate::lang::tr(edge_name));
        c.text(&sel_txt, &f_sm, CR { left: sel_r.left + 10.0, top: sel_r.top, right: sel_r.right - 8.0, bottom: sel_r.bottom }, acc_a(1.0));
        ry += 36.0;

        let list_top = ry;
        let list_bot = rp.bottom - 86.0;
        let view_h = (list_bot - list_top).max(80.0);
        let scroll = if let Ok(mut st) = STUDIO.try_borrow_mut() {
            st.right_scroll = aether_core::clamp_f32_safe(st.right_scroll, 0.0, st.right_max.max(0.0));
            st.right_scroll
        } else {
            0.0
        };

        c.set_clip(Some(CR { left: rp.left + 4.0, top: list_top, right: rp.right - 4.0, bottom: list_bot }));
        let mut y = list_top - scroll;
        let iw = rx1 - rx0 - 8.0;

        // Helper for crisp interactive stop sliders inside Panel Properties (live direct preview on taskbar/dock).
        let draw_slider = |y: &mut f32,
                           hits: &mut Vec<(CR, StudioHit)>,
                           title: &str,
                           val_label: &str,
                           cur: i32,
                           min_v: i32,
                           max_v: i32,
                           stops: &[i32],
                           mk_hit: &dyn Fn(i32) -> StudioHit| {
            c.text(&crate::lang::tr(title), &f_sec, CR { left: rx0, top: *y, right: rx1 - 62.0, bottom: *y + 16.0 }, ink(0.68));
            c.text(val_label, &f_sec, CR { left: rx1 - 58.0, top: *y, right: rx1 - 6.0, bottom: *y + 16.0 }, acc_a(1.0));
            *y += 20.0;
            let tr_y = *y + 9.0;
            let span = (max_v - min_v).max(1) as f32;
            let frac = ((cur - min_v) as f32 / span).clamp(0.0, 1.0);
            c.fill(CR { left: rx0, top: tr_y - 2.5, right: rx0 + iw, bottom: tr_y + 2.5 }, 2.5, chip_bg);
            c.fill(CR { left: rx0, top: tr_y - 2.5, right: rx0 + (iw * frac).max(6.0), bottom: tr_y + 2.5 }, 2.5, acc_a(0.95));
            let kx = rx0 + iw * frac;
            c.circle(kx, tr_y, 7.0, acc_a(1.0));
            c.circle(kx, tr_y, 3.5, Color { r: 1.0, g: 1.0, b: 1.0, a: ease });
            let n = stops.len().max(1) as f32;
            let sw = iw / n;
            for (si, &sv) in stops.iter().enumerate() {
                let sr = CR { left: rx0 + si as f32 * sw, top: *y - 2.0, right: rx0 + (si + 1) as f32 * sw, bottom: *y + 20.0 };
                if sr.bottom > list_top && sr.top < list_bot {
                    hits.push((sr, mk_hit(sv)));
                }
            }
            *y += 30.0;
        };

        // 1. Visual Position Icon Cards (Top | Bottom | Left | Right)
        c.text(&crate::lang::tr("Position"), &f_sec, CR { left: rx0, top: y, right: rx1, bottom: y + 16.0 }, ink(0.68));
        y += 19.0;
        let pgap = 6.0;
        let pw = (iw - 3.0 * pgap) / 4.0;
        let ph = 52.0;
        for (idx, (lbl, edge_val)) in [("Top", 1i32), ("Bottom", 0), ("Left", 2), ("Right", 3)].iter().enumerate() {
            let pr = CR { left: rx0 + idx as f32 * (pw + pgap), top: y, right: rx0 + idx as f32 * (pw + pgap) + pw, bottom: y + ph };
            let on = b.edge == *edge_val;
            let hit = StudioHit::BarEdge(*edge_val);
            c.fill(pr, 9.0, if on { acc_a(0.20) } else if is_hov(&hit) { chip_hov } else { card_bg });
            c.stroke(pr, 9.0, if on { acc_a(0.95) } else { border_c }, if on { 1.6 } else { 1.0 });
            // Mini screen icon with highlighted bar on the corresponding edge
            let mx0 = (pr.left + pr.right) * 0.5 - 12.0;
            let my0 = pr.top + 8.0;
            let mr = CR { left: mx0, top: my0, right: mx0 + 24.0, bottom: my0 + 18.0 };
            c.fill(mr, 3.0, chip_bg);
            c.stroke(mr, 3.0, ink(0.35), 1.0);
            let bar_c = if on { acc_a(1.0) } else { ink(0.70) };
            match *edge_val {
                1 => c.fill(CR { left: mr.left + 2.0, top: mr.top + 2.0, right: mr.right - 2.0, bottom: mr.top + 5.5 }, 1.5, bar_c),
                2 => c.fill(CR { left: mr.left + 2.0, top: mr.top + 2.0, right: mr.left + 5.5, bottom: mr.bottom - 2.0 }, 1.5, bar_c),
                3 => c.fill(CR { left: mr.right - 5.5, top: mr.top + 2.0, right: mr.right - 2.0, bottom: mr.bottom - 2.0 }, 1.5, bar_c),
                _ => c.fill(CR { left: mr.left + 2.0, top: mr.bottom - 5.5, right: mr.right - 2.0, bottom: mr.bottom - 2.0 }, 1.5, bar_c),
            }
            let txt = crate::lang::tr(lbl);
            let tw = c.text_w(&txt, &f_sm);
            c.text(&txt, &f_sm, CR { left: pr.left + (pw - tw).max(2.0) * 0.5, top: pr.top + 29.0, right: pr.right - 2.0, bottom: pr.bottom - 3.0 }, if on { acc_a(1.0) } else { ink(0.86) });
            if pr.bottom > list_top && pr.top < list_bot {
                hits.push((pr, hit));
            }
        }
        y += ph + 12.0;

        // Helper for clean segmented pill row inside Panel Properties
        let draw_seg = |y: &mut f32, hits: &mut Vec<(CR, StudioHit)>, title: &str, items: &[(&str, bool, StudioHit)]| {
            c.text(&crate::lang::tr(title), &f_sec, CR { left: rx0, top: *y, right: rx1, bottom: *y + 16.0 }, ink(0.68));
            *y += 19.0;
            let track = CR { left: rx0, top: *y, right: rx0 + iw, bottom: *y + 30.0 };
            c.fill(track, 9.0, chip_bg);
            c.stroke(track, 9.0, border_c, 1.0);
            let bw = (iw - 6.0) / items.len().max(1) as f32;
            for (i, (lbl, on, hit)) in items.iter().enumerate() {
                let r = CR { left: rx0 + 3.0 + i as f32 * bw, top: *y + 3.0, right: rx0 + 3.0 + (i + 1) as f32 * bw, bottom: *y + 27.0 };
                let hot = is_hov(hit);
                if *on || hot {
                    c.fill(r, 7.0, if *on { acc_a(0.95) } else { chip_hov });
                }
                let txt = crate::lang::tr(lbl);
                let tw = c.text_w(&txt, &f_sm);
                c.text(&txt, &f_sm, CR { left: r.left + (bw - tw).max(2.0) * 0.5, top: r.top, right: r.right - 2.0, bottom: r.bottom }, if *on { Color { a: ease, ..on_acc } } else { ink(0.86) });
                if r.bottom > list_top && r.top < list_bot {
                    hits.push((r, hit.clone()));
                }
            }
            *y += 40.0;
        };

        // 2. Style (Floating | Dock | Full | Split)
        draw_seg(&mut y, &mut hits, "Panel style", &[
            ("Pills", b.mode == 0, StudioHit::BarMode(0)),
            ("Dock", b.mode == 1, StudioHit::BarMode(1)),
            ("Full", b.mode == 2, StudioHit::BarMode(2)),
            ("Split", b.mode == 3, StudioHit::BarMode(3)),
        ]);

        // 3. Alignment (Left | Center | Right)
        draw_seg(&mut y, &mut hits, "Alignment", &[
            ("Left", b.align == 1, StudioHit::BarAlign(1)),
            ("Center", b.align == 0, StudioHit::BarAlign(0)),
            ("Right", b.align == 2, StudioHit::BarAlign(2)),
        ]);

        // 4. Visibility (Always | Auto-hide | Dodge | Cover) + conditional delays & edge toggle
        draw_seg(&mut y, &mut hits, if b.mode == 3 { "Dock visibility" } else { "Visibility" }, &[
            ("Always", b.hide == 0, StudioHit::BarHide(0)),
            ("Auto-hide", b.hide == 1, StudioHit::BarHide(1)),
            ("Dodge", b.hide == 2, StudioHit::BarHide(2)),
            ("Cover", b.hide == 3, StudioHit::BarHide(3)),
        ]);
        if b.hide != 0 {
            let hd_lbl = format!("{}ms", b.hide_delay);
            draw_slider(&mut y, &mut hits, "Hide delay", &hd_lbl, b.hide_delay, 100, 2000, &[100, 300, 500, 800, 1200, 2000], &StudioHit::BarHideDelayVal);
            let sd_lbl = format!("{}ms", b.show_delay);
            draw_slider(&mut y, &mut hits, "Show delay", &sd_lbl, b.show_delay, 0, 1000, &[0, 100, 250, 500, 750, 1000], &StudioHit::BarShowDelayVal);
            draw_seg(&mut y, &mut hits, "Edge activation", &[
                ("Off", !b.edge_act, StudioHit::BarEdgeActToggle),
                ("On", b.edge_act, StudioHit::BarEdgeActToggle),
            ]);
        }

        // 4b. Independent Top Bar section when in Split (`Top bar and dock`) mode
        if b.mode == 3 {
            draw_seg(&mut y, &mut hits, "Top bar visibility", &[
                ("Always", b.top_hide == 0, StudioHit::BarTopHide(0)),
                ("Auto-hide", b.top_hide == 1, StudioHit::BarTopHide(1)),
                ("Dodge", b.top_hide == 2, StudioHit::BarTopHide(2)),
                ("Cover", b.top_hide == 3, StudioHit::BarTopHide(3)),
            ]);
            if b.top_hide != 0 {
                let thd_lbl = format!("{}ms", b.top_hide_delay);
                draw_slider(&mut y, &mut hits, "Top bar hide delay", &thd_lbl, b.top_hide_delay, 100, 2000, &[100, 300, 500, 800, 1200, 2000], &StudioHit::BarTopHideDelayVal);
                draw_seg(&mut y, &mut hits, "Top bar edge activation", &[
                    ("Off", !b.top_edge_act, StudioHit::BarTopEdgeActToggle),
                    ("On", b.top_edge_act, StudioHit::BarTopEdgeActToggle),
                ]);
            }
        }

        // 5. Base Icon Size (independent Dock/taskbar icon scale — live preview!)
        let ic_lbl = format!("{}%", b.icon_size);
        draw_slider(&mut y, &mut hits, "Base icon size", &ic_lbl, b.icon_size, 70, 150, &[70, 85, 100, 115, 130, 150], &StudioHit::BarIconSizeVal);

        // 6. Dock Magnification (Off | Subtle | macOS) + full contextual tuning controls
        draw_seg(&mut y, &mut hits, "Dock magnification", &[
            ("Off", b.zoom == 0, StudioHit::BarZoom(0)),
            ("Subtle", b.zoom == 1, StudioHit::BarZoom(1)),
            ("macOS", b.zoom == 2, StudioHit::BarZoom(2)),
        ]);
        if b.zoom > 0 {
            let max_lbl = format!("{}%", b.zoom_max);
            draw_slider(&mut y, &mut hits, "Max magnification", &max_lbl, b.zoom_max, 110, 200, &[115, 130, 145, 160, 180, 200], &StudioHit::BarZoomMaxVal);
            let lift_lbl = format!("{}px", b.zoom_lift);
            draw_slider(&mut y, &mut hits, "Vertical lift", &lift_lbl, b.zoom_lift, 0, 24, &[0, 5, 10, 14, 19, 24], &StudioHit::BarZoomLiftVal);
            let spd_lbl = format!("{}%", b.zoom_speed);
            draw_slider(&mut y, &mut hits, "Animation speed", &spd_lbl, b.zoom_speed, 50, 200, &[50, 80, 100, 130, 165, 200], &StudioHit::BarZoomSpeedVal);
            if b.zoom == 2 {
                draw_seg(&mut y, &mut hits, "Dock length", &[
                    ("Fixed", b.zoom_len == 0, StudioHit::BarZoomLen(0)),
                    ("Dynamic", b.zoom_len != 0, StudioHit::BarZoomLen(1)),
                ]);
                let rad_lbl = format!("{:.1}", b.zoom_radius as f32 / 10.0);
                draw_slider(&mut y, &mut hits, "Magnification radius", &rad_lbl, b.zoom_radius, 15, 40, &[15, 20, 26, 30, 35, 40], &StudioHit::BarZoomRadiusVal);
                draw_seg(&mut y, &mut hits, "Magnification curve", &[
                    ("Smooth", b.zoom_curve == 0, StudioHit::BarZoomCurve(0)),
                    ("Gaussian", b.zoom_curve == 1, StudioHit::BarZoomCurve(1)),
                    ("Linear", b.zoom_curve == 2, StudioHit::BarZoomCurve(2)),
                ]);
                let nb_lbl = format!("{}%", b.zoom_neighbor);
                draw_slider(&mut y, &mut hits, "Neighbor scaling", &nb_lbl, b.zoom_neighbor, 20, 100, &[20, 40, 60, 80, 100], &StudioHit::BarZoomNeighborVal);
                let sns_lbl = format!("{}%", b.zoom_sens);
                draw_slider(&mut y, &mut hits, "Hover sensitivity", &sns_lbl, b.zoom_sens, 50, 150, &[50, 75, 100, 125, 150], &StudioHit::BarZoomSensVal);
            }
            let zrst_r = CR { left: rx0, top: y, right: rx0 + iw, bottom: y + 28.0 };
            c.fill(zrst_r, 8.0, if is_hov(&StudioHit::BarZoomReset) { chip_hov } else { chip_bg });
            c.stroke(zrst_r, 8.0, border_c, 1.0);
            let ztxt = crate::lang::tr("Reset magnification");
            let ztw = c.text_w(&ztxt, &f_sm);
            c.text(&ztxt, &f_sm, CR { left: zrst_r.left + ((zrst_r.right - zrst_r.left) - ztw).max(4.0) * 0.5, top: zrst_r.top, right: zrst_r.right - 4.0, bottom: zrst_r.bottom }, ink(0.84));
            if zrst_r.bottom > list_top && zrst_r.top < list_bot {
                hits.push((zrst_r, StudioHit::BarZoomReset));
            }
            y += 38.0;
        }

        // 7. Taskbar Battery Icon Style (Classic+% | Inside | Icon)
        let cur_bat_s = super::state::BAT_STYLE.get();
        draw_seg(&mut y, &mut hits, "Battery icon style", &[
            ("Classic+%", cur_bat_s == 0, StudioHit::BarBatStyle(0)),
            ("Inside", cur_bat_s == 1, StudioHit::BarBatStyle(1)),
            ("Icon", cur_bat_s == 2, StudioHit::BarBatStyle(2)),
        ]);

        // 8. Interactive Slider: Panel Height / Size (80%..130%)
        let sz_lbl = format!("{}%", b.size);
        draw_slider(&mut y, &mut hits, "Panel size", &sz_lbl, b.size, 80, 130, &[80, 90, 100, 110, 120, 130], &StudioHit::BarSizeVal);

        // 9. Interactive Slider: Corner Radius (0%..100%)
        let rd_lbl = format!("{}%", b.round);
        draw_slider(&mut y, &mut hits, "Corner radius", &rd_lbl, b.round, 0, 100, &[0, 20, 40, 60, 80, 100], &StudioHit::BarRoundVal);

        let content_h = (y + scroll - list_top + 8.0).max(0.0);
        let max_sc = (content_h - view_h).max(0.0);
        if let Ok(mut st) = STUDIO.try_borrow_mut() {
            st.right_max = max_sc;
            if st.right_scroll > max_sc {
                st.right_scroll = max_sc;
            }
        }
        c.set_clip(None);

        // Slim scroll indicator inside right inspector when content overflows.
        if max_sc > 1.0 {
            let th = ((view_h / content_h.max(1.0)) * view_h).clamp(24.0, view_h);
            let ty = list_top + (view_h - th) * (scroll / max_sc).clamp(0.0, 1.0);
            c.fill(CR { left: rp.right - 7.0, top: ty, right: rp.right - 3.5, bottom: ty + th }, 1.8, ink(0.32));
        }

        // Bottom 2 stacked action buttons (matching contoh edit desktop.jpeg)
        let add_r = CR { left: rx0, top: rp.bottom - 78.0, right: rx1, bottom: rp.bottom - 48.0 };
        c.fill(add_r, 9.0, if is_hov(&StudioHit::ModeWidgets) { chip_hov } else { acc_a(0.18) });
        c.stroke(add_r, 9.0, acc_a(0.65), 1.0);
        let atxt = crate::lang::tr("+ Add Widgets to Desktop");
        let atw = c.text_w(&atxt, &f_sm);
        c.text(&atxt, &f_sm, CR { left: add_r.left + ((add_r.right - add_r.left) - atw).max(6.0) * 0.5, top: add_r.top, right: add_r.right - 6.0, bottom: add_r.bottom }, acc_a(1.0));
        hits.push((add_r, StudioHit::ModeWidgets));

        let rst_r = CR { left: rx0, top: rp.bottom - 42.0, right: rx1, bottom: rp.bottom - 12.0 };
        let red_c = Color { r: 0.90, g: 0.30, b: 0.32, a: ease };
        c.fill(rst_r, 9.0, if is_hov(&StudioHit::BarReset) { Color { r: 0.85, g: 0.24, b: 0.28, a: 0.26 * ease } } else { Color { r: 0.85, g: 0.24, b: 0.28, a: 0.12 * ease } });
        c.stroke(rst_r, 9.0, red_c, 1.0);
        let rtxt = crate::lang::tr("Reset Panel to Default");
        let rtw = c.text_w(&rtxt, &f_sm);
        c.text(&rtxt, &f_sm, CR { left: rst_r.left + ((rst_r.right - rst_r.left) - rtw).max(6.0) * 0.5, top: rst_r.top, right: rst_r.right - 6.0, bottom: rst_r.bottom }, red_c);
        hits.push((rst_r, StudioHit::BarReset));
    } else {
        // Widgets Properties Inspector
        c.text(&crate::lang::tr("Properties"), &f_title, CR { left: rx0, top: ry, right: rx1, bottom: ry + 22.0 }, ink(0.95));
        ry += 26.0;

        let active = studio_active_widget_ids();
        let sel_id = studio_ensure_selected();
        let Some(id) = sel_id else {
            // Empty Desktop inspector state: quick desktop layout & theme controls (never blank!)
            c.text(&crate::lang::tr("Desktop Surface"), &f_sec, CR { left: rx0, top: ry + 4.0, right: rx1, bottom: ry + 22.0 }, acc_a(1.0));
            c.text(&crate::lang::tr("Click or drag any widget from the left gallery, or pick a quick preset below."), &f_body, CR { left: rx0, top: ry + 24.0, right: rx1, bottom: ry + 72.0 }, ink(0.68));
            let mut ey = ry + 82.0;
            for (lbl, hit) in [
                ("Snap to Grid", StudioHit::ToggleSnapGrid),
                ("Global Theme & Personalization", StudioHit::OpenGlobalTheme),
                ("Edit Notch Studio", StudioHit::OpenNotchEdit),
                ("Apply Minimal Preset", StudioHit::QuickPreset(CMD_DESK_PRESET_MIN)),
                ("Apply Productivity Preset", StudioHit::QuickPreset(CMD_DESK_PRESET_PROD)),
            ] {
                let br = CR { left: rx0, top: ey, right: rx1, bottom: ey + 34.0 };
                c.fill(br, 9.0, if is_hov(&hit) { chip_hov } else { card_bg });
                c.stroke(br, 9.0, border_c, 1.0);
                c.text(&crate::lang::tr(lbl), &f_body, CR { left: br.left + 12.0, top: br.top, right: br.right - 8.0, bottom: br.bottom }, ink(0.92));
                hits.push((br, hit));
                ey += 40.0;
            }
            STUDIO.borrow_mut().hits = hits;
            return;
        };

        // Active widget switcher bar: [ < ]  Title (1/N)  [ > ]
        let sw_r = CR { left: rx0, top: ry, right: rx1, bottom: ry + 34.0 };
        c.fill(sw_r, 10.0, card_bg);
        c.stroke(sw_r, 10.0, acc_a(0.65), 1.2);
        let p_btn = CR { left: sw_r.left + 4.0, top: sw_r.top + 4.0, right: sw_r.left + 30.0, bottom: sw_r.bottom - 4.0 };
        let n_btn = CR { left: sw_r.right - 30.0, top: sw_r.top + 4.0, right: sw_r.right - 4.0, bottom: sw_r.bottom - 4.0 };
        if active.len() > 1 {
            c.fill(p_btn, 7.0, if is_hov(&StudioHit::SelPrev) { chip_hov } else { chip_bg });
            c.fill(n_btn, 7.0, if is_hov(&StudioHit::SelNext) { chip_hov } else { chip_bg });
            c.text("\u{E76B}", &f_glyph_sm, CR { left: p_btn.left + 7.0, top: p_btn.top, right: p_btn.right, bottom: p_btn.bottom }, ink(0.90));
            c.text("\u{E76C}", &f_glyph_sm, CR { left: n_btn.left + 7.0, top: n_btn.top, right: n_btn.right, bottom: n_btn.bottom }, ink(0.90));
            hits.push((p_btn, StudioHit::SelPrev));
            hits.push((n_btn, StudioHit::SelNext));
        }
        let sel_pos = active.iter().position(|a| a == &id).unwrap_or(0) + 1;
        let sel_lbl = if active.len() > 1 {
            format!("{} ({}/{})", studio_title_for_id(&id), sel_pos, active.len())
        } else {
            studio_title_for_id(&id)
        };
        let slw = c.text_w(&sel_lbl, &f_btn);
        let mid_l = p_btn.right + 4.0;
        let mid_r = n_btn.left - 4.0;
        let slx = (mid_l + ((mid_r - mid_l) - slw).max(0.0) * 0.5).max(mid_l);
        c.text(&sel_lbl, &f_btn, CR { left: slx, top: sw_r.top, right: mid_r, bottom: sw_r.bottom }, ink(0.96));
        ry += 40.0;

        // Read live placement, geometry & style
        let (pl_x, pl_y, pl_w, pl_h, scale, card_sz, st) = {
            let b = BOARD.borrow();
            let pl = b.get(&id);
            let sc = pl.map_or(1.0, |p| WidgetBoard::clamp_scale(p.scale));
            let csz = pl.map_or(0, |p| p.size);
            let sty = pl.map_or_else(WidgetStyle::default, |p| p.style);
            let pill_rc = SLOT_IDS
                .borrow()
                .iter()
                .position(|s| s.as_deref() == Some(id.as_str()))
                .and_then(|slot| PILLS.borrow().get(wg_slot_to_pill(slot) as usize).copied())
                .map(|p| (p.x, p.y, p.w, p.ht))
                .unwrap_or_else(|| {
                    let (bw, bh) = base_size_for_id(&id);
                    (0, 0, (bw as f32 * sc) as i32, (bh as f32 * sc) as i32)
                });
            (pill_rc.0, pill_rc.1, pill_rc.2, pill_rc.3, sc, csz, sty)
        };

        // Live coordinates & pixel size bar
        let geo_txt = format!("Pos: {pl_x}, {pl_y}  \u{00B7}  {pl_w}\u{00D7}{pl_h} px");
        c.text(&geo_txt, &f_sm, CR { left: rx0 + 2.0, top: ry, right: rx1, bottom: ry + 16.0 }, ink(0.62));
        ry += 22.0;

        // Scrollable Inspector Sections
        let list_top = ry;
        let list_bot = rp.bottom - 50.0;
        let view_h = (list_bot - list_top).max(80.0);
        let sizes = sizes_of(wg_kind(&id));
        let content_h = if sizes.is_empty() { 476.0 } else { 530.0 };
        let max_sc = (content_h - view_h).max(0.0);
        let scroll = if let Ok(mut sst) = STUDIO.try_borrow_mut() {
            sst.right_max = max_sc;
            sst.right_scroll = aether_core::clamp_f32_safe(sst.right_scroll, 0.0, max_sc);
            sst.right_scroll
        } else {
            0.0
        };

        c.set_clip(Some(CR { left: rp.left + 4.0, top: list_top, right: rp.right - 4.0, bottom: list_bot }));
        let mut y = list_top - scroll;
        let iw = rx1 - rx0 - 4.0;

        // Helper for segmented button row
        let draw_row = |y: &mut f32, hits: &mut Vec<(CR, StudioHit)>, title: &str, items: &[(&str, bool, StudioHit)]| {
            c.text(&crate::lang::tr(title), &f_sec, CR { left: rx0, top: *y, right: rx1, bottom: *y + 16.0 }, ink(0.68));
            *y += 19.0;
            let gap = 5.0;
            let bw = (iw - gap * (items.len().saturating_sub(1)) as f32) / items.len().max(1) as f32;
            for (i, (lbl, on, hit)) in items.iter().enumerate() {
                let r = CR { left: rx0 + i as f32 * (bw + gap), top: *y, right: rx0 + i as f32 * (bw + gap) + bw, bottom: *y + 28.0 };
                let hot = is_hov(hit);
                c.fill(r, 7.0, if *on { acc_a(0.95) } else if hot { chip_hov } else { chip_bg });
                let txt = crate::lang::tr(lbl);
                let tw = c.text_w(&txt, &f_sm);
                let tx = (r.left + (bw - tw).max(2.0) * 0.5).max(r.left + 2.0);
                c.text(&txt, &f_sm, CR { left: tx, top: r.top, right: r.right - 2.0, bottom: r.bottom }, if *on { Color { a: ease, ..on_acc } } else { ink(0.88) });
                if r.bottom > list_top && r.top < list_bot {
                    hits.push((r, hit.clone()));
                }
            }
            *y += 38.0;
        };

        // Universal Surface Style (5 modes in 2 clean rows so zero labels ever truncate)
        c.text(&crate::lang::tr("Surface style"), &f_sec, CR { left: rx0, top: y, right: rx1, bottom: y + 16.0 }, ink(0.68));
        y += 19.0;
        let surf_rows: [&[(&str, bool, StudioHit)]; 2] = [
            &[
                ("Frameless", st.surface == WidgetSurface::Transparent && !st.border, StudioHit::PropSurface(3)),
                ("Glass", st.surface == WidgetSurface::Glass, StudioHit::PropSurface(0)),
                ("Tinted", st.surface == WidgetSurface::Tinted, StudioHit::PropSurface(1)),
            ],
            &[
                ("Solid", st.surface == WidgetSurface::Solid, StudioHit::PropSurface(2)),
                ("Outline", st.surface == WidgetSurface::Transparent && st.border, StudioHit::PropSurface(4)),
            ],
        ];
        for row_items in surf_rows {
            let gap = 5.0;
            let bw = (iw - gap * (row_items.len().saturating_sub(1)) as f32) / row_items.len().max(1) as f32;
            for (i, (lbl, on, hit)) in row_items.iter().enumerate() {
                let r = CR { left: rx0 + i as f32 * (bw + gap), top: y, right: rx0 + i as f32 * (bw + gap) + bw, bottom: y + 28.0 };
                let hot = is_hov(hit);
                c.fill(r, 7.0, if *on { acc_a(0.95) } else if hot { chip_hov } else { chip_bg });
                let txt = crate::lang::tr(lbl);
                let tw = c.text_w(&txt, &f_sm);
                let tx = (r.left + (bw - tw).max(2.0) * 0.5).max(r.left + 2.0);
                c.text(&txt, &f_sm, CR { left: tx, top: r.top, right: r.right - 2.0, bottom: r.bottom }, if *on { Color { a: ease, ..on_acc } } else { ink(0.88) });
                if r.bottom > list_top && r.top < list_bot {
                    hits.push((r, hit.clone()));
                }
            }
            y += 33.0;
        }
        y += 5.0;

        // Precision Numeric Stepper helper: [ − ] [ value ] [ + ] paired with a visual slider bar
        let draw_prec_stepper = |y: &mut f32, hits: &mut Vec<(CR, StudioHit)>, label: &str, val_txt: &str, frac: f32, minus_hit: StudioHit, plus_hit: StudioHit| {
            c.text(&crate::lang::tr(label), &f_sec, CR { left: rx0, top: *y, right: rx0 + iw * 0.45, bottom: *y + 22.0 }, ink(0.76));
            let st_w = 112.0f32.min(iw * 0.56);
            let sr = CR { left: rx0 + iw - st_w, top: *y, right: rx0 + iw, bottom: *y + 24.0 };
            c.fill(sr, 7.0, chip_bg);
            c.stroke(sr, 7.0, border_c, 1.0);
            let m_r = CR { left: sr.left, top: sr.top, right: sr.left + 26.0, bottom: sr.bottom };
            let p_r = CR { left: sr.right - 26.0, top: sr.top, right: sr.right, bottom: sr.bottom };
            let v_r = CR { left: m_r.right, top: sr.top, right: p_r.left, bottom: sr.bottom };
            if is_hov(&minus_hit) { c.fill(m_r, 6.0, chip_hov); }
            if is_hov(&plus_hit) { c.fill(p_r, 6.0, chip_hov); }
            c.text("\u{2212}", &f_btn, m_r, ink(0.92));
            c.text("+", &f_btn, p_r, ink(0.92));
            c.text(val_txt, &f_sm, v_r, acc_a(1.0));
            if sr.bottom > list_top && sr.top < list_bot {
                hits.push((m_r, minus_hit));
                hits.push((p_r, plus_hit));
            }
            // Visual progress slider directly underneath
            let ty = *y + 32.0;
            c.fill(CR { left: rx0, top: ty - 2.0, right: rx0 + iw, bottom: ty + 2.0 }, 2.0, chip_bg);
            let fill_w = (iw * frac.clamp(0.0, 1.0)).max(6.0);
            c.fill(CR { left: rx0, top: ty - 2.0, right: rx0 + fill_w, bottom: ty + 2.0 }, 2.0, acc_a(0.92));
            c.circle(rx0 + iw * frac.clamp(0.0, 1.0), ty, 5.5, acc_a(1.0));
            *y += 42.0;
        };

        let pct = (scale * 100.0).round() as i32;
        draw_prec_stepper(
            &mut y,
            &mut hits,
            "Scale",
            &format!("{pct}%"),
            (pct - 50) as f32 / 200.0,
            StudioHit::PropScaleDelta(-1),
            StudioHit::PropScaleDelta(1),
        );

        let f_pct = st.font_scale.clamp(80, 135) as i32;
        draw_prec_stepper(
            &mut y,
            &mut hits,
            "Text size",
            &format!("{f_pct}%"),
            (f_pct - 80) as f32 / 55.0,
            StudioHit::PropFontDelta(-1),
            StudioHit::PropFontDelta(1),
        );

        let op = st.clamped_opacity() as i32;
        draw_prec_stepper(
            &mut y,
            &mut hits,
            "Opacity",
            &format!("{op}%"),
            op as f32 / 100.0,
            StudioHit::PropOpacityDelta(-1),
            StudioHit::PropOpacityDelta(1),
        );

        // Widget-Specific Properties for Flip Clock
        if wg_kind(&id) == "flipclock" {
            draw_row(
                &mut y,
                &mut hits,
                "Flip Clock",
                &[
                    ("24-Hour", st.flip_24h, StudioHit::PropFlip24h),
                    ("Seconds", st.flip_seconds, StudioHit::PropFlipSeconds),
                    ("Date", st.flip_date, StudioHit::PropFlipDate),
                ],
            );
        }

        // Corners
        draw_row(
            &mut y,
            &mut hits,
            "Corners",
            &[
                ("Sharp", st.corners == WidgetCorners::Sharp, StudioHit::PropCorner(0)),
                ("Rounded", st.corners == WidgetCorners::Rounded, StudioHit::PropCorner(1)),
                ("Soft", st.corners == WidgetCorners::Soft, StudioHit::PropCorner(2)),
            ],
        );

        // Card size presets (if supported by widget)
        if !sizes.is_empty() {
            let own = BUILTIN_WIDGETS.iter().find(|d| d.id == wg_kind(&id)).map(|d| d.size.base_dips()).unwrap_or_default();
            let fits = |n: u8| card_sz == n || (card_sz == 0 && card_size(&id, n) == Some((own.0 as f32, own.1 as f32)));
            let mut sz_items = Vec::new();
            for (n, lbl) in [(1u8, "Small"), (2, "Medium"), (3, "Large")] {
                if sizes.contains(&n) {
                    sz_items.push((lbl, fits(n), StudioHit::PropCardSize(n)));
                }
            }
            draw_row(&mut y, &mut hits, "Card layout", &sz_items);
        }

        // Accent Color swatches
        c.text(&crate::lang::tr("Accent color"), &f_sec, CR { left: rx0, top: y, right: rx1, bottom: y + 16.0 }, ink(0.68));
        y += 19.0;
        let auto_r = CR { left: rx0, top: y, right: rx0 + 44.0, bottom: y + 26.0 };
        let auto_on = st.accent_rgb.is_none();
        c.fill(auto_r, 7.0, if auto_on { acc_a(0.95) } else if is_hov(&StudioHit::PropAccent(-1)) { chip_hov } else { chip_bg });
        c.text(&crate::lang::tr("Auto"), &f_sm, CR { left: auto_r.left + 9.0, top: auto_r.top, right: auto_r.right, bottom: auto_r.bottom }, if auto_on { Color { a: ease, ..on_acc } } else { ink(0.88) });
        if auto_r.bottom > list_top && auto_r.top < list_bot {
            hits.push((auto_r, StudioHit::PropAccent(-1)));
        }
        let mut sx = auto_r.right + 7.0;
        for (i, rgb) in STUDIO_SWATCHES.iter().enumerate() {
            let sr = CR { left: sx, top: y + 2.0, right: sx + 22.0, bottom: y + 24.0 };
            let sc = Color {
                r: ((*rgb >> 16) & 0xFF) as f32 / 255.0,
                g: ((*rgb >> 8) & 0xFF) as f32 / 255.0,
                b: (*rgb & 0xFF) as f32 / 255.0,
                a: ease,
            };
            c.circle((sr.left + sr.right) * 0.5, (sr.top + sr.bottom) * 0.5, 10.0, sc);
            if st.accent_rgb == Some(*rgb) || is_hov(&StudioHit::PropAccent(i as i32)) {
                c.stroke(CR { left: sr.left - 1.5, top: sr.top - 1.5, right: sr.right + 1.5, bottom: sr.bottom + 1.5 }, 12.0, ink(0.95), 1.8);
            }
            if sr.bottom > list_top && sr.top < list_bot {
                hits.push((sr, StudioHit::PropAccent(i as i32)));
            }
            sx += 26.0;
        }
        let pick_r = CR { left: (rx0 + iw - 26.0).max(sx), top: y, right: rx0 + iw, bottom: y + 26.0 };
        c.fill(pick_r, 7.0, if is_hov(&StudioHit::PropAccent(99)) { chip_hov } else { chip_bg });
        c.text("\u{E790}", &f_glyph_sm, CR { left: pick_r.left + 7.0, top: pick_r.top, right: pick_r.right, bottom: pick_r.bottom }, ink(0.88));
        if pick_r.bottom > list_top && pick_r.top < list_bot {
            hits.push((pick_r, StudioHit::PropAccent(99)));
        }
        y += 36.0;

        // Border & Shadow toggles
        draw_row(
            &mut y,
            &mut hits,
            "Frame",
            &[
                ("Border", st.border, StudioHit::PropBorder),
                ("Shadow", st.shadow, StudioHit::PropShadow),
            ],
        );

        // Quick Position / Align buttons
        draw_row(
            &mut y,
            &mut hits,
            "Quick position",
            &[
                ("TL", false, StudioHit::PropAlign(0)),
                ("Top", false, StudioHit::PropAlign(1)),
                ("TR", false, StudioHit::PropAlign(2)),
                ("BL", false, StudioHit::PropAlign(3)),
                ("BR", false, StudioHit::PropAlign(5)),
                ("Auto", false, StudioHit::PropAlign(6)),
            ],
        );
        c.set_clip(None);

        // Bottom fixed action buttons: Duplicate | Reset | Remove
        let act_y = rp.bottom - 42.0;
        let act_w = ((rx1 - rx0) - 10.0) / 3.0;
        let dup_r = CR { left: rx0, top: act_y, right: rx0 + act_w, bottom: act_y + 30.0 };
        let rst_r = CR { left: dup_r.right + 5.0, top: act_y, right: dup_r.right + 5.0 + act_w, bottom: act_y + 30.0 };
        let rem_r = CR { left: rst_r.right + 5.0, top: act_y, right: rx1, bottom: act_y + 30.0 };
        for (r, lbl, hit, danger) in [
            (dup_r, "Duplicate", StudioHit::PropDuplicate, false),
            (rst_r, "Reset", StudioHit::PropReset, false),
            (rem_r, "Remove", StudioHit::PropRemove, true),
        ] {
            let hot = is_hov(&hit);
            let bg = if danger {
                Color { r: 0.85, g: 0.24, b: 0.28, a: if hot { 0.96 } else { 0.80 } * ease }
            } else if hot {
                chip_hov
            } else {
                chip_bg
            };
            let fg = if danger { Color { r: 1.0, g: 1.0, b: 1.0, a: ease } } else { ink(0.92) };
            c.fill(r, 8.0, bg);
            let txt = crate::lang::tr(lbl);
            let tw = c.text_w(&txt, &f_sm);
            c.text(&txt, &f_sm, CR { left: r.left + ((r.right - r.left) - tw).max(4.0) * 0.5, top: r.top, right: r.right - 2.0, bottom: r.bottom }, fg);
            hits.push((r, hit));
        }
    }
    } // end if right_open

    // ------------------------------------------------------------------ 4. CENTER LIVE DESKTOP FRAME + COMPACT FLOATING BOTTOM DOCK
    if !leaving {
        let sx = (now.0 - mon.left as f32) / k;
        let sy = (now.1 - mon.top as f32) / k;
        let sw = (mon.right - mon.left) as f32 * now.2 / k;
        let sh = (mon.bottom - mon.top) as f32 * now.2 / k;
        for (out, a) in [(8.0, 0.04), (5.0, 0.06), (2.5, 0.09)] {
            c.stroke(CR { left: sx - out, top: sy - out, right: sx + sw + out, bottom: sy + sh + out }, 10.0 + out, ink(a), 2.0);
        }
        c.stroke(CR { left: sx - 1.5, top: sy - 1.5, right: sx + sw + 1.5, bottom: sy + sh + 1.5 }, 4.0, acc_a(0.65), 1.8);

        // Subtle gold/accent corner brackets around Live Desktop Preview
        let brk = 14.0f32;
        let brk_c = Color { r: 0.95, g: 0.72, b: 0.25, a: 0.90 * ease };
        c.line(sx - 2.0, sy - 2.0, sx + brk, sy - 2.0, brk_c, 2.2);
        c.line(sx - 2.0, sy - 2.0, sx - 2.0, sy + brk, brk_c, 2.2);
        c.line(sx + sw - brk, sy - 2.0, sx + sw + 2.0, sy - 2.0, brk_c, 2.2);
        c.line(sx + sw + 2.0, sy - 2.0, sx + sw + 2.0, sy + brk, brk_c, 2.2);
        c.line(sx - 2.0, sy + sh - brk, sx - 2.0, sy + sh + 2.0, brk_c, 2.2);
        c.line(sx - 2.0, sy + sh + 2.0, sx + brk, sy + sh + 2.0, brk_c, 2.2);
        c.line(sx + sw - brk, sy + sh + 2.0, sx + sw + 2.0, sy + sh + 2.0, brk_c, 2.2);
        c.line(sx + sw + 2.0, sy + sh - brk, sx + sw + 2.0, sy + sh + 2.0, brk_c, 2.2);

        // Centered LIVE DESKTOP PREVIEW (DISPLAY 1) header pill strictly ABOVE the DWM thumbnail frame
        let pv_lbl = "LIVE DESKTOP PREVIEW (DISPLAY 1)";
        let pvl_w = c.text_w(pv_lbl, &f_sm) + 22.0;
        let pvl_r = CR { left: sx + (sw - pvl_w) * 0.5, top: sy - 24.0, right: sx + (sw + pvl_w) * 0.5, bottom: sy - 5.0 };
        c.fill(pvl_r, 9.5, panel_bg);
        c.stroke(pvl_r, 9.5, brk_c, 1.0);
        c.text(pv_lbl, &f_sm, CR { left: pvl_r.left + 11.0, top: pvl_r.top, right: pvl_r.right - 8.0, bottom: pvl_r.bottom }, brk_c);

        // Floating interaction pill toolbar cleanly BELOW the DWM thumbnail frame (never occluded by live preview)
        let tb_w = 276.0f32.min(sw - 12.0);
        let tb_r = CR { left: sx + (sw - tb_w) * 0.5, top: sy + sh + 6.0, right: sx + (sw + tb_w) * 0.5, bottom: sy + sh + 33.0 };
        c.fill(tb_r, 14.0, panel_bg);
        c.stroke(tb_r, 14.0, border_c, 1.0);
        let t_mid1 = tb_r.left + tb_w * 0.42;
        let t_mid2 = tb_r.left + tb_w * 0.72;
        c.text("\u{2725} Drag to move", &f_sm, CR { left: tb_r.left + 10.0, top: tb_r.top, right: t_mid1, bottom: tb_r.bottom }, ink(0.82));
        c.line(t_mid1, tb_r.top + 6.0, t_mid1, tb_r.bottom - 6.0, border_c, 1.0);
        let sp_r = CR { left: t_mid1 + 3.0, top: tb_r.top + 3.0, right: t_mid2 - 3.0, bottom: tb_r.bottom - 3.0 };
        if is_hov(&StudioHit::StageAddSpacer) {
            c.fill(sp_r, 9.0, chip_hov);
        }
        c.text("+ Spacer", &f_sm, CR { left: sp_r.left + 8.0, top: sp_r.top, right: sp_r.right, bottom: sp_r.bottom }, ink(0.92));
        hits.push((sp_r, StudioHit::StageAddSpacer));
        c.line(t_mid2, tb_r.top + 6.0, t_mid2, tb_r.bottom - 6.0, border_c, 1.0);
        let del_r = CR { left: t_mid2 + 3.0, top: tb_r.top + 3.0, right: tb_r.right - 3.0, bottom: tb_r.bottom - 3.0 };
        if is_hov(&StudioHit::PropRemove) {
            c.fill(del_r, 9.0, Color { r: 0.85, g: 0.24, b: 0.28, a: 0.30 * ease });
        }
        c.text("Delete", &f_sm, CR { left: del_r.left + 12.0, top: del_r.top, right: del_r.right, bottom: del_r.bottom }, Color { r: 0.96, g: 0.42, b: 0.44, a: ease });
        hits.push((del_r, StudioHit::PropRemove));

        // Live drag-and-drop visual insertion feedback when dragging a widget or taskbar item
        if SH_DRAG.get() >= 0 || BAR_DRAG.borrow().is_some() {
            c.stroke(CR { left: sx + 4.0, top: sy + 4.0, right: sx + sw - 4.0, bottom: sy + sh - 4.0 }, 8.0, acc_a(0.85), 2.0);
        }

        // Optional upward Presets & Quick Switch strip (opens when user toggles `Presets` in the floating bottom dock)
        let snap_on = BOARD.borrow().config.snap_to_grid;
        if presets_open && !bottom_collapsed {
        let qy0 = lay.footer.top;
        let qy1 = qy0 + 66.0;
        let strip_r = CR { left: lay.footer.left, top: qy0, right: lay.footer.right, bottom: qy1 };
        c.fill(strip_r, 13.0, panel_bg);
        c.stroke(strip_r, 13.0, border_c, 1.0);
        let mut qx = strip_r.left + 10.0;
        c.text(&crate::lang::tr("Quick Switch"), &f_sec, CR { left: qx, top: qy0 + 6.0, right: qx + 90.0, bottom: qy0 + 22.0 }, ink(0.68));
        c.text(&crate::lang::tr("Layouts & Themes"), &f_sm, CR { left: qx, top: qy0 + 22.0, right: qx + 96.0, bottom: qy0 + 38.0 }, ink(0.45));
        qx += 98.0;

        let presets: [(&str, StudioHit, u8); 4] = [
            ("Minimal Dock", StudioHit::QuickPreset(CMD_DESK_PRESET_MIN), 0),
            ("Classic Bar", StudioHit::QuickPreset(CMD_DESK_PRESET_PROD), 1),
            ("Power Grid", StudioHit::QuickPreset(CMD_DESK_PRESET_POWER), 2),
            ("Notch Studio", StudioHit::OpenNotchEdit, 3),
        ];
        let thumb_w = 88.0f32;
        for (lbl, hit, kind) in presets {
            if qx + thumb_w > strip_r.right - 110.0 {
                break;
            }
            let pr = CR { left: qx, top: qy0 + 6.0, right: qx + thumb_w, bottom: qy1 - 6.0 };
            let hot = is_hov(&hit);
            c.fill(pr, 9.0, if hot { chip_hov } else { card_bg });
            c.stroke(pr, 9.0, if hot { acc_a(0.90) } else { border_c }, 1.0);
            let mr = CR { left: pr.left + 8.0, top: pr.top + 6.0, right: pr.right - 8.0, bottom: pr.top + 33.0 };
            c.fill(mr, 4.0, chip_bg);
            c.stroke(mr, 4.0, ink(0.14), 1.0);
            match kind {
                0 => {
                    c.fill(CR { left: mr.left + 20.0, top: mr.bottom - 5.0, right: mr.right - 20.0, bottom: mr.bottom - 2.0 }, 1.5, acc_a(0.95));
                    c.fill(CR { left: mr.right - 20.0, top: mr.top + 4.0, right: mr.right - 4.0, bottom: mr.top + 14.0 }, 2.0, ink(0.35));
                }
                1 => {
                    c.fill(CR { left: mr.left + 2.0, top: mr.bottom - 5.0, right: mr.right - 2.0, bottom: mr.bottom - 1.5 }, 1.0, acc_a(0.90));
                    c.fill(CR { left: mr.left + 4.0, top: mr.top + 4.0, right: mr.left + 22.0, bottom: mr.top + 16.0 }, 2.0, ink(0.35));
                    c.fill(CR { left: mr.right - 22.0, top: mr.top + 4.0, right: mr.right - 4.0, bottom: mr.top + 18.0 }, 2.0, ink(0.35));
                }
                2 => {
                    c.fill(CR { left: mr.left + 4.0, top: mr.top + 2.0, right: mr.right - 4.0, bottom: mr.top + 5.0 }, 1.5, acc_a(0.75));
                    c.fill(CR { left: mr.left + 12.0, top: mr.bottom - 5.0, right: mr.right - 12.0, bottom: mr.bottom - 2.0 }, 1.5, acc_a(0.95));
                    c.fill(CR { left: mr.left + 5.0, top: mr.top + 8.0, right: mr.left + 24.0, bottom: mr.top + 18.0 }, 2.0, ink(0.35));
                    c.fill(CR { left: mr.right - 24.0, top: mr.top + 8.0, right: mr.right - 5.0, bottom: mr.top + 18.0 }, 2.0, ink(0.35));
                }
                _ => {
                    c.fill(CR { left: (mr.left + mr.right) * 0.5 - 16.0, top: mr.top + 2.0, right: (mr.left + mr.right) * 0.5 + 16.0, bottom: mr.top + 9.0 }, 3.5, acc_a(0.95));
                }
            }
            let txt = crate::lang::tr(lbl);
            let tw = c.text_w(&txt, &f_sm);
            c.text(&txt, &f_sm, CR { left: pr.left + (thumb_w - tw).max(2.0) * 0.5, top: pr.top + 36.0, right: pr.right - 2.0, bottom: pr.bottom - 2.0 }, ink(0.88));
            hits.push((pr, hit));
            qx += thumb_w + 6.0;
        }
        let div_x = (strip_r.right - 102.0).max(qx + 4.0);
        if div_x + 92.0 <= strip_r.right {
            c.line(div_x, qy0 + 10.0, div_x, qy1 - 10.0, border_c, 1.0);
            let sw_cols: [u32; 4] = [0x3B82F6, 0x8B5CF6, 0x10B981, 0xF59E0B];
            for (si, rgb) in sw_cols.iter().enumerate() {
                let row = si / 2;
                let col = si % 2;
                let sr = CR { left: div_x + 10.0 + col as f32 * 42.0, top: qy0 + 10.0 + row as f32 * 24.0, right: div_x + 46.0 + col as f32 * 42.0, bottom: qy0 + 30.0 + row as f32 * 24.0 };
                let sc = Color { r: ((*rgb >> 16) & 0xFF) as f32 / 255.0, g: ((*rgb >> 8) & 0xFF) as f32 / 255.0, b: (*rgb & 0xFF) as f32 / 255.0, a: 0.90 * ease };
                let hit = StudioHit::QuickTheme(*rgb);
                c.fill(sr, 6.0, sc);
                if is_hov(&hit) { c.stroke(sr, 6.0, ink(0.95), 1.5); }
                hits.push((sr, hit));
            }
        }
        }

        // Compact Floating Bottom Control Dock (Studio v2 — zero duplicate Done/Undo/Mode buttons)
        let dy1 = lay.footer.bottom;
        let dy0 = if bottom_collapsed { dy1 - 30.0 } else { dy1 - 40.0 };
        if bottom_collapsed {
            let pw = 160.0;
            let pr = CR { left: lay.footer.left + ((lay.footer.right - lay.footer.left) - pw) * 0.5, top: dy0, right: lay.footer.left + ((lay.footer.right - lay.footer.left) + pw) * 0.5, bottom: dy1 };
            c.fill(pr, 15.0, panel_bg);
            c.stroke(pr, 15.0, border_c, 1.0);
            c.text("\u{25B4} Studio Controls", &f_sm, pr, ink(0.90));
            hits.push((pr, StudioHit::ToggleBottomDock));
        } else {
            let dock_w = (lay.footer.right - lay.footer.left).min(640.0);
            let dock_l = lay.footer.left + ((lay.footer.right - lay.footer.left) - dock_w) * 0.5;
            let dock_r = CR { left: dock_l, top: dy0, right: dock_l + dock_w, bottom: dy1 };
            c.fill(dock_r, 14.0, panel_bg);
            c.stroke(dock_r, 14.0, border_c, 1.0);
            let mut dx = dock_r.left + 8.0;
            let dock_items: [(&str, StudioHit, bool); 7] = [
                ("Library", StudioHit::ToggleLeftDrawer, left_open),
                (if snap_on { "Snap: On" } else { "Snap: Off" }, StudioHit::ToggleSnapGrid, snap_on),
                ("Presets", StudioHit::TogglePresetsPopover, presets_open),
                ("Wallpaper", StudioHit::OpenWallpaper, false),
                ("Notch Studio", StudioHit::OpenNotchEdit, false),
                ("Inspector", StudioHit::ToggleRightDrawer, right_open),
                ("\u{25BE}", StudioHit::ToggleBottomDock, false),
            ];
            for (lbl, hit, active) in dock_items {
                let txt = crate::lang::tr(lbl);
                let bw = (c.text_w(&txt, &f_sm) + 20.0).max(30.0);
                if dx + bw > dock_r.right - 6.0 {
                    break;
                }
                let br = CR { left: dx, top: dy0 + 5.0, right: dx + bw, bottom: dy1 - 5.0 };
                let hot = is_hov(&hit);
                let bg = if active { acc_a(if hot { 0.88 } else { 0.96 }) } else if hot { chip_hov } else { chip_bg };
                let fg = if active { Color { a: ease, ..on_acc } } else { ink(0.92) };
                c.fill(br, 9.0, bg);
                c.text(&txt, &f_sm, br, fg);
                hits.push((br, hit));
                dx += bw + 6.0;
            }
        }
    }

    STUDIO.borrow_mut().hits = hits;
}

