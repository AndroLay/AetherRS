//! Tests of `w12_dock_pick`.
use aether_rs::dock_logic::{w12_dock_pick, W12DK_LAUNCH, W12DK_MINIMIZE};

// Win+1..9 on a dock program: activate, next window, minimize, or start.
#[test]
fn pick_works() {
    assert_eq!(w12_dock_pick(0, -1), W12DK_LAUNCH, "no window: start the program");
    assert_eq!(w12_dock_pick(0, 0), W12DK_LAUNCH, "the index does not matter without a window");
    assert_eq!(w12_dock_pick(1, -1), 0, "one window, not active: activate it");
    assert_eq!(w12_dock_pick(1, 0), W12DK_MINIMIZE, "one window, active already: minimize it");
    assert_eq!(w12_dock_pick(3, -1), 0, "none is active: the first window");
    assert_eq!(w12_dock_pick(3, 0), 1, "the program's next window");
    assert_eq!(w12_dock_pick(3, 1), 2);
    assert_eq!(w12_dock_pick(3, 2), 0, "wraps around to the first window");
    assert_eq!(w12_dock_pick(2, 5), 0, "an index outside the list counts as not active");
}
