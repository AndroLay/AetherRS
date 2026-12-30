// ---------------------------------------------------------------- drawing: helpers
// Record a new hit area.
fn nt_hit(l: f32, t: f32, r: f32, b: f32, id: i32) {
    let n = NT_N_HIT.get();
    if NT_NO_HIT.get() || n >= NT_MAXHIT {
        return;
    }
    {
        let mut hits = NT_HIT.borrow_mut();
        hits[n as usize] = PanHitRec { r: rf(l, t, r, b), id };
    }
    NT_N_HIT.set(n + 1);
}

// Record a hit area and draw the background when hovered or pressed.
fn nt_hover(l: f32, t: f32, r: f32, b: f32, rad: f32, id: i32) {
    nt_hit(l, t, r, b, id);
    if NT_NO_HIT.get() {
        return;
    }
    let p = *PALETTE.borrow();
    if NT_DOWN.get() == id {
        fill_rr(l, t, r, b, rad, p.press, 1.0);
    } else if NT_HOV.get() == id {
        fill_rr(l, t, r, b, rad, p.hover, 1.0);
    }
}

// Round button: the hit box is always the size of r; when pressed the shape shrinks by 12%.
fn nt_round_btn(cx: f32, cy: f32, r: f32, id: i32, fill: Option<D2D1_COLOR_F>) {
    nt_hit(cx - r, cy - r, cx + r, cy + r, id);
    let down = !NT_NO_HIT.get() && NT_DOWN.get() == id;
    let hov = !NT_NO_HIT.get() && NT_HOV.get() == id;
    let d = if down { r * 0.88 } else { r };
    let p = *PALETTE.borrow();
    if let Some(f) = fill {
        fill_rr(cx - d, cy - d, cx + d, cy + d, d, f, 1.0);
    }
    if down {
        fill_rr(cx - d, cy - d, cx + d, cy + d, d, p.press, 1.0);
    } else if hov {
        fill_rr(cx - d, cy - d, cx + d, cy + d, d, p.hover, 1.0);
    }
}

/// Window x as the content counts it: from its left edge and before it was made larger or smaller.
fn nt_local(x: f32) -> f32 {
    (x - NT_OX.get()) / nt_k()
}

// Id of the last (topmost) hit area under point (x, y) in window coordinates; -1 when none.
fn nt_hit_at(x: i32, y: i32) -> i32 {
    let (lx, ly) = (nt_local(x as f32), (y as f32 - NT_OY.get()) / nt_k());
    let hits = NT_HIT.borrow();
    for i in (0..NT_N_HIT.get()).rev() {
        let r = &hits[i as usize].r;
        if lx >= r.left && lx < r.right && ly >= r.top && ly < r.bottom {
            return hits[i as usize].id;
        }
    }
    -1
}

// Notch background card.
fn nt_card(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    bt_card(l, t, r, b, sf(16.0), &p.chip, &p.line, 1.0);
}

// Small text chip; `on` uses the accent color.
fn nt_chip(l: f32, t: f32, r: f32, b: f32, s: &str, id: i32, on: bool) {
    let rad = (b - t) * 0.5;
    let p = *PALETTE.borrow();
    if on {
        bt_card(l, t, r, b, rad, &p.accent_soft, &p.accent_line, 1.0);
    } else {
        fill_rr(l, t, r, b, rad, p.chip_hover, 1.0);
    }
    nt_hover(l, t, r, b, rad, id);
    let c = if on { p.accent_ink } else { p.text };
    // long labels are shortened to the chip so they never run into the next chip
    let label = nt_fit(s, TF_XS.borrow().as_ref(), (r - l - sf(8.0)).max(sf(8.0)));
    wf_text_c(&label, TF_XS.borrow().as_ref(), (l + r) * 0.5, t, b, &c);
}

// Labeled pill button.
fn nt_button(l: f32, t: f32, r: f32, b: f32, s: &str, id: i32, accent: bool) {
    let rad = (b - t) * 0.5;
    let p = *PALETTE.borrow();
    if accent {
        fill_rr(l, t, r, b, rad, p.accent, 1.0);
    } else {
        bt_card(l, t, r, b, rad, &p.chip, &p.line, 1.0);
    }
    nt_hover(l, t, r, b, rad, id);
    let c = if accent { rgba(255, 255, 255, 1.0) } else { p.text };
    let label = nt_fit(s, TF_SS.borrow().as_ref(), (r - l - sf(8.0)).max(sf(8.0)));
    wf_text_c(&label, TF_SS.borrow().as_ref(), (l + r) * 0.5, t, b, &c);
}

// Flat progress bar; frac < 0 means empty.
fn nt_bar(l: f32, cy: f32, r: f32, th: f32, frac: f32, c: D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    fill_rr(l, cy - th * 0.5, r, cy + th * 0.5, th * 0.5, p.track, 1.0);
    if frac < 0.0 {
        return;
    }
    let frac = frac.min(1.0);
    if frac > 0.005 {
        fill_rr(l, cy - th * 0.5, l + (r - l) * frac, cy + th * 0.5, th * 0.5, c, 1.0);
    }
}

// DrawEllipse with brush BR and width sw (used by rings).
fn nt_draw_ellipse(e: &D2D1_ELLIPSE, sw: f32) {
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        unsafe { rt.DrawEllipse(e, brush, sw, None::<&ID2D1StrokeStyle>) };
    }
}

// Progress ring: full track then an arc of frac starting at 12 o'clock.
fn nt_ring(cx: f32, cy: f32, r: f32, sw: f32, frac: f32, c: D2D1_COLOR_F) {
    let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r };
    let track = PALETTE.borrow().track;
    set_color(track, 1.0);
    nt_draw_ellipse(&e, sw);
    if frac <= 0.002 {
        return;
    }
    set_color(c, 1.0);
    if frac >= 0.998 {
        nt_draw_ellipse(&e, sw);
        return;
    }
    let need_style = NT_ROUND.borrow().is_none();
    if need_style {
        let sp = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
        };
        let made = match D2D.borrow().as_ref() {
            Some(d2d) => unsafe { d2d.CreateStrokeStyle(&sp, None::<&[f32]>) }.ok(),
            None => None,
        };
        *NT_ROUND.borrow_mut() = made;
    }
    thread_local! {
        static NT_ARC_CACHE: RefCell<Option<(i32, [i32; 4], ID2D1PathGeometry)>> = const { RefCell::new(None) };
    }
    let gen = RT_GEN.get();
    let key = [
        (cx * 4.0).round() as i32,
        (cy * 4.0).round() as i32,
        (r * 4.0).round() as i32,
        (frac * 1000.0).round() as i32,
    ];
    let pg = NT_ARC_CACHE.with(|cell| -> Option<ID2D1PathGeometry> {
        let mut guard = cell.borrow_mut();
        if let Some((g, k, geo)) = guard.as_ref() {
            if *g == gen && *k == key {
                return Some(geo.clone());
            }
        }
        let d2d = D2D.borrow().as_ref().cloned()?;
        let pg = unsafe { d2d.CreatePathGeometry() }.ok()?;
        let sk = unsafe { pg.Open() }.ok()?;
        let a0 = -std::f32::consts::FRAC_PI_2;
        let a1 = a0 + frac * std::f32::consts::TAU;
        let p0 = Vector2 { X: cx + r * a0.cos(), Y: cy + r * a0.sin() };
        let p1 = Vector2 { X: cx + r * a1.cos(), Y: cy + r * a1.sin() };
        let arc = D2D1_ARC_SEGMENT {
            point: p1,
            size: D2D_SIZE_F { width: r, height: r },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if frac > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
        };
        unsafe {
            sk.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
            sk.AddArc(&arc);
            sk.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        let _ = unsafe { sk.Close() };
        *guard = Some((gen, key, pg.clone()));
        Some(pg)
    });
    let Some(pg) = pg else { return };
    let rt_g = RT.borrow();
    let br_g = BR.borrow();
    let round_g = NT_ROUND.borrow();
    if let (Some(rt), Some(br)) = (rt_g.as_ref(), br_g.as_ref()) {
        let brush: &ID2D1Brush = br;
        let geo: &ID2D1Geometry = &pg;
        match round_g.as_ref() {
            Some(sty) => unsafe { rt.DrawGeometry(geo, brush, sw, sty) },
            None => unsafe { rt.DrawGeometry(geo, brush, sw, None::<&ID2D1StrokeStyle>) },
        }
    }
}

// ---------------------------------------------------------------- look: cover colour, tints and small parts

/// Strongest colour of a picture (BGRA pixels): colourful pixels count more than grey ones. `None` for grey covers.
pub fn art_tone(px: &[u8]) -> Option<(f32, f32, f32)> {
    let (mut r, mut g, mut b, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for c in px.chunks_exact(4).step_by(7) {
        let (cb, cg, cr) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
        let hi = cr.max(cg).max(cb);
        let sat = hi - cr.min(cg).min(cb);
        let w = sat * sat;
        r += cr * w;
        g += cg * w;
        b += cb * w;
        n += w;
    }
    let count = (px.len() / 28).max(1) as f32;
    if n / count < 0.004 {
        return None;
    }
    let (r, g, b) = (r / n, g / n, b / n);
    let hi = r.max(g).max(b).max(0.001);
    Some((r / hi, g / hi, b / hi))
}

thread_local! {
    // Colour of the current cover: (cover number, colour). Computed once per cover.
    static NT_TONE: Cell<(u32, Option<(f32, f32, f32)>)> = const { Cell::new((0, None)) };
}

/// Accent for media: the cover's own colour, adjusted to stay readable on the current theme; else the accent.
fn nt_tone() -> D2D1_COLOR_F {
    let accent = PALETTE.borrow().accent;
    let m = MEDIA.borrow();
    if !m.has || m.art_seq == 0 {
        return accent;
    }
    let mut c = NT_TONE.get();
    if c.0 != m.art_seq {
        c = (m.art_seq, None);
        if let Some(src) = m.art.src.as_ref() {
            let (mut w, mut h) = (0u32, 0u32);
            // SAFETY: both pointers live for the call; the buffer matches the stride and height passed.
            unsafe {
                if src.GetSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 && w <= 1024 && h <= 1024 {
                    let mut px = vec![0u8; (w * h * 4) as usize];
                    if src.CopyPixels(std::ptr::null(), w * 4, &mut px).is_ok() {
                        c.1 = art_tone(&px);
                    }
                }
            }
        }
        NT_TONE.set(c);
    }
    let Some((r, g, b)) = c.1 else { return accent };
    let col = D2D1_COLOR_F { r, g, b, a: 1.0 };
    let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if LIGHT.get() {
        // dark enough on a light card
        mix_c(col, rgba(0, 0, 0, 1.0), if lum > 0.5 { 0.52 } else { 0.22 })
    } else {
        mix_c(col, rgba(255, 255, 255, 1.0), if lum < 0.4 { 0.34 } else { 0.10 })
    }
}

/// Fill a rounded rectangle with `c`, fading from alpha `a0` at the top left to `a1` at the bottom right.
/// Reuses cached `ID2D1LinearGradientBrush` per `(RT_GEN, quantized color/alpha)` to avoid per-frame COM allocations.
fn nt_tint(l: f32, t: f32, r: f32, b: f32, rad: f32, c: D2D1_COLOR_F, a0: f32, a1: f32) {
    use std::collections::HashMap;
    thread_local! {
        static NT_TINT_CACHE: RefCell<(i32, HashMap<[u8; 5], ID2D1LinearGradientBrush>)> =
            RefCell::new((0, HashMap::new()));
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let key = [q(c.r), q(c.g), q(c.b), q(a0), q(a1)];
    let gen = RT_GEN.get();
    NT_TINT_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.0 != gen {
            guard.1.clear();
            guard.0 = gen;
        } else if guard.1.len() >= 32 && !guard.1.contains_key(&key) {
            guard.1.clear();
        }
        if !guard.1.contains_key(&key) {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { a: a0, ..c } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { a: a1, ..c } },
            ];
            let lp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default();
            // SAFETY: rt is valid; stops and lp live for the calls.
            let created = unsafe {
                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .and_then(|sc| rt.CreateLinearGradientBrush(&lp, None, &sc))
            };
            if let Ok(br) = created {
                guard.1.insert(key, br);
            } else {
                return;
            }
        }
        if let Some(br) = guard.1.get(&key) {
            // SAFETY: rt is valid and between BeginDraw and EndDraw; br belongs to current RT_GEN.
            unsafe {
                br.SetStartPoint(Vector2 { X: l, Y: t });
                br.SetEndPoint(Vector2 { X: r, Y: b });
                let rr = super::core_c1::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad });
                rt.FillRoundedRectangle(&rr, br);
            }
        }
    });
}

/// Round slider handle that grows a little while hot.
fn nt_knob(x: f32, y: f32, hot: bool, down: bool, c: D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    let o = if down { sf(8.0) } else if hot { sf(7.0) } else { sf(5.5) };
    fill_rr(x - o, y - o + sf(1.0), x + o, y + o + sf(1.0), o, p.shadow, 0.6);
    fill_rr(x - o, y - o, x + o, y + o, o, rgba(255, 255, 255, 1.0), 1.0);
    let i = o * 0.52;
    fill_rr(x - i, y - i, x + i, y + i, i, c, 1.0);
}

/// Ink for text on a filled accent shape: dark on bright colours, white on dark ones.
fn nt_on(c: &D2D1_COLOR_F) -> D2D1_COLOR_F {
    if 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b > 0.58 { rgba(16, 18, 34, 1.0) } else { rgba(255, 255, 255, 1.0) }
}

/// Previous, play/pause and next around `cx`; `big` = radius of the filled play button, `gap` = distance between centers.
fn nt_transport(cx: f32, cy: f32, big: f32, small: f32, gap: f32, tone: D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    for i in 0..3i32 {
        let x = cx + (i - 1) as f32 * gap;
        let mid = i == 1;
        nt_round_btn(x, cy, if mid { big } else { small }, NI_PREV + i, if mid { Some(tone) } else { None });
        let g: u16 = match i {
            0 => 0xF8AC,
            2 => 0xF8AD,
            _ if MEDIA.borrow().status == 4 => 0xF8AE,
            _ => 0xF5B0,
        };
        let c = if mid { nt_on(&tone) } else { p.glyph };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x, cy, sf(11.0), c, 1.0);
    }
}

/// Load colour for the system bars: calm, then amber, then red.
fn nt_load_color(v: f32) -> D2D1_COLOR_F {
    if v >= 90.0 {
        rgba(232, 72, 85, 1.0)
    } else if v >= 75.0 {
        rgba(245, 166, 35, 1.0)
    } else {
        PALETTE.borrow().accent
    }
}

// ---------------------------------------------------------------- text, network, volume

// Right-aligned text at the edge of r (BtTextR; panel_area::text_right is the same for the panels).
fn nt_text_r(s: &str, f: Option<&IDWriteTextFormat>, r: f32, t: f32, b: f32, c: D2D1_COLOR_F) {
    let w = measure_text(s, f) + sf(2.0);
    text(s, f, r - w, t, r, b, c, 1.0);
}

// NUL-terminated UTF-16 buffer to String.
fn nt_wstr(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

// NtMmss: "m:ss" or "h:mm:ss" from seconds (supports long videos/podcasts).
fn nt_mmss(s: i32) -> String {
    let s = s.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

// Always returns full "artist · source" metadata (never replaced by lyrics).
fn nt_media_meta() -> String {
    let artist = nt_wstr(&MEDIA.borrow().artist);
    let src = media_source_name(64);
    let s = if !artist.is_empty() && !src.is_empty() {
        format!("{} \u{00B7} {}", artist, src)
    } else if !artist.is_empty() {
        artist
    } else {
        src
    };
    copy_wide(&s, 300)
}

// Peek subtitle: synced lyric line when active (prefixed with a note symbol), otherwise artist/source + duration.
fn nt_media_sub() -> String {
    if let Some(l) = nt_lyric_line() {
        return copy_wide(&format!("\u{266A} {}", l.trim()), 300);
    }
    let meta = nt_media_meta();
    let (mut pos, mut dur) = (0i32, 0i32);
    if nt_timeline(&mut pos, &mut dur) && dur > 0 {
        let tm = format!("{}/{}", nt_mmss(pos), nt_mmss(dur));
        if !meta.is_empty() {
            return copy_wide(&format!("{} \u{00B7} {}", meta, tm), 300);
        }
        return tm;
    }
    meta
}

// Interactive timeline scrub drag (client x coordinate); commit=true fires final seek immediately.
fn nt_seek_drag(x: i32, commit: bool) {
    let (bl, br, _) = NT_TL_BAR.get();
    if br <= bl {
        return;
    }
    let frac = ((nt_local(x as f32) - bl) / (br - bl)).clamp(0.0, 1.0);
    NT_SCRUB_FRAC.set(frac);
    let now = nt_tick64();
    if commit || now.wrapping_sub(NT_SCRUB_LAST_MS.get()) >= 120 {
        NT_SCRUB_LAST_MS.set(now);
        media_seek(frac);
    }
    nt_inval();
}

thread_local! {
    // Cache of the last truncated text (text, width, result) to avoid remeasuring on every paint.
    static NT_FIT_CACHE: std::cell::RefCell<(String, i32, String)> =
        const { std::cell::RefCell::new((String::new(), -1, String::new())) };
}

// Truncate `s` to fit in `maxw` with a trailing ellipsis. Text that already fits is returned as is.
fn nt_fit(s: &str, f: Option<&IDWriteTextFormat>, maxw: f32) -> String {
    if s.is_empty() || measure_text(s, f) <= maxw {
        return s.to_string();
    }
    let key_w = maxw.floor() as i32;
    let hit = NT_FIT_CACHE.with(|c| {
        let c = c.borrow();
        if c.0 == s && c.1 == key_w { Some(c.2.clone()) } else { None }
    });
    if let Some(v) = hit {
        return v;
    }
    // Binary search for the longest prefix that fits together with the ellipsis.
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = chars[..mid].iter().collect::<String>() + "\u{2026}";
        if measure_text(&cand, f) <= maxw {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out: String = chars[..lo].iter().collect::<String>() + "\u{2026}";
    NT_FIT_CACHE.with(|c| *c.borrow_mut() = (s.to_string(), key_w, out.clone()));
    out
}

// Network glyph; NET_BOTH is shown as wired.
fn nt_net_glyph() -> u16 {
    if NET.get() == NET_WIFI {
        0xE701
    } else if NET.get() == NET_NONE {
        0xEB55
    } else {
        0xE839
    }
}

// Event-driven Privacy HUD indicator dots (green = Camera, amber = Microphone), right-aligned at rx.
fn nt_draw_privacy_dots(mut rx: f32, cy: f32) -> f32 {
    let (cam, mic) = super::island_host::privacy_active();
    if !cam && !mic {
        return rx;
    }
    let r = sf(3.5);
    if mic {
        let amber = rgba(255, 159, 10, 1.0);
        fill_rr(rx - r * 2.0, cy - r, rx, cy + r, r, amber, 1.0);
        rx -= r * 2.0 + sf(6.0);
    }
    if cam {
        let green = rgba(52, 199, 89, 1.0);
        fill_rr(rx - r * 2.0, cy - r, rx, cy + r, r, green, 1.0);
        rx -= r * 2.0 + sf(6.0);
    }
    rx - sf(4.0)
}

// Network and battery status right-aligned at rx; returns the cluster's left x.
fn nt_status(rx: f32, cy: f32, tf: Option<&IDWriteTextFormat>, bg: D2D1_COLOR_F, hit: bool) -> f32 {
    let p = *PALETTE.borrow();
    let mut rx = rx;
    if HAS_BAT.get() && BAT.get() >= 0 {
        let b = format!("{}%", BAT.get());
        let tw = measure_text(&b, tf);
        let l = rx - tw - sf(30.0);
        let low = !CHARGING.get() && BAT.get() <= 15;
        if hit {
            nt_hover(l - sf(6.0), cy - sf(13.0), rx + sf(6.0), cy + sf(13.0), sf(13.0), NI_BAT);
        }
        let c = if low { rgba(232, 72, 85, 1.0) } else { p.sub };
        nt_text_r(&b, tf, rx, cy - sf(10.0), cy + sf(10.0), c);
        draw_battery(rx - tw - sf(15.0), cy, sf(17.0), p.glyph, bg);
        rx = l - sf(10.0);
    }
    if hit {
        nt_hover(rx - sf(26.0), cy - sf(13.0), rx, cy + sf(13.0), sf(13.0), NI_NET);
    }
    let gc = if NET.get() == NET_NONE { p.sub } else { p.glyph };
    glyph(nt_net_glyph(), TF_GLYPH_SM.borrow().as_ref(), rx - sf(13.0), cy, sf(8.0), gc, 1.0);
    nt_draw_privacy_dots(rx - sf(28.0), cy)
}

// Volume from the island, same as Quick Settings; raising from 0 unmutes.
fn nt_vol_set(v: i32) {
    // A COM copy is held so the EP_VOL borrow does not span the call that triggers the callback.
    let ep = EP_VOL.borrow().clone();
    if let Some(ep) = ep {
        let v = v.clamp(0, 100);
        let _ = unsafe { ep.SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null()) };
        VOL.set(v);
        if MUTE.get() && v > 0 {
            let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
            MUTE.set(false);
        }
        let _ = w12_invalidate(NT_WND.get(), None, false);
    }
}

// Volume slider drag; x = client coordinate of the island window.
fn nt_vol_drag(x: i32) {
    let (l, r) = (NT_VOL_L.get(), NT_VOL_R.get());
    if r <= l {
        return;
    }
    let f = (nt_local(x as f32) - l) / (r - l);
    let f = f.clamp(0.0, 1.0);
    nt_vol_set((f * 100.0).round() as i32);
}

// Volume row: mute button, slider (thumb grows when hovered or dragged), percentage.
fn nt_vol_row(l: f32, r: f32, cy: f32) {
    let p = *PALETTE.borrow();
    let br = sf(13.0);
    nt_hover(l, cy - br, l + 2.0 * br, cy + br, br, NI_MUTE);
    let mute = MUTE.get();
    let mc = if mute { p.sub } else { p.glyph };
    glyph(vol_glyph(), TF_GLYPH_SM.borrow().as_ref(), l + br, cy, sf(8.0), mc, 1.0);
    let tl = l + 2.0 * br + sf(8.0);
    let tr = r - sf(38.0);
    NT_VOL_L.set(tl);
    NT_VOL_R.set(tr);
    let vol = VOL.get();
    let live = EP_VOL.borrow().is_some() && vol >= 0;
    if live {
        nt_hit(tl - sf(8.0), cy - sf(12.0), tr + sf(8.0), cy + sf(12.0), NI_VOLTRK);
    }
    let frac = if live && !mute { vol as f32 / 100.0 } else { 0.0 };
    let down = NT_DOWN.get() == NI_VOLTRK;
    let hot = down || NT_HOV.get() == NI_VOLTRK;
    nt_bar(tl, cy, tr, sf(5.0), frac, if mute { p.sub } else { p.accent });
    if live && hot {
        nt_knob((tl + frac * (tr - tl)).round(), cy, hot, down, p.accent);
    }
    let pct = if live { format!("{}%", if mute { 0 } else { vol }) } else { "--".to_string() };
    nt_text_r(&pct, TF_XS.borrow().as_ref(), r, cy - sf(9.0), cy + sf(9.0), if down { p.text } else { p.sub });
}

// ---------------------------------------------------------------- drawing: small states and HUD
// Compact island while media plays: small cover on the left, four visualizer bars on the right.
// The animation is fake (not an audio spectrum). Content is picked from the currently shown width for smooth transitions.
fn nt_draw_live(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let cy = h * 0.5;
    let art = sf(20.0);
    draw_art(sf(5.0), cy - art * 0.5, art);
    let bw = sf(3.0);
    let gap = sf(2.5);
    let mut x_end = w - sf(10.0);
    let shelf_n = NT_SHELF.borrow().len();
    if shelf_n > 0 {
        let badge = if shelf_n > 9 { "9+".to_string() } else { shelf_n.to_string() };
        let pw = sf(22.0);
        let px0 = x_end - pw;
        fill_rr(px0, cy - sf(8.0), x_end, cy + sf(8.0), sf(8.0), p.accent_soft, 1.0);
        wf_text_c(&badge, TF_XS.borrow().as_ref(), (px0 + x_end) * 0.5, cy - sf(8.0), cy + sf(8.0), &p.accent_ink);
        x_end = px0 - sf(6.0);
    }
    let t = nt_tick64() as f32 / 1000.0;
    let playing = MEDIA.borrow().status == 4;
    let tone = nt_tone();
    for i in 0..4 {
        let k = i as f32;
        let amp = if playing { ((t * (4.0 + k * 1.3)) + k * 1.7).sin().abs() } else { 0.0 };
        let bh = sf(4.0) + amp * sf(11.0);
        let x = x_end - bw - (3.0 - k) * (bw + gap);
        fill_rr(x, cy - bh * 0.5, x + bw, cy + bh * 0.5, bw * 0.5, tone, 1.0);
    }
    // Live privacy dots inside compact pill if camera/mic is active.
    let _ = nt_draw_privacy_dots(x_end - 4.0 * (bw + gap) - sf(4.0), cy);
}

fn nt_draw_peek(w: f32, h: f32) {
    if NT_DROP_HOVER.get() || NT_DROP_PEEK.get() {
        let p = *PALETTE.borrow();
        let cy = h * 0.5;
        let pad = sf(6.0);
        bt_card(pad, pad, w - pad, h - pad, sf(16.0), &p.accent_soft, &p.accent_line, 1.0);
        glyph(0xE8B7, TF_GLYPH_MD.borrow().as_ref(), sf(30.0), cy, sf(11.0), p.accent, 1.0);
        let msg = nt_fit(
            "Drop files, folders, or apps into Shelf",
            TF_SS.borrow().as_ref(),
            (w - sf(64.0)).max(sf(60.0)),
        );
        text(&msg, TF_SS.borrow().as_ref(), sf(50.0), 0.0, w - sf(14.0), h, p.text, 1.0);
        return;
    }
    if nt_has_media() && w < sf(250.0) {
        nt_draw_live(w, h);
        return;
    }
    let p = *PALETTE.borrow();
    let cy = h * 0.5;
    if !nt_has_media() {
        // no media: clock, active external Aether Island activity OR upcoming synced calendar event OR date, status
        let mut x = sf(20.0);
        let tz = TIME.borrow().clone();
        let tw = measure_text(&tz, TF_MED.borrow().as_ref());
        text(&tz, TF_MED.borrow().as_ref(), x, 0.0, x + tw + sf(2.0), h, p.text, 1.0);
        x += tw + sf(12.0);
        let right_lim = w - sf(108.0);
        if let Some(act) = super::island_host::primary_activity() {
            let dot_c = if let Some((r, g, b)) = act.accent_rgb {
                rgba(r as i32, g as i32, b as i32, 1.0)
            } else {
                p.accent
            };
            if let Some(pr) = act.progress {
                let r = sf(7.0);
                nt_ring(x + r, cy, r, sf(2.4), pr.clamp(0.0, 1.0), dot_c);
                x += r * 2.0 + sf(8.0);
            } else {
                let dr = sf(3.2);
                fill_rr(x, cy - dr, x + dr * 2.0, cy + dr, dr, dot_c, 1.0);
                x += sf(10.0);
            }
            let line = if let Some(b) = &act.badge {
                format!("{} \u{00B7} {}", act.title, b)
            } else if let Some(pr) = act.progress {
                format!("{}% \u{00B7} {}", (pr.clamp(0.0, 1.0) * 100.0).round() as i32, act.title)
            } else {
                act.title.clone()
            };
            let fitted = nt_fit(&line, TF_S.borrow().as_ref(), (right_lim - x).max(sf(24.0)));
            text(crate::lang::keep(&fitted), TF_S.borrow().as_ref(), x, 0.0, right_lim, h, p.text, 1.0);
            nt_status(w - sf(18.0), cy, TF_S.borrow().as_ref(), p.veil, false);
            return;
        }
        if super::calendar_sync::notch_alerts_enabled() {
            if let Some((ev, delta)) = super::calendar_sync::next_imminent() {
                let dr = sf(3.0);
                fill_rr(x, cy - dr, x + dr * 2.0, cy + dr, dr, p.accent, 1.0);
                x += sf(10.0);
                let line = format!("{} \u{00B7} {}", aether_ical::format_countdown(delta), ev.title);
                let fitted = nt_fit(&line, TF_S.borrow().as_ref(), (right_lim - x).max(sf(24.0)));
                text(crate::lang::keep(&fitted), TF_S.borrow().as_ref(), x, 0.0, right_lim, h, p.text, 1.0);
                nt_status(w - sf(18.0), cy, TF_S.borrow().as_ref(), p.veil, false);
                return;
            }
        }
        let ds = DATE_SHORT.borrow().clone();
        text(&ds, TF_S.borrow().as_ref(), x, 0.0, right_lim, h, p.sub, 1.0);
        nt_status(w - sf(18.0), cy, TF_S.borrow().as_ref(), p.veil, false);
        return;
    }
    let tone = nt_tone();
    nt_tint(0.0, 0.0, w, h, h * 0.5, tone, if LIGHT.get() { 0.24 } else { 0.32 }, 0.0);
    // Music keeps the view; a running download is a thin line below it.
    if let Some(pr) = super::island_host::primary_activity().and_then(|a| a.progress) {
        nt_bar(h * 0.5, h - sf(4.0), w - h * 0.5, sf(2.0), pr.clamp(0.0, 1.0), p.accent);
    }
    let art = sf(44.0);
    let ax = sf(10.0);
    let has_art = media_has_art();
    if has_art {
        draw_art(ax, cy - art / 2.0, art);
    }
    let (big, gap) = (sf(17.0), sf(38.0));
    let bx = w - sf(20.0) - 2.0 * gap - 2.0 * sf(14.0);
    let tx = if has_art { ax + art + sf(12.0) } else { ax + sf(4.0) };
    let tr = bx - sf(10.0);
    nt_hit(ax, cy - art / 2.0, tr, cy + art / 2.0, NI_MEDIA);
    let max_tw = (tr - tx).max(sf(40.0));
    let lyr_on = nt_lyric_line().is_some();
    let raw_title = nt_wstr(&MEDIA.borrow().title);
    let title = if raw_title.is_empty() { nt_media_meta() } else { raw_title };
    let title = nt_fit(crate::lang::keep(&title), TF_BS.borrow().as_ref(), max_tw);
    let sub = nt_fit(&nt_media_sub(), TF_XS.borrow().as_ref(), max_tw);
    text(crate::lang::keep(&title), TF_BS.borrow().as_ref(), tx, sf(8.0), tr, sf(27.0), p.text, 1.0);
    text(&sub, TF_XS.borrow().as_ref(), tx, sf(26.0), tr, sf(43.0), if lyr_on { tone } else { p.sub }, 1.0);
    let (mut pos, mut dur) = (0i32, 0i32);
    if nt_timeline(&mut pos, &mut dur) && dur > 0 {
        nt_bar(tx, h - sf(12.0), tr, sf(3.0), (pos as f32 / dur as f32).clamp(0.0, 1.0), tone);
    }
    nt_transport(bx + sf(14.0) + gap, cy, big, sf(14.0), gap, tone);
}

// NT_MSG_GLYPH value for the charger connected message (not a real glyph code).
const NT_GLYPH_CHG: u16 = 0xFFFF;

fn nt_draw_hud(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let cy = h * 0.5;
    let hud = NT_HUD_KIND.get();
    if hud == HUD_NOTIF {
        nt_draw_notif(w, h);
        return;
    }
    if hud == HUD_MSG {
        let msg = nt_msg_string();
        if NT_MSG_WARN.get() {
            // battery warning: the battery icon is drawn by hand (font glyphs render as blocks on this Windows)
            let warn = rgba(232, 72, 85, 1.0);
            draw_battery(sf(26.0), cy, sf(17.0), warn, p.veil);
            text(&msg, TF_S.borrow().as_ref(), sf(46.0), 0.0, w - sf(16.0), h, warn, 1.0);
            return;
        }
        if NT_MSG_GLYPH.get() == NT_GLYPH_CHG {
            // charger connected: accent battery icon (font glyphs render as blocks on this Windows)
            draw_battery(sf(26.0), cy, sf(17.0), p.accent, p.veil);
            text(&msg, TF_S.borrow().as_ref(), sf(46.0), 0.0, w - sf(16.0), h, p.text, 1.0);
            return;
        }
        let gl = NT_MSG_GLYPH.get();
        let g = if gl != 0 { gl } else { 0xE916 };
        let gc = if NT_ALERT_RED.get() { rgba(232, 72, 85, 1.0) } else { p.accent_ink };
        match NT_MSG_APP.borrow_mut().as_mut() {
            Some(i) => draw_icon_at(i, sf(15.0), cy - sf(11.0), sf(22.0), 1.0),
            None => glyph(g, TF_GLYPH.borrow().as_ref(), sf(26.0), cy, sf(10.0), gc, 1.0),
        }
        text(&msg, TF_S.borrow().as_ref(), sf(46.0), 0.0, w - sf(16.0), h, p.text, 1.0);
        return;
    }
    let vol = hud == HUD_VOL;
    let raw = if vol { if MUTE.get() { 0 } else { VOL.get() } } else { NT_BRI.get() };
    let v = raw.max(0);
    let g: u16 = if vol { vol_glyph() } else { 0xE706 };
    let off = vol && MUTE.get();
    glyph(g, TF_GLYPH.borrow().as_ref(), sf(26.0), cy, sf(10.0), if off { p.sub } else { p.glyph }, 1.0);
    let label = if off { "Muted".to_string() } else { v.to_string() };
    nt_text_r(&label, TF_BS.borrow().as_ref(), w - sf(20.0), 0.0, h, if off { p.sub } else { p.text });
    nt_bar(sf(48.0), cy, w - sf(66.0), sf(8.0), v as f32 / 100.0, if off { p.sub } else { p.accent });
}

