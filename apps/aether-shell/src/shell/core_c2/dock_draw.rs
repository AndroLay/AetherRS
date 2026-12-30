// ---------------------------------------------------------------- drawing

/// The sign of Start: four panes, as people look for it, the logo of AetherRS, or a picture of the user
/// (`[shell] barstart`).
pub fn draw_start_logo(cx: f32, cy: f32, s: f32) {
    match super::state::BAR_START.get() {
        1 => draw_kite(cx, cy, s),
        2 if draw_own_start(cx, cy, s) => {}
        _ => draw_panes(cx, cy, s),
    }
}

/// The picture Settings made ready (`start_pic.rs`). It is read once, and again after another one was chosen.
/// False without a usable picture.
fn draw_own_start(cx: f32, cy: f32, s: f32) -> bool {
    static OWN: SyncCell<RefCell<(i32, Icon)>> = SyncCell::new(RefCell::new((-1, Icon::new())));
    let mut own = OWN.borrow_mut();
    let which = super::state::BAR_START_PIC.get();
    if own.0 != which {
        icon_free(&mut own.1);
        own.0 = which;
        let file = crate::log::exe_dir().join("start-button.png");
        own.1.src = std::fs::read(file).ok().and_then(|b| super::core_c1::decode_art_bytes(&b, 128));
    }
    if own.1.src.is_none() {
        return false;
    }
    draw_icon_tile(&mut own.1, cx, cy, s.round() as i32);
    true
}

/// Four panes on whole pixels, from light to deep blue.
fn draw_panes(cx: f32, cy: f32, s: f32) {
    let sz = (s * 0.88).round().max(12.0);
    let gap = (sz * 0.095).round().max(1.5);
    let pane = ((sz - gap) * 0.5).floor().max(4.0);
    let total = pane * 2.0 + gap;
    let (x0, y0) = ((cx - total * 0.5).round(), (cy - total * 0.5).round());
    let rad = (pane * 0.14).clamp(0.8, 2.0);
    for (i, c) in [rgba(76, 206, 255, 1.0), rgba(36, 178, 255, 1.0), rgba(18, 150, 245, 1.0), rgba(0, 120, 212, 1.0)].into_iter().enumerate() {
        let (x, y) = (x0 + (i % 2) as f32 * (pane + gap), y0 + (i / 2) as f32 * (pane + gap));
        fill_rr(x, y, x + pane, y + pane, rad, c, 1.0);
    }
}

/// The same four panes as the kite in the sky, each in one color, so that they stay clear at the size of a button.
fn draw_kite(cx: f32, cy: f32, s: f32) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
    use windows::Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1PathGeometry};
    /// Height of the panes in their own units, and the middle of them.
    const TALL: f32 = 186.3;
    const MIDDLE: f32 = -5.15;
    static SHAPES: SyncCell<RefCell<Vec<ID2D1PathGeometry>>> = SyncCell::new(RefCell::new(Vec::new()));
    let (Some(f), Some(rt), Some(br)) = (D2D.borrow().clone(), RT.borrow().clone(), BR.borrow().clone()) else { return };
    let mut shapes = SHAPES.borrow_mut();
    if shapes.is_empty() {
        for p in &crate::sky::PANES {
            // SAFETY: COM objects of this thread; the sink is closed before the shape is used.
            let g = unsafe {
                f.CreatePathGeometry().and_then(|g| {
                    let k = g.Open()?;
                    let at = |i: usize| windows_numerics::Vector2 { X: p.outline[i].0, Y: p.outline[i].1 };
                    k.BeginFigure(at(0), D2D1_FIGURE_BEGIN_FILLED);
                    for i in 1..p.outline.len() {
                        k.AddLine(at(i));
                    }
                    k.EndFigure(D2D1_FIGURE_END_CLOSED);
                    k.Close()?;
                    Ok(g)
                })
            };
            shapes.extend(g);
        }
    }
    let z = s.round() / TALL;
    // SAFETY: the target is drawing; the place it had comes back afterwards.
    unsafe {
        let mut old = Matrix3x2::default();
        rt.GetTransform(&mut old);
        let own = Matrix3x2 { M11: z, M12: 0.0, M21: 0.0, M22: z, M31: cx, M32: cy - MIDDLE * z };
        rt.SetTransform(&(own * old));
        for (g, p) in shapes.iter().zip(&crate::sky::PANES) {
            // The middle between the two ends of its gradient.
            let half = |shift: u32| (((p.colors.0 >> shift & 255) + (p.colors.1 >> shift & 255)) / 2) as i32;
            set_color(rgba(half(16), half(8), half(0), 1.0), 1.0);
            rt.FillGeometry(g, &br, None::<&ID2D1Brush>);
        }
        rt.SetTransform(&old);
    }
}

/// three windows side by side, in the color `PALETTE.glyph`.
pub fn draw_task_view(cx: f32, cy: f32, s: f32) {
    let sz = s.round();
    let x0 = (cx - s / 2.0).round();
    let y0 = (cy - s / 2.0).round();
    let rad = sz * 0.13;
    let sw = (sz * 0.16).round();
    let sr = rad.min(sw * 0.4);
    let mx = (sz * 0.24).round();
    let my = (sz * 0.20).round();
    let sy = (sz * 0.30).round();
    let c = PALETTE.borrow().glyph;
    fill_rr(x0, y0 + sy, x0 + sw, y0 + sz - sy, sr, c, 0.45);
    fill_rr(x0 + sz - sw, y0 + sy, x0 + sz, y0 + sz - sy, sr, c, 0.45);
    fill_rr(x0 + mx, y0 + my, x0 + sz - mx, y0 + sz - my, rad, c, 1.0);
}

/// network icon. LAN or both = the cable glyph; Wi-Fi = bars for `WIFI_Q`.
pub fn draw_net(cx: f32, cy: f32) {
    let net = NET.get();
    let tf = TF_GLYPH.borrow();
    let c = PALETTE.borrow().glyph;
    if net == NET_ETH || net == NET_BOTH {
        glyph(0xE839, tf.as_ref(), cx, cy, sf(16.0), c, 1.0);
    } else if net == NET_WIFI {
        let q = WIFI_Q.get();
        let bars: usize = if q >= 75 {
            4
        } else if q >= 50 {
            3
        } else if q >= 25 {
            2
        } else {
            1
        };
        const LV: [u16; 5] = [0, 0xE872, 0xE873, 0xE874, 0xE701];
        if bars < 4 {
            glyph(0xE701, tf.as_ref(), cx, cy, sf(16.0), c, 0.3);
        }
        glyph(LV[bars], tf.as_ref(), cx, cy, sf(16.0), c, 1.0);
    } else {
        glyph(0xF384, tf.as_ref(), cx, cy, sf(16.0), c, 1.0);
    }
}

// `vol_glyph` and `draw_battery` moved to `super::shell_gfx_base`.

/// Modern capsule battery style with bold percentage number directly inside the body (`BAT_STYLE = 1`).
pub fn draw_battery_number_inside(cx: f32, cy: f32, bw: f32, ink: D2D1_COLOR_F, pct_v: i32) {
    let bw = bw.round();
    let bh = sf(15.0).round();
    let nub = sf(2.0).max(2.0).round();
    let sw = sf(1.2).max(1.0);
    let l = (cx - (bw + nub + 1.0) * 0.5).round();
    let t = (cy - bh * 0.5).round();
    let r = l + bw;
    let b = t + bh;
    let rad = sf(4.0);
    let lv = pct_v.clamp(0, 100);
    let charging = CHARGING.get();
    let fill = if charging || lv >= 60 {
        rgba(34, 197, 94, 0.92)
    } else if lv <= 20 {
        rgba(239, 68, 68, 0.92)
    } else {
        rgba(245, 158, 11, 0.92)
    };
    // Subtle translucent base + semantic progress fill
    fill_rr(l, t, r, b, rad, ink, 0.16);
    let fw = ((r - l) * lv as f32 / 100.0).clamp(0.0, r - l);
    if fw > 1.5 {
        fill_rr(l, t, l + fw, b, rad, fill, 1.0);
    }
    stroke_rr(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rad, ink, 0.72, sw);
    fill_rr(r + 1.0, cy - bh * 0.22, r + 1.0 + nub, cy + bh * 0.22, nub * 0.5, ink, 0.8);
    // Bold high-contrast number centered inside capsule
    let txt = if charging { format!("{lv}") } else { format!("{lv}") };
    let num_col = if lv >= 55 || charging {
        rgba(12, 16, 26, 0.96)
    } else if LIGHT.get() {
        rgba(22, 24, 34, 0.95)
    } else {
        rgba(250, 252, 255, 0.98)
    };
    text(&txt, TF_XSC.borrow().as_ref(), l, t - sf(0.5), r, b + sf(0.5), num_col, 1.0);
}

// `draw_art` moved to `super::shell_gfx_base`.

/// draws a bitmap in (x, y)-(x+size, y+size), fully opaque.
pub fn draw_bitmap_at(b: &ID2D1Bitmap, x: f32, y: f32, size: f32) {
    let rc = rf(x, y, x + size, y + size);
    let rt_g = RT.borrow();
    if let Some(rt) = rt_g.as_ref() {
        unsafe {
            rt.DrawBitmap(
                b,
                Some(&rc as *const D2D_RECT_F),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            )
        };
    }
}

/// Fills `buf` (= `px[start..]`) scaled with Fant to `b` px and converted to PBGRA. False when a WIC step fails;
/// `icon_tile` remembers that too.
unsafe fn icon_tile_fill(
    wic: &IWICImagingFactory,
    src: &IWICBitmapSource,
    b: i32,
    n: i32,
    buf: &mut [u8],
) -> bool {
    let Ok(sc) = wic.CreateBitmapScaler() else {
        return false;
    };
    if sc.Initialize(src, b as u32, b as u32, WICBitmapInterpolationModeFant).is_err() {
        return false;
    }
    let Ok(cv) = wic.CreateFormatConverter() else {
        return false;
    };
    let init = cv.Initialize(
        &*sc,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapDitherTypeNone,
        None::<&IWICPalette>,
        0.0,
        WICBitmapPaletteTypeCustom,
    );
    if init.is_err() {
        return false;
    }
    cv.CopyPixels(std::ptr::null(), (n * 4) as u32, buf).is_ok()
}

/// Drawn from the picture of the icon, `b` px large, with a frame of `tile_margin()` around it.
fn tile_of(src: &IWICBitmapSource, b: i32) -> Option<ID2D1Bitmap> {
    let wic_g = WIC.borrow();
    let rt_g = RT.borrow();
    let m = tile_margin();
    let n = b + 2 * m;
    let start = ((m as usize) * (n as usize) + m as usize) * 4;
    let mut px = vec![0u8; (n as usize) * (n as usize) * 4];
    // SAFETY: the buffer holds n x n pixels; b x b of them are written from `start` on.
    if !unsafe { icon_tile_fill(wic_g.as_ref()?, src, b, n, &mut px[start..]) } {
        return None;
    }
    d2d_bitmap_bgra(rt_g.as_ref()?, n as u32, n as u32, &px, (n * 4) as u32)
}

/// The tile of `b` px. Kept only when it could be made, so that a failure while the theme or the scale changes doesn't
/// hide an icon for good.
pub fn icon_tile(ic: &mut Icon, b: i32) -> Option<ID2D1Bitmap> {
    if b < 8 {
        return None;
    }
    if ic.tile.is_none() || ic.tile_gen != RT_GEN.get() || ic.tile_sz != b {
        ic.tile = tile_of(ic.src.as_ref()?, b);
        ic.tile_gen = RT_GEN.get();
        ic.tile_sz = b;
    }
    ic.tile.clone()
}

/// An icon in the magnified dock: any size and place, not only whole pixels, or it would tremble. One large tile is
/// scaled down for it; making a new one for every size would be the most expensive part of every picture.
fn draw_icon_between(ic: &mut Icon, cx: f32, cy: f32, size: f32) {
    let b = src_px();
    if ic.big.is_none() || ic.big_gen != RT_GEN.get() || ic.big_sz != b {
        ic.big = ic.src.as_ref().and_then(|s| tile_of(s, b));
        ic.big_gen = RT_GEN.get();
        ic.big_sz = b;
    }
    let Some(t) = ic.big.clone() else { return draw_icon_tile(ic, cx, cy, size.round() as i32) };
    let whole = size * (b + 2 * tile_margin()) as f32 / b as f32;
    draw_bitmap_at(&t, cx - whole * 0.5, cy - whole * 0.5, whole);
}

/// the original Windows icon, a body of `B` px centered at (cx, cy). Drawn 1:1 with its `TileMargin` when there is a
/// tile, otherwise through `draw_icon_at`, and falls back to a neutral app glyph if no icon bitmap is available.
pub fn draw_icon_tile(ic: &mut Icon, cx: f32, cy: f32, bb: i32) {
    let mut b = bb;
    if b < 8 {
        b = 8;
    }
    if b > src_px() {
        b = src_px();
    }
    let m = tile_margin();
    let bx = (cx - b as f32 / 2.0).round();
    let by = (cy - b as f32 / 2.0).round();
    match icon_tile(ic, b) {
        Some(tb) => draw_bitmap_at(&tb, bx - m as f32, by - m as f32, (b + 2 * m) as f32),
        None => {
            if !super::core_c1::draw_icon_at_ok(ic, bx, by, b as f32, 1.0) {
                let pal = PALETTE.borrow();
                let rad = (b as f32 * 0.24).max(4.0);
                fill_rr(bx, by, bx + b as f32, by + b as f32, rad, pal.chip_hover, 0.95);
                glyph(0xE71D, TF_GLYPH.borrow().as_ref(), cx, cy, (b as f32 * 0.55).max(8.0), pal.glyph, 0.9);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Glass: full-screen picture and window position
// ---------------------------------------------------------------------------

/// An integer for `SetPropW`; only a mark.
fn prop_value(v: i32) -> HANDLE {
    HANDLE((v as isize) as *mut std::ffi::c_void)
}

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
    if !super::core_c1::glass_wanted() {
        return false;
    }
    if !force {
        // Capture / Game Quiet Mode (`0.8.0`): never issue passive desktop BitBlt captures
        // while a fullscreen game or active streaming/recording studio (OBS, Streamlabs, XSplit, RTSS)
        // is in foreground so frame pacing stays at 0% interference.
        if super::state::FULLSCREEN.get() || capture_tool_foreground() {
            return LIVE_SRC.borrow().is_some();
        }
        // Never stall hover magnification frames; refresh at most every 2000ms on normal taskbar redraws
        // (panels like Start Menu & Quick Settings pass force=true when opened).
        if super::state::DOCK_MAG_GAIN.get() > 0.01 {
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
    // Smooth 2-pass blur for true Acrylic / macOS Vibrancy frost behind Start Menu & Taskbar.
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

/// Fills `(l, t, r, b)` with the blurred live behind-window backdrop; falls back to `mica_fill`.
pub fn live_glass_fill(l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    let rad = aether_core::corners::round(r - l, b - t, rad, sf(1.0));
    if !super::core_c1::glass_wanted() {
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
    if !super::core_c1::glass_wanted() {
        return false;
    }
    let Some(wic) = WIC.borrow().as_ref().cloned() else {
        return false;
    };
    let (mw, mh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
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
    MICA_MON.set(RECT {
        left: 0,
        top: 0,
        right: mw,
        bottom: mh,
    });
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

// `mica_begin`, `mica_moved` moved to `super::shell_gfx_base`.

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------

/// The widget being pressed or dragged; -1 = none.
use aether_core::few::SortFew;
pub use super::pill_state::{layer_present, WG_PILL};
pub static DRAG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_FROM: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_TO: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static DRAG_DOWN_X: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static DRAG_X: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// The order of the app items that can be dragged.
pub static NSLOTS: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
pub static SLOTS: SyncCell<Cell<[i32; MAXITEMS as usize]>> = SyncCell::new(Cell::new([0; MAXITEMS as usize]));
static GLOW_APPLIED: SyncCell<Cell<RECT>> = SyncCell::new(Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }));

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn gstop(position: f32, color: D2D1_COLOR_F) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP { position, color }
}

fn rrect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> D2D1_ROUNDED_RECT {
    super::core_c1::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad })
}

// `path_file_part`, `mica_fill`, `SURF_BRUSHES` moved to `super::shell_gfx_base`.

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

/// Render a taskbar pill / segment surface respecting Live Screen Acrylic / Static Wallpaper / Solid + Opacity + Color Mode.
pub fn surface_taskbar(l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let fill = taskbar_backdrop_fill();
    let style = look(Look::Behind);
    if style == 0 && !crate::features::wallpaper::programs::wallapps_live_here() {
        live_glass_capture(false);
        live_glass_fill(l, t, r, b, rad);
    } else if taskbar_wants_static_mica() {
        mica_fill(l, t, r, b, rad);
    }
    if fill.a > 0.005 {
        fill_rr(l, t, r, b, rad, fill, 1.0);
    }
    let rr = if rad > 0.5 { rad - 0.5 } else { 0.0 };
    let ed = rrect(l + 0.5, t + 0.5, r - 0.5, b - 0.5, rr);
    let inner_ed = rrect(l + 1.5, t + 1.5, r - 1.5, b - 1.5, (rad - 1.5).max(0.0));
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if look(Look::Frame) != frame::THEME {
        return bar_frame(&rt, l, t, r, b, rad);
    }
    let is_seg = MODE.get() == MODE_SEGMENTED;
    if (GLASS_OK.get() || look(Look::Behind) == 1 || crate::features::wallpaper::windows::wallapps_active()) && !LIGHT.get() {
        let gen = RT_GEN.get();
        let (sh_br, rim_br) = {
            let mut cache = SURF_BRUSHES.borrow_mut();
            if cache.0 != gen || cache.1.is_none() || cache.2.is_none() {
                let sh = [gstop(0.0, rgba(255, 255, 255, 0.105)), gstop(1.0, rgba(255, 255, 255, 0.0))];
                let rim = [gstop(0.0, rgba(255, 255, 255, 0.34)), gstop(1.0, rgba(255, 255, 255, 0.09))];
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
                lb.SetEndPoint(v2(l, t + (b - t) * 0.48));
                rt.FillRoundedRectangle(&rrect(l, t, r, b, rad), &lb);
            }
            if is_seg {
                // Subtle outer dark hairline + crisp top specular glass highlight for 3D floating depth
                set_color(rgba(0, 0, 0, 0.24), 1.0);
                if let Some(br) = BR.borrow().as_ref() {
                    rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>);
                }
                if let Some(lb) = rim_br {
                    lb.SetStartPoint(v2(l, t));
                    lb.SetEndPoint(v2(l, b));
                    rt.DrawRoundedRectangle(&inner_ed, &lb, 1.0, None::<&ID2D1StrokeStyle>);
                    return;
                }
            } else if let Some(lb) = rim_br {
                lb.SetStartPoint(v2(l, t));
                lb.SetEndPoint(v2(l, b));
                rt.DrawRoundedRectangle(&ed, &lb, 1.0, None::<&ID2D1StrokeStyle>);
                return;
            }
        }
    }
    if LIGHT.get() && is_seg {
        // Crisp light-mode floating glass: soft white inner rim + delicate outer hairline
        set_color(rgba(255, 255, 255, 0.72), 1.0);
        if let Some(br) = BR.borrow().as_ref() {
            unsafe { rt.DrawRoundedRectangle(&inner_ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
        }
        set_color(rgba(0, 0, 0, 0.11), 1.0);
        if let Some(br) = BR.borrow().as_ref() {
            unsafe { rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
        }
        return;
    }
    set_color(PALETTE.borrow().line, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawRoundedRectangle(&ed, br, 1.0, None::<&ID2D1StrokeStyle>) };
    }
}

/// The chosen edge of the taskbar.
fn bar_frame(rt: &ID2D1DCRenderTarget, l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let pal = *PALETTE.borrow();
    let (c, w) = match look(Look::Frame) {
        frame::NONE => return,
        frame::BRIGHT => (if LIGHT.get() { rgba(0, 0, 0, 0.38) } else { rgba(255, 255, 255, 0.5) }, sf(1.2)),
        frame::ACCENT => (pal.accent, sf(1.6)),
        _ => (pal.line, 1.0),
    };
    let q = w / 2.0;
    set_color(c, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        // SAFETY: the target is drawing.
        unsafe { rt.DrawRoundedRectangle(&rrect(l + q, t + q, r - q, b - q, (rad - q).max(0.0)), br, w, None::<&ID2D1StrokeStyle>) };
    }
}

/// The taskbar behind its things, in the chosen shape. `bar` = the visible bar, `items` = what lies on it: kind, place
/// and length along it.
fn bar_shape(pi: i32, bar: D2D_RECT_F, rad: f32, items: &[(i32, f32, f32)]) {
    let kind = look(Look::Shape);
    if kind == shape::CAPSULE {
        return surface_taskbar(bar.left, bar.top, bar.right, bar.bottom, rad);
    }
    // Where nothing at all is painted, a click would go to the window below.
    fill_rr(bar.left, bar.top, bar.right, bar.bottom, 0.0, rgba(0, 0, 0, 0.012), 1.0);
    let edge = crate::features::bar_place::edge_of(pi);
    let lies = edge < 2;
    // The part of the bar at the edge of the screen, `d` thick.
    let at_edge = |d: f32| match edge {
        1 => rf(bar.left, bar.top, bar.right, bar.top + d),
        2 => rf(bar.left, bar.top, bar.left + d, bar.bottom),
        3 => rf(bar.right - d, bar.top, bar.right, bar.bottom),
        _ => rf(bar.left, bar.bottom - d, bar.right, bar.bottom),
    };
    let thick = if lies { bar.bottom - bar.top } else { bar.right - bar.left };
    let round = super::state::BAR_ROUND.get() as f32 / 100.0;
    match kind {
        shape::SHELF => {
            let d = (thick * 0.42).round();
            let r = at_edge(d);
            surface_taskbar(r.left, r.top, r.right, r.bottom, (d * 0.5 * round).round());
        }
        shape::LINE => {
            let d = sf(3.0);
            let r = at_edge(d);
            fill_rr(r.left, r.top, r.right, r.bottom, d / 2.0, PALETTE.borrow().accent, 0.9);
        }
        _ => {}
    }
    // Every app gets a plate of its own in "Tiles". What has words on it always gets one, or they couldn't be read on
    // the wallpaper; neighbors share it.
    let words = |ty: i32| match ty {
        IT_APP | IT_START | IT_TASKVIEW | super::state::IT_GAP | super::state::IT_LINE => false,
        IT_SEARCH => super::core_c2::search_field(),
        _ => true,
    };
    let mut plates: Vec<(f32, f32, bool)> = Vec::new();
    for &(ty, at, len) in items {
        let w = words(ty);
        if !w && (kind != shape::TILES || matches!(ty, super::state::IT_GAP | super::state::IT_LINE)) {
            continue;
        }
        match plates.last_mut() {
            Some(p) if w && p.2 && at - p.1 < sf(20.0) => p.1 = at + len,
            _ => plates.push((at, at + len, w)),
        }
    }
    let (out, gap) = (sf(4.0).min(thick * 0.1), sf(1.5));
    let rad = ((thick - 2.0 * out) * 0.5 * round).round();
    for (a, b, w) in plates {
        // Beside each other they need a gap; one with words gets a little more room at its ends.
        let (a, b) = if w && kind != shape::TILES { (a - sf(2.0), b + sf(2.0)) } else { (a + gap, b - gap) };
        if lies {
            surface_taskbar(a, bar.top + out, b, bar.bottom - out, rad.min((b - a) * 0.5));
        } else {
            surface_taskbar(bar.left + out, a, bar.right - out, b, rad.min((b - a) * 0.5));
        }
    }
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

// `surface` moved to `super::shell_gfx_base`.

/// two texts of different sizes on one baseline ("21.41" large + "WIB" small).
#[allow(clippy::too_many_arguments)]
pub fn text_pair(
    a: &str,
    fa: Option<&IDWriteTextFormat>,
    b: &str,
    fb: Option<&IDWriteTextFormat>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ca: D2D1_COLOR_F,
    cb: D2D1_COLOR_F,
) {
    let (Some(fa), Some(fb)) = (fa, fb) else { return };
    let Some(dw) = DW.borrow().as_ref().cloned() else { return };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let s = to_wide(&copy_wide(&format!("{} {}", a, b), 96));
    let n = s.len() as u32;
    let la = (to_wide(a).len() as u32).min(n);
    let Ok(l) = (unsafe { dw.CreateTextLayout(&s, fa, w, h) }) else { return };
    let rb = DWRITE_TEXT_RANGE { startPosition: la, length: n - la };
    unsafe {
        let _ = l.SetFontSize(fb.GetFontSize(), rb);
        let _ = l.SetFontWeight(fb.GetFontWeight(), rb);
        if let Some(b2) = BR2.borrow().as_ref() {
            b2.SetColor(&cb);
            let _ = l.SetDrawingEffect(b2, rb);
        }
    }
    set_color(ca, 1.0);
    if let Some(br) = BR.borrow().as_ref() {
        unsafe { rt.DrawTextLayout(v2(x, y), &l, br, D2D1_DRAW_TEXT_OPTIONS_NONE) };
    }
}

// `media_source_name` moved to `super::shell_gfx_base`.

/// One item in a window that is `w` wide and `h` high. In a taskbar that stands, the item gets its own small area and
/// draws there as if it began at 0.
fn draw_item_in(idx: i32, w: f32, h: f32) {
    let Some(it) = ITEMS.borrow().get(idx as usize).copied() else { return };
    if crate::features::bar_place::side_of(it.pill) == 0 {
        return draw_item(idx, h);
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let mut old = Matrix3x2::default();
    // SAFETY: the render target of this drawing; the transform is put back.
    unsafe {
        rt.GetTransform(&mut old);
        rt.SetTransform(&Matrix3x2 { M32: old.M32 + it.dx.round(), ..old });
    }
    draw_item_at(idx, 0.0, w, it.w);
    unsafe { rt.SetTransform(&old) };
}

/// draws one item of the taskbar (program, Start, clock, media, tray icon).
pub fn draw_item(idx: i32, h: f32) {
    let Some((x, w)) = ITEMS.borrow().get(idx as usize).map(|i| (i.dx, i.w)) else { return };
    draw_item_at(idx, x, w, h);
}

/// The dock as it looks right now, grown under the pointer. For a dock that stands at the side `along` goes down.
pub struct MacDockLayout {
    /// The visible bar without the room around it.
    pub bar: D2D_RECT_F,
    /// Item, place and length along the dock, and how much it has grown.
    pub items: Vec<(i32, crate::dock_wave::Grown)>,
    pub sep: [f32; G_COUNT as usize],
}

/// Does this item grow with the wave? Those with a name beside the icon don't.
fn grows(it: &Item) -> bool {
    match it.ty {
        IT_APP => super::core_c2::app_label(it.app).is_none(),
        IT_SEARCH => !super::core_c2::search_field(),
        IT_START | IT_TASKVIEW => true,
        _ => false,
    }
}

pub fn compute_mac_dock_layout(pi: i32, fw: f32, fh: f32) -> Option<MacDockLayout> {
    use crate::dock_wave::{Cell, Grown, Spread};
    let (ends, out) = crate::features::bar_place::dock_mag_pad(pi);
    if ends <= 0 && out <= 0 {
        return None;
    }
    let (ends, out) = (ends as f32, out as f32);
    let edge = crate::features::bar_place::edge_of(pi);
    let long = if edge >= 2 { fh } else { fw };

    let n = NITEMS.get().max(0) as usize;
    let mut own: Vec<(i32, Item)> =
        ITEMS.borrow().iter().take(n).enumerate().filter(|(_, it)| it.pill == pi).map(|(i, it)| (i as i32, *it)).collect();
    own.sort_few_by(|a, b| a.1.dx.total_cmp(&b.1.dx));

    let gain = if super::state::DOCK_MAG_PILL.get() == pi { super::state::DOCK_MAG_GAIN.get().clamp(0.0, 1.0) } else { 0.0 };
    let at = super::state::DOCK_MAG_X.get();
    let mut sep = SEP_X.get();
    let mut ends_now = (ends, long - ends);
    let items: Vec<(i32, Grown)> = if super::state::BAR_ZOOM.get() == 2 && gain > 0.002 && at >= 0.0 {
        let cells = own.iter().map(|(_, it)| Cell { at: it.dx, len: it.w, grows: grows(it) }).collect();
        let wave = crate::features::bar_place::dock_wave_now(gain);
        let s = Spread::new(cells, at, crate::features::bar_place::slot_w(), &wave);
        if ends > 0.0 {
            ends_now = (s.moved(ends), s.moved(long - ends));
            for x in sep.iter_mut().take(NSEP.get().clamp(0, G_COUNT) as usize) {
                *x = s.moved(*x);
            }
            own.iter().map(|(i, _)| *i).zip(s.grown()).collect()
        } else {
            // The dock keeps its length: the icons grow where they are.
            own.iter().zip(s.grown()).map(|((i, it), g)| (*i, Grown { at: it.dx, len: it.w, by: g.by })).collect()
        }
    } else {
        // "Subtle": only the icon under the pointer.
        let peak = if super::state::BAR_ZOOM.get() == 1 { super::core_c1::zoom_peak() } else { 0.0 };
        own.iter().map(|(i, it)| (*i, Grown { at: it.dx, len: it.w, by: if it.ty == IT_APP && grows(it) { peak * it.hov } else { 0.0 } })).collect()
    };
    let (a, b) = ends_now;
    let bar = match edge {
        1 => rf(a, 0.0, b, fh - out),
        2 => rf(0.0, a, fw - out, b),
        3 => rf(out, a, fw, b),
        _ => rf(a, out, b, fh),
    };
    Some(MacDockLayout { bar, items, sep })
}

/// How much a program on a bar without room around it (the straight taskbar, the small one) grows. Nothing is pushed
/// aside there.
fn app_magnify_for(idx: i32, pill: i32) -> f32 {
    if SMALL.get() || pill >= NBOTTOM {
        return 0.0;
    }
    let items = ITEMS.borrow();
    let Some(it) = items.get(idx as usize) else { return 0.0 };
    let peak = super::core_c1::zoom_peak().min(0.48);
    if super::state::BAR_ZOOM.get() != 2 {
        return peak * it.hov;
    }
    let n = NITEMS.get().max(0) as usize;
    let up = items.iter().take(n).filter(|i| i.pill == pill && i.ty == IT_APP).fold(0.0f32, |m, i| m.max(i.hov));
    if up <= 0.005 || super::state::DOCK_HPILL.get() != pill || DOCK_HX.get() < 0.0 {
        return peak * it.hov;
    }
    crate::dock_wave::Wave { peak: peak * up, ..crate::features::bar_place::dock_wave_now(1.0) }.at((it.dx + it.w * 0.5 - DOCK_HX.get()) / crate::features::bar_place::slot_w().max(1.0))
}

/// Everything drawn while this lives is larger. Its side at the edge of the screen stays where it is.
struct Larger(ID2D1DCRenderTarget, Matrix3x2);

impl Larger {
    fn begin(k: f32, cx: f32, cy: f32, edge: i32) -> Option<Self> {
        let rt = RT.borrow().as_ref().cloned()?;
        let half = icon_size() as f32 * 0.5;
        let (px, py) = match edge {
            1 => (cx, cy - half),
            2 => (cx - half, cy),
            3 => (cx + half, cy),
            _ => (cx, cy + half),
        };
        let mut old = Matrix3x2::default();
        // SAFETY: the target of this drawing; `drop` puts the old transform back.
        unsafe {
            rt.GetTransform(&mut old);
            let own = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: px * (1.0 - k), M32: py * (1.0 - k) };
            rt.SetTransform(&(own * old));
        }
        Some(Self(rt, old))
    }
}

impl Drop for Larger {
    fn drop(&mut self) {
        // SAFETY: the same target, still drawing.
        unsafe { self.0.SetTransform(&self.1) };
    }
}

/// One part by itself, for its picture in edit mode. It borrows a place behind the items that are in use.
pub fn draw_part_alone(p: Part, x: f32, w: f32, h: f32) {
    let Some((ty, _)) = super::core_c2::bar_part(p, false) else { return };
    items_ensure();
    let at = NITEMS.get().max(0);
    if at >= super::state::MAXITEMS {
        return;
    }
    // Shown as it is on the taskbar that lies at the bottom, wherever the real one is.
    let own = Item { ty, app: -1, group: -1, pill: super::state::P_SECOND, x, w, hov: 0.0, dx: x, act: 0.0 };
    let old = std::mem::replace(&mut ITEMS.borrow_mut()[at as usize], own);
    let edge = super::state::BAR2.replace(0);
    draw_item_at_ex(at, x, w, 0.0, h, None);
    super::state::BAR2.set(edge);
    ITEMS.borrow_mut()[at as usize] = old;
}

fn draw_item_at(idx: i32, x: f32, w: f32, h: f32) {
    draw_item_at_ex(idx, x, w, 0.0, h, None);
}

/// `mac_boost` = how much the item has grown in the magnified dock; its place already has the right length then.
fn draw_item_at_ex(idx: i32, x: f32, w: f32, top_y: f32, bot_y: f32, mac_boost: Option<f32>) {
    let it = {
        let v = ITEMS.borrow();
        let Some(it) = v.get(idx as usize).copied() else { return };
        it
    };
    let h = bot_y - top_y;
    let pal = *PALETTE.borrow();
    let stands = crate::features::bar_place::side_of(it.pill) != 0;
    // Between whole pixels while it grows, or it would tremble.
    let grown = mac_boost.is_some_and(|b| b > 0.001);
    let mid = |v: f32| if grown { v } else { v.round() };
    let (cx, cy) = (mid(x + w / 2.0), mid(top_y + h / 2.0));
    let ic = if it.ty == IT_APP && super::core_c2::app_label(it.app).is_none() {
        (icon_size() as f32).min(it.w - sf(4.0)) // closer together when there are many
    } else {
        icon_size() as f32
    };
    let top = it.pill >= P_TOP;
    let pressed = PRESSED.get() == idx;
    // In the slim bar of "Top bar and dock" things look like in the classic bar.
    let slim = MODE.get() == super::state::MODE_SPLIT && it.pill == 2;
    let dock = crate::features::bar_place::dock_look() && !top && !slim && it.pill != super::state::P_SECOND;
    let ins = if top { sf(3.0) } else { sf(1.0) };
    let vins = if dock { ((h - sf(42.0) * crate::features::bar_place::bar_scale()) / 2.0).round().max(sf(3.0)) } else { sf(4.0) };
    let bg = if stands {
        let v = if dock { ((w - sf(42.0) * crate::features::bar_place::bar_scale()) / 2.0).round().max(sf(3.0)) } else { sf(4.0) };
        rf(x + v, top_y + ins, x + w - v, bot_y - ins)
    } else {
        rf(x + ins, top_y + vins, x + w - ins, bot_y - vins)
    };
    let rad = if dock { sf(12.0) } else { sf(5.0) };
    if it.ty == IT_APP && APPS.borrow().get(it.app as usize).is_some_and(|a| a.flash) {
        fill_rr(bg.left, bg.top, bg.right, bg.bottom, rad, pal.flash, 1.0);
    }
    let hover_bg = !top && (it.ty != IT_APP || (dock && mac_boost.is_none())) && !matches!(it.ty, super::state::IT_GAP | super::state::IT_LINE);
    if it.hov > 0.01 && hover_bg && !grown {
        fill_rr(bg.left, bg.top, bg.right, bg.bottom, rad, if pressed { pal.press } else { pal.hover }, it.hov);
    }
    let small = SMALL.get();
    let _grown = if grown && it.ty != IT_APP { Larger::begin(1.0 + mac_boost.unwrap_or(0.0), cx, cy, crate::features::bar_place::edge_of(it.pill)) } else { None };
    match it.ty {
        IT_APP => {
            let Some((launch, nw)) = APPS.borrow().get(it.app as usize).map(|a| (a.launch.clone(), a.wins.len())) else {
                return;
            };
            let mut mag = mac_boost.unwrap_or_else(|| app_magnify_for(idx, it.pill));
            if DRAG_ON.get() && idx == DRAG_ITEM.get() {
                mag = mag.max(0.18);
            } else if SETTLE_K.get() > 0.0 && it.app == SETTLE_APP.get() {
                mag = mag.max(0.18 * SETTLE_K.get());
            }
            let whole = ic * (1.0 + mag);
            let mut s = if mac_boost.is_some() { whole } else { whole.min((h.min(w) - sf(4.0)).max(ic)) };
            if pressed && !DRAG_ON.get() {
                s -= sf(2.0);
            }
            // The side of the icon at the edge of the screen stays where it is; it grows toward the desktop.
            let grown = if mac_boost.is_some() {
                let peak = super::core_c1::zoom_peak().max(0.1);
                (s - ic).max(0.0) * 0.5 + sf(super::state::BAR_ZOOM_LIFT.get().clamp(0, 24) as f32) * (mag / peak).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let edge = crate::features::bar_place::edge_of(it.pill);
            let mut lift = match edge {
                1 => -grown,
                0 => grown,
                _ => 0.0,
            };
            // With a name the icon sits at the left and the marks below it follow.
            let label = super::core_c2::app_label(it.app);
            let cx = if label.is_some() {
                (x + crate::features::bar_place::slot_w() / 2.0).round()
            } else {
                match edge {
                    2 => cx + grown,
                    3 => cx - grown,
                    _ => cx,
                }
            };
            let bouncing = {
                let bk = BOUNCE_KEY.borrow();
                !bk.is_empty() && *bk == launch && nw == 0
            };
            if bouncing {
                let t = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }.saturating_sub(BOUNCE_START.get());
                if t < 1500 {
                    lift += sf(8.0) * ((t as f32) * std::f32::consts::PI / 300.0).sin().abs() * (1.0 - t as f32 / 1500.0);
                }
            }
            if let Some(a) = APPS.borrow_mut().get_mut(it.app as usize) {
                if mag > 0.001 {
                    draw_icon_between(&mut a.icon, cx, cy - sf(1.0) - lift, s);
                } else {
                    draw_icon_tile(&mut a.icon, cx, cy - sf(1.0) - lift, s.round() as i32);
                }
            }
            if let Some(n) = label {
                let _own = crate::lang::raw();
                let lx = x + crate::features::bar_place::slot_w() - sf(2.0);
                text(&n, TF_TRAY.borrow().as_ref(), lx, top_y, x + w - sf(6.0), bot_y, mix_c(pal.sub, pal.text, 0.35 + 0.65 * it.act), 1.0);
            }
            let wins = APPS.borrow().get(it.app as usize).map(|a| a.wins.clone()).unwrap_or_default();
            let by = bot_y - sf(if dock { 5.0 } else { 4.0 });
            let bar = nw > 0 && crate::features::windows_compat::taskbar_api::draw_button_extras(&wins, cx, cy - sf(1.0) - lift, s, by);
            if nw > 0 && !bar {
                if stands {
                    // At the edge of the screen, along the taskbar
                    let e = sf(if dock { 5.0 } else { 3.0 });
                    let (at, left) = if edge == 2 { (x + e, true) } else { (x + w - e, false) };
                    draw_mark(cy, w, it.act, nw, |a, b, d, r, c, o| {
                        let (l, r_) = if left { (at, at + d) } else { (at - d, at) };
                        fill_rr(l, a, r_, b, r, c, o);
                    });
                    return;
                }
                draw_mark(cx, w, it.act, nw, |a, b, d, r, c, o| fill_rr(a, by - d, b, by, r, c, o));
            }
        }
        IT_NOTE => {
            let ix = x + sf(10.0);
            let tx = ix + ic + sf(10.0);
            draw_icon_tile(&mut NOTE_ICON.borrow_mut(), ix + ic / 2.0, cy, ic.round() as i32);
            text(NOTE_T1, TF_TITLE.borrow().as_ref(), tx, cy - sf(17.0), x + w - sf(2.0), cy + sf(1.0), pal.text, 1.0);
            text(NOTE_T2, TF_SUB.borrow().as_ref(), tx, cy - sf(1.0), x + w - sf(2.0), cy + sf(15.0), pal.sub, 1.0);
        }
        IT_SEARCH if !stands && super::core_c2::search_field() => {
            let (l, r, half) = (x + sf(4.0), x + w - sf(4.0), sf(17.0).min(h * 0.5 - sf(4.0)));
            fill_rr(l, cy - half, r, cy + half, half, pal.text, if it.hov > 0.01 { 0.13 } else { 0.08 });
            glyph(0xE721, TF_GLYPH.borrow().as_ref(), l + sf(17.0), cy, sf(14.0), pal.glyph, 1.0);
            text("Search", TF_TRAY.borrow().as_ref(), l + sf(33.0), cy - half, r - sf(8.0), cy + half, pal.sub, 1.0);
        }
        IT_SEARCH => glyph(0xE721, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        // These two grow with the app icons.
        IT_START => draw_start_logo(cx, cy, if small { sf(17.0) } else { sf(22.0) } * crate::features::bar_place::bar_scale()),
        IT_TASKVIEW => draw_task_view(cx, cy, if small { sf(16.0) } else { sf(19.0) } * crate::features::bar_place::bar_scale()),
        IT_NET => draw_net(cx, cy),
        IT_VOL if look_on(Look::VolPercent) => {
            let pct = format!("{}%", if MUTE.get() { 0 } else { VOL.get().max(0) });
            if stands {
                glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), cx, cy - sf(7.0), sf(16.0), pal.glyph, 1.0);
                under(&pct, x, w, cy, pal.text);
            } else {
                glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), (x + crate::features::bar_place::tray_w() / 2.0).round(), cy, sf(16.0), pal.glyph, 1.0);
                text(&pct, TF_TRAY.borrow().as_ref(), x + crate::features::bar_place::tray_w() - sf(4.0), top_y, x + w, bot_y, pal.text, 1.0);
            }
        }
        IT_VOL => glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        IT_BAT if stands => {
            let bg_c = if LIGHT.get() { rgba(251, 250, 254, 1.0) } else { rgba(18, 22, 50, 1.0) };
            let pct_v = if BAT.get() < 0 { 100 } else { BAT.get() };
            match look(Look::Battery) {
                1 => draw_battery_number_inside(cx, cy, sf(26.0), pal.glyph, pct_v),
                2 => draw_battery(cx, cy, sf(19.0), pal.glyph, bg_c),
                3 => middle(&format!("{pct_v}%"), TF_XS.borrow().as_ref(), x, w, cy - sf(8.0), cy + sf(8.0), pal.text),
                _ => {
                    draw_battery(cx, cy - sf(7.0), sf(19.0), pal.glyph, bg_c);
                    under(&format!("{pct_v}%"), x, w, cy, pal.text);
                }
            }
        }
        IT_BAT => {
            let bg_c = if LIGHT.get() { rgba(251, 250, 254, 1.0) } else { rgba(18, 22, 50, 1.0) };
            let pct_v = if BAT.get() < 0 { 100 } else { BAT.get() };
            match look(Look::Battery) {
                1 => draw_battery_number_inside(cx, cy, sf(26.0), pal.glyph, pct_v),
                2 => draw_battery(cx, cy, sf(19.0), pal.glyph, bg_c),
                3 => middle(&format!("{pct_v}%"), TF_TRAY.borrow().as_ref(), x, w, top_y, bot_y, pal.text),
                _ => {
                    draw_battery((x + crate::features::bar_place::tray_w() / 2.0).round(), cy, sf(19.0), pal.glyph, bg_c);
                    let pct = format!("{pct_v}%");
                    text(&pct, TF_TRAY.borrow().as_ref(), x + crate::features::bar_place::tray_w() - sf(4.0), top_y, x + w, bot_y, pal.text, 1.0);
                }
            }
        }
        IT_TCLOCK if stands => {
            // "21.41" / "5 Nov": without the time zone and the day of the week there is room for both.
            let date = DATE_SHORT.borrow().clone();
            if !look_on(Look::ClockDay) {
                return middle(&TIME.borrow(), TF_SS.borrow().as_ref(), x, w, cy - sf(9.0), cy + sf(9.0), pal.text);
            }
            middle(&TIME.borrow(), TF_SS.borrow().as_ref(), x, w, cy - sf(17.0), cy + sf(1.0), pal.text);
            let day = date.split_once(", ").map_or(date.as_str(), |d| d.1);
            under(day, x, w, cy, pal.sub);
        }
        IT_TCLOCK => {
            if slim {
                let _own = crate::lang::raw();
                let t = super::core_c2::slim_clock();
                text(&t, TF_SS.borrow().as_ref(), x + sf(10.0), cy - sf(10.0), x + w, cy + sf(10.0), pal.text, 1.0);
                return;
            }
            if !look_on(Look::ClockDay) {
                return text(&TIME_TZ.borrow(), TF_SS.borrow().as_ref(), x + sf(10.0), top_y, x + w, bot_y, pal.text, 1.0);
            }
            // clock on two lines: "21.41 WIB" / "Thu, 5 Nov"
            text(&TIME_TZ.borrow(), TF_SS.borrow().as_ref(), x + sf(10.0), cy - sf(17.0), x + w, cy + sf(1.0), pal.text, 1.0);
            text(&DATE_SHORT.borrow(), TF_XS.borrow().as_ref(), x + sf(10.0), cy, x + w, cy + sf(17.0), pal.sub, 1.0);
        }
        IT_BELL => glyph(0xEA8F, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        super::state::IT_LINE if stands => fill_rr((x + w * 0.26).round(), cy, (x + w * 0.74).round(), cy + 1.0, 0.0, pal.sep, 1.0),
        super::state::IT_LINE => fill_rr(cx, top_y + (h * 0.26).round(), cx + 1.0, top_y + (h * 0.74).round(), 0.0, pal.sep, 1.0),
        super::state::IT_STAT | super::state::IT_WEATHER | super::state::IT_SPEED..=super::state::IT_TITLE => {
            if stands {
                super::widgets::bar_widget_draw_standing(it.ty, x, w, h)
            } else if top_y.abs() > 0.5 {
                if let Some(rt) = RT.borrow().as_ref().cloned() {
                    let mut old = Matrix3x2::default();
                    unsafe {
                        rt.GetTransform(&mut old);
                        rt.SetTransform(&Matrix3x2 { M32: old.M32 + top_y, ..old });
                    }
                    super::widgets::bar_widget_draw(it.ty, x, w, h);
                    unsafe { rt.SetTransform(&old) };
                }
            } else {
                super::widgets::bar_widget_draw(it.ty, x, w, h)
            }
        }
        super::state::IT_KBD => {
            let t = crate::features::kbd::sign();
            let tw = measure_text(&t, TF_XS.borrow().as_ref());
            text(crate::lang::keep(&t), TF_XS.borrow().as_ref(), cx - tw * 0.5, cy - sf(9.0), cx + tw * 0.5 + sf(2.0), cy + sf(9.0), pal.text, 1.0);
        }
        IT_USB => glyph(0xE88E, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        super::state::IT_PRINTER => {
            let (jobs, prob) = crate::features::printers::state();
            let col = if prob { rgba(240, 140, 48, 1.0) } else { pal.glyph };
            glyph(0xE749, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), col, 1.0);
            if jobs > 0 || prob {
                let bx = cx + sf(4.0);
                let by = cy + sf(2.0);
                let badge = if prob { rgba(224, 68, 56, 1.0) } else { pal.accent };
                fill_rr(bx, by, bx + sf(13.0), by + sf(12.0), sf(6.0), badge, 1.0);
                let lbl = if prob && jobs == 0 {
                    "!".to_string()
                } else if jobs > 9 {
                    "9+".to_string()
                } else {
                    jobs.to_string()
                };
                text(&lbl, TF_XS.borrow().as_ref(), bx, by - sf(1.0), bx + sf(13.0), by + sf(12.0), rgba(255, 255, 255, 1.0), 1.0);
            }
        }
        IT_CHEV => glyph(
            if crate::features::tray::flyout_open() { 0xE70D } else { 0xE70E },
            TF_GLYPH_SM.borrow().as_ref(),
            cx,
            cy,
            sf(12.0),
            pal.glyph,
            1.0,
        ),
        IT_CLOCK => {
            // clock pill: "21.41" large + "WIB", the full date below
            let (time, tz) = (TIME.borrow().clone(), TZ.borrow().clone());
            text_pair(
                &time,
                TF_HUGE.borrow().as_ref(),
                &tz,
                TF_TZ.borrow().as_ref(),
                x + sf(22.0),
                sf(10.0),
                w - sf(30.0),
                sf(50.0),
                pal.text,
                pal.sub,
            );
            text(&DATE.borrow(), TF_B.borrow().as_ref(), x + sf(22.0), sf(56.0), x + w - sf(12.0), sf(76.0), pal.sub, 1.0);
        }
        IT_MEDIA_MAIN => {
            let art = sf(56.0);
            let ax = x + sf(14.0);
            let tx = if media_has_art() {
                draw_art(ax, cy - art / 2.0, art);
                ax + art + sf(14.0)
            } else {
                ax
            };
            let src = media_source_name(64);
            let (artist, title) = {
                let m = MEDIA.borrow();
                (from_wide(&m.artist), from_wide(&m.title))
            };
            let sub = if !artist.is_empty() && !src.is_empty() {
                copy_wide(&format!("{} \u{00B7} {}", artist, src), 300)
            } else {
                copy_wide(if !artist.is_empty() { &artist } else { &src }, 300)
            };
            text(crate::lang::keep(&title), TF_T2.borrow().as_ref(), tx, cy - sf(21.0), x + w - sf(4.0), cy, pal.text, 1.0);
            let sub_s: &str = if sub.is_empty() { " " } else { &sub };
            text(sub_s, TF_S.borrow().as_ref(), tx, cy + sf(1.0), x + w - sf(4.0), cy + sf(20.0), pal.sub, 1.0);
        }
        IT_MEDIA_PREV | IT_MEDIA_NEXT => {
            let r = sf(16.0);
            if it.hov > 0.01 {
                fill_rr(cx - r, cy - r, cx + r, cy + r, r, if pressed { pal.press } else { pal.hover }, it.hov);
            }
            let g = if it.ty == IT_MEDIA_PREV { 0xE892 } else { 0xE893 };
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), cx, cy, sf(14.0), pal.glyph, 1.0);
        }
        IT_MEDIA_PLAY => {
            let r = sf(19.0);
            fill_rr(cx - r, cy - r, cx + r, cy + r, r, mix_c(pal.accent, rgba(255, 255, 255, 1.0), it.hov * 0.12), 1.0);
            let g = if MEDIA.borrow().status == 4 { 0xE769 } else { 0xE768 };
            glyph(g, TF_GLYPH_MD.borrow().as_ref(), cx, cy, sf(14.0), rgba(255, 255, 255, 1.0), 1.0);
        }
        _ => {}
    }
}

/// The mark of a running program around `mid`: `act` = how far it is in front, `nw` = its windows. `put` paints from
/// one place to another along the taskbar: (from, to, thickness, roundness, color, opacity).
fn draw_mark(mid: f32, w: f32, act: f32, nw: usize, put: impl Fn(f32, f32, f32, f32, D2D1_COLOR_F, f32)) {
    let pal = *PALETTE.borrow();
    let c = mix_c(pal.dot, pal.accent, act);
    let line = |len: f32, d: f32| put(mid - len / 2.0, mid + len / 2.0, d, d / 2.0, c, 1.0);
    match look(Look::Mark) {
        mark::NONE => {}
        mark::DOT => line(sf(4.5), sf(4.5)),
        mark::LINE => line(sf(10.0) + sf(8.0) * act, sf(3.0)),
        mark::WIDE => line((w - sf(12.0)).max(sf(10.0)), sf(2.5)),
        mark::PER_WINDOW => {
            let (n, d, step) = (nw.min(4), sf(4.0), sf(6.5));
            let from = mid - (n as f32 - 1.0) * step / 2.0;
            for i in 0..n {
                let at = from + i as f32 * step;
                put(at - d / 2.0, at + d / 2.0, d, d / 2.0, c, 1.0);
            }
        }
        mark::LIGHT => {
            // A few soft layers look like light and cost no brush.
            for (len, d, o) in [(26.0f32, 7.0f32, 0.12f32), (18.0, 5.0, 0.22), (10.0, 3.0, 0.85)] {
                let half = sf(len) * (0.75 + 0.25 * act) / 2.0;
                put(mid - half, mid + half, sf(d), sf(d) / 2.0, c, o * (0.6 + 0.4 * act));
            }
        }
        // a dot that widens into an accent line when its window has the focus
        _ => line(sf(5.0) + sf(9.0) * act, sf(5.0) - sf(1.5) * act),
    }
}

/// A line of text in the middle of a standing taskbar.
fn middle(t: &str, f: Option<&IDWriteTextFormat>, x: f32, w: f32, top: f32, bottom: f32, c: D2D1_COLOR_F) {
    let tw = measure_text(t, f);
    let l = (x + (w - tw) / 2.0).max(x);
    text(t, f, l, top, x + w, bottom, c, 1.0);
}

/// The small line below a picture there. `cy` = the middle of the item.
pub fn under(t: &str, x: f32, w: f32, cy: f32, c: D2D1_COLOR_F) {
    middle(t, TF_XS.borrow().as_ref(), x, w, cy + sf(2.0), cy + sf(17.0), c);
}

/// a shine on the dock's rim that follows the pointer, and a soft glow inside.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RimBrushKey {
    gen: i32,
    light: bool,
    accent: (u8, u8, u8),
    ink: (u8, u8, u8),
}

fn c_rgb(c: D2D1_COLOR_F) -> (u8, u8, u8) {
    (
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Cached radial gradient brushes for `dock_rim()` (recreated only when RT_GEN, theme, or accent changes).
static RIM_BRUSHES: SyncCell<
    RefCell<Option<(RimBrushKey, Option<ID2D1RadialGradientBrush>, Option<ID2D1RadialGradientBrush>)>>,
> = SyncCell::new(RefCell::new(None));

pub fn dock_rim(w: f32, h: f32, rad: f32) {
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let hx = DOCK_HX.get();
    let key = RimBrushKey {
        gen: RT_GEN.get(),
        light,
        accent: c_rgb(pal.accent),
        ink: c_rgb(pal.accent_ink),
    };
    let (rb_stroke, rb_glow) = {
        let mut cache = RIM_BRUSHES.borrow_mut();
        let hit = cache.as_ref().is_some_and(|(k, _, _)| *k == key);
        if !hit {
            let mut hot = if light { pal.accent } else { rgba(255, 255, 255, 1.0) };
            hot.a = if light { 0.65 } else { 0.90 };
            let mut mid = if light { pal.accent } else { pal.accent_ink };
            mid.a = if light { 0.30 } else { 0.50 };
            let mut transparent_accent = pal.accent_ink;
            transparent_accent.a = 0.0;
            let st = [gstop(0.0, hot), gstop(0.42, mid), gstop(1.0, transparent_accent)];
            let mut glow = pal.accent_ink;
            glow.a = if light { 0.10 } else { 0.16 };
            let mut clear_glow = pal.accent_ink;
            clear_glow.a = 0.0;
            let s2 = [gstop(0.0, glow), gstop(1.0, clear_glow)];
            let p0 = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: v2(0.0, 0.0),
                gradientOriginOffset: v2(0.0, 0.0),
                radiusX: 1.0,
                radiusY: 1.0,
            };
            let b1 = unsafe {
                rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|sc| rt.CreateRadialGradientBrush(&p0, None, &sc).ok())
            };
            let b2 = unsafe {
                rt.CreateGradientStopCollection(&s2, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|sc| rt.CreateRadialGradientBrush(&p0, None, &sc).ok())
            };
            *cache = Some((key, b1, b2));
        }
        cache.as_ref().map(|(_, b1, b2)| (b1.clone(), b2.clone())).unwrap_or((None, None))
    };
    unsafe {
        if let Some(rb) = rb_stroke {
            rb.SetCenter(v2(hx, 0.0));
            rb.SetRadiusX(sf(130.0));
            rb.SetRadiusY(sf(50.0));
            let e = rrect(0.5, 0.5, w - 0.5, h - 0.5, rad - 0.5);
            rt.DrawRoundedRectangle(&e, &rb, sf(1.2), None::<&ID2D1StrokeStyle>);
        }
        if let Some(rb) = rb_glow {
            rb.SetCenter(v2(hx, 0.0));
            rb.SetRadiusX(sf(150.0));
            rb.SetRadiusY(sf(64.0));
            rt.FillRoundedRectangle(&rrect(0.0, 0.0, w, h, rad), &rb);
        }
    }
}

// `layer_present` now lives in `super::pill_state` (re-exported above).

/// draws one pill (bar, dock, top pill or widget) on its layered window.
pub fn render_pill(h: HWND, pi: i32) {
    unsafe {
        let _ = RemovePropW(h, w!("w12p"));
    }
    let mut wr = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut wr);
    }
    let w = wr.right - wr.left;
    let ht = wr.bottom - wr.top;
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if w <= 0 || ht <= 0 || !unsafe { IsWindowVisible(h) }.as_bool() {
        return;
    }
    ensure_mem(w, ht);
    let brc = RECT { left: 0, top: 0, right: w, bottom: ht };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    let fw = w as f32;
    let fh = ht as f32;
    let widget = crate::features::bar_place::wg_idx(pi) >= 0;
    // Dock and Segmented pills are rounded by about 1/3 of their height; Classic stays a straight bar without
    // corners.
    let classic = MODE.get() == MODE_CLASSIC && pi == 0 || MODE.get() == super::state::MODE_SPLIT && pi == 2;
    let ws = if widget { crate::features::bar_place::wg_scale(pi) } else { 1.0 };
    let wg_st = if widget { super::widgets::wg_style(pi) } else { Default::default() };
    let mac_lay = if !widget && !classic && pi < NBOTTOM {
        compute_mac_dock_layout(pi, fw, fh)
    } else {
        None
    };
    let bar_h_vis = mac_lay.as_ref().map_or(fh, |m| m.bar.bottom - m.bar.top);
    let bar_w_vis = mac_lay.as_ref().map_or(fw, |m| m.bar.right - m.bar.left);
    let rad = if widget {
        sf(wg_st.corners.radius_dips()) * ws
    } else if pi >= P_TOP {
        sf(18.0)
    } else if classic {
        0.0
    } else {
        (bar_h_vis.min(bar_w_vis) * 0.5 * super::state::BAR_ROUND.get() as f32 / 100.0).round()
    };
    mica_begin(h, &wr);
    let pal = *PALETTE.borrow();
    if classic {
        let tb_fill = taskbar_backdrop_fill();
        if look(Look::Behind) == 0 && !crate::features::wallpaper::programs::wallapps_live_here() {
            live_glass_capture(false);
            live_glass_fill(0.0, 0.0, fw, fh, 0.0);
        } else if taskbar_wants_static_mica() {
            mica_fill(0.0, 0.0, fw, fh, 0.0);
        }
        if tb_fill.a > 0.005 {
            fill_rr(0.0, 0.0, fw, fh, 0.0, tb_fill, 1.0);
        }
        let line = if !LIGHT.get() { rgba(255, 255, 255, 0.14) } else { pal.line };
        let ly = if crate::features::bar_place::bar_on_top() { fh - 1.0 } else { 0.0 }; // the line faces the desktop
        match crate::features::bar_place::bar_side() {
            0 => fill_rr(0.0, ly, fw, ly + 1.0, 0.0, line, 1.0),
            1 => fill_rr(fw - 1.0, 0.0, fw, fh, 0.0, line, 1.0),
            _ => fill_rr(0.0, 0.0, 1.0, fh, 0.0, line, 1.0),
        }
    } else if widget {
        super::widgets::widget_draw_backdrop(pi, fw, fh, rad, WG_HOVER.get() == pi || WG_PILL.get() == pi);
    } else if let Some(ref ml) = mac_lay {
        let on_it: Vec<(i32, f32, f32)> = {
            let v = ITEMS.borrow();
            ml.items.iter().filter_map(|(i, g)| v.get(*i as usize).map(|it| (it.ty, g.at, g.len))).collect()
        };
        bar_shape(pi, ml.bar, rad, &on_it);
    } else if pi < NBOTTOM {
        let mut on_it: Vec<(i32, f32, f32)> = {
            let v = ITEMS.borrow();
            v.iter().take(NITEMS.get().max(0) as usize).filter(|i| i.pill == pi).map(|i| (i.ty, i.dx, i.w)).collect()
        };
        on_it.sort_few_by(|a, b| a.1.total_cmp(&b.1));
        bar_shape(pi, rf(0.0, 0.0, fw, fh), rad, &on_it);
    } else {
        surface(0.0, 0.0, fw, fh, rad, pal.veil);
    }
    if widget {
        // The content is drawn at its basic size and scaled by a Direct2D transform: DirectWrite text stays sharp.
        let sc = Matrix3x2 { M11: ws, M12: 0.0, M21: 0.0, M22: ws, M31: 0.0, M32: 0.0 };
        let id = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
        unsafe { rt.SetTransform(&sc) };
        widget_draw(pi, fw / ws, fh / ws);
        unsafe { rt.SetTransform(&id) };
        if super::widgets::wg_is_edit_mode() {
            // In Desktop Edit Mode: always show accent corner resize grip, plus the buttons at the top right.
            let gx = fw - sf(9.0);
            let gy = fh - sf(9.0);
            for k in 0..3 {
                for j in 0..=k {
                    let dx = gx - (k - j) as f32 * sf(4.5);
                    let dy = gy - j as f32 * sf(4.5);
                    fill_rr(dx - sf(1.4), dy - sf(1.4), dx + sf(1.4), dy + sf(1.4), sf(1.4), pal.accent, 0.95);
                }
            }
            // Options, copy, remove. A soft disc keeps them readable on pictures.
            for (r, g) in super::widgets::wg_tool_rects(fw).iter().zip([0xE713u16, 0xE8C8, 0xE711]) {
                let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
                fill_rr(r.left, r.top, r.right, r.bottom, (r.right - r.left) * 0.5, if LIGHT.get() { rgba(255, 255, 255, 0.94) } else { rgba(44, 46, 56, 0.94) }, 1.0);
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(7.5), pal.text, 1.0);
            }
        }
    } else if let Some(ref ml) = mac_lay {
        let lies = crate::features::bar_place::side_of(pi) == 0;
        let b = ml.bar;
        let one = |i: i32, g: &crate::dock_wave::Grown| {
            if lies {
                draw_item_at_ex(i, g.at, g.len, b.top, b.bottom, Some(g.by));
            } else {
                draw_item_at_ex(i, b.left, b.right - b.left, g.at, g.at + g.len, Some(g.by));
            }
        };
        let held = |i: i32| DRAG_ON.get() && i == DRAG_ITEM.get();
        ml.items.iter().filter(|(i, _)| !held(*i)).for_each(|(i, g)| one(*i, g));
        // The one that is dragged lies on top.
        ml.items.iter().filter(|(i, _)| held(*i)).for_each(|(i, g)| one(*i, g));
        if pi < NBOTTOM && super::widgets::wg_is_edit_mode() {
            super::widgets::bar_edit_overlay(pi, fw, fh);
        }
        if (pi == 0 && crate::features::bar_place::dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let (bw, bh) = (b.right - b.left, b.bottom - b.top);
            for x in ml.sep.iter().take(NSEP.get().clamp(0, G_COUNT) as usize) {
                let x = x.round();
                if lies {
                    fill_rr(x, b.top + (bh * 0.24).round(), x + 1.0, b.top + (bh * 0.76).round(), 0.0, pal.sep, 1.0);
                } else {
                    fill_rr(b.left + (bw * 0.24).round(), x, b.left + (bw * 0.76).round(), x + 1.0, 0.0, pal.sep, 1.0);
                }
            }
        }
    } else {
        let n = NITEMS.get();
        let pills: Vec<i32> = {
            let v = ITEMS.borrow();
            (0..n).map(|i| v.get(i as usize).map_or(-1, |it| it.pill)).collect()
        };
        for i in 0..n {
            if pills[i as usize] == pi && !(DRAG_ON.get() && i == DRAG_ITEM.get()) {
                draw_item_in(i, fw, fh);
            }
        }
        if DRAG_ON.get() && DRAG_PILL.get() == pi && DRAG_ITEM.get() >= 0 {
            draw_item_in(DRAG_ITEM.get(), fw, fh); // the dragged icon goes on top
        }
        if pi < NBOTTOM && super::widgets::wg_is_edit_mode() {
            super::widgets::bar_edit_overlay(pi, fw, fh);
        }
        if (pi == 0 && crate::features::bar_place::dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let sep = SEP_X.get();
            for s in 0..NSEP.get() {
                let sx = sep[s as usize].round();
                if crate::features::bar_place::bar_side() != 0 {
                    fill_rr((fw * 0.24).round(), sx, (fw * 0.76).round(), sx + 1.0, 0.0, pal.sep, 1.0);
                    continue;
                }
                fill_rr(sx, (fh * 0.24).round(), sx + 1.0, (fh * 0.76).round(), 0.0, pal.sep, 1.0);
            }
        }
        if ((pi == 0 && crate::features::bar_place::dock_look()) || (pi < NBOTTOM && MODE.get() == MODE_SEGMENTED))
            && super::state::DOCK_HPILL.get() == pi
            && DOCK_HX.get() >= 0.0
            && crate::features::bar_place::side_of(pi) == 0
            && look(Look::Shape) == shape::CAPSULE
        {
            dock_rim(fw, fh, rad);
        }
    }
    if let Err(e) = unsafe { rt.EndDraw(None, None) } {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            w12_invalidate(h, None, false);
            return;
        }
    }
    layer_present(h, &wr, if widget { wg_st.window_alpha() } else { 255 });
    if !widget {
        aether_core::uia::present(h, false, 0.0, 1.0, || taskbar_uia_items(pi, fw, fh));
    }
    if pi < NBOTTOM {
        super::mirror::show(pi, &wr, 255);
    }
}

/// Exposes interactive taskbar pill buttons to Windows UI Automation (Narrator / NVDA).
/// Zero cost while `!aether_core::uia::asked()`.
fn taskbar_uia_items(pi: i32, fw: f32, fh: f32) -> Vec<aether_core::uia::Item> {
    use aether_core::uia::{id_of, Item as UiaItem, Role};
    let n = NITEMS.get().max(0) as usize;
    let items = ITEMS.borrow();
    let apps = APPS.borrow();
    let side = crate::features::bar_place::side_of(pi);
    let mut out = Vec::new();
    for (idx, it) in items.iter().take(n).enumerate() {
        if it.pill != pi || it.w <= 1.0 {
            continue;
        }
        let area = if side == 2 || side == 3 {
            [0.0, it.x, fw, it.x + it.w]
        } else {
            [it.x, 0.0, it.x + it.w, fh]
        };
        let label: String = match it.ty {
            IT_START => "Start".into(),
            IT_SEARCH => "Search".into(),
            IT_TASKVIEW => "Task View".into(),
            IT_APP => apps
                .get(it.app as usize)
                .map(|a| {
                    if a.name.is_empty() { "Application".to_string() } else { a.name.clone() }
                })
                .unwrap_or_else(|| "Application".into()),
            IT_VOL => "Volume".into(),
            IT_NET => "Network".into(),
            IT_BAT => "Battery".into(),
            IT_BELL => "Notifications".into(),
            IT_CHEV => "System tray overflow".into(),
            IT_USB => "Safely remove hardware".into(),
            IT_CLOCK | IT_TCLOCK => {
                let t = TIME.borrow();
                if t.is_empty() { "Clock".into() } else { format!("Clock, {t}") }
            }
            IT_MEDIA_MAIN => "Now Playing".into(),
            IT_MEDIA_PREV => "Previous track".into(),
            IT_MEDIA_PLAY => "Play or pause".into(),
            IT_MEDIA_NEXT => "Next track".into(),
            _ => format!("Taskbar item {}", idx + 1),
        };
        out.push(UiaItem::new(id_of(&("tb", pi, idx, it.ty, it.app)), Role::Button, area).named(&label));
    }
    out
}

/// soft light behind the dock (a layered window that clicks pass through).
pub fn glow_update() {
    let glow = GLOW.get();
    if glow.0.is_null() {
        return;
    }
    pills_ensure();
    let d = PILLS.borrow()[0];
    // Without a bar in one piece there is nothing the light could shine around.
    let vis = crate::features::bar_place::dock_look() && look_on(Look::Glow) && look(Look::Shape) == shape::CAPSULE && !d.h.0.is_null() && d.shown && !FULLSCREEN.get() && !super::barhide::moving();
    if !vis {
        if unsafe { IsWindowVisible(glow) }.as_bool() {
            unsafe {
                let _ = ShowWindow(glow, SW_HIDE);
            }
        }
        return;
    }
    // The light only covers the visible dock, without the room for magnified icons.
    let r = crate::features::bar_place::pill_bar_rect(0, &d);
    if unsafe { IsWindowVisible(glow) }.as_bool() && rect_eq(&r, &GLOW_APPLIED.get()) && !GLOW_DIRTY.get() {
        return;
    }
    let w = r.right - r.left;
    let ht = r.bottom - r.top;
    ensure_mem(w, ht);
    let brc = RECT { left: 0, top: 0, right: w, bottom: ht };
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    if unsafe { rt.BindDC(MEMDC.get(), &brc) }.is_err() {
        return;
    }
    let c0 = PALETTE.borrow().glow;
    let mut c1 = c0;
    c1.a = 0.0;
    let st = [gstop(0.0, c0), gstop(0.55, D2D1_COLOR_F { r: c0.r, g: c0.g, b: c0.b, a: c0.a * 0.45 }), gstop(1.0, c1)];
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        if let Ok(sc) = rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            // Centered on the dock; radius = half the dock, so alpha is 0 at the window's edge.
            let cxg = w as f32 / 2.0;
            let cyg = ht as f32 / 2.0;
            let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: v2(cxg, cyg),
                gradientOriginOffset: v2(0.0, 0.0),
                radiusX: w as f32 / 2.0,
                radiusY: ht as f32 / 2.0,
            };
            if let Ok(rb) = rt.CreateRadialGradientBrush(&p, None, &sc) {
                let rad = (ht.min(w) as f32 * 0.34).round();
                rt.FillRoundedRectangle(&rrect(0.0, 0.0, w as f32, ht as f32, rad), &rb);
            }
        }
        if rt.EndDraw(None, None).is_err() {
            return;
        }
        let _ = SetWindowPos(glow, Some(d.h), r.left, r.top, w, ht, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    layer_present(glow, &r, 255);
    GLOW_APPLIED.set(r);
    GLOW_DIRTY.set(false);
}

/// starts the hover animation's timer when it isn't running.
pub fn start_anim() {
    if !ANIM_ON.get() {
        ANIM_ON.set(true);
        super::core_c3::ANIM_CLOCK.start();
        aether_core::anim::beat(MSG.get(), T_ANIM as usize);
    }
}

/// where an item belongs while a program is dragged.
pub fn drag_target_x(i: i32) -> f32 {
    let items = ITEMS.borrow();
    let xi = |k: i32| items.get(k as usize).map_or(0.0, |it| it.x);
    let slots = SLOTS.get();
    let ns = NSLOTS.get();
    if i == DRAG_ITEM.get() {
        if ns <= 0 {
            return xi(i);
        }
        let lo = xi(slots[0]);
        let hi = xi(slots[(ns - 1) as usize]);
        let x = DRAG_X.get() as f32 - items.get(i as usize).map_or(0.0, |it| it.w) / 2.0;
        return if x < lo { lo } else if x > hi { hi } else { x };
    }
    let mut k = -1;
    for s in 0..ns {
        if slots[s as usize] == i {
            k = s;
        }
    }
    if k < 0 {
        return xi(i);
    }
    let mut e = k;
    let (from, to) = (DRAG_FROM.get(), DRAG_TO.get());
    if from < to && k > from && k <= to {
        e = k - 1;
    } else if from > to && k >= to && k < from {
        e = k + 1;
    }
    xi(slots[e as usize])
}
