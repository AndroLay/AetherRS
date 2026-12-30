//! Edit Desktop: where its parts are, what is chosen, and its movement.

use aether_schema::widget_catalog::BUILTIN_WIDGETS;
use crate::bar::{ITEMS, MODE_SPLIT, PILLS};
use crate::bar_plan::Part;
use crate::prefs::{MODE, ini_int};
use crate::prelude::*;
use super::bar_edit::{bar_part_of, bar_x_rect};
use super::board::wg_id_for_pill;
use super::calls::{along, hit_item, invalidate_pills};
use super::history::wg_kind;
use super::nodes::in_rf;
use super::stage::{stage_make_room, stage_wnd};
use super::state::WG;
use super::studio_actions::studio_styles_load;
use super::studio_props::{Focus, StyleCard};

/// Pure geometric layout of the 3-Panel Studio (in logical DIPs relative to monitor origin).
#[derive(Clone, Copy, Debug)]
pub struct StudioLayout {
    pub top: aether_core::canvas::Rect,
    pub left: aether_core::canvas::Rect,
    pub right: aether_core::canvas::Rect,
    pub stage_box: aether_core::canvas::Rect,
    pub footer: aether_core::canvas::Rect,
}

pub(super) const SIDE_LEAST: f32 = 232.0;

/// Width of a side panel when nobody has chosen another: roomy, but the desktop stays the largest thing.
fn studio_side_usual(w: f32) -> f32 {
    (w * 0.2).clamp(252.0, 384.0)
}

/// A panel may be made as wide as this; both together leave the desktop almost half of the screen.
pub(super) fn studio_side_most(w: f32) -> f32 {
    (w * 0.27).clamp(SIDE_LEAST + 20.0, 560.0)
}

/// With both panels open, at their usual width.
pub fn studio_compute_layout(w: f32, h: f32) -> StudioLayout {
    let side = studio_side_usual(w);
    studio_compute_layout_ex(w, h, Some(side), Some(side), false, false)
}

/// `left` and `right` = how wide the panels are; `None` = closed, and the desktop gets the room.
fn studio_compute_layout_ex(w: f32, h: f32, left: Option<f32>, right: Option<f32>, presets_open: bool, bottom_collapsed: bool) -> StudioLayout {
    use aether_core::canvas::Rect as CR;
    let (edge, top_h) = (6.0f32, 48.0f32);
    let foot_h = if bottom_collapsed { 22.0 } else if presets_open { 130.0 } else { 40.0 };
    let (top, bottom) = (top_h + edge, (h - edge).max(top_h + 126.0));
    let l = CR { left: edge, top, right: edge + left.unwrap_or(0.0), bottom };
    let r = CR { left: w - edge - right.unwrap_or(0.0), top, right: w - edge, bottom };
    let from = l.right + if left.is_some() { 14.0 } else { 10.0 };
    let to = (r.left - if right.is_some() { 14.0 } else { 10.0 }).max(from + 140.0);
    let foot = (bottom - foot_h).max(top + 110.0);
    StudioLayout {
        top: CR { left: 0.0, top: 0.0, right: w, bottom: top_h },
        left: l,
        right: r,
        stage_box: CR { left: from, top: top + 4.0, right: to, bottom: foot - 8.0 },
        footer: CR { left: from, top: foot, right: to, bottom },
    }
}

/// Width of the panels as the user has them.
fn studio_sides(w: f32) -> [f32; 2] {
    WG.studio.borrow().side.map(|own| if own > 0.0 { own.clamp(SIDE_LEAST, studio_side_most(w)) } else { studio_side_usual(w) })
}

pub(super) fn studio_layout_now(w: f32, h: f32) -> StudioLayout {
    let [left, right] = studio_sides(w);
    let st = WG.studio.borrow();
    studio_compute_layout_ex(w, h, st.left_open.then_some(left), st.right_open.then_some(right), st.presets_open, st.bottom_collapsed)
}

/// Where the panels are when they are open, for sliding them in and out.
pub(super) fn studio_layout_full(w: f32, h: f32) -> StudioLayout {
    let [left, right] = studio_sides(w);
    let st = WG.studio.borrow();
    studio_compute_layout_ex(w, h, Some(left), Some(right), st.presets_open, st.bottom_collapsed)
}

/// Pure computation of the top-anchored live desktop pose `(left_px, top_px, scale)` for the 3-panel layout.
pub fn studio_stage_pose(mon: &RECT, dpi_scale: f32) -> (f32, f32, f32) {
    let k_dpi = dpi_scale.max(0.5);
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let lay = studio_compute_layout(mw / k_dpi, mh / k_dpi);
    studio_pose_for_layout(mon, k_dpi, lay)
}

/// The same with the panels as they are now.
pub(super) fn studio_stage_pose_live(mon: &RECT, dpi_scale: f32) -> (f32, f32, f32) {
    let k_dpi = dpi_scale.max(0.5);
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let lay = studio_layout_now(mw / k_dpi, mh / k_dpi);
    studio_pose_for_layout(mon, k_dpi, lay)
}

fn studio_pose_for_layout(mon: &RECT, k_dpi: f32, lay: StudioLayout) -> (f32, f32, f32) {
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let bx = lay.stage_box.left * k_dpi;
    let by = lay.stage_box.top * k_dpi;
    let bw = (lay.stage_box.right - lay.stage_box.left).max(120.0) * k_dpi;
    let bh = (lay.stage_box.bottom - lay.stage_box.top).max(90.0) * k_dpi;
    let scale = (bw / mw.max(1.0)).min((bh - 16.0 * k_dpi).max(60.0) / mh.max(1.0)).clamp(0.24, 0.92);
    let pw = mw * scale;
    let ph = mh * scale;
    let ox = mon.left as f32 + bx + (bw - pw) * 0.5;
    // A little room for the frame; what is left over goes half above and half below.
    let oy = mon.top as f32 + by + ((bh - ph) * 0.5).max(4.0 * k_dpi);
    (ox, oy, scale)
}

/// What a click does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum StudioHit {
    ModeWidgets,
    ModeTaskbar,
    Undo,
    Redo,
    Layouts,
    Cancel,
    Done,
    Search,
    Cat(usize),
    /// Place in the library.
    LeftCard(usize),
    BarPart(usize),
    SelPrev,
    SelNext,
    ToggleLeftDrawer,
    ToggleRightDrawer,
    TogglePresetsPopover,
    ToggleBottomDock,
    ToggleSnapGrid,
    OpenWallpaper,
    OpenGlobalTheme,
    OpenNotchEdit,
    OpenStore,
    QuickPreset(i32),
    /// The edge of the left (true) or right panel, to make it wider.
    Grip(bool),
    /// An option gets a value; the names are those in `bar_fields` and `WIDGET_FIELDS`.
    Set(&'static str, i32),
    /// One step up or down.
    Step(&'static str, i32),
    /// Its slider is held.
    Slide(&'static str),
    /// Any color.
    Pick(&'static str),
    /// 0 to 5: a corner or the middle of an edge; 6: any free place.
    PropAlign(u8),
    PropDuplicate,
    PropReset,
    PropRemove,
    Focus(Focus),
    Tab(u8),
    PartToggle(Part),
    PartMove(Part, i32),
    PartReset(Part),
    BarReset,
    Style(usize),
    StyleForget(usize),
    StyleNaming(bool),
    StyleKeep,
    StyleShare,
    StyleStore,
}

pub(super) struct StudioState {
    pub(super) selected: Option<String>,
    pub(super) left_scroll: f32,
    pub(super) left_max: f32,
    pub(super) right_scroll: f32,
    pub(super) right_max: f32,
    pub(super) hover: Option<StudioHit>,
    pub(super) down_card: Option<(usize, POINT)>,
    pub(super) hits: Vec<(aether_core::canvas::Rect, StudioHit)>,
    /// What on the taskbar the properties belong to, and which page of them.
    pub(super) focus: Focus,
    pub(super) tab: u8,
    /// A slider that is held: its option, and where its track begins and ends (DIP).
    pub(super) slide: Option<(&'static str, f32, f32)>,
    /// The edge of a panel that is held: the left one?
    pub(super) grip: Option<bool>,
    /// Width of the left and right panel; 0 = as usual.
    pub(super) side: [f32; 2],
    pub(super) styles: Vec<StyleCard>,
    /// A name for a new style is being typed.
    pub(super) naming: Option<String>,
    /// This style goes away at the next click on the same sign.
    pub(super) forget: Option<usize>,
    pub(super) left_open: bool,
    pub(super) right_open: bool,
    pub(super) presets_open: bool,
    pub(super) bottom_collapsed: bool,
    /// 0..1 while things slide in and out.
    pub(super) open_anim: f32,
    pub(super) left_anim: f32,
    pub(super) right_anim: f32,
}

impl StudioState {
    pub(super) const fn new() -> Self {
        Self {
            selected: None,
            left_scroll: 0.0,
            left_max: 0.0,
            right_scroll: 0.0,
            right_max: 0.0,
            hover: None,
            down_card: None,
            hits: Vec::new(),
            focus: Focus::Bar,
            tab: 0,
            slide: None,
            grip: None,
            side: [0.0; 2],
            styles: Vec::new(),
            naming: None,
            forget: None,
            left_open: false, // the desktop is the largest thing at first
            right_open: true,
            presets_open: false,
            bottom_collapsed: false,
            open_anim: 1.0,
            left_anim: 0.0,
            right_anim: 1.0,
        }
    }
}

/// List all currently enabled desktop widget IDs in deterministic display order.
pub(super) fn studio_active_widget_ids() -> Vec<String> {
    let mut out = Vec::new();
    for id in WG.ids.borrow().iter().flatten() {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    if out.is_empty() {
        let board = WG.board.borrow();
        for def in BUILTIN_WIDGETS {
            if board.get(def.id).map_or(def.default_enabled, |p| p.enabled) {
                out.push(def.id.to_string());
            }
        }
    }
    out
}

/// Ensure a valid enabled widget is selected in the Right Properties Panel so it is never blank.
pub(super) fn studio_ensure_selected() -> Option<String> {
    let active = studio_active_widget_ids();
    let Ok(mut st) = WG.studio.try_borrow_mut() else {
        return active.first().cloned();
    };
    if let Some(cur) = st.selected.as_ref() {
        if active.iter().any(|a| a == cur) {
            return Some(cur.clone());
        }
    }
    st.selected = active.first().cloned();
    st.selected.clone()
}

/// Select a specific desktop widget by ID and refresh the Right Properties Panel + stage highlight.
pub(super) fn studio_select_widget(id: &str) {
    let (changed, opened) = {
        let Ok(mut st) = WG.studio.try_borrow_mut() else {
            return;
        };
        let diff = st.selected.as_deref() != Some(id);
        let was_closed = !st.right_open;
        st.selected = Some(id.to_string());
        st.right_scroll = 0.0;
        st.right_open = true; // Auto-open Contextual Inspector when selecting a widget
        (diff, was_closed)
    };
    if opened {
        stage_make_room(0);
    }
    if changed || opened {
        crate::hooks::invalidate_pills(false, true);
        studio_repaint();
    }
}

/// Show the properties of the taskbar or of one part of it.
pub(super) fn studio_focus(f: Focus) {
    let opened = {
        let mut st = WG.studio.borrow_mut();
        if st.focus != f {
            (st.focus, st.right_scroll) = (f, 0.0);
        }
        (st.naming, st.forget) = (None, None);
        !std::mem::replace(&mut st.right_open, true)
    };
    if opened {
        stage_make_room(0);
    }
    invalidate_pills(true, false); // the frame around the chosen part
    studio_repaint();
}

/// The taskbar was pressed at this point of its window `pi`: its part, or the whole when there is nothing.
pub(super) fn studio_focus_at(pi: i32, x: i32, y: i32) {
    let hit = hit_item(pi, along(pi, x, y));
    let it = ITEMS.borrow().get(hit.max(0) as usize).copied().filter(|_| hit >= 0);
    let wide = PILLS.borrow().get(pi.max(0) as usize).map_or(0, |p| p.w) as f32;
    let Some(it) = it else {
        // In "Top bar and dock" the third group is the bar at the top.
        return studio_focus(if MODE.get() == MODE_SPLIT && pi == 2 { Focus::Top } else { Focus::Bar });
    };
    match bar_part_of(&it) {
        Some(p) if !p.stays() && in_rf(&bar_x_rect(&it, wide), x, y) => {} // it is taken off
        Some(p) => studio_focus(Focus::Part(p)),
        None => studio_focus(Focus::Part(Part::Apps)),
    }
}

/// Select the widget belonging to pill index `pi` (when clicked or dragged on the live desktop).
pub(super) fn studio_select_pill(pi: i32) {
    if let Some(id) = wg_id_for_pill(pi) {
        studio_select_widget(&id);
    }
}

pub(super) fn studio_reset_state() {
    let anim = aether_core::anim::is_enabled();
    let side = ["studioleft", "studioright"].map(|k| ini_int("shell", k, 0) as f32);
    let styles = studio_styles_load();
    let mut st = WG.studio.borrow_mut();
    (st.side, st.styles) = (side, styles);
    (st.focus, st.tab, st.slide, st.grip) = (Focus::Bar, 0, None, None);
    (st.naming, st.forget) = (None, None);
    st.left_scroll = 0.0;
    st.right_scroll = 0.0;
    st.hover = None;
    st.down_card = None;
    st.hits.clear();
    st.left_open = false;
    st.right_open = true;
    st.presets_open = false;
    st.bottom_collapsed = false;
    st.open_anim = if anim { 0.0 } else { 1.0 };
    st.left_anim = 0.0;
    st.right_anim = 1.0;
    drop(st);
    let _ = studio_ensure_selected();
}

/// Advance independent open / left-drawer / right-inspector animations cleanly each frame.
/// Returns `true` while any drawer or studio chrome transition is still animating.
pub(super) fn studio_step_anims(dt: f32, leaving: bool) -> bool {
    let anim = aether_core::anim::is_enabled();
    let mut st = WG.studio.borrow_mut();
    let step = |cur: &mut f32, target: f32, dur: f32| -> bool {
        if !anim {
            *cur = target;
            return false;
        }
        let k = aether_core::anim::part_in(dur, dt);
        let next = *cur + (target - *cur) * k;
        if (target - next).abs() < 0.004 {
            *cur = target;
            false
        } else {
            *cur = next;
            true
        }
    };
    let lo = st.left_open;
    let ro = st.right_open;
    let b1 = step(&mut st.open_anim, if leaving { 0.0 } else { 1.0 }, 0.22);
    let b2 = step(&mut st.left_anim, if lo && !leaving { 1.0 } else { 0.0 }, 0.19);
    let b3 = step(&mut st.right_anim, if ro && !leaving { 1.0 } else { 0.0 }, 0.19);
    b1 || b2 || b3
}

pub(super) fn studio_repaint() {
    let h = stage_wnd();
    if !h.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

pub(super) fn studio_title_for_id(id: &str) -> String {
    let kind = wg_kind(id);
    if let Some(def) = BUILTIN_WIDGETS.iter().find(|d| d.id == kind) {
        let base = crate::lang::tr(def.label).into_owned();
        if id != kind {
            if let Some(num) = id.strip_prefix(kind).and_then(|s| s.strip_prefix('-')) {
                return format!("{base} #{num}");
            }
        }
        return base;
    }
    if let Some(sp) = WG.external.borrow().iter().find(|s| s.id == id) {
        return sp.title.clone();
    }
    id.to_string()
}

pub(super) fn studio_in_rect(r: aether_core::canvas::Rect, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub(super) fn studio_offset_rect(r: aether_core::canvas::Rect, dx: f32, dy: f32) -> aether_core::canvas::Rect {
    aether_core::canvas::Rect { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy }
}

pub(super) const STUDIO_SWATCHES: [u32; 6] = [0x3B82F6, 0x8B5CF6, 0xEC4899, 0x10B981, 0xF59E0B, 0xEF4444];

pub(super) const STUDIO_CATS: [(&str, usize); 8] = [
    ("All", 0),
    ("Active", 1),
    ("Clocks", 3),
    ("Calendar", 4),
    ("System", 5),
    ("Work", 6),
    ("Media", 7),
    ("World", 8),
];
