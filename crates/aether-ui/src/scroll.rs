//! Unified `ScrollArea` / `Scrollbar` component (1 component, 3 modes, 0.00% idle CPU).
//!
//! - `OverlayAutoHide`: thin 3-4 DIP thumb at rest, expands to 6-8 DIP on hover/drag,
//!   with a generous 12-14 DIP invisible hit-strip so grabbing never misses.
//! - `AlwaysSubtle`: remains subtly visible for editors & dense lists, thickening on touch.
//! - `WithScrubberLabel`: identical physics plus an optional floating pill label (`"Dec 2026"`).
//! - Supports precision touchpad deltas, `WM_MOUSEHWHEEL` / `Shift+Wheel` horizontal scroll,
//!   1:1 direct thumb dragging, track page-jump, `PageUp`/`PageDown`/`Home`/`End`, and stops
//!   all animation timers the moment inertia & fade settle (`0.00%` idle CPU).

use crate::layout::Rect;
use crate::render::{DrawCtx, FontSpec, TextAlign};
use crate::theme::ThemeTokens;

/// Scrollbar presentation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollMode {
    OverlayAutoHide,
    AlwaysSubtle,
    WithScrubberLabel,
}

/// Interactive state for a scrollable viewport (vertical + optional horizontal).
#[derive(Clone, Debug)]
pub struct ScrollArea {
    pub mode: ScrollMode,
    pub offset_y: f32,
    pub target_y: f32,
    pub content_h: f32,
    pub offset_x: f32,
    pub target_x: f32,
    pub content_w: f32,
    pub viewport: Rect,
    /// `0.0..=1.0` visibility opacity (auto-fades to 0 after ~1s idle in `OverlayAutoHide`).
    pub visibility: f32,
    /// `0.0..=1.0` hover/active expansion (`3.5 DIP` -> `7.5 DIP`).
    pub expand: f32,
    pub idle_secs: f32,
    pub hovered: bool,
    pub dragging: bool,
    drag_grab_y: f32,
}

impl ScrollArea {
    pub fn new(mode: ScrollMode) -> Self {
        let init_vis = if matches!(mode, ScrollMode::AlwaysSubtle) { 0.45 } else { 0.0 };
        Self {
            mode,
            offset_y: 0.0,
            target_y: 0.0,
            content_h: 0.0,
            offset_x: 0.0,
            target_x: 0.0,
            content_w: 0.0,
            viewport: Rect::default(),
            visibility: init_vis,
            expand: 0.0,
            idle_secs: 2.0,
            hovered: false,
            dragging: false,
            drag_grab_y: 0.0,
        }
    }

    pub fn set_bounds(&mut self, viewport: Rect, content_h: f32) {
        self.viewport = viewport;
        self.content_h = content_h.max(0.0);
        self.clamp();
    }

    pub fn set_bounds_2d(&mut self, viewport: Rect, content_w: f32, content_h: f32) {
        self.viewport = viewport;
        self.content_w = content_w.max(0.0);
        self.content_h = content_h.max(0.0);
        self.clamp();
    }

    pub fn max_y(&self) -> f32 {
        (self.content_h - self.viewport.h).max(0.0)
    }

    pub fn max_x(&self) -> f32 {
        (self.content_w - self.viewport.w).max(0.0)
    }

    pub fn progress_y(&self) -> f32 {
        let m = self.max_y();
        if m <= 0.5 { 0.0 } else { (self.offset_y / m).clamp(0.0, 1.0) }
    }

    pub fn clamp(&mut self) {
        let my = self.max_y();
        let mx = self.max_x();
        self.target_y = self.target_y.clamp(0.0, my);
        self.offset_y = self.offset_y.clamp(0.0, my);
        self.target_x = self.target_x.clamp(0.0, mx);
        self.offset_x = self.offset_x.clamp(0.0, mx);
    }

    /// Scroll vertically by `delta_dip` (positive = scroll down). Returns `true` if view moved.
    pub fn wheel_y(&mut self, delta_dip: f32) -> bool {
        let before = self.target_y;
        self.target_y = (self.target_y + delta_dip).clamp(0.0, self.max_y());
        self.wake();
        (self.target_y - before).abs() > 0.01
    }

    /// Scroll horizontally (`WM_MOUSEHWHEEL` or `Shift+Wheel`). Returns `true` if view moved.
    pub fn wheel_x(&mut self, delta_dip: f32) -> bool {
        let before = self.target_x;
        self.target_x = (self.target_x + delta_dip).clamp(0.0, self.max_x());
        self.wake();
        (self.target_x - before).abs() > 0.01
    }

    /// Jump directly (e.g. restoring saved gallery scroll memory) with zero inertia lag.
    pub fn jump_y(&mut self, y: f32) {
        let y = y.clamp(0.0, self.max_y());
        self.offset_y = y;
        self.target_y = y;
    }

    /// Handle `PageUp`/`PageDown`/`Home`/`End` navigation.
    pub fn key_page(&mut self, delta_pages: f32) -> bool {
        self.wheel_y(delta_pages * (self.viewport.h * 0.85))
    }

    pub fn key_home(&mut self) -> bool {
        let moved = self.target_y > 0.5;
        self.target_y = 0.0;
        self.wake();
        moved
    }

    pub fn key_end(&mut self) -> bool {
        let max = self.max_y();
        let moved = (self.target_y - max).abs() > 0.5;
        self.target_y = max;
        self.wake();
        moved
    }

    fn wake(&mut self) {
        self.idle_secs = 0.0;
        self.visibility = 1.0;
    }

    /// Generous 14 DIP invisible hit-strip along the right edge of the viewport.
    pub fn hit_strip(&self) -> Rect {
        if self.max_y() <= 0.5 {
            return Rect::default();
        }
        Rect::new(self.viewport.right() - 14.0, self.viewport.y, 14.0, self.viewport.h)
    }

    /// Compute the visual thumb rectangle (3.5 DIP idle -> 7.5 DIP expanded).
    pub fn thumb_rect(&self) -> Option<Rect> {
        let max_y = self.max_y();
        if max_y <= 0.5 || self.viewport.h <= 24.0 {
            return None;
        }
        let pad = 4.0;
        let track_h = (self.viewport.h - pad * 2.0).max(16.0);
        let ratio = (self.viewport.h / self.content_h).clamp(0.06, 1.0);
        let min_thumb = 28.0_f32.min(track_h);
        let thumb_h = (track_h * ratio).clamp(min_thumb, track_h);
        let travel = (track_h - thumb_h).max(0.0);
        let ty = self.viewport.y + pad + travel * self.progress_y();
        let w = 3.5 + 4.0 * self.expand.clamp(0.0, 1.0);
        Some(Rect::new(self.viewport.right() - w - 3.0, ty, w, thumb_h))
    }

    /// Pointer move handler: updates hover expansion and 1:1 direct thumb dragging.
    pub fn on_pointer_move(&mut self, x: f32, y: f32) -> bool {
        if self.dragging {
            let max_y = self.max_y();
            if let Some(thumb) = self.thumb_rect() {
                let pad = 4.0;
                let track_h = (self.viewport.h - pad * 2.0).max(16.0);
                let travel = (track_h - thumb.h).max(1.0);
                let top = y - self.drag_grab_y;
                let frac = ((top - (self.viewport.y + pad)) / travel).clamp(0.0, 1.0);
                let new_y = frac * max_y;
                self.offset_y = new_y;
                self.target_y = new_y;
                self.wake();
                return true;
            }
        }
        let over = self.hit_strip().contains(x, y);
        let changed = over != self.hovered;
        self.hovered = over;
        if over {
            self.wake();
        }
        changed
    }

    /// Pointer down handler: begins 1:1 thumb drag or jumps one page when clicking track.
    pub fn on_pointer_down(&mut self, x: f32, y: f32) -> bool {
        if !self.hit_strip().contains(x, y) {
            return false;
        }
        let Some(thumb) = self.thumb_rect() else { return false };
        if y >= thumb.y && y <= thumb.bottom() {
            self.dragging = true;
            self.drag_grab_y = y - thumb.y;
            self.wake();
        } else {
            let dir = if y < thumb.y { -1.0 } else { 1.0 };
            self.key_page(dir);
        }
        true
    }

    pub fn on_pointer_up(&mut self) -> bool {
        if self.dragging {
            self.dragging = false;
            true
        } else {
            false
        }
    }

    /// Advance smooth inertia and scrollbar fade by `dt_secs`.
    /// Returns `true` ONLY while animating — callers stop their frame timer when `false` (`0.00%` idle CPU).
    pub fn step(&mut self, dt_secs: f32) -> bool {
        let dt = dt_secs.clamp(0.001, 0.05);
        let mut active = false;

        // Exponential ease-out inertia for smooth wheel/touchpad scroll.
        let alpha = 1.0 - (-18.0 * dt).exp();
        let dy = self.target_y - self.offset_y;
        if dy.abs() > 0.35 {
            self.offset_y += dy * alpha;
            active = true;
        } else if dy.abs() > 0.0 {
            self.offset_y = self.target_y;
        }

        let dx = self.target_x - self.offset_x;
        if dx.abs() > 0.35 {
            self.offset_x += dx * alpha;
            active = true;
        } else if dx.abs() > 0.0 {
            self.offset_x = self.target_x;
        }

        // Smooth hover/drag thickness expansion.
        let want_expand = if self.hovered || self.dragging { 1.0 } else { 0.0 };
        let de = want_expand - self.expand;
        if de.abs() > 0.01 {
            self.expand += de * (1.0 - (-16.0 * dt).exp());
            active = true;
        } else {
            self.expand = want_expand;
        }

        // Auto-hide opacity timer.
        if self.hovered || self.dragging || active {
            self.idle_secs = 0.0;
            self.visibility = 1.0;
        } else {
            let floor_vis = if matches!(self.mode, ScrollMode::AlwaysSubtle) { 0.38 } else { 0.0 };
            if self.idle_secs < 1.05 {
                self.idle_secs += dt;
                if self.visibility > floor_vis {
                    active = true;
                }
            } else if self.visibility > floor_vis + 0.01 {
                self.visibility = (self.visibility - dt * 2.6).max(floor_vis);
                active = true;
            } else {
                self.visibility = floor_vis;
            }
        }
        active
    }

    /// Draw the overlay scrollbar thumb (and optional floating scrubber label when dragging).
    pub fn draw(&self, dc: &DrawCtx, theme: &ThemeTokens, scrubber_label: Option<&str>) {
        if self.visibility <= 0.01 {
            return;
        }
        let Some(thumb) = self.thumb_rect() else { return };
        let base_c = if self.dragging {
            theme.accent
        } else if self.hovered {
            theme.text_secondary
        } else {
            theme.text_muted
        };
        let alpha = if self.dragging {
            0.95
        } else if self.hovered {
            0.78
        } else {
            0.55 * self.visibility
        };
        dc.fill_rounded(thumb, thumb.w * 0.5, base_c.with_alpha(alpha));

        if matches!(self.mode, ScrollMode::WithScrubberLabel) && self.dragging {
            if let Some(label) = scrubber_label {
                if !label.is_empty() {
                    let spec = FontSpec::caption().aligned(TextAlign::Center);
                    let w = (dc.measure_text_width(label, spec) + 20.0).max(64.0);
                    let h = 24.0;
                    let pill_min_y = self.viewport.y + 4.0;
                    let pill_max_y = (self.viewport.bottom() - h - 4.0).max(pill_min_y);
                    let pill = Rect::new(
                        thumb.x - w - 10.0,
                        (thumb.center_y() - h * 0.5).clamp(pill_min_y, pill_max_y),
                        w,
                        h,
                    );
                    dc.fill_rounded(pill, h * 0.5, theme.accent);
                    dc.draw_text(label, pill, spec, theme.accent_ink);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_area_clamps_drags_1_to_1_and_settles_to_zero_cpu() {
        let mut s = ScrollArea::new(ScrollMode::WithScrubberLabel);
        s.set_bounds(Rect::new(0.0, 0.0, 800.0, 400.0), 2000.0);
        assert_eq!(s.max_y(), 1600.0);
        assert!(s.wheel_y(300.0));
        // Step until settled; must eventually return false (0% idle CPU).
        let mut active = true;
        for _ in 0..300 {
            active = s.step(0.016);
            if !active {
                break;
            }
        }
        assert!(!active, "ScrollArea must settle to idle so timer stops");
        assert!((s.offset_y - 300.0).abs() < 1.0);

        // Hit strip is 14 DIP wide even while visual thumb is thin.
        let strip = s.hit_strip();
        assert_eq!(strip.w, 14.0);
        let thumb = s.thumb_rect().unwrap();
        assert!(s.on_pointer_down(strip.center_x(), thumb.center_y()));
        assert!(s.dragging);
        assert!(s.on_pointer_move(strip.center_x(), thumb.center_y() + 100.0));
        assert!(s.offset_y > 300.0);
        assert!(s.on_pointer_up());
        assert!(!s.dragging);
    }
}
