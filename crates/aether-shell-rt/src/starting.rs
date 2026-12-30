//! Starting a program is visible from the first click: Windows says nothing while it checks a big file and before it
//! asks for permission, so people click again and are asked again.
//!
//! - The notch says that the file is opening. More clicks on the same file are ignored until its window is there.
//! - A setup program is followed until it ends, and the notch says how it ended.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS, RegCloseKey,
    RegEnumKeyExW, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessId, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL, SetForegroundWindow,
};
use windows::core::{BOOL, HRESULT, PCWSTR};
use aether_island_sdk::{Activity, ActivityCategory, ActivityPriority, ActivityState};
use crate::wide::{pcw, to_wide_z};
use crate::win::MSG;
use super::island_host;

/// A window that opens, for a program whose icon can't be read.
const GLYPH: u16 = 0xE8A7;
/// Faster starts show nothing: the window itself is the answer.
const QUIET: Duration = Duration::from_millis(500);
/// A program without a window is taken as started after this long.
const NO_WINDOW: Duration = Duration::from_secs(20);

/// Files being started, in lower case.
static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Programs that are started here. Everything else goes the usual way.
pub fn is_program(path: &str) -> bool {
    let p = path.trim().trim_matches('"').to_ascii_lowercase();
    crate::apps::is_disk_path(&p) && (p.ends_with(".exe") || p.ends_with(".msi"))
}

/// Does the name say that it installs something?
pub fn is_setup(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".msi") || ["setup", "install"].iter().any(|w| n.contains(w)) && !n.contains("uninstall")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Installed,
    /// Ended without an error, but no new program appeared: an update, a repair, or a window that was just closed.
    Closed,
    Cancelled,
    Failed(u32),
}

/// What an ended setup means. `new` = a program was added to or changed in Windows' list.
pub fn meaning(code: u32, new: bool) -> End {
    match code {
        _ if new => End::Installed,
        0 | 3010 | 1641 => End::Closed,
        // Windows Installer 1602, "cancelled" 1223, Inno Setup 2 and 5, NSIS 1.
        1 | 2 | 5 | 1223 | 1602 => End::Cancelled,
        c => End::Failed(c),
    }
}

/// Entries that were added or have another version now.
pub fn added(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Option<String> {
    after.iter().find(|(k, v)| before.get(*k) != Some(v)).map(|(k, _)| k.clone())
}

fn busy<R>(f: impl FnOnce(&mut Vec<String>) -> R) -> R {
    f(&mut BUSY.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Is this one being opened right now?
pub fn opening(path: &str) -> bool {
    let k = key(path);
    busy(|b| b.contains(&k))
}

fn key(path: &str) -> String {
    path.trim().trim_matches('"').to_ascii_lowercase()
}

/// Messages about a program show its own icon: which program, by the text.
static ABOUT: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn about(path: &str, text: String) -> String {
    let mut a = ABOUT.lock().unwrap_or_else(|e| e.into_inner());
    if a.len() > 7 {
        a.remove(0);
    }
    a.push((text.clone(), path.trim().trim_matches('"').to_string()));
    text
}

/// The program a message of the notch is about.
pub(super) fn program_of(text: &str) -> Option<String> {
    ABOUT.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|a| a.0 == text).map(|a| a.1.clone())
}

/// "Roblox" instead of "RobloxPlayerLauncher.exe", when the file says so.
fn title_of(path: &str) -> String {
    let p = path.trim().trim_matches('"');
    aether_core::pe_info::version_field(p, "FileDescription").map(|d| d.trim().to_string()).filter(|d| (2..48).contains(&d.chars().count())).unwrap_or_else(|| name_of(path))
}

fn name_of(path: &str) -> String {
    Path::new(path.trim().trim_matches('"')).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// UI thread, for every request to open something: true when this program is already being started.
pub fn again(path: &str) -> bool {
    if !busy(|b| b.contains(&key(path))) {
        return false;
    }
    island_host::publish(None, Some((about(path, format!("Still opening: {}", title_of(path))), GLYPH, false, 2500)));
    true
}

fn id_of(path: &str) -> String {
    format!("aether.start:{}", key(path))
}

fn card(path: &str, state: ActivityState, line: &str) -> Activity {
    Activity::new(id_of(path), "Apps", title_of(path)).category(ActivityCategory::Custom).priority(ActivityPriority::High).state(state).subtitle(line)
}

/// Start a program and stay with it. Runs on a worker thread with COM. False = Windows could not start it (it has
/// already told the person why).
pub fn run(path: &str) -> bool {
    let k = key(path);
    if !busy(|b| if b.contains(&k) { false } else { b.push(k.clone()); true }) {
        return true;
    }
    let setup = is_setup(&name_of(path));
    let before = if setup { programs() } else { BTreeMap::new() };
    let (p, k2) = (path.to_string(), k.clone());
    let _ = std::thread::Builder::new().name("starting".into()).stack_size(128 * 1024).spawn(move || {
        std::thread::sleep(QUIET);
        if busy(|b| b.contains(&k2)) {
            island_host::publish(Some(card(&p, ActivityState::Thinking, "Opening\u{2026}").transient_ms(30_000)), Some((about(&p, format!("Opening: {}", title_of(&p))), GLYPH, false, 4000)));
        }
    });
    let file = to_wide_z(path.trim().trim_matches('"'));
    let dir = Path::new(path.trim().trim_matches('"')).parent().map(|d| to_wide_z(&d.to_string_lossy()));
    let owner = MSG.get();
    if setup {
        // Setups ask for permission. Windows shows that question in front only for a program that is in front itself.
        // SAFETY: the shell's own window; Windows may refuse, then nothing changes.
        let _ = unsafe { SetForegroundWindow(owner) };
    }
    let mut sei = SHELLEXECUTEINFOW {
        hwnd: owner,
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpFile: pcw(&file),
        lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| pcw(d)),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every buffer lives until the call returns.
    let r = unsafe { ShellExecuteExW(&mut sei) };
    let proc = sei.hProcess;
    if let Err(e) = r {
        busy(|b| b.retain(|x| *x != k));
        if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            let a = card(path, ActivityState::Completed, "Permission was not given").priority(ActivityPriority::Low).transient_ms(6000);
            island_host::publish(Some(a), Some((about(path, format!("Not opened, permission was not given: {}", title_of(path))), GLYPH, false, 4000)));
            return true;
        }
        island_host::retract(&id_of(path));
        return false;
    }
    if proc.is_invalid() {
        // Handed to a program that was already running.
        busy(|b| b.retain(|x| *x != k));
        island_host::retract(&id_of(path));
        return true;
    }
    // SAFETY: valid process handle, closed at the end.
    let pid = unsafe { GetProcessId(proc) };
    let t0 = Instant::now();
    while t0.elapsed() < NO_WINDOW && !ended(proc, 100) && !has_window(&family(pid)) {}
    busy(|b| b.retain(|x| *x != k));
    if !setup {
        island_host::retract(&id_of(path));
        // Gone before anything was to be seen, with an error: otherwise a click seems to do nothing.
        let mut code = 0;
        // SAFETY: valid process handle; `code` lives for the call.
        if ended(proc, 0) && unsafe { GetExitCodeProcess(proc, &mut code) }.is_ok() {
            if let Some(why) = crate::why::ended(code) {
                crate::log::log(&format!("start failed: code {}", crate::why::number(code)));
                if crate::to_windows::may_help(code) && crate::to_windows::possible() {
                    crate::to_windows::offer(path.trim().trim_matches('"'), &name_of(path), code);
                } else {
                    explain("{} could not be opened", &name_of(path), why, code);
                }
            }
        }
    } else {
        island_host::publish(Some(card(path, ActivityState::Running, "Setup is open")), None);
        // Some setups start a second program and leave; they are over when all of them are gone.
        let mut all = family(pid);
        while !ended(proc, 2000) {
            all = family(pid);
        }
        let mut code = 0;
        // SAFETY: as above.
        let _ = unsafe { GetExitCodeProcess(proc, &mut code) };
        while snapshot().iter().any(|(p, parent, _)| all.contains(p) && *p != pid && (*parent == pid || all.contains(parent))) {
            std::thread::sleep(Duration::from_secs(2));
        }
        std::thread::sleep(Duration::from_millis(800));
        let new = added(&before, &programs());
        let end = meaning(code, new.is_some());
        crate::log::log(&format!("setup ended: code {code}, new program: {}", new.is_some()));
        let (title, line, state, alert) = match end {
            End::Installed => {
                let n = new.unwrap_or_default();
                (n.clone(), "Installed".to_string(), ActivityState::Completed, format!("Installed: {n}"))
            }
            End::Closed => (name_of(path), "Setup closed without an error".into(), ActivityState::Completed, format!("Setup closed: {}", name_of(path))),
            End::Cancelled => (name_of(path), "Setup was cancelled".into(), ActivityState::Completed, format!("Setup was cancelled: {}", name_of(path))),
            End::Failed(c) => (name_of(path), crate::why::setup(c).0.to_string(), ActivityState::Failed, format!("Setup failed: {}", name_of(path))),
        };
        let failed = state == ActivityState::Failed;
        let mut a = card(path, state, &line).priority(ActivityPriority::Low).transient_ms(if failed { 10 * 60_000 } else { 60_000 });
        a.title = title;
        island_host::publish(Some(a), Some((alert, if failed { 0xE783 } else { 0xE73E }, failed, 5000)));
        if let End::Failed(c) = end {
            explain("{} was not installed", &name_of(path), crate::why::setup(c), c);
        }
    }
    // SAFETY: opened by ShellExecuteExW for us.
    let _ = unsafe { CloseHandle(proc) };
    true
}

/// A message with what happened, what helps, and the number for looking it up. On a thread of its own: nothing waits.
fn explain(title: &'static str, name: &str, (what, help): crate::why::Why, code: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST};
    let title = title.replace("{}", name);
    let _ = std::thread::Builder::new().name("explain".into()).stack_size(256 * 1024).spawn(move || {
        let t = crate::lang::tr;
        let text = format!("{}\n\n{}\n\n{}", t(what), t(help), t(&format!("Error code: {}", crate::why::number(code))));
        let (text, title) = (to_wide_z(&text), to_wide_z(&t(&title)));
        // SAFETY: both texts end with a zero and live until the message is closed.
        let _ = unsafe { crate::lang::MessageBoxW(None, pcw(&text), pcw(&title), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST) };
    });
}

fn ended(h: HANDLE, ms: u32) -> bool {
    // SAFETY: valid process handle.
    unsafe { WaitForSingleObject(h, ms) == WAIT_OBJECT_0 }
}

/// All processes: (id, parent, file name).
fn snapshot() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    // SAFETY: the snapshot is closed; the entry is ours.
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(s, &mut e).is_ok();
        while ok {
            out.push((e.th32ProcessID, e.th32ParentProcessID, crate::wide::from_wide(&e.szExeFile)));
            ok = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    out
}

/// A program and everything it started.
fn family(pid: u32) -> Vec<u32> {
    let all = snapshot();
    let mut v = vec![pid];
    let mut i = 0;
    while i < v.len() && v.len() < 64 {
        let more: Vec<u32> = all.iter().filter(|(p, parent, _)| *parent == v[i] && !v.contains(p)).map(|(p, ..)| *p).collect();
        v.extend(more);
        i += 1;
    }
    v
}

pub fn has_window(pids: &[u32]) -> bool {
    struct Look<'a>(&'a [u32], bool);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the Look below, alive for the whole enumeration.
        let look = unsafe { &mut *(l.0 as *mut Look) };
        let (mut pid, mut r) = (0, RECT::default());
        // SAFETY: only questions about a window.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if look.0.contains(&pid) && IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && r.right - r.left > 80 && r.bottom - r.top > 60 {
                look.1 = true;
            }
        }
        BOOL::from(!look.1)
    }
    let mut look = Look(pids, false);
    // SAFETY: the callback only runs during this call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut look as *mut Look as isize)) };
    look.1
}

/// Windows' list of installed programs: name -> version and date.
fn programs() -> BTreeMap<String, String> {
    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut out = BTreeMap::new();
    let mut read = |root: HKEY, view: REG_SAM_FLAGS| {
        let mut h = HKEY::default();
        let w = to_wide_z(LIST);
        // SAFETY: keys are closed again, buffers outlive the calls.
        unsafe {
            if RegOpenKeyExW(root, pcw(&w), None, KEY_READ | view, &mut h).is_err() {
                return;
            }
            for i in 0..4096 {
                let mut name = [0u16; 256];
                let mut n = name.len() as u32;
                if RegEnumKeyExW(h, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                    break;
                }
                let mut sub = HKEY::default();
                if RegOpenKeyExW(h, PCWSTR(name.as_ptr()), None, KEY_READ | view, &mut sub).is_err() {
                    continue;
                }
                if let Some(title) = value(sub, "DisplayName").filter(|t| !t.trim().is_empty()) {
                    out.insert(title, format!("{} {}", value(sub, "DisplayVersion").unwrap_or_default(), value(sub, "InstallDate").unwrap_or_default()));
                }
                let _ = RegCloseKey(sub);
            }
            let _ = RegCloseKey(h);
        }
    };
    read(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY);
    read(HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY);
    read(HKEY_CURRENT_USER, REG_SAM_FLAGS(0));
    out
}

fn value(h: HKEY, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let w = to_wide_z(name);
    let mut buf = [0u16; 512];
    let mut n = (buf.len() * 2) as u32;
    // SAFETY: size and buffer belong together.
    let r = unsafe { RegGetValueW(h, None, pcw(&w), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)) };
    r.is_ok().then(|| crate::wide::from_wide(&buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_files_are_followed() {
        assert!(is_program(r"C:\Users\me\Downloads\krita-x64-5.3.5-setup.exe"));
        assert!(is_program("\"D:\\a b\\Tool.MSI\""));
        assert!(!is_program(r"C:\notes.txt") && !is_program("notepad.exe") && !is_program("https://x.org/setup.exe"));
        assert!(is_setup("krita-x64-5.3.5-setup.exe") && is_setup("Office.msi") && is_setup("ZoomInstaller.exe"));
        assert!(!is_setup("uninstall.exe") && !is_setup("krita.exe"));
    }

    #[test]
    fn how_a_setup_ended() {
        assert_eq!(meaning(0, true), End::Installed);
        assert_eq!(meaning(0, false), End::Closed);
        assert_eq!(meaning(1602, false), End::Cancelled);
        assert_eq!(meaning(1603, false), End::Failed(1603));
        let m = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<BTreeMap<_, _>>();
        let old = m(&[("Git", "2.1 "), ("Krita", "5.3.4 ")]);
        assert_eq!(added(&old, &old), None);
        assert_eq!(added(&old, &m(&[("Git", "2.1 "), ("Krita", "5.3.5 ")])), Some("Krita".into()));
        assert_eq!(added(&old, &m(&[("Git", "2.1 ")])), None, "removing something is not an installation");
    }

    #[test]
    fn a_second_click_is_ignored_while_the_first_one_runs() {
        let p = r"C:\Test\Only Here.exe";
        assert!(!again(p));
        busy(|b| b.push(key(p)));
        assert!(again(r"c:\test\only here.EXE") && again("\"C:\\Test\\Only Here.exe\""));
        assert!(run(p), "not started twice");
        busy(|b| b.clear());
        assert!(!again(p));
    }
}
