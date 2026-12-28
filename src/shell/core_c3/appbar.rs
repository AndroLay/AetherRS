// The taskbar's behaviour: animation, tooltips, clicks, menus and the reserved screen edge.
use super::prelude::*;
use crate::wide::to_wide_z;
use windows::Win32::Globalization::{GetDateFormatEx, DATE_LONGDATE};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::UI::Controls::{
    TTM_GETBUBBLESIZE, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
    WM_MOUSELEAVE,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABM_SETSTATE, ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA,
    NIF_GUID, NIF_ICON, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NIS_HIDDEN,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};


/// The item whose tooltip is shown.
pub static TIP_ITEM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Goes towards `target` by `step` without passing it (hover and active animations).
fn approach(v: f32, target: f32, step: f32) -> f32 {
    if v < target {
        if v + step > target { target } else { v + step }
    } else if v - step < target {
        target
    } else {
        v - step
    }
}

/// Marks pill `pill` to be drawn again. An index out of range is ignored.
fn mark(dirty: &mut [bool], pill: i32) {
    if pill >= 0 {
        if let Some(d) = dirty.get_mut(pill as usize) {
            *d = true;
        }
    }
}

/// `MAKELPARAM(x, y)` for messages with signed coordinates.
fn make_lparam(x: i32, y: i32) -> LPARAM {
    LPARAM((((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF)) as isize)
}

static MENU_OWNER_HWND: AtomicIsize = AtomicIsize::new(0);
static MENU_MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);

/// Pure helper: whether screen point `(px, py)` lies inside rectangle `[l, r) x [t, b)`.
pub fn point_in_rect_bounds(px: i32, py: i32, l: i32, t: i32, r: i32, b: i32) -> bool {
    px >= l && px < r && py >= t && py < b
}

/// Whether `pt` is inside any currently visible Win32 popup menu window (`#32768`, including submenus).
fn pt_in_popup_menu(pt: POINT) -> bool {
    unsafe {
        let mut after: Option<HWND> = None;
        let cls = w!("#32768");
        for _ in 0..16 {
            let h = FindWindowExW(None, after, cls, PCWSTR::null()).unwrap_or_default();
            if h.0.is_null() {
                break;
            }
            after = Some(h);
            if !IsWindowVisible(h).as_bool() {
                continue;
            }
            let mut rc = RECT::default();
            if GetWindowRect(h, &mut rc).is_ok()
                && point_in_rect_bounds(pt.x, pt.y, rc.left, rc.top, rc.right, rc.bottom)
            {
                return true;
            }
        }
        false
    }
}

/// Short-lived mouse hook active ONLY while `TrackPopupMenuEx` is open: guarantees clicking outside
/// the menu dismisses it immediately even if UIPI/foreground-lock blocked `SetForegroundWindow`.
unsafe extern "system" fn menu_mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let msg = wp.0 as u32;
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            let ms = &*(lp.0 as *const MSLLHOOKSTRUCT);
            if !pt_in_popup_menu(ms.pt) {
                let raw = MENU_OWNER_HWND.load(Ordering::Relaxed);
                if raw != 0 {
                    let owner = HWND(raw as *mut c_void);
                    let _ = PostMessageW(Some(owner), WM_CANCELMODE, WPARAM(0), LPARAM(0));
                    let _ = EndMenu();
                    let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
    let hk = MENU_MOUSE_HOOK.load(Ordering::Relaxed);
    CallNextHookEx(Some(HHOOK(hk as *mut c_void)), code, wp, lp)
}

/// Reliably pick a visible owner, temporarily clear `WS_EX_NOACTIVATE`, activate foreground across
/// thread boundaries, and run `TrackPopupMenuEx` with guaranteed click-outside dismissal.
pub fn track_menu_ex(m: HMENU, owner: HWND, pt: POINT, fl: u32) -> i32 {
    // SAFETY: `m` is a valid HMENU from CreatePopupMenu; `owner` is a shell-owned HWND.
    unsafe {
        if MENU_OWNER_HWND.load(Ordering::Relaxed) != 0 {
            let _ = EndMenu();
            return 0;
        }

        // Prefer a visible window so SetForegroundWindow succeeds cleanly (MSG is hidden).
        let mut real_owner = owner;
        if real_owner.0.is_null() || !IsWindowVisible(real_owner).as_bool() {
            let start_o = winx_start_owner();
            if !start_o.0.is_null() && IsWindowVisible(start_o).as_bool() {
                real_owner = start_o;
            } else {
                let desk = DESK.get();
                if !desk.0.is_null() && IsWindowVisible(desk).as_bool() {
                    real_owner = desk;
                }
            }
        }

        // RAII guard ensures the global WH_MOUSE_LL hook and WS_EX_NOACTIVATE style are ALWAYS
        // restored even on early return or panic unwind.
        struct MenuHookGuard {
            owner: HWND,
            orig_ex: isize,
            had_noact: bool,
            hook: Option<HHOOK>,
        }
        impl Drop for MenuHookGuard {
            fn drop(&mut self) {
                unsafe {
                    if let Some(h) = self.hook {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    MENU_MOUSE_HOOK.store(0, Ordering::Relaxed);
                    MENU_OWNER_HWND.store(0, Ordering::Relaxed);
                    let _ = PostMessageW(Some(self.owner), WM_NULL, WPARAM(0), LPARAM(0));
                    if self.had_noact {
                        SetWindowLongPtrW(self.owner, GWL_EXSTYLE, self.orig_ex);
                    }
                    if is_top_pill_wnd(self.owner) {
                        pills_to_desk(None);
                    }
                }
            }
        }

        // Dock pills have WS_EX_NOACTIVATE; temporarily remove it so Win32 allows foreground focus
        // and native outside-click / Esc dismissal of TrackPopupMenuEx.
        let orig_ex = GetWindowLongPtrW(real_owner, GWL_EXSTYLE);
        let had_noact = (orig_ex & (WS_EX_NOACTIVATE.0 as isize)) != 0;
        if had_noact {
            SetWindowLongPtrW(real_owner, GWL_EXSTYLE, orig_ex & !(WS_EX_NOACTIVATE.0 as isize));
        }

        let mut guard = MenuHookGuard {
            owner: real_owner,
            orig_ex,
            had_noact,
            hook: None,
        };

        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        // Joining the input of the foreground app makes activation wait for that app, so a frozen one would freeze
        // the shell. Only join when Windows refuses the plain way, and never with an app that is hung.
        let _ = SetForegroundWindow(real_owner);
        let refused = GetForegroundWindow() != real_owner
            && !windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(fg).as_bool();
        let attached =
            refused && fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(fg_tid, cur_tid, true).as_bool();
        let _ = BringWindowToTop(real_owner);
        let _ = SetForegroundWindow(real_owner);
        let _ = SetActiveWindow(real_owner);
        if attached {
            let _ = AttachThreadInput(fg_tid, cur_tid, false);
        }

        MENU_OWNER_HWND.store(real_owner.0 as isize, Ordering::Relaxed);
        let hk = SetWindowsHookExW(WH_MOUSE_LL, Some(menu_mouse_hook), Some(HI.get()), 0).ok();
        if let Some(h) = hk {
            MENU_MOUSE_HOOK.store(h.0 as isize, Ordering::Relaxed);
            guard.hook = Some(h);
        }

        let cmd = TrackPopupMenuEx(m, fl, pt.x, pt.y, real_owner, None).0;
        drop(guard);
        cmd
    }
}

/// Shows a popup menu and gives the chosen command (0 when cancelled). `from_top` aligns it with the top (true) or
/// bottom (false).
pub fn track_menu(m: HMENU, owner: HWND, pt: POINT, from_top: bool) -> i32 {
    let align = if from_top { TPM_TOPALIGN.0 } else { TPM_BOTTOMALIGN.0 };
    let fl = TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0 | TPM_NONOTIFY.0 | TPM_LEFTALIGN.0 | align;
    track_menu_ex(m, owner, pt, fl)
}

/// A wide string up to its first NUL.
fn nul_str(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

/// The window's title.
fn window_text(h: HWND) -> String {
    let mut buf = [0u16; 400];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Called by the timer `T_ANIM`, which stops when everything is done. Time between two steps, so everything moves at
/// the same speed on 60 and on 240 Hz.
pub static ANIM_CLOCK: SyncCell<aether_core::anim::FrameClock> = SyncCell::new(aether_core::anim::FrameClock::new());

pub fn anim_step() {
    // Animations off: every value jumps straight to its target.
    let anim = aether_core::anim::is_enabled();
    let dt = ANIM_CLOCK.step();
    let step: f32 = if anim { dt / 110.0 } else { 1.0 };
    let glide = aether_core::anim::part_in(0.35, dt);
    let mut busy = false;
    let mut dirty = [false; MAXPILLS as usize];
    let n = NITEMS.get().max(0) as usize;
    let hot = HOT.get();
    let drag_on = DRAG_ON.get();
    let drag_item = DRAG_ITEM.get();
    let drag_pill = DRAG_PILL.get();

    // Work out the drag target first: `drag_target_x` reads ITEMS, so it can't be inside a borrow_mut.
    let targets: Vec<f32> = {
        let items = ITEMS.borrow();
        (0..n)
            .map(|i| {
                let pill = items.get(i).map_or(-1, |it| it.pill);
                let x = items.get(i).map_or(0.0, |it| it.x);
                if drag_on && pill == drag_pill { drag_target_x(i as i32) } else { x }
            })
            .collect()
    };

    {
        let mut items = ITEMS.borrow_mut();
        let apps = APPS.borrow();
        let n = n.min(items.len());

        // hover: the icon under the pointer grows
        for (i, it) in items.iter_mut().enumerate().take(n) {
            let target = if i as i32 == hot { 1.0 } else { 0.0 };
            if it.hov != target {
                it.hov = approach(it.hov, target, step);
                if it.hov != target {
                    busy = true;
                }
                mark(&mut dirty, it.pill);
            }
        }

        // active mark: widens and changes color when the program gets the focus
        for it in items.iter_mut().take(n) {
            let focused = it.ty == IT_APP && apps.get(it.app as usize).map_or(false, |a| a.fg);
            let target = if focused { 1.0 } else { 0.0 };
            if it.act != target {
                it.act = approach(it.act, target, step);
                if it.act != target {
                    busy = true;
                }
                mark(&mut dirty, it.pill);
            }
        }

        // drag: items slide to their new slot
        for (i, it) in items.iter_mut().enumerate().take(n) {
            let target = targets[i];
            if drag_on && i as i32 == drag_item {
                if it.dx != target {
                    it.dx = target;
                    mark(&mut dirty, it.pill);
                }
                continue;
            }
            if anim && (it.dx - target).abs() > 0.3 {
                it.dx += (target - it.dx) * glide;
                busy = true;
                mark(&mut dirty, it.pill);
            } else if it.dx != target {
                it.dx = target;
                mark(&mut dirty, it.pill);
            }
        }
    }

    // an icon that was just dropped: its scale quickly goes back to normal and stops
    let mut k = SETTLE_K.get();
    if k > 0.0 {
        k *= if anim { 1.0 - aether_core::anim::part_in(0.3, dt) } else { 0.0 };
        if k < 0.01 {
            k = 0.0;
        } else {
            busy = true;
        }
        SETTLE_K.set(k);
        mark(&mut dirty, drag_pill);
    }

    // Smooth 60fps envelope & cursor glide for authentic macOS Dock magnification.
    if super::state::BAR_ZOOM.get() == 2 {
        let hp = super::state::DOCK_HPILL.get();
        let hx = DOCK_HX.get();
        let active = hp >= 0 && hp < NBOTTOM && hx >= 0.0 && super::core_c2::dock_mag_pad(hp).0 > 0;
        let cur_pill = if active {
            super::state::DOCK_MAG_PILL.set(hp);
            hp
        } else {
            super::state::DOCK_MAG_PILL.get()
        };
        let target_g = if active { 1.0 } else { 0.0 };
        let g0 = super::state::DOCK_MAG_GAIN.get();
        let g1 = if anim {
            let k = aether_core::anim::part_in(if active { 0.14 } else { 0.18 }, dt);
            let n = g0 + (target_g - g0) * k;
            if (target_g - n).abs() < 0.004 { target_g } else { n }
        } else {
            target_g
        };
        let mut mac_dirty = (g1 - g0).abs() > 0.0005;
        super::state::DOCK_MAG_GAIN.set(g1);
        if active {
            let x0 = super::state::DOCK_MAG_X.get();
            let x1 = if !anim || x0 < 0.0 || g0 < 0.05 {
                hx
            } else {
                let k = aether_core::anim::part_in(0.08, dt);
                let n = x0 + (hx - x0) * k;
                if (hx - n).abs() < 0.4 { hx } else { n }
            };
            if (x1 - x0).abs() > 0.1 {
                mac_dirty = true;
            }
            super::state::DOCK_MAG_X.set(x1);
        } else if g1 <= 0.001 {
            super::state::DOCK_MAG_X.set(-1.0);
            super::state::DOCK_MAG_PILL.set(-1);
        }
        if (target_g - g1).abs() > 0.004 || (active && (super::state::DOCK_MAG_X.get() - hx).abs() > 0.5) {
            busy = true;
        }
        if mac_dirty && cur_pill >= 0 && cur_pill < NBOTTOM {
            mark(&mut dirty, cur_pill);
        }
    } else if super::state::DOCK_MAG_GAIN.get() > 0.0 {
        super::state::DOCK_MAG_GAIN.set(0.0);
        super::state::DOCK_MAG_X.set(-1.0);
        super::state::DOCK_MAG_PILL.set(-1);
    }

    // the icon bounces when its program opens
    if !BOUNCE_KEY.borrow().is_empty() {
        let elapsed = unsafe { GetTickCount64() }.saturating_sub(BOUNCE_START.get());
        if anim && elapsed < 1500 {
            busy = true;
        } else {
            BOUNCE_KEY.borrow_mut().clear();
        }
        for d in dirty.iter_mut().take(NBOTTOM as usize) {
            *d = true;
        }
    }

    // copy first: w12_update sends WM_PAINT right away and its handler may read PILLS
    let pills: Vec<Pill> = PILLS.borrow().to_vec();
    for (p, pl) in pills.iter().enumerate().take(MAXPILLS as usize) {
        if dirty[p] && !pl.h.0.is_null() && pl.shown {
            w12_invalidate(pl.h, None, false);
            w12_update(pl.h);
        }
    }

    // the flyout slides in
    if fly_slide_step(dt) {
        busy = true;
    }
    if !busy {
        aether_core::anim::beat_end(MSG.get(), T_ANIM as usize);
        ANIM_ON.set(false);
    }
}

pub fn tip_hide() {
    kill_timer(T_TIP);
    if super::tb_preview::is_open() {
        if !super::tb_preview::cursor_inside() {
            super::tb_preview::schedule_hide();
        }
    }
    let tip = TIP.get();
    if tip.0.is_null() {
        return;
    }
    let ti = TTTOOLINFOW {
        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
        hwnd: MSG.get(),
        uId: 1,
        ..TTTOOLINFOW::default()
    };
    unsafe {
        SendMessageW(
            tip,
            TTM_TRACKACTIVATE,
            Some(WPARAM(0)),
            Some(LPARAM(&ti as *const TTTOOLINFOW as isize)),
        );
    }
}

/// `item < 0` only hides the tooltip.
pub fn tip_hover(item: i32) {
    tip_hide();
    TIP_ITEM.set(item);
    if item >= 0 {
        set_timer(T_TIP, 450);
    }
}

/// Refresh the pop-up text of a taskbar item of type `ty` while it is on screen (volume scrolled, battery changed).
/// `open` also shows it when the pointer rests on that item and the pop-up isn't up yet.
pub fn tip_refresh(ty: i32, open: bool) {
    let tip = TIP.get();
    let idx = TIP_ITEM.get();
    if tip.0.is_null() || idx < 0 || idx != HOT.get() {
        return;
    }
    if ITEMS.borrow().get(idx as usize).is_none_or(|it| it.ty != ty) {
        return;
    }
    if open || unsafe { IsWindowVisible(tip) }.as_bool() {
        tip_show();
    }
}

/// The pop-up follows the light or dark theme (it used to be white in both).
fn tip_theme(tip: HWND) {
    static APPLIED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
    let want = LIGHT.get() as i32;
    if APPLIED.get() == want {
        return;
    }
    APPLIED.set(want);
    let name = if LIGHT.get() { w!("Explorer") } else { w!("DarkMode_Explorer") };
    let _ = unsafe { windows::Win32::UI::Controls::SetWindowTheme(tip, name, PCWSTR::null()) };
}

/// The long date in the user's locale (`DATE_LONGDATE`).
fn long_date_text() -> String {
    unsafe {
        let st = GetLocalTime();
        let mut buf = [0u16; 256];
        // winnls.h defines LOCALE_NAME_USER_DEFAULT as NULL.
        let n = GetDateFormatEx(
            crate::lang::locale(),
            DATE_LONGDATE,
            Some(&st),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        );
        String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
    }
}

/// The tooltip of one item; empty when there is none.
fn item_tooltip(it: &Item) -> String {
    if let Some(t) = super::widgets::bar_edit_tip(it) {
        return t;
    }
    match it.ty {
        IT_APP => {
            let apps = APPS.borrow();
            let Some(a) = apps.get(it.app as usize) else {
                return String::new();
            };
            let nw = a.wins.len();
            if nw == 1 {
                let t = window_text(a.wins[0]);
                if t.is_empty() { a.name.clone() } else { t }
            } else if nw > 1 {
                format!("{} - {} windows", a.name, nw)
            } else {
                a.name.clone()
            }
        }
        IT_NOTE => "Create a new note in Notepad".to_string(),
        IT_SEARCH => "Search".to_string(),
        IT_START => "Start".to_string(),
        IT_TASKVIEW => "Task view".to_string(),
        IT_NET => {
            let net = NET.get();
            let eth = ETH_NAME.borrow().clone();
            let eth_desc = ETH_DESC.borrow().clone();
            let ssid = SSID.borrow().clone();
            let or_default = |s: &str, def: &str| {
                if s.is_empty() { def.to_string() } else { s.to_string() }
            };
            if net == NET_BOTH {
                format!(
                    "Ethernet: connected ({}), in use\nWi-Fi: connected ({}), standby",
                    or_default(&eth, "LAN"),
                    or_default(&ssid, "Wi-Fi")
                )
            } else if net == NET_ETH {
                let desc = if eth_desc.is_empty() { or_default(&eth, "LAN cable") } else { eth_desc };
                format!("Ethernet: connected\n{}", desc)
            } else if net == NET_WIFI {
                format!("Wi-Fi: connected\n{}", or_default(&ssid, "Wi-Fi"))
            } else {
                "No internet connection".to_string()
            }
        }
        IT_VOL => {
            let vol = VOL.get();
            if vol < 0 {
                "No audio device".to_string()
            } else if MUTE.get() {
                "Speakers: muted".to_string()
            } else {
                format!("Speakers: {}%", vol)
            }
        }
        IT_BAT => {
            let bat = BAT.get().max(0);
            if CHARGING.get() {
                format!("Battery: {}% (charging)", bat)
            } else {
                format!("Battery: {}% remaining", bat)
            }
        }
        IT_CHEV => "Show hidden icons".to_string(),
        IT_BELL => "Notifications".to_string(),
        super::state::IT_STAT | super::state::IT_WEATHER | super::state::IT_SPEED..=super::state::IT_TITLE => super::widgets::bar_widget_tip(it.ty),
        IT_USB => "Safely remove USB drive".to_string(),
        super::state::IT_PRINTER => super::printer_tray::tooltip(),
        super::state::IT_KBD => super::kbd::tip(),
        IT_TCLOCK | IT_CLOCK => long_date_text(),
        IT_MEDIA_MAIN => {
            let m = MEDIA.borrow();
            format!("{}\n{}", nul_str(&m.title), nul_str(&m.artist))
        }
        IT_MEDIA_PREV => "Previous".to_string(),
        IT_MEDIA_PLAY => {
            if MEDIA.borrow().status == 4 { "Pause".to_string() } else { "Play".to_string() }
        }
        IT_MEDIA_NEXT => "Next".to_string(),
        _ => String::new(),
    }
}

/// Shows the tooltip above an item (or below it for the clock pill).
pub fn tip_show() {
    kill_timer(T_TIP);
    let tip = TIP.get();
    let idx = TIP_ITEM.get();
    if tip.0.is_null() || idx < 0 || idx >= NITEMS.get() || idx != HOT.get() {
        return;
    }
    let it = match ITEMS.borrow().get(idx as usize) {
        Some(it) => *it,
        None => return,
    };
    if it.pill < 0 {
        return;
    }
    // Live DWM window preview cards on taskbar hover for running apps (`71-19` / `Desktop.md §3.1`).
    if it.ty == IT_APP && ini_int("shell", "tb_previews", 1) != 0 {
        if let Some(p) = PILLS.borrow().get(it.pill as usize).copied() {
            let ax = p.x + (it.x + it.w / 2.0) as i32;
            let below = it.pill >= P_CLOCK || p.y < super::monitors::target_monitor().monitor.top + s(180.0);
            let ay = if below { p.y + p.ht } else { p.y };
            if super::tb_preview::show_for_app(it.app, ax, ay, below) {
                return;
            }
        }
    }
    let text = item_tooltip(&it);
    if text.is_empty() {
        return;
    }
    tip_theme(tip);
    let mut wtext = to_wide_z(&text);
    let mut ti = TTTOOLINFOW::default();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.hwnd = MSG.get();
    ti.uId = 1;
    ti.lpszText = PWSTR(wtext.as_mut_ptr());
    let ti_lp = LPARAM(&ti as *const TTTOOLINFOW as isize);

    // the size of the tooltip, asked from its control
    let (tw, th) = unsafe {
        SendMessageW(tip, TTM_UPDATETIPTEXTW, Some(WPARAM(0)), Some(ti_lp));
        let sz = SendMessageW(tip, TTM_GETBUBBLESIZE, Some(WPARAM(0)), Some(ti_lp)).0 as usize;
        ((sz & 0xFFFF) as i32, ((sz >> 16) & 0xFFFF) as i32)
    };

    let Some(p) = PILLS.borrow().get(it.pill as usize).copied() else {
        return;
    };
    let mut x = p.x + (it.x + it.w / 2.0) as i32 - tw / 2;
    // Above the bar, or below it when it is at the top of the screen.
    let below = it.pill >= P_CLOCK || p.y - th - s(8.0) < super::monitors::target_monitor().monitor.top;
    let mut y = if below { p.y + p.ht + s(8.0) } else { p.y - th - s(8.0) };
    let side = super::core_c2::side_of(it.pill);
    if side != 0 {
        let r = super::core_c2::item_rect(&it, &p);
        x = if side == 1 { r.right + s(8.0) } else { r.left - s(8.0) - tw };
        y = (r.top + r.bottom - th) / 2;
    }
    if x < s(4.0) {
        x = s(4.0);
    }
    unsafe {
        SendMessageW(tip, TTM_TRACKPOSITION, Some(WPARAM(0)), Some(make_lparam(x, y)));
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(ti_lp));
    }
}

/// Holds `k1` and presses `k2`; with `k3`: holds k1+k2 and presses `k3` (e.g. Win+Ctrl+L). The input is marked with
/// `W12_KBSIG`, so that the Windows key hook ignores it. 0 means "not used".
pub fn send_keys(k1: u16, k2: u16, k3: u16) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(6);
    let mut key = |vk: u16, up: bool| {
        let ext = vk == VK_LWIN.0 || (vk >= VK_VOLUME_MUTE.0 && vk <= VK_MEDIA_PLAY_PAUSE.0);
        let mut flags: u32 = 0;
        if up {
            flags |= KEYEVENTF_KEYUP.0;
        }
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY.0;
        }
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: W12_KBSIG,
                },
            },
        });
    };
    key(k1, false);
    if k2 != 0 && k3 != 0 {
        key(k2, false);
        key(k3, false);
        key(k3, true);
        key(k2, true);
    } else if k2 != 0 {
        key(k2, false);
        key(k2, true);
    }
    key(k1, true);
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Windows that were maximized when they were minimized from the dock. They come back with `SW_MAXIMIZE` instead of
/// their normal size. An entry goes away when `activate_window` restores the window or on `EVENT_SYSTEM_MINIMIZEEND`.
static DOCK_MIN_ZOOMED: SyncCell<RefCell<Vec<HWND>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Minimizes a window from the dock. A maximized one is remembered first, so that it comes back maximized.
pub fn minimize_dock_window(h: HWND) {
    unsafe {
        if IsZoomed(h).as_bool() {
            let mut v = DOCK_MIN_ZOOMED.borrow_mut();
            v.retain(|&w| w != h && IsWindow(Some(w)).as_bool());
            if v.len() >= 32 {
                v.remove(0);
            }
            v.push(h);
        }
        let _ = ShowWindowAsync(h, SW_MINIMIZE);
    }
}

/// Drops the note that `h` was maximized; true when there was one.
pub fn take_dock_zoomed(h: HWND) -> bool {
    let mut v = DOCK_MIN_ZOOMED.borrow_mut();
    let before = v.len();
    v.retain(|&w| w != h);
    v.len() != before
}

/// Restores a minimized window and gives it the focus.
pub fn activate_window(h: HWND) {
    unsafe {
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let has_wp = GetWindowPlacement(h, &mut wp).is_ok();
        let restore_max = take_dock_zoomed(h)
            || (has_wp && (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0);
        if IsIconic(h).as_bool() {
            // Keep it maximized when it was, no matter if it was minimized from the dock, its title bar or with
            // Win+D.
            let cmd = if restore_max { SW_SHOWMAXIMIZED } else { SW_RESTORE };
            let _ = ShowWindowAsync(h, cmd);
            let _ = SetForegroundWindow(h);
            raise_async(h);
            if !restore_max && GetForegroundWindow() != h {
                SwitchToThisWindow(h, true);
            }
            return;
        }
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            if IsZoomed(h).as_bool() {
                raise_async(h);
                let _ = SetForegroundWindow(h);
            } else {
                SwitchToThisWindow(h, true);
            }
        }
    }
}

/// In shell mode a shortcut to a folder opens through `open_folder_window`; everything else through `shell_open`
/// (hotkeys.rs).
pub fn launch_app(launch: &str) {
    if launch.is_empty() {
        return;
    }
    let attr = unsafe { GetFileAttributesW(pcw(&to_wide_z(launch))) };
    if SHELL_MODE.get() && attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_DIRECTORY.0) != 0 {
        open_folder_window(launch);
        return;
    }
    shell_open(launch);
}

/// A quiet time after a dock action: hidden pills are not shown.
pub fn quiet_start(ms: u32) {
    QUIET.set(true);
    set_timer(T_QUIET, ms);
}

/// A click on a program's icon: start it with `new_instance` or without windows; with one window: minimize it when it
/// is active, otherwise focus it; with more: repeated clicks go through them.
pub fn click_app(ai: i32, new_instance: bool) {
    quiet_start(1000);
    // Copy the data first: APPS must not be borrowed while calling Win32, which can cause messages.
    let (launch, wins) = {
        let apps = APPS.borrow();
        let Some(a) = apps.get(ai as usize) else {
            return;
        };
        (a.launch.clone(), a.wins.clone())
    };
    if new_instance && !wins.is_empty() {
        let mode = ini_string("shell", "tb_midclick", "new", 16);
        if mode.eq_ignore_ascii_case("close") {
            // SAFETY: WM_CLOSE asks the app window to close gracefully.
            unsafe { let _ = PostMessageW(Some(wins[0]), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            return;
        }
        if mode.eq_ignore_ascii_case("minimize") {
            minimize_dock_window(wins[0]);
            return;
        }
    }
    if new_instance || wins.is_empty() {
        crate::log::timed("start app", || launch_app(&launch));
        let key: Vec<u16> = launch.encode_utf16().take(599).collect();
        *BOUNCE_KEY.borrow_mut() = String::from_utf16_lossy(&key);
        BOUNCE_START.set(unsafe { GetTickCount64() });
        start_anim();
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    let cur = wins.iter().rposition(|&w| w == fg);
    if wins.len() == 1 {
        if cur == Some(0) {
            minimize_dock_window(fg);
        } else {
            crate::log::timed("to front", || activate_window(wins[0]));
        }
    } else {
        // repeated clicks = next window
        crate::log::timed("to front", || activate_window(if cur.is_some() { wins[wins.len() - 1] } else { wins[0] }));
    }
}

/// Focuses the program that plays the media (by AUMID or exe name); without one it sends a media command.
pub fn focus_media_source() {
    let src = nul_str(&MEDIA.borrow().src);
    let target = {
        let apps = APPS.borrow();
        apps.iter()
            .find(|a| {
                if a.wins.is_empty() || src.is_empty() {
                    return false;
                }
                let mut m = !a.aumid.is_empty() && a.aumid.eq_ignore_ascii_case(&src);
                if !m && !a.exe.is_empty() {
                    // the part after the last separator (`\`, `/`, `:`)
                    let file = a.exe.rsplit(|c: char| c == '\\' || c == '/' || c == ':').next().unwrap_or("");
                    m = file.eq_ignore_ascii_case(&src);
                }
                m
            })
            .map(|a| a.wins[0])
    };
    match target {
        Some(h) => activate_window(h),
        // The program's window isn't known to the dock (e.g. Spotify from the Store, in the tray): open it by its
        // AUMID. Sending play/pause here would pause the song on a click on its cover.
        None if !src.is_empty() => shell_open(&format!("shell:AppsFolder\\{}", src)),
        None => media_cmd(1, "dock"),
    }
}

/// What a dock item does; `middle` = middle click (another instance).
pub fn activate_item(idx: i32, middle: bool) {
    if idx < 0 || idx >= NITEMS.get() {
        return;
    }
    let it = match ITEMS.borrow().get(idx as usize) {
        Some(it) => *it,
        None => return,
    };
    let p = match PILLS.borrow().get(it.pill as usize) {
        Some(p) => *p,
        None => return,
    };
    // anchor: the middle of the item, at the pill's y
    let (ox, oy) = super::mirror::anchor_offset(); // clicked on the taskbar of another screen
    let (ax, ay) = super::core_c2::item_anchor(&it, &p);
    let (ax, ay) = (ax + ox, ay + oy);
    super::core_c2::OPEN_FROM.set(Some(super::core_c2::edge_of(it.pill)).filter(|e| *e >= 0));
    match it.ty {
        IT_APP => click_app(it.app, middle),
        IT_NOTE => {
            quiet_start(1000);
            shell_open(NOTE_APP); // Notepad from the Store: DesktopAppxActivator works without Explorer
        }
        IT_SEARCH | IT_START => crate::log::timed("Start", || panel_toggle(PN_START, ax, ay)),
        IT_TASKVIEW => {
            if SHELL_MODE.get() {
                tv_toggle();
            } else {
                quiet_start(1000);
                send_keys(VK_LWIN.0, VK_TAB.0, 0);
            }
        }
        IT_NET => panel_toggle(PN_WIFI, ax, ay),
        IT_VOL => panel_toggle(PN_QS, ax, ay),
        IT_BAT => panel_toggle(PN_BATT, ax, ay),
        IT_TCLOCK | IT_CLOCK | IT_BELL => {
            if SHELL_MODE.get() {
                panel_toggle(PN_CAL, ax, ay);
            } else {
                quiet_start(1000);
                send_keys(VK_LWIN.0, b'N' as u16, 0);
            }
        }
        IT_CHEV => toggle_tray_flyout(ax, ay),
        super::state::IT_STAT | super::state::IT_WEATHER | super::state::IT_SPEED..=super::state::IT_TITLE => super::widgets::bar_widget_click(it.ty, ax, ay),
        IT_USB => usb_menu(ax, ay),
        super::state::IT_PRINTER => super::printer_tray::printer_menu(ax, ay, false),
        super::state::IT_KBD => super::kbd::menu(ax, ay),
        IT_MEDIA_MAIN => focus_media_source(),
        IT_MEDIA_PREV => media_cmd(0, "dock"),
        IT_MEDIA_PLAY => media_cmd(1, "dock"),
        IT_MEDIA_NEXT => media_cmd(2, "dock"),
        _ => {}
    }
    super::core_c2::OPEN_FROM.set(None); // only for what this click has opened
}

// ---------------------------------------------------------------- the Windows taskbar & app bar
// The Windows taskbar: auto-hide (it reserves no space), and its window is hidden in every mode. It comes back when
// AetherRS ends normally; after a crash the crash filter and aetherguard show it again.

/// WinEvent hook that notices the Windows taskbar appearing (EVENT_OBJECT_SHOW).
pub static TRAY_HK_SHOW: SyncCell<Cell<HWINEVENTHOOK>> =
    SyncCell::new(Cell::new(HWINEVENTHOOK(std::ptr::null_mut())));

/// Every top-level window of `class`, in the order in which `FindWindowExW(NULL, w, class, NULL)` finds them.
fn find_top_windows(class: &str) -> Vec<HWND> {
    let cls = to_wide_z(class);
    let mut out = Vec::new();
    let mut after: Option<HWND> = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, pcw(&cls), PCWSTR::null()) } {
        if h.0.is_null() {
            break;
        }
        out.push(h);
        after = Some(h);
    }
    out
}

/// Explorer's taskbar (not ours), kept in `TRAY_WND`.
pub fn tray_wnd() -> HWND {
    let cur = TRAY_WND.get();
    let alive = !cur.0.is_null() && unsafe { IsWindow(Some(cur)) }.as_bool();
    if !alive || is_our_window(cur) {
        TRAY_WND.set(HWND(std::ptr::null_mut()));
        if let Some(w) = find_top_windows("Shell_TrayWnd").into_iter().find(|&w| !is_our_window(w)) {
            TRAY_WND.set(w);
        }
    }
    TRAY_WND.get()
}

fn new_appbar(tray: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        ..Default::default()
    }
}

/// Shows or hides the Windows taskbar.
fn show_tray_windows(show: bool) {
    let tray = tray_wnd();
    let cmd = if show { SW_SHOWNA } else { SW_HIDE };
    if !tray.0.is_null() {
        let _ = unsafe { ShowWindowAsync(tray, cmd) };
    }
    for s in find_top_windows("Shell_SecondaryTrayWnd") {
        let _ = unsafe { ShowWindowAsync(s, cmd) };
    }
}

/// Remembers whether the Windows taskbar was on auto-hide.
fn save_orig_auto_hide(v: bool) {
    ORIG_AUTO_HIDE.set(if v { 1 } else { 0 });
    ini_write("state", "OrigAutoHide", if v { "1" } else { "0" });
}

/// Hide the native Windows taskbar strictly in-memory (`EnableWindow(false)` + `SW_HIDE` + show hook)
/// WITHOUT modifying the user's Windows taskbar auto-hide setting (`StuckRects3` / `ABS_AUTOHIDE`).
/// Works seamlessly with stock Windows defaults and leaves zero modified OS personalization if stopped
/// or interrupted unexpectedly.
/// BringWindowToTop for another app's window without waiting for that app.
fn raise_async(h: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    // SAFETY: only changes the z-order; a dead window just fails.
    let _ = unsafe {
        SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)
    };
}

/// Disable a window of Explorer. EnableWindow waits for Explorer to answer, which can take seconds while it is
/// starting, so it runs on a thread of its own, one at a time.
pub fn disable_async(h: HWND) {
    use std::sync::atomic::AtomicBool;
    static BUSY: AtomicBool = AtomicBool::new(false);
    if !unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(h) }.as_bool()
        || BUSY.swap(true, Ordering::AcqRel)
    {
        return; // disabled already, or tried again by the next check
    }
    let raw = h.0 as isize;
    std::thread::spawn(move || {
        let _ = unsafe { EnableWindow(HWND(raw as *mut c_void), false) };
        BUSY.store(false, Ordering::Release);
    });
}

pub fn hide_native_taskbar() {
    // Ensure Windows never draws floating minimized window stubs in the bottom-left corner
    // while the native taskbar is hidden (both full-shell and side-by-side Explorer modes).
    super::core_c3b::arrange_hide_minimized();
    let tray = tray_wnd();
    if tray.0.is_null() {
        return;
    }
    disable_async(tray);
    show_tray_windows(false);
    for s in find_top_windows("Shell_SecondaryTrayWnd") {
        disable_async(s);
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(tray, Some(&mut pid as *mut u32)) };
    if pid != TRAY_PID.get() {
        // Immediately re-hide if Explorer re-shows the tray window while AetherRS shell is active.
        let old = TRAY_HK_SHOW.get();
        if !old.0.is_null() {
            let _ = unsafe { UnhookWinEvent(old) };
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(win_event_proc),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        TRAY_HK_SHOW.set(hook);
        TRAY_PID.set(pid);
    }
}

/// Gives the Windows taskbar back when AetherRS ends normally.
pub fn restore_native_taskbar() {
    let hook = TRAY_HK_SHOW.get();
    if !hook.0.is_null() {
        let _ = unsafe { UnhookWinEvent(hook) };
        TRAY_HK_SHOW.set(HWINEVENTHOOK(std::ptr::null_mut()));
        TRAY_PID.set(0);
    }
    let tray = tray_wnd();
    if !tray.0.is_null() {
        let _ = unsafe { EnableWindow(tray, true) };
    }
    for s in find_top_windows("Shell_SecondaryTrayWnd") {
        let _ = unsafe { EnableWindow(s, true) };
    }
    show_tray_windows(true);
    give_auto_hide_back(tray);
    super::core_c3b::restore_minimized_metrics();
}

/// Explorer's own setting for hiding its taskbar, as it was before AetherRS changed it.
pub fn give_auto_hide_back(tray: HWND) {
    let orig = ORIG_AUTO_HIDE.get();
    if orig < 0 {
        return;
    }
    // The original value is only deleted once the taskbar has it. Without a taskbar (Explorer isn't running yet) it
    // stays, for the next restore.
    if tray.0.is_null() {
        return;
    }
    let mut ab = new_appbar(tray);
    let flag: u32 = if orig != 0 { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP };
    ab.lParam = LPARAM(flag as isize);
    explorer_appbar_msg(ABM_SETSTATE, &mut ab);
    ORIG_AUTO_HIDE.set(-1);
    let _ = ini_delete("state", "OrigAutoHide");
}

pub fn reserve_h() -> i32 {
    super::barhide::space(super::core_c2::main_reserved())[0]
}

/// Returns `true` when `frame` covers (virtually) the entire `mon`.
pub fn is_fullscreen_rect(frame: RECT, mon: RECT) -> bool {
    mon.right > mon.left
        && mon.bottom > mon.top
        && frame.left <= mon.left + 2
        && frame.top <= mon.top + 2
        && frame.right >= mon.right - 2
        && frame.bottom >= mon.bottom - 2
}

/// Returns `true` when a window covering `mon` is a genuine fullscreen app (game, F11 browser,
/// borderless video) rather than a normal framed maximized window (`WS_CAPTION | WS_THICKFRAME`)
/// that expanded to the full monitor while the taskbar was set to auto-hide.
pub fn is_fullscreen_window(style: u32, zoomed: bool, frame: RECT, mon: RECT) -> bool {
    if !is_fullscreen_rect(frame, mon) {
        return false;
    }
    let framed = (style & WS_CAPTION.0) == WS_CAPTION.0 && (style & WS_THICKFRAME.0) != 0;
    !(zoomed && framed)
}

/// Compute the target window rect for a maximized window on `mon` when its work area changes to `new`.
/// Uses the window's actual invisible DWM resize borders so even windows previously maximized under
/// auto-hide (`frame == mon` or `mon - 2px`) or stuck from an earlier layout refit pixel-accurately
/// to `new`. Returns `None` if `fullscreen` is true or the window already fits `new`.
pub fn refit_maximized_rect(rc: RECT, frame: RECT, old: RECT, new: RECT, mon: RECT, fullscreen: bool) -> Option<RECT> {
    if fullscreen || new.right <= new.left || new.bottom <= new.top {
        return None;
    }
    const TOL: i32 = 2;
    let misaligned = old != new
        || (frame.left - new.left).abs() > TOL
        || (frame.top - new.top).abs() > TOL
        || (frame.right - new.right).abs() > TOL
        || (frame.bottom - new.bottom).abs() > TOL
        || (new.bottom < mon.bottom && frame.bottom > new.bottom + TOL)
        || (new.top > mon.top && frame.top < new.top - TOL)
        || (new.left > mon.left && frame.left < new.left - TOL)
        || (new.right < mon.right && frame.right > new.right + TOL);
    if !misaligned {
        return None;
    }
    // Derive invisible resize borders from DWM visible frame (fallback to `old - rc` when DWM unavailable).
    let (bl, bt, br, bb) = if frame != rc {
        (
            (frame.left - rc.left).clamp(0, 16),
            (frame.top - rc.top).clamp(0, 16),
            (rc.right - frame.right).clamp(0, 16),
            (rc.bottom - frame.bottom).clamp(0, 16),
        )
    } else if old.right > old.left && old.bottom > old.top {
        (
            (old.left - rc.left).clamp(0, 16),
            (old.top - rc.top).clamp(0, 16),
            (rc.right - old.right).clamp(0, 16),
            (rc.bottom - old.bottom).clamp(0, 16),
        )
    } else {
        (0, 0, 0, 0)
    };
    let out = RECT {
        left: new.left - bl,
        top: new.top - bt,
        right: new.right + br,
        bottom: new.bottom + bb,
    };
    (out != rc).then_some(out)
}

/// Compute the target visible frame for a restored window on `mon` after work area changes from `old` to `new`.
/// - Fullscreen windows are never touched.
/// - Windows inside `old` keep snapped edges/midlines flush with `new` and stay inside `new`.
/// - When `force_clamp` is true (or `old != new`), non-fullscreen windows whose center is on `mon` and whose
///   frame overlaps the newly reserved bar strip (`mon` minus `new`) are cleanly nudged off the bar without
///   disturbing edges that have no bar.
pub fn refit_restored_frame(f: RECT, old: RECT, new: RECT, mon: RECT, force_clamp: bool) -> Option<RECT> {
    const TOL: i32 = 4;
    if new.right <= new.left || new.bottom <= new.top || is_fullscreen_rect(f, mon) {
        return None;
    }
    let old_ok = old.right > old.left && old.bottom > old.top;
    let inside_old = old_ok
        && f.left >= old.left - TOL
        && f.top >= old.top - TOL
        && f.right <= old.right + TOL
        && f.bottom <= old.bottom + TOL;
    if inside_old && old != new {
        let near = |a: i32, b: i32| (a - b).abs() <= TOL;
        let map = |v: i32, o0: i32, o1: i32, n0: i32, n1: i32| -> i32 {
            if near(v, o0) {
                n0
            } else if near(v, o1) {
                n1
            } else if near(v, (o0 + o1) / 2) {
                (n0 + n1) / 2
            } else {
                v
            }
        };
        let mut nf = RECT {
            left: map(f.left, old.left, old.right, new.left, new.right),
            top: map(f.top, old.top, old.bottom, new.top, new.bottom),
            right: map(f.right, old.left, old.right, new.left, new.right),
            bottom: map(f.bottom, old.top, old.bottom, new.top, new.bottom),
        };
        if nf.right - nf.left < 80 || nf.bottom - nf.top < 60 {
            return None;
        }
        let w = (nf.right - nf.left).min(new.right - new.left);
        let h = (nf.bottom - nf.top).min(new.bottom - new.top);
        let left = nf.left.clamp(new.left, (new.right - w).max(new.left));
        let top = nf.top.clamp(new.top, (new.bottom - h).max(new.top));
        nf = RECT { left, top, right: left + w, bottom: top + h };
        return (nf != f).then_some(nf);
    }
    if !force_clamp && old == new {
        return None;
    }
    // Check whether this window actually overlaps any edge where `new` reserves space for a taskbar/dock.
    let cx = (f.left + f.right) / 2;
    let cy = (f.top + f.bottom) / 2;
    if cx < mon.left || cx > mon.right || cy < mon.top || cy > mon.bottom {
        return None;
    }
    let mut w = f.right - f.left;
    let mut h = f.bottom - f.top;
    if w < 80 || h < 60 {
        return None;
    }
    let mut left = f.left;
    let mut top = f.top;
    let max_w = new.right - new.left;
    let max_h = new.bottom - new.top;
    let mut touched = false;
    if new.bottom < mon.bottom && f.bottom > new.bottom {
        if h > max_h {
            h = max_h;
        }
        top = (new.bottom - h).max(new.top);
        touched = true;
    }
    if new.top > mon.top && top < new.top {
        if h > max_h {
            h = max_h;
        }
        top = new.top;
        touched = true;
    }
    if new.right < mon.right && left + w > new.right {
        if w > max_w {
            w = max_w;
        }
        left = (new.right - w).max(new.left);
        touched = true;
    }
    if new.left > mon.left && left < new.left {
        if w > max_w {
            w = max_w;
        }
        left = new.left;
        touched = true;
    }
    if !touched {
        return None;
    }
    let nf = RECT { left, top, right: left + w, bottom: top + h };
    (nf != f).then_some(nf)
}

/// Snapshot of maximized and restored app windows on one specific monitor before a work-area update.
pub(crate) struct MonitorWindows {
    mon: RECT,
    zoomed: Vec<ZoomRefit>,
    flow: Vec<FlowFit>,
}

/// A maximized window on a monitor with its rectangle, visible frame, and Win32 style from before the work area changed.
struct ZoomRefit {
    h: HWND,
    rc: RECT,
    frame: RECT,
    style: u32,
}

/// Context passed to `EnumWindows` when snapshotting a specific monitor.
struct MonEnumCtx {
    hmon: HMONITOR,
    zoomed: Vec<ZoomRefit>,
    flow: Vec<FlowFit>,
}

/// Returns `true` when `h` is visible, uncloaked, not minimized, not ours, and lives on `hmon`.
unsafe fn window_on_monitor(h: HWND, hmon: HMONITOR) -> bool {
    if h.0.is_null() || is_our_window(h) || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return false;
    }
    let mut cloaked: u32 = 0;
    let cl = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
        h,
        windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    if cl.is_ok() && cloaked != 0 {
        return false;
    }
    MonitorFromWindow(h, MONITOR_DEFAULTTONULL) == hmon
}

/// Collects both maximized and restored app windows on a single monitor (`MonEnumCtx`).
unsafe extern "system" fn mon_windows_enum(h: HWND, lp: LPARAM) -> BOOL {
    let ctx = &mut *(lp.0 as *mut MonEnumCtx);
    if !window_on_monitor(h, ctx.hmon) {
        return BOOL(1);
    }
    let mut rc = RECT::default();
    if GetWindowRect(h, &mut rc).is_err() {
        return BOOL(1);
    }
    let frame = visible_frame(h, rc);
    let style = GetWindowLongW(h, GWL_STYLE) as u32;
    if IsZoomed(h).as_bool() {
        ctx.zoomed.push(ZoomRefit { h, rc, frame, style });
        return BOOL(1);
    }
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    // Include standard framed windows AND modern custom-titlebar apps (WS_THICKFRAME / WS_MINIMIZEBOX / WS_MAXIMIZEBOX).
    let app_like = style & WS_CAPTION.0 == WS_CAPTION.0
        || style & WS_THICKFRAME.0 != 0
        || (style & (WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) != 0);
    if style & WS_CHILD.0 != 0 || ex & WS_EX_TOOLWINDOW.0 != 0 || !app_like {
        return BOOL(1);
    }
    ctx.flow.push(FlowFit { h, rc, frame });
    BOOL(1)
}

/// Snapshot all visible maximized and restored app windows on monitor `mon`.
pub(crate) fn snapshot_monitor_windows(mon: RECT) -> MonitorWindows {
    let center = POINT { x: (mon.left + mon.right) / 2, y: (mon.top + mon.bottom) / 2 };
    let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut ctx = MonEnumCtx { hmon, zoomed: Vec::new(), flow: Vec::new() };
    let _ = unsafe { EnumWindows(Some(mon_windows_enum), LPARAM(&mut ctx as *mut MonEnumCtx as isize)) };
    MonitorWindows { mon, zoomed: ctx.zoomed, flow: ctx.flow }
}

/// Apply work-area refit for both maximized and restored windows on `snap.mon` after the work area moved
/// from `old` to `new`. Fullscreen windows are left untouched.
pub(crate) fn apply_monitor_windows(snap: &MonitorWindows, old: RECT, new: RECT, force_clamp: bool) {
    let center = POINT { x: (snap.mon.left + snap.mon.right) / 2, y: (snap.mon.top + snap.mon.bottom) / 2 };
    let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    for z in &snap.zoomed {
        if !unsafe { window_on_monitor(z.h, hmon) && IsZoomed(z.h).as_bool() } {
            continue;
        }
        let fs = is_fullscreen_window(z.style, true, z.frame, snap.mon);
        if let Some(out) = refit_maximized_rect(z.rc, z.frame, old, new, snap.mon, fs) {
            let hung = unsafe { windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(z.h) }.as_bool();
            let flags = if hung {
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS
            } else {
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED
            };
            let _ = unsafe {
                SetWindowPos(
                    z.h,
                    None,
                    out.left,
                    out.top,
                    out.right - out.left,
                    out.bottom - out.top,
                    flags,
                )
            };
            // WinUI 3 / UWP apps (e.g. Windows 11 Notepad) can reject SetWindowPos while maximized
            // and keep covering the reserved top/bottom bar until re-maximized against the new work area.
            if !hung {
                let mut after = RECT::default();
                if unsafe { GetWindowRect(z.h, &mut after) }.is_ok() {
                    let af = visible_frame(z.h, after);
                    let still_covers_bar = (new.top > snap.mon.top && af.top < new.top - 4)
                        || (new.bottom < snap.mon.bottom && af.bottom > new.bottom + 4)
                        || (new.left > snap.mon.left && af.left < new.left - 4)
                        || (new.right < snap.mon.right && af.right > new.right + 4);
                    if still_covers_bar {
                        let prev_fg = unsafe { GetForegroundWindow() };
                        let _ = unsafe { ShowWindow(z.h, SW_SHOWNOACTIVATE) };
                        let _ = unsafe { ShowWindow(z.h, SW_SHOWMAXIMIZED) };
                        if !prev_fg.0.is_null() && prev_fg != z.h && unsafe { IsWindow(Some(prev_fg)) }.as_bool() {
                            let _ = unsafe { SetForegroundWindow(prev_fg) };
                        }
                    }
                }
            }
        }
    }
    for z in &snap.flow {
        let mut cur = RECT::default();
        // Moved or resized since it was recorded: the user's placement wins.
        if unsafe { GetWindowRect(z.h, &mut cur) }.is_err() || cur != z.rc || unsafe { IsZoomed(z.h) }.as_bool() {
            continue;
        }
        let Some(nf) = refit_restored_frame(z.frame, old, new, snap.mon, force_clamp) else {
            continue;
        };
        // Window rect = new visible frame plus the same invisible borders.
        let l = nf.left - (z.frame.left - z.rc.left);
        let t = nf.top - (z.frame.top - z.rc.top);
        let r = nf.right + (z.rc.right - z.frame.right);
        let b = nf.bottom + (z.rc.bottom - z.frame.bottom);
        let _ = unsafe {
            SetWindowPos(
                z.h,
                None,
                l,
                t,
                r - l,
                b - t,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
            )
        };
    }
}

/// A restored (not maximized) app window on a monitor, recorded before the work area changes:
/// window rect and visible frame (the window rect also holds the invisible resize borders).
struct FlowFit {
    h: HWND,
    rc: RECT,
    frame: RECT,
}

/// Visible frame of `h` (DWM extended frame bounds), or `rc` when DWM cannot tell.
fn visible_frame(h: HWND, rc: RECT) -> RECT {
    let mut f = RECT::default();
    // SAFETY: f lives for the call and the size matches.
    let ok = unsafe {
        windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            h,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut f as *mut RECT as *mut std::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if ok && f.right > f.left && f.bottom > f.top {
        f
    } else {
        rc
    }
}

/// The last AppBar rectangle that was sent (SETPOS with the same one is skipped, so that ABN_POSCHANGED doesn't go on
/// forever).
static AB_LAST_RC: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// The last `uEdge` registered for `AB_MAIN_WND`. Changing edges (e.g. `ABE_BOTTOM` -> `ABE_TOP` when
/// switching to Side-by-Side Split) re-registers via `ABM_REMOVE` + `ABM_NEW` so Explorer always updates
/// the work area for the new edge cleanly.
static AB_LAST_EDGE: SyncCell<Cell<u32>> = SyncCell::new(Cell::new(u32::MAX));
/// Reentrancy guard: `SHAppBarMessage(ABM_SETPOS)` synchronously dispatches `ABN_POSCHANGED`.
static AB_IN_SETPOS: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Dedicated visible-but-transparent (alpha=0, click-through) AppBar proxy windows so Windows 11's
/// `explorer.exe` AppBar manager always sees `IsWindowVisible(h) == TRUE` and matching `GetWindowRect(h)`
/// for BOTH primary (top/bottom/left/right) and secondary (bottom dock in Split mode) AppBars.
static AB_MAIN_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static AB_EXTRA_WND: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));
static AB_EXTRA_REG: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static AB_EXTRA_LAST_RC: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// Work area recorded right before the last forced AppBar change, so `refit_after_appbar()` compares
/// against the real previous work area instead of `tmon.monitor` (which otherwise remapped centered
/// restored windows unexpectedly on theme switches).
static AB_PENDING_OLD_WORK: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
/// (start of the time window, number of changes, pause until): guards against a loop over the work area.
static WA_GUARD: SyncCell<Cell<(u64, u32, u64)>> = SyncCell::new(Cell::new((0, 0, 0)));

unsafe extern "system" fn appbar_proxy_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_APPBAR {
        let msg = MSG.get();
        if !msg.0.is_null() {
            let _ = PostMessageW(Some(msg), WM_APPBAR, wp, lp);
        }
        return LRESULT(0);
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Send `SHAppBarMessage` directly to Windows Explorer's `Shell_TrayWnd`, temporarily lowering
/// AetherRS's topmost `TRAY_HOST` (`Shell_TrayWnd`) below Explorer so `shell32.dll` resolves
/// Explorer's real HWND & PID for `SHAllocShared` instead of routing back into our own `tray_host_proc`.
fn explorer_appbar_msg(msg: u32, ab: &mut APPBARDATA) -> usize {
    let host = TRAY_HOST.get();
    let lowered = !host.0.is_null() && !tray_wnd().0.is_null();
    if lowered {
        let _ = unsafe {
            SetWindowPos(
                host,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }
    let res = unsafe { SHAppBarMessage(msg, ab) };
    if lowered {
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
    }
    res
}

fn app_bar_proxy_create() -> HWND {
    use std::sync::Once;
    use windows::Win32::UI::WindowsAndMessaging::{RegisterClassExW, WNDCLASSEXW};
    static REG: Once = Once::new();
    REG.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(appbar_proxy_proc),
            hInstance: HI.get(),
            lpszClassName: w!("AetherRSAppBarProxy"),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassExW(&wc);
        }
    });
    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("AetherRSAppBarProxy"),
            PCWSTR::null(),
            WS_POPUP,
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
    .unwrap_or_default()
}

fn app_bar_main_ensure() -> HWND {
    let cur = AB_MAIN_WND.get();
    if !cur.0.is_null() && unsafe { IsWindow(Some(cur)) }.as_bool() {
        return cur;
    }
    let h = app_bar_proxy_create();
    AB_MAIN_WND.set(h);
    h
}

/// Re-register `AB_MAIN_WND` with Explorer whenever its AppBar edge changes so Windows 11 never leaves
/// stale edge state (e.g. `top=0` after switching from bottom Dock to Split Top+Dock).
fn app_bar_ensure_edge(edge: u32) {
    let h = app_bar_main_ensure();
    if h.0.is_null() {
        return;
    }
    let prev = AB_LAST_EDGE.get();
    if AB_REG.get() && prev != u32::MAX && prev != edge {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        explorer_appbar_msg(ABM_REMOVE, &mut ab);
        ab.uCallbackMessage = WM_APPBAR;
        let ok = explorer_appbar_msg(ABM_NEW, &mut ab) != 0;
        AB_REG.set(ok);
        AB_LAST_RC.set(RECT::default());
        crate::log::log(&format!("AppBar: edge switch {} -> {} ABM_NEW ok={}", prev, edge, ok));
    }
    if AB_REG.get() {
        AB_LAST_EDGE.set(edge);
    }
}

fn app_bar_extra_ensure() -> HWND {
    let cur = AB_EXTRA_WND.get();
    if !cur.0.is_null() && unsafe { IsWindow(Some(cur)) }.as_bool() {
        return cur;
    }
    let h = app_bar_proxy_create();
    AB_EXTRA_WND.set(h);
    h
}

fn app_bar_extra_remove() {
    let h = AB_EXTRA_WND.get();
    if AB_EXTRA_REG.get() && !h.0.is_null() {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        explorer_appbar_msg(ABM_REMOVE, &mut ab);
    }
    AB_EXTRA_REG.set(false);
    AB_EXTRA_LAST_RC.set(RECT::default());
}

fn app_bar_extra_set_bottom(mon: RECT, reserve: i32, force: bool) -> bool {
    if reserve <= 0 {
        let was = AB_EXTRA_REG.get();
        app_bar_extra_remove();
        return was;
    }
    let h = app_bar_extra_ensure();
    if h.0.is_null() {
        return false;
    }
    if !AB_EXTRA_REG.get() {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        if explorer_appbar_msg(ABM_NEW, &mut ab) == 0 {
            return false;
        }
        AB_EXTRA_REG.set(true);
        AB_EXTRA_LAST_RC.set(RECT::default());
    }
    if force {
        AB_EXTRA_LAST_RC.set(RECT::default());
    }
    let sh = mon.bottom;
    let mut ab = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uEdge: ABE_BOTTOM,
        rc: RECT { left: mon.left, top: sh - reserve, right: mon.right, bottom: sh },
        ..Default::default()
    };
    explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
    let (want_top, want_bottom) = crate::ui_logic::w12_appbar_bottom_span(sh, ab.rc.bottom, reserve);
    let want = RECT { left: mon.left, top: want_top, right: mon.right, bottom: want_bottom };
    if !unsafe { EqualRect(&AB_EXTRA_LAST_RC.get(), &want) }.as_bool() {
        ab.rc = want;
        explorer_appbar_msg(ABM_SETPOS, &mut ab);
        AB_EXTRA_LAST_RC.set(want);
        crate::log::log(&format!(
            "AppBar extra: SETPOS bottom top={} bottom={} (result {}..{})",
            want.top, want.bottom, ab.rc.top, ab.rc.bottom
        ));
        return true;
    }
    false
}

/// Shell mode: there is no Explorer to manage app bars, so the work area of the main screen is set directly. No
/// broadcast without a change: WM_SETTINGCHANGE causes a new layout.
pub(crate) fn shell_work_area(reserve: bool) {
    shell_work_area_ex(reserve, false);
}

/// Like `shell_work_area`, but when `force == true` (theme switch, settings reload, DPI/display change):
/// resets `WA_GUARD` so intentional AetherRS changes are never blocked for 10 s, and still clamps any
/// non-fullscreen window overlapping the reserved bar region even if `cur == r`.
pub(crate) fn shell_work_area_ex(reserve: bool, force: bool) {
    if force {
        WA_GUARD.set((0, 0, 0));
    }
    super::mirror::work_areas_ex(reserve, force);
    let mon = super::monitors::target_monitor().monitor;
    let mut r = mon;
    if reserve {
        let [bottom, top, left, right] = super::barhide::space(super::core_c2::all_reserved());
        r.top += top;
        r.bottom -= bottom;
        r.left += left;
        r.right -= right;
    }
    let mut cur = RECT::default();
    let got = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut cur as *mut RECT as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    if got && unsafe { EqualRect(&cur, &r) }.as_bool() {
        if force && reserve {
            let snap = snapshot_monitor_windows(mon);
            apply_monitor_windows(&snap, cur, r, true);
        }
        return;
    }
    // Loop guard (only for non-forced external bounce-backs): when something else keeps fighting the work area,
    // stop insisting for 10 s. Intentional theme/settings/DPI changes pass `force = true` and bypass this.
    if !force {
        let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let (t0, n, until) = WA_GUARD.get();
        if now < until {
            return;
        }
        let (t0, n) = if now.saturating_sub(t0) > 3000 { (now, 0u32) } else { (t0, n) };
        if n >= 4 {
            WA_GUARD.set((now, 0, now + 10_000));
            crate::log::log("work area: changed by another program again and again, AetherRS leaves it alone for 10 s");
            return;
        }
        WA_GUARD.set((t0, n + 1, 0));
    }
    // Snapshot windows BEFORE the work area changes so we preserve original rects and invisible borders.
    let snap = got.then(|| snapshot_monitor_windows(mon));
    let set_ok = unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut std::ffi::c_void),
            SPIF_SENDCHANGE,
        )
    }
    .is_ok();
    if let (Some(snap), true) = (snap, set_ok) {
        apply_monitor_windows(&snap, cur, r, force || reserve);
    }
}

/// Sets the app bar's position (honoring external loop-guard).
pub(crate) fn app_bar_set_pos() {
    app_bar_set_pos_ex(false);
}

/// Sets the app bar's position on an intentional theme/settings/mode/DPI/display change (bypasses loop-guard
/// and refits windows cleanly in both Shell mode and Side-by-Side mode).
pub(crate) fn app_bar_set_pos_force() {
    app_bar_set_pos_ex(true);
}

fn app_bar_set_pos_ex(force: bool) {
    if SHELL_MODE.get() && !super::uwp_host::uwp_host_explorer_up() {
        shell_work_area_ex(true, force);
        return;
    }
    if !AB_REG.get() {
        // Without a registered AppBar the dock is still shown; the work area is reserved through SPI, so that
        // maximized windows don't cover it.
        shell_work_area_ex(true, force);
        return;
    }
    // While Explorer runs, the work area is ONLY set through the AppBar (Explorer overwrites SPI_SETWORKAREA).
    // Guard against synchronous ABN_POSCHANGED reentrancy while updating primary + secondary AppBars.
    if AB_IN_SETPOS.get() {
        return;
    }
    AB_IN_SETPOS.set(true);
    struct InSetPosGuard;
    impl Drop for InSetPosGuard {
        fn drop(&mut self) {
            AB_IN_SETPOS.set(false);
        }
    }
    let _in_setpos = InSetPosGuard;

    // Snapshot windows before ABM_SETPOS so theme/bar changes also refit restored & custom-titlebar windows cleanly.
    let tmon = super::monitors::target_monitor();
    let mon = tmon.monitor;
    let old_work = tmon.work;
    let snap = force.then(|| snapshot_monitor_windows(mon));
    if force {
        AB_LAST_RC.set(RECT::default());
    }
    let main_ab = app_bar_main_ensure();
    if main_ab.0.is_null() {
        shell_work_area_ex(true, force);
        return;
    }
    let [bottom_res, over, left, right] = super::barhide::space(super::core_c2::main_reserved());
    let mut updated = false;
    if left + right > 0 {
        if AB_EXTRA_REG.get() {
            app_bar_extra_remove();
            updated = true;
        }
        let edge = if left > 0 {
            windows::Win32::UI::Shell::ABE_LEFT
        } else {
            windows::Win32::UI::Shell::ABE_RIGHT
        };
        app_bar_ensure_edge(edge);
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main_ab,
            uEdge: edge,
            rc: RECT {
                left: if left > 0 { mon.left } else { mon.right - right },
                top: mon.top,
                right: if left > 0 { mon.left + left } else { mon.right },
                bottom: mon.bottom,
            },
            ..Default::default()
        };
        explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
        if left > 0 {
            ab.rc.right = ab.rc.left + left;
        } else {
            ab.rc.left = ab.rc.right - right;
        }
        let rc = ab.rc;
        if rc != AB_LAST_RC.get() {
            explorer_appbar_msg(ABM_SETPOS, &mut ab);
            AB_LAST_RC.set(rc);
            updated = true;
        }
    } else if super::core_c2::bar_on_top() {
        // Reserve the top bar on `AB_MAIN_WND`; when "Top bar and dock" (`MODE_SPLIT`) is active, also
        // reserve the bottom dock via `AB_EXTRA_WND` so BOTH edges stay clear of windows.
        let top_edge = windows::Win32::UI::Shell::ABE_TOP;
        app_bar_ensure_edge(top_edge);
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main_ab,
            uEdge: top_edge,
            rc: RECT { left: mon.left, top: mon.top, right: mon.right, bottom: mon.top + over },
            ..Default::default()
        };
        explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
        ab.rc.bottom = ab.rc.top + over;
        let rc = ab.rc;
        if !unsafe { EqualRect(&AB_LAST_RC.get(), &rc) }.as_bool() {
            explorer_appbar_msg(ABM_SETPOS, &mut ab);
            AB_LAST_RC.set(rc);
            updated = true;
            crate::log::log(&format!(
                "AppBar: SETPOS top={} bottom={} (result {}..{})",
                rc.top, rc.bottom, ab.rc.top, ab.rc.bottom
            ));
        }
        if bottom_res > 0 {
            if app_bar_extra_set_bottom(mon, bottom_res, force) {
                updated = true;
            }
        } else if AB_EXTRA_REG.get() {
            app_bar_extra_remove();
            updated = true;
        }
    } else {
        if AB_EXTRA_REG.get() {
            app_bar_extra_remove();
            updated = true;
        }
        app_bar_ensure_edge(ABE_BOTTOM);
        let sh = mon.bottom;
        let reserve = reserve_h();
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: main_ab,
            uEdge: ABE_BOTTOM,
            rc: RECT { left: mon.left, top: sh - reserve, right: mon.right, bottom: sh },
            ..Default::default()
        };
        explorer_appbar_msg(ABM_QUERYPOS, &mut ab);
        let shift = (sh - ab.rc.bottom).max(0);
        let (want_top, want_bottom) = crate::ui_logic::w12_appbar_bottom_span(sh, ab.rc.bottom, reserve);
        let want = RECT { left: mon.left, top: want_top, right: mon.right, bottom: want_bottom };
        let last = AB_LAST_RC.get();
        if !unsafe { EqualRect(&last, &want) }.as_bool() {
            ab.rc = want;
            explorer_appbar_msg(ABM_SETPOS, &mut ab);
            AB_LAST_RC.set(want);
            updated = true;
            crate::log::log(&format!(
                "AppBar: SETPOS top={} bottom={} (Explorer shift={} px, result top={})",
                want.top, want.bottom, shift, ab.rc.top
            ));
        }
    }
    if updated {
        let w = super::monitors::target_monitor().work;
        crate::log::log(&format!("AppBar: work=[{}..{}] mon=[{}..{}]", w.top, w.bottom, mon.top, mon.bottom));
    }
    if let Some(snap) = snap {
        let new_work = super::monitors::target_monitor().work;
        if updated || new_work != old_work {
            apply_monitor_windows(&snap, old_work, new_work, true);
            AB_PENDING_OLD_WORK.set(old_work);
            // Explorer commits AppBar work-area changes asynchronously on its own thread; schedule a
            // fallback refit pass only when the bar geometry/work area actually changed.
            let msg = MSG.get();
            if !msg.0.is_null() {
                unsafe { SetTimer(Some(msg), super::state::T_WA_REFIT as usize, 450, None) };
            }
        } else {
            // Color/glass-only theme switch where work area did not move: only clamp windows that
            // genuinely overlap the reserved bar strip, never disturb unrelated restored windows.
            apply_monitor_windows(&snap, old_work, new_work, true);
        }
    }
    super::mirror::work_areas_ex(true, force);
}

/// Follow-up work-area window refit for Side-by-Side AppBar transitions (fired once by `T_WA_REFIT`).
pub fn refit_after_appbar() {
    let msg = MSG.get();
    if !msg.0.is_null() {
        let _ = unsafe { KillTimer(Some(msg), super::state::T_WA_REFIT as usize) };
    }
    if QUITTING.get() {
        return;
    }
    let tmon = super::monitors::target_monitor();
    let prev_work = AB_PENDING_OLD_WORK.replace(RECT::default());
    let old_work = if prev_work.right > prev_work.left && prev_work.bottom > prev_work.top {
        prev_work
    } else {
        tmon.work
    };
    let snap = snapshot_monitor_windows(tmon.monitor);
    apply_monitor_windows(&snap, old_work, tmon.work, true);
    super::mirror::work_areas_ex(true, true);
}

#[cfg(test)]
mod theme_switch_refit_tests {
    use super::{refit_maximized_rect, refit_restored_frame};
    use windows::Win32::Foundation::RECT;

    #[test]
    fn repeated_theme_switches_preserve_restored_window_position() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let dock_work = RECT { left: 0, top: 0, right: 1920, bottom: 1004 };
        let split_work = RECT { left: 0, top: 48, right: 1920, bottom: 1004 };
        let classic_work = RECT { left: 0, top: 0, right: 1920, bottom: 1024 };
        // Centered restored window whose top/bottom do NOT touch any bar edge (and near monitor midline).
        let win = RECT { left: 460, top: 180, right: 1460, bottom: 860 };

        // Color-only theme switch (same work area) must never move the window.
        assert_eq!(refit_restored_frame(win, dock_work, dock_work, mon, true), None);
        // Repeated switches Dock -> Split -> Classic -> Dock must never move a non-overlapping window.
        assert_eq!(refit_restored_frame(win, dock_work, split_work, mon, true), None);
        assert_eq!(refit_restored_frame(win, split_work, classic_work, mon, true), None);
        assert_eq!(refit_restored_frame(win, classic_work, dock_work, mon, true), None);
    }

    #[test]
    fn repeated_theme_switches_refit_maximized_window_cleanly() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let dock_work = RECT { left: 0, top: 0, right: 1920, bottom: 1004 };
        let split_work = RECT { left: 0, top: 48, right: 1920, bottom: 1004 };
        let rc = RECT { left: -8, top: -8, right: 1928, bottom: 1012 };
        let frame = dock_work;

        let to_split = refit_maximized_rect(rc, frame, dock_work, split_work, mon, false).unwrap();
        assert_eq!(to_split, RECT { left: -8, top: 40, right: 1928, bottom: 1012 });
        let back_dock = refit_maximized_rect(to_split, split_work, split_work, dock_work, mon, false).unwrap();
        assert_eq!(back_dock, rc);
    }
}

/// The UWP host's hidden Explorer has left: the AppBar registration with it is gone, and shell mode
/// reserves the work area itself again.
pub fn app_bar_after_explorer() {
    app_bar_extra_remove();
    AB_REG.set(false);
    AB_LAST_RC.set(RECT::default());
    AB_LAST_EDGE.set(u32::MAX);
    WA_GUARD.set((0, 0, 0));
    shell_work_area(true);
}

/// The UWP host's hidden Explorer is ready: register the AetherRS bar with it from scratch.
pub fn app_bar_register_new_explorer() {
    app_bar_extra_remove();
    AB_REG.set(false);
    AB_LAST_RC.set(RECT::default());
    AB_LAST_EDGE.set(u32::MAX);
    app_bar_register();
}

/// Explorer has gone for good: what was arranged with its taskbar is void.
pub fn forget_explorer_taskbar() {
    let hook = TRAY_HK_SHOW.get();
    if !hook.0.is_null() {
        // SAFETY: our own hook, removed once.
        let _ = unsafe { UnhookWinEvent(hook) };
        TRAY_HK_SHOW.set(HWINEVENTHOOK(std::ptr::null_mut()));
    }
    TRAY_PID.set(0);
    TRAY_WND.set(HWND(std::ptr::null_mut()));
    app_bar_extra_remove();
    AB_REG.set(false);
    AB_LAST_RC.set(RECT::default());
    AB_LAST_EDGE.set(u32::MAX);
}

/// Registers the app bar.
pub fn app_bar_register() {
    if SHELL_MODE.get() && !super::uwp_host::uwp_host_explorer_up() {
        shell_work_area(true);
        return;
    }
    if !AB_REG.get() {
        let h = app_bar_main_ensure();
        if h.0.is_null() {
            shell_work_area(true);
            return;
        }
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            uCallbackMessage: WM_APPBAR,
            ..Default::default()
        };
        let ok = explorer_appbar_msg(ABM_NEW, &mut ab) != 0;
        AB_REG.set(ok);
        AB_LAST_RC.set(RECT::default());
        AB_LAST_EDGE.set(u32::MAX);
        crate::log::log(&format!("AppBar: ABM_NEW ok={}", ok));
    }
    app_bar_set_pos();
}

/// Removes the app bar.
pub fn app_bar_remove() {
    if SHELL_MODE.get() && !super::uwp_host::uwp_host_explorer_up() {
        shell_work_area(false);
        return;
    }
    app_bar_extra_remove();
    let h = AB_MAIN_WND.get();
    if AB_REG.get() && !h.0.is_null() {
        let mut ab = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: h,
            ..Default::default()
        };
        explorer_appbar_msg(ABM_REMOVE, &mut ab);
        AB_REG.set(false);
        AB_LAST_RC.set(RECT::default());
        AB_LAST_EDGE.set(u32::MAX);
    }
    // The work area may have been reserved through SPI_SETWORKAREA (app_bar_set_pos); give it back at the end.
    shell_work_area(false);
}


