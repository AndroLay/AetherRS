//! The `--diag-cycle <component> <N>` command: opens and closes one component N times with the timer T_DIAG (300 ms
//! per step) and logs handles, GDI, USER and private memory before and after.
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};
use aether_shell_rt::bar::{FLY, ITEMS, IT_CHEV, IT_NET, MAXPILLS, NITEMS, PANEL_OPEN, PILLS, PN_QS, PN_START, PN_WIFI};
use aether_shell_rt::ids::T_DIAG;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::SHELL_MODE;
use aether_shell_rt::win::{MSG, trim_soon};
use crate::diag::{
    W12DIAG_COUNT, W12DIAG_FLYOUT, W12DIAG_PANEL, W12DIAG_QS, W12DIAG_START, W12DIAG_TASKVIEW, W12DiagSample,
    w12_diag_format_note, w12_diag_format_row,
};
use crate::features::panel::panel_close;
use crate::features::switcher::OV_TV;
use crate::features::task_requests::TK_MSG;
use crate::ui_logic::W12_STARTKEY_TOGGLE;

// The state of a run.
static RUN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static COMP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static TIMES: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static STEP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static MISS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static BEFORE: SyncCell<Cell<W12DiagSample>> = SyncCell::new(Cell::new(W12DiagSample {
    handles: 0,
    gdi: 0,
    user: 0,
    priv_: 0,
}));

/// Measures the handles, GDI objects, USER objects and private memory of this process.
fn measure() -> W12DiagSample {
    let hp = unsafe { GetCurrentProcess() };
    let mut h: u32 = 0;
    let handles_ok = unsafe { GetProcessHandleCount(hp, &mut h) }.is_ok();
    let handles = if handles_ok { h } else { 0 };
    let gdi = unsafe { GetGuiResources(hp, GR_GDIOBJECTS) };
    let user = unsafe { GetGuiResources(hp, GR_USEROBJECTS) };
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let cb = pmc.cb;
    let mem_ok = unsafe {
        GetProcessMemoryInfo(
            hp,
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            cb,
        )
    }
    .is_ok();
    let priv_ = if mem_ok { pmc.PrivateUsage as u64 } else { 0 };
    W12DiagSample {
        handles,
        gdi,
        user,
        priv_,
    }
}

/// Once an hour: a line in boot.log with what the taskbar process uses, to see whether that grows over a day.
pub(crate) fn usage_tick() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    static LAST_CPU: AtomicU64 = AtomicU64::new(0);
    // SAFETY: plain query.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let last = LAST_MS.load(Relaxed);
    if last != 0 && now - last < 3_600_000 - 30_000 {
        return;
    }
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    // SAFETY: four local structures.
    if unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) }.is_err() {
        return;
    }
    let cpu = [t[2], t[3]].iter().map(|f| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64).sum::<u64>() / 10_000;
    if last != 0 {
        let m = measure();
        let part = 100.0 * cpu.saturating_sub(LAST_CPU.load(Relaxed)) as f64 / (now - last) as f64;
        let mb = |b: usize| b as f64 / 1_048_576.0;
        let (used, taken) = aether_core::log::heap_use();
        log(&format!(
            "usage: memory {:.1} MB, CPU {part:.2} % of one core, handles {}, GDI {}, USER {}, heap {:.1} of {:.1} MB",
            m.priv_ as f64 / 1_048_576.0, m.handles, m.gdi, m.user, mb(used), mb(taken)
        ));
        // Much lies idle between used pieces: give it back.
        if taken > used * 3 / 2 && taken - used > 4 << 20 {
            aether_core::log::trim_heaps();
            log(&format!("usage: heap given back, now {:.1} MB", mb(aether_core::log::heap_use().1)));
        }
    }
    LAST_MS.store(now, Relaxed);
    LAST_CPU.store(cpu, Relaxed);
}

/// Writes a line "diag <component> <text>".
fn note(comp: i32, text: &str) {
    let mut row = [0u16; 160];
    let n = w12_diag_format_note(&mut row, comp, Some(text));
    if n > 0 {
        log(&from_wide(&row[..n as usize]));
    }
}

/// The first item of type `ty`, or -1.
fn index_of(ty: i32) -> i32 {
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    for (i, item) in items.iter().take(n).enumerate() {
        if item.ty == ty {
            return i as i32;
        }
    }
    -1
}

/// Is there such an item, with a valid pill that is visible?
fn item_shown(ty: i32) -> bool {
    let i = index_of(ty);
    if i < 0 {
        return false;
    }
    let p = {
        let items = ITEMS.borrow();
        match items.get(i as usize) {
            Some(item) => item.pill,
            None => return false,
        }
    };
    if p < 0 || p >= MAXPILLS {
        return false;
    }
    let pills = PILLS.borrow();
    pills.get(p as usize).is_some_and(|pill| pill.shown)
}

/// Can this component be opened now?
fn available(comp: i32) -> bool {
    match comp {
        W12DIAG_START => true,
        W12DIAG_PANEL => item_shown(IT_NET),
        // shell_open_qs opens also when IT_VOL isn't visible (bottom right corner).
        W12DIAG_QS => true,
        W12DIAG_FLYOUT => !FLY.get().0.is_null() && item_shown(IT_CHEV),
        W12DIAG_TASKVIEW => SHELL_MODE.get() && !TK_MSG.get().0.is_null(),
        _ => false,
    }
}

/// Is this component open?
fn is_open(comp: i32) -> bool {
    match comp {
        W12DIAG_START => PANEL_OPEN.get() == PN_START,
        W12DIAG_PANEL => PANEL_OPEN.get() == PN_WIFI,
        W12DIAG_QS => PANEL_OPEN.get() == PN_QS,
        W12DIAG_FLYOUT => crate::features::tray::flyout_open(),
        W12DIAG_TASKVIEW => crate::features::switcher::taskview::ov_mode() == OV_TV,
        _ => false,
    }
}

/// Opens or closes the way a user does. Flyouts and Task View are toggles; the caller only calls this when the state
/// differs.
fn act(comp: i32, open: bool) {
    match comp {
        W12DIAG_START => {
            if open {
                crate::shell::start_key::start_from_key(W12_STARTKEY_TOGGLE);
            } else {
                panel_close();
            }
        }
        W12DIAG_PANEL => {
            let idx = index_of(IT_NET);
            if !open {
                panel_close();
            } else if idx >= 0 {
                crate::features::dock::clicks::activate_item(idx, false);
            }
        }
        W12DIAG_QS => {
            if open {
                crate::shell::shell_key::shell_open_qs();
            } else {
                panel_close();
            }
        }
        W12DIAG_FLYOUT => {
            // opens or closes.
            let idx = index_of(IT_CHEV);
            if idx >= 0 {
                crate::features::dock::clicks::activate_item(idx, false);
            }
        }
        W12DIAG_TASKVIEW => crate::features::switcher::taskview::tv_toggle(),
        _ => {}
    }
}

/// From WM_W12_DIAG (wp = component, lp = N). Only prepares; `tick` does the steps.
pub fn start(comp: i32, n: i32) {
    if comp < 0 || (comp as usize) >= W12DIAG_COUNT || !(1..=100).contains(&n) {
        return;
    }
    if RUN.get() {
        note(comp, "skipped: diag is running already");
        return;
    }
    if !available(comp) {
        note(comp, "not available");
        return;
    }
    if is_open(comp) {
        note(comp, "skipped: already open");
        return;
    }
    if comp != W12DIAG_FLYOUT && comp != W12DIAG_TASKVIEW && PANEL_OPEN.get() >= 0 {
        note(comp, "skipped: another panel is open");
        return;
    }
    COMP.set(comp);
    TIMES.set(n);
    STEP.set(0);
    MISS.set(0);
    RUN.set(true);
    BEFORE.set(measure());
    unsafe { SetTimer(Some(MSG.get()), T_DIAG as usize, 300, None) };
}

/// From WM_TIMER with T_DIAG. Step s = 0..2N: even = open, odd = close, step 2N = the last close. Every step also
/// checks that the one before worked; states that don't match are counted in MISS. Step 2N+1 measures and logs.
pub fn tick() {
    if !RUN.get() {
        unsafe {
            let _ = KillTimer(Some(MSG.get()), T_DIAG as usize);
        }
        return;
    }
    let comp = COMP.get();
    let n = TIMES.get();
    let last = 2 * n;
    let s = STEP.get();
    if s > 0 {
        let prev_want = (s - 1) < last && (s - 1) % 2 == 0;
        if is_open(comp) != prev_want {
            MISS.set(MISS.get() + 1);
        }
    }
    if s <= last {
        let want = s < last && s % 2 == 0;
        if is_open(comp) != want {
            act(comp, want);
        }
        STEP.set(s + 1);
        return;
    }
    let after = measure();
    let mut row = [0u16; 160];
    let units = w12_diag_format_row(&mut row, comp, n, &BEFORE.get(), &after);
    if units > 0 {
        log(&from_wide(&row[..units as usize]));
    }
    let miss = MISS.get();
    if miss > 0 {
        note(comp, &format!("{} of {} status checks did not match", miss, last + 1));
    }
    RUN.set(false);
    unsafe {
        let _ = KillTimer(Some(MSG.get()), T_DIAG as usize);
    }
    trim_soon();
}
