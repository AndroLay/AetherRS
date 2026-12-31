//! The last values of processor, memory and network, for the graphs.

use crate::prelude::*;
use crate::sys_metrics::{CPU, GPU, RAM};
use super::feeds::tick_now;

/// How many values are kept: three minutes, one every three seconds.
pub(super) const HIST_LEN: usize = 60;

/// The last values of one thing, newest last. A fixed size, so nothing is allocated when it is pushed, copied or drawn.
#[derive(Clone, Copy)]
pub(super) struct Track {
    v: [f32; HIST_LEN],
    n: usize,
}

impl Track {
    pub(super) const NEW: Track = Track { v: [0.0; HIST_LEN], n: 0 };

    pub(super) fn push(&mut self, v: f32) {
        if self.n == HIST_LEN {
            self.v.copy_within(1.., 0);
            self.n -= 1;
        }
        self.v[self.n] = v;
        self.n += 1;
    }

    /// Full of made-up values, for the pictures on the shelf.
    pub(super) fn made(f: impl Fn(f32) -> f32) -> Track {
        Track { v: std::array::from_fn(|i| f(i as f32)), n: HIST_LEN }
    }
}

impl std::ops::Deref for Track {
    type Target = [f32];
    fn deref(&self) -> &[f32] {
        &self.v[..self.n]
    }
}

/// CPU, memory, GPU (percent), then download and upload (bytes per second).
static HIST: SyncCell<RefCell<[Track; 5]>> = SyncCell::new(RefCell::new([Track::NEW; 5]));
/// Last byte counters, their time, and what was received since the first look.
static NET_LAST: SyncCell<Cell<(u64, u64, u64, u64)>> = SyncCell::new(Cell::new((0, 0, 0, 0)));

/// Bytes received since AetherRS first looked. What came while nobody saw the widget counts too.
pub(super) fn net_received() -> u64 {
    NET_LAST.get().3
}

pub(super) fn hist_push(i: usize, v: f32) {
    HIST.borrow_mut()[i].push(v);
}

pub(super) fn hist(i: usize) -> Track {
    HIST.borrow()[i]
}

pub(super) fn net_sample() {
    let (rx, tx) = aether_sensors::sample_net_totals();
    let now = tick_now();
    let (r0, t0, at, sum) = NET_LAST.get();
    let came = if at != 0 { rx.saturating_sub(r0) } else { 0 };
    NET_LAST.set((rx, tx, now, sum + came));
    let dt = now.saturating_sub(at) as f32 / 1000.0;
    // First sample, a long gap, or an adapter that came or went: no honest speed to show.
    if at != 0 && (0.2..30.0).contains(&dt) && rx >= r0 && tx >= t0 {
        hist_push(3, (rx - r0) as f32 / dt);
        hist_push(4, (tx - t0) as f32 / dt);
    }
}

thread_local! {
    /// The whole percents the System widget shows. `None` = it has to be drawn whatever they are.
    static SYSTEM_SHOWS: Cell<Option<[i32; 3]>> = const { Cell::new(None) };
}

fn whole_percents() -> [i32; 3] {
    [&CPU, &RAM, &GPU].map(|v| v.get().round() as i32)
}

/// The System widget is being drawn. Only its first design shows nothing but these numbers.
pub(super) fn system_drawn(plain: bool) {
    SYSTEM_SHOWS.set(plain.then(whole_percents));
}

/// It would look the same if it was drawn again.
pub(super) fn system_same() -> bool {
    SYSTEM_SHOWS.get() == Some(whole_percents())
}

pub(super) const SAMPLED: [&str; 6] = ["system", "cpu", "memory", "gpu", "network", "topapps"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_keeps_the_newest_values_in_order() {
        let mut t = Track::NEW;
        assert!(t.last().is_none());
        t.push(1.0);
        t.push(2.0);
        assert_eq!(&t[..], [1.0, 2.0]);
        for i in 0..HIST_LEN * 2 {
            t.push(i as f32);
        }
        assert_eq!(t.len(), HIST_LEN);
        assert_eq!(t[0], HIST_LEN as f32);
        assert_eq!(t.last(), Some(&((HIST_LEN * 2 - 1) as f32)));
    }
}
