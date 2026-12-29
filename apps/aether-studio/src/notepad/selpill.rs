//! Format bar floating above a selection in the editor: B, I, H, </>. It appears for a selection of several
//! characters, above its start, or below when there is no room. Hits: `Hit::Fmt(k)`, k as in the command bar (0 bold,
//! 1 italic, 2 heading, 3 code).
#![allow(dead_code)]

use crate::notepad::gfx::{px, Ctx, Hit, R};

/// DrawText flags: centered both ways, one line.
const CENTER_VC: u32 = 1 | 4 | 32 | 2048;

/// Label and style of each button: (text, bold, italic).
const BTNS: [(&str, bool, bool); 7] = [
    ("B", true, false),
    ("I", false, true),
    ("H", false, false),
    ("</>", false, false),
    ("[]", false, false),
    ("~~", false, false),
    ("\u{2022}", false, false),
];

/// Draws the bar. `anchor` = a short vertical line at the start of the selection (x, top and bottom of the line).
/// `bounds` = the editor's area; the bar stays inside it.
pub fn paint(cx: &mut Ctx, bounds: R, anchor: R, face: &str, base: i32, hover: Option<Hit>) {
    let dpi = cx.dpi;
    let bw = px(dpi, 30);
    let h = px(dpi, 28);
    let pad = px(dpi, 4);
    let gap = px(dpi, 6);
    let w = bw * BTNS.len() as i32 + pad * 2;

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

    for (i, (label, bold, italic)) in BTNS.iter().enumerate() {
        let k = i as u8;
        let br = R::new(left + pad + bw * i as i32, top + pad, left + pad + bw * (i as i32 + 1), top + h - pad);
        if hover == Some(Hit::Fmt(k)) {
            cx.cv.round(br, px(dpi, 6), th.hover);
        }
        let weight = if *bold { 700 } else { 400 };
        let f = cx.font(face, base, weight, *italic);
        cx.cv.text_box(f, br, label, th.text, CENTER_VC);
        cx.hit(br, Hit::Fmt(k));
    }
}
