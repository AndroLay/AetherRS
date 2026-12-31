//! What a screen reader is told about a widget: its buttons, with a name for those that are only a sign.

use aether_core::uia::{Area, Item, Role, id_of};
use crate::bar::PILLS;
use crate::prelude::*;
use super::board::{wg_id_for_pill, wg_scale, wg_slot_idx};
use super::change::wg_tool_rects;
use super::face_controls::song_now;
use super::moving::wg_is_edit_mode;
use super::state::WG;

/// A name for what is usually drawn as a sign. "" = the writing on it says it.
fn name_of(act: &str) -> &'static str {
    match act {
        "cmd:media_prev" => "Previous track",
        "cmd:media_toggle" => "Play or pause",
        "cmd:media_next" => "Next track",
        "cmd:calendar_sync" => "Sync now",
        "wx:pm" => "Play or pause",
        "wx:pmreset" => "Stop",
        "wx:vol:up" => "Volume up",
        "wx:vol:down" => "Volume down",
        "wx:mute" => "Mute volume",
        "wx:photo_next" => "Next picture",
        _ => "",
    }
}

fn area(r: &D2D_RECT_F, k: f32) -> Area {
    [r.left * k, r.top * k, r.right * k, r.bottom * k]
}

fn items(pi: i32) -> Vec<Item> {
    let (k, slot, id) = (wg_scale(pi), wg_slot_idx(pi), wg_id_for_pill(pi));
    let (Ok(slot), Some(id)) = (usize::try_from(slot), id) else { return Vec::new() };
    let Some((w, h)) = PILLS.borrow().get(pi as usize).map(|p| (p.w as f32, p.ht as f32)) else { return Vec::new() };
    let one = |what: &str, r: Area| Item::new(id_of(&(&id, what)), Role::Button, r);
    if wg_is_edit_mode() {
        let names = ["Options", "Copy", "Remove"];
        return wg_tool_rects(w).iter().zip(names).map(|(r, n)| one(n, area(r, 1.0)).called(n)).collect();
    }
    let mut out = Vec::new();
    let whole = [0.0, 0.0, w, h];
    if id == "system" {
        out.push(one("all", whole).named("Task Manager"));
    } else if id == "calendar" {
        out.push(one("prev", area(&WG.month.prev.get(), k)).called("Previous month"));
        out.push(one("next", area(&WG.month.next.get(), k)).called("Next month"));
        out.push(one("head", area(&WG.month.head.get(), k)).named("Today"));
    }
    if WG.background_acts.borrow().get(slot).is_some_and(Option::is_some) {
        out.push(one("all", whole));
    }
    let mut line: Option<Area> = None;
    let mut levels: [Option<Area>; 2] = [None; 2];
    let hits = WG.hits.borrow().get(slot).cloned().unwrap_or_default();
    for hit in &hits {
        let at = area(&hit.rect, k);
        let act = hit.action_id.as_str();
        if act.starts_with("cmd:media_seek:") {
            // The line of a song is made of pieces.
            let l = line.get_or_insert(at);
            (l[0], l[2]) = (l[0].min(at[0]), l[2].max(at[2]));
        } else if let Some(i) = ["wx:vol:to:", "wx:light:to:"].iter().position(|p| act.starts_with(p)) {
            let l = levels[i].get_or_insert(at);
            (l[0], l[2]) = (l[0].min(at[0]), l[2].max(at[2]));
        } else if let Some(rest) = act.strip_prefix("v2:toggle:") {
            // The action holds what a click makes of it.
            let (id, next) = rest.rsplit_once(':').unwrap_or((rest, "1"));
            out.push(Item { role: Role::Switch(next == "0"), ..one(id, at) });
        } else {
            let name = name_of(act);
            let i = one(act, at);
            out.push(if name.is_empty() { i } else { i.called(name) });
        }
    }
    let shown = [("Volume", crate::volume::VOL.get()), ("Brightness", crate::hooks::light(None))];
    for (at, (name, v)) in levels.into_iter().zip(shown) {
        out.extend(at.map(|at| Item { role: Role::Slider(f64::from(v), 0.0, 100.0), ..one(name, at) }.called(name)));
    }
    if let Some(at) = line {
        let song = song_now();
        let role = Role::Slider(song.pos_ms as f64 / 1000.0, 0.0, f64::from(song.dur_s.max(1)));
        out.push(Item { role, ..one("line", at) }.called("Position"));
    }
    out
}

/// After a picture of the widget in window `h`.
pub fn widget_tell(h: HWND, pi: i32) {
    crate::win::tell(h, || items(pi));
}
