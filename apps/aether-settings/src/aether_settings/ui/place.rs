//! How large the window is and where its parts are.

use super::*;

impl App {
    /// Make sure the canvas matches the client size.
    pub(super) fn ensure_canvas(&mut self) {
        let mut rc = RECT::default();
        // SAFETY: the window handle is valid while App lives.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        let (w, h) = (rc.right.max(1), rc.bottom.max(1));
        let fits = self.cv.as_mut().is_some_and(|c| (c.w == w && c.h == h) || c.resize(w, h));
        if !fits {
            self.cv = None;
            self.cv = Canvas::new(self.h, w, h, self.scale);
        }
    }

    /// Client size in DIP.
    pub(super) fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        // SAFETY: valid window handle.
        unsafe {
            let _ = GetClientRect(self.h, &mut rc);
        }
        (rc.right as f32 / self.scale, rc.bottom as f32 / self.scale)
    }

    pub(super) fn view_h(&self) -> f32 {
        let bottom_bar = if self.setting_up() {
            STEPS_H
        } else if self.guide_open {
            132.0
        } else {
            0.0
        };
        (self.size().1 - self.top0() - 16.0 - bottom_bar).max(1.0)
    }

    pub(super) fn at_home(&self) -> bool {
        self.pages[self.page].id == "home" && !self.searching()
    }

    /// Where the first entry begins when nothing is scrolled.
    pub(super) fn top0(&self) -> f32 {
        if self.at_home() { 0.0 } else { CONTENT_TOP }
    }

    /// True when the window is narrow (half-screen or smaller) so the sidebar collapses to an icon rail.
    pub(super) fn narrow(&self) -> bool {
        self.size().0 < NAV_COMPACT_BELOW
    }

    /// Layout gutter reserved for the sidebar (`NAV_SLIM` when narrow, `NAV_W` when wide).
    pub(super) fn rail_w(&self) -> f32 {
        if self.narrow() { NAV_SLIM } else { NAV_W }
    }

    /// Drawn sidebar width (`NAV_W` when wide or expanded overlay drawer, `NAV_SLIM` when collapsed).
    pub(super) fn nav_w(&self) -> f32 {
        if self.narrow() && !self.nav_expanded { NAV_SLIM } else { NAV_W }
    }

    pub(super) fn content_x(&self, w: f32) -> (f32, f32) {
        let rail = self.rail_w();
        let pad = if w < NAV_COMPACT_BELOW { 14.0 } else { 32.0 };
        let avail = (w - rail - pad * 2.0).max(260.0);
        // Cards stretch with the window like Windows 11 Settings (cap only for ultrawide screens).
        let col_w = avail.min(1600.0);
        let x0 = rail + pad + (avail - col_w) * 0.5;
        (x0, x0 + col_w)
    }
}
