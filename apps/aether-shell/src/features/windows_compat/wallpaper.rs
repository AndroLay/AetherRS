//! `IDesktopWallpaper` without Explorer. Wallpaper programs and scripts ask this class for the picture of the desktop;
//! Windows has it inside Explorer, so without Explorer they got an error. The answers come from the same settings
//! Windows itself uses. One picture is shown on all screens, so the screen in a request makes no difference.

use std::path::Path;

use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, COLORREF, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, GetSysColor, SetSysColors, COLOR_DESKTOP, DISPLAY_DEVICEW, HDC, HMONITOR,
    MONITORINFOEXW,
};
use windows::Win32::System::Com::{
    CoRegisterClassObject, CoTaskMemAlloc, IClassFactory, IClassFactory_Impl, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, IDesktopWallpaper_Impl, IShellItemArray, DESKTOP_SLIDESHOW_DIRECTION, DESKTOP_SLIDESHOW_OPTIONS,
    DESKTOP_SLIDESHOW_STATE, DESKTOP_WALLPAPER_POSITION, DSO_SHUFFLEIMAGES, DSS_ENABLED, DSS_SLIDESHOW, DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT,
    DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, EDD_GET_DEVICE_INTERFACE_NAME, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER,
};

use aether_core::screens::{self, Screen};
use aether_shell_core::media::screen_pictures;

use crate::log::log;
use crate::reg;
use crate::wide::{from_wide, to_wide_z};

const DESK: &str = r"Control Panel\Desktop";
const COLORS: &str = r"Control Panel\Colors";
const SHOW: &str = r"Control Panel\Personalization\Desktop Slideshow";
const WALLPAPERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";

/// (position, WallpaperStyle, TileWallpaper) as Windows writes them.
const POSITIONS: [(DESKTOP_WALLPAPER_POSITION, &str, &str); 6] = [
    (DWPOS_CENTER, "0", "0"),
    (DWPOS_TILE, "0", "1"),
    (DWPOS_STRETCH, "2", "0"),
    (DWPOS_FIT, "6", "0"),
    (DWPOS_FILL, "10", "0"),
    (DWPOS_SPAN, "22", "0"),
];

/// The position for the two values in the registry.
pub fn position(style: &str, tile: &str) -> DESKTOP_WALLPAPER_POSITION {
    let tile = if tile.trim() == "1" && style.trim() == "0" { "1" } else { "0" };
    POSITIONS.iter().find(|p| p.1 == style.trim() && p.2 == tile).map_or(DWPOS_FILL, |p| p.0)
}

/// "r g b" as Windows writes it.
pub fn color(s: &str) -> Option<u32> {
    let v: Vec<u32> = s.split_whitespace().filter_map(|p| p.parse::<u8>().ok().map(u32::from)).collect();
    (v.len() == 3).then(|| v[0] | v[1] << 8 | v[2] << 16)
}

/// A text the caller frees.
fn given(s: &str) -> Result<PWSTR> {
    let w = to_wide_z(s);
    // SAFETY: as many bytes as are copied; COM's memory, which the caller frees.
    unsafe {
        let p = CoTaskMemAlloc(w.len() * 2).cast::<u16>();
        if p.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        Ok(PWSTR(p))
    }
}

/// Every screen: the path of the device and where it is.
fn devices() -> Vec<(String, RECT)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the list below, alive for the whole enumeration.
        let out = unsafe { &mut *(l.0 as *mut Vec<(String, RECT)>) };
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: both structures say how large they are and live for the calls.
        unsafe {
            if GetMonitorInfoW(m, std::ptr::from_mut(&mut i).cast()).as_bool()
                && EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, EDD_GET_DEVICE_INTERFACE_NAME).as_bool()
            {
                out.push((from_wide(&d.DeviceID), i.monitorInfo.rcMonitor));
            }
        }
        true.into()
    }
    let mut out: Vec<(String, RECT)> = Vec::new();
    // SAFETY: the list lives for the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(std::ptr::from_mut(&mut out) as isize)) };
    out
}

fn wallpaper() -> String {
    let mut b = [0u16; 520];
    // SAFETY: the buffer is as long as it says.
    let _ = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, b.len() as u32, Some(b.as_mut_ptr().cast()), Default::default()) };
    from_wide(&b)
}

/// `None` = only draw it again.
fn show(path: Option<&str>) -> Result<()> {
    let path = path.map_or_else(wallpaper, str::to_string);
    let mut w = to_wide_z(&path);
    // SAFETY: the text ends with a zero and lives for the call.
    unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(w.as_mut_ptr().cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }
}

/// The place in `all` of the screen a program names. `None` = it means every screen.
fn place(device: &PCWSTR, all: &[Screen]) -> Result<Option<usize>> {
    if device.is_null() {
        return Ok(None);
    }
    // SAFETY: COM hands over a text that ends with a zero.
    let name = unsafe { device.to_string() }.unwrap_or_default();
    let at = devices().into_iter().find(|s| s.0.eq_ignore_ascii_case(&name)).map(|s| s.1);
    let n = at.and_then(|at| all.iter().position(|s| s.monitor == at));
    n.map(Some).ok_or_else(|| E_INVALIDARG.into())
}

#[implement(IDesktopWallpaper)]
struct Desk;

impl IDesktopWallpaper_Impl for Desk_Impl {
    fn SetWallpaper(&self, screen: &PCWSTR, picture: &PCWSTR) -> Result<()> {
        if picture.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: COM hands over a text that ends with a zero.
        let p = unsafe { picture.to_string() }.map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        if !p.is_empty() && !Path::new(&p).is_file() {
            return Err(windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult().into());
        }
        // One picture from now on: a slideshow would replace it again.
        let _ = reg::set_dword(WALLPAPERS, "BackgroundType", 0);
        let all = screens::all();
        match place(screen, &all)? {
            // The first picture there is counts for every screen.
            Some(n) if !p.is_empty() && !wallpaper().is_empty() => {
                screen_pictures::set(&all, n, &p);
                show(None)
            }
            _ => {
                screen_pictures::same_for_all(&p);
                show(Some(&p))
            }
        }
    }

    fn GetWallpaper(&self, screen: &PCWSTR) -> Result<PWSTR> {
        let (all, own) = (screens::all(), screen_pictures::load());
        match place(screen, &all)?.and_then(|n| own.of(&all, &all[n])) {
            Some(picture) => given(picture),
            None => given(&wallpaper()),
        }
    }

    fn GetMonitorDevicePathAt(&self, n: u32) -> Result<PWSTR> {
        devices().get(n as usize).map_or_else(|| Err(E_INVALIDARG.into()), |s| given(&s.0))
    }

    fn GetMonitorDevicePathCount(&self) -> Result<u32> {
        Ok(devices().len() as u32)
    }

    fn GetMonitorRECT(&self, id: &PCWSTR) -> Result<RECT> {
        if id.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: as above.
        let id = unsafe { id.to_string() }.unwrap_or_default();
        devices().iter().find(|s| s.0.eq_ignore_ascii_case(&id)).map(|s| s.1).ok_or_else(|| E_INVALIDARG.into())
    }

    fn SetBackgroundColor(&self, c: COLORREF) -> Result<()> {
        let (r, g, b) = (c.0 & 0xFF, c.0 >> 8 & 0xFF, c.0 >> 16 & 0xFF);
        reg::set_string(COLORS, "Background", &format!("{r} {g} {b}"));
        // SAFETY: one entry in each list.
        unsafe { SetSysColors(1, &COLOR_DESKTOP.0, &c) }
    }

    fn GetBackgroundColor(&self) -> Result<COLORREF> {
        // SAFETY: a plain question.
        let now = || unsafe { GetSysColor(COLOR_DESKTOP) };
        Ok(COLORREF(reg::get_string(COLORS, "Background").and_then(|s| color(&s)).unwrap_or_else(now)))
    }

    fn SetPosition(&self, p: DESKTOP_WALLPAPER_POSITION) -> Result<()> {
        let (_, style, tile) = POSITIONS.iter().find(|x| x.0 == p).ok_or_else(|| windows::core::Error::from(E_INVALIDARG))?;
        reg::set_string(DESK, "WallpaperStyle", style);
        reg::set_string(DESK, "TileWallpaper", tile);
        show(None)
    }

    fn GetPosition(&self) -> Result<DESKTOP_WALLPAPER_POSITION> {
        let get = |n| reg::get_string(DESK, n).unwrap_or_default();
        Ok(position(&get("WallpaperStyle"), &get("TileWallpaper")))
    }

    fn SetSlideshow(&self, _: Ref<'_, IShellItemArray>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetSlideshow(&self) -> Result<IShellItemArray> {
        Err(E_NOTIMPL.into())
    }

    fn SetSlideshowOptions(&self, o: DESKTOP_SLIDESHOW_OPTIONS, tick: u32) -> Result<()> {
        let _ = reg::set_dword(SHOW, "Shuffle", u32::from(o.0 & DSO_SHUFFLEIMAGES.0 != 0));
        let _ = reg::set_dword(SHOW, "Interval", tick.max(10_000));
        crate::features::wallpaper::slideshow::slideshow_refresh();
        Ok(())
    }

    fn GetSlideshowOptions(&self, o: *mut DESKTOP_SLIDESHOW_OPTIONS, tick: *mut u32) -> Result<()> {
        if o.is_null() || tick.is_null() {
            return Err(E_POINTER.into());
        }
        let shuffle = reg::get_dword(SHOW, "Shuffle").unwrap_or(0) != 0;
        // SAFETY: both checked; COM gives places for one value each.
        unsafe {
            *o = if shuffle { DSO_SHUFFLEIMAGES } else { DESKTOP_SLIDESHOW_OPTIONS(0) };
            *tick = reg::get_dword(SHOW, "Interval").unwrap_or(1_800_000);
        }
        Ok(())
    }

    fn AdvanceSlideshow(&self, _: &PCWSTR, _: DESKTOP_SLIDESHOW_DIRECTION) -> Result<()> {
        crate::features::wallpaper::slideshow::slideshow_next();
        Ok(())
    }

    fn GetStatus(&self) -> Result<DESKTOP_SLIDESHOW_STATE> {
        let on = reg::get_dword(WALLPAPERS, "BackgroundType") == Some(2);
        Ok(DESKTOP_SLIDESHOW_STATE(DSS_ENABLED.0 | if on { DSS_SLIDESHOW.0 } else { 0 }))
    }

    fn Enable(&self, on: BOOL) -> Result<()> {
        // Off = only the color. The picture's path is forgotten by Windows as well.
        if on.as_bool() { show(None) } else { show(Some("")) }
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, id: *const GUID, out: *mut *mut std::ffi::c_void) -> Result<()> {
        if out.is_null() || id.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: checked; a failed request leaves nothing in it.
        unsafe { *out = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let d: IDesktopWallpaper = Desk.into();
        // SAFETY: COM's own rules for this call; `query` counts the reference it gives.
        unsafe { d.query(id, out).ok() }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Offers the class to other programs. On a thread with COM; the number takes it back (`CoRevokeClassObject`).
pub fn offer() -> Option<u32> {
    let f: IClassFactory = Factory.into();
    // SAFETY: our own factory, kept by COM until it is taken back.
    match unsafe { CoRegisterClassObject(&DesktopWallpaper, &f, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) } {
        Ok(n) => Some(n),
        Err(e) => {
            log(&format!("wallpaper for other programs: not offered, 0x{:08X}", e.code().0 as u32));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_those_of_windows() {
        assert_eq!(position("10", "0"), DWPOS_FILL);
        assert_eq!(position("0", "1"), DWPOS_TILE);
        assert_eq!(position("0", "0"), DWPOS_CENTER);
        assert_eq!(position("22", "0"), DWPOS_SPAN);
        assert_eq!(position("", ""), DWPOS_FILL);
    }

    #[test]
    fn colors_are_read_and_nonsense_is_not() {
        assert_eq!(color("1 2 3"), Some(0x0003_0201));
        assert_eq!(color("300 2 3"), None);
        assert_eq!(color(""), None);
    }
}
