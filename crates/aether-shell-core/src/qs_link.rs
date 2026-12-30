//! Quick Settings: what Windows only offers through its newer interfaces. Bluetooth Low Energy devices (mice, keyboards, many
//! earbuds and watches; the older interface in qs_ops.rs does not see them) and the mobile hotspot. Everything here waits
//! for Windows, so it runs on threads of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DevicePairingKinds, DevicePairingRequestedEventArgs, DevicePairingResultStatus, DeviceUnpairingResultStatus,
    DeviceWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::NetworkInformation;
use windows::Networking::NetworkOperators::{
    NetworkOperatorTetheringManager, TetheringOperationStatus, TetheringOperationalState, TetheringWiFiBand,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use crate::qs_ops::{self, BtAuthKind, BtDevice};

fn async_status<T: Interface>(op: &T) -> i32 {
    use std::ffi::c_void;
    use windows::core::{IUnknown, GUID, HRESULT};
    type QueryFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    type StatusFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
    const IID_IASYNCINFO: GUID = GUID::from_u128(0x00000036_0000_0000_c000_000000000046);
    let mut info: *mut c_void = std::ptr::null_mut();
    unsafe {
        let vtbl = *(op.as_raw() as *const *const *const c_void);
        let query: QueryFn = std::mem::transmute(*vtbl.add(0));
        if query(op.as_raw(), &IID_IASYNCINFO, &mut info).is_err() || info.is_null() {
            return 3;
        }
        let info = IUnknown::from_raw(info);
        let ivtbl = *(info.as_raw() as *const *const *const c_void);
        let get_status: StatusFn = std::mem::transmute(*ivtbl.add(7));
        let mut status: i32 = 3;
        let _ = get_status(info.as_raw(), &mut status);
        status
    }
}

/// Windows' newer interfaces need this once per thread.
struct Ready;
impl Ready {
    fn new() -> Option<Self> {
        // SAFETY: balanced by `drop` on the same thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok().then_some(Self)
    }
}
impl Drop for Ready {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe { RoUninitialize() };
    }
}

fn wait<T: Interface>(op: &T, most: Duration) -> bool {
    let from = Instant::now();
    loop {
        match async_status(op) {
            1 => return true,
            s if s >= 2 => return false,
            _ if from.elapsed() > most => return false,
            _ => std::thread::sleep(Duration::from_millis(15)),
        }
    }
}

fn beside(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().name(name.into()).stack_size(512 * 1024).spawn(work).is_ok()
}

// ---------------------------------------------------------------- Bluetooth Low Energy

static LE: Mutex<Vec<BtDevice>> = Mutex::new(Vec::new());
static READING: AtomicBool = AtomicBool::new(false);

pub fn le_devices() -> Vec<BtDevice> {
    LE.lock().map(|g| g.clone()).unwrap_or_default()
}

fn device(d: &DeviceInformation, paired: bool, connected: bool) -> Option<BtDevice> {
    let name = d.Name().ok()?.to_string_lossy().trim().to_string();
    // Without a name it is a beacon or a tag nobody could recognize.
    (!name.is_empty()).then(|| BtDevice {
        address: 0,
        cod: 0,
        glyph: qs_ops::bt_glyph_for_class(0, &name),
        name,
        connected,
        remembered: paired,
        le: d.Id().map(|i| i.to_string_lossy()).unwrap_or_default(),
    })
}

fn all(selector: windows::core::Result<HSTRING>) -> Vec<DeviceInformation> {
    let Ok(op) = selector.and_then(|s| DeviceInformation::FindAllAsyncAqsFilter(&s)) else { return Vec::new() };
    if !wait(&op, Duration::from_secs(5)) {
        return Vec::new();
    }
    let Ok(l) = op.GetResults() else { return Vec::new() };
    (0..l.Size().unwrap_or(0)).filter_map(|i| l.GetAt(i).ok()).collect()
}

fn read_paired() {
    let on: Vec<String> = all(BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected))
        .iter()
        .filter_map(|d| d.Id().ok().map(|i| i.to_string_lossy()))
        .collect();
    let list: Vec<BtDevice> = all(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true))
        .iter()
        .filter_map(|d| device(d, true, d.Id().is_ok_and(|i| on.contains(&i.to_string_lossy()))))
        .collect();
    if let Ok(mut g) = LE.lock() {
        // What the search has found stays until the next one.
        g.retain(|d| !d.remembered && !list.iter().any(|p| p.name == d.name));
        g.extend(list);
    }
}

/// Read again which devices are paired and connected.
pub fn le_refresh() {
    if READING.swap(true, Ordering::SeqCst) {
        return;
    }
    let ok = beside("qs-le", || {
        if let Some(_r) = Ready::new() {
            read_paired();
        }
        READING.store(false, Ordering::SeqCst);
        qs_ops::invalidate_panel();
    });
    if !ok {
        READING.store(false, Ordering::SeqCst);
    }
}

/// Look for devices that can be paired, for so long. Each one appears in the list when it is heard. Runs on the caller's thread.
pub fn le_search(time: Duration) {
    let Some(_r) = Ready::new() else { return };
    if let Ok(mut g) = LE.lock() {
        g.retain(|d| d.remembered);
    }
    let Ok(w) = BluetoothLEDevice::GetDeviceSelectorFromPairingState(false).and_then(|s| DeviceInformation::CreateWatcherAqsFilter(&s)) else { return };
    let heard = TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(|_, d| {
        let Some(new) = d.as_ref().and_then(|d| device(d, false, false)) else { return Ok(()) };
        if let Ok(mut g) = LE.lock() {
            if g.len() < 40 && !g.iter().any(|x| x.le == new.le || x.name == new.name) {
                g.push(new);
            }
        }
        qs_ops::invalidate_panel();
        Ok(())
    });
    if w.Added(&heard).is_err() || w.Start().is_err() {
        return;
    }
    let from = Instant::now();
    while from.elapsed() < time && qs_ops::bt_is_scanning() {
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = w.Stop();
}

fn open_device(id: &str) -> Option<DeviceInformation> {
    let op = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id)).ok()?;
    wait(&op, Duration::from_secs(8)).then(|| op.GetResults().ok()).flatten()
}

/// Pair a Classic/Dual-Mode Bluetooth device by its 48-bit address using Windows' modern WinRT
/// `BluetoothDevice::FromBluetoothAddressAsync` + `DeviceInformationCustomPairing` stack.
/// Works seamlessly for Xbox/DualSense/DualShock/Switch wireless controllers, headsets, keyboards,
/// phones, and PIN/password devices.
pub fn classic_pair_by_address(address: u64, name: &str) -> Result<(), String> {
    let _r = Ready::new().ok_or("Bluetooth can't be reached")?;
    let op = BluetoothDevice::FromBluetoothAddressAsync(address)
        .map_err(|_| "Could not open Bluetooth device".to_string())?;
    if !wait(&op, Duration::from_secs(10)) {
        return Err("Bluetooth device did not respond".into());
    }
    let btd = op.GetResults().map_err(|_| "Bluetooth device unavailable".to_string())?;
    let dev = btd.DeviceInformation().map_err(|_| "Bluetooth device info unavailable".to_string())?;
    pair_device_info(&dev, name)
}

/// Pair a device. Asks in the panel (or a Win32 dialog when paired from Settings) when a PIN/code is needed.
pub fn le_pair(id: &str, name: &str) -> Result<(), String> {
    let _r = Ready::new().ok_or("Bluetooth can't be reached")?;
    let dev = open_device(id).ok_or("The device is not there any more")?;
    pair_device_info(&dev, name)
}

fn pair_device_info(dev: &DeviceInformation, name: &str) -> Result<(), String> {
    let pairing_info = dev.Pairing().map_err(|_| "This device can't be paired".to_string())?;
    if pairing_info.IsPaired().unwrap_or(false) {
        return Ok(());
    }
    let pairing = pairing_info.Custom().map_err(|_| "This device can't be paired".to_string())?;
    let who = name.to_string();
    let asked = TypedEventHandler::<DeviceInformationCustomPairing, DevicePairingRequestedEventArgs>::new(move |_, a| {
        let Some(a) = a.as_ref() else { return Ok(()) };
        // Hold a WinRT deferral while waiting for user PIN/passkey confirmation so Windows never drops the request.
        let deferral = a.GetDeferral().ok();
        let code = a.Pin().map(|p| p.to_string_lossy()).ok();
        let res = match a.PairingKind()? {
            DevicePairingKinds::DisplayPin => {
                qs_ops::bt_show_code(&who, code);
                a.Accept()
            }
            DevicePairingKinds::ConfirmPinMatch => {
                if qs_ops::bt_ask(&who, BtAuthKind::NumericCompare, code).is_some() {
                    a.Accept()
                } else {
                    Ok(())
                }
            }
            DevicePairingKinds::ProvidePin => match qs_ops::bt_ask(&who, BtAuthKind::LegacyPin, None) {
                Some(pin) => a.AcceptWithPin(&HSTRING::from(&*pin)),
                None => Ok(()),
            },
            DevicePairingKinds::ConfirmOnly => a.Accept(),
            _ => a.Accept(),
        };
        if let Some(d) = deferral {
            let _ = d.Complete();
        }
        res
    });
    let failed = |_| "This device can't be paired".to_string();
    let token = pairing.PairingRequested(&asked).map_err(failed)?;
    let kinds = DevicePairingKinds::ConfirmOnly
        | DevicePairingKinds::DisplayPin
        | DevicePairingKinds::ProvidePin
        | DevicePairingKinds::ConfirmPinMatch;
    let op = pairing.PairAsync(kinds).map_err(failed)?;
    let done = wait(&op, Duration::from_secs(75));
    let _ = pairing.RemovePairingRequested(token);
    let status = if done { op.GetResults().and_then(|r| r.Status()).ok() } else { None };
    match status {
        Some(DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired) => Ok(()),
        Some(DevicePairingResultStatus::PairingCanceled | DevicePairingResultStatus::RejectedByHandler) => Err("Pairing was canceled".into()),
        Some(DevicePairingResultStatus::AuthenticationTimeout) | None => Err("The device did not answer in time".into()),
        Some(DevicePairingResultStatus::InvalidCeremonyData) => Err("Incorrect PIN or passkey. Try again".into()),
        Some(_) => Err("Pairing failed. Put the device in pairing mode and try again".into()),
    }
}

pub fn le_unpair(id: &str) -> bool {
    let Some(_r) = Ready::new() else { return false };
    let Some(p) = open_device(id).and_then(|d| d.Pairing().ok()) else { return false };
    let Ok(op) = p.UnpairAsync() else { return false };
    wait(&op, Duration::from_secs(15)) && matches!(op.GetResults().and_then(|r| r.Status()), Ok(DeviceUnpairingResultStatus::Unpaired | DeviceUnpairingResultStatus::AlreadyUnpaired))
}

// ---------------------------------------------------------------- mobile hotspot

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
        qs_ops::invalidate_panel();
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
        return qs_ops::invalidate_panel();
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
