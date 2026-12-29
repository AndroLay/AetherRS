//! What the user makes their own: shortcuts, screen corners, rules for windows, automatic tiling, and dimming the
//! windows in the background. Everything is off until it is chosen, and what is off has no window, hook, or timer.
//!
//! - `[keys] <action>=Ctrl+Alt+T` in settings.ini; `app1`..`app5` start the program in `app1path`..
//! - `[corners] tl|tr|bl|br=<action>`: a window of 2x2 pixels in the corner notices the mouse, so nothing has to watch it.
//! - `window-rules.txt`: one line per program, made from the taskbar ("Always open like this").
//! - `[windows] autotile`, `[windows] dim` (0 = off, else percent).

use super::prelude::*;
use std::path::PathBuf;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, MonitorFromWindow, BLACK_BRUSH, HBRUSH, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- actions

/// What a shortcut or a corner can do: name in settings.ini and text in Settings.
pub const ACTIONS: &[(&str, &str)] = &[
    ("start", "Open Start"),
    ("desktop", "Show the desktop"),
    ("taskview", "Show all windows"),
    ("notifications", "Notifications and calendar"),
    ("edit", "Edit the desktop"),
    ("tile", "Arrange all windows"),
    ("large", "Make this window the large one"),
    ("float", "Leave this window out of the arrangement, or back in"),
    ("ontop", "Keep this window on top, or no longer"),
    ("snap", "Choose a window layout"),
    ("shot", "Take a screenshot"),
    ("clipboard", "Clipboard history"),
    ("emoji", "Emoji"),
    ("mic", "Mute the microphone"),
    ("nextback", "Next background"),
    ("nextspace", "Next workspace"),
    ("lock", "Lock the PC"),
    ("settings", "AetherRS Settings"),
];

/// Built-in AetherRS and Windows system shortcuts (`keys`, `title`, `behavior_note`, `aether_handled_in_shell`).
pub const BUILTIN_SHORTCUTS: &[(&str, &str, &str, bool)] = &[
    ("Win", "Open Start menu", "AetherRS Start in Shell mode; Windows Start in Alongside/Apps-only", true),
    ("Win+S", "Search apps, files, and settings", "AetherRS Search in Shell mode; Windows Search otherwise", true),
    ("Win+A", "Quick Settings", "AetherRS Quick Settings in Shell mode", true),
    ("Win+N", "Notifications and calendar", "AetherRS notifications in Shell mode", true),
    ("Win+Alt+N", "Toggle Notch / Island", "Opens or closes the AetherRS Notch when enabled", true),
    ("Win+D", "Show or hide desktop", "Minimizes or restores open windows", true),
    ("Win+Tab", "Task View", "Shows open windows and workspaces", true),
    ("Win+E", "File Explorer", "Opens AetherRS File Explorer when registered", true),
    ("Win+I", "Settings", "Opens AetherRS Settings (or Windows Settings if Own Settings is off)", true),
    ("Win+X", "Quick Link menu", "Power-user tools menu (Terminal, Device Manager, Disk, Settings)", true),
    ("Win+V", "Clipboard history", "AetherRS clipboard history when enabled", true),
    ("Win+.", "Emoji picker", "AetherRS emoji panel in Shell mode", true),
    ("Win+Shift+S", "Screenshot / Snipping Tool", "AetherRS Snipping Tool when registered", true),
    ("Win+G", "Xbox Game Bar", "Launches Windows Game Bar overlay when installed and enabled", true),
    ("Win+L", "Lock PC", "Always handled directly by Windows (cannot be overridden)", false),
    ("Win+R", "Run dialog", "Opens the Run command dialog", false),
    ("Alt+Tab", "Switch windows", "AetherRS window switcher in Shell mode", true),
    ("Ctrl+Shift+Esc", "Task Manager", "Opens Task Manager (Windows or AetherRS Task Manager)", false),
    ("Ctrl+Alt+Shift+Backspace", "Emergency switch to Windows Explorer", "Always active via aetherboot recovery guard", true),
];

/// Check whether `(mods, vk)` conflicts with a reserved built-in shortcut or a live OS/app hotkey.
/// Performs a real non-destructive `RegisterHotKey` + `UnregisterHotKey` probe on Windows.
pub fn shortcut_conflict(mods: u32, vk: u32) -> Option<String> {
    if let Some(txt) = keys_text(mods, vk) {
        if let Some((k, title, _, _)) = BUILTIN_SHORTCUTS.iter().find(|(k, _, _, _)| k.eq_ignore_ascii_case(&txt)) {
            return Some(format!("Reserved built-in shortcut: {title} ({k})"));
        }
    }
    const PROBE_ID: i32 = 0x7E51;
    // SAFETY: probes whether Windows or another app currently holds this hotkey, then immediately releases it.
    let ok = unsafe { RegisterHotKey(None, PROBE_ID, HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0), vk) }.is_ok();
    if ok {
        let _ = unsafe { UnregisterHotKey(None, PROBE_ID) };
        None
    } else {
        Some("Already in use by Windows or another running app".into())
    }
}

/// Centralized `shortcuts.ini` path inside the AetherRS install/data folder.
pub fn shortcuts_file_path() -> PathBuf {
    aether_core::ini::install_dir().join(aether_schema::shortcuts::SHORTCUTS_FILE)
}

/// Read a custom shortcut value from `shortcuts.ini` (`[keys]`), falling back transparently
/// to `settings.ini` (`[keys]`) for seamless upgrades from 0.7.x.
/// Thread-safe: reads via `aether_core::ini::IniStore` without touching shell UI `RefCell` globals.
pub fn shortcuts_get(key: &str) -> String {
    if let Ok(text) = std::fs::read_to_string(shortcuts_file_path()) {
        let map = aether_schema::shortcuts::parse_shortcuts_ini(&text);
        if let Some(v) = map.get(key) {
            return v.clone();
        }
    }
    aether_core::ini::IniStore::new()
        .get("keys", key)
        .unwrap_or_default()
}

/// Write or remove a custom shortcut entry in `shortcuts.ini` (atomic temp+rename).
/// Keeps `[keys]` normalized so `shortcuts.ini` is the single source of truth.
pub fn shortcuts_set(key: &str, value: Option<&str>) {
    let path = shortcuts_file_path();
    let mut map = std::fs::read_to_string(&path)
        .ok()
        .map(|t| aether_schema::shortcuts::parse_shortcuts_ini(&t))
        .unwrap_or_default();
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => {
            let stored = if key.ends_with("path") {
                v.to_string()
            } else {
                let norm = aether_schema::shortcuts::normalize_chord(v);
                if norm.is_empty() { v.to_string() } else { norm }
            };
            map.insert(key.to_string(), stored);
        }
        None => {
            map.remove(key);
        }
    }
    let out = aether_schema::shortcuts::format_shortcuts_ini(&map);
    let tmp = path.with_extension("ini.tmp");
    if std::fs::write(&tmp, out.as_bytes()).is_ok() {
        let _ = std::fs::rename(&tmp, &path).or_else(|_| {
            let _ = std::fs::remove_file(&path);
            std::fs::rename(&tmp, &path)
        });
    }
}

/// Collect all currently configured custom shortcuts `(action_id, chord)` from `shortcuts.ini`
/// with fallback to `settings.ini`.
pub fn all_custom_shortcuts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for &(id, _) in ACTIONS {
        let v = shortcuts_get(id);
        if !v.trim().is_empty() {
            out.push((id.to_string(), v));
        }
    }
    for n in 1..=APP_SLOTS {
        let id = format!("app{n}");
        let v = shortcuts_get(&id);
        if !v.trim().is_empty() {
            out.push((id, v));
        }
    }
    out
}

/// Programs with a shortcut of their own.
pub const APP_SLOTS: usize = 5;

fn run(action: &str) {
    match action {
        "large" | "float" if AUTOTILE.get() => {
            // SAFETY: no parameters.
            let h = unsafe { GetForegroundWindow() };
            if action == "large" {
                super::tiling::to_first(h);
            } else {
                super::tiling::toggle_out(h);
            }
            tile_after(20);
        }
        "large" | "float" => {}
        "ontop" => {
            // SAFETY: no parameters.
            let h = unsafe { GetForegroundWindow() };
            set_on_top(&[h], !is_on_top(h));
        }
        "edit" => super::widgets::wg_toggle_edit_mode(),
        "nextback" => {
            let video = ini_int("livewall", "on", 0) == 1 && ini_string("livewall", "what", "", 16) == "video";
            if video && crate::wall_library::next_video().is_some() {
                super::livewall_host::sync();
            } else {
                super::slideshow::slideshow_next();
            }
        }
        "nextspace" => super::core_c3b::switch_workspace_async(None),
        "settings" => {
            open_aether_settings(None);
        }
        "lock" => {
            // SAFETY: no parameters.
            let _ = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
        }
        a if a.starts_with("app") => {
            let path = shortcuts_get(&format!("{a}path"));
            if !path.trim().is_empty() {
                shell_open(path.trim());
            }
        }
        a => super::hotkeys::action_run(a),
    }
}

// ---------------------------------------------------------------- on top

pub fn is_on_top(h: HWND) -> bool {
    // SAFETY: a plain question about a window.
    unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

/// Keep windows above all others, or let them go back between them.
pub fn set_on_top(all: &[HWND], on: bool) {
    let mut ok = false;
    for &h in all {
        let mut pid = 0;
        // SAFETY: only windows of other programs; one that is gone or runs as administrator makes the call fail.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == 0 || pid == windows::Win32::System::Threading::GetCurrentProcessId() {
                continue;
            }
            let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
            ok |= SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).is_ok();
        }
    }
    let (text, sign) = match (ok, on) {
        (true, true) => ("This window stays on top", 0xE718),
        (true, false) => ("This window no longer stays on top", 0xE77A),
        _ => ("Windows does not allow this for this window", 0xE783),
    };
    super::hotkeys::hk_toast(text, sign);
}

// ---------------------------------------------------------------- shortcuts

/// Keys with a name: text in settings.ini and virtual key.
const NAMED: &[(&str, u32)] = &[
    ("Space", 0x20), ("Tab", 0x09), ("Enter", 0x0D), ("Backspace", 0x08), ("Insert", 0x2D), ("Delete", 0x2E), ("Home", 0x24), ("End", 0x23),
    ("PageUp", 0x21), ("PageDown", 0x22), ("Left", 0x25), ("Up", 0x26), ("Right", 0x27), ("Down", 0x28), ("Pause", 0x13), ("PrtScn", 0x2C),
    ("Plus", 0xBB), ("Comma", 0xBC), ("Minus", 0xBD), ("Period", 0xBE),
];

/// Text of a combination, e.g. `Ctrl+Alt+T`. `None` for a key without a name.
pub fn keys_text(mods: u32, vk: u32) -> Option<String> {
    let key = match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => NAMED.iter().find(|k| k.1 == vk)?.0.to_string(),
    };
    let mut o = String::new();
    for (m, n) in [(MOD_WIN.0, "Win+"), (MOD_CONTROL.0, "Ctrl+"), (MOD_ALT.0, "Alt+"), (MOD_SHIFT.0, "Shift+")] {
        if mods & m != 0 {
            o.push_str(n);
        }
    }
    Some(o + &key)
}

pub fn keys_parse(s: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut vk = None;
    for p in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match p.to_ascii_lowercase().as_str() {
            "win" => mods |= MOD_WIN.0,
            "ctrl" => mods |= MOD_CONTROL.0,
            "alt" => mods |= MOD_ALT.0,
            "shift" => mods |= MOD_SHIFT.0,
            k => {
                let one = k.as_bytes();
                let v = if one.len() == 1 && one[0].is_ascii_alphanumeric() {
                    u32::from(one[0].to_ascii_uppercase())
                } else if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
                    0x6F + n
                } else {
                    NAMED.iter().find(|n| n.0.eq_ignore_ascii_case(k))?.1
                };
                if vk.replace(v).is_some() {
                    return None; // two keys
                }
            }
        }
    }
    vk.map(|v| (mods, v))
}

/// A shortcut works everywhere, so it must not be one that programs use themselves, like Ctrl+C or a plain letter.
pub fn keys_allowed(mods: u32, vk: u32) -> bool {
    let fkey = (0x70..=0x87).contains(&vk);
    let held = [MOD_CONTROL.0, MOD_ALT.0, MOD_SHIFT.0].iter().filter(|m| mods & **m != 0).count();
    // Alt+F4 closes windows; Ctrl+Alt+Delete belongs to Windows.
    let taken = vk == 0x73 && mods == MOD_ALT.0 || vk == 0x2E && mods & MOD_CONTROL.0 != 0 && mods & MOD_ALT.0 != 0;
    !taken && (mods & MOD_WIN.0 != 0 || held >= 2 || fkey && held >= 1)
}

const KEY_ID0: i32 = 0x5900;
/// Registered shortcuts: what each one does.
static KEYS: SyncCell<RefCell<Vec<String>>> = SyncCell::new(RefCell::new(Vec::new()));

fn keys_stop() {
    let n = std::mem::take(&mut *KEYS.borrow_mut()).len();
    for i in 0..n {
        // SAFETY: ids registered below on our own message window.
        let _ = unsafe { UnregisterHotKey(Some(MSG.get()), KEY_ID0 + i as i32) };
    }
}

fn keys_start() {
    keys_stop();
    let names = ACTIONS.iter().map(|a| a.0.to_string()).chain((1..=APP_SLOTS).map(|n| format!("app{n}")));
    let mut on = Vec::new();
    let mut taken = Vec::new();
    for name in names {
        let text = shortcuts_get(&name);
        let Some((mods, vk)) = keys_parse(&text).filter(|k| keys_allowed(k.0, k.1)) else { continue };
        let id = KEY_ID0 + on.len() as i32;
        // SAFETY: our own message window; the ids are not used elsewhere.
        if unsafe { RegisterHotKey(Some(MSG.get()), id, HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0), vk) }.is_ok() {
            on.push(name);
        } else {
            taken.push(text);
        }
    }
    if !taken.is_empty() {
        log(&format!("own shortcuts: in use by another program: {}", taken.join(", ")));
        hk_toast(&format!("Another program already uses {}", taken.join(", ")), 0xE783);
    }
    *KEYS.borrow_mut() = on;
}

/// WM_HOTKEY of an own shortcut. false = not one of ours.
pub fn key_pressed(id: i32) -> bool {
    let name = usize::try_from(id - KEY_ID0).ok().and_then(|i| KEYS.borrow().get(i).cloned());
    let Some(name) = name else { return false };
    run(&name);
    true
}

// ---------------------------------------------------------------- screen corners & edges (V22)

/// 9 trigger slots: 4 corners + 4 edges (top edge splits left/right around the center Notch zone).
const CORNER_KEYS: [&str; 9] = ["tl", "tr", "bl", "br", "top", "top", "bottom", "left", "right"];
static CORNER_DELAY_MS: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(200));
static CORNER_ALLOW_FS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// `(hwnd, slot_index_0_to_8)` across the primary monitor or all monitors (`[corners] all_monitors`).
static CORNER_WND: SyncCell<RefCell<Vec<(HWND, usize)>>> = SyncCell::new(RefCell::new(Vec::new()));
static CORNER_ACT: SyncCell<RefCell<[String; 9]>> = SyncCell::new(RefCell::new([const { String::new() }; 9]));
/// Done its thing; waits until the mouse has left.
static CORNER_USED: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static CORNER_HIDDEN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Compute non-overlapping `[x, y, w, h]` rectangles for the 4 corners and 4 screen edges
/// (excluding the top-center Notch zone when `notch_on` is true).
pub fn edge_zones(mon: [i32; 4], px: i32, notch_on: bool) -> [[i32; 4]; 9] {
    let [l, t, r, b] = mon;
    let mw = (r - l).max(64);
    let mh = (b - t).max(64);
    let thick = px.clamp(1, 6);
    let cs = (thick * 2).clamp(2, 12);
    let inset = cs.max(24).min(mw / 4).min(mh / 4);
    let cx = l + mw / 2;
    let notch_half = if notch_on { 200.min((mw / 2 - inset - 8).max(0)) } else { 0 };
    let top_l_w = (cx - notch_half - (l + inset)).max(0);
    let top_r_x = cx + notch_half;
    let top_r_w = ((r - inset) - top_r_x).max(0);
    [
        [l, t, cs, cs],                                       // 0: tl
        [r - cs, t, cs, cs],                                  // 1: tr
        [l, b - cs, cs, cs],                                  // 2: bl
        [r - cs, b - cs, cs, cs],                             // 3: br
        [l + inset, t, top_l_w, thick],                       // 4: top (left of Notch)
        [top_r_x, t, top_r_w, thick],                         // 5: top (right of Notch)
        [l + inset, b - thick, (mw - inset * 2).max(0), thick], // 6: bottom
        [l, t + inset, thick, (mh - inset * 2).max(0)],       // 7: left
        [r - thick, t + inset, thick, (mh - inset * 2).max(0)], // 8: right
    ]
}

unsafe extern "system" fn corner_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_LBUTTON};
    match m {
        WM_MOUSEMOVE => {
            // Something is being dragged into the corner/edge: not a wish for the action.
            if !CORNER_USED.get() && GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 {
                SetTimer(Some(h), 1, CORNER_DELAY_MS.get().clamp(50, 1000), None);
            }
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            let _ = KillTimer(Some(h), 1);
            CORNER_USED.set(false);
        }
        WM_TIMER => {
            let _ = KillTimer(Some(h), 1);
            let slot = CORNER_WND.borrow().iter().find(|(w, _)| *w == h).map(|&(_, s)| s);
            let allowed = !FULLSCREEN.get() || CORNER_ALLOW_FS.get();
            if let Some(i) = slot.filter(|_| !CORNER_USED.get() && allowed) {
                CORNER_USED.set(true);
                let a = CORNER_ACT.borrow()[i].clone();
                run(&a);
            }
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

fn corners_start() {
    CORNER_DELAY_MS.set(ini_int("corners", "delay", 200).clamp(50, 1000) as u32);
    let px = ini_int("corners", "px", 2).clamp(1, 6);
    CORNER_ALLOW_FS.set(ini_int("corners", "fullscreen", 0) == 1);
    let all_mon = ini_int("corners", "all_monitors", 0) == 1;
    let acts: [String; 9] = std::array::from_fn(|i| {
        let a = ini_string("corners", CORNER_KEYS[i], "", 40).trim().to_string();
        if ACTIONS.iter().any(|x| x.0 == a) { a } else { String::new() }
    });
    let primary = super::monitors::target_monitor().monitor;
    let mut rects = vec![(primary, true)];
    if all_mon {
        for m in super::monitors::enumerate_monitors() {
            if m.monitor != primary {
                rects.push((m.monitor, false));
            }
        }
    }
    let mut desired: Vec<(usize, [i32; 4])> = Vec::new();
    for (r, is_primary) in rects {
        let zones = edge_zones([r.left, r.top, r.right, r.bottom], px, is_primary && NOTCH_ON.get());
        for (i, z) in zones.into_iter().enumerate() {
            if !acts[i].is_empty() && z[2] > 0 && z[3] > 0 {
                desired.push((i, z));
            }
        }
    }
    let mut wnd = std::mem::take(&mut *CORNER_WND.borrow_mut());
    for (h, _) in wnd.drain(desired.len().min(wnd.len())..) {
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(h) };
        }
    }
    let hide = CORNER_HIDDEN.get() && !CORNER_ALLOW_FS.get();
    for (k, (slot, [x, y, w, h])) in desired.into_iter().enumerate() {
        // SAFETY: plain window calls with valid parameters on the UI thread.
        unsafe {
            if k >= wnd.len() {
                reg_class(w!("AetherRSCorner"), Some(corner_proc), WNDCLASS_STYLES(0), true);
                let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let Ok(hw) = CreateWindowExW(ex, w!("AetherRSCorner"), PCWSTR::null(), WS_POPUP, x, y, w, h, None, None, Some(HI.get()), None) else { continue };
                let _ = SetLayeredWindowAttributes(hw, COLORREF(0), 1, LWA_ALPHA);
                wnd.push((hw, slot));
            } else {
                wnd[k].1 = slot;
            }
            let _ = SetWindowPos(wnd[k].0, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | if hide { SWP_HIDEWINDOW } else { SWP_SHOWWINDOW });
        }
    }
    *CORNER_WND.borrow_mut() = wnd;
    *CORNER_ACT.borrow_mut() = acts;
}

/// The corners and edges go before the line that brings back a hidden taskbar.
pub fn corners_up() {
    if CORNER_HIDDEN.get() && !CORNER_ALLOW_FS.get() {
        return;
    }
    // Edges first, then corners on top so corners always win near intersections.
    let wnd = CORNER_WND.borrow();
    for &(h, slot) in wnd.iter().filter(|&&(_, s)| s >= 4).chain(wnd.iter().filter(|&&(_, s)| s < 4)) {
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
        }
    }
}

/// A full-screen game or film gets the screen for itself. Called often; does something only on a change.
pub fn on_fullscreen(full: bool) {
    if CORNER_HIDDEN.replace(full) == full {
        return;
    }
    let hide = full && !CORNER_ALLOW_FS.get();
    for &(h, _) in CORNER_WND.borrow().iter() {
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(h, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        }
    }
    if full {
        dim_hide();
    } else {
        tile_soon(); // windows may have come or gone meanwhile
    }
}

// ---------------------------------------------------------------- rules for windows

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// Only the screen or "on top" matters.
    Free,
    Max,
    /// Part of the work area: left, top, right, bottom from 0 to 1.
    Part([f32; 4]),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Rule {
    /// File name of the program in small letters, `notepad.exe`.
    pub exe: String,
    pub place: Place,
    /// 1 = first screen; 0 = wherever it opens.
    pub screen: u32,
    pub on_top: bool,
}

impl Rule {
    pub fn line(&self) -> String {
        let place = match self.place {
            Place::Free => "free".into(),
            Place::Max => "max".into(),
            Place::Part(p) => format!("{:.4},{:.4},{:.4},{:.4}", p[0], p[1], p[2], p[3]),
        };
        format!("{}|{place}|{}|{}", self.exe, self.screen, u8::from(self.on_top))
    }

    /// `None` for a line that makes no sense: a window must never end up outside the screen or too small to grab.
    pub fn read(line: &str) -> Option<Rule> {
        let mut p = line.trim().split('|').map(str::trim);
        let exe = p.next()?.to_lowercase();
        if exe.is_empty() || exe.starts_with('#') || exe.contains(['\\', '/']) {
            return None;
        }
        let place = match p.next()? {
            "free" => Place::Free,
            "max" => Place::Max,
            f => {
                let v: Vec<f32> = f.split(',').map_while(|n| n.trim().parse().ok()).collect();
                let f: [f32; 4] = v.try_into().ok()?;
                let sane = f.iter().all(|n| (0.0..=1.0).contains(n)) && f[2] - f[0] >= 0.1 && f[3] - f[1] >= 0.1;
                if !sane {
                    return None;
                }
                Place::Part(f)
            }
        };
        let screen = p.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Some(Rule { exe, place, screen, on_top: p.next() == Some("1") })
    }
}

/// Where `r` lies in the work area `w`.
pub fn part_of(r: [i32; 4], w: [i32; 4]) -> [f32; 4] {
    let (ww, wh) = ((w[2] - w[0]).max(1) as f32, (w[3] - w[1]).max(1) as f32);
    let x = |v: i32| ((v - w[0]) as f32 / ww).clamp(0.0, 1.0);
    let y = |v: i32| ((v - w[1]) as f32 / wh).clamp(0.0, 1.0);
    [x(r[0]), y(r[1]), x(r[2]), y(r[3])]
}

pub fn rules_file() -> PathBuf {
    crate::log::exe_dir().join("window-rules.txt")
}

pub fn rules_load() -> Vec<Rule> {
    let mut v: Vec<Rule> = Vec::new();
    for r in std::fs::read_to_string(rules_file()).unwrap_or_default().trim_start_matches('\u{feff}').lines().filter_map(Rule::read) {
        if !v.iter().any(|x| x.exe == r.exe) {
            v.push(r);
        }
    }
    v
}

pub fn rules_save(v: &[Rule]) -> bool {
    let mut t = String::from("# AetherRS window rules: program|place|screen|on top. Made from the taskbar: right-click an app.\r\n");
    for r in v {
        t.push_str(&r.line());
        t.push_str("\r\n");
    }
    std::fs::write(rules_file(), t).is_ok()
}

static RULES: SyncCell<RefCell<Vec<Rule>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Windows that got their rule, or wait for it. A window that is hidden and shown again keeps what the user did to it.
static SEEN: SyncCell<RefCell<std::collections::VecDeque<isize>>> = SyncCell::new(RefCell::new(std::collections::VecDeque::new()));
static WAITING: SyncCell<RefCell<Vec<(isize, Rule)>>> = SyncCell::new(RefCell::new(Vec::new()));
const T_RULES: usize = 0x5901;
const T_TILE: usize = 0x5902;
static AUTOTILE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub fn rule_of(exe: &str) -> Option<Rule> {
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    RULES.borrow().iter().find(|r| r.exe == exe).cloned()
}

/// "Always open like this": keep the place of `h` for its program, or forget the rule when there is one.
/// true = there is a rule now.
pub fn rule_toggle(exe: &str, h: HWND) -> bool {
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_lowercase();
    if exe.is_empty() {
        return false;
    }
    let mut v = RULES.borrow().clone();
    let had = v.iter().any(|r| r.exe == exe);
    v.retain(|r| r.exe != exe);
    if !had {
        let all = super::monitors::enumerate_monitors();
        let mut r = RECT::default();
        // SAFETY: plain window queries; the frame without its invisible border, else the whole window.
        let (max, top) = unsafe {
            use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() {
                let _ = GetWindowRect(h, &mut r);
            }
            (IsZoomed(h).as_bool(), GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0)
        };
        let c = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        let at = all.iter().position(|m| c.x >= m.monitor.left && c.x < m.monitor.right && c.y >= m.monitor.top && c.y < m.monitor.bottom).unwrap_or(0);
        let w = all[at].work;
        let place = if max { Place::Max } else { Place::Part(part_of([r.left, r.top, r.right, r.bottom], [w.left, w.top, w.right, w.bottom])) };
        // With one screen only, a second one added later should not matter.
        v.push(Rule { exe, place, screen: if all.len() > 1 { at as u32 + 1 } else { 0 }, on_top: top });
    }
    rules_save(&v);
    *RULES.borrow_mut() = v;
    !had
}

/// A window of a program appeared.
pub fn window_shown(h: HWND) {
    if RULES.borrow().is_empty() && !AUTOTILE.get() {
        return;
    }
    let id = h.0 as isize;
    if SEEN.borrow().contains(&id) {
        return;
    }
    {
        let mut s = SEEN.borrow_mut();
        if s.len() == 200 {
            s.pop_front();
        }
        s.push_back(id);
    }
    // SAFETY: only reads the name of the process.
    let exe = unsafe { super::core_c4::window_exe_basename(h) }.unwrap_or_default();
    match rule_of(&exe) {
        Some(r) => {
            WAITING.borrow_mut().push((id, r));
            // Many programs put their window in its last place right after showing it: come after that.
            // SAFETY: timer on our own message window.
            unsafe { SetTimer(Some(MSG.get()), T_RULES, 180, Some(rules_tick)) };
        }
        None => tile_soon(),
    }
}

/// A window of a program is gone; its number may be used again.
pub fn window_gone(h: HWND) {
    SEEN.borrow_mut().retain(|x| *x != h.0 as isize);
    tile_soon();
}

/// Does its program have a window rule?
pub fn has_own_place(h: HWND) -> bool {
    // SAFETY: only reads the name of the process.
    !RULES.borrow().is_empty() && unsafe { super::core_c4::window_exe_basename(h) }.is_some_and(|e| rule_of(&e).is_some())
}

pub fn tiling_on() -> bool {
    AUTOTILE.get()
}

/// Windows came, went, or were moved: arrange them when it is quiet.
pub fn tile_soon() {
    tile_after(260);
}

pub fn tile_after(ms: u32) {
    if AUTOTILE.get() {
        // SAFETY: timer on our own message window; a second window within that time starts it again.
        unsafe { SetTimer(Some(MSG.get()), T_TILE, ms, Some(tile_tick)) };
    }
}

unsafe extern "system" fn tile_tick(_h: HWND, _m: u32, _id: usize, _t: u32) {
    let _ = KillTimer(Some(MSG.get()), T_TILE);
    if AUTOTILE.get() && !FULLSCREEN.get() {
        super::tiling::arrange();
    }
}

unsafe extern "system" fn rules_tick(_h: HWND, _m: u32, _id: usize, _t: u32) {
    let _ = KillTimer(Some(MSG.get()), T_RULES);
    let list = std::mem::take(&mut *WAITING.borrow_mut());
    for (id, r) in list {
        let h = HWND(id as *mut _);
        if IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
            apply(h, &r);
        }
    }
}

fn apply(h: HWND, r: &Rule) {
    let all = super::monitors::enumerate_monitors();
    let mon = if r.screen > 0 {
        all.get(r.screen as usize - 1).copied()
    } else {
        // SAFETY: plain query.
        let hm = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
        let mut mi = windows::Win32::Graphics::Gdi::MONITORINFO { cbSize: size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: mi has its size set.
        let ok = unsafe { windows::Win32::Graphics::Gdi::GetMonitorInfoW(hm, &mut mi) }.as_bool();
        all.iter().find(|m| ok && m.monitor == mi.rcMonitor).or(all.first()).copied()
    };
    // A screen that isn't connected now: leave the window where it is.
    let Some(mon) = mon else { return };
    // SAFETY: async calls to a window of another program; it may be gone, then they fail.
    unsafe {
        // Dialogs and fixed windows keep their size.
        let resizable = GetWindowLongW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
        match r.place {
            Place::Part(p) if resizable => super::snap::snap_to_frac(h, mon.work, p),
            Place::Max if resizable => {
                if r.screen > 0 {
                    let (w, wh) = (mon.work.right - mon.work.left, mon.work.bottom - mon.work.top);
                    let _ = SetWindowPos(h, None, mon.work.left + w / 8, mon.work.top + wh / 8, w * 3 / 4, wh * 3 / 4, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
                }
                let _ = ShowWindowAsync(h, SW_MAXIMIZE);
            }
            _ => {}
        }
        if r.on_top {
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
}

// ---------------------------------------------------------------- dimming

static DIM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static DIM_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));

fn dim_hide() {
    let h = DIM_WND.get();
    if !h.0.is_null() {
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
}

unsafe extern "system" fn dim_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

/// Another window is in front: put the dark layer right behind it.
pub fn on_foreground(fg: HWND) {
    if DIM.get() == 0 {
        return;
    }
    // SAFETY: plain window calls; every handle may be gone, then they fail.
    unsafe {
        let root = GetAncestor(fg, GA_ROOTOWNER);
        let root = if root.0.is_null() { fg } else { root };
        let topmost = GetWindowLongW(root, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        if FULLSCREEN.get() || topmost || !is_task_window(root) {
            return dim_hide(); // the desktop, a menu, Start: nothing to put forward
        }
        let mut h = DIM_WND.get();
        if h.0.is_null() {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(dim_proc),
                hInstance: HI.get(),
                lpszClassName: w!("AetherRSDim"),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
            h = CreateWindowExW(ex, w!("AetherRSDim"), PCWSTR::null(), WS_POPUP, 0, 0, 1, 1, None, None, Some(HI.get()), None).unwrap_or_default();
            if h.0.is_null() {
                return;
            }
            DIM_WND.set(h);
        }
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), (DIM.get().clamp(5, 80) * 255 / 100) as u8, LWA_ALPHA);
        let r = super::monitors::virtual_desktop_rect();
        let _ = SetWindowPos(h, Some(root), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER);
    }
}

// ---------------------------------------------------------------- start, change, stop

/// Read the settings again. Also the start.
pub fn reload() {
    if MSG.get().0.is_null() {
        return;
    }
    keys_start();
    corners_start();
    *RULES.borrow_mut() = rules_load();
    let tile = ini_int("windows", "autotile", 0) == 1;
    super::tiling::reload();
    super::altdrag::reload();
    super::quiet::look();
    super::kbd::look();
    if AUTOTILE.replace(tile) && !tile {
        super::tiling::stop();
    }
    tile_soon();
    let dim = ini_int("windows", "dim", 0).clamp(0, 80);
    if DIM.replace(dim) != dim && dim == 0 {
        let h = DIM_WND.replace(HWND(std::ptr::null_mut()));
        if !h.0.is_null() {
            // SAFETY: our own window; when off it takes no memory.
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}

pub fn stop() {
    keys_stop();
    let corners: Vec<HWND> = std::mem::take(&mut *CORNER_WND.borrow_mut()).into_iter().map(|(h, _)| h).collect();
    for h in corners.into_iter().chain([DIM_WND.replace(HWND(std::ptr::null_mut()))]) {
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}

#[cfg(test)]
mod v22_tests {
    use super::*;

    #[test]
    fn edge_zones_exclude_notch_and_never_overlap_corners() {
        let z = edge_zones([0, 0, 1920, 1080], 2, true);
        // Top-left corner [0,0,4,4], top-left edge starts at x>=24 and ends before center-200 = 760
        assert_eq!(z[0], [0, 0, 4, 4]);
        assert!(z[4][0] >= 24);
        assert!(z[4][0] + z[4][2] <= 1920 / 2 - 200);
        // Top-right edge starts at center+200 = 1160 and stops before 1920-24
        assert!(z[5][0] >= 1920 / 2 + 200);
        assert!(z[5][0] + z[5][2] <= 1920 - 24);
        // Center top (960, 0) is completely free for the Notch
        assert!(z[4][0] + z[4][2] < 960 && z[5][0] > 960);
    }
}
