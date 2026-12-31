//! Rules for windows: a program always opens in the same place ("Always open like this" on the taskbar, `window-rules.txt`:
//! one line per program).

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use aether_shell_core::personal_cfg::{Place, Rule, part_of, rules_load, rules_save};
use aether_shell_rt::prelude::*;
use aether_shell_rt::win::MSG;
use super::tiling::{tile_soon, tiling_on};

static RULES: SyncCell<RefCell<Vec<Rule>>> = SyncCell::new(RefCell::new(Vec::new()));
/// Windows that got their rule, or wait for it. A window that is hidden and shown again keeps what the user did to it.
static SEEN: SyncCell<RefCell<std::collections::VecDeque<isize>>> = SyncCell::new(RefCell::new(std::collections::VecDeque::new()));
static WAITING: SyncCell<RefCell<Vec<(isize, Rule)>>> = SyncCell::new(RefCell::new(Vec::new()));
const T_RULES: usize = 0x5901;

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
        let all = crate::shell::monitors::enumerate_monitors();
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
        v.push(Rule { exe, place, screen: if all.len() > 1 { aether_core::screens::note(&all, at) as u32 } else { 0 }, on_top: top });
    }
    rules_save(&v);
    *RULES.borrow_mut() = v;
    !had
}

/// A window of a program appeared.
pub fn window_shown(h: HWND) {
    if RULES.borrow().is_empty() && !tiling_on() {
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
    let exe = unsafe { crate::shell::other_windows::window_exe_basename(h) }.unwrap_or_default();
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
    !RULES.borrow().is_empty() && unsafe { crate::shell::other_windows::window_exe_basename(h) }.is_some_and(|e| rule_of(&e).is_some())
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
    let all = crate::shell::monitors::enumerate_monitors();
    let mon = if r.screen > 0 {
        aether_core::screens::find(&all, r.screen as i32)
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
            Place::Part(p) if resizable => super::place::snap_to_frac(h, mon.work, p),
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

/// Read the rules again.
pub fn reload() {
    *RULES.borrow_mut() = rules_load();
}
