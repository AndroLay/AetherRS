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

/// volume glyph for muted and percentage.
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

/// the battery is drawn by hand (the font's glyph shows as a block in this Windows). `bw` = body width, (cx, cy) =
/// center. Red at <= 15% when not charging; while charging, a bolt with a gap around it.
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
    // Semantic battery fill thresholds (Part F2): Red 0-20%, Amber 21-59%, Green 60-100% or charging.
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
    // bolt: a 2 px gap in the background color, then filled in the ink color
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
    let pt = |i: usize| Vec2 { X: ox + P[i][0] * s, Y: oy + P[i][1] * s };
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
        sk.BeginFigure(nv2!(pt(0)), D2D1_FIGURE_BEGIN_FILLED);
        for i in 1..7 {
            sk.AddLine(nv2!(pt(i)));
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

/// media cover in a rounded box. Without a bitmap: a dim box with the music glyph.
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
    let mx = Mat32 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
    unsafe {
        bb.SetTransform(&mx as *const Mat32 as *const _);
        bb.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
    }
    let rr = D2D1_ROUNDED_RECT { rect: rf(x, y, x + s, y + s), radiusX: sf(12.0), radiusY: sf(12.0) };
    let brush: &ID2D1Brush = &bb;
    unsafe { rt.FillRoundedRectangle(&rr, brush) };
}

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

/// a PBGRA tile of `b` px with a frame of `TileMargin()` around it. Kept per `Icon` (`tile_sz`, `tile_gen`)
/// only on success so transient failures during theme/DPI/render-target transitions never permanently hide an icon.
pub fn icon_tile(ic: &mut Icon, b: i32) -> Option<ID2D1Bitmap> {
    let src = ic.src.as_ref()?;
    let wic_g = WIC.borrow();
    let wic = wic_g.as_ref()?;
    let rt_g = RT.borrow();
    let rt = rt_g.as_ref()?;
    if b < 8 {
        return None;
    }
    if ic.tile.is_some() && ic.tile_gen == RT_GEN.get() && ic.tile_sz == b {
        return ic.tile.clone();
    }
    ic.tile = None;
    let m = tile_margin();
    let n = b + 2 * m;
    let total = (n as usize) * (n as usize) * 4;
    let start = ((m as usize) * (n as usize) + m as usize) * 4;
    let mut px = vec![0u8; total];
    let ok = unsafe { icon_tile_fill(wic, src, b, n, &mut px[start..]) };
    let out = if ok {
        d2d_bitmap_bgra(rt, n as u32, n as u32, &px, (n * 4) as u32)
    } else {
        None
    };
    if out.is_some() {
        ic.tile_gen = RT_GEN.get();
        ic.tile_sz = b;
    } else {
        ic.tile_gen = 0;
        ic.tile_sz = 0;
    }
    ic.tile = out.clone();
    out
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

/// remembers where on the screen the window being drawn is.
pub fn mica_begin(h: HWND, wr: &RECT) {
    MICA_ORG.set(POINT {
        x: wr.left,
        y: wr.top,
    });
    unsafe {
        let _ = SetPropW(h, w!("w12mx"), Some(prop_value(wr.left + 0x40000)));
        let _ = SetPropW(h, w!("w12my"), Some(prop_value(wr.top + 0x40000)));
    }
}

/// the window moved since it was drawn: draw it again.
pub fn mica_moved(h: HWND, lp: LPARAM) {
    if !GLASS_OK.get() || lp.0 == 0 {
        return;
    }
    // During active widget drag/resize, `wg_apply` commits `render_pill` synchronously
    // right after `SetWindowPos(..., SWP_NOREDRAW)` so we avoid redundant delayed repaints.
    if matches!(WG_MODE.get(), 2 | 4) && WG_PILL.get() >= 0 {
        if let Some(p) = PILLS.borrow().get(WG_PILL.get() as usize) {
            if p.h == h {
                return;
            }
        }
    }
    // SAFETY: lp of WM_WINDOWPOSCHANGED points to a WINDOWPOS that is valid while the message is handled.
    let p = unsafe { &*(lp.0 as *const WINDOWPOS) };
    if (p.flags.0 & SWP_NOMOVE.0) != 0 {
        return;
    }
    let mx = unsafe { GetPropW(h, w!("w12mx")) };
    if mx.0.is_null() {
        return;
    }
    let my = unsafe { GetPropW(h, w!("w12my")) };
    if (mx.0 as isize) != ((p.x + 0x40000) as isize)
        || (my.0 as isize) != ((p.y + 0x40000) as isize)
    {
        w12_invalidate(h, None, false);
    }
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------

/// The widget being pressed or dragged; -1 = none.
pub static WG_PILL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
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

/// the part after the last separator (`\`, `/`, `:`).
pub fn path_file_part(p: &str) -> &str {
    match p.rfind(['\\', '/', ':']) {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// fills a shape with the blurred wallpaper that lies behind it on the screen.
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
    // brush space -> world (B) -> device (M) has to be = bitmap pixel * K + monitor - window origin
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

/// Cached linear gradient brushes for `surface()` dark glass sheen & rim (bound to `RT_GEN`).
static SURF_BRUSHES: SyncCell<
    RefCell<(i32, Option<ID2D1LinearGradientBrush>, Option<ID2D1LinearGradientBrush>)>,
> = SyncCell::new(RefCell::new((-1, None, None)));

/// Whether the taskbar should paint the static wallpaper Mica bitmap beneath its tint.
/// Automatically disables static wallpaper when Wallpaper Engine / live wallpapers are active (in Auto mode)
/// or when user selects Live Screen Transparent or Solid.
pub fn taskbar_wants_static_mica() -> bool {
    match super::state::TB_STYLE.get() {
        0 => !super::wallapps::wallapps_live_here(), // Auto: static Mica normally, true transparent over live wallpaper
        1 => false,                               // Live screen transparent (shows windows & live wallpapers behind)
        2 => true,                                // Always static wallpaper Mica
        _ => false,                               // Solid color
    }
}

/// Compute the taskbar surface fill color & alpha from user's Taskbar Appearance settings
/// (`TB_STYLE`, `TB_OPACITY`, `TB_COLOR_MODE`, `TB_CUSTOM_COLOR`).
pub fn taskbar_backdrop_fill() -> D2D1_COLOR_F {
    let pal = *PALETTE.borrow();
    let style = super::state::TB_STYLE.get();
    let mut base = match super::state::TB_COLOR_MODE.get() {
        1 => THEME_VEIL_BASE.get(), // Neutral (no wallpaper tint)
        2 => {
            let hex = super::state::TB_CUSTOM_COLOR.get();
            rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, 1.0)
        }
        _ => pal.veil, // Adaptive wallpaper tint
    };
    let alpha = if style == 3 {
        1.0
    } else {
        (super::state::TB_OPACITY.get() as f32 / 100.0).clamp(0.0, 1.0)
    };
    base.a = alpha;
    base
}

/// Render a taskbar pill / segment surface respecting Live Screen Acrylic / Static Wallpaper / Solid + Opacity + Color Mode.
pub fn surface_taskbar(l: f32, t: f32, r: f32, b: f32, rad: f32) {
    let fill = taskbar_backdrop_fill();
    let style = super::state::TB_STYLE.get();
    if style == 0 && !super::wallapps::wallapps_live_here() {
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
    let is_seg = MODE.get() == MODE_SEGMENTED;
    if (GLASS_OK.get() || super::state::TB_STYLE.get() == 1 || super::wallapps::wallapps_active()) && !LIGHT.get() {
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

/// Live behind-window Acrylic glass (for Start Menu & shell panels) with fallback to static Mica.
pub fn surface_live(l: f32, t: f32, r: f32, b: f32, rad: f32, mut fill: D2D1_COLOR_F) {
    if super::wallapps::wallapps_live_here() {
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

/// Mica glass (when on), the color layer and a 1 px border.
pub fn surface(l: f32, t: f32, r: f32, b: f32, rad: f32, mut fill: D2D1_COLOR_F) {
    if super::wallapps::wallapps_live_here() {
        // The still picture is not what is on the screen: plain color, close to solid so that text stays readable.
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

/// name of the program that plays the media ("Spotify"), cut to `cch - 1` characters.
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
    // Common video and music sources whose AUMID can't be read by people (browsers use a short AUMID or a hash).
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
        if ls == *k || ls.starts_with(&format!("{}_", k)) || ls.starts_with(&format!("{}.exe", k)) {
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

/// One item in a window that is `w` wide and `h` high. In a taskbar that stands, the item gets its own small area and
/// draws there as if it began at 0.
fn draw_item_in(idx: i32, w: f32, h: f32) {
    let Some(it) = ITEMS.borrow().get(idx as usize).copied() else { return };
    if super::core_c2::side_of(it.pill) == 0 {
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

/// Continuous macOS-style raised-cosine / parabolic Dock magnification wave curve.
/// Given `cursor_pos` along the icon strip, each icon's resting center in `centers`, the average
/// `slot_w`, and peak `strength` (default `0.625` for macOS: active 32->52px, ±1 44px, ±2 36px),
/// returns `(scale_boost, pos_shift)` using exact cumulative packing so neighboring icons glide
/// apart smoothly with mathematically ZERO overlap.
pub fn macos_dock_wave(cursor_pos: f32, centers: &[f32], slot_w: f32, strength: f32) -> Vec<(f32, f32)> {
    let n = centers.len();
    if n == 0 || strength <= 0.001 || slot_w <= 1.0 {
        return vec![(0.0, 0.0); n];
    }
    // Radius = 2.60 slots yields authentic macOS bell curve: d=0 -> 1.00*strength (+62.5%), d=1 -> ~0.60*strength, d=2 -> ~0.20*strength.
    let radius = slot_w * 2.60;
    let mut boosts = vec![0.0f32; n];
    let mut extras = vec![0.0f32; n];
    let mut total_extra = 0.0f32;
    for i in 0..n {
        let d = (centers[i] - cursor_pos).abs();
        if d < radius {
            let t = (d / radius).clamp(0.0, 1.0);
            let w = (std::f32::consts::FRAC_PI_2 * t).cos().powi(2);
            boosts[i] = strength * w;
            // Full 105% of the icon's growth so adjacent icons never collide or overlap.
            extras[i] = slot_w * boosts[i] * 1.05;
            total_extra += extras[i];
        }
    }
    // Exact prefix-sum packing centered symmetrically around the strip: zero overlap guaranteed.
    let mut out = Vec::with_capacity(n);
    let mut acc = -total_extra * 0.5;
    for i in 0..n {
        let shift = acc + extras[i] * 0.5;
        acc += extras[i];
        out.push((boosts[i], shift));
    }
    out
}

/// Exact cumulative per-frame layout for a horizontal macOS Magnification dock pill.
/// Guarantees mathematically zero overlap between every icon, separator, Start button, and Tray.
pub struct MacDockLayout {
    pub bar_l: f32,
    pub bar_t: f32,
    pub bar_r: f32,
    pub bar_b: f32,
    pub items: Vec<(i32, f32, f32, f32)>, // (item_idx, vis_x, vis_w, boost)
    pub sep_x: [f32; G_COUNT as usize],
}

pub fn compute_mac_dock_layout(pi: i32, fw: f32, fh: f32) -> Option<MacDockLayout> {
    let (side_i, head_i) = super::core_c2::dock_mag_pad(pi);
    if side_i <= 0 && head_i <= 0 {
        return None;
    }
    let side = side_i as f32;
    let head = head_i as f32;
    let on_top = super::core_c2::bar_on_top();
    let bar_t = if on_top { 0.0 } else { head };
    let bar_b = if on_top { (fh - head).max(12.0) } else { fh };

    let n = NITEMS.get().max(0) as usize;
    let v = ITEMS.borrow();
    let mut order: Vec<(i32, f32, f32, i32, i32)> = Vec::new(); // (idx, dx, w, ty, app)
    let mut app_w_sum = 0.0f32;
    let mut app_cnt = 0usize;
    for i in 0..n {
        if let Some(it) = v.get(i) {
            if it.pill == pi {
                order.push((i as i32, it.dx, it.w, it.ty, it.app));
                if it.ty == IT_APP {
                    app_w_sum += it.w;
                    app_cnt += 1;
                }
            }
        }
    }
    drop(v);
    order.sort_by(|a, b| a.1.total_cmp(&b.1));

    let gain = if super::state::DOCK_MAG_PILL.get() == pi {
        super::state::DOCK_MAG_GAIN.get().clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hx = super::state::DOCK_MAG_X.get();
    let ic = icon_size() as f32;
    let slot = if app_cnt > 0 { (app_w_sum / app_cnt as f32).max(sf(36.0)) } else { sf(44.0) };
    let radius = slot * 2.65;
    let peak = 0.625f32;

    let mut raw_boosts = vec![0.0f32; order.len()];
    let mut raw_extras = vec![0.0f32; order.len()];
    let mut raw_total = 0.0f32;
    if gain > 0.002 && hx >= 0.0 {
        for (k, &(_, dx, w, ty, app)) in order.iter().enumerate() {
            if ty != IT_APP || super::core_c2::app_label(app).is_some() {
                continue;
            }
            let cx = dx + w * 0.5;
            let d = (cx - hx).abs();
            if d < radius {
                let t = (d / radius).clamp(0.0, 1.0);
                let wave = (std::f32::consts::FRAC_PI_2 * t).cos().powi(2);
                let b = peak * gain * wave;
                raw_boosts[k] = b;
                // Reserve full icon growth plus gentle breathing space so icons never touch or overlap.
                let ew = (ic * b) + sf(6.0) * (b / peak);
                raw_extras[k] = ew;
                raw_total += ew;
            }
        }
    }

    let max_avail = (side * 2.0 - sf(6.0)).max(0.0);
    let pack_k = if raw_total > max_avail && raw_total > 0.01 { max_avail / raw_total } else { 1.0 };
    let total_extra = raw_total * pack_k;

    let bar_l = (side - total_extra * 0.5).clamp(1.0, fw * 0.45);
    let bar_r = (fw - side + total_extra * 0.5).clamp(bar_l + 20.0, fw - 1.0);

    let mut sep_x = SEP_X.get();
    let nsep = NSEP.get().clamp(0, G_COUNT) as usize;
    let mut sep_done = [false; G_COUNT as usize];

    let mut items_out = Vec::with_capacity(order.len());
    let mut acc = -total_extra * 0.5;
    for (k, &(idx, dx, w, _, _)) in order.iter().enumerate() {
        for s_i in 0..nsep {
            if !sep_done[s_i] && sep_x[s_i] <= dx {
                sep_x[s_i] += acc;
                sep_done[s_i] = true;
            }
        }
        let ew = raw_extras[k] * pack_k;
        let vis_x = dx + acc;
        let vis_w = w + ew;
        let boost = raw_boosts[k] * pack_k;
        items_out.push((idx, vis_x, vis_w, boost));
        acc += ew;
    }
    for s_i in 0..nsep {
        if !sep_done[s_i] {
            sep_x[s_i] += acc;
        }
    }

    Some(MacDockLayout { bar_l, bar_t, bar_r, bar_b, items: items_out, sep_x })
}

/// Compute `(scale_boost, shift_px)` for taskbar app item `idx` matching the 3 standardized modes:
/// - `0` (None): 0% scaling, 0px shift (highlight only).
/// - `1` (Subtle): Single hovered icon scales +25% (32->40px); neighbors locked at baseline (0% / 0px).
/// - `2` (macOS): Authentic parabolic wave scaling (+62.5% peak, ±1 +37.5%, ±2 +12.5%) with smooth parting.
fn app_magnify_for(idx: i32, pill: i32, dock: bool) -> (f32, f32) {
    let zoom_mode = super::state::BAR_ZOOM.get();
    if SMALL.get() || pill >= NBOTTOM || zoom_mode == 0 {
        return (0.0, 0.0);
    }
    // Mode 1 (Subtle): strictly single-icon enlargement (+25%), zero neighbor effect, zero displacement.
    if zoom_mode == 1 {
        let hov = ITEMS.borrow().get(idx as usize).map_or(0.0, |i| i.hov);
        if hov <= 0.005 {
            return (0.0, 0.0);
        }
        return (0.25 * hov, 0.0);
    }
    // Mode 2 (macOS Magnification): authentic parabolic bell-curve wave across neighbors.
    let strength = if dock { 0.625 } else { 0.48 };
    let n = NITEMS.get().max(0) as usize;
    let v = ITEMS.borrow();
    let mut app_indices = Vec::new();
    let mut centers = Vec::new();
    let mut max_hov = 0.0f32;
    let mut avg_w = 0.0f32;
    for i in 0..n {
        if let Some(it) = v.get(i) {
            if it.pill == pill && it.ty == IT_APP {
                app_indices.push(i as i32);
                centers.push(it.dx + it.w * 0.5);
                max_hov = max_hov.max(it.hov);
                avg_w += it.w;
            }
        }
    }
    if app_indices.is_empty() || max_hov <= 0.005 {
        return (0.0, 0.0);
    }
    let Some(pos_in_apps) = app_indices.iter().position(|&k| k == idx) else {
        return (0.0, 0.0);
    };
    let slot = (avg_w / app_indices.len() as f32).max(sf(36.0));
    let hx = if super::state::DOCK_HPILL.get() == pill && DOCK_HX.get() >= 0.0 {
        DOCK_HX.get()
    } else {
        app_indices
            .iter()
            .zip(&centers)
            .max_by(|(a, _), (b, _)| {
                let ha = v.get(**a as usize).map_or(0.0, |i| i.hov);
                let hb = v.get(**b as usize).map_or(0.0, |i| i.hov);
                ha.total_cmp(&hb)
            })
            .map_or(centers[pos_in_apps], |(_, c)| *c)
    };
    let wave = macos_dock_wave(hx, &centers, slot, strength * max_hov);
    wave[pos_in_apps]
}

fn draw_item_at(idx: i32, x: f32, w: f32, h: f32) {
    draw_item_at_ex(idx, x, w, 0.0, h, None);
}

fn draw_item_at_ex(idx: i32, x: f32, w: f32, top_y: f32, bot_y: f32, mac_boost: Option<f32>) {
    let it = {
        let v = ITEMS.borrow();
        let Some(it) = v.get(idx as usize).copied() else { return };
        it
    };
    let h = bot_y - top_y;
    let pal = *PALETTE.borrow();
    let stands = super::core_c2::side_of(it.pill) != 0;
    let cx = (x + w / 2.0).round();
    let cy = (top_y + h / 2.0).round();
    let ic = if it.ty == IT_APP && super::core_c2::app_label(it.app).is_none() {
        (icon_size() as f32).min(it.w - sf(4.0)) // closer together when there are many
    } else {
        icon_size() as f32
    };
    let top = it.pill >= P_TOP;
    let pressed = PRESSED.get() == idx;
    // In the slim bar of "Top bar and dock" things look like in the classic bar.
    let slim = MODE.get() == super::state::MODE_SPLIT && it.pill == 2;
    let dock = super::core_c2::dock_look() && !top && !slim && it.pill != super::state::P_SECOND;
    let ins = if top { sf(3.0) } else { sf(1.0) };
    let vins = if dock { ((h - sf(42.0) * super::core_c2::bar_scale()) / 2.0).round().max(sf(3.0)) } else { sf(4.0) };
    let bg = if stands {
        let v = if dock { ((w - sf(42.0) * super::core_c2::bar_scale()) / 2.0).round().max(sf(3.0)) } else { sf(4.0) };
        rf(x + v, top_y + ins, x + w - v, bot_y - ins)
    } else {
        rf(x + ins, top_y + vins, x + w - ins, bot_y - vins)
    };
    let rad = if dock { sf(12.0) } else { sf(5.0) };
    if it.ty == IT_APP && APPS.borrow().get(it.app as usize).is_some_and(|a| a.flash) {
        fill_rr(bg.left, bg.top, bg.right, bg.bottom, rad, pal.flash, 1.0);
    }
    let hover_bg = !top && (it.ty != IT_APP || (dock && mac_boost.is_none())) && !matches!(it.ty, super::state::IT_GAP | super::state::IT_LINE);
    if it.hov > 0.01 && hover_bg {
        fill_rr(bg.left, bg.top, bg.right, bg.bottom, rad, if pressed { pal.press } else { pal.hover }, it.hov);
    }
    let small = SMALL.get();
    match it.ty {
        IT_APP => {
            let Some((launch, nw)) = APPS.borrow().get(it.app as usize).map(|a| (a.launch.clone(), a.wins.len())) else {
                return;
            };
            // When `mac_boost` is Some(b), exact cumulative macOS packing has already placed this icon
            // in its own non-overlapping expanded slot `(x, w)` with zero shift needed!
            let (mut mag, mag_shift) = if let Some(b) = mac_boost {
                (b, 0.0)
            } else {
                app_magnify_for(idx, it.pill, dock)
            };
            if DRAG_ON.get() && idx == DRAG_ITEM.get() {
                mag = mag.max(0.18);
            } else if SETTLE_K.get() > 0.0 && it.app == SETTLE_APP.get() {
                mag = mag.max(0.18 * SETTLE_K.get());
            }
            let max_s = if mac_boost.is_some() {
                (ic * 1.70).min(w - sf(2.0)).max(ic)
            } else if dock && super::state::BAR_ZOOM.get() == 2 {
                (h - sf(4.0)).max(ic * 1.625)
            } else {
                (h - sf(6.0)).max(ic * 1.25)
            };
            let mut s = (ic * (1.0 + mag)).min(max_s);
            if pressed && !DRAG_ON.get() {
                s -= sf(2.0);
            }
            let mut lift = if mac_boost.is_some() {
                // Authentic macOS Dock baseline: bottom edge stays anchored near the dock floor while
                // enlarged icons rise seamlessly upward into the transparent headroom above the capsule.
                let grow = (s - ic).max(0.0);
                if super::core_c2::bar_on_top() {
                    -(grow * 0.56)
                } else {
                    grow * 0.58 + sf(3.0) * (mag / 0.625).clamp(0.0, 1.0)
                }
            } else {
                ((s - ic) * 0.62).min((cy - top_y - s * 0.5 - sf(2.0)).max(0.0))
            };
            // With a name the icon sits at the left and the marks below it follow.
            let label = super::core_c2::app_label(it.app);
            let cx = if label.is_some() {
                (x + slot_w() / 2.0).round()
            } else if stands {
                cx
            } else {
                (cx + mag_shift).round()
            };
            let cy_shifted = if stands { (cy + mag_shift).round() } else { cy };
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
                draw_icon_tile(&mut a.icon, cx, cy_shifted - sf(1.0) - lift, s.round() as i32);
            }
            if let Some(n) = label {
                let _own = crate::lang::raw();
                let lx = x + slot_w() - sf(2.0);
                text(&n, TF_TRAY.borrow().as_ref(), lx, top_y, x + w - sf(6.0), bot_y, mix_c(pal.sub, pal.text, 0.35 + 0.65 * it.act), 1.0);
            }
            let wins = APPS.borrow().get(it.app as usize).map(|a| a.wins.clone()).unwrap_or_default();
            let by = bot_y - sf(if dock { 5.0 } else { 4.0 });
            let bar = nw > 0 && super::compat::draw_button_extras(&wins, cx, cy - sf(1.0) - lift, s, by);
            if nw > 0 && !bar {
                // the dot of a running program; it widens into an accent line when its window has the focus
                let iw = sf(5.0) + (sf(14.0) - sf(5.0)) * it.act;
                let ih = sf(5.0) - sf(1.5) * it.act;
                if stands {
                    // At the edge of the screen, along the taskbar
                    let e = sf(if dock { 5.0 } else { 3.0 });
                    let l = if super::core_c2::bar_side() == 1 { x + e } else { x + w - e - ih };
                    fill_rr(l, cy - iw / 2.0, l + ih, cy + iw / 2.0, ih / 2.0, mix_c(pal.dot, pal.accent, it.act), 1.0);
                    return;
                }
                fill_rr(cx - iw / 2.0, by - ih, cx + iw / 2.0, by, ih / 2.0, mix_c(pal.dot, pal.accent, it.act), 1.0);
            }
        }
        IT_NOTE => {
            let ix = x + sf(10.0);
            let tx = ix + ic + sf(10.0);
            draw_icon_tile(&mut NOTE_ICON.borrow_mut(), ix + ic / 2.0, cy, ic.round() as i32);
            text(NOTE_T1, TF_TITLE.borrow().as_ref(), tx, cy - sf(17.0), x + w - sf(2.0), cy + sf(1.0), pal.text, 1.0);
            text(NOTE_T2, TF_SUB.borrow().as_ref(), tx, cy - sf(1.0), x + w - sf(2.0), cy + sf(15.0), pal.sub, 1.0);
        }
        IT_SEARCH => glyph(0xE721, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        // These two grow with the app icons.
        IT_START => draw_start_logo(cx, cy, if small { sf(17.0) } else { sf(22.0) } * super::core_c2::bar_scale()),
        IT_TASKVIEW => draw_task_view(cx, cy, if small { sf(16.0) } else { sf(19.0) } * super::core_c2::bar_scale()),
        IT_NET => draw_net(cx, cy),
        IT_VOL => glyph(vol_glyph(), TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        IT_BAT if stands => {
            let bg_c = if LIGHT.get() { rgba(251, 250, 254, 1.0) } else { rgba(18, 22, 50, 1.0) };
            let pct_v = if BAT.get() < 0 { 100 } else { BAT.get() };
            match super::state::BAT_STYLE.get() {
                1 => draw_battery_number_inside(cx, cy, sf(26.0), pal.glyph, pct_v),
                2 => draw_battery(cx, cy, sf(19.0), pal.glyph, bg_c),
                _ => {
                    draw_battery(cx, cy - sf(7.0), sf(19.0), pal.glyph, bg_c);
                    under(&format!("{pct_v}%"), x, w, cy, pal.text);
                }
            }
        }
        IT_BAT => {
            let bg_c = if LIGHT.get() { rgba(251, 250, 254, 1.0) } else { rgba(18, 22, 50, 1.0) };
            let pct_v = if BAT.get() < 0 { 100 } else { BAT.get() };
            match super::state::BAT_STYLE.get() {
                1 => draw_battery_number_inside(cx, cy, sf(26.0), pal.glyph, pct_v),
                2 => draw_battery(cx, cy, sf(19.0), pal.glyph, bg_c),
                _ => {
                    draw_battery((x + tray_w() / 2.0).round(), cy, sf(19.0), pal.glyph, bg_c);
                    let pct = format!("{pct_v}%");
                    text(&pct, TF_TRAY.borrow().as_ref(), x + tray_w() - sf(4.0), top_y, x + w, bot_y, pal.text, 1.0);
                }
            }
        }
        IT_TCLOCK if stands => {
            // "21.41" / "5 Nov": without the time zone and the day of the week there is room for both.
            let date = DATE_SHORT.borrow().clone();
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
            let t = super::kbd::sign();
            let tw = measure_text(&t, TF_XS.borrow().as_ref());
            text(crate::lang::keep(&t), TF_XS.borrow().as_ref(), cx - tw * 0.5, cy - sf(9.0), cx + tw * 0.5 + sf(2.0), cy + sf(9.0), pal.text, 1.0);
        }
        IT_USB => glyph(0xE88E, TF_GLYPH.borrow().as_ref(), cx, cy, sf(16.0), pal.glyph, 1.0),
        super::state::IT_PRINTER => {
            let jobs = super::printer_tray::PRINTER_JOBS.load(std::sync::atomic::Ordering::Relaxed);
            let prob = super::printer_tray::PRINTER_PROBLEM.load(std::sync::atomic::Ordering::Relaxed);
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
            if FLY_OPEN.get() { 0xE70D } else { 0xE70E },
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
            let tx = ax + art + sf(14.0);
            draw_art(ax, cy - art / 2.0, art);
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

/// puts the shared DIB (`MEMDC`) on a layered window.
pub fn layer_present(h: HWND, wr: &RECT, alpha: u8) {
    let src = POINT { x: 0, y: 0 };
    let dst = POINT { x: wr.left, y: wr.top };
    let sz = SIZE { cx: wr.right - wr.left, cy: wr.bottom - wr.top };
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let _ = UpdateLayeredWindow(h, None, Some(&dst), Some(&sz), Some(MEMDC.get()), Some(&src), COLORREF(0), Some(&bf), ULW_ALPHA);
    }
}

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
    let widget = wg_idx(pi) >= 0;
    // Dock and Segmented pills are rounded by about 1/3 of their height; Classic stays a straight bar without
    // corners.
    let classic = MODE.get() == MODE_CLASSIC && pi == 0 || MODE.get() == super::state::MODE_SPLIT && pi == 2;
    let ws = if widget { wg_scale(pi) } else { 1.0 };
    let wg_st = if widget { super::widgets::wg_style(pi) } else { Default::default() };
    let mac_lay = if !widget && !classic && pi < NBOTTOM {
        compute_mac_dock_layout(pi, fw, fh)
    } else {
        None
    };
    let bar_h_vis = mac_lay.as_ref().map_or(fh, |m| m.bar_b - m.bar_t);
    let bar_w_vis = mac_lay.as_ref().map_or(fw, |m| m.bar_r - m.bar_l);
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
        if super::state::TB_STYLE.get() == 0 && !super::wallapps::wallapps_live_here() {
            live_glass_capture(false);
            live_glass_fill(0.0, 0.0, fw, fh, 0.0);
        } else if taskbar_wants_static_mica() {
            mica_fill(0.0, 0.0, fw, fh, 0.0);
        }
        if tb_fill.a > 0.005 {
            fill_rr(0.0, 0.0, fw, fh, 0.0, tb_fill, 1.0);
        }
        let line = if !LIGHT.get() { rgba(255, 255, 255, 0.14) } else { pal.line };
        let ly = if super::core_c2::bar_on_top() { fh - 1.0 } else { 0.0 }; // the line faces the desktop
        match super::core_c2::bar_side() {
            0 => fill_rr(0.0, ly, fw, ly + 1.0, 0.0, line, 1.0),
            1 => fill_rr(fw - 1.0, 0.0, fw, fh, 0.0, line, 1.0),
            _ => fill_rr(0.0, 0.0, 1.0, fh, 0.0, line, 1.0),
        }
    } else if widget {
        super::widgets::widget_draw_backdrop(pi, fw, fh, rad, WG_HOVER.get() == pi || WG_PILL.get() == pi);
    } else if let Some(ref ml) = mac_lay {
        surface_taskbar(ml.bar_l, ml.bar_t, ml.bar_r, ml.bar_b, rad);
    } else if pi < NBOTTOM {
        surface_taskbar(0.0, 0.0, fw, fh, rad);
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
        // Draw items using exact cumulative macOS layout so every icon sits in its own expanded slot with zero overlap!
        let mut dragged: Option<(i32, f32, f32, f32)> = None;
        for &(i, vx, vw, boost) in &ml.items {
            if DRAG_ON.get() && i == DRAG_ITEM.get() {
                dragged = Some((i, vx, vw, boost));
            } else {
                draw_item_at_ex(i, vx, vw, ml.bar_t, ml.bar_b, Some(boost));
            }
        }
        if let Some((i, vx, vw, boost)) = dragged {
            draw_item_at_ex(i, vx, vw, ml.bar_t, ml.bar_b, Some(boost));
        }
        if pi < NBOTTOM && super::widgets::wg_is_edit_mode() {
            super::widgets::bar_edit_overlay(pi, fw, fh);
        }
        if (pi == 0 && super::core_c2::dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let bh = ml.bar_b - ml.bar_t;
            for s in 0..NSEP.get().clamp(0, G_COUNT) as usize {
                let sx = ml.sep_x[s].round();
                fill_rr(sx, ml.bar_t + (bh * 0.24).round(), sx + 1.0, ml.bar_t + (bh * 0.76).round(), 0.0, pal.sep, 1.0);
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
        if (pi == 0 && super::core_c2::dock_look()) || (pi == 1 && MODE.get() == MODE_SEGMENTED) {
            let sep = SEP_X.get();
            for s in 0..NSEP.get() {
                let sx = sep[s as usize].round();
                if super::core_c2::bar_side() != 0 {
                    fill_rr((fw * 0.24).round(), sx, (fw * 0.76).round(), sx + 1.0, 0.0, pal.sep, 1.0);
                    continue;
                }
                fill_rr(sx, (fh * 0.24).round(), sx + 1.0, (fh * 0.76).round(), 0.0, pal.sep, 1.0);
            }
        }
        if ((pi == 0 && super::core_c2::dock_look()) || (pi < NBOTTOM && MODE.get() == MODE_SEGMENTED))
            && super::state::DOCK_HPILL.get() == pi
            && DOCK_HX.get() >= 0.0
            && super::core_c2::side_of(pi) == 0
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
    let side = super::core_c2::side_of(pi);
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
    let vis = super::core_c2::dock_look() && !d.h.0.is_null() && d.shown && !FULLSCREEN.get() && !super::barhide::moving();
    if !vis {
        if unsafe { IsWindowVisible(glow) }.as_bool() {
            unsafe {
                let _ = ShowWindow(glow, SW_HIDE);
            }
        }
        return;
    }
    // The light only covers the visible dock capsule (excluding transparent macOS magnification headroom/side padding).
    let (side_p, head_p) = super::core_c2::dock_mag_pad(0);
    let r = RECT {
        left: d.x + side_p,
        top: if super::core_c2::bar_on_top() { d.y } else { d.y + head_p },
        right: d.x + d.w - side_p,
        bottom: if super::core_c2::bar_on_top() { d.y + d.ht - head_p } else { d.y + d.ht },
    };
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

