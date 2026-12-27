//! AetherRS Notepad (`aethernotepad.exe`): text and Markdown in tabs, with a live preview, find and replace,
//! themes, a command palette, and notes that are kept without saving. It grew out of Quillpad and draws its own
//! editor, so typing is shown at once. Settings are in `notepad.ini` in the data folder.
//!
//! Modules: tabs and doc (documents), files (encodings and safe saving), ops (editing commands), input (keyboard
//! and mouse), paint and the rest of the drawing, flow (dialogs), wnd (window procedure), agent (AI agents).

mod agent;
mod app;
mod chrome;
mod codecolor;
mod config;
mod diffview;
mod doc;
mod editor;
mod files;
mod flow;
mod gfx;
mod icons;
mod input;
mod mdlive;
mod ops;
mod overlay;
mod paint;
mod pics;
mod pill;
mod preview;
pub fn fit_table_cols(natural: &[i32], max_w: i32, min_col: i32) -> Vec<i32> {
    preview::fit_table_cols(natural, max_w, min_col)
}
mod print;
mod recent;
mod selpill;
mod settings;
mod store;
mod tabs;
mod theme;
mod welcome;
pub(crate) mod win;
mod wnd;

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use app::{message, App, CARET_MS, TIMER_CARET};
use gfx::px;
use win::wide;

const CLASS: &str = "AetherRSNotepad";
/// Saved window position.
const WINDOW_KEY: &str = "NotepadWindow";
/// Request from an AI agent or script (crate::agent), handled between messages.
const MSG_AGENT: u32 = WM_APP + 0x61;

/// Broadcast by AetherRS when its settings change.
fn settings_message() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: registers a system-wide message name.
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(wide("AetherRS.SettingsChanged").as_ptr()) })
}

/// Hand the files to the Notepad that is already open (dwData 1 = path, 0 = only come to the front).
unsafe fn forward(target: HWND, args: &[PathBuf]) {
    let mut pid = 0u32;
    GetWindowThreadProcessId(target, &mut pid);
    AllowSetForegroundWindow(pid);
    let send = |data: usize, buf: &[u16]| {
        let cds = COPYDATASTRUCT {
            dwData: data,
            cbData: (buf.len() * 2) as u32,
            lpData: buf.as_ptr() as *mut c_void,
        };
        SendMessageW(target, WM_COPYDATA, 0, &cds as *const _ as isize);
    };
    if args.is_empty() {
        send(0, &[]);
    }
    for a in args {
        let p = app::norm(a);
        let buf: Vec<u16> = p.to_string_lossy().encode_utf16().collect();
        send(1, &buf);
    }
}

pub fn run() -> i32 {
    let own = std::env::args().skip(1).any(|a| a.eq_ignore_ascii_case("--no-session"));
    store::NO_SESSION.store(own, Ordering::Relaxed);
    let args: Vec<PathBuf> = std::env::args_os().skip(1).filter(|a| !a.to_string_lossy().starts_with("--")).map(PathBuf::from).collect();
    // SAFETY: window creation and the message loop on this thread; `app` is freed in WM_NCDESTROY.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide(CLASS);
        if !own {
            let existing = FindWindowW(class.as_ptr(), null());
            if !existing.is_null() {
                forward(existing, &args);
                return 0;
            }
        }
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd::wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as *const u16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);

        let dir = store::data_dir();
        let app = Box::into_raw(Box::new(App::new(config::load(), dir)));
        let hwnd = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            class.as_ptr(),
            wide("Notepad").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            720,
            null_mut(),
            null_mut(),
            hinst,
            app as *const c_void,
        );
        if hwnd.is_null() {
            drop(Box::from_raw(app));
            message(null_mut(), "Notepad could not create its window.", 0x10);
            return 1;
        }
        let h = windows::Win32::Foundation::HWND(hwnd as *mut c_void);
        crate::guide::on(h, "notepad");
        if own || !crate::app_frame::restore_window(h, WINDOW_KEY) {
            let dpi = GetDpiForWindow(hwnd).max(96);
            SetWindowPos(hwnd, null_mut(), 0, 0, px(dpi, 1100), px(dpi, 720), SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED);
        } else {
            SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }
        crate::app_frame::keep_on_screen(h);
        let errs = flow::with(hwnd, |a| {
            win::frame_style(hwnd, a.th.dark);
            a.startup(args)
        })
        .unwrap_or_default();
        SetTimer(hwnd, TIMER_CARET, CARET_MS, None);
        ShowWindow(hwnd, SW_SHOWDEFAULT);
        flow::sync(hwnd);
        for e in errs {
            message(hwnd, &e, 0x30);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if own {
            let _ = std::fs::remove_dir_all(store::data_dir());
        }
    }
    0
}
