//! Sizes and places in the panel. Pure, except `sd`, so tests can check that nothing overlaps.

use crate::shell::prelude::s;

// Sizes in dip (before the DPI scale).
pub const QS_W: i32 = 400;
pub const QS_PAD: i32 = 16;
pub const QS_HEADH: i32 = 32;
pub const QS_ROWH: i32 = 36;
pub const QS_VGAP: i32 = 10;
// Every tile is visible at once when the screen has room; four in a row keep the panel low.
pub const QS_VPH: i32 = QS_TROWS * QS_TILEH + (QS_TROWS - 1) * QS_TGAP;
pub const QS_AUDH: i32 = 44;
pub const QS_TILEH: i32 = 58;
pub const QS_TGAP: i32 = 8;
pub const QS_TROWS: i32 = 4;
pub const QS_TCOLS: i32 = 4;

/// Scales dip to px (integers).
pub fn sd(v: i32) -> i32 {
    s(v as f32)
}

/// Vertical layout of the Quick Settings panel in px at `dpi` (96 = 100%). Pure, so tests can check it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QsVLayout {
    pub vp_top: i32,
    pub vp_h: i32,
    pub content_h: i32,
    pub tail: i32,
    pub total_h: i32,
}

/// `work_h` is the work-area height in px; `has_bri` is true when the brightness slider is shown.
pub fn qs_vlayout(dpi: i32, work_h: i32, has_bri: bool) -> QsVLayout {
    let p = |v: i32| (v as f32 * dpi as f32 / 96.0).round() as i32;
    let vp_top = p(QS_PAD) + p(QS_HEADH) + p(QS_VGAP);
    let bri = if has_bri { p(4) + p(QS_ROWH) } else { 0 };
    // everything below the tiles is fixed; the tile viewport takes the rest
    let tail = p(QS_VGAP) + 1 + p(QS_VGAP) + p(QS_ROWH) + bri + p(QS_VGAP) + p(QS_AUDH) + p(QS_PAD);
    let max_h = (work_h - p(24)).max(p(420));
    let content_h = QS_TROWS * p(QS_TILEH) + (QS_TROWS - 1) * p(QS_TGAP);
    let room = (max_h - vp_top - tail).max(p(QS_TILEH));
    let vp_h = p(QS_VPH).min(room);
    QsVLayout { vp_top, vp_h, content_h, tail, total_h: vp_top + vp_h + tail }
}

/// Vertical rects of the Quick Settings footer in px: divider line, volume row, optional
/// brightness row and the audio output row. `sc` scales a design value to px (the shell passes
/// `sd`, tests pass their own DPI scale), so drawing and hit testing read the same numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QsFooterRects {
    pub div_y: i32,
    pub vol: (i32, i32),
    pub bri: Option<(i32, i32)>,
    pub audio: (i32, i32),
}

pub fn qs_footer_rects(sc: impl Fn(i32) -> i32, vp_b: i32, has_bri: bool) -> QsFooterRects {
    let div_y = vp_b + sc(QS_VGAP);
    let mut y = div_y + 1 + sc(QS_VGAP);
    let vol = (y, y + sc(QS_ROWH));
    y += sc(QS_ROWH);
    let bri = if has_bri {
        y += sc(4);
        let r = (y, y + sc(QS_ROWH));
        y += sc(QS_ROWH);
        Some(r)
    } else {
        None
    };
    y += sc(QS_VGAP);
    QsFooterRects { div_y, vol, bri, audio: (y, y + sc(QS_AUDH)) }
}

/// Slider track (left, right) in px for a row of content width `cw`; the label sits left of it
/// and the percent text in the last 50 px. Drawing and hit testing both use these columns.
pub fn qs_slider_cols(dpi: i32, cw: i32) -> (i32, i32) {
    let p = |v: i32| (v as f32 * dpi as f32 / 96.0).round() as i32;
    (p(QS_PAD) + p(118), cw - p(QS_PAD) - p(50))
}
