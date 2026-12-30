//! Icons, list, details, tiles: sets how a Windows view shows its files.

use windows::Win32::UI::Shell::{FOLDERVIEWMODE, FVM_ICON, IFolderView2};

/// Apply an `IFolderView2` view mode & logical icon size reliably across all Windows 10/11 folder types.
/// Note: `IFolderView2::SetViewModeAndIconSize` expects 96-DPI logical icon sizes (Windows scales by DPI internally).
pub(crate) fn apply_folder_view_mode(fv: &IFolderView2, mode: FOLDERVIEWMODE, logical_px: i32) {
    use windows::Win32::UI::Shell::FVM_SMALLICON;
    unsafe {
        if mode == FVM_ICON {
            let sz = logical_px.clamp(32, 256);
            if fv.SetViewModeAndIconSize(FVM_ICON, sz).is_err() {
                let _ = fv.SetCurrentViewMode(FVM_ICON.0 as u32);
                let _ = fv.SetViewModeAndIconSize(FVM_ICON, sz);
            }
        } else if mode == FVM_SMALLICON {
            // DefView accepts FVM_SMALLICON with 16 (not -1 on some shells); verify and fall back cleanly.
            let ok = fv.SetViewModeAndIconSize(FVM_SMALLICON, 16).is_ok();
            let mut got_m = FOLDERVIEWMODE(0);
            let mut got_sz = 0i32;
            let _ = fv.GetViewModeAndIconSize(&mut got_m, &mut got_sz);
            if !ok || (got_m != FVM_SMALLICON && got_sz > 24) {
                let _ = fv.SetCurrentViewMode(FVM_SMALLICON.0 as u32);
                let _ = fv.SetViewModeAndIconSize(FVM_SMALLICON, 16);
            }
        } else {
            // Details, List, Tiles, Content: `-1` selects the mode's native icon size (`0` fails with E_INVALIDARG).
            if fv.SetViewModeAndIconSize(mode, -1).is_err() {
                let _ = fv.SetCurrentViewMode(mode.0 as u32);
            }
        }
    }
}
