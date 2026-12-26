//! Live info from other programs: who may show something in the notch and on the desktop.
//!
//! A program is allowed until it is switched off, and the user hears about it the first time. It is known by its file.
//! That is a switch, not a wall: a program of the same account could pretend to be another one. What can't happen either
//! way: nothing of it runs inside AetherRS, and it can only send texts, numbers, and links to web pages and settings.
//! So there is no permission for files or the internet to give: through AetherRS a program gets neither. What can be
//! chosen is where it may appear.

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
    let before = programs(file);
    let kept: Vec<Program> = before.into_iter().filter(|p| !p.path.eq_ignore_ascii_case(path)).collect();
    let mut out = String::new();
    for p in &kept {
        out.push_str(&format!("{}\t{}\n", p.path, p.name));
    }
    std::fs::write(file, out).is_ok()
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

/// Where a program wants to show something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Notch,
    Desktop,
}

/// What may be chosen for a program: value in settings.ini and text in Settings.
pub const CHOICES: &[(&str, &str)] = &[("1", "Everywhere"), ("notch", "Only in the notch"), ("desktop", "Only on the desktop"), ("0", "Nowhere")];

/// Does its entry in settings.ini allow this place? Without one it may appear everywhere; what can't be read allows
/// nothing.
pub fn allows(entry: Option<&str>, place: Place) -> bool {
    match entry.map(|e| e.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "1") => true,
        Some("notch") => place == Place::Notch,
        Some("desktop") => place == Place::Desktop,
        Some(_) => false,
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
    match decide(on, crate::reg::our_dword(PAUSED) != 0, here, known) {
        Answer::No => return None,
        Answer::Yes => {}
        Answer::New => {
            if remember(&file(), &p) {
                crate::log::log(&format!("add-ons: {} shows something for the first time", p.path));
                crate::shell::notif_worker::push(crate::shell::prelude::NtNotif {
                    app: "AetherRS".into(),
                    title: format!("{} now shows live info", p.name),
                    body: "In Settings, under Add-ons, you choose where it may appear.".into(),
                    t: now,
                    ..Default::default()
                });
            }
        }
    }
    Some(p)
}

/// Whether a program that is shown already may stay.
pub fn stays(path: &str, place: Place) -> bool {
    let p = Program { name: name_of(path), path: path.into() };
    let dir = crate::log::exe_dir();
    let ini = crate::ini::IniStore::from_path(dir.join("settings.ini"));
    let on = ini.get(SECTION, "on").is_none_or(|v| v.trim() != "0");
    own(&p, &dir) || on && crate::reg::our_dword(PAUSED) == 0 && allows(ini.get(SECTION, &p.key()).as_deref(), place)
}
