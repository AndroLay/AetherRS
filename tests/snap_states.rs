//! Win+arrow snap states: zone classification, state sequences and rects for halves, quadrants and thirds.
//! Run with `cargo test --test snap_states`.
use aether_rs::tasks_logic::{
    w12_snap_frac, w12_snap_next, w12_snap_rect, w12_snap_state_for_frac, W12RectI, W12SK_DOWN, W12SK_LEFT,
    W12SK_RIGHT, W12SK_UP, W12SN_BL, W12SN_BOTTOM, W12SN_BR, W12SN_LEFT, W12SN_LEFT_THIRD, W12SN_MAX,
    W12SN_MID_THIRD, W12SN_MIN, W12SN_RESTORED, W12SN_RIGHT, W12SN_RIGHT_THIRD, W12SN_TL, W12SN_TOP, W12SN_TR,
};

const ALL_ZONED: [i32; 11] = [
    W12SN_LEFT,
    W12SN_RIGHT,
    W12SN_TL,
    W12SN_BL,
    W12SN_TR,
    W12SN_BR,
    W12SN_TOP,
    W12SN_BOTTOM,
    W12SN_LEFT_THIRD,
    W12SN_MID_THIRD,
    W12SN_RIGHT_THIRD,
];

fn run(start: i32, keys: &[i32]) -> i32 {
    keys.iter().fold(start, |s, &k| w12_snap_next(s, k))
}

#[test]
fn every_zoned_state_round_trips_through_its_fraction() {
    for state in ALL_ZONED {
        let frac = w12_snap_frac(state).expect("zoned state has a fraction");
        assert_eq!(w12_snap_state_for_frac(frac), state, "state {state}");
    }
}

#[test]
fn non_standard_zones_restore_instead_of_snapping_to_a_side() {
    assert_eq!(w12_snap_state_for_frac([0.0, 0.0, 0.6, 1.0]), W12SN_RESTORED);
    assert_eq!(w12_snap_state_for_frac([0.2, 0.0, 0.8, 1.0]), W12SN_RESTORED);
    assert_eq!(w12_snap_state_for_frac([0.0, 0.0, 1.0, 1.0]), W12SN_RESTORED);
    assert_eq!(w12_snap_state_for_frac([0.0, 0.0, 2.0 / 3.0, 0.5]), W12SN_RESTORED);
}

#[test]
fn top_half_is_not_recorded_as_a_side() {
    assert_eq!(w12_snap_state_for_frac([0.0, 0.0, 1.0, 0.5]), W12SN_TOP);
    assert_eq!(w12_snap_state_for_frac([0.0, 0.5, 1.0, 1.0]), W12SN_BOTTOM);
    assert_eq!(w12_snap_state_for_frac([0.5, 0.0, 1.0, 1.0]), W12SN_RIGHT);
}

#[test]
fn top_half_sequences() {
    assert_eq!(w12_snap_next(W12SN_TOP, W12SK_LEFT), W12SN_TL);
    assert_eq!(w12_snap_next(W12SN_TOP, W12SK_RIGHT), W12SN_TR);
    assert_eq!(w12_snap_next(W12SN_TOP, W12SK_UP), W12SN_MAX);
    assert_eq!(w12_snap_next(W12SN_TOP, W12SK_DOWN), W12SN_RESTORED);
    // Left from the top-left quadrant then Down leaves the left half, as from any quadrant.
    assert_eq!(run(W12SN_TOP, &[W12SK_LEFT, W12SK_DOWN]), W12SN_LEFT);
}

#[test]
fn bottom_half_sequences() {
    assert_eq!(w12_snap_next(W12SN_BOTTOM, W12SK_LEFT), W12SN_BL);
    assert_eq!(w12_snap_next(W12SN_BOTTOM, W12SK_RIGHT), W12SN_BR);
    assert_eq!(w12_snap_next(W12SN_BOTTOM, W12SK_DOWN), W12SN_MIN);
}

#[test]
fn win_arrow_from_rest_matches_windows_11_sequence() {
    assert_eq!(run(W12SN_RESTORED, &[W12SK_LEFT]), W12SN_LEFT);
    assert_eq!(run(W12SN_RESTORED, &[W12SK_LEFT, W12SK_UP]), W12SN_TL);
    assert_eq!(run(W12SN_RESTORED, &[W12SK_LEFT, W12SK_DOWN]), W12SN_BL);
    assert_eq!(run(W12SN_RESTORED, &[W12SK_LEFT, W12SK_UP, W12SK_DOWN]), W12SN_LEFT);
    assert_eq!(run(W12SN_RESTORED, &[W12SK_RIGHT, W12SK_LEFT]), W12SN_RESTORED);
    assert_eq!(run(W12SN_RESTORED, &[W12SK_UP, W12SK_DOWN]), W12SN_RESTORED);
}

#[test]
fn third_sequences_walk_across_the_columns() {
    assert_eq!(run(W12SN_LEFT_THIRD, &[W12SK_RIGHT]), W12SN_MID_THIRD);
    assert_eq!(run(W12SN_LEFT_THIRD, &[W12SK_RIGHT, W12SK_RIGHT]), W12SN_RIGHT_THIRD);
    assert_eq!(run(W12SN_RIGHT_THIRD, &[W12SK_LEFT, W12SK_LEFT]), W12SN_LEFT_THIRD);
    assert_eq!(run(W12SN_RIGHT_THIRD, &[W12SK_RIGHT]), W12SN_RIGHT);
    assert_eq!(run(W12SN_MID_THIRD, &[W12SK_UP]), W12SN_MAX);
    assert_eq!(run(W12SN_MID_THIRD, &[W12SK_DOWN]), W12SN_RESTORED);
}

#[test]
fn every_zoned_state_maps_to_a_known_state_for_every_key() {
    for state in ALL_ZONED {
        for key in [W12SK_LEFT, W12SK_RIGHT, W12SK_UP, W12SK_DOWN] {
            let next = w12_snap_next(state, key);
            assert!((W12SN_RESTORED..=W12SN_RIGHT_THIRD).contains(&next), "state {state} key {key} -> {next}");
        }
    }
}

#[test]
fn zoned_rects_match_fractions_on_a_1080p_work_area() {
    let work = W12RectI { l: 0, t: 0, r: 1920, b: 1080 };
    let none = W12RectI { l: 0, t: 0, r: 0, b: 0 };
    let cases = [
        (W12SN_TOP, W12RectI { l: 0, t: 0, r: 1920, b: 540 }),
        (W12SN_BOTTOM, W12RectI { l: 0, t: 540, r: 1920, b: 1080 }),
        (W12SN_LEFT_THIRD, W12RectI { l: 0, t: 0, r: 640, b: 1080 }),
        (W12SN_MID_THIRD, W12RectI { l: 640, t: 0, r: 1280, b: 1080 }),
        (W12SN_RIGHT_THIRD, W12RectI { l: 1280, t: 0, r: 1920, b: 1080 }),
        (W12SN_TL, W12RectI { l: 0, t: 0, r: 960, b: 540 }),
        (W12SN_BR, W12RectI { l: 960, t: 540, r: 1920, b: 1080 }),
    ];
    for (state, rc) in cases {
        assert_eq!(w12_snap_rect(work, state, none), rc, "state {state}");
    }
}

#[test]
fn thirds_tile_an_odd_width_work_area_without_gaps() {
    let work = W12RectI { l: 3, t: 0, r: 1924, b: 1000 }; // width 1921
    let none = W12RectI { l: 0, t: 0, r: 0, b: 0 };
    let a = w12_snap_rect(work, W12SN_LEFT_THIRD, none);
    let b = w12_snap_rect(work, W12SN_MID_THIRD, none);
    let c = w12_snap_rect(work, W12SN_RIGHT_THIRD, none);
    assert_eq!(a.l, work.l);
    assert_eq!(a.r, b.l);
    assert_eq!(b.r, c.l);
    assert_eq!(c.r, work.r);
}
