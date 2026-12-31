//! Where everything on the taskbar goes: sizes and positions along the edge.

use std::cell::Cell;
use windows::Win32::Foundation::RECT;
use aether_shell_rt::bar::{
    G_COUNT, G_LEFT, G_MIDDLE, G_NOTE, G_TITLE, G_TRAY, HOT, ITEMS, IT_CLOCK, IT_MEDIA_MAIN, IT_SPEED, IT_STAT, IT_WEATHER, MARGIN_B, MODE_CLASSIC, MODE_SEGMENTED,
    NBOTTOM, NITEMS, PILLS, P_CLOCK, P_MEDIA, items_ensure, pills_ensure,
};
use aether_shell_rt::clock::{DATE, TIME, TZ};
use aether_shell_rt::drawing::{TF_B, TF_HUGE, TF_TZ, measure_text};
use aether_shell_rt::prefs::{MODE, look, look_on};
use aether_shell_rt::session::QUITTING;
use aether_shell_rt::widgets::widgets_place;
use aether_shell_rt::win::{s, sf};
use crate::bar_fields::Look;
use crate::features::bar_place::split;
use crate::features::dock::state::{DRAG_CAND, DRAG_ITEM, DRAG_ON, PILL_PAD};
use crate::sync::SyncCell;

/// Number of separators placed by `place_bottom`.
pub static NSEP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// X of the dock's separators, within the dock pill.
pub static SEP_X: SyncCell<Cell<[f32; G_COUNT as usize]>> =
    SyncCell::new(Cell::new([0.0; G_COUNT as usize]));

/// Chosen length of a floating taskbar in pixels (0 = as long as what is on it).
fn wanted_len(sw: i32) -> i32 {
    (sw * aether_shell_rt::prefs::BAR_LEN.get() / 100).min(sw - 2 * s(MARGIN_B as f32))
}

/// Left edge of a floating taskbar of width `w`: in the middle, or at the chosen side.
fn side_x(mx: i32, sw: i32, w: i32) -> i32 {
    let m = s(MARGIN_B as f32);
    let x = match aether_shell_rt::prefs::BAR_ALIGN.get() {
        1 => mx + m,
        2 => mx + sw - m - w,
        _ => mx + (sw - w) / 2,
    };
    x.max(mx + m)
}

/// The dock's separator comes before the Left and Tray groups.
fn dock_sep_before(g: i32) -> bool {
    g == G_TRAY || g == G_LEFT || g == aether_shell_rt::bar::G_RUN
}

/// Places the items of group `g` in pill `pill`, one after the other from `start`. Gives the final X.
fn place_group(g: i32, pill: i32, start: f32) -> f32 {
    let n = NITEMS.get().max(0) as usize;
    let mut items = ITEMS.borrow_mut();
    let mut ix = start;
    for it in items.iter_mut().take(n) {
        if it.group == g {
            it.pill = pill;
            it.x = ix;
            ix += it.w;
        }
    }
    ix
}

/// Works out the pills and item positions of the taskbar: Classic (one full bar), Segmented (one pill per group), or
/// Dock (one capsule with separators). Fills `NSEP` and `SEP_X`.
fn place_bottom() {
    let mon = crate::shell::monitors::target_monitor().monitor;
    let side = crate::features::bar_place::bar_side();
    // A dock at the side begins below the upper bar.
    let above = if split() { crate::features::bar_place::main_reserved()[1] } else { 0 };
    if side == 0 {
        place_bar(mon, crate::features::bar_place::bar_on_top() && !split());
    } else {
        // Standing is lying on a screen that is turned: the left side is its top.
        place_bar(RECT { left: mon.top + above, top: mon.left, right: mon.bottom, bottom: mon.right }, side == 1);
        for p in PILLS.borrow_mut().iter_mut().take(NBOTTOM as usize).filter(|p| p.want) {
            (p.x, p.y, p.w, p.ht) = (p.y, p.x, p.ht, p.w);
        }
    }
    if split() {
        place_upper(mon);
    }
    place_second(mon);
}

/// The upper bar of "Top bar and dock": the app in front on the left, the tray and the clock on the right. Start, search,
/// and task view stay with the apps in the dock.
fn place_upper(mon: RECT) {
    let gap = crate::features::bar_place::top_gap();
    let w = (mon.right - mon.left).max(320) - 2 * gap;
    {
        let mut pills = PILLS.borrow_mut();
        let p = &mut pills[2];
        (p.x, p.y, p.w, p.ht, p.want) = (mon.left + gap, mon.top + gap, w, crate::features::bar_place::slim_h(), true);
    }
    let pad = if crate::features::bar_place::top_groups() { sf(2.0) } else { sf(8.0) };
    let mut left = place_group(G_TITLE, 2, pad);
    let n = NITEMS.get().max(0) as usize;
    if crate::features::bar_place::top_groups() && look_on(Look::StartTop) {
        // Start has a plate of its own.
        let apart = sf(10.0);
        ITEMS.borrow_mut().iter_mut().take(n).filter(|i| i.group == G_TITLE && i.ty != aether_shell_rt::bar::IT_START).for_each(|i| i.x += apart);
        left += apart;
    }
    let middle = group_len(G_MIDDLE);
    // On a narrow screen what only informs stays away until there is room again, or it would lie below the notch.
    let notch = aether_shell_rt::prefs::NOTCH_ON.get() && aether_shell_rt::notch::in_bar();
    let notch_left = look(Look::ClockMiddle) == 2;
    let taken = match (middle > 0.0, notch) {
        (true, true) if !notch_left => middle / 2.0 + sf(aether_shell_rt::notch::BESIDE_CLOCK),
        (true, _) => middle / 2.0,
        (false, true) => sf(110.0),
        (false, false) => w as f32 / -2.0,
    };
    let room = w as f32 / 2.0 - taken - sf(8.0);
    if middle > 0.0 {
        let from = ((w as f32 - middle) / 2.0).round();
        place_group(G_MIDDLE, 2, from);
        if left > from - if notch && notch_left { sf(aether_shell_rt::notch::BESIDE_CLOCK) } else { 0.0 } {
            let title = |i: &&mut aether_shell_rt::bar::Item| i.ty == aether_shell_rt::bar::IT_TITLE;
            ITEMS.borrow_mut().iter_mut().take(n).filter(title).for_each(|it| (it.group, it.pill) = (-1, -1));
        }
    }
    let mut items = ITEMS.borrow_mut();
    let mut tray: f32 = items.iter().take(n).filter(|i| i.group == G_TRAY).map(|i| i.w).sum();
    for ty in [IT_SPEED, IT_STAT, IT_WEATHER] {
        if tray <= room {
            break;
        }
        for it in items.iter_mut().take(n).filter(|i| i.group == G_TRAY && i.ty == ty) {
            (it.group, it.pill) = (-1, -1);
            tray -= it.w;
        }
    }
    drop(items);
    place_group(G_TRAY, 2, w as f32 - pad - tray);
}

/// How long the items of group `g` are together.
fn group_len(g: i32) -> f32 {
    ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).filter(|i| i.group == g).map(|i| i.w).sum()
}

/// The second taskbar: a capsule in the middle of its edge, as long as what is on it.
fn place_second(mon: RECT) {
    let Some(edge) = crate::features::bar_place::second_edge() else { return };
    let pad = sf(8.0);
    let end = place_group(aether_shell_rt::bar::G_SECOND, aether_shell_rt::bar::P_SECOND, pad);
    let (h, m) = (crate::features::bar_place::second_h(), s(MARGIN_B as f32));
    let off = s((look(Look::Dist) * 2 / 3) as f32); // from its edge
    let room = if edge >= 2 { mon.bottom - mon.top } else { mon.right - mon.left } - 2 * m;
    let mut end = end;
    if end + pad > room as f32 {
        // A smaller screen or a long title: what is at the end stays away until there is room again.
        end = pad;
        let n = NITEMS.get().max(0) as usize;
        for it in ITEMS.borrow_mut().iter_mut().take(n).filter(|i| i.group == aether_shell_rt::bar::G_SECOND) {
            if it.x + it.w + pad > room as f32 {
                it.pill = -1;
            } else {
                end = it.x + it.w;
            }
        }
    }
    // Empty it is only seen while it is arranged, and then there has to be something to drop things on.
    let len = if end > pad { (end + pad).ceil() as i32 } else { s(170.0) }.min(room);
    let mut pills = PILLS.borrow_mut();
    let p = &mut pills[aether_shell_rt::bar::P_SECOND as usize];
    (p.w, p.ht) = if edge >= 2 { (h, len) } else { (len, h) };
    p.x = match edge {
        2 => mon.left + off,
        3 => mon.right - off - h,
        _ => mon.left + (mon.right - mon.left - len) / 2,
    };
    p.y = match edge {
        0 => mon.bottom - off - h,
        1 => mon.top + off,
        _ => mon.top + (mon.bottom - mon.top - len) / 2,
    };
    p.want = true;
}

/// Places a taskbar that lies at the bottom or, with `up`, at the top of `mon`.
fn place_bar(mon: RECT, up: bool) {
    items_ensure();
    pills_ensure();
    {
        let mut pills = PILLS.borrow_mut();
        for p in pills.iter_mut().take(NBOTTOM as usize) {
            p.want = false;
        }
    }
    NSEP.set(0);
    let mx = mon.left;
    let sw = (mon.right - mon.left).max(320);
    let my_bot = mon.bottom;
    let mode = MODE.get();
    let h = crate::features::bar_place::bar_h();
    let split = split();
    let margin = crate::features::bar_place::bar_margin();
    let y = if up { mon.top + margin } else { my_bot - margin - h };
    let pad = sf(if crate::features::bar_place::dock_look() { 10.0 } else { PILL_PAD as f32 });
    let gc = G_COUNT as usize;
    // Lines, edges, and gaps between the groups take a little more.
    // In "Top bar and dock" what stands after the apps is on the upper bar and takes nothing from them.
    let above = if split { group_len(G_TRAY) } else { -group_len(G_TITLE) };
    super::parts::squeeze_apps(sw as f32 - 2.0 * margin as f32 - sf(86.0) + above);
    let mut gw = [0.0f32; G_COUNT as usize];
    let mut has = [false; G_COUNT as usize];
    {
        let nitems = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        for it in items.iter().take(nitems) {
            if it.group >= 0 && (it.group as usize) < gc {
                gw[it.group as usize] += it.w;
                has[it.group as usize] = true;
            }
        }
    }
    let ng = has.iter().filter(|&&b| b).count();
    if ng == 0 {
        return;
    }
    if mode == MODE_CLASSIC {
        // full bar at the edge: groups in the middle, tray on the right
        {
            let mut pills = PILLS.borrow_mut();
            let p0 = &mut pills[0];
            p0.x = mx;
            p0.y = if up { mon.top } else { my_bot - h };
            p0.w = sw;
            p0.ht = h;
            p0.want = true;
        }
        let gapc = sf(8.0);
        let left = place_group(G_TITLE, 0, pad);
        let left = if left > pad { left + gapc } else { pad };
        let mut block = 0.0f32;
        let mut nb = 0usize;
        for g in 0..G_TRAY as usize {
            if has[g] {
                block += gw[g];
                nb += 1;
            }
        }
        if nb > 1 {
            block += gapc * (nb - 1) as f32;
        }
        // In the middle, unless the tray needs that place.
        let free = sw as f32 - pad - gw[G_TRAY as usize] - gapc - block;
        let mut ix = if aether_shell_rt::prefs::ICONS_LEFT.get() { left } else { ((sw as f32 - block) / 2.0).floor().min(free).max(left) };
        let mut k = 0usize;
        for g in 0..G_TRAY as usize {
            if !has[g] {
                continue;
            }
            if k > 0 {
                ix += gapc;
            }
            k += 1;
            ix = place_group(g as i32, 0, ix);
        }
        let tx = sw as f32 - pad - gw[G_TRAY as usize];
        place_group(G_TRAY, 0, tx);
        return;
    }
    if mode == MODE_SEGMENTED {
        // Centered 3-Island Floating Segmented Dock:
        // Island 0 (Start · Search · Task View) + 8 DIP gap + Island 1 (Pinned | Running Apps) + 8 DIP gap + Island 2 (Tray & Clock),
        // grouped tightly and centered horizontally as a cohesive dock.
        let seg_pad = sf(10.0);
        let sepw = sf(15.0);
        let seg_gap = sf(aether_shell_rt::prefs::SEG_SPACE.get() as f32).round() as i32;

        let left_w = if has[G_NOTE as usize] { (gw[G_NOTE as usize] + 2.0 * seg_pad).ceil() as i32 } else { 0 };
        let tray_w = if has[G_TRAY as usize] { (gw[G_TRAY as usize] + 2.0 * seg_pad).ceil() as i32 } else { 0 };

        let has_pinned = has[G_LEFT as usize];
        let has_run = has[aether_shell_rt::bar::G_RUN as usize];
        let mut center_inner = 0.0f32;
        if has_pinned {
            center_inner += gw[G_LEFT as usize];
        }
        if has_pinned && has_run {
            center_inner += sepw;
        }
        if has_run {
            center_inner += gw[aether_shell_rt::bar::G_RUN as usize];
        }
        let center_w = if center_inner > 0.0 { (center_inner + 2.0 * seg_pad).ceil() as i32 } else { 0 };

        let count = (left_w > 0) as i32 + (center_w > 0) as i32 + (tray_w > 0) as i32;
        let mut total_w = left_w + center_w + tray_w + seg_gap * (count - 1).max(0);
        // A longer taskbar puts the islands further apart.
        let mut seg_gap = seg_gap;
        if count > 1 {
            let more = (wanted_len(sw) - total_w).max(0) / (count - 1);
            seg_gap += more;
            total_w += more * (count - 1);
        }
        let mut cur_x = side_x(mx, sw, total_w);

        if left_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[0];
                pl.x = cur_x;
                pl.y = y;
                pl.w = left_w;
                pl.ht = h;
                pl.want = true;
            }
            place_group(G_NOTE, 0, seg_pad);
            cur_x += left_w + seg_gap;
        }

        let mut sep_x = SEP_X.get();
        let mut nsep = 0usize;
        if center_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[1];
                pl.x = cur_x;
                pl.y = y;
                pl.w = center_w;
                pl.ht = h;
                pl.want = true;
            }
            let mut ix = seg_pad;
            if has_pinned {
                ix = place_group(G_LEFT, 1, ix);
            }
            if has_pinned && has_run {
                sep_x[0] = ix + sepw * 0.5;
                nsep = 1;
                ix += sepw;
            }
            if has_run {
                let _ = place_group(aether_shell_rt::bar::G_RUN, 1, ix);
            }
            cur_x += center_w + seg_gap;
        }
        SEP_X.set(sep_x);
        NSEP.set(nsep as i32);

        if tray_w > 0 {
            {
                let mut pills = PILLS.borrow_mut();
                let pl = &mut pills[2];
                pl.x = cur_x;
                pl.y = y;
                pl.w = tray_w;
                pl.ht = h;
                pl.want = true;
            }
            place_group(G_TRAY, 2, seg_pad);
        }
        return;
    }
    if split {
        has[G_TRAY as usize] = false; // it stands on the upper bar
        if !has.contains(&true) {
            return;
        }
    }
    // Dock: one capsule; separators after the system buttons and before the tray
    let sepw = sf(17.0);
    let gapg = sf(2.0);
    let mut total = 2.0 * pad;
    let mut kk = 0usize;
    for g in 0..gc {
        if has[g] {
            total += gw[g];
            if kk > 0 {
                total += if dock_sep_before(g as i32) { sepw } else { gapg };
            }
            kk += 1;
        }
    }
    // A longer taskbar: the outer groups go to its ends and the apps stay between them.
    let long = (total.ceil() as i32).max(wanted_len(sw));
    let spare = ((long as f32 - total.ceil()) / 2.0).floor().max(0.0);
    let pw = long;
    {
        let mut pills = PILLS.borrow_mut();
        let p0 = &mut pills[0];
        p0.w = pw;
        p0.ht = h;
        p0.x = side_x(mx, sw, pw);
        p0.y = y;
        p0.want = true;
    }
    let mut ix = pad;
    let mut k = 0usize;
    let mut spread = false;
    let mut sep_x = SEP_X.get();
    let mut nsep = 0usize;
    for g in 0..gc {
        if !has[g] {
            continue;
        }
        let tray = g == G_TRAY as usize;
        // The apps begin with half of the free room, and the tray stands at the end.
        let apps_start = g != G_NOTE as usize && !tray && !spread;
        if k > 0 {
            if dock_sep_before(g as i32) {
                // The line stays with the group at the end it belongs to.
                let at = if tray { pw as f32 - pad - gw[g] - sepw } else { ix };
                if nsep < gc {
                    sep_x[nsep] = at + sepw / 2.0;
                    nsep += 1;
                }
                ix = at + sepw;
            } else {
                ix += gapg;
            }
        } else if tray {
            ix = pw as f32 - pad - gw[g];
        }
        if apps_start {
            ix += spare;
            spread = true;
        }
        k += 1;
        ix = place_group(g as i32, 0, ix);
    }
    SEP_X.set(sep_x);
    NSEP.set(nsep as i32);
}

/// The clock at the top left and media at the top right, then `widgets_place`. The loop also touches `IT_USB` (16 >
/// `IT_MEDIA_MAIN`).
fn place_top() {
    items_ensure();
    pills_ensure();
    let mon = crate::shell::monitors::target_monitor().monitor;
    let mx = mon.left;
    let my = mon.top + crate::features::bar_place::reserved().0;
    let sw = (mon.right - mon.left).max(640);
    let sh = (mon.bottom - mon.top).max(480);
    let m = s(22.0);
    {
        let mut pills = PILLS.borrow_mut();
        pills[P_CLOCK as usize].want = false;
        pills[P_MEDIA as usize].want = false;
    }
    let mut x = 0.0f32;
    let n = NITEMS.get().max(0) as usize;
    {
        let mut items = ITEMS.borrow_mut();
        for it in items.iter_mut().take(n) {
            if it.ty == IT_CLOCK {
                let tz_s = TZ.borrow();
                let tz_w = if tz_s.is_empty() {
                    0.0
                } else {
                    sf(7.0) + measure_text(tz_s.as_str(), TF_TZ.borrow().as_ref())
                };
                let tw = measure_text(TIME.borrow().as_str(), TF_HUGE.borrow().as_ref()) + tz_w;
                let dw = measure_text(DATE.borrow().as_str(), TF_B.borrow().as_ref());
                let pw = (sf(22.0) + tw.max(dw) + sf(26.0)).ceil() as i32;
                let mut pills = PILLS.borrow_mut();
                let p = &mut pills[P_CLOCK as usize];
                p.w = pw;
                p.ht = s(86.0);
                p.x = mx + m;
                p.y = my + m;
                p.want = true;
                it.pill = P_CLOCK;
                it.x = 0.0;
                it.w = pw as f32;
            } else if it.ty == IT_MEDIA_MAIN {
                let mut pills = PILLS.borrow_mut();
                let p = &mut pills[P_MEDIA as usize];
                p.w = s(392.0);
                p.ht = s(84.0);
                p.x = sw - m - p.w;
                p.y = my + m;
                p.want = true;
                let ctl = sf(34.0) + sf(42.0) + sf(34.0) + sf(12.0);
                it.pill = P_MEDIA;
                it.x = 0.0;
                it.w = p.w as f32 - ctl;
                x = it.w;
            } else if it.ty > IT_MEDIA_MAIN && it.group < 0 {
                // Only the media buttons; items of the tray also have higher numbers.
                it.pill = P_MEDIA;
                it.x = x;
                x += it.w;
            }
        }
    }
    widgets_place(sw, sh);
}

fn apply_dock_mag_headroom() {
    let n = NITEMS.get().max(0) as usize;
    for pi in 0..NBOTTOM {
        let (ends, out) = crate::features::bar_place::dock_mag_pad(pi);
        if ends <= 0 && out <= 0 {
            continue;
        }
        {
            let mut pills = PILLS.borrow_mut();
            let p = &mut pills[pi as usize];
            if !p.want {
                continue;
            }
            let edge = crate::features::bar_place::edge_of(pi);
            if edge >= 2 {
                p.y -= ends;
                p.ht += ends * 2;
                p.w += out;
                p.x -= if edge == 3 { out } else { 0 };
            } else {
                p.x -= ends;
                p.w += ends * 2;
                p.ht += out;
                p.y -= if edge == 0 { out } else { 0 };
            }
        }
        for it in ITEMS.borrow_mut().iter_mut().take(n).filter(|it| it.pill == pi) {
            it.x += ends as f32;
        }
        let mut sep = SEP_X.get();
        for x in sep.iter_mut().take(NSEP.get().clamp(0, G_COUNT) as usize) {
            *x += ends as f32;
        }
        SEP_X.set(sep);
    }
}

/// Arranges items and pills again and puts them in place.
pub fn relayout() {
    if QUITTING.get() {
        return;
    }
    items_ensure();
    // Remember the hover states and the HOT item's type and program first, because NITEMS is reset.
    let hot = HOT.get();
    let n_old = NITEMS.get();
    let mut hot_type = -1;
    let mut hot_app = -1;
    let mut saved: Vec<(i32, i32, f32)> = Vec::new();
    {
        let items = ITEMS.borrow();
        if hot >= 0 && hot < n_old {
            hot_type = items[hot as usize].ty;
            hot_app = items[hot as usize].app;
        }
        for it in items.iter().take(n_old as usize) {
            if it.hov > 0.001 {
                saved.push((it.ty, it.app, it.hov));
            }
        }
    }
    NITEMS.set(0);
    super::parts::build_bottom();
    super::parts::build_top();
    place_bottom();
    apply_dock_mag_headroom();
    place_top();
    let n = NITEMS.get() as usize;
    {
        let mut items = ITEMS.borrow_mut();
        for it in items.iter_mut().take(n) {
            it.dx = it.x;
        }
    }
    DRAG_ON.set(false);
    DRAG_CAND.set(false);
    DRAG_ITEM.set(-1);
    HOT.set(-1);
    super::pills::PRESSED.set(-1);
    {
        let mut items = ITEMS.borrow_mut();
        for i in 0..n {
            let it = &mut items[i];
            for &(t, a, h) in &saved {
                if it.ty == t && it.app == a {
                    it.hov = h;
                }
            }
            if it.ty == hot_type && it.app == hot_app {
                HOT.set(i as i32);
            }
        }
    }
    super::pills::apply_pills(true);
}
