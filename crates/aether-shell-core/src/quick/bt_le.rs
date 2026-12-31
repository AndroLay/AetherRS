//! Bluetooth Low Energy: finding, pairing and removing devices that the older interface does not know.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DevicePairingKinds, DevicePairingRequestedEventArgs,
    DevicePairingResultStatus, DeviceUnpairingResultStatus, DeviceWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows::core::HSTRING;

use crate::quick::{bt_ask, panel};
use crate::quick::bt_ask::{BtAuthKind, BtDevice};
use crate::quick::winrt::{beside, Ready, wait};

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
        glyph: bt_ask::bt_glyph_for_class(0, &name),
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
        panel::invalidate_panel();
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
        panel::invalidate_panel();
        Ok(())
    });
    if w.Added(&heard).is_err() || w.Start().is_err() {
        return;
    }
    let from = Instant::now();
    while from.elapsed() < time && bt_ask::bt_is_scanning() {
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
                bt_ask::bt_show_code(&who, code);
                a.Accept()
            }
            DevicePairingKinds::ConfirmPinMatch => {
                if bt_ask::bt_ask(&who, BtAuthKind::NumericCompare, code).is_some() {
                    a.Accept()
                } else {
                    Ok(())
                }
            }
            DevicePairingKinds::ProvidePin => match bt_ask::bt_ask(&who, BtAuthKind::LegacyPin, None) {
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
