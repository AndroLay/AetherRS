//! Windows side by side: which ones belong together, and which edges move along with a dragged one.

/// Left, top, right, bottom as parts of the work area.
pub type Area = [f32; 4];
/// Left, top, right, bottom in pixels, without the invisible frame.
pub type Px = [i32; 4];

/// Most windows in one group; the card in Alt+Tab has room for as many.
pub const MOST: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapped {
    pub id: isize,
    pub area: Area,
    pub screen: isize,
    /// 0 = none.
    pub group: u32,
    /// Minimized or maximized: it keeps its place in the group until another window takes it.
    pub away: bool,
}

pub fn overlap(a: &Area, b: &Area) -> bool {
    a[0] < b[2] - 0.01 && b[0] < a[2] - 0.01 && a[1] < b[3] - 0.01 && b[1] < a[3] - 0.01
}

/// Gives windows without a group one. `all` = the snapped windows, front to back; `last` = the newest group number.
///
/// Groups that exist are left alone: a new window only joins the frontmost snapped window it doesn't cover, or that
/// window's group. So a second pair in front of the first makes a second group.
pub fn regroup(all: &mut [Snapped], last: &mut u32) {
    for i in 0..all.len() {
        let g = all[i].group;
        if g != 0 && !all.iter().enumerate().any(|(j, o)| j != i && o.group == g && o.screen == all[i].screen) {
            all[i].group = 0;
        }
    }
    for i in 0..all.len() {
        let me = all[i];
        if me.group != 0 || me.away {
            continue;
        }
        let beside = |o: &Snapped| o.id != me.id && !o.away && o.screen == me.screen && !overlap(&o.area, &me.area);
        let partner = all.iter().copied().find(|o| {
            let mut members = all.iter().filter(|m| m.group == o.group && !m.away);
            beside(o) && (o.group == 0 || members.clone().count() < MOST && members.all(beside))
        });
        let Some(partner) = partner else { continue };
        let group = if partner.group == 0 {
            *last += 1;
            *last
        } else {
            partner.group
        };
        for o in all.iter_mut() {
            if o.id == me.id || o.id == partner.id {
                o.group = group;
            } else if o.group == group && o.away && overlap(&o.area, &me.area) {
                o.group = 0; // its place is taken
            }
        }
    }
}

/// The edges that lie on the same line as `side` (0 left, 1 top, 2 right, 3 bottom) of `at`, as (window, side). `at`
/// itself is among them. Empty when there is no other window across the line, so that it is not a shared edge.
///
/// A window belongs to the line when it lies along a part of it that already belongs. An upright line also goes on where
/// two windows only meet at a corner, so four quarters keep one straight line in the middle; a level line stops there,
/// and the left and the right half can be divided at different heights.
pub fn shared_edge(all: &[Px], at: usize, side: usize, near: i32) -> Vec<(usize, usize)> {
    let upright = side % 2 == 0;
    let line = all[at][side];
    let span = |i: usize| if upright { (all[i][1], all[i][3]) } else { (all[i][0], all[i][2]) };
    let mut out = vec![(at, side)];
    let mut k = 0;
    while k < out.len() {
        let (from, to) = span(out[k].0);
        for (i, w) in all.iter().enumerate() {
            let Some(s) = [side % 2, side % 2 + 2].into_iter().find(|s| (w[*s] - line).abs() <= near) else { continue };
            let (a, b) = span(i);
            let common = to.min(b) - from.max(a);
            if out.iter().all(|o| o.0 != i) && (common > near || upright && common >= -near) {
                out.push((i, s));
            }
        }
        k += 1;
    }
    if out.iter().all(|o| o.1 == side) {
        out.clear();
    }
    out
}

/// How far the line may move at most, so that no window gets smaller than its `least` width and height.
pub fn room(all: &[Px], edges: &[(usize, usize)], least: &[[i32; 2]]) -> (i32, i32) {
    let (mut lo, mut hi) = (i32::MIN, i32::MAX);
    for &(i, s) in edges {
        let d = s % 2;
        let spare = (all[i][d + 2] - all[i][d] - least[i][d]).max(0);
        if s < 2 {
            hi = hi.min(spare);
        } else {
            lo = lo.max(-spare);
        }
    }
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: Area = [0.0, 0.0, 0.5, 1.0];
    const R: Area = [0.5, 0.0, 1.0, 1.0];
    const TR: Area = [0.5, 0.0, 1.0, 0.5];
    const BR: Area = [0.5, 0.5, 1.0, 1.0];

    fn win(id: isize, area: Area, group: u32) -> Snapped {
        Snapped { id, area, screen: 1, group, away: false }
    }

    fn groups(all: &mut [Snapped]) -> Vec<u32> {
        let mut last = all.iter().map(|w| w.group).max().unwrap_or(0);
        regroup(all, &mut last);
        all.iter().map(|w| w.group).collect()
    }

    #[test]
    fn a_second_pair_in_front_is_a_second_group() {
        assert_eq!(groups(&mut [win(3, L, 0), win(1, L, 1), win(2, R, 1)]), [0, 1, 1], "it waits for its partner");
        assert_eq!(groups(&mut [win(4, R, 0), win(3, L, 0), win(1, L, 1), win(2, R, 1)]), [2, 2, 1, 1]);
        // The hole in the older group doesn't matter: the window in front is the partner.
        assert_eq!(groups(&mut [win(4, BR, 0), win(3, L, 0), win(1, L, 1), win(2, TR, 1)]), [2, 2, 1, 1]);
    }

    #[test]
    fn a_third_window_joins_and_one_left_is_no_group() {
        assert_eq!(groups(&mut [win(3, BR, 0), win(1, L, 1), win(2, TR, 1)]), [1, 1, 1]);
        assert_eq!(groups(&mut [win(1, L, 1)]), [0]);
        let mut other = [win(1, L, 1), win(2, R, 1)];
        other[1].screen = 2;
        assert_eq!(groups(&mut other), [0, 0]);
    }

    #[test]
    fn a_minimized_window_keeps_its_place_until_it_is_taken() {
        let mut pair = [win(1, L, 1), win(2, R, 1)];
        pair[1].away = true;
        assert_eq!(groups(&mut pair), [1, 1]);
        assert_eq!(groups(&mut [win(3, R, 0), pair[0], pair[1]]), [1, 1, 0]);
    }

    const QUARTERS: [Px; 4] = [[0, 0, 500, 400], [500, 0, 1000, 400], [0, 400, 500, 800], [500, 400, 1000, 800]];

    fn line(all: &[Px], at: usize, side: usize) -> Vec<(usize, usize)> {
        let mut v = shared_edge(all, at, side, 8);
        v.sort();
        v
    }

    #[test]
    fn only_the_windows_at_the_line_move() {
        let columns = [[0, 0, 300, 800], [300, 0, 600, 800], [600, 0, 900, 800]];
        assert_eq!(line(&columns, 0, 2), [(0, 2), (1, 0)]);
        let mixed = [[0, 0, 500, 800], [500, 0, 1000, 400], [500, 400, 1000, 800]];
        assert_eq!(line(&mixed, 0, 2), [(0, 2), (1, 0), (2, 0)]);
        assert_eq!(line(&mixed, 1, 0), [(0, 2), (1, 0), (2, 0)], "the same from the other side");
        assert_eq!(line(&mixed, 1, 3), [(1, 3), (2, 1)]);
    }

    #[test]
    fn quarters_share_the_upright_line_but_not_the_level_one() {
        assert_eq!(line(&QUARTERS, 0, 2), [(0, 2), (1, 0), (2, 2), (3, 0)]);
        assert_eq!(line(&QUARTERS, 0, 3), [(0, 3), (2, 1)]);
        assert_eq!(line(&QUARTERS, 3, 1), [(1, 3), (3, 1)]);
    }

    #[test]
    fn an_edge_of_the_screen_is_not_shared() {
        assert!(line(&QUARTERS, 0, 0).is_empty());
        assert!(line(&QUARTERS, 0, 1).is_empty());
    }

    #[test]
    fn the_line_stops_at_the_smallest_window() {
        let edges = line(&QUARTERS, 0, 2);
        let least = [[100, 50], [200, 50], [350, 50], [100, 50]];
        assert_eq!(room(&QUARTERS, &edges, &least), (-150, 300));
        assert_eq!(room(&QUARTERS, &edges, &[[900, 50]; 4]), (0, 0), "a window that is too small already doesn't push");
    }
}
