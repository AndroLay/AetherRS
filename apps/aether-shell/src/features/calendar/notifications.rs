//! Draws the list of notifications above the month.

use aether_shell_rt::drawing::{fill_rr, glyph, text};
use aether_shell_rt::win::sf;
use crate::shell::notifications::NotifRecord;
use super::with;
use super::state::*;
use super::view::Colors;

use aether_shell_rt::prelude::*; // bt_card, wf_text_c
use aether_shell_rt::drawing::{RT, TF_GLYPH_SM, bt_card, rf, rgba, wf_text_c};
use aether_shell_rt::theme::LIGHT;
use crate::features::panel_area::pan_hover;
use aether_shell_rt::drawing::{TF_S, TF_SS, TF_XS};

fn card_h(n: &NotifRecord, expanded: bool, in_open_group: bool, text_w: f32) -> f32 {
    if !expanded {
        if in_open_group {
            // Inside an expanded app group: show full title + up to 3 wrapped lines so messages are clearly readable.
            let title_h = if n.title.is_empty() {
                0.0
            } else {
                aether_shell_rt::drawing::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), text_w).clamp(sf(15.0), sf(32.0))
            };
            let body_h = if n.body.is_empty() {
                0.0
            } else {
                aether_shell_rt::drawing::measure_text_wrap_h(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), text_w).clamp(sf(14.0), sf(48.0))
            };
            return (sf(20.0) + title_h + if body_h > 0.0 { body_h + sf(2.0) } else { 0.0 } + sf(8.0)).clamp(sf(52.0), sf(112.0));
        }
        return sf(50.0);
    }
    let title_h = if n.title.is_empty() {
        0.0
    } else {
        aether_shell_rt::drawing::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), text_w).clamp(sf(16.0), sf(42.0))
    };
    let body_h = if n.body.is_empty() {
        0.0
    } else {
        aether_shell_rt::drawing::measure_text_wrap_h(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), text_w).clamp(sf(15.0), sf(84.0))
    };
    // Header (source + timestamp) + title + body + action pills bar + padding
    (sf(30.0) + title_h + if body_h > 0.0 { body_h + sf(4.0) } else { 0.0 } + sf(34.0)).clamp(sf(104.0), sf(204.0))
}

/// `(lx, notif_top, rx, notif_bot)` is the frame around the list.
pub(super) fn draw(c: &Colors, notifs: &[NotifRecord], dnd_on: bool, (lx, notif_top, rx, notif_bot): (f32, f32, f32, f32)) {
    let Colors { c_text, c_sub, c_line, c_chip, c_accent, .. } = *c;
    if notifs.is_empty() {
        with(|s| {
            s.shown_ids.clear();
            s.shown_groups.clear();
            (s.scroll, s.scroll_max) = (0.0, 0.0);
            s.open_group.clear();
        });
        let empty_msg = if dnd_on {
            "\u{2713} All caught up  \u{00B7}  Do not disturb is on"
        } else {
            "\u{2713} All caught up"
        };
        wf_text_c(
            empty_msg,
            TF_S.borrow().as_ref(),
            (lx + rx) * 0.5,
            notif_top,
            notif_bot,
            &c_sub,
        );
    } else {
        // Group notifications per app (newest group first, newest message first inside each group).
        struct NotifGroup<'a> {
            key: String,
            nl_source: bool,
            items: Vec<&'a NotifRecord>,
        }
        let mut groups: Vec<NotifGroup> = Vec::new();
        for n in notifs.iter() {
            let key = crate::shell::notifications::notif_group_key(n);
            if let Some(g) = groups.iter_mut().find(|g| g.key.eq_ignore_ascii_case(&key)) {
                g.items.push(n);
                g.nl_source |= n.nl_source;
            } else {
                groups.push(NotifGroup { key, nl_source: n.nl_source, items: vec![n] });
            }
        }
        // Clear stale open-group state if that app no longer has >= 2 notifications.
        let (open_grp, expanded, scroll, (copied_id, copied_t)) = with(|s| {
            if !s.open_group.is_empty() && !groups.iter().any(|g| g.items.len() >= 2 && g.key.eq_ignore_ascii_case(&s.open_group)) {
                s.open_group.clear();
            }
            (s.open_group.clone(), s.expanded, s.scroll, s.copied)
        });

        let vp_l = lx + sf(4.0);
        let vp_t = notif_top + sf(4.0);
        let vp_r = rx - sf(4.0);
        let vp_b = notif_bot - sf(4.0);
        let vp_h = (vp_b - vp_t).max(sf(40.0));
        let gap = sf(5.0);
        let text_w = (vp_r - vp_l - sf(42.0)).max(sf(120.0));
        let grp_hdr_h = sf(30.0);
        let grp_collapsed_h = sf(66.0);

        let total_h: f32 = groups
            .iter()
            .enumerate()
            .map(|(gi, g)| {
                let h_g = if g.items.len() == 1 {
                    let n = g.items[0];
                    card_h(n, n.id == expanded, false, text_w)
                } else if g.key.eq_ignore_ascii_case(&open_grp) {
                    let items_h: f32 = g
                        .items
                        .iter()
                        .map(|n| card_h(n, n.id == expanded, true, text_w - sf(12.0)))
                        .sum::<f32>()
                        + sf(4.0) * g.items.len().saturating_sub(1) as f32;
                    grp_hdr_h + sf(4.0) + items_h + sf(4.0)
                } else {
                    grp_collapsed_h
                };
                h_g + if gi + 1 < groups.len() { gap } else { 0.0 }
            })
            .sum();

        let max_scroll = (total_h - vp_h).max(0.0);
        let scroll = scroll.clamp(0.0, max_scroll);
        let has_sb = max_scroll > 1.0;
        let content_r = if has_sb { vp_r - sf(8.0) } else { vp_r };

        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe {
                    rt.PushAxisAlignedClip(
                        &rf(vp_l, vp_t, vp_r, vp_b),
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
            }
        }

        let now_ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let mut cur_y = vp_t - scroll;
        let mut vis_ids: Vec<u64> = Vec::new();
        let mut vis_grps: Vec<String> = Vec::new();
        let nl_accent = rgba(56, 189, 248, 1.0);
        let del_red = rgba(239, 68, 68, 1.0);
        let white = rgba(255, 255, 255, 1.0);

        let mut draw_single_card = |n: &NotifRecord, card_l: f32, ry: f32, rh: f32, in_grp: bool| {
            let row_b = ry + rh;
            if row_b <= vp_t || ry >= vp_b || vis_ids.len() >= CARDS_MAX as usize {
                return;
            }
            let slot = vis_ids.len() as i32;
            vis_ids.push(n.id);

            let exp = n.id == expanded;
            let hit_t = ry.max(vp_t);
            let hit_b = row_b.min(vp_b);
            let bar_col = if n.nl_source { nl_accent } else { c_accent };
            let src_label = crate::shell::notifications::clean_source_label(&n.app, &n.aumid, &n.source);
            let app_src = if !n.app.is_empty() && !src_label.eq_ignore_ascii_case(&n.app) {
                format!("{} \u{00B7} {}", n.app, src_label)
            } else if !n.app.is_empty() {
                n.app.clone()
            } else {
                src_label.clone()
            };
            let when = crate::shell::notifications::format_notif_when(&n.time, n.tick_ms);

            if exp {
                let card_bg = if LIGHT.get() { rgba(255, 255, 255, 0.72) } else { rgba(255, 255, 255, 0.065) };
                bt_card(card_l, ry, content_r, row_b, sf(9.0), &card_bg, &bar_col, 1.0);
            } else if in_grp {
                let sub_bg = if LIGHT.get() { rgba(255, 255, 255, 0.50) } else { rgba(255, 255, 255, 0.04) };
                bt_card(card_l, ry, content_r, row_b, sf(8.0), &sub_bg, &c_line, 0.85);
            }
            if hit_b > hit_t {
                pan_hover(card_l, hit_t, content_r, hit_b, sf(9.0), ID_CARD_ROW + slot);
            }
            fill_rr(card_l + sf(4.0), ry + sf(6.0), card_l + sf(6.5), row_b - sf(6.0), sf(1.2), bar_col, if in_grp { 0.72 } else { 1.0 });

            let x_sz = sf(20.0);
            let x_l = content_r - sf(4.0) - x_sz;
            let time_r = if exp { content_r - sf(8.0) } else { x_l - sf(4.0) };
            let tw = aether_shell_rt::drawing::measure_text(&when, TF_XS.borrow().as_ref()).min(sf(96.0));
            let badge_l = card_l + sf(11.0);
            let badge_t = ry + sf(4.0);
            let badge_b = badge_t + sf(18.0);

            if !in_grp {
                let badge_max_r = (time_r - tw - sf(8.0)).max(badge_l + sf(48.0));
                let badge_txt = format!("{app_src} \u{2197}");
                let bw = (aether_shell_rt::drawing::measure_text(&badge_txt, TF_XS.borrow().as_ref()) + sf(10.0))
                    .min(badge_max_r - badge_l)
                    .max(sf(40.0));
                let badge_bg = D2D1_COLOR_F { r: bar_col.r, g: bar_col.g, b: bar_col.b, a: if LIGHT.get() { 0.14 } else { 0.18 } };
                fill_rr(badge_l, badge_t, badge_l + bw, badge_b, sf(6.0), badge_bg, 1.0);
                if badge_b > vp_t && badge_t < vp_b {
                    pan_hover(badge_l, badge_t.max(vp_t), badge_l + bw, badge_b.min(vp_b), sf(6.0), ID_CARD_SRC + slot);
                }
                text(&badge_txt, TF_XS.borrow().as_ref(), badge_l + sf(5.0), badge_t, badge_l + bw - sf(3.0), badge_b, bar_col, 1.0);
                text(&when, TF_XS.borrow().as_ref(), time_r - tw, badge_t, time_r, badge_b, c_sub, 1.0);
            } else {
                // Inside an expanded group: show sender/title cleanly on top left and timestamp on top right + crisp ×
                let top_lbl = if !n.title.is_empty() { n.title.as_str() } else { app_src.as_str() };
                text(crate::lang::keep(top_lbl), TF_SS.borrow().as_ref(), badge_l, badge_t, (time_r - tw - sf(6.0)).max(badge_l + sf(40.0)), badge_b, c_text, 1.0);
                text(&when, TF_XS.borrow().as_ref(), time_r - tw, badge_t, time_r, badge_b, c_sub, 1.0);
            }

            if !exp {
                let x_t = ry + sf(4.0);
                if x_t + x_sz > vp_t && x_t < vp_b {
                    pan_hover(x_l, x_t.max(vp_t), x_l + x_sz, (x_t + x_sz).min(vp_b), sf(6.0), ID_CARD_X + slot);
                }
                glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + x_sz * 0.5, x_t + x_sz * 0.5, sf(6.5), c_sub, 0.85);
                if in_grp {
                    let body_txt = if !n.body.is_empty() { n.body.as_str() } else { n.title.as_str() };
                    aether_shell_rt::drawing::text_wrap(crate::lang::keep(body_txt), TF_XS.borrow().as_ref(), badge_l, badge_b + sf(2.0), content_r - sf(10.0), row_b - sf(4.0), c_sub, 1.0);
                } else {
                    let detail = if !n.title.is_empty() && !n.body.is_empty() {
                        format!("{} \u{2014} {}", n.title, n.body)
                    } else if !n.title.is_empty() {
                        n.title.clone()
                    } else {
                        n.body.clone()
                    };
                    text(crate::lang::keep(&detail), TF_XS.borrow().as_ref(), badge_l, badge_b + sf(2.0), x_l - sf(6.0), row_b - sf(3.0), c_text, 1.0);
                }
            } else {
                // Expanded rich view: full multi-line title + body + Open / Copy / Delete action pills!
                let mut ty = badge_b + sf(5.0);
                let tr = content_r - sf(10.0);
                if !n.title.is_empty() && !in_grp {
                    let th = aether_shell_rt::drawing::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), tr - badge_l).clamp(sf(16.0), sf(42.0));
                    aether_shell_rt::drawing::text_wrap(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), badge_l, ty, tr, ty + th, c_text, 1.0);
                    ty += th + sf(3.0);
                }
                if !n.body.is_empty() {
                    let bh = (row_b - sf(34.0) - ty).max(sf(15.0));
                    aether_shell_rt::drawing::text_wrap(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), badge_l, ty, tr, ty + bh, c_sub, 1.0);
                }
                let ab_b = row_b - sf(6.0);
                let ab_t = ab_b - sf(22.0);
                let mut ax = badge_l;
                let btn_gap = sf(6.0);

                let open_w = sf(58.0);
                fill_rr(ax, ab_t, ax + open_w, ab_b, sf(7.0), bar_col, 1.0);
                if ab_b > vp_t && ab_t < vp_b {
                    pan_hover(ax, ab_t.max(vp_t), ax + open_w, ab_b.min(vp_b), sf(7.0), ID_CARD_OPEN + slot);
                }
                wf_text_c("Open", TF_XS.borrow().as_ref(), ax + open_w * 0.5, ab_t, ab_b, &white);
                ax += open_w + btn_gap;

                let is_copied = copied_id == n.id && now_ms.saturating_sub(copied_t) < 1600;
                let copy_lbl = if is_copied { "Copied" } else { "Copy" };
                let copy_w = sf(58.0);
                bt_card(ax, ab_t, ax + copy_w, ab_b, sf(7.0), &c_chip, &c_line, 1.0);
                if ab_b > vp_t && ab_t < vp_b {
                    pan_hover(ax, ab_t.max(vp_t), ax + copy_w, ab_b.min(vp_b), sf(7.0), ID_CARD_COPY + slot);
                }
                wf_text_c(copy_lbl, TF_XS.borrow().as_ref(), ax + copy_w * 0.5, ab_t, ab_b, if is_copied { &bar_col } else { &c_text });

                let del_w = sf(62.0);
                let del_l = tr - del_w;
                let del_bg = D2D1_COLOR_F { r: del_red.r, g: del_red.g, b: del_red.b, a: if LIGHT.get() { 0.12 } else { 0.18 } };
                fill_rr(del_l, ab_t, tr, ab_b, sf(7.0), del_bg, 1.0);
                if ab_b > vp_t && ab_t < vp_b {
                    pan_hover(del_l, ab_t.max(vp_t), tr, ab_b.min(vp_b), sf(7.0), ID_CARD_X + slot);
                }
                wf_text_c("Delete", TF_XS.borrow().as_ref(), del_l + del_w * 0.5, ab_t, ab_b, &del_red);
            }
        };

        for g in &groups {
            if g.items.len() == 1 {
                let n = g.items[0];
                let rh = card_h(n, n.id == expanded, false, text_w);
                draw_single_card(n, vp_l, cur_y, rh, false);
                cur_y += rh + gap;
            } else {
                let is_open = g.key.eq_ignore_ascii_case(&open_grp);
                let bar_col = if g.nl_source { nl_accent } else { c_accent };
                let newest = g.items[0];
                let when = crate::shell::notifications::format_notif_when(&newest.time, newest.tick_ms);
                let gslot = if vis_grps.len() < CARDS_MAX as usize {
                    let s_i = vis_grps.len() as i32;
                    vis_grps.push(g.key.clone());
                    Some(s_i)
                } else {
                    None
                };

                if !is_open {
                    // Collapsed App Group Card with subtle stacked-card deck layer + group × button
                    let ry = cur_y;
                    let row_b = ry + grp_collapsed_h;
                    cur_y = row_b + gap;
                    if row_b <= vp_t || ry >= vp_b {
                        continue;
                    }
                    // Stacked paper hint underneath
                    fill_rr(vp_l + sf(8.0), row_b - sf(4.0), content_r - sf(8.0), row_b, sf(5.0), c_line, 0.55);
                    let card_b = row_b - sf(3.0);
                    let grp_bg = if LIGHT.get() { rgba(255, 255, 255, 0.62) } else { rgba(255, 255, 255, 0.05) };
                    bt_card(vp_l, ry, content_r, card_b, sf(9.0), &grp_bg, &c_line, 1.0);
                    if let Some(gs) = gslot {
                        pan_hover(vp_l, ry.max(vp_t), content_r, card_b.min(vp_b), sf(9.0), ID_GROUP + gs);
                    }
                    fill_rr(vp_l + sf(4.0), ry + sf(6.0), vp_l + sf(7.0), card_b - sf(6.0), sf(1.5), bar_col, 1.0);

                    // Top row: App badge + Count pill + timestamp + chevron + Group Clear ×
                    let x_sz = sf(20.0);
                    let x_l = content_r - sf(5.0) - x_sz;
                    let x_t = ry + sf(5.0);
                    let chev_l = x_l - sf(18.0);
                    let time_r = chev_l - sf(4.0);
                    let tw = aether_shell_rt::drawing::measure_text(&when, TF_XS.borrow().as_ref()).min(sf(92.0));
                    let bl = vp_l + sf(12.0);
                    let bt = ry + sf(5.0);
                    let bb = bt + sf(18.0);
                    let cnt_s = format!("{}", g.items.len());
                    let cnt_w = (aether_shell_rt::drawing::measure_text(&cnt_s, TF_XS.borrow().as_ref()) + sf(12.0)).max(sf(20.0));
                    let max_app_w = (time_r - tw - cnt_w - sf(14.0) - bl).max(sf(48.0));
                    let app_w = (aether_shell_rt::drawing::measure_text(&g.key, TF_XS.borrow().as_ref()) + sf(10.0)).min(max_app_w);
                    let badge_bg = D2D1_COLOR_F { r: bar_col.r, g: bar_col.g, b: bar_col.b, a: if LIGHT.get() { 0.14 } else { 0.19 } };
                    fill_rr(bl, bt, bl + app_w, bb, sf(6.0), badge_bg, 1.0);
                    text(crate::lang::keep(&g.key), TF_XS.borrow().as_ref(), bl + sf(5.0), bt, bl + app_w - sf(3.0), bb, bar_col, 1.0);
                    let cl = bl + app_w + sf(5.0);
                    fill_rr(cl, bt + sf(1.0), cl + cnt_w, bb - sf(1.0), sf(8.0), bar_col, 0.92);
                    wf_text_c(&cnt_s, TF_XS.borrow().as_ref(), cl + cnt_w * 0.5, bt, bb, &white);
                    text(&when, TF_XS.borrow().as_ref(), time_r - tw, bt, time_r, bb, c_sub, 1.0);
                    glyph(0xE70D, TF_GLYPH_SM.borrow().as_ref(), chev_l + sf(8.0), (bt + bb) * 0.5, sf(6.5), c_sub, 0.85);
                    if let Some(gs) = gslot {
                        if x_t + x_sz > vp_t && x_t < vp_b {
                            pan_hover(x_l, x_t.max(vp_t), x_l + x_sz, (x_t + x_sz).min(vp_b), sf(6.0), ID_GROUP_X + gs);
                        }
                    }
                    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + x_sz * 0.5, x_t + x_sz * 0.5, sf(6.5), c_sub, 0.88);

                    // Preview of latest message + "+N more" hint
                    let preview = if !newest.title.is_empty() && !newest.body.is_empty() {
                        format!("{} \u{2014} {}", newest.title, newest.body)
                    } else if !newest.title.is_empty() {
                        newest.title.clone()
                    } else {
                        newest.body.clone()
                    };
                    text(crate::lang::keep(&preview), TF_XS.borrow().as_ref(), bl, bb + sf(3.0), content_r - sf(10.0), bb + sf(20.0), c_text, 1.0);
                    let more = format!("+{} more from {} \u{00B7} Click to expand", g.items.len() - 1, g.key);
                    text(&more, TF_XS.borrow().as_ref(), bl, bb + sf(20.0), content_r - sf(10.0), card_b - sf(3.0), c_sub, 0.9);
                } else {
                    // Expanded App Group: sticky-style header with Group × + scrollable list of full messages each with its own ×!
                    let hy = cur_y;
                    let hb = hy + grp_hdr_h;
                    if hb > vp_t && hy < vp_b {
                        let hdr_bg = D2D1_COLOR_F { r: bar_col.r, g: bar_col.g, b: bar_col.b, a: if LIGHT.get() { 0.12 } else { 0.16 } };
                        bt_card(vp_l, hy, content_r, hb, sf(8.0), &hdr_bg, &bar_col, 0.85);
                        if let Some(gs) = gslot {
                            pan_hover(vp_l, hy.max(vp_t), content_r, hb.min(vp_b), sf(8.0), ID_GROUP + gs);
                        }
                        let x_sz = sf(20.0);
                        let x_l = content_r - sf(5.0) - x_sz;
                        let x_t = hy + (grp_hdr_h - x_sz) * 0.5;
                        let chev_l = x_l - sf(18.0);
                        let hdr_lbl = format!("{} ({})", g.key, g.items.len());
                        text(crate::lang::keep(&hdr_lbl), TF_SS.borrow().as_ref(), vp_l + sf(10.0), hy, chev_l - sf(6.0), hb, bar_col, 1.0);
                        glyph(0xE70E, TF_GLYPH_SM.borrow().as_ref(), chev_l + sf(8.0), (hy + hb) * 0.5, sf(6.5), bar_col, 0.9);
                        if let Some(gs) = gslot {
                            if x_t + x_sz > vp_t && x_t < vp_b {
                                pan_hover(x_l, x_t.max(vp_t), x_l + x_sz, (x_t + x_sz).min(vp_b), sf(6.0), ID_GROUP_X + gs);
                            }
                        }
                        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + x_sz * 0.5, x_t + x_sz * 0.5, sf(6.5), del_red, 0.92);
                    }
                    cur_y = hb + sf(4.0);
                    for n in &g.items {
                        let rh = card_h(n, n.id == expanded, true, text_w - sf(12.0));
                        draw_single_card(n, vp_l + sf(8.0), cur_y, rh, true);
                        cur_y += rh + sf(4.0);
                    }
                    cur_y += gap;
                }
            }
        }
        with(|s| {
            (s.scroll, s.scroll_max) = (scroll, max_scroll);
            (s.shown_ids, s.shown_groups) = (vis_ids, vis_grps);
        });

        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PopAxisAlignedClip() };
            }
        }

        // Sleek vertical scrollbar thumb when scrollable
        if has_sb {
            let sb_l = vp_r - sf(4.5);
            let sb_r = vp_r - sf(1.5);
            let max_th = (vp_h - sf(8.0)).max(sf(12.0));
            let min_th = sf(22.0).min(max_th);
            let thumb_h = ((vp_h / total_h) * vp_h).clamp(min_th, max_th);
            let frac = (scroll / max_scroll).clamp(0.0, 1.0);
            let thumb_t = vp_t + frac * (vp_h - thumb_h);
            fill_rr(sb_l, vp_t, sb_r, vp_b, sf(1.5), c_line, 0.45);
            fill_rr(sb_l, thumb_t, sb_r, thumb_t + thumb_h, sf(1.5), c_sub, 0.72);
        }
    }
}
