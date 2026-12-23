//! Paint pure-logic tests: temporary save path and undo history limits.

use aether_rs::paint::logic::{blocks_session_end, save_temp_path, undo_drop_count, UNDO_MAX_BYTES, UNDO_MAX_ENTRIES};
use std::path::Path;

#[test]
fn temp_path_is_in_same_folder_and_differs_from_target() {
    let target = Path::new("C:/pics/photo.png");
    let tmp = save_temp_path(target);
    assert_eq!(tmp.parent(), target.parent());
    assert_ne!(tmp, target);
    let name = tmp.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(".photo.png."), "name was {name}");
    assert!(name.ends_with(".tmp"));
}

#[test]
fn temp_path_without_parent_stays_relative() {
    let tmp = save_temp_path(Path::new("pic.jpg"));
    assert!(tmp.parent().map_or(true, |p| p.as_os_str().is_empty()));
}

#[test]
fn undo_keeps_everything_under_limits() {
    let sizes = vec![100; 5];
    assert_eq!(undo_drop_count(&sizes, 10, 10_000), 0);
}

#[test]
fn undo_drops_oldest_by_count() {
    let sizes = vec![1; UNDO_MAX_ENTRIES + 3];
    assert_eq!(undo_drop_count(&sizes, UNDO_MAX_ENTRIES, usize::MAX), 3);
}

#[test]
fn undo_drops_oldest_by_bytes() {
    let big = UNDO_MAX_BYTES / 2 + 1;
    let sizes = vec![big, big, big];
    // Two of these would exceed the byte budget, so the two oldest go.
    assert_eq!(undo_drop_count(&sizes, 100, UNDO_MAX_BYTES), 2);
}

#[test]
fn undo_always_keeps_newest_even_if_huge() {
    let sizes = vec![UNDO_MAX_BYTES * 4];
    assert_eq!(undo_drop_count(&sizes, 1, 1), 0);
    let two = vec![UNDO_MAX_BYTES * 4, UNDO_MAX_BYTES * 4];
    assert_eq!(undo_drop_count(&two, 100, 1), 1);
}

#[test]
fn undo_empty_history_drops_nothing() {
    assert_eq!(undo_drop_count(&[], 28, 1), 0);
}

#[test]
fn dirty_picture_blocks_session_end() {
    assert!(blocks_session_end(true));
    assert!(!blocks_session_end(false));
}

#[test]
fn large_pictures_are_allowed_up_to_a_limit() {
    use aether_rs::paint::logic::{fit_size, size_ok, MAX_PIXELS};
    assert!(size_ok(12_000, 8_000));
    assert!(size_ok(32_000, 3_000));
    assert!(!size_ok(40_000, 10));
    assert!(!size_ok(20_000, 20_000));
    assert!(!size_ok(0, 5));
    assert_eq!(fit_size(800, 600), (800, 600));
    let (w, h) = fit_size(20_000, 10_000);
    assert!(w as i64 * h as i64 <= MAX_PIXELS && (w as f32 / h as f32 - 2.0).abs() < 0.01);
}

#[test]
fn only_formats_paint_can_write_are_saved_in_place() {
    use aether_rs::paint::logic::can_write;
    for ok in ["a.png", "a.JPG", "a.jpeg", "a.bmp"] {
        assert!(can_write(Path::new(ok)), "{ok}");
    }
    for no in ["a.gif", "a.webp", "a.heic", "a"] {
        assert!(!can_write(Path::new(no)), "{no}");
    }
}

#[test]
fn only_the_visible_part_is_drawn() {
    use aether_rs::paint::logic::{view_pixels, visible_part};
    // 10000 x 10000 at 200 %, scrolled to the middle of a 800 x 600 window.
    assert_eq!(visible_part(10_000, 10_000, 2.0, -5_000.0, -4_000.0, 800.0, 600.0), Some((2_500, 2_000, 400, 300)));
    // Smaller than the window: all of it.
    assert_eq!(visible_part(100, 50, 1.0, 300.0, 200.0, 800.0, 600.0), Some((0, 0, 100, 50)));
    assert_eq!(visible_part(100, 50, 1.0, 900.0, 0.0, 800.0, 600.0), None);
    // Exact pixels at full size, averages when shrinking.
    let px: Vec<u32> = (0..16).map(|i| 0xFF00_0000 | i * 0x10).collect();
    assert_eq!(view_pixels(&px, 4, 1, 1, 2, 2, 2, 2), [px[5], px[6], px[9], px[10]]);
    let half = view_pixels(&[0xFF00_0000, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFF00_0000], 2, 0, 0, 2, 2, 1, 1);
    assert_eq!(half, [0xFF7F_7F7F]);
}
