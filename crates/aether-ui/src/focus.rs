//! The frame around what the keyboard would use, for windows that draw with Direct2D themselves.

use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ROUNDED_RECT, ID2D1RenderTarget, ID2D1SolidColorBrush};

/// Between `BeginDraw` and `EndDraw`, after everything else. Two lines, so that it is seen on every ground, also on a
/// picture or a video. `at` is what `aether_core::uia::offer` answered, in the units of the target.
pub fn draw_focus_frame_d2d(rt: &ID2D1RenderTarget, br: &ID2D1SolidColorBrush, at: aether_core::uia::Area, scale: f32) {
    let [l, t, r, b] = at;
    for (out, light) in [(1.0, 1.0), (2.5, 0.06)] {
        let o = out * scale;
        // A place at the edge of the window keeps its frame inside it.
        let rect = D2D_RECT_F { left: (l - o).max(1.0), top: (t - o).max(1.0), right: r + o, bottom: b + o };
        let radius = 6.0 * scale;
        // SAFETY: the caller is drawing on this target, and the brush is one of it.
        unsafe {
            br.SetColor(&D2D1_COLOR_F { r: light, g: light, b: light, a: 1.0 });
            rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, br, 1.5 * scale, None);
        }
    }
}
