//! What a Bluetooth device asks for while it is paired (a PIN, a comparison), and what is said about it.

use std::ffi::c_void;
use std::sync::{Condvar, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_TOPMOST, MB_YESNO, MessageBoxW,
};

use crate::quick::panel::{invalidate_panel, qs_panel_is_open, watcher};
use crate::quick::secret::Secret;
use crate::wide::{pcw, to_wide_z};

#[derive(Clone)]
pub struct BtDevice {
    pub address: u64,
    pub cod: u32,
    pub name: String,
    pub connected: bool,
    pub remembered: bool,
    pub glyph: u16,
    /// Windows' name for a Low Energy device (`bt_le.rs`); empty for the others.
    pub le: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtAuthKind {
    LegacyPin,
    PasskeyInput,
    NumericCompare,
    PasskeyDisplay,
}

#[derive(Clone)]
pub struct BtAuthPrompt {
    pub device_name: String,
    pub kind: BtAuthKind,
    pub code: Option<String>,
}

pub(crate) struct BtAuthSync {
    pub(crate) prompt: Option<BtAuthPrompt>,
    reply: Option<Result<Secret, ()>>,
}

static BT_AUTH_SYNC: OnceLock<(Mutex<BtAuthSync>, Condvar)> = OnceLock::new();
static BT_STATUS: OnceLock<Mutex<String>> = OnceLock::new();
static BT_SCANNING: AtomicBool = AtomicBool::new(false);

pub(crate) fn bt_auth_sync() -> &'static (Mutex<BtAuthSync>, Condvar) {
    BT_AUTH_SYNC.get_or_init(|| {
        (
            Mutex::new(BtAuthSync { prompt: None, reply: None }),
            Condvar::new(),
        )
    })
}

fn bt_status_lock() -> &'static Mutex<String> {
    BT_STATUS.get_or_init(|| Mutex::new(String::new()))
}

/// Ask in the Quick Settings panel (or via a native Win32 dialog when pairing from Settings)
/// and wait for the answer; `None` = canceled or timed out.
pub fn bt_ask(device: &str, kind: BtAuthKind, code: Option<String>) -> Option<Secret> {
    if !qs_panel_is_open() {
        let owner = HWND(watcher() as *mut c_void);
        return match kind {
            BtAuthKind::NumericCompare => {
                let c = code.unwrap_or_default();
                let title = to_wide_z("Bluetooth Pairing");
                let body = to_wide_z(&format!(
                    "Confirm that the pairing code below matches what is shown on {device}:\n\n{c}\n\nClick Yes to pair."
                ));
                let res = unsafe {
                    MessageBoxW(
                        (!owner.0.is_null()).then_some(owner),
                        pcw(&body),
                        pcw(&title),
                        MB_YESNO | MB_ICONQUESTION | MB_TOPMOST,
                    )
                };
                (res == IDYES).then(Secret::default)
            }
            BtAuthKind::LegacyPin => crate::app_frame::prompt_text(
                owner,
                "Bluetooth Pairing",
                &format!("Enter PIN / password for {device} (common defaults: 0000 or 1234):"),
                "",
            )
            .map(Secret::from),
            BtAuthKind::PasskeyInput => crate::app_frame::prompt_text(
                owner,
                "Bluetooth Pairing",
                &format!("Enter the numeric passkey shown on {device}:"),
                "",
            )
            .map(Secret::from),
            BtAuthKind::PasskeyDisplay => Some(Secret::default()),
        };
    }
    let (lk, cv) = bt_auth_sync();
    let mut g = lk.lock().ok()?;
    g.reply = None;
    g.prompt = Some(BtAuthPrompt { device_name: device.into(), kind, code });
    invalidate_panel();
    let (mut g, _) = cv.wait_timeout_while(g, Duration::from_secs(60), |s| s.reply.is_none()).ok()?;
    g.prompt = None;
    g.reply.take().and_then(|r| r.ok())
}

/// Show the code that has to be typed on the device (e.g. Bluetooth keyboards).
pub fn bt_show_code(device: &str, code: Option<String>) {
    if let Some(ref c) = code {
        set_bt_status(format!("Type passkey {c} on {device}, then press Enter"));
    }
    if !qs_panel_is_open() {
        let dev = device.to_string();
        let c = code.unwrap_or_default();
        let owner_raw = watcher();
        aether_core::background::aside("bt-passkey", move || {
            let owner = HWND(owner_raw as *mut c_void);
            let title = to_wide_z("Bluetooth Pairing Passkey");
            let body = to_wide_z(&format!("Type this passkey on {dev} and press Enter:\n\n{c}"));
            unsafe {
                let _ = MessageBoxW(
                    (!owner.0.is_null()).then_some(owner),
                    pcw(&body),
                    pcw(&title),
                    MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
                );
            }
        });
        return;
    }
    if let Ok(mut g) = bt_auth_sync().0.lock() {
        g.prompt = Some(BtAuthPrompt { device_name: device.into(), kind: BtAuthKind::PasskeyDisplay, code });
    }
    invalidate_panel();
}

/// A search begins (`true`) or is over. Gives back whether one was running.
pub(crate) fn bt_scanning(on: bool) -> bool {
    BT_SCANNING.swap(on, Ordering::SeqCst)
}

pub fn bt_is_scanning() -> bool {
    BT_SCANNING.load(Ordering::Relaxed)
}

pub fn bt_status_text() -> String {
    bt_status_lock().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn bt_auth_prompt() -> Option<BtAuthPrompt> {
    bt_auth_sync().0.lock().ok().and_then(|g| g.prompt.clone())
}

pub fn bt_submit_auth(pin_or_passkey: Secret) {
    let (lk, cv) = bt_auth_sync();
    if let Ok(mut g) = lk.lock() {
        g.reply = Some(Ok(pin_or_passkey));
        g.prompt = None;
        cv.notify_all();
    }
    invalidate_panel();
}

pub fn bt_cancel_auth() {
    let (lk, cv) = bt_auth_sync();
    if let Ok(mut g) = lk.lock() {
        g.reply = Some(Err(()));
        g.prompt = None;
        cv.notify_all();
    }
    invalidate_panel();
}

pub(crate) fn set_bt_status(msg: impl Into<String>) {
    if let Ok(mut g) = bt_status_lock().lock() {
        *g = msg.into();
    }
    invalidate_panel();
}

pub fn bt_glyph_for_class(cod: u32, name: &str) -> u16 {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    let low = name.to_ascii_lowercase();
    if low.contains("buds")
        || low.contains("airpod")
        || low.contains("headphone")
        || low.contains("headset")
        || low.contains("earbud")
        || low.contains("speaker")
        || major == 4
    {
        return 0xE7F6;
    }
    if major == 2 || low.contains("phone") || low.contains("galaxy") || low.contains("iphone") || low.contains("pixel") {
        return 0xE8EA;
    }
    if major == 5 {
        if minor & 0x20 != 0 || low.contains("mouse") {
            return 0xE962;
        }
        if minor & 0x10 != 0 || low.contains("keyboard") {
            return 0xE765;
        }
        if low.contains("xbox") || low.contains("controller") || low.contains("dualsense") {
            return 0xE7FC;
        }
    }
    if major == 1 {
        return 0xE7F4;
    }
    0xE702
}
