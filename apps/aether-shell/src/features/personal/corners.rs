//! Screen corners and edges: `[corners] tl|tr|bl|br|top|bottom|left|right=<action>`. A window of a few pixels notices the
//! mouse, so nothing has to watch it.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::core::{PCWSTR, w};
use aether_shell_core::personal_cfg::ACTIONS;
use aether_shell_rt::prefs::{NOTCH_ON, ini_int, ini_string};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::FULLSCREEN;
use aether_shell_rt::win::{HI, reg_class};
use crate::features::snap::tiling;
use super::{actions::run, dim::dim_hide};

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

pub(super) fn corners_start() {
    CORNER_DELAY_MS.set(ini_int("corners", "delay", 200).clamp(50, 1000) as u32);
    let px = ini_int("corners", "px", 2).clamp(1, 6);
    CORNER_ALLOW_FS.set(ini_int("corners", "fullscreen", 0) == 1);
    let all_mon = ini_int("corners", "all_monitors", 0) == 1;
    let acts: [String; 9] = std::array::from_fn(|i| {
        let a = ini_string("corners", CORNER_KEYS[i], "", 40).trim().to_string();
        if ACTIONS.iter().any(|x| x.0 == a) { a } else { String::new() }
    });
    let primary = crate::shell::monitors::target_monitor().monitor;
    let mut rects = vec![(primary, true)];
    if all_mon {
        for m in crate::shell::monitors::enumerate_monitors() {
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
    for &(h, _) in wnd.iter().filter(|&&(_, s)| s >= 4).chain(wnd.iter().filter(|&&(_, s)| s < 4)) {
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
    // Copied: ShowWindow runs the windows' own code before it returns.
    let corners: Vec<HWND> = CORNER_WND.borrow().iter().map(|c| c.0).collect();
    for h in corners {
        if !h.0.is_null() {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(h, if hide { SW_HIDE } else { SW_SHOWNOACTIVATE }) };
        }
    }
    if full {
        dim_hide();
    } else {
        tiling::tile_soon(); // windows may have come or gone meanwhile
    }
}

pub(super) fn stop() {
    let corners: Vec<HWND> = std::mem::take(&mut *CORNER_WND.borrow_mut()).into_iter().map(|(h, _)| h).collect();
    for h in corners {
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
