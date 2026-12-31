//! Dolphin-style view options:
//! - Zoom slider in the status bar: icon size 16–256 px (logarithmic scale), drag or click.
//! - Selection mode with check boxes (Ctrl+Shift+Space), stored in settings.ini `[files] checkboxes`
//!   so it can also be set from AetherRS Settings.

use windows::core::Interface;
use windows::Win32::UI::Shell::{IFolderView2, FOLDERVIEWMODE, FVM_ICON, FVM_SMALLICON, FWF_AUTOCHECKSELECT};

use crate::files::win::{fm_active, fm_current_view, fm_status};
use crate::files::state::FmWin;

pub(crate) const MIN: f32 = 16.0;
pub(crate) const MAX: f32 = 256.0;

pub(crate) fn view2(w: &mut FmWin) -> Option<IFolderView2> {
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

fn ini_store() -> crate::ini::IniStore {
    let ini = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("settings.ini")))
        .unwrap_or_else(|| std::path::PathBuf::from("settings.ini"));
    crate::ini::IniStore::from_path(ini)
}

/// `[files] checkboxes=1` in settings.ini.
pub(crate) fn checks_on() -> bool {
    ini_store().profile_int("files", "checkboxes", 0) != 0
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
    let _ = ini_store().set("files", "checkboxes", if on { "1" } else { "0" });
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

/// Ctrl+A select all; Ctrl+Shift+A invert selection (Dolphin).
pub(crate) fn select_all(w: &mut FmWin, invert: bool) {
    use windows::Win32::UI::Shell::{IFolderView, SVGIO_ALLVIEW, SVSI_DESELECT, SVSI_SELECT};
    if crate::files::asks::found(w.h).is_some() {
        return;
    }
    let Some(fv) = fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok()) else {
        return;
    };
    let fv1: IFolderView = fv.clone().into();
    // SAFETY: active view owned by the UI thread.
    unsafe {
        let n = fv1.ItemCount(SVGIO_ALLVIEW).unwrap_or(0).max(0) as usize;
        let mut sel = vec![false; n];
        if invert {
            let mut i = -1;
            while let Ok(k) = fv.GetSelectedItem(i + 1) {
                if k < 0 || k as usize >= n || k <= i {
                    break;
                }
                sel[k as usize] = true;
                i = k;
            }
        }
        for (i, s) in sel.iter().enumerate() {
            let on = !*s;
            let _ = fv1.SelectItem(i as i32, if on { SVSI_SELECT.0 as u32 } else { SVSI_DESELECT.0 as u32 });
        }
    }
}

/// Ctrl+H: show/hide hidden files (the same Windows setting as Explorer's
/// View > Show > Hidden items), then refresh all tabs.
pub(crate) fn toggle_hidden(w: &mut FmWin) {
    use windows::Win32::UI::Shell::{SHGetSetSettings, SHELLSTATEA, SSF_SHOWALLOBJECTS};
    let mut ss = SHELLSTATEA::default();
    // SAFETY: local struct; only the fShowAllObjects bit (bit 0) is read/written.
    let on = unsafe {
        SHGetSetSettings(Some(&mut ss), SSF_SHOWALLOBJECTS, false);
        let on = ss._bitfield1 & 1 == 0;
        ss._bitfield1 = (ss._bitfield1 & !1) | on as i32;
        SHGetSetSettings(Some(&mut ss), SSF_SHOWALLOBJECTS, true);
        on
    };
    for t in w.tab.iter() {
        if let Some(sv) = fm_current_view(t) {
            // SAFETY: view owned by the UI thread.
            let _ = unsafe { sv.Refresh() };
        }
    }
    fm_status(w, if on { "Hidden items shown · Ctrl+H to hide" } else { "Hidden items hidden" }, false);
}
