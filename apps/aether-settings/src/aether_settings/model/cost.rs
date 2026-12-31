//! Settings > What AetherRS uses: processor time and memory of each program and part, counted when the user asks.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

use super::kinds::{act, keep, Act, Item, Page};
use aether_shell_core::programs::cost::{measure, Report};

pub const PAGE: &str = "cost";
const SECONDS: u64 = 10;

static LAST: Mutex<Option<Report>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
/// A result nobody has shown yet.
static NEW: AtomicBool = AtomicBool::new(false);

/// true once for every result.
pub(crate) fn take_new() -> bool {
    NEW.swap(false, Relaxed)
}

pub(crate) fn page_cost() -> Page {
    Page {
        id: PAGE,
        icon: '\u{E9D9}',
        tint: (20, 150, 110),
        section: 3,
        title: "What AetherRS uses",
        subtitle: "Processor time and memory of every program and part. Nothing is counted until you ask",
        items: items(),
    }
}

/// Counts beside the window.
pub(crate) fn start() -> Result<String, String> {
    if BUSY.swap(true, Relaxed) {
        return Ok(String::new());
    }
    let started = aether_core::background::aside("cost", || {
        let r = measure(Duration::from_secs(SECONDS));
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        BUSY.store(false, Relaxed);
        NEW.store(true, Relaxed);
    });
    if !started {
        BUSY.store(false, Relaxed);
        return Err("Counting could not start. Try again".into());
    }
    Ok("Counting for 10 seconds. Use the PC as you always do".into())
}

pub(crate) fn items() -> Vec<Item> {
    let busy = BUSY.load(Relaxed);
    let mut v = vec![act(
        Act::CostStart,
        "Count for 10 seconds",
        if busy { "Counting\u{2026} Use the PC as you always do" } else { "Leave the PC alone to see what AetherRS uses at rest, or use it to see what costs the most" },
    )
    .i('\u{E916}')
    .g("Count")];
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = last.as_ref() else { return v };
    v.push(act(Act::Tell, "All programs", keep(&line(r, r.cpu(), Some(r.memory())))).i('\u{EC4A}').g("Count"));
    for p in &r.programs {
        v.push(act(Act::Tell, keep(&p.name), keep(&line(r, p.cpu, Some(p.memory)))).i('\u{E7C4}').g("Programs"));
    }
    if let Some(p) = r.programs.iter().find(|p| p.name == "aethershell") {
        for s in &p.parts {
            v.push(act(Act::Tell, keep(&crate::lang::tr(&s.name)), keep(&line(r, s.cpu, None))).i('\u{E950}').g("Parts of the desktop"));
        }
    }
    v
}

fn line(r: &Report, cpu: Duration, memory: Option<u64>) -> String {
    let share = crate::lang::tr(&format!("{:.2} % of one core", r.percent(cpu))).to_string();
    match memory {
        Some(m) => format!("{share} \u{00B7} {:.1} MB", m as f64 / (1024.0 * 1024.0)),
        None => share,
    }
}
