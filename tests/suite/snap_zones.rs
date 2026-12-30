//! Snap zone math and group logic (pure, no Win32 calls). Run with `cargo test --test snap_zones`.

use aether_rs::features::snap::groups::{frac_matches_px, frac_to_rect, fracs_overlap, group_snap_indices, SNAP_STD_FRACS};

/// Work areas at common scales and taskbar edges: (l, t, r, b).
const WORK_AREAS: &[[i32; 4]] = &[
    [0, 0, 1920, 1032],     // 100%, taskbar bottom
    [0, 48, 1920, 1080],    // taskbar top
    [0, 0, 1919, 1032],     // odd width
    [0, 0, 2561, 1393],     // 150%-ish odd size
    [1920, 0, 3840, 1032],  // second monitor, offset origin
    [0, 0, 1280, 680],      // 200% of a 1280x720 scaled screen
    [-1920, 0, 0, 1040],    // monitor left of primary (negative coordinates)
];

const LEFT: [f32; 4] = [0.0, 0.0, 0.5, 1.0];
const RIGHT: [f32; 4] = [0.5, 0.0, 1.0, 1.0];
const TOP: [f32; 4] = [0.0, 0.0, 1.0, 0.5];
const BOTTOM: [f32; 4] = [0.0, 0.5, 1.0, 1.0];
const TL: [f32; 4] = [0.0, 0.0, 0.5, 0.5];
const TR: [f32; 4] = [0.5, 0.0, 1.0, 0.5];
const BL: [f32; 4] = [0.0, 0.5, 0.5, 1.0];
const BR: [f32; 4] = [0.5, 0.5, 1.0, 1.0];
const THIRD_L: [f32; 4] = [0.0, 0.0, 1.0 / 3.0, 1.0];
const THIRD_M: [f32; 4] = [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0];
const THIRD_R: [f32; 4] = [2.0 / 3.0, 0.0, 1.0, 1.0];
const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

#[test]
fn every_standard_zone_lies_inside_the_work_area() {
    for work in WORK_AREAS {
        for f in SNAP_STD_FRACS.iter() {
            assert!(f.iter().all(|v| (0.0..=1.0).contains(v)), "fraction out of range: {f:?}");
            let r = frac_to_rect(*work, *f);
            assert!(r[0] >= work[0] && r[2] <= work[2], "x outside {work:?} for {f:?}: {r:?}");
            assert!(r[1] >= work[1] && r[3] <= work[3], "y outside {work:?} for {f:?}: {r:?}");
            assert!(r[0] < r[2] && r[1] < r[3], "empty zone {f:?} in {work:?}");
        }
    }
}

#[test]
fn halves_cover_the_work_area_without_gap_or_overlap() {
    for work in WORK_AREAS {
        let l = frac_to_rect(*work, LEFT);
        let r = frac_to_rect(*work, RIGHT);
        assert_eq!(l[2], r[0], "1 px gap or overlap between halves in {work:?}");
        assert_eq!(l[0], work[0]);
        assert_eq!(r[2], work[2]);
        let t = frac_to_rect(*work, TOP);
        let b = frac_to_rect(*work, BOTTOM);
        assert_eq!(t[3], b[1], "1 px gap or overlap between top/bottom in {work:?}");
        assert_eq!(b[3], work[3]);
    }
}

#[test]
fn thirds_and_quadrants_tile_exactly() {
    for work in WORK_AREAS {
        let a = frac_to_rect(*work, THIRD_L);
        let b = frac_to_rect(*work, THIRD_M);
        let c = frac_to_rect(*work, THIRD_R);
        assert_eq!(a[2], b[0]);
        assert_eq!(b[2], c[0]);
        assert_eq!(c[2], work[2]);
        let tl = frac_to_rect(*work, TL);
        let tr = frac_to_rect(*work, TR);
        let bl = frac_to_rect(*work, BL);
        let br = frac_to_rect(*work, BR);
        assert_eq!(tl[2], tr[0]);
        assert_eq!(bl[2], br[0]);
        assert_eq!(tl[3], bl[1]);
        assert_eq!(tr[3], br[1]);
    }
}

#[test]
fn zones_of_one_layout_never_overlap() {
    let sets: &[&[[f32; 4]]] = &[
        &[LEFT, RIGHT],
        &[TOP, BOTTOM],
        &[TL, TR, BL, BR],
        &[THIRD_L, THIRD_M, THIRD_R],
    ];
    for set in sets {
        for (i, a) in set.iter().enumerate() {
            for b in set.iter().skip(i + 1) {
                assert!(!fracs_overlap(a, b), "{a:?} overlaps {b:?}");
            }
        }
    }
    assert!(fracs_overlap(&LEFT, &FULL));
    assert!(!fracs_overlap(&LEFT, &RIGHT), "touching edges must not count as overlap");
}

#[test]
fn frame_match_allows_small_drift_but_not_wrong_size() {
    let work = [0, 0, 1920, 1032];
    // Visible (DWM extended) frame of a left half, a few px off because of app rounding.
    assert!(frac_matches_px(work, [3, 0, 957, 1032], &LEFT));
    // 40 px too narrow is not a snapped left half.
    assert!(!frac_matches_px(work, [0, 0, 920, 1032], &LEFT));
    // A maximized frame is not a left half.
    assert!(!frac_matches_px(work, [0, 0, 1920, 1032], &LEFT));
}

#[test]
fn two_snapped_halves_form_one_group() {
    let cands = [(LEFT, 1isize), (RIGHT, 1isize)];
    assert_eq!(group_snap_indices(&cands), vec![vec![0, 1]]);
}

#[test]
fn halves_on_different_monitors_are_not_grouped() {
    let cands = [(LEFT, 1isize), (RIGHT, 2isize)];
    assert!(group_snap_indices(&cands).is_empty());
}

#[test]
fn overlapping_window_is_not_grouped_with_a_half() {
    // A maximized window next to a half is not a snap partner; a lone window never forms a group.
    let cands = [(FULL, 1isize), (LEFT, 1isize)];
    assert!(group_snap_indices(&cands).is_empty());
    assert!(group_snap_indices(&[(LEFT, 1isize)]).is_empty());
}

#[test]
fn group_takes_most_recent_first_and_caps_at_four() {
    // Four quadrants plus a third-column window: the group keeps the first four in priority order.
    let cands = [(TL, 1isize), (TR, 1isize), (BL, 1isize), (BR, 1isize), (THIRD_M, 1isize)];
    let g = group_snap_indices(&cands);
    assert_eq!(g, vec![vec![0, 1, 2, 3]]);
}

#[test]
fn group_drops_member_that_overlaps_a_kept_member() {
    // Closing or dragging away a member leaves the remaining ones grouped only when they still fit.
    let after_close = [(LEFT, 1isize), (THIRD_R, 1isize)];
    assert_eq!(group_snap_indices(&after_close), vec![vec![0, 1]]);
    let after_drag = [(TOP, 1isize), (BOTTOM, 1isize), (RIGHT, 1isize)];
    // TOP and BOTTOM are kept; RIGHT overlaps both, so it is left out of the group.
    assert_eq!(group_snap_indices(&after_drag), vec![vec![0, 1]]);
}

#[test]
fn one_member_left_is_not_a_group() {
    let after_close = [(LEFT, 1isize)];
    assert!(group_snap_indices(&after_close).is_empty());
}
