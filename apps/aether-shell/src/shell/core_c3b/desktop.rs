// ---------------------------------------------------------------- mode shell: desktop, Win+D, Win+R, Win+A
// The desktop window has the class "Progman", so that the code for desktop layers works as it does with Explorer. The
// wallpaper is painted with PaintDesktop; the window always stays at the bottom.

/// `DeskFit()`: stretch the desktop window over the whole virtual screen, at the bottom.
pub fn desk_fit() {
    desk_fit_window(DESK.get());
}

/// Stretch desktop window `d` over the whole virtual screen, at the bottom (desk_fit for any desktop window).
fn desk_fit_window(d: HWND) {
    if d.0.is_null() {
        return;
    }
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let _ = SetWindowPos(d, Some(HWND_BOTTOM), x, y, w, h, SWP_NOACTIVATE);
    }
}

/// The desktop's right-click menu. The menu of the background (View, Paste, New, wallpaper, ...) is in desk_icons.rs.
pub fn desk_menu(pt: POINT) {
    super::desk_icons::desk_background_menu(pt);
}

/// Window procedure of AetherRS's desktop window "Progman".
pub unsafe extern "system" fn desk_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 0x052C from live wallpaper apps (Wallpaper Engine, Lively): layers behind the icons.
    if let Some(r) = super::wallapps::wallapps_on_message(h, m) {
        return r;
    }
    // Desktop icons: mouse, keyboard, shell menus, renaming, change messages.
    if let Some(r) = super::desk_icons::desk_icons_on_message(h, m, wp, lp) {
        return r;
    }
    match m {
        // The Win key while an administrator window (e.g. Task Manager) is active: the hook isn't called (UIPI), and
        // Windows posts WM_SYSCOMMAND SC_TASKLIST to the shell window, which is this desktop window.
        windows::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND
            if super::state::SHELL_MODE.get()
                && ((wp.0 as u32) & 0xFFF0) == windows::Win32::UI::WindowsAndMessaging::SC_TASKLIST =>
        {
            crate::shell::hotkeys::hk_task_list();
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { zeroed() };
            let dc = unsafe { BeginPaint(h, &mut ps) };
            // PaintDesktop is exported by user32.
            let _ = unsafe { windows::Win32::Graphics::Gdi::PaintDesktop(dc) };
            let _ = unsafe { EndPaint(h, &ps) };
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING => {
            // never goes above another window
            let p = lp.0 as *mut WINDOWPOS;
            // With a live wallpaper app the desktop stays strictly below desktop widgets and above Wallpaper Engine.
            match super::wallapps::wallapps_desk_z(h) {
                super::wallapps::DeskZ::Allow => return unsafe { DefWindowProcW(h, m, wp, lp) },
                super::wallapps::DeskZ::Keep => unsafe { (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 | SWP_NOZORDER.0) },
                super::wallapps::DeskZ::After(above) => unsafe {
                    (*p).hwndInsertAfter = above;
                    (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 & !SWP_NOZORDER.0);
                },
                super::wallapps::DeskZ::Bottom => unsafe {
                    (*p).hwndInsertAfter = HWND_BOTTOM;
                    (*p).flags = SET_WINDOW_POS_FLAGS((*p).flags.0 & !SWP_NOZORDER.0);
                },
            }
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGED => {
            super::wallapps::wallapps_keep_below(h);
            super::desk_layer::icons_follow(h);
        }
        WM_SETTINGCHANGE => {
            if wp.0 == SPI_SETDESKWALLPAPER.0 as usize {
                desk_wall_load();
                let _ = unsafe { InvalidateRect(Some(h), None, true) };
            } else if wp.0 == SPI_SETWORKAREA.0 as usize {
                // The work area changed (AetherRS's bar): arrange the icons again.
                super::desk_icons::desk_icons_dirty();
                super::personal::tile_soon();
            }
        }
        WM_DISPLAYCHANGE => {
            super::personal::tile_soon();
            desk_fit();
            super::desk_icons::desk_icons_dirty();
            desk_wall_load();
            let _ = unsafe { InvalidateRect(Some(h), None, true) };
        }
        WM_CLOSE => return LRESULT(0), // Alt+F4 on the desktop: the desktop must not close
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

// ---------------------------------------------------------------- shell mode: start and stop

/// Window class of the desktop while it is the shell window ("Progman", like Explorer's desktop).
const DESK_CLASS_SHELL: PCWSTR = w!("Progman");
/// Window class of the interim desktop while the UWP host lends the shell-window slot to a hidden Explorer
/// (windows_compat/store_host.rs). Same window procedure and look; a different class so Explorer still creates its own desktop.
const DESK_CLASS_INTERIM: PCWSTR = w!("AetherRSDesktop");
/// Name of `DESK_CLASS_INTERIM`, for class-name checks ("is this the desktop?").
pub const DESK_INTERIM_CLASS_NAME: &str = "AetherRSDesktop";

/// Register desktop window class `class` (desk_proc). Already registered: ignored (as in C).
fn desk_register(class: PCWSTR) {
    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { zeroed() };
    wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(desk_proc);
    wc.hInstance = HI.get();
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // CS_DBLCLKS: double clicks arrive as WM_LBUTTONDBLCLK (desktop icons, desk_icons.rs).
    wc.style = CS_DBLCLKS;
    wc.lpszClassName = class;
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// Create and show a desktop window over the virtual screen, at the bottom. `shell_class` true = "Progman"
/// (to become the shell window), false = the interim class. Null on failure.
pub fn desk_create(shell_class: bool) -> HWND {
    let class = if shell_class { DESK_CLASS_SHELL } else { DESK_CLASS_INTERIM };
    desk_register(class);
    let desk = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class,
            w!("Program Manager"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    if !desk.0.is_null() {
        desk_fit_window(desk);
        // SAFETY: desk is the window just created above.
        let _ = unsafe { ShowWindow(desk, SW_SHOWNA) };
    }
    desk
}

/// Make `desk` the shell window (SetShellWindow) and the AetherRS message window the taskman window
/// (SetTaskmanWindow). Neither is in the windows crate, so both come from user32 as in C.
/// true when GetShellWindow returns `desk` afterwards.
pub fn desk_make_shell(desk: HWND) -> bool {
    if let Ok(u) = unsafe { GetModuleHandleW(w!("user32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(u, PCSTR::from_raw(b"SetShellWindow\0".as_ptr())) } {
            if !desk.0.is_null() {
                // SAFETY: user32 SetShellWindow takes one HWND and returns BOOL.
                let set_shell: unsafe extern "system" fn(HWND) -> BOOL = unsafe { std::mem::transmute(f) };
                let _ = unsafe { set_shell(desk) };
            }
        }
        if let Some(f) = unsafe { GetProcAddress(u, PCSTR::from_raw(b"SetTaskmanWindow\0".as_ptr())) } {
            // SAFETY: user32 SetTaskmanWindow takes one HWND and returns BOOL.
            let set_taskman: unsafe extern "system" fn(HWND) -> BOOL = unsafe { std::mem::transmute(f) };
            let _ = unsafe { set_taskman(MSG.get()) };
        }
    }
    // SAFETY: GetShellWindow has no parameters.
    !desk.0.is_null() && unsafe { GetShellWindow() } == desk
}

/// Free the taskman slot (SetTaskmanWindow(NULL)) before a hidden Explorer starts. Explorer cannot claim it
/// while AetherRS holds it, and then its immersive shell never finishes app activation (UWP windows stay
/// cloaked, TWinUI 0x80040900). `desk_make_shell` claims it again on retake.
pub fn release_taskman() {
    if let Ok(u) = unsafe { GetModuleHandleW(w!("user32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(u, PCSTR::from_raw(b"SetTaskmanWindow\0".as_ptr())) } {
            // SAFETY: user32 SetTaskmanWindow takes one HWND and returns BOOL.
            let set_taskman: unsafe extern "system" fn(HWND) -> BOOL = unsafe { std::mem::transmute(f) };
            let _ = unsafe { set_taskman(HWND::default()) };
        }
    }
}

/// Move the AetherRS desktop (icons, wallpaper) to a new desktop window and return the old one (may be null).
/// The caller destroys the old window once the new one shows its wallpaper (desk_wall_apply -> uwp_host), so
/// the desktop never flashes. None when the new window cannot be created (the old one stays in use).
/// The new window has the class name "WorkerW", so that Wallpaper Engine and Lively take it for the desktop and don't
/// pause. The class belongs to wallapps.rs; `desk_proc` is put on the window itself, or no click would arrive.
pub fn desk_move_to_live_worker() -> Option<HWND> {
    super::wallapps::register_classes();
    let new = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            w!("WorkerW"),
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    if new.0.is_null() {
        return desk_move_to_new(false);
    }
    // SAFETY: our own new window on this thread; desk_proc has the signature of a window procedure.
    unsafe { SetWindowLongPtrW(new, GWLP_WNDPROC, desk_proc as *const () as isize) };
    desk_fit_window(new);
    let _ = unsafe { ShowWindow(new, SW_SHOWNA) };
    let old = DESK.get();
    super::desk_icons::desk_icons_clear();
    DESK.set(new);
    super::desk_icons::desk_icons_reload();
    desk_wall_load();
    DESK_Z_DIRTY.set(true);
    Some(old)
}

pub fn desk_move_to_new(shell_class: bool) -> Option<HWND> {
    let new = desk_create(shell_class);
    if new.0.is_null() {
        return None;
    }
    let old = DESK.get();
    // The drop target and change notifications are registered on the old window: release them first.
    super::desk_icons::desk_icons_clear();
    DESK.set(new);
    super::desk_icons::desk_icons_reload();
    desk_wall_load();
    DESK_Z_DIRTY.set(true);
    Some(old)
}

/// Move the AetherRS desktop (icons, wallpaper) back to an existing desktop window, e.g. the shell window
/// after a live wallpaper ends (wallapps.rs). The caller destroys the window it leaves.
pub fn desk_move_to(win: HWND) {
    super::desk_icons::desk_icons_clear();
    DESK.set(win);
    super::desk_icons::desk_icons_reload();
    desk_wall_load();
    DESK_Z_DIRTY.set(true);
}

/// `ShellModeStart()`: the "Progman" window becomes the shell, then tasks and shortcuts start.
/// Called once from core_c4b (`shell_mode` at startup).
pub fn shell_mode_start() {
    // A previous UWP host session that did not finish (crash, deploy) left Explorer's taskbar settings changed.
    windows_compat::store_host::recover();
    let desk = desk_create(true);
    DESK.set(desk);
    desk_make_shell(desk);
    // Catch any bare UWP splash frame left exposed after Explorer released the shell window.
    crate::uwp_cleanup::sweep_bare_uwp_splash_frames();
    arrange_hide_minimized();
    // Explorer runs Windows' background slideshow; without it AetherRS runs it for its own desktop.
    super::slideshow::slideshow_start();
    shell_work_area(true); // pub(crate) in core_c3.rs
    // Desktop icons after the work area is set: the layout uses SPI_GETWORKAREA (desk_icons.rs).
    super::desk_icons::desk_icons_reload();
    tasks_start();
    hotkeys_start(); // Win shortcuts that Explorer normally handles, also while an admin window has focus
    // SAFETY: GetShellWindow has no parameters.
    if unsafe { GetShellWindow() } != desk {
        // Without this line a SetShellWindow failure is invisible from outside.
        log("shell: GetShellWindow is not the AetherRS desktop window (SetShellWindow failed)");
        // Another shell window is still there, for example the one of the AetherRS that has just been replaced.
        windows_compat::store_host::claim_shell_window_later();
    } else {
        windows_compat::desktop::publish(desk);
        if super::prelude::ini_int("shell", "uwphost", 1) != 0 {
            windows_compat::immersive::publish();
        }
    }
    windows_compat::store_watch::start();
    crate::features::crash_watch::start();
}

/// Saved user `MINIMIZEDMETRICS.iArrange` value before AetherRS adds `ARW_HIDE`.
static ORIG_MIN_ARRANGE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Hide Windows 3.1-style minimized titlebar stubs in the bottom-left corner (`ARW_HIDE`)
/// whenever AetherRS owns the taskbar (both full-shell and Explorer side-by-side modes).
pub fn arrange_hide_minimized() {
    use windows::Win32::UI::WindowsAndMessaging::SPIF_SENDCHANGE;
    let mut mm: MINIMIZEDMETRICS = unsafe { zeroed() };
    mm.cbSize = size_of::<MINIMIZEDMETRICS>() as u32;
    // SAFETY: mm lives during the call; its size is passed in cbSize.
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if got.is_ok() {
        let _ = ORIG_MIN_ARRANGE.compare_exchange(
            -1,
            mm.iArrange.0 as i32,
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        );
        if (mm.iArrange.0 & ARW_HIDE) == 0 {
            mm.iArrange = MINIMIZEDMETRICS_ARRANGE(mm.iArrange.0 | ARW_HIDE);
            // SAFETY: as for GET above; SPIF_SENDCHANGE immediately hides existing minimized stubs.
            let _ = unsafe {
                SystemParametersInfoW(
                    SPI_SETMINIMIZEDMETRICS,
                    mm.cbSize,
                    Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
                    SPIF_SENDCHANGE,
                )
            };
        }
    }
    sweep_minimized_stubs_only();
}

/// If Windows placed a minimized window as a classic bottom-left desktop titlebar stub
/// (common on Windows 10/11 whenever Explorer's `Shell_TrayWnd` is hidden), park its
/// minimized stub at the standard off-screen iconic coordinate `(-32000, -32000)`.
/// Does NOT touch `WS_VISIBLE` or `rcNormalPosition`, so taskbar, Alt+Tab, and restore work normally.
pub fn hide_minimized_stub(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    if h.0.is_null() {
        return;
    }
    unsafe {
        if !IsWindow(Some(h)).as_bool() || !IsIconic(h).as_bool() || !IsWindowVisible(h).as_bool() {
            return;
        }
        // Never out of sight: without an answer it gives up after two minutes.
        if aether_core::proc::is_admin_question(h) {
            return;
        }
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return;
        }
        // Standard hidden minimized coordinates are (-32000, -32000). Any iconic window
        // still on or near the desktop monitor is a stray Windows 3.1/95 minimized stub.
        if r.left > -10_000 && r.top > -10_000 {
            let _ = SetWindowPos(
                h,
                None,
                -32000,
                -32000,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    }
}

fn sweep_minimized_stubs_only() {
    unsafe extern "system" fn cb(h: HWND, _lp: LPARAM) -> BOOL {
        hide_minimized_stub(h);
        BOOL(1)
    }
    // SAFETY: EnumWindows invokes cb synchronously on every top-level window.
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(0)) };
}

/// Re-assert `ARW_HIDE` and sweep any minimized windows thrown onto the desktop corner
/// (e.g. after theme switch, display change, or Explorer hiding/restarting).
pub fn sweep_minimized_stubs() {
    arrange_hide_minimized();
}

/// Restore the user's original `MINIMIZEDMETRICS.iArrange` when AetherRS releases the taskbar.
pub fn restore_minimized_metrics() {
    use windows::Win32::UI::WindowsAndMessaging::SPIF_SENDCHANGE;
    let orig = ORIG_MIN_ARRANGE.swap(-1, std::sync::atomic::Ordering::Relaxed);
    if orig < 0 {
        return;
    }
    let mut mm: MINIMIZEDMETRICS = unsafe { zeroed() };
    mm.cbSize = size_of::<MINIMIZEDMETRICS>() as u32;
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if got.is_ok() && mm.iArrange.0 != orig {
        mm.iArrange = MINIMIZEDMETRICS_ARRANGE(orig);
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETMINIMIZEDMETRICS,
                mm.cbSize,
                Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
                SPIF_SENDCHANGE,
            )
        };
    }
}

/// The reverse of `shell_mode_start`. Called from core_c4b on exit.
pub fn shell_mode_stop() {
    restore_minimized_metrics();
    super::wallapps::wallapps_leave_live(); // the desktop goes back to the shell window, destroyed below
    windows_compat::store_host::on_exit();
    windows_compat::desktop::withdraw();
    windows_compat::immersive::withdraw();
    hotkeys_stop();
    tasks_stop();
    super::desk_icons::desk_icons_clear();
    let desk = DESK.get();
    if !desk.0.is_null() {
        // SAFETY: desk is our own window.
        let _ = unsafe { DestroyWindow(desk) };
        DESK.set(HWND::default());
    }
}

/// Brings back the windows minimized by Win+D/Win+M/Win+Home, from the lowest up, so that their order is the same as
/// before. `false` when there is nothing to bring back.
pub fn desk_restore_all() -> bool {
    let wins: Vec<HWND> = SD_WINS.borrow().to_vec();
    let iconic = |w: HWND| unsafe { IsWindow(Some(w)).as_bool() && IsIconic(w).as_bool() };
    let any = wins.iter().any(|&w| iconic(w));
    if any {
        for &w in wins.iter().rev() {
            if iconic(w) {
                // SAFETY: w was checked with IsWindow and IsIconic above.
                let _ = unsafe { ShowWindowAsync(w, SW_RESTORE) };
            }
        }
    }
    SD_WINS.borrow_mut().clear();
    any
}

/// Minimizes every program window except `keep` (Win+Home). Administrator windows can't be minimized by a normal
/// process (UIPI) and stay visible.
pub fn desk_minimize_all(keep: Option<HWND>) {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: GetTopWindow and GetWindow only read the order of windows.
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() && found.len() < 64 {
        let visible_app = unsafe { IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() };
        if Some(w) != keep && is_task_window(w) && visible_app {
            found.push(w);
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    for &h in &found {
        // SAFETY: h is a window that was just enumerated.
        let _ = unsafe { ShowWindowAsync(h, SW_SHOWMINNOACTIVE) };
    }
    *SD_WINS.borrow_mut() = found;
    match keep {
        Some(k) => activate_window(k),
        None => {
            let desk = DESK.get();
            if !desk.0.is_null() {
                // SAFETY: desk is our own window.
                let _ = unsafe { SetForegroundWindow(desk) };
            }
        }
    }
}

/// The Windows Run dialog (shell32 ordinal 61), modal on its own thread, activated in the foreground.
pub unsafe extern "system" fn run_dlg_thread(_arg: *mut c_void) -> u32 {
    type RunFileDlg = unsafe extern "system" fn(HWND, HICON, PCWSTR, PCWSTR, PCWSTR, u32);
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX) };
    let mut launched = false;
    if let Ok(sh) = unsafe { windows::Win32::System::LibraryLoader::LoadLibraryW(w!("shell32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(sh, PCSTR(61usize as *const u8)) } {
            let run: RunFileDlg = unsafe { std::mem::transmute(f) };
            // A hidden owner in the foreground, so that the Run dialog always appears in front and takes the typing.
            let owner = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(HI.get()),
                    None,
                )
                .unwrap_or_default()
            };
            if !owner.0.is_null() {
                let _ = unsafe { SetForegroundWindow(owner) };
            }
            unsafe { run(owner, HICON::default(), PCWSTR::null(), PCWSTR::null(), PCWSTR::null(), 0) };
            if !owner.0.is_null() {
                let _ = unsafe { DestroyWindow(owner) };
            }
            launched = true;
        }
    }
    if !launched {
        let _ = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("explorer.exe"),
                w!("shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}"),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
    }
    unsafe { CoUninitialize() };
    0
}

/// Opens Quick Settings above the bar's volume icon, or in the bottom right corner when there is none.
pub fn shell_open_qs() {
    let nitems = NITEMS.get().max(0) as usize;
    let anchor = {
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        let found = items.iter().take(nitems).find_map(|it| {
            if it.ty != IT_VOL || it.pill < 0 || it.pill >= NBOTTOM {
                return None;
            }
            let p = pills.get(it.pill as usize)?;
            if !p.shown {
                return None;
            }
            super::core_c2::OPEN_FROM.set(Some(super::core_c2::edge_of(it.pill)));
            Some(super::core_c2::item_anchor(it, p))
        });
        found
    };
    if let Some((ax, ay)) = anchor {
        panel_toggle(PN_QS, ax, ay);
        return;
    }
    let mut work = RECT::default();
    // SAFETY: work is a RECT that lives during the call.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    panel_toggle(PN_QS, work.right - s(200.0), work.bottom);
}

/// Win+1..9 opens the nth program on the dock (in the order of the IT_APP items). `w12_dock_pick` decides between
/// focus, minimize and start.
pub fn dock_number(n: i32) {
    let nitems = NITEMS.get().max(0) as usize;
    let ai = {
        let items = ITEMS.borrow();
        let mut seen = 0;
        let mut found = None;
        for it in items.iter().take(nitems) {
            if it.ty != IT_APP {
                continue;
            }
            seen += 1;
            if seen == n {
                found = Some(it.app);
                break;
            }
        }
        found
    };
    let Some(ai) = ai else {
        return;
    };
    let Ok(idx) = usize::try_from(ai) else {
        return;
    };
    // Copy the program's windows, so that APPS isn't borrowed while calling other functions.
    let wins: Vec<HWND> = match APPS.borrow().get(idx) {
        Some(a) => a.wins.clone(),
        None => return,
    };
    // SAFETY: GetForegroundWindow has no parameters.
    let fg = unsafe { GetForegroundWindow() };
    // the last match counts, hence rposition.
    let cur = wins.iter().rposition(|&w| w == fg).map_or(-1, |p| p as i32);
    let pick = w12_dock_pick(wins.len() as i32, cur);
    if pick == W12DK_LAUNCH {
        // Without a window: the same as a click on the dock.
        click_app(ai, false);
        return;
    }
    quiet_start(1000);
    if pick == W12DK_MINIMIZE {
        if let Some(&first) = wins.first() {
            minimize_dock_window(first);
        }
    } else if let Some(&w) = usize::try_from(pick).ok().and_then(|p| wins.get(p)) {
        activate_window(w);
    }
}

/// Opens `aetherfiles.exe` when `FILES_OWN` is on and the file exists, otherwise `explorer.exe`. An empty `path`
/// means no folder argument.
pub fn open_folder_window(path: &str) {
    let dir = DIR.borrow().clone();
    let args = (!path.is_empty()).then(|| format!("\"{path}\""));
    let own = format!("{dir}\\aetherfiles.exe");
    if FILES_OWN.get() && std::path::Path::new(&own).is_file() {
        super::hotkeys::start_aside(&own, args, Some(dir));
    } else if !SHELL_MODE.get() {
        // In shell mode explorer.exe would start the whole Windows shell, so nothing opens there.
        super::hotkeys::start_aside("explorer.exe", args, None);
    }
}

/// Shortcuts with the Win key (without other modifiers).
pub fn shell_key(vk: i32) {
    shell_key_ex(vk, 0);
}

fn shell_open_qs_sub(sub: i32) {
    shell_open_qs();
    crate::features::panel::show_page(sub);
}

/// Shortcuts with the Win key (`mods`: bit0=Shift, bit1=Ctrl, bit2=Alt).
pub fn shell_key_ex(vk: i32, mods: u32) {
    crate::shell::desk_menu_ui::desk_menu_close();
    if mods == 1 {
        // Win+Shift+<key>
        match vk {
            0x53 => super::shot_area::shot_area_start(), // Win+Shift+S
            0x52 => super::shot_area::shot_area_start_record(), // Win+Shift+R: record the screen
            0x4D => {
                // Win+Shift+M: bring minimized windows back
                for w in snap_visible_windows_for_restore() {
                    let _ = unsafe { ShowWindowAsync(w, SW_RESTORE) };
                }
            }
            0x25 => super::snap::snap_move_monitor(-1), // Win+Shift+Left
            0x27 => super::snap::snap_move_monitor(1),  // Win+Shift+Right
            _ => {}
        }
        return;
    }
    if mods == 2 {
        // Win+Ctrl+<key>
        match vk {
            0x4C => {
                let _ = crate::shell::qs_ops::toggle_live_captions();
            }
            0x43 => crate::shell::qs_ops::acc_toggle_color_filter(),
            0x4F => {
                let _ = unsafe {
                    ShellExecuteW(None, w!("open"), w!("osk.exe"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
                };
            }
            _ => {}
        }
        return;
    }
    if mods == 4 {
        // Win+Alt+<key>
        match vk {
            0x54 => super::snap::tile_all_windows(), // Win+Alt+T
            0x44 => {
                // Win+Alt+D: Calendar flyout
                let mon = crate::shell::monitors::target_monitor().monitor;
                panel_toggle(PN_CAL, mon.right - s(180.0), mon.bottom - bar_h() - s(MARGIN_B as f32));
            }
            _ => {}
        }
        return;
    }

    match vk {
        0x45 => open_folder_window(""), // Win+E
        0x52 => {
            // Win+R: always the Windows Run dialog (shell32 ordinal 61, or shell:::).
            let res = unsafe {
                windows::Win32::System::Threading::CreateThread(
                    None,
                    0,
                    Some(run_dlg_thread),
                    None,
                    windows::Win32::System::Threading::THREAD_CREATION_FLAGS(0),
                    None,
                )
            };
            if let Ok(t) = res {
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(t) };
            }
        }
        0x49 => shell_open("ms-settings:"), // Win+I
        0x44 => show_desktop_toggle(),      // Win+D
        0x4D => {
            // Win+M: minimize every window
            let mut list: Vec<HWND> = Vec::new();
            unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
                if is_task_window(w) && !unsafe { IsIconic(w).as_bool() } {
                    (&mut *(lp.0 as *mut Vec<HWND>)).push(w);
                }
                BOOL(1)
            }
            unsafe {
                let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut Vec<HWND> as isize));
            }
            for w in list {
                let _ = unsafe { ShowWindowAsync(w, SW_MINIMIZE) };
            }
        }
        0x41 => shell_open_qs(),            // Win+A: Quick Settings
        0x4E | 0x57 => {
            // Win+N / Win+W: open Aether Island / Notification Center
            crate::shell::notch::notch_hotkey();
        }
        0x58 => crate::features::winx::menu(None),            // Win+X
        0x56 => {
            crate::shell::desk_menu_ui::desk_menu_close();
            crate::features::clipboard::toggle(); // Win+V
        }
        0xBE | 0xBA => {
            crate::shell::desk_menu_ui::desk_menu_close();
            crate::shell::emoji_ui::emo_toggle(); // Win+. / Win+;
        }
        0x5A => super::snap::snap_layout_menu(), // Win+Z: Snap Layouts
        0x50 => shell_open_qs_sub(crate::features::quick_settings::pages::SUB_PROJECT), // Win+P: Project
        0x4B => shell_open_qs_sub(crate::features::quick_settings::pages::SUB_PROJECT),    // Win+K: Cast
        0x24 => {
            // Win+Home: minimize every window except the active one
            let fg = unsafe { GetForegroundWindow() };
            let mut list: Vec<HWND> = Vec::new();
            unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
                if is_task_window(w) && !unsafe { IsIconic(w).as_bool() } {
                    (&mut *(lp.0 as *mut Vec<HWND>)).push(w);
                }
                BOOL(1)
            }
            unsafe {
                let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut Vec<HWND> as isize));
            }
            for w in list {
                if w != fg {
                    let _ = unsafe { ShowWindowAsync(w, SW_MINIMIZE) };
                }
            }
        }
        0x13 => shell_open("ms-settings:about"), // Win+Pause: System Info
        0x2C => crate::shell::hotkeys::hk_screenshot(), // Win+PrtScn: save the full screen
        0x53 => super::shot_area::shot_area_start(),     // Win+Shift+S
        0x25 | 0x26 | 0x27 | 0x28 => snap_key(vk), // Win+Arrows
        0x31..=0x39 => dock_number(vk - 0x30),     // Win+1..9
        0x30 => dock_number(10),                   // Win+0: tenth app
        _ => {}
    }
}

fn snap_visible_windows_for_restore() -> Vec<HWND> {
    let mut list = Vec::new();
    unsafe extern "system" fn cb(w: HWND, lp: LPARAM) -> BOOL {
        if is_task_window(w) && unsafe { IsIconic(w).as_bool() } {
            (&mut *(lp.0 as *mut Vec<HWND>)).push(w);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut list as *mut Vec<HWND> as isize));
    }
    list
}

/// The app in `APPS` with the same identity as `s`. With an AUMID that has to match (case ignored); without one, exe
/// and launch have to match on an app that has no AUMID either.
fn app_index_by_identity(s: &App) -> Option<usize> {
    let apps = APPS.borrow();
    apps.iter().position(|a| {
        if !s.aumid.is_empty() {
            a.aumid.eq_ignore_ascii_case(&s.aumid)
        } else {
            a.aumid.is_empty() && a.exe == s.exe && a.launch == s.launch
        }
    })
}

/// Pins an app to the bar or unpins it. An unpinned app without windows and without a place in Start is removed from
/// the list. Pinning moves it to the end with `pin = 1`.
pub fn toggle_pin(s: &App) {
    let Some(i) = app_index_by_identity(s) else {
        return;
    };
    {
        let mut apps = APPS.borrow_mut();
        if apps[i].pin >= 0 {
            apps[i].pin = -1;
            if apps[i].wins.is_empty() && apps[i].spin == 0 {
                let mut gone = apps.remove(i);
                icon_free(&mut gone.icon);
            }
        } else {
            if apps[i].launch.is_empty() {
                return;
            }
            let a = apps.remove(i);
            apps.push(a);
            let last = apps.len() - 1;
            apps[last].pin = 1;
        }
    }
    save_apps();
    start_lists_invalidate();
    relayout();
}

/// The identity in apps.txt for a parsing name from Start (`shell:AppsFolder\<AUMID>` -> AUMID; a path stays a path).
pub fn ident_from_parsing(parsing: &str) -> String {
    let p = parsing.trim();
    let low = p.to_ascii_lowercase();
    if low.starts_with("shell:appsfolder\\") {
        p["shell:AppsFolder\\".len()..].to_string()
    } else {
        p.to_string()
    }
}

/// The `APPS` index for an identity in apps.txt (AUMID, or launch/exe path), case ignored.
pub fn app_index_by_ident(ident: &str) -> Option<usize> {
    if ident.is_empty() {
        return None;
    }
    let is_path = ident.contains('\\') || ident.contains('/');
    APPS.borrow().iter().position(|a| {
        if is_path {
            a.aumid.is_empty() && (a.launch.eq_ignore_ascii_case(ident) || a.exe.eq_ignore_ascii_case(ident))
        } else {
            a.aumid.eq_ignore_ascii_case(ident)
        }
    })
}

/// (pinned to Start, pinned to the taskbar) for an identity in apps.txt.
pub fn ident_pin_state(ident: &str) -> (bool, bool) {
    match app_index_by_ident(ident) {
        Some(i) => APPS.borrow().get(i).map_or((false, false), |a| (a.spin > 0, a.pin >= 0)),
        None => (false, false),
    }
}

/// Pins to Start or unpins. An app that isn't in `APPS` yet is made with `resolve_entry`. An unpinned app without
/// windows and without a taskbar pin is removed, as in `toggle_pin`.
pub fn start_pin_toggle_ident(ident: &str) {
    let idx = app_index_by_ident(ident);
    {
        let mut apps = APPS.borrow_mut();
        let top = apps.iter().map(|a| a.spin).fold(0, i32::max);
        match idx {
            Some(i) if apps[i].spin > 0 => {
                let k = apps[i].spin;
                apps[i].spin = 0;
                for a in apps.iter_mut() {
                    if a.spin > k {
                        a.spin -= 1;
                    }
                }
                if apps[i].pin < 0 && apps[i].wins.is_empty() {
                    let mut gone = apps.remove(i);
                    icon_free(&mut gone.icon);
                }
            }
            Some(i) => apps[i].spin = top + 1,
            None => {
                if apps.len() >= MAXAPPS as usize {
                    drop(apps);
                    return no_room();
                }
                drop(apps);
                let Some(mut a) = resolve_entry(ident) else {
                    log(&format!("start: pinning failed, unknown identity: {ident}"));
                    return;
                };
                a.spin = top + 1;
                a.pin = -1;
                APPS.borrow_mut().push(a);
            }
        }
    }
    save_apps();
    start_lists_invalidate();
    super::start::st_all_apps_invalidate();
    relayout();
}

fn no_room() {
    super::hotkeys::hk_toast("There is no room for more pinned apps. Unpin one first", 0xE7BA);
}

/// Pins to the taskbar or unpins, by identity (Start's menu).
pub fn taskbar_pin_toggle_ident(ident: &str) {
    if let Some(i) = app_index_by_ident(ident) {
        let snap = {
            let apps = APPS.borrow();
            let a = &apps[i];
            App { aumid: a.aumid.clone(), exe: a.exe.clone(), launch: a.launch.clone(), ..Default::default() }
        };
        toggle_pin(&snap);
        return;
    }
    if APPS.borrow().len() >= MAXAPPS as usize {
        return no_room();
    }
    let Some(mut a) = resolve_entry(ident) else {
        log(&format!("taskbar: pinning failed, unknown identity: {ident}"));
        return;
    };
    if a.launch.is_empty() {
        return;
    }
    a.pin = 1;
    APPS.borrow_mut().push(a);
    save_apps();
    start_lists_invalidate();
    super::start::st_all_apps_invalidate();
    relayout();
}

// ---------------------------------------------------------------- foreground, fullscreen, auto-hide Widgets Bar

/// The class of a system popup (Start, Search, Quick Settings, Task View). The top pills are hidden while one is
/// open.
pub(crate) fn is_system_flyout(cls: &str) -> bool {
    matches!(
        cls,
        "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "#32768"
            | "tooltips_class32"
            | "ControlCenterWindow" // Quick Settings (Win+A) from the dock: the clock pill must not change
    )
}

/// Updates the focus, full-screen and flyout states, then the pills. Called from the WinEvent hook and the timer
/// `T_REFRESH`.
/// Snapshot of the last stable foreground window + fullscreen state seen by `T_FGPOLL` / `update_foreground`
/// so idle ticks skip redundant `window_class` allocations, DWM queries, and `apply_pills(false)` calls,
/// while NEVER going stale after a fullscreen enter/exit transition.
static LAST_FGPOLL_STATE: SyncCell<Cell<(isize, i32, i32, i32, i32, bool)>> =
    SyncCell::new(Cell::new((0, 0, 0, 0, 0, false)));

/// Fast-path foreground check for `T_FGPOLL` (fallback alongside `SetWinEventHook`).
pub fn update_foreground_poll() {
    // SAFETY: only reads window state and moves stuck system dialogs when due.
    unsafe { super::core_c4::sweep_dialogs_if_due() };
    let fg = unsafe { GetForegroundWindow() };
    if !POP_OPEN.get()
        && !QUIET.get()
        && !fg.0.is_null()
        && fg == LAST_APP.get()
        && unsafe { IsWindowVisible(fg) }.as_bool()
        && !unsafe { IsIconic(fg) }.as_bool()
    {
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(fg, &mut wr) }.is_ok() {
            let cur = (fg.0 as isize, wr.left, wr.top, wr.right, wr.bottom, FULLSCREEN.get());
            if cur == LAST_FGPOLL_STATE.get() {
                return;
            }
            LAST_FGPOLL_STATE.set(cur);
        }
    } else {
        LAST_FGPOLL_STATE.set((0, 0, 0, 0, 0, false));
    }
    update_foreground(false);
}

pub fn update_foreground(force: bool) {
    if force {
        LAST_FGPOLL_STATE.set((0, 0, 0, 0, 0, false));
    }
    // SAFETY: GetForegroundWindow has no parameters.
    let fg = unsafe { GetForegroundWindow() };
    let has_fg = !fg.0.is_null();
    if has_fg {
        unsafe { center_stuck_system_dialog(fg) };
        // Auto-pause Night Light for color-critical design/print apps only when foreground HWND changes.
        static LAST_NL_FG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
        let cur = fg.0 as isize;
        if LAST_NL_FG.swap(cur, std::sync::atomic::Ordering::Relaxed) != cur {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
            let exe = if pid != 0 {
                let p = windows_compat::taskbar_api::program_path(pid);
                p.rsplit('\\').next().unwrap_or(&p).to_string()
            } else {
                String::new()
            };
            super::nightlight::on_foreground_exe(&exe);
        }
    }
    // SAFETY: only reads window state and moves stuck system dialogs.
    unsafe { super::core_c4::sweep_dialogs_if_due() };
    if has_fg && is_our_window(fg) {
        super::barhide::think(); // the last program may have been minimized or closed
        // a dock flyout set POP_OPEN; the system popup is closed already
        if POP_OPEN.get() {
            POP_OPEN.set(false);
            apply_pills(false);
        }
        return;
    }
    let cls: String = if has_fg { window_class(fg) } else { String::new() };
    // The desktop is active (a click on it, Win+D, or a window of Wallpaper Engine/Lively): keep the widgets right
    // above the desktop.
    let wall_app = has_fg && super::wallapps::is_wallpaper_app_window(fg);
    let desk_cls = cls == "Progman" || cls == "WorkerW" || cls == DESK_INTERIM_CLASS_NAME || wall_app || is_desktop_skin(&cls);
    if DESK_LAYER.get() && ((has_fg && desk_cls) || (!has_fg && super::wallapps::wallapps_active())) {
        // Our own desktop window when there is one: while the UWP host runs, Explorer's desktop (which can
        // also get focus) lies below it, and widgets stacked on Explorer's would end up hidden.
        let d = DESK.get();
        pills_to_desk(Some(if d.0.is_null() { fg } else { d }));
    }
    if has_fg && is_system_flyout(&cls) {
        // Start, Search, Quick Settings, Task View: the top pills are hidden while they are open.
        if !POP_OPEN.get() {
            POP_OPEN.set(true);
            apply_pills(false);
        }
        return;
    }
    let mut valid = false;
    // `fs`: on the screen with the taskbar; `any_fs`: on any screen (the keyboard hook steps aside for games).
    let (mut any_fs, mut fs) = (false, false);
    let mut fr = RECT::default();
    let mut raw_wr = RECT::default();
    if has_fg
        && unsafe { IsWindowVisible(fg) }.as_bool()
        && !unsafe { IsIconic(fg) }.as_bool()
        && !desk_cls
        && cls != "Shell_TrayWnd"
        && cls != "Shell_SecondaryTrayWnd"
    {
        // SAFETY: fr is a RECT that lives during the call; its size is the struct's.
        let dwm_ok = unsafe {
            DwmGetWindowAttribute(
                fg,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut fr as *mut RECT as *mut c_void,
                size_of::<RECT>() as u32,
            )
        }
        .is_ok();
        if !dwm_ok {
            let _ = unsafe { GetWindowRect(fg, &mut fr) };
        }
        valid = true;
        let mut wr = RECT::default();
        let _ = unsafe { GetWindowRect(fg, &mut wr) };
        raw_wr = wr;
        // The frame of a maximized window reaches past the space it fills. When the taskbar hides itself, it would reach
        // past the screen and look like full screen.
        if super::barhide::on() && unsafe { IsZoomed(fg) }.as_bool() {
            wr = fr;
        }
        // SAFETY: mi.cbSize is set before GetMonitorInfoW.
        let mut mi: MONITORINFO = unsafe { zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY) };
        if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
            (any_fs, fs) = super::monitors::full_screen(wr, mi.rcMonitor, super::monitors::target_monitor().monitor);
        }
    }
    if valid {
        LAST_APP.set(fg);
    } else {
        // Win+D, Win+M or minimize: the last program is minimized and the desktop is active. The desktop was opened
        // on purpose, so the quiet time ends and the widgets appear at once. When a program closes, its window is
        // gone (IsWindow fails), so the quiet time keeps holding the pills back.
        let la = LAST_APP.get();
        let la_minimized = !la.0.is_null()
            && unsafe { IsWindow(Some(la)) }.as_bool()
            && unsafe { IsIconic(la) }.as_bool();
        if QUIET.get() && FG_VALID.get() && has_fg && desk_cls && la_minimized {
            QUIET.set(false);
            kill_timer(T_QUIET);
        }
    }
    // Quiet time: passing states (desktop, taskbar, no focus) are not noted.
    if QUIET.get() && !valid {
        return;
    }
    let pop_was = POP_OPEN.get();
    POP_OPEN.set(false);
    let old_rect = FG_RECT.get();
    // SAFETY: both RECTs live during the call.
    let same_rect = unsafe { EqualRect(&fr, &old_rect) }.as_bool();
    // The kind of full screen, for the notch: video (browser/player) or game (anything else).
    let kind = if fs { fs_kind(fg) } else { 0 };
    let kind_same = kind == super::state::FS_KIND.get();
    super::state::FS_KIND.set(kind);
    if !force && !pop_was && kind_same && valid == FG_VALID.get() && fs == FULLSCREEN.get() && (!valid || same_rect) {
        apply_pills(false); // the focus is the same, but a dock flyout may just have closed
        return;
    }
    FG_VALID.set(valid);
    FG_RECT.set(fr);
    FULLSCREEN.set(fs);
    if valid {
        LAST_FGPOLL_STATE.set((fg.0 as isize, raw_wr.left, raw_wr.top, raw_wr.right, raw_wr.bottom, fs));
    } else {
        LAST_FGPOLL_STATE.set((0, 0, 0, 0, 0, false));
    }
    crate::features::game::look();
    // Game mode: the keyboard hook reads GAME_FS. With gamehook=0 (outside shell mode) the hook is removed during
    // full screen.
    let game_was = GAME_FS.swap(any_fs, std::sync::atomic::Ordering::Relaxed);
    if game_was != any_fs && !GAME_HOOK.get() && !SHELL_MODE.get() {
        if any_fs {
            crate::shell::core_c4b::kb_hook_stop();
            log("game mode: full screen, keyboard hook removed (gamehook=0)");
        } else {
            crate::shell::core_c4b::kb_hook_start();
            log("game mode: full screen ended, keyboard hook active again");
        }
    }
    if fs {
        // The dock isn't visible during full screen: free the buffer and give back memory.
        release_mem();
        // trims right away instead of later.
        crate::shell::core_c4::trim_working_set(true);
    }
    apply_pills(false);
}

/// Processes whose full screen counts as video. `[shell] notchvideoapps` adds exe names (separated by commas, without
/// ".exe"). Every other full screen counts as a game.
const FS_VIDEO_EXES: &[&str] = &[
    "zen", "firefox", "chrome", "msedge", "brave", "opera", "opera_gx", "vivaldi", "librewolf", "floorp",
    "waterfox", "thorium", "chromium", "arc", "vlc", "mpv", "mpc-hc", "mpc-hc64", "mpc-be", "mpc-be64",
    "potplayer", "potplayermini", "potplayermini64", "wmplayer", "applicationframehost", "microsoft.media.player",
    "kodi", "plex", "stremio", "spotify", "netflix", "smplayer", "mpvnet", "celluloid", "obs64",
];

/// The last window whose kind was worked out: T_FGPOLL (2 s) doesn't open the process again and again during full
/// screen.
static FS_KIND_CACHE: SyncCell<Cell<(isize, u8)>> = SyncCell::new(Cell::new((0, 0)));

/// 1 = video, 2 = game.
fn fs_kind(h: HWND) -> u8 {
    let (ch, ck) = FS_KIND_CACHE.get();
    if ch == h.0 as isize && ck != 0 {
        return ck;
    }
    let k = fs_kind_uncached(h);
    FS_KIND_CACHE.set((h.0 as isize, k));
    k
}

fn fs_kind_uncached(h: HWND) -> u8 {
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let mut pid = 0u32;
    // SAFETY: pid is local; h comes from GetForegroundWindow.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    if pid == 0 {
        return 2;
    }
    let mut name = String::new();
    // SAFETY: the process handle is closed before leaving; the buffer is local.
    unsafe {
        if let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 260];
            let mut n = buf.len() as u32;
            if QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n)
                .is_ok()
            {
                name = String::from_utf16_lossy(&buf[..n as usize]);
            }
            let _ = windows::Win32::Foundation::CloseHandle(hp);
        }
    }
    let base = name.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base).to_string();
    if base.is_empty() {
        return 2;
    }
    if FS_VIDEO_EXES.contains(&base.as_str()) {
        return 1;
    }
    let extra = super::core_c1::ini_string("shell", "notchvideoapps", "", 512).to_ascii_lowercase();
    if extra.split(',').map(|s| s.trim().trim_end_matches(".exe")).any(|s| !s.is_empty() && s == base) {
        return 1;
    }
    2
}

/// Plans an update of the focus state in 60 ms (timer `T_REFRESH`).
pub fn schedule_refresh() {
    set_timer(T_REFRESH, 60);
}
