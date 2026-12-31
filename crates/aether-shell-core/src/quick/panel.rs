//! The panel that shows all this: whether it is open, and telling it that something is new.

use std::sync::OnceLock;
use std::sync::atomic::Ordering;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

static PANEL_REPAINT_HOOK: OnceLock<fn() -> bool> = OnceLock::new();

/// Registered by `aethershell.exe` at startup so QS backend updates repaint the live Quick Settings panel.
/// Returns `true` when the Quick Settings panel HWND is currently open.
pub fn set_panel_repaint_hook(hook: fn() -> bool) {
    let _ = PANEL_REPAINT_HOOK.set(hook);
}

/// A window of another AetherRS program that shows the same devices. It gets `WM_WIFI` when something changed.
static BT_WATCH: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The window that `bt_tell` named, 0 = none.
pub(crate) fn watcher() -> isize {
    BT_WATCH.load(Ordering::SeqCst)
}

/// `HWND::default()` = nobody any more.
pub fn bt_tell(h: HWND) {
    BT_WATCH.store(h.0 as isize, Ordering::SeqCst);
}

pub fn invalidate_panel() {
    let w = BT_WATCH.load(Ordering::SeqCst);
    if w != 0 {
        // SAFETY: a window that is gone makes the call fail.
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(w as *mut _)),
                crate::devices::wifi::WM_WIFI,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
    if let Some(hook) = PANEL_REPAINT_HOOK.get() {
        let _ = hook();
    }
}

/// True when the Quick Settings popup panel is currently open and able to display inline BT auth prompts.
pub(crate) fn qs_panel_is_open() -> bool {
    let w = BT_WATCH.load(Ordering::SeqCst);
    // When BT_WATCH is set, Settings (aethersettings.exe) owns the list, not Quick Settings inline prompt.
    w == 0 && PANEL_REPAINT_HOOK.get().is_some_and(|hook| hook())
}
