//! Photos geometry: EXIF orientation, fit zoom, pan limits and zoom about a point.

use aether_rs::photos::geom::{clamp_pan, drag_crop, fit_zoom, orient_turns, zoom_about};

#[test]
fn exif_orientation_maps_to_turns_and_mirror() {
    assert_eq!(orient_turns(1, 0), (0, false));
    assert_eq!(orient_turns(2, 0), (0, true));
    assert_eq!(orient_turns(3, 0), (2, false));
    assert_eq!(orient_turns(4, 0), (2, true));
    assert_eq!(orient_turns(5, 0), (3, true));
    assert_eq!(orient_turns(6, 0), (1, false));
    assert_eq!(orient_turns(7, 0), (1, true));
    assert_eq!(orient_turns(8, 0), (3, false));
    // Unknown values are treated as normal.
    assert_eq!(orient_turns(0, 0), (0, false));
    assert_eq!(orient_turns(9, 0), (0, false));
}

#[test]
fn user_rotation_adds_to_exif_and_wraps() {
    assert_eq!(orient_turns(6, 1), (2, false));
    assert_eq!(orient_turns(8, 1), (0, false));
    assert_eq!(orient_turns(1, 3), (3, false));
    // Mirror is kept when the user rotates.
    assert_eq!(orient_turns(7, 2), (3, true));
}

#[test]
fn fit_zoom_shrinks_but_never_enlarges() {
    assert!((fit_zoom(4000.0, 3000.0, 800.0, 600.0) - 0.2).abs() < 1e-6);
    assert!((fit_zoom(4000.0, 1000.0, 800.0, 600.0) - 0.2).abs() < 1e-6);
    assert_eq!(fit_zoom(100.0, 100.0, 800.0, 600.0), 1.0);
    // A zero-sized viewport still gives a usable, non-zero zoom.
    assert!(fit_zoom(100.0, 100.0, 0.0, 0.0) > 0.0);
}

#[test]
fn pan_is_limited_only_when_the_picture_overflows() {
    // Fits: no pan at all.
    assert_eq!(clamp_pan(300.0, 800.0, 50.0), 0.0);
    // Overflows by 200 px: pan may go 100 px either way.
    assert_eq!(clamp_pan(1000.0, 800.0, 500.0), 100.0);
    assert_eq!(clamp_pan(1000.0, 800.0, -500.0), -100.0);
    assert_eq!(clamp_pan(1000.0, 800.0, 30.0), 30.0);
}

#[test]
fn zoom_keeps_the_point_under_the_cursor_fixed() {
    let mid = (400.0, 300.0);
    let at = (550.0, 220.0);
    let (old, new) = (1.0_f32, 2.5_f32);
    let pan = (10.0, -20.0);
    let pan2 = zoom_about(old, new, pan, mid, at);
    // The picture point under `at` before the zoom: (at - centre) / old.
    let q = ((at.0 - (mid.0 + pan.0)) / old, (at.1 - (mid.1 + pan.1)) / old);
    // After the zoom it must still be drawn at `at`.
    let screen = (mid.0 + pan2.0 + q.0 * new, mid.1 + pan2.1 + q.1 * new);
    assert!((screen.0 - at.0).abs() < 1e-3);
    assert!((screen.1 - at.1).abs() < 1e-3);
}

#[test]
fn zoom_about_centre_does_not_pan() {
    let mid = (400.0, 300.0);
    let (px, py) = zoom_about(1.0, 3.0, (0.0, 0.0), mid, mid);
    assert!(px.abs() < 1e-4 && py.abs() < 1e-4);
}

#[test]
fn a_dragged_crop_frame_stays_in_the_picture() {
    use aether_rs::photos::CropHandle::*;
    let orig = [0.2, 0.2, 0.6, 0.6];
    let near = |a: [f32; 4], b: [f32; 4]| assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5), "{a:?} instead of {b:?}");
    near(drag_crop(Left, orig, -0.1, 0.5), [0.1, 0.2, 0.6, 0.6]);
    // Never past the edge, never narrower than 5 %.
    near(drag_crop(TopLeft, orig, -1.0, 1.0), [0.0, 0.55, 0.6, 0.6]);
    near(drag_crop(BottomRight, orig, 1.0, -1.0), [0.2, 0.2, 1.0, 0.25]);
    // Moving keeps the size.
    near(drag_crop(Move, orig, 1.0, -1.0), [0.6, 0.0, 1.0, 0.4]);
}
