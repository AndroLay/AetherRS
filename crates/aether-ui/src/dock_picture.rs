//! A small picture of a dock with a given look. Edit mode shows its styles with it and the Store its packages, so a
//! style looks the same in both places before it is used.

use aether_core::canvas::{Canvas, Color, Rect};

/// What the picture is painted on: the canvas of the shell or the Direct2D surface of an app.
pub trait Ground {
    fn fill(&self, r: Rect, rad: f32, c: Color);
    fn stroke(&self, r: Rect, rad: f32, c: Color, w: f32);
}

impl Ground for Canvas {
    fn fill(&self, r: Rect, rad: f32, c: Color) {
        Canvas::fill(self, r, rad, c);
    }
    fn stroke(&self, r: Rect, rad: f32, c: Color, w: f32) {
        Canvas::stroke(self, r, rad, c, w);
    }
}

impl Ground for crate::DrawCtx {
    fn fill(&self, r: Rect, rad: f32, c: Color) {
        self.fill_rounded(own_rect(r), rad, own_color(c));
    }
    fn stroke(&self, r: Rect, rad: f32, c: Color, w: f32) {
        self.stroke_rounded(own_rect(r), rad, own_color(c), w);
    }
}

fn own_rect(r: Rect) -> crate::Rect {
    crate::Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn own_color(c: Color) -> crate::Color {
    crate::Color { r: c.r, g: c.g, b: c.b, a: c.a }
}

/// The parts of a look that can be seen in a small picture. The numbers are those of the taskbar settings.
#[derive(Clone, Copy, Debug)]
pub struct DockLook {
    /// 0 capsule, 1 shelf, 2 line, 3 tiles, 4 nothing.
    pub shape: i32,
    /// 0 theme, 1 none, 2 thin, 3 bright, 4 accent.
    pub frame: i32,
    /// 0 dot and line, 1 dot, 2 line, 3 wide line, 4 dot per window, 5 light, 6 none.
    pub mark: i32,
    /// The mark is on the side of the desktop.
    pub mark_up: bool,
    /// Percent.
    pub corners: i32,
    pub opacity: i32,
    pub icons: i32,
    pub thick: i32,
    /// How large the largest icon gets, in percent; 100 = no magnification.
    pub zoom: i32,
    pub distance: i32,
    pub space: i32,
    /// Its own color; `None` = the color of the theme.
    pub color: Option<u32>,
}

impl DockLook {
    /// From the taskbar settings; `v` gives the value of a key of settings.ini.
    pub fn read(v: impl Fn(&str) -> i32) -> Self {
        Self {
            shape: v("barshape"),
            frame: v("barframe"),
            mark: v("barmark"),
            mark_up: v("barmarkside") == 1,
            corners: v("barcorners"),
            // 3 = nothing shows through.
            opacity: if v("tbstyle") == 3 { 100 } else { v("tbopacity") },
            icons: v("bariconsize"),
            thick: v("barsize"),
            zoom: if v("barzoom") == 2 { v("barzoom_max") } else { 100 },
            distance: v("bardist"),
            space: v("barspace"),
            color: (v("tbcolormode") == 2).then(|| v("tbcolor") as u32),
        }
    }
}

/// Colors that differ from one picture to the next as those of real apps do.
const ICONS: [u32; 5] = [0x4F8EF7, 0xF2A541, 0x34C38F, 0xE5647A, 0x8E7CF0];

fn rgb(v: u32, a: f32) -> Color {
    let part = |s: u32| ((v >> s) & 0xFF) as f32 / 255.0;
    Color { r: part(16), g: part(8), b: part(0), a }
}

/// A piece of wallpaper behind the picture.
pub fn dock_wallpaper(c: &Canvas, r: Rect, dark: bool, a: f32) {
    let (from, to) = if dark { (0x24324F, 0x3D2F57) } else { (0xBFD6F2, 0xE3CFEA) };
    c.fill_across(r, 8.0, rgb(from, a), rgb(to, a));
}

/// Paints this dock at the lower edge of `r`. `a` = how visible it is as a whole.
pub fn dock_picture(c: &impl Ground, r: Rect, look: &DockLook, accent: Color, dark: bool, a: f32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w < 24.0 || h < 16.0 {
        return;
    }
    let u = (h / 62.0).min(w / 130.0).min(3.0);
    let icon = 15.0 * u * look.icons as f32 / 100.0;
    let gap = (4.0 + look.space as f32 * 0.3) * u;
    let thick = 25.0 * u * look.thick as f32 / 100.0;
    // The middle icon is the one under the pointer.
    let grown = |i: usize| match (i as i32 - 2).abs() {
        0 => icon * look.zoom as f32 / 100.0,
        1 => icon * (1.0 + (look.zoom as f32 / 100.0 - 1.0) * 0.45),
        _ => icon,
    };
    let len: f32 = (0..5).map(grown).sum::<f32>() + gap * 4.0;
    let (mid, base) = ((r.left + r.right) / 2.0, r.bottom - (3.0 + look.distance as f32 * 0.35) * u);
    let bar = Rect { left: mid - len / 2.0 - 6.0 * u, top: base - thick, right: mid + len / 2.0 + 6.0 * u, bottom: base };
    let round = look.corners as f32 / 100.0;
    let ground = look.color.map_or(rgb(if dark { 0x14171F } else { 0xF7F8FB }, 1.0), |v| rgb(v, 1.0));
    let ground = Color { a: a * (0.12 + 0.86 * look.opacity as f32 / 100.0), ..ground };
    let edge = match look.frame {
        1 => None,
        3 => Some(Color { r: 1.0, g: 1.0, b: 1.0, a: 0.75 * a }),
        4 => Some(Color { a: 0.95 * a, ..accent }),
        5 => Some(Color { a: 0.7 * a, ..accent }),
        _ => Some(Color { r: 1.0, g: 1.0, b: 1.0, a: if look.frame == 2 { 0.38 } else { 0.2 } * a }),
    };
    let plate = |q: Rect, rad: f32| {
        c.fill(q, rad, ground);
        if let Some(e) = edge {
            c.stroke(q, rad, e, 1.0);
        }
    };
    match look.shape {
        0 => plate(bar, thick * 0.5 * round),
        1 => plate(Rect { top: base - thick * 0.42, ..bar }, thick * 0.21 * round),
        2 => c.fill(Rect { top: base - 2.0, ..bar }, 1.0, Color { a: 0.9 * a, ..accent }),
        _ => {}
    }
    let mut x = mid - len / 2.0;
    for (i, own) in ICONS.iter().enumerate() {
        let s = grown(i);
        // Magnified icons stand on the same line as the others and rise out of the dock.
        let foot = base - (thick - icon) / 2.0;
        let q = Rect { left: x, top: foot - s, right: x + s, bottom: foot };
        if look.shape == 3 {
            let o = 3.0 * u;
            plate(Rect { left: q.left - o, top: base - thick, right: q.right + o, bottom: base }, thick * 0.5 * round);
        }
        c.fill(q, s * 0.26, rgb(*own, a));
        if i == 1 || i == 2 {
            let m = q.left + s / 2.0;
            let under = base - 1.2 * u;
            let dot = |at: f32, wide: f32, high: f32, o: f32| {
                let foot = if look.mark_up { base - thick + 1.2 * u + high } else { under };
                c.fill(Rect { left: at - wide / 2.0, top: foot - high, right: at + wide / 2.0, bottom: foot }, high / 2.0, Color { a: o * a, ..accent });
            };
            match look.mark {
                6 => {}
                1 => dot(m, 2.6 * u, 2.6 * u, 1.0),
                2 => dot(m, 8.0 * u, 1.8 * u, 1.0),
                3 => dot(m, s, 1.8 * u, 1.0),
                4 => {
                    dot(m - 2.2 * u, 2.4 * u, 2.4 * u, 1.0);
                    dot(m + 2.2 * u, 2.4 * u, 2.4 * u, 1.0);
                }
                5 => {
                    dot(m, 13.0 * u, 4.0 * u, 0.25);
                    dot(m, 6.0 * u, 2.0 * u, 0.95);
                }
                _ => dot(m, if i == 2 { 7.0 } else { 2.8 } * u, 2.4 * u, 1.0),
            }
        }
        x += s + gap;
    }
}
