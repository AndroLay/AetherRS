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

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ScreenToClient, HBRUSH};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

use app::{message, App, Tab, CARET_MS, TIMER_CARET};
use gfx::px;
use win::wide;

thread_local! {
    static WINDOWS: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn register_window(hwnd: HWND) {
    WINDOWS.with(|w| {
        let mut list = w.borrow_mut();
        if !list.contains(&hwnd) {
            list.push(hwnd);
        }
    });
}

pub(crate) fn unregister_window(hwnd: HWND) -> usize {
    WINDOWS.with(|w| {
        let mut list = w.borrow_mut();
        list.retain(|&h| h != hwnd);
        list.len()
    })
}

/// Find the topmost (Z-order) live Notepad window in this single-process host whose tab bar contains
/// screen `(sx, sy)` with ~12 DIP magnetic hysteresis margin.
pub(crate) fn find_other_tabbar_at(src: HWND, sx: i32, sy: i32) -> Option<HWND> {
    let list: Vec<HWND> = WINDOWS.with(|w| w.borrow().clone());
    if list.len() <= 1 {
        return None;
    }
    unsafe {
        let mut cur = GetTopWindow(None).ok();
        while let Some(h) = cur {
            if h != src && list.contains(&h) && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                let mut wr = RECT::default();
                if GetWindowRect(h, &mut wr).is_ok() {
                    let dpi = GetDpiForWindow(h).max(96);
                    let hyst = px(dpi, 12);
                    let strip_h = px(dpi, 48) + hyst;
                    if sx >= wr.left - hyst
                        && sx <= wr.right + hyst
                        && sy >= wr.top - hyst
                        && sy <= wr.top + strip_h
                    {
                        return Some(h);
                    }
                }
            }
            cur = GetWindow(h, GW_HWNDNEXT).ok().filter(|n| !n.0.is_null());
        }
    }
    None
}

/// Spawn a new Notepad window in the same lightweight process holding a torn-off `Tab` in memory
/// (preserving Undo/Redo stack, unsaved edits, caret, and scroll with zero disk temp files),
/// positioned right under the cursor and immediately continuing Phase 2 `Detached` live drag!
pub(crate) fn spawn_window_with_tab(
    tab: Tab,
    cfg: config::Config,
    dir: PathBuf,
    grab_x: i32,
    grab_y: i32,
    sx: i32,
    sy: i32,
) -> Option<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class = wide(CLASS);
        let title = wide("Notepad");
        let mut new_app = App::new(cfg, dir);
        new_app.tabs.push(tab);
        new_app.active = 0;
        let ptr = Box::into_raw(Box::new(new_app));
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            sx - 180,
            (sy - 20).max(0),
            980,
            660,
            None,
            None,
            Some(hinst.into()),
            Some(ptr as *const c_void),
        ) else {
            drop(Box::from_raw(ptr));
            return None;
        };
        let dpi = GetDpiForWindow(hwnd).max(96);
        let tx0 = px(dpi, 128);
        let win_grab_x = (tx0 + grab_x).max(px(dpi, 40));
        let win_grab_y = grab_y.clamp(px(dpi, 8), px(dpi, 44));
        let _ = SetWindowPos(
            hwnd,
            None,
            sx - win_grab_x,
            sy - win_grab_y,
            px(dpi, 980),
            px(dpi, 660),
            SWP_NOZORDER | SWP_FRAMECHANGED,
        );
        flow::with(hwnd, |a| {
            win::frame_style(hwnd, a.th.dark);
            a.relayout();
            a.drag = app::Drag::Tab;
            a.tab_drag = Some(app::TabDrag {
                phase: app::TabDragPhase::Detached,
                grab_x,
                grab_y: win_grab_y,
                win_grab_x,
                cursor_x: win_grab_x,
                start_x: win_grab_x,
                start_y: win_grab_y,
                moved: true,
                guard_until: std::time::Instant::now() + std::time::Duration::from_millis(90),
            });
            a.inval();
        });
        SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
        flow::sync(hwnd);
        Some(hwnd)
    }
}

/// Convert screen X to a target Notepad window's tab insertion index (using rendered strip geometry).
pub(crate) fn tab_insert_index_at(target: HWND, sx: i32, sy: i32) -> (usize, i32) {
    let mut pt = POINT { x: sx, y: sy };
    let _ = unsafe { ScreenToClient(target, &mut pt) };
    let idx = flow::with(target, |a| {
        let tw = a.tab_strip_w.max(1);
        let tx0 = a.tab_strip_x0;
        let n = a.tabs.len();
        for i in 0..n {
            let mid = tx0 + i as i32 * tw + tw / 2;
            if pt.x < mid {
                return i;
            }
        }
        n
    })
    .unwrap_or(0);
    (idx, pt.x)
}

const CLASS: &str = "AetherRSNotepad";
/// Saved window position.
const WINDOW_KEY: &str = "NotepadWindow";
/// Request from an AI agent or script (crate::agent), handled between messages.
const MSG_AGENT: u32 = WM_APP + 0x61;

/// Broadcast by AetherRS when its settings change.
fn settings_message() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: registers a system-wide message name.
    *M.get_or_init(|| {
        let name = wide("AetherRS.SettingsChanged");
        unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
    })
}

/// Hand the files to the Notepad that is already open (dwData 1 = path, 0 = only come to the front).
unsafe fn forward(target: HWND, args: &[PathBuf]) {
    let mut pid = 0u32;
    GetWindowThreadProcessId(target, Some(&mut pid));
    let _ = AllowSetForegroundWindow(pid);
    let send = |data: usize, buf: &[u16]| {
        let cds = COPYDATASTRUCT {
            dwData: data,
            cbData: (buf.len() * 2) as u32,
            lpData: buf.as_ptr() as *mut c_void,
        };
        SendMessageW(target, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&cds as *const _ as isize)));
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
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide(CLASS);
        if !own {
            if let Ok(existing) = FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) {
                if !existing.0.is_null() {
                    forward(existing, &args);
                    return 0;
                }
            }
        }
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd::wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst.into(),
            hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class.as_ptr()),
        };
        RegisterClassW(&wc);

        let dir = store::data_dir();
        let app = Box::into_raw(Box::new(App::new(config::load(), dir)));
        let title = wide("Notepad");
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            720,
            None,
            None,
            Some(hinst.into()),
            Some(app as *const c_void),
        ) else {
            drop(Box::from_raw(app));
            message(HWND::default(), "Notepad could not create its window.", 0x10);
            return 1;
        };
        aether_shell_core::guide::on(hwnd, "notepad");
        if own || !crate::app_frame::restore_window(hwnd, WINDOW_KEY) {
            let dpi = GetDpiForWindow(hwnd).max(96);
            let _ = SetWindowPos(hwnd, None, 0, 0, px(dpi, 1100), px(dpi, 720), SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED);
        } else {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }
        crate::app_frame::keep_on_screen(hwnd);
        let errs = flow::with(hwnd, |a| {
            win::frame_style(hwnd, a.th.dark);
            a.startup(args)
        })
        .unwrap_or_default();
        SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
        let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
        flow::sync(hwnd);
        for e in errs {
            message(hwnd, &e, 0x30);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if own {
            let _ = std::fs::remove_dir_all(store::data_dir());
        }
    }
    0
}
