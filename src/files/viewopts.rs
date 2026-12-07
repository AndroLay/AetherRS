//! Dolphin-style view options (2026-11-26):
//! - Zoom slider in the status bar: icon size 16–256 px (logarithmic scale), drag or click.
//! - Selection mode with check boxes (Ctrl+Shift+Space), stored in settings.ini `[files] checkboxes`
//!   so it can also be set from AetherRS Settings.

use windows::core::Interface;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Shell::{IFolderView2, FOLDERVIEWMODE, FVM_ICON, FVM_SMALLICON, FWF_AUTOCHECKSELECT};

use crate::files::app::{fm_active, fm_current_view, fm_status};
use crate::files::state::FmWin;

const MIN: f32 = 16.0;
const MAX: f32 = 256.0;

fn view2(w: &mut FmWin) -> Option<IFolderView2> {
    fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok())
}

/// Slider position 0..1 from the active view's icon size (`FVM_SMALLICON` = 0.0, `FVM_ICON` = logarithmic 16..256, non-icon modes = 0.0).
pub(crate) fn zoom_pos(w: &mut FmWin) -> f32 {
    let Some(fv) = view2(w) else { return 0.0 };
    let (mut vm, mut sz) = (FOLDERVIEWMODE(0), 0i32);
    // SAFETY: active view owned by the UI thread.
    if unsafe { fv.GetViewModeAndIconSize(&mut vm, &mut sz) }.is_err() {
        return 0.0;
    }
    if vm == FVM_SMALLICON {
        return 0.0;
    }
    if vm != FVM_ICON {
        return 0.0;
    }
    ((sz as f32).clamp(MIN, MAX) / MIN).ln() / (MAX / MIN).ln()
}

/// Set the icon size from the slider position (0..1); smoothly covers Small (16 px / FVM_SMALLICON) through Extra large (256 px / FVM_ICON).
pub(crate) fn zoom_set(w: &mut FmWin, t: f32) {
    let t = t.clamp(0.0, 1.0);
    let size = (((MIN * (MAX / MIN).powf(t)) / 4.0).round() as i32 * 4).clamp(16, 256);
    let Some(fv) = view2(w) else { return };
    let (mut vm, mut cur) = (FOLDERVIEWMODE(0), 0i32);
    // SAFETY: active view owned by the UI thread.
    unsafe {
        let _ = fv.GetViewModeAndIconSize(&mut vm, &mut cur);
        if size <= 24 {
            if vm != FVM_SMALLICON {
                crate::files::bar::apply_folder_view_mode(&fv, FVM_SMALLICON, 16);
            }
        } else {
            let eff = size.clamp(32, 256);
            if vm != FVM_ICON || cur != eff {
                crate::files::bar::apply_folder_view_mode(&fv, FVM_ICON, eff);
            }
        }
        let _ = InvalidateRect(Some(w.h), None, false);
    }
    crate::files::bar::fm_refresh_selection(w);
    let label = if size <= 24 {
        "Small icons (16 px)".to_string()
    } else {
        format!("Icon size {} px", size.clamp(32, 256))
    };
    fm_status(w, &label, false);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetPrivateProfileIntW(app: *const u16, key: *const u16, def: i32, file: *const u16) -> u32;
    fn WritePrivateProfileStringW(app: *const u16, key: *const u16, val: *const u16, file: *const u16) -> i32;
}

fn ini_path() -> Vec<u16> {
    let ini = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("settings.ini")))
        .unwrap_or_else(|| std::path::PathBuf::from("settings.ini"));
    crate::wide::to_wide_z(&ini.to_string_lossy())
}

/// `[files] checkboxes=1` in settings.ini.
pub(crate) fn checks_on() -> bool {
    let (s, k, f) = (crate::wide::to_wide_z("files"), crate::wide::to_wide_z("checkboxes"), ini_path());
    // SAFETY: all NUL-terminated strings live for the duration of the call.
    unsafe { GetPrivateProfileIntW(s.as_ptr(), k.as_ptr(), 0, f.as_ptr()) != 0 }
}

/// FWF flags for new views.
pub(crate) fn checks_flag() -> u32 {
    if checks_on() {
        FWF_AUTOCHECKSELECT.0 as u32
    } else {
        0
    }
}

/// Add/remove check boxes on view `fv`.
pub(crate) fn apply_checks(fv: &IFolderView2, on: bool) {
    let f = FWF_AUTOCHECKSELECT.0 as u32;
    // SAFETY: view owned by the UI thread.
    let _ = unsafe { fv.SetCurrentFolderFlags(f, if on { f } else { 0 }) };
}

/// Ctrl+Shift+Space: selection mode (check boxes) for all tabs, saved.
pub(crate) fn toggle_checks(w: &mut FmWin) {
    let on = !checks_on();
    let (s, k, v, f) = (
        crate::wide::to_wide_z("files"),
        crate::wide::to_wide_z("checkboxes"),
        crate::wide::to_wide_z(if on { "1" } else { "0" }),
        ini_path(),
    );
    // SAFETY: all NUL-terminated strings live for the duration of the call.
    unsafe {
        let _ = WritePrivateProfileStringW(s.as_ptr(), k.as_ptr(), v.as_ptr(), f.as_ptr());
    }
    for t in w.tab.iter() {
        if let Some(fv) = fm_current_view(t).and_then(|sv| sv.cast::<IFolderView2>().ok()) {
            apply_checks(&fv, on);
        }
    }
    fm_status(w, if on { "Selection mode: check boxes on · Ctrl+Shift+Space to turn off" } else { "Selection mode off" }, false);
}

/// F11: full screen like Explorer (the window covers the whole monitor); F11 again = back to the previous position.
/// The invisible resize borders are included so the client area is exactly the monitor size.
pub(crate) fn toggle_fullscreen(w: &mut FmWin) {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowPlacement, GetWindowRect, SetWindowPlacement, SetWindowPos, ShowWindow, HWND_TOP,
        SWP_FRAMECHANGED, SWP_NOOWNERZORDER, SW_RESTORE, WINDOWPLACEMENT,
    };
    let h = w.h;
    // SAFETY: frame window owned by this thread; all structs are local.
    unsafe {
        if let Some(wp) = w.ops.full.take() {
            let _ = SetWindowPlacement(h, &wp);
            return;
        }
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if GetWindowPlacement(h, &mut wp).is_err() {
            return;
        }
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return;
        }
        // From the normal state, measure the frame insets (left/right/bottom; top is 0 because the top frame is custom).
        let _ = ShowWindow(h, SW_RESTORE);
        let (mut wr, mut cr) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(h, &mut wr);
        let _ = GetClientRect(h, &mut cr);
        let mut tl = POINT { x: 0, y: 0 };
        let mut br = POINT { x: cr.right, y: cr.bottom };
        let _ = ClientToScreen(h, &mut tl);
        let _ = ClientToScreen(h, &mut br);
        let m = mi.rcMonitor;
        let (l, t, r, b) = (m.left - (tl.x - wr.left), m.top - (tl.y - wr.top), m.right + (wr.right - br.x), m.bottom + (wr.bottom - br.y));
        let _ = SetWindowPos(h, Some(HWND_TOP), l, t, r - l, b - t, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        w.ops.full = Some(wp);
    }
    fm_status(w, "Full screen · F11 to exit", false);
}
