//! Own shortcuts and rules for windows (src/shell/personal.rs). Nothing here registers keys or moves windows.

use aether_rs::shell::personal::*;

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
