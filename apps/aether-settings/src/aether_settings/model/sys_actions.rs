//! System control actions: power plans, display metrics, master audio mute, wireless radios, and shell open.

use crate::aether_settings::model::kinds::LiveSwitch;
use crate::wide::{pcw, to_wide_z};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicU8, Ordering::SeqCst};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use crate::aether_settings::model::backup::backup_file_path;
use std::path::{Path, PathBuf};
pub fn parse_active_power_plan(raw: &str) -> Option<String> {
    let start = raw.find('(')?;
    let end = raw[start + 1..].find(')')?;
    let name = raw[start + 1..start + 1 + end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Battery line for the settings row; `None` on a PC without a battery.
pub fn battery_text() -> Option<String> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut sps = SYSTEM_POWER_STATUS::default();
    // SAFETY: sps lives for the call.
    if unsafe { GetSystemPowerStatus(&mut sps) }.is_err() || sps.BatteryFlag == 128 || sps.BatteryLifePercent > 100 {
        return None;
    }
    let ac = if sps.ACLineStatus == 1 { "plugged in" } else { "on battery" };
    Some(format!("{}%, {ac}", sps.BatteryLifePercent))
}

pub(crate) fn set_power_plan(plan: &str) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (guid, label) = match plan {
        "high" => ("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", "High performance"),
        "saver" => ("a1841308-3541-4fab-bc81-f71556f20b4a", "Power saver"),
        _ => ("381b4222-f694-41f0-9685-ff5bb260df2e", "Balanced"),
    };
    let run = |args: &[&str]| std::process::Command::new("powercfg").args(args).creation_flags(CREATE_NO_WINDOW).output();
    let activate = |g: &str| run(&["/setactive", g]).is_ok_and(|o| o.status.success());
    // Some PCs have this plan under another ID, so look it up by name when the standard ID fails.
    let ok = activate(guid)
        || run(&["/list"]).ok().is_some_and(|o| {
            let list = String::from_utf8_lossy(&o.stdout).into_owned();
            list.lines()
                .find(|l| l.contains(&format!("({label})")))
                .and_then(|l| l.split_whitespace().find(|w| w.len() == 36 && w.matches('-').count() == 4))
                .is_some_and(|g| activate(g))
        });
    if ok {
        format!("Power mode: {label}")
    } else {
        format!("This PC doesn't offer {label}")
    }
}

/// Main screen for the settings row: size, refresh rate, and scaling.
pub fn display_text() -> String {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool();
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
    let pct = (dpi * 100) / 96;
    if ok {
        format!("{} \u{00D7} {}, {} Hz, {pct}% scaling", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency)
    } else {
        format!("{pct}% scaling")
    }
}

/// Live state of a radio or the speaker, kept up to date in the background so painting never waits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quick {
    Unknown = 0,
    Off = 1,
    On = 2,
    /// No such adapter or speaker on this PC.
    Missing = 3,
}

static QUICK: [AtomicU8; 3] = [const { AtomicU8::new(0) }; 3];
static QUICK_BUSY: AtomicBool = AtomicBool::new(false);
static QUICK_AT: AtomicU64 = AtomicU64::new(0);
static QUICK_WND: AtomicIsize = AtomicIsize::new(0);

fn quick_index(sw: LiveSwitch) -> Option<usize> {
    match sw {
        LiveSwitch::Wifi => Some(0),
        LiveSwitch::Bluetooth => Some(1),
        LiveSwitch::Sound => Some(2),
        _ => None,
    }
}

/// The window to repaint when a state changes.
pub fn quick_window(h: HWND) {
    QUICK_WND.store(h.0 as isize, SeqCst);
}

/// Known state; starts a background read when the last one is older than 1.5 seconds. `None` for other switches.
pub fn quick_state(sw: LiveSwitch) -> Option<Quick> {
    let i = quick_index(sw)?;
    // SAFETY: GetTickCount64 has no preconditions.
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    if now.saturating_sub(QUICK_AT.load(SeqCst)) > 1500 {
        quick_run(None);
    }
    Some(match QUICK[i].load(SeqCst) {
        1 => Quick::Off,
        2 => Quick::On,
        3 => Quick::Missing,
        _ => Quick::Unknown,
    })
}

/// Switch a radio or the speaker; the row shows the wish at once, then what Windows really did.
pub(crate) fn quick_set(sw: LiveSwitch, on: bool) -> String {
    let Some(i) = quick_index(sw) else { return String::new() };
    let name = ["Wi-Fi", "Bluetooth", "Sound"][i];
    if QUICK[i].load(SeqCst) == Quick::Missing as u8 {
        return format!("{name}: not found on this PC");
    }
    QUICK[i].store(if on { Quick::On } else { Quick::Off } as u8, SeqCst);
    quick_run(Some((i, on)));
    format!("{name}: {}", if on { "on" } else { "off" })
}

/// Read all three states on a worker thread, after applying `change`.
fn quick_run(change: Option<(usize, bool)>) {
    // a change always runs; a plain read is skipped while another one is going on
    if change.is_none() && QUICK_BUSY.swap(true, SeqCst) {
        return;
    }
    let work = move || {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        // SAFETY: paired with CoUninitialize below on this thread; every COM object is dropped in between.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let radios = quick_radios(change);
        let now = [radios[0], radios[1], quick_sound(change)];
        if com {
            unsafe { CoUninitialize() };
        }
        let mut new = false;
        for (slot, v) in QUICK.iter().zip(now) {
            new |= slot.swap(v as u8, SeqCst) != v as u8;
        }
        // SAFETY: GetTickCount64 has no preconditions; InvalidateRect accepts a stale window handle.
        unsafe {
            QUICK_AT.store(windows::Win32::System::SystemInformation::GetTickCount64(), SeqCst);
            QUICK_BUSY.store(false, SeqCst);
            let h = QUICK_WND.load(SeqCst);
            if (new || change.is_some()) && h != 0 {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(HWND(h as *mut _)), None, false);
            }
        }
    };
    if std::thread::Builder::new().name("quick-state".into()).spawn(work).is_err() {
        QUICK_BUSY.store(false, SeqCst);
    }
}

fn quick_radios(change: Option<(usize, bool)>) -> [Quick; 2] {
    use windows::Devices::Radios::{Radio, RadioKind, RadioState};
    let mut out = [Quick::Missing; 2];
    let Ok(list) = Radio::GetRadiosAsync().and_then(|op| op.get()) else { return out };
    for r in list {
        let i = match r.Kind() {
            Ok(RadioKind::WiFi) => 0,
            Ok(RadioKind::Bluetooth) => 1,
            _ => continue,
        };
        if let Some((_, on)) = change.filter(|c| c.0 == i) {
            let want = if on { RadioState::On } else { RadioState::Off };
            let _ = r.SetStateAsync(want).and_then(|op| op.get());
        }
        out[i] = if r.State() == Ok(RadioState::On) { Quick::On } else { Quick::Off };
    }
    out
}

fn quick_sound(change: Option<(usize, bool)>) -> Quick {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    // SAFETY: plain COM calls on this thread; the null event context is allowed.
    let muted = unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|en| en.GetDefaultAudioEndpoint(eRender, eConsole))
            .and_then(|dev| dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
            .and_then(|vol| {
                if let Some((_, on)) = change.filter(|c| c.0 == 2) {
                    let _ = vol.SetMute(!on, std::ptr::null());
                }
                vol.GetMute()
            })
    };
    match muted {
        Ok(m) if m.as_bool() => Quick::Off,
        Ok(_) => Quick::On,
        Err(_) => Quick::Missing,
    }
}

pub(crate) fn open(target: &str) {
    let f = to_wide_z(target);
    // SAFETY: NUL-terminated strings live for the duration of the call.
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None::<HWND>,
            w!("open"),
            pcw(&f),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

/// Starts a program of ours by its file name, or opens an address or a page of Windows.
pub(crate) fn launch_target(target: &str) -> String {
    if target.ends_with(".exe") {
        let exe = crate::aether_settings::model::store::install_dir().join(target);
        if exe.is_file() {
            let _ = std::process::Command::new(exe).spawn();
            return format!("Opened {target}");
        }
    }
    if !crate::shell_ipc::ask_shell_open(target) {
        open(target);
    }
    format!("Opened {target}")
}

/// Path inside the user's Desktop folder for exports/presets.
pub fn backup_file_path_desktop(file_name: &str) -> PathBuf {
    backup_file_path().parent().unwrap_or_else(|| Path::new(".")).join(file_name)
}
