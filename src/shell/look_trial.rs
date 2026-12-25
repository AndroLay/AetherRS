//! A new look is tried first: "Keep this look?". Without an answer the old one comes back after 15 seconds, so a theme that
//! hides the taskbar or can't be read never locks anybody out. The question belongs to the shell, not to Settings: closing
//! Settings changes nothing, and after a crash the old look is back at the next start.

use crate::reg;
use crate::wide::{pcw, to_wide_z};
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

const TRIAL: &str = "LookTrial";
const SECONDS: u32 = 15;
static OPEN: AtomicBool = AtomicBool::new(false);
static ASKING: AtomicU32 = AtomicU32::new(0);

fn revert_theme_via_settings() -> bool {
    let exe = crate::log::exe_dir().join("aethersettings.exe");
    exe.is_file()
        && std::process::Command::new(exe)
            .arg("--bg-theme-back")
            .creation_flags(0x0800_0000)
            .status()
            .is_ok_and(|s| s.success())
}

/// At the start of the shell: a trial that nobody answered.
pub fn finish_old() {
    if reg::our_dword(TRIAL) != 0 {
        reg::delete_value(reg::OUR_KEY, TRIAL);
        let back = revert_theme_via_settings();
        crate::log::log(&format!("look: the trial of a theme never ended; the old look is back: {back}"));
    }
}

/// The settings have changed: if that was a theme from a file, ask.
pub fn begin() {
    if reg::our_dword(TRIAL) == 0 || OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let ask = || {
        // SAFETY: no arguments.
        ASKING.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
        let _ = std::thread::Builder::new().name("look-count".into()).stack_size(128 * 1024).spawn(count);
        let t = crate::lang::tr;
        let (text, title) = (to_wide_z(&text(SECONDS)), to_wide_z(&t("Keep this look?")));
        let kind = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
        // SAFETY: both texts end with a zero and live until the question is answered.
        let keep = unsafe { MessageBoxW(None, pcw(&text), pcw(&title), kind) } == IDYES;
        reg::delete_value(reg::OUR_KEY, TRIAL);
        OPEN.store(false, Ordering::SeqCst);
        if !keep {
            let _ = revert_theme_via_settings();
            // SAFETY: tells our own programs to read the settings again.
            let _ = unsafe { PostMessageW(Some(HWND_BROADCAST), crate::app_frame::settings_msg(), WPARAM(0), LPARAM(0)) };
        }
        crate::log::log(&format!("look: kept: {keep}"));
    };
    if std::thread::Builder::new().name("look-trial".into()).stack_size(256 * 1024).spawn(ask).is_err() {
        OPEN.store(false, Ordering::SeqCst);
    }
}

fn text(left: u32) -> String {
    let t = crate::lang::tr;
    format!("{}\n\n{}", t("Can you see and use everything?"), t(&format!("Without an answer the old look comes back in {left} seconds.")))
}

/// Counts down in the open question and answers No at the end.
fn count() {
    let thread = ASKING.load(Ordering::SeqCst);
    for left in (0..SECONDS).rev() {
        std::thread::sleep(std::time::Duration::from_secs(1));
        if !OPEN.load(Ordering::SeqCst) {
            return;
        }
        let Some(h) = question(thread) else { continue };
        let words = to_wide_z(&text(left));
        // SAFETY: a window of our own process; 0xFFFF is the text in every message window of Windows.
        unsafe {
            if let Ok(label) = GetDlgItem(Some(h), 0xFFFF) {
                let _ = SetWindowTextW(label, pcw(&words));
            }
            if left == 0 {
                let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(IDNO.0 as usize), LPARAM(0));
            }
        }
    }
}

fn question(thread: u32) -> Option<HWND> {
    let mut after = None;
    for _ in 0..64 {
        // SAFETY: `after` is a window or nothing.
        let h = unsafe { FindWindowExW(None, after, w!("#32770"), PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())?;
        // SAFETY: a plain question to Windows.
        if unsafe { GetWindowThreadProcessId(h, None) } == thread {
            return Some(h);
        }
        after = Some(h);
    }
    None
}
