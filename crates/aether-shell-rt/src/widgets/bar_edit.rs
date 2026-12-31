//! Arranging the taskbar with the mouse.

use aether_core::few::SortFew;
use crate::bar::{
    GLOW_DIRTY, HOT, ITEMS, IT_APP, IT_BAT, IT_BELL, IT_BIN, IT_CHEV, IT_DESKTOP, IT_EVENT, IT_GAP, IT_LINE, IT_MUSIC,
    IT_NET, IT_SEARCH, IT_SPEED, IT_START, IT_STAT, IT_TASKVIEW, IT_TCLOCK, IT_TIMER, IT_USB, IT_VOL, IT_WEATHER, Item,
    MODE_SPLIT, NBOTTOM, NITEMS, PILLS, P_SECOND,
};
use crate::bar_fields::{FIELDS, Look};
use crate::bar_plan::{self, Part, Setup};
use crate::clock::clock_update;
use crate::drawing::{BR, RT, TF_GLYPH_SM, fill_rr, glyph, rf, rgba, set_color};
use crate::icons::src_px;
use crate::prefs::{
    BAR2, BAR_ALIGN, BAR_LEN, BAR_ON, BAR_ORDER, BAR_SIDE, BAR_SIZE, BAR_STAT, BAR_TASKVIEW, BAR_TOP, BAR_WEATHER,
    ICONS_LEFT, MODE, SEARCH, TRAY_CLOCK, ini_string, ini_write,
};
use crate::prelude::*;
use crate::programs::reload_icons;
use crate::theme::{LIGHT, PALETTE};
use crate::win::{s, set_timer, sf, sync_popup_menu_theme};
use super::backdrop::wg_rrect;
use super::bar_shelf::{SEC_BAR, bar_room};
use super::calls::{
    along, app_bar_set_pos, bar_on, hit_item, invalidate_pills, second_edge, set_mode, side_of, start_anim, tip_hide,
};
use super::history::wg_remember;
use super::kit::disc;
use super::moving::wg_is_edit_mode;
use super::nodes::in_rf;
use super::place::widgets_visibility;
use super::shelf::{gallery_repaint, over_shelf, shelf_section, wg_shelf_show};
use super::stage::{edit_cursor, stage_on, stage_wnd};
use super::state::WG;
use super::studio_props::Focus;

/// How far from the taskbar a part may be held and still belongs to it.
const BAR_NEAR: f32 = 34.0;

pub(super) struct BarDrag {
    pub(super) part: Part,
    /// Everything as it was, for a drag that is given up.
    pub(super) was: Setup,
    /// The order without this part.
    pub(super) base: Vec<Part>,
    /// It came from the taskbar, not from the shelf.
    pub(super) own: bool,
    /// Place in the order; `None` = not on the taskbar.
    pub(super) at: Option<usize>,
    /// It didn't fit where it was held.
    pub(super) full: bool,
}

/// The taskbar while it is arranged.
pub(super) struct BarEditState {
    pub(super) drag: RefCell<Option<BarDrag>>,
    /// How the taskbar was when a slider was taken. While it is held, what is slow or moves other windows waits.
    pub(super) held: Cell<Option<Setup>>,
}

impl BarEditState {
    pub(super) const fn new() -> Self {
        Self {
            drag: RefCell::new(None),
            held: Cell::new(None),
        }
    }
}

/// A part was pressed on the taskbar: place in the order and mouse position. -1 = none.
static BAR_DOWN: SyncCell<Cell<(i32, POINT)>> = SyncCell::new(Cell::new((-1, POINT { x: 0, y: 0 })));

/// The taskbar as it is now.
pub(super) fn bar_setup() -> Setup {
    let order = BAR_ORDER.borrow().clone();
    Setup {
        order: if order.is_empty() { bar_plan::default_order() } else { order },
        on: bar_plan::PARTS.iter().filter(|i| bar_on(i.part)).fold(0, |a, i| a | i.part.bit()),
        size: BAR_SIZE.get(),
        len: BAR_LEN.get(),
        align: BAR_ALIGN.get(),
        second: BAR2.get(),
        mode: MODE.get(),
        round: crate::prefs::BAR_ROUND.get(),
        edge: if BAR_SIDE.get() != 0 { BAR_SIDE.get() + 1 } else { BAR_TOP.get() as i32 },
        icons_left: ICONS_LEFT.get(),
        spread: (crate::prefs::SEG_SPACE.get(), crate::prefs::BAR_SPACE.get()),
        top: crate::prefs::TOP_SIZE.get(),
        hide: crate::hooks::bar_hide_get(),
        hide_delay: crate::prefs::BAR_HIDE_DELAY.get() as i32,
        show_delay: crate::prefs::BAR_SHOW_DELAY.get() as i32,
        edge_act: crate::prefs::BAR_EDGE_ACT.get(),
        top_hide: crate::prefs::BAR_HIDE_TOP.get(),
        top_hide_delay: crate::prefs::TOP_BAR_HIDE_DELAY.get() as i32,
        top_show_delay: crate::prefs::TOP_BAR_SHOW_DELAY.get() as i32,
        top_edge_act: crate::prefs::TOP_BAR_EDGE_ACT.get(),
        icon_size: crate::prefs::BAR_ICON_SIZE.get(),
        zoom: crate::prefs::BAR_ZOOM.get(),
        zoom_max: crate::prefs::BAR_ZOOM_MAX.get(),
        zoom_radius: crate::prefs::BAR_ZOOM_RADIUS.get(),
        zoom_curve: crate::prefs::BAR_ZOOM_CURVE.get(),
        zoom_speed: crate::prefs::BAR_ZOOM_SPEED.get(),
        zoom_lift: crate::prefs::BAR_ZOOM_LIFT.get(),
        zoom_neighbor: crate::prefs::BAR_ZOOM_NEIGHBOR.get(),
        zoom_len: crate::prefs::BAR_ZOOM_LEN.get(),
        zoom_sens: crate::prefs::BAR_ZOOM_SENS.get(),
        looks: crate::prefs::looks_now(),
    }
}

/// Order and switches only; the caller arranges.
fn bar_take(order: Vec<Part>, on: u32) {
    let has = |p: Part| on & p.bit() != 0;
    SEARCH.set(has(Part::Search));
    TRAY_CLOCK.set(has(Part::Clock));
    BAR_TASKVIEW.set(has(Part::Tasks));
    BAR_STAT.set(has(Part::Stat));
    BAR_WEATHER.set(has(Part::Weather));
    if has(Part::Music) && BAR_ON.get() & Part::Music.bit() == 0 {
        set_timer(crate::ids::T_MEDIA, 50); // without notch and widgets nobody has read the song yet
    }
    BAR_ON.set(on);
    *BAR_ORDER.borrow_mut() = order;
}

/// Arrange again and let every part glide from where it was to its new place.
fn bar_glide() {
    let left = |pi: i32| PILLS.borrow().get(pi.max(0) as usize).map_or(0, |p| along(pi, p.x, p.y)) as f32;
    let key = |i: &Item| (i.ty, if i.ty == IT_APP { i.app } else { 0 });
    let list = || -> Vec<Item> { ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| (0..NBOTTOM).contains(&i.pill)).copied().collect() };
    let old: Vec<((i32, i32), i32, f32)> = list().iter().map(|i| (key(i), i.pill, left(i.pill) + i.dx)).collect();
    crate::hooks::relayout();
    if !aether_core::anim::is_enabled() {
        return;
    }
    let edges: Vec<f32> = (0..NBOTTOM).map(left).collect();
    let n = NITEMS.get().max(0) as usize;
    for i in ITEMS.borrow_mut().iter_mut().take(n).filter(|i| (0..NBOTTOM).contains(&i.pill)) {
        // Several spaces look alike; those simply appear at their place.
        if matches!(i.ty, IT_GAP | IT_LINE) {
            continue;
        }
        if let Some((.., x)) = old.iter().find(|o| o.0 == key(i) && o.1 == i.pill) {
            i.dx = x - edges[i.pill as usize];
        }
    }
    start_anim();
}

/// Where the last part on each taskbar ends, or `None` when two lie on each other. `spans` (taskbar, start, length) may
/// come in any order: on the upper bar the desktops and a clock in the middle stand elsewhere than in the list.
fn ends_of(mut spans: Vec<(i32, f32, f32)>) -> Option<[f32; NBOTTOM as usize]> {
    spans.sort_few_by_key(|s| (s.0, s.1 as i32));
    let mut end = [0.0f32; NBOTTOM as usize];
    for (pill, x, w) in spans {
        let e = &mut end[pill as usize];
        if x + 1.0 < *e {
            return None;
        }
        *e = x + w;
    }
    Some(end)
}

/// Is there room for everything? Parts must not lie on each other or reach over the end.
pub(super) fn bar_fits() -> bool {
    let mon = crate::monitors::target_monitor().monitor;
    let pills = PILLS.borrow();
    // The second taskbar leaves out what it has no room for.
    if ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).any(|i| i.group >= 0 && i.pill < 0) {
        return false;
    }
    let spans = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| (0..NBOTTOM).contains(&i.pill)).map(|i| (i.pill, i.x, i.w)).collect();
    let Some(end) = ends_of(spans) else { return false };
    pills.iter().take(NBOTTOM as usize).zip(end).enumerate().filter(|(_, (p, _))| p.want).all(|(n, (p, e))| {
        // Only the bar one sees: the room for magnified icons around it may reach over the edge.
        let r = (crate::hooks::tb().bar_rect)(n as i32, p);
        r.left >= mon.left && r.right <= mon.right && r.top >= mon.top && r.bottom <= mon.bottom && e <= along(n as i32, p.w, p.ht) as f32 + 1.0
    })
}

/// Put another arrangement on the taskbar and keep it.
pub(super) fn bar_use(b: &Setup) {
    bar_show(b);
    bar_save(b);
}

/// Something changed that decides how much of the screen the taskbar takes.
fn bar_takes_more(b: &Setup, was: &Setup) -> bool {
    let of = |b: &Setup| (b.size, b.icon_size, b.edge, b.second, b.top, b.hide, b.top_hide, [Look::Dist, Look::TopGap, Look::DockSide].map(|l| b.looks.get(l)));
    of(b) != of(was)
}

/// What had to wait while a slider was held.
pub(super) fn bar_settle(was: &Setup) {
    let now = bar_setup();
    let icon = |b: &Setup| (b.size, b.icon_size, b.zoom, b.zoom_max);
    if icon(&now) != icon(was) {
        reload_icons();
    }
    if bar_takes_more(&now, was) {
        app_bar_set_pos();
        widgets_visibility();
    }
    invalidate_pills(true, true);
}

/// Put it on the taskbar without writing it down: a slider passes many values on the way to the one that stays.
pub(super) fn bar_show(b: &Setup) {
    let now = bar_setup();
    if now != *b {
        let icons = src_px();
        let held = WG.studio.try_borrow().is_ok_and(|s| s.slide.is_some());
        bar_take(b.order.clone(), b.on);
        BAR_LEN.set(b.len);
        BAR_ALIGN.set(b.align);
        BAR_TOP.set(b.edge == 1);
        BAR_SIDE.set(if b.edge >= 2 { b.edge - 1 } else { 0 });
        ICONS_LEFT.set(b.icons_left);
        BAR2.set(b.second);
        BAR_SIZE.set(b.size);
        crate::prefs::TOP_SIZE.set(b.top);
        crate::prefs::SEG_SPACE.set(b.spread.0);
        crate::prefs::BAR_SPACE.set(b.spread.1);
        crate::hooks::bar_hide_set(b.hide);
        crate::prefs::BAR_HIDE_DELAY.set(b.hide_delay.max(0) as u64);
        crate::prefs::BAR_SHOW_DELAY.set(b.show_delay.max(0) as u64);
        crate::prefs::BAR_EDGE_ACT.set(b.edge_act);
        crate::prefs::BAR_HIDE_TOP.set(b.top_hide);
        crate::prefs::TOP_BAR_HIDE_DELAY.set(b.top_hide_delay.max(0) as u64);
        crate::prefs::TOP_BAR_SHOW_DELAY.set(b.top_show_delay.max(0) as u64);
        crate::prefs::TOP_BAR_EDGE_ACT.set(b.top_edge_act);
        crate::prefs::BAR_ICON_SIZE.set(b.icon_size);
        crate::prefs::BAR_ROUND.set(b.round);
        crate::prefs::BAR_ZOOM.set(b.zoom);
        crate::prefs::BAR_ZOOM_MAX.set(b.zoom_max);
        crate::prefs::BAR_ZOOM_RADIUS.set(b.zoom_radius);
        crate::prefs::BAR_ZOOM_CURVE.set(b.zoom_curve);
        crate::prefs::BAR_ZOOM_SPEED.set(b.zoom_speed);
        crate::prefs::BAR_ZOOM_LIFT.set(b.zoom_lift);
        crate::prefs::BAR_ZOOM_NEIGHBOR.set(b.zoom_neighbor);
        crate::prefs::BAR_ZOOM_LEN.set(b.zoom_len);
        crate::prefs::BAR_ZOOM_SENS.set(b.zoom_sens);
        crate::prefs::looks_use(&b.looks);
        if b.looks != now.looks {
            clock_update(); // its text depends on them
            crate::hooks::arm_clock();
        }
        if b.mode != now.mode {
            set_mode(b.mode);
        }
        if src_px() != icons && !held {
            reload_icons(); // the pictures are read again at the new size
        }
        bar_glide();
        if !held && bar_takes_more(b, &now) {
            app_bar_set_pos();
        }
        GLOW_DIRTY.set(true);
        invalidate_pills(true, true);
        widgets_visibility();
        gallery_repaint();
    }
}

/// Only what differs from the file is written.
pub(super) fn bar_save(b: &Setup) {
    let put = |key: &str, v: String, usual: &str| {
        if ini_string("shell", key, usual, 600) != v {
            ini_write("shell", key, &v);
        }
    };
    let bit = |on: bool| if on { "1" } else { "0" }.to_string();
    for i in bar_plan::PARTS.iter().filter(|i| !i.key.is_empty()) {
        put(i.key, bit(b.on & i.part.bit() != 0), &bit(i.on));
    }
    put("barorder", bar_plan::write_order(&b.order), "");
    for f in &FIELDS {
        put(f.key, f.write(f.get(b)), &f.write(f.usual));
    }
}

pub(super) fn bar_part_of(it: &Item) -> Option<Part> {
    Some(match it.ty {
        IT_START => Part::Start,
        IT_SEARCH => Part::Search,
        IT_TASKVIEW => Part::Tasks,
        IT_GAP => Part::Gap,
        IT_LINE => Part::Line,
        IT_MUSIC => Part::Music,
        IT_EVENT => Part::Event,
        IT_TIMER => Part::Timer,
        IT_SPEED => Part::Speed,
        IT_STAT => Part::Stat,
        IT_WEATHER => Part::Weather,
        IT_BIN => Part::Bin,
        IT_CHEV => Part::Hidden,
        IT_NET => Part::Net,
        IT_VOL => Part::Sound,
        IT_BAT => Part::Battery,
        IT_USB => Part::Usb,
        crate::bar::IT_PRINTER => Part::Printer,
        crate::bar::IT_KBD => Part::Keyboard,
        IT_BELL => Part::Bell,
        IT_TCLOCK => Part::Clock,
        IT_DESKTOP => Part::Desktop,
        crate::bar::IT_DESKS => Part::Desks,
        crate::bar::IT_TITLE => Part::Title,
        _ => return None,
    })
}

/// Name of a part while the taskbar is arranged.
pub fn bar_edit_tip(it: &Item) -> Option<String> {
    wg_is_edit_mode().then(|| bar_part_of(it).map(|p| p.info().title.to_string()))?
}

/// Place of an item in the order.
fn bar_place_of(it: &Item) -> Option<usize> {
    let p = bar_part_of(it)?;
    if p.spacer() {
        return usize::try_from(it.app).ok();
    }
    BAR_ORDER.borrow().iter().position(|o| *o == p)
}

/// The small x of a part, in the window of the taskbar, which is `w` wide.
pub(super) fn bar_x_rect(it: &Item, w: f32) -> D2D_RECT_F {
    if side_of(it.pill) != 0 {
        return rf(w - sf(19.0), it.x, w, it.x + sf(15.0).min(it.w));
    }
    let r = it.x + it.w;
    rf((r - sf(15.0)).max(it.x), 0.0, r, sf(17.0))
}

/// Frames around the parts, and the x of the one under the mouse.
pub fn bar_edit_overlay(pi: i32, fw: f32, fh: f32) {
    let pal = *PALETTE.borrow();
    let held = WG.bar.drag.borrow().as_ref().and_then(|d| d.at);
    let hot = HOT.get();
    let items: Vec<Item> = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).copied().collect();
    let Some(rt) = RT.borrow().clone() else { return };
    let Some(br) = BR.borrow().clone() else { return };
    for (n, it) in items.iter().enumerate().filter(|(_, i)| i.pill == pi) {
        // The apps have no frame of their own; they get one when their options are open.
        let part = bar_part_of(it).unwrap_or(Part::Apps);
        let chosen = stage_on() && WG.shelf.section.get() == SEC_BAR && WG.studio.try_borrow().is_ok_and(|s| s.right_open && s.focus == Focus::Part(part));
        if part == Part::Apps && !chosen {
            continue;
        }
        let mine = chosen || held.is_some() && bar_place_of(it) == held;
        let stands = side_of(pi) != 0;
        let (l, t, r, b) = if stands { (sf(4.0), it.dx + 1.5, fw - sf(4.0), it.dx + it.w - 1.5) } else { (it.dx + 1.5, sf(4.0), it.dx + it.w - 1.5, fh - sf(4.0)) };
        if mine || part == Part::Gap {
            fill_rr(l, t, r, b, sf(6.0), pal.accent_soft, 1.0);
        }
        set_color(if mine { pal.accent } else { pal.accent_line }, if mine || n as i32 == hot { 1.0 } else { 0.55 });
        unsafe { rt.DrawRoundedRectangle(&wg_rrect(l, t, r, b, sf(6.0)), &br, if mine { sf(1.6) } else { 1.0 }, None::<&ID2D1StrokeStyle>) };
        if n as i32 == hot && held.is_none() && !part.stays() {
            let (x, y) = if stands { (fw - sf(10.0), it.dx + sf(8.0)) } else { (it.dx + it.w - sf(8.0), sf(9.0)) };
            disc(x, y, sf(7.0), if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(44, 46, 56, 1.0) });
            glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(5.0), pal.text, 1.0);
        }
    }
}

pub(super) fn bar_note(t: &str) {
    *WG.shelf.note.borrow_mut() = t.into();
    gallery_repaint();
}

/// Mouse button pressed on the taskbar in edit mode. True = handled; apps keep their own dragging.
pub fn bar_edit_down(pi: i32, x: i32, y: i32) -> bool {
    if !wg_is_edit_mode() || pi >= NBOTTOM {
        return false;
    }
    tip_hide();
    let hit = hit_item(pi, along(pi, x, y));
    let Some(it) = ITEMS.borrow().get(hit.max(0) as usize).copied().filter(|_| hit >= 0) else { return true };
    let wide = PILLS.borrow().get(pi.max(0) as usize).map_or(0, |p| p.w) as f32;
    let (Some(part), Some(at)) = (bar_part_of(&it), bar_place_of(&it)) else { return false };
    if !part.stays() && in_rf(&bar_x_rect(&it, wide), x, y) {
        bar_remove(at);
        return true;
    }
    let c = edit_cursor();
    let cap_h = stage_wnd();
    // SAFETY: our own window on this thread.
    unsafe { SetCapture(cap_h) };
    BAR_DOWN.set((at as i32, c));
    true
}

/// Take the part at this place off the taskbar.
pub(super) fn bar_remove(at: usize) {
    let mut b = bar_setup();
    let Some(&p) = b.order.get(at) else { return };
    if p.stays() {
        return;
    }
    wg_remember();
    if p.spacer() {
        b.order.remove(at);
    } else {
        b.on &= !p.bit(); // it comes back to the same place
    }
    bar_use(&b);
    bar_note("Removed. Undo brings it back");
}

pub(super) fn bar_drag_begin(part: Part, own: Option<usize>) {
    let was = bar_setup();
    let mut base = was.order.clone();
    // On the shelf a part that is there already is picked up from the taskbar.
    let own = own.or_else(|| (!part.spacer() && was.on & part.bit() != 0).then(|| base.iter().position(|o| *o == part)).flatten());
    if own.is_none() && part.spacer() && !bar_plan::room_for_spacer(&base) {
        return bar_note("There are enough spaces and lines already");
    }
    match own {
        Some(at) => drop(base.remove(at)),
        None => base.retain(|o| part.spacer() || *o != part),
    }
    wg_remember();
    if own.is_none() {
        // Places are counted without it: until it lands it waits at the end.
        let mut order = base.clone();
        if !part.spacer() {
            order.push(part);
        }
        *BAR_ORDER.borrow_mut() = order;
    }
    *WG.bar.drag.borrow_mut() = Some(BarDrag { part, was, base, own: own.is_some(), at: own, full: false });
    HOT.set(-1);
    bar_drag_to();
}

/// The window whose length counts there. The two of "Top bar and dock" are arranged apart.
fn bar_measured(second: bool, upper: Option<bool>) -> i32 {
    if second { P_SECOND } else if upper == Some(true) { 2 } else { 0 }
}

/// Middle of every other part on the first or second taskbar, with its place in the order without the dragged one, from
/// left to right.
pub(super) fn bar_shown(at: Option<usize>, second: bool, upper: Option<bool>) -> Vec<(f32, usize)> {
    let main = bar_measured(second, upper);
    let mon = crate::monitors::target_monitor().monitor;
    let pills = PILLS.borrow();
    let middle = (along(main, mon.left, mon.top) + along(main, mon.right, mon.bottom)) as f32 / 2.0;
    let apps_at = BAR_ORDER.borrow().iter().position(|o| *o == Part::Apps).filter(|_| !second);
    let mut out: Vec<(f32, usize)> = Vec::new();
    let mut apps: Option<(f32, f32)> = None;
    for i in ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| (0..NBOTTOM).contains(&i.pill) && (i.pill == P_SECOND) == second) {
        let p = &pills[i.pill as usize];
        // "Top bar and dock": what is on the other one of the two stands before or after everything here.
        let l = match upper {
            Some(true) if i.pill != 2 => f32::MIN / 4.0,
            Some(false) if i.pill == 2 => f32::MAX / 4.0,
            _ => along(i.pill, p.x, p.y) as f32 + i.x,
        };
        if i.ty == IT_APP {
            apps = Some(apps.map_or((l, l + i.w), |a| (a.0.min(l), a.1.max(l + i.w))));
        } else if let Some(p) = bar_place_of(i).filter(|p| Some(*p) != at) {
            out.push((l + i.w / 2.0, p));
        }
    }
    if let Some(a) = apps_at {
        let mid = match apps {
            Some((l, r)) => (l + r) / 2.0,
            None if upper == Some(true) => f32::MIN / 4.0,
            None => {
                let before = out.iter().filter(|o| o.1 < a).map(|o| o.0).fold(f32::MIN, f32::max);
                let after = out.iter().filter(|o| o.1 > a).map(|o| o.0).fold(f32::MAX, f32::min);
                if before == f32::MIN || after == f32::MAX { middle } else { (before + after) / 2.0 }
            }
        };
        out.push((mid, a));
    }
    out.sort_few_by_key(|o| o.1);
    // Places as they are without the dragged part.
    out.into_iter().map(|(m, p)| (m, if at.is_some_and(|a| p > a) { p - 1 } else { p })).collect()
}

/// Which taskbar the mouse is on or close to: `Some(true)` = the second one.
fn bar_under(c: POINT) -> Option<bool> {
    if over_shelf() {
        return None;
    }
    let near = s(BAR_NEAR);
    let mon = crate::monitors::target_monitor().monitor;
    if c.x < mon.left || c.x >= mon.right || c.y < mon.top || c.y >= mon.bottom {
        return None;
    }
    let pills = PILLS.borrow();
    let close = |i: i32| {
        let p = &pills[i as usize];
        let (a, from, len) = if side_of(i) != 0 { (c.x, p.x, p.w) } else { (c.y, p.y, p.ht) };
        p.want && a >= from - near && a < from + len + near
    };
    // Where both meet in a corner, the second one counts only on itself.
    let on = |i: i32| {
        let (a, from, len) = (along(i, c.x, c.y), along(i, pills[i as usize].x, pills[i as usize].y), along(i, pills[i as usize].w, pills[i as usize].ht));
        a >= from - near && a < from + len + near
    };
    if second_edge().is_some() && close(P_SECOND) && on(P_SECOND) {
        return Some(true);
    }
    (0..P_SECOND).any(close).then_some(false)
}

/// The mouse moved while a part is held.
fn bar_drag_to() {
    let c = edit_cursor();
    let (part, at, base, on, own, was_full) = match WG.bar.drag.borrow().as_ref() {
        Some(d) => (d.part, d.at, d.base.clone(), d.was.on, d.own, d.full),
        None => return,
    };
    let to = if let Some(second) = bar_under(c) {
        // What stands after the mark is on the second taskbar, so nothing slips from one to the other.
        let mark = base.iter().position(|p| *p == Part::Second).unwrap_or(base.len());
        let upper = (MODE.get() == MODE_SPLIT && !second).then(|| {
            let top = PILLS.borrow()[2];
            c.y < top.y + top.ht + s(BAR_NEAR)
        });
        let mut shown = bar_shown(at, second, upper);
        if upper.is_some() {
            // The left end and the middle of the upper bar have an order of their own.
            shown.retain(|o| base.get(o.1).is_some_and(|p| crate::prefs::own_group(*p) == crate::prefs::own_group(part)));
        }
        let n = bar_plan::landing(&shown, along(bar_measured(second, upper), c.x, c.y) as f32);
        Some(if second { n.clamp((mark + 1).min(base.len()), base.len()) } else { n.min(mark) })
    } else if part.stays() {
        at // it can only be moved
    } else {
        None
    };
    let cur = if to.is_some() { IDC_SIZEALL } else { IDC_NO };
    // SAFETY: a system cursor.
    if let Ok(h) = unsafe { LoadCursorW(None, cur) } {
        unsafe { SetCursor(Some(h)) };
    }
    if to == at && !was_full || to.is_some() && was_full {
        return; // nothing new, or it is known that there is no room
    }
    let put = |to: Option<usize>| {
        let mut order = base.clone();
        let mut bits = if part.spacer() { on } else { on & !part.bit() };
        match to {
            Some(n) => {
                order.insert(n, part);
                bits |= part.bit();
            }
            // Switched off it still needs a place, or it would be put back by default later.
            None if !part.spacer() => order.push(part),
            None => {}
        }
        bar_take(order, bits);
        bar_glide();
    };
    put(to);
    // Something new may not fit; it then stays in the hand.
    let full = to.is_some() && !own && !bar_fits();
    if full {
        put(None);
    }
    if let Some(d) = WG.bar.drag.borrow_mut().as_mut() {
        d.at = if full { None } else { to };
        d.full = full;
    }
    gallery_repaint();
}

/// What the shelf says while a part is held.
pub(super) fn bar_drag_note() -> Option<&'static str> {
    WG.bar.drag.borrow().as_ref().map(|d| match (d.at, d.own, d.full) {
        (_, _, true) => "No room left on the taskbar",
        (Some(_), ..) => "Let go to keep it here",
        (None, true, _) => "Let go to take it off the taskbar",
        (None, false, _) => "Drag it onto the taskbar",
    })
}

/// The shelf got a mouse move. True = it belonged to the taskbar.
pub(super) fn bar_edit_move() -> bool {
    if WG.bar.drag.borrow().is_some() {
        bar_drag_to();
        return true;
    }
    let (at, from) = BAR_DOWN.get();
    if at < 0 {
        return false;
    }
    let c = edit_cursor();
    if (c.x - from.x).abs() > s(5.0) || (c.y - from.y).abs() > s(5.0) {
        BAR_DOWN.set((-1, c));
        let part = BAR_ORDER.borrow().get(at as usize).copied();
        if let Some(p) = part {
            bar_drag_begin(p, Some(at as usize));
        }
    }
    true
}

/// The mouse button was released, or the mouse was taken away (`dropped` = false). True = it belonged to the taskbar.
pub(super) fn bar_edit_up(dropped: bool) -> bool {
    let pressed = BAR_DOWN.replace((-1, POINT { x: 0, y: 0 })).0 >= 0;
    let Some(d) = WG.bar.drag.borrow_mut().take() else {
        if pressed && dropped {
            let _ = unsafe { ReleaseCapture() };
        }
        return pressed;
    };
    if dropped {
        let _ = unsafe { ReleaseCapture() };
    }
    if !dropped || d.at.is_none() && !d.own {
        bar_take(d.was.order.clone(), d.was.on);
        bar_glide();
        WG.history.borrow_mut().forget();
        bar_note(if d.full { "No room left on the taskbar" } else { "" });
    } else {
        if d.at.is_none() && !d.part.spacer() {
            // Taken off: it keeps its old place for when it comes back.
            let on = d.was.on & !d.part.bit();
            bar_take(d.was.order.clone(), on);
            bar_glide();
        }
        bar_save(&bar_setup());
        app_bar_set_pos(); // the second taskbar may have got its first thing, or lost its last
        widgets_visibility();
        bar_note(match (d.at, d.own) {
            (None, _) => "Removed. Undo brings it back",
            (_, true) => "Moved",
            _ => "Added. Drag it on the taskbar to move it",
        });
    }
    invalidate_pills(true, false);
    true
}

/// Right click on a part in edit mode: the same without dragging. True = handled.
pub fn bar_edit_menu(pi: i32, x: i32) -> bool {
    if !wg_is_edit_mode() || pi >= NBOTTOM {
        return false;
    }
    let hit = hit_item(pi, x);
    let Some(it) = ITEMS.borrow().get(hit.max(0) as usize).copied().filter(|_| hit >= 0) else { return false };
    let (Some(part), Some(at)) = (bar_part_of(&it), bar_place_of(&it)) else { return false };
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return true };
    sync_popup_menu_theme(!LIGHT.get());
    // The next one that is on the screen; what is switched off is passed over.
    let second = it.pill == P_SECOND;
    let shown = bar_shown(None, second, None);
    let other = second_edge().is_some();
    let me = shown.iter().position(|o| o.1 == at);
    let left = me.and_then(|n| n.checked_sub(1)).map(|n| shown[n].1);
    let right = me.and_then(|n| shown.get(n + 1)).map(|o| o.1);
    let cmd = unsafe {
        let gray = |on: bool| if on { MF_STRING } else { MF_STRING | MF_GRAYED };
        let _ = crate::lang::AppendMenuW(m, gray(left.is_some()), 1, w!("Move left"));
        let _ = crate::lang::AppendMenuW(m, gray(right.is_some()), 2, w!("Move right"));
        if other {
            let _ = crate::lang::AppendMenuW(m, MF_STRING, 4, if second { w!("Move to the first taskbar") } else { w!("Move to the second taskbar") });
        }
        let _ = crate::lang::AppendMenuW(m, gray(!part.stays()), 3, w!("Remove from taskbar"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let owner = stage_wnd();
        let _ = SetForegroundWindow(owner);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN, pt.x, pt.y, None, owner, None).0;
        let _ = DestroyMenu(m);
        c
    };
    let to = match cmd {
        1 => left,
        2 => right,
        // To the end of the second one, or to the end of the first.
        4 if second => BAR_ORDER.borrow().iter().position(|p| *p == Part::Second),
        4 => Some(usize::MAX),
        3 => {
            if BAR_ORDER.borrow().get(at) == Some(&part) {
                bar_remove(at);
            }
            None
        }
        _ => None,
    };
    if let Some(to) = to {
        let mut b = bar_setup();
        // The menu lets everything else go on: the taskbar can be another one by now.
        if b.order.get(at) != Some(&part) {
            return true;
        }
        let p = b.order.remove(at);
        b.order.insert(to.min(b.order.len()), p);
        wg_remember();
        bar_use(&b);
        bar_note("Moved");
    }
    true
}

/// Edit mode with the taskbar in front (taskbar menu, Settings).
pub fn wg_edit_taskbar() {
    if !wg_is_edit_mode() {
        WG.moving.edit.set(true);
        bar_room();
        wg_shelf_show(true);
        crate::hooks::relayout(); // parts with nothing to show appear, so they can be moved
    }
    shelf_section(SEC_BAR);
    invalidate_pills(true, true);
}

#[cfg(test)]
mod tests {
    use super::ends_of;

    #[test]
    fn parts_fit_in_any_order_of_the_list() {
        // The desktops stand on the left of the upper bar, but after the clock in the list.
        let upper = vec![(2, 8.0, 60.0), (2, 900.0, 100.0), (2, 1000.0, 80.0), (2, 68.0, 120.0), (0, 10.0, 50.0)];
        let end = ends_of(upper).expect("there is room");
        assert_eq!((end[0], end[2]), (60.0, 1080.0));
        assert!(ends_of(vec![(2, 900.0, 100.0), (2, 8.0, 895.0)]).is_none(), "these lie on each other");
    }
}
