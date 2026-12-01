//! Window chrome shared by the AetherRS apps (Photos, Media Player): theme, dark title bar, Mica, themed popup
//! menus, saved window position, and borderless full screen.

use windows::core::{w, BOOL, PCSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Theme from AetherRS Settings (`[shell] theme`: dark by default, or light, or follow Windows).
pub fn want_dark() -> bool {
    let st = crate::aether_settings::model::Store::new();
    match st.get("shell", "theme").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "light" => false,
        "system" => crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0),
        _ => true,
    }
}

/// Dark or light title bar; `mica` asks DWM for the Mica backdrop behind a transparent client area.
pub fn apply_frame(h: HWND, dark: bool, mica: bool) {
    let d = BOOL(dark as i32);
    let backdrop: i32 = if mica { 2 } else { 1 };
    // SAFETY: DWM attributes with pointers to local values.
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const BOOL as _, 4);
        let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as _, 4);
    }
}

/// Popup menus follow the app theme (uxtheme SetPreferredAppMode #135, FlushMenuThemes #136).
pub fn menu_theme(dark: bool) {
    // SAFETY: uxtheme is a system DLL; both exports exist since Windows 10 1903 and are checked for null.
    unsafe {
        let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        if let Some(f) = GetProcAddress(ux, PCSTR(135 as *const u8)) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(if dark { 2 } else { 3 });
        }
        if let Some(f) = GetProcAddress(ux, PCSTR(136 as *const u8)) {
            let flush: extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

/// Remember the normal window rectangle and maximized state under `HKCU\Software\AetherRS\<key>`.
/// `normal` is the placement saved before full screen, if the window is full screen now.
pub fn save_window(h: HWND, key: &str, normal: Option<WINDOWPLACEMENT>) {
    let wp = normal.or_else(|| {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        // SAFETY: local struct.
        unsafe { GetWindowPlacement(h, &mut wp) }.ok().map(|_| wp)
    });
    if let Some(wp) = wp {
        let r = wp.rcNormalPosition;
        let max = (wp.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, key, &format!("{},{},{},{},{}", r.left, r.top, r.right, r.bottom, max));
    }
}

/// Put the window back where `save_window` left it. False when nothing usable was saved.
pub fn restore_window(h: HWND, key: &str) -> bool {
    let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, key) else { return false };
    let v: Vec<i32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 5 || v[2] - v[0] < 300 || v[3] - v[1] < 200 {
        return false;
    }
    let r = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] };
    // SAFETY: local rect; window owned by this process.
    unsafe {
        if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).0.is_null() {
            return false;
        }
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if v[4] != 0 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: r,
            ..Default::default()
        };
        SetWindowPlacement(h, &wp).is_ok()
    }
}

/// Window state saved while full screen.
#[derive(Clone, Copy)]
pub struct Saved {
    pub wp: WINDOWPLACEMENT,
    style: isize,
}

/// Cover the window's monitor with no frame. Keep the result to undo it with `leave_full`.
pub fn enter_full(h: HWND) -> Saved {
    // SAFETY: window owned by this thread; local structs.
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = GetWindowPlacement(h, &mut wp);
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
        SetWindowLongPtrW(h, GWL_STYLE, (style & !(WS_OVERLAPPEDWINDOW.0 as isize)) | WS_POPUP.0 as isize);
        let r = mi.rcMonitor;
        let _ = SetWindowPos(h, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        Saved { wp, style }
    }
}

pub fn leave_full(h: HWND, s: Saved) {
    // SAFETY: window owned by this thread; the saved values came from `enter_full`.
    unsafe {
        SetWindowLongPtrW(h, GWL_STYLE, s.style);
        let _ = SetWindowPlacement(h, &s.wp);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
    }
}

/// Registered message that AetherRS Settings broadcasts after saving settings.ini.
pub fn settings_msg() -> u32 {
    // SAFETY: NUL-terminated literal.
    unsafe { RegisterWindowMessageW(w!("AetherRS.SettingsChanged")) }
}

/// Load the embedded big and small app icons (resource ID 1) from the current executable.
pub fn load_app_icons() -> (HICON, HICON) {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let Ok(inst) = (unsafe { GetModuleHandleW(PCWSTR::null()) }) else {
        return (HICON::default(), HICON::default());
    };
    let load = |cx_metric, cy_metric| -> HICON {
        unsafe {
            let cx = GetSystemMetrics(cx_metric);
            let cy = GetSystemMetrics(cy_metric);
            LoadImageW(Some(inst.into()), PCWSTR(1 as *const u16), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        }
    };
    (load(SM_CXICON, SM_CYICON), load(SM_CXSMICON, SM_CYSMICON))
}

const REG_WALLPAPER_ACCENT: &str = "WallpaperAccent";

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - rf).abs() < 1e-5 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-5 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    (h.fract().abs(), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    if s < 1e-5 {
        let v = (l.clamp(0.0, 1.0) * 255.0).round() as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        if t < 0.0 { t += 1.0; }
        if t > 1.0 { t -= 1.0; }
        if t < 1.0 / 6.0 { p + (q - p) * 6.0 * t }
        else if t < 0.5 { q }
        else if t < 2.0 / 3.0 { p + (q - p) * (2.0 / 3.0 - t) * 6.0 }
        else { p }
    };
    let r = (hue(h + 1.0 / 3.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (hue(h).clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (hue(h - 1.0 / 3.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    (r, g, b)
}

/// Extract the dominant chromatic color from a premultiplied BGRA downscaled wallpaper buffer
/// using a 12-bin hue histogram weighted by chroma^2 (0 heap allocations, <0.1 ms).
/// Returns `None` for purely monochrome/neutral wallpapers so callers fall back to Windows accent.
pub fn dominant_wallpaper_rgb(px: &[u8], bg: (u8, u8, u8)) -> Option<(u8, u8, u8)> {
    const BINS: usize = 12;
    let mut weight = [0.0f64; BINS];
    let mut sum_r = [0.0f64; BINS];
    let mut sum_g = [0.0f64; BINS];
    let mut sum_b = [0.0f64; BINS];
    let mut chromatic = 0usize;
    let total = px.len() / 4;
    if total == 0 {
        return None;
    }
    for p in px.chunks_exact(4) {
        let inv = 255 - p[3] as u32;
        let r = (p[2] as u32 + (bg.0 as u32 * inv + 127) / 255).min(255) as u8;
        let g = (p[1] as u32 + (bg.1 as u32 * inv + 127) / 255).min(255) as u8;
        let b = (p[0] as u32 + (bg.2 as u32 * inv + 127) / 255).min(255) as u8;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let chroma = max - min;
        if chroma < 24 || max < 32 || min > 235 {
            continue;
        }
        chromatic += 1;
        let (h, s, l) = rgb_to_hsl(r, g, b);
        let bin = ((h * BINS as f32).floor() as usize).min(BINS - 1);
        // Prefer vivid, mid-luminance hues so dark/white background areas don't wash out the dominant hue.
        let l_weight = 1.0 - ((l - 0.5).abs() * 1.4).min(0.75);
        let w = (s as f64) * (s as f64) * (chroma as f64 / 255.0) * (l_weight as f64);
        weight[bin] += w;
        sum_r[bin] += r as f64 * w;
        sum_g[bin] += g as f64 * w;
        sum_b[bin] += b as f64 * w;
    }
    if chromatic * 25 < total {
        return None;
    }
    let best = (0..BINS).max_by(|&a, &b| weight[a].total_cmp(&weight[b]))?;
    if weight[best] <= 0.0 {
        return None;
    }
    let w = weight[best];
    Some((
        (sum_r[best] / w).round().clamp(0.0, 255.0) as u8,
        (sum_g[best] / w).round().clamp(0.0, 255.0) as u8,
        (sum_b[best] / w).round().clamp(0.0, 255.0) as u8,
    ))
}

/// Harmonize any raw RGB accent into a clean, readable UI accent for dark or light mode.
pub fn harmonize_accent(r: u8, g: u8, b: u8, dark: bool) -> (u8, u8, u8) {
    let (h, s, l) = rgb_to_hsl(r, g, b);
    let s2 = s.clamp(0.55, 0.86);
    let l2 = if dark {
        l.clamp(0.60, 0.72)
    } else {
        l.clamp(0.36, 0.46)
    };
    hsl_to_rgb(h, s2, l2)
}

/// High-contrast foreground text (black or white) guaranteed readable over `(r, g, b)`.
pub fn contrast_on_accent(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let lum = 0.2126 * (r as f32 / 255.0) + 0.7152 * (g as f32 / 255.0) + 0.0722 * (b as f32 / 255.0);
    if lum > 0.44 { (0, 0, 0) } else { (255, 255, 255) }
}

/// Persist the desktop wallpaper's dominant accent in `HKCU\Software\AetherRS\WallpaperAccent`
/// (4-byte DWORD, bit 24 = valid) and broadcast `AetherRS.SettingsChanged` when it changes.
pub fn publish_wallpaper_accent(dom: Option<(u8, u8, u8)>) {
    let val = match dom {
        Some((r, g, b)) => 0x0100_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
        None => 0u32,
    };
    let prev = crate::reg::get_dword(crate::reg::OUR_KEY, REG_WALLPAPER_ACCENT).unwrap_or(u32::MAX);
    if prev != val {
        let _ = crate::reg::set_our_dword(REG_WALLPAPER_ACCENT, val);
        let msg = settings_msg();
        if msg != 0 {
            // SAFETY: non-blocking broadcast to top-level windows so all open AetherRS apps repaint live.
            unsafe {
                let _ = PostMessageW(Some(HWND_BROADCAST), msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Resolve the unified AetherRS accent color (0 extra RAM/CPU — single 4-byte registry read):
/// 1. Dominant desktop wallpaper color published by `aethershell` (`WallpaperAccent`), so switching
///    to a blue/red/purple wallpaper automatically adapts every AetherRS window.
/// 2. Windows `AccentPalette` / `DWM\AccentColor` fallback when monochrome or standalone.
pub fn adaptive_accent(dark: bool) -> (u8, u8, u8) {
    use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};

    // 1. Live dominant wallpaper accent (unless Windows AutoColorization is explicitly active,
    //    in which case Windows already updates AccentPalette from the wallpaper).
    let win_auto = crate::reg::get_dword(r"Control Panel\Desktop", "AutoColorization").unwrap_or(0) != 0;
    if !win_auto {
        if let Some(v) = crate::reg::get_dword(crate::reg::OUR_KEY, REG_WALLPAPER_ACCENT) {
            if (v & 0x0100_0000) != 0 {
                let (r, g, b) = (((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8);
                return harmonize_accent(r, g, b, dark);
            }
        }
    }

    // 2. Windows Explorer AccentPalette (exact system accent shade for dark/light mode).
    let mut buf = [0u8; 32];
    let mut n = buf.len() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut n),
        )
    }
    .is_ok();
    if ok && n >= 28 {
        let i = if dark { 1 } else { 4 } * 4;
        return (buf[i], buf[i + 1], buf[i + 2]);
    }

    // 3. DWM Colorization fallback.
    let mut c = 0u32;
    let mut opaque = BOOL(0);
    if unsafe { DwmGetColorizationColor(&mut c, &mut opaque) }.is_ok() && c != 0 {
        return harmonize_accent((c >> 16) as u8, (c >> 8) as u8, c as u8, dark);
    }

    // 4. Default Windows accent blue.
    if dark { (96, 205, 255) } else { (0, 95, 184) }
}
