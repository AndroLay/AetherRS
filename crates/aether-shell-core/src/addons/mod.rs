//! Live info from other programs: who may show something in the notch and on the desktop.
//!
//! A program is allowed until it is switched off, and the user hears about it the first time. It is known by its file.
//! That is a switch, not a wall: a program of the same account could pretend to be another one. What can't happen either
//! way: nothing of it runs inside AetherRS, and it can only send texts, numbers, and links to web pages and settings.
//! So there is no permission for files or the internet to give: through AetherRS a program gets neither. What can be
//! chosen is where it may appear, whether its links open, and whether it may announce its news.

pub mod addon_sandbox;
pub mod addon_store;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `[addons]` in settings.ini: `on` = the switch for everything, and one entry for each program.
pub const SECTION: &str = "addons";
/// Set by aetherboot when the desktop failed twice in a row: add-ons rest until the next sign-in.
pub const PAUSED: &str = "AddonsPaused";
/// So many widgets one program may show, and so many messages it may send in ten seconds.
pub const WIDGETS: usize = 4;
const MESSAGES: u32 = 60;
const MOST: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub path: String,
    pub name: String,
}

impl Program {
    /// Its entry in settings.ini: readable, and different for two programs with the same name.
    pub fn key(&self) -> String {
        let hash = self.path.to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        let name: String = self.name.chars().filter(char::is_ascii_alphanumeric).take(24).collect();
        format!("{name}-{:08x}", (hash ^ hash >> 32) as u32)
    }
}

pub fn file() -> PathBuf {
    crate::log::exe_dir().join("live-info.txt")
}

/// The programs that have sent something, in the order they came.
pub fn programs(file: &Path) -> Vec<Program> {
    let all = std::fs::read_to_string(file).unwrap_or_default();
    all.lines().filter_map(|l| l.split_once('\t')).filter(|(p, n)| !p.is_empty() && !n.is_empty()).map(|(p, n)| Program { path: p.into(), name: n.into() }).take(MOST).collect()
}

/// `true` = it was not known before.
pub fn remember(file: &Path, p: &Program) -> bool {
    let all = programs(file);
    if all.len() >= MOST || all.iter().any(|x| x.path.eq_ignore_ascii_case(&p.path)) {
        return false;
    }
    use std::io::Write;
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    std::fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| writeln!(f, "{}\t{}", clean(&p.path), clean(&p.name))).is_ok()
}

/// Remove a remembered external add-on from `live-info.txt` (does not uninstall the external program).
pub fn remove(file: &Path, path: &str) -> bool {
    let other = |l: &&str| !l.split_once('\t').is_some_and(|(p, _)| p.eq_ignore_ascii_case(path));
    let done = aether_core::ini::change_text(file, |old| Some(old.lines().filter(other).map(|l| format!("{l}\n")).collect()));
    aether_core::save::noted("live-info.txt", done).is_some()
}

/// Built-in modular extensions surfaced in Settings > Add-ons with clear purpose, permissions, and resource info.
pub struct BuiltinModule {
    pub title: &'static str,
    pub category: &'static str,
    pub icon: char,
    pub page: &'static str,
    pub desc: &'static str,
}

pub const BUILTIN_MODULES: &[BuiltinModule] = &[
    BuiltinModule {
        title: "Theme & Icon Packs (.aetherpack)",
        category: "Appearance extensions",
        icon: '\u{E771}',
        page: "themes",
        desc: "Applies custom icon packs, cursor sets, wallpapers, and styles. Data-only (0 executable code, 0 background CPU).",
    },
    BuiltinModule {
        title: "Desktop Widgets & SDK Bridge",
        category: "Desktop extensions",
        icon: '\u{EA86}',
        page: "widgets",
        desc: "Hosts native and external desktop widgets over a local pipe. Disabled widgets create 0 windows and use 0% CPU.",
    },
    BuiltinModule {
        title: "Notch / Island Live Activities",
        category: "Desktop extensions",
        icon: '\u{E9D9}',
        page: "notch",
        desc: "Displays media, downloads, focus timers, and live cards from external apps. Passive event-driven updates only.",
    },
    BuiltinModule {
        title: "Background App Governor",
        category: "System extensions",
        icon: '\u{EC4A}',
        page: "performance",
        desc: "Lowers priority of idle background apps when RAM runs low; protects games and active workloads. ~0.2% CPU when enabled, 0 when off.",
    },
    BuiltinModule {
        title: "Auto Window Tiling & Hot Edges",
        category: "Window extensions",
        icon: '\u{F0E2}',
        page: "windows",
        desc: "Automatically tiles windows and binds screen corners/edges. Creates 0 hooks or windows while turned off.",
    },
];

/// How the person knows a program: "Spotify" for spotify.exe.
fn name_of(path: &str) -> String {
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if stem.eq_ignore_ascii_case("aether-island-ctl") {
        return "Command line".into();
    }
    let mut c = stem.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The program behind a number. Our own ones are not add-ons, except the one that passes on what others write.
pub fn program(pid: u32) -> Option<Program> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    // SAFETY: the handle is closed again; the buffer and its length belong together.
    let ok = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.is_ok()
    };
    let path = ok.then(|| String::from_utf16_lossy(&buf[..n as usize]))?;
    Some(Program { name: name_of(&path), path })
}

pub fn own(p: &Program, dir: &Path) -> bool {
    Path::new(&p.path).parent().is_some_and(|d| d.to_string_lossy().eq_ignore_ascii_case(&dir.to_string_lossy())) && p.name != "Command line"
}

/// Where a program wants to show something or act (X3 granular scopes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Notch,
    Desktop,
    Taskbar,
    Search,
    ExplorerMenu,
    SettingsSchema,
    /// Stage 2 (X11): desktop/window control — strictly OFF by default until explicitly enabled.
    ControlDesktop,
}

impl Place {
    pub fn scope_id(self) -> &'static str {
        match self {
            Self::Notch => "notch.card",
            Self::Desktop => "desktop.widget",
            Self::Taskbar => "taskbar.pill",
            Self::Search => "search.provider",
            Self::ExplorerMenu => "explorer.menu",
            Self::SettingsSchema => "settings.schema",
            Self::ControlDesktop => "desktop.control",
        }
    }

    /// True for sensitive scopes that are NEVER auto-enabled by legacy `"1"` (Everywhere).
    pub fn requires_explicit_opt_in(self) -> bool {
        matches!(self, Self::Search | Self::ControlDesktop)
    }
}

/// What may be chosen for a program: value in settings.ini and text in Settings.
pub const CHOICES: &[(&str, &str)] = &[
    ("1", "Desktop & Notch"),
    ("notch", "Only in the notch"),
    ("desktop", "Only on the desktop"),
    ("0", "Nowhere"),
];

/// Does its entry in settings.ini allow this place?
/// Legacy `"1"` allows Desktop & Notch (plus Taskbar/Explorer/Settings if listed), while sensitive
/// scopes (`search.provider`, `desktop.control`) ALWAYS require explicit opt-in by scope name (X3).
pub fn allows(entry: Option<&str>, place: Place) -> bool {
    let raw = match entry {
        None => return !place.requires_explicit_opt_in() && matches!(place, Place::Notch | Place::Desktop),
        Some(s) => s.trim().to_ascii_lowercase(),
    };
    if raw.is_empty() || raw == "1" {
        return !place.requires_explicit_opt_in() && matches!(place, Place::Notch | Place::Desktop);
    }
    if raw == "0" {
        return false;
    }
    if raw == "notch" {
        return place == Place::Notch;
    }
    if raw == "desktop" {
        return place == Place::Desktop;
    }
    raw.split(',').any(|tok| tok.trim() == place.scope_id())
}

static RUNTIME_SAFE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Enables temporary Watchdog Safe Mode for this process session ONLY (never writes persistent
/// registry or `settings.ini` configuration so the user's normal setup stays intact on next launch).
pub fn enable_runtime_safe_mode() {
    RUNTIME_SAFE_MODE.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// True when temporary session-only Safe Mode (`--safe-mode` / Watchdog recovery) is active.
pub fn is_runtime_safe_mode() -> bool {
    RUNTIME_SAFE_MODE.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::args().any(|a| a.eq_ignore_ascii_case("--safe-mode"))
}

/// True when Safe Mode (`--safe-mode` runtime flag or persistent `AddonsPaused` registry flag)
/// disables all external add-ons (X10 / v3.1 Watchdog Safe Mode contract).
pub fn is_safe_mode() -> bool {
    is_runtime_safe_mode() || crate::reg::our_dword(PAUSED) != 0
}

/// Toggle persistent Safe Mode (pauses all external add-ons immediately with 0 background processes).
pub fn set_safe_mode(on: bool) -> bool {
    crate::reg::set_dword(crate::reg::OUR_KEY, PAUSED, u32::from(on))
}

/// Circuit breaker (X10): tracks failures/crashes per add-on within a 5-minute sliding window.
/// Reaching `MAX_FAILURES` (3) automatically trips the breaker so the add-on is disabled safely.
#[derive(Default)]
pub struct CircuitBreaker {
    hits: HashMap<String, Vec<u64>>,
}

pub const CIRCUIT_WINDOW_MS: u64 = 5 * 60 * 1000;
pub const CIRCUIT_MAX_FAILURES: usize = 3;

impl CircuitBreaker {
    /// Records a failure timestamp and returns `true` when the circuit trips (`>= 3` in 5 minutes).
    pub fn record(&mut self, key: &str, now_ms: u64) -> bool {
        let entry = self.hits.entry(key.to_ascii_lowercase()).or_default();
        entry.retain(|&t| now_ms.saturating_sub(t) <= CIRCUIT_WINDOW_MS);
        entry.push(now_ms);
        entry.len() >= CIRCUIT_MAX_FAILURES
    }

    pub fn count(&self, key: &str, now_ms: u64) -> usize {
        self.hits
            .get(&key.to_ascii_lowercase())
            .map(|v| v.iter().filter(|&&t| now_ms.saturating_sub(t) <= CIRCUIT_WINDOW_MS).count())
            .unwrap_or(0)
    }
}

static CIRCUIT: Mutex<Option<CircuitBreaker>> = Mutex::new(None);

/// Records a runtime error/malformed payload for an add-on; trips circuit breaker at 3 failures / 5 min (X10).
pub fn record_failure(path: &str, name: &str, reason: &str) -> bool {
    let p = Program { path: path.to_string(), name: name.to_string() };
    let key = p.key();
    // SAFETY: GetTickCount64 has no preconditions.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let tripped = CIRCUIT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(CircuitBreaker::default)
        .record(&key, now);
    if tripped {
        let dir = crate::log::exe_dir();
        let ini = crate::ini::IniStore::from_path(dir.join("settings.ini"));
        let _ = ini.set(SECTION, &key, "0");
        crate::log::log(&format!("add-ons circuit breaker tripped: {} ({reason}) — disabled automatically", p.path));
        push_notify(
            "AetherRS",
            &format!("{} was turned off automatically", p.name),
            &format!("Repeated errors ({reason}). Re-enable in Settings > Store & Add-ons."),
            now,
        );
    }
    tripped
}

/// Applies Win32 Job Object RAM (`mem_mb`) and CPU (`cpu_pct`, 1..=100) hard caps to an external add-on process (X10).
/// Returns the Job Object handle on success; caller may keep it alive for the process lifetime.
pub fn apply_addon_job_limits(
    proc_handle: windows::Win32::Foundation::HANDLE,
    mem_mb: usize,
    cpu_pct: u32,
) -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectCpuRateControlInformation,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_CPU_RATE_CONTROL_INFORMATION, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_CPU_RATE_CONTROL_ENABLE,
        JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };
    // SAFETY: standard Win32 Job Object creation and configuration on a valid process handle.
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        ext.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ext.ProcessMemoryLimit = mem_mb.clamp(16, 1024) * 1024 * 1024;
        let ok_mem = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &ext as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_ok();
        let cpu_rate = (cpu_pct.clamp(1, 100)) * 100; // units of 1/100th percent
        let cpu = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
            ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
            Anonymous: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION_0 { CpuRate: cpu_rate },
        };
        let _ = SetInformationJobObject(
            job,
            JobObjectCpuRateControlInformation,
            &cpu as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
        );
        if ok_mem && AssignProcessToJobObject(job, proc_handle).is_ok() {
            Some(job)
        } else {
            let _ = CloseHandle(job);
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Allowed, and to be told to the user.
    New,
    No,
}

/// What is decided about a message, without asking Windows for anything.
pub fn decide(all_on: bool, paused: bool, this_on: bool, known: bool) -> Answer {
    match (all_on && !paused && this_on, known) {
        (false, _) => Answer::No,
        (true, true) => Answer::Yes,
        (true, false) => Answer::New,
    }
}

static NOTIFY_HOOK: std::sync::OnceLock<fn(&str, &str, &str, u64)> = std::sync::OnceLock::new();

/// Register a UI toast callback (called by `aethershell` at startup so `aether-shell-core` stays UI-free).
pub fn set_notify_hook(f: fn(&str, &str, &str, u64)) {
    let _ = NOTIFY_HOOK.set(f);
}

fn push_notify(app: &str, title: &str, body: &str, t: u64) {
    if let Some(f) = NOTIFY_HOOK.get() {
        f(app, title, body, t);
    }
}

/// Counts messages: `false` when a program sends more than anybody could read.
#[derive(Default)]
pub struct Meter(HashMap<String, (u64, u32)>);

impl Meter {
    pub fn count(&mut self, path: &str, now_ms: u64) -> bool {
        let e = self.0.entry(path.to_lowercase()).or_insert((now_ms, 0));
        if now_ms.saturating_sub(e.0) > 10_000 {
            *e = (now_ms, 0);
        }
        e.1 += 1;
        e.1 <= MESSAGES
    }
}

static METER: Mutex<Option<Meter>> = Mutex::new(None);

/// For each message on a pipe: the program, if it may show something. Runs beside the taskbar.
pub fn admit(pid: u32, place: Place) -> Option<Program> {
    let p = program(pid)?;
    let dir = crate::log::exe_dir();
    if own(&p, &dir) {
        return Some(p);
    }
    // SAFETY: no arguments.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    if !METER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Meter::default).count(&p.path, now) {
        return None;
    }
    let ini = crate::ini::IniStore::from_path(dir.join("settings.ini"));
    let on = ini.get(SECTION, "on").is_none_or(|v| v.trim() != "0");
    let here = allows(ini.get(SECTION, &p.key()).as_deref(), place);
    let known = programs(&file()).iter().any(|x| x.path.eq_ignore_ascii_case(&p.path));
    match decide(on, is_safe_mode(), here, known) {
        Answer::No => return None,
        Answer::Yes => {}
        Answer::New => {
            if remember(&file(), &p) {
                crate::log::log(&format!("add-ons: {} shows something for the first time", p.path));
                push_notify(
                    "AetherRS",
                    &format!("{} now shows live info", p.name),
                    "In Settings, under Add-ons, you choose where it may appear.",
                    now,
                );
            }
        }
    }
    Some(p)
}

/// What a program that may appear somewhere can still be kept from. Each has a switch of its own, and is allowed until
/// it is switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    /// A click on its widget or card opens a web page, a page of Settings, or a program.
    Links,
    /// The notch opens for a moment to tell its news.
    Alerts,
}

impl Extra {
    /// Its entry in settings.ini, beside the one of the program.
    pub fn key(self, p: &Program) -> String {
        format!("{}-{}", p.key(), match self {
            Self::Links => "links",
            Self::Alerts => "alerts",
        })
    }
}

/// Is it allowed to this program? AetherRS' own programs always are.
pub fn may(path: &str, what: Extra) -> bool {
    let p = Program { name: name_of(path), path: path.into() };
    let dir = crate::log::exe_dir();
    own(&p, &dir) || crate::ini::IniStore::from_path(dir.join("settings.ini")).get_bool(SECTION, &what.key(&p), true)
}

/// Somebody clicked a link of a program that may not open any: false, and the notch says why nothing happens.
pub fn may_open(path: &str) -> bool {
    let yes = may(path, Extra::Links);
    if !yes {
        // SAFETY: no arguments.
        let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        push_notify("AetherRS", &format!("{} may not open links", name_of(path)), "You can change this in Settings, under Add-ons.", now);
    }
    yes
}

/// Whether a program that is shown already may stay.
pub fn stays(path: &str, place: Place) -> bool {
    let p = Program { name: name_of(path), path: path.into() };
    let dir = crate::log::exe_dir();
    let ini = crate::ini::IniStore::from_path(dir.join("settings.ini"));
    let on = ini.get(SECTION, "on").is_none_or(|v| v.trim() != "0");
    own(&p, &dir) || on && !is_safe_mode() && allows(ini.get(SECTION, &p.key()).as_deref(), place)
}
