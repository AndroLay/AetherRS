//! Core reusable widgets (8-10 standard controls) + keyboard focus ring for `aether-ui`.

use crate::icons::IconId;
use crate::layout::Rect;
use crate::render::{Color, DrawCtx, FontSpec, TextAlign};
use crate::theme::ThemeTokens;

/// Visual hierarchy for standard action buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Translucent,
    Danger,
}

/// Draw a consistent button with optional leading icon, hover/pressed feedback, and focus ring.
#[allow(clippy::too_many_arguments)]
pub fn draw_button(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    r: Rect,
    label: &str,
    icon: Option<IconId>,
    kind: ButtonKind,
    hovered: bool,
    pressed: bool,
    focused: bool,
) {
    let (bg, border, fg) = match kind {
        ButtonKind::Primary => (
            if pressed { theme.accent.with_alpha(0.85) } else if hovered { theme.accent_hover } else { theme.accent },
            Color::TRANSPARENT,
            theme.accent_ink,
        ),
        ButtonKind::Secondary => (
            if pressed { theme.card_bg } else if hovered { theme.card_hover } else { theme.card_bg },
            theme.card_border,
            theme.text_primary,
        ),
        ButtonKind::Ghost => (
            if pressed { theme.pill_bg } else if hovered { theme.pill_hover } else { Color::TRANSPARENT },
            Color::TRANSPARENT,
            theme.text_primary,
        ),
        ButtonKind::Translucent => (
            if hovered { Color::rgba(20, 22, 34, 0.78) } else { Color::rgba(14, 16, 26, 0.62) },
            Color::rgba(255, 255, 255, 0.16),
            Color::rgb(245, 246, 252),
        ),
        ButtonKind::Danger => (
            if hovered { theme.danger } else { theme.danger.with_alpha(0.86) },
            Color::TRANSPARENT,
            Color::rgb(255, 255, 255),
        ),
    };

    let rad = theme.radius_control;
    dc.fill_rounded(r, rad, bg);
    if border.a > 0.0 {
        dc.stroke_rounded(r, rad, border, 1.0);
    }
    if focused {
        dc.stroke_rounded(Rect::new(r.x - 1.5, r.y - 1.5, r.w + 3.0, r.h + 3.0), rad + 1.5, theme.focus_ring, 2.0);
    }

    let spec = FontSpec::body_semi().aligned(TextAlign::Center);
    match (icon, label.is_empty()) {
        (Some(ic), true) => {
            let sz = (r.h * 0.48).clamp(13.0, 18.0);
            dc.draw_icon(ic, Rect::new(r.center_x() - sz * 0.5, r.center_y() - sz * 0.5, sz, sz), fg);
        }
        (Some(ic), false) => {
            let tw = dc.measure_text_width(label, spec);
            let sz = 14.0;
            let gap = 6.0;
            let total = sz + gap + tw;
            let x0 = r.center_x() - total * 0.5;
            dc.draw_icon(ic, Rect::new(x0, r.center_y() - sz * 0.5, sz, sz), fg);
            dc.draw_text(
                label,
                Rect::new(x0 + sz + gap, r.y, tw + 4.0, r.h),
                FontSpec::body_semi(),
                fg,
            );
        }
        (None, false) => {
            dc.draw_text(label, r, spec, fg);
        }
        (None, true) => {}
    }
}

/// Draw a filter or status pill (rounded capsule).
pub fn draw_pill(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    r: Rect,
    label: &str,
    icon: Option<IconId>,
    active: bool,
    hovered: bool,
) {
    let bg = if active {
        theme.accent
    } else if hovered {
        theme.pill_hover
    } else {
        theme.pill_bg
    };
    let fg = if active { theme.accent_ink } else { theme.text_secondary };
    dc.fill_rounded(r, r.h * 0.5, bg);
    if !active {
        dc.stroke_rounded(r, r.h * 0.5, theme.card_border, 1.0);
    }
    let spec = FontSpec::small().aligned(TextAlign::Center);
    if let Some(ic) = icon {
        let tw = dc.measure_text_width(label, spec);
        let sz = 12.5;
        let x0 = r.center_x() - (sz + 5.0 + tw) * 0.5;
        dc.draw_icon(ic, Rect::new(x0, r.center_y() - sz * 0.5, sz, sz), fg);
        dc.draw_text(label, Rect::new(x0 + sz + 5.0, r.y, tw + 4.0, r.h), FontSpec::small(), fg);
    } else {
        dc.draw_text(label, r, spec, fg);
    }
}

/// Draw a standard glass/surface card with subtle 1px border and hover lift.
pub fn draw_card(dc: &DrawCtx, theme: &ThemeTokens, r: Rect, hovered: bool, selected: bool) {
    let bg = if hovered { theme.card_hover } else { theme.card_bg };
    let border = if selected { theme.accent } else { theme.card_border };
    dc.fill_rounded(r, theme.radius_card, bg);
    dc.stroke_rounded(r, theme.radius_card, border, if selected { 1.6 } else { 1.0 });
}

/// Sidebar navigation item descriptor.
#[derive(Clone, Debug)]
pub struct SidebarItem {
    pub id: u32,
    pub label: String,
    pub icon: IconId,
    pub badge: Option<String>,
}

/// Draw a single sidebar navigation row with left accent indicator pill when active.
pub fn draw_sidebar_item(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    r: Rect,
    item: &SidebarItem,
    active: bool,
    hovered: bool,
) {
    if active {
        dc.fill_rounded(r, theme.radius_control, theme.accent_soft);
        dc.fill_rounded(Rect::new(r.x + 2.0, r.y + 8.0, 3.0, r.h - 16.0), 1.5, theme.accent);
    } else if hovered {
        dc.fill_rounded(r, theme.radius_control, theme.pill_bg);
    }
    let fg = if active { theme.text_primary } else { theme.text_secondary };
    let ic_c = if active { theme.accent } else { theme.text_muted };
    dc.draw_icon(item.icon, Rect::new(r.x + 12.0, r.center_y() - 7.5, 15.0, 15.0), ic_c);
    let badge_w = if item.badge.is_some() { 38.0 } else { 8.0 };
    dc.draw_text(
        &item.label,
        Rect::new(r.x + 36.0, r.y, (r.w - 36.0 - badge_w).max(16.0), r.h),
        if active { FontSpec::body_semi() } else { FontSpec::body() },
        fg,
    );
    if let Some(badge) = &item.badge {
        dc.draw_text(
            badge,
            Rect::new(r.right() - 36.0, r.y, 28.0, r.h),
            FontSpec::small().aligned(TextAlign::Right),
            theme.text_muted,
        );
    }
}

/// Lightweight single-line search input state.
#[derive(Clone, Debug, Default)]
pub struct SearchBoxState {
    pub query: String,
    pub focused: bool,
}

impl SearchBoxState {
    pub fn on_char(&mut self, ch: char) -> bool {
        if !self.focused {
            return false;
        }
        match ch {
            '\u{0008}' => self.query.pop().is_some(),
            '\u{001B}' => {
                let had = !self.query.is_empty();
                self.query.clear();
                self.focused = false;
                had
            }
            c if !c.is_control() && self.query.len() < 128 => {
                self.query.push(c);
                true
            }
            _ => false,
        }
    }
}

pub fn draw_search_box(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    r: Rect,
    state: &SearchBoxState,
    placeholder: &str,
) {
    dc.fill_rounded(r, theme.radius_control, theme.input_bg);
    let border = if state.focused { theme.accent } else { theme.input_border };
    dc.stroke_rounded(r, theme.radius_control, border, if state.focused { 1.5 } else { 1.0 });
    dc.draw_icon(IconId::Search, Rect::new(r.x + 10.0, r.center_y() - 7.0, 14.0, 14.0), theme.text_muted);
    let text_r = Rect::new(r.x + 30.0, r.y, (r.w - 40.0).max(12.0), r.h);
    if state.query.is_empty() {
        dc.draw_text(placeholder, text_r, FontSpec::small(), theme.text_muted);
    } else {
        dc.draw_text(&state.query, text_r, FontSpec::body(), theme.text_primary);
        if state.focused {
            let tw = dc.measure_text_width(&state.query, FontSpec::body());
            let cx = (text_r.x + tw + 1.0).min(text_r.right() - 2.0);
            dc.draw_line(cx, r.y + 7.0, cx, r.bottom() - 7.0, theme.accent, 1.5);
        }
    }
}

/// Interactive continuous slider supporting drag, mouse wheel, Shift precision, and double-click reset.
#[derive(Clone, Copy, Debug)]
pub struct SliderState {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub dragging: bool,
}

impl SliderState {
    pub const fn new(min: f32, max: f32, default: f32) -> Self {
        Self { value: default, min, max, default, dragging: false }
    }

    pub fn fraction(&self) -> f32 {
        let span = (self.max - self.min).max(1e-5);
        ((self.value - self.min) / span).clamp(0.0, 1.0)
    }

    pub fn set_from_x(&mut self, r: Rect, x: f32, shift_precision: bool) {
        let pad = 8.0;
        let frac = ((x - (r.x + pad)) / (r.w - pad * 2.0).max(1.0)).clamp(0.0, 1.0);
        let raw = self.min + frac * (self.max - self.min);
        self.value = if shift_precision {
            (raw * 10.0).round() * 0.1
        } else {
            raw
        }
        .clamp(self.min, self.max);
    }

    pub fn on_wheel(&mut self, notches: f32, shift_precision: bool) {
        let step = (self.max - self.min) * if shift_precision { 0.01 } else { 0.05 };
        self.value = (self.value + notches * step).clamp(self.min, self.max);
    }

    pub fn reset(&mut self) {
        self.value = self.default;
    }
}

pub fn draw_slider(dc: &DrawCtx, theme: &ThemeTokens, r: Rect, state: &SliderState, hovered: bool) {
    let pad = 8.0;
    let cy = r.center_y();
    let track_w = (r.w - pad * 2.0).max(4.0);
    let track = Rect::new(r.x + pad, cy - 2.0, track_w, 4.0);
    dc.fill_rounded(track, 2.0, theme.pill_hover);
    let fill_w = track_w * state.fraction();
    dc.fill_rounded(Rect::new(track.x, track.y, fill_w, 4.0), 2.0, theme.accent);
    let kx = track.x + fill_w;
    let kr = if state.dragging { 7.5 } else if hovered { 6.8 } else { 5.8 };
    dc.fill_circle(kx, cy, kr, theme.text_primary);
    dc.stroke_circle(kx, cy, kr, theme.accent, 2.0);
}

/// Numeric `- | value | +` stepper with bounds validation.
#[derive(Clone, Copy, Debug)]
pub struct StepperState {
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

impl StepperState {
    pub const fn new(value: i32, min: i32, max: i32, step: i32) -> Self {
        Self { value, min, max, step }
    }

    pub fn dec(&mut self) {
        self.value = (self.value - self.step).clamp(self.min, self.max);
    }

    pub fn inc(&mut self) {
        self.value = (self.value + self.step).clamp(self.min, self.max);
    }
}

pub fn draw_stepper(
    dc: &DrawCtx,
    theme: &ThemeTokens,
    r: Rect,
    state: &StepperState,
    unit: &str,
) -> (Rect, Rect) {
    let btn_w = r.h.clamp(24.0, 32.0);
    let left = Rect::new(r.x, r.y, btn_w, r.h);
    let right = Rect::new(r.right() - btn_w, r.y, btn_w, r.h);
    let mid = Rect::new(left.right() + 4.0, r.y, (r.w - btn_w * 2.0 - 8.0).max(20.0), r.h);
    dc.fill_rounded(r, theme.radius_control, theme.input_bg);
    dc.stroke_rounded(r, theme.radius_control, theme.input_border, 1.0);
    dc.draw_icon(IconId::Minus, left.inset(crate::layout::Insets::all(7.0)), theme.text_primary);
    dc.draw_icon(IconId::Plus, right.inset(crate::layout::Insets::all(7.0)), theme.text_primary);
    let label = format!("{}{unit}", state.value);
    dc.draw_text(&label, mid, FontSpec::body_semi().aligned(TextAlign::Center), theme.text_primary);
    (left, right)
}

/// Draw a consistent Fluent On/Off toggle switch.
pub fn draw_toggle(dc: &DrawCtx, theme: &ThemeTokens, r: Rect, on: bool, hovered: bool) {
    let w = 40.0;
    let h = 20.0;
    let pill = Rect::new(r.x, r.center_y() - h * 0.5, w, h);
    let bg = if on {
        if hovered { theme.accent_hover } else { theme.accent }
    } else if hovered {
        theme.pill_hover
    } else {
        theme.pill_bg
    };
    dc.fill_rounded(pill, h * 0.5, bg);
    if !on {
        dc.stroke_rounded(pill, h * 0.5, theme.card_border, 1.2);
    }
    let kx = if on { pill.right() - 10.0 } else { pill.x + 10.0 };
    let knob_c = if on { theme.accent_ink } else { theme.text_secondary };
    dc.fill_circle(kx, pill.center_y(), 6.5, knob_c);
}

/// Entry inside a frosted [`GlassMenu`] popup.
#[derive(Clone, Debug)]
pub enum MenuEntry {
    Action {
        id: u32,
        label: String,
        shortcut: Option<String>,
        icon: Option<IconId>,
        checked: bool,
        has_submenu: bool,
    },
    Separator,
}

/// Frosted rounded glass context menu (matching Media Player v2.1 & Store v2 overflow menu).
#[derive(Clone, Debug, Default)]
pub struct GlassMenu {
    pub open: bool,
    pub x: f32,
    pub y: f32,
    pub hovered_index: Option<usize>,
    pub items: Vec<MenuEntry>,
    /// 0 = the usual width.
    pub width: f32,
}

impl GlassMenu {
    pub fn show(&mut self, x: f32, y: f32, items: Vec<MenuEntry>) {
        self.open = true;
        self.x = x;
        self.y = y;
        self.hovered_index = None;
        self.items = items;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.hovered_index = None;
    }

    pub fn bounds(&self, viewport_w: f32, viewport_h: f32) -> Rect {
        let w = if self.width > 0.0 { self.width } else { 228.0 };
        let mut h = 12.0;
        for it in &self.items {
            h += match it {
                MenuEntry::Action { .. } => 32.0,
                MenuEntry::Separator => 9.0,
            };
        }
        let x = self.x.clamp(8.0, (viewport_w - w - 8.0).max(8.0));
        let y = self.y.clamp(8.0, (viewport_h - h - 8.0).max(8.0));
        Rect::new(x, y, w, h)
    }

    pub fn hit_test(&self, px: f32, py: f32, viewport_w: f32, viewport_h: f32) -> Option<(usize, u32)> {
        if !self.open {
            return None;
        }
        let b = self.bounds(viewport_w, viewport_h);
        if !b.contains(px, py) {
            return None;
        }
        self.places(viewport_w, viewport_h).into_iter().find(|(_, _, r)| py >= r.y && py < r.bottom()).map(|(idx, id, _)| (idx, id))
    }

    /// Every entry that can be used: its number in `items`, its id, and where it is.
    pub fn places(&self, viewport_w: f32, viewport_h: f32) -> Vec<(usize, u32, Rect)> {
        let b = self.bounds(viewport_w, viewport_h);
        let mut y = b.y + 6.0;
        let mut all = Vec::with_capacity(self.items.len());
        for (idx, it) in self.items.iter().enumerate() {
            y += match it {
                MenuEntry::Action { id, .. } => {
                    all.push((idx, *id, Rect::new(b.x + 5.0, y, b.w - 10.0, 32.0)));
                    32.0
                }
                MenuEntry::Separator => 9.0,
            };
        }
        all
    }

    /// The arrow keys: the next entry that can be used, and from the last one to the first.
    pub fn step(&mut self, down: bool) {
        let n = self.items.len();
        let at = self.hovered_index.unwrap_or(if down { n.wrapping_sub(1) } else { 0 });
        let way = |k: usize| if down { (at + k) % n } else { (at + n - k) % n };
        self.hovered_index = (1..=n).map(way).find(|&i| matches!(self.items[i], MenuEntry::Action { .. })).or(self.hovered_index);
    }

    /// The entry that Enter would use.
    pub fn chosen(&self) -> Option<u32> {
        match self.items.get(self.hovered_index?)? {
            MenuEntry::Action { id, .. } => Some(*id),
            MenuEntry::Separator => None,
        }
    }

    pub fn draw(&self, dc: &DrawCtx, theme: &ThemeTokens, viewport_w: f32, viewport_h: f32) {
        if !self.open {
            return;
        }
        let b = self.bounds(viewport_w, viewport_h);
        dc.fill_rounded(Rect::new(b.x, b.y + 4.0, b.w, b.h), 10.0, Color::rgba(0, 0, 0, 0.36));
        dc.fill_rounded(b, 10.0, theme.glass_bg);
        dc.stroke_rounded(b, 10.0, theme.glass_border, 1.0);

        let mut y = b.y + 6.0;
        for (idx, it) in self.items.iter().enumerate() {
            match it {
                MenuEntry::Separator => {
                    dc.draw_line(b.x + 12.0, y + 4.5, b.right() - 12.0, y + 4.5, theme.sidebar_border, 1.0);
                    y += 9.0;
                }
                MenuEntry::Action { label, shortcut, icon, checked, has_submenu, .. } => {
                    let row = Rect::new(b.x + 5.0, y, b.w - 10.0, 30.0);
                    if self.hovered_index == Some(idx) {
                        dc.fill_rounded(row, 6.0, theme.accent_soft);
                    }
                    let ic = if *checked { Some(IconId::Check) } else { *icon };
                    if let Some(ic) = ic {
                        let ic_c = if *checked { theme.accent } else { theme.text_secondary };
                        dc.draw_icon(ic, Rect::new(row.x + 10.0, row.center_y() - 7.0, 14.0, 14.0), ic_c);
                    }
                    dc.draw_text(label, Rect::new(row.x + 32.0, row.y, row.w - if shortcut.is_some() || *has_submenu { 92.0 } else { 40.0 }, row.h), FontSpec::small(), theme.text_primary);
                    if let Some(sc) = shortcut {
                        dc.draw_text(
                            sc,
                            Rect::new(row.right() - 62.0, row.y, 52.0, row.h),
                            FontSpec::small().aligned(TextAlign::Right),
                            theme.text_muted,
                        );
                    } else if *has_submenu {
                        dc.draw_icon(
                            IconId::ChevronRight,
                            Rect::new(row.right() - 20.0, row.center_y() - 6.0, 12.0, 12.0),
                            theme.text_muted,
                        );
                    }
                    y += 32.0;
                }
            }
        }
    }
}

/// Simple cyclic keyboard focus tracker for accessibility (`Tab` / `Shift+Tab`).
#[derive(Clone, Copy, Debug, Default)]
pub struct FocusState {
    pub index: Option<usize>,
    pub count: usize,
}

impl FocusState {
    pub fn set_count(&mut self, count: usize) {
        self.count = count;
        if let Some(i) = self.index {
            if i >= count {
                self.index = if count == 0 { None } else { Some(count - 1) };
            }
        }
    }

    pub fn next(&mut self) {
        if self.count == 0 {
            self.index = None;
            return;
        }
        self.index = Some(match self.index {
            None => 0,
            Some(i) => (i + 1) % self.count,
        });
    }

    pub fn prev(&mut self) {
        if self.count == 0 {
            self.index = None;
            return;
        }
        self.index = Some(match self.index {
            None | Some(0) => self.count - 1,
            Some(i) => i - 1,
        });
    }

    pub fn is_focused(&self, idx: usize) -> bool {
        self.index == Some(idx)
    }
}
