//! A short message in the notch, or in a small window when there is no notch.

use aether_shell_rt::ids::WM_W12_TOAST;
use aether_shell_rt::win::MSG;

// Required by the #[windows_core::interface] expansion in IW12DesktopAppXActivator.

/// Short message in the notch (HkToast). glyph: Segoe MDL2 icon code (e.g. 0xE946).
pub fn hk_toast(msg: &str, glyph: u16) {
    if crate::shell::notch::NT_WND.get().0.is_null() {
        return crate::shell::popups::message(msg, glyph, false, 2600);
    }
    crate::shell::notch::notch_text(msg, glyph, false, 2600);
}

static TOASTS: aether_core::sync::MsgQueue<(String, u16)> = aether_core::sync::MsgQueue::new();

/// `hk_toast` from any thread.
pub fn toast_from_thread(msg: String, glyph: u16) {
    let _ = TOASTS.post(MSG.get(), WM_W12_TOAST, 0, (msg, glyph));
}

/// WM_W12_TOAST (UI thread).
pub fn show_waiting_toasts() {
    for (msg, glyph) in TOASTS.drain() {
        hk_toast(&msg, glyph);
    }
}
