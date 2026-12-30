//! Own shortcuts and rules for windows (features/personal, features/snap/rules.rs). Nothing here registers keys or moves windows.

use aether_shell_core::personal_cfg::*;
use aether_rs::features::snap::tiling::{cells, moved_edge, turns, Layout};

const ALT: u32 = 1;
const CTRL: u32 = 2;
const SHIFT: u32 = 4;
const WIN: u32 = 8;

#[test]
fn shortcuts_survive_their_text() {
    for (m, vk, t) in [(CTRL | ALT, 0x54, "Ctrl+Alt+T"), (WIN | SHIFT, 0x70, "Win+Shift+F1"), (WIN, 0x25, "Win+Left"), (CTRL | SHIFT, 0xBB, "Ctrl+Shift+Plus")] {
        assert_eq!(keys_text(m, vk).as_deref(), Some(t));
        assert_eq!(keys_parse(t), Some((m, vk)));
    }
    assert_eq!(keys_parse("ctrl + alt + t"), Some((CTRL | ALT, 0x54)));
    assert_eq!(keys_parse("Ctrl+Alt"), None);
    assert_eq!(keys_parse("Ctrl+A+B"), None);
    assert_eq!(keys_parse("Ctrl+Hello"), None);
    assert_eq!(keys_parse(""), None);
    assert_eq!(keys_text(CTRL, 0x07), None);
}

#[test]
fn keys_that_programs_need_stay_free() {
    assert!(!keys_allowed(CTRL, 0x43), "Ctrl+C");
    assert!(!keys_allowed(0, 0x41));
    assert!(!keys_allowed(SHIFT, 0x41));
    assert!(!keys_allowed(ALT, 0x73), "Alt+F4");
    assert!(!keys_allowed(CTRL | ALT, 0x2E), "Ctrl+Alt+Delete");
    assert!(!keys_allowed(0, 0x74), "F5");
    assert!(keys_allowed(CTRL | ALT, 0x54));
    assert!(keys_allowed(WIN, 0x4A));
    assert!(keys_allowed(CTRL, 0x7B));
}

#[test]
fn rules_survive_their_line() {
    for r in [
        Rule { exe: "notepad.exe".into(), place: Place::Part([0.0, 0.0, 0.5, 1.0]), screen: 2, on_top: true },
        Rule { exe: "zen.exe".into(), place: Place::Max, screen: 0, on_top: false },
        Rule { exe: "a b.exe".into(), place: Place::Free, screen: 1, on_top: true },
    ] {
        assert_eq!(Rule::read(&r.line()), Some(r));
    }
}

#[test]
fn a_broken_rule_never_loses_a_window() {
    for l in ["", "# comment|max|0|0", "x.exe", "x.exe|0,0,0.05,1|0|0", "x.exe|0.5,0,0.2,1|0|0", "x.exe|-1,0,1,1|0|0", "x.exe|0,0,NaN,1|0|0", "C:\\x.exe|max|0|0", "x.exe|0,0,1|0|0"] {
        assert_eq!(Rule::read(l), None, "{l}");
    }
}

#[test]
fn places_are_parts_of_the_screen() {
    assert_eq!(part_of([0, 0, 960, 1100], [0, 0, 1920, 1100]), [0.0, 0.0, 0.5, 1.0]);
    // A little outside, as windows often are, and on a second screen to the left.
    assert_eq!(part_of([-1928, -8, -960, 1108], [-1920, 0, 0, 1100]), [0.0, 0.0, 0.5, 1.0]);
}

#[test]
fn accent_choices() {
    use aether_core::app_frame::accent_choice;
    assert_eq!(accent_choice(""), 0);
    assert_eq!(accent_choice("windows"), 0x0200_0000);
    assert_eq!(accent_choice("3B82F6"), 0x013B_82F6);
    assert_eq!(accent_choice("#3b82f6"), 0x013B_82F6);
    assert_eq!(accent_choice("zzzzzz"), 0);
}

#[test]
fn arranged_windows_fill_the_screen_without_overlapping() {
    for layout in [Layout::Grid, Layout::Main, Layout::Columns] {
        for tall in [false, true] {
            for n in 0..=12 {
                let c = cells(layout, n, 0.6, tall);
                assert_eq!(c.len(), n);
                let area: f32 = c.iter().map(|c| (c[2] - c[0]) * (c[3] - c[1])).sum();
                assert!(n == 0 || (area - 1.0).abs() < 0.001, "{layout:?} {n}: {area}");
                for (i, a) in c.iter().enumerate() {
                    for b in &c[i + 1..] {
                        let (x, y) = (a[2].min(b[2]) - a[0].max(b[0]), a[3].min(b[3]) - a[1].max(b[1]));
                        assert!(x < 0.001 || y < 0.001, "{layout:?} {n}: {a:?} {b:?}");
                    }
                }
            }
        }
    }
    assert_eq!(cells(Layout::Main, 2, 0.6, false), [[0.0, 0.0, 0.6, 1.0], [0.6, 0.0, 1.0, 1.0]]);
    assert_eq!(cells(Layout::Main, 1, 0.6, false), [[0.0, 0.0, 1.0, 1.0]]);
}

#[test]
fn windows_keep_their_turn_whatever_is_in_front() {
    let all = |_: isize| true;
    let first = turns(&[], &[3, 1, 2], &all);
    assert_eq!(first, [3, 1, 2]);
    assert_eq!(turns(&first, &[2, 3, 1], &all), first);
    // A minimized window (not in the list) keeps its turn, a new one comes last, one that is gone is forgotten.
    assert_eq!(turns(&first, &[9, 2, 3], &|w| w != 1), [3, 2, 9]);
}

#[test]
fn the_edge_of_the_large_window_follows_the_mouse() {
    assert_eq!(moved_edge(true, [0, 600], [0, 500], [0, 1000]), Some(0.5));
    assert_eq!(moved_edge(false, [600, 1000], [700, 1000], [0, 1000]), Some(0.7));
    assert_eq!(moved_edge(true, [0, 600], [0, 604], [0, 1000]), None);
    assert_eq!(moved_edge(true, [0, 600], [0, 990], [0, 1000]), Some(0.8));
}
