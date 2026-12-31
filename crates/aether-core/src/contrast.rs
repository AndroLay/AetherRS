//! The contrast themes of Windows. While one is on, everything is drawn with the few colors the user chose there: a
//! ground, writing on it, and one mark for what is selected.
//!
//! A `Canvas` does it by itself: it knows what a color is for from where it is used, and writing takes the color that can
//! be read best on what lies below it. Windows drawn with Direct2D take the colors from `now` for their own table.

use std::cell::Cell;
use std::time::Instant;

use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, SYS_COLOR_INDEX,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

use crate::canvas::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contrast {
    pub ground: Color,
    pub ink: Color,
    /// Behind what is selected or can be pressed first.
    pub mark: Color,
    pub on_mark: Color,
    /// Writing on something that can't be used now.
    pub faint: Color,
}

/// What becomes of a shape that is filled with one color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Nothing,
    /// Hardly visible, but it may catch the mouse: drawn as it is.
    AsItIs,
    /// Only a line around it, because one looked through it before.
    Ring(Color),
    Plain(Color),
    /// The color inside, and a thin line around it.
    Framed(Color, Color),
}

thread_local! {
    static KEPT: Cell<Option<(Instant, Option<Contrast>)>> = const { Cell::new(None) };
}

/// The colors of the contrast theme, or `None` when there is none. Windows is asked a few times a second at most.
pub fn now() -> Option<Contrast> {
    let here = Instant::now();
    if let Some((_, c)) = KEPT.with(Cell::get).filter(|k| here.duration_since(k.0).as_millis() < 120) {
        return c;
    }
    let c = is_on().then(|| Contrast {
        ground: sys(COLOR_WINDOW),
        ink: sys(COLOR_WINDOWTEXT),
        mark: sys(COLOR_HIGHLIGHT),
        on_mark: sys(COLOR_HIGHLIGHTTEXT),
        faint: sys(COLOR_GRAYTEXT),
    });
    KEPT.with(|k| k.set(Some((here, c))));
    c
}

/// Whether a contrast theme is on now.
pub fn is_on() -> bool {
    let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let to = std::ptr::from_mut(&mut hc).cast();
    // SAFETY: fills the local structure, whose size was given.
    let asked = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, Some(to), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    asked.is_ok() && (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
}

/// Dark or light, as far as a contrast theme decides it. Whoever asks takes on a new look, so Windows is asked anew.
pub fn dark() -> Option<bool> {
    KEPT.with(|k| k.set(None));
    now().map(|c| c.is_dark())
}

fn sys(which: SYS_COLOR_INDEX) -> Color {
    // SAFETY: only a question to Windows.
    let c = unsafe { GetSysColor(which) };
    crate::canvas::rgb(c as u8, (c >> 8) as u8, (c >> 16) as u8)
}

/// How bright a color looks, 0 to 1.
fn light(c: Color) -> f32 {
    let f = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

/// How well one can be read on the other: 1 not at all, 21 best.
fn apart(a: Color, b: Color) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn gray(c: Color) -> f32 {
    (c.r + c.g + c.b) / 3.0
}

fn near(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 0.03
}

/// A color for a window that keeps its own as 0xRRGGBB: `usual`, or the one that `pick` takes from the contrast theme.
pub fn rgb(usual: u32, pick: impl Fn(&Contrast) -> Color) -> u32 {
    now().map_or(usual, |c| hex(pick(&c)))
}

/// The same for colors as 0xBBGGRR, the way Windows has them.
pub fn bgr(usual: u32, pick: impl Fn(&Contrast) -> Color) -> u32 {
    now().map_or(usual, |c| {
        let c = hex(pick(&c));
        (c & 0xFF) << 16 | c & 0xFF00 | c >> 16
    })
}

/// As 0xRRGGBB.
pub fn hex(c: Color) -> u32 {
    let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    f(c.r) << 16 | f(c.g) << 8 | f(c.b)
}

fn mix(a: Color, b: Color, part: f32) -> Color {
    let f = |a: f32, b: f32| a + (b - a) * part;
    Color { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b), a: 1.0 }
}

impl Contrast {
    /// The ground with some ink in it, for what lies below the pointer. The ink can still be read on it.
    pub fn soft(&self, part: f32) -> Color {
        mix(self.ground, self.ink, part)
    }

    /// Behind something chosen on which the usual ink stays.
    pub fn chosen(&self) -> Color {
        mix(self.ground, self.mark, 0.3)
    }

    pub fn is_dark(&self) -> bool {
        light(self.ground) < 0.4
    }

    /// `c`, or the ink when `c` can't be read on the ground.
    pub fn readable(&self, c: Color) -> Color {
        if apart(c, self.ground) >= 4.5 { c } else { self.ink }
    }

    /// The color for writing and signs on `under`.
    pub fn ink_on(&self, under: Color) -> Color {
        let better = |a: Color, b: Color| if apart(b, under) > apart(a, under) { b } else { a };
        // The usual color stays as long as it can be read well, then the one that the theme has for its mark.
        let clear = [self.ink, self.on_mark].into_iter().find(|c| apart(*c, under) >= 4.5);
        clear.unwrap_or_else(|| better(better(self.ink, self.on_mark), self.ground))
    }

    /// The color of a line that was meant to be `c`.
    pub fn line(&self, c: Color) -> Color {
        if near(c, self.mark) { self.mark } else { self.ink }
    }

    /// What a filled shape becomes. `base` is the ground the window thinks it has, `under` what lies there now, `thin` a
    /// shape that is only a line.
    pub fn shape(&self, c: Color, base: Color, under: Color, thin: bool) -> Shape {
        let solid = Color { a: 1.0, ..c };
        let colorful = c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b) > 0.22;
        let from_base = |v: f32| (gray(base) + (v - gray(base)) * c.a - gray(base)).abs();
        match () {
            _ if c.a < 0.025 => Shape::AsItIs,
            // A breath of the accent color over everything.
            _ if near(solid, self.mark) && c.a < 0.05 => Shape::Nothing,
            _ if near(solid, self.mark) => if c.a >= 0.5 { Shape::Plain(self.mark) } else { Shape::Ring(self.mark) },
            _ if thin => Shape::Plain(self.ink_on(under)),
            // A color that tells something of its own: a sample, a warning, somebody's calendar.
            _ if colorful && c.a >= 0.5 => Shape::Framed(solid, self.ink),
            _ if colorful => Shape::Ring(self.ink),
            // A shadow, or the veil behind a question.
            _ if c.a < 0.99 && gray(c) < 0.05 && gray(base) < 0.5 => Shape::Nothing,
            _ if from_base(gray(c)) > 0.45 => Shape::Plain(self.ink_on(under)),
            _ if from_base(gray(c)) < 0.004 => Shape::Plain(self.ground),
            _ if c.a < 0.5 => Shape::Ring(self.ink),
            _ => Shape::Framed(self.ground, self.ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::rgb;

    /// The four themes of Windows 11: ground, ink, mark, on mark.
    fn themes() -> [Contrast; 4] {
        let one = |g: [u8; 3], i: [u8; 3], m: [u8; 3], o: [u8; 3]| {
            let c = |c: [u8; 3]| rgb(c[0], c[1], c[2]);
            Contrast { ground: c(g), ink: c(i), mark: c(m), on_mark: c(o), faint: c([166, 166, 166]) }
        };
        [
            one([32, 32, 32], [255, 255, 255], [142, 227, 240], [38, 59, 80]),
            one([255, 250, 239], [61, 61, 61], [144, 57, 9], [255, 245, 227]),
            one([45, 50, 54], [255, 255, 255], [161, 191, 222], [33, 45, 59]),
            one([0, 0, 0], [255, 255, 255], [214, 180, 253], [43, 43, 43]),
        ]
    }

    #[test]
    fn writing_can_be_read_on_everything() {
        for t in themes() {
            for under in [t.ground, t.mark] {
                assert!(apart(t.ink_on(under), under) >= 4.5, "{t:?} on {under:?}");
            }
            // On colors of somebody's own choice at least large writing.
            for under in [rgb(196, 43, 28), rgb(26, 148, 92), rgb(245, 190, 74), rgb(59, 130, 246)] {
                assert!(apart(t.ink_on(under), under) >= 3.0, "{t:?} on {under:?}");
            }
        }
    }

    #[test]
    fn ink_stays_readable_on_soft_grounds() {
        for t in themes() {
            for under in [t.soft(0.12), t.soft(0.2), t.chosen()] {
                assert!(apart(t.ink, under) >= 4.5, "{t:?} on {under:?}");
            }
            assert!(apart(t.readable(rgb(111, 220, 140)), t.ground) >= 4.5);
        }
    }

    #[test]
    fn shapes_keep_their_meaning() {
        let t = themes()[0];
        let base = rgb(33, 34, 40);
        let shape = |c: Color, thin| t.shape(c, base, t.ground, thin);
        let white = |a: f32| Color { a, ..rgb(255, 255, 255) };
        assert_eq!(shape(white(0.07), false), Shape::Ring(t.ink)); // a card
        assert_eq!(shape(white(0.86), false), Shape::Plain(t.ink));
        assert_eq!(shape(rgb(44, 46, 56), false), Shape::Framed(t.ground, t.ink)); // a panel
        assert_eq!(shape(white(0.07), true), Shape::Plain(t.ink)); // a separator
        assert_eq!(shape(white(1.0), false), Shape::Plain(t.ink)); // the knob of a switch
        assert_eq!(shape(t.mark, false), Shape::Plain(t.mark)); // the main button
        assert_eq!(shape(Color { a: 0.2, ..t.mark }, false), Shape::Ring(t.mark)); // what is selected
        assert_eq!(shape(Color { a: 0.6, ..rgb(0, 0, 0) }, false), Shape::Nothing); // a veil
        assert_eq!(shape(rgb(196, 43, 28), false), Shape::Framed(rgb(196, 43, 28), t.ink)); // a warning
        // The knob on a switch that is on lies on the mark.
        assert_eq!(t.shape(white(1.0), base, t.mark, false), Shape::Plain(t.on_mark));
    }
}
