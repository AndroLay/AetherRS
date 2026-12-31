//! How large widgets are and where they stand, on every screen; whether one can be seen at all.

use aether_schema::widget_catalog::BUILTIN_WIDGETS;
use aether_core::few::SortFew;
use aether_widget_sdk::{Anchor, NO_POS, Rect as SdkRect, WidgetBoard, WidgetPlacement};
use crate::bar::{MAX_WIDGET_SLOTS, PILLS, P_MEDIA, Pill, pills_ensure};
use crate::ids::{T_SYSW, T_WGAREA};
use aether_core::screens;
use crate::monitors::{enumerate_monitors, target_monitor};
use crate::prefs::{WIDGETS, ini_int};
use crate::prelude::*;
use crate::session::{DESK_Z_DIRTY, FULLSCREEN};
use crate::sys_metrics::{SYS_TIMER, sys_release, sys_sample};
use crate::win::{DPI, kill_timer, s, set_timer};
use super::board::{assign_slots, wg_id_for_pill, wg_slot_to_pill, widgets_save};
use super::cover::widget_covered;
use super::designs::design_size;
use super::face_calendar::cal_rows;
use super::guides::wg_overlaps;
use super::history::wg_kind;
use super::programs::widgets_pipe;
use super::refresh::{invalidate_widget_by_id, second_timer};
use super::samples::SAMPLED;
use super::state::WG;

/// Enable/pause `T_SYSW` sampling depending on whether the System Monitor widget is visible and uncovered,
/// and listens to widgets of other programs while the desktop shows widgets.
pub fn widgets_visibility() {
    pills_ensure();
    widgets_pipe(WIDGETS.get());
    let on = !crate::away::now() && (SAMPLED.iter().any(|id| wg_visible(id)) || (crate::prefs::BAR_STAT.get() || crate::hooks::bar_live(crate::bar_plan::Part::Speed)) && !FULLSCREEN.get());
    second_timer();
    if on && !SYS_TIMER.get() {
        SYS_TIMER.set(true);
        sys_sample();
        set_timer(T_SYSW, 3000);
    } else if !on && SYS_TIMER.get() {
        SYS_TIMER.set(false);
        kill_timer(T_SYSW);
        sys_release();
    }
}

pub(super) fn base_size_for_id(id: &str) -> (i32, i32) {
    let (picked, design, room) = WG.board.borrow().get(id).map_or((0, 0, None), |p| (p.size, p.style.design, p.room));
    if let Some((w, h)) = room {
        return (s(w as f32), s(h as f32));
    }
    if let Some((w, h)) = design_size(id, design) {
        return (s(w), s(h));
    }
    let id = wg_kind(id);
    if let Some((w, h)) = card_size(id, picked) {
        return (s(w), s(h));
    }
    if id == "calendar" {
        return (s(300.0), s(78.0) + cal_rows() * s(26.0));
    }
    if let Some(def) = BUILTIN_WIDGETS.iter().find(|d| d.id == id) {
        let (w, h) = def.size.base_dips();
        return (s(w as f32), s(h as f32));
    }
    if let Some(spec) = WG.external.borrow().iter().find(|sp| sp.id == id) {
        let (w, h) = spec.size.base_dips();
        return (s(w as f32), s(h as f32));
    }
    (s(300.0), s(148.0))
}

/// Card sizes a widget can take besides its own: 1 = small, 2 = medium, 3 = large.
pub(super) fn sizes_of(id: &str) -> &'static [u8] {
    match id {
        "cpu" | "memory" | "gpu" | "storage" => &[1, 2],
        "weather" | "network" | "todo" | "agenda" | "recent" | "notifs" => &[1, 2, 3],
        "news" | "sports" | "flipclock" => &[2, 3],
        "stocks" => &[1, 2, 3],
        "photo" | "mini" | "sticky" | "analog" => &[1, 2, 3],
        _ => &[],
    }
}

/// Width and height in DIP for a chosen size; None = the widget's own size.
pub(super) fn card_size(id: &str, size: u8) -> Option<(f32, f32)> {
    if !sizes_of(id).contains(&size) {
        return None;
    }
    Some(match size {
        1 => (150.0, 150.0),
        2 => (316.0, 150.0),
        _ => (316.0, 316.0),
    })
}

/// Change the size of widget `id` in place; it moves only when it would cover another one.
pub(super) fn wg_set_size(id: &str, size: u8) {
    wg_reshape(id, |p| p.size = size);
}

/// The same for its design, which may have a size of its own.
pub(super) fn wg_set_design(id: &str, design: u8) {
    wg_reshape(id, |p| p.style.design = design);
}

fn wg_reshape(id: &str, change: impl FnOnce(&mut WidgetPlacement)) {
    if let Some(p) = WG.board.borrow_mut().get_mut(id) {
        p.room = None;
        change(p);
    }
    crate::hooks::relayout();
    if wg_overlaps(id) {
        if let Some(p) = WG.board.borrow_mut().get_mut(id) {
            p.unplace();
        }
        crate::hooks::relayout();
    }
    widgets_save();
    invalidate_widget_by_id(id);
}

pub(super) fn wg_base(pi: i32) -> (i32, i32) {
    match wg_id_for_pill(pi) {
        Some(id) => base_size_for_id(&id),
        None => (s(300.0), s(148.0)),
    }
}

pub(super) fn monitor_work_area_for(x: i32, y: i32, w: i32, h: i32) -> SdkRect {
    let c = POINT { x: x + w / 2, y: y + h / 2 };
    let mon = unsafe { MonitorFromPoint(c, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        SdkRect::new(mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom)
    } else {
        SdkRect::new(0, 0, 1920, 1080)
    }
}

fn sdk_rect(r: RECT) -> SdkRect {
    SdkRect::new(r.left, r.top, r.right, r.bottom)
}

/// The part without a taskbar of the screen an anchor names. A screen that is not there now is the one with the taskbar;
/// the anchor keeps its number, so the widget goes back when the screen is plugged in again.
fn screen_area(screen: i32) -> SdkRect {
    let named = if screen == 0 { None } else { screens::find(&enumerate_monitors(), screen) };
    sdk_rect(named.unwrap_or_else(target_monitor).work)
}

/// How much larger than drawn a widget is on the screen. One of a ready-made layout goes with the size of its screen until
/// somebody moves it.
pub(super) fn shown_scale(p: &WidgetPlacement) -> f32 {
    let own = WidgetBoard::clamp_scale(p.scale);
    match p.at.filter(|_| p.is_fitted()) {
        Some(at) => own * screen_fit(whole_screen(at.screen), DPI.get() as i32),
        None => own,
    }
}

/// Makes the widget `size` times as large as its kind, also when it grows with the screen.
pub(super) fn set_shown_scale(p: &mut WidgetPlacement, size: f32) {
    p.scale = 1.0;
    p.scale = WidgetBoard::clamp_scale(size / shown_scale(p));
}

/// Ready-made layouts are made for 1440 x 810 DIP.
pub(super) fn screen_fit(all: SdkRect, dpi: i32) -> f32 {
    let dip = |px: i32| px as f32 * 96.0 / dpi.max(1) as f32;
    (dip(all.width()) / 1440.0).min(dip(all.height()) / 810.0).clamp(0.85, 1.6)
}

fn whole_screen(screen: i32) -> SdkRect {
    let named = if screen == 0 { None } else { screens::find(&enumerate_monitors(), screen) };
    sdk_rect(named.unwrap_or_else(target_monitor).monitor)
}

/// Where a widget of a ready-made layout stands: its distances count from the edges of the whole screen and grow with it.
pub(super) fn fitted_place(at: &Anchor, w: i32, h: i32, all: SdkRect, dpi: i32) -> (i32, i32) {
    let u = screen_fit(all, dpi);
    Anchor { dx: at.dx * u, dy: at.dy * u, ..*at }.place(w, h, all, dpi)
}

/// From now on this widget keeps its distance to the edges or the middle of its screen, also when that screen changes.
/// Only for a widget somebody has just moved: all others stay as they were saved.
pub(super) fn wg_pin(id: &str) {
    let Some(slot) = WG.ids.borrow().iter().position(|s| s.as_deref() == Some(id)) else { return };
    let Some(p) = PILLS.borrow().get(wg_slot_to_pill(slot) as usize).copied() else { return };
    let area = monitor_work_area_for(p.x, p.y, p.w, p.ht);
    // With "the screen of the mouse" the taskbar has no screen of its own, so the widget remembers the number.
    let screen = if ini_int("shell", "monitor", 0) != -1 && screen_area(0) == area {
        0
    } else {
        let all = enumerate_monitors();
        all.iter().position(|m| sdk_rect(m.work) == area).map_or(0, |n| screens::note(&all, n))
    };
    let at = Anchor::of(SdkRect::new(p.x, p.y, p.x + p.w, p.y + p.ht), area, DPI.get() as i32, screen);
    let mut b = WG.board.borrow_mut();
    let w = b.ensure(id, true);
    w.scale = shown_scale(w);
    w.keep(p.x, p.y, at);
}

pub(super) fn wg_clamp(p: &mut Pill) {
    let wa = monitor_work_area_for(p.x, p.y, p.w, p.ht);
    let (nx, ny) = WidgetBoard::clamp_to_work_area(p.x, p.y, p.w, p.ht, wa);
    p.x = nx;
    p.y = ny;
}

/// Place all active desktop widgets and lazily create HWNDs only for enabled extra slots.
/// Caller must NOT hold a borrow on `PILLS`.
pub fn widgets_place(sw: i32, sh: i32) {
    pills_ensure();
    assign_slots();
    let master_on = WIDGETS.get();
    let media = PILLS.borrow()[P_MEDIA as usize];

    // Lazily create HWNDs for enabled widget slots (disabled slots keep null HWND -> 0 RAM/handles).
    let mut need_hwnd = Vec::new();
    {
        let ids = WG.ids.borrow();
        let board = WG.board.borrow();
        let pills = PILLS.borrow();
        for slot in 0..MAX_WIDGET_SLOTS {
            let pi = wg_slot_to_pill(slot);
            let enabled = master_on
                && ids[slot]
                    .as_deref()
                    .map_or(false, |id| board.get(id).map_or(true, |pl| pl.enabled));
            if enabled && pills[pi as usize].h.0.is_null() {
                need_hwnd.push(pi);
            }
        }
    }
    if !need_hwnd.is_empty() {
        for pi in need_hwnd {
            let h = crate::hooks::create_pill(pi);
            PILLS.borrow_mut()[pi as usize].h = h;
        }
        DESK_Z_DIRTY.set(true);
    }

    // Target monitor origin: the board may live on an extended monitor, so anchor all offsets to it.
    let mon = crate::monitors::target_monitor().monitor;
    let (ox, oy) = (mon.left, mon.top);
    let primary_wa = monitor_work_area_for(ox + sw / 2, oy + sh / 2, 1, 1);
    let mut occupied: Vec<SdkRect> = Vec::new();
    if media.want {
        occupied.push(SdkRect::new(media.x, media.y, media.x + media.w, media.y + media.ht));
    }

    // First pass: register widgets with saved positions so auto-placed widgets never collide with them.
    let ids_snap: Vec<Option<String>> = WG.ids.borrow().clone();
    let board_snap = WG.board.borrow().clone();

    let mut placements: Vec<(usize, bool, i32, i32, i32, i32)> = Vec::with_capacity(MAX_WIDGET_SLOTS);
    // Those of a ready-made layout come after all that somebody put in their place, in the order of the layout.
    let mut wishes: Vec<(usize, SdkRect)> = Vec::new();
    for (slot, maybe_id) in ids_snap.iter().enumerate() {
        let Some(id) = maybe_id.as_deref() else {
            placements.push((slot, false, 0, 0, 0, 0));
            continue;
        };
        let pl = board_snap.get(id);
        let enabled = master_on && pl.map_or(true, |p| p.enabled);
        let sc = pl.map_or(1.0, shown_scale);
        let (bw, bh) = base_size_for_id(id);
        let w = (bw as f32 * sc).round() as i32;
        let h = (bh as f32 * sc).round() as i32;
        let (x, y, wa) = match pl {
            Some(p) if !enabled || !p.is_placed() => (NO_POS, NO_POS, primary_wa),
            Some(p @ WidgetPlacement { at: Some(at), .. }) => {
                let area = screen_area(at.screen);
                let dpi = DPI.get() as i32;
                let (x, y) = if p.is_fitted() { fitted_place(&at, w, h, whole_screen(at.screen), dpi) } else { at.place(w, h, area, dpi) };
                if p.gives_way() {
                    let (x, y) = WidgetBoard::clamp_to_work_area(x, y, w, h, area);
                    wishes.push((slot, SdkRect::new(x, y, x + w, y + h)));
                    (NO_POS, NO_POS, area)
                } else {
                    (x, y, area)
                }
            }
            Some(p) => (p.x, p.y, monitor_work_area_for(p.x, p.y, w, h)),
            None => (NO_POS, NO_POS, primary_wa),
        };
        if x != NO_POS {
            let (cx, cy) = WidgetBoard::clamp_to_work_area(x, y, w, h, wa);
            occupied.push(SdkRect::new(cx, cy, cx + w, cy + h));
            placements.push((slot, true, cx, cy, w, h));
        } else {
            placements.push((slot, enabled, x, y, w, h));
        }
    }

    WG.area.set(screen_area(0));
    let turn = |slot: usize| board_snap.items.iter().position(|p| Some(&p.id) == ids_snap[slot].as_ref());
    wishes.sort_few_by_key(|(slot, _)| turn(*slot));
    for &(slot, r) in &wishes {
        let free = |r: &SdkRect| !occupied.iter().any(|o| o.intersects(*r));
        let elsewhere = || board_snap.free_place(r.width(), r.height(), primary_wa, &occupied, s(22.0), s(14.0));
        let found = if free(&r) { Some((r.left, r.top)) } else { elsewhere() };
        let item = &mut placements[slot];
        // On a screen without room for it, it is better away than on top of another one. It comes back with the room.
        item.1 = found.is_some();
        if let Some((x, y)) = found {
            (item.2, item.3) = (x, y);
            occupied.push(SdkRect::new(x, y, x + r.width(), y + r.height()));
        }
    }

    // Second pass: compute clean default / auto-placed coordinates for widgets with NO_POS.
    for item in &mut placements {
        let (slot, enabled, x, _, w, h) = *item;
        if !enabled || x != NO_POS {
            continue;
        }
        let id = ids_snap[slot].as_deref().unwrap_or("");
        let (nx, ny) = if id == "system" {
            let tx = ox + sw - s(22.0) - w;
            let ty = if media.want { media.y + media.ht + s(12.0) } else { oy + s(22.0) };
            WidgetBoard::clamp_to_work_area(tx, ty, w, h, primary_wa)
        } else {
            // The right side first: the icons of the desktop begin on the left.
            board_snap.auto_place(w, h, primary_wa, &occupied, s(22.0), s(14.0))
        };
        occupied.push(SdkRect::new(nx, ny, nx + w, ny + h));
        item.2 = nx;
        item.3 = ny;
    }

    let mut v = PILLS.borrow_mut();
    for (slot, enabled, x, y, w, h) in placements {
        let pi = wg_slot_to_pill(slot) as usize;
        v[pi].want = enabled;
        if enabled {
            v[pi].x = x;
            v[pi].y = y;
            v[pi].w = w;
            v[pi].ht = h;
            wg_clamp(&mut v[pi]);
        }
    }
}

/// The taskbar moved, or another program took a part of the screen. Widgets that keep a distance to its edges follow.
/// Everything is only laid out again when one of them really has to.
pub fn widgets_area_changed() {
    kill_timer(T_WGAREA);
    let board = WG.board.borrow().clone();
    let ids = WG.ids.borrow().clone();
    let pills = PILLS.borrow().clone();
    let follows = ids.iter().enumerate().any(|(slot, id)| {
        let Some(widget) = id.as_deref().and_then(|id| board.get(id)).filter(|p| p.enabled) else { return false };
        let Some(at) = widget.at else { return false };
        if widget.gives_way() {
            return WG.area.get() != screen_area(0);
        }
        let Some(p) = pills.get(wg_slot_to_pill(slot) as usize).filter(|p| p.want) else { return false };
        let area = screen_area(at.screen);
        let (x, y) = at.place(p.w, p.ht, area, DPI.get() as i32);
        WidgetBoard::clamp_to_work_area(x, y, p.w, p.ht, area) != (p.x, p.y)
    });
    if follows {
        crate::hooks::relayout();
    }
}

/// Is one of these kinds switched on? Whatever only they need is started when the first one is.
pub(crate) fn widgets_want(kinds: &[&str]) -> bool {
    let (ids, pills) = (WG.ids.borrow(), PILLS.borrow());
    ids.iter().enumerate().any(|(slot, id)| {
        id.as_deref().is_some_and(|id| kinds.contains(&wg_kind(id))) && pills.get(wg_slot_to_pill(slot) as usize).is_some_and(|p| p.want)
    })
}

/// On the desktop, shown, and not covered by windows.
pub(super) fn wg_visible(id: &str) -> bool {
    let ids = WG.ids.borrow();
    let pills = PILLS.borrow();
    ids.iter().enumerate().any(|(slot, s)| {
        s.as_deref().is_some_and(|s| wg_kind(s) == id)
            && pills.get(wg_slot_to_pill(slot) as usize).is_some_and(|p| !p.h.0.is_null() && p.shown && !widget_covered(p))
    })
}
