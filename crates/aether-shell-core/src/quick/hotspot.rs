//! The mobile hotspot.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Networking::Connectivity::NetworkInformation;
use windows::Networking::NetworkOperators::{
    NetworkOperatorTetheringManager, TetheringOperationalState, TetheringOperationStatus, TetheringWiFiBand,
};
use windows::core::HSTRING;

use crate::quick::panel;
use crate::quick::winrt::{beside, Ready, wait};

#[derive(Clone, Debug, Default)]
pub struct Hotspot {
    /// The PC can share a connection right now.
    pub able: bool,
    pub on: bool,
    pub name: String,
    pub password: String,
    pub guests: u32,
    pub said: String,
    /// Active Wi-Fi band: 0 = Auto, 1 = 2.4 GHz, 2 = 5 GHz.
    pub band: u8,
    /// True when the wireless adapter reports support for 2.4 GHz hotspot.
    pub band_24_ok: bool,
    /// True when the wireless adapter reports support for 5 GHz hotspot.
    pub band_5_ok: bool,
}

static HOTSPOT: Mutex<Hotspot> = Mutex::new(Hotspot {
    able: false,
    on: false,
    name: String::new(),
    password: String::new(),
    guests: 0,
    said: String::new(),
    band: 0,
    band_24_ok: false,
    band_5_ok: false,
});

static HOT_BUSY: AtomicBool = AtomicBool::new(false);

pub fn hotspot() -> Hotspot {
    HOTSPOT.lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn hotspot_busy() -> bool {
    HOT_BUSY.load(Ordering::Relaxed)
}

fn tether() -> Option<NetworkOperatorTetheringManager> {
    let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
    NetworkOperatorTetheringManager::CreateFromConnectionProfile(&p).ok()
}

fn read_hotspot(said: Option<String>) {
    let mut h = Hotspot { said: said.unwrap_or_else(|| hotspot().said), ..Default::default() };
    if let Some(m) = tether() {
        h.able = true;
        h.on = m.TetheringOperationalState().is_ok_and(|s| s == TetheringOperationalState::On);
        h.guests = m.ClientCount().unwrap_or(0);
        if let Ok(c) = m.GetCurrentAccessPointConfiguration() {
            h.name = c.Ssid().map(|s| s.to_string_lossy()).unwrap_or_default();
            h.password = c.Passphrase().map(|s| s.to_string_lossy()).unwrap_or_default();
            h.band = match c.Band().ok() {
                Some(TetheringWiFiBand::TwoPointFourGigahertz) => 1,
                Some(TetheringWiFiBand::FiveGigahertz) => 2,
                _ => 0,
            };
            h.band_24_ok = c.IsBandSupported(TetheringWiFiBand::TwoPointFourGigahertz).unwrap_or(false);
            h.band_5_ok = c.IsBandSupported(TetheringWiFiBand::FiveGigahertz).unwrap_or(false);
        }
    }
    if let Ok(mut g) = HOTSPOT.lock() {
        *g = h;
    }
}

/// One thing at a time; the work returns what to say afterwards.
fn with_hotspot(work: impl FnOnce() -> Option<String> + Send + 'static) {
    if HOT_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let ok = beside("qs-hotspot", move || {
        if let Some(_r) = Ready::new() {
            let said = work();
            read_hotspot(said);
        }
        HOT_BUSY.store(false, Ordering::SeqCst);
        panel::invalidate_panel();
    });
    if !ok {
        HOT_BUSY.store(false, Ordering::SeqCst);
    }
}

pub fn hotspot_refresh() {
    with_hotspot(|| None);
}

pub fn hotspot_set(on: bool) {
    with_hotspot(move || {
        let Some(m) = tether() else { return Some("Connect to the internet first".into()) };
        let Ok(op) = (if on { m.StartTetheringAsync() } else { m.StopTetheringAsync() }) else {
            return Some("The hotspot could not be changed".into());
        };
        let status = wait(&op, Duration::from_secs(25)).then(|| op.GetResults().and_then(|r| r.Status()).ok()).flatten();
        Some(match status {
            Some(TetheringOperationStatus::Success | TetheringOperationStatus::AlreadyOn) => String::new(),
            Some(TetheringOperationStatus::WiFiDeviceOff) => "Turn on Wi-Fi first".into(),
            Some(TetheringOperationStatus::OperationInProgress) => "Windows is still busy with it. Try again in a moment".into(),
            _ => "The hotspot could not be changed".into(),
        })
    });
}

/// A new name and password. Windows wants at least eight characters for the password.
pub fn hotspot_name(name: String, password: String) {
    hotspot_configure(name, password, None);
}

/// Update Mobile Hotspot SSID, password, and optional supported band (0=Auto, 1=2.4 GHz, 2=5 GHz),
/// then re-read Windows configuration to verify the change actually persisted.
pub fn hotspot_configure(name: String, password: String, band: Option<u8>) {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() || trimmed.len() > 32 || !(8..=63).contains(&password.chars().count()) {
        if let Ok(mut g) = HOTSPOT.lock() {
            g.said = "Network name needs 1–32 characters and password needs 8–63 characters.".into();
        }
        return panel::invalidate_panel();
    }
    with_hotspot(move || {
        let set = || -> windows::core::Result<Result<String, String>> {
            let m = tether().ok_or_else(windows::core::Error::empty)?;
            let c = m.GetCurrentAccessPointConfiguration()?;
            c.SetSsid(&HSTRING::from(trimmed.as_str()))?;
            c.SetPassphrase(&HSTRING::from(password.as_str()))?;
            if let Some(b) = band {
                let target_band = match b {
                    1 => TetheringWiFiBand::TwoPointFourGigahertz,
                    2 => TetheringWiFiBand::FiveGigahertz,
                    _ => TetheringWiFiBand::Auto,
                };
                if b == 0 || c.IsBandSupported(target_band).unwrap_or(false) {
                    let _ = c.SetBand(target_band);
                } else {
                    return Ok(Err("Selected Wi-Fi band is not supported by this wireless adapter.".into()));
                }
            }
            if !wait(&m.ConfigureAccessPointAsync(&c)?, Duration::from_secs(15)) {
                return Ok(Err("Timed out waiting for Windows to save hotspot settings.".into()));
            }
            // Verify the persisted configuration matches what we asked Windows to save.
            let verify = m.GetCurrentAccessPointConfiguration()?;
            let got_ssid = verify.Ssid().map(|s| s.to_string_lossy()).unwrap_or_default();
            let got_pass = verify.Passphrase().map(|s| s.to_string_lossy()).unwrap_or_default();
            if got_ssid == trimmed && got_pass == password {
                Ok(Ok("Saved".into()))
            } else {
                Ok(Err("Windows rejected the new Mobile Hotspot settings.".into()))
            }
        };
        Some(match set() {
            Ok(Ok(ok)) => ok,
            Ok(Err(e)) => e,
            Err(_) => "Could not update Mobile Hotspot settings. Ensure Wi-Fi / internet sharing is available.".into(),
        })
    });
}
