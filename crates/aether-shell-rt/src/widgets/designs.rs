//! Which designs a widget has. The first is the one it always had; the others are chosen in Edit Desktop or its menu.

use super::face_big::{x_clock_big, x_month_big, x_today_big};
use super::face_calendar::cal_rows;
use super::face_cores::x_cores;
use super::face_command::{BUTTONS, COMMAND, SLIDERS, x_buttons, x_command, x_sliders};
use super::face_controls::x_mini_slim;
use super::face_duties::{
    AGENDA_TASKS, FOCUS_PLAYER, MONTH_SIZES, TASKS, TASKS_COUNTED, x_agenda_tasks, x_focus_player, x_month_events, x_tasks,
};
use super::face_lines::{system_lines_height, system_strip_width, x_network_curve, x_system_lines, x_system_strip};
use super::face_meters::{
    COLUMNS, CPU_GRAPH, GRAPHS, MEMORY_DISK, METER, MIRROR, NETWORK_PLAYER, ROWS, TWO_CURVES, What, x_busy_lines, x_cpu_graph, x_memory_disk,
    x_meter, x_meter_columns, x_meter_graphs, x_meter_rows, x_network_mirror, x_network_player, x_network_two,
};
use super::face_player::{CARD, LINE, Player, x_player};
use super::face_poster::{DAY_POSTER, POSTER_SIZES, x_clock_poster, x_day_poster};
use super::history::wg_kind;
use super::kit::Cx;

/// Names of the designs of a widget; empty when it has only one.
pub(super) fn designs_of(id: &str) -> &'static [&'static str] {
    match wg_kind(id) {
        "clock" => &["Classic", "Large time", "Poster", "Poster, centered", "Wide poster", "Outlined poster"],
        "today" => &["Classic", "Large date", "Poster"],
        "calendar" => &["Classic", "Large date", "With events", "Tall with events", "Outlined with events"],
        "cpu" => &["Classic", "Cores", "Meter", "Graph and cores"],
        "memory" => &["Classic", "Meter", "With storage"],
        "storage" | "batteryring" | "gpu" => &["Classic", "Meter"],
        "system" => &["Classic", "Lines", "Blocks", "Strip", "Meters", "Columns", "Graphs"],
        "network" => &["Classic", "Curve", "With player", "Mirrored", "Two curves"],
        "mini" => &["Classic", "Slim", "Card", "Line"],
        "todo" => &["Classic", "List", "Count"],
        "agenda" => &["Classic", "With tasks"],
        "timer" => &["Classic", "With player"],
        "topapps" => &["Classic", "Lines"],
        "search" => &["Classic", "Command bar"],
        "shortcuts" => &["Classic", "Buttons"],
        "toggles" => &["Classic", "With sliders"],
        _ => &[],
    }
}

/// Width and height in DIP of a design that brings its own size. None = the size of the widget counts.
pub(super) fn design_size(id: &str, design: u8) -> Option<(f32, f32)> {
    Some(match (wg_kind(id), design) {
        ("clock", 1) => (316.0, 158.0),
        ("clock", n @ 2..=5) => POSTER_SIZES[usize::from(n) - 2],
        ("today", 1) => (150.0, 150.0),
        ("today", 2) => DAY_POSTER,
        ("calendar", 1) => (300.0, 120.0 + cal_rows() as f32 * 26.0),
        ("calendar", n @ 2..=4) => MONTH_SIZES[usize::from(n) - 2],
        ("mini", 1) => (316.0, 62.0),
        ("mini", 2) => CARD,
        ("mini", 3) => LINE,
        ("cpu", 1) => (316.0, 150.0),
        ("cpu", 2) | ("memory" | "storage" | "batteryring" | "gpu", 1) => METER,
        ("cpu", 3) => CPU_GRAPH,
        ("memory", 2) => MEMORY_DISK,
        ("system", 1 | 2) => (300.0, system_lines_height()),
        ("system", 3) => (system_strip_width(), 40.0),
        ("system", 4) => ROWS,
        ("system", 5) => COLUMNS,
        ("system", 6) => GRAPHS,
        ("network", 2) => NETWORK_PLAYER,
        ("network", 3) => MIRROR,
        ("network", 4) => TWO_CURVES,
        ("todo", 1) => TASKS,
        ("todo", 2) => TASKS_COUNTED,
        ("agenda", 1) => AGENDA_TASKS,
        ("timer", 1) => FOCUS_PLAYER,
        ("topapps", 1) => GRAPHS,
        ("search", 1) => COMMAND,
        ("shortcuts", 1) => BUTTONS,
        ("toggles", 1) => SLIDERS,
        _ => return None,
    })
}

/// Draws the chosen design. False = it is the usual one, or one that this version doesn't know.
pub(super) fn draw_design(id: &str, c: &mut Cx) -> bool {
    match (id, c.style.design) {
        ("clock", 1) => x_clock_big(c),
        ("clock", n @ 2..=5) => x_clock_poster(c, usize::from(n) - 2),
        ("today", 1) => x_today_big(c),
        ("today", 2) => x_day_poster(c),
        ("calendar", 1) => x_month_big(c),
        ("calendar", n @ 2..=4) => x_month_events(c, usize::from(n) - 2),
        ("mini", 1) => x_mini_slim(c),
        ("mini", 2) => x_player(c, Player::Card),
        ("mini", 3) => x_player(c, Player::Line),
        ("network", 1) => x_network_curve(c),
        ("network", 2) => x_network_player(c),
        ("network", 3) => x_network_mirror(c),
        ("network", 4) => x_network_two(c),
        ("cpu", 1) => x_cores(c),
        ("cpu", 2) => x_meter(c, What::Cpu),
        ("cpu", 3) => x_cpu_graph(c),
        ("memory", 1) => x_meter(c, What::Memory),
        ("memory", 2) => x_memory_disk(c),
        ("storage", 1) => x_meter(c, What::Disk),
        ("batteryring", 1) => x_meter(c, What::Battery),
        ("gpu", 1) => x_meter(c, What::Gpu),
        ("system", d @ 1..=2) => x_system_lines(c, d == 2),
        ("system", 3) => x_system_strip(c),
        ("system", 4) => x_meter_rows(c),
        ("system", 5) => x_meter_columns(c),
        ("system", 6) => x_meter_graphs(c),
        ("todo", n @ 1..=2) => x_tasks(c, n == 2),
        ("agenda", 1) => x_agenda_tasks(c),
        ("timer", 1) => x_focus_player(c),
        ("topapps", 1) => x_busy_lines(c),
        ("search", 1) => x_command(c),
        ("shortcuts", 1) => x_buttons(c),
        ("toggles", 1) => x_sliders(c),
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
