//! Placement of flyout panels above the taskbar. Pure geometry only.
//! Run with `cargo test --test panel_place`.
use aether_rs::features::panel::place_panel_rect;

// Scale helper: 100% = 96 DPI.
fn px(v: i32, dpi: i32) -> i32 {
    (v as f32 * dpi as f32 / 96.0).round() as i32
}

/// Content rect (x, y, w, h) inside a placed window rect, given the panel margin.
fn content(win: (i32, i32, i32, i32), m: i32) -> (i32, i32, i32, i32) {
    (win.0 + m, win.1 + m, win.2 - 2 * m, win.3 - 2 * m)
}

#[test]
fn centered_panel_sits_above_bottom_taskbar() {
    // 1920x1080 with a 40 px taskbar: work area ends at 1040
    let (wl, wt, wr, wb) = (0, 0, 1920, 1040);
    let win = place_panel_rect((wl, wt, wr, wb), 960, 1040, (400, 500), true, 12, 8, 10);
    let (x, y, w, h) = content(win, 10);
    assert_eq!(x, (1920 - 400) / 2);
    assert_eq!(y + h, 1040 - 8, "content bottom must sit gap above the taskbar top");
    assert_eq!((w, h), (400, 500));
}

#[test]
fn anchored_panel_clamps_to_left_and_right_edges() {
    let wa = (0, 0, 1920, 1040);
    let left = content(place_panel_rect(wa, 10, 1040, (400, 500), false, 12, 8, 10), 10);
    assert_eq!(left.0, 12, "left edge clamp");
    let right = content(place_panel_rect(wa, 1915, 1040, (400, 500), false, 12, 8, 10), 10);
    assert_eq!(right.0 + right.2, 1920 - 12, "right edge clamp");
}

#[test]
fn panel_taller_than_area_clamps_to_top() {
    let wa = (0, 40, 1920, 1040);
    let (_, y, _, _) = content(place_panel_rect(wa, 960, 1040, (400, 1200), true, 12, 8, 10), 10);
    assert_eq!(y, 40 + 12);
}

#[test]
fn second_monitor_offset_is_respected() {
    // secondary monitor to the right of the primary, same size
    let wa = (1920, 0, 3840, 1040);
    let (x, y, w, h) = content(place_panel_rect(wa, 2500, 1040, (400, 500), false, 12, 8, 10), 10);
    assert!(x >= 1920 + 12 && x + w <= 3840 - 12, "stays on the second monitor");
    assert!(y >= 0 && y + h <= 1040);
    // anchor at the far left of the second monitor clamps to its own edge, not the primary's
    let (x2, _, _, _) = content(place_panel_rect(wa, 1921, 1040, (400, 500), false, 12, 8, 10), 10);
    assert_eq!(x2, 1920 + 12);
}

#[test]
fn every_scale_keeps_panel_inside_work_area() {
    // 100%, 125%, 150%, 200%; content sizes in logical px
    for dpi in [96, 120, 144, 192] {
        let wa = (0, 0, px(2560, dpi), px(1400, dpi));
        let edge = px(12, dpi);
        let gap = px(8, dpi);
        let m = px(10, dpi);
        let size = (px(400, dpi), px(640, dpi));
        for anchor in (0..=wa.2).step_by(97) {
            for centered in [false, true] {
                let win = place_panel_rect(wa, anchor, wa.3 - px(40, dpi), size, centered, edge, gap, m);
                let (x, y, w, h) = content(win, m);
                assert!(x >= wa.0 + edge, "dpi {dpi} anchor {anchor}: left {x}");
                assert!(x + w <= wa.2 - edge, "dpi {dpi} anchor {anchor}: right {}", x + w);
                assert!(y >= wa.1 + edge, "dpi {dpi} anchor {anchor}: top {y}");
                assert!(y + h <= wa.3, "dpi {dpi} anchor {anchor}: bottom {}", y + h);
            }
        }
    }
}
