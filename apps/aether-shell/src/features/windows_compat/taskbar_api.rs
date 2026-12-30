//! What other programs ask of the Windows taskbar, answered by AetherRS when Explorer is not running.
//!
//! - `ITaskbarList` (progress on the taskbar button, badge, hidden buttons). Windows' own object finds the taskbar
//!   window, reads its `TaskbandHWND` property and sends plain messages to that window. Programs start using it after
//!   they received the registered message "TaskbarButtonCreated".
//! - `SHQueryUserNotificationState`: message 0x4EF to the taskbar. Without an answer programs read state 0, which does
//!   not exist, and many then keep their notifications to themselves.
//! - Balloon messages of tray icons (`NIF_INFO`), which Explorer turns into notifications.
//!
//! Message numbers were recorded with a stand-in taskbar on a separate desktop (Windows 11, build 26300).

use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_BUSY};
use aether_shell_rt::drawing::{fill_rr, rgba};
use aether_shell_rt::icons::{Icon, draw_icon_at, icon_free, icon_from_hicon};
use aether_shell_rt::notch::NtNotif;
use aether_shell_rt::paths::file_description;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::{FULLSCREEN, WM_SHELLHOOK};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::{HI, s, sf};
use crate::log::log;
use crate::wide::from_wide;

/// `SHQueryUserNotificationState` -> taskbar window.
pub const MSG_NOTIFY_STATE: u32 = WM_USER + 239;

// ITaskbarList -> window in the TaskbandHWND property. WPARAM = the program's window.
const TB_PROGRESS: u32 = WM_USER + 64; // LPARAM 0..=0xFFFF
const TB_STATE: u32 = WM_USER + 65; // LPARAM = TBPF_*
const TB_OVERLAY: u32 = WM_USER + 79; // LPARAM = HICON or 0
/// Sent as the shell hook message: WPARAM 1 = AddTab, 2 = DeleteTab, LPARAM = window.
const TAB_ADD: usize = 1;
const TAB_DELETE: usize = 2;

const BAND_CLASS: PCWSTR = w!("AetherRSTaskBand");
const BAND_PROP: PCWSTR = w!("TaskbandHWND");
/// Programs with a button state at the same time; more are ignored.
const MAX_BUTTONS: usize = 256;

pub const TBPF_NONE: u32 = 0;
pub const TBPF_INDETERMINATE: u32 = 1;
pub const TBPF_NORMAL: u32 = 2;
pub const TBPF_ERROR: u32 = 4;
pub const TBPF_PAUSED: u32 = 8;

/// State of one window's taskbar button.
struct Button {
    hwnd: isize,
    /// "TaskbarButtonCreated" was sent.
    told: bool,
    /// The program took its button off the taskbar (`DeleteTab`).
    hidden: bool,
    state: u32,
    /// 0.0..=1.0
    value: f32,
    overlay: Icon,
    seen: bool,
}

static BUTTONS: SyncCell<RefCell<Vec<Button>>> = SyncCell::new(RefCell::new(Vec::new()));
static BAND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));

/// Progress as programs mean it: a value without a state counts as normal, and "no progress" hides the value.
pub fn progress_after_value(state: u32) -> u32 {
    if state == TBPF_NONE || state == TBPF_INDETERMINATE { TBPF_NORMAL } else { state }
}

/// LPARAM of `TB_PROGRESS` to a fraction.
pub fn progress_fraction(lp: isize) -> f32 {
    (lp.clamp(0, 0xFFFF) as f32) / 65535.0
}

fn with_button<R>(hwnd: isize, f: impl FnOnce(&mut Button) -> R) -> Option<R> {
    if hwnd == 0 {
        return None;
    }
    let mut v = BUTTONS.borrow_mut();
    let at = match v.iter().position(|b| b.hwnd == hwnd) {
        Some(i) => i,
        None => {
            if v.len() >= MAX_BUTTONS {
                return None;
            }
            v.push(Button { hwnd, told: false, hidden: false, state: TBPF_NONE, value: 0.0, overlay: Icon::new(), seen: true });
            v.len() - 1
        }
    };
    Some(f(&mut v[at]))
}

/// Create the window programs reach through `TaskbandHWND`, as a child of our taskbar window `tray`.
/// It goes away together with `tray`.
pub fn band_create(tray: HWND) {
    if tray.0.is_null() {
        return;
    }
    let hi = HI.get();
    // SAFETY: registers and creates a plain window of our own; registering twice only fails.
    unsafe {
        let wc = WNDCLASSW { lpfnWndProc: Some(band_proc), hInstance: hi, lpszClassName: BAND_CLASS, ..Default::default() };
        RegisterClassW(&wc);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), BAND_CLASS, w!(""), WS_CHILD, 0, 0, 0, 0, Some(tray), None, Some(hi), None) else {
            log("taskbar buttons: the window for progress and badges could not be created");
            return;
        };
        // Programs with lower rights (sandboxed) may report progress too, as they can to Explorer.
        for m in [TB_PROGRESS, TB_STATE, TB_OVERLAY] {
            let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
        }
        let _ = ChangeWindowMessageFilterEx(tray, MSG_NOTIFY_STATE, MSGFLT_ALLOW, None);
        if SetPropW(tray, BAND_PROP, Some(HANDLE(h.0))).is_err() {
            log("taskbar buttons: TaskbandHWND could not be set");
        }
        BAND.set(h);
    }
}

/// Pass a message on to Explorer's own window when Explorer runs next to AetherRS.
fn forward(m: u32, wp: WPARAM, lp: LPARAM) {
    let ex = crate::features::explorer_bar::tray_wnd();
    if ex.0.is_null() {
        return;
    }
    // SAFETY: only posts plain values; the icon handle belongs to the sending program.
    unsafe {
        let band = HWND(GetPropW(ex, BAND_PROP).0);
        if !band.0.is_null() && band != BAND.get() {
            let _ = PostMessageW(Some(band), m, wp, lp);
        }
    }
}

unsafe extern "system" fn band_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let win = wp.0 as isize;
    let hook = WM_SHELLHOOK.get();
    if hook != 0 && m == hook && matches!(wp.0, TAB_ADD | TAB_DELETE) {
        let hide = wp.0 == TAB_DELETE;
        let changed = with_button(lp.0, |b| std::mem::replace(&mut b.hidden, hide) != hide).unwrap_or(false);
        if changed {
            crate::shell::foreground::schedule_refresh();
        }
        forward(m, wp, lp);
        return LRESULT(1);
    }
    match m {
        TB_PROGRESS => {
            let v = progress_fraction(lp.0);
            let changed = with_button(win, |b| {
                let st = progress_after_value(b.state);
                // One step per pixel of the bar is enough; programs often report many times a second.
                let far = (b.value - v).abs() >= 0.01 || st != b.state || (v >= 1.0) != (b.value >= 1.0);
                if far {
                    b.value = v;
                    b.state = st;
                }
                far
            })
            .unwrap_or(false);
            if changed {
                crate::shell::hooks::invalidate_pills(true, false);
                crate::shell::downloads::progress_changed();
            }
        }
        TB_STATE => {
            let st = lp.0 as u32;
            let changed = with_button(win, |b| {
                let old = b.state;
                b.state = st;
                if st == TBPF_NONE {
                    b.value = 0.0;
                }
                old != st
            })
            .unwrap_or(false);
            if changed {
                crate::shell::hooks::invalidate_pills(true, false);
                crate::shell::downloads::progress_changed();
            }
        }
        TB_OVERLAY => {
            let src = if lp.0 != 0 { icon_from_hicon(HICON(lp.0 as *mut _), s(16.0)) } else { None };
            with_button(win, |b| {
                icon_free(&mut b.overlay);
                b.overlay.src = src;
            });
            crate::shell::hooks::invalidate_pills(true, false);
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    forward(m, wp, lp);
    LRESULT(1)
}

/// Progress of one window: (TBPF_* state, value, has a badge). For tests and diagnosis.
pub fn button_state(h: HWND) -> Option<(u32, f32, bool)> {
    BUTTONS.borrow().iter().find(|b| b.hwnd == h.0 as isize).map(|b| (b.state, b.value, b.overlay.src.is_some()))
}

/// Windows that report progress: (window, TBPF_* state, value). UI thread only.
pub fn all_progress() -> Vec<(HWND, u32, f32)> {
    BUTTONS
        .borrow()
        .iter()
        .filter(|b| matches!(b.state, TBPF_NORMAL | TBPF_PAUSED))
        .map(|b| (HWND(b.hwnd as *mut _), b.state, b.value))
        .collect()
}

/// The program asked to have no taskbar button for this window.
pub fn button_hidden(h: HWND) -> bool {
    BUTTONS.borrow().iter().any(|b| b.hwnd == h.0 as isize && b.hidden)
}

/// Called after every scan of the open windows: tell new windows that their button exists and forget closed ones.
pub fn buttons_sync() {
    let wins: Vec<isize> = APPS.borrow().iter().flat_map(|a| a.wins.iter().map(|w| w.0 as isize)).collect();
    // Explorer tells windows itself while it is running.
    let ours = crate::features::explorer_bar::tray_wnd().0.is_null();
    let mut tell: Vec<isize> = Vec::new();
    {
        let mut v = BUTTONS.borrow_mut();
        for b in v.iter_mut() {
            // SAFETY: only asks whether the handle is still a window.
            b.seen = wins.contains(&b.hwnd) || unsafe { IsWindow(Some(HWND(b.hwnd as *mut _))) }.as_bool();
        }
        v.retain_mut(|b| {
            if !b.seen {
                icon_free(&mut b.overlay);
            }
            b.seen
        });
    }
    for w in wins {
        let new = with_button(w, |b| {
            let new = ours && !b.told;
            b.told |= ours;
            new
        });
        if new == Some(true) {
            tell.push(w);
        }
    }
    if tell.is_empty() {
        return;
    }
    // SAFETY: registered message without data; programs that do not know it ignore it.
    unsafe {
        let msg = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
        for w in tell {
            let _ = PostMessageW(Some(HWND(w as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Explorer took over or left: windows are told again the next time AetherRS owns the taskbar.
pub fn buttons_forget_told() {
    for b in BUTTONS.borrow_mut().iter_mut() {
        b.told = false;
    }
}

/// What to show for an app with these windows: (state, value). An error wins over a pause, a pause over progress.
pub fn combine_progress(all: impl Iterator<Item = (u32, f32)>) -> Option<(u32, f32)> {
    let rank = |s: u32| match s {
        TBPF_ERROR => 4,
        TBPF_PAUSED => 3,
        TBPF_NORMAL => 2,
        TBPF_INDETERMINATE => 1,
        _ => 0,
    };
    all.filter(|(s, _)| rank(*s) > 0).max_by_key(|(s, _)| rank(*s))
}

/// Draw progress and badge over the icon of an app: `cx`, `cy` = middle of the icon, `size` = its size, `base` = where
/// the running dot sits. True when a progress bar replaced that dot.
pub fn draw_button_extras(wins: &[HWND], cx: f32, cy: f32, size: f32, base: f32) -> bool {
    let mut v = BUTTONS.borrow_mut();
    let mine = |h: isize| wins.iter().any(|w| w.0 as isize == h);
    let pal = *PALETTE.borrow();
    let bar = combine_progress(v.iter().filter(|b| mine(b.hwnd)).map(|b| (b.state, b.value)));
    if let Some((state, value)) = bar {
        let col = match state {
            TBPF_ERROR => rgba(232, 72, 85, 1.0),
            TBPF_PAUSED => rgba(240, 180, 40, 1.0),
            _ => rgba(46, 190, 96, 1.0),
        };
        let (bw, bh) = ((size * 0.95).max(sf(22.0)), sf(3.5));
        let (l, t) = (cx - bw / 2.0, base - bh);
        fill_rr(l, t, l + bw, base, bh / 2.0, pal.dot, 0.35);
        // Unknown length: a still, half-filled bar in the middle. Nothing has to be redrawn for it.
        let (x0, x1) = if state == TBPF_INDETERMINATE { (l + bw * 0.25, l + bw * 0.75) } else { (l, l + (bw * value).max(bh)) };
        fill_rr(x0, t, x1, base, bh / 2.0, col, 1.0);
    }
    if let Some(b) = v.iter_mut().find(|b| mine(b.hwnd) && b.overlay.src.is_some()) {
        let d = sf(15.0).min(size * 0.6);
        draw_icon_at(&mut b.overlay, cx + size / 2.0 - d * 0.7, cy + size / 2.0 - d * 0.8, d, 1.0);
    }
    bar.is_some()
}

/// Answer to `SHQueryUserNotificationState`.
pub fn notify_state() -> isize {
    if FULLSCREEN.get() { QUNS_BUSY.0 as isize } else { QUNS_ACCEPTS_NOTIFICATIONS.0 as isize }
}

// ---------------------------------------------------------------- balloon messages of tray icons

/// Marks a notification that came from a tray icon; the rest says where a click goes.
const BALLOON: &str = "tray-balloon:";
const NIN_BALLOONSHOW: u32 = WM_USER + 2;
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

/// Where to report what happened to a balloon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BalloonFrom {
    pub hwnd: isize,
    pub pid: u32,
    pub uid: u32,
    pub msg: u32,
    pub version: u32,
}

pub fn balloon_id(b: &BalloonFrom) -> String {
    format!("{BALLOON}{}:{}:{}:{}:{}", b.hwnd, b.pid, b.uid, b.msg, b.version)
}

pub fn balloon_parse(id: &str) -> Option<BalloonFrom> {
    let mut p = id.strip_prefix(BALLOON)?.split(':');
    let b = BalloonFrom {
        hwnd: p.next()?.parse().ok()?,
        pid: p.next()?.parse().ok()?,
        uid: p.next()?.parse().ok()?,
        msg: p.next()?.parse().ok()?,
        version: p.next()?.parse().ok()?,
    };
    if p.next().is_some() { None } else { Some(b) }
}

/// WPARAM and LPARAM of a tray icon's callback for event `ev` (layout changed with NOTIFYICON_VERSION_4).
pub fn balloon_params(b: &BalloonFrom, ev: u32) -> (usize, isize) {
    if b.version >= 4 {
        (0, (ev | (b.uid << 16)) as i32 as isize)
    } else {
        (b.uid as usize, ev as isize)
    }
}

fn balloon_tell(b: &BalloonFrom, ev: u32) -> bool {
    let h = HWND(b.hwnd as *mut _);
    let mut pid = 0u32;
    // SAFETY: the window handle may have been reused, so its program is compared first.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        if b.msg == 0 || pid == 0 || pid != b.pid {
            return false;
        }
        if ev == NIN_BALLOONUSERCLICK {
            let _ = AllowSetForegroundWindow(pid);
        }
        let (w, l) = balloon_params(b, ev);
        PostMessageW(Some(h), b.msg, WPARAM(w), LPARAM(l)).is_ok()
    }
}

/// A tray icon wants to show a message. An empty text takes the last one back, which needs nothing here.
pub fn balloon_show(from: BalloonFrom, app: &str, title: &str, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let (title, body) = if title.trim().is_empty() { (app, text) } else { (title, text) };
    crate::shell::notifications::push(NtNotif {
        app: app.to_string(),
        title: title.trim().to_string(),
        body: body.trim().to_string(),
        aumid: balloon_id(&from),
        // SAFETY: only reads the tick counter.
        t: unsafe { windows::Win32::System::SystemInformation::GetTickCount64() },
        ..Default::default()
    });
    balloon_tell(&from, NIN_BALLOONSHOW);
}

/// Click on such a notification. None = `id` is not one; Some(false) = the program is gone.
pub fn balloon_click(id: &str) -> Option<bool> {
    let b = balloon_parse(id)?;
    Some(balloon_tell(&b, NIN_BALLOONUSERCLICK))
}

/// Full path of a running program; empty when Windows does not tell.
pub fn program_path(pid: u32) -> String {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut buf = [0u16; 520];
    let mut n = buf.len() as u32;
    // SAFETY: the handle is closed; buf and n are ours.
    let ok = unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        ok
    };
    if ok { from_wide(&buf) } else { String::new() }
}

/// Program file name behind a tray icon, for notifications without a better name.
pub fn app_name_of(pid: u32) -> String {
    let path = program_path(pid);
    if path.is_empty() {
        return path;
    }
    file_description(&path, 80).filter(|d| !d.trim().is_empty()).unwrap_or_else(|| {
        std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    })
}
