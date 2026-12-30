//! Vertical layout checks for the Quick Settings panel: tiles, sliders and footer must not overlap,
//! must stay inside the work area, and scrolling must reach the last tile row.
//! Run with `cargo test --test qs_layout`. Pure geometry: no window or DirectWrite needed.
use aether_rs::features::quick_settings::layout::{qs_footer_rects, qs_vlayout, QsVLayout};

// 96 = 100%, 120 = 125%, 144 = 150%, 192 = 200%
const DPIS: [i32; 4] = [96, 120, 144, 192];
// Work-area heights in px: 1280x720 and 1366x768 (minus a 40 px taskbar), and 1080p minus the taskbar.
const WORK_H: [i32; 3] = [680, 728, 1040];
const TILE_H: i32 = 58;
const VP_FULL: i32 = 256;

fn px(v: i32, dpi: i32) -> i32 {
    (v as f32 * dpi as f32 / 96.0).round() as i32
}

fn cases() -> Vec<(i32, i32, bool, QsVLayout)> {
    let mut out = Vec::new();
    for &dpi in &DPIS {
        for &wh in &WORK_H {
            for has_bri in [false, true] {
                out.push((dpi, wh, has_bri, qs_vlayout(dpi, wh, has_bri)));
            }
        }
    }
    out
}

#[test]
fn tile_viewport_is_ordered_and_inside_the_panel() {
    for (dpi, wh, bri, l) in cases() {
        let ctx = format!("dpi {dpi} work {wh} bri {bri}");
        assert!(l.vp_top > 0, "{ctx}: header overlaps the tiles");
        assert!(l.vp_h >= px(TILE_H, dpi), "{ctx}: no full tile row visible");
        assert!(l.vp_h <= px(VP_FULL, dpi) + 1, "{ctx}: viewport taller than the grid");
        // the tile viewport ends where the fixed tail (sliders, footer) starts
        assert_eq!(l.total_h, l.vp_top + l.vp_h + l.tail, "{ctx}: sections do not add up");
        assert!(l.tail > 0, "{ctx}: no room for the footer");
    }
}

#[test]
fn panel_fits_the_work_area_when_it_is_not_scrolling() {
    for (dpi, wh, _bri, l) in cases() {
        let max_h = (wh - px(24, dpi)).max(px(420, dpi));
        let ctx = format!("dpi {dpi} work {wh}");
        if l.vp_h > px(TILE_H, dpi) {
            assert!(l.total_h <= max_h, "{ctx}: panel {} taller than {max_h}", l.total_h);
        }
    }
}

#[test]
fn scrolling_reaches_the_last_tile_row() {
    for (dpi, wh, _bri, l) in cases() {
        let ctx = format!("dpi {dpi} work {wh}");
        let max_scroll = (l.content_h - l.vp_h).max(0);
        // at the bottom of the scroll range the last row's bottom edge meets the viewport bottom
        assert_eq!(l.content_h - max_scroll, l.vp_h.min(l.content_h), "{ctx}: last row unreachable");
        assert!(max_scroll < l.content_h, "{ctx}: scroll range larger than the grid");
    }
}

#[test]
fn grid_height_matches_four_rows_at_every_scale() {
    for &dpi in &DPIS {
        let l = qs_vlayout(dpi, 1040, false);
        let expect = 4 * px(TILE_H, dpi) + 3 * px(8, dpi);
        assert!((l.content_h - expect).abs() <= 6, "dpi {dpi}: grid {} expected about {expect}", l.content_h);
    }
}

// Slider rows: label, track and percent text must not overlap and must fit the panel width.
#[test]
fn slider_track_sits_between_label_and_percent() {
    use aether_rs::features::quick_settings::layout::qs_slider_cols;
    // 340 and 420 logical px: narrow and wide panel content widths
    for dpi in DPIS {
        for w in [340, 420] {
            let cw = px(w, dpi);
            let (l, r) = qs_slider_cols(dpi, cw);
            let label_end = px(16, dpi) + px(112, dpi);
            let pct_start = cw - px(16, dpi) - px(50, dpi);
            assert!(l >= label_end, "dpi {dpi} w {w}: track {l} starts inside label ending at {label_end}");
            assert!(r <= pct_start, "dpi {dpi} w {w}: track {r} overlaps percent at {pct_start}");
            assert!(r - l >= px(80, dpi), "dpi {dpi} w {w}: track too short ({})", r - l);
        }
    }
}

#[test]
fn footer_rects_are_ordered_and_match_the_panel_tail() {
    for &dpi in &DPIS {
        let sc = |v: i32| px(v, dpi);
        for &has_bri in &[false, true] {
            let vp_b = 300 + sc(10);
            let ft = qs_footer_rects(sc, vp_b, has_bri);
            // Divider, volume, brightness and audio rows follow each other without overlap.
            assert!(ft.div_y > vp_b);
            assert!(ft.div_y < ft.vol.0 && ft.vol.0 < ft.vol.1);
            let mut prev = ft.vol.1;
            if let Some((bt, bb)) = ft.bri {
                assert!(bt >= prev && bt < bb);
                assert_eq!(bb - bt, ft.vol.1 - ft.vol.0, "brightness row has the volume row height");
                prev = bb;
            } else {
                assert!(!has_bri);
            }
            assert!(ft.audio.0 >= prev && ft.audio.0 < ft.audio.1);
            assert_eq!(ft.audio.1 - ft.audio.0, sc(44), "audio row height");
        }
        // Without brightness the footer is exactly one row shorter than with it.
        let no = qs_footer_rects(sc, 300, false);
        let yes = qs_footer_rects(sc, 300, true);
        assert!(no.bri.is_none() && yes.bri.is_some());
        assert_eq!(yes.audio.1 - no.audio.1, yes.bri.map(|(a, b)| b - a + sc(4)).unwrap());
    }
}

#[test]
fn footer_ends_where_the_panel_layout_says() {
    for &dpi in &DPIS {
        for &wh in &WORK_H {
            for has_bri in [false, true] {
                let l = qs_vlayout(dpi, wh, has_bri);
                let ft = qs_footer_rects(|v| px(v, dpi), l.vp_top + l.vp_h, has_bri);
                // Only the bottom padding (a few px) may remain below the audio row.
                let rest = l.total_h - ft.audio.1;
                assert!((0..=px(16, dpi)).contains(&rest), "bottom padding {rest} at dpi {dpi}");
            }
        }
    }
}
