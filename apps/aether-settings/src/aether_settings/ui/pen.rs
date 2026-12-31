//! Small things that everything is drawn with.

use super::*;

impl App {
    pub(super) fn fill(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.fill(r, rad, c);
        }
    }

    pub(super) fn stroke(&self, r: D2D_RECT_F, rad: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.stroke(r, rad, c, w);
        }
    }

    pub(super) fn circle(&self, cx: f32, cy: f32, rad: f32, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.circle(cx, cy, rad, c);
        }
    }

    pub(super) fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F, w: f32) {
        if let Some(cv) = &self.cv {
            cv.line(x0, y0, x1, y1, c, w);
        }
    }

    pub(super) fn text(&self, s: &str, f: &Font, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        if let Some(cv) = &self.cv {
            cv.text(s, f, r, c);
        }
    }

    pub(super) fn text_w(&self, s: &str, f: &Font) -> f32 {
        self.cv.as_ref().map_or(s.chars().count() as f32 * 7.0, |cv| cv.text_w(s, f))
    }

    /// What is chosen or on.
    pub(super) fn glow(&self, r: D2D_RECT_F, rad: f32, a: f32) {
        if let Some(cv) = &self.cv {
            let [from, to] = self.pal.glow;
            cv.fill_across(r, rad, alpha(from, a), alpha(to, a));
        }
    }

    pub(super) fn push_hit(&self, h: Hit, r: D2D_RECT_F) {
        self.hits.borrow_mut().push((h, r));
    }

    /// Split `s` into at most two lines that fit `w` (the second line gets an ellipsis if still too long).
    pub(super) fn wrap2(&self, s: &str, f: &Font, w: f32) -> (String, Option<String>) {
        // In the language on screen first: half a sentence has no translation.
        let s = &*crate::lang::tr(s);
        if self.text_w(s, f) <= w {
            return (s.to_string(), None);
        }
        let mut cut = 0;
        for (i, _) in s.match_indices(' ') {
            if self.text_w(&s[..i], f) > w {
                break;
            }
            cut = i;
        }
        if cut == 0 {
            return (s.to_string(), None);
        }
        (s[..cut].to_string(), Some(s[cut + 1..].to_string()))
    }

    /// The soft shadow of what lies above the page.
    pub(super) fn shade(&self, r: D2D_RECT_F, rad: f32) {
        if contrast::now().is_some() {
            return;
        }
        let c = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.05, a: if self.dark { 0.055 } else { 0.022 } };
        for i in (1..=8).rev() {
            let g = i as f32 * 2.0;
            self.fill(rf(r.left - g, r.top - g + 5.0, r.right + g, r.bottom + g + 5.0), rad + g, c);
        }
    }

    /// A tick, drawn up to `part` (0..1) of its way.
    pub(super) fn tick(&self, x: f32, y: f32, size: f32, part: f32, c: D2D1_COLOR_F) {
        let p = [(-5.2f32, 0.3f32), (-1.6, 3.9), (5.4, -3.9)].map(|(a, b)| (x + a * size, y + b * size));
        let first = (part / 0.38).min(1.0);
        let second = ((part - 0.38) / 0.62).clamp(0.0, 1.0);
        let to = |a: (f32, f32), b: (f32, f32), k: f32| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
        let thick = 2.1 * size;
        let (a, b) = (to(p[0], p[1], first), to(p[1], p[2], second));
        if part > 0.0 {
            self.line(p[0].0, p[0].1, a.0, a.1, c, thick);
            self.circle(p[0].0, p[0].1, thick * 0.5, c);
            self.circle(a.0, a.1, thick * 0.5, c);
        }
        if second > 0.0 {
            self.line(p[1].0, p[1].1, b.0, b.1, c, thick);
            self.circle(b.0, b.1, thick * 0.5, c);
        }
    }
}
