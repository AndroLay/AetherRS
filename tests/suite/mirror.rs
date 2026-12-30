//! The taskbar on every screen (src/shell/mirror.rs): where it goes on a screen of another size.

use aether_rs::features::dock::mirror::place_on;

const MAIN: [i32; 4] = [0, 0, 1920, 1200];

#[test]
fn a_dock_stays_in_the_middle_at_the_bottom() {
    let dock = [460, 1128, 1460, 1188];
    assert_eq!(place_on(dock, MAIN, [1920, 0, 4480, 1440]), (2700, 1368));
    assert_eq!(place_on(dock, MAIN, [-1920, 120, 0, 1200]), (-1460, 1128));
}

#[test]
fn a_bar_over_the_whole_width() {
    let bar = [0, 1152, 1920, 1200];
    assert_eq!(place_on(bar, MAIN, [1920, 0, 3840, 1200]), (1920, 1152));
    // On a wider screen it is in the middle, on a narrower one it begins at the left.
    assert_eq!(place_on(bar, MAIN, [1920, 0, 4480, 1440]), (2240, 1392));
    assert_eq!(place_on(bar, MAIN, [1920, 0, 3200, 1024]), (1920, 976));
}

#[test]
fn a_bar_at_the_top_stays_at_the_top() {
    assert_eq!(place_on([0, 0, 1920, 38], MAIN, [0, -1080, 1920, 0]), (0, -1080));
    assert_eq!(place_on([600, 12, 1320, 66], MAIN, [1920, 0, 3840, 1080]), (2520, 12));
}

#[test]
fn a_part_never_leaves_the_screen() {
    let tray = [1500, 1130, 1880, 1184];
    let (x, _) = place_on(tray, MAIN, [1920, 0, 2720, 600]);
    assert!(x >= 1920 && x + 380 <= 2720);
}
