//! Widgets that are described as a list of texts, bars and pictures, as those of other programs are.

use aether_widget_sdk::{WidgetNode, WidgetStyle};
use crate::drawing::{
    BR, RT, TF_H, TF_HUGE, TF_MEDC, TF_S, TF_SC, TF_SS, TF_SSC, TF_XS, TF_XSC, fill_rr, rf, rgba, text,
};
use crate::prelude::*;
use crate::win::sf;
use super::act::ActionHit;
use super::backdrop::{ring_colored, widget_accent_colors};
use super::board::ensure_slot_vecs;
use super::ink::widget_palette;
use super::state::WG;

pub(super) fn in_rf(r: &D2D_RECT_F, x: i32, y: i32) -> bool {
    let (xf, yf) = (x as f32, y as f32);
    xf >= r.left && xf < r.right && yf >= r.top && yf < r.bottom
}

pub(super) fn draw_ellipse_br(e: &D2D1_ELLIPSE, width: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawEllipse(e, brush, width, None::<&ID2D1StrokeStyle>) };
    }
}

/// Render a declarative `WidgetNode` slice natively in Direct2D and record clickable action hit boxes.
pub(super) fn draw_nodes(slot: usize, nodes: &[WidgetNode], style: WidgetStyle, w: f32, h: f32) {
    let (pal, _) = widget_palette(slot, style);
    // Dark text means a light ground.
    let bright = pal.text.g < 0.5;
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
                        } else if bright {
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
                            } else if bright {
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
    WG.hits.borrow_mut()[slot] = hits;
}
