//! What stands on the frame of the window, by name: for the Tab key and for screen readers.

use std::cell::Cell;

use aether_core::uia::{self, Item, Role};
use windows::Win32::Foundation::RECT;

use crate::files::chrome::{
    self, addr_box, area, cmd_rect_g, find_rect, nav_rect, plus_rect, tab_close_rect, tab_rect, term_btn_rect, view_btn_rect, zoom_rect, Geo,
    CMD_DETAILS, CMD_N, CMD_TIP2, VIEW_TIP,
};
use crate::files::state::{
    FmWin, FM_HIT_ADDR, FM_HIT_CHEV, FM_HIT_CMD, FM_HIT_CRUMB, FM_HIT_FIND, FM_HIT_NAV, FM_HIT_NONE, FM_HIT_PLUS, FM_HIT_TAB,
    FM_HIT_TABCLOSE, FM_HIT_TERMBTN, FM_HIT_VIEWBTN, FM_HIT_ZOOM, NAV_TIP,
};
use crate::wide::from_wide;

thread_local! {
    /// The address box that has its name already.
    static NAMED: Cell<isize> = const { Cell::new(0) };
}

/// The same number as long as it is the same button. A root has the index -1.
const fn id(kind: i32, index: i32) -> i32 {
    kind * 1000 + index + 2
}

/// The slider for the size of the icons.
pub(crate) const ZOOM: i32 = id(FM_HIT_ZOOM, 0);

/// Everything, in the order the Tab key goes. What lies above something else comes after it.
pub(crate) fn items(w: &FmWin, g: &Geo, nav_on: [bool; 4], zoom: f32, status: &str) -> Vec<Item> {
    if uia::asked() && NAMED.replace(w.addr.0 as isize) != w.addr.0 as isize {
        uia::name_box(w.addr, &crate::lang::tr("Address bar (Ctrl+L)"));
        uia::name_box(w.search, &crate::lang::tr("Search"));
    }
    let mut all = Vec::with_capacity(48);
    let mut add = |kind: i32, index: i32, role: Role, r: RECT, name: &str, on: bool| {
        if r.right > r.left {
            all.push(Item { name: name.to_string(), fixed: true, enabled: on, ..Item::new(id(kind, index), role, area(&r)) });
        }
    };
    let tr = |s: &str| crate::lang::tr(s).into_owned();
    let button = Role::Button;

    let n = w.tabs.n.clamp(0, w.tab.len() as i32);
    for i in 0..n {
        let r = tab_rect(g, i);
        add(FM_HIT_TAB, i, Role::Tab(i == w.tabs.active), r, &from_wide(&w.tab[i as usize].title), true);
        add(FM_HIT_TABCLOSE, i, button, tab_close_rect(g, &r), &tr("Close tab (Ctrl+W)"), true);
    }
    add(FM_HIT_PLUS, 0, button, plus_rect(g, n), &tr("New tab (Ctrl+T)"), true);

    for i in 0..4 {
        add(FM_HIT_NAV, i, button, nav_rect(g, i), &tr(NAV_TIP[i as usize]), nav_on[i as usize]);
    }
    if !w.editing {
        add(FM_HIT_ADDR, 0, button, addr_box(g), &tr("Address bar (Ctrl+L)"), true);
        let name = |k: i32| usize::try_from(k).ok().and_then(|k| w.crumbs.get(k)).map(|s| from_wide(s));
        for (k, r) in &w.chev_rects {
            let inside = name(*k).map_or_else(|| tr("All places"), |n| tr(&format!("Folders in {n}")));
            // The arrow before a name belongs to the folder above it.
            add(FM_HIT_CHEV, *k, button, *r, &inside, true);
            if let Some((c, r)) = w.crumb_rects.iter().find(|(c, _)| *c == *k + 1) {
                add(FM_HIT_CRUMB, *c, button, *r, &name(*c).unwrap_or_default(), true);
            }
        }
    }
    add(FM_HIT_FIND, 0, button, find_rect(g), &tr("Search filters"), true);

    let in_bin = crate::files::win::in_recycle_bin(w);
    for (c, tip) in CMD_TIP2.iter().enumerate().take(CMD_N) {
        let role = if c as i32 == CMD_DETAILS { Role::Switch(crate::files::panes::pane_on(true)) } else { button };
        let tip = if c == 0 && in_bin { "Restore" } else { tip };
        add(FM_HIT_CMD, c as i32, role, cmd_rect_g(g, c, w.tags_bar), &tr(tip), chrome::cmd_on(w, c as i32));
    }

    let z = zoom_rect(g);
    add(FM_HIT_NONE, 0, Role::Text, RECT { left: 0, right: z.left, ..z }, status, true);
    let way = chrome::zoom_pad(g);
    let z = RECT { left: z.left + way, right: z.right - way, ..z };
    add(FM_HIT_ZOOM, 0, Role::Slider(f64::from(zoom * 100.0), 0.0, 100.0), z, &tr("Icon size"), true);
    add(FM_HIT_TERMBTN, 0, Role::Switch(w.term_on), term_btn_rect(g), &tr("Terminal (Ctrl+Shift+`)"), true);
    for i in 0..2 {
        add(FM_HIT_VIEWBTN, i, Role::Choice((i == 0) == w.details), view_btn_rect(g, i), &tr(VIEW_TIP[i as usize]), true);
    }
    all
}
