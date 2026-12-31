//! The processor with each of its cores: how busy all of it was, and one bar for every core.

use crate::drawing::fill_rr;
use crate::sys_metrics::CPU;
use crate::win::sf;
use super::history::wg_kind;
use super::kit::{Al, BLUE, Cx, ORANGE, SEMI, fade, graph, hue};
use super::place::wg_visible;
use super::samples::{Track, hist};
use super::state::WG;

/// So many bars fit beside each other. A processor with more cores shows the mean of two or more in each.
const BARS: usize = 32;

pub(super) struct Cores {
    /// (idle, total) of the look before.
    before: Vec<(u64, u64)>,
    /// 0..1 for each core; empty until there were two looks.
    load: Vec<f32>,
}

impl Cores {
    pub(super) const NEW: Cores = Cores { before: Vec::new(), load: Vec::new() };

    fn add(&mut self, now: Vec<(u64, u64)>) {
        self.load.clear();
        if self.before.len() == now.len() {
            self.load.extend(now.iter().zip(&self.before).map(|(n, b)| {
                let (idle, all) = (n.0.saturating_sub(b.0), n.1.saturating_sub(b.1));
                if all == 0 { 0.0 } else { (1.0 - idle as f32 / all as f32).clamp(0.0, 1.0) }
            }));
        }
        self.before = now;
    }
}

/// Looks once, when a widget on the screen shows the cores.
pub(super) fn cores_sample() {
    let shown = WG.board.borrow().items.iter().any(|p| matches!(p.style.design, 1 | 3) && wg_kind(&p.id) == "cpu");
    if shown && wg_visible("cpu") {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get());
        WG.cores.borrow_mut().add(aether_core::procs::core_times(n));
    }
}

/// The heights of the bars: at most `BARS`.
pub(super) fn bars(load: &[f32]) -> impl ExactSizeIterator<Item = f32> + '_ {
    load.chunks(load.len().div_ceil(BARS).max(1)).map(|c| c.iter().sum::<f32>() / c.len() as f32)
}

/// The load of every core for a widget that draws them.
pub(super) fn cores_now(c: &mut Cx, draw: impl FnOnce(&mut Cx, &[f32])) {
    let load = if c.preview { vec![0.17, 0.12, 0.13, 0.20, 0.09, 0.12, 0.10, 0.08] } else { WG.cores.borrow().load.clone() };
    draw(c, &load);
}

pub(super) fn x_cores(c: &mut Cx) {
    let (k, r) = (c.tint(BLUE), c.wd() - 14.0);
    let mid = c.wd() / 2.0;
    let now = if c.preview { 34.0 } else { CPU.get() };
    c.t("CPU", 12.0, SEMI, Al::L, [15.0, 12.0, mid, 29.0], k);
    let shown = if now < 0.0 { "…".to_string() } else { format!("{now:.0}%") };
    c.t(&shown, 32.0, SEMI, Al::L, [14.0, 27.0, mid, 67.0], c.pal.text);
    let mut v = hist(0);
    if c.preview && v.len() < 8 {
        v = Track::made(|i| 34.0 + 22.0 * (i * 0.42).sin() + 9.0 * (i * 1.3).cos());
    }
    graph([sf(15.0), sf(76.0), sf(mid - 8.0), c.h - sf(15.0)], &v, 100.0, k);
    let made: [f32; 8] = [0.62, 0.21, 0.48, 0.12, 0.33, 0.55, 0.18, 0.27];
    let kept = WG.cores.borrow();
    let load = if c.preview { &made[..] } else { &kept.load[..] };
    c.t("Cores", 12.0, SEMI, Al::L, [mid + 8.0, 12.0, r, 29.0], c.pal.sub);
    if !load.is_empty() {
        let _own = crate::lang::raw();
        c.t(&load.len().to_string(), 12.0, SEMI, Al::R, [mid + 60.0, 12.0, r, 29.0], c.pal.sub);
    }
    let (l, right, top, foot) = (sf(mid + 8.0), sf(r), sf(38.0), c.h - sf(15.0));
    let n = bars(load).len();
    if n == 0 {
        return c.t("…", 12.0, SEMI, Al::L, [mid + 8.0, 70.0, r, 88.0], c.pal.sub);
    }
    let step = (right - l) / n as f32;
    let gap = (step * 0.3).clamp(1.0, sf(5.0));
    let wide = (step - gap).max(1.0);
    for (i, part) in bars(load).enumerate() {
        let (a, round) = (l + step * i as f32 + gap / 2.0, (wide / 2.0).min(sf(3.0)));
        fill_rr(a, top, a + wide, foot, round, fade(c.pal.text, 0.12), 1.0);
        let high = ((foot - top) * part).max(sf(2.0));
        fill_rr(a, foot - high, a + wide, foot, round, if part > 0.9 { hue(ORANGE) } else { k }, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_was_busy_for_the_time_it_was_not_idle() {
        let mut c = Cores::NEW;
        c.add(vec![(100, 200), (50, 200)]);
        assert!(c.load.is_empty(), "one look says nothing");
        c.add(vec![(175, 300), (50, 300)]);
        assert_eq!(c.load, [0.25, 1.0]);
        c.add(vec![(175, 300), (100, 400)]);
        assert_eq!(c.load, [0.0, 0.5], "no time has passed on the first one");
    }

    #[test]
    fn many_cores_share_the_bars() {
        assert_eq!(bars(&[0.5; 8]).len(), 8);
        assert_eq!(bars(&[0.5; 48]).len(), 24);
        assert!(bars(&[0.0, 1.0].repeat(64)).all(|v| v == 0.5));
        assert_eq!(bars(&[]).len(), 0);
    }
}
