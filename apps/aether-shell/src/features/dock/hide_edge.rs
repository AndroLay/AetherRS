//! The thin strips along the edge of the screen that bring a hidden taskbar back: the pointer or a dragged file on them.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};
use aether_shell_rt::bar::{MARGIN_B, Pill};
use aether_shell_rt::prefs::ALL_SCREENS;
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{FULLSCREEN, FULLSCREEN_START_PEEK};
use aether_shell_rt::win::{HI, reg_class, s};
use super::hide::{PX, is_split_mode, needs_line, ours_on_top, wake_slot};

/// Active edge-activation strip windows and which slot (`0` or `1`) each wakes.
static LINES: SyncCell<RefCell<Vec<(HWND, usize)>>> = SyncCell::new(RefCell::new(Vec::new()));

static LINES_AT: SyncCell<RefCell<Vec<(RECT, usize)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// True when the mouse pointer is over or immediately adjacent to `parts`, or on one of this slot's edge strips.
pub(super) fn mouse_near(parts: &[Pill], slot: usize) -> bool {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return false;
    }
    let gap = crate::features::bar_place::bar_margin().max(s(MARGIN_B as f32)) + s(4.0);
    let inside = |r: &RECT| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
    parts.iter().any(|p| {
        inside(&RECT { left: p.x - gap, top: p.y - gap, right: p.x + p.w + gap, bottom: p.y + p.ht + gap })
    }) || lines_wanted()
        .iter()
        .any(|(r, sl)| *sl == slot && inside(r))
        || ours_on_top(unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) })
}

/// Edge-activation strip rectangles `(rect, slot)` needed for currently hidden or coverable slots.
fn lines_wanted() -> Vec<(RECT, usize)> {
    if FULLSCREEN.get() && !FULLSCREEN_START_PEEK.get() {
        return Vec::new();
    }
    let kept = crate::features::bar_place::all_reserved();
    let main = crate::shell::monitors::target_monitor().monitor;
    let mut screens = vec![main];
    if ALL_SCREENS.get() {
        screens.extend(crate::shell::monitors::enumerate_monitors().iter().map(|m| m.monitor).filter(|m| *m != main));
    }
    let mut out = Vec::new();
    for m in &screens {
        let all = [
            RECT { top: m.bottom - PX, ..*m },
            RECT { bottom: m.top + PX, ..*m },
            RECT { right: m.left + PX, ..*m },
            RECT { left: m.right - PX, ..*m },
        ];
        for edge in 0..4usize {
            if kept[edge] <= 0 {
                continue;
            }
            let slot = if is_split_mode() && edge == 1 { 1 } else { 0 };
            if needs_line(slot) {
                out.push((all[edge], slot));
            }
        }
    }
    out
}

/// Lightweight OLE drop target on the hidden edge strip: reveals an auto-hidden/dodged/covered taskbar
/// as soon as the user drags files or objects to the screen edge without background polling (U3).
#[windows::core::implement(windows::Win32::System::Ole::IDropTarget)]
struct EdgeDropTarget {
    slot: usize,
}

impl windows::Win32::System::Ole::IDropTarget_Impl for EdgeDropTarget_Impl {
    fn DragEnter(
        &self,
        _: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        _: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        wake_slot(self.slot);
        if !pdweffect.is_null() {
            unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        _: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        wake_slot(self.slot);
        if !pdweffect.is_null() {
            unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        _: windows::core::Ref<'_, windows::Win32::System::Com::IDataObject>,
        _: windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS,
        _: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut windows::Win32::System::Ole::DROPEFFECT,
    ) -> windows::core::Result<()> {
        if !pdweffect.is_null() {
            unsafe { *pdweffect = windows::Win32::System::Ole::DROPEFFECT_NONE };
        }
        Ok(())
    }
}

unsafe extern "system" fn line_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let slot = LINES
                .borrow()
                .iter()
                .find(|(hw, _)| *hw == h)
                .map_or(0, |(_, sl)| *sl);
            super::hide::edge_touched(slot);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Synchronize invisible 2px edge-activation strips to match currently hidden or coverable slots.
pub(super) fn lines_sync() {
    let want = lines_wanted();
    if *LINES_AT.borrow() == want {
        return;
    }
    LINES_AT.borrow_mut().clone_from(&want);
    let mut l = std::mem::take(&mut *LINES.borrow_mut());
    for (h, _) in l.drain(want.len().min(l.len())..) {
        unsafe {
            let _ = windows::Win32::System::Ole::RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
    }
    for (i, &(r, slot)) in want.iter().enumerate() {
        unsafe {
            if i >= l.len() {
                reg_class(w!("AetherRSBarLine"), Some(line_proc), WNDCLASS_STYLES(0), true);
                let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                let Ok(h) = CreateWindowExW(
                    ex,
                    w!("AetherRSBarLine"),
                    PCWSTR::null(),
                    WS_POPUP,
                    r.left,
                    r.top,
                    PX,
                    PX,
                    None,
                    None,
                    Some(HI.get()),
                    None,
                ) else {
                    break;
                };
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA);
                let dt: windows::Win32::System::Ole::IDropTarget = EdgeDropTarget { slot }.into();
                let _ = windows::Win32::System::Ole::RegisterDragDrop(h, &dt);
                l.push((h, slot));
            } else {
                l[i].1 = slot;
            }
            let _ = SetWindowPos(
                l[i].0,
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    *LINES.borrow_mut() = l;
    crate::features::personal::corners::corners_up();
}
