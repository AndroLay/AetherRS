//! Dialogs of Windows that end up where nobody finds them: they are moved to the middle of the screen, and a broken
//! "Open with" is replaced.

use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::SystemInformation::GetTickCount64;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{QUITTING, SHELL_MODE};
use aether_shell_rt::window_identity::is_our_window;

/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

static LAST_CENTERED_DLG: SyncCell<Cell<(HWND, u64)>> =
    SyncCell::new(Cell::new((HWND(std::ptr::null_mut()), 0)));

const OPENWITH_DUMMY_CLASS: &str = "Open With Dummy Window Class For Interim Dialog";
static LAST_OPENWITH_DUMMY: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static OW_BURST_TIMER: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static OW_BURST_TICKS: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));

/// Short burst timer (25 × 80ms = 2.0s) after OpenWith / picker appears, because Windows 11
/// WinUI3/XAML `OpenWith.exe` first shows at 0x0 or cloaked and resizes/repositions 50–400ms later.
unsafe extern "system" fn openwith_burst_proc(_h: HWND, _msg: u32, id: usize, _t: u32) {
    if QUITTING.get() {
        let _ = KillTimer(None, id);
        OW_BURST_TIMER.set(0);
        return;
    }
    sweep_stuck_system_dialogs();
    let rem = OW_BURST_TICKS.get().saturating_sub(1);
    OW_BURST_TICKS.set(rem);
    if rem == 0 {
        let _ = KillTimer(None, id);
        OW_BURST_TIMER.set(0);
    }
}

unsafe fn schedule_openwith_burst() {
    OW_BURST_TICKS.set(25);
    if OW_BURST_TIMER.get() == 0 {
        let id = SetTimer(None, 0, 80, Some(openwith_burst_proc));
        if id != 0 {
            OW_BURST_TIMER.set(id);
        }
    }
}

/// OpenWith.exe (Windows 11) first creates a minimized, zero-size "Pick an application" owner window
/// whose restore rect is (0,0,0,0) or (-32000,-32000). The real "Select an app / Browse Microsoft Store /
/// Just once" XAML dialog is centered on that owner, so it lands centered on (0,0) and only its
/// bottom-right slice shows at the top-left corner. Un-minimize and move the owner to the center of
/// the work area immediately, and start a short sweep burst to catch the XAML dialog after measure.
unsafe fn fix_openwith_owner(h: HWND) -> bool {
    if h.0.is_null() || crate::shell::other_windows::class_of(h) != OPENWITH_DUMMY_CLASS {
        return false;
    }
    schedule_openwith_burst();
    let mon = MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(mon, &mut mi).as_bool() {
        return true;
    }
    let work = mi.rcWork;
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(h, &mut wp).is_err() {
        return true;
    }
    let cx = work.left + (work.right - work.left) / 2;
    let cy = work.top + (work.bottom - work.top) / 2;
    let mut rc = RECT::default();
    let _ = GetWindowRect(h, &mut rc);
    let iconic = IsIconic(h).as_bool();
    let n = wp.rcNormalPosition;
    let already = !iconic
        && (n.left - cx).abs() <= 4
        && (n.top - cy).abs() <= 4
        && (rc.left - cx).abs() <= 4
        && (rc.top - cy).abs() <= 4;
    if !already {
        wp.rcNormalPosition = RECT { left: cx, top: cy, right: cx + 1, bottom: cy + 1 };
        wp.showCmd = SW_SHOWNOACTIVATE.0 as u32;
        // Async like the call below: the dialog's program may still be starting or be frozen.
        wp.flags |= windows::Win32::UI::WindowsAndMessaging::WPF_ASYNCWINDOWPLACEMENT;
        let _ = SetWindowPlacement(h, &wp);
        let _ = SetWindowPos(
            h,
            None,
            cx,
            cy,
            1,
            1,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        crate::log::log(&format!(
            "recenter: openwith owner norm=({},{},{},{}) rc=({},{}) -> ({cx},{cy}) iconic={iconic}",
            n.left, n.top, n.right, n.bottom, rc.left, rc.top
        ));
    }
    if LAST_OPENWITH_DUMMY.get() != h {
        LAST_OPENWITH_DUMMY.set(h);
        crate::shell::other_windows::activate_window(h);
    }
    true
}

fn is_openwith_title(h: HWND) -> bool {
    let mut buf = [0u16; 128];
    let n = unsafe { GetWindowTextW(h, &mut buf) }.max(0) as usize;
    if n == 0 {
        return false;
    }
    let t = from_wide(&buf[..n.min(buf.len())]).to_ascii_lowercase();
    t == "open with"
        || t == "pick an app"
        || t == "pick an application"
        || t.starts_with("how do you want to open")
        || t.starts_with("select an app")
        || t.starts_with("choose an app")
        || t.contains("microsoft store")
}

fn is_valid_openwith_target(s: &str) -> bool {
    let cleaned = s.trim().trim_matches('"');
    if cleaned.len() < 3 || cleaned.starts_with('-') || cleaned.starts_with('/') {
        return false;
    }
    let low = cleaned.to_ascii_lowercase();
    let leaf = std::path::Path::new(&low)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if matches!(
        leaf,
        "openwith.exe" | "pickerhost.exe" | "aetherfiles.exe" | "aethershell.exe" | "aetherboot.exe"
    ) {
        return false;
    }
    if std::path::Path::new(cleaned).is_file() {
        return true;
    }
    // Also accept protocol URIs (e.g. `roblox-player:...`) or drive-qualified paths to missing targets.
    (cleaned.len() >= 4 && cleaned.as_bytes()[1] == b':' && (cleaned.as_bytes()[2] == b'\\' || cleaned.as_bytes()[2] == b'/'))
        || (cleaned.contains(':') && !cleaned.contains(' ') && !low.starts_with("shell:"))
}

fn extract_openwith_target(cmdline: &str) -> Option<String> {
    // Parse quoted & unquoted tokens from `OpenWith.exe ... "<file_path>"` and pick the target path/URI.
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for ch in cmdline.chars() {
        match ch {
            '"' => in_q = !in_q,
            c if c.is_whitespace() && !in_q => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    for tok in tokens.iter().skip(1).rev() {
        let cleaned = tok.trim().trim_matches('"');
        if is_valid_openwith_target(cleaned) {
            return Some(cleaned.to_string());
        }
    }
    None
}

/// Universally intercept Windows 11's broken `OpenWith.exe` (which opens empty with dead Always/Once buttons
/// or a bare "Browse Microsoft Store" button when explorer.exe is replaced) and launch AetherRS's native
/// Open With dialog instead — even when Windows launches `OpenWith.exe -Embedding` with no file argument.
unsafe fn hijack_broken_openwith(h: HWND) -> bool {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == 0 {
        return false;
    }
    let target = process_cmdline(pid)
        .and_then(|cmd| extract_openwith_target(&cmd))
        .or_else(|| {
            crate::shell::open::recent_opened_file(8000).filter(|s| is_valid_openwith_target(s))
        });
    static LAST_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static LAST_TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = GetTickCount64();
    if LAST_PID.load(std::sync::atomic::Ordering::Relaxed) == pid
        && now.saturating_sub(LAST_TICK.load(std::sync::atomic::Ordering::Relaxed)) < 2500
    {
        return true;
    }
    LAST_PID.store(pid, std::sync::atomic::Ordering::Relaxed);
    LAST_TICK.store(now, std::sync::atomic::Ordering::Relaxed);

    // Terminate the broken OpenWith.exe process so it doesn't linger on screen.
    if let Ok(hp) = windows::Win32::System::Threading::OpenProcess(
        windows::Win32::System::Threading::PROCESS_TERMINATE,
        false,
        pid,
    ) {
        let _ = windows::Win32::System::Threading::TerminateProcess(hp, 0);
        let _ = CloseHandle(hp);
    }
    // Launch AetherRS native Open With dialog (full app list + Always/Just once, or clean Store/PC picker).
    // Let it take the foreground, so it opens on top and Esc / Alt+F4 reach it.
    let _ = AllowSetForegroundWindow(ASFW_ANY);
    let exe = crate::log::exe_dir().join("aetherfiles.exe");
    if exe.is_file() {
        if let Some(ref t) = target {
            let _ = std::process::Command::new(&exe).args(["--openwith", t]).spawn();
            log(&format!("openwith: replaced broken OpenWith.exe (pid={pid}) with aetherfiles --openwith for {t}"));
        } else {
            // One file-less dialog at a time: reuse the open one instead of stacking another.
            let cls = windows::core::w!("AetherRSOpenWithDlg");
            if let Ok(open) = FindWindowW(cls, PCWSTR::null()) {
                if !open.0.is_null() && IsWindowVisible(open).as_bool() {
                    let _ = SetForegroundWindow(open);
                    log(&format!("openwith: closed broken OpenWith.exe -Embedding (pid={pid}); AetherRS dialog already open"));
                    return true;
                }
            }
            let _ = std::process::Command::new(&exe).args(["--openwith-empty", ""]).spawn();
            log(&format!("openwith: replaced broken OpenWith.exe -Embedding (pid={pid}) with aetherfiles --openwith-empty"));
        }
        return true;
    }
    false
}

/// Center Windows system picker dialogs (e.g. OpenWith "Just once / Always / Browse Microsoft Store")
/// that fall back to the top-left corner (often with negative coords so only a slice shows)
/// when Explorer's taskbar/immersive shell is hidden or absent.
pub(crate) unsafe fn center_stuck_system_dialog(h: HWND) {
    if h.0.is_null() {
        return;
    }
    let root = GetAncestor(h, GA_ROOT);
    let h = if !root.0.is_null() { root } else { h };
    if is_our_window(h) {
        return;
    }
    let exe = crate::shell::other_windows::window_exe_basename(h).unwrap_or_default();
    let is_ow_proc = matches!(
        exe.as_str(),
        "openwith.exe" | "pickerhost.exe" | "credentialuibroker.exe" | "shellhost.exe" | "shellexperiencehost.exe"
    );
    if exe == "openwith.exe" || (exe == "pickerhost.exe" && is_openwith_title(h)) {
        // In shell mode (explorer.exe off), Windows 11's XAML OpenWith.exe shows an empty broken dialog
        // with unclickable Always/Once buttons. Intercept it BEFORE fix_openwith_owner() and replace with
        // AetherRS native Open With!
        if SHELL_MODE.get() && hijack_broken_openwith(h) {
            return;
        }
        // Ensure we keep sweeping while OpenWith.exe finishes async XAML layout/uncloak.
        schedule_openwith_burst();
    }
    if fix_openwith_owner(h) {
        return;
    }
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || IsZoomed(h).as_bool() {
        return;
    }
    let mut cloaked: u32 = 0;
    let _ = DwmGetWindowAttribute(
        h,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    if cloaked != 0 {
        return;
    }
    let mut rc = RECT::default();
    if GetWindowRect(h, &mut rc).is_err() {
        return;
    }
    let w = rc.right - rc.left;
    let ht = rc.bottom - rc.top;
    if w < 120 || ht < 80 {
        return;
    }
    let mon = MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(mon, &mut mi).as_bool() {
        return;
    }
    let work = mi.rcWork;
    let ww = work.right - work.left;
    let wh = work.bottom - work.top;
    // Skip fullscreen/near-maximized windows.
    if w >= ww - 40 || ht >= wh - 40 {
        return;
    }
    let clipped_offscreen = rc.left < work.left || rc.top < work.top || rc.right > work.right || rc.bottom > work.bottom;
    let stuck_corner = rc.left <= work.left + 80 && rc.top <= work.top + 80;
    if !clipped_offscreen && !stuck_corner {
        return;
    }
    let now = GetTickCount64();
    let (last_h, first_tick) = LAST_CENTERED_DLG.get();
    // Always pull partially off-screen / clipped dialogs back inside the work area; once inside,
    // allow recentering for 2.5s in case XAML layout resets position after show, then allow manual drag.
    if !clipped_offscreen && h == last_h && now.saturating_sub(first_tick) >= 2500 {
        return;
    }
    let owner = GetWindow(h, GW_OWNER).unwrap_or_default();
    let owned_by_openwith = !owner.0.is_null()
        && (crate::shell::other_windows::class_of(owner) == OPENWITH_DUMMY_CLASS
            || crate::shell::other_windows::window_exe_basename(owner).as_deref() == Some("openwith.exe"));
    let is_picker = owned_by_openwith
        || is_openwith_title(h)
        || is_ow_proc
        || (exe == "applicationframehost.exe" && clipped_offscreen);
    if !is_picker {
        return;
    }
    let nx = work.left + (ww - w) / 2;
    let ny = work.top + (wh - ht) / 2;
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(h, &mut wp).is_ok() {
        wp.rcNormalPosition = RECT { left: nx, top: ny, right: nx + w, bottom: ny + ht };
        wp.flags |= windows::Win32::UI::WindowsAndMessaging::WPF_ASYNCWINDOWPLACEMENT;
        let _ = SetWindowPlacement(h, &wp);
    }
    let _ = SetWindowPos(
        h,
        Some(HWND_TOP),
        nx,
        ny,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
    );
    if clipped_offscreen {
        crate::shell::other_windows::activate_window(h);
    }
    if h != last_h {
        LAST_CENTERED_DLG.set((h, now));
        let cls = crate::shell::other_windows::class_of(h);
        crate::log::log(&format!(
            "recenter: {exe} cls={cls} ({},{} {}x{}) -> ({nx},{ny}) clipped={clipped_offscreen}",
            rc.left, rc.top, w, ht
        ));
    }
}

/// Safety net for stuck Windows dialogs, at most every 3 seconds: it opens the process of every visible
/// window. New windows are checked right when they appear (EVENT_OBJECT_SHOW), so nothing waits for this.
pub(crate) unsafe fn sweep_dialogs_if_due() {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = GetTickCount64();
    if now.saturating_sub(LAST.load(std::sync::atomic::Ordering::Relaxed)) >= 3000 {
        LAST.store(now, std::sync::atomic::Ordering::Relaxed);
        sweep_stuck_system_dialogs();
    }
}

/// Sweep top-level windows for stuck/off-screen OpenWith / system picker dialogs (including the
/// hidden/minimized OpenWith dummy owner) that resized after EVENT_OBJECT_SHOW without stealing foreground.
unsafe fn sweep_stuck_system_dialogs() {
    let mut w = GetTopWindow(None).unwrap_or_default();
    let mut n = 0;
    while !w.0.is_null() && n < 512 {
        n += 1;
        if !is_our_window(w) {
            if IsWindowVisible(w).as_bool() || crate::shell::other_windows::class_of(w) == OPENWITH_DUMMY_CLASS {
                center_stuck_system_dialog(w);
            }
        }
        w = GetWindow(w, GW_HWNDNEXT).unwrap_or_default();
    }
}

/// The window is gone; its handle can come back as another dialog.
pub(crate) fn forget(h: HWND) {
    if h == LAST_CENTERED_DLG.get().0 {
        LAST_CENTERED_DLG.set((HWND(std::ptr::null_mut()), 0));
    }
}
