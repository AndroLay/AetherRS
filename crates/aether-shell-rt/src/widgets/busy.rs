//! Which programs use the processor and the memory most, for the widget "Busiest Apps". Looked up together with the
//! other values (`T_SYSW`), and only while the widget can be seen.

use aether_core::few::SortFew;
use crate::prelude::*;
use super::feeds::tick_now;

/// How many are shown.
pub(super) const ROWS: usize = 5;
/// Longer ago than this (ms) says nothing about now.
const TOO_OLD: u64 = 30_000;
const NAME: usize = 32;

/// All processes of one program together: browsers alone have dozens.
#[derive(Clone, Copy)]
pub(super) struct App {
    name: [u16; NAME],
    len: usize,
    /// Processor time since the look before, in units of 100 ns.
    time: u64,
    /// Share of the whole processor in percent; below 0 = not known yet.
    pub(super) cpu: f32,
    /// Bytes in memory.
    pub(super) memory: u64,
}

impl App {
    const NONE: App = App { name: [0; NAME], len: 0, time: 0, cpu: -1.0, memory: 0 };

    pub(super) fn new(name: &str, cpu: f32, memory: u64) -> App {
        let mut a = App { cpu, memory, ..App::NONE };
        for (to, from) in a.name.iter_mut().zip(name.encode_utf16()) {
            *to = from;
            a.len += 1;
        }
        a
    }

    /// "Chrome", from `chrome.exe`.
    pub(super) fn title(&self) -> String {
        let s = String::from_utf16_lossy(&self.name[..self.len]);
        let s = if s.to_ascii_lowercase().ends_with(".exe") { &s[..s.len() - 4] } else { s.as_str() };
        let mut c = s.chars();
        c.next().map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
    }

    fn is(&self, name: &[u16]) -> bool {
        let small = |c: &u16| if (65..=90).contains(c) { c + 32 } else { *c };
        self.len == name.len().min(NAME) && self.name[..self.len].iter().zip(name).all(|(a, b)| small(a) == small(b))
    }
}

/// One process: number, when it began, and its processor time so far.
type Seen = (u32, u64, u64);

/// The lists keep their room from one look to the next.
pub(super) struct Busy {
    before: Vec<Seen>,
    now: Vec<Seen>,
    apps: Vec<App>,
    at: u64,
}

impl Busy {
    pub(super) const NEW: Busy = Busy { before: Vec::new(), now: Vec::new(), apps: Vec::new(), at: 0 };

    /// The busiest first.
    pub(super) fn rows(&self) -> &[App] {
        &self.apps[..self.apps.len().min(ROWS)]
    }

    fn add(&mut self, pid: u32, started: u64, cpu: u64, memory: u64, name: &[u16]) {
        let time = self.before.binary_search_by_key(&pid, |s| s.0).ok().map(|i| self.before[i]).filter(|s| s.1 == started).map_or(0, |s| cpu.saturating_sub(s.2));
        self.now.push((pid, started, cpu));
        let i = self.apps.iter().position(|a| a.is(name)).unwrap_or_else(|| {
            let mut a = App::NONE;
            a.len = name.len().min(NAME);
            a.name[..a.len].copy_from_slice(&name[..a.len]);
            self.apps.push(a);
            self.apps.len() - 1
        });
        self.apps[i].time += time;
        self.apps[i].memory += memory;
    }

    /// After all processes were added: shares of the time since the look before, and the order.
    fn finish(&mut self, now: u64, cores: u64) {
        let gone = now.saturating_sub(self.at);
        let known = self.at != 0 && (200..TOO_OLD).contains(&gone);
        for a in &mut self.apps {
            // Milliseconds to 100 ns, on every core.
            a.cpu = if known { (a.time as f64 * 100.0 / (gone * 10_000 * cores.max(1)) as f64).min(100.0) as f32 } else { -1.0 };
        }
        // Tenths, so that the order doesn't jump about while nothing much happens.
        self.apps.sort_few_by_key(|a| std::cmp::Reverse(((a.cpu * 10.0) as i32, a.memory)));
        self.now.sort_few_by_key(|s| s.0);
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        self.at = now;
    }
}

/// Looks once.
pub(super) fn busy_sample(b: &RefCell<Busy>) {
    // SAFETY: only returns a number.
    let cores = unsafe { windows::Win32::System::Threading::GetActiveProcessorCount(windows::Win32::System::Threading::ALL_PROCESSOR_GROUPS) };
    let mut b = b.borrow_mut();
    b.apps.clear();
    aether_core::procs::each(|p| {
        // Number 0 is the processor doing nothing.
        if p.pid != 0 {
            b.add(p.pid, p.started, p.cpu, p.in_memory, p.name);
        }
    });
    b.finish(tick_now(), cores as u64);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn processes_of_one_program_count_together() {
        let mut b = Busy::NEW;
        let look = |b: &mut Busy, at: u64, list: &[(u32, u64, u64, u64, &str)]| {
            b.apps.clear();
            for p in list {
                b.add(p.0, p.1, p.2, p.3, &wide(p.4));
            }
            b.finish(at, 2);
        };
        look(&mut b, 1_000, &[(9, 1, 0, 50, "web.exe"), (4, 1, 0, 70, "note.exe")]);
        assert_eq!(b.rows()[0].title(), "Note", "without a time before only the memory counts");
        assert!(b.rows()[0].cpu < 0.0);
        // One second later: 0.4 s and 0.2 s of processor time on two cores.
        look(&mut b, 2_000, &[(9, 1, 4_000_000, 50, "web.exe"), (4, 1, 0, 70, "note.exe"), (12, 5, 9_000_000, 5, "WEB.exe")]);
        assert_eq!((b.rows()[0].title().as_str(), b.rows()[0].memory), ("Web", 55));
        assert!((b.rows()[0].cpu - 20.0).abs() < 0.01, "a process that is new has no time before: {}", b.rows()[0].cpu);
        // The same number, but another process.
        look(&mut b, 3_000, &[(9, 7, 9_000_000, 50, "web.exe")]);
        assert_eq!(b.rows()[0].cpu, 0.0);
    }
}
