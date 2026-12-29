//! Headless 3-phase Live Tab Dragging, Tear-Off, and Magnetic Re-Attach engine (`TabStripEngine`).
//!
//! Shared across multi-tab AetherRS apps (`aethernotepad`, `aetherfiles`, and future tabbed apps)
//! with zero renderer coupling and zero runtime overhead:
//! - **Phase 1 (Reorder):** 1:1 cursor tracking + smooth (~120 ms) neighbor slide animations.
//! - **Phase 2 (Live Tear-Off):** Detach to a live in-process window during `WM_MOUSEMOVE` once the
//!   pointer crosses `tear_off_dip`, or enter live 1-tab window move immediately for single-tab windows.
//! - **Phase 3 (Live Magnetic Re-Attach):** Hysteresis band (`reattach_hysteresis_dip`) + exact slot
//!   calculation for docking back into any sibling window's tab bar without releasing the mouse button.
//!
//! Every app passes its own immutable `TabStripConfig` so customizing thresholds, animations, or
//! visual chrome in one app never affects another.

use std::time::{Duration, Instant};

/// 3-phase direct-manipulation tab drag state (Zen Browser / Chrome / Edge style).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDragPhase {
    /// Phase 1: dragging horizontally inside the tab bar (1:1 follow + smooth neighbor slide).
    Reorder,
    /// Phase 2 & 3: moving a live 1-tab detached window 1:1 with the cursor while probing other
    /// sibling windows for magnetic re-attach.
    Detached,
}

/// Per-app immutable tuning for `TabStripEngine`.
/// Apps can customize every threshold independently without modifying shared logic.
#[derive(Clone, Copy, Debug)]
pub struct TabStripConfig {
    /// Minimum pointer travel (DIP) from mouse-down before drag visuals activate.
    pub drag_start_dip: f32,
    /// Vertical distance (DIP) outside the tab bar that triggers live tear-off (for >1 tabs).
    pub tear_off_dip: f32,
    /// Extra vertical margin (DIP) around a target window's tab bar for magnetic re-attach.
    pub reattach_hysteresis_dip: f32,
    /// Brief cooldown right after a detach/re-attach handoff to prevent edge flicker.
    pub handoff_guard_ms: u64,
    /// Exponential decay factor per 16 ms frame for neighbor slide settling (~0.72 => ~120 ms settle).
    pub slide_decay_per_frame: f32,
    /// Whether this tab strip permits tearing tabs out into separate windows.
    pub can_tear_off: bool,
}

impl TabStripConfig {
    /// Default Zen Browser / Chrome / Edge feel.
    pub const fn browser_like() -> Self {
        Self {
            drag_start_dip: 4.0,
            tear_off_dip: 32.0,
            reattach_hysteresis_dip: 12.0,
            handoff_guard_ms: 140,
            slide_decay_per_frame: 0.72,
            can_tear_off: true,
        }
    }

    #[inline]
    pub fn px(&self, dpi: u32, dip: f32) -> i32 {
        ((dip * dpi.max(96) as f32) / 96.0).round() as i32
    }
}

impl Default for TabStripConfig {
    fn default() -> Self {
        Self::browser_like()
    }
}

/// Active tab-drag state shared by Notepad, File Explorer, and any tabbed AetherRS window.
#[derive(Clone, Copy, Debug)]
pub struct TabDragState {
    pub phase: TabDragPhase,
    /// Horizontal offset from grabbed tab's left edge to pointer at drag start (client px).
    pub grab_x: i32,
    /// Vertical offset from window top edge to pointer at drag start (screen px).
    pub grab_y: i32,
    /// Horizontal offset from window left edge to pointer when moving a Detached 1-tab window.
    pub win_grab_x: i32,
    /// Current client X of the pointer during Reorder for 1:1 floating tab rendering.
    pub cursor_x: i32,
    /// Pointer position at mouse-down to filter tiny accidental jitter.
    pub start_x: i32,
    pub start_y: i32,
    pub moved: bool,
    /// Brief hysteresis deadline right after live detach/re-attach to prevent edge flicker.
    pub guard_until: Instant,
}

impl TabDragState {
    /// Start a Phase 1 Reorder press on a tab.
    #[inline]
    pub fn begin_reorder(
        grab_x: i32,
        grab_y: i32,
        win_grab_x: i32,
        client_x: i32,
        client_y: i32,
    ) -> Self {
        Self {
            phase: TabDragPhase::Reorder,
            grab_x,
            grab_y,
            win_grab_x,
            cursor_x: client_x,
            start_x: client_x,
            start_y: client_y,
            moved: false,
            guard_until: Instant::now(),
        }
    }

    /// Enter Phase 2 Detached mode directly on a newly torn-off single-tab window.
    #[inline]
    pub fn begin_detached(
        grab_x: i32,
        grab_y: i32,
        win_grab_x: i32,
        cfg: &TabStripConfig,
    ) -> Self {
        Self {
            phase: TabDragPhase::Detached,
            grab_x,
            grab_y,
            win_grab_x,
            cursor_x: grab_x,
            start_x: 0,
            start_y: 0,
            moved: true,
            guard_until: Instant::now() + Duration::from_millis(cfg.handoff_guard_ms),
        }
    }

    /// Enter Phase 1 Reorder directly after magnetically docking into a target sibling window.
    #[inline]
    pub fn begin_reattached(
        grab_x: i32,
        grab_y: i32,
        win_grab_x: i32,
        client_x: i32,
        client_y: i32,
        cfg: &TabStripConfig,
    ) -> Self {
        Self {
            phase: TabDragPhase::Reorder,
            grab_x,
            grab_y,
            win_grab_x,
            cursor_x: client_x,
            start_x: client_x,
            start_y: client_y,
            moved: true,
            guard_until: Instant::now() + Duration::from_millis(cfg.handoff_guard_ms),
        }
    }

    /// Update pointer motion and check whether the drag-start deadzone has been cleared.
    #[inline]
    pub fn update_motion(&mut self, client_x: i32, client_y: i32, dpi: u32, cfg: &TabStripConfig) -> bool {
        self.cursor_x = client_x;
        if !self.moved {
            let dead = cfg.px(dpi, cfg.drag_start_dip).max(2);
            if (client_x - self.start_x).abs() >= dead || (client_y - self.start_y).abs() >= dead {
                self.moved = true;
            }
        }
        self.moved
    }

    /// True while inside the brief post-handoff hysteresis window.
    #[inline]
    pub fn is_guarded(&self) -> bool {
        Instant::now() < self.guard_until
    }

    /// Left X of the floating tab rendered 1:1 under the pointer during Phase 1 Reorder.
    #[inline]
    pub fn float_left(&self) -> i32 {
        self.cursor_x - self.grab_x
    }

    /// True if a multi-tab window should tear off into a live detached window at `client_y`.
    #[inline]
    pub fn should_tear_off(
        &self,
        client_y: i32,
        bar_top: i32,
        bar_bottom: i32,
        tab_count: usize,
        dpi: u32,
        cfg: &TabStripConfig,
    ) -> bool {
        if !cfg.can_tear_off || tab_count <= 1 || !self.moved || self.is_guarded() {
            return false;
        }
        let thr = cfg.px(dpi, cfg.tear_off_dip);
        client_y < bar_top - thr || client_y > bar_bottom + thr
    }

    /// Compute the target window `(left, top)` screen coordinates during Phase 2 Detached movement.
    #[inline]
    pub fn detached_window_origin(&self, screen_x: i32, screen_y: i32) -> (i32, i32) {
        (screen_x - self.win_grab_x, screen_y - self.grab_y)
    }

    /// Compute the target reorder slot index when dragging a tab horizontally inside `[strip_x0, ...)`.
    #[inline]
    pub fn reorder_slot(
        &self,
        strip_x0: i32,
        tab_w: i32,
        tab_count: usize,
    ) -> usize {
        if tab_count <= 1 || tab_w <= 0 {
            return 0;
        }
        let center_x = self.float_left() + tab_w / 2;
        let raw = (center_x - strip_x0).div_euclid(tab_w);
        raw.clamp(0, (tab_count - 1) as i32) as usize
    }

    /// True if a pointer at target window's `(local_x, local_y)` is inside the magnetic re-attach
    /// zone (including `reattach_hysteresis_dip` margin).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn in_reattach_band(
        local_x: i32,
        local_y: i32,
        strip_x0: i32,
        strip_x1: i32,
        bar_top: i32,
        bar_bottom: i32,
        dpi: u32,
        cfg: &TabStripConfig,
    ) -> bool {
        let hyst = cfg.px(dpi, cfg.reattach_hysteresis_dip);
        local_x >= strip_x0 - hyst
            && local_x <= strip_x1 + hyst
            && local_y >= bar_top - hyst
            && local_y <= bar_bottom + hyst
    }

    /// Compute the exact insertion index (`0..=target_count`) when magnetically docking into a
    /// sibling window's tab bar.
    #[inline]
    pub fn reattach_insert_slot(
        local_x: i32,
        strip_x0: i32,
        tab_w: i32,
        target_count: usize,
    ) -> usize {
        if target_count == 0 || tab_w <= 0 {
            return 0;
        }
        let raw = (local_x - strip_x0 + tab_w / 2).div_euclid(tab_w);
        raw.clamp(0, target_count as i32) as usize
    }
}

/// Smooth (~120 ms) per-tab horizontal slide animation offsets with automatic zero-CPU settle.
#[derive(Clone, Debug, Default)]
pub struct TabSlideAnim {
    offsets: Vec<f32>,
}

impl TabSlideAnim {
    #[inline]
    pub fn new() -> Self {
        Self { offsets: Vec::new() }
    }

    #[inline]
    pub fn as_slice(&self) -> &[f32] {
        &self.offsets
    }

    #[inline]
    pub fn sync_len(&mut self, len: usize) {
        self.offsets.resize(len, 0.0);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.offsets.clear();
    }

    #[inline]
    pub fn offset_px(&self, idx: usize) -> i32 {
        self.offsets.get(idx).copied().unwrap_or(0.0).round() as i32
    }

    /// Apply a visual counter-offset to neighbors after moving a tab from `from` to `to` so they
    /// smoothly glide into their new slots rather than teleporting.
    pub fn on_move(&mut self, from: usize, to: usize, tab_w: i32, tab_count: usize) {
        self.sync_len(tab_count);
        if from == to || tab_w <= 0 {
            return;
        }
        let w = tab_w as f32;
        if to > from {
            // Dragged right: tabs in `from..to` shifted left by 1 slot; start them +tab_w right.
            for off in self.offsets.iter_mut().take(to).skip(from) {
                *off += w;
            }
        } else {
            // Dragged left: tabs in `(to + 1)..=from` shifted right by 1 slot; start them -tab_w left.
            for off in self.offsets.iter_mut().take((from + 1).min(tab_count)).skip(to + 1) {
                *off -= w;
            }
        }
        if to < self.offsets.len() {
            self.offsets[to] = 0.0;
        }
    }

    /// Apply a smooth opening-gap animation when a tab is magnetically inserted at `insert_idx`.
    pub fn on_insert(&mut self, insert_idx: usize, tab_w: i32, new_count: usize) {
        self.sync_len(new_count);
        if tab_w <= 0 {
            return;
        }
        let w = tab_w as f32;
        for off in self.offsets.iter_mut().skip(insert_idx + 1) {
            *off -= w;
        }
        if insert_idx < self.offsets.len() {
            self.offsets[insert_idx] = 0.0;
        }
    }

    /// Advance one ~16 ms animation tick. Returns `true` while still moving, `false` once fully
    /// settled at `0.0` (callers should stop their timer immediately for 0.00% idle CPU).
    pub fn tick(&mut self, cfg: &TabStripConfig) -> bool {
        let decay = cfg.slide_decay_per_frame.clamp(0.1, 0.95);
        let mut active = false;
        for off in &mut self.offsets {
            if off.abs() > 0.35 {
                *off *= decay;
                if off.abs() <= 0.35 {
                    *off = 0.0;
                } else {
                    active = true;
                }
            } else {
                *off = 0.0;
            }
        }
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_tear_off_and_reattach_math_is_consistent() {
        let cfg = TabStripConfig::browser_like();
        let mut td = TabDragState::begin_reorder(40, 18, 120, 140, 18);
        assert!(!td.update_motion(142, 18, 96, &cfg));
        assert!(td.update_motion(146, 18, 96, &cfg));
        assert_eq!(td.float_left(), 106);

        // With strip starting at 100 and tab_w = 100 across 3 tabs:
        // float_left = 106 => center = 156 => slot 0.
        assert_eq!(td.reorder_slot(100, 100, 3), 0);
        td.cursor_x = 260; // float_left = 220 => center = 270 => slot 1
        assert_eq!(td.reorder_slot(100, 100, 3), 1);

        // Tear-off requires crossing >32 DIP outside [0, 40] when >1 tab.
        assert!(!td.should_tear_off(70, 0, 40, 3, 96, &cfg));
        assert!(td.should_tear_off(75, 0, 40, 3, 96, &cfg));
        // Single-tab windows do not tear off (they move directly in Detached mode).
        assert!(!td.should_tear_off(90, 0, 40, 1, 96, &cfg));

        // Magnetic re-attach band includes 12 DIP hysteresis around [0, 40].
        assert!(TabDragState::in_reattach_band(150, 50, 100, 400, 0, 40, 96, &cfg));
        assert!(!TabDragState::in_reattach_band(150, 60, 100, 400, 0, 40, 96, &cfg));
        assert_eq!(TabDragState::reattach_insert_slot(210, 100, 100, 2), 1);
        assert_eq!(TabDragState::reattach_insert_slot(340, 100, 100, 2), 2);
    }

    #[test]
    fn neighbor_slide_anim_settles_cleanly_to_zero() {
        let cfg = TabStripConfig::browser_like();
        let mut anim = TabSlideAnim::new();
        anim.on_move(0, 1, 140, 3);
        assert_eq!(anim.offset_px(0), 140);
        assert_eq!(anim.offset_px(1), 0);

        let mut ticks = 0;
        while anim.tick(&cfg) && ticks < 64 {
            ticks += 1;
        }
        assert!(ticks > 5 && ticks < 30, "expected ~120ms settle, got {ticks} ticks");
        assert_eq!(anim.offset_px(0), 0);
    }
}
