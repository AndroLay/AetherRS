//! Folders other programs open. `explorer <folder>`, `start .`, "Show in folder" and similar all end in a window
//! of Windows File Explorer. The shell calls `watch` when one appears: the window is made transparent, its folder
//! and selected files are read, AetherRS File Explorer shows them, and the Windows one is closed. When its
//! location cannot be read, or AetherRS does not open, the Windows window is shown again.

use crate::log::log;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{Folder2, IShellFolderViewDual, IShellWindows, IWebBrowserApp, ShellWindows};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Windows being handled right now (the UWP host must not close them first).
static BUSY: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// Locations taken over lately, to stop a loop when File Explorer keeps handing one back to Windows.
static RECENT: Mutex<Vec<(Instant, String)>> = Mutex::new(Vec::new());

/// When AetherRS closed the desktop's Explorer (seconds since 1970), written by aetherboot.
pub const EXPLORER_LEFT: &str = "ExplorerLeft";

fn busy() -> std::sync::MutexGuard<'static, Vec<isize>> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn handling(h: HWND) -> bool {
    busy().contains(&(h.0 as isize))
}

fn conceal(h: HWND, on: bool) -> bool {
    // SAFETY: style change on another program's window; Windows refuses it for programs with higher rights.
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if on {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
            GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize != 0 && SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_ok()
        } else {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as isize));
            true
        }
    }
}

/// Called by the shell for each Windows File Explorer window that appears. Everything happens on a thread of its
/// own: even hiding the window waits for that window's program, which must never hold up the taskbar.
pub fn watch(h: HWND) {
    let raw = h.0 as isize;
    if raw == 0 || handling(h) {
        return;
    }
    busy().push(raw);
    let work = move || {
        let h = HWND(raw as *mut _);
        let mut pid = 0u32;
        // SAFETY: pid is an output parameter.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        let done = conceal(h, true) && run(raw);
        busy().retain(|&x| x != raw);
        if done {
            retire(pid);
        }
    };
    if std::thread::Builder::new().name("folder-takeover".into()).spawn(work).is_err() {
        busy().retain(|&x| x != raw);
    }
}

/// true when AetherRS shows the folder and the Windows window was told to close.
fn run(raw: isize) -> bool {
    let h = HWND(raw as *mut _);
    // SAFETY: COM on this thread; every interface is dropped before CoUninitialize.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let place = read(h);
    if com {
        unsafe { CoUninitialize() };
    }
    let done = match place {
        Some((folder, files)) if files.is_empty() && nobody_asked(&folder) => {
            log("folder takeover: Windows started Explorer again after it was closed; its window is closed as well");
            true
        }
        Some((folder, files)) if !looping(&folder) => match show(&folder, &files) {
            Ok(()) => true,
            Err(e) => {
                log(&format!("folder takeover: {e}"));
                false
            }
        },
        Some(_) => false,
        None => {
            log("folder takeover: the location of a Windows folder window could not be read; left as it is");
            false
        }
    };
    if done {
        // SAFETY: closes the transparent window; its process ends by itself.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    } else {
        conceal(h, false);
    }
    done
}

/// When the desktop's Explorer ends, Windows may start it again (Winlogon, AutoRestartShell). AetherRS holds the desktop
/// by then, so all the new one does is to open its first page.
fn nobody_asked(folder: &str) -> bool {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let left = crate::reg::get_string(crate::reg::OUR_KEY, EXPLORER_LEFT).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let f = folder.to_uppercase();
    now.saturating_sub(left) < 60 && now >= left && ["{F874310E-B6B7-47DC-BC84-B9E6B38F5903}", "{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "{679F85CB-0220-4080-B29B-5540CC05AAB6}"].iter().any(|c| f.ends_with(c))
}

/// Windows keeps the process it started for one folder window for minutes, with about 200 MB. End it once it has
/// no window left. Never the desktop's Explorer, and only a process started for folder windows ("/factory").
fn retire(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    let cmd = aether_core::proc::process_cmdline(pid).unwrap_or_default().to_lowercase();
    if !cmd.contains("explorer.exe") || !cmd.contains("/factory,") {
        return;
    }
    // SAFETY: the handle is closed below; a process id reused meanwhile cannot get this handle.
    let Ok(p) = (unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) }) else { return };
    let mut quiet = 0;
    for _ in 0..60 {
        // SAFETY: p is open; 0 = the process has ended.
        if unsafe { WaitForSingleObject(p, 1000) }.0 == 0 {
            break;
        }
        quiet = if has_windows(pid) { 0 } else { quiet + 1 };
        if quiet >= 4 {
            // SAFETY: p was opened with PROCESS_TERMINATE.
            let ended = unsafe { TerminateProcess(p, 0) }.is_ok();
            log(&format!("folder takeover: ended the empty Explorer process {pid}: {ended}"));
            break;
        }
    }
    // SAFETY: opened above.
    let _ = unsafe { CloseHandle(p) };
}

/// Whether `pid` holds the desktop or has a visible window or a folder window.
fn has_windows(pid: u32) -> bool {
    use windows::core::BOOL;
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp points to the pair below for the whole enumeration.
        let s = unsafe { &mut *(lp.0 as *mut (u32, bool)) };
        let mut owner = 0u32;
        let mut cls = [0u16; 32];
        // SAFETY: outputs are local.
        let n = unsafe {
            GetWindowThreadProcessId(h, Some(&mut owner));
            GetClassNameW(h, &mut cls)
        };
        if owner == s.0 {
            let folder = String::from_utf16_lossy(&cls[..n.max(0) as usize]) == "CabinetWClass";
            // SAFETY: plain window query.
            if folder || h == unsafe { GetShellWindow() } || unsafe { IsWindowVisible(h) }.as_bool() {
                s.1 = true;
                return false.into();
            }
        }
        true.into()
    }
    let mut s = (pid, false);
    // SAFETY: s outlives the synchronous enumeration; stopping early reports an error that means nothing here.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut s as *mut _ as isize)) };
    s.1
}

/// The same place three times within ten seconds.
fn looping(folder: &str) -> bool {
    let mut r = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(t, _)| t.elapsed() < Duration::from_secs(10));
    r.push((Instant::now(), folder.to_lowercase()));
    r.iter().filter(|(_, f)| *f == folder.to_lowercase()).count() > 3
}

/// Address for AetherRS File Explorer; `None` for places it does not show (such as search results).
pub fn address(path: &str) -> Option<String> {
    let b = path.as_bytes();
    if path.starts_with("::{") {
        return Some(format!("shell:{path}"));
    }
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    (drive || path.starts_with("\\\\")).then(|| path.to_string())
}

/// Whether an Explorer command line names a folder or a COM factory, and is not a bare start.
pub fn has_arguments(cmd: &str) -> bool {
    let c = cmd.trim();
    let rest = match c.strip_prefix('"') {
        Some(q) => q.split_once('"').map(|x| x.1).unwrap_or(""),
        None => c.split_once(' ').map(|x| x.1).unwrap_or(""),
    };
    !rest.trim().is_empty()
}

fn show(folder: &str, files: &[String]) -> Result<(), String> {
    // SAFETY: lets File Explorer come to the front.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    // Folders like Fonts list things that are no files ("System Bold"): then the folder alone has to do.
    let files: Vec<String> = files.iter().filter(|f| std::path::Path::new(f).exists()).cloned().collect();
    if files.is_empty() {
        if !crate::file_ops::open_folder_window(std::path::Path::new(folder)) {
            return Err(format!("could not open folder {folder}"));
        }
    } else if !crate::file_ops::reveal_path(std::path::Path::new(&files[0])) {
        return Err(format!("could not reveal {}", files[0]));
    }
    log("folder takeover: a folder opened by another program is shown in AetherRS File Explorer");
    Ok(())
}

/// Folder and selected files of the Windows File Explorer window `h`. The folder is known a moment after the
/// window appears and the selection a little later, so this waits for both.
fn read(h: HWND) -> Option<(String, Vec<String>)> {
    let start = Instant::now();
    let mut found: Option<(Instant, String)> = None;
    // A slow PC needs more than five seconds for the first folder window after the sign-in.
    while start.elapsed() < Duration::from_secs(9) {
        // SAFETY: plain window query.
        if !unsafe { IsWindow(Some(h)) }.as_bool() {
            return None;
        }
        if let Some((path, files)) = look(h) {
            let place = address(&path)?;
            if !files.is_empty() {
                return Some((place, files));
            }
            let since = found.get_or_insert_with(|| (Instant::now(), place.clone())).0;
            if since.elapsed() > Duration::from_millis(450) {
                return Some((place, Vec::new()));
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    found.map(|f| (f.1, Vec::new()))
}

fn look(h: HWND) -> Option<(String, Vec<String>)> {
    // SAFETY: COM calls on this thread; Windows lists its folder windows even when its desktop is not running.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
        for i in 0..all.Count().ok()? {
            let Ok(d) = all.Item(&VARIANT::from(i)) else { continue };
            let Ok(w) = d.cast::<IWebBrowserApp>() else { continue };
            if w.HWND().map(|v| v.0 as isize) != Ok(h.0 as isize) {
                continue;
            }
            let doc: IDispatch = w.Document().ok()?;
            let view: IShellFolderViewDual = doc.cast().ok()?;
            let folder: Folder2 = view.Folder().ok()?.cast().ok()?;
            let path = folder.Self_().ok()?.Path().ok()?.to_string();
            let mut files = Vec::new();
            if let Ok(sel) = view.SelectedItems() {
                for k in 0..sel.Count().unwrap_or(0) {
                    if let Ok(p) = sel.Item(&VARIANT::from(k)).and_then(|it| it.Path()) {
                        files.push(p.to_string());
                    }
                }
            }
            return Some((path, files));
        }
    }
    None
}
