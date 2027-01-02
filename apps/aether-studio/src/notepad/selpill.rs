//! Format bar floating above a selection in the editor: uniform vector icons matching the command bar.
//! It appears for a selection of several characters, above its start, or below when there is no room.
//! Hits: `Hit::Fmt(k)`, k as in the command bar (0 bold, 1 italic, 2 heading, 3 code, 4 checklist, 5 strike, 6 bullet).

use crate::notepad::gfx::{px, Ctx, Hit, R};
use crate::notepad::icons::{self, Kind};

const ICONS: [Kind; 7] = [
    Kind::Bold,
    Kind::Italic,
    Kind::Heading,
    Kind::Code,
    Kind::Checklist,
    Kind::Strike,
    Kind::BulletList,
];

fn sq(r: R, s: i32) -> R {
    let cx = (r.l + r.r) / 2;
    let cy = (r.t + r.b) / 2;
    R::at(cx - s / 2, cy - s / 2, s, s)
}

/// Draws the bar. `anchor` = a short vertical line at the start of the selection (x, top and bottom of the line).
/// `bounds` = the editor's area; the bar stays inside it.
pub fn paint(cx: &mut Ctx, bounds: R, anchor: R, _face: &str, _base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let bw = px(dpi, 30);
    let h = px(dpi, 30);
    let pad = px(dpi, 4);
    let gap = px(dpi, 6);
    let w = bw * ICONS.len() as i32 + pad * 2;

    // Above the selection when it fits, otherwise below it.
    let mut top = anchor.t - h - gap;
    if top < bounds.t + gap {
        top = anchor.b + gap;
    }
    if top + h > bounds.b {
        return;
    }
    let mut left = anchor.l.max(bounds.l + gap);
    if left + w > bounds.r - gap {
        left = bounds.r - gap - w;
    }
    let r = R::new(left, top, left + w, top + h);

    let th = cx.th;
    cx.cv.round(r, px(dpi, 8), th.find_bg);
    cx.cv.round_frame(r, px(dpi, 8), th.line);

    let ic = px(dpi, 15);
    for (i, kind) in ICONS.iter().enumerate() {
        let k = i as u8;
        let br = R::new(left + pad + bw * i as i32, top + pad, left + pad + bw * (i as i32 + 1), top + h - pad);
        if hover == Some(Hit::Fmt(k)) {
            cx.cv.round(br, px(dpi, 6), th.hover);
        }
        icons::draw(&cx.cv, *kind, sq(br, ic), th.text);
        cx.hit(br, Hit::Fmt(k));
    }
}
