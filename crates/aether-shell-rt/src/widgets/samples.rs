//! The last values of processor, memory and network, for the graphs.

use crate::base_prelude::*;
use super::feeds::tick_now;

pub(super) const HIST_LEN: usize = 48;
/// CPU, memory, GPU (percent), then download and upload (bytes per second); newest last.
static HIST: SyncCell<RefCell<[Vec<f32>; 5]>> = SyncCell::new(RefCell::new([const { Vec::new() }; 5]));
/// Last byte counters and their time.
static NET_LAST: SyncCell<Cell<(u64, u64, u64)>> = SyncCell::new(Cell::new((0, 0, 0)));

pub(super) fn hist_push(i: usize, v: f32) {
    let mut h = HIST.borrow_mut();
    if h[i].len() >= HIST_LEN {
        h[i].remove(0);
    }
    h[i].push(v);
}

pub(super) fn hist(i: usize) -> Vec<f32> {
    HIST.borrow()[i].clone()
}

pub(super) fn net_sample() {
    let (rx, tx) = aether_sensors::sample_net_totals();
    let now = tick_now();
    let (r0, t0, at) = NET_LAST.get();
    NET_LAST.set((rx, tx, now));
    let dt = now.saturating_sub(at) as f32 / 1000.0;
    // First sample, a long gap, or an adapter that came or went: no honest speed to show.
    if at != 0 && (0.2..30.0).contains(&dt) && rx >= r0 && tx >= t0 {
        hist_push(3, (rx - r0) as f32 / dt);
        hist_push(4, (tx - t0) as f32 / dt);
    }
}

pub(super) const SAMPLED: [&str; 5] = ["system", "cpu", "memory", "gpu", "network"];
