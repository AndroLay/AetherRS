//! The moving picture of AetherRS: its kite flies through the sky, at night or in the morning. The installer fills its
//! window with it (the further it gets, the higher the kite flies), AetherRS Settings shows it at the top of Home.

use std::cell::RefCell;

use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_numerics::{Matrix3x2, Vector2};

pub use aether_schema::kite::{Pane, PANES};

/// The size the picture was composed for, and where the kite is in it. Everything is placed around the kite.
const H: f32 = 560.0;
const HOME: (f32, f32) = (262.0, 292.0);

/// Where the words stand on the picture: it is darker (at night) or lighter (in the morning) there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Words {
    Left,
    Right,
}

/// What part of the sky is seen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scene {
    /// Where the picture begins in its target.
    pub left: f32,
    pub width: f32,
    pub height: f32,
    /// Where the kite is, and how large everything is (1 = as in the installer).
    pub kite: (f32, f32),
    pub zoom: f32,
    pub words: Words,
    pub morning: bool,
    /// The picture ends softly in this colour (0xRRGGBB) within so many units from its lower edge.
    pub ground: Option<(u32, f32)>,
}

pub fn rgb(c: u32, a: f32) -> D2D1_COLOR_F {
    let part = |s: u32| (c >> s & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a }
}

pub fn at(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// Scale, then turn (radians), then move.
fn place(scale: f32, turn: f32, x: f32, y: f32) -> Matrix3x2 {
    let (s, c) = turn.sin_cos();
    Matrix3x2 { M11: scale * c, M12: scale * s, M21: -scale * s, M22: scale * c, M31: x, M32: y }
}

/// A number from 0 to 1 that is always the same for the same `n`.
fn chance(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x = (x ^ x >> 15).wrapping_mul(0x85eb_ca6b);
    x = (x ^ x >> 13).wrapping_mul(0xc2b2_ae35);
    ((x ^ x >> 16) & 0xffff) as f32 / 65535.0
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Lines of wind.
const LINES: u32 = 40;

/// Where line `i` of the wind is at `u`: from 0 at the upper right to 1 at the lower left.
fn stream(i: u32, u: f32, time: f32) -> Vector2 {
    const WAY: [(f32, f32); 4] = [(760.0, -120.0), (420.0, 60.0), (330.0, 420.0), (-120.0, 640.0)];
    let v = 1.0 - u;
    let b = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
    let d = [v * v, 2.0 * v * u, u * u];
    let (mut x, mut y, mut dx, mut dy) = (0.0, 0.0, 0.0, 0.0);
    for k in 0..4 {
        x += b[k] * WAY[k].0;
        y += b[k] * WAY[k].1;
        if k < 3 {
            dx += d[k] * (WAY[k + 1].0 - WAY[k].0);
            dy += d[k] * (WAY[k + 1].1 - WAY[k].1);
        }
    }
    let n = (dx * dx + dy * dy).sqrt().max(1.0);
    // Close together where the kite is, wide apart at the ends.
    let wide = 150.0 + 620.0 * (u - 0.5).powi(2);
    let wave = (u * 5.0 + time * 0.35 + i as f32 * 1.7).sin() * (5.0 + 9.0 * chance(i * 7 + 900));
    let s = (i as f32 / (LINES - 1) as f32 * 2.0 - 1.0) * wide + wave;
    at(x - dy / n * s, y + dx / n * s)
}

/// What the picture shows at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Seconds. The way the wind has gone is counted apart, so a change of speed never makes it jump.
    pub time: f32,
    pub wind: f32,
    /// 0 = between the clouds, 1 = above them.
    pub height: f32,
    /// 0..1: something went wrong, the light goes down.
    pub dim: f32,
    /// 0..1: arrived; the sun comes up.
    pub glow: f32,
}

pub struct Sky {
    rt: ID2D1RenderTarget,
    factory: ID2D1Factory,
    scene: Scene,
    /// Left edge and width of what is seen, in the units of the composition.
    seen: (f32, f32),
    pub solid: ID2D1SolidColorBrush,
    night: ID2D1LinearGradientBrush,
    side: ID2D1LinearGradientBrush,
    ground: Option<ID2D1LinearGradientBrush>,
    ribbon: ID2D1LinearGradientBrush,
    violet: ID2D1RadialGradientBrush,
    blue: ID2D1RadialGradientBrush,
    warm: ID2D1RadialGradientBrush,
    cloud: ID2D1RadialGradientBrush,
    near: ID2D1RadialGradientBrush,
    kite: Vec<(ID2D1PathGeometry, ID2D1LinearGradientBrush)>,
    /// The faint lines of the wind, and the moment they were drawn.
    calm: RefCell<Option<(ID2D1BitmapRenderTarget, f32)>>,
}

fn stops(rt: &ID2D1RenderTarget, s: &[(f32, u32, f32)]) -> Result<ID2D1GradientStopCollection> {
    let s: Vec<_> = s.iter().map(|&(position, c, a)| D2D1_GRADIENT_STOP { position, color: rgb(c, a) }).collect();
    unsafe { rt.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
}

pub fn linear(rt: &ID2D1RenderTarget, a: Vector2, b: Vector2, s: &[(f32, u32, f32)]) -> Result<ID2D1LinearGradientBrush> {
    let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: a, endPoint: b };
    unsafe { rt.CreateLinearGradientBrush(&ends, None, &stops(rt, s)?) }
}

/// A soft light that ends without an edge.
fn light(rt: &ID2D1RenderTarget, c: u32) -> Result<ID2D1RadialGradientBrush> {
    let s: Vec<_> = (0..=8).map(|i| i as f32 / 8.0).map(|x| (x, c, (1.0 - x * x).powi(2) * (1.0 - x).powf(0.4))).collect();
    let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: at(0.0, 0.0), gradientOriginOffset: at(0.0, 0.0), radiusX: 1.0, radiusY: 1.0 };
    unsafe { rt.CreateRadialGradientBrush(&p, None, &stops(rt, &s)?) }
}

fn outline(f: &ID2D1Factory, p: impl IntoIterator<Item = Vector2>) -> Result<ID2D1PathGeometry> {
    unsafe {
        let g = f.CreatePathGeometry()?;
        let sink = g.Open()?;
        let mut p = p.into_iter();
        sink.BeginFigure(p.next().unwrap_or_default(), D2D1_FIGURE_BEGIN_FILLED);
        for q in p {
            sink.AddLine(q);
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(g)
    }
}

impl Sky {
    pub fn new(rt: &ID2D1RenderTarget, factory: &ID2D1Factory, scene: Scene) -> Result<Self> {
        let day = scene.morning;
        let seen = (HOME.0 - scene.kite.0 / scene.zoom, scene.width / scene.zoom);
        let kite = PANES.iter().map(|p| {
            let (a, b) = (at(p.from.0, p.from.1), at(p.to.0, p.to.1));
            Ok((outline(factory, p.outline.iter().map(|q| at(q.0, q.1)))?, linear(rt, a, b, &[(0.0, p.colors.0, 1.0), (1.0, p.colors.1, 1.0)])?))
        });
        Ok(Self {
            kite: kite.collect::<Result<_>>()?,
            solid: unsafe { rt.CreateSolidColorBrush(&rgb(0, 1.0), None)? },
            night: linear(rt, at(0.0, 0.0), at(0.0, 1000.0), if day {
                &[(0.0, 0xA9C4FF, 1.0), (0.40, 0xB9CCFF, 1.0), (0.62, 0xCFD6FF, 1.0), (0.80, 0xE4DDFF, 1.0), (0.92, 0xFBE3EC, 1.0), (1.0, 0xFFE6D2, 1.0)]
            } else {
                &[(0.0, 0x04040B, 1.0), (0.32, 0x090919, 1.0), (0.58, 0x15123A, 1.0), (0.80, 0x2E1F6B, 1.0), (0.93, 0x5B3490, 1.0), (1.0, 0x8A4A9A, 1.0)]
            })?,
            side: {
                let shade = if day { 0xF3F4FC } else if scene.words == Words::Right { 0x07070F } else { 0x0C0B19 };
                let part = [0.0, 0.30, 0.74, 0.90, 0.94].map(|a| a * if day { 0.92 } else { 1.0 });
                let (a, b) = match scene.words {
                    Words::Right => (scene.width / 3.0, scene.width * 0.845),
                    Words::Left => (scene.width * 0.66, 0.0),
                };
                let s: Vec<_> = part.iter().enumerate().map(|(i, &p)| (i as f32 * 0.25, shade, p)).collect();
                linear(rt, at(a, 0.0), at(b, 0.0), &s)?
            },
            ground: scene.ground.map(|(c, _)| linear(rt, at(0.0, 0.0), at(0.0, 1.0), &[(0.0, c, 0.0), (0.55, c, 0.62), (1.0, c, 1.0)])).transpose()?,
            ribbon: linear(rt, at(0.0, 0.0), at(1.0, 0.0), &[(0.0, 0xFF7886, 1.0), (0.45, 0xFF9A7C, 1.0), (1.0, 0xFFC96C, 0.92)])?,
            violet: light(rt, if day { 0xB9A2FF } else { 0x7A55FF })?,
            blue: light(rt, if day { 0xFFFFFF } else { 0x3F8CFF })?,
            warm: light(rt, if day { 0xFFC9A6 } else { 0xFFA06E })?,
            cloud: light(rt, if day { 0xFFFFFF } else { 0x6B57C8 })?,
            near: light(rt, if day { 0xF6F4FF } else { 0x1A1442 })?,
            calm: RefCell::default(),
            rt: rt.clone(),
            factory: factory.clone(),
            scene,
            seen,
        })
    }

    fn shine(&self, b: &ID2D1RadialGradientBrush, x: f32, y: f32, rx: f32, ry: f32, strength: f32) {
        unsafe {
            b.SetCenter(at(x, y));
            b.SetRadiusX(rx);
            b.SetRadiusY(ry);
            b.SetOpacity(strength.clamp(0.0, 1.0));
            self.rt.FillEllipse(&D2D1_ELLIPSE { point: at(x, y), radiusX: rx, radiusY: ry }, b);
        }
    }

    /// Light behind the big button.
    pub fn halo(&self, x: f32, y: f32, rx: f32, ry: f32, strength: f32) {
        self.shine(&self.violet, x, y, rx, ry, strength);
    }

    /// The camera: from the composition to what is seen.
    fn camera(&self) -> Matrix3x2 {
        let (z, k) = (self.scene.zoom, self.scene.kite);
        place(z, 0.0, self.scene.left + k.0 - HOME.0 * z, k.1 - HOME.1 * z)
    }

    /// For what does not move with the camera.
    fn still(&self) -> Matrix3x2 {
        place(1.0, 0.0, self.scene.left, 0.0)
    }

    /// `bottom`: how much of the picture is seen, for a page that is scrolled over it.
    pub fn draw(&self, m: &Moment, bottom: f32) {
        let window = D2D_RECT_F { left: 0.0, top: 0.0, right: self.scene.width, bottom: self.scene.height };
        let up = smooth(m.height);
        let sky = D2D_RECT_F { left: self.seen.0, top: -900.0, right: self.seen.0 + self.seen.1, bottom: 1500.0 };
        unsafe {
            self.rt.SetTransform(&self.camera());
            // The darker upper part of the sky comes into view on the way up.
            let from = -430.0 + 330.0 * up;
            self.night.SetStartPoint(at(0.0, from));
            self.night.SetEndPoint(at(0.0, from + 1000.0));
            self.rt.FillRectangle(&sky, &self.night);
        }
        let light = 1.0 - 0.65 * m.dim;
        self.shine(&self.violet, 230.0, 330.0 + 60.0 * up, 460.0, 330.0, 0.30 * light);
        self.shine(&self.warm, 190.0, H + 70.0 + 90.0 * up - 130.0 * m.glow, 520.0, 190.0 + 60.0 * m.glow, (0.42 + 0.30 * m.glow) * light);
        if !self.scene.morning {
            self.stars(m, up);
        }
        self.streams(m, light);
        self.clouds(m, up, light);
        unsafe {
            self.rt.SetTransform(&self.still());
            self.rt.FillRectangle(&window, &self.side);
            self.rt.SetTransform(&self.camera());
        }
        self.flyer(m, up, light);
        unsafe {
            self.rt.SetTransform(&self.still());
            if let (Some(brush), Some((_, high))) = (&self.ground, self.scene.ground) {
                brush.SetStartPoint(at(0.0, bottom - high));
                brush.SetEndPoint(at(0.0, bottom));
                self.rt.FillRectangle(&D2D_RECT_F { top: bottom - high, ..window }, brush);
            }
            self.rt.SetTransform(&place(1.0, 0.0, 0.0, 0.0));
        }
    }

    fn stars(&self, m: &Moment, up: f32) {
        let (left, wide) = self.seen;
        for i in 0..(130.0 * wide / 900.0) as u32 {
            let (deep, size) = (chance(i * 5 + 1), chance(i * 5 + 2));
            let drift = m.wind * (1.2 + 3.0 * deep);
            let x = left + (chance(i * 5 + 3) * wide - drift).rem_euclid(wide);
            let y = (chance(i * 5 + 4) * H * 1.1 + up * (30.0 + 130.0 * deep) + drift * 0.35).rem_euclid(H * 1.1);
            let twinkle = 0.72 + 0.28 * (m.time * (0.6 + 1.7 * size) + i as f32).sin();
            let low = 1.0 - smooth((y - H * 0.45) / (H * 0.5)) * (1.0 - 0.6 * up);
            let a = (0.16 + 0.62 * size * size) * twinkle * low * (1.0 - 0.5 * m.dim);
            let r = 0.55 + 0.95 * size * size;
            unsafe {
                self.solid.SetColor(&rgb(if deep > 0.7 { 0xC9D6FF } else { 0xFFFFFF }, a));
                self.rt.FillEllipse(&D2D1_ELLIPSE { point: at(x, y), radiusX: r, radiusY: r }, &self.solid);
            }
        }
    }

    /// The wind: lines that part around the kite, with light running along them.
    fn streams(&self, m: &Moment, light: f32) {
        // The faint lines hardly move: they are drawn ten times a second into a picture of their own.
        let mut calm = self.calm.borrow_mut();
        if calm.as_ref().is_none_or(|c| (m.time - c.1).abs() > 0.1) {
            let layer = calm.take().map(|c| c.0).or_else(|| unsafe {
                self.rt.CreateCompatibleRenderTarget(None, None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE).ok()
            });
            *calm = layer.filter(|l| self.lines(l, m.time).is_ok()).map(|l| (l, m.time));
        }
        if let Some(b) = calm.as_ref().and_then(|c| unsafe { c.0.GetBitmap() }.ok()) {
            unsafe {
                self.rt.SetTransform(&place(1.0, 0.0, 0.0, 0.0));
                self.rt.DrawBitmap(&b, None, light, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                self.rt.SetTransform(&self.camera());
            }
        }
        for i in 0..LINES {
            let (r1, r2, r3) = (chance(i * 7 + 900), chance(i * 7 + 901), chance(i * 7 + 902));
            let head = (m.wind * (0.055 + 0.075 * r1) + r2 * 1.35).rem_euclid(1.35) - 0.05;
            let tail = 0.13 + 0.20 * r3;
            let colors = if self.scene.morning { [0xFFFFFF, 0x7FA8FF, 0xFFFFFF, 0x9C86F5, 0xFF9E86] } else { [0xB7A2FF, 0x86CFFF, 0xE7DEFF, 0x6DDFFB, 0xFFB48A] };
            let color = colors[(i as usize * 3) % 5];
            const PARTS: usize = 11;
            let mut before = stream(i, head - tail, m.time);
            for k in 1..=PARTS {
                let near = k as f32 / PARTS as f32;
                let u = head - tail * (1.0 - near);
                let p = stream(i, u, m.time);
                if (0.0..=1.0).contains(&u) {
                    let run = smooth(near) * smooth(u / 0.12) * smooth((1.0 - u) / 0.10);
                    unsafe {
                        self.solid.SetColor(&rgb(color, (0.30 + 0.60 * r3) * run * light));
                        self.rt.DrawLine(before, p, &self.solid, 0.8 + 1.5 * near * (0.5 + r1), None);
                    }
                }
                before = p;
            }
        }
    }

    fn lines(&self, layer: &ID2D1BitmapRenderTarget, time: f32) -> Result<()> {
        const STEPS: usize = 36;
        unsafe {
            layer.BeginDraw();
            layer.Clear(None);
            layer.SetTransform(&self.camera());
            let (color, strength) = if self.scene.morning { (0x7A66D8, 0.10) } else { (0xB9A8FF, 0.055) };
            for i in 0..LINES {
                let mut before = stream(i, 0.0, time);
                for k in 1..=STEPS {
                    let u = k as f32 / STEPS as f32;
                    let p = stream(i, u, time);
                    self.solid.SetColor(&rgb(color, strength * smooth(u / 0.12) * smooth((1.0 - u) / 0.10)));
                    layer.DrawLine(before, p, &self.solid, 0.9, None);
                    before = p;
                }
            }
            layer.EndDraw(None, None)
        }
    }

    fn clouds(&self, m: &Moment, up: f32, light: f32) {
        // The rows go round: as many heaps as fit, and room for one to leave and come back unseen.
        let around = ((self.seen.1 + 450.0) / 150.0).round() * 150.0;
        // Heaps of soft round puffs: a far row that catches the light, a dark one in front.
        for (row, speed, sink, base, tint) in [(0u32, 4.0f32, 150.0f32, H - 24.0, &self.cloud), (1, 9.0, 250.0, H + 16.0, &self.near)] {
            for i in 0..(around / 150.0) as u32 {
                let n = 500 + row * 400 + i * 20;
                let x = self.seen.0 - 220.0 + (i as f32 * 150.0 + 70.0 * chance(n) - m.wind * speed).rem_euclid(around);
                let y = base + 26.0 * chance(n + 1) + sink * up;
                for k in 0..5u32 {
                    let (r1, r2) = (chance(n + 2 + k * 2), chance(n + 3 + k * 2));
                    let off = (k as f32 - 2.0) * 44.0 + 18.0 * r1;
                    let r = 46.0 + 44.0 * r2 - 7.0 * (k as f32 - 2.0).abs();
                    self.shine(tint, x + off, y - 20.0 * r2 + 5.0 * (k as f32 - 2.0).powi(2), r * 1.5, r, if row == 0 { 0.62 * light } else { 0.95 });
                }
            }
        }
    }

    /// The kite with its ribbon.
    fn flyer(&self, m: &Moment, up: f32, light: f32) {
        let t = m.time;
        let x = 262.0 + 7.0 * (t * 0.55).sin() + 3.0 * (t * 1.27).sin();
        let y = 292.0 - 46.0 * up + 9.0 * (t * 0.83).sin() + 60.0 * m.dim;
        let turn = (10.0 + 2.4 * (t * 0.71).sin() + 1.2 * (t * 1.9).sin() + 14.0 * m.dim).to_radians();
        let size = 0.98 - 0.06 * up;
        self.shine(&self.violet, x - 20.0, y + 10.0, 230.0, 220.0, 0.55 * light * (1.0 - 0.4 * m.glow));
        self.shine(&self.blue, x + 60.0, y + 10.0, 170.0, 170.0, 0.40 * light * (1.0 - 0.7 * m.glow));
        self.shine(&self.warm, x, y, 250.0, 250.0, 0.38 * m.glow);
        let own = place(size, turn, x, y);
        let camera = self.camera();
        self.tail(m, &own, size);
        unsafe {
            self.rt.SetTransform(&(own * camera));
            for (shape, brush) in &self.kite {
                    self.rt.FillGeometry(shape, brush, None);
            }
            self.rt.SetTransform(&camera);
        }
    }

    fn tail(&self, m: &Moment, own: &Matrix3x2, size: f32) {
        const N: usize = 46;
        // It hangs out of the opening of the A and is then taken by the wind.
        let start = (1.0 * own.M11 + 54.0 * own.M21 + own.M31, 1.0 * own.M12 + 54.0 * own.M22 + own.M32);
        let mut p = start;
        let mut spine = Vec::with_capacity(N + 1);
        for k in 0..=N {
            let s = k as f32 / N as f32;
            // Straight down first, then to the lower left, with waves that grow towards the end.
            let lean = 1.62 + 0.92 * smooth(s * 2.6);
            let a = lean + (s * 8.4 - m.time * 2.3).sin() * (0.16 + 0.62 * s) * smooth(s * 4.0);
            spine.push((p, a, s));
            let step = 268.0 * size / N as f32;
            p = (p.0 + a.cos() * step, p.1 + a.sin() * step);
        }
        let half = |s: f32| size * (9.2 * (1.0 - s).powf(0.72) + 1.2);
        let side = |&((x, y), a, s): &((f32, f32), f32, f32), d: f32| at(x - a.sin() * half(s) * d, y + a.cos() * half(s) * d);
        let round = spine.iter().map(|q| side(q, 1.0)).chain(spine.iter().rev().map(|q| side(q, -1.0)));
        if let Ok(g) = outline(&self.factory, round) {
            unsafe {
                self.ribbon.SetStartPoint(at(start.0, start.1));
                self.ribbon.SetEndPoint(at(p.0, p.1));
                self.rt.FillGeometry(&g, &self.ribbon, None);
                self.rt.FillEllipse(&D2D1_ELLIPSE { point: at(start.0, start.1), radiusX: half(0.0), radiusY: half(0.0) }, &self.ribbon);
            }
        }
    }
}

/// The factory behind all shapes.
pub fn factory() -> Result<ID2D1Factory> {
    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
}

/// A target that draws into a bitmap in memory. `plain`: without the graphics card, for tests.
pub fn on_dc(f: &ID2D1Factory, plain: bool) -> Result<(ID2D1DCRenderTarget, ID2D1RenderTarget)> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    let p = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: if plain { D2D1_RENDER_TARGET_TYPE_SOFTWARE } else { D2D1_RENDER_TARGET_TYPE_DEFAULT },
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        ..Default::default()
    };
    let dc = unsafe { f.CreateDCRenderTarget(&p)? };
    let rt = dc.cast()?;
    Ok((dc, rt))
}
