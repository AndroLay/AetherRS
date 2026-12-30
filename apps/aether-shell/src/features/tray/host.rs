//! The window with the class `Shell_TrayWnd`. Programs send their tray icons there (`Shell_NotifyIcon` arrives as
//! WM_COPYDATA), and without Explorer they ask it where the taskbar and their icons are. Everything here comes from
//! other programs, so sizes and pointers are checked before they are used.

use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::{
    SHLockShared, SHUnlockShared, NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIS_HIDDEN,
};

use crate::features::windows_compat::taskbar_api::{app_name_of, balloon_show, band_create, notify_state, BalloonFrom, MSG_NOTIFY_STATE};
use crate::features::bar_place::{bar_on_top, bar_side, item_rect, main_reserved};
use crate::shell::core_c3::{nul_str, tray_wnd};
use crate::shell::prelude::*;

use super::update::{Change, Kind};
use super::{effects, with};

/// First number of every tray message.
const MAGIC: u32 = 0x3475_3423;

/// The window. The crash handler closes it too, so it is not part of the state, which may be in use then.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn window() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as *mut _)
}

/// Close the window; the programs' icons go to Explorer's tray, when it runs.
pub fn close() {
    let h = WINDOW.swap(0, Ordering::Relaxed);
    if h != 0 {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(HWND(h as *mut _)) };
    }
}

/// Make the window at the place of Explorer's, and ask every program for its icons soon after.
pub fn create() {
    let explorer = tray_wnd();
    let mut r = RECT { left: 0, top: 0, right: 1, bottom: 1 };
    // SAFETY: the class is registered by `register_classes`; r is an output parameter.
    let made = unsafe {
        if !explorer.0.is_null() {
            let _ = GetWindowRect(explorer, &mut r);
        }
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(HI.get()),
            None,
        )
    };
    let Ok(h) = made else { return };
    WINDOW.store(h.0 as isize, Ordering::Relaxed);
    band_create(h);
    // SAFETY: our own window; programs without rights may send it their icons.
    unsafe {
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    set_timer(T_TRAYSYNC, 400);
}

pub(super) unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == MSG_NOTIFY_STATE {
        return LRESULT(notify_state());
    }
    if m == WM_COPYDATA && lp.0 != 0 {
        // SAFETY: Windows copied the data for the time of this message.
        return LRESULT(received(wp, lp, &*(lp.0 as *const COPYDATASTRUCT)));
    }
    DefWindowProcW(h, m, wp, lp)
}

unsafe fn received(wp: WPARAM, lp: LPARAM, cds: &COPYDATASTRUCT) -> isize {
    // Explorer gets everything as well while it runs. Its answer counts, except for icons.
    let explorer = tray_wnd();
    let mut r = 0usize;
    let passed_on = !explorer.0.is_null()
        && SendMessageTimeoutW(explorer, WM_COPYDATA, wp, lp, SMTO_ABORTIFHUNG, 4000, Some(&mut r)).0 != 0;
    let data = if cds.lpData.is_null() { &[] } else { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
    match cds.dwData {
        1 if data.len() >= 8 && u32_at(data, 0) == Some(MAGIC) => {
            icon_message(u32_at(data, 4).unwrap_or(0), &data[8..], passed_on);
            1
        }
        _ if passed_on => r as isize,
        0 => appbar(data),
        3 => icon_rect(data),
        _ => 0,
    }
}

/// A number at byte `at`, None behind the end.
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Copy a structure out of `data`; what is missing at the end stays zero.
///
/// # Safety
/// Every bit pattern has to be valid for `T`.
unsafe fn read<T>(data: &[u8]) -> T {
    let mut v = std::mem::MaybeUninit::<T>::zeroed();
    std::ptr::copy_nonoverlapping(data.as_ptr(), v.as_mut_ptr() as *mut u8, data.len().min(size_of::<T>()));
    v.assume_init()
}

// ---------------------------------------------------------------- icons

/// The fixed layout inside WM_COPYDATA, also for 64-bit programs. Offsets: tip 24, state 280, info 288, guid 936.
#[repr(C)]
#[allow(dead_code)] // the layout is what counts
struct NotifyIcon {
    size: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: GUID,
    balloon_icon: u32,
}

fn icon_message(msg: u32, data: &[u8], explorer_has_it: bool) {
    // SAFETY: only numbers.
    let n: NotifyIcon = unsafe { read(data) };
    let has = |flag: u32, end: usize| n.flags & flag != 0 && data.len() >= end;
    let guid = has(NIF_GUID.0, offset_of!(NotifyIcon, guid) + size_of::<GUID>()).then(|| n.guid.to_u128());
    let kind = match msg {
        m if m == NIM_ADD.0 => Kind::Add,
        m if m == NIM_MODIFY.0 => Kind::Modify,
        m if m == NIM_DELETE.0 => Kind::Delete,
        m if m == NIM_SETVERSION.0 => Kind::Version,
        _ => return,
    };
    let mut pid = 0;
    // SAFETY: pid is an output parameter; a bad window gives 0.
    unsafe { GetWindowThreadProcessId(effects::window_of(n.hwnd), Some(&mut pid)) };
    // Older programs send a shorter tooltip.
    let tip_len = if data.len() >= offset_of!(NotifyIcon, state) { 128 } else { 64 };
    let change = Change {
        kind,
        hwnd: n.hwnd,
        uid: n.uid,
        guid,
        pid,
        version: n.version,
        callback: has(NIF_MESSAGE.0, 0).then_some(n.callback),
        picture: has(NIF_ICON.0, 0).then_some(n.hicon),
        tip: has(NIF_TIP.0, 0).then(|| nul_str(&n.tip[..tip_len])),
        hidden: (has(NIF_STATE.0, offset_of!(NotifyIcon, info)) && n.state_mask & NIS_HIDDEN.0 != 0)
            .then_some(n.state & NIS_HIDDEN.0 != 0),
    };
    let todo = with(|t| t.apply(change));
    effects::run(todo);
    // Explorer, when it runs, turns the message into a notification itself.
    let balloon = has(NIF_INFO.0, offset_of!(NotifyIcon, info_flags)) && matches!(kind, Kind::Add | Kind::Modify);
    if !explorer_has_it && balloon {
        show_balloon(&n, guid);
    }
}

/// Show the message of a tray icon as a notification.
fn show_balloon(n: &NotifyIcon, guid: Option<u128>) {
    let from = with(|t| {
        let i = &t.icons[t.find(n.hwnd, n.uid, guid)?];
        Some(BalloonFrom { hwnd: i.hwnd as isize, pid: i.pid, uid: i.uid, msg: i.callback, version: i.version })
    });
    if let Some(from) = from {
        balloon_show(from, &app_name_of(from.pid), &nul_str(&n.info_title), &nul_str(&n.info));
    }
}

/// The answer to `Shell_NotifyIconGetRect`: message 1 asks for left and top, 2 for right and bottom. 0 = not known.
fn icon_rect(data: &[u8]) -> isize {
    if data.len() < 40 || u32_at(data, 0) != Some(MAGIC) {
        return 0;
    }
    log_once(41, || format!("tray icon: position request ({} B) answered by AetherRS", data.len()));
    // Magic, message, size, padding, then the window: 32 bits wide (40 B in all) or 64 bits (48 B).
    let (uid_at, guid_at) = if data.len() >= 48 { (24, 28) } else { (20, 24) };
    let (Some(which), Some(hwnd), Some(uid)) = (u32_at(data, 4), u32_at(data, 16), u32_at(data, uid_at)) else { return 0 };
    // SAFETY: only numbers.
    let guid: GUID = unsafe { read(&data[guid_at..]) };
    let guid = (guid != GUID::zeroed()).then(|| guid.to_u128());
    let Some(cell) = with(|t| t.find(hwnd, uid, guid).map(|k| t.flyout.cell_of(t.icons[k].id))) else { return 0 };
    let Some(r) = cell.or_else(button_rect) else { return 0 };
    let pack = |x: i32, y: i32| ((x as u32 & 0xFFFF) | (y as u32 & 0xFFFF) << 16) as isize;
    match which {
        1 => pack(r.left, r.top),
        2 => pack(r.right, r.bottom),
        _ => 0,
    }
}

/// The arrow on the taskbar that opens the flyout: that is where an icon is while the flyout is closed.
fn button_rect() -> Option<RECT> {
    let items = ITEMS.borrow();
    let pills = PILLS.borrow();
    let it = items.iter().find(|it| it.ty == IT_CHEV)?;
    let p = pills.get(it.pill as usize).filter(|p| p.shown)?;
    Some(item_rect(it, p))
}

// ---------------------------------------------------------------- the taskbar, for programs that ask Windows about it

/// The APPBARDATA inside WM_COPYDATA, the same for 32 and 64 bits.
#[repr(C)]
#[allow(dead_code)] // the layout is what counts
#[derive(Clone, Copy)]
struct BarData {
    size: u32,
    hwnd: u32,
    callback: u32,
    edge: u32,
    rc: RECT,
    lparam: u32,
    pad: u32,
}

/// An AppBar message: data, ABM_* code, shared memory (filled in for ABM_GETTASKBARPOS), the sender's process.
#[repr(C)]
#[allow(dead_code)] // the layout is what counts
struct BarMessage {
    data: BarData,
    msg: u32,
    pad: u32,
    shared: u64,
    pid: u32,
    pad2: u32,
}

/// The answer to `SHAppBarMessage`; it becomes that function's result in the calling program.
fn appbar(data: &[u8]) -> isize {
    if data.len() < size_of::<BarMessage>() {
        log_once(63, || format!("appbar: unknown data size ({} B), ignored", data.len()));
        return 0;
    }
    // SAFETY: only numbers.
    let m: BarMessage = unsafe { read(data) };
    log_once(m.msg.min(40), || format!("appbar: ABM message {} from pid {} answered by AetherRS", m.msg, m.pid));
    match m.msg {
        // ABM_GETSTATE: always on top, no auto-hide (AetherRS's bar takes work area).
        4 => 2,
        // ABM_GETTASKBARPOS
        5 => tell_bar_place(&m),
        // ABM_NEW, REMOVE, QUERYPOS, SETPOS, ACTIVATE, WINDOWPOSCHANGED, SETSTATE: accepted. The position stays as
        // asked for (the work area isn't made smaller for bars of other programs).
        0 | 1 | 2 | 3 | 6 | 9 | 10 => 1,
        // ABM_GETAUTOHIDEBAR and its EX form: there is none. ABM_SETAUTOHIDEBAR and its EX form: refused.
        _ => 0,
    }
}

/// Writes the taskbar's rectangle and edge into the memory the caller shares.
fn tell_bar_place(m: &BarMessage) -> isize {
    if m.shared == 0 {
        return 0;
    }
    // SAFETY: Windows checks the handle against the process it came from; the memory holds a BarData then.
    unsafe {
        let p = SHLockShared(HANDLE(m.shared as usize as *mut _), m.pid) as *mut BarData;
        if p.is_null() {
            return 0;
        }
        let mut d = std::ptr::read_unaligned(p);
        d.rc = bar_rect();
        // ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM
        d.edge = match bar_side() {
            1 => 0,
            2 => 2,
            _ if bar_on_top() => 1,
            _ => 3,
        };
        std::ptr::write_unaligned(p, d);
        let _ = SHUnlockShared(p as *const _);
    }
    1
}

/// AetherRS's "taskbar": the strip below the main screen's work area. When the bar takes nothing from the work area, a
/// strip of 48 px (scaled) at the bottom.
fn bar_rect() -> RECT {
    let mut wa = RECT::default();
    // SAFETY: wa is a RECT written by SystemParametersInfoW.
    let (sw, sh, ok) = unsafe {
        let ok = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut wa as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), ok.is_ok())
    };
    let [_, over, left, right] = main_reserved();
    if left > 0 {
        return RECT { left: 0, top: 0, right: left, bottom: sh };
    }
    if right > 0 {
        return RECT { left: sw - right, top: 0, right: sw, bottom: sh };
    }
    if bar_on_top() {
        return RECT { left: 0, top: 0, right: sw, bottom: over };
    }
    let top = if ok && wa.bottom > 0 && wa.bottom < sh { wa.bottom } else { sh - s(48.0) };
    RECT { left: 0, top, right: sw, bottom: sh }
}

/// Each kind of message is logged once, or boot.log would be flooded.
fn log_once(bit: u32, line: impl FnOnce() -> String) {
    static LOGGED: AtomicU64 = AtomicU64::new(0);
    let bit = 1u64 << bit.min(63);
    if LOGGED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        log(&line());
    }
}
