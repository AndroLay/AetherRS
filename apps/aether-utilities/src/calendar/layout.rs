//! Where events stand, as numbers. Nothing here draws or knows a window.

use super::data::Shown;

/// One event in a row of days: a bar over several of them, or a line on one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Which of the times that were given.
    pub of: usize,
    /// First and last day in the row.
    pub from: u8,
    pub to: u8,
    pub lane: u8,
    /// It began before the row, or goes on after it.
    pub before: bool,
    pub after: bool,
}

/// The events of `days` days from `first` on, in at most `lanes` lines, and how many of each day found no place.
/// A day where something is left out keeps its last line free for "+2 more".
pub fn bars(times: &[Shown], first: i64, days: u8, lanes: u8) -> (Vec<Bar>, Vec<u16>) {
    let end = first + i64::from(days);
    let mut all: Vec<Bar> = times
        .iter()
        .enumerate()
        .filter(|(_, t)| t.first_day() < end && t.last_day() >= first)
        .map(|(of, t)| Bar {
            of,
            from: (t.first_day() - first).max(0) as u8,
            to: (t.last_day().min(end - 1) - first) as u8,
            lane: 0,
            before: t.first_day() < first,
            after: t.last_day() >= end,
        })
        .collect();
    // Long ones on top, then in the order of the day.
    all.sort_by_key(|b| (b.from, std::cmp::Reverse(b.to - b.from), !times[b.of].all_day, times[b.of].start, b.of));
    let mut taken: Vec<Vec<bool>> = vec![Vec::new(); usize::from(days)];
    for b in &mut all {
        let span = usize::from(b.from)..=usize::from(b.to);
        let free = |lane: usize| taken[span.clone()].iter().all(|d| !d.get(lane).copied().unwrap_or(false));
        let lane = (0..).find(|l| free(*l)).unwrap_or(0);
        for d in &mut taken[span] {
            d.resize(d.len().max(lane + 1), false);
            d[lane] = true;
        }
        b.lane = lane.min(254) as u8;
    }
    let full = |d: usize| taken[d].len() > usize::from(lanes);
    let mut more = vec![0u16; usize::from(days)];
    all.retain(|b| {
        let mut span = usize::from(b.from)..=usize::from(b.to);
        let fits = b.lane + 1 < lanes || b.lane + 1 == lanes && !span.clone().any(full);
        if !fits {
            span.by_ref().for_each(|d| more[d] += 1);
        }
        fits
    });
    (all, more)
}

/// A part of a day that something takes, in minutes from midnight, and which column of how many it gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub of: usize,
    pub from: i64,
    pub to: i64,
    pub column: u8,
    pub columns: u8,
}

/// So short an event still gets the room of this many minutes, so that its name can be read.
const LEAST: i64 = 25;

/// The events with hours on this day. Those at the same time stand side by side.
pub fn blocks(times: &[Shown], day: i64) -> Vec<Block> {
    let zero = day * 1440;
    let mut all: Vec<Block> = times
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.whole_days() && t.first_day() <= day && t.last_day() >= day)
        .map(|(of, t)| Block { of, from: (t.start - zero).max(0), to: (t.end - zero).min(1440), column: 0, columns: 1 })
        .collect();
    all.sort_by_key(|b| (b.from, std::cmp::Reverse(b.to), b.of));
    let mut begin = 0;
    // Where each column of the present group is free again.
    let mut free: Vec<i64> = Vec::new();
    for i in 0..all.len() {
        let (from, to) = (all[i].from, all[i].to.max(all[i].from + LEAST));
        if free.iter().all(|f| *f <= from) {
            close(&mut all[begin..i], free.len());
            begin = i;
            free.clear();
        }
        let column = free.iter().position(|f| *f <= from).unwrap_or(free.len());
        free.resize(free.len().max(column + 1), 0);
        free[column] = to;
        all[i].column = column.min(255) as u8;
    }
    close(&mut all[begin..], free.len());
    all
}

fn close(group: &mut [Block], columns: usize) {
    group.iter_mut().for_each(|b| b.columns = columns.clamp(1, 255) as u8);
}

/// Time without anything between two events of the working day, half an hour or more.
pub fn free(blocks: &[Block]) -> Vec<(i64, i64)> {
    const DAY: std::ops::Range<i64> = 8 * 60..18 * 60;
    let mut out = Vec::new();
    let mut end: Option<i64> = None;
    for b in blocks {
        if let Some(end) = end {
            let (a, z) = (end.max(DAY.start), b.from.min(DAY.end));
            if z - a >= 30 {
                out.push((a, z));
            }
        }
        end = end.max(Some(b.to));
    }
    out
}

/// To the nearest quarter of an hour.
pub fn snap(minute: f32) -> i64 {
    ((minute / 15.0).round() as i64 * 15).clamp(0, 1440)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::data::Of;

    const D: i64 = 20_000;

    fn at(day: i64, from: i64, minutes: i64) -> Shown {
        Shown { of: Of::Event(0), start: (D + day) * 1440 + from, end: (D + day) * 1440 + from + minutes, day: D + day, all_day: false }
    }

    fn whole(day: i64, days: i64) -> Shown {
        Shown { all_day: true, ..at(day, 0, days * 1440) }
    }

    #[test]
    fn bars_share_the_lines() {
        // A bar over three days, two short ones on the second, and one that began last week.
        let t = [whole(1, 3), at(2, 600, 60), at(2, 540, 60), whole(-2, 3), at(5, 0, 1440)];
        let (all, more) = bars(&t, D, 7, 3);
        let lane = |of: usize| all.iter().find(|b| b.of == of).map(|b| (b.from, b.to, b.lane, b.before));
        assert_eq!(lane(3), Some((0, 0, 0, true)));
        assert_eq!(lane(0), Some((1, 3, 0, false)));
        assert_eq!((lane(2), lane(1)), (Some((2, 2, 1, false)), Some((2, 2, 2, false))));
        assert_eq!(more, [0; 7]);
        // With one line less, the day keeps the last one free.
        let (all, more) = bars(&t, D, 7, 2);
        assert_eq!(all.iter().filter(|b| b.from == 2).count(), 0);
        assert_eq!(more, [0, 0, 2, 0, 0, 0, 0]);
        assert_eq!(bars(&t, D, 7, 0).1, [1, 1, 3, 1, 0, 1, 0]);
    }

    #[test]
    fn at_the_same_time_side_by_side() {
        let t = [at(0, 540, 120), at(0, 600, 60), at(0, 660, 30), at(0, 720, 60), whole(0, 1)];
        let all = blocks(&t, D);
        assert_eq!(all.iter().map(|b| (b.of, b.column, b.columns)).collect::<Vec<_>>(), [(0, 0, 2), (1, 1, 2), (2, 0, 1), (3, 0, 1)]);
        // Very short ones take the room they need to be read.
        let short = blocks(&[at(0, 540, 5), at(0, 550, 5)], D);
        assert_eq!((short[0].columns, short[1].column), (2, 1));
        // Over midnight: a part on each day.
        let night = [at(0, 1380, 120)];
        assert_eq!((blocks(&night, D)[0].to, blocks(&night, D + 1)[0].from, blocks(&night, D + 1)[0].to), (1440, 0, 60));
    }

    #[test]
    fn time_in_between() {
        let t = [at(0, 420, 30), at(0, 540, 60), at(0, 600, 20), at(0, 720, 60), at(0, 1200, 60)];
        assert_eq!(free(&blocks(&t, D)), [(480, 540), (620, 720), (780, 1080)]);
        assert!(free(&[]).is_empty());
    }

    #[test]
    fn quarters() {
        assert_eq!([0.0, 7.0, 8.0, 1439.0, -20.0].map(snap), [0, 0, 15, 1440, 0]);
    }
}
