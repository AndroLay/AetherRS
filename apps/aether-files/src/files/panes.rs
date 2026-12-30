//! Whether the details beside the files are shown, and how that is remembered.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, RegCloseKey, RegSetValueExW};
use windows::core::PCWSTR;

use crate::files::win::reg_dword;
use crate::wide::{pcw, to_wide_z};

static PANE_PREVIEW: AtomicBool = AtomicBool::new(false);
static PANE_DETAILS: AtomicBool = AtomicBool::new(false);

pub(crate) fn pane_on(_details: bool) -> bool {
    PANE_DETAILS.load(Ordering::Relaxed) || PANE_PREVIEW.load(Ordering::Relaxed)
}

const PANE_KEY: &str = "Software\\AetherRS\\Files";

/// Load the saved pane state (HKCU\Software\AetherRS\Files: Preview, Details). Details defaults ON.
pub(crate) fn pane_settings_load() {
    PANE_PREVIEW.store(reg_dword(HKEY_CURRENT_USER, PANE_KEY, "Preview").unwrap_or(0) == 1, Ordering::Relaxed);
    PANE_DETAILS.store(reg_dword(HKEY_CURRENT_USER, PANE_KEY, "Details").unwrap_or(1) == 1, Ordering::Relaxed);
}

fn pane_settings_save() {
    let key = to_wide_z(PANE_KEY);
    let mut hk = HKEY::default();
    let r = unsafe {
        windows::Win32::System::Registry::RegCreateKeyExW(
            HKEY_CURRENT_USER,
            pcw(&key),
            None,
            PCWSTR::null(),
            windows::Win32::System::Registry::REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hk,
            None,
        )
    };
    if r.is_err() {
        return;
    }
    for (name, v) in [("Preview", &PANE_PREVIEW), ("Details", &PANE_DETAILS)] {
        let n = to_wide_z(name);
        let d: u32 = v.load(Ordering::Relaxed) as u32;
        let _ = unsafe { RegSetValueExW(hk, pcw(&n), None, REG_DWORD, Some(&d.to_le_bytes())) };
    }
    let _ = unsafe { RegCloseKey(hk) };
}

/// Shown or not, from now on and the next time.
pub(crate) fn pane_store(on: bool) {
    PANE_DETAILS.store(on, Ordering::Relaxed);
    PANE_PREVIEW.store(false, Ordering::Relaxed);
    pane_settings_save();
}
