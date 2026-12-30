//! Icons that grow below the pointer.

use aether_shell_rt::bar::{ITEMS, Item};
use crate::features::dock::state::DOCK_HX;

/// The widget being pressed or dragged; -1 = none.
use aether_core::few::SortFew;
use aether_shell_rt::bar::{G_COUNT, NITEMS};
use aether_shell_rt::prefs::SMALL;
use aether_shell_rt::bar::{IT_APP, IT_SEARCH, IT_START, IT_TASKVIEW, NBOTTOM};
use aether_shell_rt::drawing::rf;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

/// The dock as it looks right now, grown under the pointer. For a dock that stands at the side `along` goes down.
pub struct MacDockLayout {
    /// The visible bar without the room around it.
    pub bar: D2D_RECT_F,
    /// Item, place and length along the dock, and how much it has grown.
    pub items: Vec<(i32, crate::dock_wave::Grown)>,
    pub sep: [f32; G_COUNT as usize],
}

/// Does this item grow with the wave? Those with a name beside the icon don't.
pub(crate) fn grows(it: &Item) -> bool {
    match it.ty {
        IT_APP => super::parts::app_label(it.app).is_none(),
        IT_SEARCH => !super::parts::search_field(),
        IT_START | IT_TASKVIEW => true,
        _ => false,
    }
}

pub fn compute_mac_dock_layout(pi: i32, fw: f32, fh: f32) -> Option<MacDockLayout> {
    use crate::dock_wave::{Cell, Grown, Spread};
    let (ends, out) = crate::features::bar_place::dock_mag_pad(pi);
    if ends <= 0 && out <= 0 {
        return None;
    }
    let (ends, out) = (ends as f32, out as f32);
    let edge = crate::features::bar_place::edge_of(pi);
    let long = if edge >= 2 { fh } else { fw };

    let n = NITEMS.get().max(0) as usize;
    let mut own: Vec<(i32, Item)> =
        ITEMS.borrow().iter().take(n).enumerate().filter(|(_, it)| it.pill == pi).map(|(i, it)| (i as i32, *it)).collect();
    own.sort_few_by(|a, b| a.1.dx.total_cmp(&b.1.dx));

    let gain = if crate::features::dock::state::DOCK_MAG_PILL.get() == pi { aether_shell_rt::bar::DOCK_MAG_GAIN.get().clamp(0.0, 1.0) } else { 0.0 };
    let at = crate::features::dock::state::DOCK_MAG_X.get();
    let mut sep = super::place::SEP_X.get();
    let mut ends_now = (ends, long - ends);
    let items: Vec<(i32, Grown)> = if aether_shell_rt::prefs::BAR_ZOOM.get() == 2 && gain > 0.002 && at >= 0.0 {
        let cells = own.iter().map(|(_, it)| Cell { at: it.dx, len: it.w, grows: grows(it) }).collect();
        let wave = crate::features::bar_place::dock_wave_now(gain);
        let s = Spread::new(cells, at, crate::features::bar_place::slot_w(), &wave);
        if ends > 0.0 {
            ends_now = (s.moved(ends), s.moved(long - ends));
            for x in sep.iter_mut().take(super::place::NSEP.get().clamp(0, G_COUNT) as usize) {
                *x = s.moved(*x);
            }
            own.iter().map(|(i, _)| *i).zip(s.grown()).collect()
        } else {
            // The dock keeps its length: the icons grow where they are.
            own.iter().zip(s.grown()).map(|((i, it), g)| (*i, Grown { at: it.dx, len: it.w, by: g.by })).collect()
        }
    } else {
        // "Subtle": only the icon under the pointer.
        let peak = if aether_shell_rt::prefs::BAR_ZOOM.get() == 1 { aether_shell_rt::icons::zoom_peak() } else { 0.0 };
        own.iter().map(|(i, it)| (*i, Grown { at: it.dx, len: it.w, by: if it.ty == IT_APP && grows(it) { peak * it.hov } else { 0.0 } })).collect()
    };
    let (a, b) = ends_now;
    let bar = match edge {
        1 => rf(a, 0.0, b, fh - out),
        2 => rf(0.0, a, fw - out, b),
        3 => rf(out, a, fw, b),
        _ => rf(a, out, b, fh),
    };
    Some(MacDockLayout { bar, items, sep })
}

/// How much a program on a bar without room around it (the straight taskbar, the small one) grows. Nothing is pushed
/// aside there.
pub(crate) fn app_magnify_for(idx: i32, pill: i32) -> f32 {
    if SMALL.get() || pill >= NBOTTOM {
        return 0.0;
    }
    let items = ITEMS.borrow();
    let Some(it) = items.get(idx as usize) else { return 0.0 };
    let peak = aether_shell_rt::icons::zoom_peak().min(0.48);
    if aether_shell_rt::prefs::BAR_ZOOM.get() != 2 {
        return peak * it.hov;
    }
    let n = NITEMS.get().max(0) as usize;
    let up = items.iter().take(n).filter(|i| i.pill == pill && i.ty == IT_APP).fold(0.0f32, |m, i| m.max(i.hov));
    if up <= 0.005 || crate::features::dock::state::DOCK_HPILL.get() != pill || DOCK_HX.get() < 0.0 {
        return peak * it.hov;
    }
    crate::dock_wave::Wave { peak: peak * up, ..crate::features::bar_place::dock_wave_now(1.0) }.at((it.dx + it.w * 0.5 - DOCK_HX.get()) / crate::features::bar_place::slot_w().max(1.0))
}
