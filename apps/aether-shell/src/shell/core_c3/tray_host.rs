// ---------------------------------------------------------------- AetherRS's own tray icons (notification area)
// Programs register their icons with Shell_NotifyIcon, which arrives as WM_COPYDATA at our own "Shell_TrayWnd".

/// The fixed layout inside WM_COPYDATA, also for 64-bit programs. Offsets: tip 24, state 280, info 288, guid 936.
#[repr(C)]
pub struct Nid32 {
    pub cb_size: u32,
    pub hwnd: u32,
    pub uid: u32,
    pub flags: u32,
    pub callback_msg: u32,
    pub hicon: u32,
    pub tip: [u16; 128],
    pub state: u32,
    pub state_mask: u32,
    pub info: [u16; 256],
    pub version: u32,
    pub info_title: [u16; 64],
    pub info_flags: u32,
    pub guid: GUID,
    pub balloon_icon: u32,
}

/// At most `MAX_TRAY` entries.
pub struct TrayIcon {
    pub hwnd: HWND,
    pub uid: u32,
    pub cb_msg: u32,
    pub version: u32,
    pub guid: GUID,
    pub has_guid: bool,
    pub hidden: bool,
    pub hicon: HICON,
    pub icon: Icon,
    pub tip: String,
    /// The process that owns the icon (from the sender's hwnd), used to avoid duplicate icons.
    pub pid: u32,
}

/// Most tray icons kept.
pub const MAX_TRAY: usize = 64;

pub static TRAY_ICONS: SyncCell<RefCell<Vec<TrayIcon>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static TRAY_LOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static FLY_RECT: SyncCell<Cell<RECT>> =
    SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
pub static FLY_SLIDE: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
pub static FLY_HOT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static FLY_N: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static FLY_COLS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(1));
pub static FLY_ANCHOR_X: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static FLY_BOTTOM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static FLY_MAP: SyncCell<RefCell<Vec<usize>>> = SyncCell::new(RefCell::new(Vec::new()));
pub static FLY_TRACKING: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Removes one icon.
pub(crate) fn tray_remove(v: &mut Vec<TrayIcon>, i: usize) {
    let hic = v[i].hicon;
    if !hic.0.is_null() {
        let _ = unsafe { DestroyIcon(hic) };
    }
    icon_free(&mut v[i].icon);
    v.remove(i);
}

/// The icons changed: update flyout and dock.
fn tray_changed() {
    if FLY_OPEN.get() {
        fly_layout();
        let _ = w12_invalidate(FLY.get(), None, false);
    }
}

/// Updates the icons from one Shell_NotifyIcon message.
fn tray_apply(msg: u32, n: &Nid32, cb: usize) {
    let use_guid = (n.flags & NIF_GUID.0) != 0
        && cb >= std::mem::offset_of!(Nid32, guid) + std::mem::size_of::<GUID>();
    let hw = HWND(n.hwnd as usize as *mut c_void);
    let mut owner_pid: u32 = 0;
    // SAFETY: hw is only used to read its owner's PID; an invalid hwnd gives 0.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hw, Some(&mut owner_pid as *mut u32)) };
    let new_tip: String = if n.flags & NIF_TIP.0 != 0 {
        let cap: usize = if cb >= std::mem::offset_of!(Nid32, state) { 128 } else { 64 };
        nul_str(&n.tip[..cap])
    } else {
        String::new()
    };
    let changed = {
        let mut v = TRAY_ICONS.borrow_mut();
        let mut idx = v.iter().position(|t| {
            if use_guid {
                t.has_guid && t.guid == n.guid
            } else {
                t.hwnd.0 == hw.0 && t.uid == n.uid
            }
        });
        // An icon of the same process with the same tooltip is a new registration (NIM_ADD again with a new
        // hwnd/uid/GUID), not a new icon. Without this, icons pile up while that process runs.
        if idx.is_none() && msg == NIM_ADD.0 && !new_tip.is_empty() {
            if let Some(k) = v.iter().position(|t| t.pid == owner_pid && t.tip == new_tip) {
                let t = &mut v[k];
                t.hwnd = hw;
                t.uid = n.uid;
                t.has_guid = use_guid;
                t.guid = if use_guid { n.guid } else { unsafe { std::mem::zeroed() } };
                idx = Some(k);
            }
        }
        if msg == NIM_DELETE.0 {
            match idx {
                Some(k) => {
                    tray_remove(&mut v, k);
                    true
                }
                None => false,
            }
        } else if msg == NIM_SETVERSION.0 {
            if let Some(k) = idx {
                v[k].version = n.version;
            }
            false
        } else if msg != NIM_ADD.0 && msg != NIM_MODIFY.0 {
            false
        } else {
            let k = match idx {
                Some(k) => k,
                None => {
                    if msg != NIM_ADD.0 || v.len() >= MAX_TRAY {
                        return;
                    }
                    v.push(TrayIcon {
                        hwnd: hw,
                        uid: n.uid,
                        cb_msg: 0,
                        version: 0,
                        guid: if use_guid { n.guid } else { unsafe { std::mem::zeroed() } },
                        has_guid: use_guid,
                        hidden: false,
                        hicon: HICON(std::ptr::null_mut()),
                        icon: Icon::new(),
                        tip: String::new(),
                        pid: owner_pid,
                    });
                    crate::log::log(&format!(
                        "tray: new icon pid={} uid={} guid={} tip={:?} (total {})",
                        owner_pid,
                        n.uid,
                        use_guid,
                        new_tip,
                        v.len() + 1
                    ));
                    v.len() - 1
                }
            };
            let t = &mut v[k];
            if use_guid && t.hwnd.0.is_null() {
                t.hwnd = hw;
            }
            if n.flags & NIF_MESSAGE.0 != 0 {
                t.cb_msg = n.callback_msg;
            }
            if n.flags & NIF_ICON.0 != 0 {
                if !t.hicon.0.is_null() {
                    let _ = unsafe { DestroyIcon(t.hicon) };
                }
                t.hicon = if n.hicon != 0 {
                    unsafe { CopyIcon(HICON(n.hicon as usize as *mut c_void)) }
                        .unwrap_or(HICON(std::ptr::null_mut()))
                } else {
                    HICON(std::ptr::null_mut())
                };
                icon_free(&mut t.icon);
                t.icon.src = if t.hicon.0.is_null() {
                    None
                } else {
                    icon_from_hicon(t.hicon, s(16.0))
                };
            }
            if n.flags & NIF_TIP.0 != 0 {
                let cap: usize = if cb >= std::mem::offset_of!(Nid32, state) { 128 } else { 64 };
                t.tip = nul_str(&n.tip[..cap]);
            }
            if n.flags & NIF_STATE.0 != 0
                && cb >= std::mem::offset_of!(Nid32, info)
                && (n.state_mask & NIS_HIDDEN.0) != 0
            {
                t.hidden = (n.state & NIS_HIDDEN.0) != 0;
            }
            true
        }
    };
    if changed {
        tray_changed();
    }
}

/// Show the message of a tray icon (`NIF_INFO`) as a notification.
fn tray_balloon(msg: u32, n: &Nid32, cb: usize) {
    const NIF_INFO: u32 = 0x10;
    if n.flags & NIF_INFO == 0 || (msg != NIM_ADD.0 && msg != NIM_MODIFY.0) || cb < std::mem::offset_of!(Nid32, info_flags) {
        return;
    }
    let use_guid = n.flags & NIF_GUID.0 != 0;
    let found = TRAY_ICONS
        .borrow()
        .iter()
        .find(|t| if use_guid { t.has_guid && t.guid == n.guid } else { t.hwnd.0 as usize as u32 == n.hwnd && t.uid == n.uid })
        .map(|t| super::compat::BalloonFrom { hwnd: t.hwnd.0 as isize, pid: t.pid, uid: t.uid, msg: t.cb_msg, version: t.version });
    if let Some(from) = found {
        let app = super::compat::app_name_of(from.pid);
        super::compat::balloon_show(from, &app, &nul_str(&n.info_title), &nul_str(&n.info));
    }
}

/// Takes the WM_COPYDATA of Shell_NotifyIcon and passes it on to Explorer.
pub unsafe extern "system" fn tray_host_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == super::compat::MSG_NOTIFY_STATE {
        return LRESULT(super::compat::notify_state());
    }
    if m == WM_COPYDATA && lp.0 != 0 {
        let cds = &*(lp.0 as usize as *const COPYDATASTRUCT);
        let mut r: usize = 0;
        let ex = tray_wnd();
        let fwd = !ex.0.is_null()
            && SendMessageTimeoutW(ex, WM_COPYDATA, wp, lp, SMTO_ABORTIFHUNG, 4000, Some(&mut r as *mut usize)).0 != 0;
        if cds.dwData == 1 && cds.cbData >= 8 && !cds.lpData.is_null() {
            let p = cds.lpData as *const u8;
            if std::ptr::read_unaligned(p as *const u32) == 0x3475_3423 {
                let msg = std::ptr::read_unaligned(p.add(4) as *const u32);
                let cb = (cds.cbData - 8) as usize;
                let mut n: Nid32 = std::mem::zeroed();
                let copy = cb.min(std::mem::size_of::<Nid32>());
                std::ptr::copy_nonoverlapping(p.add(8), &mut n as *mut Nid32 as *mut u8, copy);
                tray_apply(msg, &n, cb);
                // Explorer, when it runs, turns the message into a notification itself.
                if !fwd {
                    tray_balloon(msg, &n, cb);
                }
                return LRESULT(1);
            }
        }
        // Without Explorer (shell mode), AetherRS answers AppBar messages (dwData 0, SHAppBarMessage) and tray icon
        // positions (dwData 3, Shell_NotifyIconGetRect) itself. While Explorer runs, the answer comes from Explorer
        // (passed on above).
        if !fwd {
            if cds.dwData == 0 {
                return LRESULT(compat_appbar(cds));
            }
            if cds.dwData == 3 {
                return LRESULT(compat_icon_rect(cds));
            }
        }
        return LRESULT(if fwd { r as isize } else { 0 });
    }
    DefWindowProcW(h, m, wp, lp)
}

// ---------------------------------------------------------------- what Shell_TrayWnd does without Explorer

/// The APPBARDATA that shell32 sends inside WM_COPYDATA, the same for 32 and 64 bits (32-bit handle, 32-bit lParam +
/// padding).
#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarData3264 {
    cb_size: u32,
    hwnd: u32,
    cb_msg: u32,
    edge: u32,
    rc: RECT,
    lparam: u32,
    pad: u32,
}

/// An AppBar message: data, ABM_* code, shared memory handle (filled in for ABM_GETTASKBARPOS), sender's PID.
#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarMsg3264 {
    abd: AppBarData3264,
    msg: u32,
    pad1: u32,
    shared: u64,
    src_pid: u32,
    pad3: u32,
}

/// One bit per kind of message that has been logged once (so boot.log isn't flooded).
static COMPAT_LOGGED: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

fn compat_log_once(bit: u32, msg: &str) {
    let m = COMPAT_LOGGED.get();
    if bit < 64 && m & (1u64 << bit) == 0 {
        COMPAT_LOGGED.set(m | (1u64 << bit));
        log(msg);
    }
}

/// AetherRS's "taskbar" area: the strip below the main screen's work area. When the bar takes nothing from the work
/// area, a strip of 48 px (scaled) at the bottom.
fn compat_taskbar_rect() -> RECT {
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let mut wa = RECT::default();
    // SAFETY: wa is a RECT written by SystemParametersInfoW.
    let ok = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
            0,
            Some(&mut wa as *mut RECT as *mut c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    let [_, over, left, right] = super::core_c2::main_reserved();
    if left > 0 {
        return RECT { left: 0, top: 0, right: left, bottom: sh };
    }
    if right > 0 {
        return RECT { left: sw - right, top: 0, right: sw, bottom: sh };
    }
    if super::core_c2::bar_on_top() {
        return RECT { left: 0, top: 0, right: sw, bottom: over };
    }
    let top = if ok && wa.bottom > 0 && wa.bottom < sh { wa.bottom } else { sh - s(48.0) };
    RECT { left: 0, top, right: sw, bottom: sh }
}

/// The answer to SHAppBarMessage; it becomes that function's result in the calling program.
unsafe fn compat_appbar(cds: &COPYDATASTRUCT) -> isize {
    if cds.lpData.is_null() || (cds.cbData as usize) < std::mem::size_of::<AppBarMsg3264>() {
        compat_log_once(63, &format!("appbar: unknown data size ({} B), ignored", cds.cbData));
        return 0;
    }
    let am: AppBarMsg3264 = std::ptr::read_unaligned(cds.lpData as *const AppBarMsg3264);
    compat_log_once(am.msg.min(40), &format!("appbar: ABM message {} from pid {} answered by AetherRS", am.msg, am.src_pid));
    match am.msg {
        // ABM_GETSTATE: always on top, no auto-hide (AetherRS's bar takes work area).
        4 => 2,
        // ABM_GETTASKBARPOS: writes rectangle and edge to the caller's shared memory.
        5 => {
            if am.shared == 0 {
                return 0;
            }
            let hs = HANDLE(am.shared as usize as *mut c_void);
            let pv = windows::Win32::UI::Shell::SHLockShared(hs, am.src_pid);
            if pv.is_null() {
                return 0;
            }
            let mut abd: AppBarData3264 = std::ptr::read_unaligned(pv as *const AppBarData3264);
            abd.rc = compat_taskbar_rect();
            // ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM
            abd.edge = match super::core_c2::bar_side() {
                1 => 0,
                2 => 2,
                _ if super::core_c2::bar_on_top() => 1,
                _ => 3,
            };
            std::ptr::write_unaligned(pv as *mut AppBarData3264, abd);
            let _ = windows::Win32::UI::Shell::SHUnlockShared(pv);
            1
        }
        // ABM_GETAUTOHIDEBAR / ABM_GETAUTOHIDEBAREX: there is no auto-hide bar.
        7 | 11 => 0,
        // ABM_SETAUTOHIDEBAR / EX: refused (AetherRS doesn't manage auto-hide bars of other programs).
        8 | 12 => 0,
        // ABM_NEW, REMOVE, QUERYPOS, SETPOS, ACTIVATE, WINDOWPOSCHANGED, SETSTATE: accepted. The position stays as
        // asked for (the work area isn't made smaller for bars of other programs).
        0 | 1 | 2 | 3 | 6 | 9 | 10 => 1,
        _ => 0,
    }
}

/// Where a tray icon is on the screen: its cell in the flyout when that is open, otherwise the chevron (^) on the
/// bar.
fn compat_tray_icon_screen_rect(idx: usize) -> Option<RECT> {
    if FLY_OPEN.get() {
        let map = FLY_MAP.borrow();
        if let Some(k) = map.iter().position(|&i| i == idx) {
            let cell = s(40.0);
            let pad = s(8.0);
            let cols = FLY_COLS.get().max(1) as usize;
            let fr = FLY_RECT.get();
            let l = fr.left + pad + (k % cols) as i32 * cell;
            let t = fr.top + pad + (k / cols) as i32 * cell;
            return Some(RECT { left: l, top: t, right: l + cell, bottom: t + cell });
        }
    }
    let items = ITEMS.borrow();
    let pills = PILLS.borrow();
    let it = items.iter().find(|it| it.ty == IT_CHEV)?;
    let p = pills.get(it.pill as usize)?;
    if !p.shown {
        return None;
    }
    Some(super::core_c2::item_rect(it, p))
}

/// The answer to Shell_NotifyIconGetRect. Message 1 = MAKELONG(left, top), message 2 = MAKELONG(right, bottom); 0 =
/// failed.
unsafe fn compat_icon_rect(cds: &COPYDATASTRUCT) -> isize {
    let n = cds.cbData as usize;
    if cds.lpData.is_null() || n < 40 {
        return 0;
    }
    let p = cds.lpData as *const u8;
    if std::ptr::read_unaligned(p as *const u32) != 0x3475_3423 {
        return 0;
    }
    let which = std::ptr::read_unaligned(p.add(4) as *const u32);
    // Layout: magic, message, cbSize, padding, then hWnd. hWnd has 32 bits (40 B) or 64 bits (48 B).
    let (hwnd, uid, guid) = if n >= 48 {
        (
            std::ptr::read_unaligned(p.add(16) as *const u64) as usize,
            std::ptr::read_unaligned(p.add(24) as *const u32),
            std::ptr::read_unaligned(p.add(28) as *const GUID),
        )
    } else {
        (
            std::ptr::read_unaligned(p.add(16) as *const u32) as usize,
            std::ptr::read_unaligned(p.add(20) as *const u32),
            std::ptr::read_unaligned(p.add(24) as *const GUID),
        )
    };
    compat_log_once(41, &format!("tray icon: position request ({} B) answered by AetherRS", n));
    let idx = {
        let v = TRAY_ICONS.borrow();
        let has_guid = guid != GUID::zeroed();
        v.iter().position(|t| {
            if has_guid {
                t.has_guid && t.guid == guid
            } else {
                t.hwnd.0 as usize as u32 == hwnd as u32 && t.uid == uid
            }
        })
    };
    let Some(idx) = idx else { return 0 };
    let Some(r) = compat_tray_icon_screen_rect(idx) else { return 0 };
    let pack = |x: i32, y: i32| ((x as u32 & 0xFFFF) | ((y as u32 & 0xFFFF) << 16)) as isize;
    match which {
        1 => pack(r.left, r.top),
        2 => pack(r.right, r.bottom),
        _ => 0,
    }
}

/// AetherRS's window that receives Shell_NotifyIcon.
pub fn tray_host_create() {
    let ex = tray_wnd();
    let mut r = RECT { left: 0, top: 0, right: 1, bottom: 1 };
    if !ex.0.is_null() {
        let _ = unsafe { GetWindowRect(ex, &mut r) };
    }
    let hi = HI.get();
    let host = match unsafe {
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
            Some(hi),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    TRAY_HOST.set(host);
    super::compat::band_create(host);
    let _ = unsafe { ChangeWindowMessageFilterEx(host, WM_COPYDATA, MSGFLT_ALLOW, None) };
    let _ = unsafe {
        SetWindowPos(host, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
    };
    // then ask every program to register its tray icons again
    set_timer(T_TRAYSYNC, 400);
}

/// Sends a click to the icon's program, in the form of its NOTIFYICON version.
fn tray_click(i: usize, mouse_msg: u32, pt: POINT) {
    let (hwnd, cb_msg, uid, version) = {
        let v = TRAY_ICONS.borrow();
        let Some(t) = v.get(i) else { return };
        (t.hwnd, t.cb_msg, t.uid, t.version)
    };
    if cb_msg == 0 || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
    }
    // so that the program's window or menu may come to the front
    let _ = unsafe { AllowSetForegroundWindow(pid) };
    let down: u32 = if mouse_msg == WM_RBUTTONUP {
        WM_RBUTTONDOWN
    } else if mouse_msg == WM_LBUTTONUP {
        WM_LBUTTONDOWN
    } else {
        0
    };
    let post = |wp: WPARAM, lp: LPARAM| {
        let _ = unsafe { PostMessageW(Some(hwnd), cb_msg, wp, lp) };
    };
    if version >= 4 {
        let w = WPARAM(((pt.x as u16) as usize) | (((pt.y as u16) as usize) << 16));
        if down != 0 {
            post(w, make_lparam(down as i32, uid as i32));
        }
        post(w, make_lparam(mouse_msg as i32, uid as i32));
        if mouse_msg == WM_LBUTTONUP {
            post(w, make_lparam(NIN_SELECT as i32, uid as i32));
        }
        if mouse_msg == WM_RBUTTONUP {
            post(w, make_lparam(WM_CONTEXTMENU as i32, uid as i32));
        }
    } else {
        let w = WPARAM(uid as usize);
        if down != 0 {
            post(w, LPARAM(down as isize));
        }
        post(w, LPARAM(mouse_msg as isize));
        if version == 3 && mouse_msg == WM_LBUTTONUP {
            post(w, LPARAM(NIN_SELECT as isize));
        }
        if version == 3 && mouse_msg == WM_RBUTTONUP {
            post(w, LPARAM(WM_CONTEXTMENU as isize));
        }
    }
}

/// Arranges the icons in the flyout and works out its size and position.
pub fn fly_layout() {
    // The bar draws no tray icons, so this flyout is the only place for them. NIS_HIDDEN icons are shown too, but
    // after the normal ones; otherwise they would be nowhere.
    let map: Vec<usize> = {
        let v = TRAY_ICONS.borrow();
        let mut idx: Vec<usize> = v
            .iter()
            .enumerate()
            .filter(|(_, t)| t.icon.src.is_some() && unsafe { IsWindow(Some(t.hwnd)) }.as_bool())
            .map(|(i, _)| i)
            .collect();
        // sort_by_key is stable: normal icons (false) first, each group in its own order.
        idx.sort_by_key(|&i| v[i].hidden);
        idx
    };
    let n = map.len() as i32;
    let cols: i32 = if n >= 5 {
        5
    } else if n > 0 {
        n
    } else {
        1
    };
    let rows = if n > 0 { (n + cols - 1) / cols } else { 1 };
    let cell = s(40.0);
    let pad = s(8.0);
    let w = if n > 0 { cols * cell + 2 * pad } else { s(160.0) };
    let h = rows * cell + 2 * pad;
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let mut x = FLY_ANCHOR_X.get() - w / 2;
    if x + w > sw - s(6.0) {
        x = sw - s(6.0) - w;
    }
    if x < s(6.0) {
        x = s(6.0);
    }
    let edge = FLY_EDGE.get();
    let (side, mut bottom) = ((edge - 1).max(0), FLY_BOTTOM.get());
    let mon = super::monitors::target_monitor().monitor;
    if side != 0 {
        // Next to a taskbar that stands, level with the button.
        let a = FLY_ANCHOR_X.get();
        x = if side == 1 { a + s(8.0) } else { a - s(8.0) - w };
        bottom = (bottom + s(8.0) + h / 2).clamp(mon.top + s(6.0) + h, (mon.bottom - s(6.0)).max(mon.top + s(6.0) + h));
    } else if edge == 1 {
        bottom = mon.top + super::core_c2::reserved().0 + s(6.0) + h; // below it
    }
    let top = bottom - h;
    FLY_RECT.set(RECT { left: x, top, right: x + w, bottom });
    FLY_N.set(n);
    FLY_COLS.set(cols);
    *FLY_MAP.borrow_mut() = map;
    let keep_z = tray_menu_active();
    let _ = unsafe {
        SetWindowPos(
            FLY.get(),
            if keep_z { None } else { Some(HWND_TOPMOST) },
            x,
            top + FLY_SLIDE.get() as i32,
            w,
            h,
            if keep_z { SWP_NOACTIVATE | SWP_NOZORDER } else { SWP_NOACTIVATE },
        )
    };
}

/// Slides the flyout in (called from anim_step).
fn fly_slide_step(dt: f32) -> bool {
    if FLY_SLIDE.get() <= 0.0 {
        return false;
    }
    if !FLY_OPEN.get() || FLY.get().0.is_null() {
        FLY_SLIDE.set(0.0);
        return false;
    }
    let mut slide = FLY_SLIDE.get() * (1.0 - aether_core::anim::part_in(0.4, dt));
    if slide < 0.5 {
        slide = 0.0;
    }
    FLY_SLIDE.set(slide);
    let r = FLY_RECT.get();
    let keep_z = tray_menu_active();
    let _ = unsafe {
        SetWindowPos(
            FLY.get(),
            if keep_z { None } else { Some(HWND_TOPMOST) },
            r.left,
            r.top + slide as i32,
            0,
            0,
            if keep_z { SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER } else { SWP_NOACTIVATE | SWP_NOSIZE },
        )
    };
    slide > 0.0
}

/// Closes the tray flyout.
pub fn flyout_close() {
    if !FLY_OPEN.get() {
        return;
    }
    FLY_OPEN.set(false);
    fly_unhold();
    FLY_HOT.set(-1);
    let _ = unsafe { ShowWindow(FLY.get(), SW_HIDE) };
    tip_hide();
    invalidate_pills(true, false);
}

/// True while a tray icon right-click menu or standard Win32 popup menu (`#32768`) is open.
/// Prevents periodic timers (`T_FGPOLL` / `tray_check` / `fly_layout` / `apply_pills`) from raising
/// the tray flyout or taskbar pills above the user's open context menu.
pub fn tray_menu_active() -> bool {
    if FLY_HOLD.get() != 0 {
        return true;
    }
    unsafe {
        FindWindowW(w!("#32768"), PCWSTR::null())
            .is_ok_and(|m| IsWindowVisible(m).as_bool())
    }
}

/// The process whose icon was right-clicked. While it is set, the flyout stays open under the program's menu.
static FLY_HOLD: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(0));
/// The window that was in front when the menu was asked for.
static FLY_HOLD_FG: SyncCell<Cell<isize>> = SyncCell::new(Cell::new(0));
const T_FLY_HOLD: usize = 7;

/// A program shows its icon's menu: the flyout loses the focus but stays, until a click somewhere else.
fn fly_hold(i: usize) {
    let hwnd = TRAY_ICONS.borrow().get(i).map(|t| t.hwnd);
    let Some(hwnd) = hwnd else { return };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        FLY_HOLD_FG.set(GetForegroundWindow().0 as isize);
        // Forget the presses up to now.
        for k in [VK_LBUTTON, VK_RBUTTON, VK_ESCAPE] {
            GetAsyncKeyState(k.0 as i32);
        }
        SetTimer(Some(FLY.get()), T_FLY_HOLD, 30, None);
    }
    FLY_HOLD.set(pid);
}

fn fly_unhold() {
    if FLY_HOLD.replace(0) != 0 {
        let _ = unsafe { KillTimer(Some(FLY.get()), T_FLY_HOLD) };
    }
}

fn class_is_menu(h: HWND) -> bool {
    let mut b = [0u16; 16];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n]) == "#32768"
}

/// While a program's menu is open: did the user go somewhere else?
fn fly_hold_step() {
    let pid = FLY_HOLD.get();
    if pid == 0 {
        return;
    }
    let pid_of = |h: HWND| {
        let mut p = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        p
    };
    let ours = std::process::id();
    let pressed = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } != 0;
    // Both are always asked, so that no press is left over for the next time.
    let (left, right, esc) = (pressed(VK_LBUTTON), pressed(VK_RBUTTON), pressed(VK_ESCAPE));
    if left || right {
        let mut pt = POINT::default();
        let at = unsafe {
            let _ = GetCursorPos(&mut pt);
            GetAncestor(WindowFromPoint(pt), GA_ROOT)
        };
        // The taskbar takes no focus and decides on its own (the arrow closes the flyout).
        let bar = pid_of(at) == ours && unsafe { GetWindowLongPtrW(at, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE.0 != 0;
        if at != FLY.get() && !bar && !class_is_menu(at) && pid_of(at) != pid {
            flyout_close();
            return;
        }
    }
    if esc && !unsafe { FindWindowW(w!("#32768"), PCWSTR::null()) }.is_ok_and(|m| unsafe { IsWindowVisible(m) }.as_bool()) {
        flyout_close();
        return;
    }
    // A choice in the menu opened a real window: make room for it.
    let fg = unsafe { GetForegroundWindow() };
    let changed = !fg.is_invalid() && fg != FLY.get() && fg.0 as isize != FLY_HOLD_FG.get();
    if changed && unsafe { IsWindowVisible(fg) }.as_bool() && unsafe { GetWindowLongPtrW(fg, GWL_STYLE) } as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
        flyout_close();
    }
}

/// The edge of the taskbar it was opened from.
static FLY_EDGE: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// Opens or closes the tray flyout.
pub fn toggle_tray_flyout(ax: i32, bar_top: i32) {
    let fly = FLY.get();
    if fly.0.is_null() {
        return;
    }
    if FLY_OPEN.get() {
        flyout_close();
        return;
    }
    if TRAY_LOST.get() {
        TRAY_LOST.set(false);
        let _ = unsafe {
            SendNotifyMessageW(HWND_BROADCAST, WM_TASKBARCREATED.get(), WPARAM(0), LPARAM(0))
        };
    }
    FLY_ANCHOR_X.set(ax);
    FLY_EDGE.set(super::core_c2::OPEN_FROM.take().unwrap_or_else(super::core_c2::main_edge));
    FLY_BOTTOM.set(bar_top - s(8.0));
    FLY_HOT.set(-1);
    FLY_OPEN.set(true);
    FLY_SLIDE.set(s(10.0) as f32);
    fly_layout();
    let _ = unsafe { ShowWindow(fly, SW_SHOW) };
    // The flyout needs the focus: without it a click outside doesn't close it (WM_ACTIVATE). When SetForegroundWindow
    // fails, SwitchToThisWindow is used.
    unsafe {
        if !SetForegroundWindow(fly).as_bool() || GetForegroundWindow() != fly {
            SwitchToThisWindow(fly, true);
        }
    }
    let _ = w12_invalidate(fly, None, false);
    invalidate_pills(true, false);
    apply_pills(false);
    start_anim();
}

/// Gives the cell's index (-1 outside).
fn fly_hit(x: i32, y: i32) -> i32 {
    let cell = s(40.0);
    let pad = s(8.0);
    if x < pad || y < pad {
        return -1;
    }
    let cols = FLY_COLS.get().max(1);
    let col = (x - pad) / cell;
    let row = (y - pad) / cell;
    if col >= cols {
        return -1;
    }
    let k = row * cols + col;
    if k < FLY_N.get() {
        k
    } else {
        -1
    }
}

/// The flyout's tooltip above a cell.
fn tip_text(msg: &str, cx: i32, top: i32) {
    let tip = TIP.get();
    if tip.0.is_null() || msg.is_empty() {
        tip_hide();
        return;
    }
    let mut wtext = to_wide_z(msg);
    let mut ti = TTTOOLINFOW::default();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.hwnd = MSG.get();
    ti.uId = 1;
    ti.lpszText = PWSTR(wtext.as_mut_ptr());
    let ti_lp = LPARAM(&ti as *const TTTOOLINFOW as isize);
    unsafe {
        SendMessageW(tip, TTM_UPDATETIPTEXTW, Some(WPARAM(0)), Some(ti_lp));
        let sz = SendMessageW(tip, TTM_GETBUBBLESIZE, Some(WPARAM(0)), Some(ti_lp)).0 as usize;
        let tw = (sz & 0xFFFF) as i32;
        let th = ((sz >> 16) & 0xFFFF) as i32;
        SendMessageW(
            tip,
            TTM_TRACKPOSITION,
            Some(WPARAM(0)),
            Some(make_lparam(cx - tw / 2, top - th - s(6.0))),
        );
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(ti_lp));
    }
}

/// Called through WM_W12_RENDER.
fn render_flyout(h: HWND) {
    let _ = unsafe { RemovePropW(h, w!("w12p")) };
    let mut wr = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut wr) };
    let w = wr.right - wr.left;
    let ht = wr.bottom - wr.top;
    let Some(rt) = RT.borrow().as_ref().cloned() else {
        return;
    };
    if w <= 0 || ht <= 0 || !unsafe { IsWindowVisible(h) }.as_bool() {
        return;
    }
    ensure_mem(w, ht);
    let br = RECT { left: 0, top: 0, right: w, bottom: ht };
    if unsafe { rt.BindDC(MEMDC.get(), &br) }.is_err() {
        return;
    }
    let pal = *PALETTE.borrow();
    let wf = w as f32;
    let hf = ht as f32;
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    mica_begin(h, &wr);
    surface(0.0, 0.0, wf, hf, sf(16.0), pal.panel);
    let cell = sf(40.0);
    let pad = sf(8.0);
    let ic = sf(16.0);
    let n = FLY_N.get();
    if n == 0 {
        text("No hidden icons", TF_SC.borrow().as_ref(), 0.0, 0.0, wf, hf, pal.sub, 1.0);
    }
    let cols = FLY_COLS.get().max(1);
    let hot = FLY_HOT.get();
    for k in 0..n {
        let x = pad + (k % cols) as f32 * cell;
        let y = pad + (k / cols) as f32 * cell;
        if k == hot {
            fill_rr(
                x + sf(2.0),
                y + sf(2.0),
                x + cell - sf(2.0),
                y + cell - sf(2.0),
                sf(10.0),
                pal.hover,
                1.0,
            );
        }
        let idx = FLY_MAP.borrow().get(k as usize).copied();
        if let Some(idx) = idx {
            let mut tray = TRAY_ICONS.borrow_mut();
            if let Some(t) = tray.get_mut(idx) {
                draw_icon_tile(&mut t.icon, x + cell / 2.0, y + cell / 2.0, ic.round() as i32);
            }
        }
    }
    let hr = unsafe { rt.EndDraw(None, None) };
    if let Err(e) = hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            let _ = w12_invalidate(h, None, false);
            return;
        }
    }
    layer_present(h, &wr, 255);
}

fn fly_lp_x(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as u16 as i16 as i32
}

fn fly_lp_y(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

/// The `TRAY_ICONS` index of flyout cell `k` (through `FLY_MAP`).
fn fly_tray_index(k: i32) -> Option<usize> {
    FLY_MAP.borrow().get(k as usize).copied()
}

fn fly_tip_of(k: i32) -> String {
    let Some(idx) = fly_tray_index(k) else {
        return String::new();
    };
    let v = TRAY_ICONS.borrow();
    let tip = v.get(idx).map(|t| t.tip.clone()).unwrap_or_default();
    tip
}

/// Window procedure of the tray flyout.
pub unsafe extern "system" fn flyout_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        mica_moved(h, lp);
    }
    match m {
        WM_NCCALCSIZE => {
            if wp.0 != 0 {
                return LRESULT(0);
            }
        }
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp),
        WM_GETMINMAXINFO => {
            let mm = lp.0 as *mut MINMAXINFO;
            (*mm).ptMinTrackSize = POINT { x: 1, y: 1 };
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            render_flyout(h);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            // a click outside closes it
            if (wp.0 & 0xFFFF) as u32 != WA_INACTIVE {
                fly_unhold();
            } else if FLY_HOLD.get() == 0 {
                flyout_close();
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == T_FLY_HOLD => {
            fly_hold_step();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wp.0 == VK_ESCAPE.0 as usize {
                flyout_close();
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if !FLY_TRACKING.get() {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                FLY_TRACKING.set(true);
            }
            let hit = fly_hit(fly_lp_x(lp), fly_lp_y(lp));
            if hit != FLY_HOT.get() {
                FLY_HOT.set(hit);
                let _ = w12_invalidate(h, None, false);
                if hit >= 0 {
                    let mut wr = RECT::default();
                    let _ = GetWindowRect(h, &mut wr);
                    let cell = s(40.0);
                    let pad = s(8.0);
                    let cols = FLY_COLS.get().max(1);
                    let cx = wr.left + pad + (hit % cols) * cell + cell / 2;
                    tip_text(&fly_tip_of(hit), cx, wr.top);
                } else {
                    tip_hide();
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            FLY_TRACKING.set(false);
            FLY_HOT.set(-1);
            tip_hide();
            let _ = w12_invalidate(h, None, false);
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_LBUTTONDBLCLK => {
            let hit = fly_hit(fly_lp_x(lp), fly_lp_y(lp));
            if hit < 0 {
                return LRESULT(0);
            }
            tip_hide();
            let mut wr = RECT::default();
            let _ = GetWindowRect(h, &mut wr);
            let cell = s(40.0);
            let pad = s(8.0);
            let cols = FLY_COLS.get().max(1);
            let pt = POINT {
                x: wr.left + pad + (hit % cols) * cell + cell / 2,
                y: wr.top + pad + (hit / cols) * cell + cell / 2,
            };
            if let Some(idx) = fly_tray_index(hit) {
                if m == WM_RBUTTONUP {
                    fly_hold(idx);
                } else {
                    fly_unhold();
                }
                tray_click(idx, m, pt);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Makes the flyout's window. Its class "AetherRSShellFlyout" is registered in core_c4b.
pub fn create_flyout() -> HWND {
    let hi = HI.get();
    let created = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("AetherRSShellFlyout"),
            w!(""),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(hi),
            None,
        )
    };
    let Ok(h) = created else {
        return HWND(std::ptr::null_mut());
    };
    let _ = unsafe {
        SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void)))
    };
    h
}

fn hide_tray_bar(hw: HWND) {
    disable_async(hw);
    if unsafe { IsWindowVisible(hw) }.as_bool() {
        let _ = unsafe { ShowWindowAsync(hw, SW_HIDE) };
    }
}

/// Every 500 ms: the Windows taskbar stays hidden, our tray window stays above Explorer's, and dead icons are
/// dropped.
pub fn tray_check() {
    let tray = tray_wnd();
    if !tray.0.is_null() {
        hide_tray_bar(tray);
    }
    let mut sec: Option<HWND> = None;
    loop {
        let next = unsafe {
            FindWindowExW(None, sec, w!("Shell_SecondaryTrayWnd"), PCWSTR::null())
        }
        .ok();
        match next {
            Some(sw) => {
                hide_tray_bar(sw);
                sec = Some(sw);
            }
            None => break,
        }
    }
    let host = TRAY_HOST.get();
    if !host.0.is_null() && !tray_menu_active() {
        let found = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok();
        if found != Some(host) {
            let _ = unsafe {
                SetWindowPos(
                    host,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
            TRAY_LOST.set(true);
        }
    }
    let mut changed = false;
    {
        let mut v = TRAY_ICONS.borrow_mut();
        let mut i = 0usize;
        while i < v.len() {
            if !unsafe { IsWindow(Some(v[i].hwnd)) }.as_bool() {
                tray_remove(&mut v, i);
                changed = true;
            } else {
                i += 1;
            }
        }
    }
    if changed {
        tray_changed();
    }
}

