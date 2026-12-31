//! Where a widget stands on a screen of any size: which edges it keeps to, and how far from them.
//!
//! A place in pixels is right on one screen only. A widget in the lower right corner should be there on the next screen
//! too, and when the resolution, the scale or the taskbar changes. Distances are in DIP (pixels at 96 DPI) and are
//! measured in the work area, the part of a screen without the taskbar.
//!
//! `widgets.ini` keeps it in one line: `at=right bottom 24 40` or, on the second screen, `at=left top 24 40 2`.

use crate::Rect;

/// What a widget keeps its distance to, in one direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The left or the upper edge.
    Start,
    /// The middle; the distance is that between both middles.
    Middle,
    /// The right or the lower edge.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub x: Hold,
    pub y: Hold,
    /// In DIP, away from the edge; from the middle to the right and down.
    pub dx: f32,
    pub dy: f32,
    /// 0 = the screen with the desktop's taskbar, otherwise the number of the screen (`aether_core::screens::note`).
    pub screen: i32,
}

impl Hold {
    /// The edge in whose third of the screen the middle of the widget is.
    fn of(from: i32, to: i32, start: i32, end: i32) -> Self {
        let (middle, third) = (from + (to - from) / 2 - start, (end - start) / 3);
        match middle {
            m if m < third => Self::Start,
            m if m > (end - start) - third => Self::End,
            _ => Self::Middle,
        }
    }

    fn distance(self, from: i32, len: i32, start: i32, end: i32, dpi: i32) -> f32 {
        // `place` with a distance of 0 and this one differ by whole pixels: that is what makes both agree.
        let px = from - self.place(0.0, len, start, end, dpi);
        let px = if self == Self::End { -px } else { px };
        px as f32 * 96.0 / dpi.max(1) as f32
    }

    fn place(self, d: f32, len: i32, start: i32, end: i32, dpi: i32) -> i32 {
        let px = (d * dpi as f32 / 96.0).round() as i32;
        match self {
            Self::Start => start + px,
            Self::Middle => start + (end - start - len) / 2 + px,
            Self::End => end - len - px,
        }
    }

    fn name(self, names: [&'static str; 3]) -> &'static str {
        names[self as usize]
    }

    fn read(word: &str, names: [&str; 3]) -> Option<Self> {
        let n = names.iter().position(|n| word.eq_ignore_ascii_case(n))?;
        Some([Self::Start, Self::Middle, Self::End][n])
    }
}

const ACROSS: [&str; 3] = ["left", "center", "right"];
const DOWN: [&str; 3] = ["top", "center", "bottom"];
/// Further from its edge than any screen is wide: a mistake in the file.
const FARTHEST: f32 = 20_000.0;

impl Anchor {
    /// The one that puts a widget exactly where it is now.
    pub fn of(r: Rect, area: Rect, dpi: i32, screen: i32) -> Self {
        let x = Hold::of(r.left, r.right, area.left, area.right);
        let y = Hold::of(r.top, r.bottom, area.top, area.bottom);
        Self {
            x,
            y,
            dx: x.distance(r.left, r.width(), area.left, area.right, dpi),
            dy: y.distance(r.top, r.height(), area.top, area.bottom, dpi),
            screen,
        }
    }

    /// The upper left corner of a widget of this size, in pixels.
    pub fn place(&self, w: i32, h: i32, area: Rect, dpi: i32) -> (i32, i32) {
        (self.x.place(self.dx, w, area.left, area.right, dpi), self.y.place(self.dy, h, area.top, area.bottom, dpi))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let (x, y) = (Hold::read(words.next()?, ACROSS)?, Hold::read(words.next()?, DOWN)?);
        let mut far = || words.next()?.parse::<f32>().ok().filter(|d| d.abs() <= FARTHEST);
        let (dx, dy) = (far()?, far()?);
        let screen = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Some(Self { x, y, dx, dy, screen })
    }
}

impl std::fmt::Display for Anchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Hundredths of a DIP are far less than half a pixel at any scale, so nothing moves when it is read again.
        let short = |d: f32| (d * 100.0).round() / 100.0 + 0.0;
        write!(f, "{} {} {} {}", self.x.name(ACROSS), self.y.name(DOWN), short(self.dx), short(self.dy))?;
        if self.screen != 0 {
            write!(f, " {}", self.screen)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1920, 1032);

    #[test]
    fn nothing_moves_on_the_same_screen_by_a_single_pixel() {
        for dpi in [96, 120, 144, 168, 192, 240, 288] {
            for area in [AREA, Rect::new(-2560, 37, 0, 1401)] {
                for (w, h) in [(150, 150), (301, 147), (633, 95)] {
                    for n in 0..200 {
                        let (x, y) = (area.left + n * (area.width() - w) / 199, area.top + n * (area.height() - h) / 199);
                        let at = Anchor::of(Rect::new(x, y, x + w, y + h), area, dpi, 0);
                        assert_eq!(at.place(w, h, area, dpi), (x, y));
                        let read = Anchor::parse(&at.to_string()).unwrap();
                        assert_eq!(read.place(w, h, area, dpi), (x, y), "{at} at {dpi}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_corner_stays_a_corner_on_another_screen_and_scale() {
        let at = Anchor::of(Rect::new(1596, 862, 1896, 1012), AREA, 96, 0);
        assert_eq!(at.to_string(), "right bottom 24 20");
        // 200 %: everything is twice as large, also the distance.
        assert_eq!(at.place(600, 300, Rect::new(0, 0, 2560, 1528), 192), (2560 - 600 - 48, 1528 - 300 - 40));
    }

    #[test]
    fn what_is_in_the_middle_stays_there() {
        let at = Anchor::of(Rect::new(810, 24, 1110, 174), AREA, 96, 0);
        assert_eq!(at.to_string(), "center top 0 24");
        assert_eq!(at.place(300, 150, Rect::new(0, 0, 1366, 728), 96), (533, 24));
    }

    #[test]
    fn only_a_whole_line_is_read() {
        assert_eq!(Anchor::parse("right bottom 24 40.5 2").map(|a| (a.x, a.dy, a.screen)), Some((Hold::End, 40.5, 2)));
        assert_eq!(Anchor::parse("left top 1 1 2147418112").map(|a| a.screen), Some(2_147_418_112));
        for bad in ["", "right", "right bottom", "right bottom 24", "bottom right 1 1", "left top nan 0", "left top 1e9 0"] {
            assert!(Anchor::parse(bad).is_none(), "{bad}");
        }
    }
}
