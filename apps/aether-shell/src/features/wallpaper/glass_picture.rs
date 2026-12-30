//! The picture that shows through the glass of the taskbar and the panels, read again when the wallpaper changed.

use aether_shell_rt::bar::{PAN, PANEL_OPEN};
use aether_shell_rt::mica::{
    MICA_FILE_SIZE, MICA_FILE_WRITE, MICA_PATH, mica_load, mica_resolve_wallpaper_path, mica_wallpaper_stamp,
};
use aether_shell_rt::notch::notch_invalidate;
use aether_shell_rt::theme::{GLASS_OK, MICA_FULLSCREEN_SNAPSHOT, apply_wallpaper_surface_tint};
use aether_shell_rt::win::w12_invalidate;

/// loads the glass again when the wallpaper file changed.
pub fn mica_reload_wallpaper_if_changed(force: bool, repaint: bool) -> bool {
    if MICA_FULLSCREEN_SNAPSHOT.get() {
        return false;
    }
    let path = mica_resolve_wallpaper_path();
    let (size, write) = mica_wallpaper_stamp(&path);
    let same_path = path.as_str() == MICA_PATH.borrow().as_str();
    if !force && same_path && size == MICA_FILE_SIZE.get() && write == MICA_FILE_WRITE.get() {
        return false;
    }
    if !aether_shell_rt::mica::mica_ahead(aether_shell_rt::ids::WM_W12_GLASS) {
        return false; // comes back with WM_W12_GLASS
    }
    GLASS_OK.set(crate::log::timed("glass", mica_load));
    apply_wallpaper_surface_tint();
    if repaint {
        crate::shell::hooks::invalidate_pills(true, true);
        notch_invalidate();
        let pan = PAN.get();
        if PANEL_OPEN.get() >= 0 && !pan.0.is_null() {
            let _ = w12_invalidate(pan, None, false);
        }
    }
    true
}
