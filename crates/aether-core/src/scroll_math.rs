//! Panic-free clamping and unified scrollbar thumb geometry shared across all AetherRS apps.
//!
//! Eliminates `f32::clamp` / `i32::clamp` `min > max` panics when windows shrink or minimize
//! at HiDPI (125%–200%) across Media Player, Photos, File Explorer, Task Manager, Shell, and `aether-ui`.

/// Clamp `v` into `[lo, hi]` without ever panicking if `lo > hi` or `v`/`lo`/`hi` is NaN.
#[inline]
pub fn clamp_f32_safe(v: f32, lo: f32, hi: f32) -> f32 {
    if !lo.is_finite() && !hi.is_finite() {
        return 0.0;
    }
    let (a, b) = if !lo.is_finite() {
        (hi, hi)
    } else if !hi.is_finite() {
        (lo, lo)
    } else if lo <= hi {
        (lo, hi)
    } else {
        (hi, hi)
    };
    if !v.is_finite() {
        return a;
    }
    v.clamp(a, b)
}

/// Clamp `v` into `[lo, hi]` without ever panicking if `lo > hi`.
#[inline]
pub fn clamp_i32_safe(v: i32, lo: i32, hi: i32) -> i32 {
    if hi < lo {
        return hi;
    }
    v.clamp(lo, hi)
}

/// Computed scrollbar thumb position and length in floating-point coordinates (DIP or pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarMetrics {
    pub thumb_pos: f32,
    pub thumb_len: f32,
    pub track_len: f32,
}

impl ScrollbarMetrics {
    /// Compute safe scrollbar thumb position and length along an axis (`track_start..track_start+track_len`).
    /// Returns `None` when content fits in viewport or track is too tiny to draw.
    pub fn compute(
        track_start: f32,
        track_len: f32,
        viewport: f32,
        content: f32,
        scroll: f32,
        min_thumb: f32,
    ) -> Option<Self> {
        let max_scroll = content - viewport;
        if !track_len.is_finite()
            || !viewport.is_finite()
            || !content.is_finite()
            || track_len <= 1.0
            || viewport <= 0.0
            || max_scroll <= 0.5
        {
            return None;
        }
        let min_t = clamp_f32_safe(min_thumb, 4.0, track_len);
        let raw_len = track_len * (viewport / content.max(viewport));
        let thumb_len = clamp_f32_safe(raw_len, min_t, track_len);
        let frac = clamp_f32_safe(scroll / max_scroll, 0.0, 1.0);
        let travel = (track_len - thumb_len).max(0.0);
        Some(Self {
            thumb_pos: track_start + travel * frac,
            thumb_len,
            track_len,
        })
    }

    /// Integer pixel variant for GDI/Canvas scrollbars (`files/search_view`, `files/term`, `files/details`).
    /// Returns `Some((thumb_pos, thumb_len))` guaranteed never to panic on any tiny viewport.
    pub fn compute_i32(
        track_start: i32,
        track_len: i32,
        viewport: i32,
        content: i32,
        scroll: i32,
        min_thumb: i32,
    ) -> Option<(i32, i32)> {
        if track_len <= 1 || viewport <= 0 || content <= viewport {
            return None;
        }
        let m = Self::compute(
            track_start as f32,
            track_len as f32,
            viewport as f32,
            content as f32,
            scroll as f32,
            min_thumb.max(4) as f32,
        )?;
        let len = (m.thumb_len.round() as i32).clamp(1, track_len);
        let pos = clamp_i32_safe(m.thumb_pos.round() as i32, track_start, track_start + track_len - len);
        Some((pos, len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_clamps_never_panic_on_inverted_or_nan_bounds() {
        assert_eq!(clamp_f32_safe(15.0, 42.0, 20.0), 20.0);
        assert_eq!(clamp_f32_safe(f32::NAN, 0.0, 10.0), 0.0);
        assert_eq!(clamp_i32_safe(5, 24, 1), 1);
        assert_eq!(clamp_i32_safe(-3, 0, -1), -1);
    }

    #[test]
    fn scrollbar_metrics_survives_tiny_and_hidpi_viewports() {
        assert!(ScrollbarMetrics::compute(0.0, 0.0, 100.0, 500.0, 50.0, 42.0).is_none());
        let tiny = ScrollbarMetrics::compute(10.0, 18.0, 100.0, 500.0, 200.0, 42.0).unwrap();
        assert_eq!(tiny.thumb_len, 18.0);
        assert_eq!(tiny.thumb_pos, 10.0);
        let i32_tiny = ScrollbarMetrics::compute_i32(4, 12, 20, 400, 100, 24).unwrap();
        assert_eq!(i32_tiny, (4, 12));
    }
}
