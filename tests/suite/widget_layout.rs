//! Placement math for desktop widgets: scale, work-area clamping, snapping and auto-placement.
//! Covers 100-200% scaling, extended monitors, resolution or taskbar changes, and collisions.
//! Run with `cargo test --test widget_layout`.
use aether_widget_sdk::{Rect, WidgetBoard, MAX_SCALE, MIN_SCALE};

fn board_with_grid(grid: i32) -> WidgetBoard {
    let mut b = WidgetBoard::new();
    b.config.snap_to_grid = true;
    b.config.grid_size = grid;
    b
}

#[test]
fn scale_is_rounded_to_whole_percents_and_clamped() {
    assert_eq!(WidgetBoard::clamp_scale(1.0), 1.0);
    assert!((WidgetBoard::clamp_scale(1.234) - 1.23).abs() < 1e-6);
    assert_eq!(WidgetBoard::clamp_scale(0.1), MIN_SCALE);
    assert_eq!(WidgetBoard::clamp_scale(5.0), MAX_SCALE);
}

#[test]
fn widget_stays_inside_primary_work_area() {
    let wa = Rect::new(0, 0, 1920, 1040);
    // Right and bottom edges are pulled back inside the work area.
    assert_eq!(WidgetBoard::clamp_to_work_area(1900, 1000, 300, 200, wa), (1620, 840));
    // Negative coordinates are pulled to the top-left corner.
    assert_eq!(WidgetBoard::clamp_to_work_area(-50, -20, 300, 200, wa), (0, 0));
}

#[test]
fn widget_on_secondary_monitor_stays_on_that_monitor() {
    // Monitor 2 sits to the right of the primary one.
    let wa = Rect::new(1920, 0, 3840, 1040);
    assert_eq!(WidgetBoard::clamp_to_work_area(3800, 100, 300, 200, wa), (3540, 100));
    // A monitor placed left of the primary one has negative x.
    let left = Rect::new(-1920, 0, 0, 1040);
    assert_eq!(WidgetBoard::clamp_to_work_area(-2000, 50, 300, 200, left), (-1920, 50));
}

#[test]
fn resolution_drop_pulls_widget_back_in() {
    let old = Rect::new(0, 0, 1920, 1080);
    let new = Rect::new(0, 0, 1280, 720);
    let (x, y) = WidgetBoard::clamp_to_work_area(1500, 900, 300, 200, old);
    assert_eq!((x, y), (1500, 880));
    assert_eq!(WidgetBoard::clamp_to_work_area(x, y, 300, 200, new), (980, 520));
}

#[test]
fn taskbar_growing_moves_bottom_limit() {
    // A 48 px taskbar at the bottom shrinks the work area; a widget near the bottom must move up.
    let with_small_bar = Rect::new(0, 0, 1920, 1032);
    let with_big_bar = Rect::new(0, 0, 1920, 1000);
    assert_eq!(WidgetBoard::clamp_to_work_area(100, 950, 200, 100, with_small_bar), (100, 932));
    assert_eq!(WidgetBoard::clamp_to_work_area(100, 950, 200, 100, with_big_bar), (100, 900));
}

#[test]
fn scaled_widget_fits_on_200_percent_monitor() {
    // 200% DPI doubles the pixel work area and the pixel size of a widget.
    let wa = Rect::new(0, 0, 3840, 2080);
    let (w, h) = (600, 300);
    assert_eq!(WidgetBoard::clamp_to_work_area(3500, 1900, w, h, wa), (3240, 1780));
}

#[test]
fn snap_rounds_to_nearest_grid_point() {
    let b = board_with_grid(16);
    assert_eq!(b.snap_point(23, 40), (16, 48));
    let mut off = WidgetBoard::new();
    off.config.snap_to_grid = false;
    assert_eq!(off.snap_point(23, 40), (23, 40));
}

#[test]
fn auto_place_avoids_occupied_rectangles() {
    let b = board_with_grid(16);
    let wa = Rect::new(0, 0, 1920, 1040);
    let (w, h) = (300, 150);
    // Block the first right-hand slot; the placement must not overlap it.
    let occupied = [Rect::new(1600, 22, 1900, 172)];
    let (x, y) = b.auto_place(w, h, wa, &occupied, 22, 14);
    let placed = Rect::new(x, y, x + w, y + h);
    assert!(!placed.intersects(occupied[0]), "placed at {placed:?}");
    assert!(placed.left >= wa.left && placed.right <= wa.right);
    assert!(placed.top >= wa.top && placed.bottom <= wa.bottom);
}

#[test]
fn auto_place_on_extended_monitor_stays_inside_it() {
    let b = board_with_grid(16);
    let wa = Rect::new(1920, 0, 3840, 1040);
    let (x, y) = b.auto_place(300, 150, wa, &[], 22, 14);
    assert!(x >= wa.left && x + 300 <= wa.right, "x={x}");
    assert!(y >= wa.top && y + 150 <= wa.bottom, "y={y}");
}

#[test]
fn auto_place_always_returns_a_rectangle_inside_a_small_area() {
    let b = WidgetBoard::new();
    let wa = Rect::new(0, 0, 640, 480);
    let (x, y) = b.auto_place(300, 200, wa, &[], 22, 14);
    assert!(x >= 0 && x + 300 <= 640, "x={x}");
    assert!(y >= 0 && y + 200 <= 480, "y={y}");
}
