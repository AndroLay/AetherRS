//! Centralized vector icon catalog (`IconId`) rendered directly via Direct2D geometry.
//!
//! Zero missing-glyph boxes on stripped Windows builds, zero bitmap duplication,
//! and razor-sharp strokes at every DPI scale (100%..200%).

use crate::layout::Rect;
use crate::render::{Color, DrawCtx};

/// Standard UI icon identifiers shared across Store v2, Photos v2, Media v2.1, and Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconId {
    Search,
    Discover,
    Palette,
    Sparkles,
    Cursor,
    Grid,
    Notch,
    Users,
    Check,
    Plus,
    Minus,
    Settings,
    Heart,
    HeartFilled,
    Folder,
    Photo,
    Video,
    Music,
    Clock,
    Copy,
    Edit,
    Crop,
    Sliders,
    Filter,
    Trash,
    Info,
    Download,
    Play,
    Pause,
    Prev,
    Next,
    Shuffle,
    Repeat,
    Volume,
    VolumeMute,
    Queue,
    Fullscreen,
    Pin,
    More,
    Back,
    ChevronDown,
    ChevronRight,
    Close,
    Minimize,
    Maximize,
    Restore,
    Eye,
    Undo,
    Redo,
    RotateCw,
    FlipH,
    FlipV,
    Ocr,
    Wallpaper,
    Subtitles,
    Sun,
    Moon,
    Refresh,
    Star,
    ShieldCheck,
    Bookmark,
    ExternalLink,
}

/// Render `icon` centered inside `r` in DIP coordinates with stroke/fill color `c`.
pub fn draw_icon(dc: &DrawCtx, icon: IconId, r: Rect, c: Color) {
    let s = r.w.min(r.h);
    let ox = r.x + (r.w - s) * 0.5;
    let oy = r.y + (r.h - s) * 0.5;
    let px = |u: f32| ox + u * s;
    let py = |v: f32| oy + v * s;
    let t = (s * 0.095).clamp(1.25, 2.2);

    match icon {
        IconId::Search => {
            dc.stroke_circle(px(0.44), py(0.44), s * 0.28, c, t);
            dc.draw_line(px(0.65), py(0.65), px(0.86), py(0.86), c, t * 1.1);
        }
        IconId::Close => {
            dc.draw_line(px(0.22), py(0.22), px(0.78), py(0.78), c, t);
            dc.draw_line(px(0.78), py(0.22), px(0.22), py(0.78), c, t);
        }
        IconId::Minimize => {
            dc.draw_line(px(0.18), py(0.52), px(0.82), py(0.52), c, t);
        }
        IconId::Maximize => {
            dc.stroke_rounded(Rect::new(px(0.2), py(0.2), s * 0.6, s * 0.6), s * 0.1, c, t);
        }
        IconId::Restore => {
            dc.stroke_rounded(Rect::new(px(0.18), py(0.30), s * 0.50, s * 0.50), s * 0.08, c, t);
            dc.draw_line(px(0.32), py(0.20), px(0.80), py(0.20), c, t);
            dc.draw_line(px(0.80), py(0.20), px(0.80), py(0.68), c, t);
        }
        IconId::Plus => {
            dc.draw_line(px(0.5), py(0.18), px(0.5), py(0.82), c, t);
            dc.draw_line(px(0.18), py(0.5), px(0.82), py(0.5), c, t);
        }
        IconId::Minus => {
            dc.draw_line(px(0.2), py(0.5), px(0.8), py(0.5), c, t);
        }
        IconId::Check => {
            dc.draw_line(px(0.18), py(0.53), px(0.41), py(0.76), c, t * 1.1);
            dc.draw_line(px(0.41), py(0.76), px(0.84), py(0.26), c, t * 1.1);
        }
        IconId::Back => {
            dc.draw_line(px(0.78), py(0.5), px(0.22), py(0.5), c, t);
            dc.draw_line(px(0.46), py(0.24), px(0.22), py(0.5), c, t);
            dc.draw_line(px(0.46), py(0.76), px(0.22), py(0.5), c, t);
        }
        IconId::ChevronDown => {
            dc.draw_line(px(0.22), py(0.36), px(0.5), py(0.66), c, t);
            dc.draw_line(px(0.5), py(0.66), px(0.78), py(0.36), c, t);
        }
        IconId::ChevronRight => {
            dc.draw_line(px(0.36), py(0.22), px(0.66), py(0.5), c, t);
            dc.draw_line(px(0.66), py(0.5), px(0.36), py(0.78), c, t);
        }
        IconId::More => {
            for u in [0.24, 0.5, 0.76] {
                dc.fill_circle(px(u), py(0.5), s * 0.08, c);
            }
        }
        IconId::Discover => {
            dc.stroke_circle(px(0.5), py(0.5), s * 0.36, c, t);
            dc.draw_line(px(0.36), py(0.64), px(0.64), py(0.36), c, t);
            dc.fill_circle(px(0.5), py(0.5), s * 0.08, c);
        }
        IconId::Palette => {
            dc.stroke_circle(px(0.5), py(0.5), s * 0.36, c, t);
            dc.fill_circle(px(0.36), py(0.42), s * 0.06, c);
            dc.fill_circle(px(0.54), py(0.34), s * 0.06, c);
            dc.fill_circle(px(0.64), py(0.50), s * 0.06, c);
        }
        IconId::Sparkles => {
            dc.draw_line(px(0.5), py(0.14), px(0.5), py(0.86), c, t);
            dc.draw_line(px(0.14), py(0.5), px(0.86), py(0.5), c, t);
            dc.draw_line(px(0.28), py(0.28), px(0.72), py(0.72), c, t * 0.75);
            dc.draw_line(px(0.72), py(0.28), px(0.28), py(0.72), c, t * 0.75);
        }
        IconId::Cursor => {
            dc.draw_line(px(0.26), py(0.16), px(0.26), py(0.80), c, t);
            dc.draw_line(px(0.26), py(0.16), px(0.76), py(0.56), c, t);
            dc.draw_line(px(0.76), py(0.56), px(0.46), py(0.58), c, t);
            dc.draw_line(px(0.46), py(0.58), px(0.26), py(0.80), c, t);
        }
        IconId::Grid => {
            let q = s * 0.28;
            for (u, v) in [(0.18, 0.18), (0.54, 0.18), (0.18, 0.54), (0.54, 0.54)] {
                dc.stroke_rounded(Rect::new(px(u), py(v), q, q), s * 0.06, c, t);
            }
        }
        IconId::Notch => {
            dc.stroke_rounded(Rect::new(px(0.14), py(0.30), s * 0.72, s * 0.40), s * 0.20, c, t);
            dc.fill_circle(px(0.36), py(0.5), s * 0.07, c);
            dc.draw_line(px(0.52), py(0.5), px(0.72), py(0.5), c, t);
        }
        IconId::Users => {
            dc.stroke_circle(px(0.42), py(0.34), s * 0.14, c, t);
            dc.stroke_rounded(Rect::new(px(0.18), py(0.56), s * 0.48, s * 0.26), s * 0.12, c, t);
            dc.stroke_circle(px(0.70), py(0.38), s * 0.10, c, t);
        }
        IconId::Settings => {
            dc.stroke_circle(px(0.5), py(0.5), s * 0.15, c, t);
            dc.stroke_circle(px(0.5), py(0.5), s * 0.34, c, t);
        }
        IconId::Heart | IconId::HeartFilled => {
            let filled = matches!(icon, IconId::HeartFilled);
            let segs = [
                ((px(0.42), py(0.15)), (px(0.15), py(0.17)), (px(0.15), py(0.40))),
                ((px(0.15), py(0.58)), (px(0.33), py(0.71)), (px(0.50), py(0.84))),
                ((px(0.67), py(0.71)), (px(0.85), py(0.58)), (px(0.85), py(0.40))),
                ((px(0.85), py(0.17)), (px(0.58), py(0.15)), (px(0.50), py(0.31))),
            ];
            dc.draw_cubic_closed((px(0.50), py(0.31)), &segs, filled, c, t);
        }
        IconId::Folder => {
            dc.stroke_rounded(Rect::new(px(0.14), py(0.28), s * 0.72, s * 0.54), s * 0.08, c, t);
            dc.draw_line(px(0.14), py(0.40), px(0.86), py(0.40), c, t);
        }
        IconId::Photo | IconId::Wallpaper => {
            dc.stroke_rounded(Rect::new(px(0.14), py(0.20), s * 0.72, s * 0.60), s * 0.08, c, t);
            dc.fill_circle(px(0.34), py(0.38), s * 0.06, c);
            dc.draw_line(px(0.20), py(0.72), px(0.44), py(0.48), c, t);
            dc.draw_line(px(0.44), py(0.48), px(0.62), py(0.64), c, t);
            dc.draw_line(px(0.62), py(0.64), px(0.80), py(0.44), c, t);
        }
        IconId::Video => {
            dc.stroke_rounded(Rect::new(px(0.14), py(0.24), s * 0.54, s * 0.52), s * 0.08, c, t);
            dc.draw_line(px(0.68), py(0.42), px(0.86), py(0.30), c, t);
            dc.draw_line(px(0.86), py(0.30), px(0.86), py(0.70), c, t);
            dc.draw_line(px(0.86), py(0.70), px(0.68), py(0.58), c, t);
        }
        IconId::Music => {
            dc.draw_line(px(0.42), py(0.72), px(0.42), py(0.24), c, t);
            dc.draw_line(px(0.42), py(0.24), px(0.78), py(0.18), c, t);
            dc.draw_line(px(0.78), py(0.18), px(0.78), py(0.64), c, t);
            dc.fill_circle(px(0.34), py(0.74), s * 0.10, c);
            dc.fill_circle(px(0.70), py(0.66), s * 0.10, c);
        }
        IconId::Clock => {
            dc.stroke_circle(px(0.5), py(0.5), s * 0.36, c, t);
            dc.draw_line(px(0.5), py(0.5), px(0.5), py(0.28), c, t);
            dc.draw_line(px(0.5), py(0.5), px(0.68), py(0.58), c, t);
        }
        IconId::Copy => {
            dc.stroke_rounded(Rect::new(px(0.30), py(0.16), s * 0.50, s * 0.56), s * 0.07, c, t);
            dc.stroke_rounded(Rect::new(px(0.18), py(0.30), s * 0.50, s * 0.54), s * 0.07, c, t);
        }
        IconId::Edit => {
            dc.draw_line(px(0.22), py(0.78), px(0.74), py(0.26), c, t * 1.1);
            dc.draw_line(px(0.64), py(0.18), px(0.82), py(0.36), c, t);
            dc.draw_line(px(0.18), py(0.82), px(0.36), py(0.78), c, t);
        }
        IconId::Crop => {
            dc.draw_line(px(0.30), py(0.14), px(0.30), py(0.70), c, t);
            dc.draw_line(px(0.30), py(0.70), px(0.86), py(0.70), c, t);
            dc.draw_line(px(0.14), py(0.30), px(0.70), py(0.30), c, t);
            dc.draw_line(px(0.70), py(0.30), px(0.70), py(0.86), c, t);
        }
        IconId::Sliders => {
            for (v, k) in [(0.26, 0.36), (0.50, 0.66), (0.74, 0.44)] {
                dc.draw_line(px(0.16), py(v), px(0.84), py(v), c, t);
                dc.fill_circle(px(k), py(v), s * 0.08, c);
            }
        }
        IconId::Filter => {
            dc.stroke_circle(px(0.42), py(0.42), s * 0.22, c, t);
            dc.stroke_circle(px(0.58), py(0.58), s * 0.22, c, t);
        }
        IconId::Trash => {
            dc.draw_line(px(0.20), py(0.28), px(0.80), py(0.28), c, t);
            dc.draw_line(px(0.38), py(0.18), px(0.62), py(0.18), c, t);
            dc.stroke_rounded(Rect::new(px(0.26), py(0.28), s * 0.48, s * 0.56), s * 0.06, c, t);
            dc.draw_line(px(0.42), py(0.42), px(0.42), py(0.72), c, t);
            dc.draw_line(px(0.58), py(0.42), px(0.58), py(0.72), c, t);
        }
        IconId::Info => {
            dc.stroke_circle(px(0.5), py(0.5), s * 0.36, c, t);
            dc.fill_circle(px(0.5), py(0.32), s * 0.055, c);
            dc.draw_line(px(0.5), py(0.44), px(0.5), py(0.70), c, t);
        }
        IconId::Download => {
            dc.draw_line(px(0.5), py(0.16), px(0.5), py(0.64), c, t);
            dc.draw_line(px(0.32), py(0.48), px(0.5), py(0.66), c, t);
            dc.draw_line(px(0.68), py(0.48), px(0.5), py(0.66), c, t);
            dc.draw_line(px(0.20), py(0.80), px(0.80), py(0.80), c, t);
        }
        IconId::Play => {
            dc.draw_line(px(0.32), py(0.20), px(0.32), py(0.80), c, t * 1.15);
            dc.draw_line(px(0.32), py(0.20), px(0.80), py(0.50), c, t * 1.15);
            dc.draw_line(px(0.80), py(0.50), px(0.32), py(0.80), c, t * 1.15);
        }
        IconId::Pause => {
            dc.fill_rounded(Rect::new(px(0.26), py(0.20), s * 0.16, s * 0.60), s * 0.05, c);
            dc.fill_rounded(Rect::new(px(0.58), py(0.20), s * 0.16, s * 0.60), s * 0.05, c);
        }
        IconId::Prev => {
            dc.draw_line(px(0.24), py(0.22), px(0.24), py(0.78), c, t * 1.1);
            dc.draw_line(px(0.76), py(0.22), px(0.36), py(0.50), c, t * 1.1);
            dc.draw_line(px(0.36), py(0.50), px(0.76), py(0.78), c, t * 1.1);
            dc.draw_line(px(0.76), py(0.22), px(0.76), py(0.78), c, t * 1.1);
        }
        IconId::Next => {
            dc.draw_line(px(0.76), py(0.22), px(0.76), py(0.78), c, t * 1.1);
            dc.draw_line(px(0.24), py(0.22), px(0.64), py(0.50), c, t * 1.1);
            dc.draw_line(px(0.64), py(0.50), px(0.24), py(0.78), c, t * 1.1);
            dc.draw_line(px(0.24), py(0.22), px(0.24), py(0.78), c, t * 1.1);
        }
        IconId::Shuffle => {
            dc.draw_line(px(0.18), py(0.30), px(0.44), py(0.30), c, t);
            dc.draw_line(px(0.44), py(0.30), px(0.60), py(0.70), c, t);
            dc.draw_line(px(0.60), py(0.70), px(0.84), py(0.70), c, t);
            dc.draw_line(px(0.18), py(0.70), px(0.44), py(0.70), c, t);
            dc.draw_line(px(0.44), py(0.70), px(0.60), py(0.30), c, t);
            dc.draw_line(px(0.60), py(0.30), px(0.84), py(0.30), c, t);
        }
        IconId::Repeat | IconId::Refresh => {
            dc.stroke_rounded(Rect::new(px(0.18), py(0.26), s * 0.64, s * 0.48), s * 0.16, c, t);
            dc.draw_line(px(0.66), py(0.18), px(0.78), py(0.28), c, t);
            dc.draw_line(px(0.78), py(0.28), px(0.66), py(0.38), c, t);
        }
        IconId::Volume | IconId::VolumeMute => {
            dc.draw_line(px(0.16), py(0.40), px(0.34), py(0.40), c, t);
            dc.draw_line(px(0.34), py(0.40), px(0.54), py(0.22), c, t);
            dc.draw_line(px(0.54), py(0.22), px(0.54), py(0.78), c, t);
            dc.draw_line(px(0.54), py(0.78), px(0.34), py(0.60), c, t);
            dc.draw_line(px(0.34), py(0.60), px(0.16), py(0.60), c, t);
            dc.draw_line(px(0.16), py(0.40), px(0.16), py(0.60), c, t);
            if matches!(icon, IconId::VolumeMute) {
                dc.draw_line(px(0.66), py(0.36), px(0.86), py(0.64), c, t);
                dc.draw_line(px(0.86), py(0.36), px(0.66), py(0.64), c, t);
            } else {
                dc.draw_line(px(0.68), py(0.38), px(0.72), py(0.62), c, t);
                dc.draw_line(px(0.80), py(0.30), px(0.84), py(0.70), c, t);
            }
        }
        IconId::Queue => {
            for v in [0.28, 0.50, 0.72] {
                dc.draw_line(px(0.18), py(v), px(0.82), py(v), c, t);
            }
        }
        IconId::Fullscreen => {
            dc.draw_line(px(0.18), py(0.36), px(0.18), py(0.18), c, t);
            dc.draw_line(px(0.18), py(0.18), px(0.36), py(0.18), c, t);
            dc.draw_line(px(0.64), py(0.18), px(0.82), py(0.18), c, t);
            dc.draw_line(px(0.82), py(0.18), px(0.82), py(0.36), c, t);
            dc.draw_line(px(0.82), py(0.64), px(0.82), py(0.82), c, t);
            dc.draw_line(px(0.82), py(0.82), px(0.64), py(0.82), c, t);
            dc.draw_line(px(0.36), py(0.82), px(0.18), py(0.82), c, t);
            dc.draw_line(px(0.18), py(0.82), px(0.18), py(0.64), c, t);
        }
        IconId::Pin => {
            dc.draw_line(px(0.34), py(0.20), px(0.66), py(0.20), c, t);
            dc.draw_line(px(0.50), py(0.20), px(0.50), py(0.82), c, t);
            dc.draw_line(px(0.26), py(0.54), px(0.74), py(0.54), c, t);
        }
        IconId::Eye => {
            dc.stroke_rounded(Rect::new(px(0.14), py(0.32), s * 0.72, s * 0.36), s * 0.18, c, t);
            dc.fill_circle(px(0.5), py(0.5), s * 0.10, c);
        }
        IconId::Undo => {
            dc.draw_line(px(0.24), py(0.42), px(0.66), py(0.42), c, t);
            dc.draw_line(px(0.66), py(0.42), px(0.76), py(0.56), c, t);
            dc.draw_line(px(0.76), py(0.56), px(0.66), py(0.74), c, t);
            dc.draw_line(px(0.40), py(0.26), px(0.22), py(0.42), c, t);
            dc.draw_line(px(0.40), py(0.58), px(0.22), py(0.42), c, t);
        }
        IconId::Redo => {
            dc.draw_line(px(0.76), py(0.42), px(0.34), py(0.42), c, t);
            dc.draw_line(px(0.34), py(0.42), px(0.24), py(0.56), c, t);
            dc.draw_line(px(0.24), py(0.56), px(0.34), py(0.74), c, t);
            dc.draw_line(px(0.60), py(0.26), px(0.78), py(0.42), c, t);
            dc.draw_line(px(0.60), py(0.58), px(0.78), py(0.42), c, t);
        }
        IconId::RotateCw => {
            dc.stroke_circle(px(0.5), py(0.52), s * 0.30, c, t);
            dc.draw_line(px(0.68), py(0.18), px(0.80), py(0.32), c, t);
            dc.draw_line(px(0.80), py(0.32), px(0.64), py(0.36), c, t);
        }
        IconId::FlipH => {
            dc.draw_line(px(0.50), py(0.16), px(0.50), py(0.84), c, t);
            dc.draw_line(px(0.38), py(0.30), px(0.18), py(0.70), c, t);
            dc.draw_line(px(0.18), py(0.70), px(0.38), py(0.70), c, t);
            dc.draw_line(px(0.62), py(0.30), px(0.82), py(0.70), c, t);
            dc.draw_line(px(0.82), py(0.70), px(0.62), py(0.70), c, t);
        }
        IconId::FlipV => {
            dc.draw_line(px(0.16), py(0.50), px(0.84), py(0.50), c, t);
            dc.draw_line(px(0.30), py(0.38), px(0.70), py(0.18), c, t);
            dc.draw_line(px(0.70), py(0.18), px(0.70), py(0.38), c, t);
            dc.draw_line(px(0.30), py(0.62), px(0.70), py(0.82), c, t);
            dc.draw_line(px(0.70), py(0.82), px(0.70), py(0.62), c, t);
        }
        IconId::Ocr => {
            dc.stroke_rounded(Rect::new(px(0.16), py(0.18), s * 0.68, s * 0.64), s * 0.08, c, t);
            dc.draw_line(px(0.30), py(0.40), px(0.70), py(0.40), c, t);
            dc.draw_line(px(0.30), py(0.60), px(0.58), py(0.60), c, t);
        }
        IconId::Subtitles => {
            dc.stroke_rounded(Rect::new(px(0.14), py(0.24), s * 0.72, s * 0.52), s * 0.08, c, t);
            dc.draw_line(px(0.26), py(0.54), px(0.46), py(0.54), c, t);
            dc.draw_line(px(0.54), py(0.54), px(0.74), py(0.54), c, t);
            dc.draw_line(px(0.26), py(0.66), px(0.62), py(0.66), c, t);
        }
        IconId::Sun => {
            dc.stroke_circle(px(0.5), py(0.5), s * 0.20, c, t);
            for (x0, y0, x1, y1) in [
                (0.5, 0.12, 0.5, 0.22),
                (0.5, 0.78, 0.5, 0.88),
                (0.12, 0.5, 0.22, 0.5),
                (0.78, 0.5, 0.88, 0.5),
            ] {
                dc.draw_line(px(x0), py(y0), px(x1), py(y1), c, t);
            }
        }
        IconId::Moon => {
            dc.stroke_circle(px(0.50), py(0.50), s * 0.30, c, t);
            dc.fill_circle(px(0.62), py(0.38), s * 0.14, c);
        }
        IconId::Star => {
            dc.draw_line(px(0.50), py(0.14), px(0.62), py(0.84), c, t);
            dc.draw_line(px(0.62), py(0.84), px(0.18), py(0.40), c, t);
            dc.draw_line(px(0.18), py(0.40), px(0.82), py(0.40), c, t);
            dc.draw_line(px(0.82), py(0.40), px(0.38), py(0.84), c, t);
            dc.draw_line(px(0.38), py(0.84), px(0.50), py(0.14), c, t);
        }
        IconId::ShieldCheck => {
            dc.stroke_rounded(Rect::new(px(0.20), py(0.16), s * 0.60, s * 0.66), s * 0.14, c, t);
            dc.draw_line(px(0.34), py(0.50), px(0.46), py(0.62), c, t);
            dc.draw_line(px(0.46), py(0.62), px(0.68), py(0.38), c, t);
        }
        IconId::Bookmark => {
            dc.draw_line(px(0.26), py(0.18), px(0.74), py(0.18), c, t);
            dc.draw_line(px(0.26), py(0.18), px(0.26), py(0.82), c, t);
            dc.draw_line(px(0.74), py(0.18), px(0.74), py(0.82), c, t);
            dc.draw_line(px(0.26), py(0.82), px(0.50), py(0.64), c, t);
            dc.draw_line(px(0.74), py(0.82), px(0.50), py(0.64), c, t);
        }
        IconId::ExternalLink => {
            // Open frame on bottom-left
            dc.draw_line(px(0.48), py(0.24), px(0.20), py(0.24), c, t);
            dc.draw_line(px(0.20), py(0.24), px(0.20), py(0.80), c, t);
            dc.draw_line(px(0.20), py(0.80), px(0.76), py(0.80), c, t);
            dc.draw_line(px(0.76), py(0.80), px(0.76), py(0.52), c, t);
            // Diagonal arrow pointing out top-right
            dc.draw_line(px(0.46), py(0.54), px(0.82), py(0.18), c, t);
            dc.draw_line(px(0.56), py(0.18), px(0.82), py(0.18), c, t);
            dc.draw_line(px(0.82), py(0.18), px(0.82), py(0.44), c, t);
        }
    }
}
