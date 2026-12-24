//! Geometry of the Alt+Tab styles that are not the classic preview grid. Pure math, tested in `tests/tasks_logic.rs`.
//! All sizes are in pixels; `k` is the display scale (1.5 = 150 %).

/// `[shell] alttab`: window previews in rows, like Windows.
pub const STYLE_PREVIEWS: i32 = 0;
/// One large icon per app in a strip.
pub const STYLE_ICONS: i32 = 1;
/// A reel of previews on the left edge that rolls past the selection.
pub const STYLE_SIDE: i32 = 2;
/// One large preview in the middle, its neighbours beside it.
pub const STYLE_CAROUSEL: i32 = 3;
/// A compact list of titles.
pub const STYLE_LIST: i32 = 4;
/// The reel on the right edge.
pub const STYLE_SIDE_RIGHT: i32 = 5;
/// Highest value of `[shell] alttab`.
pub const STYLE_LAST: i32 = STYLE_SIDE_RIGHT;

/// The reel, on either edge.
pub fn is_reel(style: i32) -> bool {
    matches!(style, STYLE_SIDE | STYLE_SIDE_RIGHT)
}

/// `[shell] alttabanim`.
pub const ANIM_AUTO: i32 = 0;
pub const ANIM_FADE: i32 = 1;
pub const ANIM_SLIDE: i32 = 2;
pub const ANIM_ZOOM: i32 = 3;
pub const ANIM_NONE: i32 = 4;

/// The opening transition for a style: the user's choice, or the one that suits the style.
pub fn anim_for(style: i32, choice: i32) -> i32 {
    if choice != ANIM_AUTO {
        return choice;
    }
    match style {
        STYLE_ICONS | STYLE_CAROUSEL => ANIM_ZOOM,
        STYLE_SIDE | STYLE_SIDE_RIGHT => ANIM_SLIDE,
        _ => ANIM_FADE,
    }
}

/// The cards move past a fixed selection instead of the selection moving over fixed cards.
pub fn scrolls(style: i32) -> bool {
    is_reel(style) || matches!(style, STYLE_CAROUSEL | STYLE_LIST)
}

/// Where one card goes, relative to the panel. `thumb` is empty (all zero) when the style has no preview.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    pub card: [f32; 4],
    pub thumb: [f32; 4],
    pub alpha: f32,
}

const ICON_CELL: f32 = 104.0;
const ICON_PAD: f32 = 18.0;
const ICON_NAME_H: f32 = 34.0;

const SIDE_W: f32 = 300.0;
const SIDE_CARD_W: f32 = 268.0;
const SIDE_HEAD: f32 = 34.0;
const SIDE_THUMB_H: f32 = 142.0;
const SIDE_GAP: f32 = 12.0;

const CAR_HEAD: f32 = 36.0;
const CAR_PAD: f32 = 26.0;
const CAR_SMALL: f32 = 0.70;
const CAR_ASPECT: f32 = 1.6;
const CAR_GAP: f32 = 22.0;

const LIST_W: f32 = 540.0;
const LIST_ROW: f32 = 50.0;
const LIST_PAD: f32 = 10.0;

fn icon_cols(n: usize, mw: f32, k: f32) -> usize {
    let room = mw * 0.92 - 2.0 * ICON_PAD * k;
    ((room / (ICON_CELL * k)).floor() as usize).clamp(1, n.max(1))
}

fn side_card_h(k: f32) -> f32 {
    (SIDE_HEAD + SIDE_THUMB_H + 8.0) * k
}

/// Preview size of the middle card: as tall as the panel allows, with room for a whole neighbour on each side.
fn carousel_thumb(n: usize, w: f32, h: f32, k: f32) -> (f32, f32) {
    let th = (h - (2.0 * CAR_PAD + CAR_HEAD + 8.0) * k).max(80.0 * k);
    let sides = if n > 1 { 2.0 } else { 0.0 };
    let room = (w - (2.0 * CAR_PAD + sides * CAR_GAP) * k) / (1.0 + sides * CAR_SMALL);
    let tw = (th * CAR_ASPECT).min(room);
    (tw, tw / CAR_ASPECT)
}

/// Panel size for `n` cards on a monitor of `mw` x `mh`.
pub fn panel(style: i32, n: usize, mw: f32, mh: f32, k: f32) -> (f32, f32) {
    let nf = n.max(1) as f32;
    match style {
        STYLE_ICONS => {
            let cols = icon_cols(n, mw, k);
            let rows = n.max(1).div_ceil(cols) as f32;
            let w = (cols as f32 * ICON_CELL + 2.0 * ICON_PAD) * k;
            let h = (rows * ICON_CELL + 2.0 * ICON_PAD + ICON_NAME_H - 8.0) * k;
            (w.max(240.0 * k), h)
        }
        STYLE_SIDE | STYLE_SIDE_RIGHT => {
            let all = nf * side_card_h(k) + (nf - 1.0) * SIDE_GAP * k + 32.0 * k;
            (SIDE_W * k, all.min(mh * 0.88))
        }
        STYLE_CAROUSEL => {
            let h = (mh * 0.48).min(430.0 * k);
            let (tw, th) = carousel_thumb(n, mw * 0.9, h, k);
            let side = if n > 1 { 2.0 * (tw * CAR_SMALL + CAR_GAP * k) } else { 0.0 };
            // One pixel to spare: rounding must not shrink the cards again.
            (tw + side + 2.0 * CAR_PAD * k + 1.0, th + (2.0 * CAR_PAD + CAR_HEAD + 8.0) * k + 1.0)
        }
        _ => {
            let h = nf * LIST_ROW * k + 2.0 * LIST_PAD * k;
            ((LIST_W * k).min(mw * 0.9), h.min(mh * 0.70))
        }
    }
}

/// Scroll offset of the list (px) so the row at `pos` stays in view and the list never scrolls past its ends.
pub fn list_offset(n: usize, pos: f32, h: f32, k: f32) -> f32 {
    let row = LIST_ROW * k;
    let view = h - 2.0 * LIST_PAD * k;
    let total = n as f32 * row;
    ((pos + 0.5) * row - view / 2.0).clamp(0.0, (total - view).max(0.0))
}

/// The selection highlight for the scrolling styles at (fractional) position `pos`.
pub fn highlight(style: i32, n: usize, pos: f32, w: f32, h: f32, k: f32) -> [f32; 4] {
    let one = |p: f32| place_one(style, n, p, p, w, h, k).card;
    if style == STYLE_LIST { one(pos) } else { one(pos.round()) }
}

/// Card `i` when the selection is at (fractional) position `pos`.
fn place_one(style: i32, n: usize, i: f32, pos: f32, w: f32, h: f32, k: f32) -> Slot {
    let d = i - pos;
    let near = d.abs().min(1.0);
    match style {
        STYLE_SIDE | STYLE_SIDE_RIGHT => {
            let zoom = 1.0 - 0.12 * near;
            let ch = side_card_h(k);
            let cy = h / 2.0 + d * (ch + SIDE_GAP * k);
            let (hw, hh) = (SIDE_CARD_W * k * zoom / 2.0, ch * zoom / 2.0);
            let (l, t, r, b) = (w / 2.0 - hw, cy - hh, w / 2.0 + hw, cy + hh);
            let pad = 6.0 * k * zoom;
            Slot {
                card: [l, t, r, b],
                thumb: [l + pad, t + SIDE_HEAD * k * zoom, r - pad, b - pad],
                alpha: 1.0 - 0.38 * near,
            }
        }
        STYLE_CAROUSEL => {
            let (tw, th) = carousel_thumb(n, w, h, k);
            let zoom = 1.0 - (1.0 - CAR_SMALL) * near;
            let first = tw * (1.0 + CAR_SMALL) / 2.0 + CAR_GAP * k;
            let step = tw * CAR_SMALL + CAR_GAP * k;
            let x = w / 2.0 + d.signum() * (near * first + (d.abs() - 1.0).max(0.0) * step);
            let (hw, hh) = (tw * zoom / 2.0, th * zoom / 2.0);
            let cy = h / 2.0 + CAR_HEAD * k / 2.0;
            let pad = 8.0 * k * zoom;
            let thumb = [x - hw, cy - hh, x + hw, cy + hh];
            Slot {
                card: [thumb[0] - pad, thumb[1] - CAR_HEAD * k * zoom, thumb[2] + pad, thumb[3] + pad],
                thumb,
                alpha: 1.0 - 0.42 * near,
            }
        }
        _ => {
            let row = LIST_ROW * k;
            let t = LIST_PAD * k + i * row - list_offset(n, pos, h, k);
            Slot { card: [LIST_PAD * k, t, w - LIST_PAD * k, t + row], thumb: [0.0; 4], alpha: 1.0 }
        }
    }
}

/// Every card for a panel of `w` x `h` with the selection at `pos` (whole when nothing is moving).
pub fn place(style: i32, n: usize, pos: f32, mw: f32, w: f32, h: f32, k: f32) -> Vec<Slot> {
    if style != STYLE_ICONS {
        return (0..n).map(|i| place_one(style, n, i as f32, pos, w, h, k)).collect();
    }
    let cols = icon_cols(n, mw, k);
    let cell = ICON_CELL * k;
    (0..n)
        .map(|i| {
            let (row, col) = (i / cols, i % cols);
            let in_row = if row == (n - 1) / cols { n - row * cols } else { cols } as f32;
            let l = (w - in_row * cell) / 2.0 + col as f32 * cell;
            let t = ICON_PAD * k + row as f32 * cell;
            Slot { card: [l, t, l + cell, t + cell], thumb: [0.0; 4], alpha: 1.0 }
        })
        .collect()
}

/// The app name under the icon strip.
pub fn icon_name_band(h: f32, k: f32) -> (f32, f32) {
    (h - (ICON_NAME_H + 6.0) * k, h - 6.0 * k)
}

/// Position while rolling from `from` to `to`; `t` runs 0..1. Fast start, soft landing.
pub fn roll(from: f32, to: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    from + (to - from) * (1.0 - (1.0 - t).powi(3))
}
