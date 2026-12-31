//! What every page of the Store draws with: texts in the language of the user, buttons, and the list of everything that
//! can be used. The mouse, the Tab key and screen readers all go by that one list, so none of them knows more.

use aether_core::lang::tr;
use aether_core::uia::{id_of, Item, Role};
use aether_ui::widgets::draw_button;
use aether_ui::{ButtonKind, Color, DrawCtx, FontSpec, GlassMenu, IconId, Rect, Size, ThemeTokens};

use crate::catalog::{FilterTag, StoreNav};
use crate::preview::PreviewSlide;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreHit {
    Search,
    Nav(StoreNav),
    Submit,
    Settings,
    Back,
    Filter(FilterTag),
    OpenPack(usize),
    InstallApply(usize),
    LivePreview(usize),
    Bookmark(usize),
    Remove(usize),
    Slide(PreviewSlide),
    EditDesktop,
    OverflowMenu,
    OpenGitHub(usize),
    KeepPreview,
    RevertPreview,
    Menu(u32),
    /// Only covers what is below it.
    Cover,
}

pub struct HitRect {
    pub rect: Rect,
    pub hit: StoreHit,
    role: Role,
    /// What it is called when that isn't written on it.
    name: String,
}

/// A button that is not placed yet.
pub struct Button {
    pub label: &'static str,
    pub icon: Option<IconId>,
    pub kind: ButtonKind,
    pub hit: StoreHit,
    /// Its name when there is only a picture on it.
    pub name: &'static str,
    /// On or off, for a button that stays pressed.
    pub on: Option<bool>,
    pub enabled: bool,
}

impl Button {
    pub fn new(label: &'static str, kind: ButtonKind, hit: StoreHit) -> Self {
        Self { label, icon: None, kind, hit, name: "", on: None, enabled: true }
    }
    pub fn with(self, icon: IconId) -> Self {
        Self { icon: Some(icon), ..self }
    }
    /// Only a picture, and what it says to a screen reader.
    pub fn sign(icon: IconId, name: &'static str, hit: StoreHit) -> Self {
        Self { icon: Some(icon), name, ..Self::new("", ButtonKind::Secondary, hit) }
    }
}

pub struct Page<'a> {
    pub dc: &'a DrawCtx,
    pub th: &'a ThemeTokens,
    /// Where the mouse is.
    pub mouse: (f32, f32),
    pub hits: Vec<HitRect>,
}

impl<'a> Page<'a> {
    pub fn new(dc: &'a DrawCtx, th: &'a ThemeTokens, mouse: (f32, f32)) -> Self {
        Self { dc, th, mouse, hits: Vec::with_capacity(64) }
    }

    pub fn over(&self, r: Rect) -> bool {
        r.contains(self.mouse.0, self.mouse.1)
    }

    /// A text of the Store. What a pack says about itself goes to `dc.draw_text` as it is.
    pub fn say(&self, text: &str, r: Rect, spec: FontSpec, color: Color) {
        self.dc.draw_text(&tr(text), r, spec, color);
    }

    pub fn place(&mut self, rect: Rect, hit: StoreHit, role: Role, name: &str) {
        self.hits.push(HitRect { rect, hit, role, name: name.into() });
    }

    /// As wide as its words in this language need it.
    pub fn width(&self, b: &Button) -> f32 {
        if b.label.is_empty() {
            return 34.0;
        }
        let sign = if b.icon.is_some() { 20.0 } else { 0.0 };
        (self.dc.measure_text_width(&tr(b.label), FontSpec::body_semi()) + 28.0 + sign).ceil()
    }

    pub fn button(&mut self, r: Rect, b: &Button) {
        let over = b.enabled && self.over(r);
        draw_button(self.dc, self.th, r, &tr(b.label), b.icon, b.kind, over, false, false);
        if b.enabled {
            self.place(r, b.hit, b.on.map_or(Role::Button, Role::Switch), b.name);
        }
    }

    /// Where these buttons stand, one after another. What doesn't fit into `w` begins a new row.
    pub fn flow(&self, (left, top): (f32, f32), w: f32, all: &[Button]) -> Vec<Rect> {
        let (mut x, mut y) = (left, top);
        let one = |b: &Button| {
            let wide = self.width(b).min(w);
            if x > left && x + wide > left + w {
                (x, y) = (left, y + 42.0);
            }
            let r = Rect::new(x, y, wide, 34.0);
            x += wide + 8.0;
            r
        };
        all.iter().map(one).collect()
    }
}

/// The places for the Tab key and for screen readers. The same thing may stand on a page twice.
pub fn spoken(hits: &[HitRect]) -> Vec<Item> {
    let one = |(n, h): (usize, &HitRect)| {
        let twin = hits[..n].iter().filter(|o| o.hit == h.hit).count();
        let id = if twin == 0 { id(h.hit) } else { id_of(&(h.hit, twin)) };
        let item = Item::new(id, h.role, [h.rect.x, h.rect.y, h.rect.right(), h.rect.bottom()]);
        if h.name.is_empty() { item } else { item.called(&h.name) }
    };
    hits.iter().enumerate().map(one).collect()
}

/// The number of a place, to send the frame there.
pub fn id(hit: StoreHit) -> i32 {
    id_of(&hit)
}

/// While the menu is open, only its entries.
pub fn menu_places(menu: &GlassMenu, size: Size) -> Vec<Item> {
    let one = |(_, n, r): (usize, u32, Rect)| Item::new(id(StoreHit::Menu(n)), Role::Button, [r.x, r.y, r.right(), r.bottom()]);
    menu.places(size.w, size.h).into_iter().map(one).collect()
}
