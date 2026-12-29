// ============================================================================
// Edit mode on the taskbar itself. Its parts are dragged to another place, off the taskbar, or from the shelf onto it;
// the taskbar rearranges while the mouse moves, so what is seen is what stays. The shelf holds the mouse during a drag,
// because the part of the taskbar under the mouse can disappear. Thickness, length, side, and style are on the shelf.
// Hit ids on the shelf: 0.. = part, 400.. = the two arrows of a row.
// ============================================================================

/// Its section on the shelf.
const SEC_BAR: usize = 2;
/// How far from the taskbar a part may be held and still belongs to it.
const BAR_NEAR: f32 = 34.0;
const BAR_PANEL: f32 = 900.0;
const BAR_ROWS: usize = 10;
const BAR_CARD: f32 = 96.0;
const T_BAR_STEP: i32 = 400;
const T_BAR_END: i32 = T_BAR_STEP + 2 * BAR_ROWS as i32;

struct BarDrag {
    part: Part,
    /// Everything as it was, for a drag that is given up.
    was: Setup,
    /// The order without this part.
    base: Vec<Part>,
    /// It came from the taskbar, not from the shelf.
    own: bool,
    /// Place in the order; `None` = not on the taskbar.
    at: Option<usize>,
    /// It didn't fit where it was held.
    full: bool,
}

static BAR_DRAG: SyncCell<RefCell<Option<BarDrag>>> = SyncCell::new(RefCell::new(None));
/// A part was pressed on the taskbar: place in the order and mouse position. -1 = none.
static BAR_DOWN: SyncCell<Cell<(i32, POINT)>> = SyncCell::new(Cell::new((-1, POINT { x: 0, y: 0 })));

/// The taskbar as it is now.
pub(crate) fn bar_setup() -> Setup {
    let order = BAR_ORDER.borrow().clone();
    Setup {
        order: if order.is_empty() { bar_plan::default_order() } else { order },
        on: bar_plan::PARTS.iter().filter(|i| bar_on(i.part)).fold(0, |a, i| a | i.part.bit()),
        size: BAR_SIZE.get(),
        len: BAR_LEN.get(),
        align: BAR_ALIGN.get(),
        second: BAR2.get(),
        mode: MODE.get(),
        round: super::state::BAR_ROUND.get(),
        edge: if BAR_SIDE.get() != 0 { BAR_SIDE.get() + 1 } else { BAR_TOP.get() as i32 },
        icons_left: ICONS_LEFT.get(),
        spread: (super::state::SEG_SPACE.get(), super::state::BAR_SPACE.get()),
        top: super::state::TOP_SIZE.get(),
        hide: super::hooks::bar_hide_get(),
        hide_delay: super::state::BAR_HIDE_DELAY.get() as i32,
        show_delay: super::state::BAR_SHOW_DELAY.get() as i32,
        edge_act: super::state::BAR_EDGE_ACT.get(),
        top_hide: super::state::BAR_HIDE_TOP.get(),
        top_hide_delay: super::state::TOP_BAR_HIDE_DELAY.get() as i32,
        top_show_delay: super::state::TOP_BAR_SHOW_DELAY.get() as i32,
        top_edge_act: super::state::TOP_BAR_EDGE_ACT.get(),
        icon_size: super::state::BAR_ICON_SIZE.get(),
        zoom: super::state::BAR_ZOOM.get(),
        zoom_max: super::state::BAR_ZOOM_MAX.get(),
        zoom_radius: super::state::BAR_ZOOM_RADIUS.get(),
        zoom_curve: super::state::BAR_ZOOM_CURVE.get(),
        zoom_speed: super::state::BAR_ZOOM_SPEED.get(),
        zoom_lift: super::state::BAR_ZOOM_LIFT.get(),
        zoom_neighbor: super::state::BAR_ZOOM_NEIGHBOR.get(),
        zoom_len: super::state::BAR_ZOOM_LEN.get(),
        zoom_sens: super::state::BAR_ZOOM_SENS.get(),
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
    BAR_ON.set(on);
    *BAR_ORDER.borrow_mut() = order;
}

/// Arrange again and let every part glide from where it was to its new place.
fn bar_glide() {
    let left = |pi: i32| PILLS.borrow().get(pi.max(0) as usize).map_or(0, |p| along(pi, p.x, p.y)) as f32;
    let key = |i: &Item| (i.ty, if i.ty == IT_APP { i.app } else { 0 });
    let list = || -> Vec<Item> { ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| (0..NBOTTOM).contains(&i.pill)).copied().collect() };
    let old: Vec<((i32, i32), i32, f32)> = list().iter().map(|i| (key(i), i.pill, left(i.pill) + i.dx)).collect();
    super::hooks::relayout();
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

/// Is there room for everything? Parts must not lie on each other or reach over the end.
fn bar_fits() -> bool {
    let mon = super::monitors::target_monitor().monitor;
    let pills = PILLS.borrow();
    // The second taskbar leaves out what it has no room for.
    if ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).any(|i| i.group >= 0 && i.pill < 0) {
        return false;
    }
    let mut end = [0.0f32; NBOTTOM as usize];
    for i in ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| (0..NBOTTOM).contains(&i.pill)) {
        let e = &mut end[i.pill as usize];
        if i.x + 1.0 < *e {
            return false;
        }
        *e = i.x + i.w;
    }
    pills.iter().take(NBOTTOM as usize).zip(end).enumerate().filter(|(_, (p, _))| p.want).all(|(n, (p, e))| p.x >= mon.left && p.x + p.w <= mon.right && p.y >= mon.top && p.y + p.ht <= mon.bottom && e <= along(n as i32, p.w, p.ht) as f32 + 1.0)
}

/// Put another arrangement on the taskbar and keep it.
pub(crate) fn bar_use(b: &Setup) {
    let now = bar_setup();
    if now != *b {
        bar_take(b.order.clone(), b.on);
        BAR_LEN.set(b.len);
        BAR_ALIGN.set(b.align);
        BAR_TOP.set(b.edge == 1);
        BAR_SIDE.set(if b.edge >= 2 { b.edge - 1 } else { 0 });
        ICONS_LEFT.set(b.icons_left);
        BAR2.set(b.second);
        BAR_SIZE.set(b.size);
        super::state::TOP_SIZE.set(b.top);
        super::state::SEG_SPACE.set(b.spread.0);
        super::state::BAR_SPACE.set(b.spread.1);
        super::hooks::bar_hide_set(b.hide.clamp(0, 3));
        super::state::BAR_HIDE_DELAY.set(b.hide_delay.clamp(100, 2000) as u64);
        super::state::BAR_SHOW_DELAY.set(b.show_delay.clamp(0, 1000) as u64);
        super::state::BAR_EDGE_ACT.set(b.edge_act);
        super::state::BAR_HIDE_TOP.set(b.top_hide.clamp(0, 3));
        super::state::TOP_BAR_HIDE_DELAY.set(b.top_hide_delay.clamp(100, 2000) as u64);
        super::state::TOP_BAR_SHOW_DELAY.set(b.top_show_delay.clamp(0, 1000) as u64);
        super::state::TOP_BAR_EDGE_ACT.set(b.top_edge_act);
        super::state::BAR_ICON_SIZE.set(b.icon_size.clamp(70, 150));
        super::state::BAR_ROUND.set(b.round);
        super::state::BAR_ZOOM.set(b.zoom.clamp(0, 2));
        super::state::BAR_ZOOM_MAX.set(b.zoom_max.clamp(110, 200));
        super::state::BAR_ZOOM_RADIUS.set(b.zoom_radius.clamp(15, 40));
        super::state::BAR_ZOOM_CURVE.set(b.zoom_curve.clamp(0, 2));
        super::state::BAR_ZOOM_SPEED.set(b.zoom_speed.clamp(50, 200));
        super::state::BAR_ZOOM_LIFT.set(b.zoom_lift.clamp(0, 24));
        super::state::BAR_ZOOM_NEIGHBOR.set(b.zoom_neighbor.clamp(20, 100));
        super::state::BAR_ZOOM_LEN.set(b.zoom_len.clamp(0, 1));
        super::state::BAR_ZOOM_SENS.set(b.zoom_sens.clamp(50, 150));
        if b.mode != now.mode {
            set_mode(b.mode);
        }
        if b.size != now.size || b.icon_size != now.icon_size || b.mode != now.mode {
            reload_icons(); // the pictures are read again at the new size
        }
        bar_glide();
        if b.size != now.size
            || b.icon_size != now.icon_size
            || b.edge != now.edge
            || b.second != now.second
            || b.top != now.top
            || b.hide != now.hide
            || b.top_hide != now.top_hide
        {
            app_bar_set_pos();
        }
        GLOW_DIRTY.set(true);
        invalidate_pills(true, true);
        widgets_visibility();
        // The shelf stands above the taskbar, which may be somewhere else now.
        wg_gallery_show(!shelf_folded());
    }
    bar_save(b);
}

/// Only what differs from the file is written.
fn bar_save(b: &Setup) {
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
    put("barsize", b.size.to_string(), "100");
    put("topsize", b.top.to_string(), "100");
    put("barhide", b.hide.clamp(0, 3).to_string(), "0");
    put("barhidedelay", b.hide_delay.clamp(100, 2000).to_string(), "500");
    put("barshowdelay", b.show_delay.clamp(0, 1000).to_string(), "0");
    put("baredge", bit(b.edge_act), "1");
    put("topbarhide", b.top_hide.clamp(0, 3).to_string(), "0");
    put("topbarhidedelay", b.top_hide_delay.clamp(100, 2000).to_string(), "500");
    put("topbarshowdelay", b.top_show_delay.clamp(0, 1000).to_string(), "0");
    put("topbaredge", bit(b.top_edge_act), "1");
    put("bariconsize", b.icon_size.clamp(70, 150).to_string(), "100");
    put("segspace", b.spread.0.to_string(), "8");
    put("barspace", b.spread.1.to_string(), "0");
    put("barlen", b.len.to_string(), "0");
    put("baralign", b.align.to_string(), "0");
    put("barpos", b.edge.to_string(), "0");
    put("barcorners", b.round.to_string(), &bar_plan::ROUND.to_string());
    put("bar2", b.second.to_string(), "0");
    put("iconsleft", bit(b.icons_left), "0");
    put("barzoom", b.zoom.clamp(0, 2).to_string(), "1");
    put("barzoom_max", b.zoom_max.clamp(110, 200).to_string(), "160");
    put("barzoom_radius", b.zoom_radius.clamp(15, 40).to_string(), "26");
    put("barzoom_curve", b.zoom_curve.clamp(0, 2).to_string(), "0");
    put("barzoom_speed", b.zoom_speed.clamp(50, 200).to_string(), "100");
    put("barzoom_lift", b.zoom_lift.clamp(0, 24).to_string(), "10");
    put("barzoom_neighbor", b.zoom_neighbor.clamp(20, 100).to_string(), "100");
    put("barzoom_len", b.zoom_len.clamp(0, 1).to_string(), "1");
    put("barzoom_sens", b.zoom_sens.clamp(50, 150).to_string(), "100");
}

fn bar_part_of(it: &Item) -> Option<Part> {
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
        super::state::IT_PRINTER => Part::Printer,
        super::state::IT_KBD => Part::Keyboard,
        IT_BELL => Part::Bell,
        IT_TCLOCK => Part::Clock,
        IT_DESKTOP => Part::Desktop,
        super::state::IT_TITLE => Part::Title,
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
fn bar_x_rect(it: &Item, w: f32) -> D2D_RECT_F {
    if side_of(it.pill) != 0 {
        return rf(w - sf(19.0), it.x, w, it.x + sf(15.0).min(it.w));
    }
    let r = it.x + it.w;
    rf((r - sf(15.0)).max(it.x), 0.0, r, sf(17.0))
}

/// Frames around the parts, and the x of the one under the mouse.
pub fn bar_edit_overlay(pi: i32, fw: f32, fh: f32) {
    let pal = *PALETTE.borrow();
    let held = BAR_DRAG.borrow().as_ref().and_then(|d| d.at);
    let hot = HOT.get();
    let items: Vec<Item> = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).copied().collect();
    let Some(rt) = RT.borrow().clone() else { return };
    let Some(br) = BR.borrow().clone() else { return };
    for (n, it) in items.iter().enumerate().filter(|(_, i)| i.pill == pi) {
        let Some(part) = bar_part_of(it) else { continue };
        let mine = held.is_some() && bar_place_of(it) == held;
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

fn bar_note(t: &str) {
    *GAL_NOTE.borrow_mut() = t.into();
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
    let cap_h = if stage_on() { stage_wnd() } else { WG_GALLERY_HWND.get() };
    // SAFETY: our own window on this thread.
    unsafe { SetCapture(cap_h) };
    BAR_DOWN.set((at as i32, c));
    true
}

/// Take the part at this place off the taskbar.
fn bar_remove(at: usize) {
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

/// Add a part, or take it off when it is there already.
pub(crate) fn bar_card_click(p: Part) {
    let mut b = bar_setup();
    if !p.spacer() && b.on & p.bit() != 0 {
        if let Some(at) = b.order.iter().position(|o| *o == p) {
            bar_remove(at);
        }
        return;
    }
    if p.spacer() {
        if !bar_plan::room_for_spacer(&b.order) {
            return bar_note("There are enough spaces and lines already");
        }
        // Right after the apps: the place where one is missed most often.
        let at = b.order.iter().position(|o| *o == Part::Apps).map_or(0, |a| a + 1);
        b.order.insert(at, p);
    }
    b.on |= p.bit();
    let was = bar_setup();
    wg_remember();
    bar_use(&b);
    if !bar_fits() {
        bar_use(&was);
        return bar_note("No room left on the taskbar");
    }
    bar_note(match p {
        Part::Battery if !HAS_BAT.get() => "Added. It appears when the PC has a battery",
        Part::Usb if USB_COUNT.get() <= 0 => "Added. It appears when a USB drive is connected",
        Part::Printer => "Added. It appears while something is printed",
        Part::Keyboard if !super::hooks::kbd_shown() => "Added. It appears when there is more than one keyboard language",
        Part::Music | Part::Event => "Added. It is hidden while there is nothing to show",
        _ => "Added. Drag it on the taskbar to move it",
    });
}

pub(crate) fn bar_drag_begin(part: Part, own: Option<usize>) {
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
    *BAR_DRAG.borrow_mut() = Some(BarDrag { part, was, base, own: own.is_some(), at: own, full: false });
    HOT.set(-1);
    bar_drag_to();
}

/// Middle of every other part on the first or second taskbar, with its place in the order without the dragged one, from
/// left to right.
fn bar_shown(at: Option<usize>, second: bool, upper: Option<bool>) -> Vec<(f32, usize)> {
    let main = if second { P_SECOND } else { 0 };
    let mon = super::monitors::target_monitor().monitor;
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
    out.sort_by_key(|o| o.1);
    // Places as they are without the dragged part.
    out.into_iter().map(|(m, p)| (m, if at.is_some_and(|a| p > a) { p - 1 } else { p })).collect()
}

/// Which taskbar the mouse is on or close to: `Some(true)` = the second one.
fn bar_under(c: POINT) -> Option<bool> {
    if over_shelf() {
        return None;
    }
    let near = s(BAR_NEAR);
    let mon = super::monitors::target_monitor().monitor;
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
    let (part, at, base, on, own, was_full) = match BAR_DRAG.borrow().as_ref() {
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
        let shown = bar_shown(at, second, upper);
        let n = bar_plan::landing(&shown, along(if second { P_SECOND } else { 0 }, c.x, c.y) as f32);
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
    if let Some(d) = BAR_DRAG.borrow_mut().as_mut() {
        d.at = if full { None } else { to };
        d.full = full;
    }
    gallery_repaint();
}

/// What the shelf says while a part is held.
pub(crate) fn bar_drag_note() -> Option<&'static str> {
    BAR_DRAG.borrow().as_ref().map(|d| match (d.at, d.own, d.full) {
        (_, _, true) => "No room left on the taskbar",
        (Some(_), ..) => "Let go to keep it here",
        (None, true, _) => "Let go to take it off the taskbar",
        (None, false, _) => "Drag it onto the taskbar",
    })
}

/// The shelf got a mouse move. True = it belonged to the taskbar.
pub(crate) fn bar_edit_move() -> bool {
    if BAR_DRAG.borrow().is_some() {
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
pub(crate) fn bar_edit_up(dropped: bool) -> bool {
    let pressed = BAR_DOWN.replace((-1, POINT { x: 0, y: 0 })).0 >= 0;
    let Some(d) = BAR_DRAG.borrow_mut().take() else {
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
        HISTORY.borrow_mut().forget();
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
        let owner = WG_GALLERY_HWND.get();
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

// ---------------------------------------------------------------- the shelf

/// Parts on the shelf that fit what is typed.
pub(crate) fn bar_cards() -> Vec<Part> {
    const ALL: [Part; 22] = [
        Part::Title, Part::Gap, Part::Line, Part::Music, Part::Event, Part::Timer, Part::Speed, Part::Stat, Part::Weather, Part::Bin, Part::Desktop, Part::Search, Part::Tasks,
        Part::Hidden, Part::Net, Part::Sound, Part::Battery, Part::Usb, Part::Printer, Part::Keyboard, Part::Bell, Part::Clock,
    ];
    let find = GAL_FIND.borrow().trim().to_lowercase();
    ALL.into_iter()
        .filter(|p| *p != Part::Title || MODE.get() == MODE_SPLIT)
        .filter(|p| {
            let t = p.info().title;
            find.is_empty() || t.to_lowercase().contains(&find) || crate::lang::tr(t).to_lowercase().contains(&find)
        })
        .collect()
}

/// The panel with size and shape, the cards, and how far the row can be scrolled.
pub(crate) fn bar_shelf_layout(fw: f32) -> (Option<D2D_RECT_F>, Vec<D2D_RECT_F>, f32) {
    let v = gallery_view(fw);
    let (x0, top) = (v.left - GAL_POS.get().0, v.top + sf(8.0));
    let mut x = x0;
    // Somebody who searches wants the parts.
    let panel = GAL_FIND.borrow().is_empty().then(|| rf(x, top, x + sf(BAR_PANEL), top + sf(126.0)));
    if panel.is_some() {
        x += sf(BAR_PANEL + SH_GAP);
    }
    let rects: Vec<D2D_RECT_F> = bar_cards()
        .iter()
        .map(|_| {
            let r = rf(x, top, x + sf(BAR_CARD), top + sf(SH_ART));
            x += sf(BAR_CARD + SH_GAP);
            r
        })
        .collect();
    let all = x - sf(SH_GAP) - x0;
    (panel, rects, (all - (v.right - v.left)).max(0.0))
}

/// Rows of the panel: name and value. The value is empty when it makes no difference in this style.
fn bar_rows() -> [(&'static str, String); BAR_ROWS] {
    let b = bar_setup();
    let classic = b.mode == MODE_CLASSIC;
    let own = |n: i32| crate::lang::keep(&format!("{n}%")).to_string();
    [
        ("Style", ["Segmented", "Dock", "Classic", "Top bar and dock"][b.mode.clamp(0, 3) as usize].into()),
        ("Edge", if b.mode == MODE_SPLIT { String::new() } else { ["Bottom", "Top", "Left", "Right"][b.edge.clamp(0, 3) as usize].into() }),
        ("Side", match (if classic { b.icons_left as i32 } else { b.align }, bar_side() != 0) {
            (1, false) => "Left",
            (1, true) => "Top",
            (2, false) => "Right",
            (2, true) => "Bottom",
            _ => "Middle",
        }
        .into()),
        ("Thickness", own(b.size)),
        ("Length", if classic { String::new() } else if b.len == 0 { "As needed".into() } else { own(b.len) }),
        ("Second taskbar", match second_edge() {
            Some(e) => ["Bottom", "Top", "Left", "Right"][e.clamp(0, 3) as usize],
            None => "Off",
        }
        .into()),
        ("Corners", if classic { String::new() } else if b.round == 0 { "Square".into() } else { own(b.round) }),
        ("Hide", ["Never", "Always", "When covered"][b.hide.clamp(0, 2) as usize].into()),
        ("Magnification", ["Off", "Subtle", "macOS Wave"][b.zoom.clamp(0, 2) as usize].into()),
        // The last place: what matters most in this style.
        match b.mode {
            MODE_SPLIT => ("Top bar", own(b.top)),
            MODE_SEGMENTED => ("Between groups", crate::lang::keep(&b.spread.0.to_string()).to_string()),
            _ => ("Space", crate::lang::keep(&b.spread.1.to_string()).to_string()),
        },
    ]
}

/// What the thing under the mouse does, in place of the general hint.
fn bar_help(hov: i32) -> Option<&'static str> {
    if (T_BAR_STEP..T_BAR_END).contains(&hov) {
        return [
            "The shape: groups, a dock, a full bar, or a bar above and a dock below",
            "Which edge of the screen the taskbar is on",
            "Where the taskbar or its icons stand along the edge",
            "Thicker also makes the icons larger",
            "How much of the edge the taskbar fills",
            "One more taskbar on another edge, for the things you drag there",
            "From square to fully round",
            "It comes back when the mouse touches the edge",
            "Height of the bar at the top",
        ]
        .get((hov - T_BAR_STEP) as usize / 2)
        .copied();
    }
    let p = *bar_cards().get(usize::try_from(hov).ok()?)?;
    Some(if p.spacer() {
        "Click to add one, or drag it between two things"
    } else if bar_setup().on & p.bit() != 0 {
        "It is on the taskbar. Click to take it off"
    } else {
        "Click to add it, or drag it where you want it"
    })
}

/// Row `i` of the panel: the whole row, and its two arrows.
fn bar_row_rect(panel: &D2D_RECT_F, i: usize) -> (D2D_RECT_F, [D2D_RECT_F; 2]) {
    let wide = (panel.right - panel.left) / BAR_ROWS.div_ceil(3) as f32;
    let l = panel.left + (i / 3) as f32 * wide + sf(14.0);
    let r = l + wide - sf(28.0);
    let t = panel.top + sf(9.0) + (i % 3) as f32 * sf(36.0);
    let (b, w) = (t + sf(32.0), sf(26.0));
    let x = l + (r - l) * 0.40;
    (rf(l, t, r, b), [rf(x, t + sf(3.0), x + w, b - sf(3.0)), rf(r - w, t + sf(3.0), r, b - sf(3.0))])
}

fn bar_shelf_hit(fw: f32, x: i32, y: i32) -> i32 {
    let (panel, cards, _) = bar_shelf_layout(fw);
    if let Some(p) = panel.filter(|p| in_rf(p, x, y)) {
        for i in 0..BAR_ROWS {
            if let Some(k) = bar_row_rect(&p, i).1.iter().position(|r| in_rf(r, x, y)) {
                return T_BAR_STEP + (i * 2 + k) as i32;
            }
        }
        return -1;
    }
    cards.iter().position(|r| in_rf(&rf(r.left, r.top, r.right, r.bottom + sf(40.0)), x, y)).map_or(-1, |i| i as i32)
}

/// One of the arrows was clicked.
fn bar_step(hit: i32) {
    let was = bar_setup();
    let mut b = was.clone();
    let d = if (hit - T_BAR_STEP) % 2 == 0 { -1 } else { 1 };
    match (hit - T_BAR_STEP) / 2 {
        0 => b.mode = (b.mode + d).rem_euclid(4),
        // Around the screen: bottom, left, top, right.
        1 if b.mode != MODE_SPLIT => {
            const ROUND: [i32; 4] = [0, 2, 1, 3];
            let at = ROUND.iter().position(|e| *e == b.edge).unwrap_or(0) as i32;
            b.edge = ROUND[(at + d).rem_euclid(4) as usize];
        }
        2 if b.mode == MODE_CLASSIC => b.icons_left = !b.icons_left,
        // On the screen from left to right: left, middle, right.
        2 => b.align = [1, 0, 2][([1, 0, 2][b.align.clamp(0, 2) as usize] + d).clamp(0, 2) as usize],
        3 => b.size = (b.size + d * 10).clamp(bar_plan::SIZES.0, bar_plan::SIZES.1),
        // From "as needed" straight to a length that is longer than most taskbars.
        4 if b.mode != MODE_CLASSIC => {
            b.len = match (b.len, d) {
                (0, 1) => 50,
                (50, -1) | (0, _) => 0,
                (n, _) => (n + d * 10).clamp(50, 100),
            }
        }
        5 => {
            // Off, then every edge the first taskbar leaves free. `bar2` counts top, left, right, bottom.
            let taken: &[i32] = if b.mode == MODE_SPLIT { &[4, 1] } else { &[[4, 1, 2, 3][b.edge.clamp(0, 3) as usize]] };
            let free: Vec<i32> = [0, 1, 2, 4, 3].into_iter().filter(|e| !taken.contains(e)).collect();
            let now = second_edge().map_or(0, |e| [4, 1, 2, 3][e.clamp(0, 3) as usize]);
            let at = free.iter().position(|e| *e == now).unwrap_or(0) as i32;
            b.second = free[(at + d).rem_euclid(free.len() as i32) as usize];
        }
        6 if b.mode != MODE_CLASSIC => b.round = ((b.round + d * 10).div_euclid(10) * 10).clamp(0, 100),
        7 => b.hide = (b.hide + d).rem_euclid(3),
        8 => b.zoom = (b.zoom + d).rem_euclid(3),
        9 if b.mode == MODE_SEGMENTED => b.spread.0 = (b.spread.0 + d * 4).clamp(0, bar_plan::SPACES.0),
        9 if b.mode != MODE_SPLIT => b.spread.1 = (b.spread.1 + d * 2).clamp(0, bar_plan::SPACES.1),
        9 if b.mode == MODE_SPLIT => b.top = (b.top + d * 10).clamp(bar_plan::SIZES.0, bar_plan::SIZES.1),
        _ => return,
    }
    if b == was {
        return;
    }
    wg_remember();
    bar_use(&b);
    // Thicker also means wider, and a screen is less high than wide.
    if b.second != was.second && b.second != 0 && !bar_on_second(&b.order) {
        return bar_note("Drag something onto it. Empty it is not shown later");
    }
    if (b.size > was.size || b.spread > was.spread || b.edge >= 2 && b.edge != was.edge) && !bar_fits() {
        bar_use(&was);
        HISTORY.borrow_mut().forget();
        return bar_note("No room left on the taskbar");
    }
    bar_note("");
}

fn bar_on_second(order: &[Part]) -> bool {
    order.iter().skip_while(|p| **p != Part::Second).any(|p| *p != Part::Second && !p.spacer() && bar_on(*p))
}

pub(crate) fn bar_reset() {
    let mut b = bar_setup();
    b.order = bar_plan::default_order();
    b.on = bar_plan::PARTS.iter().filter(|i| i.on).fold(0, |a, i| a | i.part.bit());
    (b.size, b.len, b.align, b.icons_left, b.second, b.round, b.top, b.hide, b.zoom) = (100, 0, 0, false, 0, bar_plan::ROUND, 100, 0, 1);
    b.hide_delay = 500;
    b.show_delay = 0;
    b.edge_act = true;
    b.top_hide = 0;
    b.top_hide_delay = 500;
    b.top_show_delay = 0;
    b.top_edge_act = true;
    b.icon_size = 100;
    b.zoom_max = 160;
    b.zoom_radius = 26;
    b.zoom_curve = 0;
    b.zoom_speed = 100;
    b.zoom_lift = 10;
    b.zoom_neighbor = 100;
    b.zoom_len = 1;
    b.zoom_sens = 100;
    if b == bar_setup() {
        return;
    }
    wg_remember();
    bar_use(&b);
    bar_note("The taskbar is as it was at first. Undo brings yours back");
}

/// A small screen that shows what the choice in row `i` does.
fn bar_sketch(x: f32, y: f32, i: usize, pal: &Palette) {
    let b = bar_setup();
    let (w, h, bar) = (sf(38.0), sf(24.0), sf(4.0));
    let box_ = |l: f32, t: f32, r: f32, bt: f32, c: D2D1_COLOR_F, a: f32| fill_rr(x + l, y + t, x + r, y + bt, sf(1.5), c, a);
    box_(0.0, 0.0, w, h, pal.chip_hover, 1.0);
    let gap = if b.mode == MODE_CLASSIC { 0.0 } else { sf(2.0) };
    // A piece of taskbar at an edge, from `f` to `t` of its length.
    let at = |edge: i32, f: f32, t: f32, a: f32| match edge {
        1 => box_(w * f, gap, w * t, gap + bar, pal.accent, a),
        2 => box_(gap, h * f, gap + bar, h * t, pal.accent, a),
        3 => box_(w - gap - bar, h * f, w - gap, h * t, pal.accent, a),
        _ => box_(w * f, h - gap - bar, w * t, h - gap, pal.accent, a),
    };
    let (f, t) = match (b.mode, b.align) {
        (MODE_CLASSIC, _) => (0.0, 1.0),
        (_, 1) => (0.06, 0.6),
        (_, 2) => (0.4, 0.94),
        _ => (0.2, 0.8),
    };
    let split = b.mode == MODE_SPLIT;
    let edge = if split { 0 } else { b.edge };
    let main = |a: f32| {
        if split {
            box_(0.0, 0.0, w, bar * 0.8, pal.accent, a);
        }
        if b.mode == MODE_SEGMENTED && i == 0 {
            at(edge, 0.05, 0.25, a);
            at(edge, 0.32, 0.68, a);
            at(edge, 0.75, 0.95, a);
        } else {
            at(edge, f, t, a);
        }
    };
    match i {
        5 => {
            main(0.35);
            if let Some(e) = second_edge() {
                at(e, 0.25, 0.75, 1.0);
            }
        }
        7 => {
            // Never: it stays below the window. Always: only its shadow. Covered: a window lies where it would be.
            let low = if b.hide == 2 { h - sf(1.0) } else { h - gap - bar - sf(2.0) };
            box_(sf(7.0), sf(6.0), w - sf(7.0), low, pal.sub, 0.55);
            main(if b.hide == 0 { 1.0 } else { 0.25 });
            if b.hide != 0 {
                glyph(0xE70D, TF_GLYPH_SM.borrow().as_ref(), x + w / 2.0, y + h - sf(4.0), sf(5.0), pal.text, 1.0);
            }
        }
        _ => main(1.0),
    }
}

/// Picture of a part for its card.
fn bar_part_picture(p: Part, x: f32, w: f32, h: f32, pal: &Palette) {
    let (cx, cy) = ((x + w / 2.0).round(), (h / 2.0).round());
    let mark = |g: u16| glyph(g, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0);
    match p {
        Part::Gap => {
            fill_rr(cx - sf(16.0), cy - sf(11.0), cx + sf(16.0), cy + sf(11.0), sf(5.0), pal.accent_soft, 1.0);
        }
        Part::Line => fill_rr(cx, cy - sf(12.0), cx + 1.0, cy + sf(12.0), 0.0, pal.glyph, 0.8),
        Part::Search => mark(0xE721),
        Part::Tasks => draw_task_view(cx, cy, sf(19.0)),
        Part::Hidden => glyph(0xE70E, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(12.0), pal.glyph, 1.0),
        Part::Net => draw_net(cx, cy),
        Part::Sound => mark(0xE767),
        Part::Battery => mark(0xE83F),
        Part::Usb => mark(0xE88E),
        Part::Printer => mark(0xE749),
        Part::Keyboard => mark(0xE765),
        Part::Bell => mark(0xEA8F),
        Part::Clock => {
            text(&TIME.borrow(), TF_SS.borrow().as_ref(), x + sf(12.0), cy - sf(17.0), x + w, cy + sf(1.0), pal.text, 1.0);
            text(&DATE_SHORT.borrow(), TF_XS.borrow().as_ref(), x + sf(12.0), cy, x + w, cy + sf(17.0), pal.sub, 1.0);
        }
        _ => {
            if let Some((ty, pw)) = bar_part(p, false) {
                let pw = pw.min(w - sf(4.0));
                // Only a mark: it stands in the middle.
                let shift = if matches!(p, Part::Bin | Part::Desktop) { 0.0 } else { sf(2.0) };
                bar_widget_draw(ty, x + (w - pw) / 2.0 - shift, pw, h);
            }
        }
    }
}

/// The section "Taskbar" of the shelf.
fn bar_shelf_draw(rt: &ID2D1DCRenderTarget, fw: f32, hov: i32, pal: &Palette) {
    let t = |s: &str, dip: f32, wt: i32, al: Al, r: D2D_RECT_F, c: D2D1_COLOR_F| {
        text(s, wf(dip, wt, al).as_ref(), r.left, r.top, r.right, r.bottom, c, 1.0);
    };
    let (panel, rects, _) = bar_shelf_layout(fw);
    let v = gallery_view(fw);
    let card = if LIGHT.get() { rgba(255, 255, 255, 1.0) } else { rgba(40, 42, 50, 1.0) };
    if let Some(p) = panel.filter(|p| p.right > v.left) {
        fill_rr(p.left, p.top, p.right, p.bottom, sf(14.0), card, 1.0);
        for (i, (name, value)) in bar_rows().iter().enumerate() {
            let (row, arrows) = bar_row_rect(&p, i);
            let off = value.is_empty();
            t(name, 12.0, REG, Al::L, rf(row.left, row.top, arrows[0].left - sf(4.0), row.bottom), fade(pal.text, if off { 0.4 } else { 1.0 }));
            for (k, a) in arrows.iter().enumerate() {
                let hot = hov == T_BAR_STEP + (i * 2 + k) as i32 && !off;
                fill_rr(a.left, a.top, a.right, a.bottom, sf(7.0), if hot { pal.chip_hover } else { pal.chip }, if off { 0.4 } else { 1.0 });
                // Numbers get less and more, words get the one before and after.
                let g = match (matches!(i, 3 | 4 | 6 | 8), k) { (true, 0) => 0xE738u16, (true, _) => 0xE710, (false, 0) => 0xE76B, _ => 0xE76C };
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), (a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0, sf(7.0), fade(pal.text, if off { 0.35 } else { 1.0 }), 1.0);
            }
            let mut mid = rf(arrows[0].right + sf(2.0), row.top, arrows[1].left - sf(2.0), row.bottom);
            if matches!(i, 0 | 1 | 2 | 5 | 7) && !off {
                bar_sketch(mid.left + sf(5.0), (row.top + row.bottom) / 2.0 - sf(12.0), i, pal);
                mid.left += sf(44.0);
            }
            t(if off { "\u{2013}" } else { value }, 11.5, SEMI, Al::C, mid, if off { fade(pal.text, 0.4) } else { pal.text });
        }
    }
    let on = bar_setup().on;
    let id = windows_numerics::Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    let dragging = BAR_DRAG.borrow().is_some();
    for (i, (p, r)) in bar_cards().into_iter().zip(&rects).enumerate() {
        if r.right < v.left - sf(8.0) || r.left > v.right + sf(8.0) {
            continue;
        }
        let there = !p.spacer() && on & p.bit() != 0;
        let hot = hov == i as i32 && !dragging;
        fill_rr(r.left, r.top, r.right, r.bottom, sf(14.0), card, 1.0);
        if let Some(br) = BR.borrow().as_ref() {
            let (line, th) = if there { (pal.accent, sf(2.0)) } else { (if hot { pal.accent_line } else { pal.line }, 1.0) };
            set_color(line, 1.0);
            let q = th / 2.0;
            unsafe { rt.DrawRoundedRectangle(&wg_rrect(r.left + q, r.top + q, r.right - q, r.bottom - q, sf(14.0) - q), br, th, None::<&ID2D1StrokeStyle>) };
        }
        unsafe { rt.SetTransform(&windows_numerics::Matrix3x2 { M32: r.top, ..id }) };
        bar_part_picture(p, r.left, r.right - r.left, r.bottom - r.top, pal);
        unsafe { rt.SetTransform(&id) };
        if there || hot {
            let (bx, by) = (r.right - sf(5.0), r.top + sf(5.0));
            let (g, fill) = match (there, hot) {
                (true, true) => (0xE711u16, col(ORANGE)),
                (true, false) => (0xE73E, pal.accent),
                _ => (0xE710, col(GREEN)),
            };
            disc(bx, by, sf(10.0), fill);
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), bx, by, sf(7.0), if there && !hot { on_accent(fill) } else { col(0xFFFFFF) }, 1.0);
        }
        t(p.info().title, 11.0, SEMI, Al::C, rf(r.left - sf(6.0), r.bottom + sf(5.0), r.right + sf(6.0), r.bottom + sf(22.0)), pal.text);
    }
}

/// An empty second taskbar is only there while arranging: the room for it comes and goes with edit mode.
fn bar_room() {
    if bar_here() && BAR2.get() != 0 {
        app_bar_set_pos();
    }
}

/// Edit mode with the taskbar in front (taskbar menu, Settings).
pub fn wg_edit_taskbar() {
    if !wg_is_edit_mode() {
        WG_EDIT_MODE.set(true);
        bar_room();
        wg_shelf_show(true);
        super::hooks::relayout(); // parts with nothing to show appear, so they can be moved
    }
    shelf_section(SEC_BAR);
    invalidate_pills(true, true);
}
