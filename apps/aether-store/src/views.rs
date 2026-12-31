//! The pages of the Store: the list of packs (Discover, a kind, or what is installed) and the page of one pack.
//!
//! Each draws into a `Page`, which also gets everything that can be used on it, and answers how high its content is.

use aether_core::lang::tr;
use aether_core::uia::Role;
use aether_ui::widgets::{draw_card, draw_pill};
use aether_ui::{ButtonKind, Color, FontSpec, GridLayout, IconId, Rect, TextAlign};

use crate::catalog::{FilterTag, StoreNav, StorePack};
use crate::page::{Button, Page, StoreHit};
use crate::preview::{draw_pack_preview, draw_palette_swatches, PreviewSlide};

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
    draw_pack_preview(dc, pack, PreviewSlide::Desktop, Rect::new(hero.x + 14.0, hero.y + 14.0, left, hero.h - 28.0), 10.0, None);

    p.say("FEATURED", Rect::new(rx, hero.y + 18.0, rw, 16.0), FontSpec::caption(), th.accent);
    dc.draw_text(&pack.name, Rect::new(rx, hero.y + 38.0, rw, 30.0), FontSpec::hero(), th.text_primary);
    dc.draw_text(&pack.origin(), Rect::new(rx, hero.y + 68.0, rw, 20.0), FontSpec::small(), th.text_secondary);
    p.say(&pack.summary, Rect::new(rx, hero.y + 92.0, rw, 54.0), FontSpec::small().wrapped(), th.text_secondary);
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
    let line = |from: f32, high: f32| Rect::new(r.x + 12.0, prev.bottom() + from, r.w - 24.0, high);
    dc.draw_text(&pack.name, line(8.0, 20.0), FontSpec::body_semi(), th.text_primary);
    dc.draw_text(&pack.origin(), line(27.0, 16.0), FontSpec::small(), th.text_muted);
    p.say(&pack.summary, line(45.0, 32.0), FontSpec::small().wrapped(), th.text_secondary);
    let kind = tr(pack.nav.label());
    let foot = if shelf.has(pack) { format!("{} ✓ · {kind}", tr("Installed")) } else { kind.into_owned() };
    dc.draw_text(&foot, Rect::new(r.x + 12.0, r.bottom() - 22.0, r.w - 24.0, 16.0), FontSpec::caption(), th.accent);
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
        let line = |from: f32, high: f32| Rect::new(thumb.right() + 12.0, r.y + from, r.right() - thumb.right() - 20.0, high);
        dc.draw_text(&pack.name, line(14.0, 20.0), FontSpec::body_semi(), th.text_primary);
        dc.draw_text(&pack.origin(), line(36.0, 18.0), FontSpec::small(), th.text_secondary);
        p.say("Only settings, no programs", line(56.0, 16.0), FontSpec::caption(), th.success);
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

    let back = Button::new("Back", ButtonKind::Ghost, StoreHit::Back).with(IconId::Back);
    p.button(Rect::new(x0, y, p.width(&back), 28.0), &back);
    y += 38.0;

    // The buttons decide how high the card is.
    let left_w = (w * 0.44).clamp(240.0, 370.0);
    let rx = x0 + 16.0 + left_w + 24.0;
    let rw = (x0 + w - rx - 18.0).max(200.0);
    let mut buttons = vec![
        shelf.apply(i, revoked),
        shelf.preview(i, revoked),
        Button::new("Edit Desktop", ButtonKind::Ghost, StoreHit::EditDesktop),
        shelf.keep(i),
        Button::sign(IconId::More, "More actions", StoreHit::OverflowMenu),
    ];
    if !pack.is_builtin && shelf.has(pack) {
        let label = if shelf.sure == Some(i) { "Really remove?" } else { "Remove" };
        buttons.insert(4, Button { enabled: shelf.busy.is_none(), ..Button::new(label, ButtonKind::Ghost, StoreHit::Remove(i)).with(IconId::Trash) });
    }
    let at = p.flow((rx, y + 150.0), rw, &buttons);
    let by = at[at.len() - 1].y;
    let hero = Rect::new(x0, y, w, (by - y + 144.0).max(294.0));
    draw_card(dc, th, hero, false, false);

    let prev = Rect::new(hero.x + 16.0, hero.y + 16.0, left_w, 178.0);
    draw_pack_preview(dc, pack, slide, prev, 10.0, None);
    let tab_w = (left_w - 16.0) / 3.0;
    for (n, sl) in PreviewSlide::ALL.into_iter().enumerate() {
        let r = Rect::new(prev.x + n as f32 * (tab_w + 8.0), prev.bottom() + 10.0, tab_w, 58.0);
        draw_pack_preview(dc, pack, sl, r, 7.0, Some(&tr(sl.label())));
        let (line, thick) = if sl == slide { (th.accent, 2.0) } else { (th.card_border, 1.0) };
        dc.stroke_rounded(r, 7.0, line, thick);
        p.place(r, StoreHit::Slide(sl), Role::Choice(sl == slide), "");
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
    contents(p, Rect::new(x0, y, col, 248.0), pack);
    feedback(p, Rect::new(x0 + col + 16.0, y, col, 248.0), i);
    (y + 272.0 + scroll_y - area.y).max(area.h)
}

fn contents(p: &Page, r: Rect, pack: &StorePack) {
    let (dc, th) = (p.dc, p.th);
    let line = |from: f32, high: f32| Rect::new(r.x + 18.0, r.y + from, r.w - 36.0, high);
    draw_card(dc, th, r, false, false);
    p.say("What's inside", line(14.0, 24.0), FontSpec::heading(), th.text_primary);
    p.say("Colors", line(44.0, 18.0), FontSpec::caption(), th.text_muted);
    if pack.palette.is_empty() {
        draw_palette_swatches(dc, th, r.x + 18.0, r.y + 66.0, &[pack.accent]);
    } else {
        draw_palette_swatches(dc, th, r.x + 18.0, r.y + 66.0, &pack.palette);
    }
    p.say("Parts", line(102.0, 18.0), FontSpec::caption(), th.text_muted);
    for (n, part) in pack.components.iter().take(4).enumerate() {
        let text = format!("•  {}", tr(part));
        dc.draw_text(&text, line(122.0 + n as f32 * 19.0, 18.0), FontSpec::small(), th.text_secondary);
    }
    if pack.changelog.is_empty() {
        return;
    }
    p.say("What's new", line(202.0, 16.0), FontSpec::caption(), th.text_muted);
    p.say(&pack.changelog, line(220.0, 20.0), FontSpec::small(), th.text_secondary);
}

fn feedback(p: &mut Page, r: Rect, i: usize) {
    let (dc, th) = (p.dc, p.th);
    draw_card(dc, th, r, false, false);
    p.say("Feedback", Rect::new(r.x + 18.0, r.y + 14.0, r.w - 36.0, 24.0), FontSpec::heading(), th.text_primary);
    p.say(
        "Questions, ideas, and opinions about packs are on GitHub Discussions.",
        Rect::new(r.x + 18.0, r.y + 44.0, r.w - 36.0, 40.0),
        FontSpec::small().wrapped(),
        th.text_secondary,
    );
    let open = Button::new("Open on GitHub", ButtonKind::Secondary, StoreHit::OpenGitHub(i)).with(IconId::Users);
    p.button(Rect::new(r.x + 18.0, r.y + 92.0, p.width(&open).min(r.w - 36.0), 28.0), &open);
}
