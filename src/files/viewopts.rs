//! Opsi tampilan ala Dolphin (2026-11-26):
//! - Slider zoom di bilah status: ukuran ikon 16–256 px (skala logaritmik), seret atau klik.
//! - Mode seleksi dengan kotak centang (Ctrl+Shift+Spasi), disimpan di settings.ini `[files] checkboxes`
//!   sehingga juga bisa diatur dari AetherRS Settings.

use windows::core::Interface;
use windows::Win32::UI::Shell::{IFolderView2, FOLDERVIEWMODE, FVM_ICON, FWF_AUTOCHECKSELECT};

use crate::files::app::{fm_active, fm_current_view, fm_status};
use crate::files::state::FmWin;

const MIN: f32 = 16.0;
const MAX: f32 = 256.0;

fn view2(w: &mut FmWin) -> Option<IFolderView2> {
    fm_active(w).and_then(|t| fm_current_view(t)).and_then(|sv| sv.cast::<IFolderView2>().ok())
}

/// Posisi slider 0..1 dari ukuran ikon tampilan aktif (mode selain ikon = ujung kiri).
pub(crate) fn zoom_pos(w: &mut FmWin) -> f32 {
    let Some(fv) = view2(w) else { return 0.0 };
    let (mut vm, mut sz) = (FOLDERVIEWMODE(0), 0i32);
    // SAFETY: tampilan aktif milik thread UI.
    if unsafe { fv.GetViewModeAndIconSize(&mut vm, &mut sz) }.is_err() || vm != FVM_ICON {
        return 0.0;
    }
    ((sz as f32).clamp(MIN, MAX) / MIN).ln() / (MAX / MIN).ln()
}

/// Atur ukuran ikon dari posisi slider (0..1); mode tampilan menjadi ikon.
pub(crate) fn zoom_set(w: &mut FmWin, t: f32) {
    let t = t.clamp(0.0, 1.0);
    let size = ((MIN * (MAX / MIN).powf(t)) / 4.0).round() as i32 * 4;
    let Some(fv) = view2(w) else { return };
    let (mut vm, mut cur) = (FOLDERVIEWMODE(0), 0i32);
    // SAFETY: tampilan aktif milik thread UI.
    unsafe {
        let _ = fv.GetViewModeAndIconSize(&mut vm, &mut cur);
        if vm == FVM_ICON && cur == size {
            return;
        }
        let _ = fv.SetViewModeAndIconSize(FVM_ICON, size.clamp(16, 256));
    }
    crate::files::bar::fm_refresh_selection(w);
    fm_status(w, &format!("Ukuran ikon {size} px"), false);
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

/// `[files] checkboxes=1` di settings.ini.
pub(crate) fn checks_on() -> bool {
    let (s, k, f) = (crate::wide::to_wide_z("files"), crate::wide::to_wide_z("checkboxes"), ini_path());
    // SAFETY: semua string NUL-terminated hidup selama pemanggilan.
    unsafe { GetPrivateProfileIntW(s.as_ptr(), k.as_ptr(), 0, f.as_ptr()) != 0 }
}

/// Flag FWF untuk tampilan baru.
pub(crate) fn checks_flag() -> u32 {
    if checks_on() {
        FWF_AUTOCHECKSELECT.0 as u32
    } else {
        0
    }
}

/// Pasang/lepas kotak centang di tampilan `fv`.
pub(crate) fn apply_checks(fv: &IFolderView2, on: bool) {
    let f = FWF_AUTOCHECKSELECT.0 as u32;
    // SAFETY: tampilan milik thread UI.
    let _ = unsafe { fv.SetCurrentFolderFlags(f, if on { f } else { 0 }) };
}

/// Ctrl+Shift+Spasi: mode seleksi (kotak centang) untuk semua tab, disimpan.
pub(crate) fn toggle_checks(w: &mut FmWin) {
    let on = !checks_on();
    let (s, k, v, f) = (
        crate::wide::to_wide_z("files"),
        crate::wide::to_wide_z("checkboxes"),
        crate::wide::to_wide_z(if on { "1" } else { "0" }),
        ini_path(),
    );
    // SAFETY: semua string NUL-terminated hidup selama pemanggilan.
    unsafe {
        let _ = WritePrivateProfileStringW(s.as_ptr(), k.as_ptr(), v.as_ptr(), f.as_ptr());
    }
    for t in w.tab.iter() {
        if let Some(fv) = fm_current_view(t).and_then(|sv| sv.cast::<IFolderView2>().ok()) {
            apply_checks(&fv, on);
        }
    }
    fm_status(w, if on { "Mode seleksi: kotak centang aktif · Ctrl+Shift+Spasi matikan" } else { "Mode seleksi mati" }, false);
}
