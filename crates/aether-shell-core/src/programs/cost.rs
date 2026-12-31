//! What AetherRS costs: processor time and memory of each of its programs, and which part of the desktop used it.
//!
//! Whoever asks (`aether cost`, Settings > Performance) does the counting: it reads what Windows keeps about every
//! process and thread, waits, and reads it again. Only the desktop's main thread has to help, because one thread draws
//! all of its parts. It adds up what each message took, and only until it is told to stop or `MOST_MS` have passed.
//! Nobody asking = one look at a number per message.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadDescription, OpenProcess, OpenThread, PROCESS_QUERY_LIMITED_INFORMATION,
    THREAD_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};
use windows::Win32::UI::WindowsAndMessaging::{RegisterWindowMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG};

/// What the desktop's main thread was busy with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Part {
    Taskbar,
    Notch,
    Panels,
    Switching,
    Desktop,
    Widgets,
    Wallpaper,
    Clock,
    Music,
    Status,
    Windows,
    Notices,
    Rest,
}

pub const PARTS: [(Part, &str); 13] = [
    (Part::Taskbar, "Taskbar"),
    (Part::Notch, "Notch"),
    (Part::Panels, "Start and panels"),
    (Part::Switching, "Switching and arranging windows"),
    (Part::Desktop, "Desktop"),
    (Part::Widgets, "Widgets"),
    (Part::Wallpaper, "Wallpaper"),
    (Part::Clock, "Clock"),
    (Part::Music, "Music"),
    (Part::Status, "Network, battery, and volume"),
    (Part::Windows, "Following open windows"),
    (Part::Notices, "Notifications"),
    (Part::Rest, "Everything else"),
];

// ---- In the desktop ----

/// Counting until this moment (`GetTickCount64`). 0 = nobody asks.
static UNTIL: AtomicU64 = AtomicU64::new(0);
static USED: [AtomicU64; PARTS.len()] = [const { AtomicU64::new(0) }; PARTS.len()];
/// Whoever asked may be gone.
const MOST_MS: u64 = 60_000;

const END: usize = 0;
const BEGIN: usize = 1;
/// This and the part's number: how many cycles it took.
const READ: usize = 16;

/// The number of the message that asks.
pub fn message() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    // SAFETY: a fixed text.
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("AetherRS.Cost")) })
}

/// The desktop's answer to `message()`.
pub fn answer(what: usize) -> isize {
    match what {
        BEGIN => {
            USED.iter().for_each(|u| u.store(0, Relaxed));
            // SAFETY: no conditions.
            UNTIL.store(unsafe { GetTickCount64() } + MOST_MS, Relaxed);
            1
        }
        END => {
            UNTIL.store(0, Relaxed);
            1
        }
        n => USED.get(n.wrapping_sub(READ)).map_or(0, |u| u.load(Relaxed) as isize),
    }
}

/// Before a message is handled: its part and the cycles so far, while somebody counts.
#[inline]
pub fn begin(part: impl FnOnce() -> Part) -> Option<(Part, u64)> {
    let until = UNTIL.load(Relaxed);
    if until == 0 {
        return None;
    }
    // SAFETY: no conditions.
    if unsafe { GetTickCount64() } > until {
        UNTIL.store(0, Relaxed);
        return None;
    }
    Some((part(), own_cycles()))
}

/// After it.
#[inline]
pub fn end(began: Option<(Part, u64)>) {
    if let Some((part, before)) = began {
        USED[part as usize].fetch_add(own_cycles().saturating_sub(before), Relaxed);
    }
}

fn own_cycles() -> u64 {
    // SAFETY: the pseudo handle of this thread needs no closing.
    thread_cycles(unsafe { GetCurrentThread() })
}

// ---- Whoever asks ----

pub struct Share {
    /// A text of AetherRS, or the name of a thread.
    pub name: String,
    pub cpu: Duration,
}

pub struct Program {
    /// `aethershell`.
    pub name: String,
    pub pid: u32,
    pub cpu: Duration,
    /// Memory only this program has, in bytes: what Task Manager shows.
    pub memory: u64,
    /// The largest first, without those that did nothing.
    pub parts: Vec<Share>,
}

pub struct Report {
    pub took: Duration,
    /// The one that worked most first.
    pub programs: Vec<Program>,
}

impl Report {
    /// Part of one core that was busy, in percent.
    pub fn percent(&self, cpu: Duration) -> f64 {
        cpu.as_secs_f64() * 100.0 / self.took.as_secs_f64().max(0.001)
    }

    pub fn cpu(&self) -> Duration {
        self.programs.iter().map(|p| p.cpu).sum()
    }

    pub fn memory(&self) -> u64 {
        self.programs.iter().map(|p| p.memory).sum()
    }
}

struct Seen {
    pid: u32,
    started: u64,
    name: String,
    memory: u64,
    cycles: u64,
    /// Number, name, cycles.
    threads: Vec<(u32, String, u64)>,
}

/// Counts for `how_long` and waits that long, so never on a thread that draws.
pub fn measure(how_long: Duration) -> Report {
    let how_long = how_long.clamp(Duration::from_secs(1), Duration::from_millis(MOST_MS - 5_000));
    let desktop = crate::links::shell_ipc::shell_msg_window();
    let ask = |what: usize| {
        let mut said = 0usize;
        let to = desktop?;
        // SAFETY: a registered message with a number, to a window that may be gone.
        let ok = unsafe { SendMessageTimeoutW(to, message(), WPARAM(what), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut said)) };
        (ok.0 != 0).then_some(said as u64)
    };
    let main = desktop.map(|h| {
        // SAFETY: a window that is gone gives 0.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, None) }
    });
    let before = look();
    let counts = ask(BEGIN) == Some(1);
    let began = Instant::now();
    std::thread::sleep(how_long);
    let after = look();
    let took = began.elapsed();
    let parts: Vec<u64> = if counts { (0..PARTS.len()).map(|n| ask(READ + n).unwrap_or(0)).collect() } else { Vec::new() };
    ask(END);

    let hz = cycles_per_second();
    let time = |cycles: u64| Duration::from_secs_f64(cycles as f64 / hz);
    let mut programs: Vec<Program> = after
        .into_iter()
        .map(|p| {
            let old = before.iter().find(|b| b.pid == p.pid && b.started == p.started);
            let cycles = p.cycles.saturating_sub(old.map_or(0, |o| o.cycles));
            let mut shares: Vec<(String, u64)> = Vec::new();
            let mut add = |name: &str, n: u64| match shares.iter_mut().find(|s| s.0 == name) {
                Some(s) => s.1 += n,
                None => shares.push((name.into(), n)),
            };
            let mut known = 0;
            for (id, name, now) in &p.threads {
                let was = old.and_then(|o| o.threads.iter().find(|t| t.0 == *id)).map_or(0, |t| t.2);
                let used = now.saturating_sub(was);
                known += used;
                if Some(*id) == main && !parts.is_empty() {
                    for (n, (_, title)) in PARTS.iter().enumerate() {
                        add(title, parts[n]);
                    }
                    // What it did between the messages: looking for the next one, and what Windows called directly.
                    add(PARTS[Part::Rest as usize].1, used.saturating_sub(parts.iter().sum()));
                } else {
                    add(name, used);
                }
            }
            add("Threads that ended", cycles.saturating_sub(known));
            shares.retain(|s| time(s.1) >= Duration::from_micros(50));
            few_first(&mut shares, |s| s.1);
            Program {
                name: p.name,
                pid: p.pid,
                cpu: time(cycles),
                memory: p.memory,
                parts: shares.into_iter().map(|(name, n)| Share { name, cpu: time(n) }).collect(),
            }
        })
        .collect();
    few_first(&mut programs, |p| p.cpu.as_micros() as u64);
    Report { took, programs }
}

/// The largest first. There are few of them.
fn few_first<T>(list: &mut [T], size: impl Fn(&T) -> u64) {
    use aether_core::few::SortFew;
    list.sort_few_by(|a, b| size(b).cmp(&size(a)));
}

/// Every program of AetherRS that runs for this user.
fn look() -> Vec<Seen> {
    let mut all = Vec::new();
    let session = aether_core::procs::own_session();
    aether_core::procs::each(|p| {
        if p.session == session && p.pid != std::process::id() {
            let name = p.plain_name();
            if name.starts_with("aether") {
                all.push(Seen { pid: p.pid, started: p.started, name, memory: p.in_memory, cycles: 0, threads: Vec::new() });
            }
        }
    });
    for p in &mut all {
        // SAFETY: closed right below; asks for nothing but numbers.
        if let Ok(h) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.pid) } {
            // SAFETY: h is open and the number is ours.
            unsafe {
                let _ = QueryProcessCycleTime(h, &mut p.cycles);
                let _ = CloseHandle(h);
            }
        }
    }
    each_thread(|pid, id| {
        if let Some(p) = all.iter_mut().find(|p| p.pid == pid) {
            // SAFETY: closed right below.
            if let Ok(h) = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) } {
                let name = match thread_name(h) {
                    n if !n.is_empty() => n,
                    // Windows lists the oldest first, and the first one is the one the program began with.
                    _ if p.threads.is_empty() => "Main thread".into(),
                    _ => "Threads of Windows".into(),
                };
                p.threads.push((id, name, thread_cycles(h)));
                // SAFETY: opened above.
                let _ = unsafe { CloseHandle(h) };
            }
        }
    });
    all
}

fn each_thread(mut f: impl FnMut(u32, u32)) {
    // SAFETY: the snapshot is closed at the end, and the entry has its size filled in.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return };
        let mut t = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snap, &mut t).is_ok();
        while more {
            f(t.th32OwnerProcessID, t.th32ThreadID);
            more = Thread32Next(snap, &mut t).is_ok();
        }
        let _ = CloseHandle(snap);
    }
}

fn thread_name(h: HANDLE) -> String {
    // SAFETY: Windows allocates the text, and it is given back here.
    unsafe {
        let Ok(p) = GetThreadDescription(h) else { return String::new() };
        let name = p.to_string().unwrap_or_default();
        free(p);
        name
    }
}

/// # Safety
/// `p` comes from Windows' `LocalAlloc` and is not used afterwards.
unsafe fn free(p: PWSTR) {
    let _ = LocalFree(Some(HLOCAL(p.0.cast())));
}

fn thread_cycles(h: HANDLE) -> u64 {
    let mut n = 0;
    // SAFETY: an open handle or the pseudo handle of this thread, and a number of our own.
    let _ = unsafe { QueryThreadCycleTime(h, &mut n) };
    n
}

/// Windows counts cycles at the processor's fixed rate, whatever speed it runs at.
fn cycles_per_second() -> f64 {
    let mhz = aether_core::reg::get_dword_lm(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "~MHz");
    f64::from(mhz.filter(|m| *m > 0).unwrap_or(2000)) * 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_has_its_own_place() {
        assert!(PARTS.iter().enumerate().all(|(n, p)| p.0 as usize == n));
    }

    #[test]
    fn it_counts_only_while_somebody_asks() {
        let work = || {
            let t = begin(|| Part::Clock);
            let some = t.is_some();
            std::hint::black_box((0..200_000u64).fold(0, |a, b| a ^ b.wrapping_mul(31)));
            end(t);
            some
        };
        assert!(!work());
        assert_eq!(answer(READ + Part::Clock as usize), 0);
        assert_eq!(answer(BEGIN), 1);
        assert!(work());
        assert!(answer(READ + Part::Clock as usize) > 0);
        assert_eq!(answer(READ + Part::Notch as usize), 0);
        answer(END);
        assert!(!work());
        assert_eq!(answer(READ + PARTS.len()), 0);
    }
}
