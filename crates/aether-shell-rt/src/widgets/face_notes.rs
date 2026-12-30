//! Notes, tasks and the sticky note.

use aether_core::few::SortFew;
use crate::widget_logic as wl;
use crate::drawing::{TF_GLYPH_SM, fill_rr, glyph, rf, text_wrap};
use crate::win::sf;
use super::kit::{Al, BOLD, Cx, ORANGE, REG, SEMI, arc, col, disc, fade, wf};
use super::texts::{cached_text, read_notes_lines, sticky_path, todo_path};

pub(super) fn x_notes(c: &mut Cx) {
    let lines = read_notes_lines();
    let r = c.wd() - 16.0;
    c.t("Notes", 14.0, BOLD, Al::L, [16.0, 11.0, r, 31.0], c.accent());
    if lines.is_empty() {
        c.t("Click to write something down", 12.5, REG, Al::L, [16.0, 42.0, r, 62.0], c.pal.sub);
    }
    let rows = (((c.h / sf(1.0)) - 44.0) / 28.0).floor().max(1.0) as usize;
    for (i, l) in lines.iter().take(rows).enumerate() {
        let y = 38.0 + i as f32 * 28.0;
        c.t(l, 12.5, if i == 0 { SEMI } else { REG }, Al::L, [16.0, y, r, y + 26.0], c.pal.text);
        if i + 1 < lines.len().min(rows) {
            fill_rr(sf(16.0), sf(y + 27.0), c.w - sf(16.0), sf(y + 27.0) + 1.0, 0.0, fade(c.pal.text, 0.10), 1.0);
        }
    }
    c.bg = Some("cmd:edit_notes".into());
}

pub(super) fn x_todo(c: &mut Cx) {
    let mut list = wl::todo_parse(&cached_text(&todo_path()));
    if c.preview && list.is_empty() {
        list = [("Water the plants", true), ("Call the bank", false), ("Pack for Saturday", false)]
            .iter()
            .enumerate()
            .map(|(line, (t, done))| wl::Todo { line, done: *done, text: t.to_string() })
            .collect();
    }
    let open = list.iter().filter(|t| !t.done).count();
    let r = c.wd() - 16.0;
    c.t("To Do", 14.0, BOLD, Al::L, [16.0, 12.0, r - 34.0, 32.0], c.accent());
    c.t(&open.to_string(), 20.0, SEMI, Al::R, [r - 40.0, 9.0, r, 35.0], c.pal.text);
    if list.is_empty() {
        c.t("Nothing here yet. Click to add a task.", 12.0, REG, Al::L, [16.0, 48.0, r, 70.0], c.pal.sub);
    }
    // Open tasks first, each part in the order of the file.
    list.sort_few_by_key(|t| t.done);
    let room = (c.h / sf(1.0)) - 46.0;
    let rows = if list.len() as f32 * 27.0 <= room { list.len().max(1) } else { ((room - 26.0) / 27.0).floor().max(1.0) as usize };
    for (i, t) in list.iter().take(rows).enumerate() {
        let y = 42.0 + i as f32 * 27.0;
        let (cx, cy) = (sf(25.0), sf(y + 12.0));
        if t.done {
            disc(cx, cy, sf(8.5), col(ORANGE));
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(8.0), col(0xFFFFFF), 1.0);
        } else {
            arc(cx, cy, sf(8.0), 0.0, 360.0, sf(1.5), fade(c.pal.text, 0.45));
        }
        c.t(&t.text, 12.5, REG, Al::L, [42.0, y, r, y + 24.0], if t.done { c.pal.sub } else { c.pal.text });
        c.hit(rf(sf(10.0), sf(y), sf(r), sf(y + 25.0)), format!("wx:todo:{}:{}", t.line, t.text));
    }
    if list.len() > rows {
        let foot = c.h / sf(1.0) - 28.0;
        c.t(&format!("{} more", list.len() - rows), 11.0, REG, Al::L, [42.0, foot, r, foot + 16.0], c.pal.sub);
    }
    c.bg = Some("wx:todo_edit".into());
}

pub(super) fn x_sticky(c: &mut Cx) {
    c.flood(col(0xFFE27A), col(0xFFD54A));
    let ink = if c.clear { c.pal.text } else { col(0x3A2E05) };
    let body = cached_text(&sticky_path());
    let body = body.trim();
    let shown = if body.is_empty() { "Click to write a note" } else { body };
    text_wrap(shown, wf(14.0, REG, Al::L).as_ref(), sf(15.0), sf(14.0), c.w - sf(14.0), c.h - sf(12.0), fade(ink, if body.is_empty() { 0.55 } else { 1.0 }), 1.0);
    c.bg = Some("wx:sticky_edit".into());
}
