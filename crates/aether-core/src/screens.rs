//! The screens of this PC, and a number for each that stays the same when others come and go.

use std::sync::Mutex;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, MonitorFromRect, DISPLAY_DEVICEW, HDC, HMONITOR, MONITORINFO,
    MONITORINFOEXW, MONITOR_DEFAULTTONULL,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY, SM_CXSCREEN, SM_CYSCREEN};

use crate::few::SortFew;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub monitor: RECT,
    /// Without the taskbar.
    pub work: RECT,
    pub primary: bool,
}

unsafe extern "system" fn each(screen: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the Vec of `all`, alive for the whole enumeration.
    let list = unsafe { &mut *(list.0 as *mut Vec<Screen>) };
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: the structure says how large it is.
    if unsafe { GetMonitorInfoW(screen, &mut i) }.as_bool() {
        list.push(Screen { monitor: i.rcMonitor, work: i.rcWork, primary: i.dwFlags & MONITORINFOF_PRIMARY != 0 });
    }
    true.into()
}

/// Every screen: the main one first, then from left to right and down. Never empty.
pub fn all() -> Vec<Screen> {
    let mut list: Vec<Screen> = Vec::with_capacity(4);
    // SAFETY: the list lives for the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut list as isize)) };
    if list.is_empty() {
        // SAFETY: plain queries.
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN).max(640), GetSystemMetrics(SM_CYSCREEN).max(480)) };
        let r = RECT { left: 0, top: 0, right: w, bottom: h };
        list.push(Screen { monitor: r, work: r, primary: true });
    }
    list.sort_few_by(|a, b| {
        let side = |s: &Screen| (s.monitor.left, s.monitor.top);
        b.primary.cmp(&a.primary).then_with(|| side(a).cmp(&side(b)))
    });
    list
}

/// Up to here a number means the place in `all`, counted from 1, as in older settings.
const PLACES: i32 = 99;

/// The numbers found so far: which screen, where it is, and its number.
static KNOWN: Mutex<Vec<(isize, RECT, i32)>> = Mutex::new(Vec::new());

/// Screens were plugged in, taken away, or moved: ask Windows again.
pub fn forget() {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The number of a screen, made from what Windows calls the device: its upper half is the model, the lower one says
/// which of them. 0 = Windows has no name for it. Nothing about the device can be read back from it.
pub fn key(at: &Screen) -> i32 {
    // SAFETY: plain query.
    let screen = unsafe { MonitorFromRect(&at.monitor, MONITOR_DEFAULTTONULL) };
    let same = |k: &&(isize, RECT, i32)| k.0 == screen.0 as isize && k.1 == at.monitor;
    if let Some(k) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().find(same) {
        return k.2;
    }
    let number = device(screen).map_or(0, |d| number(&d));
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).push((screen.0 as isize, at.monitor, number));
    number
}

/// The name Windows gives this screen, for its own interfaces. Not for a log or a report.
pub fn device_of(at: &Screen) -> Option<String> {
    // SAFETY: plain query.
    device(unsafe { MonitorFromRect(&at.monitor, MONITOR_DEFAULTTONULL) })
}

/// `\\?\DISPLAY#<model>#<connection>#{...}`
fn device(screen: HMONITOR) -> Option<String> {
    let mut i = MONITORINFOEXW::default();
    i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    // SAFETY: both structures say how large they are and live for the calls.
    let ok = unsafe {
        GetMonitorInfoW(screen, (&raw mut i).cast()).as_bool()
            && EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, EDD_GET_DEVICE_INTERFACE_NAME).as_bool()
    };
    let end = d.DeviceID.iter().position(|&c| c == 0).unwrap_or(d.DeviceID.len());
    (ok && end > 0).then(|| String::from_utf16_lossy(&d.DeviceID[..end]))
}

/// The number for the name Windows gives a device.
pub fn number(device: &str) -> i32 {
    let half = |s: &str| {
        let h = s.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193));
        (h ^ (h >> 16)) & 0xffff
    };
    // Never 0 above, so that it is always larger than a place.
    let model = (half(device.split('#').nth(1).unwrap_or(device)) & 0x7fff).max(1);
    (model << 16 | half(device)) as i32
}

/// The screen a setting means: by its place, or by its own number. The same model at another connection counts too when
/// there is only one of them. `None` = it isn't connected.
pub fn find(list: &[Screen], wanted: i32) -> Option<Screen> {
    match wanted {
        ..=0 => None,
        1..=PLACES => list.get(wanted as usize - 1).copied(),
        _ => which(&list.iter().map(key).collect::<Vec<_>>(), wanted).map(|n| list[n]),
    }
}

fn which(keys: &[i32], wanted: i32) -> Option<usize> {
    keys.iter().position(|&k| k == wanted).or_else(|| {
        let mut alike = (0..keys.len()).filter(|&n| keys[n] >> 16 == wanted >> 16);
        alike.next().filter(|_| alike.next().is_none())
    })
}

/// What to write down for the screen at this place of the list, so that `find` knows it again.
pub fn note(list: &[Screen], place: usize) -> i32 {
    match list.get(place).map_or(0, key) {
        0 => place as i32 + 1,
        // Two that Windows can't tell apart: only the place is left.
        k if list.iter().filter(|s| key(s) == k).count() > 1 => place as i32 + 1,
        k => k,
    }
}

/// Effective DPI of the monitor under the mouse cursor (falls back to `GetDpiForSystem`, at least 96).
pub fn cursor_dpi() -> u32 {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    // SAFETY: `pt` is a valid stack-allocated `POINT` out-parameter.
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        // SAFETY: `MonitorFromPoint` accepts any screen coordinate and returns a valid nearest `HMONITOR`.
        let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
        let (mut dx, mut dy) = (0u32, 0u32);
        // SAFETY: `mon` came from `MonitorFromPoint` and `dx`/`dy` are valid stack out-parameters.
        if unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) }.is_ok() && dx >= 96 {
            return dx;
        }
    }
    // SAFETY: `GetDpiForSystem` takes no pointers and is always safe to call.
    unsafe { GetDpiForSystem() }.max(96)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_known_again_at_another_connection() {
        let at = |model: &str, uid: u32| number(&format!(r"\\?\DISPLAY#{model}#5&2f1b&0&UID{uid}#{{e6f07b5f}}"));
        let (a, b, c) = (at("DELA0F5", 1), at("GSM5B08", 2), at("DELA0F5", 3));
        assert!([a, b, c].iter().all(|k| *k > PLACES));
        assert_eq!(a, number(&format!(r"\\?\display#dela0f5#5&2F1B&0&uid{}#{{E6F07B5F}}", 1)));
        assert_eq!(which(&[b, a], a), Some(1), "the order does not matter");
        assert_eq!(which(&[b, c], a), Some(1), "the same model elsewhere");
        assert_eq!(which(&[a, c], c), Some(1), "two of one model");
        assert_eq!(which(&[a, c], at("DELA0F5", 9)), None, "one of two: not a guess");
        assert_eq!(which(&[b], a), None);
    }

    #[test]
    fn older_settings_mean_the_place() {
        let r = |left| RECT { left, top: 0, right: left + 100, bottom: 100 };
        let list = [0, 100].map(|x| Screen { monitor: r(x), work: r(x), primary: x == 0 });
        assert_eq!(find(&list, 2), Some(list[1]));
        assert_eq!(find(&list, 3), None);
        assert_eq!(find(&list, 0), None);
    }
}
