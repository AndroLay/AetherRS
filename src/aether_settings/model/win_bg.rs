//! Two-way Windows Personalization synchronization (Wallpaper, Solid color, Slideshow, Fit mode).

use crate::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;

use super::proc_ctrl::notify_shell;
use super::schema::{BG_FIT_OPTS, BG_INTERVAL_OPTS, BG_SOLID_OPTS, BG_TYPE_OPTS, POWER_PLAN_OPTS, LiveChoiceId};
pub(super) const WIN_WALLPAPERS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";
pub(super) const WIN_SLIDESHOW_KEY: &str = r"Control Panel\Personalization\Desktop Slideshow";
const WIN_DESK_KEY: &str = r"Control Panel\Desktop";
const WIN_COLORS_KEY: &str = r"Control Panel\Colors";

fn apply_windows_wallpaper(path: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
    };
    let mut wz = crate::wide::to_wide_z(path);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wz.as_mut_ptr() as *mut std::ffi::c_void),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
    }
}

fn apply_solid_color_rgb(rgb_str: &str) {
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Gdi::{SetSysColors, COLOR_DESKTOP};
    let mut c = [15u8, 17u8, 23u8];
    for (i, part) in rgb_str.split_whitespace().take(3).enumerate() {
        if let Ok(v) = part.parse::<u8>() {
            c[i] = v;
        }
    }
    crate::reg::set_string(WIN_COLORS_KEY, "Background", &format!("{} {} {}", c[0], c[1], c[2]));
    let col = COLORREF((c[0] as u32) | ((c[1] as u32) << 8) | ((c[2] as u32) << 16));
    let elem = [COLOR_DESKTOP.0];
    let vals = [col];
    unsafe {
        let _ = SetSysColors(1, elem.as_ptr(), vals.as_ptr());
    }
}

/// GUID (lowercase, no braces) and display name of the active Windows power plan.
fn active_power_plan() -> Option<(String, String)> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::System::Power::{PowerGetActiveScheme, PowerReadFriendlyName};
    let mut p: *mut windows::core::GUID = std::ptr::null_mut();
    // SAFETY: Windows allocates the GUID with LocalAlloc; it is copied, then freed once. The name buffer
    // and its size in bytes match.
    unsafe {
        if PowerGetActiveScheme(None, &mut p).0 != 0 || p.is_null() {
            return None;
        }
        let g = *p;
        let _ = LocalFree(Some(HLOCAL(p as _)));
        let mut buf = [0u16; 256];
        let mut n = (buf.len() * 2) as u32;
        let ok = PowerReadFriendlyName(None, Some(&g), None, None, Some(buf.as_mut_ptr() as *mut u8), &mut n).0 == 0;
        let name = if ok { crate::wide::from_wide(&buf) } else { String::new() };
        Some((format!("{g:?}").to_ascii_lowercase(), name))
    }
}

/// Name of the active power plan, for plans the list doesn't have.
pub fn active_power_plan_name() -> String {
    active_power_plan().map(|(_, n)| n).filter(|n| !n.is_empty()).unwrap_or_else(|| "Custom plan".into())
}

/// Read the active option index for a live Windows Personalization HKCU Registry choice.
pub fn live_choice_state(id: LiveChoiceId) -> usize {
    match id {
        LiveChoiceId::Power(v) => super::power::power_index(v.opts(), super::power::power_value(v)),
        LiveChoiceId::BackgroundType => {
            let t = crate::reg::get_dword(WIN_WALLPAPERS_KEY, "BackgroundType").unwrap_or(0);
            BG_TYPE_OPTS.iter().position(|(v, _)| v.parse::<u32>().ok() == Some(t)).unwrap_or(0)
        }
        LiveChoiceId::WallpaperFit => {
            let st = crate::reg::get_string(WIN_DESK_KEY, "WallpaperStyle")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(10);
            let tile = crate::reg::get_string(WIN_DESK_KEY, "TileWallpaper")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0);
            let eff = if st == 0 && tile == 1 { -1 } else { st };
            BG_FIT_OPTS.iter().position(|(v, _)| v.parse::<i32>().ok() == Some(eff)).unwrap_or(0)
        }
        LiveChoiceId::SolidBgColor => {
            let cur = crate::reg::get_string(WIN_COLORS_KEY, "Background").unwrap_or_default();
            BG_SOLID_OPTS.iter().position(|(v, _)| *v == cur.trim()).unwrap_or(BG_SOLID_OPTS.len())
        }
        LiveChoiceId::SlideshowInterval => {
            let ms = crate::reg::get_dword(WIN_SLIDESHOW_KEY, "Interval").unwrap_or(1_800_000);
            // Pick closest preset interval.
            BG_INTERVAL_OPTS
                .iter()
                .enumerate()
                .min_by_key(|(_, (v, _))| {
                    let target = v.parse::<u64>().unwrap_or(1_800_000);
                    target.abs_diff(u64::from(ms))
                })
                .map_or(2, |(i, _)| i)
        }
        // A plan that isn't in the list (for example a vendor plan) selects nothing.
        LiveChoiceId::PowerPlan => active_power_plan()
            .and_then(|(g, name)| POWER_PLAN_OPTS.iter().position(|(v, l)| v.eq_ignore_ascii_case(&g) || l.eq_ignore_ascii_case(&name)))
            .unwrap_or(POWER_PLAN_OPTS.len()),
    }
}

/// Write a live Windows Personalization HKCU Registry choice and notify both Windows and AetherRS.
pub fn set_live_choice(id: LiveChoiceId, idx: usize) -> String {
    match id {
        LiveChoiceId::Power(v) => super::power::set_power_value(v, idx),
        LiveChoiceId::PowerPlan => super::sys_actions::set_power_plan(match idx {
            0 => "saver",
            2 => "high",
            _ => "balanced",
        }),
        LiveChoiceId::BackgroundType => {
            let Some((val, label)) = BG_TYPE_OPTS.get(idx) else { return "Invalid background mode".into() };
            let code = val.parse::<u32>().unwrap_or(0);
            if code == 1 {
                // Remember current picture before clearing WallPaper for Solid color.
                if let Some(cur) = crate::reg::get_string(WIN_DESK_KEY, "WallPaper") {
                    if !cur.trim().is_empty() && std::path::Path::new(&cur).is_file() {
                        crate::reg::set_string(crate::reg::OUR_KEY, "LastWallpaper", &cur);
                    }
                }
                crate::reg::set_dword(WIN_WALLPAPERS_KEY, "BackgroundType", 1);
                crate::reg::set_string(WIN_DESK_KEY, "WallPaper", "");
                apply_windows_wallpaper("");
                let cur_rgb = crate::reg::get_string(WIN_COLORS_KEY, "Background").unwrap_or_else(|| "15 17 23".into());
                apply_solid_color_rgb(&cur_rgb);
            } else {
                crate::reg::set_dword(WIN_WALLPAPERS_KEY, "BackgroundType", code);
                if code == 0 {
                    let cur = crate::reg::get_string(WIN_DESK_KEY, "WallPaper").unwrap_or_default();
                    let restore = if !cur.trim().is_empty() && std::path::Path::new(&cur).is_file() {
                        cur
                    } else {
                        crate::reg::get_string(crate::reg::OUR_KEY, "LastWallpaper").unwrap_or_default()
                    };
                    if !restore.is_empty() {
                        crate::reg::set_string(WIN_DESK_KEY, "WallPaper", &restore);
                        apply_windows_wallpaper(&restore);
                    }
                }
            }
            let _ = notify_shell();
            format!("Background set to {label} (synced with Windows Personalization)")
        }
        LiveChoiceId::WallpaperFit => {
            let Some((val, label)) = BG_FIT_OPTS.get(idx) else { return "Invalid fit".into() };
            let code = val.parse::<i32>().unwrap_or(10);
            let style = code.max(0);
            let tile = if code == -1 { "1" } else { "0" };
            crate::reg::set_string(WIN_DESK_KEY, "WallpaperStyle", &style.to_string());
            crate::reg::set_string(WIN_DESK_KEY, "TileWallpaper", tile);
            let cur = crate::reg::get_string(WIN_DESK_KEY, "WallPaper").unwrap_or_default();
            if !cur.is_empty() {
                apply_windows_wallpaper(&cur);
            }
            let _ = notify_shell();
            format!("Wallpaper fit set to {label} (synced with Windows Personalization)")
        }
        LiveChoiceId::SolidBgColor => {
            let Some((rgb, label)) = BG_SOLID_OPTS.get(idx) else { return "Invalid color".into() };
            if let Some(cur) = crate::reg::get_string(WIN_DESK_KEY, "WallPaper") {
                if !cur.trim().is_empty() && std::path::Path::new(&cur).is_file() {
                    crate::reg::set_string(crate::reg::OUR_KEY, "LastWallpaper", &cur);
                }
            }
            crate::reg::set_dword(WIN_WALLPAPERS_KEY, "BackgroundType", 1);
            crate::reg::set_string(WIN_DESK_KEY, "WallPaper", "");
            apply_solid_color_rgb(rgb);
            apply_windows_wallpaper("");
            let _ = notify_shell();
            format!("Solid background set to {label} (synced with Windows Personalization)")
        }
        LiveChoiceId::SlideshowInterval => {
            let Some((val, label)) = BG_INTERVAL_OPTS.get(idx) else { return "Invalid interval".into() };
            let ms = val.parse::<u32>().unwrap_or(1_800_000);
            crate::reg::set_dword(WIN_SLIDESHOW_KEY, "Interval", ms);
            let _ = notify_shell();
            format!("Slideshow interval set to {label} (synced with Windows Personalization)")
        }
    }
}

pub(super) fn pick_and_set_wallpaper() -> String {
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};

    let Ok(dlg) = (unsafe { CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }) else {
        return "Could not open picture picker".into();
    };
    let filt = [COMDLG_FILTERSPEC {
        pszName: w!("Images"),
        pszSpec: w!("*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff;*.jxr;*.heic;*.webp;*.avif"),
    }];
    let mut picked: Option<String> = None;
    unsafe {
        let _ = dlg.SetFileTypes(&filt);
        let _ = dlg.SetTitle(w!("Choose desktop background picture"));
        if dlg.Show(None).is_ok() {
            if let Ok(si) = dlg.GetResult() {
                if let Ok(p) = si.GetDisplayName(SIGDN_FILESYSPATH) {
                    if !p.0.is_null() {
                        let mut n = 0usize;
                        while *p.0.add(n) != 0 {
                            n += 1;
                        }
                        picked = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n)));
                        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
                    }
                }
            }
        }
    }
    let Some(path) = picked else {
        return "No picture selected".into();
    };
    use_picture(&path);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    format!("Wallpaper set to {name} (synced with Windows)")
}

/// Make `path` the desktop picture, in Windows and in AetherRS.
pub(super) fn use_picture(path: &str) {
    crate::reg::set_dword(WIN_WALLPAPERS_KEY, "BackgroundType", 0);
    crate::reg::set_string(WIN_DESK_KEY, "WallPaper", path);
    crate::reg::set_string(crate::reg::OUR_KEY, "LastWallpaper", path);
    super::gallery::remember(path);
    apply_windows_wallpaper(path);
    let _ = notify_shell();
}

/// The desktop picture; `None` for a plain color, a slideshow, or Spotlight.
pub(super) fn current_picture() -> Option<String> {
    let kind = crate::reg::get_dword(WIN_WALLPAPERS_KEY, "BackgroundType").unwrap_or(0);
    crate::reg::get_string(WIN_DESK_KEY, "WallPaper").filter(|p| kind == 0 && std::path::Path::new(p).is_file())
}

/// Windows' file dialog for a theme; `None` when it was closed.
pub(super) fn theme_dialog(save: bool, dir: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows::core::{w, Interface};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH};
    let filt = [COMDLG_FILTERSPEC { pszName: w!("AetherRS theme"), pszSpec: w!("*.aethertheme") }];
    // SAFETY: plain COM calls on the UI thread; the returned text is copied and freed once.
    unsafe {
        let dlg: IFileDialog = CoCreateInstance(if save { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_INPROC_SERVER).ok()?;
        dlg.SetFileTypes(&filt).ok()?;
        let _ = dlg.SetDefaultExtension(w!("aethertheme"));
        if save {
            let d = crate::wide::to_wide_z(&dir.to_string_lossy());
            if let Ok(it) = SHCreateItemFromParsingName::<_, _, IShellItem>(crate::wide::pcw(&d), None) {
                let _ = dlg.SetFolder(&it);
            }
            let name = crate::wide::to_wide_z(&crate::lang::tr("My look"));
            let _ = dlg.SetFileName(crate::wide::pcw(&name));
        }
        dlg.Show(windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow().into()).ok()?;
        let p = dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(Into::into)
    }
}

/// A program or shortcut chosen by the user.
pub fn pick_program(owner: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_NODEREFERENCELINKS, SIGDN_FILESYSPATH};
    let filt = [COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe;*.lnk") }];
    // SAFETY: plain COM calls on the UI thread; the returned text is copied and freed once.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&filt).ok()?;
        let _ = d.GetOptions().and_then(|o| d.SetOptions(o | FOS_NODEREFERENCELINKS));
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// Windows' color dialog. `now` and the result are RRGGBB.
pub fn pick_color(owner: windows::Win32::Foundation::HWND, now: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
    let c = u32::from_str_radix(now.trim(), 16).unwrap_or(0x3B82F6);
    let swap = |c: u32| (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF; // RRGGBB <-> BBGGRR
    let mut own = [0x00FF_FFFFu32; 16];
    // SAFETY: all zeros is a valid CHOOSECOLORW; it and `own` live for the call.
    unsafe {
        let mut cc: CHOOSECOLORW = std::mem::zeroed();
        cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
        cc.hwndOwner = owner.0;
        cc.rgbResult = swap(c);
        cc.lpCustColors = own.as_mut_ptr();
        cc.Flags = CC_ANYCOLOR | CC_FULLOPEN | CC_RGBINIT;
        (ChooseColorW(&mut cc) != 0).then(|| format!("{:06X}", swap(cc.rgbResult)))
    }
}

pub(super) fn base64_encode(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TBL[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TBL[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Encode a filesystem folder path into Windows' native `SlideshowDirectoryPath1` value
/// (exact inverse of `slideshow.rs::decode_folder`: `[u16 len][PIDL]` -> byte reverse -> Base64 -> char reverse).
fn encode_windows_slideshow_folder(folder: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, ILGetSize};
    let wide = crate::wide::to_wide_z(folder);
    let pidl = unsafe { ILCreateFromPathW(crate::wide::pcw(&wide)) };
    if pidl.is_null() {
        return None;
    }
    let size = unsafe { ILGetSize(Some(pidl as *const _)) } as usize;
    if size < 2 || size > 32 * 1024 {
        unsafe { ILFree(Some(pidl as *const _)) };
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(pidl as *const u8, size) };
    let mut raw = Vec::with_capacity(2 + size);
    raw.extend_from_slice(&(size as u16).to_le_bytes());
    raw.extend_from_slice(slice);
    unsafe { ILFree(Some(pidl as *const _)) };
    raw.reverse();
    let b64 = base64_encode(&raw);
    Some(b64.chars().rev().collect())
}

pub(super) fn pick_and_set_slideshow_folder() -> String {
    use windows::core::w;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};

    let Ok(dlg) = (unsafe { CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }) else {
        return "Could not open folder picker".into();
    };
    let mut picked: Option<String> = None;
    unsafe {
        if let Ok(opts) = dlg.GetOptions() {
            let _ = dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        }
        let _ = dlg.SetTitle(w!("Choose slideshow picture folder"));
        if dlg.Show(None).is_ok() {
            if let Ok(si) = dlg.GetResult() {
                if let Ok(p) = si.GetDisplayName(SIGDN_FILESYSPATH) {
                    if !p.0.is_null() {
                        let mut n = 0usize;
                        while *p.0.add(n) != 0 {
                            n += 1;
                        }
                        picked = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n)));
                        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
                    }
                }
            }
        }
    }
    let Some(folder) = picked else {
        return "No slideshow folder selected".into();
    };
    let Some(enc) = encode_windows_slideshow_folder(&folder) else {
        return "Could not encode slideshow folder for Windows".into();
    };
    crate::reg::set_string(WIN_WALLPAPERS_KEY, "SlideshowDirectoryPath1", &enc);
    crate::reg::set_dword(WIN_WALLPAPERS_KEY, "BackgroundType", 2);
    crate::reg::set_our_dword("SlideshowAt", 0);
    let _ = notify_shell();
    let name = folder.rsplit('\\').next().unwrap_or(&folder);
    format!("Slideshow folder set to {name} (synced with Windows Personalization)")
}

pub(super) fn advance_background_now() -> String {
    let t = crate::reg::get_dword(WIN_WALLPAPERS_KEY, "BackgroundType").unwrap_or(0);
    if t != 2 && t != 3 {
        return "Switch background to Slideshow or Spotlight first".into();
    }
    crate::reg::set_our_dword("SlideshowAt", 0);
    if notify_shell() {
        "Advancing to next desktop background...".into()
    } else {
        "Start AetherRS shell to advance background".into()
    }
}
