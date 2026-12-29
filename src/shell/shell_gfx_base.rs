//! Standalone-safe Direct2D & Win32 drawing/media/menu leaf helpers shared by
//! `notch`, `widgets`, `popups`, `flyout`, and `core_c2..c4b`.
//!
//! Zero static dependency on `core_c2`, `core_c3`, `core_c4`, `flyout`, `start`, `qs`,
//! `overlay`, `widgets`, or `notch`.

use std::cell::{Cell, RefCell};

use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1Geometry, ID2D1LinearGradientBrush, ID2D1StrokeStyle,
    D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN, VK_MEDIA_PLAY_PAUSE, VK_VOLUME_MUTE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, LoadCursorW, RegisterClassExW, SetPropW, IDC_ARROW, SWP_NOMOVE, WINDOWPOS,
    WNDCLASSEXW, WNDCLASS_STYLES, WNDPROC,
};
use windows_numerics::{Matrix3x2, Vector2};

use super::core_c1::{
    copy_wide, fill_rr, glyph, icon_bitmap, measure_text, rf, rgba, set_color, sf, shaped, text,
    w12_invalidate, APPS, MEDIA, PALETTE,
};
use super::hooks;
use super::media_worker;
use super::mica_base::{MICA_BMP, MICA_BR, MICA_GEN, MICA_K, MICA_MON, MICA_ORG, MICA_SRC};
use super::pill_state::{PILLS, WG_PILL};
use super::state::{
    ART_PX, BAT, BR, CHARGING, D2D, GLASS_OK, HI, LIGHT, MUTE, RT, RT_GEN, TF_GLYPH_MD, VOL,
    W12_KBSIG, WG_MODE,
};
use crate::log::log;
use crate::sync::SyncCell;
use crate::wide::from_wide;

#[inline]
fn prop_value(v: i32) -> HANDLE {
    HANDLE(v as isize as *mut std::ffi::c_void)
}

static S_MEDIA_LOG_LINES: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));

/// Cached linear gradient brushes for `surface()` dark glass sheen & rim (bound to `RT_GEN`).
pub(crate) static SURF_BRUSHES: SyncCell<
    RefCell<(i32, Option<ID2D1LinearGradientBrush>, Option<ID2D1LinearGradientBrush>)>,
> = SyncCell::new(RefCell::new((-1, None, None)));

#[inline]
fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

#[inline]
fn gstop(position: f32, color: D2D1_COLOR_F) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP { position, color }
}

#[inline]
fn rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    shaped(D2D1_ROUNDED_RECT {
        rect: rf(l, t, r, b),
        radiusX: rad,
        radiusY: rad,
    })
}

/// Mixes two colors linearly by `t`.
pub fn mix_c(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Filled rounded card with a 1px crisp outline.
pub fn bt_card(l: f32, t: f32, r: f32, b: f32, rad: f32, fill: &D2D1_COLOR_F, line: &D2D1_COLOR_F, lw: f32) {
    fill_rr(l, t, r, b, rad, *fill, 1.0);
    let rr = shaped(D2D1_ROUNDED_RECT {
        rect: rf(l + 0.5, t + 0.5, r - 0.5, b - 0.5),
        radiusX: rad,
        radiusY: rad,
    });
    set_color(*line, 1.0);
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawRoundedRectangle(&rr, brush, lw, None::<&ID2D1StrokeStyle>) };
    }
}

/// Centered single-line text at horizontal midpoint `cx`.
pub fn wf_text_c(s: &str, f: Option<&IDWriteTextFormat>, cx: f32, t: f32, b: f32, c: &D2D1_COLOR_F) {
    let hw = (measure_text(s, f) + sf(2.0)) * 0.5;
    text(s, f, cx - hw, t, cx + hw, b, *c, 1.0);
}

/// The part after the last separator (`\`, `/`, `:`).
pub fn path_file_part(p: &str) -> &str {
    match p.rfind(['\\', '/', ':']) {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// Volume glyph for muted and percentage.
pub fn vol_glyph() -> u16 {
    let v = VOL.get();
    if v < 0 || MUTE.get() {
        return 0xE74F;
    }
    if v == 0 {
        return 0xE992;
    }
    if v < 34 {
        0xE993
    } else if v < 67 {
        0xE994
    } else {
        0xE995
    }
}

/// Hand-drawn battery indicator with semantic color fill and charging bolt.
pub fn draw_battery(cx: f32, cy: f32, bw: f32, ink: D2D1_COLOR_F, bg: D2D1_COLOR_F) {
    let bw = bw.round();
    let bh = (bw * 0.52).round();
    let nub = if (bw * 0.08).round() < 2.0 { 2.0 } else { (bw * 0.08).round() };
    let sw = if sf(1.0) < 1.0 { 1.0 } else { sf(1.0).round() };
    let l = (cx - (bw + nub + 1.0) / 2.0).round();
    let t = (cy - bh / 2.0).round();
    let r = l + bw;
    let b = t + bh;
    let rad = (bh * 0.26).round();
    let body = D2D1_ROUNDED_RECT {
        rect: rf(l + sw / 2.0, t + sw / 2.0, r - sw / 2.0, b - sw / 2.0),
        radiusX: rad,
        radiusY: rad,
    };
    set_color(ink, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawRoundedRectangle(&body, brush, sw, None::<&ID2D1StrokeStyle>) };
        }
    }
    fill_rr(r + 1.0, cy - (bh * 0.2).round(), r + 1.0 + nub, cy + (bh * 0.2).round(), nub * 0.5, ink, 1.0);
    let bat = BAT.get();
    let lv: i32 = if (0..=100).contains(&bat) { bat } else { 100 };
    let charging = CHARGING.get();
    let inset = sw + if bw >= sf(24.0) { sf(2.0) } else { sf(1.5) };
    let x0 = l + inset;
    let x1 = x0 + (r - inset - x0) * lv as f32 / 100.0;
    let fill = if charging || lv >= 60 {
        rgba(34, 197, 94, 1.0)
    } else if lv <= 20 {
        rgba(239, 68, 68, 1.0)
    } else {
        rgba(245, 158, 11, 1.0)
    };
    if x1 - x0 > 0.75 {
        let fr = if rad > inset { rad - inset } else { 1.0 };
        fill_rr(x0, t + inset, x1, b - inset, fr, fill, 1.0);
    }
    if !charging {
        return;
    }
    let s = bh * 1.15;
    let ox = cx - s * 0.36;
    let oy = cy - s * 0.5;
    const P: [[f32; 2]; 7] = [
        [0.55, 0.0],
        [0.08, 0.56],
        [0.40, 0.56],
        [0.30, 1.0],
        [0.80, 0.42],
        [0.48, 0.42],
        [0.62, 0.0],
    ];
    let pt = |i: usize| Vector2 { X: ox + P[i][0] * s, Y: oy + P[i][1] * s };
    let pg = {
        let d = D2D.borrow();
        let Some(f) = d.as_ref() else { return };
        match unsafe { f.CreatePathGeometry() } {
            Ok(p) => p,
            Err(_) => return,
        }
    };
    let Ok(sk) = (unsafe { pg.Open() }) else { return };
    unsafe {
        sk.BeginFigure(pt(0), D2D1_FIGURE_BEGIN_FILLED);
        for i in 1..7 {
            sk.AddLine(pt(i));
        }
        sk.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sk.Close();
    }
    let geo: &ID2D1Geometry = &pg;
    set_color(bg, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.DrawGeometry(geo, brush, sf(2.0), None::<&ID2D1StrokeStyle>) };
        }
    }
    set_color(ink, 1.0);
    {
        let rt_g = RT.borrow();
        let br_g = BR.borrow();
        if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
            let brush: &ID2D1Brush = br;
            unsafe { rt.FillGeometry(geo, brush, None::<&ID2D1Brush>) };
        }
    }
}

/// Media cover art in a rounded box (or dim placeholder glyph).
pub fn draw_art(x: f32, y: f32, s: f32) {
    let bmp = {
        let mut m = MEDIA.borrow_mut();
        icon_bitmap(&mut m.art)
    };
    let art_px = ART_PX.get();
    let b = match bmp {
        Some(b) if art_px != 0 => b,
        _ => {
            let c = if LIGHT.get() { rgba(0, 0, 0, 0.07) } else { rgba(255, 255, 255, 0.10) };
            fill_rr(x, y, x + s, y + s, sf(12.0), c, 1.0);
            let sub = PALETTE.borrow().sub;
            let tf = TF_GLYPH_MD.borrow();
            glyph(0xE8D6, tf.as_ref(), (x + s / 2.0).round(), (y + s / 2.0).round(), s, sub, 1.0);
            return;
        }
    };
    let rt_g = RT.borrow();
    let Some(rt) = rt_g.as_ref() else { return };
    let Ok(bb) = (unsafe { rt.CreateBitmapBrush(&b, None, None) }) else { return };
    let k = s / art_px as f32;
    let mx = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
    unsafe {
        bb.SetTransform(&mx);
        bb.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
    }
    let rr = D2D1_ROUNDED_RECT { rect: rf(x, y, x + s, y + s), radiusX: sf(12.0), radiusY: sf(12.0) };
    let brush: &ID2D1Brush = &bb;
    unsafe { rt.FillRoundedRectangle(&rr, brush) };
}

/// Name of the program that plays media ("Spotify"), cut to `cch - 1` chars.
pub fn media_source_name(cch: usize) -> String {
    let s = from_wide(&MEDIA.borrow().src);
    if s.is_empty() {
        return String::new();
    }
    let ls = s.to_lowercase();
    for a in APPS.borrow().iter() {
        if (!a.aumid.is_empty() && a.aumid.to_lowercase() == ls)
            || (!a.exe.is_empty() && path_file_part(&a.exe).to_lowercase() == ls)
        {
            return copy_wide(&a.name, cch);
        }
    }
    let known: &[(&str, &str)] = &[
        ("msedge", "Microsoft Edge"),
        ("chrome", "Google Chrome"),
        ("308046b0af4a39cb", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vlc", "VLC"),
        ("microsoft.zunevideo", "Film & TV"),
        ("microsoft.zunemusic", "Media Player"),
        ("microsoft.media.player", "Media Player"),
    ];
    for (k, name) in known {
        if ls == *k || ls.starts_with(&format!("{k}_")) || ls.starts_with(&format!("{k}.exe")) {
            return copy_wide(name, cch);
        }
    }
    if ls.contains("zen") && (ls.len() == 16 || ls.ends_with("zen.exe")) {
        return copy_wide("Zen", cch);
    }
    let base = match s.rfind('!') {
        Some(i) => &s[i + 1..],
        None => path_file_part(&s),
    };
    let mut out = copy_wide(base, cch);
    if let Some(d) = out.rfind('.') {
        if out[d..].eq_ignore_ascii_case(".exe") {
            out.truncate(d);
        }
    }
    if let Some(c) = out.chars().next() {
        let up: String = c.to_uppercase().collect();
        out.replace_range(..c.len_utf8(), &up);
    }
    out
}

pub fn media_log(cmd: i32, src: &str) {
    if cmd == 1 || S_MEDIA_LOG_LINES.get() >= 60 {
        return;
    }
    S_MEDIA_LOG_LINES.set(S_MEDIA_LOG_LINES.get() + 1);
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:02}:{:02}:{:02}.{:03} media {} from {}{}",
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        if cmd == 0 { "previous" } else { "next" },
        src,
        if S_MEDIA_LOG_LINES.get() == 60 { " (no more lines are logged)" } else { "" }
    );
    log(&line);
}

/// cmd: 0 previous, 1 play/pause, 2 next.
pub fn media_cmd(cmd: i32, src: &str) {
    media_log(cmd, src);
    if !MEDIA.borrow().has {
        return;
    }
    let c = match cmd {
        0 => media_worker::Cmd::Prev,
        1 => media_worker::Cmd::Toggle,
        _ => media_worker::Cmd::Next,
    };
    media_worker::send(c);
    if cmd == 1 {
        let flipped = {
            let mut m = MEDIA.borrow_mut();
            match m.status {
                4 => {
                    m.status = 5;
                    true
                }
                5 => {
                    m.status = 4;
                    true
                }
                _ => false,
            }
        };
        if flipped {
            hooks::relayout();
            hooks::notch_media();
        }
    }
}

/// Seeks to `frac` (0..1) of the active GSMTC session timeline.
pub fn media_seek(frac: f32) {
    if !MEDIA.borrow().has {
        return;
    }
    media_worker::send(media_worker::Cmd::Seek(frac));
}

/// Focuses the program playing media (by AUMID or exe name).
pub fn focus_media_source() {
    let src = from_wide(&MEDIA.borrow().src);
    let target = {
        let apps = APPS.borrow();
        apps.iter()
            .find(|a| {
                if a.wins.is_empty() || src.is_empty() {
                    return false;
                }
                let mut m = !a.aumid.is_empty() && a.aumid.eq_ignore_ascii_case(&src);
                if !m && !a.exe.is_empty() {
                    let file = a.exe.rsplit(|c: char| c == '\\' || c == '/' || c == ':').next().unwrap_or("");
                    m = file.eq_ignore_ascii_case(&src);
                }
                m
            })
            .map(|a| a.wins[0])
    };
    match target {
        Some(h) => hooks::activate_window(h),
        None if !src.is_empty() => hooks::shell_open(&format!("shell:AppsFolder\\{src}")),
        None => media_cmd(1, "dock"),
    }
}

/// Remembers where on the screen the window being drawn is.
pub fn mica_begin(h: HWND, wr: &RECT) {
    MICA_ORG.set(POINT { x: wr.left, y: wr.top });
    unsafe {
        let _ = SetPropW(h, w!("w12mx"), Some(prop_value(wr.left + 0x40000)));
        let _ = SetPropW(h, w!("w12my"), Some(prop_value(wr.top + 0x40000)));
    }
}

/// The window moved since it was drawn: draw it again.
pub fn mica_moved(h: HWND, lp: LPARAM) {
    if !GLASS_OK.get() || lp.0 == 0 {
        return;
    }
    if matches!(WG_MODE.get(), 2 | 4) && WG_PILL.get() >= 0 {
        if let Some(p) = PILLS.borrow().get(WG_PILL.get() as usize) {
            if p.h == h {
                return;
            }
        }
    }
    let p = unsafe { &*(lp.0 as *const WINDOWPOS) };
    if (p.flags.0 & SWP_NOMOVE.0) != 0 {
        return;
    }
    let mx = unsafe { GetPropW(h, w!("w12mx")) };
    if mx.0.is_null() {
        return;
    }
    let my = unsafe { GetPropW(h, w!("w12my")) };
    if (mx.0 as isize) != ((p.x + 0x40000) as isize) || (my.0 as isize) != ((p.y + 0x40000) as isize) {
        w12_invalidate(h, None, false);
    }
}

/// Fills a shape with the blurred wallpaper that lies behind it on the screen.
pub fn mica_fill(l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    let rad = aether_core::corners::round(r - l, b - t, rad, sf(1.0));
    if !GLASS_OK.get() {
        return false;
    }
    let Some(src) = MICA_SRC.borrow().as_ref().cloned() else { return false };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return false };
    if MICA_GEN.get() != RT_GEN.get() || MICA_BR.borrow().is_none() {
        MICA_BR.replace(None);
        MICA_BMP.replace(None);
        let Ok(bmp) = (unsafe { rt.CreateBitmapFromWicBitmap(&src, None) }) else { return false };
        MICA_BMP.replace(Some(bmp.clone()));
        let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        let Ok(br) = (unsafe { rt.CreateBitmapBrush(&bmp, Some(&bp as *const _), None) }) else { return false };
        MICA_BR.replace(Some(br));
        MICA_GEN.set(RT_GEN.get());
    }
    let Some(br) = MICA_BR.borrow().as_ref().cloned() else { return false };
    let mut m = Matrix3x2::default();
    unsafe { rt.GetTransform(&mut m) };
    if m.M11.abs() < 1e-4 || m.M22.abs() < 1e-4 {
        return false;
    }
    let k = MICA_K as f32;
    let mon = MICA_MON.get();
    let org = MICA_ORG.get();
    let bm = Matrix3x2 {
        M11: k / m.M11,
        M12: 0.0,
        M21: 0.0,
        M22: k / m.M22,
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

/// Mica glass (when on), the color layer, and a 1 px border.
pub fn surface(l: f32, t: f32, r: f32, b: f32, rad: f32, mut fill: D2D1_COLOR_F) {
    if hooks::wallapps_live_here() {
        fill.a = fill.a.max(0.94);
    } else {
        mica_fill(l, t, r, b, rad);
    }
    fill_rr(l, t, r, b, rad, fill, 1.0);
    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
    let ed = rrect(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rr);
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if GLASS_OK.get() && !LIGHT.get() {
        let gen = RT_GEN.get();
        let (sh_br, rim_br) = {
            let mut cache = SURF_BRUSHES.borrow_mut();
            if cache.0 != gen || cache.1.is_none() || cache.2.is_none() {
                let sh = [gstop(0.0, rgba(255, 255, 255, 0.055)), gstop(1.0, rgba(255, 255, 255, 0.0))];
                let rim = [gstop(0.0, rgba(255, 255, 255, 0.20)), gstop(1.0, rgba(255, 255, 255, 0.06))];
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

/// Registers a window class silently.
pub fn reg_class(name: PCWSTR, proc_: WNDPROC, style: WNDCLASS_STYLES, cursor: bool) {
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = style;
    wc.lpfnWndProc = proc_;
    wc.hInstance = HI.get();
    wc.lpszClassName = name;
    if cursor {
        if let Ok(c) = unsafe { LoadCursorW(None, IDC_ARROW) } {
            wc.hCursor = c;
        }
    }
    let _ = unsafe { RegisterClassExW(&wc) };
}

/// Synchronize Windows 11 immersive popup menu theme (dark vs light) via uxtheme ordinals 135/136.
pub fn sync_popup_menu_theme(dark: bool) {
    type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemesFn = unsafe extern "system" fn();
    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(p_set) = GetProcAddress(hmod, PCSTR(135usize as *const u8)) {
            let f: SetPreferredAppModeFn = std::mem::transmute(p_set);
            let _ = f(if dark { 2 } else { 3 });
        }
        if let Some(p_flush) = GetProcAddress(hmod, PCSTR(136usize as *const u8)) {
            let f: FlushMenuThemesFn = std::mem::transmute(p_flush);
            f();
        }
    }
}

/// Holds `k1` and presses `k2` (and optionally `k3`), tagged with `W12_KBSIG`.
pub fn send_keys(k1: u16, k2: u16, k3: u16) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(6);
    let mut key = |vk: u16, up: bool| {
        let ext = vk == VK_LWIN.0 || (vk >= VK_VOLUME_MUTE.0 && vk <= VK_MEDIA_PLAY_PAUSE.0);
        let mut flags: u32 = 0;
        if up {
            flags |= KEYEVENTF_KEYUP.0;
        }
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY.0;
        }
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: W12_KBSIG,
                },
            },
        });
    };
    key(k1, false);
    if k2 != 0 && k3 != 0 {
        key(k2, false);
        key(k3, false);
        key(k3, true);
        key(k2, true);
    } else if k2 != 0 {
        key(k2, false);
        key(k2, true);
    }
    key(k1, true);
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}
