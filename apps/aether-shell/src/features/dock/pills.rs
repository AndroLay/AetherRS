//! The windows of the taskbar ("pills"): making, showing, hiding and redrawing them, and their glow.

use std::cell::Cell;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SetWindowPos, ShowWindow, WS_EX_TOPMOST,
};
use windows::core::w;
use aether_shell_rt::bar::{
    GLOW, GLOW_DIRTY, MAXPILLS, NBOTTOM, PANEL_OPEN, PILLS, POP_OPEN, P_TOP, layer_present, pills_ensure,
};
use aether_shell_rt::drawing::{MEMDC, RT, ensure_mem, gstop, rrect, v2};
use aether_shell_rt::notch::notch_sync;
use aether_shell_rt::prefs::{DESK_LAYER, look, look_on};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{DESK_Z_DIRTY, FG_VALID, FULLSCREEN, FULLSCREEN_START_PEEK, PEEK, QUIET, QUITTING};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::widgets::widgets_visibility;
use aether_shell_rt::win::{HI, w12_invalidate};
use crate::bar_fields::{Look, shape};
use crate::sync::SyncCell;
use crate::ui_logic::w12_should_show_pill;

/// The widget being pressed or dragged; -1 = none.
/// Command line of process `pid` (re-exported from `aether_core::proc`).
pub use aether_core::proc::process_cmdline;

/// The top pills only appear while the desktop is active. `PEEK` (--peek) always shows them.
fn top_blocked() -> bool {
    if PEEK.get() {
        return false;
    }
    FG_VALID.get() || POP_OPEN.get() || crate::features::tray::flyout_open() || QUIET.get() || PANEL_OPEN.get() >= 0
}

/// Index of the pressed item; `-1` when there is none.
pub static PRESSED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

/// Are two rectangles the same?
fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Shows or hides a pill and sets its position.
pub fn apply_pills(repaint: bool) {
    if QUITTING.get() {
        return;
    }
    pills_ensure();
    if DESK_Z_DIRTY.get() {
        crate::features::wallpaper::pills::pills_to_desk(None); // before the first pill appears
    }
    crate::features::personal::corners::on_fullscreen(FULLSCREEN.get());
    crate::features::quiet::look();
    crate::features::rules::look();
    super::hide::think();
    let mut repaint = repaint;
    for i in 0..MAXPILLS {
        let iu = i as usize;
        // A copy, so that `PILLS` isn't borrowed while Win32 is called.
        let p = PILLS.borrow()[iu];
        if p.h.0.is_null() {
            continue;
        }
        let mut vis = w12_should_show_pill(
            p.want,
            FULLSCREEN.get(),
            FULLSCREEN_START_PEEK.get(),
            i < NBOTTOM,
        );
        vis = vis && !super::hide::gone(i);
        if vis && i >= P_TOP && !DESK_LAYER.get() {
            vis = !top_blocked();
        }
        if vis {
            let (dx, dy) = super::hide::shift(i, &p);
            let r = RECT { left: p.x + dx, top: p.y + dy, right: p.x + dx + p.w, bottom: p.y + dy + p.ht };
            let below = super::hide::cover_below(i);
            let z_mismatch = (below && p.topped) || (!below && !p.topped && !crate::features::bar_place::desk_layer(i));
            if !p.shown || !rect_eq(&r, &p.applied) || z_mismatch {
                // Only goes to the top of the topmost band when it first appears (unless a tray context menu is
                // open or the pill is in Windows Can Cover mode and currently unraised).
                let mut fl = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let keep_z = (p.topped && !below)
                    || crate::features::bar_place::desk_layer(i)
                    || (!below && crate::features::tray::menu_active());
                if keep_z {
                    fl = fl | SWP_NOZORDER;
                }
                let z_target = if below { HWND_NOTOPMOST } else { HWND_TOPMOST };
                let _ = unsafe { SetWindowPos(p.h, Some(z_target), r.left, r.top, p.w, p.ht, fl) };
                {
                    let mut pills = PILLS.borrow_mut();
                    pills[iu].topped = !below;
                    pills[iu].applied = r;
                }
                repaint = true;
            }
            if repaint {
                w12_invalidate(p.h, None, false);
            }
        } else if p.shown {
            let _ = unsafe { ShowWindow(p.h, SW_HIDE) };
            // Reset `topped` and `applied` so the next time a theme or mode reveals this pill it is
            // cleanly placed back in its intended Z-order band instead of behind normal app windows.
            let mut pills = PILLS.borrow_mut();
            pills[iu].topped = false;
            pills[iu].applied = RECT::default();
        }
        PILLS.borrow_mut()[iu].shown = vis;
    }
    widgets_visibility();
    glow_update();
    notch_sync();
    crate::shell::notch::notch_follow_bars();
    super::mirror::arrange();
}

/// Draws the visible pills again.
pub fn invalidate_pills(bottom: bool, top: bool) {
    pills_ensure();
    for i in 0..MAXPILLS {
        let want = if i < NBOTTOM { bottom } else { i >= P_TOP && top };
        let p = PILLS.borrow()[i as usize];
        if want && !p.h.0.is_null() && p.shown {
            w12_invalidate(p.h, None, false);
        }
    }
}

static GLOW_APPLIED: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));

/// soft light behind the dock (a layered window that clicks pass through).
fn glow_update() {
    let glow = GLOW.get();
    if glow.0.is_null() {
        return;
    }
    pills_ensure();
    let d = PILLS.borrow()[0];
    // Without a bar in one piece there is nothing the light could shine around.
    let vis = crate::features::bar_place::dock_look() && look_on(Look::Glow) && look(Look::Shape) == shape::CAPSULE && !d.h.0.is_null() && d.shown && !FULLSCREEN.get() && !super::hide::moving();
    if !vis {
        if unsafe { IsWindowVisible(glow) }.as_bool() {
            unsafe {
                let _ = ShowWindow(glow, SW_HIDE);
            }
        }
        return;
    }
    // The light only covers the visible dock, without the room for magnified icons.
    let r = crate::features::bar_place::pill_bar_rect(0, &d);
    if unsafe { IsWindowVisible(glow) }.as_bool() && rect_eq(&r, &GLOW_APPLIED.get()) && !GLOW_DIRTY.get() {
        return;
    }
    let w = r.right - r.left;
    let ht = r.bottom - r.top;
    ensure_mem(w, ht);
    let brc = RECT { left: 0, top: 0, right: w, bottom: ht };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    let c0 = PALETTE.borrow().glow;
    let mut c1 = c0;
    c1.a = 0.0;
    let st = [gstop(0.0, c0), gstop(0.55, D2D1_COLOR_F { r: c0.r, g: c0.g, b: c0.b, a: c0.a * 0.45 }), gstop(1.0, c1)];
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        if let Ok(sc) = rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            // Centered on the dock; radius = half the dock, so alpha is 0 at the window's edge.
            let cxg = w as f32 / 2.0;
            let cyg = ht as f32 / 2.0;
            let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: v2(cxg, cyg),
                gradientOriginOffset: v2(0.0, 0.0),
                radiusX: w as f32 / 2.0,
                radiusY: ht as f32 / 2.0,
            };
            if let Ok(rb) = rt.CreateRadialGradientBrush(&p, None, &sc) {
                let rad = (ht.min(w) as f32 * 0.34).round();
                rt.FillRoundedRectangle(&rrect(0.0, 0.0, w as f32, ht as f32, rad), &rb);
            }
        }
        if rt.EndDraw(None, None).is_err() {
            return;
        }
        let _ = SetWindowPos(glow, Some(d.h), r.left, r.top, w, ht, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    layer_present(glow, &r, 255);
    GLOW_APPLIED.set(r);
    GLOW_DIRTY.set(false);
}

/// The dock and top pills stay above the animated thumbnail. The handles are copied first, so that `PILLS` isn't
/// borrowed while `SetWindowPos` sends messages.
pub(crate) fn raise_pills() {
    let targets: Vec<HWND> = {
        let pills = PILLS.borrow();
        pills
            .iter()
            .enumerate()
            .take(MAXPILLS as usize)
            .filter(|(i, p)| !p.h.0.is_null() && !crate::features::bar_place::desk_layer(*i as i32))
            .map(|(_, p)| p.h)
            .collect()
    };
    for h in targets {
        let _ = unsafe {
            SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
        };
    }
}

/// Registers the pills' window class "AetherRSShellPill". Calling it again fails silently.
fn pill_class_register() {
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(super::window::pill_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSShellPill");
    if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = c;
    }
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// one layered window per pill. `idx` = the pill's index (0..MAXPILLS).
pub fn create_pill(idx: i32) -> HWND {
    // The top pills on the desktop layer aren't topmost: program windows and menus are always above them.
    let top = if crate::features::bar_place::desk_layer(idx) { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST };
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | top | WS_EX_NOACTIVATE;
    pill_class_register();
    let Ok(h) = (unsafe {
        CreateWindowExW(
            ex,
            w!("AetherRSShellPill"),
            w!(""),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(HI.get()),
            None,
        )
    }) else {
        return HWND(std::ptr::null_mut());
    };
    unsafe {
        SetWindowLongPtrW(h, GWLP_USERDATA, idx as isize);
        let _ = SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void)));
    }
    h
}
