//! Layout checks for the open notch Home tab and the System card chips.
//! Run with `cargo test --test notch_layout`. Pure geometry: no window or DirectWrite needed.
use aether_rs::shell::notch::{art_tone, edge_rel, greeting, home_columns, sys_net_label_max, DropHold, EdgeHold, EdgeSample};

const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
// Logical panel widths: the open panel is 660 wide, narrower on small screens.
const PANEL_W: [f32; 4] = [660.0, 520.0, 420.0, 360.0];
const EPS: f32 = 0.01;

// Every (scale, width) case the open panel can take, with the sf()-scaled pad and gap.
fn cases() -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::new();
    for &s in &SCALES {
        for &w in &PANEL_W {
            out.push((s, w * s, 12.0 * s, 10.0 * s));
        }
    }
    out
}

#[test]
fn home_columns_are_ordered_and_inside_panel() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        assert!(cols[0].0 >= -EPS, "scale {s} width {w}: left edge outside panel");
        assert!(cols[2].1 <= w + EPS, "scale {s} width {w}: right edge outside panel");
        for (i, c) in cols.iter().enumerate() {
            assert!(c.1 > c.0 + 1.0, "scale {s} width {w}: column {i} has no width");
        }
        for i in 0..2 {
            // columns are separated by the gap and never overlap
            let space = cols[i + 1].0 - cols[i].1;
            assert!(
                (space - gap).abs() < EPS,
                "scale {s} width {w}: columns {i} and {} gap is {space}, expected {gap}",
                i + 1
            );
        }
    }
}

#[test]
fn home_columns_keep_media_wider_than_timer_and_system() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        let media = cols[0].1 - cols[0].0;
        let timer = cols[1].1 - cols[1].0;
        let sys = cols[2].1 - cols[2].0;
        assert!((timer - sys).abs() < EPS, "scale {s} width {w}: timer and system widths differ");
        assert!((media / timer - 1.42).abs() < 0.01, "scale {s} width {w}: media ratio {}", media / timer);
    }
}

#[test]
fn sys_network_label_does_not_overlap_title() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        let (l, r) = cols[2];
        let title_w = 68.0 * s;
        let label_gap = 6.0 * s;
        let max = sys_net_label_max(l, r, pad, title_w, label_gap);
        assert!(max >= 0.0, "scale {s} width {w}: negative label width");
        // label box is right-aligned at r - pad and starts after the title
        let label_left = r - pad - max;
        assert!(
            label_left + EPS >= l + pad + title_w,
            "scale {s} width {w}: network label overlaps the System title"
        );
    }
}


// ---- opening from the top edge

fn at(now: u64, x: i32, y: i32) -> EdgeSample {
    EdgeSample { now, x, y, half: 120, drift: 36, down: false, hold: 500 }
}

#[test]
fn edge_opens_only_after_resting_on_the_first_row() {
    let mut e = EdgeHold::default();
    assert!(!e.step(at(0, 10, 0)));
    assert!(!e.step(at(400, 12, 0)));
    assert!(e.step(at(500, 12, 0)));
    // one pixel lower never counts, however long it stays
    let mut e = EdgeHold::default();
    for t in 0..50 {
        assert!(!e.step(at(t * 100, 0, 1)));
    }
}

#[test]
fn edge_ignores_sweeps_the_sides_and_leaving() {
    // moving along the edge restarts the wait
    let mut e = EdgeHold::default();
    for t in 0..20 {
        assert!(!e.step(at(t * 100, -100 + (t as i32 % 5) * 50, 0)), "sweep at {t}");
    }
    // away from the center
    let mut e = EdgeHold::default();
    assert!(!e.step(at(0, 121, 0)));
    assert!(!e.step(at(900, 121, 0)));
    // leaving the edge starts over
    let mut e = EdgeHold::default();
    e.step(at(0, 0, 0));
    e.step(at(300, 0, 5));
    assert!(!e.step(at(600, 0, 0)));
    assert!(!e.step(at(900, 0, 0)));
    assert!(e.step(at(1100, 0, 0)));
    // another monitor above
    let mut e = EdgeHold::default();
    assert!(!e.step(at(0, 0, -1)));
    assert!(!e.step(at(900, 0, -1)));
}

#[test]
fn a_click_on_the_edge_blocks_until_the_pointer_leaves() {
    let mut e = EdgeHold::default();
    e.step(at(0, 0, 0));
    assert!(!e.step(EdgeSample { down: true, ..at(100, 0, 0) }));
    assert!(!e.step(at(200, 0, 0)));
    assert!(!e.step(at(2000, 0, 0)), "still on the tab that was clicked");
    e.step(at(2100, 0, 40));
    e.step(at(2200, 0, 0));
    assert!(e.step(at(2700, 0, 0)));
}

#[test]
fn edge_rel_handles_top_edge_dpi_slop_and_multimonitor() {
    // Primary monitor 1920x1080 at 100% DPI: rows 0 and 1 normalize to 0 (no top-bar subtraction).
    assert_eq!(edge_rel(960, 0, 0, 0, 1920, 96), (0, 0));
    assert_eq!(edge_rel(960, 1, 0, 0, 1920, 96), (0, 0));
    assert_eq!(edge_rel(960, 2, 0, 0, 1920, 96), (0, 2));
    // High DPI (175%+): 2 px slop at top edge absorbs subpixel touchpad bounce.
    assert_eq!(edge_rel(960, 2, 0, 0, 1920, 192), (0, 0));
    assert_eq!(edge_rel(960, 3, 0, 0, 1920, 192), (0, 3));
    // Secondary monitor at negative/offset coordinates: top center still maps to (0, 0).
    assert_eq!(edge_rel(-960, -1080, -1920, -1080, 0, 144), (0, 0));
    assert_eq!(edge_rel(-960, -1079, -1920, -1080, 0, 144), (0, 0));
    // Monitor above: negative relative y stays negative so EdgeHold never misfires.
    assert_eq!(edge_rel(960, -1, 0, 0, 1920, 96), (0, -1));
}

#[test]
fn edge_can_be_turned_off() {
    let mut e = EdgeHold::default();
    for t in 0..50 {
        assert!(!e.step(EdgeSample { hold: 0, ..at(t * 100, 0, 0) }));
    }
}

#[test]
fn dropping_needs_a_drag_that_started_elsewhere() {
    let d = |now, y| EdgeSample { down: true, ..at(now, 0, y) };
    let mut h = DropHold::default();
    assert!(!h.step(d(0, 0)));
    assert!(!h.step(d(1000, 0)), "pressed on the edge itself");
    let mut h = DropHold::default();
    h.step(d(0, 300));
    assert!(!h.step(d(100, 0)));
    assert!(!h.step(d(200, 0)));
    assert!(h.step(d(400, 0)));
}

// ---- cover colour and greeting

fn cover(c: [u8; 3], other: [u8; 3]) -> Vec<u8> {
    (0..64 * 64).flat_map(|i| if i % 4 == 0 { [c[0], c[1], c[2], 255] } else { [other[0], other[1], other[2], 255] }).collect()
}

#[test]
fn cover_colour_follows_the_colourful_part() {
    // BGR: a quarter red, the rest grey
    let (r, g, b) = art_tone(&cover([20, 30, 220], [128, 128, 128])).unwrap();
    assert!(r > 0.99 && g < 0.3 && b < 0.3, "{r} {g} {b}");
}

#[test]
fn grey_or_empty_covers_have_no_colour() {
    assert_eq!(art_tone(&cover([90, 90, 90], [200, 200, 200])), None);
    assert_eq!(art_tone(&[]), None);
}

#[test]
fn greeting_covers_the_whole_day() {
    assert_eq!(greeting(6), "Good morning");
    assert_eq!(greeting(13), "Good afternoon");
    assert_eq!(greeting(20), "Good evening");
    assert_eq!(greeting(2), "Good evening");
}
