//! A tab that is dragged out becomes a window, and one dropped on another window moves there.

use std::ffi::c_void;
use std::ptr::null_mut;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOW, WINDOW_EX_STYLE, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
};

use crate::files::nav::tabs::{fm_activate_tab, fm_tab_empty, fm_tab_init};
use crate::files::state::{CLASS_FRAME, FM_MAX_WINDOWS, FmHit, FmTab, FmWin, WINS};
use crate::files::win::{fm_count, fm_hinstance, fm_with_win};
use crate::files::frames::open::{fm_release_slot, fm_win_new};
use crate::fm_logic::w12_tabs_add;
use crate::wide::{pcw, to_wide_z};

/// Find the topmost (Z-order) live File Explorer window in this single-process host whose tab bar
/// contains screen `(sx, sy)` with ~12 DIP magnetic hysteresis margin.
pub(crate) fn fm_find_other_tabbar_at(src: HWND, sx: i32, sy: i32) -> Option<HWND> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetTopWindow, GetWindow, GetWindowRect, IsIconic, IsWindowVisible, GW_HWNDNEXT,
    };
    let list: Vec<HWND> = WINS.borrow().iter().map(|(h, _)| *h).collect();
    if list.len() <= 1 {
        return None;
    }
    unsafe {
        let mut cur = GetTopWindow(None).ok();
        while let Some(h) = cur {
            if h != src && list.contains(&h) && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                let mut wr = RECT::default();
                if GetWindowRect(h, &mut wr).is_ok() {
                    let dpi = (GetDpiForWindow(h) as i32).max(96);
                    let hyst = (12 * dpi + 48) / 96;
                    let strip_h = (crate::files::state::FM_TABH_DIP * dpi + 48) / 96 + hyst;
                    if sx >= wr.left - hyst
                        && sx <= wr.right + hyst
                        && sy >= wr.top - hyst
                        && sy <= wr.top + strip_h
                    {
                        return Some(h);
                    }
                }
            }
            cur = GetWindow(h, GW_HWNDNEXT).ok().filter(|n| !n.0.is_null());
        }
    }
    None
}

/// Remove a live `FmTab` at `pos` from `w` WITHOUT destroying its `IExplorerBrowser` (for live tear-off / re-attach).
fn fm_take_live_tab(w: &mut FmWin, pos: usize) -> Option<(FmTab, bool)> {
    let n = w.tabs.n as usize;
    if pos >= n || n == 0 {
        return None;
    }
    crate::files::nav::tabs::on_close(w, pos as i32);
    let tab = std::mem::replace(&mut w.tab[pos], fm_tab_empty());
    for i in pos..n - 1 {
        w.tab[i] = std::mem::replace(&mut w.tab[i + 1], fm_tab_empty());
        w.tabs.id[i] = w.tabs.id[i + 1];
        w.tab_slide[i] = w.tab_slide[i + 1];
    }
    w.tab_slide[n - 1] = 0.0;
    w.tabs.n -= 1;
    let empty = w.tabs.n <= 0;
    if !empty {
        if w.tabs.active >= w.tabs.n {
            w.tabs.active = w.tabs.n - 1;
        }
        fm_activate_tab(w);
    }
    Some((tab, empty))
}

/// Phase 2 Live Tear-Off for File Explorer: creates a new window in the same process, reparents
/// the dragged tab's live `IExplorerBrowser` via `SetParent` (zero reload!), positions it right under
/// the cursor, transfers `SetCapture`, and immediately enters `Detached` live-follow drag.
pub(crate) fn fm_live_detach_tab(src: HWND, idx: i32, grab_x: i32, grab_y: i32, sx: i32, sy: i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetCapture;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SetForegroundWindow, SetWindowPos, SWP_FRAMECHANGED, SWP_NOZORDER,
    };
    if fm_count() >= FM_MAX_WINDOWS || idx < 0 {
        return;
    }
    let taken = fm_with_win(src, |w| {
        if w.tabs.n <= 1 || idx >= w.tabs.n {
            return None;
        }
        w.press = FmHit::default();
        w.dragging = false;
        w.drag_tab = -1;
        w.tab_drag = None;
        let mut wr = RECT::default();
        let _ = unsafe { GetWindowRect(src, &mut wr) };
        let sz = ((wr.right - wr.left).max(640), (wr.bottom - wr.top).max(480));
        fm_take_live_tab(w, idx as usize).map(|(tab, _)| (tab, sz))
    })
    .flatten();
    let Some((mut tab, (win_w, win_h))) = taken else { return };

    let rc = std::rc::Rc::new(std::cell::RefCell::new(*fm_win_new()));
    let raw_rc = std::rc::Rc::as_ptr(&rc) as *const c_void;
    WINS.borrow_mut().push((HWND(null_mut()), rc.clone()));
    let cls = to_wide_z(CLASS_FRAME);
    let title = to_wide_z("File Explorer");
    let inst = fm_hinstance();
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            pcw(&cls),
            pcw(&title),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            sx - grab_x - 8,
            (sy - grab_y).max(0),
            win_w,
            win_h,
            None,
            None,
            Some(inst),
            Some(raw_rc),
        )
    };
    let h = match created {
        Ok(h) if !h.0.is_null() => h,
        _ => {
            fm_release_slot(raw_rc);
            return;
        }
    };
    let dpi = (unsafe { GetDpiForWindow(h) } as i32).max(96);
    let x0 = (8 * dpi + 48) / 96;
    let win_grab_x = (x0 + grab_x).max(24);
    let win_grab_y = grab_y.clamp(8, (crate::files::state::FM_TABH_DIP * dpi + 48) / 96);
    let _ = unsafe {
        SetWindowPos(
            h,
            None,
            sx - win_grab_x,
            sy - win_grab_y,
            win_w,
            win_h,
            SWP_NOZORDER | SWP_FRAMECHANGED,
        )
    };
    {
        let mut w = rc.borrow_mut();
        let new_id = w12_tabs_add(&mut w.tabs, false);
        let reparented = crate::files::nav::tabs::fm_tab_reparent_to(&mut tab, h, new_id);
        w.tab[0] = tab;
        if !reparented {
            // Fallback if SetParent ever fails on an uninitialized tab.
            let _ = fm_tab_init(&mut w, 0);
        }
        w.tabs.active = 0;
        w.press = FmHit { kind: crate::files::state::FM_HIT_TAB, index: 0 };
        w.dragging = true;
        w.drag_tab = 0;
        w.tab_drag = Some(crate::files::state::FmTabDrag {
            phase: crate::files::state::FmTabDragPhase::Detached,
            grab_x,
            grab_y: win_grab_y,
            win_grab_x,
            cursor_x: win_grab_x,
            start_x: win_grab_x,
            start_y: win_grab_y,
            moved: true,
            guard_until: std::time::Instant::now() + std::time::Duration::from_millis(90),
        });
        fm_activate_tab(&mut w);
    }
    let side = rc.borrow().sidebar;
    crate::files::places::sidebar::settle(side, 200);
    let _ = unsafe { ShowWindow(h, SW_SHOW) };
    let _ = unsafe { SetForegroundWindow(h) };
    let _ = unsafe { SetCapture(h) };
}

/// Phase 3 Live Magnetic Re-Attach for File Explorer: reparents the dragged tab's live
/// `IExplorerBrowser` directly into `target` at the cursor slot via `SetParent` (zero reload!),
/// opens a smooth animated gap for neighbors, transfers `SetCapture` to `target`, continues Phase 1
/// Reorder while LMB is still held, and closes the temporary 1-tab source window.
pub(crate) fn fm_live_attach_tab(src: HWND, idx: i32, target: HWND, grab_x: i32, grab_y: i32, sx: i32, sy: i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetCapture;
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    if src == target || target.0.is_null() || idx < 0 {
        return;
    }
    // Ensure target has room for another tab before removing from source.
    let target_has_room = fm_with_win(target, |tw| (tw.tabs.n as usize) < crate::fm_logic::W12FM_MAXTABS)
        .unwrap_or(false);
    if !target_has_room {
        return;
    }
    let taken = fm_with_win(src, |w| {
        w.press = FmHit::default();
        w.dragging = false;
        w.drag_tab = -1;
        w.tab_drag = None;
        fm_take_live_tab(w, idx as usize)
    })
    .flatten();
    let Some((mut tab, src_empty)) = taken else { return };

    let mut pt = POINT { x: sx, y: sy };
    let _ = unsafe { ScreenToClient(target, &mut pt) };

    let attached = fm_with_win(target, |tw| {
        let g = crate::files::chrome::geo(tw);
        let old_n = tw.tabs.n as usize;
        let mut ins = old_n;
        for i in 0..old_n {
            let mid = g.x0 + i as i32 * g.tab_w + g.tab_w / 2;
            if pt.x < mid {
                ins = i;
                break;
            }
        }
        let new_id = w12_tabs_add(&mut tw.tabs, false);
        if new_id < 0 {
            return false;
        }
        let last = (tw.tabs.n - 1) as usize;
        // Shift slots right from `ins..last` to open space at `ins`.
        for i in (ins..last).rev() {
            tw.tab[i + 1] = std::mem::replace(&mut tw.tab[i], fm_tab_empty());
            tw.tabs.id[i + 1] = tw.tabs.id[i];
            tw.tab_slide[i + 1] = tw.tab_slide[i] - g.tab_w as f32;
        }
        tw.tabs.id[ins] = new_id;
        let _ = crate::files::nav::tabs::fm_tab_reparent_to(&mut tab, target, new_id);
        tw.tab[ins] = tab;
        tw.tab_slide[ins] = 0.0;
        tw.tabs.active = ins as i32;
        tw.press = FmHit { kind: crate::files::state::FM_HIT_TAB, index: ins as i32 };
        tw.dragging = true;
        tw.drag_tab = ins as i32;
        tw.tab_drag = Some(crate::files::state::FmTabDrag {
            phase: crate::files::state::FmTabDragPhase::Reorder,
            grab_x: grab_x.clamp(0, g.tab_w.max(1)),
            grab_y,
            win_grab_x: pt.x,
            cursor_x: pt.x,
            start_x: pt.x,
            start_y: pt.y,
            moved: true,
            guard_until: std::time::Instant::now() + std::time::Duration::from_millis(90),
        });
        crate::files::nav::tabs::fm_start_tab_anim(tw);
        fm_activate_tab(tw);
        true
    })
    .unwrap_or(false);

    if attached {
        let _ = unsafe { SetForegroundWindow(target) };
        let _ = unsafe { SetCapture(target) };
        if src_empty {
            let _ = unsafe { DestroyWindow(src) };
        }
    }
}
