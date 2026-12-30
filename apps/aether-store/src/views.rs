//! Discover, Category Grid, and Pack Detail page renderers for AetherRS Store v2.
//!
//! Designed for 100% visual parity with `aethersettings.exe` and the Store v2 mockup:
//! - Community Spotlight hero card with realistic desktop miniature & live adaptive accent.
//! - Quick filter pills (`Trending`, `Staff Picks`, `New This Week`, `Top Creators`, `Free`).
//! - 3-column pack grid + Community Setups shelf.
//! - Zero-dead-space Pack Detail page (3-slide preview with dark scrim, strict action hierarchy,
//!   `Safe · No Executable` badge, lower 2-column `What's Included` swatches + `Community Reviews`).

use aether_ui::widgets::{draw_button, draw_card, draw_pill};
use aether_ui::{
    ButtonKind, Color, DrawCtx, FontSpec, GridLayout, IconId, Rect, TextAlign, ThemeTokens,
};

use crate::catalog::{FilterTag, StoreNav, StorePack};
use crate::ops::is_installed;
use crate::preview::{draw_pack_preview, draw_palette_swatches, PreviewSlide};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreHit {
    Back,
    Filter(FilterTag),
    OpenPack(usize),
    InstallApply(usize),
    LivePreview(usize),
    Bookmark(usize),
    Slide(PreviewSlide),
    EditDesktop,
    OverflowMenu,
    WriteReview(usize),
    OpenGitHub(usize),
    KeepPreview,
    RevertPreview,
}

#[derive(Clone, Copy, Debug)]
pub struct HitRect {
    pub rect: Rect,
    pub hit: StoreHit,
}

/// Render the Discover or Category catalog page and return `(content_height, hit_rects)`.
#[allow(clippy::too_many_arguments)]
pub fn draw_discover_page(
    dc: &DrawCtx,
    th: &ThemeTokens,
    area: Rect,
    scroll_y: f32,
    nav: StoreNav,
    active_filter: FilterTag,
    packs: &[StorePack],
    filtered: &[usize],
    bookmarks: &[String],
    hover: (f32, f32),
) -> (f32, Vec<HitRect>) {
    let mut hits = Vec::with_capacity(64);
    let pad = 26.0;
    let x0 = area.x + pad;
    let w = (area.w - pad * 2.0).max(360.0);
    let mut y = area.y + 12.0 - scroll_y;

    // 1. Community Spotlight Hero Card on Discover
    if nav == StoreNav::Discover {
        if let Some(spot_idx) = packs.iter().position(|p| p.spotlight).or_else(|| filtered.first().copied()) {
            let p = &packs[spot_idx];
            let hero_h = 206.0;
            let hero = Rect::new(x0, y, w, hero_h);
            draw_card(dc, th, hero, hero.contains(hover.0, hover.1), false);
            dc.fill_gradient_h(hero, th.radius_card, Color::TRANSPARENT, th.accent.with_alpha(0.11));

            let prev_w = (w * 0.44).clamp(220.0, 360.0);
            let prev_r = Rect::new(hero.x + 14.0, hero.y + 14.0, prev_w, hero_h - 28.0);
            draw_pack_preview(dc, p, PreviewSlide::Desktop, prev_r, 10.0, None);
            hits.push(HitRect { rect: prev_r, hit: StoreHit::OpenPack(spot_idx) });

            let rx = prev_r.right() + 22.0;
            let rw = (hero.right() - rx - 18.0).max(160.0);
            dc.draw_text("COMMUNITY SPOTLIGHT", Rect::new(rx, hero.y + 18.0, rw, 16.0), FontSpec::caption(), th.accent);
            dc.draw_text(&p.name, Rect::new(rx, hero.y + 38.0, rw, 30.0), FontSpec::hero(), th.text_primary);
            let meta = format!("{}  ·  {}{}", p.creator, stars(p), p.installs_label);
            dc.draw_text(&meta, Rect::new(rx, hero.y + 68.0, rw, 20.0), FontSpec::small(), th.text_secondary);
            dc.draw_text(&p.summary, Rect::new(rx, hero.y + 92.0, rw, 44.0), FontSpec::small().wrapped(), th.text_secondary);

            let by = hero.bottom() - 48.0;
            let btn_apply = Rect::new(rx, by, 134.0, 34.0);
            let installed = is_installed(p);
            draw_button(
                dc,
                th,
                btn_apply,
                if installed { "Apply ✓" } else { "Install & Apply" },
                None,
                ButtonKind::Primary,
                btn_apply.contains(hover.0, hover.1),
                false,
                false,
            );
            hits.push(HitRect { rect: btn_apply, hit: StoreHit::InstallApply(spot_idx) });

            let btn_prev = Rect::new(btn_apply.right() + 10.0, by, 114.0, 34.0);
            draw_button(
                dc,
                th,
                btn_prev,
                "Live Preview",
                None,
                ButtonKind::Secondary,
                btn_prev.contains(hover.0, hover.1),
                false,
                false,
            );
            hits.push(HitRect { rect: btn_prev, hit: StoreHit::LivePreview(spot_idx) });

            let btn_bm = Rect::new(btn_prev.right() + 10.0, by, 34.0, 34.0);
            let is_bm = bookmarks.iter().any(|b| b == &p.id);
            draw_button(
                dc,
                th,
                btn_bm,
                "",
                Some(if is_bm { IconId::HeartFilled } else { IconId::Bookmark }),
                ButtonKind::Secondary,
                btn_bm.contains(hover.0, hover.1),
                false,
                false,
            );
            hits.push(HitRect { rect: btn_bm, hit: StoreHit::Bookmark(spot_idx) });

            y += hero_h + 18.0;
        }
    } else {
        dc.draw_text(nav.label(), Rect::new(x0, y, w, 30.0), FontSpec::hero(), th.text_primary);
        y += 38.0;
    }

    // 2. Quick Filter & Tag Bar
    let mut px = x0;
    for tag in FilterTag::ALL {
        let lbl = tag.label();
        let pw = (dc.measure_text_width(lbl, FontSpec::small()) + 28.0).max(74.0);
        let pr = Rect::new(px, y, pw, 28.0);
        draw_pill(dc, th, pr, lbl, None, active_filter == tag, pr.contains(hover.0, hover.1));
        hits.push(HitRect { rect: pr, hit: StoreHit::Filter(tag) });
        px += pw + 8.0;
    }
    y += 42.0;

    // 3. 3-Column Live Pack Grid
    if filtered.is_empty() {
        let empty = Rect::new(x0, y, w, 120.0);
        draw_card(dc, th, empty, false, false);
        dc.draw_text(
            "No packs match your current filter or search.",
            empty,
            FontSpec::body().aligned(TextAlign::Center),
            th.text_muted,
        );
        y += 140.0;
    } else {
        let cols = if w >= 720.0 { 3 } else if w >= 460.0 { 2 } else { 1 };
        let card_h = 224.0;
        let grid = GridLayout::fixed_columns(Rect::new(x0, y, w, 0.0), cols, card_h, 16.0);
        for (slot, &pack_idx) in filtered.iter().enumerate() {
            let p = &packs[pack_idx];
            let r = grid.cell(slot);
            if r.bottom() >= area.y - 40.0 && r.y <= area.bottom() + 40.0 {
                let hot = r.contains(hover.0, hover.1);
                draw_card(dc, th, r, hot, false);
                let prev = Rect::new(r.x + 10.0, r.y + 10.0, r.w - 20.0, 118.0);
                draw_pack_preview(dc, p, PreviewSlide::Desktop, prev, 8.0, None);
                dc.draw_text(&p.name, Rect::new(r.x + 12.0, prev.bottom() + 8.0, r.w - 24.0, 20.0), FontSpec::body_semi(), th.text_primary);
                let sub = format!("{} · {}{}", p.creator, stars(p), p.installs_label);
                dc.draw_text(&sub, Rect::new(r.x + 12.0, prev.bottom() + 27.0, r.w - 24.0, 16.0), FontSpec::small(), th.text_muted);
                dc.draw_text(&p.summary, Rect::new(r.x + 12.0, prev.bottom() + 45.0, r.w - 24.0, 32.0), FontSpec::small().wrapped(), th.text_secondary);
                let foot = if is_installed(p) {
                    format!("Installed ✓ · {}", p.nav.label())
                } else if p.is_builtin {
                    format!("Built-in · {}", p.nav.label())
                } else {
                    format!("Community · {}", p.nav.label())
                };
                dc.draw_text(&foot, Rect::new(r.x + 12.0, r.bottom() - 22.0, r.w - 24.0, 16.0), FontSpec::caption(), th.accent);
            }
            hits.push(HitRect { rect: r, hit: StoreHit::OpenPack(pack_idx) });
        }
        y += grid.total_height(filtered.len()) + 26.0;
    }

    // 4. Community Setups & Creators Shelf on Discover
    if nav == StoreNav::Discover {
        dc.draw_text("Community Setups & Creators", Rect::new(x0, y, w, 24.0), FontSpec::heading(), th.text_primary);
        y += 32.0;
        let setups: Vec<usize> = packs
            .iter()
            .enumerate()
            .filter(|(_, p)| p.nav == StoreNav::CommunitySetups || p.verified)
            .take(3)
            .map(|(i, _)| i)
            .collect();
        let grid = GridLayout::fixed_columns(Rect::new(x0, y, w, 0.0), setups.len().clamp(1, 3), 86.0, 14.0);
        for (slot, &pack_idx) in setups.iter().enumerate() {
            let p = &packs[pack_idx];
            let r = grid.cell(slot);
            draw_card(dc, th, r, r.contains(hover.0, hover.1), false);
            let thumb = Rect::new(r.x + 10.0, r.y + 10.0, 96.0, r.h - 20.0);
            draw_pack_preview(dc, p, PreviewSlide::Desktop, thumb, 6.0, None);
            dc.draw_text(&p.name, Rect::new(thumb.right() + 12.0, r.y + 14.0, r.right() - thumb.right() - 20.0, 20.0), FontSpec::body_semi(), th.text_primary);
            dc.draw_text(&format!("{} · {}", p.creator, p.installs_label), Rect::new(thumb.right() + 12.0, r.y + 36.0, r.right() - thumb.right() - 20.0, 18.0), FontSpec::small(), th.text_secondary);
            dc.draw_text("1-Click Setup · Safe", Rect::new(thumb.right() + 12.0, r.y + 56.0, r.right() - thumb.right() - 20.0, 16.0), FontSpec::caption(), th.success);
            hits.push(HitRect { rect: r, hit: StoreHit::OpenPack(pack_idx) });
        }
        y += 106.0;
    }

    let content_h = (y + scroll_y - area.y + 24.0).max(area.h);
    (content_h, hits)
}

/// Render the zero-dead-space Pack Detail page and return `(content_height, hit_rects)`.
#[allow(clippy::too_many_arguments)]
pub fn draw_detail_page(
    dc: &DrawCtx,
    th: &ThemeTokens,
    area: Rect,
    scroll_y: f32,
    pack_idx: usize,
    pack: &StorePack,
    is_revoked: bool,
    slide: PreviewSlide,
    hover: (f32, f32),
) -> (f32, Vec<HitRect>) {
    let mut hits = Vec::with_capacity(32);
    let pad = 26.0;
    let x0 = area.x + pad;
    let w = (area.w - pad * 2.0).max(380.0);
    let mut y = area.y + 10.0 - scroll_y;

    // Breadcrumb
    let back_r = Rect::new(x0, y, 164.0, 28.0);
    draw_button(
        dc,
        th,
        back_r,
        "Back to Discover",
        Some(IconId::Back),
        ButtonKind::Ghost,
        back_r.contains(hover.0, hover.1),
        false,
        false,
    );
    hits.push(HitRect { rect: back_r, hit: StoreHit::Back });
    y += 38.0;

    // Upper Hero Card
    let hero_h = 294.0;
    let hero = Rect::new(x0, y, w, hero_h);
    draw_card(dc, th, hero, false, false);

    let left_w = (w * 0.44).clamp(240.0, 370.0);
    let main_prev = Rect::new(hero.x + 16.0, hero.y + 16.0, left_w, 178.0);
    draw_pack_preview(dc, pack, slide, main_prev, 10.0, None);

    // 3-slide thumbnail selector with dark bottom scrims
    let tab_gap = 8.0;
    let tab_w = (left_w - tab_gap * 2.0) / 3.0;
    for (i, sl) in PreviewSlide::ALL.into_iter().enumerate() {
        let tr = Rect::new(main_prev.x + i as f32 * (tab_w + tab_gap), main_prev.bottom() + 10.0, tab_w, 58.0);
        draw_pack_preview(dc, pack, sl, tr, 7.0, Some(sl.label()));
        if sl == slide {
            dc.stroke_rounded(tr, 7.0, th.accent, 2.0);
        } else {
            dc.stroke_rounded(tr, 7.0, th.card_border, 1.0);
        }
        hits.push(HitRect { rect: tr, hit: StoreHit::Slide(sl) });
    }

    // Right column metadata & strict action button hierarchy
    let rx = main_prev.right() + 24.0;
    let rw = (hero.right() - rx - 18.0).max(200.0);
    dc.draw_text(&pack.name, Rect::new(rx, hero.y + 16.0, rw, 30.0), FontSpec::hero(), th.text_primary);
    let creator_line = if pack.verified {
        format!("{}  ·  Verified Creator", pack.creator)
    } else {
        pack.creator.clone()
    };
    dc.draw_text(&creator_line, Rect::new(rx, hero.y + 46.0, rw, 18.0), FontSpec::small(), th.accent);
    let meta = format!(
        "{} · v{} · {} · {}{}",
        pack.nav.label(),
        pack.version,
        pack.size_label,
        pack.license,
        if pack.review_count > 0 { format!(" · ★ {:.1} ({})", pack.rating, pack.review_count) } else { String::new() }
    );
    dc.draw_text(&meta, Rect::new(rx, hero.y + 66.0, rw, 18.0), FontSpec::small(), th.text_muted);
    dc.draw_text(&pack.summary, Rect::new(rx, hero.y + 92.0, rw, 54.0), FontSpec::body().wrapped(), th.text_secondary);

    let by = hero.y + 150.0;
    let b_apply = Rect::new(rx, by, 134.0, 34.0);
    draw_button(
        dc,
        th,
        b_apply,
        if is_revoked {
            "Revoked"
        } else if is_installed(pack) {
            "Active / Apply"
        } else {
            "Install & Apply"
        },
        None,
        ButtonKind::Primary,
        !is_revoked && b_apply.contains(hover.0, hover.1),
        false,
        is_revoked,
    );
    if !is_revoked {
        hits.push(HitRect { rect: b_apply, hit: StoreHit::InstallApply(pack_idx) });
    }

    let b_prev = Rect::new(b_apply.right() + 8.0, by, 108.0, 34.0);
    draw_button(dc, th, b_prev, "Live Preview", None, ButtonKind::Secondary, !is_revoked && b_prev.contains(hover.0, hover.1), false, is_revoked);
    if !is_revoked {
        hits.push(HitRect { rect: b_prev, hit: StoreHit::LivePreview(pack_idx) });
    }

    let b_edit = Rect::new(b_prev.right() + 8.0, by, 108.0, 34.0);
    draw_button(dc, th, b_edit, "Edit Desktop", None, ButtonKind::Ghost, b_edit.contains(hover.0, hover.1), false, false);
    hits.push(HitRect { rect: b_edit, hit: StoreHit::EditDesktop });

    let b_more = Rect::new(b_edit.right() + 8.0, by, 34.0, 34.0);
    draw_button(dc, th, b_more, "", Some(IconId::More), ButtonKind::Secondary, b_more.contains(hover.0, hover.1), false, false);
    hits.push(HitRect { rect: b_more, hit: StoreHit::OverflowMenu });

    // Honest 1-line pre-apply change summary
    let change_line = if is_revoked {
        "Blocked: listed in catalog revocation list (revoked.json) — cannot be applied.".to_string()
    } else {
        crate::ops::describe_pack_changes(pack)
    };
    dc.draw_text(
        &change_line,
        Rect::new(rx, by + 40.0, rw, 18.0),
        FontSpec::caption(),
        if is_revoked { th.danger } else { th.text_secondary },
    );

    // Feature & Safety Pills (`Safe · No Executable` or `Revoked`)
    let mut px = rx;
    let py = by + 64.0;
    for tag in pack.tags.iter().take(3) {
        let tw = (dc.measure_text_width(tag, FontSpec::small()) + 22.0).max(70.0);
        if px + tw < hero.right() - 12.0 {
            draw_pill(dc, th, Rect::new(px, py, tw, 24.0), tag, None, false, false);
            px += tw + 8.0;
        }
    }
    let badge_col = if is_revoked { th.danger } else { th.success };
    let badge_w = if is_revoked { 218.0 } else { 152.0 };
    let safe_r = Rect::new(rx, py + 30.0, badge_w, 24.0);
    dc.fill_rounded(safe_r, 12.0, badge_col.with_alpha(0.16));
    dc.stroke_rounded(safe_r, 12.0, badge_col.with_alpha(0.45), 1.0);
    dc.draw_icon(IconId::ShieldCheck, Rect::new(safe_r.x + 8.0, safe_r.center_y() - 6.5, 13.0, 13.0), badge_col);
    dc.draw_text(
        if is_revoked { "Blocked · Revoked by Catalog" } else { "Safe · No Executable" },
        Rect::new(safe_r.x + 25.0, safe_r.y, safe_r.w - 30.0, safe_r.h),
        FontSpec::caption(),
        badge_col,
    );

    y += hero_h + 18.0;

    // Lower 2-Column Information Grid (Zero Dead Space)
    let col_gap = 16.0;
    let col_w = (w - col_gap) * 0.5;
    let lower_h = 248.0;
    let left_card = Rect::new(x0, y, col_w, lower_h);
    let right_card = Rect::new(x0 + col_w + col_gap, y, col_w, lower_h);

    // Left Card: What's Included
    draw_card(dc, th, left_card, false, false);
    dc.draw_text("What's Included", Rect::new(left_card.x + 18.0, left_card.y + 14.0, col_w - 36.0, 24.0), FontSpec::heading(), th.text_primary);
    dc.draw_text("Color palette", Rect::new(left_card.x + 18.0, left_card.y + 44.0, 160.0, 18.0), FontSpec::caption(), th.text_muted);
    draw_palette_swatches(dc, th, left_card.x + 18.0, left_card.y + 66.0, &pack.palette);
    dc.draw_text("Components", Rect::new(left_card.x + 18.0, left_card.y + 102.0, 160.0, 18.0), FontSpec::caption(), th.text_muted);
    let mut cy = left_card.y + 122.0;
    for comp in pack.components.iter().take(4) {
        dc.draw_text(&format!("•  {comp}"), Rect::new(left_card.x + 18.0, cy, col_w - 36.0, 18.0), FontSpec::small(), th.text_secondary);
        cy += 19.0;
    }
    dc.draw_text("Changelog", Rect::new(left_card.x + 18.0, left_card.bottom() - 46.0, 140.0, 16.0), FontSpec::caption(), th.text_muted);
    dc.draw_text(&pack.changelog, Rect::new(left_card.x + 18.0, left_card.bottom() - 28.0, col_w - 36.0, 20.0), FontSpec::small(), th.text_secondary);

    // Right Card: Community Reviews
    draw_card(dc, th, right_card, false, false);
    dc.draw_text("Community Reviews", Rect::new(right_card.x + 18.0, right_card.y + 14.0, col_w - 36.0, 24.0), FontSpec::heading(), th.text_primary);
    dc.draw_text(
        &if pack.review_count > 0 {
            format!("★ {:.1}  ·  {} reviews on GitHub Discussions", pack.rating, pack.review_count)
        } else {
            "No reviews yet".into()
        },
        Rect::new(right_card.x + 18.0, right_card.y + 40.0, col_w - 36.0, 18.0),
        FontSpec::small(),
        th.text_secondary,
    );
    let b_rev = Rect::new(right_card.x + 18.0, right_card.y + 66.0, 114.0, 28.0);
    draw_button(dc, th, b_rev, "Write Review", Some(IconId::Edit), ButtonKind::Secondary, b_rev.contains(hover.0, hover.1), false, false);
    hits.push(HitRect { rect: b_rev, hit: StoreHit::WriteReview(pack_idx) });
    let b_gh = Rect::new(b_rev.right() + 8.0, right_card.y + 66.0, 126.0, 28.0);
    draw_button(dc, th, b_gh, "Open on GitHub", Some(IconId::Users), ButtonKind::Ghost, b_gh.contains(hover.0, hover.1), false, false);
    hits.push(HitRect { rect: b_gh, hit: StoreHit::OpenGitHub(pack_idx) });

    let mut ry = right_card.y + 106.0;
    if pack.reviews.is_empty() {
        dc.draw_text(
            "Be the first to share feedback on GitHub Discussions.",
            Rect::new(right_card.x + 18.0, ry + 12.0, col_w - 36.0, 40.0),
            FontSpec::small().wrapped(),
            th.text_muted,
        );
    } else {
        for rev in pack.reviews.iter().take(2) {
            dc.draw_text(
                &format!("{}  ·  {}★  ·  {}", rev.author, rev.rating, rev.age),
                Rect::new(right_card.x + 18.0, ry, col_w - 36.0, 18.0),
                FontSpec::body_semi(),
                th.text_primary,
            );
            dc.draw_text(&rev.text, Rect::new(right_card.x + 18.0, ry + 19.0, col_w - 36.0, 36.0), FontSpec::small().wrapped(), th.text_secondary);
            ry += 62.0;
        }
    }

    y += lower_h + 24.0;
    let content_h = (y + scroll_y - area.y).max(area.h);
    (content_h, hits)
}

/// The rating in a line of facts; nothing while nobody has rated it.
fn stars(p: &StorePack) -> String {
    if p.review_count > 0 { format!("★ {:.1} · ", p.rating) } else { String::new() }
}
