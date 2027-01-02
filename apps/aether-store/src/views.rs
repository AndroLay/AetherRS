//! The pages of the Store: the list of packs (Discover, a kind, or what is installed) and the page of one pack.
//!
//! Each draws into a `Page`, which also gets everything that can be used on it, and answers how high its content is.

use aether_core::lang::tr;
use aether_core::uia::Role;
use aether_ui::widgets::{draw_card, draw_pill};
use aether_ui::{ButtonKind, Color, FontSpec, GridLayout, IconId, Rect, TextAlign};

use crate::catalog::{FilterTag, StoreNav, StorePack};
use crate::page::{Button, Page, StoreHit};
use crate::preview::{draw_labeled_palette, draw_pack_preview, pack_palette, PreviewSlide};

const PAD: f32 = 26.0;

/// What the pages show.
pub struct Shelf<'a> {
    pub packs: &'a [StorePack],
    /// The ids of what is installed.
    pub installed: &'a [String],
    pub saved: &'a [String],
    /// The pack that comes from the internet now.
    pub busy: Option<usize>,
    /// The pack that will be removed with one more click.
    pub sure: Option<usize>,
}

impl Shelf<'_> {
    fn has(&self, p: &StorePack) -> bool {
        self.installed.contains(&p.id)
    }

    /// The first button: what it says, and whether it does something now.
    fn apply(&self, i: usize, revoked: bool) -> Button {
        let p = &self.packs[i];
        // What is in a pack from the internet is only known when it is here.
        let empty = !p.does_something() && (p.is_local || self.has(p));
        let label = match () {
            _ if revoked => "Withdrawn",
            _ if self.busy == Some(i) => "Downloading...",
            _ if self.has(p) => "Apply",
            _ => "Install & Apply",
        };
        Button { enabled: !revoked && !empty && self.busy.is_none(), ..Button::new(label, ButtonKind::Primary, StoreHit::InstallApply(i)) }
    }

    fn preview(&self, i: usize, revoked: bool) -> Button {
        let enabled = !revoked && !self.packs[i].apply_ini.is_empty();
        Button { enabled, ..Button::new("Live Preview", ButtonKind::Secondary, StoreHit::LivePreview(i)) }
    }

    /// The button that keeps a pack for later.
    fn keep(&self, i: usize) -> Button {
        let on = self.saved.contains(&self.packs[i].id);
        let sign = if on { IconId::HeartFilled } else { IconId::Heart };
        Button { on: Some(on), ..Button::sign(sign, "Save for later", StoreHit::Bookmark(i)) }
    }
}

/// The list of packs. `filtered` are the numbers of the ones to show.
pub fn draw_discover_page(p: &mut Page, area: Rect, scroll_y: f32, shelf: &Shelf, nav: StoreNav, filter: FilterTag, filtered: &[usize]) -> f32 {
    let (dc, th) = (p.dc, p.th);
    let x0 = area.x + PAD;
    let w = (area.w - PAD * 2.0).max(360.0);
    let mut y = area.y + 12.0 - scroll_y;

    if nav == StoreNav::Discover {
        if let Some(i) = shelf.packs.iter().position(|p| p.spotlight).or_else(|| filtered.first().copied()) {
            y += featured(p, Rect::new(x0, y, w, 206.0), shelf, i) + 18.0;
        }
    } else {
        p.say(nav.label(), Rect::new(x0, y, w, 30.0), FontSpec::hero(), th.text_primary);
        y += 38.0;
    }

    let mut px = x0;
    for tag in FilterTag::ALL {
        let label = tr(tag.label());
        let r = Rect::new(px, y, (dc.measure_text_width(&label, FontSpec::small()) + 28.0).max(74.0), 28.0);
        draw_pill(dc, th, r, &label, None, filter == tag, p.over(r));
        p.place(r, StoreHit::Filter(tag), Role::Choice(filter == tag), "");
        px = r.right() + 8.0;
    }
    let count_lbl = if filtered.len() == 1 {
        "1 pack".to_string()
    } else {
        format!("{} packs", filtered.len())
    };
    let count_w = dc.measure_text_width(&count_lbl, FontSpec::caption()) + 8.0;
    if px + count_w < x0 + w {
        dc.draw_text(
            &count_lbl,
            Rect::new(x0 + w - count_w, y, count_w, 28.0),
            FontSpec::caption().aligned(TextAlign::Right),
            th.text_muted,
        );
    }
    y += 42.0;

    if filtered.is_empty() {
        let empty = Rect::new(x0, y, w, 120.0);
        draw_card(dc, th, empty, false, false);
        let why = if nav == StoreNav::Saved && filter == FilterTag::All { "The heart on the page of a pack keeps it here for later." } else { "No packs match your current filter or search." };
        p.say(why, empty, FontSpec::body().aligned(TextAlign::Center), th.text_muted);
        y += 140.0;
    } else {
        let cols = if w >= 720.0 { 3 } else if w >= 460.0 { 2 } else { 1 };
        let grid = GridLayout::fixed_columns(Rect::new(x0, y, w, 0.0), cols, 224.0, 16.0);
        for (slot, &i) in filtered.iter().enumerate() {
            let r = grid.cell(slot);
            if r.bottom() >= area.y - 40.0 && r.y <= area.bottom() + 40.0 {
                card(p, r, shelf, i);
            }
            p.place(r, StoreHit::OpenPack(i), Role::Button, &shelf.packs[i].name);
        }
        y += grid.total_height(filtered.len()) + 26.0;
    }

    if nav == StoreNav::Discover {
        y += setups(p, x0, y, w, shelf);
    }
    (y + scroll_y - area.y + 24.0).max(area.h)
}

/// The large card at the top of Discover.
fn featured(p: &mut Page, hero: Rect, shelf: &Shelf, i: usize) -> f32 {
    let (dc, th, pack) = (p.dc, p.th, &shelf.packs[i]);
    let left = (hero.w * 0.44).clamp(220.0, 360.0);
    let rx = hero.x + 14.0 + left + 22.0;
    let rw = (hero.right() - rx - 18.0).max(160.0);
    let buttons = [shelf.apply(i, false), shelf.preview(i, false), shelf.keep(i)];
    let at = p.flow((rx, hero.y + 158.0), rw, &buttons);
    let hero = Rect { h: at[at.len() - 1].bottom() + 14.0 - hero.y, ..hero };

    draw_card(dc, th, hero, p.over(hero), false);
    dc.fill_gradient_h(hero, th.radius_card, Color::TRANSPARENT, th.accent.with_alpha(0.11));
    p.place(hero, StoreHit::OpenPack(i), Role::Button, &pack.name);
    let feat_prev = Rect::new(hero.x + 14.0, hero.y + 14.0, left, hero.h - 28.0);
    draw_pack_preview(dc, pack, PreviewSlide::Desktop, feat_prev, 10.0, None);
    dc.stroke_rounded(feat_prev, 10.0, th.card_border, 1.0);

    let feat_txt = tr("FEATURED");
    let feat_badge = Rect::new(rx, hero.y + 15.0, dc.measure_text_width(&feat_txt, FontSpec::caption()) + 18.0, 20.0);
    dc.fill_rounded(feat_badge, 10.0, th.accent.with_alpha(0.18));
    dc.stroke_rounded(feat_badge, 10.0, th.accent.with_alpha(0.42), 1.0);
    dc.draw_text(&feat_txt, feat_badge, FontSpec::caption().aligned(TextAlign::Center), th.accent);
    dc.draw_text(&pack.name, Rect::new(rx, hero.y + 40.0, rw, 30.0), FontSpec::hero(), th.text_primary);
    dc.draw_text(&pack.origin(), Rect::new(rx, hero.y + 70.0, rw, 20.0), FontSpec::small(), th.text_secondary);
    p.say(&pack.summary, Rect::new(rx, hero.y + 94.0, rw, 54.0), FontSpec::small().wrapped(), th.text_secondary);
    for (r, b) in at.iter().zip(&buttons) {
        p.button(*r, b);
    }
    hero.h
}

/// One pack in the grid.
fn card(p: &Page, r: Rect, shelf: &Shelf, i: usize) {
    let (dc, th, pack) = (p.dc, p.th, &shelf.packs[i]);
    draw_card(dc, th, r, p.over(r), false);
    let prev = Rect::new(r.x + 10.0, r.y + 10.0, r.w - 20.0, 118.0);
    draw_pack_preview(dc, pack, PreviewSlide::Desktop, prev, 8.0, None);
    dc.stroke_rounded(prev, 8.0, th.card_border, 1.0);
    let line = |from: f32, high: f32| Rect::new(r.x + 12.0, prev.bottom() + from, r.w - 24.0, high);
    dc.draw_text(&pack.name, line(8.0, 20.0), FontSpec::body_semi(), th.text_primary);
    dc.draw_text(&pack.origin(), line(27.0, 16.0), FontSpec::small(), th.text_muted);
    p.say(&pack.summary, line(45.0, 32.0), FontSpec::small().wrapped(), th.text_secondary);
    let kind = tr(pack.nav.label());
    let foot_y = r.bottom() - 22.0;
    let sw = pack_palette(pack);
    // Compact 3-dot palette indicator at bottom-right
    let dots = [sw[0].1, sw[2].1, sw[3].1];
    let dots_w = 3.0 * 10.0 + 2.0 * 4.0;
    let dots_x = r.right() - 12.0 - dots_w;
    for (idx, (cr, cg, cb)) in dots.into_iter().enumerate() {
        let cx = dots_x + idx as f32 * 14.0 + 5.0;
        let cy = foot_y + 8.0;
        dc.fill_circle(cx, cy, 4.5, Color::rgb(cr, cg, cb));
        dc.stroke_circle(cx, cy, 4.5, th.card_border, 0.9);
    }
    let foot_w = (dots_x - r.x - 18.0).max(60.0);
    if shelf.has(pack) {
        let inst = format!("{} ✓ · {kind}", tr("Installed"));
        dc.draw_text(&inst, Rect::new(r.x + 12.0, foot_y, foot_w, 16.0), FontSpec::caption(), th.success);
    } else {
        dc.draw_text(&kind, Rect::new(r.x + 12.0, foot_y, foot_w, 16.0), FontSpec::caption(), th.accent);
    }
}

/// The first three whole setups, below the grid.
fn setups(p: &mut Page, x0: f32, mut y: f32, w: f32, shelf: &Shelf) -> f32 {
    let (dc, th, top) = (p.dc, p.th, y);
    let all: Vec<usize> = (0..shelf.packs.len()).filter(|&i| shelf.packs[i].nav == StoreNav::CommunitySetups).take(3).collect();
    if all.is_empty() {
        return 0.0;
    }
    p.say("Setups", Rect::new(x0, y, w, 24.0), FontSpec::heading(), th.text_primary);
    y += 32.0;
    let grid = GridLayout::fixed_columns(Rect::new(x0, y, w, 0.0), all.len(), 86.0, 14.0);
    for (slot, &i) in all.iter().enumerate() {
        let (r, pack) = (grid.cell(slot), &shelf.packs[i]);
        draw_card(dc, th, r, p.over(r), false);
        let thumb = Rect::new(r.x + 10.0, r.y + 10.0, 96.0, r.h - 20.0);
        draw_pack_preview(dc, pack, PreviewSlide::Desktop, thumb, 6.0, None);
        dc.stroke_rounded(thumb, 6.0, th.card_border, 1.0);
        let line = |from: f32, high: f32| Rect::new(thumb.right() + 12.0, r.y + from, r.right() - thumb.right() - 20.0, high);
        dc.draw_text(&pack.name, line(14.0, 20.0), FontSpec::body_semi(), th.text_primary);
        dc.draw_text(&pack.origin(), line(36.0, 18.0), FontSpec::small(), th.text_secondary);
        let badge_y = r.y + 56.0;
        dc.draw_icon(IconId::ShieldCheck, Rect::new(thumb.right() + 12.0, badge_y + 1.5, 12.0, 12.0), th.success);
        p.say(
            "Only settings, no programs",
            Rect::new(thumb.right() + 28.0, badge_y, r.right() - thumb.right() - 36.0, 16.0),
            FontSpec::caption(),
            th.success,
        );
        p.place(r, StoreHit::OpenPack(i), Role::Button, &pack.name);
    }
    y + 106.0 - top
}

/// The page of one pack.
pub fn draw_detail_page(p: &mut Page, area: Rect, scroll_y: f32, shelf: &Shelf, i: usize, revoked: bool, slide: PreviewSlide) -> f32 {
    let (dc, th, pack) = (p.dc, p.th, &shelf.packs[i]);
    let x0 = area.x + PAD;
    let w = (area.w - PAD * 2.0).max(380.0);
    let mut y = area.y + 10.0 - scroll_y;

    // Breadcrumb: ← Discover / <Pack Name>
    let back_label = tr("Discover");
    let back_w = (dc.measure_text_width(&back_label, FontSpec::body_semi()) + 38.0).ceil();
    let back_r = Rect::new(x0, y, back_w, 28.0);
    let back_over = p.over(back_r);
    if back_over {
        dc.fill_rounded(back_r, back_r.h * 0.5, th.pill_hover);
        dc.stroke_rounded(back_r, back_r.h * 0.5, th.card_border, 1.0);
    }
    let back_fg = if back_over { th.text_primary } else { th.text_secondary };
    dc.draw_icon(IconId::Back, Rect::new(back_r.x + 10.0, back_r.center_y() - 6.5, 13.0, 13.0), back_fg);
    dc.draw_text(
        &back_label,
        Rect::new(back_r.x + 28.0, back_r.y, back_r.w - 34.0, back_r.h),
        FontSpec::body_semi(),
        back_fg,
    );
    p.place(back_r, StoreHit::Back, Role::Button, "Back to Discover");
    let sep_x = back_r.right() + 6.0;
    dc.draw_text("/", Rect::new(sep_x, y, 12.0, 28.0), FontSpec::body(), th.text_muted);
    let crumb_x = sep_x + 16.0;
    dc.draw_text(
        &pack.name,
        Rect::new(crumb_x, y, (x0 + w - crumb_x).max(60.0), 28.0),
        FontSpec::body_semi(),
        th.text_primary,
    );
    y += 38.0;

    // The buttons decide how high the card is.
    let left_w = (w * 0.44).clamp(240.0, 370.0);
    let rx = x0 + 16.0 + left_w + 24.0;
    let rw = (x0 + w - rx - 18.0).max(200.0);
    let mut buttons = vec![
        shelf.apply(i, revoked),
        shelf.preview(i, revoked),
        Button::new("Edit Desktop", ButtonKind::Secondary, StoreHit::EditDesktop),
        shelf.keep(i),
        Button::sign(IconId::More, "More actions", StoreHit::OverflowMenu),
    ];
    if !pack.is_builtin && shelf.has(pack) {
        let label = if shelf.sure == Some(i) { "Really remove?" } else { "Remove" };
        buttons.insert(4, Button { enabled: shelf.busy.is_none(), ..Button::new(label, ButtonKind::Ghost, StoreHit::Remove(i)).with(IconId::Trash) });
    }
    let at = p.flow((rx, y + 150.0), rw, &buttons);
    let by = at[at.len() - 1].y;
    let hero = Rect::new(x0, y, w, (by - y + 144.0).max(304.0));
    draw_card(dc, th, hero, false, false);

    let prev = Rect::new(hero.x + 16.0, hero.y + 16.0, left_w, 178.0);
    draw_pack_preview(dc, pack, slide, prev, 10.0, None);
    let tab_w = (left_w - 16.0) / 3.0;
    let thumb_h = 56.0;
    for (n, sl) in PreviewSlide::ALL.into_iter().enumerate() {
        let tx = prev.x + n as f32 * (tab_w + 8.0);
        let ty = prev.bottom() + 10.0;
        let thumb = Rect::new(tx, ty, tab_w, thumb_h);
        let hit_r = Rect::new(tx, ty, tab_w, thumb_h + 20.0);
        let active = sl == slide;
        let hovered = p.over(hit_r);
        draw_pack_preview(dc, pack, sl, thumb, 7.0, None);
        let (line, thick) = if active {
            (th.accent, 2.0)
        } else if hovered {
            (th.text_muted, 1.0)
        } else {
            (th.card_border, 1.0)
        };
        dc.stroke_rounded(thumb, 7.0, line, thick);
        let lbl_col = if active {
            th.accent
        } else if hovered {
            th.text_primary
        } else {
            th.text_muted
        };
        dc.draw_text(
            &tr(sl.label()),
            Rect::new(tx, thumb.bottom() + 4.0, tab_w, 16.0),
            FontSpec::caption().aligned(TextAlign::Center),
            lbl_col,
        );
        p.place(hit_r, StoreHit::Slide(sl), Role::Choice(active), sl.label());
    }

    let line = |from: f32, high: f32| Rect::new(rx, hero.y + from, rw, high);
    dc.draw_text(&pack.name, line(16.0, 30.0), FontSpec::hero(), th.text_primary);
    dc.draw_text(&pack.origin(), line(46.0, 18.0), FontSpec::small(), th.accent);
    let meta = format!("{} · v{} · {} · {}", tr(pack.nav.label()), pack.version, tr(&pack.size_label), pack.license);
    dc.draw_text(&meta, line(66.0, 18.0), FontSpec::small(), th.text_muted);
    p.say(&pack.summary, line(92.0, 54.0), FontSpec::body().wrapped(), th.text_secondary);
    for (r, b) in at.iter().zip(&buttons) {
        p.button(*r, b);
    }

    let (change, color) = if revoked {
        ("This pack was withdrawn for safety and can't be used.".to_string(), th.danger)
    } else {
        (crate::ops::describe_pack_changes(pack), th.text_secondary)
    };
    p.say(&change, Rect::new(rx, by + 40.0, rw, 18.0), FontSpec::caption(), color);
    let mut px = rx;
    for tag in pack.tags.iter().take(3) {
        let tag = tr(tag);
        let r = Rect::new(px, by + 64.0, (dc.measure_text_width(&tag, FontSpec::small()) + 22.0).max(70.0), 24.0);
        if r.right() < hero.right() - 12.0 {
            draw_pill(dc, th, r, &tag, None, false, false);
            px = r.right() + 8.0;
        }
    }
    let (badge, color) = if revoked { ("Withdrawn", th.danger) } else { ("Safe: no programs inside", th.success) };
    let badge = tr(badge);
    let r = Rect::new(rx, by + 94.0, dc.measure_text_width(&badge, FontSpec::caption()) + 38.0, 24.0);
    dc.fill_rounded(r, 12.0, color.with_alpha(0.16));
    dc.stroke_rounded(r, 12.0, color.with_alpha(0.45), 1.0);
    dc.draw_icon(IconId::ShieldCheck, Rect::new(r.x + 8.0, r.center_y() - 6.5, 13.0, 13.0), color);
    dc.draw_text(&badge, Rect::new(r.x + 25.0, r.y, r.w - 26.0, r.h), FontSpec::caption(), color);

    y += hero.h + 18.0;
    let col = (w - 16.0) * 0.5;
    let card_h = 266.0;
    contents(p, Rect::new(x0, y, col, card_h), pack);
    details_and_feedback(p, Rect::new(x0 + col + 16.0, y, col, card_h), pack, i);
    (y + card_h + 24.0 + scroll_y - area.y).max(area.h)
}

fn contents(p: &Page, r: Rect, pack: &StorePack) {
    let (dc, th) = (p.dc, p.th);
    let line = |from: f32, high: f32| Rect::new(r.x + 18.0, r.y + from, r.w - 36.0, high);
    draw_card(dc, th, r, false, false);
    p.say("What's inside", line(14.0, 24.0), FontSpec::heading(), th.text_primary);
    p.say("Colors", line(44.0, 16.0), FontSpec::caption(), th.text_muted);
    let swatches = pack_palette(pack);
    draw_labeled_palette(dc, th, Rect::new(r.x + 18.0, r.y + 64.0, r.w - 36.0, 58.0), &swatches);
    p.say("Parts", line(134.0, 16.0), FontSpec::caption(), th.text_muted);
    for (n, part) in pack.components.iter().take(5).enumerate() {
        let text = format!("•  {}", tr(part));
        dc.draw_text(&text, line(154.0 + n as f32 * 20.0, 18.0), FontSpec::small(), th.text_secondary);
    }
}

fn details_and_feedback(p: &mut Page, r: Rect, pack: &StorePack, i: usize) {
    let (dc, th) = (p.dc, p.th);
    let inner_w = r.w - 36.0;
    let x = r.x + 18.0;
    draw_card(dc, th, r, false, false);

    p.say("Pack Details", Rect::new(x, r.y + 14.0, inner_w, 24.0), FontSpec::heading(), th.text_primary);

    // Balanced 2×2 metadata grid: Version, Size, License, Compatibility
    let half = (inner_w - 12.0) * 0.5;
    let version_val = format!("v{}", pack.version);
    let size_val = tr(&pack.size_label);
    let compat_val = "Windows 10/11 · AetherRS 0.8+";
    let cells = [
        (0, 0, "Version", version_val.as_str()),
        (1, 0, "Size", size_val.as_ref()),
        (0, 1, "License", pack.license.as_str()),
        (1, 1, "Compatibility", compat_val),
    ];
    for (cx, cy, label, value) in cells {
        let cell_x = x + cx as f32 * (half + 12.0);
        let cell_y = r.y + 44.0 + cy as f32 * 34.0;
        p.say(label, Rect::new(cell_x, cell_y, half, 14.0), FontSpec::caption(), th.text_muted);
        dc.draw_text(value, Rect::new(cell_x, cell_y + 15.0, half, 16.0), FontSpec::small(), th.text_primary);
    }

    let mut fy = r.y + 116.0;
    if !pack.changelog.is_empty() {
        p.say("What's new", Rect::new(x, fy, inner_w, 15.0), FontSpec::caption(), th.text_muted);
        p.say(&pack.changelog, Rect::new(x, fy + 17.0, inner_w, 30.0), FontSpec::small().wrapped(), th.text_secondary);
        fy += 52.0;
    }

    // Subtle divider before Feedback
    dc.fill_rect(Rect::new(x, fy, inner_w, 1.0), th.card_border);
    fy += 10.0;

    p.say("Feedback", Rect::new(x, fy, inner_w, 20.0), FontSpec::body_semi(), th.text_primary);
    let desc_h = if pack.changelog.is_empty() { 34.0 } else { 20.0 };
    let desc_spec = if pack.changelog.is_empty() { FontSpec::small().wrapped() } else { FontSpec::small() };
    p.say(
        "Questions, ideas, and opinions about packs are on GitHub Discussions.",
        Rect::new(x, fy + 22.0, inner_w, desc_h),
        desc_spec,
        th.text_secondary,
    );
    let btn_y = (fy + 22.0 + desc_h + 6.0).min(r.bottom() - 42.0);
    let open = Button::new("Open on GitHub", ButtonKind::Secondary, StoreHit::OpenGitHub(i)).with(IconId::ExternalLink);
    p.button(Rect::new(x, btn_y, p.width(&open).min(inner_w), 28.0), &open);
}
