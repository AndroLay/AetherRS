//! Lightweight, optional, event-driven trigger helper for `Apps only` mode (`shell_mode=appsonly`).
//!
//! Runs via `aetherguard.exe triggers` (a program without a console window) with zero UI/D2D/WIC dependencies and blocks on `GetMessageW` (< 2 MB RAM).
//! Only handles global triggers Windows does not offer through per-user HKCU registry:
//! - `Win+E` -> AetherRS File Explorer (when File Explorer replace mode is enabled)
//! - `Print Screen` -> AetherRS Snipping Tool (when Snipping Tool replace mode is enabled)
//! - Hardware Calculator key (`VK_LAUNCH_APP2`) -> AetherRS Calculator (when Calculator replace mode is enabled)
//! - `"Show in folder"` (`CabinetWClass`) -> hands off to `crate::files::takeover::watch` (when `[files] catch=1`)
//!
//! Exits automatically if the user switches out of `Apps only` mode or turns `[apps] triggers` off.

use std::path::Path;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LWIN, VK_RWIN, VK_SHIFT};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetClassNameW,
    GetMessageW, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, EVENT_OBJECT_SHOW, HHOOK, HWND_MESSAGE, IDYES,
    KBDLLHOOKSTRUCT, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_YESNO, MSG, OBJID_WINDOW, SW_HIDE, WH_KEYBOARD_LL,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_KEYDOWN,
    WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSEXW,
};

use crate::wide::{pcw, to_wide_z};

const WND_CLASS: &str = "AetherRSAppsTriggers";
const MUTEX_NAME: &str = "Local\\AetherRS-AppsTriggers";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VAL: &str = "AetherRSTriggers";
const IFEO_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const WM_TRIG_ACTION: u32 = 0x8000 + 0x51;
const ACT_FILES: usize = 1;
const ACT_SNIP: usize = 2;
const ACT_CALC: usize = 3;
const ACT_SEARCH: usize = 4;

static MSG_HWND: AtomicIsize = AtomicIsize::new(0);
static SETTINGS_MSG: AtomicU32 = AtomicU32::new(0);

/// Whether the optional Apps-only trigger listener is enabled in `settings.ini` (`[apps] triggers`, default `1`).
pub fn triggers_enabled() -> bool {
    aether_core::ini::IniStore::new()
        .get("apps", "triggers")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map(|n| n != 0)
        .unwrap_or(true)
}

/// Find the running Apps-only trigger window (O(1), no process snapshot).
fn find_window() -> Option<HWND> {
    let cls = to_wide_z(WND_CLASS);
    // SAFETY: NUL-terminated class name.
    let h = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
    (!h.0.is_null()).then_some(h)
}

pub fn is_running() -> bool {
    find_window().is_some()
}

/// Gracefully stop the Apps-only trigger helper if it is running.
pub fn stop() {
    if let Some(h) = find_window() {
        // SAFETY: harmless close message to our own hidden window.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        for _ in 0..15 {
            if find_window().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
}

/// Synchronize the optional Apps-only trigger process and its per-user Run entry with current settings.
pub fn sync(dir: &Path, startup_with_windows: bool) {
    let want = crate::programs::apps::apps_only_mode() && triggers_enabled();
    if !want {
        stop();
        crate::reg::delete_value(RUN_KEY, RUN_VAL);
        return;
    }
    // Not `aether.exe`: that is made for terminals, so Windows would open a black window at every sign-in, and closing it
    // would end the shortcuts.
    let exe = dir.join("aetherguard.exe");
    if !exe.is_file() {
        return;
    }
    if startup_with_windows {
        let cmd = format!("\"{}\" triggers", exe.display());
        let _ = crate::reg::set_string(RUN_KEY, RUN_VAL, &cmd);
    } else {
        crate::reg::delete_value(RUN_KEY, RUN_VAL);
    }
    if !is_running() {
        let _ = aether_core::start::Command::new(&exe)
            .arg("triggers")
            .current_dir(dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

/// Remove the Apps-only startup entry and stop the helper (called on uninstall or Windows-only mode).
pub fn remove_all() {
    stop();
    crate::reg::delete_value(RUN_KEY, RUN_VAL);
}

// ---- Low-level event hooks (microsecond return, zero allocations) ----

/// The key that was used last and is still held: holding it repeats it, but opens nothing again.
static HELD: AtomicU32 = AtomicU32::new(0);

/// A key without a meaning. Without it Windows sees Win pressed alone, because E never reached it, and opens Start.
fn mask_start_key() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP, VIRTUAL_KEY};
    let mut i = [INPUT { r#type: INPUT_KEYBOARD, ..Default::default() }; 2];
    i[0].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
    i[1].Anonymous.ki.wVk = VIRTUAL_KEY(0xE8);
    i[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    // SAFETY: two complete keyboard inputs.
    unsafe { SendInput(&i, std::mem::size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn kb_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP) && lp.0 != 0 && (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode == HELD.load(Ordering::Relaxed) {
        HELD.store(0, Ordering::Relaxed);
    }
    if code >= 0 && (wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN) && lp.0 != 0 {
        let kb = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode;
        let win_down = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
        let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        let act = if vk == b'E' as u32 && win_down && !shift_down && crate::programs::apps::files_replace_mode() && !crate::personal_cfg::builtin_off("Win+E") {
            ACT_FILES
        } else if ((vk == 0x2C /* VK_SNAPSHOT */ && !win_down) || (vk == b'S' as u32 && win_down && shift_down))
            && crate::programs::apps::replaces_windows(&crate::programs::apps::SNIP)
            && !crate::personal_cfg::builtin_off(if win_down { "Win+Shift+S" } else { "PrtScn" })
        {
            ACT_SNIP
        } else if vk == b'F' as u32 && win_down && shift_down && crate::programs::apps::replaces_windows(&crate::programs::apps::SEARCH) && !crate::personal_cfg::builtin_off("Win+Shift+F") {
            ACT_SEARCH
        } else if vk == 0xB7 /* VK_LAUNCH_APP2 (Calculator key) */ && crate::programs::apps::replaces_windows(&crate::programs::apps::CALC) {
            ACT_CALC
        } else {
            0
        };
        if act != 0 {
            let h = MSG_HWND.load(Ordering::Relaxed);
            if h != 0 {
                if HELD.swap(vk, Ordering::Relaxed) != vk {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_TRIG_ACTION, WPARAM(act), LPARAM(0));
                    if win_down {
                        mask_start_key();
                    }
                }
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_obj: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event != EVENT_OBJECT_SHOW || id_obj != OBJID_WINDOW.0 || id_child != 0 || hwnd.0.is_null() {
        return;
    }
    if !crate::programs::apps::files_replace_mode() {
        return;
    }
    let catch = aether_core::ini::IniStore::new()
        .get("files", "catch")
        .is_none_or(|v| v.trim() != "0");
    if !catch {
        return;
    }
    let mut buf = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut buf) as usize;
    if n == 13 && String::from_utf16_lossy(&buf[..n]) == "CabinetWClass" {
        crate::takeover::explorer_takeover::watch(hwnd);
    }
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let sm = SETTINGS_MSG.load(Ordering::Relaxed);
    if sm != 0 && msg == sm {
        if !crate::programs::apps::apps_only_mode() || !triggers_enabled() {
            let _ = DestroyWindow(h);
        }
        return LRESULT(0);
    }
    match msg {
        WM_TRIG_ACTION => {
            let dir = aether_core::ini::install_dir();
            let exe = match wp.0 {
                ACT_FILES => Some("aetherfiles.exe"),
                ACT_SNIP => Some("aethersnip.exe"),
                ACT_CALC => Some("aethercalc.exe"),
                ACT_SEARCH => Some("aethersearch.exe"),
                _ => None,
            };
            if let Some(name) = exe {
                let p = dir.join(name);
                if p.is_file() {
                    aether_core::proc::run(Some(HWND::default()), &p, &aether_core::proc::PLAIN);
                }
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = DestroyWindow(h);
            return LRESULT(0);
        }
        windows::Win32::UI::WindowsAndMessaging::WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, msg, wp, lp)
}

fn trim_working_set_light() {
    aether_core::log::trim_heaps();
}

/// Entry point for `aetherguard.exe triggers`: sleeps on `GetMessageW`, zero polling, < 2 MB RAM.
pub fn run() -> i32 {
    if !crate::programs::apps::apps_only_mode() || !triggers_enabled() {
        return 0;
    }
    let mtx_w = to_wide_z(MUTEX_NAME);
    let mtx = unsafe { CreateMutexW(None, false, pcw(&mtx_w)) }.ok();
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let Some(m) = mtx {
            let _ = unsafe { CloseHandle(m) };
        }
        return 0;
    }

    let inst = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let cls_w = to_wide_z(WND_CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: inst.into(),
        lpszClassName: pcw(&cls_w),
        ..Default::default()
    };
    let _ = unsafe { RegisterClassExW(&wc) };

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls_w),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst.into()),
            None,
        )
    }) else {
        if let Some(m) = mtx {
            let _ = unsafe { CloseHandle(m) };
        }
        return 1;
    };
    MSG_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    let sm = unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) };
    SETTINGS_MSG.store(sm, Ordering::SeqCst);

    let kb: HHOOK = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook), Some(inst.into()), 0) }.unwrap_or_default();
    let ev: HWINEVENTHOOK = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(win_event_cb),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };

    // The live wallpaper is started by the shell otherwise.
    let dir = aether_core::ini::install_dir();
    let wall = dir.join("aetherwall.exe");
    if aether_core::ini::IniStore::new().get("livewall", "on").as_deref() == Some("1") && wall.is_file() {
        aether_core::proc::run(None, &wall, &aether_core::proc::PLAIN);
    }

    // Keep GitHub update checks & first-run onboarding working in Apps-only mode without linking `aether_settings`.
    let settings_exe = dir.join("aethersettings.exe");
    if settings_exe.is_file() {
        let _ = aether_core::start::Command::new(&settings_exe)
            .arg("--bg-auto-update")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let _ = aether_core::start::Command::new(&settings_exe)
            .arg("--bg-setup-if-new")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    trim_working_set_light();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if !ev.0.is_null() {
        let _ = unsafe { UnhookWinEvent(ev) };
    }
    if !kb.0.is_null() {
        let _ = unsafe { UnhookWindowsHookEx(kb) };
    }
    MSG_HWND.store(0, Ordering::SeqCst);
    if let Some(m) = mtx {
        let _ = unsafe { CloseHandle(m) };
    }
    0
}

// ---- Optional UAC-confirmed Task Manager replacement (`Ctrl+Shift+Esc` via IFEO) ----

fn current_taskmgr_ifeo_debugger() -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
    };
    let k = to_wide_z(IFEO_KEY);
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, pcw(&k), Some(0), KEY_READ | KEY_WOW64_64KEY, &mut hk) } != ERROR_SUCCESS {
        return None;
    }
    let val = to_wide_z("Debugger");
    let mut buf = [0u16; 520];
    let mut cb = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(hk, PCWSTR::null(), pcw(&val), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut cb))
    } == ERROR_SUCCESS;
    let _ = unsafe { RegCloseKey(hk) };
    if !ok {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..(cb as usize / 2).saturating_sub(1)]))
}

/// True when `HKLM\...\Image File Execution Options\taskmgr.exe\Debugger` points to `aethertaskmgr.exe`.
pub fn taskmgr_ifeo_enabled() -> bool {
    current_taskmgr_ifeo_debugger().is_some_and(|s| s.to_ascii_lowercase().contains("aethertaskmgr.exe"))
}

/// Ask the user first with a plain explanation, then request Windows UAC to enable/disable `Ctrl+Shift+Esc` redirection.
pub fn toggle_taskmgr_ifeo_with_uac(owner: HWND, dir: &Path) -> String {
    let currently_on = taskmgr_ifeo_enabled();
    let msg = if currently_on {
        "Restore Windows Task Manager for Ctrl+Shift+Esc?\n\nWindows will ask for administrator permission to remove the Task Manager redirect."
    } else {
        "Open AetherRS Task Manager when pressing Ctrl+Shift+Esc?\n\nWindows only allows replacing Task Manager through an administrator setting (Image File Execution Options). Windows will ask for administrator permission now, and you can undo this at any time."
    };
    let msg_w = to_wide_z(&crate::lang::tr(msg));
    let title_w = to_wide_z("AetherRS");
    let yes = unsafe {
        MessageBoxW(
            (!owner.0.is_null()).then_some(owner),
            pcw(&msg_w),
            pcw(&title_w),
            MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2,
        )
    } == IDYES;
    if !yes {
        return "Cancelled — Task Manager setting unchanged".into();
    }
    let exe = dir.join("aether.exe");
    if !exe.is_file() {
        return "aether.exe not found in install folder".into();
    }
    let args = if currently_on {
        "taskmgr-ifeo disable".to_string()
    } else {
        let tm = dir.join("aethertaskmgr.exe");
        format!("taskmgr-ifeo enable \"{}\"", tm.display())
    };
    let verb = to_wide_z("runas");
    let exe_w = to_wide_z(&exe.to_string_lossy());
    let arg_w = to_wide_z(&args);
    let r = unsafe { ShellExecuteW(Some(owner), pcw(&verb), pcw(&exe_w), pcw(&arg_w), PCWSTR::null(), SW_HIDE) };
    if r.0 as usize <= 32 {
        return "Administrator permission was cancelled".into();
    }
    if currently_on {
        "Restoring Windows Task Manager for Ctrl+Shift+Esc".into()
    } else {
        "Setting AetherRS Task Manager for Ctrl+Shift+Esc".into()
    }
}

/// Ctrl+Shift+Esc opens the Task Manager of Windows again. Has to come before `aethertaskmgr.exe` goes: Windows would
/// look for it, and no Task Manager could be opened at all. false = it is still redirected, because the administrator
/// permission was refused.
pub fn give_back_taskmgr(dir: &Path) -> bool {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    if !taskmgr_ifeo_enabled() {
        return true;
    }
    let exe = to_wide_z(&dir.join("aether.exe").to_string_lossy());
    let mut i = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: pcw(&exe),
        lpParameters: w!("taskmgr-ifeo disable"),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: a complete structure whose texts live for the call; the process handle is closed here.
    unsafe {
        if ShellExecuteExW(&mut i).is_ok() && !i.hProcess.is_invalid() {
            windows::Win32::System::Threading::WaitForSingleObject(i.hProcess, 30_000);
            let _ = CloseHandle(i.hProcess);
        }
    }
    !taskmgr_ifeo_enabled()
}

/// Elevated worker invoked via UAC: `aether.exe taskmgr-ifeo enable "<path>"` or `disable`.
pub fn run_taskmgr_ifeo_admin(args: &[String]) -> i32 {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
        KEY_SET_VALUE, KEY_WOW64_64KEY, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    let key_w = to_wide_z(IFEO_KEY);
    let val_w = to_wide_z("Debugger");
    match args.first().map(String::as_str) {
        Some("enable") => {
            let Some(path) = args
                .get(1)
                .map(Path::new)
                .filter(|p| p.is_file() && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("aethertaskmgr.exe")))
            else {
                return 2;
            };
            // Never overwrite a third-party Task Manager debugger (e.g. Process Explorer).
            if let Some(cur) = current_taskmgr_ifeo_debugger() {
                if !cur.trim().is_empty() && !cur.to_ascii_lowercase().contains("aethertaskmgr.exe") {
                    return 3;
                }
            }
            let cmd = format!("\"{}\"", path.display());
            let cmd_w = to_wide_z(&cmd);
            let mut hk = HKEY::default();
            let rc = unsafe {
                RegCreateKeyExW(
                    HKEY_LOCAL_MACHINE,
                    pcw(&key_w),
                    Some(0),
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE | KEY_WOW64_64KEY,
                    None,
                    &mut hk,
                    None,
                )
            };
            if rc != ERROR_SUCCESS {
                return 1;
            }
            // SAFETY: the same memory, seen as bytes.
            let bytes = unsafe { std::slice::from_raw_parts(cmd_w.as_ptr() as *const u8, cmd_w.len() * 2) };
            let ok = unsafe { RegSetValueExW(hk, pcw(&val_w), Some(0), REG_SZ, Some(bytes)) } == ERROR_SUCCESS;
            let _ = unsafe { RegCloseKey(hk) };
            i32::from(!ok)
        }
        Some("disable") => {
            // Only remove the Debugger value when it belongs to AetherRS; leave third-party tools untouched.
            if !taskmgr_ifeo_enabled() {
                return 0;
            }
            let mut hk = HKEY::default();
            let rc = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, pcw(&key_w), Some(0), KEY_SET_VALUE | KEY_WOW64_64KEY, &mut hk) };
            if rc != ERROR_SUCCESS {
                return 0;
            }
            let _ = unsafe { RegDeleteValueW(hk, pcw(&val_w)) };
            let _ = unsafe { RegCloseKey(hk) };
            0
        }
        _ => 2,
    }
}
