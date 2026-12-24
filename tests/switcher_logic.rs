//! Geometry of the Alt+Tab styles. Run with `cargo test --test switcher_logic`.
use aether_rs::switcher_logic::*;

const MW: f32 = 1920.0;
const MH: f32 = 1200.0;
const STYLES: [i32; 5] = [STYLE_ICONS, STYLE_SIDE, STYLE_CAROUSEL, STYLE_LIST, STYLE_SIDE_RIGHT];

#[test]
fn panels_fit_every_screen() {
    for style in STYLES {
        for n in [1usize, 2, 7, 30, 64] {
            for (mw, mh, k) in [(1920.0, 1200.0, 1.5), (1366.0, 768.0, 1.0), (3840.0, 2160.0, 2.0)] {
                let (w, h) = panel(style, n, mw, mh, k);
                assert!(w > 0.0 && w <= mw, "style {style} n {n}: width {w} of {mw}");
                if style != STYLE_ICONS || n <= 30 {
                    assert!(h > 0.0 && h <= mh, "style {style} n {n}: height {h} of {mh}");
                }
            }
        }
    }
}

#[test]
fn selection_is_always_in_view() {
    for style in STYLES {
        for n in [1usize, 3, 12, 40] {
            let (w, h) = panel(style, n, MW, MH, 1.5);
            for sel in 0..n {
                let s = place(style, n, sel as f32, MW, w, h, 1.5)[sel].card;
                assert!(s[0] >= -1.0 && s[2] <= w + 1.0, "style {style} {sel}/{n}: {s:?} in {w}");
                assert!(s[1] >= -1.0 && s[3] <= h + 1.0, "style {style} {sel}/{n}: {s:?} in {h}");
            }
        }
    }
}

#[test]
fn cards_do_not_overlap() {
    for style in STYLES {
        for pos in [0.0f32, 1.0, 2.0, 2.4, 2.9] {
            let (w, h) = panel(style, 9, MW, MH, 1.5);
            let v = place(style, 9, pos, MW, w, h, 1.5);
            for a in 0..v.len() {
                for b in a + 1..v.len() {
                    let (x, y) = (v[a].card, v[b].card);
                    let over = x[0] < y[2] - 0.5 && y[0] < x[2] - 0.5 && x[1] < y[3] - 0.5 && y[1] < x[3] - 0.5;
                    assert!(!over, "style {style} at {pos}: {a} and {b}: {x:?} {y:?}");
                }
            }
        }
    }
}

#[test]
fn icons_wrap_and_centre_the_last_row() {
    let n = 21;
    let (w, h) = panel(STYLE_ICONS, n, MW, MH, 1.5);
    let v = place(STYLE_ICONS, n, 0.0, MW, w, h, 1.5);
    assert!(v[20].card[1] > v[0].card[1], "a second row");
    let row: Vec<_> = v.iter().filter(|s| s.card[1] == v[20].card[1]).collect();
    let mid = (row[0].card[0] + row[row.len() - 1].card[2]) / 2.0;
    assert!((mid - w / 2.0).abs() < 1.0);
}

#[test]
fn list_stops_at_its_ends() {
    let (_, h) = panel(STYLE_LIST, 40, MW, MH, 1.0);
    assert_eq!(list_offset(40, 0.0, h, 1.0), 0.0);
    assert_eq!(list_offset(40, 39.0, h, 1.0), list_offset(40, 38.0, h, 1.0));
    assert_eq!(list_offset(3, 2.0, panel(STYLE_LIST, 3, MW, MH, 1.0).1, 1.0), 0.0);
}

#[test]
fn transitions() {
    assert_eq!(anim_for(STYLE_ICONS, ANIM_AUTO), ANIM_ZOOM);
    assert_eq!(anim_for(STYLE_SIDE, ANIM_AUTO), ANIM_SLIDE);
    assert_eq!(anim_for(STYLE_SIDE_RIGHT, ANIM_AUTO), ANIM_SLIDE);
    assert_eq!(place(STYLE_SIDE_RIGHT, 5, 2.0, MW, 300.0, 700.0, 1.0), place(STYLE_SIDE, 5, 2.0, MW, 300.0, 700.0, 1.0));
    assert_eq!(anim_for(STYLE_PREVIEWS, ANIM_AUTO), ANIM_FADE);
    assert_eq!(anim_for(STYLE_ICONS, ANIM_NONE), ANIM_NONE);
    assert_eq!(roll(2.0, 5.0, 0.0), 2.0);
    assert_eq!(roll(2.0, 5.0, 1.0), 5.0);
    assert!(roll(2.0, 5.0, 0.5) > 3.5, "fast start");
}

#[test]
fn carousel_shows_both_neighbours_whole() {
    for (mw, mh, k) in [(1920.0, 1200.0, 1.5), (1366.0, 768.0, 1.0), (3840.0, 2160.0, 2.0)] {
        let (w, h) = panel(STYLE_CAROUSEL, 5, mw, mh, k);
        let v = place(STYLE_CAROUSEL, 5, 2.0, mw, w, h, k);
        assert!(v[1].card[0] > 8.0 * k && v[3].card[2] < w - 8.0 * k, "{:?} {:?} in {w}", v[1].card, v[3].card);
    }
}
