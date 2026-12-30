//! Opening windows, the command line, shortcuts, the message loop and the entry point.
//! GetCommandLineW comes from the windows crate (Win32_System_Environment enabled).

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::slice::from_raw_parts;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, FindWindowExW, LoadCursorW,
    RegisterClassExW, SendMessageW, TranslateMessage, CS_DBLCLKS, HWND_MESSAGE,
    IDC_ARROW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MSG, SW_SHOWNORMAL,
    WINDOW_EX_STYLE, WM_COPYDATA, WNDCLASSEXW,
    WINDOW_STYLE,
};

use crate::fm_logic::{
    w12_fm_explorer_args, w12_fm_parse_args,
};
use crate::files::nav::tabs::fm_new_tab;
use crate::files::win::{
    explorer_process_running, fm_active, fm_hinstance,
};
use crate::files::search::start::fm_search_start;
use crate::files::state::{CLASS_FRAME, COPY_TAG, MUTEX_NAME};
use crate::files::window::proc::{fm_msg_proc, fm_wnd_proc};
use crate::wide::{from_wide, pcw, to_wide_z};
use crate::files::window::keys::{fm_handle_item_dblclk, fm_handle_key, fm_handle_xbutton, route_wheel, sideways};
use crate::files::frames::open::{fm_open, SEPARATE};

/// The main message pump. Stops when GetMessageW returns <= 0.
fn fm_run_loop() {
    // SAFETY: MSG is a POD struct; zeroed before GetMessageW uses it.
    use windows::Win32::UI::WindowsAndMessaging::{
        MsgWaitForMultipleObjectsEx, PeekMessageW, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_QUIT,
    };
    let mut msg: MSG = unsafe { zeroed() };
    // Besides messages, also wait on the folder watch handles (watch.rs) so deleted/created files show up immediately.
    loop {
        let hs = crate::files::watch::sync();
        // SAFETY: hs lives for the call; no timeout (INFINITE).
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&hs), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r.0 == u32::MAX {
            // WAIT_FAILED (invalid handle): do not spin the CPU; just wait for the next message.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::WaitMessage() };
        }
        let i = r.0 as usize;
        if i < hs.len() {
            crate::files::watch::fired(hs[i]);
            continue;
        }
        // SAFETY: msg is a local buffer that lives for the call.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            sideways(&mut msg);
            crate::files::nav::split::route_mouse(&msg);
            if matches!(
                msg.message,
                windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL
                    | windows::Win32::UI::WindowsAndMessaging::WM_MOUSEHWHEEL
            ) {
                if route_wheel(&mut msg) {
                    continue;
                }
            }
            if fm_handle_item_dblclk(&msg) || fm_handle_xbutton(&msg) || fm_handle_key(&msg) {
                continue;
            }
            // SAFETY: msg holds the message just taken by PeekMessageW.
            unsafe {
                let _ = TranslateMessage(&msg);
                let t0 = std::time::Instant::now();
                let _ = DispatchMessageW(&msg);
                crate::log::note_stall(t0.elapsed(), msg.hwnd, msg.message, msg.wParam.0);
            }
        }
    }
}

/// Parse "[/select,]<path>" then open a window. No path = restore session or Home.
pub(crate) fn fm_open_from_command_line(cmd: &str) -> bool {
    let mut buf = [0u16; 1024];
    let mut sel = false;
    let n = w12_fm_parse_args(Some(cmd), &mut buf, Some(&mut sel));
    if n > 0 {
        let path = from_wide(&buf);
        return fm_open(Some(path.as_str()), sel).is_some();
    }
    let saved = crate::files::nav::session::load_session();
    let first = saved.first().map(|s| s.as_str());
    let Some(hwnd) = fm_open(first, false) else {
        return false;
    };
    if saved.len() > 1 {
        for p in saved.iter().skip(1).take(6) {
            let p_clone = p.clone();
            crate::files::win::fm_with_win(hwnd, |w| {
                fm_new_tab(w);
                crate::files::nav::browse::fm_navigate_to(w, &p_clone, false);
            });
        }
    }
    true
}

/// The browser failed to initialize, the path is opened via explorer.exe.
/// Only calls explorer.exe when Explorer is already running; otherwise it does not start Explorer.
fn fm_fallback_explorer(cmd: &str) {
    if !explorer_process_running() {
        // The AetherRS shell runs without Explorer: the fallback cannot be used. Tell the user, do not fail silently.
        let text = to_wide_z(
            "File Explorer can't open that location. The built-in Windows File Explorer is not running, so its fallback is not used.",
        );
        let caption = to_wide_z("File Explorer");
        // SAFETY: text and caption are NUL-terminated and live for the call.
        let _ = unsafe {
            crate::lang::MessageBoxW(None, pcw(&text), pcw(&caption), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST)
        };
        return;
    }
    let mut buf = [0u16; 1024];
    let mut sel = false;
    let _ = w12_fm_parse_args(Some(cmd), &mut buf, Some(&mut sel));
    let path_str = from_wide(&buf);
    let mut out = [0u16; 1100];
    let ok = w12_fm_explorer_args(Some(path_str.as_str()), sel, &mut out);
    let args = if ok { from_wide(&out) } else { String::new() };
    let verb = to_wide_z("open");
    let file = to_wide_z("explorer.exe");
    let args_z = to_wide_z(&args);
    let args_ptr = if args.is_empty() { PCWSTR::null() } else { pcw(&args_z) };
    // SAFETY: all UTF-16 buffers (NUL-terminated) live until ShellExecuteW finishes.
    unsafe {
        let _ = ShellExecuteW(None, pcw(&verb), pcw(&file), args_ptr, PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// UTF-16 units of this process's command line (GetCommandLineW), including the final NUL.
fn command_line_units() -> &'static [u16] {
    // SAFETY: GetCommandLineW returns a process buffer that lives as long as the process.
    let p = unsafe { windows::Win32::System::Environment::GetCommandLineW() }.0;
    if p.is_null() {
        return &[0u16];
    }
    let mut n = 0usize;
    loop {
        // SAFETY: the command line string is NUL-terminated; reading stops at the first NUL.
        let c = unsafe { *p.add(n) };
        if c == 0 {
            break;
        }
        n += 1;
    }
    // SAFETY: n+1 units (including the NUL) lie within the same buffer.
    unsafe { from_raw_parts(p, n + 1) }
}

/// wWinMain: the file manager entry point. Returns the process exit code.
pub fn fm_main() -> i32 {
    crate::files::asks::fill(crate::files::asks::Asks {
        layout: crate::files::layout::fm_layout,
        open: crate::files::nav::browse::fm_navigate_to,
        open_place: crate::files::nav::browse::navigate_node,
        history: crate::files::nav::browse::fm_hist_go,
        show_tab: crate::files::nav::tabs::fm_activate_tab,
        focus_view: crate::files::layout::fm_focus_view,
        place_menu: crate::files::menus::place::sidebar_menu,
        view_ready: crate::files::menus::list::attach,
    });
    // SAFETY: called once at process start, before any window is created.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // One taskbar group with File Explorer (AetherRS and Windows): same app ID as Explorer.
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::w!(
            "Microsoft.Windows.Explorer"
        ));
    }
    let mut args = std::env::args_os().skip(1);
    let first_arg = args.next().and_then(|a| a.into_string().ok());
    // Per-user COM out-of-proc `Execute Unknown` (`OpenWith`) server for `AetherRS only` mode:
    // handles `ShellExecuteExW` fallthrough from ANY terminal (CMD, PowerShell, pwsh, Nushell, Git Bash)
    // or external app (Chrome, VS Code, Discord, etc.) with the exact IShellItemArray file path.
    if first_arg.as_deref() == Some("--menu-host") {
        return crate::files::menu_host::run();
    }
    if first_arg.as_deref() == Some("--openwith-server") {
        return crate::files::openwith::run_execute_unknown_server();
    }
    // Standalone universal file activation mode (used by desktop icons & shell opens in AetherRS-only mode so
    // files like .csv, .jpg, .png never loop into Windows's broken OpenWith.exe without Explorer):
    // `aetherfiles.exe --open "<path>"`.
    if first_arg.as_deref() == Some("--open") {
        let rest: Vec<String> = args.filter_map(|a| a.into_string().ok()).collect();
        let mut p = crate::files::openwith::normalize_openwith_target(rest.first().map_or("", String::as_str));
        if !p.is_file() && rest.len() > 1 {
            let joined = crate::files::openwith::normalize_openwith_target(&rest.join(" "));
            if joined.is_file() {
                p = joined;
            }
        }
        if p.is_file() {
            let _ = unsafe { OleInitialize(None) };
            let handled = crate::files::openwith::activate_file(HWND::default(), &p);
            if !handled {
                let verb = to_wide_z("open");
                let file_w = to_wide_z(&p.to_string_lossy());
                let dir_w = p.parent().map(|d| to_wide_z(&d.to_string_lossy()));
                let _ = unsafe {
                    ShellExecuteW(
                        None,
                        pcw(&verb),
                        pcw(&file_w),
                        PCWSTR::null(),
                        dir_w.as_ref().map_or(PCWSTR::null(), |v| pcw(v)),
                        SW_SHOWNORMAL,
                    )
                };
            }
            unsafe { OleUninitialize() };
        }
        return 0;
    }
    // Standalone centered "Open with" dialog mode:
    // - `--openwith [path|protocol]`: used by `Undecided\shell\open`, `Unknown\shell\*`, `AllProtocols`,
    //   and OS fallbacks; honors the user's saved AetherRS "Always" default first (even when Windows 11 UCPD
    //   blocks UserChoice), showing the picker only if no saved user default exists or it fails to launch.
    // - `--openwith-pick [path]`: explicit "Open with..." menu click; ALWAYS shows the picker.
    // - `--openwith-empty [path|protocol]`: file-less Open With fallback.
    if matches!(first_arg.as_deref(), Some("--openwith" | "--openwith-pick" | "--openwith-empty")) {
        let force_pick = first_arg.as_deref() == Some("--openwith-pick");
        let mut force_empty = first_arg.as_deref() == Some("--openwith-empty");
        let rest: Vec<String> = args.filter_map(|a| a.into_string().ok()).collect();
        let mut p = crate::files::openwith::normalize_openwith_target(rest.first().map_or("", String::as_str));
        if !p.is_file() && rest.len() > 1 {
            let joined = crate::files::openwith::normalize_openwith_target(&rest.join(" "));
            if joined.is_file() {
                p = joined;
            }
        }
        let is_real_file = p.is_file();
        if !is_real_file {
            force_empty = true;
            // Windows can start Open With several times for one request; never stack a second
            // file-less dialog on top of the first (closing one would just reveal the next).
            if crate::files::openwith::focus_existing_dialog() {
                return 0;
            }
        }
        let _ = unsafe { OleInitialize(None) };
        if is_real_file && !force_pick && !force_empty && crate::files::openwith::open_with_user_default(HWND::default(), &p) {
            unsafe { OleUninitialize() };
            return 0;
        }
        let pdo = is_real_file.then(|| crate::files::openwith::data_object_for_path(&p)).flatten();
        crate::files::openwith::show_dialog_opts(HWND::default(), &p, pdo, force_empty);
        unsafe { OleUninitialize() };
        return 0;
    }
    // `--pick <window>`: stand in for another app's Open dialog, in a process of its own.
    let pick = if first_arg.as_deref() == Some("--pick") {
        let arg = args.next().and_then(|a| a.into_string().ok()).unwrap_or_default();
        match crate::files::picker::begin(&arg) {
            Some(folder) => Some(folder),
            None => return 1,
        }
    } else {
        None
    };
    // `--separate <path>`: a window in its own process that leaves the saved tabs alone (used for previews).
    let separate = if first_arg.as_deref() == Some("--separate") {
        SEPARATE.store(true, std::sync::atomic::Ordering::Relaxed);
        args.next().and_then(|a| a.into_string().ok())
    } else {
        None
    };
    let own_process = pick.is_some() || separate.is_some();
    crate::files::panes::pane_settings_load();
    let icc = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_WIN95_CLASSES,
    };
    // SAFETY: icc lives for the call.
    unsafe {
        let _ = InitCommonControlsEx(&icc);
    }

    let frame_cls = to_wide_z(CLASS_FRAME);
    let msg_cls = to_wide_z(&aether_shell_core::links::agent_link::files_class());
    let mutex_name = to_wide_z(MUTEX_NAME);
    let empty = to_wide_z("");

    // SAFETY: mutex_name lives until the end of the function.
    let created = if own_process {
        Err(windows::core::Error::empty())
    } else {
        unsafe { CreateMutexW(None, false, pcw(&mutex_name)) }
    };
    // SAFETY: GetLastError is read right after CreateMutexW, with no other API call in between.
    let already = created.is_ok() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mutex: Option<HANDLE> = created.ok();

    if already {
        // Second instance: send the command line (including the NUL) to the first instance, then exit.
        let units = command_line_units();
        // SAFETY: msg_cls lives for the call.
        let other = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, pcw(&msg_cls), PCWSTR::null()) }
            .ok()
            .filter(|h| !h.0.is_null());
        if let Some(target) = other {
            let cds = COPYDATASTRUCT {
                dwData: COPY_TAG,
                cbData: (units.len() * size_of::<u16>()) as u32,
                lpData: units.as_ptr() as *mut c_void,
            };
            // SAFETY: cds and units live while SendMessageW (synchronous) runs.
            unsafe {
                let _ = SendMessageW(
                    target,
                    WM_COPYDATA,
                    Some(WPARAM(0)),
                    Some(LPARAM(&cds as *const COPYDATASTRUCT as isize)),
                );
            }
        }
        if let Some(h) = mutex {
            // SAFETY: h is the mutex handle created above.
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        return 0;
    }

    // SAFETY: OleInitialize is paired with OleUninitialize at the end of the function.
    unsafe {
        let _ = OleInitialize(None);
    }
    // O1: Initialize Windows' system icon cache once so `.exe`/`.msi` icons stay fast without explorer.exe.
    crate::files::icon_pipeline::init_shell_icon_cache();
    let inst = fm_hinstance();

    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut fc: WNDCLASSEXW = unsafe { zeroed() };
    fc.cbSize = size_of::<WNDCLASSEXW>() as u32;
    fc.style = CS_DBLCLKS;
    fc.lpfnWndProc = Some(fm_wnd_proc);
    fc.hInstance = inst;
    let (big_icon, small_icon) = crate::app_frame::load_app_icons();
    fc.hIcon = big_icon;
    fc.hIconSm = small_icon;
    // SAFETY: IDC_ARROW is a system cursor; LoadCursorW does not use our buffers.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        fc.hCursor = cur;
    }
    // Null class brush so Windows never paints white COLOR_BTNFACE strips when resizing horizontally.
    fc.hbrBackground = HBRUSH(null_mut());
    fc.lpszClassName = pcw(&frame_cls);

    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut mc: WNDCLASSEXW = unsafe { zeroed() };
    mc.cbSize = size_of::<WNDCLASSEXW>() as u32;
    mc.lpfnWndProc = Some(fm_msg_proc);
    mc.hInstance = inst;
    mc.lpszClassName = pcw(&msg_cls);

    // SAFETY: both structs and the class name buffer live for the call.
    unsafe {
        let _ = RegisterClassExW(&fc);
        let _ = RegisterClassExW(&mc);
    }
    // SAFETY: the message class name is already registered; the buffer lives for the call.
    // The picker has none, so folders opened meanwhile still go to the real File Explorer.
    let msg_wnd = if own_process && !aether_shell_core::links::agent_link::testing() { None } else { unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&msg_cls),
            pcw(&empty),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst),
            None,
        )
    }
    .ok()
    .filter(|h| !h.0.is_null()) };

    let cmd = from_wide(command_line_units());
    if let Some(folder) = &pick {
        match fm_open(Some(folder.as_str()), false) {
            Some(h) => {
                crate::files::picker::attach(h);
                crate::files::win::fm_with_win(h, |w| crate::files::layout::fm_layout(w));
                fm_run_loop();
            }
            None => return 1,
        }
    } else if let Some(path) = &separate {
        // A file opens its folder with the file selected.
        let Some(h) = fm_open(Some(path.as_str()), std::path::Path::new(path).is_file()) else {
            return 1;
        };
        // `--split`: start in split view.
        let extra = args.next().and_then(|a| a.into_string().ok()).unwrap_or_default();
        if extra == "--split" {
            crate::files::win::fm_with_win(h, crate::files::nav::split::toggle);
        } else if let Some(q) = extra.strip_prefix("--search=") {
            crate::files::win::fm_with_win(h, |w| {
                // The folder is still loading, so name it as the place to search.
                if let Some(t) = fm_active(w) {
                    t.filter.flat.store(true, std::sync::atomic::Ordering::Relaxed);
                    if let Ok(mut r) = t.filter.root.lock() {
                        *r = path.clone();
                    }
                }
                if q.is_empty() {
                    crate::files::search::flat::start(w)
                } else {
                    fm_search_start(w, q)
                }
            });
        }
        fm_run_loop();
    } else if fm_open_from_command_line(&cmd) {
        fm_run_loop();
    } else {
        fm_fallback_explorer(&cmd);
    }

    if let Some(h) = msg_wnd {
        // SAFETY: h is the message window created above.
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    // SAFETY: pairs with the OleInitialize above.
    unsafe {
        OleUninitialize();
    }
    if let Some(h) = mutex {
        // SAFETY: h is the mutex handle created above.
        unsafe {
            let _ = CloseHandle(h);
        }
    }
    0
}
