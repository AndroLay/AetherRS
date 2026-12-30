//! The short message "Desktop N" at the top of the screen.

use aether_shell_rt::bar::layer_present;
use aether_shell_rt::drawing::{BR, MEMDC, RT, TF_MEDC, ensure_mem, fill_rr, rf, rgba, set_color, text};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::{HI, s, sf};
use crate::features::task_requests::TK_MSG;
use super::desktops::{vd_count, vd_current, vd_name};
use super::state::TKT_HUD;

/// The window of the message, null while there is none.
static HUD: SyncCell<Cell<HWND>> = SyncCell::new(Cell::new(HWND(std::ptr::null_mut())));

/// `h` is the message's window.
pub fn vd_is_hud(h: HWND) -> bool {
    h == HUD.get()
}

/// Takes the message away.
pub fn vd_hud_close() {
    let hud = HUD.get();
    if !hud.0.is_null() {
        let _ = unsafe { DestroyWindow(hud) };
        HUD.set(HWND(std::ptr::null_mut()));
    }
}

/// A short message "Desktop N" with a dot per desktop at the top center; clicks pass through and it goes away by
/// itself (TKT_HUD).
pub fn vd_hud() {
    let tk = TK_MSG.get();
    if tk.0.is_null() {
        return;
    }
    let bw = s(220.0);
    let bh = s(66.0);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let mon = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(mon, &mut mi);
    }
    let left = (mi.rcWork.left + mi.rcWork.right - bw) / 2;
    let top = mi.rcWork.top + s(28.0);
    let r = RECT { left, top, right: left + bw, bottom: top + bh };
    if HUD.get().0.is_null() {
        let created = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                w!("AetherRSTasks"),
                w!(""),
                WS_POPUP,
                left,
                top,
                bw,
                bh,
                None,
                None,
                Some(HI.get()),
                None,
            )
        };
        if let Ok(x) = created {
            HUD.set(x);
        }
    }
    let hud = HUD.get();
    if hud.0.is_null() {
        return;
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else {
        return;
    };
    ensure_mem(bw, bh);
    let brc = RECT { left: 0, top: 0, right: bw, bottom: bh };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    let fw = bw as f32;
    let fh = bh as f32;
    let panel = if LIGHT.get() {
        rgba(249, 249, 249, 0.97)
    } else {
        rgba(36, 36, 36, 0.96)
    };
    fill_rr(0.5, 0.5, fw - 0.5, fh - 0.5, sf(16.0), panel, 1.0);
    let rr = aether_shell_rt::drawing::shaped(D2D1_ROUNDED_RECT {
        rect: rf(0.5, 0.5, fw - 0.5, fh - 0.5),
        radiusX: sf(16.0),
        radiusY: sf(16.0),
    });
    set_color(PALETTE.borrow().line, 1.0);
    {
        let brg = BR.borrow();
        if let Some(b) = brg.as_ref() {
            let brush: &ID2D1Brush = b;
            unsafe { rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>) };
        }
    }
    let label = vd_name(vd_current());
    let ink = PALETTE.borrow().text;
    text(&label, TF_MEDC.borrow().as_ref(), 0.0, sf(8.0), fw, sf(36.0), ink, 1.0);
    let dot = sf(6.0);
    let gap = sf(8.0);
    let act = sf(18.0);
    let cy = sf(48.0);
    let count = vd_count();
    let cur = vd_current();
    let tw = (count - 1) as f32 * (dot + gap) + act;
    let mut x = (fw - tw) / 2.0;
    for k in 0..count {
        let (col, mul) = if k == cur {
            (PALETTE.borrow().accent, 1.0)
        } else {
            (PALETTE.borrow().sub, 0.6)
        };
        let dw = if k == cur { act } else { dot };
        fill_rr(x, cy - dot / 2.0, x + dw, cy + dot / 2.0, dot / 2.0, col, mul);
        x += dw + gap;
    }
    unsafe {
        let _ = rt.EndDraw(None, None);
    }
    layer_present(hud, &r, 255);
    unsafe {
        let _ = SetWindowPos(
            hud,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SetTimer(Some(tk), TKT_HUD as usize, 1100, None);
    }
}
