//! Requests to the running File Explorer: one JSON text in WM_COPYDATA, answered the same way to a window of
//! the asking process. File Explorer copies the request, returns at once and does the work afterwards, so a slow
//! folder never blocks either side.

use crate::agent::json::Json;
use crate::wide::{pcw, to_wide_z};
use std::cell::RefCell;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// COPYDATASTRUCT.dwData of a request ("AEAQ") and of its answer ("AEAR").
pub const ASK_TAG: usize = 0x4145_4151;
pub const ANSWER_TAG: usize = 0x4145_4152;
/// Longest request or answer, in bytes.
pub const MAX_BYTES: usize = 4 << 20;
const ANSWER_CLASS: PCWSTR = w!("AetherRSAgentAnswer");

thread_local! {
    static ANSWER: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Text carried by a WM_COPYDATA with `tag`.
///
/// # Safety
/// `lp` must be the LPARAM of a WM_COPYDATA being handled.
pub unsafe fn received(lp: LPARAM, tag: usize) -> Option<String> {
    let c = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
    if c.dwData != tag || c.lpData.is_null() || c.cbData as usize > MAX_BYTES {
        return None;
    }
    // SAFETY: the system keeps cbData bytes at lpData readable while the message is handled.
    let bytes = unsafe { std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize) };
    std::str::from_utf8(bytes).ok().map(str::to_string)
}

/// Send `text` with `tag` to `to`; true when it was accepted.
pub fn deliver(to: HWND, from: HWND, tag: usize, text: &str) -> bool {
    let cds = COPYDATASTRUCT { dwData: tag, cbData: text.len() as u32, lpData: text.as_ptr() as *mut c_void };
    let mut r = 0usize;
    // SAFETY: cds and text live for the synchronous call; the receiver copies them.
    let sent = unsafe {
        SendMessageTimeoutW(
            to,
            WM_COPYDATA,
            WPARAM(from.0 as usize),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut r),
        )
    };
    sent.0 != 0 && r == 1
}

unsafe extern "system" fn answer_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_COPYDATA {
        // SAFETY: lp belongs to this WM_COPYDATA.
        return match unsafe { received(lp, ANSWER_TAG) } {
            Some(t) => {
                ANSWER.with(|a| *a.borrow_mut() = Some(t));
                LRESULT(1)
            }
            None => LRESULT(0),
        };
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Class of File Explorer's message window. Debug builds can use a separate one, so tests leave the real one alone.
pub fn files_class() -> String {
    let base = crate::files::state::CLASS_MSG;
    if testing() { format!("{base}Test") } else { base.to_string() }
}

pub fn testing() -> bool {
    cfg!(debug_assertions) && std::env::var_os("AETHER_LINK_TEST").is_some()
}

/// The running File Explorer's message window.
pub fn files_window() -> Option<HWND> {
    let cls = to_wide_z(&files_class());
    // SAFETY: only looks up a window by class name.
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, pcw(&cls), PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())
}

/// Ask File Explorer. `Ok(None)` = it is not running.
pub fn ask(request: &Json) -> Result<Option<Json>, String> {
    match files_window() {
        Some(h) => ask_window(h, "File Explorer", request).map(Some),
        None => Ok(None),
    }
}

/// The open window of another AetherRS app by its class.
pub fn app_window(class: &str) -> Option<HWND> {
    let cls = to_wide_z(class);
    let mut after = None;
    for _ in 0..64 {
        // SAFETY: only looks up windows by class name.
        let h = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())?;
        let mut pid = 0;
        // SAFETY: pid is an output parameter.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        // tests only talk to the programs they started
        let own = crate::log::exe_dir().to_string_lossy().to_lowercase();
        if !testing() || crate::shell::core_c4::process_cmdline(pid).is_some_and(|c| c.to_lowercase().contains(&own)) {
            return Some(h);
        }
        after = Some(h);
    }
    None
}

/// Take a request inside WM_COPYDATA of window `h`; `msg` is posted to it and passed to `run` there, after the
/// sender was released.
pub fn take(h: HWND, wp: WPARAM, lp: LPARAM, msg: u32) -> bool {
    // SAFETY: called while WM_COPYDATA is handled.
    let Some(text) = (unsafe { received(lp, ASK_TAG) }) else { return false };
    let raw = Box::into_raw(Box::new((wp.0 as isize, text)));
    // SAFETY: the message carries ownership of the box; it is freed here when posting fails.
    unsafe {
        if PostMessageW(Some(h), msg, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
            return false;
        }
    }
    true
}

/// Handle a request posted by `take` and send the answer.
pub fn run(lp: LPARAM, handle: impl FnOnce(&Json) -> Result<Json, String>) {
    if lp.0 == 0 {
        return;
    }
    // SAFETY: the pointer comes from `take`.
    let (to, text) = *unsafe { Box::from_raw(lp.0 as *mut (isize, String)) };
    let answer = match Json::parse(&text).and_then(|q| handle(&q)) {
        Ok(r) => Json::obj([("ok", true.into()), ("result", r)]),
        Err(e) => Json::obj([("ok", false.into()), ("error", e.into())]),
    };
    if to != 0 {
        deliver(HWND(to as *mut _), HWND::default(), ANSWER_TAG, &answer.to_string());
    }
}

/// Ask the window `target` of the program `name`.
pub fn ask_window(target: HWND, name: &str, request: &Json) -> Result<Json, String> {
    let text = request.to_string();
    // SAFETY: the window belongs to this thread and is destroyed below; class registration may repeat.
    let me = unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default().into();
        let wc = WNDCLASSW { lpfnWndProc: Some(answer_proc), hInstance: inst, lpszClassName: ANSWER_CLASS, ..Default::default() };
        RegisterClassW(&wc);
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), ANSWER_CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(inst), None)
            .map_err(|e| e.message())?;
        // an agent running as administrator still gets the answer
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        // lets File Explorer come to the front when asked to
        let mut pid = 0;
        GetWindowThreadProcessId(target, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        h
    };
    ANSWER.with(|a| a.borrow_mut().take());
    let out = if deliver(target, me, ASK_TAG, &text) {
        wait_answer(Duration::from_secs(15), name)
    } else {
        Err(format!("{name} did not take the request. If it was started before the last update, close it and try again."))
    };
    // SAFETY: created above on this thread.
    let _ = unsafe { DestroyWindow(me) };
    let reply = Json::parse(&out?)?;
    if reply.get("ok").bool() == Some(true) {
        Ok(reply.get("result").clone())
    } else {
        Err(reply.get("error").str().map(str::to_string).unwrap_or_else(|| format!("{name} reported an error")))
    }
}

fn wait_answer(limit: Duration, name: &str) -> Result<String, String> {
    let end = Instant::now() + limit;
    loop {
        let mut m = MSG::default();
        // SAFETY: ordinary message loop of this thread; sent messages (the answer) are handled inside.
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        if let Some(t) = ANSWER.with(|a| a.borrow_mut().take()) {
            return Ok(t);
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(format!("{name} did not answer in time"));
        }
        // SAFETY: waits for messages only, no handles.
        unsafe { MsgWaitForMultipleObjects(None, false, left.as_millis().min(200) as u32, QS_ALLINPUT) };
    }
}
