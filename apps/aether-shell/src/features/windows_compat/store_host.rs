//! Seamless host for the real Windows apps (UWP) in full shell mode.
//!
//! Pure UWP apps (Settings, Camera, Calculator, Clock, Media Player, Windows Security, ...) only show while
//! explorer.exe is the shell: the immersive shell that activates them lives only inside the shell Explorer.
//! The old way restarted AetherRS in regular mode on top of a temporary Explorer (aetherboot `TempExplorer`).
//! This host keeps AetherRS running in shell mode and lends only the shell-window slot to a hidden Explorer
//! while such an app is open:
//!
//! 1. Releasing: the AetherRS desktop moves to an interim window (same look, not the shell window). Once that
//!    window shows the wallpaper, the old shell window is destroyed and explorer.exe starts. Its taskbar starts
//!    auto-hidden and is hidden as soon as it appears (`shell/window_events.rs`); its desktop stays below ours.
//!    Before it starts, AetherRS frees the taskman slot and closes its own "Shell_TrayWnd" (both would stop
//!    Explorer's immersive shell from finishing app activation or finding its taskbar). AetherRS hotkeys, the
//!    keyboard hook, and the dock keep working; the tray keeps its icons, and changes reach it after Explorer leaves.
//! 2. Starting -> Ready: Explorer holds the shell window and its immersive shell answers; queued apps open.
//! 3. Ready -> Stopping: no UWP window for 30 s (60 s when none ever appeared). Explorer is asked to exit with
//!    the same message as "Exit Explorer" (Ctrl+Shift+right-click on the taskbar).
//! 4. Retaking: a new "Progman" desktop becomes the shell window again, Explorer's taskbar settings are restored,
//!    and apps re-register their tray icons with AetherRS.
//!
//! `[shell] uwphost=0` turns the host off (old restart flow through aetherboot).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_OPTION_VOLATILE, RegCloseKey, RegCreateKeyExW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::{GetTickCount64, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{
    CreateProcessW, GetCurrentProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, EnumWindows, FindWindowExW, GetClassNameW, GetShellWindow, GetWindowThreadProcessId, IsWindowVisible,
    KillTimer, PostMessageW, SetTimer, WM_CLOSE, WM_USER,
};
use windows::core::{GUID, IUnknown, PCWSTR, PWSTR};
use aether_shell_rt::ids::{T_TRAYSYNC, WM_W12_UWPHOST};
use aether_shell_rt::prefs::{ini_delete, ini_int, ini_write};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK, ORIG_AUTO_HIDE, QUITTING, SHELL_MODE, set_explorer_up};
use aether_shell_rt::win::{MSG, set_timer, trim_soon};
use aether_shell_rt::window_identity::is_our_window;

/// CLSID_ImmersiveShell: registered at run time only by the shell Explorer (no registry entry).
pub const CLSID_IMMERSIVE_SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
/// Explorer's own "exit" message to Shell_TrayWnd (also used by aetherboot `MSG_SWITCH`).
const MSG_EXIT_EXPLORER: u32 = WM_USER + 436;

const TIMER_ID: usize = 0x5548;
const TICK_MS: u32 = 500;
/// Monitor interval for open UWP windows while Ready.
const SCAN_MS: u64 = 2_000;
/// Stop after this long without a UWP window, once one was seen.
const IDLE_STOP_MS: u64 = 30_000;
/// Stop when no UWP window ever appeared within this time.
const UNSEEN_STOP_MS: u64 = 60_000;
/// Longest wait for the new desktop window's wallpaper before swapping anyway.
const PAINT_WAIT_MS: u64 = 1_500;
/// Longest wait for Explorer to hold the shell window and answer as the immersive shell.
const READY_TIMEOUT_MS: u64 = 30_000;
/// Longest wait for Explorer to exit after the exit message.
const EXIT_WAIT_MS: u64 = 15_000;
/// Longest time SetShellWindow is retried after Explorer left.
const SHELL_RETRY_MS: u64 = 20_000;

/// A dialog that was asked for but not recognised keeps Explorer this long: typing a password takes time.
const DIALOG_WAIT_MS: u64 = 5 * 60_000;

const EV_REQUEST: usize = 1;
const EV_READY: usize = 2;
const EV_FAILED: usize = 3;
const EV_LAUNCH_FAILED: usize = 4;
const EV_RESCUE: usize = 5;

/// Explorer's taskbar settings (byte 8 bit 0 = auto-hide).
const TASKBAR_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StuckRects3";
/// Copy of `TASKBAR_KEY\Settings` from before the host changed it, in `HKCU\Software\AetherRS`.
const SAVED_TASKBAR: &str = "UwpHostTaskbar";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Off,
    Releasing,
    Starting,
    Ready,
    Stopping,
    Retaking,
}

#[derive(Clone, Copy)]
struct Host {
    st: St,
    /// Tick when the current state began.
    since: u64,
    /// Previous desktop window, destroyed once the new one shows its wallpaper.
    old_desk: HWND,
    /// Explorer process (SYNCHRONIZE | TERMINATE | QUERY): the one started, then the one holding the shell.
    proc: HANDLE,
    pid: u32,
    ready_at: u64,
    last_uwp: u64,
    seen: bool,
    last_scan: u64,
    /// Tick since SetShellWindow is still pending for the AetherRS desktop (0 = done).
    shell_pending: u64,
    /// ORIG_AUTO_HIDE was set by the host (reset when the host stops).
    orig_ours: bool,
}

const HOST0: Host = Host {
    st: St::Off,
    since: 0,
    old_desk: HWND(std::ptr::null_mut()),
    proc: HANDLE(std::ptr::null_mut()),
    pid: 0,
    ready_at: 0,
    last_uwp: 0,
    seen: false,
    last_scan: 0,
    shell_pending: 0,
    orig_ours: false,
};

static HOST: SyncCell<Cell<Host>> = SyncCell::new(Cell::new(HOST0));
/// Launch jobs waiting for Explorer (filled from launcher threads, drained on the UI thread).
static QUEUE: Mutex<Vec<crate::shell::open::packaged::HkLaunchJob>> = Mutex::new(Vec::new());
/// Launches running on host threads.
static IN_FLIGHT: AtomicU32 = AtomicU32::new(0);
/// The state above for other threads (immersive.rs).
static IS_READY: AtomicBool = AtomicBool::new(false);
static IS_OFF: AtomicBool = AtomicBool::new(true);
/// Tick until which Explorer stays for a Windows dialog that has not been seen yet; 0 = no dialog asked for.
static DIALOG_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_HAD_WINDOW: AtomicBool = AtomicBool::new(true);
/// Tick until which folder windows of a replacement Explorer are closed.
static CLEAN_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Explorer is being started, stopped or cleaned up: folder windows it opens by itself are not wanted.
pub fn explorer_in_transit() -> bool {
    let h = HOST.get();
    let fresh = h.st == St::Ready && now().saturating_sub(h.ready_at) < 5_000;
    fresh || !matches!(h.st, St::Off | St::Ready) || now() < CLEAN_UNTIL.load(Ordering::Relaxed)
}

fn now() -> u64 {
    // SAFETY: no parameters.
    unsafe { GetTickCount64() }
}

fn host() -> Host {
    HOST.get()
}

fn set_host(h: Host) {
    // Nothing waits for Explorer to go while the desktop is still being taken back.
    IS_READY.store(h.st == St::Ready, Ordering::Release);
    IS_OFF.store(h.st == St::Off && h.shell_pending == 0, Ordering::Release);
    HOST.set(h);
}

fn set_state(st: St) {
    let mut h = host();
    h.st = st;
    h.since = now();
    set_host(h);
}

fn post(ev: usize, lp: isize) -> bool {
    // SAFETY: plain values; the receiver owns any boxed pointer in lp only when PostMessageW succeeds.
    unsafe { PostMessageW(Some(MSG.get()), WM_W12_UWPHOST, WPARAM(ev), LPARAM(lp)) }.is_ok()
}

fn take_queue() -> Vec<crate::shell::open::packaged::HkLaunchJob> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

fn queue_empty() -> bool {
    QUEUE.lock().map_or(true, |q| q.is_empty())
}

unsafe extern "system" fn host_tick(_h: HWND, _m: u32, _id: usize, _t: u32) {
    tick();
}

fn start_timer() {
    // SAFETY: timer on our message window with a callback; replaced when already running.
    unsafe { SetTimer(Some(MSG.get()), TIMER_ID, TICK_MS, Some(host_tick)) };
}

fn stop_timer() {
    // SAFETY: KillTimer on our own message window.
    let _ = unsafe { KillTimer(Some(MSG.get()), TIMER_ID) };
}

// ---------------------------------------------------------------- public entry points

/// Queue a packaged app launch for the host (any thread). The UI thread starts the host when needed.
pub(crate) fn submit(job: crate::shell::open::packaged::HkLaunchJob) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(job);
    post(EV_REQUEST, 0);
}

/// Start the hidden Explorer without an app of our own to open (any thread).
pub fn rescue() {
    post(EV_RESCUE, 0);
}

/// Explorer is there and answers. Any thread.
pub fn ready() -> bool {
    IS_READY.load(Ordering::Acquire)
}

/// No Explorer, and AetherRS holds the desktop: a new session can begin. Any thread.
pub fn off() -> bool {
    IS_OFF.load(Ordering::Acquire)
}

/// A Windows dialog (sign-in, pairing, sharing) is about to open: Explorer stays until it is closed. Any thread.
pub fn expect_dialog() {
    DIALOG_UNTIL.store(now() + DIALOG_WAIT_MS, Ordering::Release);
}

/// Did the last hosting session show an app window? Any thread.
pub fn last_had_window() -> bool {
    LAST_HAD_WINDOW.load(Ordering::Relaxed)
}

static LAUNCH_FAIL_QUEUE: aether_core::sync::MsgQueue<String> = aether_core::sync::MsgQueue::new();

/// WM_W12_UWPHOST receiver (UI thread).
pub fn on_message(wp: WPARAM, lp: LPARAM) {
    match wp.0 {
        EV_REQUEST => on_request(),
        // An app opened by another program waits for Explorer (store_watch.rs): nothing to launch, only to be there.
        EV_RESCUE => {
            if SHELL_MODE.get() && !QUITTING.get() && ini_int("shell", "uwphost", 1) != 0 && host().st == St::Off {
                begin();
            }
        }
        EV_READY => on_ready(lp.0 as u32),
        EV_FAILED => on_start_failed(),
        EV_LAUNCH_FAILED => {
            for target in LAUNCH_FAIL_QUEUE.drain() {
                aether_shell_core::takeover::to_windows::offer(&target, &crate::shell::open::explorer::hk_target_name(&target), 0);
            }
        }
        _ => {}
    }
}

/// The new desktop window shows its wallpaper (`desktop::window::desk_wall_apply`).
pub fn desk_painted() {
    match host().st {
        St::Releasing => release_and_start(),
        St::Retaking => finish_retake(),
        _ => {}
    }
}

/// Shell startup: a host session that did not finish (crash, deploy) left Explorer's taskbar auto-hidden.
pub fn recover() {
    if let Some(v) = reg::get_binary(reg::OUR_KEY, SAVED_TASKBAR) {
        reg::set_binary(TASKBAR_KEY, "Settings", &v);
        reg::delete_value(reg::OUR_KEY, SAVED_TASKBAR);
        log("UWP host: restored Explorer taskbar settings from an unfinished session");
    }
}

/// AetherRS exits (`shell_mode::stop`) while the host runs. Explorer may stay as the shell (AetherRS closed or
/// switched to regular Windows), so its taskbar comes back with the user's settings. On a deploy, aetherboot
/// closes Explorer next and it saves those same settings.
pub fn on_exit() {
    stop_timer();
    let h = host();
    match h.st {
        St::Starting | St::Ready | St::Stopping => {
            crate::features::explorer_bar::restore_native_taskbar();
            reg::delete_value(reg::OUR_KEY, SAVED_TASKBAR);
            log("UWP host: AetherRS exits while the hidden Explorer holds the shell; its taskbar is restored");
        }
        St::Releasing => restore_taskbar_settings(),
        St::Off | St::Retaking => {}
    }
    set_explorer_up(false);
    set_host(HOST0);
}

/// "Switch to regular Windows" while the host runs: Explorer is already the shell, so the taskbar only has
/// to come back. true = handled (the caller still closes AetherRS).
pub fn detach_to_windows() -> bool {
    if !matches!(host().st, St::Starting | St::Ready | St::Stopping) {
        return false;
    }
    stop_timer();
    crate::features::explorer_bar::restore_native_taskbar();
    reg::delete_value(reg::OUR_KEY, SAVED_TASKBAR);
    set_host(HOST0);
    set_explorer_up(false);
    log("UWP host: switching to regular Windows; the hidden Explorer becomes the visible shell");
    true
}

// ---------------------------------------------------------------- state machine

fn on_request() {
    if QUITTING.get() {
        take_queue();
        return;
    }
    if !SHELL_MODE.get() {
        // Regular mode: Explorer is already the shell.
        launch_queued();
        return;
    }
    if ini_int("shell", "uwphost", 1) == 0 {
        // Host turned off: the old restart flow (temporary Explorer through aetherboot) for the first app.
        if let Some(job) = take_queue().into_iter().next() {
            crate::shell::open::explorer::hk_temp_explorer(job.orig);
        }
        return;
    }
    match host().st {
        St::Off => begin(),
        St::Ready => launch_queued(),
        // Queued: launched once Explorer is ready, or after the host has stopped (finish_retake).
        _ => {}
    }
}

fn saved_taskbar_auto_hide() -> Option<bool> {
    reg::get_binary(reg::OUR_KEY, SAVED_TASKBAR).filter(|v| v.len() > 8).map(|v| (v[8] & 1) != 0)
}

/// Keep the user's Windows taskbar settings untouched (never mutate `StuckRects3` auto-hide).
fn prepare_taskbar_settings() {
    // No-op by design: native taskbar hiding stays purely in-memory via `hide_native_taskbar()`.
}

fn restore_taskbar_settings() {
    if let Some(v) = reg::get_binary(reg::OUR_KEY, SAVED_TASKBAR) {
        reg::set_binary(TASKBAR_KEY, "Settings", &v);
        reg::delete_value(reg::OUR_KEY, SAVED_TASKBAR);
    }
}

/// Explorer that becomes the first shell of a session runs the startup apps, Run keys, and the logon sound.
/// aetherboot already did that at sign-in, so the per-session "already done" flags are set (volatile keys,
/// gone at sign-out; Explorer sets the same flags itself).
fn mark_session_started() {
    let mut sid: u32 = 0;
    // SAFETY: sid is an output parameter.
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut sid) }.is_err() {
        return;
    }
    for flag in ["StartupHasBeenRun", "RunStuffHasBeenRun", "UserInitHasBeenRun", "LogonSoundHasBeenPlayed"] {
        let path = to_wide_z(&format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo\{sid}\{flag}"
        ));
        let mut key = HKEY::default();
        // SAFETY: path is NUL-terminated; key is closed below.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                pcw(&path),
                None,
                PCWSTR::null(),
                REG_OPTION_VOLATILE,
                KEY_READ,
                None,
                &mut key,
                None,
            )
        };
        if rc.is_ok() {
            // SAFETY: key was opened above.
            let _ = unsafe { RegCloseKey(key) };
        }
    }
}

fn begin() {
    prepare_taskbar_settings();
    let mut h = HOST0;
    if ORIG_AUTO_HIDE.get() < 0 {
        // hide_native_taskbar must remember the user's setting, not the auto-hide set above.
        let orig = saved_taskbar_auto_hide().unwrap_or(false);
        ORIG_AUTO_HIDE.set(orig as i32);
        ini_write("state", "OrigAutoHide", if orig { "1" } else { "0" });
        h.orig_ours = true;
    }
    mark_session_started();
    // A live wallpaper keeps the desktop on an interim window: bring it back to the shell window first, so
    // the window handed over below is the shell window.
    crate::features::wallpaper::host::wallapps_leave_live();
    let Some(old) = crate::features::desktop::window::desk_move_to_new(false) else {
        log("UWP host: could not create the interim desktop window; using the restart flow");
        fall_back(h);
        return;
    };
    set_explorer_up(true);
    drop_tray_host();
    super::immersive::withdraw(); // before Explorer starts: it registers the same class
    super::desktop::withdraw(); // Explorer adds its own desktop to the list of shell windows
    crate::features::desktop::window::release_taskman();
    h.st = St::Releasing;
    h.since = now();
    h.old_desk = old;
    set_host(h);
    start_timer();
    log("UWP host: starting a hidden Explorer for a Windows app");
}

/// Windows components find the taskbar with FindWindow("Shell_TrayWnd"), and AetherRS's topmost tray window
/// would be found before Explorer's. It is closed while Explorer hosts (tray icons go to Explorer meanwhile)
/// and created again in `after_explorer`, which also asks apps to re-register their icons with AetherRS.
fn drop_tray_host() {
    crate::features::tray::close_host();
}

/// Undo `begin` before Explorer started and hand the first queued app to the old restart flow.
fn fall_back(h: Host) {
    restore_taskbar_settings();
    if h.orig_ours {
        ORIG_AUTO_HIDE.set(-1);
        let _ = ini_delete("state", "OrigAutoHide");
    }
    set_explorer_up(false);
    set_host(HOST0);
    stop_timer();
    if let Some(job) = take_queue().into_iter().next() {
        crate::shell::open::explorer::hk_temp_explorer(job.orig);
    }
}

fn destroy_old_desk() {
    let mut h = host();
    let old = h.old_desk;
    h.old_desk = HWND::default();
    set_host(h);
    if !old.0.is_null() && old != DESK.get() {
        // SAFETY: old is our own desktop window.
        let _ = unsafe { DestroyWindow(old) };
    }
}

fn windows_dir() -> String {
    let mut buf = [0u16; 260];
    // SAFETY: buf lives for the call.
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf[..])) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// Process image name (file name only) of `pid`.
fn process_name(pid: u32) -> String {
    // SAFETY: the handle is closed below.
    let Ok(ph) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return String::new();
    };
    let mut buf = [0u16; 260];
    let mut n = buf.len() as u32;
    // SAFETY: buf and n live for the call.
    let ok = unsafe { QueryFullProcessImageNameW(ph, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut n) };
    // SAFETY: ph was opened above.
    let _ = unsafe { CloseHandle(ph) };
    if ok.is_err() {
        return String::new();
    }
    let p = String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]);
    p.rsplit('\\').next().unwrap_or("").to_string()
}

/// pid of the explorer.exe that holds the shell window, if any.
fn explorer_shell_pid() -> Option<u32> {
    // SAFETY: no parameters.
    let sw = unsafe { GetShellWindow() };
    if sw.0.is_null() || is_our_window(sw) {
        return None;
    }
    let mut pid: u32 = 0;
    // SAFETY: pid is an output parameter.
    unsafe { GetWindowThreadProcessId(sw, Some(&mut pid)) };
    (pid != 0 && process_name(pid).eq_ignore_ascii_case("explorer.exe")).then_some(pid)
}

/// Explorer process `pid` has created its taskbar (Shell_TrayWnd). Safe on any thread.
fn explorer_has_tray(pid: u32) -> bool {
    let cls = to_wide_z("Shell_TrayWnd");
    let mut after: Option<HWND> = None;
    for _ in 0..8 {
        // SAFETY: cls is NUL-terminated and lives for the call.
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
        if h.0.is_null() {
            return false;
        }
        after = Some(h);
        let mut owner: u32 = 0;
        // SAFETY: owner is an output parameter.
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        if owner == pid {
            return true;
        }
    }
    false
}

fn open_explorer(pid: u32) -> HANDLE {
    let access = PROCESS_ACCESS_RIGHTS(0x0010_0000 | PROCESS_TERMINATE.0 | PROCESS_QUERY_LIMITED_INFORMATION.0);
    // SAFETY: the handle is closed in close_proc.
    unsafe { OpenProcess(access, false, pid) }.unwrap_or_default()
}

fn close_proc(h: &mut Host) {
    if !h.proc.0.is_null() {
        // SAFETY: proc was opened by the host.
        let _ = unsafe { CloseHandle(h.proc) };
        h.proc = HANDLE::default();
    }
}

fn proc_exited(p: HANDLE) -> bool {
    // SAFETY: p is a SYNCHRONIZE handle (or null, which fails and counts as exited).
    p.0.is_null() || unsafe { WaitForSingleObject(p, 0) } == WAIT_OBJECT_0
}

fn release_and_start() {
    if host().st != St::Releasing {
        return;
    }
    destroy_old_desk();
    // SAFETY: no parameters.
    if !unsafe { GetShellWindow() }.0.is_null() {
        log("UWP host: another window still holds the shell window; using the restart flow");
        retake();
        if let Some(job) = take_queue().into_iter().next() {
            crate::shell::open::explorer::hk_temp_explorer(job.orig);
        }
        return;
    }
    let dir = windows_dir();
    let exe = format!("{dir}\\explorer.exe");
    let app_w = to_wide_z(&exe);
    let dir_w = to_wide_z(&dir);
    let mut cmd_w = to_wide_z(&format!("\"{exe}\""));
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: all buffers are NUL-terminated and live for the call; handles are closed below or in close_proc.
    let res = unsafe {
        CreateProcessW(
            pcw(&app_w),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false.into(),
            PROCESS_CREATION_FLAGS(0),
            None,
            pcw(&dir_w),
            &si,
            &mut pi,
        )
    };
    if res.is_err() {
        log("UWP host: explorer.exe failed to start");
        retake();
        on_failed_jobs();
        return;
    }
    // SAFETY: thread handle from CreateProcessW, not needed.
    let _ = unsafe { CloseHandle(pi.hThread) };
    // SAFETY: process handle from CreateProcessW; a handle with the rights we need replaces it.
    let _ = unsafe { CloseHandle(pi.hProcess) };
    let mut h = host();
    h.pid = pi.dwProcessId;
    h.proc = open_explorer(pi.dwProcessId);
    h.st = St::Starting;
    h.since = now();
    set_host(h);
    aether_core::background::aside("w12-uwphost-wait", wait_ready);
}

/// Waiter thread: Explorer holds the shell window and its immersive shell answers (or 30 s pass).
fn wait_ready() {
    // SAFETY: paired with CoUninitialize below, on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let t0 = now();
    let mut ready_pid = 0u32;
    let mut shell_seen_at = 0u64;
    while now().saturating_sub(t0) < READY_TIMEOUT_MS && !QUITTING.get() {
        if let Some(pid) = explorer_shell_pid() {
            if shell_seen_at == 0 {
                shell_seen_at = now();
            }
            // Not tray_wnd(): it caches in UI-thread state.
            let tray_ok = explorer_has_tray(pid);
            // SAFETY: constant CLSID; the object is released when it leaves scope.
            let immersive: windows::core::Result<IUnknown> =
                unsafe { CoCreateInstance(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER) };
            if tray_ok && immersive.is_ok() {
                ready_pid = pid;
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    // SAFETY: pairs with CoInitializeEx above.
    unsafe { CoUninitialize() };
    if ready_pid == 0 && shell_seen_at != 0 {
        // Explorer holds the shell but the immersive shell never answered: try the launch anyway.
        ready_pid = explorer_shell_pid().unwrap_or(0);
    }
    if ready_pid != 0 {
        // A short pause: the immersive shell answers slightly before app activation is ready.
        std::thread::sleep(std::time::Duration::from_millis(700));
        post(EV_READY, ready_pid as isize);
    } else {
        post(EV_FAILED, 0);
    }
}

fn on_ready(pid: u32) {
    let mut h = host();
    if h.st != St::Starting {
        return;
    }
    if pid != h.pid {
        // Another explorer.exe took the shell (ours handed over to it): follow the one that holds it.
        close_proc(&mut h);
        h.pid = pid;
        h.proc = open_explorer(pid);
    }
    h.st = St::Ready;
    h.since = now();
    h.ready_at = now();
    h.last_uwp = now();
    h.seen = false;
    h.last_scan = 0;
    set_host(h);
    // Explorer's taskbar is hidden on its TaskbarCreated broadcast and on every show (win_event_proc);
    // repeated here in case the broadcast arrived before Explorer finished.
    crate::features::explorer_bar::hide_native_taskbar();
    // Explorer now owns the work area: register the AetherRS bar with it so maximized apps leave it free.
    // Not left to the TaskbarCreated handler, which skips the broadcast when the tray's check has already cached
    // Explorer's new taskbar.
    crate::shell::hooks::explorer_changed(true);
    close_cabinet_windows(pid);
    log(&format!("UWP host: Explorer (pid {pid}) is ready as the hidden shell"));
    launch_queued();
}

fn on_start_failed() {
    if host().st != St::Starting {
        return;
    }
    log("UWP host: Explorer did not become the shell within 30 s");
    let mut h = host();
    if !h.proc.0.is_null() && !proc_exited(h.proc) {
        // A non-shell Explorer would only open a File Explorer window: end it.
        close_cabinet_windows(h.pid);
        // SAFETY: proc has PROCESS_TERMINATE.
        let _ = unsafe { TerminateProcess(h.proc, 1) };
    }
    close_proc(&mut h);
    set_host(h);
    retake();
    on_failed_jobs();
}

/// Jobs that could not be launched because Explorer did not start: tell the user.
fn on_failed_jobs() {
    for job in take_queue() {
        aether_shell_core::takeover::to_windows::offer(&job.orig, &crate::shell::open::explorer::hk_target_name(&job.orig), 0);
    }
}

fn launch_queued() {
    for job in take_queue() {
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        let spawned = aether_core::background::aside("w12-uwphost-launch", move || launch_thread(job));
        if !spawned {
            IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Launch one app through the hidden Explorer, retrying while app activation warms up.
fn launch_thread(job: crate::shell::open::packaged::HkLaunchJob) {
    let mut ok = false;
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        if crate::shell::open::packaged::hk_launch_job(&job) {
            ok = true;
            break;
        }
    }
    let settings = job.aumid.eq_ignore_ascii_case(crate::shell::open::packaged::HK_SETTINGS_AUMID);
    if ok && settings && !window_within(7_000) {
        // Windows gave the order to an old Settings process that still waits for an Explorer of before: it never shows
        // anything. A new one does. Settings keeps nothing that could be lost.
        log("UWP host: Settings shows no window; its old process is ended and it is opened again");
        end_processes("SystemSettings.exe");
        std::thread::sleep(std::time::Duration::from_millis(500));
        ok = crate::shell::open::packaged::hk_launch_job(&job);
    }
    if !ok {
        log(&format!("UWP host: activation failed for {}", job.aumid));
        let _ = LAUNCH_FAIL_QUEUE.post(MSG.get(), WM_W12_UWPHOST, EV_LAUNCH_FAILED, job.orig.clone());
    }
    IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
}

/// Does an app window appear in this time?
fn window_within(ms: u64) -> bool {
    let t0 = now();
    while now().saturating_sub(t0) < ms && !QUITTING.get() {
        if uwp_windows_open() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

/// End every process with this file name in our own session.
fn end_processes(name: &str) {
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    let (mut list, mut used, mut mine) = (vec![0u32; 4096], 0u32, 0u32);
    // SAFETY: the list has the stated size; handles are closed again.
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut mine);
        if EnumProcesses(list.as_mut_ptr(), (list.len() * 4) as u32, &mut used).is_err() {
            return;
        }
        for &pid in list.iter().take(used as usize / 4) {
            let mut s = 0u32;
            if ProcessIdToSessionId(pid, &mut s).is_err() || s != mine || !process_name(pid).eq_ignore_ascii_case(name) {
                continue;
            }
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(h, 0);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// Xbox Game Bar lies over the screen without the frame other apps have. It needs Explorer as long as it is open.
fn game_bar_open() -> bool {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        // SAFETY: h comes from EnumWindows; lp points at the caller's bool.
        unsafe {
            if !IsWindowVisible(h).as_bool() {
                return true.into();
            }
            let mut cloaked = 0u32;
            let r = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), std::mem::size_of::<u32>() as u32);
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if (r.is_err() || cloaked == 0) && process_name(pid).eq_ignore_ascii_case("GameBar.exe") {
                *(lp.0 as *mut bool) = true;
                return false.into();
            }
        }
        true.into()
    }
    let mut open = false;
    // SAFETY: `open` lives until EnumWindows returns.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut open as *mut bool as isize)) };
    open
}

/// A visible app of Windows: one with a frame, or Game Bar.
fn uwp_windows_open() -> bool {
    uwp_frames_open() || game_bar_open()
}

/// A visible, non-cloaked UWP app frame (ApplicationFrameWindow). Minimized apps count; closed or suspended
/// apps do not.
fn uwp_frames_open() -> bool {
    let cls = to_wide_z("ApplicationFrameWindow");
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: cls is NUL-terminated and lives for the call.
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
        if h.0.is_null() {
            return false;
        }
        after = Some(h);
        // SAFETY: h is a window handle from FindWindowExW.
        if !unsafe { IsWindowVisible(h) }.as_bool() {
            continue;
        }
        let mut cloaked: u32 = 0;
        // SAFETY: cloaked lives for the call; the size matches.
        let r = unsafe {
            DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if r.is_ok() && cloaked != 0 {
            continue;
        }
        return true;
    }
    false
}

/// Window classes of Windows' own dialogs: sign-in and pairing, the password prompt, and dialogs over an app.
pub fn is_dialog_class(class: &str) -> bool {
    matches!(class, "Windows.UI.Core.CoreWindow" | "Credential Dialog Xaml Host" | "Shell_Dialog" | "Shell_SystemDialog")
}

/// A visible Windows dialog. Only asked while a session was started for one.
fn dialog_open() -> bool {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let mut name = [0u16; 64];
        // SAFETY: h comes from EnumWindows; the buffers live for the calls; lp points at the caller's bool.
        unsafe {
            if !IsWindowVisible(h).as_bool() {
                return true.into();
            }
            let n = GetClassNameW(h, &mut name).max(0) as usize;
            if !is_dialog_class(&String::from_utf16_lossy(&name[..n])) {
                return true.into();
            }
            let mut cloaked: u32 = 0;
            let r = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut std::ffi::c_void, 4);
            if r.is_ok() && cloaked != 0 {
                return true.into();
            }
            *(lp.0 as *mut bool) = true;
        }
        false.into()
    }
    let mut found = false;
    // SAFETY: found outlives the call. The error only says that the search was stopped early.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut bool as isize)) };
    found
}

/// Close File Explorer windows (CabinetWClass) of Explorer process `pid` (restored folder windows, or the
/// window a non-shell Explorer opens). Our own File Explorer uses a different class.
fn close_cabinet_windows(pid: u32) {
    let cls = to_wide_z("CabinetWClass");
    let mut after: Option<HWND> = None;
    for _ in 0..32 {
        // SAFETY: cls is NUL-terminated and lives for the call.
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
        if h.0.is_null() {
            break;
        }
        after = Some(h);
        let mut owner: u32 = 0;
        // SAFETY: owner is an output parameter.
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        if owner == pid && !aether_shell_core::takeover::explorer_takeover::handling(h) {
            // SAFETY: WM_CLOSE without pointer parameters.
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn tick() {
    let h = host();
    let t = now();
    match h.st {
        St::Releasing => {
            if t.saturating_sub(h.since) >= PAINT_WAIT_MS {
                release_and_start();
            }
        }
        St::Starting => {
            // Folder windows Explorer restores at its first start are not wanted.
            close_cabinet_windows(h.pid);
        }
        St::Ready => ready_tick(h, t),
        St::Stopping => {
            aether_shell_core::takeover::uwp_cleanup::sweep_bare_uwp_splash_frames();
            let exited = proc_exited(h.proc);
            if exited || explorer_shell_pid().is_none() {
                // The desktop is free as soon as Explorer's shell window is gone, even while the process
                // is still shutting down.
                if !exited {
                    spawn_linger_cleanup(h.pid);
                }
                retake();
            } else if t.saturating_sub(h.since) >= EXIT_WAIT_MS {
                log("UWP host: Explorer did not exit within 15 s; ending it");
                // SAFETY: proc has PROCESS_TERMINATE.
                let _ = unsafe { TerminateProcess(h.proc, 1) };
                retake();
                spawn_replacement_cleanup();
            }
        }
        St::Retaking => {
            if t.saturating_sub(h.since) >= PAINT_WAIT_MS {
                finish_retake();
            }
        }
        St::Off => {}
    }
    shell_pending_tick();
    let h = host();
    if h.st == St::Off && h.shell_pending == 0 {
        stop_timer();
    }
}

fn ready_tick(mut h: Host, t: u64) {
    match explorer_shell_pid() {
        Some(pid) if pid == h.pid => {}
        Some(pid) => {
            // Explorer crashed and Windows started a new one, which took the shell: keep hosting with it.
            close_proc(&mut h);
            h.pid = pid;
            h.proc = open_explorer(pid);
            set_host(h);
            log(&format!("UWP host: a new Explorer (pid {pid}) holds the shell; hosting continues with it"));
            return;
        }
        None => {
            // A crashed Explorer may be restarted by Windows within a few seconds; take the desktop back first.
            log("UWP host: Explorer left the shell on its own; AetherRS takes the desktop back");
            retake();
            return;
        }
    }
    if t.saturating_sub(h.last_scan) < SCAN_MS {
        return;
    }
    h.last_scan = t;
    let dialog = DIALOG_UNTIL.load(Ordering::Acquire);
    if uwp_windows_open() || (dialog != 0 && dialog_open()) {
        h.seen = true;
        h.last_uwp = t;
    }
    set_host(h);
    let busy = IN_FLIGHT.load(Ordering::SeqCst) != 0 || !queue_empty();
    if busy {
        return;
    }
    if !h.seen && t < dialog {
        return;
    }
    let idle = if h.seen {
        t.saturating_sub(h.last_uwp) >= IDLE_STOP_MS
    } else {
        t.saturating_sub(h.ready_at) >= UNSEEN_STOP_MS
    };
    if idle {
        stop();
    }
}

fn stop() {
    let tray = crate::features::explorer_bar::tray_wnd();
    LAST_HAD_WINDOW.store(host().seen, Ordering::Relaxed);
    DIALOG_UNTIL.store(0, Ordering::Release);
    log("UWP host: no Windows app open; asking the hidden Explorer to exit");
    set_state(St::Stopping);
    // Dismiss any cloaked/prelaunched UWP splash frames before Explorer drops DWM_CLOAKED_SHELL.
    aether_shell_core::takeover::uwp_cleanup::dismiss_cloaked_uwp_before_explorer_exit();
    if tray.0.is_null() {
        let h = host();
        // SAFETY: proc has PROCESS_TERMINATE.
        let _ = unsafe { TerminateProcess(h.proc, 1) };
        retake();
        return;
    }
    // Explorer ignores its exit message while its taskbar is disabled (hide_windows_bar); it stays hidden.
    // SAFETY: tray is Explorer's taskbar window; the exit message has no pointer parameters.
    unsafe {
        let _ = EnableWindow(tray, true);
        let _ = PostMessageW(Some(tray), MSG_EXIT_EXPLORER, WPARAM(0), LPARAM(0));
    }
}

/// Explorer is gone (or never started): the AetherRS desktop becomes the shell window again.
fn retake() {
    let mut h = host();
    close_proc(&mut h);
    let old_interim = DESK.get();
    h.st = St::Retaking;
    h.since = now();
    h.pid = 0;
    set_host(h);
    // The interim window stays until the new "Progman" window shows its wallpaper.
    match crate::features::desktop::window::desk_move_to_new(true) {
        Some(old) => {
            let mut h = host();
            h.old_desk = old;
            set_host(h);
        }
        None => {
            log("UWP host: could not create the desktop window; the interim window stays");
            let _ = old_interim;
        }
    }
    let mut h = host();
    h.shell_pending = now();
    set_host(h);
    shell_pending_tick();
    after_explorer();
    start_timer();
}

/// The desktop could not become the shell window when AetherRS started: tried again until the other one is gone.
pub fn claim_shell_window_later() {
    let mut h = host();
    h.shell_pending = now();
    set_host(h);
    start_timer();
}

/// SetShellWindow succeeds only after Explorer's desktop is gone: retried every tick for up to 20 s.
fn shell_pending_tick() {
    let mut h = host();
    if h.shell_pending == 0 {
        return;
    }
    let desk = DESK.get();
    if crate::features::desktop::window::desk_make_shell(desk) {
        h.shell_pending = 0;
        set_host(h);
        crate::features::desktop::minimized::arrange_hide_minimized();
        super::desktop::publish(desk);
        if aether_shell_rt::prefs::ini_int("shell", "uwphost", 1) != 0 {
            super::immersive::publish();
        }
        log("UWP host: AetherRS desktop is the shell window again");
        return;
    }
    if now().saturating_sub(h.shell_pending) >= SHELL_RETRY_MS {
        h.shell_pending = 0;
        set_host(h);
        log("UWP host: SetShellWindow kept failing; the desktop is not the shell window");
    }
}

/// Undo the Explorer-side changes once it has left.
fn after_explorer() {
    set_explorer_up(false);
    crate::features::explorer_bar::forget();
    restore_taskbar_settings();
    if host().orig_ours {
        ORIG_AUTO_HIDE.set(-1);
        let _ = ini_delete("state", "OrigAutoHide");
    }
    crate::shell::hooks::explorer_changed(false);
    if crate::features::explorer_bar::our_host().0.is_null() && !QUITTING.get() {
        // Also sets T_TRAYSYNC.
        crate::features::tray::create_host();
    }
    super::taskbar_api::buttons_forget_told();
    // Apps re-register their tray icons with the AetherRS tray (Explorer's tray is gone).
    set_timer(T_TRAYSYNC, 400);
}

fn finish_retake() {
    if host().st != St::Retaking {
        return;
    }
    destroy_old_desk();
    let mut h = host();
    let pending = h.shell_pending;
    let orig_ours = h.orig_ours;
    h = HOST0;
    h.shell_pending = pending;
    h.orig_ours = orig_ours;
    set_host(h);
    log("UWP host: back to the full AetherRS shell");
    // Background settings may have changed in Windows Settings while Explorer was up.
    crate::features::wallpaper::slideshow::slideshow_after_explorer();
    trim_soon();
    if !queue_empty() {
        // An app was requested while Explorer was leaving: start again.
        begin();
    }
}

/// Windows may start a replacement Explorer after one was ended. It cannot become the shell (AetherRS holds
/// the desktop) and only opens a File Explorer window, so those windows are closed for 40 s; the replacement
/// then exits by itself.
fn spawn_replacement_cleanup() {
    CLEAN_UNTIL.store(now() + 41_000, Ordering::Relaxed);
    aether_core::background::aside("w12-uwphost-clean", || {
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            close_foreign_cabinets();
        }
    });
}

/// Explorer released the desktop but its process is still alive: end it after 20 s unless it exits (or holds
/// the shell again), like aetherboot's explorer_cleanup.
fn spawn_linger_cleanup(pid: u32) {
    aether_core::background::aside("w12-uwphost-linger", move || {
        let p = open_explorer(pid);
        if p.0.is_null() {
            return;
        }
        // SAFETY: p is a SYNCHRONIZE handle opened above.
        let exited = unsafe { WaitForSingleObject(p, 20_000) } == WAIT_OBJECT_0;
        if !exited && explorer_shell_pid() != Some(pid) {
            // SAFETY: p has PROCESS_TERMINATE.
            let ok = unsafe { TerminateProcess(p, 1) }.is_ok();
            log(&format!("UWP host: Explorer (pid {pid}) did not exit after leaving the shell; ended: {ok}"));
            // SAFETY: p was opened above.
            let _ = unsafe { CloseHandle(p) };
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                close_foreign_cabinets();
            }
            return;
        }
        // SAFETY: p was opened above.
        let _ = unsafe { CloseHandle(p) };
    });
}

/// Close CabinetWClass windows that belong to an explorer.exe that is not the shell (after a forced stop).
fn close_foreign_cabinets() {
    if explorer_shell_pid().is_some() {
        return;
    }
    let cls = to_wide_z("CabinetWClass");
    let mut after: Option<HWND> = None;
    for _ in 0..32 {
        // SAFETY: cls is NUL-terminated and lives for the call.
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.unwrap_or_default();
        if h.0.is_null() {
            break;
        }
        after = Some(h);
        let mut owner: u32 = 0;
        // SAFETY: owner is an output parameter.
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        if process_name(owner).eq_ignore_ascii_case("explorer.exe") && !aether_shell_core::takeover::explorer_takeover::handling(h) {
            // SAFETY: WM_CLOSE without pointer parameters.
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}
