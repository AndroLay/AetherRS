//! After a crash: a line in crash.log, and the tray and the Windows taskbar go back to the user.

use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use aether_shell_rt::bar::NITEMS;
use aether_shell_rt::media::MEDIA;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::DIR;

/// writes crash.log (append, UTF-8), then shows the Windows taskbar again, so that a crash doesn't leave the user
/// without one.
pub unsafe extern "system" fn crash_filter(ep: *const EXCEPTION_POINTERS) -> i32 {
    use std::io::Write as _;
    // The exception's code and address.
    let (has_rec, code, addr) = if !ep.is_null() && !(*ep).ExceptionRecord.is_null() {
        let rec = (*ep).ExceptionRecord;
        (true, (*rec).ExceptionCode.0 as u32, (*rec).ExceptionAddress as usize)
    } else {
        (false, 0u32, 0usize)
    };
    let base = GetModuleHandleW(PCWSTR::null()).map(|h| h.0 as usize).unwrap_or(0);
    let rva = if has_rec { addr.wrapping_sub(base) } else { 0 };
    // napps/media are -1 when their RefCell is borrowed at this moment.
    let napps: i64 = APPS.try_borrow().map(|a| a.len() as i64).unwrap_or(-1);
    let media: i64 = MEDIA.try_borrow().map(|m| if m.has { 1 } else { 0 }).unwrap_or(-1);
    let nitems = NITEMS.get();
    let dir = DIR.try_borrow().map(|d| String::clone(&d)).unwrap_or_default();
    let st = GetLocalTime();
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} shell crash code=0x{:08X} rva=0x{:X} napps={} nitems={} media={}\r\n",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond,
        code, rva, napps, nitems, media
    );
    // crash.log in the program folder, appended.
    let path = format!("{}\\crash.log", dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
    crash_recover();
    EXCEPTION_EXECUTE_HANDLER
}

/// What the crash filter and the panic hook share: give the tray and Explorer's windows back.
pub(super) unsafe fn crash_recover() {
    crate::features::tray::close_host();
    let tray = crate::features::explorer_bar::tray_wnd();
    if !tray.0.is_null() {
        let _ = EnableWindow(tray, true);
        let _ = ShowWindowAsync(tray, SW_SHOWNA);
    }
    let mut after: Option<HWND> = None;
    while let Ok(s) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
        if s.0.is_null() {
            break;
        }
        let _ = EnableWindow(s, true);
        let _ = ShowWindowAsync(s, SW_SHOWNA);
        after = Some(s);
    }
}

/// From now on a crash is written down and the user gets the tray back.
pub(super) fn watch() {
    let _ = unsafe { SetUnhandledExceptionFilter(Some(crash_filter)) };
    // A Rust panic doesn't reach UnhandledExceptionFilter. Write "shell panic" to crash.log in the same form, then
    // recover like the crash filter. The default hook still runs.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write as _;
        let dir = DIR.try_borrow().map(|d| String::clone(&d)).unwrap_or_default();
        // SAFETY: GetLocalTime has no conditions.
        let st = unsafe { GetLocalTime() };
        let msg = format!("{info}").replace('\r', "").replace('\n', " | ");
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} shell panic {}\r\n",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, msg
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{}\\crash.log", dir)) {
            let _ = f.write_all(line.as_bytes());
        }
        // SAFETY: recovery uses window handles of this process; called from the panic hook.
        unsafe { crash_recover() };
        prev_hook(info);
    }));
}
