//! Measures and draws the Start menu, and handles its keys, clicks and scrolling.
use super::prelude::*;
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ACCESS_MASK, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER, SHUTDOWN_REASON,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::{GetUserNameW, MulDiv};

/// The number of pinned programs last time.
static START_LAST_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

// The lengths of `ST_PIN` and `ST_REC` are the numbers of pinned and recent programs.

/// Where `spin` and `pin` come from for `w12_start_build_pin_indices` (start_lists.rs).
impl AppLike for App {
    fn spin(&self) -> i32 {
        self.spin
    }
    fn pin(&self) -> i32 {
        self.pin
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartSideCard {
    Shortcuts,
    NectarLink,
    None,
}

fn start_side_card_mode() -> StartSideCard {
    let raw = ini_string("start", "side_card", "shortcuts", 32);
    match raw.trim().to_ascii_lowercase().as_str() {
        // Keep the saved setting intact if NectarLink is uninstalled; fall back cleanly to Quick access.
        "nectarlink" | "phone" => {
            if crate::nl_json::is_installed() {
                StartSideCard::NectarLink
            } else {
                StartSideCard::Shortcuts
            }
        }
        "none" | "off" | "hidden" => StartSideCard::None,
        _ => StartSideCard::Shortcuts,
    }
}

#[derive(Clone)]
struct QuickLinkItem {
    label: String,
    target: String,
    glyph: u16,
}

static ST_QL_ITEMS: SyncCell<RefCell<Vec<QuickLinkItem>>> = SyncCell::new(RefCell::new(Vec::new()));

fn quick_links_path() -> String {
    format!("{}\\start-links.ini", DIR.borrow())
}

fn default_quick_links() -> Vec<QuickLinkItem> {
    vec![
        QuickLinkItem { label: "Documents".into(), target: "%USERPROFILE%\\Documents".into(), glyph: 0xE8B7 },
        QuickLinkItem { label: "Downloads".into(), target: "%USERPROFILE%\\Downloads".into(), glyph: 0xE896 },
        QuickLinkItem { label: "Pictures".into(), target: "%USERPROFILE%\\Pictures".into(), glyph: 0xEB9F },
        QuickLinkItem { label: "Terminal".into(), target: "wt.exe".into(), glyph: 0xE756 },
        QuickLinkItem { label: "Task Manager".into(), target: "aethertaskmgr.exe".into(), glyph: 0xE9D9 },
        QuickLinkItem { label: "AetherRS Settings".into(), target: "aethersettings.exe".into(), glyph: 0xE713 },
    ]
}

fn guess_ql_glyph(target: &str) -> u16 {
    let low = target.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        0xE774 // Globe
    } else if low.starts_with("ms-settings:") || low.contains("settings") {
        0xE713 // Gear
    } else if low.contains("wt.exe") || low.contains("powershell") || low.contains("cmd") || low.contains("pwsh") {
        0xE756 // Terminal
    } else if low.ends_with(".exe") {
        0xE71D // App
    } else {
        0xE8B7 // Folder
    }
}

fn load_quick_links() {
    let path = quick_links_path();
    let items = if let Ok(text) = std::fs::read_to_string(&path) {
        let mut parsed = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
                continue;
            }
            let mut parts = line.splitn(3, '|');
            let label = parts.next().unwrap_or("").trim();
            let target = parts.next().unwrap_or("").trim();
            if label.is_empty() || target.is_empty() {
                continue;
            }
            let glyph = parts
                .next()
                .and_then(|g| u16::from_str_radix(g.trim().trim_start_matches("0x"), 16).ok())
                .unwrap_or_else(|| guess_ql_glyph(target));
            parsed.push(QuickLinkItem {
                label: label.to_string(),
                target: target.to_string(),
                glyph,
            });
            if parsed.len() >= 12 {
                break;
            }
        }
        parsed
    } else {
        default_quick_links()
    };
    *ST_QL_ITEMS.borrow_mut() = items;
}

fn save_quick_links(items: &[QuickLinkItem]) {
    let mut out = String::from(
        "# AetherRS Start Quick Access shortcuts (one per line: Label|Target|GlyphHex)\r\n\
         # Targets can be folder paths, %USERPROFILE%\\..., executables, or https:// URLs.\r\n",
    );
    for it in items {
        out.push_str(&format!("{}|{}|{:04X}\r\n", it.label, it.target, it.glyph));
    }
    let _ = std::fs::write(quick_links_path(), out);
}

fn expand_env_str(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let src = to_wide_z(s);
    let mut buf = [0u16; 520];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(pcw(&src), Some(&mut buf[..]))
    };
    if n == 0 {
        s.to_string()
    } else {
        let len = (n as usize).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }
}

fn open_quick_link(target: &str) {
    let exp = expand_env_str(target.trim());
    let dir = DIR.borrow().clone();
    let local_exe = format!("{dir}\\{exp}");
    if !exp.contains('\\') && !exp.contains('/') && !exp.contains(':') && std::path::Path::new(&local_exe).is_file() {
        pan_uri(&local_exe);
        return;
    }
    if std::path::Path::new(&exp).is_dir() {
        panel_close();
        open_folder_window(&exp);
        return;
    }
    pan_uri(&exp);
}

fn add_quick_link_interactive() {
    let owner = PAN.get();
    panel_close();
    let Some(label) = crate::app_frame::prompt_text(
        owner,
        "Add Start Shortcut",
        "Display name (e.g. Projects, GitHub, Spotify):",
        "",
    ) else {
        return;
    };
    let label = label.trim().replace('|', "-");
    if label.is_empty() {
        return;
    }
    let Some(target) = crate::app_frame::prompt_text(
        owner,
        "Add Start Shortcut",
        "Target path, executable, or URL (e.g. D:\\Projects, wt.exe, https://github.com):",
        "",
    ) else {
        return;
    };
    let target = target.trim().replace('|', "");
    if target.is_empty() {
        return;
    }
    let mut items = ST_QL_ITEMS.borrow().clone();
    if items.is_empty() && !std::path::Path::new(&quick_links_path()).is_file() {
        items = default_quick_links();
    }
    items.push(QuickLinkItem {
        glyph: guess_ql_glyph(&target),
        label,
        target,
    });
    save_quick_links(&items);
    *ST_QL_ITEMS.borrow_mut() = items;
}

fn remove_quick_link(idx: usize) {
    let mut items = ST_QL_ITEMS.borrow().clone();
    if idx < items.len() {
        items.remove(idx);
        save_quick_links(&items);
        *ST_QL_ITEMS.borrow_mut() = items;
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
    }
}

fn open_quick_links_editor() {
    let path = quick_links_path();
    if !std::path::Path::new(&path).is_file() {
        let items = ST_QL_ITEMS.borrow().clone();
        let defaults = default_quick_links();
        save_quick_links(if items.is_empty() { &defaults } else { &items });
    }
    panel_close();
    if !crate::apps::edit_text(&path) {
        shell_open(&path);
    }
}

/// The panel uses this to measure PN_START (supports `start_size` presets and custom `startW`/`startH`, `71-20`).
pub fn start_measure(cw: &mut i32, ch: &mut i32) {
    let preset = ini_string("shell", "start_size", "default", 16);
    let (def_w, def_h) = if preset.eq_ignore_ascii_case("compact") {
        (660, 580)
    } else if preset.eq_ignore_ascii_case("wide") {
        (940, 740)
    } else {
        (START_W, START_H)
    };
    let w = ini_int("shell", "startW", def_w).clamp(560, 1120);
    let h = ini_int("shell", "startH", def_h).clamp(480, 900);
    *cw = s(w as f32);
    *ch = s(h as f32);
    if !ST_USER_OK.get() {
        let mut buf = ST_USER.borrow_mut();
        let mut n: u32 = buf.len() as u32;
        let ok = unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &mut n) }.is_ok();
        ST_USER_OK.set(ok);
    }
    st_all_apps_invalidate();
    start_lists_invalidate();
    match start_side_card_mode() {
        StartSideCard::NectarLink => {
            start_nl_check();
            nl_api_open(); // A thread reads the API; opening the panel doesn't wait for the network.
        }
        StartSideCard::Shortcuts => {
            load_quick_links();
        }
        StartSideCard::None => {}
    }
    st_idx_refresh();
}

/// Clears the query, power menu, selection and the All apps view.
pub fn start_reset() {
    ST_QUERY.borrow_mut()[0] = 0;
    ST_Q_LEN.set(0);
    ST_POWER.set(0);
    ST_SEL.set(0);
    ST_HOME_SEL.set(-1);
    ST_ALL_APPS_MODE.set(false);
    all_scroll_reset();
    ST_ALL_SELECTED.set(-1);
    // Result icons are only needed while searching: free them to keep memory small.
    super::start::start_icons_slim();
    super::filesearch::fs_icon_free_all();
}

/// A typed character. `start_key` handles Enter, Backspace and Esc.
pub fn start_char(ch: u16) {
    if ch < 32 || ch == 127 {
        return;
    }
    // The power menu is open: typing only closes it and doesn't change the query.
    if ST_POWER.get() != 0 {
        ST_POWER.set(0);
        return;
    }
    super::run_mode::run_mode_typed();
    st_query_edit(|q| crate::text_edit::typed("start", q, ch, START_MAXQ as usize));
}

/// The text in the search box.
pub fn st_query_text() -> String {
    let q = ST_QUERY.borrow();
    let n = (ST_Q_LEN.get().max(0) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

/// Edit the search text; the first result is selected again when it changed. True = the key was for the text.
fn st_query_edit(edit: impl FnOnce(&mut String) -> bool) -> bool {
    let old = st_query_text();
    let mut t = old.clone();
    let used = edit(&mut t);
    if t != old {
        let units: Vec<u16> = t.encode_utf16().take(START_MAXQ as usize).collect();
        let mut q = ST_QUERY.borrow_mut();
        q.fill(0);
        q[..units.len()].copy_from_slice(&units);
        ST_Q_LEN.set(units.len() as i32);
        ST_SEL.set(0);
    }
    used
}

/// Keyboard focus on the home page: 0..pins is Pinned, then Recent. -1 = no focus.
pub static ST_HOME_SEL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Columns of Pinned, and columns and number of Recent, as `start_home` draws them.
pub const HOME_PIN_COLS: i32 = 6;
pub const HOME_REC_COLS: i32 = 2;
pub const HOME_REC_MAX: i32 = 4;

/// Directions for moving the focus on the home page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HomeDir {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

/// Moves the focus on the home page (a pure function). `pins` = number of pinned programs, `recs` = recent ones on
/// screen. Down from above a last row that isn't full goes to its last item. In Recent the column stays inside the
/// row. A `cur` out of range counts as no focus.
pub fn home_nav(cur: i32, pins: i32, recs: i32, dir: HomeDir) -> i32 {
    let total = pins + recs;
    if total <= 0 {
        return -1;
    }
    match dir {
        HomeDir::First => return 0,
        HomeDir::Last => return total - 1,
        _ => {}
    }
    if cur < 0 || cur >= total {
        return 0;
    }
    if cur < pins {
        let row = cur / HOME_PIN_COLS;
        let col = cur % HOME_PIN_COLS;
        match dir {
            HomeDir::Left => if col > 0 { cur - 1 } else { cur },
            HomeDir::Right => if col < HOME_PIN_COLS - 1 && cur + 1 < pins { cur + 1 } else { cur },
            HomeDir::Up => if row > 0 { cur - HOME_PIN_COLS } else { cur },
            HomeDir::Down => {
                let below = cur + HOME_PIN_COLS;
                if below < pins {
                    below
                } else if (row + 1) * HOME_PIN_COLS < pins {
                    pins - 1
                } else if recs > 0 {
                    pins
                } else {
                    cur
                }
            }
            _ => cur,
        }
    } else {
        let k = cur - pins;
        let row = k / HOME_REC_COLS;
        let col = k % HOME_REC_COLS;
        match dir {
            HomeDir::Left => if col > 0 { cur - 1 } else { cur },
            HomeDir::Right => if col < HOME_REC_COLS - 1 && cur + 1 < total { cur + 1 } else { cur },
            HomeDir::Up => {
                if row > 0 {
                    cur - HOME_REC_COLS
                } else if pins > 0 {
                    let start = ((pins - 1) / HOME_PIN_COLS) * HOME_PIN_COLS;
                    (start + col).min(pins - 1)
                } else {
                    cur
                }
            }
            HomeDir::Down => if cur + HOME_REC_COLS < total { cur + HOME_REC_COLS } else { cur },
            _ => cur,
        }
    }
}

/// The `APPS` index of the focus `sel`, or None outside the list.
fn home_app_at(sel: i32) -> Option<i32> {
    let pins = ST_PIN.borrow();
    if sel < 0 {
        return None;
    }
    if (sel as usize) < pins.len() {
        return Some(pins[sel as usize]);
    }
    let recs = ST_REC.borrow();
    let k = sel as usize - pins.len();
    recs.iter().take(HOME_REC_MAX as usize).nth(k).copied()
}

/// Four thin lines around the box as a focus ring.
fn home_focus_ring(x0: f32, y0: f32, x1: f32, y1: f32, c: D2D1_COLOR_F) {
    let w = sf(2.0);
    fill_rr(x0, y0, x1, y0 + w, 0.0, c, 1.0);
    fill_rr(x0, y1 - w, x1, y1, 0.0, c, 1.0);
    fill_rr(x0, y0, x0 + w, y1, 0.0, c, 1.0);
    fill_rr(x1 - w, y0, x1, y1, 0.0, c, 1.0);
}

#[cfg(test)]
mod home_nav_tests {
    use super::{home_nav, HomeDir};

    #[test]
    fn empty_home_has_no_focus() {
        assert_eq!(home_nav(-1, 0, 0, HomeDir::Down), -1);
    }

    #[test]
    fn first_arrow_focuses_first_item() {
        assert_eq!(home_nav(-1, 8, 3, HomeDir::Down), 0);
        assert_eq!(home_nav(-1, 0, 3, HomeDir::Right), 0);
        assert_eq!(home_nav(-1, 8, 3, HomeDir::Last), 10);
    }

    #[test]
    fn pinned_grid_moves_within_rows() {
        // 8 pins: rows 0..5 and a partial row 6..7
        assert_eq!(home_nav(5, 8, 0, HomeDir::Right), 5);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Left), 6);
        assert_eq!(home_nav(0, 8, 0, HomeDir::Left), 0);
        assert_eq!(home_nav(4, 8, 0, HomeDir::Right), 5);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Right), 7);
        assert_eq!(home_nav(7, 8, 0, HomeDir::Right), 7);
        assert_eq!(home_nav(7, 8, 0, HomeDir::Up), 1);
    }

    #[test]
    fn down_into_partial_last_row_lands_on_last_pin() {
        assert_eq!(home_nav(4, 8, 0, HomeDir::Down), 7);
        assert_eq!(home_nav(0, 8, 0, HomeDir::Down), 6);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Down), 6);
    }

    #[test]
    fn down_from_last_pin_row_goes_to_recent() {
        assert_eq!(home_nav(6, 8, 3, HomeDir::Down), 8);
        assert_eq!(home_nav(3, 6, 3, HomeDir::Down), 6);
        assert_eq!(home_nav(6, 8, 0, HomeDir::Down), 6);
    }

    #[test]
    fn recent_list_two_columns_and_partial_row() {
        // 3 recent items at indices 8, 9, 10: 8/9 on row 0, 10 alone on row 1.
        assert_eq!(home_nav(8, 8, 3, HomeDir::Right), 9);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Right), 9);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Left), 8);
        assert_eq!(home_nav(8, 8, 3, HomeDir::Down), 10);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Down), 10);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Right), 10);
        assert_eq!(home_nav(9, 8, 3, HomeDir::Up), 7);
        assert_eq!(home_nav(10, 8, 3, HomeDir::Up), 8);
    }

    #[test]
    fn recent_up_without_pins_stays() {
        assert_eq!(home_nav(0, 0, 3, HomeDir::Up), 0);
        assert_eq!(home_nav(2, 0, 3, HomeDir::Down), 2);
    }

    #[test]
    fn home_and_end_and_out_of_range() {
        assert_eq!(home_nav(7, 8, 3, HomeDir::First), 0);
        assert_eq!(home_nav(0, 8, 3, HomeDir::Last), 10);
        assert_eq!(home_nav(99, 8, 3, HomeDir::Down), 0);
    }
}

/// Fills Pinned, Recent and the results.
fn start_build_lists() {
    let napps = apps_count();
    if START_LAST_N.get() != napps {
        START_LAST_N.set(napps);
        start_lists_invalidate();
    }
    if ST_LISTS_READY.get() {
        st_search();
        return;
    }
    {
        let apps = APPS.borrow();
        let mut pin = vec![0i32; START_PINS.max(0) as usize];
        let n = w12_start_build_pin_indices(&apps[..], napps, START_PINS, &mut pin[..]);
        pin.truncate(n.max(0) as usize);
        let mut rec: Vec<i32> = Vec::new();
        let lim = (napps.max(0) as usize).min(apps.len());
        for pass in 0..2 {
            for i in 0..lim {
                if !apps[i].wins.is_empty() && apps[i].fg == (pass == 0) {
                    rec.push(i as i32);
                }
            }
        }
        *ST_PIN.borrow_mut() = pin;
        *ST_REC.borrow_mut() = rec;
    }
    ST_LISTS_READY.set(true);
    st_search();
}

/// Closes the panel, then starts program `ai`.
pub fn start_pick(ai: i32) {
    if ai < 0 || ai >= apps_count() {
        return;
    }
    panel_close();
    click_app(ai, false);
}

/// Runs a command of the power menu.
/// 1 = sleep, 2 = restart, 3 = shut down, 4 = sign out (EWX_LOGOFF; Win+X menu), 5 = update and restart,
/// 6 = update and shut down.
pub fn start_power_do(what: i32) {
    panel_close();
    if what == 1 {
        // windows 0.61 has no BOOLEAN; u8 is the same.
        type PfnSuspend = unsafe extern "system" fn(u8, u8, u8) -> u8;
        if let Ok(pp) = unsafe { LoadLibraryW(w!("powrprof.dll")) } {
            let proc = unsafe { GetProcAddress(pp, windows::core::PCSTR(b"SetSuspendState\0".as_ptr())) };
            if let Some(p) = proc {
                let f: PfnSuspend = unsafe { std::mem::transmute(p) };
                unsafe { f(0, 0, 0) };
            }
        }
        return;
    }
    let reason = SHUTDOWN_REASON(
        SHTDN_REASON_MAJOR_OTHER.0 | SHTDN_REASON_MINOR_OTHER.0 | SHTDN_REASON_FLAG_PLANNED.0,
    );
    if what == 4 {
        // Sign out: EWX_LOGOFF needs no privilege; its own branch, so that it can't end up as Shut down.
        let _ = unsafe { ExitWindowsEx(EWX_LOGOFF, reason) };
        return;
    }
    let mut tok = HANDLE(std::ptr::null_mut());
    let access = TOKEN_ACCESS_MASK(TOKEN_ADJUST_PRIVILEGES.0 | TOKEN_QUERY.0);
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut tok) }.is_ok() {
        let mut tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: LUID { LowPart: 0, HighPart: 0 },
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        if unsafe { LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut tp.Privileges[0].Luid) }
            .is_ok()
        {
            let _ = unsafe {
                AdjustTokenPrivileges(tok, false, Some(&tp as *const TOKEN_PRIVILEGES), 0, None, None)
            };
        }
        let _ = unsafe { CloseHandle(tok) };
    }
    if what >= 5 && crate::updates::pending::shut_down(what == 5) {
        return;
    }
    let flags = if what == 2 || what == 5 {
        EWX_REBOOT
    } else {
        EXIT_WINDOWS_FLAGS(EWX_SHUTDOWN.0 | EWX_POWEROFF.0)
    };
    let _ = unsafe { ExitWindowsEx(flags, reason) };
}

/// True when the view has to be drawn again. Enter runs the first result and closes the panel.
pub fn start_key(vk: i32) -> bool {
    let is = |k: VIRTUAL_KEY| vk == k.0 as i32;

    if is(VK_ESCAPE) && ST_POWER.get() != 0 {
        ST_POWER.set(0); // Esc closes the power menu first
        return true;
    }
    if ST_POWER.get() == 0 {
        let before = ST_Q_LEN.get();
        if st_query_edit(|q| crate::text_edit::key("start", q, vk as u16, START_MAXQ as usize)) {
            if ST_Q_LEN.get() > before {
                super::run_mode::run_mode_typed(); // pasted
            }
            return true;
        }
    }
    if is(VK_ESCAPE) {
        if ST_Q_LEN.get() == 0 {
            if !ST_ALL_APPS_MODE.get() {
                return false; // home page: Esc closes the panel
            }
            ST_ALL_APPS_MODE.set(false);
            all_scroll_reset();
            ST_ALL_SELECTED.set(-1);
            return true;
        }
        let return_to_all_apps = ST_ALL_APPS_MODE.get();
        start_reset();
        ST_ALL_APPS_MODE.set(return_to_all_apps);
        return true;
    }
    if ST_ALL_APPS_MODE.get() && ST_Q_LEN.get() == 0 && ST_POWER.get() == 0 {
        st_all_apps_ensure();
        if is(VK_RETURN) && ST_ALL_SELECTED.get() >= 0 {
            st_all_app_open(ST_ALL_SELECTED.get());
            return true;
        }
        if is(VK_UP) || is(VK_DOWN) || is(VK_HOME) || is(VK_END) || is(VK_PRIOR) || is(VK_NEXT) {
            let n_all = st_all_len();
            if n_all == 0 {
                return false;
            }
            let row = ST_ALL_ROW_STEP.get();
            let step = if row > 0 { row } else { s(40.0) };
            let vh = ST_ALL_VIEW_HEIGHT.get();
            let view = if vh > 0 { vh } else { s(400.0) };
            let mut sel = ST_ALL_SELECTED.get();
            if is(VK_HOME) {
                sel = 0;
            } else if is(VK_END) {
                sel = n_all - 1;
            } else if is(VK_PRIOR) || is(VK_NEXT) {
                let page = if view / step > 0 { view / step } else { 1 };
                if sel < 0 {
                    sel = 0;
                } else {
                    sel += if is(VK_NEXT) { page } else { -page };
                }
                if sel < 0 {
                    sel = 0;
                }
                if sel >= n_all {
                    sel = n_all - 1;
                }
            } else if sel < 0 {
                sel = 0;
            } else {
                let delta = if is(VK_DOWN) { 1 } else { n_all - 1 };
                sel = (sel + delta) % n_all;
            }
            ST_ALL_SELECTED.set(sel);
            let row_top = sel * step;
            let mut scroll = ST_ALL_TGT.get().round() as i32;
            if row_top < scroll {
                scroll = row_top;
            } else if row_top + step > scroll + view {
                scroll = row_top + step - view;
            }
            all_scroll_to(scroll);
            return true;
        }
    }
    // Run mode (`>`): Tab completes a path, up/down go through the history.
    if ST_POWER.get() == 0 && super::run_mode::run_mode_key(vk) {
        return true;
    }
    // Home page: arrows, Home and End move the focus over Pinned and Recent; Enter opens.
    if ST_Q_LEN.get() == 0 && ST_POWER.get() == 0 && !ST_ALL_APPS_MODE.get() {
        let dir = if is(VK_LEFT) {
            Some(HomeDir::Left)
        } else if is(VK_RIGHT) {
            Some(HomeDir::Right)
        } else if is(VK_UP) {
            Some(HomeDir::Up)
        } else if is(VK_DOWN) {
            Some(HomeDir::Down)
        } else if is(VK_HOME) {
            Some(HomeDir::First)
        } else if is(VK_END) {
            Some(HomeDir::Last)
        } else {
            None
        };
        if let Some(dir) = dir {
            let pins = ST_PIN.borrow().len() as i32;
            let recs = (ST_REC.borrow().len() as i32).min(HOME_REC_MAX);
            ST_HOME_SEL.set(home_nav(ST_HOME_SEL.get(), pins, recs, dir));
            return true;
        }
        if is(VK_RETURN) && ST_HOME_SEL.get() >= 0 {
            if let Some(ai) = home_app_at(ST_HOME_SEL.get()) {
                start_pick(ai);
            }
            return PANEL_OPEN.get() == PN_START;
        }
    }
    if ST_Q_LEN.get() == 0 || ST_POWER.get() != 0 {
        return false;
    }
    start_build_lists();
    if is(VK_DOWN) || is(VK_UP) {
        // the last row (index ST_N_HITS) = "Search the web"
        let n = ST_N_HITS.get() + 1;
        let delta = if is(VK_DOWN) { 1 } else { n - 1 };
        ST_SEL.set((ST_SEL.get() + delta) % n);
        return true;
    }
    if is(VK_RETURN) {
        st_open_hit(ST_SEL.get());
        // The panel closes when a result opens; when it stays open, draw it again.
        return PANEL_OPEN.get() == PN_START;
    }
    false
}

// ---------------------------------------------------------------- smooth scrolling of "All apps"
// ST_ALL_SCROLL = integer position (for hit-testing); ST_ALL_SCROLL_F = subpixel accumulator;
// ST_ALL_TGT = target scroll offset. Driven by `aether_core::anim::beat()` at the display's native
// refresh rate (60–240 Hz) with frame-rate-independent exponential smoothing (`FrameClock` + `exp_smooth`)
// and reference-counted 1 ms timer boost only while moving.
static ST_ALL_SCROLL_F: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static ST_ALL_TGT: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static ST_ALL_ENTER: SyncCell<Cell<Option<std::time::Instant>>> = SyncCell::new(Cell::new(None));
static ST_ALL_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());
static ST_ALL_ANIM_ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static ST_ALL_PERF: SyncCell<Cell<(u32, u64, u64)>> = SyncCell::new(Cell::new((0, 0, 0)));
/// The whole entrance: 14 rows × 10 ms delay + 160 ms per row.
const ALL_ENTER_MS: f32 = 300.0;

pub fn all_apps_anim_active() -> bool {
    ST_ALL_ANIM_ON.get()
}

fn all_anim_set(on: bool) {
    let was = ST_ALL_ANIM_ON.get();
    if on && !was {
        ST_ALL_ANIM_ON.set(true);
        ST_ALL_CLOCK.start();
        aether_core::anim::boost_begin();
        aether_core::anim::beat(MSG.get(), T_ALLSCROLL as usize);
    } else if !on && was {
        ST_ALL_ANIM_ON.set(false);
        aether_core::anim::beat_end(MSG.get(), T_ALLSCROLL as usize);
        aether_core::anim::boost_end();
        let (frames, total_us, max_us) = ST_ALL_PERF.replace((0, 0, 0));
        if frames >= 5 {
            let avg_ms = (total_us as f64 / f64::from(frames)) / 1000.0;
            let max_ms = max_us as f64 / 1000.0;
            crate::log::log(&format!(
                "start all-apps perf: {frames} frames, avg={avg_ms:.2}ms, max={max_ms:.2}ms, pace={}ms",
                aether_core::anim::frame_ms()
            ));
        }
    }
}

/// Progress of the entrance, 0..1 (1 = done).
fn all_enter_k() -> f32 {
    match ST_ALL_ENTER.get() {
        Some(t0) => {
            let dur = aether_core::anim::scale_ms(ALL_ENTER_MS);
            if dur <= 0.0 { 1.0 } else { (t0.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0) }
        }
        None => 1.0,
    }
}

/// Scrolls smoothly to `t` (clamped to the valid range).
pub fn all_scroll_to(t: i32) {
    let max_s = st_all_apps_max_scroll() as f32;
    let tf = (t as f32).clamp(0.0, max_s);
    ST_ALL_TGT.set(tf);
    if !aether_core::anim::is_enabled() {
        ST_ALL_SCROLL_F.set(tf);
        ST_ALL_SCROLL.set(tf.round() as i32);
        if !PAN.get().0.is_null() {
            let _ = w12_invalidate(PAN.get(), None, false);
        }
        return;
    }
    if (tf - ST_ALL_SCROLL_F.get()).abs() > 0.25 {
        let was_active = ST_ALL_ANIM_ON.get();
        all_anim_set(true);
        // Step immediately on the first input event to eliminate one full frame of input-to-render latency.
        if !was_active {
            all_apps_tick();
        }
    }
}

/// Back to the top at once (no animation); position and target become the same.
pub fn all_scroll_reset() {
    all_anim_set(false);
    ST_ALL_ENTER.set(None);
    ST_ALL_SCROLL.set(0);
    ST_ALL_SCROLL_F.set(0.0);
    ST_ALL_TGT.set(0.0);
}

/// Starts the list's entrance (when switching to "All apps").
fn all_enter_start() {
    all_scroll_reset();
    if aether_core::anim::is_enabled() {
        ST_ALL_ENTER.set(Some(std::time::Instant::now()));
        all_anim_set(true);
    }
}

/// Timer T_ALLSCROLL: display-refresh-rate-aware exponential smoothing.
pub fn all_apps_tick() {
    let open = PANEL_OPEN.get() == PN_START && ST_ALL_APPS_MODE.get() && !PAN.get().0.is_null();
    if !open {
        all_anim_set(false);
        ST_ALL_ENTER.set(None);
        return;
    }
    let dt_s = (ST_ALL_CLOCK.step() / 1000.0).clamp(0.001, 0.05);
    let cur = ST_ALL_SCROLL_F.get();
    let tgt = ST_ALL_TGT.get().clamp(0.0, st_all_apps_max_scroll() as f32);
    let diff = tgt - cur;
    let next = if diff.abs() <= 0.35 || !aether_core::anim::is_enabled() {
        tgt
    } else {
        aether_core::anim::exp_smooth(cur, tgt, 16.0, dt_s)
    };
    ST_ALL_SCROLL_F.set(next);
    ST_ALL_SCROLL.set(next.round() as i32);
    let entering = all_enter_k() < 1.0;
    if (next - tgt).abs() <= 0.35 && !entering {
        ST_ALL_SCROLL_F.set(tgt);
        ST_ALL_SCROLL.set(tgt.round() as i32);
        ST_ALL_ENTER.set(None);
        all_anim_set(false);
    }
    let _ = w12_invalidate(PAN.get(), None, false);
}

/// Scrolls Start Menu seamlessly: wheel down on Home enters All apps; wheel up at top of All apps returns Home (Part D).
pub fn start_wheel(delta: i32) {
    if ST_Q_LEN.get() != 0 {
        return;
    }
    if !ST_ALL_APPS_MODE.get() {
        if delta < 0 {
            ST_ALL_APPS_MODE.set(true);
            ST_ALL_SELECTED.set(-1);
            all_scroll_reset();
            st_all_apps_ensure();
            ST_ALL_ENTER.set(Some(std::time::Instant::now()));
            all_anim_set(true);
        }
        return;
    }
    if delta > 0 && ST_ALL_SCROLL.get() <= 0 && ST_ALL_SCROLL_F.get() <= 1.0 {
        ST_ALL_APPS_MODE.set(false);
        all_scroll_reset();
        return;
    }
    st_all_apps_ensure();
    let row = ST_ALL_ROW_STEP.get();
    let step = if row > 0 { row } else { s(40.0) };
    let moved = unsafe { MulDiv(delta, step * 5 / 2, WHEEL_DELTA as i32) };
    // Accumulate from the current target so rapid wheel/touchpad flicks feel continuous like Settings.
    let base = if (ST_ALL_TGT.get() - ST_ALL_SCROLL_F.get()).abs() > 0.5 {
        ST_ALL_TGT.get().round() as i32
    } else {
        ST_ALL_SCROLL.get()
    };
    ST_ALL_SELECTED.set(-1);
    all_scroll_to(base - moved);
}

/// The panel calls this when something in PN_START is clicked.
pub fn start_activate(id: i32) {
    if ST_POWER.get() != 0 {
        // the power menu is open: only its items react; a click elsewhere closes it
        if id == PAN_ID_START_SLEEP {
            start_power_do(1);
        } else if id == PAN_ID_START_RESTART {
            ST_POWER.set(2);
        } else if id == PAN_ID_START_OFF {
            ST_POWER.set(3);
        } else if id == PAN_ID_START_UPD_RESTART {
            ST_POWER.set(5);
        } else if id == PAN_ID_START_UPD_OFF {
            ST_POWER.set(6);
        } else if id == PAN_ID_START_WINDOWS {
            ST_POWER.set(0);
            panel_close();
            crate::to_windows::ask();
        } else if id == PAN_ID_START_YES {
            start_power_do(ST_POWER.get());
        } else if id != PAN_ID_START_PMENU {
            ST_POWER.set(0); // Cancel, the power button again, or outside the menu
        }
        return;
    }
    if id == PAN_ID_START_ALL_VIEW {
        ST_ALL_APPS_MODE.set(true);
        st_all_apps_ensure();
        all_enter_start();
        ST_ALL_SELECTED.set(if st_all_len() != 0 { 0 } else { -1 });
        return;
    }
    if id == PAN_ID_START_HOME {
        ST_ALL_APPS_MODE.set(false);
        all_scroll_reset();
        ST_ALL_SELECTED.set(-1);
        return;
    }
    if id >= PAN_ID_START_ALPHA && id < PAN_ID_START_ALPHA + 26 {
        start_all_apps_jump_to_letter(id - PAN_ID_START_ALPHA);
        return;
    }
    if id >= PAN_ID_START_ALL_APP && id - PAN_ID_START_ALL_APP < st_all_len() {
        st_all_app_open(id - PAN_ID_START_ALL_APP);
        return;
    }
    if id == PAN_ID_START_POWER {
        ST_UPDATE_READY.set(crate::updates::pending::ready());
        ST_POWER.set(1);
        return;
    }
    if id == PAN_ID_START_QL_ADD {
        add_quick_link_interactive();
        return;
    }
    if id == PAN_ID_START_QL_EDIT {
        open_quick_links_editor();
        return;
    }
    if (PAN_ID_START_QL_OPEN..PAN_ID_START_QL_OPEN + 16).contains(&id) {
        let idx = (id - PAN_ID_START_QL_OPEN) as usize;
        let target = ST_QL_ITEMS.borrow().get(idx).map(|it| it.target.clone());
        if let Some(t) = target {
            open_quick_link(&t);
        }
        return;
    }
    if (PAN_ID_START_QL_DEL..PAN_ID_START_QL_DEL + 16).contains(&id) {
        let idx = (id - PAN_ID_START_QL_DEL) as usize;
        remove_quick_link(idx);
        return;
    }
    if id == PAN_ID_START_NL {
        let exe = ST_NL_EXE.borrow().clone();
        pan_uri(&exe);
        return;
    }
    if id == PAN_ID_START_PHONE {
        pan_uri("ms-settings:mobile-devices");
        return;
    }
    if id == PAN_ID_START_GEAR {
        pan_uri("ms-settings:");
        return;
    }
    if id == PAN_ID_START_USER {
        pan_uri("ms-settings:yourinfo");
        return;
    }
    if id >= PAN_ID_START_PIN && id < PAN_ID_START_PIN + MAXAPPS {
        start_pick(id - PAN_ID_START_PIN);
    } else if id >= PAN_ID_START_REC && id < PAN_ID_START_REC + MAXAPPS {
        start_pick(id - PAN_ID_START_REC);
    } else if id == PAN_ID_START_FILES {
        st_open_hit(ST_N_HITS.get());
    } else if id == PAN_ID_START_OPEN {
        st_open_hit(ST_SEL.get());
    } else if id >= PAN_ID_START_RES && id < PAN_ID_START_RES + START_HITS {
        st_open_hit(id - PAN_ID_START_RES);
    }
}

/// A 2D point for `DrawTextLayout`.
fn pt2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// The bytes up to the first NUL.
fn c_bytes(buf: &[u8]) -> &[u8] {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    &buf[..end]
}

/// Wrapped text from the top of the box; `center` centers it, `clip` cuts what doesn't fit.
fn st_layout(text_s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, center: bool, clip: bool) {
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let wide = to_wide(&crate::lang::tr(text_s));
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, r - l, b - t) }) else { return };
    unsafe {
        let _ = lay.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = lay.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let align = if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING };
        let _ = lay.SetTextAlignment(align);
    }
    set_color(c, 1.0);
    let opts = if clip { D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, opts) };
    }
}

/// wrapped text, aligned left, not cut.
fn st_text_wrap(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, false, false);
}

/// wrapped text, centered, cut at the box.
fn st_text_wrap_c(text_s: &str, f: &RefCell<Option<IDWriteTextFormat>>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F) {
    st_layout(text_s, f.borrow().as_ref(), l, t, r, b, c, true, true);
}

/// a pinned program: a 32 px icon and one line of text.
fn start_pin_cell(ai: i32, x0: f32, y0: f32, x1: f32, y1: f32) {
    let p = PALETTE.borrow();
    pan_hover(x0, y0, x1, y1, sf(12.0), PAN_ID_START_PIN + ai);
    let t = y0 + (y1 - y0 - sf(58.0)) * 0.5;
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, (x0 + x1) * 0.5 - sf(16.0), t, sf(32.0), 1.0);
    text(&app.name, TF_XSC.borrow().as_ref(), x0 + sf(2.0), t + sf(40.0), x1 - sf(2.0), t + sf(58.0), p.text, 1.0);
    // a dot below the icon while the program runs
    if !app.wins.is_empty() {
        let cx = (x0 + x1) * 0.5;
        fill_rr(cx - sf(2.0), t + sf(34.0), cx + sf(2.0), t + sf(38.0), sf(2.0), p.accent, 1.0);
    }
}

/// a program's row with icon, name and description.
fn start_row(ai: i32, id: i32, x0: f32, y0: f32, x1: f32, y1: f32) {
    let p = PALETTE.borrow();
    pan_hover(x0, y0, x1, y1, sf(12.0), id);
    let mut apps = APPS.borrow_mut();
    let app = &mut apps[ai as usize];
    draw_icon_at(&mut app.icon, x0 + sf(12.0), y0 + sf(12.0), sf(28.0), 1.0);
    let nw = app.wins.len() as i32;
    let sub = if nw > 1 {
        format!("{nw} windows")
    } else if nw == 1 {
        "Running".to_string()
    } else if app.pin >= 0 || app.spin != 0 {
        "Pinned".to_string()
    } else {
        String::new()
    };
    text(&app.name, TF_S.borrow().as_ref(), x0 + sf(50.0), y0 + sf(8.0), x1 - sf(10.0), y0 + sf(28.0), p.text, 1.0);
    text(&sub, TF_SUB.borrow().as_ref(), x0 + sf(50.0), y0 + sf(28.0), x1 - sf(10.0), y0 + sf(46.0), p.sub, 1.0);
}

/// The main phone's data from NectarLink, copied so that nothing stays borrowed.
struct PhoneInfo {
    has_android: bool,
    online: bool,
    /// `None` when the name isn't valid UTF-8.
    name: Option<String>,
    link: String,
    has_battery: bool,
    battery: i32,
    charging: bool,
}

fn nl_phone_info() -> PhoneInfo {
    let g = NL_DEVICES.borrow();
    match g.as_ref() {
        Some(d) => PhoneInfo {
            has_android: d.has_android,
            online: d.primary.online,
            name: std::str::from_utf8(c_bytes(&d.primary.name)).ok().map(|x| x.to_string()),
            link: String::from_utf8_lossy(c_bytes(&d.primary.link)).into_owned(),
            has_battery: d.primary.has_battery,
            battery: d.primary.battery_level,
            charging: d.primary.charging,
        },
        None => PhoneInfo {
            has_android: false,
            online: false,
            name: None,
            link: String::new(),
            has_battery: false,
            battery: 0,
            charging: false,
        },
    }
}

/// Default customizable Quick Access card on the right side of Start (replaces hardcoded NectarLink).
fn start_quick_card(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    let inn = sf(16.0);
    fill_rr(l, t, r, b, sf(18.0), p.chip, 1.0);
    // Subtle accent header band
    fill_rr(l, t, r, t + sf(56.0), sf(18.0), p.accent_soft, 1.0);
    glyph(0xE734, TF_GLYPH.borrow().as_ref(), l + sf(26.0), t + sf(28.0), sf(10.0), p.accent, 1.0);
    text("Quick access", TF_B.borrow().as_ref(), l + sf(44.0), t + sf(12.0), r - inn, t + sf(34.0), p.text, 1.0);
    text("Customizable shortcuts", TF_XS.borrow().as_ref(), l + sf(44.0), t + sf(32.0), r - inn, t + sf(48.0), p.sub, 1.0);

    let b2b = b - sf(14.0);
    let b2t = b2b - sf(32.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(36.0);

    let items = ST_QL_ITEMS.borrow().clone();
    let mut y = t + sf(66.0);
    let row_h = sf(38.0);
    let row_gap = sf(4.0);
    if items.is_empty() {
        st_text_wrap(
            "No shortcuts yet. Click \"+ Add shortcut\" below to add apps, folders, or links.",
            &TF_S,
            l + inn,
            y + sf(8.0),
            r - inn,
            b1t - sf(10.0),
            p.sub,
        );
    } else {
        for (i, it) in items.iter().take(12).enumerate() {
            if y + row_h > b1t - sf(8.0) {
                break;
            }
            let open_id = PAN_ID_START_QL_OPEN + i as i32;
            let del_id = PAN_ID_START_QL_DEL + i as i32;
            let del_x0 = r - inn - sf(26.0);
            let hovered = PAN_HOV.get() == open_id || PAN_HOV.get() == del_id;
            pan_hover(l + inn - sf(4.0), y, del_x0 - sf(2.0), y + row_h, sf(10.0), open_id);
            fill_rr(l + inn, y + sf(6.0), l + inn + sf(26.0), y + sf(32.0), sf(8.0), p.accent_soft, 1.0);
            glyph(it.glyph, TF_GLYPH.borrow().as_ref(), l + inn + sf(13.0), y + sf(19.0), sf(9.0), p.accent, 1.0);
            text(
                &it.label,
                TF_S.borrow().as_ref(),
                l + inn + sf(34.0),
                y,
                del_x0 - sf(4.0),
                y + row_h,
                p.text,
                1.0,
            );
            if hovered {
                pan_hover(del_x0, y + sf(6.0), r - inn + sf(2.0), y + row_h - sf(6.0), sf(8.0), del_id);
                text("\u{00D7}", TF_SC.borrow().as_ref(), del_x0, y + sf(6.0), r - inn + sf(2.0), y + row_h - sf(6.0), p.sub, 1.0);
            } else {
                // Keep hit area registered on hover transitions
                pan_hover(del_x0, y + sf(6.0), r - inn + sf(2.0), y + row_h - sf(6.0), sf(8.0), del_id);
            }
            y += row_h + row_gap;
        }
    }

    // "+ Add shortcut" primary button
    fill_rr(l + inn, b1t, r - inn, b1b, sf(18.0), p.accent, 0.92);
    pan_hover(l + inn, b1t, r - inn, b1b, sf(18.0), PAN_ID_START_QL_ADD);
    text("+ Add shortcut", TF_SSC.borrow().as_ref(), l + inn, b1t, r - inn, b1b, super::widgets::on_accent(p.accent), 1.0);

    // "Edit start-links.ini" secondary button
    pan_hover(l + inn, b2t, r - inn, b2b, sf(16.0), PAN_ID_START_QL_EDIT);
    text("Edit shortcuts file", TF_SC.borrow().as_ref(), l + inn, b2t, r - inn, b2b, p.sub, 1.0);
}

fn start_side_card(l: f32, t: f32, r: f32, b: f32) {
    match start_side_card_mode() {
        StartSideCard::NectarLink => start_phone_card(l, t, r, b),
        StartSideCard::Shortcuts => start_quick_card(l, t, r, b),
        StartSideCard::None => {}
    }
}

/// The Phone card, from NectarLink's local API.
fn start_phone_card(l: f32, t: f32, r: f32, b: f32) {
    // A band in the accent color, the picture of a phone, its state, battery and details.
    let p = PALETTE.borrow();
    let inn = sf(18.0);
    fill_rr(l, t, r, b, sf(18.0), p.chip, 1.0);
    let nd = nl_phone_info();
    let nl = ST_NL.get();
    let has_phone = NL_API_STATE.get() == NL_API_READY && nd.has_android;
    let phone_online = has_phone && nd.online;
    // the band at the top
    fill_rr(l, t, r, t + sf(150.0), sf(18.0), p.accent_soft, 1.0);
    {
        let mut ic = ST_NL_ICON.borrow_mut();
        if ic.src.is_some() {
            draw_icon_at(&mut ic, l + sf(14.0), t + sf(14.0), sf(20.0), 1.0);
        }
    }
    text("NectarLink", TF_B.borrow().as_ref(), l + sf(42.0), t + sf(12.0), r - inn, t + sf(36.0), p.text, 1.0);
    // a phone in the middle of the band
    let cx = (l + r) * 0.5;
    let (pt0, pb0) = (t + sf(40.0), t + sf(134.0));
    fill_rr(cx - sf(29.0), pt0 - sf(3.0), cx + sf(29.0), pb0 + sf(3.0), sf(14.0), p.accent, if phone_online { 0.9 } else { 0.35 });
    fill_rr(cx - sf(26.0), pt0, cx + sf(26.0), pb0, sf(12.0), p.panel, 1.0);
    fill_rr(cx - sf(8.0), pt0 + sf(6.0), cx + sf(8.0), pt0 + sf(10.0), sf(2.0), p.sub2, 1.0);
    let face = if phone_online { 0xE8EA } else if nl == 0 { 0xE896 } else { 0xEA6A };
    glyph(face, TF_GLYPH_MD.borrow().as_ref(), cx, (pt0 + pb0) * 0.5 + sf(2.0), sf(12.0), if phone_online { p.accent } else { p.sub }, 1.0);
    // state
    let st_text = if phone_online {
        "Phone connected"
    } else if has_phone {
        "Phone offline"
    } else if nl == 2 {
        "NectarLink running"
    } else if nl == 1 {
        "NectarLink not running"
    } else {
        "NectarLink not installed"
    };
    let sy0 = t + sf(160.0);
    fill_rr(l + inn, sy0, r - inn, sy0 + sf(26.0), sf(13.0), p.chip_hover, 1.0);
    let dot = if phone_online { p.accent } else { p.sub2 };
    fill_rr(l + inn + sf(12.0), sy0 + sf(10.0), l + inn + sf(18.0), sy0 + sf(16.0), sf(3.0), dot, 1.0);
    text(st_text, TF_SUB.borrow().as_ref(), l + inn + sf(26.0), sy0, r - inn - sf(8.0), sy0 + sf(26.0), p.text, 1.0);
    if has_phone {
        let phone_name = nd.name.clone().unwrap_or_else(|| "Android Phone".to_string());
        text(crate::lang::keep(&phone_name), TF_T2.borrow().as_ref(), l + inn, t + sf(196.0), r - inn, t + sf(220.0), p.text, 1.0);
        let route = if !nd.online {
            "Disconnected"
        } else if nd.link == "relay" {
            "Internet relay"
        } else if nd.link == "lan" {
            "Local Wi-Fi"
        } else if nd.link == "tailscale" {
            "Tailscale"
        } else {
            "Connected"
        };
        // battery: label, percentage, bar
        let by = t + sf(230.0);
        let (btxt, frac) = if nd.has_battery {
            (format!("{}%{}", nd.battery, if nd.charging { " \u{00B7} charging" } else { "" }), (nd.battery.clamp(0, 100) as f32) / 100.0)
        } else {
            ("Unavailable".to_string(), 0.0)
        };
        let bat_line = format!("Battery  {}", btxt);
        text(&bat_line, TF_SUB.borrow().as_ref(), l + inn, by, r - inn, by + sf(20.0), p.text, 1.0);
        let bar_t = by + sf(24.0);
        fill_rr(l + inn, bar_t, r - inn, bar_t + sf(8.0), sf(4.0), p.track, 1.0);
        if frac > 0.0 {
            let low = nd.battery <= 20 && !nd.charging;
            let col = if low { rgba(232, 72, 72, 1.0) } else { p.accent };
            let bw = ((r - inn) - (l + inn)) * frac;
            fill_rr(l + inn, bar_t, l + inn + bw.max(sf(8.0)), bar_t + sf(8.0), sf(4.0), col, 1.0);
        }
        let ty0 = bar_t + sf(20.0);
        let ty1 = ty0 + sf(54.0);
        let mid = (l + r) * 0.5;
        for (k, (lab, val, g)) in [("Link", route, 0xE701u16), ("Status", if nd.online { "Online" } else { "Offline" }, 0xE8EA)]
            .iter()
            .enumerate()
        {
            let (x0, x1) = if k == 0 { (l + inn, mid - sf(4.0)) } else { (mid + sf(4.0), r - inn) };
            fill_rr(x0, ty0, x1, ty1, sf(12.0), p.chip_hover, 1.0);
            glyph(*g, TF_GLYPH.borrow().as_ref(), x0 + sf(16.0), ty0 + sf(16.0), sf(8.0), p.accent, 1.0);
            text(lab, TF_XS.borrow().as_ref(), x0 + sf(30.0), ty0 + sf(6.0), x1 - sf(6.0), ty0 + sf(26.0), p.sub, 1.0);
            text(val, TF_S.borrow().as_ref(), x0 + sf(10.0), ty0 + sf(28.0), x1 - sf(6.0), ty1 - sf(6.0), p.text, 1.0);
        }
    } else {
        let message = if nl == 0 {
            "NectarLink is not installed on this PC."
        } else {
            match NL_API_STATE.get() {
                NL_API_LOADING => "Loading phone status…",
                NL_API_NO_TOKEN => "NectarLink local API is off. Open NectarLink to enable it.",
                NL_API_AUTH => "Invalid API token. Open NectarLink to refresh access.",
                NL_API_BAD_DATA => "Phone data could not be read.",
                NL_API_READY => "No Android phone connected yet.",
                _ => "NectarLink local API is not responding. Make sure the app is running.",
            }
        };
        st_text_wrap(message, &TF_S, l + inn, t + sf(198.0), r - inn, t + sf(262.0), p.sub);
    }
    let b2b = b - sf(16.0);
    let b2t = b2b - sf(36.0);
    let b1b = b2t - sf(6.0);
    let b1t = b1b - sf(40.0);
    if nl != 0 {
        let mut fy = if has_phone { t + sf(344.0) } else { t + sf(272.0) };
        text("From phone", TF_SS.borrow().as_ref(), l + inn, fy, r - inn, fy + sf(18.0), p.sub, 1.0);
        fy += sf(24.0);
        let feats: [(u16, &str); 3] = [(0xEA8F, "Phone notifications"), (0xE8B7, "Send and receive files"), (0xE77F, "Shared clipboard")];
        for (g, lab) in feats {
            if fy + sf(34.0) > b1t - sf(8.0) {
                break;
            }
            pan_hover(l + inn - sf(6.0), fy, r - inn + sf(6.0), fy + sf(34.0), sf(10.0), PAN_ID_START_NL);
            fill_rr(l + inn, fy + sf(5.0), l + inn + sf(24.0), fy + sf(29.0), sf(8.0), p.accent_soft, 1.0);
            glyph(g, TF_GLYPH.borrow().as_ref(), l + inn + sf(12.0), fy + sf(17.0), sf(9.0), p.text, 1.0);
            text(lab, TF_S.borrow().as_ref(), l + inn + sf(34.0), fy, r - inn, fy + sf(34.0), p.text, 1.0);
            fy += sf(38.0);
        }
    }
    if nl != 0 {
        fill_rr(l + inn, b1t, r - inn, b1b, sf(20.0), p.chip_hover, 1.0);
        pan_hover(l + inn, b1t, r - inn, b1b, sf(20.0), PAN_ID_START_NL);
        text("Open NectarLink", TF_SSC.borrow().as_ref(), l + inn, b1t, r - inn, b1b, p.text, 1.0);
    }
    pan_hover(l + inn, b2t, r - inn, b2b, sf(18.0), PAN_ID_START_PHONE);
    text("Mobile device settings", TF_SC.borrow().as_ref(), l + inn, b2t, r - inn, b2b, p.sub, 1.0);
}

/// the user (picture, name) and the buttons Settings and Power.
fn start_footer(w: f32, m: f32, foot_t: f32) {
    let p = PALETTE.borrow();
    let fy = foot_t + sf(30.0);
    fill_rr(m, foot_t, w - m, foot_t + sf(1.0), 0.0, p.sep, 1.0);
    pan_hover(m - sf(6.0), fy - sf(22.0), m + sf(260.0), fy + sf(22.0), sf(10.0), PAN_ID_START_USER);
    // a neutral picture: the accent is only for live states
    fill_rr(m, fy - sf(16.0), m + sf(32.0), fy + sf(16.0), sf(16.0), p.chip_hover, 1.0);
    let user_ok = ST_USER_OK.get();
    let user_buf: [u16; 128] = *ST_USER.borrow();
    let ini: String = if user_ok && user_buf[0] != 0 {
        let mut c0 = user_buf[0];
        if (b'a' as u16..=b'z' as u16).contains(&c0) {
            c0 -= 32;
        }
        String::from_utf16_lossy(&[c0])
    } else {
        "?".to_string()
    };
    text(&ini, TF_SSC.borrow().as_ref(), m, fy - sf(16.0), m + sf(32.0), fy + sf(16.0), p.text, 1.0);
    let name = if user_ok { from_wide(&user_buf) } else { "Account".to_string() };
    text(&name, TF_B.borrow().as_ref(), m + sf(42.0), fy - sf(12.0), m + sf(260.0), fy + sf(12.0), p.text, 1.0);
    pan_hover(w - m - sf(88.0), fy - sf(20.0), w - m - sf(48.0), fy + sf(20.0), sf(10.0), PAN_ID_START_GEAR);
    glyph(0xE713, TF_GLYPH_MD.borrow().as_ref(), w - m - sf(68.0), fy, sf(10.0), p.glyph, 1.0);
    if ST_POWER.get() != 0 {
        fill_rr(w - m - sf(40.0), fy - sf(20.0), w - m, fy + sf(20.0), sf(10.0), p.active, 1.0);
    }
    pan_hover(w - m - sf(40.0), fy - sf(20.0), w - m, fy + sf(20.0), sf(10.0), PAN_ID_START_POWER);
    glyph(0xE7E8, TF_GLYPH_MD.borrow().as_ref(), w - m - sf(20.0), fy, sf(10.0), p.glyph, 1.0);
}

/// An update waits for a restart; read when the power menu opens.
static ST_UPDATE_READY: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Entries of the power menu: click id, glyph, text.
pub fn power_entries(update: bool) -> Vec<(i32, u16, &'static str)> {
    let mut v = vec![(PAN_ID_START_SLEEP, 0xE708, "Sleep")];
    if update {
        v.push((PAN_ID_START_UPD_RESTART, 0xE777, "Update and restart"));
        v.push((PAN_ID_START_UPD_OFF, 0xE7E8, "Update and shut down"));
    }
    v.push((PAN_ID_START_RESTART, 0xE72C, "Restart"));
    v.push((PAN_ID_START_OFF, 0xE7E8, "Shut down"));
    v
}

/// the power menu above its button, drawn last.
fn start_power_menu(w: f32, h: f32, m: f32, foot_t: f32) {
    pan_hit(0.0, 0.0, w, h, PAN_ID_START_DISMISS);
    let p = PALETTE.borrow();
    let power = ST_POWER.get();
    let ask = power >= 2;
    let rs = power == 2 || power == 5;
    let upd = power >= 5;
    let mut rows = power_entries(ST_UPDATE_READY.get());
    if crate::to_windows::possible() {
        rows.push((PAN_ID_START_WINDOWS, 0xE7F4, "Switch to Windows"));
    }
    let r = w - m;
    let l = r - sf(220.0);
    let b = foot_t - sf(6.0);
    let t = b - if ask { sf(112.0) } else { sf(14.0) + rows.len() as f32 * sf(42.0) };
    for i in 0..4 {
        let e = sf((i * 2) as f32);
        fill_rr(l - e, t - e + sf(3.0), r + e, b + e + sf(3.0), sf(14.0) + e, p.shadow, 0.08);
    }
    surface(l, t, r, b, sf(14.0), p.panel);
    pan_hit(l, t, r, b, PAN_ID_START_PMENU);
    if !ask {
        for (i, &(id, gl, lb)) in rows.iter().enumerate() {
            let y0 = t + sf(8.0) + i as f32 * sf(42.0);
            let y1 = y0 + sf(40.0);
            pan_hover(l + sf(6.0), y0, r - sf(6.0), y1, sf(10.0), id);
            glyph(gl, TF_GLYPH_MD.borrow().as_ref(), l + sf(28.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
            text(lb, TF_B.borrow().as_ref(), l + sf(48.0), y0, r - sf(12.0), y1, p.text, 1.0);
        }
        return;
    }
    let title = match (upd, rs) {
        (true, true) => "Update and restart?",
        (true, false) => "Update and shut down?",
        (false, true) => "Restart now?",
        (false, false) => "Shut down now?",
    };
    text(title, TF_B.borrow().as_ref(), l + sf(16.0), t + sf(12.0), r - sf(16.0), t + sf(36.0), p.text, 1.0);
    text("Save your work first.", TF_SUB.borrow().as_ref(), l + sf(16.0), t + sf(36.0), r - sf(16.0), t + sf(56.0), p.sub, 1.0);
    let by0 = b - sf(48.0);
    let by1 = b - sf(12.0);
    let mid = (l + r) * 0.5;
    fill_rr(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), p.chip, 1.0);
    pan_hover(l + sf(12.0), by0, mid - sf(4.0), by1, sf(18.0), PAN_ID_START_NO);
    text("Cancel", TF_SSC.borrow().as_ref(), l + sf(12.0), by0, mid - sf(4.0), by1, p.text, 1.0);
    fill_rr(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), p.chip_hover, 1.0);
    pan_hover(mid + sf(4.0), by0, r - sf(12.0), by1, sf(18.0), PAN_ID_START_YES);
    let aksi = if rs { "Restart" } else { "Shut down" };
    text(aksi, TF_SSC.borrow().as_ref(), mid + sf(4.0), by0, r - sf(12.0), by1, p.text, 1.0);
}

/// one line of text with the range `mpos..mpos+mlen` in bold. `mpos` and `mlen` are in UTF-16 units. `mpos < 0` means
/// no highlight.
fn st_text_hl(s: &str, f: Option<&IDWriteTextFormat>, l: f32, t: f32, r: f32, b: f32, c: D2D1_COLOR_F, mpos: i32, mlen: i32) {
    let wide = to_wide(s);
    let n = wide.len() as i32;
    if mpos < 0 || mlen <= 0 || mpos >= n {
        text(s, f, l, t, r, b, c, 1.0);
        return;
    }
    let Some(f) = f else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let Ok(lay) = (unsafe { dw.CreateTextLayout(&wide, f, r - l, b - t) }) else {
        text(s, Some(f), l, t, r, b, c, 1.0);
        return;
    };
    let rg = DWRITE_TEXT_RANGE { startPosition: mpos as u32, length: mlen as u32 };
    unsafe {
        let _ = lay.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, rg);
    }
    set_color(c, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(pt2(l, t), &lay, br, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }
}

/// the icon of one result, or a glyph when there is none.
fn st_hit_icon_draw(hh: &StHit, x: f32, y: f32, sz: f32) {
    st_hit_icon_draw_a(hh, x, y, sz, 1.0);
}

/// Like `st_hit_icon_draw`, with opacity `a` (the entrance of All apps) and caller-chosen decode size `decode_px`.
fn st_hit_icon_draw_sized(hh: &StHit, x: f32, y: f32, sz: f32, a: f32, decode_px: i32) {
    let p = PALETTE.borrow();
    if hh.kind == ST_HIT_CALC || hh.kind == ST_HIT_CMD {
        let g: u16 = if hh.kind == ST_HIT_CALC { 0xE8EF } else { 0xE756 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * 0.56, p.glyph, a);
        return;
    }
    let not_loaded = ST_IDX
        .borrow()
        .get(hh.reference as usize)
        .is_some_and(|ix| !ix.icon_tried);
    if hh.kind == ST_HIT_APP_INDEX && not_loaded {
        // On its way (icon_worker.rs): a soft square until then.
        super::start::start_icon_want(hh.reference, decode_px);
        fill_rr(x, y, x + sz, y + sz, sz * 0.25, p.chip, a);
        return;
    }
    let drawn = st_hit_icon_with(hh, decode_px, |ic| {
        if ic.src.is_some() {
            draw_icon_at(ic, x, y, sz, a);
            true
        } else {
            false
        }
    });
    if !drawn {
        let g = if hh.kind == ST_HIT_SETTING { 0xE713 } else { 0xE71D };
        let col = if hh.kind == ST_HIT_SETTING { p.glyph } else { p.sub };
        let scale = if hh.kind == ST_HIT_SETTING { 0.56 } else { 0.5 };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sz * 0.5, y + sz * 0.5, sz * scale, col, a);
    }
}

/// Like `st_hit_icon_draw`, with opacity `a` at preview resolution (56 DIP).
fn st_hit_icon_draw_a(hh: &StHit, x: f32, y: f32, sz: f32, a: f32) {
    st_hit_icon_draw_sized(hh, x, y, sz, a, s(56.0));
}

/// adds " · <parent folder>" from the file's full path. Nothing is added for a path without '\'. The folder name is
/// limited to 259 UTF-16 units.
fn st_append_parent(dst: &mut String, path: &str) {
    let Some(end) = path.rfind('\\') else { return };
    let start = path[..end].rfind('\\').map_or(0, |i| i + 1);
    if end <= start {
        return;
    }
    let seg: Vec<u16> = path[start..end].encode_utf16().take(259).collect();
    dst.push_str(" \u{00B7} ");
    dst.push_str(&String::from_utf16_lossy(&seg));
}

/// the query looks for files, the index isn't ready and there are no file results.
fn st_web_indexing() -> bool {
    let q = from_wide(&ST_QUERY.borrow()[..]);
    let mut rest: &str = "";
    let mode = w12_query_classify(&q, Some(&mut rest));
    if (mode != W12Q_NORMAL && mode != W12Q_FILES) || rest.is_empty() {
        return false;
    }
    if !fs_indexing() {
        return false;
    }
    let n = ST_N_HITS.get().max(0) as usize;
    let hits = ST_HITS.borrow();
    if hits.iter().take(n).any(|h| h.kind == ST_HIT_FILE) {
        return false;
    }
    true
}

/// the small text below a result's name.
fn st_hit_kind(hh: &StHit) -> String {
    if hh.kind == ST_HIT_SETTING {
        if st_setting_is_app(hh.reference.max(0) as usize) {
            return "App".to_string();
        }
        return "Windows Settings".to_string();
    }
    if hh.kind == ST_HIT_CALC {
        return "Calculator \u{00B7} Enter to copy".to_string();
    }
    if hh.kind == ST_HIT_CMD {
        return "Command \u{00B7} Ctrl+Shift+Enter as admin".to_string();
    }
    if hh.kind == ST_HIT_FILE {
        if let Some(fs) = st_fs_result() {
            if hh.reference >= 0 && hh.reference < fs.n {
                let idx = hh.reference as usize;
                let f = fs.flags[idx];
                let mut out = String::from(if f & crate::files::model::W12FX_DIR != 0 {
                    "Folder"
                } else if f & crate::files::model::W12FX_RECENT != 0 {
                    "Recent"
                } else {
                    "File"
                });
                let p = &fs.path[idx];
                let end = p.iter().position(|&c| c == 0).unwrap_or(p.len());
                let path = String::from_utf16_lossy(&p[..end]);
                st_append_parent(&mut out, &path);
                return out;
            }
        }
    }
    if hh.kind == ST_HIT_APP_LIST {
        let apps = APPS.borrow();
        if let Some(a) = apps.get(hh.reference as usize) {
            if !a.wins.is_empty() {
                return "App \u{2022} Running".to_string();
            }
            if a.pin >= 0 || a.spin != 0 {
                return "App \u{2022} Pinned".to_string();
            }
        }
    }
    "App".to_string()
}

/// one result. `k == ST_N_HITS` is the row "Search the web".
fn st_res_row(k: i32, x0: f32, y0: f32, x1: f32, y1: f32, big: bool) {
    let p = PALETTE.borrow();
    let sel = k == ST_SEL.get();
    if sel {
        fill_rr(x0, y0, x1, y1, sf(10.0), p.chip_hover, 1.0);
        let cy = (y0 + y1) * 0.5;
        let half = sf(if big { 10.0 } else { 8.0 });
        fill_rr(x0, cy - half, x0 + sf(3.0), cy + half, sf(1.5), p.accent, 1.0);
    }
    let n_hits = ST_N_HITS.get();
    let id = if k == n_hits { PAN_ID_START_FILES } else { PAN_ID_START_RES + k };
    pan_hover(x0, y0, x1, y1, sf(10.0), id);
    if k == n_hits {
        // the label uses the text after the prefix; the small text while the index isn't ready
        let q = from_wide(&ST_QUERY.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        let full_label = format!("Search the web: \u{201C}{}\u{201D}", rest);
        // at most START_MAXQ + 40 units with the NUL
        let wide: Vec<u16> = full_label.encode_utf16().take(START_MAXQ as usize + 39).collect();
        let label = String::from_utf16_lossy(&wide);
        glyph(0xE774, TF_GLYPH_MD.borrow().as_ref(), x0 + sf(26.0), (y0 + y1) * 0.5, sf(10.0), p.glyph, 1.0);
        if st_web_indexing() {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0 + sf(3.0), x1 - sf(30.0), y0 + sf(21.0), p.text, 1.0);
            text("Indexing files\u{2026}", TF_SUB.borrow().as_ref(), x0 + sf(48.0), y0 + sf(21.0), x1 - sf(30.0), y1 - sf(1.0), p.sub, 1.0);
        } else {
            text(&label, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, 1.0);
        }
        glyph(0xE76C, TF_GLYPH_SM.borrow().as_ref(), x1 - sf(18.0), (y0 + y1) * 0.5, sf(8.0), p.sub, 1.0);
        return;
    }
    // copy the result, so that ST_HITS is no longer borrowed while drawing
    let hh: StHit = {
        let hits = ST_HITS.borrow();
        match hits.get(k as usize) {
            Some(h) => *h,
            None => return,
        }
    };
    if big {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(36.0)) * 0.5, sf(36.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_B.borrow().as_ref(), x0 + sf(62.0), y0 + sf(12.0), x1 - sf(12.0), y0 + sf(34.0), p.text, hh.match_pos, hh.match_len);
        let ket = st_hit_kind(&hh);
        text(&ket, TF_SUB.borrow().as_ref(), x0 + sf(62.0), y0 + sf(34.0), x1 - sf(12.0), y0 + sf(52.0), p.sub, 1.0);
    } else {
        st_hit_icon_draw(&hh, x0 + sf(14.0), y0 + (y1 - y0 - sf(24.0)) * 0.5, sf(24.0));
        let name = st_hit_name(&hh);
        st_text_hl(&name, TF_S.borrow().as_ref(), x0 + sf(48.0), y0, x1 - sf(10.0), y1, p.text, hh.match_pos, hh.match_len);
    }
}

/// Makes the text "“<rest>”" with at most `START_MAXQ + 39` UTF-16 units.
fn st_query_quoted_label(rest: &str) -> String {
    let quoted = format!("\u{201C}{}\u{201D}", rest);
    let wide: Vec<u16> = quoted.encode_utf16().take(START_MAXQ as usize + 39).collect();
    String::from_utf16_lossy(&wide)
}

/// the preview on the right for the selected result.
fn st_preview(l: f32, t: f32, r: f32, b: f32) {
    let p = PALETTE.borrow();
    fill_rr(l, t, r, b, sf(18.0), p.chip, 1.0);
    let cx = (l + r) * 0.5;
    let inn = sf(18.0);
    let sel = ST_SEL.get();
    let files = sel >= ST_N_HITS.get();
    let hit: Option<StHit> = if files { None } else { ST_HITS.borrow().get(sel as usize).copied() };
    let mut y = t + sf(36.0);
    if files {
        glyph(0xE774, TF_GLYPH_LG.borrow().as_ref(), cx, y + sf(28.0), sf(28.0), p.glyph, 1.0);
    } else if let Some(hh) = hit.as_ref() {
        st_hit_icon_draw(hh, cx - sf(28.0), y, sf(56.0));
    }
    y += sf(72.0);
    let title = if files {
        let q = from_wide(&ST_QUERY.borrow()[..]);
        let mut rest: &str = "";
        w12_query_classify(&q, Some(&mut rest));
        st_query_quoted_label(rest)
    } else {
        hit.as_ref().map(st_hit_name).unwrap_or_default()
    };
    st_text_wrap_c(&title, &TF_MEDC, l + inn, y, r - inn, y + sf(44.0), p.text);
    y += sf(46.0);
    let ket = if files {
        "Open in browser".to_string()
    } else {
        hit.as_ref().map(st_hit_kind).unwrap_or_default()
    };
    text(&ket, TF_SC.borrow().as_ref(), l + inn, y, r - inn, y + sf(18.0), p.sub, 1.0);
    y += sf(34.0);
    fill_rr(l + inn, y, r - inn, y + 1.0, 0.0, p.sep, 1.0);
    y += sf(14.0);
    let bh = sf(40.0);
    fill_rr(l + inn, y, r - inn, y + bh, sf(20.0), p.chip_hover, 1.0);
    pan_hover(l + inn, y, r - inn, y + bh, sf(20.0), PAN_ID_START_OPEN);
    let icon: u16 = if files { 0xE721 } else { 0xE8A7 };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), l + inn + sf(22.0), y + bh * 0.5, sf(8.0), p.glyph, 1.0);
    let aksi = if files { "Search" } else { "Open" };
    text(aksi, TF_SSC.borrow().as_ref(), l + inn, y, r - inn, y + bh, p.text, 1.0);
    text("\u{2191} \u{2193} select  \u{2022}  Enter open", TF_XSC.borrow().as_ref(), l + inn, b - sf(34.0), r - inn, b - sf(14.0), p.sub2, 1.0);
}

/// the search box with its caret, or a placeholder when it is empty.
fn start_query_draw(m: f32, top: f32, lx1: f32) {
    let p = PALETTE.borrow();
    let q_len = ST_Q_LEN.get();
    if q_len == 0 {
        text(
            "Type to search apps, settings, or files",
            TF_B.borrow().as_ref(),
            m + sf(44.0),
            top,
            lx1 - sf(14.0),
            top + sf(44.0),
            p.sub,
            1.0,
        );
        return;
    }
    let x = m + sf(44.0);
    let right = lx1 - sf(14.0);
    let q = st_query_text();
    let (caret, sel) = crate::text_edit::view("start", &q);
    let x_of = |at: usize| (x + super::core_c1::measure_text(&q[..at], TF_B.borrow().as_ref())).min(right);
    if !sel.is_empty() {
        fill_rr(x_of(sel.start) - sf(1.0), top + sf(10.0), x_of(sel.end) + sf(1.0), top + sf(34.0), sf(4.0), p.accent, 0.45);
    }
    text(&q, TF_B.borrow().as_ref(), x, top, right, top + sf(44.0), p.text, 1.0);
    if sel.is_empty() {
        let cx = x_of(caret) + sf(1.0);
        fill_rr(cx, top + sf(13.0), cx + sf(1.5), top + sf(31.0), 0.0, p.accent, 1.0);
    }
}

/// "All apps", the letters at the right edge, then the Phone card, the footer and the power menu.
/// Optimized for zero heap allocations per frame, 28-DIP lazy icon decode (matching 22-DIP draw size),
/// aliased axis-aligned clip on software D2D, and subpixel refresh-rate-aware scrolling.
fn start_all_apps_draw(w: f32, h: f32, m: f32, lx1: f32, px0: f32, px1: f32, top: f32, sec_y: f32, body_bot: f32, foot_t: f32) {
    let perf_t0 = std::time::Instant::now();
    st_all_apps_ensure();
    let p = PALETTE.borrow();
    text("All apps", TF_SS.borrow().as_ref(), m, sec_y, lx1, sec_y + sf(18.0), p.sub, 1.0);
    let bx0 = lx1 - sf(82.0);
    let by0 = sec_y - sf(4.0);
    let by1 = by0 + sf(26.0);
    fill_rr(bx0, by0, lx1, by1, sf(13.0), p.chip_hover, 1.0);
    pan_hover(bx0, by0, lx1, by1, sf(13.0), PAN_ID_START_HOME);
    text("Home", TF_SSC.borrow().as_ref(), bx0, by0, lx1, by1, p.text, 1.0);

    let list_top = sec_y + sf(26.0);
    let list_bottom = body_bot - sf(2.0);
    let row_h = sf(36.0);
    let row_step = sf(40.0);
    let strip_w = sf(20.0);
    let list_right = lx1 - strip_w - sf(4.0);
    ST_ALL_ROW_STEP.set(row_step.round() as i32);
    ST_ALL_VIEW_HEIGHT.set((list_bottom - list_top).round() as i32);
    st_all_apps_clamp_scroll();
    let n_apps = st_all_len();
    if n_apps == 0 {
        let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && ST_IDX.borrow().is_empty();
        let note = if busy { "Loading app list\u{2026}" } else { "No apps found yet" };
        text(note, TF_S.borrow().as_ref(), m, list_top, list_right, list_top + sf(22.0), p.sub, 1.0);
    } else {
        let scroll_f = ST_ALL_SCROLL_F.get().clamp(0.0, st_all_apps_max_scroll() as f32);
        let scroll = scroll_f.round() as i32;
        let step = ST_ALL_ROW_STEP.get();
        let range = w12_start_visible_items(n_apps, scroll, step, ST_ALL_VIEW_HEIGHT.get());
        let selected = ST_ALL_SELECTED.get();
        let clip = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
            left: (m - sf(2.0)).floor(),
            top: list_top.floor(),
            right: (list_right + sf(2.0)).ceil(),
            bottom: list_bottom.ceil(),
        };
        if let Some(rt) = RT.borrow().as_ref() {
            // ALIASED clip on an integer-aligned rectangle avoids per-pixel AA coverage overhead on software D2D.
            unsafe {
                rt.PushAxisAlignedClip(&clip, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED)
            };
        }
        let enter_ms = all_enter_k() * aether_core::anim::scale_ms(ALL_ENTER_MS);
        let entering = enter_ms < aether_core::anim::scale_ms(ALL_ENTER_MS);
        let icon_decode_px = s(28.0);
        let tf_ssc = TF_SSC.borrow();
        let tf_s = TF_S.borrow();
        let tf_glyph_md = TF_GLYPH_MD.borrow();
        let all_refs = ST_ALL_APPS.borrow();
        let all_meta = ST_ALL_META.borrow();
        for i in range.first..range.last {
            let iu = i as usize;
            let (Some(&rf), Some(&meta)) = (all_refs.get(iu), all_meta.get(iu)) else {
                continue;
            };
            let (e, a) = if entering {
                let j = (i - range.first).min(14) as f32;
                let kr = ((enter_ms - j * 10.0) / 160.0).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - kr).powi(3);
                (ease, ease)
            } else {
                (1.0, 1.0)
            };
            let y = list_top + (i as f32 * step as f32 - scroll_f) + (1.0 - e) * sf(14.0);
            if y + row_h <= list_top || y >= list_bottom || a <= 0.0 {
                continue;
            }
            if meta.starts_group {
                if i > 0 && y - sf(2.0) > list_top {
                    fill_rr(m + sf(30.0), y - sf(2.5), list_right - sf(8.0), y - sf(1.5), 0.0, p.sep, a);
                }
                fill_rr(m, y + sf(6.0), m + sf(24.0), y + sf(30.0), sf(8.0), p.chip, a);
                text(meta.group, tf_ssc.as_ref(), m, y + sf(6.0), m + sf(24.0), y + sf(30.0), p.accent, a);
            }
            let x0 = m + sf(30.0);
            let x1 = list_right;
            let id = PAN_ID_START_ALL_APP + i;
            if selected == i {
                fill_rr(x0, y, x1, y + row_h, sf(9.0), p.chip_hover, a);
                fill_rr(x0, y + sf(9.0), x0 + sf(2.0), y + sf(27.0), sf(1.0), p.accent, a);
            }
            // click boxes are clipped to the list, so that a cut row doesn't take clicks on the header or footer
            pan_hover(x0, y.max(list_top), x1, (y + row_h).min(list_bottom), sf(9.0), id);
            if rf.kind == 0 {
                let hit = StHit {
                    kind: ST_HIT_APP_INDEX,
                    reference: rf.reference,
                    score: 0,
                    match_pos: -1,
                    match_len: 0,
                    order: 0,
                };
                st_hit_icon_draw_sized(&hit, x0 + sf(9.0), y + sf(7.0), sf(22.0), a, icon_decode_px);
            } else {
                let drawn = {
                    let mut apps = APPS.borrow_mut();
                    match apps.get_mut(rf.reference as usize) {
                        Some(app) if app.icon.src.is_some() => {
                            draw_icon_at(&mut app.icon, x0 + sf(9.0), y + sf(7.0), sf(22.0), a);
                            true
                        }
                        _ => false,
                    }
                };
                if !drawn {
                    glyph(0xE71D, tf_glyph_md.as_ref(), x0 + sf(20.0), y + sf(18.0), sf(11.0), p.sub, a);
                }
            }
            st_all_app_with_name(rf, |name| {
                text(crate::lang::keep(name), tf_s.as_ref(), x0 + sf(42.0), y, x1 - sf(8.0), y + row_h, p.text, a);
            });
        }
        // Prefetch up to 2 icons just below the visible fold so scrolling down feels instant.
        for i in range.last..(range.last + 2).min(n_apps) {
            if let Some(&rf) = all_refs.get(i as usize) {
                if rf.kind == 0 {
                    super::start::start_icon_want(rf.reference, icon_decode_px);
                }
            }
        }
        drop(all_meta);
        drop(all_refs);
        drop(tf_glyph_md);
        drop(tf_s);
        drop(tf_ssc);
        if let Some(rt) = RT.borrow().as_ref() {
            unsafe { rt.PopAxisAlignedClip() };
        }
    }

    let letter_h = (list_bottom - list_top) / 26.0;
    let letter_x = lx1 - strip_w;
    let tf_xsc = TF_XSC.borrow();
    for (i, &letter) in super::start::ALPHA_LABELS.iter().enumerate() {
        let y = list_top + i as f32 * letter_h;
        pan_hover(letter_x, y, lx1, y + letter_h, sf(4.0), PAN_ID_START_ALPHA + i as i32);
        text(letter, tf_xsc.as_ref(), letter_x, y, lx1, y + letter_h, p.sub, 1.0);
    }
    drop(tf_xsc);
    start_side_card(px0, top, px1, body_bot);
    start_footer(w, m, foot_t);
    if ST_POWER.get() != 0 {
        start_power_menu(w, h, m, foot_t);
    }
    if ST_ALL_ANIM_ON.get() {
        let us = perf_t0.elapsed().as_micros() as u64;
        let (f, tot, mx) = ST_ALL_PERF.get();
        ST_ALL_PERF.set((f.saturating_add(1), tot.saturating_add(us), mx.max(us)));
    }
}

/// everything in the Start panel. Called from panel.rs (`start_draw`).
pub fn start_draw(w: f32, h: f32) {
    start_build_lists();
    let m = sf(22.0);
    let cg = sf(8.0);
    let top = sf(20.0);
    let col_gap = sf(22.0);
    let side_mode = start_side_card_mode();
    let show_side = side_mode != StartSideCard::None || ST_Q_LEN.get() != 0;
    let phone_w = if show_side { sf(272.0) } else { 0.0 };
    let lx1 = if show_side { w - m - phone_w - col_gap } else { w - m }; // right side of the left column
    let px0 = w - m - phone_w; // cards on the right
    let px1 = w - m;
    let body_bot = h - sf(72.0);
    let foot_t = h - sf(60.0);
    let sec_y = top + sf(66.0);
    let list_y = sec_y + sf(22.0);
    let row_h = sf(52.0);
    let row_gap = sf(6.0);
    // Recent 2x2, its bottom = bodyBot
    let rec_lbl = body_bot - sf(24.0) - 2.0 * row_h - row_gap;
    let rec_y = rec_lbl + sf(24.0);
    let rw = (lx1 - m - cg) / 2.0; // width of one column
    let p = PALETTE.borrow();

    // search box
    fill_rr(m, top, lx1, top + sf(44.0), sf(22.0), p.chip, 1.0);
    pan_hover(m, top, lx1, top + sf(44.0), sf(22.0), PAN_ID_START_Q);
    glyph(0xE721, TF_GLYPH.borrow().as_ref(), m + sf(22.0), top + sf(22.0), sf(10.0), p.sub, 1.0);
    start_query_draw(m, top, lx1);

    if ST_Q_LEN.get() != 0 {
        let mut y = sec_y;
        let list_bot = body_bot;
        let n_hits = ST_N_HITS.get();
        if n_hits != 0 {
            text("Best match", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
            y += sf(24.0);
            st_res_row(0, m, y, lx1, y + sf(64.0), true);
            y += sf(64.0) + sf(12.0);
            if n_hits > 1 {
                text("Apps", TF_SS.borrow().as_ref(), m, y, lx1, y + sf(18.0), p.sub, 1.0);
                y += sf(24.0);
            }
            let rh = sf(40.0);
            // keep the selected row visible: move the list when the selection is below it
            let fit = ((list_bot - sf(52.0) - y) / (rh + sf(2.0))) as i32;
            let sel = ST_SEL.get();
            let mut first = 1;
            if fit > 0 && sel < n_hits && sel >= first + fit {
                first = sel - fit + 1;
            }
            for k in first..n_hits.min(first + fit) {
                st_res_row(k, m, y, lx1, y + rh, false);
                y += rh + sf(2.0);
            }
        } else {
            let busy = ST_IDX_BUSY.load(std::sync::atomic::Ordering::SeqCst) && ST_IDX.borrow().is_empty();
            let note = if busy { "Loading app list\u{2026}" } else { "No matching apps" };
            text(note, TF_S.borrow().as_ref(), m, y, lx1, y + sf(20.0), p.sub, 1.0);
            y += sf(30.0);
        }
        y += sf(6.0);
        fill_rr(m + sf(10.0), y, lx1 - sf(10.0), y + 1.0, 0.0, p.sep, 1.0);
        y += sf(8.0);
        st_res_row(n_hits, m, y, lx1, y + sf(40.0), false);
        st_preview(px0, top, px1, body_bot);
        start_footer(w, m, foot_t);
        if ST_POWER.get() != 0 {
            start_power_menu(w, h, m, foot_t);
        }
        return;
    }

    if ST_ALL_APPS_MODE.get() {
        start_all_apps_draw(w, h, m, lx1, px0, px1, top, sec_y, body_bot, foot_t);
        return;
    }

    text("Pinned", TF_SS.borrow().as_ref(), m, sec_y, lx1, sec_y + sf(18.0), p.sub, 1.0);
    {
        // the number of pinned programs in a small chip beside the title
        let n = ST_PIN.borrow().len();
        if n > 0 {
            let cx0 = m + sf(82.0);
            fill_rr(cx0, sec_y + sf(1.0), cx0 + sf(28.0), sec_y + sf(17.0), sf(8.0), p.chip, 1.0);
            text(&n.to_string(), TF_XSC.borrow().as_ref(), cx0, sec_y + sf(1.0), cx0 + sf(28.0), sec_y + sf(17.0), p.sub, 1.0);
        }
    }
    let all_x0 = lx1 - sf(108.0);
    let all_y0 = sec_y - sf(4.0);
    fill_rr(all_x0, all_y0, lx1, all_y0 + sf(26.0), sf(13.0), p.chip_hover, 1.0);
    pan_hover(all_x0, all_y0, lx1, all_y0 + sf(26.0), sf(13.0), PAN_ID_START_ALL_VIEW);
    text("All apps", TF_SSC.borrow().as_ref(), all_x0, all_y0, lx1, all_y0 + sf(26.0), p.text, 1.0);
    let pins: Vec<i32> = ST_PIN.borrow().clone();
    if pins.is_empty() {
        text("No pinned apps yet", TF_S.borrow().as_ref(), m, list_y, lx1, list_y + sf(20.0), p.sub, 1.0);
    }
    let cell_w = (lx1 - m - 5.0 * cg) / 6.0;
    let cell_h = (rec_lbl - sf(24.0) - list_y - 3.0 * cg) / 4.0;
    for (i, &ai) in pins.iter().enumerate() {
        let x0 = m + (i % 6) as f32 * (cell_w + cg);
        let y0 = list_y + (i / 6) as f32 * (cell_h + cg);
        start_pin_cell(ai, x0, y0, x0 + cell_w, y0 + cell_h);
        if ST_HOME_SEL.get() == i as i32 {
            home_focus_ring(x0, y0, x0 + cell_w, y0 + cell_h, p.accent);
        }
    }
    text("Recent", TF_SS.borrow().as_ref(), m, rec_lbl, lx1, rec_lbl + sf(18.0), p.sub, 1.0);
    let recs: Vec<i32> = ST_REC.borrow().clone();
    if recs.is_empty() {
        text("No running apps yet", TF_S.borrow().as_ref(), m, rec_y, lx1, rec_y + sf(20.0), p.sub, 1.0);
    }
    for (i, &ai) in recs.iter().take(4).enumerate() {
        let y0 = rec_y + (i / 2) as f32 * (row_h + row_gap);
        let x0 = m + (i % 2) as f32 * (rw + cg);
        start_row(ai, PAN_ID_START_REC + ai, x0, y0, x0 + rw, y0 + row_h);
        if ST_HOME_SEL.get() == (pins.len() + i) as i32 {
            home_focus_ring(x0, y0, x0 + rw, y0 + row_h, p.accent);
        }
    }
    start_side_card(px0, top, px1, body_bot);
    start_footer(w, m, foot_t);
    if ST_POWER.get() != 0 {
        start_power_menu(w, h, m, foot_t);
    }
}
