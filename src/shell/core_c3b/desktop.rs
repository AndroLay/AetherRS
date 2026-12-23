// ---------------------------------------------------------------- mode shell: desktop, Win+D, Win+R, Win+A
// Jendela desktop berkelas "Progman" agar kode lapisan desktop (PillsToDesk, deteksi desktop aktif) bekerja sama
// seperti dengan Explorer. Wallpaper digambar lewat PaintDesktop; jendela selalu paling bawah.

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

/// `DeskMenu(pt)`: menu klik kanan desktop.
/// Menu latar (Tampilan, Tempel, Baru, wallpaper, ...) kini ada di desk_icons.rs.
pub fn desk_menu(pt: POINT) {
    super::desk_icons::desk_background_menu(pt);
}

/// `DeskProc`: WNDPROC jendela desktop "Progman" AetherRS.
pub unsafe extern "system" fn desk_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 0x052C from live wallpaper apps (Wallpaper Engine, Lively): layers behind the icons.
    if let Some(r) = super::wallapps::wallapps_on_message(h, m) {
        return r;
    }
    // Ikon desktop: mouse, keyboard, menu shell, ganti nama, pemberitahuan perubahan.
    if let Some(r) = super::desk_icons::desk_icons_on_message(h, m, wp, lp) {
        return r;
    }
    match m {
        // Tombol Win saat jendela admin (mis. Task Manager) aktif: kait LL tidak dipanggil (UIPI), Windows
        // memposting WM_SYSCOMMAND SC_TASKLIST ke jendela shell (GetShellWindow = jendela desktop ini).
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
            // PaintDesktop adalah export user32 (windows 0.61: Graphics::Gdi), tidak perlu port ulang.
            let _ = unsafe { windows::Win32::Graphics::Gdi::PaintDesktop(dc) };
            // Ikon desktop (mode shell) digambar di atas wallpaper.
            super::desk_icons::desk_icons_paint(dc);
            let _ = unsafe { EndPaint(h, &ps) };
            return LRESULT(0);
        }
        WM_WINDOWPOSCHANGING => {
            // tidak pernah naik di atas jendela lain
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
        }
        WM_SETTINGCHANGE => {
            if wp.0 == SPI_SETDESKWALLPAPER.0 as usize {
                desk_wall_load();
                let _ = unsafe { InvalidateRect(Some(h), None, true) };
            } else if wp.0 == SPI_SETWORKAREA.0 as usize {
                // Area kerja berubah (bilah AetherRS): ikon desktop dihitung ulang saat WM_PAINT.
                let _ = unsafe { InvalidateRect(Some(h), None, true) };
            }
        }
        WM_DISPLAYCHANGE => {
            desk_fit();
            super::desk_icons::desk_icons_layout();
            desk_wall_load();
            let _ = unsafe { InvalidateRect(Some(h), None, true) };
        }
        WM_CLOSE => return LRESULT(0), // Alt+F4 di desktop: desktop tidak boleh tertutup
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

// ---------------------------------------------------------------- mode shell: mulai/hentikan (TIDAK DIPANGGIL, aturan T09)

/// Window class of the desktop while it is the shell window ("Progman", like Explorer's desktop).
const DESK_CLASS_SHELL: PCWSTR = w!("Progman");
/// Window class of the interim desktop while the UWP host lends the shell-window slot to a hidden Explorer
/// (uwp_host.rs). Same window procedure and look; a different class so Explorer still creates its own desktop.
const DESK_CLASS_INTERIM: PCWSTR = w!("AetherRSDesktop");
const DESK_CLASS_WORKER: PCWSTR = w!("WorkerW");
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
/// Create a live-wallpaper-compatible desktop overlay using the standard `"WorkerW"` class
/// and `WS_EX_NOACTIVATE` so Wallpaper Engine / Lively recognize it as desktop chrome and never auto-pause.
pub fn desk_move_to_live_worker() -> Option<HWND> {
    desk_register(DESK_CLASS_WORKER);
    let new = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE,
            DESK_CLASS_WORKER,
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
/// Called once from core_c4b (`shell_mode` at startup). C++ 5248.
pub fn shell_mode_start() {
    // A previous UWP host session that did not finish (crash, deploy) left Explorer's taskbar settings changed.
    super::uwp_host::uwp_host_recover();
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
    } else {
        super::compat_desktop::publish(desk);
    }
    super::uwp_watch::start();
}

/// Without Explorer, minimized windows stack up as small bars: hide them instead (ARW_HIDE).
pub fn arrange_hide_minimized() {
    let mut mm: MINIMIZEDMETRICS = unsafe { zeroed() };
    mm.cbSize = size_of::<MINIMIZEDMETRICS>() as u32;
    // SAFETY: mm hidup selama pemanggilan; ukuran diteruskan sesuai cbSize.
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if got.is_ok() && (mm.iArrange.0 & ARW_HIDE) == 0 {
        mm.iArrange = MINIMIZEDMETRICS_ARRANGE(mm.iArrange.0 | ARW_HIDE);
        // SAFETY: sama seperti pemanggilan GET di atas.
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_SETMINIMIZEDMETRICS,
                mm.cbSize,
                Some(&mut mm as *mut MINIMIZEDMETRICS as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
    }
}

/// `ShellModeStop()`: the reverse of `shell_mode_start`. Called from core_c4b on exit (C++ 4873).
pub fn shell_mode_stop() {
    super::wallapps::wallapps_leave_live(); // the desktop goes back to the shell window, destroyed below
    super::uwp_host::uwp_host_on_exit();
    super::compat_desktop::withdraw();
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

/// `DeskRestoreAll()`: kembalikan jendela yang diminimalkan Win+D/Win+M/Win+Home, dari yang paling bawah
/// agar urutan seperti semula. `false` bila tidak ada yang perlu dikembalikan.
pub fn desk_restore_all() -> bool {
    let wins: Vec<HWND> = SD_WINS.borrow().to_vec();
    let iconic = |w: HWND| unsafe { IsWindow(Some(w)).as_bool() && IsIconic(w).as_bool() };
    let any = wins.iter().any(|&w| iconic(w));
    if any {
        for &w in wins.iter().rev() {
            if iconic(w) {
                // SAFETY: w sudah diperiksa IsWindow dan IsIconic di atas.
                let _ = unsafe { ShowWindowAsync(w, SW_RESTORE) };
            }
        }
    }
    SD_WINS.borrow_mut().clear();
    any
}

/// `DeskMinimizeAll(keep)`: minimalkan semua jendela app kecuali `keep` (Win+Home). Jendela admin (High IL)
/// tidak bisa diminimalkan dari proses biasa (UIPI) dan tetap tampil.
pub fn desk_minimize_all(keep: Option<HWND>) {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: GetTopWindow dan GetWindow hanya membaca urutan Z jendela.
    let mut w = unsafe { GetTopWindow(None) }.unwrap_or_default();
    while !w.0.is_null() && found.len() < 64 {
        let visible_app = unsafe { IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() };
        if Some(w) != keep && is_task_window(w) && visible_app {
            found.push(w);
        }
        w = unsafe { GetWindow(w, GW_HWNDNEXT) }.unwrap_or_default();
    }
    for &h in &found {
        // SAFETY: h adalah jendela yang baru dienumerasi.
        let _ = unsafe { ShowWindowAsync(h, SW_SHOWMINNOACTIVE) };
    }
    *SD_WINS.borrow_mut() = found;
    match keep {
        Some(k) => activate_window(k),
        None => {
            let desk = DESK.get();
            if !desk.0.is_null() {
                // SAFETY: desk adalah jendela milik kita.
                let _ = unsafe { SetForegroundWindow(desk) };
            }
        }
    }
}

/// `RunDlgThread`: dialog Run bawaan Windows (shell32 ordinal 61), modal di thread sendiri dengan foreground activation.
pub unsafe extern "system" fn run_dlg_thread(_arg: *mut c_void) -> u32 {
    type RunFileDlg = unsafe extern "system" fn(HWND, HICON, PCWSTR, PCWSTR, PCWSTR, u32);
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX) };
    let mut launched = false;
    if let Ok(sh) = unsafe { windows::Win32::System::LibraryLoader::LoadLibraryW(w!("shell32.dll")) } {
        if let Some(f) = unsafe { GetProcAddress(sh, PCSTR(61usize as *const u8)) } {
            let run: RunFileDlg = unsafe { std::mem::transmute(f) };
            // Buat owner tersembunyi yang diaktifkan foreground agar dialog Run selalu muncul di paling depan & fokus ketik.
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

/// `ShellOpenQs()`: buka panel Quick Settings dari ikon volume di bilah bawah; bila tidak ada, di pojok kanan bawah.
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
            Some((p.x + (it.x + it.w / 2.0) as i32, p.y))
        });
        found
    };
    if let Some((ax, ay)) = anchor {
        panel_toggle(PN_QS, ax, ay);
        return;
    }
    let mut work = RECT::default();
    // SAFETY: work adalah RECT yang hidup selama pemanggilan.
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

/// `DockNumber(n)`: Win+1..9 membuka aplikasi dok ke-n (urutan IT_APP pada bilah bawah).
/// Pilihan jendela (fokus, minimalkan, atau luncurkan) mengikuti `w12_dock_pick`.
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
    // Salin jendela app agar borrow APPS tidak dipegang saat memanggil fungsi lain.
    let wins: Vec<HWND> = match APPS.borrow().get(idx) {
        Some(a) => a.wins.clone(),
        None => return,
    };
    // SAFETY: GetForegroundWindow tanpa parameter.
    let fg = unsafe { GetForegroundWindow() };
    // C menyimpan indeks terakhir yang cocok; rposition memberi hasil yang sama.
    let cur = wins.iter().rposition(|&w| w == fg).map_or(-1, |p| p as i32);
    let pick = w12_dock_pick(wins.len() as i32, cur);
    if pick == W12DK_LAUNCH {
        // Tanpa jendela: sama dengan klik dok.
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

/// `OpenFolderWindow(path)`: buka `aetherfiles.exe` bila `FILES_OWN` dan berkasnya ada; selain itu `explorer.exe`.
/// `path` kosong berarti tanpa argumen lokasi.
pub fn open_folder_window(path: &str) {
    let has_path = !path.is_empty();
    let dir = DIR.borrow().clone();
    let wdir = to_wide_z(&dir);
    let mut exe: Option<Vec<u16>> = None;
    if FILES_OWN.get() {
        let wexe = to_wide_z(&format!("{dir}\\aetherfiles.exe"));
        // SAFETY: wexe NUL-terminated dan hidup selama pemanggilan.
        if unsafe { GetFileAttributesW(pcw(&wexe)) } != INVALID_FILE_ATTRIBUTES {
            exe = Some(wexe);
        }
    }
    let wargs = has_path.then(|| to_wide_z(&format!("\"{path}\"")));
    let arg_ptr = wargs.as_ref().map_or(PCWSTR::null(), |w| pcw(w));
    // SAFETY: semua buffer wide hidup sampai ShellExecuteW kembali.
    unsafe {
        match exe {
            Some(wexe) => {
                ShellExecuteW(None, w!("open"), pcw(&wexe), arg_ptr, pcw(&wdir), SW_SHOWNORMAL);
            }
            None => {
                // PORT: di mode shell explorer.exe tidak dipakai, karena akan menyalakan shell Explorer. Tanpa aetherfiles,
                // Win+E/folder tidak membuka apa pun (perilaku baru; dilaporkan).
                if SHELL_MODE.get() {
                    return;
                }
                let wexplorer = to_wide_z("explorer.exe");
                ShellExecuteW(None, w!("open"), pcw(&wexplorer), arg_ptr, PCWSTR::null(), SW_SHOWNORMAL);
            }
        }
    }
}

/// `ShellKey(vk)`: pintasan tombol Win (tanpa modifier tambahan).
pub fn shell_key(vk: i32) {
    shell_key_ex(vk, 0);
}

fn shell_open_qs_sub(sub: i32) {
    shell_open_qs();
    if PANEL_OPEN.get() == PN_QS {
        crate::shell::qs_sub::open(sub);
    }
}

/// `ShellKeyEx(vk, mods)`: pintasan tombol Win lengkap (`mods`: bit0=Shift, bit1=Ctrl, bit2=Alt).
pub fn shell_key_ex(vk: i32, mods: u32) {
    crate::shell::desk_menu_ui::desk_menu_close();
    if mods == 1 {
        // Win+Shift+<key>
        match vk {
            0x53 => super::shot_area::shot_area_start(), // Win+Shift+S
            0x52 => super::shot_area::shot_area_start_record(), // Win+Shift+R: record the screen
            0x4D => {
                // Win+Shift+M: pulihkan jendela yang diminimalkan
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
            // Win+R: selalu buka Windows Run dialog (shell32 ordinal 61 + fallback shell:::).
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
            // Win+M: minimize semua jendela aktif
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
            // Win+N / Win+W: buka Aether Island / Notification Center
            crate::shell::notch::notch_hotkey();
        }
        0x58 => winx_menu(None),            // Win+X
        0x56 => clipboard_history_menu(),   // Win+V
        0xBE | 0xBA => emoji_picker_menu(), // Win+. / Win+;
        0x5A => super::snap::snap_layout_menu(), // Win+Z: Snap Layouts
        0x50 => shell_open_qs_sub(crate::shell::qs_sub::SUB_PROJECT), // Win+P: Project
        0x4B => shell_open_qs_sub(crate::shell::qs_sub::SUB_CAST),    // Win+K: Cast
        0x24 => {
            // Win+Home: minimize semua jendela kecuali foreground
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

/// `FindAppByIdentity(s)`: indeks app di `APPS` yang identitasnya sama dengan `s`.
/// Bila `s` punya AUMID, cocok AUMID tanpa membedakan huruf besar/kecil; bila tidak, cocok exe dan launch
/// pada app yang juga tanpa AUMID. Deviasi: membaca `APPS` langsung (tanpa `g_napps`).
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

/// `TogglePin(s)`: sematkan atau lepas app dari bilah. Melepas app tanpa jendela dan tanpa urutan Start
/// menghapusnya dari daftar. Menyematkan memindahkan app ke akhir daftar dengan `pin = 1`.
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
    start_lists_invalidate(); // C: TogglePin (aethershell.cpp:3761)
    relayout();
}

/// Identitas apps.txt dari nama parsing Start (`shell:AppsFolder\<AUMID>` -> AUMID; jalur tetap jalur).
pub fn ident_from_parsing(parsing: &str) -> String {
    let p = parsing.trim();
    let low = p.to_ascii_lowercase();
    if low.starts_with("shell:appsfolder\\") {
        p["shell:AppsFolder\\".len()..].to_string()
    } else {
        p.to_string()
    }
}

/// Indeks `APPS` untuk identitas apps.txt (AUMID atau jalur launch/exe), tanpa membedakan huruf besar-kecil.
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

/// (disematkan di Start, disematkan di taskbar) untuk identitas apps.txt.
pub fn ident_pin_state(ident: &str) -> (bool, bool) {
    match app_index_by_ident(ident) {
        Some(i) => APPS.borrow().get(i).map_or((false, false), |a| (a.spin > 0, a.pin >= 0)),
        None => (false, false),
    }
}

/// Sematkan/lepas dari Start (2026-11-15). Aplikasi yang belum ada di `APPS` dibuat dari `resolve_entry`.
/// Melepas aplikasi tanpa jendela dan tanpa pin taskbar menghapusnya dari daftar, seperti `toggle_pin`.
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
                    return;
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

/// Sematkan/lepas dari taskbar berdasarkan identitas (menu Start, 2026-11-15).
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
        return;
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

/// `IsSystemFlyout(cls)`: kelas popup sistem (Start, Search, Quick Settings, Task View). Pil atas disembunyikan
/// selama popup tersebut terbuka.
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
            | "ControlCenterWindow" // Quick Settings (Win+A) dari dok: keadaan pill jam tidak boleh ikut berubah
    )
}

/// `UpdateForeground(force)`: perbarui keadaan fokus, fullscreen, dan flyout, lalu atur ulang pil.
/// Dipanggil dari hook WinEvent dan timer `T_REFRESH`.
pub fn update_foreground(force: bool) {
    // SAFETY: GetForegroundWindow tanpa parameter.
    let fg = unsafe { GetForegroundWindow() };
    let ada_fg = !fg.0.is_null();
    if ada_fg {
        unsafe { center_stuck_system_dialog(fg) };
    }
    // SAFETY: only reads window state and moves stuck system dialogs.
    unsafe { super::core_c4::sweep_dialogs_if_due() };
    if ada_fg && is_our_window(fg) {
        // flyout dok diatur POP_OPEN; popup sistem sudah tertutup
        if POP_OPEN.get() {
            POP_OPEN.set(false);
            apply_pills(false);
        }
        return;
    }
    let cls: String = if ada_fg { window_class(fg) } else { String::new() };
    // Desktop aktif (klik desktop, Win+D, atau jendela Wallpaper Engine/Lively): pastikan widget tetap tepat di atas desktop!
    let wall_app = ada_fg && super::wallapps::is_wallpaper_app_window(fg);
    let desk_cls = cls == "Progman" || cls == "WorkerW" || cls == DESK_INTERIM_CLASS_NAME || wall_app;
    if DESK_LAYER.get() && ((ada_fg && desk_cls) || (!ada_fg && super::wallapps::wallapps_active())) {
        // Our own desktop window when there is one: while the UWP host runs, Explorer's desktop (which can
        // also get focus) lies below it, and widgets stacked on Explorer's would end up hidden.
        let d = DESK.get();
        pills_to_desk(Some(if d.0.is_null() { fg } else { d }));
    }
    if ada_fg && is_system_flyout(&cls) {
        // Start, Search, Quick Settings, Task View: pil atas disembunyikan selama terbuka.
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
    if ada_fg
        && unsafe { IsWindowVisible(fg) }.as_bool()
        && !unsafe { IsIconic(fg) }.as_bool()
        && !desk_cls
        && cls != "Shell_TrayWnd"
        && cls != "Shell_SecondaryTrayWnd"
    {
        // SAFETY: fr adalah RECT yang hidup selama pemanggilan; ukuran dikirim sesuai struct.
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
        // SAFETY: mi.cbSize diisi sesuai ukuran struct sebelum GetMonitorInfoW.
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
        // Win+D, Win+M, atau minimize: app terakhir diminimalkan lalu desktop aktif. Desktop sengaja dibuka, jadi masa
        // tenang dihentikan dan widget langsung tampil (permintaan pengguna 2026-11-06). Saat app ditutup, jendelanya
        // sudah hilang (IsWindow gagal), jadi masa tenang tetap menahan pil seperti sebelumnya.
        let la = LAST_APP.get();
        let la_minimized = !la.0.is_null()
            && unsafe { IsWindow(Some(la)) }.as_bool()
            && unsafe { IsIconic(la) }.as_bool();
        if QUIET.get() && FG_VALID.get() && ada_fg && desk_cls && la_minimized {
            QUIET.set(false);
            kill_timer(T_QUIET);
        }
    }
    // Masa tenang: transisi sementara (desktop, bilah tugas, tanpa fokus) tidak dicatat.
    if QUIET.get() && !valid {
        return;
    }
    let pop_was = POP_OPEN.get();
    POP_OPEN.set(false);
    let old_rect = FG_RECT.get();
    // SAFETY: kedua RECT hidup selama pemanggilan.
    let same_rect = unsafe { EqualRect(&fr, &old_rect) }.as_bool();
    // Jenis layar penuh untuk notch pintar: video (peramban/pemutar) atau game (selain itu).
    let kind = if fs { fs_kind(fg) } else { 0 };
    let kind_same = kind == super::state::FS_KIND.get();
    super::state::FS_KIND.set(kind);
    if !force && !pop_was && kind_same && valid == FG_VALID.get() && fs == FULLSCREEN.get() && (!valid || same_rect) {
        apply_pills(false); // keadaan fokus sama, tetapi flyout dok mungkin baru ditutup
        return;
    }
    FG_VALID.set(valid);
    FG_RECT.set(fr);
    FULLSCREEN.set(fs);
    // Mode game: kait keyboard membaca GAME_FS. Dengan gamehook=0 (di luar mode shell) kait dilepas selama fullscreen.
    let game_was = GAME_FS.swap(any_fs, std::sync::atomic::Ordering::Relaxed);
    if game_was != any_fs && !GAME_HOOK.get() && !SHELL_MODE.get() {
        if any_fs {
            crate::shell::core_c4b::kb_hook_stop();
            log("mode game: fullscreen, kait keyboard dilepas (gamehook=0)");
        } else {
            crate::shell::core_c4b::kb_hook_start();
            log("game mode: full screen ended, keyboard hook active again");
        }
    }
    if fs {
        // Dock tidak tampil saat fullscreen: lepas buffer dan kecilkan working set.
        release_mem();
        // C++ aethershell.cpp:3949 memanggil TrimWorkingSet(true) langsung (bukan TrimSoon).
        crate::shell::core_c4::trim_working_set(true);
    }
    apply_pills(false);
}

/// Proses yang layar penuhnya dianggap video. `[shell] notchvideoapps` menambah nama exe lain (dipisah koma,
/// tanpa ".exe"). Semua layar penuh lain dianggap game.
const FS_VIDEO_EXES: &[&str] = &[
    "zen", "firefox", "chrome", "msedge", "brave", "opera", "opera_gx", "vivaldi", "librewolf", "floorp",
    "waterfox", "thorium", "chromium", "arc", "vlc", "mpv", "mpc-hc", "mpc-hc64", "mpc-be", "mpc-be64",
    "potplayer", "potplayermini", "potplayermini64", "wmplayer", "applicationframehost", "microsoft.media.player",
    "kodi", "plex", "stremio", "spotify", "netflix", "smplayer", "mpvnet", "celluloid", "obs64",
];

/// Jendela terakhir yang jenisnya sudah dihitung: T_FGPOLL (500 ms) tidak membuka proses berulang selama layar penuh.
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
    // SAFETY: pid lokal; h dari GetForegroundWindow.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid as *mut u32)) };
    if pid == 0 {
        return 2;
    }
    let mut name = String::new();
    // SAFETY: handle proses ditutup sebelum keluar; buffer lokal.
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

/// `ScheduleRefresh()`: jadwalkan penyegaran keadaan fokus 60 ms lagi (timer `T_REFRESH`).
pub fn schedule_refresh() {
    set_timer(T_REFRESH, 60);
}

