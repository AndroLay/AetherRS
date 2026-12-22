//! Layout checks for the open notch Home tab and the System card chips.
//! Run with `cargo test --test notch_layout`. Pure geometry: no window or DirectWrite needed.
use aether_rs::shell::notch::{home_columns, sys_chip_cols, sys_net_label_max};

const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
// Logical panel widths: the open panel is 660 wide, narrower on small screens.
const PANEL_W: [f32; 4] = [660.0, 520.0, 420.0, 360.0];
const EPS: f32 = 0.01;

// Every (scale, width) case the open panel can take, with the sf()-scaled pad and gap.
fn cases() -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::new();
    for &s in &SCALES {
        for &w in &PANEL_W {
            out.push((s, w * s, 12.0 * s, 10.0 * s));
        }
    }
    out
}

#[test]
fn home_columns_are_ordered_and_inside_panel() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        assert!(cols[0].0 >= -EPS, "scale {s} width {w}: left edge outside panel");
        assert!(cols[2].1 <= w + EPS, "scale {s} width {w}: right edge outside panel");
        for (i, c) in cols.iter().enumerate() {
            assert!(c.1 > c.0 + 1.0, "scale {s} width {w}: column {i} has no width");
        }
        for i in 0..2 {
            // columns are separated by the gap and never overlap
            let space = cols[i + 1].0 - cols[i].1;
            assert!(
                (space - gap).abs() < EPS,
                "scale {s} width {w}: columns {i} and {} gap is {space}, expected {gap}",
                i + 1
            );
        }
    }
}

#[test]
fn home_columns_keep_media_wider_than_timer_and_system() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        let media = cols[0].1 - cols[0].0;
        let timer = cols[1].1 - cols[1].0;
        let sys = cols[2].1 - cols[2].0;
        assert!((timer - sys).abs() < EPS, "scale {s} width {w}: timer and system widths differ");
        assert!((media / timer - 1.42).abs() < 0.01, "scale {s} width {w}: media ratio {}", media / timer);
    }
}

#[test]
fn sys_chips_stay_inside_card_and_do_not_overlap() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        let (l, r) = cols[2];
        let chips = sys_chip_cols(l, r, pad, sf_gap(s));
        assert!(chips[0].0 >= l + pad - EPS, "scale {s} width {w}: first chip leaves card");
        assert!(chips[1].1 <= r - pad + EPS, "scale {s} width {w}: second chip leaves card");
        assert!(chips[0].1 <= chips[1].0, "scale {s} width {w}: chips overlap");
        assert!(chips[0].1 - chips[0].0 > 0.0 && chips[1].1 - chips[1].0 > 0.0);
    }
}

#[test]
fn sys_network_label_does_not_overlap_title() {
    for (s, w, pad, gap) in cases() {
        let cols = home_columns(w, pad, gap);
        let (l, r) = cols[2];
        let title_w = 68.0 * s;
        let label_gap = 6.0 * s;
        let max = sys_net_label_max(l, r, pad, title_w, label_gap);
        assert!(max >= 0.0, "scale {s} width {w}: negative label width");
        // label box is right-aligned at r - pad and starts after the title
        let label_left = r - pad - max;
        assert!(
            label_left + EPS >= l + pad + title_w,
            "scale {s} width {w}: network label overlaps the System title"
        );
    }
}

fn sf_gap(s: f32) -> f32 {
    // the chip gap in render.rs is sf(6.0)
    6.0 * s
}
