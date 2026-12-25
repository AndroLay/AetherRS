//! When the live wallpaper stands still. It is the only part of AetherRS that would work all the time, so it works only
//! while somebody can see it and the power comes from the wall. The rules are here without a window, so they can be tried.

/// What the PC is doing, as far as it matters here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub locked: bool,
    pub screen_off: bool,
    /// A window fills its whole screen: a game or a film.
    pub full_screen: bool,
    /// On every screen a window covers the desktop.
    pub covered: bool,
    pub on_battery: bool,
    /// Windows saves energy.
    pub saver: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Locked,
    ScreenOff,
    FullScreen,
    Covered,
    Battery,
    Saver,
    /// The user stopped it.
    Paused,
}

/// Why it stands still; `None` = it moves. `battery_too` = the user wants it on battery as well.
pub fn rest(s: &Seen, battery_too: bool) -> Option<Why> {
    [
        (s.locked, Why::Locked),
        (s.screen_off, Why::ScreenOff),
        (s.full_screen, Why::FullScreen),
        (s.covered, Why::Covered),
        (s.saver, Why::Saver),
        (s.on_battery && !battery_too, Why::Battery),
    ]
    .into_iter()
    .find(|w| w.0)
    .map(|w| w.1)
}

/// (left, top, right, bottom)
pub type Area = (i32, i32, i32, i32);

/// Does `win` hide the desktop on `screen`? A thin edge that stays visible (a rounded corner, the gap of a floating
/// taskbar) is not worth moving for.
pub fn hides(win: Area, screen: Area, most_free: i64) -> bool {
    let (w, h) = ((win.2.min(screen.2) - win.0.max(screen.0)).max(0) as i64, (win.3.min(screen.3) - win.1.max(screen.1)).max(0) as i64);
    let all = (screen.2 - screen.0) as i64 * (screen.3 - screen.1) as i64;
    all > 0 && (all - w * h) * 100 <= all * most_free
}

/// Is every screen hidden by one window?
pub fn all_hidden(windows: &[Area], screens: &[Area]) -> bool {
    !screens.is_empty() && screens.iter().all(|s| windows.iter().any(|w| hides(*w, *s, 12)))
}

/// Which part of a picture of `w` x `h` fills `tw` x `th` without empty edges: (left, top, right, bottom) from 0 to 1.
pub fn fill(w: u32, h: u32, tw: u32, th: u32) -> (f32, f32, f32, f32) {
    if w == 0 || h == 0 || tw == 0 || th == 0 {
        return (0.0, 0.0, 1.0, 1.0);
    }
    let (have, want) = (w as f32 / h as f32, tw as f32 / th as f32);
    let (x, y) = if have > want { (want / have, 1.0) } else { (1.0, have / want) };
    ((1.0 - x) / 2.0, (1.0 - y) / 2.0, (1.0 + x) / 2.0, (1.0 + y) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_moves_only_when_it_is_seen_and_plugged_in() {
        assert_eq!(rest(&Seen::default(), false), None);
        for (s, why) in [
            (Seen { locked: true, ..Default::default() }, Why::Locked),
            (Seen { screen_off: true, ..Default::default() }, Why::ScreenOff),
            (Seen { full_screen: true, ..Default::default() }, Why::FullScreen),
            (Seen { covered: true, ..Default::default() }, Why::Covered),
            (Seen { saver: true, ..Default::default() }, Why::Saver),
            (Seen { on_battery: true, ..Default::default() }, Why::Battery),
        ] {
            assert_eq!(rest(&s, false), Some(why));
        }
        assert_eq!(rest(&Seen { on_battery: true, ..Default::default() }, true), None);
        assert_eq!(rest(&Seen { on_battery: true, saver: true, ..Default::default() }, true), Some(Why::Saver));
    }

    #[test]
    fn a_large_window_hides_the_desktop_and_a_small_one_does_not() {
        let screen = (0, 0, 1920, 1200);
        assert!(all_hidden(&[(0, 0, 1920, 1200)], &[screen]));
        assert!(all_hidden(&[(-8, -8, 1928, 1112)], &[screen]), "maximized above a taskbar");
        assert!(!all_hidden(&[(100, 100, 1500, 1000)], &[screen]));
        assert!(!all_hidden(&[(0, 0, 960, 1200), (960, 0, 1920, 1200)], &[screen]), "two halves: the gap can be seen");
        let second = (1920, 0, 3840, 1080);
        assert!(!all_hidden(&[(0, 0, 1920, 1200)], &[screen, second]), "the other screen can be seen");
        assert!(!all_hidden(&[], &[]));
    }

    #[test]
    fn a_video_fills_the_screen_without_empty_edges() {
        assert_eq!(fill(1920, 1080, 1280, 720), (0.0, 0.0, 1.0, 1.0));
        let (l, t, r, b) = fill(1920, 1080, 1920, 1200); // a taller screen: something is cut off at the sides
        assert!((l - 0.05).abs() < 1e-3 && (r - 0.95).abs() < 1e-3 && t == 0.0 && b == 1.0);
        let (l, t, r, b) = fill(1080, 1920, 1920, 1080); // an upright video: above and below
        assert!(l == 0.0 && r == 1.0 && t > 0.3 && b < 0.7);
        assert_eq!(fill(0, 0, 10, 10), (0.0, 0.0, 1.0, 1.0));
    }
}
