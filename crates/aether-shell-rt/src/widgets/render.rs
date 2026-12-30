// ============================================================================
// Direct2D Drawing Primitives & Declarative `WidgetNode` Renderer
// ============================================================================

fn in_rf(r: &D2D_RECT_F, x: i32, y: i32) -> bool {
    let (xf, yf) = (x as f32, y as f32);
    xf >= r.left && xf < r.right && yf >= r.top && yf < r.bottom
}

fn wg_rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    super::core_c1::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad })
}

fn rgb_to_d2d(rgb: u32, a: f32) -> D2D1_COLOR_F {
    rgba(((rgb >> 16) & 0xFF) as i32, ((rgb >> 8) & 0xFF) as i32, (rgb & 0xFF) as i32, a)
}

fn widget_accent_colors(style: WidgetStyle, pal: &Palette) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
    if let Some(rgb) = style.accent_rgb {
        let c = rgb_to_d2d(rgb, 1.0);
        (c, c)
    } else {
        (pal.accent, pal.accent_ink)
    }
}

fn draw_ellipse_br(e: &D2D1_ELLIPSE, width: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawEllipse(e, brush, width, None::<&ID2D1StrokeStyle>) };
    }
}

fn ring_colored(cx: f32, cy: f32, r: f32, v: f32, stroke_col: D2D1_COLOR_F) {
    let pal = *PALETTE.borrow();
    let e = D2D1_ELLIPSE {
        point: Vector2 { X: cx, Y: cy },
        radiusX: r,
        radiusY: r,
    };
    set_color(pal.track, 1.0);
    draw_ellipse_br(&e, sf(5.0));
    if v <= 0.5 {
        return;
    }
    if v >= 99.5 {
        set_color(stroke_col, 1.0);
        draw_ellipse_br(&e, sf(5.0));
        return;
    }

    let pg = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreatePathGeometry() } {
            Ok(p) => p,
            Err(_) => return,
        }
    };
    let Ok(sk) = (unsafe { pg.Open() }) else { return };
    let a = (v / 100.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let p0 = Vector2 { X: cx, Y: cy - r };
    let p1 = Vector2 { X: cx + r * a.cos(), Y: cy + r * a.sin() };
    let arc = D2D1_ARC_SEGMENT {
        point: p1,
        size: D2D_SIZE_F { width: r, height: r },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: if v > 50.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
    };
    unsafe {
        sk.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
        sk.AddArc(&arc);
        sk.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sk.Close();
    }

    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    let ss = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreateStrokeStyle(&props, None) } {
            Ok(s) => s,
            Err(_) => return,
        }
    };

    set_color(stroke_col, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let geo: &ID2D1Geometry = &pg;
        let brush: &ID2D1Brush = br;
        let _ = unsafe { rt.DrawGeometry(geo, brush, sf(5.0), &ss) };
    }
}

/// Draw the customizable card backdrop for widget pill `pi` (called from `render_pill` in `dock/render.rs`).
pub fn widget_draw_backdrop(pi: i32, fw: f32, fh: f32, rad: f32, hovered: bool) {
    let pal = *PALETTE.borrow();
    let st = wg_style(pi);
    let (acc, _) = widget_accent_colors(st, &pal);
    let border_col = if let Some(rgb) = st.border_rgb {
        rgb_to_d2d(rgb, 0.85)
    } else if st.accent_rgb.is_some() {
        D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.45 }
    } else {
        pal.line
    };

    if st.shadow && st.surface != WidgetSurface::Transparent {
        fill_rr(sf(1.0), sf(3.0), fw - sf(1.0), fh + sf(1.0), rad, rgba(0, 0, 0, if LIGHT.get() { 0.09 } else { 0.28 }), 1.0);
        fill_rr(0.0, sf(1.5), fw, fh, rad, rgba(0, 0, 0, if LIGHT.get() { 0.05 } else { 0.16 }), 1.0);
    }

    if let Some(bg_rgb) = st.bg_rgb {
        let a = if st.surface == WidgetSurface::Transparent {
            0.35
        } else if st.surface == WidgetSurface::Solid {
            0.96
        } else {
            0.80
        };
        fill_rr(0.0, 0.0, fw, fh, rad, rgb_to_d2d(bg_rgb, a), 1.0);
        if st.border {
            if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                set_color(border_col, 1.0);
                let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
            }
        }
    } else {
        match st.surface {
            WidgetSurface::Transparent => {
                // `None (Frameless)` when `border == false`; `Outline` when `border == true`.
                if st.border || hovered {
                    if hovered {
                        let hover_bg = if LIGHT.get() { rgba(255, 255, 255, 0.18) } else { rgba(255, 255, 255, 0.06) };
                        fill_rr(0.0, 0.0, fw, fh, rad, hover_bg, 1.0);
                    }
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        set_color(border_col, if st.border { 0.85 } else { 0.65 });
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            }
            WidgetSurface::Solid => {
                let fill = if LIGHT.get() { rgba(248, 249, 252, 0.96) } else { rgba(24, 26, 32, 0.96) };
                fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                if st.border {
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        set_color(border_col, 1.0);
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            }
            WidgetSurface::Tinted => {
                let live_wall = super::hooks::wallapps_live_here();
                if !live_wall {
                    mica_fill(0.0, 0.0, fw, fh, rad);
                }
                let mut fill = pal.veil;
                if live_wall {
                    fill.a = if LIGHT.get() { 0.72 } else { 0.66 };
                }
                fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                let tint_a = if LIGHT.get() { 0.14 } else { 0.16 };
                fill_rr(0.0, 0.0, fw, fh, rad, D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: tint_a }, 1.0);
                if st.border {
                    if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                        set_color(border_col, 1.0);
                        let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                        unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                    }
                }
            }
            WidgetSurface::Glass => {
                if super::hooks::wallapps_live_here() {
                    let mut fill = pal.veil;
                    fill.a = if LIGHT.get() { 0.72 } else { 0.66 };
                    fill_rr(0.0, 0.0, fw, fh, rad, fill, 1.0);
                    if st.border {
                        if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                            let rim = if st.border_rgb.is_some() || st.accent_rgb.is_some() {
                                border_col
                            } else if LIGHT.get() {
                                rgba(0, 0, 0, 0.14)
                            } else {
                                rgba(255, 255, 255, 0.22)
                            };
                            set_color(rim, 1.0);
                            let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                            unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                        }
                    }
                } else if st.border && st.border_rgb.is_none() && st.accent_rgb.is_none() {
                    surface(0.0, 0.0, fw, fh, rad, pal.veil);
                } else {
                    mica_fill(0.0, 0.0, fw, fh, rad);
                    fill_rr(0.0, 0.0, fw, fh, rad, pal.veil, 1.0);
                    if st.border {
                        if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                            set_color(border_col, 1.0);
                            let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
                            unsafe { rt.DrawRoundedRectangle(&wg_rrect(0.5, 0.5, fw - 0.5, fh - 0.5, rr), br, 1.0, None::<&ID2D1StrokeStyle>) };
                        }
                    }
                }
            }
        }
    }
    // Subtle top specular highlight rim across Glass/Tinted/Solid cards for cohesive v0.8.0 polish.
    if st.surface != WidgetSurface::Transparent && st.border {
        let spec_a = if LIGHT.get() { 0.55 } else { 0.12 };
        let ins = (rad * 0.55).clamp(sf(8.0), (fw * 0.25).max(sf(8.0)));
        fill_rr(ins, sf(1.0), fw - ins, sf(2.0), sf(0.5), rgba(255, 255, 255, spec_a), 1.0);
    }
    if wg_is_edit_mode() {
        let selected = wg_id_for_pill(pi).is_some_and(|id| STUDIO.borrow().selected.as_deref() == Some(id.as_str()));
        // Keep every widget's surface 100% visually accurate (no color tint overlay); only show a crisp
        // selection outline when the user hovers or actively selects/interacts with this widget.
        if selected || hovered {
            if let (Some(rt), Some(br)) = (RT.borrow().as_ref(), BR.borrow().as_ref()) {
                let stroke_a = if selected { 0.96 } else { 0.72 };
                let stroke_w = if selected { sf(2.4).max(2.0) } else { sf(1.6).max(1.2) };
                set_color(D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: stroke_a }, 1.0);
                let ins = stroke_w * 0.5;
                let rr = if rad > ins { rad - ins } else { 0.0 };
                unsafe {
                    rt.DrawRoundedRectangle(
                        &wg_rrect(ins, ins, fw - ins, fh - ins, rr),
                        br,
                        stroke_w,
                        None::<&ID2D1StrokeStyle>,
                    );
                }
            }
        }
    }
}

/// Enter or exit Desktop Widget Edit Mode. Exiting saves positions and locks all widgets against drag/resize.
pub fn wg_set_edit_mode(on: bool) {
    if on {
        if !WIDGETS.get() {
            WIDGETS.set(true);
            save_settings();
            super::hooks::relayout();
        }
        WG_EDIT_MODE.set(true);
        bar_room();
        wg_shelf_show(true);
    } else {
        WG_EDIT_MODE.set(false);
        wg_shelf_show(false);
        widgets_save();
    }
    // Also at the end: an empty second taskbar takes its room only while arranging.
    if bar_here() || !on {
        bar_room();
        super::hooks::relayout(); // parts with nothing to show are only there while arranging
    }
    super::hooks::invalidate_pills(true, true);
}

/// Toggle Desktop Widget Edit Mode on/off.
pub fn wg_toggle_edit_mode() {
    wg_set_edit_mode(!wg_is_edit_mode());
}

/// Render a declarative `WidgetNode` slice natively in Direct2D and record clickable action hit boxes.
fn draw_nodes(slot: usize, nodes: &[WidgetNode], style: WidgetStyle, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let (acc, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(16.0);
    let inner_w = (w - 2.0 * pad).max(sf(40.0));
    let mut y = sf(13.0);
    let max_y = h - sf(10.0);
    let mut hits: Vec<ActionHit> = Vec::new();

    for node in nodes {
        if y >= max_y {
            break;
        }
        match node {
            WidgetNode::Header { title, subtitle, badge } => {
                let mut right_edge = w - pad;
                if let Some(b) = badge {
                    let bw = ((b.chars().count() as f32) * sf(6.4) + sf(16.0)).clamp(sf(36.0), sf(88.0));
                    let bx = w - pad - bw;
                    let pill_bg = D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.20 };
                    fill_rr(bx, y + sf(1.0), w - pad, y + sf(19.0), sf(9.0), pill_bg, 1.0);
                    text(b, TF_XSC.borrow().as_ref(), bx, y + sf(1.0), w - pad, y + sf(19.0), acc_ink, 1.0);
                    right_edge = bx - sf(6.0);
                }
                text(title, TF_H.borrow().as_ref(), pad, y, right_edge, y + sf(20.0), pal.text, 1.0);
                y += sf(21.0);
                if let Some(sub) = subtitle {
                    text(sub, TF_XS.borrow().as_ref(), pad, y, w - pad, y + sf(15.0), pal.sub, 1.0);
                    y += sf(16.0);
                }
                y += sf(4.0);
            }
            WidgetNode::BigStat { value, label, accent } => {
                let col = if *accent { acc_ink } else { pal.text };
                let stat_h = sf(44.0);
                text(value, TF_HUGE.borrow().as_ref(), pad, y, w - pad, y + stat_h, col, 1.0);
                y += stat_h + sf(2.0);
                if let Some(lbl) = label {
                    text(lbl, TF_S.borrow().as_ref(), pad, y, w - pad, y + sf(18.0), pal.sub, 1.0);
                    y += sf(20.0);
                }
            }
            WidgetNode::Text { text: txt, muted, bold } => {
                let col = if *muted { pal.sub } else { pal.text };
                let fmt = if *bold { TF_SS.borrow() } else { TF_S.borrow() };
                text(txt, fmt.as_ref(), pad, y, w - pad, y + sf(18.0), col, 1.0);
                y += sf(18.0);
            }
            WidgetNode::RingRow { items } => {
                let count = items.len().clamp(1, 4);
                let colw = inner_w / count as f32;
                let r = if count <= 2 { sf(26.0) } else if count == 3 { sf(24.0) } else { sf(20.0) };
                let cy = y + r + sf(4.0);
                for (i, it) in items.iter().take(4).enumerate() {
                    let cx = (pad + colw * (i as f32 + 0.5)).round();
                    let stroke = if it.accent { acc_ink } else { pal.sub };
                    ring_colored(cx, cy, r, it.percent, stroke);
                    text(
                        &it.value_text,
                        TF_MEDC.borrow().as_ref(),
                        cx - r - sf(4.0),
                        cy - sf(11.0),
                        cx + r + sf(4.0),
                        cy + sf(11.0),
                        pal.text,
                        1.0,
                    );
                    text(
                        &it.label,
                        TF_SC.borrow().as_ref(),
                        cx - colw * 0.5,
                        cy + r + sf(5.0),
                        cx + colw * 0.5,
                        cy + r + sf(22.0),
                        pal.sub,
                        1.0,
                    );
                }
                y = cy + r + sf(25.0);
            }
            WidgetNode::ProgressBar { label, value_text, percent, accent } => {
                text(label, TF_S.borrow().as_ref(), pad, y, w - pad - sf(58.0), y + sf(16.0), pal.text, 1.0);
                text(value_text, TF_SC.borrow().as_ref(), w - pad - sf(58.0), y, w - pad, y + sf(16.0), pal.sub, 1.0);
                y += sf(19.0);
                let bh = sf(7.0);
                fill_rr(pad, y, w - pad, y + bh, bh * 0.5, pal.track, 1.0);
                let frac = (percent / 100.0).clamp(0.0, 1.0);
                let fw_bar = (inner_w * frac).max(if frac > 0.01 { bh } else { 0.0 });
                if fw_bar > 0.0 {
                    let col = if *accent { acc_ink } else { pal.text };
                    fill_rr(pad, y, pad + fw_bar, y + bh, bh * 0.5, col, 1.0);
                }
                y += bh + sf(10.0);
            }
            WidgetNode::KeyValueList { rows } => {
                for (k, v) in rows.iter().take(6) {
                    if y + sf(16.0) > max_y {
                        break;
                    }
                    text(k, TF_S.borrow().as_ref(), pad, y, pad + inner_w * 0.52, y + sf(17.0), pal.sub, 1.0);
                    text(v, TF_SS.borrow().as_ref(), pad + inner_w * 0.52, y, w - pad, y + sf(17.0), pal.text, 1.0);
                    y += sf(18.0);
                }
                y += sf(2.0);
            }
            WidgetNode::ActionRow { items, vertical } => {
                if items.is_empty() {
                    continue;
                }
                if *vertical {
                    for it in items.iter().take(4) {
                        let rh = if it.subtitle.is_some() { sf(34.0) } else { sf(26.0) };
                        if y + rh > max_y {
                            break;
                        }
                        let r = rf(pad, y, w - pad, y + rh);
                        let bg = if it.accent {
                            D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.16 }
                        } else if LIGHT.get() {
                            rgba(0, 0, 0, 0.05)
                        } else {
                            rgba(255, 255, 255, 0.06)
                        };
                        fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), bg, 1.0);
                        let lbl_col = if it.accent { acc_ink } else { pal.text };
                        if let Some(sub) = &it.subtitle {
                            text(&it.label, TF_SS.borrow().as_ref(), r.left + sf(9.0), r.top + sf(3.0), r.right - sf(8.0), r.top + sf(18.0), lbl_col, 1.0);
                            text(sub, TF_XS.borrow().as_ref(), r.left + sf(9.0), r.top + sf(17.0), r.right - sf(8.0), r.bottom - sf(2.0), pal.sub, 1.0);
                        } else {
                            text(&it.label, TF_SS.borrow().as_ref(), r.left + sf(9.0), r.top + sf(4.0), r.right - sf(8.0), r.bottom - sf(4.0), lbl_col, 1.0);
                        }
                        hits.push(ActionHit { rect: r, action_id: it.action_id.clone() });
                        y += rh + sf(5.0);
                    }
                } else {
                    // Up to 3 chips per row, wrapping cleanly into 2 rows if 4..6 items.
                    let per_row = if items.len() <= 3 { items.len() } else { 3 };
                    let gap = sf(6.0);
                    let chip_h = sf(28.0);
                    for chunk in items.chunks(per_row) {
                        if y + chip_h > max_y {
                            break;
                        }
                        let cw = (inner_w - gap * (chunk.len() as f32 - 1.0)) / chunk.len() as f32;
                        for (i, it) in chunk.iter().enumerate() {
                            let cx = pad + i as f32 * (cw + gap);
                            let r = rf(cx, y, cx + cw, y + chip_h);
                            let bg = if it.accent {
                                D2D1_COLOR_F { r: acc.r, g: acc.g, b: acc.b, a: 0.20 }
                            } else if LIGHT.get() {
                                rgba(0, 0, 0, 0.06)
                            } else {
                                rgba(255, 255, 255, 0.08)
                            };
                            fill_rr(r.left, r.top, r.right, r.bottom, sf(8.0), bg, 1.0);
                            let col = if it.accent { acc_ink } else { pal.text };
                            text(&it.label, TF_SSC.borrow().as_ref(), r.left + sf(4.0), r.top + sf(4.0), r.right - sf(4.0), r.bottom - sf(4.0), col, 1.0);
                            hits.push(ActionHit { rect: r, action_id: it.action_id.clone() });
                        }
                        y += chip_h + sf(6.0);
                    }
                }
            }
            WidgetNode::Divider => {
                fill_rr(pad, y + sf(3.0), w - pad, y + sf(4.0), 0.0, pal.sep, 1.0);
                y += sf(9.0);
            }
            WidgetNode::Spacer { height } => {
                y += sf(*height as f32);
            }
            WidgetNode::Canvas { w: cw_u, h: ch_u, ops } => {
                let ch = sf((*ch_u as f32).min(240.0));
                let sx = inner_w / (*cw_u as f32).max(1.0);
                let sy = ch / (*ch_u as f32).max(1.0);
                let sc = sx.min(sy).min(sf(1.0));
                for op in ops.iter().take(aether_widget_sdk::MAX_CANVAS_OPS) {
                    match op {
                        aether_widget_sdk::CanvasOp::Rect { x, y: oy, w: rw, h: rh, accent, .. } => {
                            let c = if *accent { acc_ink } else { pal.track };
                            fill_rr(pad + x * sc, y + oy * sc, pad + (x + rw) * sc, y + (oy + rh) * sc, 0.0, c, 1.0);
                        }
                        aether_widget_sdk::CanvasOp::RoundRect { x, y: oy, w: rw, h: rh, r, accent, .. } => {
                            let c = if *accent { acc_ink } else { pal.track };
                            fill_rr(pad + x * sc, y + oy * sc, pad + (x + rw) * sc, y + (oy + rh) * sc, r * sc, c, 1.0);
                        }
                        aether_widget_sdk::CanvasOp::Circle { cx: ocx, cy: ocy, r, accent, .. } => {
                            let c = if *accent { acc_ink } else { pal.track };
                            let rr = r * sc;
                            fill_rr(pad + ocx * sc - rr, y + ocy * sc - rr, pad + ocx * sc + rr, y + ocy * sc + rr, rr, c, 1.0);
                        }
                        aether_widget_sdk::CanvasOp::Line { x1, y1, x2, y2, width, accent } => {
                            let c = if *accent { acc_ink } else { pal.sub };
                            let (lx1, ly1, lx2, ly2) = (pad + x1 * sc, y + y1 * sc, pad + x2 * sc, y + y2 * sc);
                            let lw = (*width * sc).max(1.0);
                            fill_rr(lx1.min(lx2), ly1.min(ly2), lx1.max(lx2).max(lx1.min(lx2) + lw), ly1.max(ly2).max(ly1.min(ly2) + lw), lw * 0.5, c, 1.0);
                        }
                        aether_widget_sdk::CanvasOp::Text { x, y: oy, text: t, muted, bold } => {
                            let c = if *muted { pal.sub } else { pal.text };
                            let fmt = if *bold { TF_SS.borrow() } else { TF_S.borrow() };
                            text(t, fmt.as_ref(), pad + x * sc, y + oy * sc, w - pad, y + oy * sc + sf(18.0), c, 1.0);
                        }
                    }
                }
                y += ch + sf(6.0);
            }
            WidgetNode::Image { asset, h: ih_u, alt, .. } => {
                let bh = sf((*ih_u as f32).clamp(28.0, 120.0));
                fill_rr(pad, y, w - pad, y + bh, sf(8.0), pal.track, 1.0);
                let caption = if !alt.is_empty() {
                    alt.as_str()
                } else {
                    asset.as_deref().unwrap_or("Image")
                };
                text(caption, TF_SC.borrow().as_ref(), pad + sf(6.0), y, w - pad - sf(6.0), y + bh, pal.sub, 1.0);
                y += bh + sf(6.0);
            }
            WidgetNode::Input { id, placeholder, value, .. } => {
                let rh = sf(28.0);
                let r = rf(pad, y, w - pad, y + rh);
                fill_rr(r.left, r.top, r.right, r.bottom, sf(7.0), pal.track, 1.0);
                let shown = if value.is_empty() { placeholder.as_str() } else { value.as_str() };
                let col = if value.is_empty() { pal.sub } else { pal.text };
                text(shown, TF_S.borrow().as_ref(), r.left + sf(8.0), r.top + sf(4.0), r.right - sf(8.0), r.bottom - sf(4.0), col, 1.0);
                hits.push(ActionHit { rect: r, action_id: format!("v2:input:{id}") });
                y += rh + sf(6.0);
            }
            WidgetNode::Toggle { id, label, checked } => {
                let rh = sf(24.0);
                let r = rf(pad, y, w - pad, y + rh);
                text(label, TF_S.borrow().as_ref(), r.left, r.top + sf(3.0), r.right - sf(42.0), r.bottom - sf(2.0), pal.text, 1.0);
                let (pw, ph) = (sf(34.0), sf(18.0));
                let px = r.right - pw;
                let py = r.top + (rh - ph) * 0.5;
                fill_rr(px, py, px + pw, py + ph, ph * 0.5, if *checked { acc_ink } else { pal.track }, 1.0);
                let kx = if *checked { px + pw - ph + sf(2.0) } else { px + sf(2.0) };
                fill_rr(kx, py + sf(2.0), kx + ph - sf(4.0), py + ph - sf(2.0), (ph - sf(4.0)) * 0.5, pal.text, 1.0);
                hits.push(ActionHit { rect: r, action_id: format!("v2:toggle:{id}:{}", if *checked { "0" } else { "1" }) });
                y += rh + sf(5.0);
            }
            WidgetNode::Slider { id, label, min, max, value, unit } => {
                let pct = ((*value - *min) / (*max - *min).max(0.001)).clamp(0.0, 1.0);
                let val_str = format!("{:.0}{}", value, unit);
                text(label, TF_S.borrow().as_ref(), pad, y, w - pad - sf(52.0), y + sf(16.0), pal.text, 1.0);
                text(&val_str, TF_SC.borrow().as_ref(), w - pad - sf(52.0), y, w - pad, y + sf(16.0), pal.sub, 1.0);
                y += sf(18.0);
                let bh = sf(7.0);
                let r = rf(pad, y - sf(4.0), w - pad, y + bh + sf(4.0));
                fill_rr(pad, y, w - pad, y + bh, bh * 0.5, pal.track, 1.0);
                fill_rr(pad, y, pad + (inner_w * pct).max(bh), y + bh, bh * 0.5, acc_ink, 1.0);
                hits.push(ActionHit { rect: r, action_id: format!("v2:slider:{id}") });
                y += bh + sf(10.0);
            }
            WidgetNode::Select { id, label, value, options } => {
                let rh = sf(26.0);
                let r = rf(pad, y, w - pad, y + rh);
                let shown = options.iter().find(|(oid, _)| oid == value).map(|(_, l)| l.as_str()).unwrap_or(value.as_str());
                text(label, TF_S.borrow().as_ref(), r.left, r.top + sf(4.0), r.left + inner_w * 0.5, r.bottom - sf(3.0), pal.sub, 1.0);
                fill_rr(r.left + inner_w * 0.52, r.top, r.right, r.bottom, sf(7.0), pal.track, 1.0);
                text(shown, TF_SS.borrow().as_ref(), r.left + inner_w * 0.56, r.top + sf(4.0), r.right - sf(6.0), r.bottom - sf(3.0), pal.text, 1.0);
                hits.push(ActionHit { rect: r, action_id: format!("v2:select:{id}") });
                y += rh + sf(6.0);
            }
        }
    }

    ensure_slot_vecs();
    SLOT_HITS.borrow_mut()[slot] = hits;
}

// ============================================================================
// Built-in Widget Node Builders & Native Draw Entrypoint
// ============================================================================

/// Format seconds as `m:ss` or `h:mm:ss` for long videos/tracks.
fn wg_fmt_dur(sec: i32) -> String {
    let s = sec.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Draw the desktop "Now Playing" media/video widget (cover, title, artist/source or live lyrics, timeline, controls).
fn draw_media_widget(slot: usize, style: WidgetStyle, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let (acc, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(14.0);
    let mut hits = Vec::new();

    let (title, artist, status, pos_ms_now, pos_s, dur_s) = {
        let m = MEDIA.borrow();
        let tn = m.title.iter().position(|&c| c == 0).unwrap_or(m.title.len());
        let an = m.artist.iter().position(|&c| c == 0).unwrap_or(m.artist.len());
        let title = String::from_utf16_lossy(&m.title[..tn]);
        let artist = String::from_utf16_lossy(&m.artist[..an]);
        let span = m.tl_end - m.tl_start;
        let dur_s = if m.has && span > 10_000_000 { (span / 10_000_000) as i32 } else { 0 };
        let mut ps = (m.tl_pos - m.tl_start) as f64 / 1e7;
        if m.status == 4 && m.tl_upd > 0 {
            let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
            let now_ft = (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64;
            let el = (now_ft - m.tl_upd) as f64 / 1e7;
            if el > 0.0 && el < 6.0 * 3600.0 {
                ps += el;
            }
        }
        let clamped_s = if dur_s > 0 { ps.clamp(0.0, dur_s as f64) } else { ps.max(0.0) };
        let pos_ms_now = (clamped_s * 1000.0) as i64;
        let pos_s = clamped_s as i32;
        (title, artist, m.status, pos_ms_now, pos_s, dur_s)
    };

    if title.is_empty() {
        SLOT_BG_ACT.borrow_mut()[slot] = Some("app:media".into());
        let cx = w * 0.5;
        let cy = h * 0.5;
        fill_rr(cx - sf(20.0), cy - sf(32.0), cx + sf(20.0), cy + sf(8.0), sf(12.0), pal.accent_soft, 1.0);
        glyph(0xE8D6, TF_GLYPH_MD.borrow().as_ref(), cx, cy - sf(12.0), sf(12.0), acc, 1.0);
        text("Nothing playing", TF_SSC.borrow().as_ref(), pad, cy + sf(12.0), w - pad, cy + sf(30.0), pal.text, 1.0);
        text("Music & video will appear here", TF_XSC.borrow().as_ref(), pad, cy + sf(29.0), w - pad, cy + sf(45.0), pal.sub, 1.0);
        SLOT_HITS.borrow_mut()[slot] = hits;
        return;
    }

    let art = sf(58.0);
    let has_art = media_has_art();
    let tx = if has_art {
        // Soft elevation behind real album art; leave completely clean when track has no thumbnail
        fill_rr(pad + sf(1.0), pad + sf(3.0), pad + art - sf(1.0), pad + art + sf(2.0), sf(10.0), rgba(0, 0, 0, if LIGHT.get() { 0.12 } else { 0.34 }), 1.0);
        draw_art(pad, pad, art);
        pad + art + sf(12.0)
    } else {
        pad
    };
    let tr = w - pad;
    let src = media_source_name(40);
    let sub_base = if !artist.is_empty() && !src.is_empty() {
        format!("{artist} \u{00B7} {src}")
    } else if !artist.is_empty() {
        artist.clone()
    } else if !src.is_empty() {
        src
    } else {
        "Now Playing".to_string()
    };

    // Show synced lyric line if active, otherwise status badge + artist & source app
    let lyr_key = super::lyrics::key(&artist, &title);
    let lyr_line = if NOTCH_LYRICS.get() {
        super::lyrics::line(&lyr_key, pos_ms_now).filter(|l| !l.trim().is_empty())
    } else {
        None
    };

    text(&title, TF_SS.borrow().as_ref(), tx, pad + sf(1.0), tr, pad + sf(21.0), pal.text, 1.0);
    // Live playing dot beside artist/source
    let dot_col = if status == 4 { acc } else { pal.sub };
    disc(tx + sf(3.5), pad + sf(30.0), sf(3.0), dot_col);
    text(&sub_base, TF_XS.borrow().as_ref(), tx + sf(11.0), pad + sf(22.0), tr, pad + sf(38.0), pal.sub, 1.0);
    if let Some(ll) = lyr_line {
        text(&ll, TF_XS.borrow().as_ref(), tx, pad + sf(40.0), tr, pad + sf(57.0), acc_ink, 1.0);
    }

    // Timeline bar + elapsed/total duration (1-second exact interpolation + glowing scrubber thumb)
    let py = pad + art + sf(16.0);
    if dur_s > 0 {
        let lw = sf(40.0);
        let a = wg_fmt_dur(pos_s);
        let z = wg_fmt_dur(dur_s);
        text(&a, TF_XS.borrow().as_ref(), pad, py - sf(8.0), pad + lw, py + sf(8.0), if status == 4 { pal.text } else { pal.sub }, 0.92);
        text(&z, TF_XS.borrow().as_ref(), w - pad - lw, py - sf(8.0), w - pad, py + sf(8.0), pal.sub, 1.0);
        let bl = pad + lw + sf(4.0);
        let br = w - pad - lw - sf(4.0);
        let frac = (pos_s as f32 / dur_s as f32).clamp(0.0, 1.0);
        fill_rr(bl, py - sf(2.2), br, py + sf(2.2), sf(2.2), pal.track, 1.0);
        let fx = bl + (br - bl) * frac;
        if frac > 0.004 {
            fill_rr(bl, py - sf(2.2), fx, py + sf(2.2), sf(2.2), acc, 1.0);
        }
        // Crisp scrubber knob at current playback position
        disc(fx, py, sf(5.2), D2D1_COLOR_F { a: 0.24, ..acc });
        disc(fx, py, sf(3.4), acc_ink);
        // 10 clickable seek segments along the timeline bar
        let segs = 10usize;
        let sw = (br - bl) / segs as f32;
        for i in 0..segs {
            let sl = bl + i as f32 * sw;
            let f = ((i as f32 + 0.5) / segs as f32).clamp(0.0, 1.0);
            hits.push(ActionHit {
                rect: rf(sl, py - sf(9.0), sl + sw, py + sf(9.0)),
                action_id: format!("cmd:media_seek:{f:.3}"),
            });
        }
    }

    // Transport controls: Prev, Play/Pause (with soft accent halo), Next
    let cy = h - pad - sf(18.0);
    let cx = w * 0.5;
    let acts = ["cmd:media_prev", "cmd:media_toggle", "cmd:media_next"];
    let gls = [0xE892u16, if status == 4 { 0xE769 } else { 0xE768 }, 0xE893];
    for i in 0..3usize {
        let bx = cx + (i as f32 - 1.0) * sf(50.0);
        let rad = if i == 1 { sf(17.5) } else { sf(14.5) };
        if i == 1 {
            disc(bx, cy, rad + sf(3.5), D2D1_COLOR_F { a: 0.20, ..acc });
        }
        let fill = if i == 1 { acc } else { pal.chip_hover };
        let fg = if i == 1 { rgba(255, 255, 255, 1.0) } else { pal.text };
        fill_rr(bx - rad, cy - rad, bx + rad, cy + rad, rad, fill, 0.96);
        glyph(gls[i], TF_GLYPH.borrow().as_ref(), bx, cy, sf(10.0), fg, 1.0);
        hits.push(ActionHit {
            rect: rf(bx - rad, cy - rad, bx + rad, cy + rad),
            action_id: acts[i].to_string(),
        });
    }

    SLOT_HITS.borrow_mut()[slot] = hits;
}

/// Draw widget contents inside base (unscaled) coordinates. Called from `render_pill` (`dock/render.rs`).
pub fn widget_draw(pi: i32, w: f32, h: f32) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let slot = k as usize;
    ensure_slot_vecs();
    SLOT_HITS.borrow_mut()[slot].clear();
    SLOT_BG_ACT.borrow_mut()[slot] = None;

    let Some(id) = wg_id_for_pill(pi) else { return };
    let style = wg_style(pi);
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
fn widget_draw_id(id: &str, slot: usize, style: WidgetStyle, w: f32, h: f32) {
    let mut pal = *PALETTE.borrow();
    if let Some(rgb) = style.text_rgb {
        pal.text = rgb_to_d2d(rgb, 1.0);
        pal.sub = rgb_to_d2d(rgb, 0.72);
    }
    let acc = widget_accent_colors(style, &pal).0;
    let mut cx = Cx {
        acc,
        custom_acc: style.accent_rgb.map(|rgb| rgb_to_d2d(rgb, 1.0)),
        style,
        fscale: (style.font_scale.clamp(80, 130) as f32) / 100.0,
        pal,
        rad: sf(style.corners.radius_dips()),
        w,
        h,
        preview: slot == PREVIEW_SLOT,
        clear: style.surface == WidgetSurface::Transparent,
        hits: Vec::new(),
        bg: None,
    };
    let id = wg_kind(id);
    if draw_extra(id, &mut cx) {
        SLOT_HITS.borrow_mut()[slot] = cx.hits;
        SLOT_BG_ACT.borrow_mut()[slot] = cx.bg;
        return;
    }
    match id {
        "media" => draw_media_widget(slot, style, w, h),
        ext_id => {
            let spec_opt = EXTERNAL_SPECS.borrow().iter().find(|sp| sp.id == ext_id).cloned();
            if let Some(spec) = spec_opt {
                SLOT_BG_ACT.borrow_mut()[slot] = spec.click_action.clone();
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

// ============================================================================
// Click & Action Dispatch
// ============================================================================

fn open_notes_file() {
    let path = notes_file_path();
    if !std::path::Path::new(&path).is_file() {
        let _ = std::fs::write(
            &path,
            "# AetherRS Quick Notes (each line appears on your desktop Notes widget)\r\nShip AetherRS desktop widgets\r\n",
        );
    }
    if !crate::apps::edit_text(&path) {
        super::hooks::shell_open(&path);
    }
}

fn open_widgets_ini_file() {
    let path = widgets_ini_path();
    if !std::path::Path::new(&path).is_file() {
        widgets_save();
    }
    if !crate::apps::edit_text(&path) {
        super::hooks::shell_open(&path);
    }
}

fn dispatch_action(action: &str) -> bool {
    if let Some(a) = action.strip_prefix("wx:") {
        let done = wx_action(a);
        widgets_visibility();
        for id in ["timer", "todo", "toggles", "sound"] {
            invalidate_widget_by_id(id);
        }
        return done;
    }
    if let Some(uri) = action.strip_prefix("open:") {
        let t = uri.trim();
        if crate::shell_ipc::is_safe_action_uri(t) {
            super::hooks::shell_open(t);
            return true;
        }
        return false;
    }
    if let Some(app) = action.strip_prefix("app:") {
        let dir = DIR.borrow().clone();
        match app {
            "files" => {
                let exe = format!("{dir}\\aetherfiles.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                } else {
                    super::hooks::shell_open("explorer.exe");
                }
            }
            "search" => {
                let exe = format!("{dir}\\aethersearch.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "taskmgr" => crate::apps::launch_taskmgr(None),
            "settings" => super::hooks::open_aether_settings(Some("--page=home")),
            "snip" => {
                let exe = format!("{dir}\\aethersnip.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "clock" => {
                let exe = format!("{dir}\\aetherclock.exe");
                if std::path::Path::new(&exe).is_file() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            "cleanup" => run_own("aethercleanup.exe", None),
            "volmixer" => run_own("aethervolmixer.exe", None),
            "terminal" => {
                let _ = crate::terminal_shell::open_external(None, "");
            }
            _ => return false,
        }
        return true;
    }
    match action {
        "cmd:cal_feeds" => {
            let p = super::calendar_sync::ensure_calendars_file();
            super::hooks::shell_open(&p.to_string_lossy());
            true
        }
        "cmd:calendar_sync" => {
            super::calendar_sync::sync_async();
            true
        }
        "cmd:edit_notes" => {
            open_notes_file();
            true
        }
        "cmd:media_prev" => {
            media_cmd(0, "widget");
            true
        }
        "cmd:media_toggle" => {
            media_cmd(1, "widget");
            true
        }
        "cmd:media_next" => {
            media_cmd(2, "widget");
            true
        }
        "app:media" => {
            let dir = DIR.borrow().clone();
            let exe = format!("{dir}\\aethermedia.exe");
            if std::path::Path::new(&exe).is_file() {
                let _ = std::process::Command::new(exe).spawn();
            }
            true
        }
        a if a.starts_with("cmd:media_seek:") => {
            if let Ok(frac) = a["cmd:media_seek:".len()..].parse::<f32>() {
                media_seek(frac);
            }
            true
        }
        _ => false,
    }
}

/// Handle a left-click on widget pill `pi` in unscaled widget coordinates `(x, y)`.
pub fn widget_click(pi: i32, x: i32, y: i32) -> bool {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return false;
    }
    let slot = k as usize;
    let Some(id) = wg_id_for_pill(pi) else { return false };

    if wg_is_edit_mode() {
        let sc = wg_scale(pi); // back to window pixels
        return wg_edit_click(pi, &id, (x as f32 * sc) as i32, (y as f32 * sc) as i32);
    }

    if id == "system" {
        crate::apps::launch_taskmgr(None);
        return true;
    }
    if id == "calendar" {
        let prev = CAL_PREV.get();
        let next = CAL_NEXT.get();
        let head = CAL_HEAD.get();
        if in_rf(&prev, x, y) {
            CAL_OFF.set(CAL_OFF.get() - 1);
        } else if in_rf(&next, x, y) {
            CAL_OFF.set(CAL_OFF.get() + 1);
        } else if in_rf(&head, x, y) {
            CAL_OFF.set(0);
        } else {
            return false;
        }
        super::hooks::relayout();
        if let Some(h) = PILLS.borrow().get(pi as usize).map(|p| p.h) {
            w12_invalidate(h, None, false);
        }
        return true;
    }

    // Check declarative action hit targets first.
    ensure_slot_vecs();
    let hit_act = SLOT_HITS
        .borrow()
        .get(slot)
        .and_then(|list| list.iter().find(|h| in_rf(&h.rect, x, y)).map(|h| h.action_id.clone()));
    if let Some(act) = hit_act {
        return dispatch_action(&act);
    }
    let bg_act = SLOT_BG_ACT.borrow().get(slot).cloned().flatten();
    if let Some(act) = bg_act {
        return dispatch_action(&act);
    }
    false
}

// ============================================================================
// Dragging, Grid Snapping, Resizing & Context Menus
// ============================================================================

pub fn wg_in_grip(h: HWND, x: i32, y: i32) -> bool {
    if wg_is_locked() {
        return false;
    }
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(h, &mut rc) };
    let g = (sf(22.0) / stage_size()).round() as i32;
    x >= rc.right - g && y >= rc.bottom - g
}

fn wg_apply(pi: i32, x: i32, y: i32, sc: f32, resize: bool) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let ku = k as usize;
    let Some(id) = wg_id_for_pill(pi) else { return };
    let mut p = match PILLS.borrow().get(pi as usize) {
        Some(p) => *p,
        None => return,
    };
    if p.h.0.is_null() {
        return;
    }
    if resize {
        let clamped = WidgetBoard::clamp_scale(sc);
        let mut scales = WG_SCALE.get();
        scales[ku] = clamped;
        WG_SCALE.set(scales);
        if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
            pl.scale = clamped;
        }
        let (bw, bh) = wg_base(pi);
        p.w = (bw as f32 * clamped).round() as i32;
        p.ht = (bh as f32 * clamped).round() as i32;
    }
    let (sx, sy) = if resize { (x, y) } else { wg_drop_point(pi, x, y, p.w, p.ht) };
    p.x = sx;
    p.y = sy;
    wg_clamp(&mut p);
    if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
        pl.x = p.x;
        pl.y = p.y;
    }
    if let Some(slot) = PILLS.borrow_mut().get_mut(pi as usize) {
        *slot = p;
    }
    let flags = if resize { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
    // Use SWP_NOREDRAW + synchronous render_pill so layered Mica glass moves & resizes
    // atomically in a single UpdateLayeredWindow commit without black shuttering frames.
    let _ = unsafe {
        SetWindowPos(p.h, None, p.x, p.y, p.w, p.ht, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | flags)
    };
    if let Some(slot) = PILLS.borrow_mut().get_mut(pi as usize) {
        slot.applied = RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht };
    }
    super::hooks::render_pill(p.h, pi);
}

pub fn wg_down(h: HWND, pi: i32, x: i32, y: i32) {
    WG_PILL.set(pi);
    if wg_is_locked() {
        // Locked mode: allow clicks on release, block drag/resize.
        WG_MODE.set(1);
        WG_DOWN.set(edit_cursor());
        edit_capture(h);
        return;
    }
    wg_remember();
    WG_MODE.set(if wg_in_grip(h, x, y) { 3 } else { 1 });
    WG_DOWN.set(edit_cursor());
    let mut rc = WG_START_RC.get();
    let _ = unsafe { GetWindowRect(h, &mut rc) };
    WG_START_RC.set(rc);
    WG_START_SCALE.set(wg_scale(pi));
    edit_capture(h);
}

pub fn wg_drag(pi: i32) {
    if wg_is_locked() || WG_PILL.get() != pi || WG_MODE.get() == 0 {
        return;
    }
    let c = edit_cursor();
    let down = WG_DOWN.get();
    let dx = c.x - down.x;
    let dy = c.y - down.y;
    let mut mode = WG_MODE.get();
    if mode == 1 || mode == 3 {
        if dx.abs() <= s(4.0) && dy.abs() <= s(4.0) {
            return;
        }
        mode += 1;
        WG_MODE.set(mode);
    }
    let start = WG_START_RC.get();
    if mode == 2 {
        wg_apply(pi, start.left + dx, start.top + dy, 0.0, false);
        return;
    }
    let w0 = (start.right - start.left).max(1) as f32;
    let h0 = (start.bottom - start.top).max(1) as f32;
    let fx = (w0 + dx as f32) / w0;
    let fy = (h0 + dy as f32) / h0;
    let grow = fx.max(fy);
    wg_apply(pi, start.left, start.top, WG_START_SCALE.get() * grow, true);
}

pub fn wg_up() -> bool {
    let mode = WG_MODE.get();
    let moved = mode == 2 || mode == 4;
    WG_MODE.set(0);
    WG_PILL.set(-1);
    wg_guides(&[]);
    let cap = unsafe { GetCapture() };
    if !cap.0.is_null() {
        let _ = unsafe { ReleaseCapture() };
    }
    if moved {
        widgets_save();
        gallery_repaint(); // Undo has something to do now
        studio_repaint();
    }
    moved
}

pub fn wg_step(pi: i32, d: f32) {
    if wg_is_locked() {
        return;
    }
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let (x, y) = match PILLS.borrow().get(pi as usize) {
        Some(p) => (p.x, p.y),
        None => return,
    };
    wg_remember();
    let sc = WG_SCALE.get()[k as usize] + d;
    wg_apply(pi, x, y, sc, true);
    widgets_save();
}

/// List all available widgets `(id, display_name, enabled)` — built-in first, then external SDK widgets.
fn all_widget_entries() -> Vec<(String, String, bool)> {
    let board = BOARD.borrow();
    let mut out = Vec::new();
    for def in BUILTIN_WIDGETS {
        let on = board.get(def.id).map_or(def.default_enabled, |p| p.enabled);
        out.push((def.id.to_string(), def.label.to_string(), on));
    }
    for sp in EXTERNAL_SPECS.borrow().iter() {
        let on = board.get(&sp.id).map_or(true, |p| p.enabled);
        out.push((sp.id.clone(), format!("{} (SDK)", sp.title), on));
    }
    out
}

/// Append a "Desktop widgets >" popup submenu into `parent` (used by `desktop/icons.rs` and `wg_menu`).
pub fn wg_append_desktop_menu(parent: HMENU) {
    let Ok(sub) = (unsafe { CreatePopupMenu() }) else { return };
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
    let cfg = BOARD.borrow().config;
    let entries = all_widget_entries();
    let editing = wg_is_edit_mode();
    unsafe {
        let edit_lbl = if editing { w!("Done editing") } else { w!("Edit") };
        let _ = crate::lang::AppendMenuW(sub, chk(editing), CMD_DESK_LOCK as usize, edit_lbl);
        let _ = crate::lang::AppendMenuW(sub, chk(WIDGETS.get()), CMD_DESK_TOGGLE_MASTER as usize, w!("Show desktop widgets"));
        let _ = crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());

        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_ADD as usize, w!("Add widgets..."));
        // Only what is on the desktop now; the gallery has the full list.
        for (i, (_, label, _)) in entries.iter().enumerate().filter(|(_, e)| e.2) {
            let lbl_w = to_wide_z(&label.replace('&', "&&"));
            let _ = crate::lang::AppendMenuW(sub, chk(true), (CMD_DESK_WIDGET_FIRST + i as i32) as usize, pcw(&lbl_w));
        }

        let _ = crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        if let Ok(pre) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_MIN as usize, w!("Minimal (Clock + System)"));
            let _ = crate::lang::AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_PROD as usize, w!("Productivity (Clock + Calendar + Agenda + Notes)"));
            let _ = crate::lang::AppendMenuW(pre, MF_STRING, CMD_DESK_PRESET_POWER as usize, w!("Power (System + Clock + Agenda + Launch + Battery)"));
            let _ = crate::lang::AppendMenuW(sub, MF_POPUP, pre.0 as usize, w!("Layout presets"));
        }
        let _ = crate::lang::AppendMenuW(sub, chk(cfg.snap_to_grid), CMD_DESK_SNAP as usize, w!("Snap to grid (16 px)"));
        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_AUTOARRANGE as usize, w!("Auto-arrange active widgets"));
        let _ = crate::lang::AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_OPEN_INI as usize, w!("Edit widgets.ini..."));
        let _ = crate::lang::AppendMenuW(sub, MF_STRING, CMD_DESK_RESET_ALL as usize, w!("Reset all widget layouts"));
        let _ = crate::lang::AppendMenuW(parent, MF_POPUP, sub.0 as usize, w!("Desktop widgets"));
    }
}

/// Handle a command ID selected from the shared "Desktop widgets" submenu. Returns `true` if handled.
pub fn wg_handle_desktop_cmd(cmd: i32) -> bool {
    if !(WG_DESK_CMD_BASE..=WG_DESK_CMD_LAST).contains(&cmd) {
        return false;
    }
    match cmd {
        CMD_DESK_TOGGLE_MASTER => {
            WIDGETS.set(!WIDGETS.get());
            save_settings();
            super::hooks::relayout();
        }
        CMD_DESK_SNAP => {
            let mut b = BOARD.borrow_mut();
            b.config.snap_to_grid = !b.config.snap_to_grid;
            drop(b);
            widgets_save();
        }
        CMD_DESK_LOCK => {
            wg_toggle_edit_mode();
        }
        CMD_DESK_BAR => wg_edit_taskbar(),
        CMD_DESK_AUTOARRANGE => {
            {
                let mut b = BOARD.borrow_mut();
                for p in &mut b.items {
                    p.x = NO_POS;
                    p.y = NO_POS;
                }
            }
            widgets_save();
            super::hooks::relayout();
        }
        CMD_DESK_ADD => {
            wg_set_edit_mode(true);
            wg_gallery_show(true);
        }
        CMD_DESK_OPEN_INI => open_widgets_ini_file(),
        CMD_DESK_RESET_ALL => {
            let mut fresh = WidgetBoard::new();
            for def in BUILTIN_WIDGETS {
                fresh.ensure(def.id, def.default_enabled);
            }
            *BOARD.borrow_mut() = fresh;
            widgets_save();
            super::hooks::relayout();
        }
        CMD_DESK_PRESET_MIN => {
            WIDGETS.set(true);
            BOARD.borrow_mut().apply_preset(LayoutPreset::Minimal, BUILTIN_IDS);
            widgets_save();
            save_settings();
            super::hooks::relayout();
        }
        CMD_DESK_PRESET_PROD => {
            WIDGETS.set(true);
            BOARD.borrow_mut().apply_preset(LayoutPreset::Productivity, BUILTIN_IDS);
            widgets_save();
            save_settings();
            super::hooks::relayout();
        }
        CMD_DESK_PRESET_POWER => {
            WIDGETS.set(true);
            BOARD.borrow_mut().apply_preset(LayoutPreset::Power, BUILTIN_IDS);
            widgets_save();
            save_settings();
            super::hooks::relayout();
        }
        c if c >= CMD_DESK_WIDGET_FIRST => {
            let idx = (c - CMD_DESK_WIDGET_FIRST) as usize;
            if let Some((id, _, on)) = all_widget_entries().get(idx) {
                let _ = wg_set_enabled(id, !on);
            }
        }
        _ => return false,
    }
    // A window may have changed hands without moving, so everything is drawn again.
    super::hooks::invalidate_pills(false, true);
    gallery_repaint();
    true
}

/// Per-widget right-click customization menu (surface, opacity, corners, accent, border, size, position, board).
pub fn wg_menu(h: HWND, pi: i32, pt: POINT) {
    let k = wg_slot_idx(pi);
    if k < 0 {
        return;
    }
    let Some(id) = wg_id_for_pill(pi) else { return };
    let (sc, has_pos, st) = {
        let b = BOARD.borrow();
        let pl = b.get(&id);
        (
            pl.map_or(1.0, |p| p.scale),
            pl.map_or(false, |p| p.x != NO_POS),
            pl.map_or_else(WidgetStyle::default, |p| p.style),
        )
    };
    let locked = wg_is_locked();
    let gr = |gray: bool| if gray { MF_GRAYED } else { MF_ENABLED };
    let chk = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };

    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return };
    sync_popup_menu_theme(!LIGHT.get());
    unsafe {
        let edit_lbl = if !locked { w!("Done editing") } else { w!("Edit") };
        let _ = crate::lang::AppendMenuW(m, chk(!locked), CMD_DESK_LOCK as usize, edit_lbl);
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        // Card size, for widgets that have more than one
        let sizes = sizes_of(wg_kind(&id));
        if !sizes.is_empty() {
            if let Ok(sz_m) = CreatePopupMenu() {
                let now = BOARD.borrow().get(&id).map_or(0, |p| p.size);
                let own = BUILTIN_WIDGETS.iter().find(|d| d.id == wg_kind(&id)).map(|d| d.size.base_dips()).unwrap_or_default();
                let fits = |n: u8| now == n || (now == 0 && card_size(&id, n) == Some((own.0 as f32, own.1 as f32)));
                for (n, name) in [(1u8, w!("Small")), (2, w!("Medium")), (3, w!("Large"))] {
                    if sizes.contains(&n) {
                        let _ = crate::lang::AppendMenuW(sz_m, chk(fits(n)), 60 + n as usize, name);
                    }
                }
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, sz_m.0 as usize, w!("Size"));
            }
        }
        // Visual Style submenu
        if let Ok(sf_m) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Glass), 10, w!("Glass (Mica)"));
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Tinted), 11, w!("Accent Tinted"));
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Solid), 12, w!("Solid Card"));
            let _ = crate::lang::AppendMenuW(sf_m, chk(st.surface == WidgetSurface::Transparent), 13, w!("Transparent"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, sf_m.0 as usize, w!("Surface style"));
        }
        // Opacity submenu
        if let Ok(op_m) = CreatePopupMenu() {
            let op = st.clamped_opacity();
            let _ = crate::lang::AppendMenuW(op_m, chk(op >= 95), 20, w!("100% (Full)"));
            let _ = crate::lang::AppendMenuW(op_m, chk((80..95).contains(&op)), 21, w!("85% (Balanced)"));
            let _ = crate::lang::AppendMenuW(op_m, chk((65..80).contains(&op)), 22, w!("70% (Translucent)"));
            let _ = crate::lang::AppendMenuW(op_m, chk(op < 65), 23, w!("55% (Subtle)"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, op_m.0 as usize, w!("Opacity"));
        }
        // Corners submenu
        if let Ok(co_m) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Sharp), 30, w!("Sharp (8 px)"));
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Rounded), 31, w!("Rounded (18 px)"));
            let _ = crate::lang::AppendMenuW(co_m, chk(st.corners == WidgetCorners::Soft), 32, w!("Soft (26 px)"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, co_m.0 as usize, w!("Corners"));
        }
        // Accent color submenu (presets + custom Windows color picker)
        if let Ok(ac_m) = CreatePopupMenu() {
            for (i, (name, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                let nw = to_wide_z(name);
                let _ = crate::lang::AppendMenuW(ac_m, chk(st.accent_rgb == *rgb), 40 + i, pcw(&nw));
            }
            let _ = crate::lang::AppendMenuW(ac_m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(ac_m, MF_STRING, 49, w!("Choose custom color..."));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, ac_m.0 as usize, w!("Accent color"));
        }
        // Background / Text / Border / Font / Shadow submenu
        if let Ok(cl_m) = CreatePopupMenu() {
            let _ = crate::lang::AppendMenuW(cl_m, chk(st.bg_rgb.is_none()), 70, w!("Auto background"));
            let _ = crate::lang::AppendMenuW(cl_m, MF_STRING, 71, w!("Choose background color..."));
            let _ = crate::lang::AppendMenuW(cl_m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(cl_m, chk(st.text_rgb.is_none()), 72, w!("Auto text color"));
            let _ = crate::lang::AppendMenuW(cl_m, MF_STRING, 73, w!("Choose text color..."));
            let _ = crate::lang::AppendMenuW(cl_m, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = crate::lang::AppendMenuW(cl_m, chk(st.border_rgb.is_none()), 74, w!("Auto border color"));
            let _ = crate::lang::AppendMenuW(cl_m, MF_STRING, 75, w!("Choose border color..."));
            let _ = crate::lang::AppendMenuW(cl_m, MF_SEPARATOR, 0, PCWSTR::null());
            let fs = st.font_scale.clamp(80, 130);
            let _ = crate::lang::AppendMenuW(cl_m, chk(fs <= 90), 80, w!("Font size: Compact (85%)"));
            let _ = crate::lang::AppendMenuW(cl_m, chk((91..=108).contains(&fs)), 81, w!("Font size: Normal (100%)"));
            let _ = crate::lang::AppendMenuW(cl_m, chk((109..=120).contains(&fs)), 82, w!("Font size: Large (115%)"));
            let _ = crate::lang::AppendMenuW(cl_m, chk(fs > 120), 83, w!("Font size: Extra large (125%)"));
            let _ = crate::lang::AppendMenuW(m, MF_POPUP, cl_m.0 as usize, w!("Colors & typography"));
        }
        // Widget-specific configuration submenu (only shown for widgets that have dedicated options)
        if wg_kind(&id) == "flipclock" {
            if let Ok(fc_m) = CreatePopupMenu() {
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_24h), 90, w!("24-hour format"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_seconds), 91, w!("Show seconds"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_date), 92, w!("Show date"));
                let _ = crate::lang::AppendMenuW(fc_m, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_style == 0), 93, w!("Style: Classic Dark"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_style == 1), 94, w!("Style: Light Card"));
                let _ = crate::lang::AppendMenuW(fc_m, chk(st.flip_style == 2), 95, w!("Style: Accent Split"));
                let _ = crate::lang::AppendMenuW(m, MF_POPUP, fc_m.0 as usize, w!("Configure Flip Clock"));
            }
        }
        let _ = crate::lang::AppendMenuW(m, chk(st.border), 50, w!("Show border"));
        let _ = crate::lang::AppendMenuW(m, chk(st.shadow), 51, w!("Show shadow"));
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || sc >= 1.8), 1, w!("Bigger\tCtrl+Wheel Up"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || sc <= 0.7), 2, w!("Smaller\tCtrl+Wheel Down"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || (sc - 1.0).abs() < 0.01), 3, w!("Normal size (100%)"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING | gr(locked || !has_pos), 4, w!("Reset position"));
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 6, w!("Hide this widget"));
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        wg_append_desktop_menu(m);
        let _ = crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = crate::lang::AppendMenuW(m, MF_STRING, 5, w!("AetherRS menu"));
    }

    let cmd = super::hooks::track_menu(m, h, pt, true);
    let _ = unsafe { DestroyMenu(m) };

    if wg_handle_desktop_cmd(cmd) {
        return;
    }

    let mut style_changed = false;
    if cmd != 0 {
        wg_remember();
    }
    match cmd {
        1 => wg_step(pi, 0.1),
        2 => wg_step(pi, -0.1),
        3 => wg_step(pi, 1.0 - sc),
        4 => {
            if let Some(pl) = BOARD.borrow_mut().get_mut(&id) {
                pl.x = NO_POS;
                pl.y = NO_POS;
            }
            widgets_save();
            super::hooks::relayout();
        }
        5 => super::hooks::main_menu(h, pt, true),
        6 => {
            let _ = wg_set_enabled(&id, false);
        }
        10..=13 => {
            let sf = match cmd {
                11 => WidgetSurface::Tinted,
                12 => WidgetSurface::Solid,
                13 => WidgetSurface::Transparent,
                _ => WidgetSurface::Glass,
            };
            BOARD.borrow_mut().ensure(&id, true).style.surface = sf;
            style_changed = true;
        }
        20..=23 => {
            let op = match cmd {
                21 => 85,
                22 => 70,
                23 => 55,
                _ => 100,
            };
            BOARD.borrow_mut().ensure(&id, true).style.opacity = op;
            style_changed = true;
        }
        30..=32 => {
            let co = match cmd {
                30 => WidgetCorners::Sharp,
                32 => WidgetCorners::Soft,
                _ => WidgetCorners::Rounded,
            };
            BOARD.borrow_mut().ensure(&id, true).style.corners = co;
            style_changed = true;
        }
        40..=48 => {
            if let Some((_, rgb)) = ACCENT_PRESETS.get((cmd - 40) as usize) {
                BOARD.borrow_mut().ensure(&id, true).style.accent_rgb = *rgb;
                style_changed = true;
            }
        }
        49 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.accent_rgb.unwrap_or(0x3B82F6), None) {
                BOARD.borrow_mut().ensure(&id, true).style.accent_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        70 => {
            BOARD.borrow_mut().ensure(&id, true).style.bg_rgb = None;
            style_changed = true;
        }
        71 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.bg_rgb.unwrap_or(0x181A20), None) {
                BOARD.borrow_mut().ensure(&id, true).style.bg_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        72 => {
            BOARD.borrow_mut().ensure(&id, true).style.text_rgb = None;
            style_changed = true;
        }
        73 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.text_rgb.unwrap_or(0xFFFFFF), None) {
                BOARD.borrow_mut().ensure(&id, true).style.text_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        74 => {
            BOARD.borrow_mut().ensure(&id, true).style.border_rgb = None;
            style_changed = true;
        }
        75 => {
            if let Some(rgb) = aether_core::dialogs::pick_color(h, st.border_rgb.unwrap_or(0x3B82F6), None) {
                BOARD.borrow_mut().ensure(&id, true).style.border_rgb = Some(rgb & 0x00FF_FFFF);
                style_changed = true;
            }
        }
        80..=83 => {
            let fs = [85u8, 100, 115, 125][(cmd - 80) as usize];
            BOARD.borrow_mut().ensure(&id, true).style.font_scale = fs;
            style_changed = true;
        }
        90 => {
            let mut b = BOARD.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.flip_24h = !p.style.flip_24h;
            style_changed = true;
        }
        91 => {
            let mut b = BOARD.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.flip_seconds = !p.style.flip_seconds;
            drop(b);
            second_timer();
            style_changed = true;
        }
        92 => {
            let mut b = BOARD.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.flip_date = !p.style.flip_date;
            style_changed = true;
        }
        93..=95 => {
            BOARD.borrow_mut().ensure(&id, true).style.flip_style = (cmd - 93) as u8;
            style_changed = true;
        }
        61..=63 => wg_set_size(&id, (cmd - 60) as u8),
        50 => {
            let mut b = BOARD.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.border = !p.style.border;
            style_changed = true;
        }
        51 => {
            let mut b = BOARD.borrow_mut();
            let p = b.ensure(&id, true);
            p.style.shadow = !p.style.shadow;
            style_changed = true;
        }
        _ => {}
    }
    if style_changed {
        widgets_save();
        w12_invalidate(h, None, false);
    }
}


