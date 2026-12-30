//! Icons on the desktop (src/features/desktop/layer.rs): color and transparency from a drawing on black and on white.

use aether_rs::features::desktop::layer::transparency;

/// One color with this transparency, drawn on a ground.
fn on(ground: u32, color: [u32; 3], a: u32) -> u32 {
    color.iter().fold(0, |v, c| v << 8 | (c * a + ground * (255 - a)) / 255)
}

#[test]
fn both_grounds_together_tell_what_was_drawn() {
    let cases = [([255, 255, 255], 255), ([0, 0, 0], 255), ([200, 40, 10], 128), ([255, 255, 255], 38), ([9, 9, 9], 0)];
    let mut black: Vec<u32> = cases.iter().map(|c| on(0, c.0, c.1)).collect();
    let white: Vec<u32> = cases.iter().map(|c| on(255, c.0, c.1)).collect();
    transparency(&mut black, &white);
    for (got, (color, a)) in black.iter().zip(cases) {
        assert!((got >> 24).abs_diff(a) <= 2, "transparency {} instead of {a}", got >> 24);
        for (i, c) in color.iter().enumerate() {
            let v = got >> (16 - 8 * i) & 0xFF;
            assert!(v <= got >> 24 && v.abs_diff(c * a / 255) <= 2, "color {v} for {c} at {a}");
        }
    }
    assert_eq!(black[4], 0, "nothing was drawn there");
}
