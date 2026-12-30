//! Pictures of every widget without a window, to check a build (`--preview`, debug builds).

use aether_schema::widget_catalog::BUILTIN_WIDGETS;
use aether_widget_sdk::WidgetStyle;
use aether_widget_sdk::edit::Guide;
use crate::widget_logic as wl;
use crate::bar::PILLS;
use crate::battery::{BAT, HAS_BAT};
use crate::clock::clock_update;
use crate::drawing::{MEMDC, RT, ensure_mem, fill_rr};
use crate::prefs::WIDGETS;
use crate::prelude::*;
use crate::sys_metrics::{CPU, GPU, RAM};
use crate::theme::PALETTE;
use crate::volume::VOL;
use crate::win::{s, sf};
use super::board::{PREVIEW_SLOT, ensure_slot_vecs, wg_slot_to_pill, widgets_load};
use super::change::{wg_add, wg_copy, wg_remove, wg_set_enabled};
use super::desktop_menu::{CMD_DESK_PRESET_POWER, wg_handle_desktop_cmd};
use super::draw::widget_draw_id;
use super::feeds::{Feed, extra};
use super::guides::{wg_guides, wg_overlaps};
use super::history::{wg_remember, wg_undo};
use super::moving::{wg_is_edit_mode, wg_set_edit_mode};
use super::online::online_source;
use super::designs::{design_size, designs_of};
use super::place::{card_size, sizes_of};
use super::refresh::{widgets_on_clock_tick, widgets_on_sample, widgets_on_second, widgets_on_status_tick};
use super::samples::hist;
use super::shelf::{gallery_click, gallery_scroll, wg_gallery_show};
use super::shelf_draw::gallery_draw;
use super::shelf_layout::{SH_TOOLS, SH_W, T_CANCEL, T_FOLD, gallery_cards, shelf_open_height};
use super::state::WG;

pub fn widgets_preview(dir: &str, light: bool) {
    let dir = std::path::Path::new(dir);
    let _ = std::fs::create_dir_all(dir);
    let Some(rt) = RT.borrow().clone() else { return };
    WIDGETS.set(true);
    CPU.set(23.0);
    RAM.set(61.0);
    GPU.set(8.0);
    VOL.set(62);
    HAS_BAT.set(true);
    BAT.set(84);
    clock_update();
    ensure_slot_vecs();
    let tag = if light { "l" } else { "d" };
    let shoot = |name: &str, w: f32, h: f32, draw: &dyn Fn()| {
        let (wi, hi) = (w.ceil() as i32, h.ceil() as i32);
        ensure_mem(wi, hi);
        let br = RECT { left: 0, top: 0, right: wi, bottom: hi };
        if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
            return;
        }
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        draw();
        let _ = unsafe { rt.EndDraw(None, None) };
        crate::notch::preview_save(&dir.join(format!("{tag}-{name}.bmp")), wi, hi);
    };
    for d in BUILTIN_WIDGETS {
        let c = gallery_cards().into_iter().find(|c| c.id == d.id);
        let Some(c) = c else { continue };
        shoot(&format!("w-{}", d.id), c.size.0, c.size.1, &|| {
            let pal = *PALETTE.borrow();
            let mut v = pal.veil;
            v.a = if light { 0.86 } else { 0.80 };
            fill_rr(0.0, 0.0, c.size.0, c.size.1, sf(18.0), v, 1.0);
            widget_draw_id(d.id, PREVIEW_SLOT, WidgetStyle::default(), c.size.0, c.size.1);
        });
    }
    for d in BUILTIN_WIDGETS {
        for &n in sizes_of(d.id) {
            let Some((w, h)) = card_size(d.id, n) else { continue };
            shoot(&format!("s{n}-{}", d.id), sf(w), sf(h), &|| {
                let mut v = PALETTE.borrow().veil;
                v.a = if light { 0.86 } else { 0.80 };
                fill_rr(0.0, 0.0, sf(w), sf(h), sf(18.0), v, 1.0);
                widget_draw_id(d.id, PREVIEW_SLOT, WidgetStyle::default(), sf(w), sf(h));
            });
        }
    }
    for d in BUILTIN_WIDGETS {
        for n in 1..designs_of(d.id).len() as u8 {
            let own = d.size.base_dips();
            let (w, h) = design_size(d.id, n).unwrap_or((own.0 as f32, own.1 as f32));
            shoot(&format!("d{n}-{}", d.id), sf(w), sf(h), &|| {
                widget_draw_id(d.id, PREVIEW_SLOT, WidgetStyle { design: n, ..Default::default() }, sf(w), sf(h));
            });
        }
    }
    let (gw, gh) = (sf(SH_W), shelf_open_height());
    WG.moving.edit.set(true);
    WG.shelf.open.set(true);
    for sec in [0usize, 2, 4, 5, 6] {
        WG.shelf.section.set(sec);
        WG.shelf.hover.set(if sec == 0 { 1 } else { -1 });
        shoot(&format!("shelf{sec}"), gw, gh, &|| gallery_draw(&rt, gw, gh));
    }
    WG.shelf.find.borrow_mut().push_str("clock");
    WG.shelf.section.set(0);
    shoot("shelf-search", gw, gh, &|| gallery_draw(&rt, gw, gh));
    WG.shelf.find.borrow_mut().clear();
    WG.shelf.open.set(false);
    shoot("shelf-folded", gw, sf(SH_TOOLS), &|| gallery_draw(&rt, gw, sf(SH_TOOLS)));
    WG.moving.edit.set(false);
}

/// Runs the real add, remove, gallery and layout code with real windows (`aetherwidgets.exe --selftest`). Meant for
/// a separate Win32 desktop. Uses the ini files next to the debug build. Prints one line per check.
pub fn widgets_selftest(pump: &dyn Fn(u64)) -> bool {
    let mut ok = true;
    let mut check = |name: &str, good: bool, note: String| {
        println!("{} {name} {note}", if good { "ok  " } else { "FAIL" });
        ok &= good;
    };
    let shown = || {
        let ids = WG.ids.borrow();
        let pills = PILLS.borrow();
        ids.iter()
            .enumerate()
            .filter_map(|(s, id)| {
                let p = pills[wg_slot_to_pill(s) as usize];
                let vis = !p.h.0.is_null() && unsafe { IsWindowVisible(p.h) }.as_bool();
                id.clone().filter(|_| vis && p.want).map(|id| (id, p.h.0 as isize))
            })
            .collect::<Vec<_>>()
    };
    for d in BUILTIN_WIDGETS {
        let _ = wg_set_enabled(d.id, false);
    }
    pump(100);
    check("all off", shown().is_empty(), format!("{:?}", shown().len()));
    let mut covered = Vec::new();
    for (i, d) in BUILTIN_WIDGETS.iter().enumerate() {
        let before = shown();
        let r = wg_set_enabled(d.id, true);
        pump(20);
        let now = shown();
        let kept = before.iter().all(|b| now.contains(b));
        if r.is_err() || now.len() != i + 1 || !kept {
            check(d.id, false, format!("{r:?} shown {} kept {kept}", now.len()));
        }
        if wg_overlaps(d.id) {
            covered.push(i);
        }
    }
    check("all added one by one", shown().len() == BUILTIN_WIDGETS.len(), format!("first without free space: {:?}", covered.first()));
    widgets_on_clock_tick();
    widgets_on_status_tick();
    widgets_on_sample();
    pump(2500);
    widgets_on_sample();
    widgets_on_second();
    pump(300);
    {
        let e = extra();
        check("data", !e.drives.is_empty() && e.bin.is_some(), format!("drives {} recents {} photo {}x{}", e.drives.len(), e.recents.len(), e.photo.w, e.photo.h));
    }
    // With sources chosen in settings.ini this is a check against the real services (it goes online).
    if !online_source(Feed::News).is_empty() {
        for _ in 0..60 {
            pump(200);
            let e = extra();
            if [e.news.of.is_empty(), e.stocks.of.is_empty(), e.sports.of.is_empty()] == [false; 3] {
                break;
            }
        }
        let e = extra();
        let first = e.news.list.first().map(|s| s.title.clone()).unwrap_or_default();
        check("news", !e.news.list.is_empty(), format!("{} stories, {first:?} at {:?}", e.news.list.len(), e.news.list.first().map(|s| s.at)));
        let q = e.stocks.list.iter().map(|q| format!("{} {} {:+.2}% ({})", q.sym, wl::price_text(q.price), q.pct, q.line.len())).collect::<Vec<_>>();
        check("markets", !q.is_empty(), q.join(", "));
        let g = e.sports.list.iter().take(3).map(|g| format!("{} {}-{} {} {} {}", g.side[0].0, g.side[0].1, g.side[1].1, g.side[1].0, g.state, g.note)).collect::<Vec<_>>();
        check("sports", !e.sports.failed, g.join(", "));
    }
    check("network history", !hist(3).is_empty(), String::new());
    wg_set_edit_mode(true);
    wg_gallery_show(true);
    let g = WG.shelf.wnd.get();
    pump(100);
    for hit in [101, 102, 103, 104, 105, 106, 107, 100] {
        gallery_click(g, hit);
        gallery_scroll(g, sf(300.0));
        pump(60);
    }
    check("shelf", unsafe { IsWindowVisible(g) }.as_bool(), String::new());
    wg_remember();
    let _ = wg_handle_desktop_cmd(CMD_DESK_PRESET_POWER);
    pump(60);
    let n = shown().len();
    check("preset leaves its own widgets", n == 5, n.to_string());
    // Two more clocks, one of them a copy with its size, then back step by step.
    let begin = shown();
    wg_copy("clock");
    pump(60);
    wg_copy("clock");
    pump(60);
    let ids = || shown().into_iter().map(|s| s.0).collect::<Vec<_>>();
    check("copies", ids().contains(&"clock-2".to_string()) && ids().contains(&"clock-3".to_string()), format!("{:?}", ids()));
    wg_remove("clock-2");
    pump(60);
    check("one copy removed", shown().len() == n + 1 && WG.board.borrow().get("clock-2").is_none(), String::new());
    wg_undo(false);
    pump(60);
    check("undo brings it back", ids().contains(&"clock-2".to_string()), String::new());
    wg_undo(false);
    wg_undo(false);
    pump(60);
    check("undo removes both copies", ids() == begin.iter().map(|b| b.0.clone()).collect::<Vec<_>>(), format!("{:?}", ids()));
    wg_undo(true);
    pump(60);
    check("redo", ids().contains(&"clock-2".to_string()), String::new());
    let at = POINT { x: s(400.0), y: s(300.0) };
    let placed = wg_add("clock", Some(at)).ok().and_then(|id| WG.board.borrow().get(&id).map(|p| (p.x, p.y)));
    check("a dropped widget stays where it was dropped", placed.is_some_and(|p| p.0 < at.x && p.1 < at.y && p.0 > 0), format!("{placed:?}"));
    wg_guides(&[Guide { vertical: true, at: 100, from: 0, to: 200 }]);
    check("guide line", unsafe { IsWindowVisible(WG.guides.get()[0]) }.as_bool(), String::new());
    gallery_click(g, T_FOLD);
    pump(60);
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(g, &mut rc) };
    check("folded", rc.bottom == s(SH_TOOLS), rc.bottom.to_string());
    gallery_click(g, T_CANCEL);
    pump(100);
    check("cancel brings the first board back", shown().len() == BUILTIN_WIDGETS.len(), shown().len().to_string());
    check("shelf and lines are gone", unsafe { !IsWindow(Some(g)).as_bool() } && WG.guides.get()[0].0.is_null() && !wg_is_edit_mode(), String::new());
    let _ = wg_handle_desktop_cmd(CMD_DESK_PRESET_POWER);
    pump(60);
    widgets_load();
    crate::hooks::relayout();
    pump(100);
    check("layout survives a reload", shown().len() == n, String::new());
    ok
}
