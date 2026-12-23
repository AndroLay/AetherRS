// Port `aethershell.cpp:3338-3960` (SetMode s.d. UpdateForeground).
// Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime. Pemilik: H02.
// ShellModeStart/Stop dipanggil dari core_c4b (startup dan keluar). Autostart dipanggil dari menu bila bukan mode shell.
// Tidak ada penulisan `Winlogon\Shell` di rentang ini. ShellModeConfigured hanya membaca.

use super::prelude::*;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows::core::{BSTR, PCSTR};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::System::TaskScheduler::ITaskService;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    ApplicationDocumentLists, IApplicationDocumentLists, IShellItem, SHGetIDListFromObject,
    SHGetKnownFolderPath, ShellExecuteExW, ShellExecuteW, ADLT_RECENT, FOLDERID_Startup,
    KF_FLAG_DEFAULT, SEE_MASK_IDLIST, SHELLEXECUTEINFOW, SIGDN_NORMALDISPLAY,
};

// ---------------------------------------------------------------- konstanta menu (enum CMD_* di C++)
pub const CMD_SMALL: i32 = 100;
pub const CMD_SEARCH: i32 = 101;
pub const CMD_TRAYCLOCK: i32 = 102;
pub const CMD_SEGMENTED: i32 = 103;
pub const CMD_DOCK: i32 = 104;
pub const CMD_CLASSIC: i32 = 105;
pub const CMD_TASKMGR: i32 = 106;
pub const CMD_TBSETTINGS: i32 = 107;
pub const CMD_EXIT: i32 = 108;
pub const CMD_AUTOSTART: i32 = 109;
pub const CMD_SWITCH: i32 = 110;
pub const CMD_SPLIT: i32 = 119;
pub const CMD_APP_OPEN: i32 = 200;
pub const CMD_APP_PIN: i32 = 201;
pub const CMD_APP_CLOSE: i32 = 202;
pub const CMD_APP_SPIN: i32 = 203;
pub const CMD_APP_GROUP: i32 = 204;
pub const CMD_APP_ADMIN: i32 = 205;
pub const CMD_APP_LOC: i32 = 206;
pub const CMD_APP_RULE: i32 = 207;
pub const CMD_WIN0: i32 = 300;
pub const CMD_RECENT0: i32 = 400;
pub const JL_MAX: u32 = 8;

/// CLSID Task Scheduler (`kClsidTaskSched`).
pub const CLSID_TASK_SCHED: GUID = GUID::from_u128(0x0f87369f_a4e5_4cfc_bd3e_73e6154572dd);

// ---------------------------------------------------------------- global (C++ g_mbmp, g_sdWins, dst.)
/// Bitmap ikon menu (`g_mbmp[6]`). Dimiliki modul ini; dibebaskan di `menu_icons`.
pub static MENU_BMP: SyncCell<RefCell<[HBITMAP; 6]>> =
    SyncCell::new(RefCell::new([HBITMAP(std::ptr::null_mut()); 6]));
/// Jendela yang diminimalkan oleh `desk_minimize_all` (`g_sdWins`, batas 64).
pub static SD_WINS: SyncCell<RefCell<Vec<HWND>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Item Jump List (`JL_ITEMS`), paralel dengan `JL_NAMES`.
pub static JL_ITEMS: SyncCell<RefCell<Vec<IShellItem>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static JL_NAMES: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Jendela aplikasi terakhir yang aktif (`g_lastApp`).
pub static LAST_APP: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
/// Thumbnail DWM untuk animasi (`g_thumb`). Crate memakai isize (HTHUMBNAIL tidak ada di windows 0.61.3).
pub static ANIM_THUMB: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
/// Hook WinEvent (`g_hkFg`, `g_hkMin`, `g_hkCloak`, `g_hkLoc`, `g_hkLife`).
pub static HK_WEV_FG: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));
pub static HK_WEV_MIN: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));
pub static HK_WEV_CLOAK: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));
pub static HK_WEV_LOC: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));
pub static HK_WEV_LIFE: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));

// ---------------------------------------------------------------- mode taskbar
/// `SetMode(m)`: simpan mode, sembunyikan taskbar asli, daftarkan AppBar, lalu atur ulang tata letak.
pub fn set_mode(m: i32) {
    MODE.set(m);
    save_settings();
    hide_native_taskbar();
    app_bar_register();
    app_bar_set_pos(); // pub(crate) di core_c3.rs
    relayout();
}

/// AetherRS Settings menyimpan `settings.ini` lalu mengirim `AetherRS.SettingsChanged`: muat ulang dan terapkan
/// tanpa restart shell. Hanya bagian yang berubah yang dibangun ulang (mode bilah, ukuran ikon, tema).
pub fn settings_reload() {
    let (old_mode, old_small, old_theme) = (MODE.get(), SMALL.get(), THEME_PREF.get());
    let old_glass = GLASS.get();
    let relaxed = std::sync::atomic::Ordering::Relaxed;
    let old_sync = super::slideshow::WALL_SYNC.load(relaxed);
    let old_apps = super::wallapps::WALLPAPER_APPS.load(relaxed);
    load_settings();
    if GLASS.get() != old_glass {
        mica_reload_wallpaper_if_changed(true, false);
    }
    if super::slideshow::WALL_SYNC.load(relaxed) && !old_sync {
        super::slideshow::slideshow_refresh(); // brings the Windows wallpaper up to date
    }
    if super::wallapps::WALLPAPER_APPS.load(relaxed) != old_apps {
        super::wallapps::wallapps_settings_changed();
    }
    super::notch::notch_cfg_reset();
    super::notif_worker::apply_settings();
    super::personal::reload();
    if MODE.get() != old_mode {
        set_mode(MODE.get());
    }
    // Always refresh app and Start Search icons so AetherRS-only <-> Side-by-side mode toggles apply live.
    reload_icons();
    crate::shell::start::start_icons_invalidate();
    if THEME_PREF.get() != old_theme {
        load_theme();
        menu_icons();
    }
    load_accent_colors();
    clock_update();
    arm_clock();
    super::widgets::widgets_load();
    GLOW_DIRTY.set(true);
    relayout();
    app_bar_set_pos();
    invalidate_pills(true, true);
    if PANEL_OPEN.get() == PN_CAL && !PAN.get().0.is_null() {
        super::calendar::cal_today();
        let _ = w12_invalidate(PAN.get(), None, false);
    }
    super::slideshow::slideshow_refresh();
    desk_wall_load();
    mica_reload_wallpaper_if_changed(true, true);
    super::cal_sync::sync_async();
    super::notch::notch_invalidate();
    log("settings: settings.ini reloaded");
}

/// Buka AetherRS Settings (aethersettings.exe di folder shell); bila belum terpasang, Settings Windows bagian taskbar.
pub fn open_aether_settings(page: Option<&str>) {
    let exe = format!("{}\\aethersettings.exe", DIR.borrow());
    if std::path::Path::new(&exe).is_file() {
        super::hotkeys::start_aside(&exe, page.map(str::to_string), None);
    } else {
        shell_open("ms-settings:taskbar");
    }
}

// ---------------------------------------------------------------- autostart (menu "Start with Windows")
// Sumber kebenaran: aether-startup.ps1 (shortcut Startup atau tugas "\AetherRS" saat masuk). Shell hanya membaca
// keadaannya saat menu dibuka. PORT: shell tidak lagi menulis autostart (tanpa PowerShell dari Rust).

/// `AutostartTask()`: -1 tidak ada, 0 nonaktif, 1 aktif. Tugas terjadwal "\AetherRS".
pub fn autostart_task() -> i32 {
    let ts: ITaskService = match unsafe {
        CoCreateInstance(&CLSID_TASK_SCHED, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
    } {
        Ok(t) => t,
        Err(_) => return -1,
    };
    let mut r = -1;
    let v = VARIANT::default();
    let root = BSTR::from("\\");
    let name = BSTR::from("AetherRS");
    if unsafe { ts.Connect(&v, &v, &v, &v) }.is_ok() {
        if let Ok(f) = unsafe { ts.GetFolder(&root) } {
            if let Ok(t) = unsafe { f.GetTask(&name) } {
                r = match unsafe { t.Enabled() } {
                    Ok(en) if en.0 != 0 => 1,
                    _ => 0,
                };
            }
        }
    }
    r
}

/// Folder Startup pengguna (setara `SHGetFolderPathW(CSIDL_STARTUP)`).
fn startup_dir() -> Option<String> {
    let p = unsafe { SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None) }.ok()?;
    let s = unsafe { from_pcwstr(p.0) };
    unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
    Some(s)
}

/// `AutostartOn()`: tugas aktif, atau shortcut ada dan tidak dinonaktifkan di StartupApproved.
pub fn autostart_on() -> bool {
    if autostart_task() == 1 {
        return true;
    }
    let Some(dir) = startup_dir() else {
        return false;
    };
    let lnk = format!("{}\\AetherRS.lnk", dir);
    if !std::path::Path::new(&lnk).exists() {
        return false;
    }
    // StartupApproved: byte pertama ganjil (03) = dinonaktifkan; tidak ada nilai = aktif
    let mut b = [0u8; 12];
    let mut cb: u32 = b.len() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder"),
            w!("AetherRS.lnk"),
            RRF_RT_REG_BINARY,
            None,
            Some(b.as_mut_ptr() as *mut c_void),
            Some(&mut cb),
        )
    };
    if rc != ERROR_SUCCESS || cb == 0 {
        return true;
    }
    (b[0] & 1) == 0
}

/// `ShellModeConfigured()`: HKCU Winlogon\Shell memuat aetherboot.exe. Hanya membaca.
pub fn shell_mode_configured() -> bool {
    crate::reg::get_string(r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "Shell")
        .map(|v| v.to_lowercase().contains("aetherboot.exe"))
        .unwrap_or(false)
}

// PORT: `AutostartScript` dan `AutostartSet` (C++ aethershell.cpp:3524) dihapus. Keduanya menjalankan
// powershell.exe dengan aether-startup.ps1, dan shell Rust tidak lagi menjalankan PowerShell. Ubah autostart
// secara manual lewat aether-startup.ps1 di luar shell. Item menu abu-abu dan hanya menampilkan keadaan.

/// Synchronize Windows 11 immersive popup menu theme (dark rounded vs light rounded) via uxtheme ordinals 135/136.
pub fn sync_popup_menu_theme(dark: bool) {
    type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemesFn = unsafe extern "system" fn();
    unsafe {
        let Ok(hmod) = windows::Win32::System::LibraryLoader::LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(p_set) = GetProcAddress(hmod, PCSTR(135usize as *const u8)) {
            let f: SetPreferredAppModeFn = std::mem::transmute(p_set);
            // 2 = ForceDark, 3 = ForceLight (matches AetherRS LIGHT/dark theme even if Windows theme differs).
            let _ = f(if dark { 2 } else { 3 });
        }
        if let Some(p_flush) = GetProcAddress(hmod, PCSTR(136usize as *const u8)) {
            let f: FlushMenuThemesFn = std::mem::transmute(p_flush);
            f();
        }
    }
}

// ---------------------------------------------------------------- ikon menu (glyph Segoe MDL2)
/// Render a crisp 32-bit 16x16 Fluent glyph bitmap using the active theme's ink color (or explicit color).
pub fn glyph_bitmap_colored(g: u16, color: D2D1_COLOR_F) -> HBITMAP {
    let sz = s(16.0);
    let mut bi: BITMAPINFO = unsafe { zeroed() };
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = sz;
    bi.bmiHeader.biHeight = -sz; // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hb = match unsafe { CreateDIBSection(None, &bi, DIB_RGB_COLORS, &mut bits, None, 0) } {
        Ok(h) if !h.0.is_null() => h,
        _ => return HBITMAP(std::ptr::null_mut()),
    };
    let dc = unsafe { CreateCompatibleDC(None) };
    let old = unsafe { SelectObject(dc, HGDIOBJ(hb.0)) };
    let rect = RECT { left: 0, top: 0, right: sz, bottom: sz };
    let rt = RT.borrow().as_ref().cloned();
    if let Some(rt) = rt {
        if unsafe { rt.BindDC(dc, &rect) }.is_ok() {
            unsafe {
                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            }
            let f = sz as f32;
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), f / 2.0, f / 2.0, f, color, 1.0);
            let _ = unsafe { rt.EndDraw(None, None) };
        }
    }
    unsafe {
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
    }
    hb
}

/// `GlyphBitmap(g)`: bitmap 32 bit 16x16 berisi satu glyph ikon menu, otomatis cocok dengan tema gelap/terang.
pub fn glyph_bitmap(g: u16) -> HBITMAP {
    let ink = if LIGHT.get() {
        rgba(32, 32, 32, 1.0)
    } else {
        rgba(238, 241, 248, 1.0)
    };
    glyph_bitmap_colored(g, ink)
}

/// `MenuIcons()`: ganti bitmap `MENU_BMP` dengan glyph baru (bitmap lama dihapus).
pub fn menu_icons() {
    sync_popup_menu_theme(!LIGHT.get());
    const GL: [u16; 6] = [0xE8A9, 0xE721, 0xE7F4, 0xE9D9, 0xE713, 0xE7E8];
    let mut bmp = MENU_BMP.borrow_mut();
    for (i, g) in GL.iter().enumerate() {
        if !bmp[i].0.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(bmp[i].0)) };
        }
        bmp[i] = glyph_bitmap(*g);
    }
}

/// `SetItemBitmap(m, id, byPos, hb)`: pasang bitmap pada item menu (hasil diabaikan, seperti C++).
pub fn set_item_bitmap(m: HMENU, id: u32, by_pos: bool, hb: HBITMAP) {
    let mut mi: MENUITEMINFOW = unsafe { zeroed() };
    mi.cbSize = size_of::<MENUITEMINFOW>() as u32;
    mi.fMask = MIIM_BITMAP;
    mi.hbmpItem = hb;
    let _ = unsafe { SetMenuItemInfoW(m, id, by_pos, &mi) };
}

// ---------------------------------------------------------------- menu utama (klik kanan)
/// Gabungkan flag menu: `base` ditambah `extra` bila `on`.
fn menu_flags(base: MENU_ITEM_FLAGS, extra: MENU_ITEM_FLAGS, on: bool) -> MENU_ITEM_FLAGS {
    if on {
        MENU_ITEM_FLAGS(base.0 | extra.0)
    } else {
        base
    }
}

/// `MainMenu(owner, pt, fromTop)`: menu utama AetherRS (klik kanan taskbar atau desktop).
pub fn main_menu(owner: HWND, pt: POINT, from_top: bool) {
    let (Ok(m), Ok(sub)) = (unsafe { CreatePopupMenu() }, unsafe { CreatePopupMenu() }) else {
        return;
    };
    let mode = MODE.get();
    let _ = unsafe {
        crate::lang::AppendMenuW(
            sub,
            menu_flags(MF_STRING, MF_CHECKED, mode == MODE_SEGMENTED),
            CMD_SEGMENTED as usize,
            w!("Segmented"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(sub, menu_flags(MF_STRING, MF_CHECKED, mode == MODE_DOCK), CMD_DOCK as usize, w!("Dock"))
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            sub,
            menu_flags(MF_STRING, MF_CHECKED, mode == MODE_CLASSIC),
            CMD_CLASSIC as usize,
            w!("Classic"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            sub,
            menu_flags(MF_STRING, MF_CHECKED, mode == super::state::MODE_SPLIT),
            CMD_SPLIT as usize,
            w!("Top bar and dock"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, SMALL.get()),
            CMD_SMALL as usize,
            w!("Small taskbar buttons"),
        )
    };
    let _ = unsafe {
        crate::lang::AppendMenuW(m, menu_flags(MF_STRING, MF_CHECKED, SEARCH.get()), CMD_SEARCH as usize, w!("Search"))
    };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("Taskbar modes")) };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, TRAY_CLOCK.get()),
            CMD_TRAYCLOCK as usize,
            w!("Clock on taskbar"),
        )
    };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let editing_wg = super::widgets::wg_is_edit_mode();
    let edit_lbl = if editing_wg { w!("Done editing") } else { w!("Edit") };
    let _ = unsafe {
        crate::lang::AppendMenuW(
            m,
            menu_flags(MF_STRING, MF_CHECKED, editing_wg),
            super::widgets::WG_DESK_CMD_BASE as usize + 2, // CMD_DESK_LOCK -> wg_toggle_edit_mode
            edit_lbl,
        )
    };
    super::widgets::wg_append_desktop_menu(m);
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, CMD_TASKMGR as usize, w!("Task Manager")) };
    let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, CMD_TBSETTINGS as usize, w!("AetherRS (Home & Settings)")) };
    let mb = *MENU_BMP.borrow();
    set_item_bitmap(m, CMD_SMALL as u32, false, mb[0]);
    set_item_bitmap(m, CMD_SEARCH as u32, false, mb[1]);
    set_item_bitmap(m, 2, true, mb[2]);
    set_item_bitmap(m, CMD_TASKMGR as u32, false, mb[3]);
    set_item_bitmap(m, CMD_TBSETTINGS as u32, false, mb[4]);
    let cmd = track_menu(m, owner, pt, from_top);
    let _ = unsafe { DestroyMenu(m) };
    if super::widgets::wg_handle_desktop_cmd(cmd) {
        return;
    }
    match cmd {
        CMD_SMALL => {
            SMALL.set(!SMALL.get());
            save_settings();
            reload_icons();
            relayout();
            app_bar_set_pos(); // pub(crate) di core_c3.rs:1566
        }
        CMD_SEARCH => {
            SEARCH.set(!SEARCH.get());
            save_settings();
            relayout();
        }
        CMD_TRAYCLOCK => {
            TRAY_CLOCK.set(!TRAY_CLOCK.get());
            save_settings();
            relayout();
        }
        CMD_SEGMENTED => set_mode(MODE_SEGMENTED),
        CMD_DOCK => set_mode(MODE_DOCK),
        CMD_CLASSIC => set_mode(MODE_CLASSIC),
        CMD_SPLIT => set_mode(super::state::MODE_SPLIT),
        CMD_TASKMGR => {
            crate::apps::launch_taskmgr(None);
        }
        CMD_TBSETTINGS => open_aether_settings(Some("--page=home")),
        _ => {}
    }
}

// ---------------------------------------------------------------- jump list "Terbaru" (Fase 7 Task 5)
// Dokumen terbaru dari ApplicationDocumentLists untuk AUMID app dok. Dibaca saat menu klik kanan dibuka dan
// dilepas setelah menu tertutup (jump_list_free dipanggil di akhir app_menu).

/// `JumpListFree()`: lepaskan item jump list (Drop `IShellItem` melepas referensi COM).
pub fn jump_list_free() {
    JL_ITEMS.borrow_mut().clear();
    JL_NAMES.borrow_mut().clear();
}

/// `JumpListLoad(aumid)`: muat hingga `JL_MAX` dokumen terbaru untuk AUMID. Kosong bila AUMID kosong atau COM gagal.
pub fn jump_list_load(aumid: &str) {
    jump_list_free();
    if aumid.is_empty() {
        return;
    }
    let adl: IApplicationDocumentLists =
        match unsafe { CoCreateInstance(&ApplicationDocumentLists, None::<&IUnknown>, CLSCTX_INPROC_SERVER) } {
            Ok(v) => v,
            Err(_) => return,
        };
    let wid = to_wide_z(aumid);
    // SAFETY: wid NUL-terminated dan hidup selama pemanggilan.
    if unsafe { adl.SetAppID(pcw(&wid)) }.is_err() {
        return;
    }
    let arr: IObjectArray = match unsafe { adl.GetList::<IObjectArray>(ADLT_RECENT, JL_MAX) } {
        Ok(v) => v,
        Err(_) => return,
    };
    let n = unsafe { arr.GetCount() }.unwrap_or(0);
    let mut items = JL_ITEMS.borrow_mut();
    let mut names = JL_NAMES.borrow_mut();
    for i in 0..n {
        if items.len() >= JL_MAX as usize {
            break;
        }
        let it: IShellItem = match unsafe { arr.GetAt::<IShellItem>(i) } {
            Ok(v) => v,
            Err(_) => continue,
        };
        // SAFETY: string COM dari GetDisplayName dibebaskan dengan CoTaskMemFree di bawah.
        let Ok(p) = (unsafe { it.GetDisplayName(SIGDN_NORMALDISPLAY) }) else {
            continue;
        };
        if p.0.is_null() {
            continue;
        }
        // SAFETY: p.0 menunjuk string NUL-terminated dari COM.
        let nama = unsafe { from_pcwstr(p.0 as *const u16) };
        names.push(copy_wide(&nama, 260));
        // SAFETY: p.0 berasal dari GetDisplayName dan belum dibebaskan.
        unsafe { CoTaskMemFree(Some(p.0 as *const c_void)) };
        items.push(it);
    }
}

/// `JumpListOpen(owner, item)`: buka dokumen terbaru lewat PIDL item (`SEE_MASK_IDLIST`).
/// Item tetap dimiliki `JL_ITEMS`.
pub fn jump_list_open(owner: HWND, item: &IShellItem) {
    // SAFETY: item hidup selama pemanggilan; pidl dibebaskan di bawah dengan CoTaskMemFree.
    let pidl = match unsafe { SHGetIDListFromObject(item) } {
        Ok(p) if !p.is_null() => p,
        _ => return,
    };
    // SAFETY: struct SHELLEXECUTEINFOW berupa POD; nol adalah nilai awal yang sama seperti `= {}` di C.
    let mut sei: SHELLEXECUTEINFOW = unsafe { zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_IDLIST;
    sei.hwnd = owner;
    sei.nShow = SW_SHOWNORMAL.0;
    sei.lpIDList = pidl as *mut c_void;
    // SAFETY: sei dan pidl hidup selama pemanggilan ShellExecuteExW.
    let _ = unsafe { ShellExecuteExW(&mut sei) };
    // SAFETY: pidl dari SHGetIDListFromObject, dibebaskan sekali di sini.
    unsafe { CoTaskMemFree(Some(pidl as *const c_void)) };
}

/// Tambah item menu dengan teks dinamis. String wide NUL-terminated dibuat di sini; AppendMenuW menyalinnya.
fn append_text(m: HMENU, flags: MENU_ITEM_FLAGS, id: i32, text: &str) {
    let wt = to_wide_z(text);
    // SAFETY: wt NUL-terminated dan hidup selama pemanggilan.
    let _ = unsafe { crate::lang::AppendMenuW(m, flags, id as usize, pcw(&wt)) };
}

/// `AppMenu(owner, pt, ai)`: menu klik kanan app di bilah (jendela, jump list "Terbaru", sematkan, tutup).
/// PORT: `property_store_aumid` di core_c1.rs harus dibuat `pub(crate)` oleh integrator (sekarang `fn` privat).
pub fn app_menu(owner: HWND, pt: POINT, ai: i32) {
    // Salinan app: daftar APPS bisa berubah selama menu terbuka. App tidak punya Clone, field disalin manual.
    let snap = {
        let apps = APPS.borrow();
        let Some(a) = usize::try_from(ai).ok().and_then(|i| apps.get(i)) else {
            return;
        };
        App {
            aumid: a.aumid.clone(),
            exe: a.exe.clone(),
            launch: a.launch.clone(),
            icon_name: a.icon_name.clone(),
            name: a.name.clone(),
            pin: a.pin,
            spin: a.spin,
            wins: a.wins.clone(),
            fg: a.fg,
            flash: a.flash,
            ..Default::default()
        }
    };
    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let nwin = snap.wins.len();
    let nw = nwin.min(12);
    for (i, &hw) in snap.wins.iter().take(nw).enumerate() {
        // C: GetWindowTextW ke buffer 90; judul > 60 karakter dipotong 57 + "..."; judul kosong memakai nama app.
        let mut buf = [0u16; 90];
        // SAFETY: buf hidup selama pemanggilan; hw adalah jendela app yang masih dicatat.
        let n = unsafe { GetWindowTextW(hw, &mut buf) }.clamp(0, 89) as usize;
        let mut t: Vec<u16> = buf[..n].to_vec();
        if t.len() > 60 {
            t.truncate(57);
            t.extend("...".encode_utf16());
        }
        let judul = String::from_utf16_lossy(&t);
        let label = if judul.is_empty() { snap.name.as_str() } else { judul.as_str() };
        append_text(m, MF_STRING, CMD_WIN0 + i as i32, label);
    }
    if nw > 0 {
        // SAFETY: separator tidak memakai teks (lpnewitem null), sama seperti nullptr di C.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    // Jump list "Terbaru": AUMID dari app; bila kosong, dari jendela pertama. Tanpa AUMID, bagian ini dilewati.
    let mut aumid = snap.aumid.clone();
    if aumid.is_empty() && nw > 0 {
        // SAFETY: hwnd jendela pertama app yang masih dicatat.
        if let Ok(ps) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(snap.wins[0]) } {
            aumid = copy_wide(&property_store_aumid(&ps), 256);
        }
    }
    jump_list_load(&aumid);
    let jl: Vec<String> = JL_NAMES.borrow().iter().cloned().collect();
    let jl_n = jl.len();
    if jl_n > 0 {
        // SAFETY: "Terbaru" adalah literal wide; item abu-abu (MF_GRAYED) tanpa perintah.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING | MF_GRAYED, 0, w!("Recent")) };
        for (i, name) in jl.iter().enumerate() {
            // C: '&' digandakan agar tidak menjadi tanda mnemonik menu; batas 598 karakter.
            let mut t: Vec<u16> = Vec::new();
            for u in name.encode_utf16() {
                if t.len() >= 598 {
                    break;
                }
                if u == u16::from(b'&') {
                    t.push(u);
                }
                t.push(u);
            }
            t.push(0);
            // SAFETY: t NUL-terminated dan hidup selama pemanggilan.
            let _ = unsafe { crate::lang::AppendMenuW(m, MF_STRING, (CMD_RECENT0 + i as i32) as usize, pcw(&t)) };
        }
        // SAFETY: separator tanpa teks.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    // 2026-11-15: menu dilengkapi (admin, sematkan Start, grup segmented, lokasi file), label Bahasa Indonesia.
    let ident = if snap.aumid.is_empty() { snap.launch.clone() } else { snap.aumid.clone() };
    let packaged = snap.aumid.contains('!');
    if !snap.launch.is_empty() {
        let nama = if snap.name.is_empty() { "Open" } else { snap.name.as_str() };
        append_text(m, MF_STRING, CMD_APP_OPEN, nama);
        if !packaged && !snap.exe.is_empty() {
            append_text(m, MF_STRING, CMD_APP_ADMIN, "Run as administrator");
        }
        // SAFETY: separator tanpa teks.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
    }
    if !snap.launch.is_empty() || snap.pin >= 0 {
        let teks = if snap.pin >= 0 { "Unpin from taskbar" } else { "Pin to taskbar" };
        append_text(m, MF_STRING, CMD_APP_PIN, teks);
    }
    if !ident.is_empty() {
        let teks = if snap.spin > 0 { "Unpin from Start" } else { "Pin to Start" };
        append_text(m, MF_STRING, CMD_APP_SPIN, teks);
    }
    if MODE.get() == MODE_SEGMENTED && snap.pin >= 0 {
        let teks = if snap.pin == 0 { "Move to right group" } else { "Move to left group" };
        append_text(m, MF_STRING, CMD_APP_GROUP, teks);
    }
    if !snap.exe.is_empty() {
        append_text(m, MF_STRING, CMD_APP_LOC, "Open file location");
    }
    let ruled = super::personal::rule_of(&snap.exe).is_some();
    if !snap.exe.is_empty() && (nwin > 0 || ruled) {
        append_text(m, menu_flags(MF_STRING, MF_CHECKED, ruled), CMD_APP_RULE, "Always open like this");
    }
    if nwin > 0 {
        // SAFETY: separator tanpa teks.
        let _ = unsafe { crate::lang::AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()) };
        let teks = if nwin > 1 { "Close all windows" } else { "Close window" };
        append_text(m, MF_STRING, CMD_APP_CLOSE, teks);
    }
    let cmd = track_menu(m, owner, pt, false);
    // SAFETY: m dibuat CreatePopupMenu di atas dan belum dihancurkan.
    let _ = unsafe { DestroyMenu(m) };
    if cmd >= CMD_RECENT0 && cmd < CMD_RECENT0 + jl_n as i32 {
        let item = JL_ITEMS.borrow().get((cmd - CMD_RECENT0) as usize).cloned();
        if let Some(item) = item {
            jump_list_open(owner, &item);
        }
    } else if cmd >= CMD_WIN0 && cmd < CMD_WIN0 + nw as i32 {
        let hw = snap.wins[(cmd - CMD_WIN0) as usize];
        // SAFETY: IsWindow aman untuk handle apa pun.
        if unsafe { IsWindow(Some(hw)) }.as_bool() {
            activate_window(hw);
        }
    } else if cmd == CMD_APP_OPEN {
        launch_app(&snap.launch);
    } else if cmd == CMD_APP_CLOSE {
        for &hw in &snap.wins {
            // SAFETY: IsWindow dicek dulu; PostMessageW dengan SC_CLOSE sama seperti C.
            if unsafe { IsWindow(Some(hw)) }.as_bool() {
                let _ = unsafe { PostMessageW(Some(hw), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) };
            }
        }
    } else if cmd == CMD_APP_RULE {
        let on = super::personal::rule_toggle(&snap.exe, snap.wins.first().copied().unwrap_or_default());
        hk_toast(if on { "This app now always opens in this place" } else { "This app opens where it likes again" }, 0xE73F);
    } else if cmd == CMD_APP_PIN {
        toggle_pin(&snap);
    } else if cmd == CMD_APP_SPIN {
        start_pin_toggle_ident(&ident);
    } else if cmd == CMD_APP_GROUP {
        if let Some(i) = app_index_by_identity(&snap) {
            {
                let mut apps = APPS.borrow_mut();
                if apps[i].pin >= 0 {
                    apps[i].pin = 1 - apps[i].pin.min(1);
                }
            }
            save_apps();
            relayout();
        }
    } else if cmd == CMD_APP_ADMIN {
        let wexe = to_wide_z(&snap.exe);
        // SAFETY: wexe hidup selama pemanggilan; verba "runas" memunculkan UAC.
        unsafe {
            ShellExecuteW(None, w!("runas"), pcw(&wexe), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    } else if cmd == CMD_APP_LOC {
        if let Some((dir, _)) = snap.exe.rsplit_once('\\') {
            open_folder_window(dir);
        }
    }
    jump_list_free();
}


