//! Which designs a widget has. The first is the one it always had; the others are chosen in Edit Desktop or its menu.

use super::face_big::{x_clock_big, x_month_big, x_today_big};
use super::face_calendar::cal_rows;
use super::face_cores::x_cores;
use super::face_controls::x_mini_slim;
use super::face_lines::{system_lines_height, system_strip_width, x_network_curve, x_system_lines, x_system_strip};
use super::history::wg_kind;
use super::kit::Cx;

/// Names of the designs of a widget; empty when it has only one.
pub(super) fn designs_of(id: &str) -> &'static [&'static str] {
    match wg_kind(id) {
        "clock" => &["Classic", "Large time"],
        "today" | "calendar" => &["Classic", "Large date"],
        "cpu" => &["Classic", "Cores"],
        "system" => &["Classic", "Lines", "Blocks", "Strip"],
        "network" => &["Classic", "Curve"],
        "mini" => &["Classic", "Slim"],
        _ => &[],
    }
}

/// Width and height in DIP of a design that brings its own size. None = the size of the widget counts.
pub(super) fn design_size(id: &str, design: u8) -> Option<(f32, f32)> {
    Some(match (wg_kind(id), design) {
        ("clock", 1) => (316.0, 158.0),
        ("today", 1) => (150.0, 150.0),
        ("calendar", 1) => (300.0, 120.0 + cal_rows() as f32 * 26.0),
        ("mini", 1) => (316.0, 62.0),
        ("cpu", 1) => (316.0, 150.0),
        ("system", 1 | 2) => (300.0, system_lines_height()),
        ("system", 3) => (system_strip_width(), 40.0),
        _ => return None,
    })
}

/// Draws the chosen design. False = it is the usual one, or one that this version doesn't know.
pub(super) fn draw_design(id: &str, c: &mut Cx) -> bool {
    match (id, c.style.design) {
        ("clock", 1) => x_clock_big(c),
        ("today", 1) => x_today_big(c),
        ("calendar", 1) => x_month_big(c),
        ("mini", 1) => x_mini_slim(c),
        ("network", 1) => x_network_curve(c),
        ("cpu", 1) => x_cores(c),
        ("system", d @ 1..=2) => x_system_lines(c, d == 2),
        ("system", 3) => x_system_strip(c),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_design_with_its_own_size_has_a_name() {
        for d in aether_schema::widget_catalog::BUILTIN_WIDGETS {
            let names = designs_of(d.id);
            assert!(names.is_empty() || names.len() > 1 && names[0] == "Classic", "{}", d.id);
            assert_eq!(design_size(d.id, 0), None, "{}", d.id);
            for n in names.len().max(1)..10 {
                assert_eq!(design_size(d.id, n as u8), None, "{} {n}", d.id);
            }
        }
    }
}
