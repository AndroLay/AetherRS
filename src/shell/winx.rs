//! Sumber: w12winx.inc (seluruh file, 115 baris). Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime. Pemilik: T10.
//! Deviasi: `WinXMenu(owner)` menjadi `winx_menu(Option<HWND>)` (None = Win+X, pakai `winx_start_owner`). `WinXOpen` mengembalikan `isize` (INT_PTR).
use super::prelude::*;
use windows::Win32::UI::Shell::ShellExecuteW;

// Sumber: enum di w12winx.inc baris 6–10 (nilai sama dengan C).
pub const WX_APPS: i32 = 1;
pub const WX_POWER_OPTS: i32 = 2;
pub const WX_EVENTS: i32 = 3;
pub const WX_SYSTEM: i32 = 4;
pub const WX_DEVMGR: i32 = 5;
pub const WX_NETWORK: i32 = 6;
pub const WX_DISK: i32 = 7;
pub const WX_COMPMGMT: i32 = 8;
pub const WX_TERMINAL: i32 = 9;
pub const WX_TERMINAL_ADMIN: i32 = 10;
pub const WX_TASKMGR: i32 = 11;
pub const WX_SETTINGS: i32 = 12;
pub const WX_EXPLORER: i32 = 13;
pub const WX_SEARCH: i32 = 14;
pub const WX_RUN: i32 = 15;
pub const WX_DESKTOP: i32 = 16;
pub const WX_SWITCH: i32 = 17;
/// WX_PWR_BASE + kode StartPowerDo: 1 Tidur, 2 Mulai ulang, 3 Matikan, 4 Keluar.
pub const WX_PWR_BASE: i32 = 100;

/// `WinXOpen` (w12winx.inc 14–18). ShellExecuteW dengan hasil isize (di atas 32 berarti berhasil).
/// `ms-settings:` tanpa verb lewat `shell_open` (tanpa Explorer), hasilnya 33.
fn winx_open(file: &str, verb: Option<&str>) -> isize {
    if verb.is_none() && crate::apps::open_builtin(file, None) {
        return 33;
    }
    if verb.is_none() && file.get(..12).map_or(false, |p| p.eq_ignore_ascii_case("ms-settings:")) {
        shell_open(file);
        return 33;
    }
    let f = to_wide_z(file);
    let v = verb.map(to_wide_z);
    let vp = match &v {
        Some(w) => pcw(w),
        None => PCWSTR::null(),
    };
    // SAFETY: f dan v hidup sampai pemanggilan selesai; string berakhir NUL.
    unsafe { ShellExecuteW(None, vp, pcw(&f), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL).0 as isize }
}

/// `WinXTerminal` (w12winx.inc 22–26). Hanya wt.exe. PORT: fallback powershell.exe (C++) dihapus, shell tidak
/// menjalankan PowerShell. Bila wt.exe tidak ada, item ini tidak membuka apa pun.
fn winx_terminal(verb: Option<&str>) {
    let _ = winx_open("wt.exe", verb);
}

/// `WinXRun` (w12winx.inc 28–50).
fn winx_run(cmd: i32) {
    if cmd > WX_PWR_BASE && cmd <= WX_PWR_BASE + 6 {
        start_power_do(cmd - WX_PWR_BASE);
        return;
    }
    match cmd {
        WX_APPS => {
            winx_open("ms-settings:appsfeatures", None);
        }
        WX_POWER_OPTS => {
            winx_open("ms-settings:powersleep", None);
        }
        WX_EVENTS => {
            winx_open("eventvwr.msc", None);
        }
        WX_SYSTEM => {
            winx_open("ms-settings:about", None);
        }
        WX_DEVMGR => {
            winx_open("devmgmt.msc", None);
        }
        WX_NETWORK => {
            winx_open("ms-settings:network", None);
        }
        WX_DISK => {
            winx_open("diskmgmt.msc", None);
        }
        WX_COMPMGMT => {
            winx_open("compmgmt.msc", None);
        }
        WX_TERMINAL => winx_terminal(None),
        WX_TERMINAL_ADMIN => winx_terminal(Some("runas")),
        WX_TASKMGR => {
            crate::apps::launch_taskmgr(None);
        }
        WX_SETTINGS => {
            winx_open("ms-settings:", None);
        }
        WX_EXPLORER => {
            // Sama dengan Win+E: aetherfiles bila ada. explorer.exe langsung dapat menyalakan shell Explorer di mode shell.
            super::core_c3b::open_folder_window("");
        }
        WX_SEARCH => {
            // Sama dengan Win+S. SAFETY: PostMessageW ke jendela shell dengan WPARAM bilangan bulat biasa.
            let _ = unsafe {
                PostMessageW(
                    Some(MSG.get()),
                    WM_WINKEY,
                    WPARAM(W12_STARTKEY_SEARCH as usize),
                    LPARAM(0),
                )
            };
        }
        WX_RUN => shell_key(b'R' as i32),
        WX_DESKTOP => show_desktop_toggle(),
        WX_SWITCH => shell_switch_to_windows(None),
        _ => {}
    }
}

/// `WinXAnchor` (w12winx.inc 53–66). Tepi kiri dan tepi atas pil tombol Start yang tampil;
/// tanpa tombol Start: sudut kiri bawah area kerja.
fn winx_anchor() -> POINT {
    {
        let n = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        for it in items.iter().take(n) {
            if it.ty == IT_START && it.pill >= 0 && it.pill < NBOTTOM {
                if let Some(pl) = pills.get(it.pill as usize) {
                    if pl.shown {
                        return POINT {
                            x: pl.x + it.x as i32,
                            y: if super::core_c2::bar_on_top() { pl.y + pl.ht } else { pl.y },
                        };
                    }
                }
            }
        }
    }
    let mut work = RECT::default();
    // SAFETY: work adalah RECT yang hidup selama pemanggilan (SPI_GETWORKAREA mengisi RECT).
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    POINT { x: work.left, y: if super::core_c2::bar_on_top() { work.top } else { work.bottom } }
}

/// `WinXStartOwner` (w12winx.inc 70–78). Pemilik menu Win+X: HWND pil tombol Start bila tampil;
/// jika tidak, `MSG`. `MSG` tidak pernah ditampilkan, jadi SetForegroundWindow padanya gagal.
/// Dipakai juga oleh snap.rs (WAJIB persis nama dan signature ini).
pub fn winx_start_owner() -> HWND {
    {
        let n = NITEMS.get().max(0) as usize;
        let items = ITEMS.borrow();
        let pills = PILLS.borrow();
        for it in items.iter().take(n) {
            if it.ty == IT_START && it.pill >= 0 && it.pill < NBOTTOM {
                if let Some(pl) = pills.get(it.pill as usize) {
                    if pl.shown && !pl.h.0.is_null() {
                        return pl.h;
                    }
                }
            }
        }
    }
    MSG.get()
}

/// Tambah satu item teks ke menu (AppendMenuW, teks UTF-16 berakhir NUL).
fn winx_item(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let w = to_wide_z(text);
    // SAFETY: menu adalah handle menu yang valid; w hidup sampai pemanggilan selesai.
    let _ = unsafe { crate::lang::AppendMenuW(menu, flags, id, pcw(&w)) };
}

/// Tambah pemisah ke menu.
fn winx_sep(menu: HMENU) {
    // SAFETY: menu adalah handle menu yang valid dari CreatePopupMenu.
    let _ = unsafe { crate::lang::AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
}

/// `WinXMenu` (w12winx.inc 82–115). `owner`: jendela yang diklik (klik kanan tombol Start), atau None
/// untuk Win+X (dipakai `winx_start_owner`). Urutan dan perintah sama dengan C.
pub fn winx_menu(owner: Option<HWND>) {
    super::desk_menu_ui::desk_menu_close();
    let owner = owner.unwrap_or_else(winx_start_owner);
    // SAFETY: m dan pw dibuat di sini; m dihancurkan di bawah (ikut menghancurkan submenu pw).
    let m = match unsafe { CreatePopupMenu() } {
        Ok(h) => h,
        Err(_) => return,
    };
    let pw = match unsafe { CreatePopupMenu() } {
        Ok(h) => h,
        Err(_) => {
            // SAFETY: m adalah handle menu yang baru dibuat dan belum dipakai.
            let _ = unsafe { DestroyMenu(m) };
            return;
        }
    };
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 4) as usize, "Sign out");
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 1) as usize, "Sleep");
    if crate::updates::pending::ready() {
        winx_item(pw, MF_STRING, (WX_PWR_BASE + 5) as usize, "Update and restart");
        winx_item(pw, MF_STRING, (WX_PWR_BASE + 6) as usize, "Update and shut down");
    }
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 2) as usize, "Restart");
    winx_item(pw, MF_STRING, (WX_PWR_BASE + 3) as usize, "Shut down");
    winx_item(m, MF_STRING, WX_APPS as usize, "Installed apps");
    winx_item(m, MF_STRING, WX_POWER_OPTS as usize, "Power Options");
    winx_item(m, MF_STRING, WX_EVENTS as usize, "Event Viewer");
    winx_item(m, MF_STRING, WX_SYSTEM as usize, "System");
    winx_item(m, MF_STRING, WX_DEVMGR as usize, "Device Manager");
    winx_item(m, MF_STRING, WX_NETWORK as usize, "Network Connections");
    winx_item(m, MF_STRING, WX_DISK as usize, "Disk Management");
    winx_item(m, MF_STRING, WX_COMPMGMT as usize, "Computer Management");
    winx_sep(m);
    winx_item(m, MF_STRING, WX_TERMINAL as usize, "Terminal");
    winx_item(m, MF_STRING, WX_TERMINAL_ADMIN as usize, "Terminal (Admin)");
    winx_sep(m);
    winx_item(m, MF_STRING, WX_TASKMGR as usize, "Task Manager");
    winx_item(m, MF_STRING, WX_SETTINGS as usize, "Settings");
    winx_item(m, MF_STRING, WX_EXPLORER as usize, "File Explorer");
    winx_item(m, MF_STRING, WX_SEARCH as usize, "Search");
    winx_item(m, MF_STRING, WX_RUN as usize, "Run");
    winx_sep(m);
    // MF_POPUP: id berisi handle submenu daya.
    winx_item(m, MF_POPUP, pw.0 as usize, "Shut down or sign out");
    winx_item(m, MF_STRING, WX_DESKTOP as usize, "Desktop");
    let cmd = track_menu(m, owner, winx_anchor(), false);
    // SAFETY: m masih handle menu yang valid; dihancurkan sekali di sini.
    let _ = unsafe { DestroyMenu(m) };
    winx_run(cmd);
}

// ---------------------------------------------------------------- Win+V Clipboard History & Win+. Emoji Picker

const CF_UNICODETEXT_ID: u32 = 13;
const CLIP_MAX_CHARS: usize = 32_768;

/// Pure helper: format clipboard text as a compact single-line menu label (`&` escaped to `&&`).
pub fn clip_preview(text: &str) -> String {
    let mut one_line = String::new();
    let mut prev_ws = false;
    for ch in text.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                one_line.push(' ');
                prev_ws = true;
            }
        } else {
            one_line.push(ch);
            prev_ws = false;
        }
        if one_line.chars().count() >= 48 {
            break;
        }
    }
    if text.trim().chars().count() > 48 {
        one_line.push('\u{2026}');
    }
    one_line.replace('&', "&&")
}

/// Pure helper: push a clipboard entry to the front of history (deduplicated, capped at `max_items`).
pub fn clip_history_push(hist: &mut Vec<String>, text: String, max_items: usize) {
    if text.trim().is_empty() || text.len() > CLIP_MAX_CHARS || max_items == 0 {
        return;
    }
    hist.retain(|s| s != &text);
    hist.insert(0, text);
    if hist.len() > max_items {
        hist.truncate(max_items);
    }
}

fn write_clipboard_text(text: &str) -> bool {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let wide = to_wide_z(text);
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = if let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let p = GlobalLock(hg) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                let _ = GlobalUnlock(hg);
                SetClipboardData(CF_UNICODETEXT_ID, Some(HANDLE(hg.0))).is_ok()
            } else {
                false
            }
        } else {
            false
        };
        let _ = CloseClipboard();
        ok
    }
}

fn cursor_or_anchor() -> POINT {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        pt
    } else {
        winx_anchor()
    }
}

/// `Win+V` lightweight native Clipboard History popup (shares `cliphist` in-memory history; zero Explorer dependency).
pub fn clipboard_history_menu() {
    super::desk_menu_ui::desk_menu_close();
    super::cliphist::ch_on_update();
    let items: Vec<String> = super::cliphist::ch_items().into_iter().take(15).collect();
    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    const ID_CLEAR: usize = 900;
    if items.is_empty() {
        winx_item(m, MF_STRING | MF_GRAYED, 0, "Clipboard history is empty");
    } else {
        for (i, s) in items.iter().enumerate() {
            let lbl = format!("{}.  {}", i + 1, clip_preview(s));
            winx_item(m, MF_STRING, i + 1, &lbl);
        }
        winx_sep(m);
        winx_item(m, MF_STRING, ID_CLEAR, "Clear clipboard history");
    }
    let cmd = track_menu(m, winx_start_owner(), cursor_or_anchor(), true);
    let _ = unsafe { DestroyMenu(m) };
    if cmd == ID_CLEAR as i32 {
        super::cliphist::ch_clear();
        notch_alert("Clipboard history cleared", 0xE74D, false, 2000);
    } else if cmd >= 1 && (cmd as usize) <= items.len() {
        let picked = &items[cmd as usize - 1];
        if write_clipboard_text(picked) {
            notch_alert("Copied to clipboard (Ctrl+V to paste)", 0xE77F, false, 2200);
        }
    }
}

/// `Win+.` lightweight native Emoji Picker popup (works in Full Shell mode without TextInputHost/Explorer).
pub fn emoji_picker_menu() {
    super::desk_menu_ui::desk_menu_close();
    const GROUPS: &[(&str, &[(&str, &str)])] = &[
        (
            "Smileys",
            &[
                ("\u{1F600}", "Grinning"),
                ("\u{1F602}", "Laughing"),
                ("\u{1F60A}", "Smiling"),
                ("\u{1F60D}", "Heart eyes"),
                ("\u{1F914}", "Thinking"),
                ("\u{1F60E}", "Cool"),
                ("\u{1F622}", "Crying"),
                ("\u{1F62D}", "Sobbing"),
            ],
        ),
        (
            "Hands & Gestures",
            &[
                ("\u{1F44D}", "Thumbs up"),
                ("\u{1F44E}", "Thumbs down"),
                ("\u{1F44F}", "Clapping"),
                ("\u{1F64F}", "Folded hands"),
                ("\u{1F44B}", "Waving"),
                ("\u{1F4AA}", "Flexed bicep"),
                ("\u{270C}\u{FE0F}", "Peace"),
                ("\u{1F91D}", "Handshake"),
            ],
        ),
        (
            "Hearts & Celebration",
            &[
                ("\u{2764}\u{FE0F}", "Red heart"),
                ("\u{1F525}", "Fire"),
                ("\u{2728}", "Sparkles"),
                ("\u{1F389}", "Party popper"),
                ("\u{1F680}", "Rocket"),
                ("\u{2B50}", "Star"),
                ("\u{1F4AF}", "100"),
                ("\u{1F3C6}", "Trophy"),
            ],
        ),
        (
            "Symbols & Arrows",
            &[
                ("\u{2705}", "Check mark"),
                ("\u{274C}", "Cross mark"),
                ("\u{26A0}\u{FE0F}", "Warning"),
                ("\u{2139}\u{FE0F}", "Info"),
                ("\u{27A1}\u{FE0F}", "Right arrow"),
                ("\u{2B05}\u{FE0F}", "Left arrow"),
                ("\u{2022}", "Bullet"),
                ("\u{2014}", "Em dash"),
            ],
        ),
    ];

    let Ok(m) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let mut flat: Vec<&'static str> = Vec::new();
    for (gname, entries) in GROUPS {
        let Ok(sub) = (unsafe { CreatePopupMenu() }) else {
            continue;
        };
        for &(em, desc) in *entries {
            flat.push(em);
            let id = flat.len();
            winx_item(sub, MF_STRING, id, &format!("{em}  {desc}"));
        }
        winx_item(m, MF_POPUP, sub.0 as usize, gname);
    }
    let cmd = track_menu(m, winx_start_owner(), cursor_or_anchor(), true);
    let _ = unsafe { DestroyMenu(m) };
    if cmd >= 1 && (cmd as usize) <= flat.len() {
        let em = flat[cmd as usize - 1];
        if write_clipboard_text(em) {
            notch_alert(&format!("Copied {em} (Ctrl+V to paste)"), 0xE76E, false, 2200);
        }
    }
}
