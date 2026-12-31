//! The colours a widget is drawn in. Without a card it stands on the wallpaper, so its text is light or dark after the
//! part of the wallpaper behind it, not after the theme. A text colour chosen for the widget always wins.

use aether_widget_sdk::{WidgetStyle, WidgetSurface};
use crate::bar::{Ground, PILLS};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE, Palette, on_wallpaper};
use super::backdrop::rgb_to_d2d;
use super::board::{PREVIEW_SLOT, wg_slot_to_pill};

/// `light` runs from 0 to 1. Around the limit the answer stays what it was, so that a widget doesn't change its colour
/// with every small step.
fn ground(before: Ground, light: f32) -> Ground {
    let limit = match before {
        Ground::Unknown => 0.62,
        Ground::Dark => 0.66,
        Ground::Bright => 0.58,
    };
    if light > limit { Ground::Bright } else { Ground::Dark }
}

/// The colours for the widget in `slot`, and whether its text needs a soft shadow, because the wallpaper behind it is
/// both light and dark, neither of them, or moves.
pub(super) fn widget_palette(slot: usize, style: WidgetStyle) -> (Palette, bool) {
    let mut pal = *PALETTE.borrow();
    let mut shadow = false;
    if style.surface == WidgetSurface::Transparent && style.bg_rgb.is_none() && slot != PREVIEW_SLOT {
        let pi = wg_slot_to_pill(slot) as usize;
        let at = PILLS.borrow().get(pi).copied().unwrap_or_default();
        let area = RECT { left: at.x, top: at.y, right: at.x + at.w, bottom: at.y + at.ht };
        if let Some((light, spread)) = crate::mica::wallpaper_light(area) {
            let now = ground(at.ground, light);
            if now != at.ground {
                PILLS.borrow_mut()[pi].ground = now;
            }
            pal = on_wallpaper(pal, now == Ground::Bright, LIGHT.get());
            shadow = spread > 0.45 || (0.48..0.76).contains(&light) || crate::hooks::wallapps_live_here();
        }
    }
    if let Some(rgb) = style.text_rgb {
        pal.text = rgb_to_d2d(rgb, 1.0);
        pal.sub = rgb_to_d2d(rgb, 0.72);
        shadow = false;
    }
    (pal, shadow)
}

/// Black or white, whichever reads better on the accent.
pub fn on_accent(a: D2D1_COLOR_F) -> D2D1_COLOR_F {
    if 0.299 * a.r + 0.587 * a.g + 0.114 * a.b > 0.62 { crate::drawing::rgba(16, 18, 24, 1.0) } else { crate::drawing::rgba(255, 255, 255, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_follows_the_wallpaper_but_does_not_flicker() {
        assert_eq!(ground(Ground::Unknown, 0.7), Ground::Bright);
        assert_eq!(ground(Ground::Unknown, 0.6), Ground::Dark);
        for light in [0.59, 0.62, 0.65] {
            assert_eq!(ground(Ground::Dark, light), Ground::Dark, "{light}");
            assert_eq!(ground(Ground::Bright, light), Ground::Bright, "{light}");
        }
        assert_eq!(ground(Ground::Dark, 0.67), Ground::Bright);
        assert_eq!(ground(Ground::Bright, 0.57), Ground::Dark);
    }
}
