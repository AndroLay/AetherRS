//! What shows through the glass of the taskbar and the panels: the wallpaper, or a live picture of the screen behind.

use aether_shell_rt::drawing::stroke_rr;
use aether_shell_rt::contrast;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap, ID2D1StrokeStyle};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, IWICBitmap};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
use aether_shell_rt::drawing::{BR, RT, RT_GEN, WIC, fill_rr, gstop, rf, rgba, rrect, set_color, v2};
use aether_shell_rt::mica::{
    MICA_BMP, MICA_BR, MICA_GEN, MICA_K, MICA_MON, MICA_ORG, MICA_SRC, SURF_BRUSHES, mica_alloc, mica_blur, mica_fill,
    mica_load,
};
use aether_shell_rt::prefs::look;
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::{
    GLASS_OK, LIGHT, MICA_FULLSCREEN_SNAPSHOT, PALETTE, THEME_VEIL_BASE, WALLPAPER_TINT, apply_wallpaper_surface_tint,
};
use aether_shell_rt::win::sf;
use crate::bar_fields::Look;
use crate::sync::SyncCell;
use crate::ui_logic::w12_average_rgb;

/// Downscale factor for live behind-window Acrylic glass (1920x1080 -> 240x135 px, ~129 KB).
const LIVE_K: i32 = 8;
static LIVE_SRC: SyncCell<RefCell<Option<IWICBitmap>>> = SyncCell::new(RefCell::new(None));
static LIVE_BMP: SyncCell<RefCell<Option<ID2D1Bitmap>>> = SyncCell::new(RefCell::new(None));
static LIVE_BR: SyncCell<RefCell<Option<ID2D1BitmapBrush>>> = SyncCell::new(RefCell::new(None));
static LIVE_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static LIVE_MON: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
static LIVE_AT: SyncCell<Cell<Option<std::time::Instant>>> = SyncCell::new(Cell::new(None));

/// True when the foreground window belongs to a streaming, recording, or frame-benchmark studio
/// (OBS Studio, Streamlabs, XSplit, RivaTuner/RTSS, PresentMon) so passive GDI captures pause cleanly.
fn capture_tool_foreground() -> bool {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
    if pid == 0 {
        return false;
    }
    let Ok(proc_h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(proc_h, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len).is_ok()
    };
    let _ = unsafe { CloseHandle(proc_h) };
    if !ok {
        return false;
    }
    let full = from_wide(&buf[..(len as usize).min(buf.len())]);
    let name = full.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        name.as_str(),
        "obs64.exe" | "obs32.exe" | "streamlabs obs.exe" | "xsplit.core.exe" | "rtss.exe" | "presentmon.exe"
    )
}

/// Captures the actual opaque desktop + open application windows behind our `WS_EX_LAYERED`
/// Start Menu / Taskbar / panels using `SRCCOPY` (without `CAPTUREBLT`, so layered shell windows
/// are excluded automatically with zero flicker or self-feedback!).
pub fn live_glass_capture(force: bool) -> bool {
    if !aether_shell_rt::theme::glass_wanted() {
        return false;
    }
    if !force {
        // Capture / Game Quiet Mode (`0.8.0`): never issue passive desktop BitBlt captures
        // while a fullscreen game or active streaming/recording studio (OBS, Streamlabs, XSplit, RTSS)
        // is in foreground so frame pacing stays at 0% interference.
        if aether_shell_rt::session::FULLSCREEN.get() || capture_tool_foreground() {
            return LIVE_SRC.borrow().is_some();
        }
        // Never stall hover magnification frames; refresh at most every 2000ms on normal taskbar redraws
        // (panels like Start Menu & Quick Settings pass force=true when opened).
        if aether_shell_rt::bar::DOCK_MAG_GAIN.get() > 0.01 {
            return LIVE_SRC.borrow().is_some();
        }
        if let Some(prev) = LIVE_AT.get() {
            if prev.elapsed().as_millis() < 2000 {
                return LIVE_SRC.borrow().is_some();
            }
        }
    }
    let Some(wic) = WIC.borrow().as_ref().cloned() else {
        return false;
    };
    let (vx, vy, mw, mh) = unsafe {
        (
            GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN),
            GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN),
            GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN),
            GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN),
        )
    };
    let (vx, vy, mw, mh) = if mw > 0 && mh > 0 {
        (vx, vy, mw, mh)
    } else {
        unsafe { (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    };
    let tw = ((mw + LIVE_K - 1) / LIVE_K).clamp(16, 640);
    let th = ((mh + LIVE_K - 1) / LIVE_K).clamp(16, 360);
    let Some(mut px) = mica_grab_rect(vx, vy, mw, mh, tw, th, false) else {
        return false;
    };
    for p in px.chunks_exact_mut(4) {
        p[3] = 255;
    }
    // Smooth 2-pass blur for the frosted glass behind Start Menu & Taskbar.
    mica_blur(&mut px, tw, th, 3);
    mica_blur(&mut px, tw, th, 2);
    let Ok(captured) = (unsafe {
        wic.CreateBitmapFromMemory(tw as u32, th as u32, &GUID_WICPixelFormat32bppPBGRA, (tw * 4) as u32, &px)
    }) else {
        return false;
    };
    LIVE_BR.replace(None);
    LIVE_BMP.replace(None);
    LIVE_SRC.replace(Some(captured));
    LIVE_GEN.set(-1);
    LIVE_MON.set(RECT { left: vx, top: vy, right: vx + mw, bottom: vy + mh });
    LIVE_AT.set(Some(std::time::Instant::now()));
    true
}

/// Another wallpaper is on the desktop now: what the glass shows of the screen is from before that.
pub fn wallpaper_shown() {
    if LIVE_SRC.borrow().is_some() {
        LIVE_AT.set(None);
        // SAFETY: no parameters. The screen is read back, so the new picture has to be on it: at most one frame.
        let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        crate::shell::hooks::invalidate_pills(true, true);
    }
}

/// Fills `(l, t, r, b)` with the blurred live behind-window backdrop; falls back to `mica_fill`.
pub fn live_glass_fill(l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    let rad = aether_core::corners::round(r - l, b - t, rad, sf(1.0));
    if !aether_shell_rt::theme::glass_wanted() {
        return false;
    }
    let Some(src) = LIVE_SRC.borrow().as_ref().cloned() else {
        return mica_fill(l, t, r, b, rad);
    };
    let Some(rt) = RT.borrow().as_ref().cloned() else {
        return false;
    };
    if LIVE_GEN.get() != RT_GEN.get() || LIVE_BR.borrow().is_none() {
        LIVE_BR.replace(None);
        LIVE_BMP.replace(None);
        let Ok(bmp) = (unsafe { rt.CreateBitmapFromWicBitmap(&src, None) }) else {
            return mica_fill(l, t, r, b, rad);
        };
        LIVE_BMP.replace(Some(bmp.clone()));
        let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let Ok(br) = (unsafe { rt.CreateBitmapBrush(&bmp, Some(&bp as *const _), None) }) else {
            return mica_fill(l, t, r, b, rad);
        };
        LIVE_BR.replace(Some(br));
        LIVE_GEN.set(RT_GEN.get());
    }
    let Some(br) = LIVE_BR.borrow().as_ref().cloned() else {
        return mica_fill(l, t, r, b, rad);
    };
    let mut m = Matrix3x2::default();
    unsafe { rt.GetTransform(&mut m) };
    if m.M11.abs() < 1e-4 || m.M22.abs() < 1e-4 {
        return false;
    }
    let mon = LIVE_MON.get();
    let org = MICA_ORG.get();
    let (mut sw, mut sh) = (1u32, 1u32);
    let _ = unsafe { src.GetSize(&mut sw, &mut sh) };
    let sx = (mon.right - mon.left).max(1) as f32 / sw.max(1) as f32;
    let sy = (mon.bottom - mon.top).max(1) as f32 / sh.max(1) as f32;
    let bm = Matrix3x2 {
        M11: sx / m.M11,
        M12: 0.0,
        M21: 0.0,
        M22: sy / m.M22,
        M31: ((mon.left - org.x) as f32 - m.M31) / m.M11,
        M32: ((mon.top - org.y) as f32 - m.M32) / m.M22,
    };
    unsafe {
        br.SetTransform(&bm);
        if rad > 0.0 {
            rt.FillRoundedRectangle(&rrect(l, t, r, b, rad), &br);
        } else {
            rt.FillRectangle(&rf(l, t, r, b), &br);
        }
    }
    true
}

/// Copies the pixels of a 32-bit DIB made by `StretchBlt` from the screen. `None` on failure.
fn mica_grab(tw: i32, th: i32, mw: i32, mh: i32) -> Option<Vec<u8>> {
    mica_grab_rect(0, 0, mw, mh, tw, th, true)
}

fn mica_grab_rect(sx: i32, sy: i32, sw: i32, sh: i32, tw: i32, th: i32, include_layered: bool) -> Option<Vec<u8>> {
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = tw;
        bi.bmiHeader.biHeight = -th; // top-down: bitmap coordinates are the same as on the screen
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let screen = GetDC(None);
        if screen.0.is_null() {
            return None;
        }
        let sample = CreateCompatibleDC(Some(screen));
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = match CreateDIBSection(Some(screen), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(d) => d,
            Err(_) => {
                if !sample.0.is_null() {
                    let _ = DeleteDC(sample);
                }
                ReleaseDC(None, screen);
                return None;
            }
        };
        if sample.0.is_null() || bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(dib.0));
            if !sample.0.is_null() {
                let _ = DeleteDC(sample);
            }
            ReleaseDC(None, screen);
            return None;
        }

        let old = SelectObject(sample, HGDIOBJ(dib.0));
        SetStretchBltMode(sample, HALFTONE);
        let _ = SetBrushOrgEx(sample, 0, 0, None);
        let rop = if include_layered { ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0) } else { SRCCOPY };
        let copied = StretchBlt(sample, 0, 0, tw, th, Some(screen), sx, sy, sw, sh, rop).as_bool();
        let out = if copied {
            let n = tw as usize * th as usize * 4;
            mica_alloc(n).map(|mut v| {
                std::ptr::copy_nonoverlapping(bits as *const u8, v.as_mut_ptr(), n);
                v
            })
        } else {
            None
        };
        SelectObject(sample, old);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(sample);
        ReleaseDC(None, screen);
        out
    }
}

/// takes the picture of a full-screen program as glass. `true` when the glass changed. Called while something is full
/// screen.
pub fn mica_capture_fullscreen() -> bool {
    if !aether_shell_rt::theme::glass_wanted() {
        return false;
    }
    let Some(wic) = WIC.borrow().as_ref().cloned() else {
        return false;
    };
    let screen = aether_shell_rt::monitors::target_monitor().monitor;
    let (mw, mh) = (screen.right - screen.left, screen.bottom - screen.top);
    let tw = (mw + MICA_K - 1) / MICA_K;
    let th = (mh + MICA_K - 1) / MICA_K;
    if mw <= 0 || mh <= 0 || tw <= 0 || th <= 0 {
        return false;
    }
    let Some(mut px) = mica_grab(tw, th, mw, mh) else {
        return false;
    };
    let (mut red, mut green, mut blue) = (0u64, 0u64, 0u64);
    // Exclusive full screen sometimes gives a black frame through GDI.
    let mut has_signal = false;
    for p in px.chunks_exact_mut(4) {
        p[3] = 255;
        blue += p[0] as u64;
        green += p[1] as u64;
        red += p[2] as u64;
        if p[0] > 2 || p[1] > 2 || p[2] > 2 {
            has_signal = true;
        }
    }
    if !has_signal {
        return false;
    }
    let tint = w12_average_rgb(red, green, blue, (tw * th) as u32);
    mica_blur(&mut px, tw, th, 2);
    let src = unsafe {
        wic.CreateBitmapFromMemory(
            tw as u32,
            th as u32,
            &GUID_WICPixelFormat32bppPBGRA,
            (tw * 4) as u32,
            &px,
        )
    };
    let Ok(captured) = src else {
        return false;
    };
    // release the brush and bitmap, then replace the source.
    MICA_BR.replace(None);
    MICA_BMP.replace(None);
    MICA_SRC.replace(Some(captured));
    MICA_GEN.set(-1);
    MICA_MON.set(screen);
    WALLPAPER_TINT.set(tint);
    apply_wallpaper_surface_tint();
    true
}

/// goes back to glass from the wallpaper after full screen.
pub fn mica_restore_wallpaper() {
    if !MICA_FULLSCREEN_SNAPSHOT.get() {
        return;
    }
    MICA_FULLSCREEN_SNAPSHOT.set(false);
    GLASS_OK.set(mica_load());
    apply_wallpaper_surface_tint();
}

/// Whether the taskbar should paint the static wallpaper Mica bitmap beneath its tint.
/// Automatically disables static wallpaper when Wallpaper Engine / live wallpapers are active (in Auto mode)
/// or when user selects Live Screen Transparent or Solid.
pub fn taskbar_wants_static_mica() -> bool {
    match look(Look::Behind) {
        0 => !crate::features::wallpaper::programs::wallapps_live_here(), // Auto: static Mica normally, true transparent over live wallpaper
        1 => false,                               // Live screen transparent (shows windows & live wallpapers behind)
        2 => true,                                // Always static wallpaper Mica
        _ => false,                               // Solid color
    }
}

/// Compute the taskbar surface fill color & alpha from user's Taskbar Appearance settings
/// (`Look::Behind`, `Opacity`, `Tint`, `Color`).
pub fn taskbar_backdrop_fill() -> D2D1_COLOR_F {
    if let Some(h) = contrast::now() {
        return h.ground;
    }
    let pal = *PALETTE.borrow();
    let style = look(Look::Behind);
    let mut base = match look(Look::Tint) {
        1 => THEME_VEIL_BASE.get(), // Neutral (no wallpaper tint)
        2 => {
            let hex = look(Look::Color);
            rgba((hex >> 16) & 0xFF, (hex >> 8) & 0xFF, hex & 0xFF, 1.0)
        }
        _ => pal.veil, // Adaptive wallpaper tint
    };
    let alpha = if style == 3 {
        1.0
    } else {
        (look(Look::Opacity) as f32 / 100.0).clamp(0.0, 1.0)
    };
    base.a = alpha;
    base
}

/// Live behind-window Acrylic glass (for Start Menu & shell panels) with fallback to static Mica.
pub fn surface_live(l: f32, t: f32, r: f32, b: f32, rad: f32, mut fill: D2D1_COLOR_F) {
    if crate::features::wallpaper::programs::wallapps_live_here() {
        fill.a = fill.a.max(0.92);
    } else if live_glass_fill(l, t, r, b, rad) {
        // Slightly lower tint opacity so the real blurred windows behind Start Menu shine through clearly!
        fill.a = (fill.a * 0.84).clamp(0.58, 0.84);
    } else {
        mica_fill(l, t, r, b, rad);
    }
    fill_rr(l, t, r, b, rad, fill, 1.0);
    if contrast::now().is_some() {
        return stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, PALETTE.borrow().line, 1.0, 1.0);
    }
    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
    let ed = rrect(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rr);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if GLASS_OK.get() && !LIGHT.get() {
        let gen = RT_GEN.get();
        let (sh_br, rim_br) = {
            let mut cache = SURF_BRUSHES.borrow_mut();
            if cache.0 != gen || cache.1.is_none() || cache.2.is_none() {
                let sh = [gstop(0.0, rgba(255, 255, 255, 0.055)), gstop(1.0, rgba(255, 255, 255, 0.0))];
                let rim = [gstop(0.0, rgba(255, 255, 255, 0.22)), gstop(1.0, rgba(255, 255, 255, 0.07))];
                let p0 = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(0.0, 0.0), endPoint: v2(0.0, 1.0) };
                let b1 = unsafe {
                    rt.CreateGradientStopCollection(&sh, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()
                        .and_then(|sc| rt.CreateLinearGradientBrush(&p0, None, &sc).ok())
                };
                let b2 = unsafe {
                    rt.CreateGradientStopCollection(&rim, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()
                        .and_then(|sc| rt.CreateLinearGradientBrush(&p0, None, &sc).ok())
                };
                *cache = (gen, b1, b2);
            }
            (cache.1.clone(), cache.2.clone())
        };
        unsafe {
            if let Some(lb) = sh_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, t + (b - t) * 0.55));
                rt.FillRoundedRectangle(&rrect(l, t, r, b, rad), &lb);
            }
            if let Some(lb) = rim_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, b));
                rt.DrawRoundedRectangle(&ed, &lb, 1.0, None::<&ID2D1StrokeStyle>);
                return;
            }
        }
    }
    set_color(PALETTE.borrow().line, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
    }
}
