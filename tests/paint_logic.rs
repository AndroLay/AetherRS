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
