//! Where the taskbars are and how much room they take: which edge, how thick, how wide a slot, what is kept free for
//! them. Only reads the settings and the last layout, so every feature may ask.

use std::cell::Cell;
use windows::Win32::Foundation::RECT;
use aether_shell_rt::bar::{
    BAR_H, BAR_H_SEG, BAR_H_SMALL, Item, MARGIN_B, MODE_CLASSIC, MODE_DOCK, MODE_SEGMENTED, NBOTTOM, P_TOP, Pill, SLOT,
    SLOT_SMALL, TRAY_SLOT, TRAY_SLOT_SMALL, WG_SCALE,
};
use aether_shell_rt::icons::icon_size;
use aether_shell_rt::prefs::{DESK_LAYER, MODE, SEARCH, SMALL, TRAY_CLOCK, look};
use aether_shell_rt::win::{s, sf};
use crate::bar_fields::Look;
use crate::bar_plan::Part;
use crate::sync::SyncCell;

/// Widget slot index (`0..MAX_WIDGET_SLOTS`) for pill `pi`, or `-1` if not a desktop widget.
pub fn wg_idx(pi: i32) -> i32 {
    crate::shell::widgets::wg_slot_idx(pi)
}

/// Scale factor for widget pill `pi` (`1.0` for non-widgets).
pub fn wg_scale(pi: i32) -> f32 {
    let k = wg_idx(pi);
    if k < 0 {
        1.0
    } else {
        WG_SCALE.get().get(k as usize).copied().unwrap_or(1.0)
    }
}

/// The dock look: one floating capsule with the apps (Dock, and the lower part of "Top bar and dock").
pub fn dock_look() -> bool {
    matches!(MODE.get(), MODE_DOCK | aether_shell_rt::bar::MODE_SPLIT)
}

/// "Top bar and dock": two bars, and part 2 is the upper one.
pub fn split() -> bool {
    MODE.get() == aether_shell_rt::bar::MODE_SPLIT
}

/// Are Start and the tray at the top of the screen? Panels then open downward.
pub fn bar_on_top() -> bool {
    split() || aether_shell_rt::prefs::BAR_TOP.get() && bar_side() == 0
}

/// Does the taskbar stand at the left (1) or right (2) side of the screen? 0 = it lies at the top or bottom.
/// With "Top bar and dock" that is the dock; its upper bar always lies.
pub fn bar_side() -> i32 {
    if split() { look(Look::DockSide) } else { aether_shell_rt::prefs::BAR_SIDE.get() }
}

/// The edge of the screen this part of the taskbar is at: 0 bottom, 1 top, 2 left, 3 right. -1 = it is no taskbar.
pub fn edge_of(pi: i32) -> i32 {
    match pi {
        aether_shell_rt::bar::P_SECOND => second_edge().unwrap_or(1),
        2 if split() => 1,
        0..NBOTTOM if bar_side() != 0 => bar_side() + 1,
        0..NBOTTOM => (bar_on_top() && !split()) as i32,
        _ => -1,
    }
}

/// Set while a button of the taskbar is clicked: the edge its panel opens from.
static OPEN_FROM: SyncCell<Cell<Option<i32>>> = SyncCell::new(Cell::new(None));

/// The panel that opens next was asked for by a button at this edge (`None`: by no button).
pub fn opens_from(edge: Option<i32>) {
    OPEN_FROM.set(edge.filter(|e| *e >= 0));
}

/// The edge the panel that opens now comes from.
pub fn opening_edge() -> i32 {
    OPEN_FROM.take().unwrap_or_else(main_edge)
}

/// Does this part stand at the left (1) or right (2) side?
pub fn side_of(pi: i32) -> i32 {
    (edge_of(pi) - 1).max(0)
}

/// The edge from which panels open that no button asked for.
fn main_edge() -> i32 {
    if bar_side() != 0 && !split() { bar_side() + 1 } else { bar_on_top() as i32 }
}

/// The edge of the second taskbar, when there is one. It is there while something is on it, and while it is arranged.
pub fn second_edge() -> Option<i32> {
    let split = [edge_of(0), 1];
    let main = [main_edge()];
    let edge = crate::bar_plan::second_edge(aether_shell_rt::prefs::BAR2.get(), if self::split() { &split } else { &main })?;
    let used = crate::shell::widgets::wg_is_edit_mode() || {
        let order = aether_shell_rt::prefs::BAR_ORDER.borrow();
        order.iter().skip_while(|p| **p != Part::Second).any(|p| *p != Part::Second && !p.spacer() && bar_on(*p))
    };
    used.then_some(edge)
}

pub(crate) fn second_h() -> i32 {
    s((40.0 * bar_scale()).max(36.0))
}

/// Items are placed along the taskbar: that is x when it lies and y when it stands. This picks the right one for part
/// `pi`; widgets on the desktop always use x.
pub fn along(pi: i32, x: i32, y: i32) -> i32 {
    if side_of(pi) != 0 { y } else { x }
}

/// An item of the taskbar on the screen.
pub fn item_rect(it: &Item, p: &Pill) -> RECT {
    let (a, b) = (it.x as i32, (it.x + it.w) as i32);
    let bar = pill_bar_rect(it.pill, p);
    if side_of(it.pill) != 0 {
        RECT { top: p.y + a, bottom: p.y + b, ..bar }
    } else {
        RECT { left: p.x + a, right: p.x + b, ..bar }
    }
}

/// Where a panel or menu of this item opens: the middle of its edge that faces the desktop. For a taskbar at the top it
/// is the upper edge; the panels know that.
pub fn item_anchor(it: &Item, p: &Pill) -> (i32, i32) {
    let r = item_rect(it, p);
    match side_of(it.pill) {
        1 => (r.right, (r.top + r.bottom) / 2),
        2 => (r.left, (r.top + r.bottom) / 2),
        _ => ((r.left + r.right) / 2, r.top),
    }
}

/// Room between a floating taskbar and the edge of the screen. The groups of the segmented one stand a third closer.
pub fn bar_margin() -> i32 {
    let d = look(Look::Dist);
    s((if dock_look() { d } else { d * 2 / 3 }) as f32)
}

/// How much more (or less) room that is than usual.
fn margin_more() -> i32 {
    bar_margin() - s(if dock_look() { 12.0 } else { MARGIN_B as f32 })
}

/// Screen space the first taskbar takes at each edge: bottom, top, left, right.
pub fn main_reserved() -> [i32; 4] {
    let floating = bar_h() + s(MARGIN_B as f32) + s(aether_shell_rt::bar::RESERVE_GAP as f32) + margin_more();
    let mut out = [0; 4];
    if split() {
        let gap = top_gap();
        out[1] = slim_h() + if gap > 0 { gap + s(aether_shell_rt::bar::RESERVE_GAP as f32) } else { 0 };
        out[edge_of(0) as usize] = floating;
        return out;
    }
    out[main_edge() as usize] = if MODE.get() == MODE_CLASSIC { bar_h() } else { floating };
    out
}

/// The same for all of the taskbar together.
pub fn all_reserved() -> [i32; 4] {
    let mut out = main_reserved();
    if let Some(e) = second_edge() {
        out[e as usize] += second_h() + s((look(Look::Dist) * 2 / 3) as f32) + s(aether_shell_rt::bar::RESERVE_GAP as f32);
    }
    out
}

/// Screen space kept free at the sides: (at the left, at the right).
pub fn reserved_sides() -> (i32, i32) {
    let r = all_reserved();
    (r[2], r[3])
}

/// Height of the slim upper bar of "Top bar and dock".
pub fn slim_h() -> i32 {
    s(if SMALL.get() { 32.0 } else { 38.0 } * (aether_shell_rt::prefs::TOP_SIZE.get() as f32 / 100.0)).max(s(32.0))
}

/// Does the upper bar of "Top bar and dock" only have a plate behind each group of things?
pub fn top_groups() -> bool {
    split() && aether_shell_rt::prefs::look_on(Look::TopGroups)
}

/// How far the upper bar of "Top bar and dock" is from the edges of the screen. 0 = it fills them from side to side.
pub fn top_gap() -> i32 {
    s(look(Look::TopGap) as f32)
}

/// Screen space kept free for the taskbar: (at the top, at the bottom).
pub fn reserved() -> (i32, i32) {
    let r = all_reserved();
    (r[1], r[0])
}

/// Height of the taskbar (its thickness when it stands).
pub fn bar_h() -> i32 {
    let v: i32 = if SMALL.get() {
        BAR_H_SMALL
    } else if dock_look() {
        60
    } else if MODE.get() == MODE_SEGMENTED {
        BAR_H_SEG
    } else {
        BAR_H
    };
    s((v as f32 * bar_scale()).max(36.0))
}

/// Chosen thickness of the taskbar; 1 = as usual.
pub fn bar_scale() -> f32 {
    aether_shell_rt::prefs::BAR_SIZE.get() as f32 / 100.0
}

pub fn slot_w() -> f32 {
    let v: i32 = if SMALL.get() {
        SLOT_SMALL
    } else if MODE.get() != MODE_CLASSIC {
        48
    } else {
        SLOT
    };
    let icon_k = (aether_shell_rt::prefs::BAR_ICON_SIZE.get().clamp(70, 150) as f32 / 100.0).max(0.85);
    sf(v as f32 * bar_scale() * (0.35 + 0.65 * icon_k))
}

pub fn tray_w() -> f32 {
    let v: i32 = if SMALL.get() {
        TRAY_SLOT_SMALL
    } else if dock_look() {
        36
    } else if MODE.get() == MODE_SEGMENTED {
        33
    } else {
        TRAY_SLOT
    };
    // The small pictures keep their size; they only get a little more or less room.
    sf(v as f32 * (1.0 + (bar_scale() - 1.0) * 0.4))
}

/// Only one network icon, also with cable + Wi-Fi (see DrawNet).
pub fn net_slot_w() -> f32 {
    tray_w()
}

/// Is this part of the taskbar switched on?
pub fn bar_on(p: Part) -> bool {
    match p {
        Part::Search => SEARCH.get(),
        Part::Clock => TRAY_CLOCK.get(),
        Part::Tasks => aether_shell_rt::prefs::BAR_TASKVIEW.get(),
        Part::Stat => aether_shell_rt::prefs::BAR_STAT.get(),
        Part::Weather => aether_shell_rt::prefs::BAR_WEATHER.get(),
        Part::Title => MODE.get() == aether_shell_rt::bar::MODE_SPLIT && aether_shell_rt::prefs::BAR_ON.get() & p.bit() != 0,
        _ => p.stays() || p.spacer() || aether_shell_rt::prefs::BAR_ON.get() & p.bit() != 0,
    }
}

/// The top pills (index >= `P_TOP`) follow the desktop layer when `DESK_LAYER` is on.
pub fn desk_layer(i: i32) -> bool {
    DESK_LAYER.get() && i >= P_TOP
}

/// Room for magnified icons around a dock: at each of its ends, and toward the desktop. (0, 0) = it doesn't magnify, or
/// it is a bar whose icons grow inside it.
pub fn dock_mag_pad(pi: i32) -> (i32, i32) {
    let zoom = aether_shell_rt::prefs::BAR_ZOOM.get();
    if zoom == 0 || SMALL.get() || !((pi == 0 && dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED)) {
        return (0, 0);
    }
    let ic = icon_size() as f32;
    let lift = sf(aether_shell_rt::prefs::BAR_ZOOM_LIFT.get().clamp(0, 24) as f32);
    // The icon stands in the middle of the bar; what is free above it is used first.
    let out = ic * aether_shell_rt::icons::zoom_peak() + lift - (bar_h() as f32 - ic) * 0.5 + sf(4.0);
    let ends = if zoom == 2 && aether_shell_rt::prefs::BAR_ZOOM_LEN.get() != 0 {
        dock_wave_now(1.0).room(slot_w()) + sf(4.0)
    } else {
        0.0
    };
    (ends.ceil() as i32, out.ceil().max(sf(6.0)) as i32)
}

/// The visible part of a pill's window on the screen.
pub fn pill_bar_rect(pi: i32, p: &Pill) -> RECT {
    let (ends, out) = dock_mag_pad(pi);
    let mut r = RECT { left: p.x, top: p.y, right: p.x + p.w, bottom: p.y + p.ht };
    let edge = edge_of(pi);
    if edge >= 2 {
        r.top += ends;
        r.bottom -= ends;
    } else {
        r.left += ends;
        r.right -= ends;
    }
    match edge {
        1 => r.bottom -= out,
        2 => r.right -= out,
        3 => r.left += out,
        _ => r.top += out,
    }
    r
}

/// The wave as it is set, `gain` of the way up.
pub fn dock_wave_now(gain: f32) -> crate::dock_wave::Wave {
    crate::dock_wave::Wave {
        peak: aether_shell_rt::icons::zoom_peak() * gain,
        reach: aether_shell_rt::prefs::BAR_ZOOM_RADIUS.get().clamp(15, 40) as f32 / 10.0,
        curve: aether_shell_rt::prefs::BAR_ZOOM_CURVE.get(),
        beside: aether_shell_rt::prefs::BAR_ZOOM_NEIGHBOR.get().clamp(20, 100) as f32 / 100.0,
    }
}
