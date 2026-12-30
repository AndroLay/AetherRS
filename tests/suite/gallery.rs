//! Settings > Background: which pictures are offered, and in which order. Nothing here changes the background.

use aether_rs::aether_settings::model::{gallery::*, pages, win_bg::with_newest, Kind};
use std::path::{Path, PathBuf};

#[test]
fn the_newest_picture_comes_first_and_only_once() {
    let old: Vec<PathBuf> = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"].iter().map(PathBuf::from).collect();
    let names = |v: Vec<PathBuf>| v.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
    assert_eq!(names(with_newest(&old, Path::new("x.jpg"))), "x.jpg a.jpg b.jpg c.jpg d.jpg");
    assert_eq!(names(with_newest(&old, Path::new("C.JPG"))), "C.JPG a.jpg b.jpg d.jpg e.jpg");
    assert_eq!(names(with_newest(&[], Path::new("x.jpg"))), "x.jpg");
}

#[test]
fn every_motif_is_shown_before_its_variants() {
    assert_eq!(in_turn(vec![vec![1, 2, 3], vec![10], vec![20, 21]]), [1, 10, 20, 2, 21, 3]);
    assert!(in_turn::<u8>(vec![]).is_empty());
}

#[test]
fn background_has_its_own_page() {
    let all = pages();
    let p = all.iter().find(|p| p.id == "background").expect("the page exists");
    assert_eq!(p.items.iter().filter(|i| matches!(i.kind, Kind::Gallery)).count(), 1);
}
