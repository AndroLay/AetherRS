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

// Right-aligned text at the edge of r (BtTextR; bt_text_r in flyout.rs is private).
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
        if super::cal_sync::notch_alerts_enabled() {
            if let Some((ev, delta)) = super::cal_sync::next_imminent() {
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
    draw_art(ax, cy - art / 2.0, art);
    let (big, gap) = (sf(17.0), sf(38.0));
    let bx = w - sf(20.0) - 2.0 * gap - 2.0 * sf(14.0);
    let tx = ax + art + sf(12.0);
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

// ---------------------------------------------------------------- drawing: open cards

// Media card: cover, title, timeline and buttons in the cover's colour. Without media: a clock with the date.
fn nt_home_media(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(14.0);
    let media = nt_has_media();
    let tone = nt_tone();
    if media {
        nt_tint(l, t, r, b, sf(16.0), tone, if LIGHT.get() { 0.26 } else { 0.34 }, 0.03);
    }
    nt_vol_row(l + pad - sf(5.0), r - pad, b - sf(24.0)); // volume is always there, also without media
    let b = b - sf(40.0); // rest of the card for the content
    if !media {
        if !nt_home_activity(l, t, r, b) {
            nt_home_silent(l, t, r, b);
        }
        return;
    }
    let art = sf(64.0);
    nt_hit(l + pad, t + pad, r - pad, t + pad + art, NI_MEDIA); // cover and title: open the source app
    draw_art(l + pad, t + pad, art);
    let tx = l + pad + art + sf(12.0);
    let max_tw = (r - pad - tx).max(sf(40.0));
    let raw_title = nt_wstr(&MEDIA.borrow().title);
    let artist = nt_wstr(&MEDIA.borrow().artist);
    let src = media_source_name(64);
    let playing = MEDIA.borrow().status == 4;
    let line = |s: &str, f: Option<&IDWriteTextFormat>, y: f32, h: f32, c: D2D1_COLOR_F| {
        text(&nt_fit(s, f, max_tw), f, tx, t + pad + y, r - pad, t + pad + y + h, c, 1.0);
    };
    let title = if raw_title.is_empty() { nt_media_meta() } else { raw_title };
    line(if src.is_empty() { if playing { "Playing" } else { "Paused" } } else { &src }, TF_XS.borrow().as_ref(), sf(3.0), sf(16.0), p.sub);
    line(&title, TF_TZ.borrow().as_ref(), sf(20.0), sf(22.0), p.text);
    line(&artist, TF_S.borrow().as_ref(), sf(42.0), sf(18.0), p.sub);

    // one synced lyric line, always inside the card
    let mut y = t + pad + art + sf(14.0);
    if let Some(lyr) = nt_lyric_line() {
        let y1 = y + sf(20.0);
        let fit = nt_fit(lyr.trim(), TF_SS.borrow().as_ref(), r - l - 2.0 * pad);
        text(&fit, TF_SS.borrow().as_ref(), l + pad, y - sf(4.0), r - pad, y1 - sf(4.0), tone, 1.0);
        y = y1 + sf(4.0);
    }

    // timeline across the whole card; the times sit under its ends, beside the buttons
    let (mut pos, mut dur) = (0i32, 0i32);
    let cy = (y + b) * 0.5 + sf(4.0);
    if nt_timeline(&mut pos, &mut dur) && dur > 0 {
        let scrub = NT_SCRUB_FRAC.get();
        let dragging = NT_DOWN.get() == NI_SEEK && scrub >= 0.0;
        let frac = if dragging { scrub.clamp(0.0, 1.0) } else { (pos as f32 / dur as f32).clamp(0.0, 1.0) };
        let show_pos = if dragging { (frac * dur as f32).round() as i32 } else { pos };
        let (bl, br) = (l + pad, r - pad);
        let hot = dragging || NT_HOV.get() == NI_SEEK;
        nt_bar(bl, y, br, if hot { sf(5.0) } else { sf(4.0) }, frac, tone);
        if hot {
            nt_knob((bl + frac * (br - bl)).round(), y, hot, dragging, tone);
        }
        NT_TL_BAR.set((bl, br, y));
        nt_hit(bl - sf(6.0), y - sf(10.0), br + sf(6.0), y + sf(10.0), NI_SEEK);
        let fx = TF_XS.borrow();
        let ty = y + sf(8.0);
        text(&nt_mmss(show_pos), fx.as_ref(), bl, ty, bl + sf(60.0), ty + sf(16.0), if dragging { p.text } else { p.sub }, 1.0);
        nt_text_r(&nt_mmss(dur), fx.as_ref(), br, ty, ty + sf(16.0), p.sub);
    }
    nt_transport((l + r) * 0.5, cy + sf(6.0), sf(19.0), sf(15.0), sf(46.0), tone);
}

/// Greeting for the clock card.
pub fn greeting(hour: u16) -> &'static str {
    match hour {
        5..=10 => "Good morning",
        11..=16 => "Good afternoon",
        _ => "Good evening",
    }
}

// The greeting: the time, the date and the next calendar event. It is always there and has nothing to do with music.
fn nt_home_clock(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    nt_tint(l, t, r, b, sf(16.0), p.accent, if LIGHT.get() { 0.16 } else { 0.26 }, 0.02);
    let pad = sf(16.0);
    let x = l + pad;
    let maxw = r - pad - x;
    text(greeting(nt_local_time().wHour), TF_SS.borrow().as_ref(), x, t + sf(16.0), r - pad, t + sf(34.0), p.accent_ink, 1.0);
    let time = nt_fit(&TIME.borrow(), TF_HUGE.borrow().as_ref(), maxw);
    text(&time, TF_HUGE.borrow().as_ref(), x, t + sf(34.0), r - pad + sf(6.0), t + sf(84.0), p.text, 1.0);
    let date = nt_fit(&DATE.borrow(), TF_S.borrow().as_ref(), maxw);
    text(&date, TF_S.borrow().as_ref(), x, t + sf(84.0), r - pad, t + sf(104.0), p.sub, 1.0);
    let y = b - sf(36.0);
    let (icon, line) = match super::cal_sync::next_imminent() {
        Some((ev, delta)) => (0xE787, format!("{} \u{00B7} {}", aether_ical::format_countdown(delta), ev.title)),
        None => (0xE787, crate::lang::tr("No events soon").into_owned()),
    };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), x + sf(7.0), y + sf(10.0), sf(8.0), p.sub, 1.0);
    let line = nt_fit(&line, TF_S.borrow().as_ref(), maxw - sf(22.0));
    text(&line, TF_S.borrow().as_ref(), x + sf(22.0), y, r - pad, y + sf(20.0), p.sub, 1.0);
}

// Activity sent by another app (Aether Island IPC). false = there is none.
fn nt_home_activity(l: f32, t: f32, r: f32, b: f32) -> bool {
    let p = *PALETTE.borrow();
    let pad = sf(14.0);
    let Some(act) = super::island_host::primary_activity() else { return false };
    let accent = act
        .accent_rgb
        .map(|(cr, cg, cb)| rgba(cr as i32, cg as i32, cb as i32, 1.0))
        .unwrap_or(p.accent);
    // Header: app badge + dismiss button
    let app_lbl = nt_fit(&act.app, TF_XS.borrow().as_ref(), (r - l - 2.0 * pad - sf(32.0)).max(sf(40.0)));
    text(&app_lbl, TF_XS.borrow().as_ref(), l + pad, t + pad, r - pad - sf(26.0), t + pad + sf(16.0), accent, 1.0);
    let dx = r - pad - sf(10.0);
    let dy = t + pad + sf(8.0);
    nt_round_btn(dx, dy, sf(10.0), NI_ACT_DISMISS, None);
    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), dx, dy, sf(7.0), p.sub, 1.0);

    // Clickable body for validated deep_link
    let title_y = t + pad + sf(20.0);
    if act.deep_link.is_some() {
        nt_hit(l + pad, title_y, r - pad, title_y + sf(42.0), NI_ACT_OPEN);
    }
    let title_show = nt_fit(&act.title, TF_SS.borrow().as_ref(), (r - l - 2.0 * pad).max(sf(40.0)));
    text(crate::lang::keep(&title_show), TF_SS.borrow().as_ref(), l + pad, title_y, r - pad, title_y + sf(22.0), p.text, 1.0);
    let sub_line = if !act.subtitle.is_empty() {
        act.subtitle.clone()
    } else if let Some(bd) = &act.badge {
        bd.clone()
    } else {
        String::new()
    };
    if !sub_line.is_empty() {
        let sub_show = nt_fit(&sub_line, TF_XS.borrow().as_ref(), (r - l - 2.0 * pad).max(sf(40.0)));
        text(&sub_show, TF_XS.borrow().as_ref(), l + pad, title_y + sf(22.0), r - pad, title_y + sf(38.0), p.sub, 1.0);
    }
    // Optional progress bar
    if let Some(pr) = act.progress {
        let py = title_y + sf(50.0);
        let pct = format!("{}%", (pr.clamp(0.0, 1.0) * 100.0).round() as i32);
        nt_text_r(&pct, TF_XS.borrow().as_ref(), r - pad, py - sf(8.0), py + sf(8.0), p.sub);
        nt_bar(l + pad, py, r - pad - sf(36.0), sf(4.0), pr.clamp(0.0, 1.0), accent);
    }
    // IPC v2 interactive action buttons (up to 3)
    if !act.actions.is_empty() {
        let n = act.actions.len().min(3);
        let gap = sf(6.0);
        let bw = ((r - l - 2.0 * pad - gap * (n as f32 - 1.0)) / n as f32).max(sf(44.0));
        let by0 = b - pad - sf(26.0);
        let by1 = b - pad;
        for (i, a) in act.actions.iter().take(n).enumerate() {
            let bx0 = l + pad + i as f32 * (bw + gap);
            let bx1 = bx0 + bw;
            let bid = NI_ACT_BTN + i as i32;
            let fill = if i == 0 { p.chip_hover } else { p.chip };
            fill_rr(bx0, by0, bx1, by1, sf(8.0), fill, 1.0);
            nt_hover(bx0, by0, bx1, by1, sf(8.0), bid);
            let lbl = nt_fit(&a.label, TF_XS.borrow().as_ref(), (bw - sf(10.0)).max(sf(20.0)));
            wf_text_c(&lbl, TF_XS.borrow().as_ref(), (bx0 + bx1) * 0.5, by0, by1, &p.text);
        }
    }
    true
}

// Focus card: ring with the remaining time, two common lengths, and Start/Pause.
fn nt_home_timer(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let cx = (l + r) * 0.5;
    let f = pm();
    let st = pm_state(&f);
    text(f.phase.label(), TF_BS.borrow().as_ref(), l + pad + sf(2.0), t + sf(10.0), r - pad, t + sf(30.0), p.text, 1.0);
    let mode = if st == 2 { crate::lang::tr("Paused").into_owned() } else { format!("{}/{}", f.round, f.rounds) };
    let edit_rm = if NT_EDIT.get() { sf(24.0) } else { 0.0 };
    nt_text_r(&mode, TF_XS.borrow().as_ref(), r - pad - sf(2.0) - edit_rm, t + sf(10.0), t + sf(30.0), p.accent_ink);
    let c1 = b - pad;
    let c0 = c1 - sf(28.0);
    let rad = sf(50.0).min((c0 - t - sf(48.0)) * 0.5);
    let cy = (t + sf(32.0) + c0) * 0.5;
    nt_focus_ring(&f, cx, cy, rad, sf(7.0));
    wf_text_c(&nt_mmss(pm_left_of(&f)), TF_BIG.borrow().as_ref(), cx, cy - sf(14.0), cy + sf(14.0), &p.text);
    let go = ["Start", "Pause", "Resume"][st as usize];
    // skip | stop | start: the last one is the main action and takes the width that is left
    let (cw, gap) = (sf(34.0), sf(6.0));
    let mut x = l + pad;
    nt_sign(x, c0, x + cw, c1, 0xE893, NI_FSKIP);
    x += cw + gap;
    if st != 0 {
        nt_sign(x, c0, x + cw, c1, 0xE71A, NI_PMSTOP);
        x += cw + gap;
    }
    nt_button(x, c0, r - pad, c1, go, NI_PMTOG, true);
}

/// The time left of a part as a ring; rests are green. A click starts or pauses.
fn nt_focus_ring(f: &crate::focus::Focus, cx: f32, cy: f32, rad: f32, sw: f32) {
    let p = *PALETTE.borrow();
    let st = pm_state(f);
    let frac = if st == 0 { 0.0 } else { pm_left_of(f) as f32 * 1000.0 / f.total_ms().max(1) as f32 };
    let tone = if f.phase == crate::focus::Phase::Work { p.accent } else { rgba(46, 196, 128, 1.0) };
    nt_ring(cx, cy, rad, sw, frac, if st == 2 { p.sub } else { tone });
    nt_hit(cx - rad, cy - rad, cx + rad, cy + rad, NI_RING);
}

/// A small button with a sign instead of words.
fn nt_sign(l: f32, t: f32, r: f32, b: f32, g: u16, id: i32) {
    let p = *PALETTE.borrow();
    let rad = (b - t) * 0.5;
    fill_rr(l, t, r, b, rad, p.chip_hover, 1.0);
    nt_hover(l, t, r, b, rad, id);
    glyph(g, TF_GLYPH_SM.borrow().as_ref(), (l + r) * 0.5, (t + b) * 0.5, sf(8.0), p.text, 1.0);
}

// System card: processor, memory, graphics, and the battery when there is one. A click opens Task Manager.
fn nt_home_sys(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    nt_hover(l, t, r, b, sf(16.0), NI_SYS);
    let pad = sf(14.0);
    text("System", TF_BS.borrow().as_ref(), l + pad, t + sf(10.0), l + pad + sf(68.0), t + sf(30.0), p.text, 1.0);
    let net = if NET.get() == NET_WIFI {
        "Wi-Fi"
    } else if NET.get() == NET_NONE {
        "Offline"
    } else {
        "Ethernet"
    };
    // the network label shares the header row with the title: shorten it instead of overlapping
    let edit_rm = if NT_EDIT.get() { sf(24.0) } else { 0.0 };
    let net_max = (sys_net_label_max(l, r, pad, sf(68.0), sf(6.0)) - edit_rm).max(sf(24.0));
    let net = nt_fit(net, TF_XS.borrow().as_ref(), net_max);
    nt_text_r(&net, TF_XS.borrow().as_ref(), r - pad - edit_rm, t + sf(10.0), t + sf(30.0), p.sub);

    let bat = HAS_BAT.get() && BAT.get() >= 0;
    let mut rows = vec![("CPU", CPU.get()), ("Memory", RAM.get()), ("GPU", GPU.get())];
    if bat {
        rows.push((if CHARGING.get() { "Charging" } else { "Battery" }, BAT.get() as f32));
    }
    let y0 = t + sf(38.0);
    let step = (b - sf(8.0) - y0) / rows.len() as f32;
    for (i, (name, v)) in rows.iter().enumerate() {
        let y = y0 + i as f32 * step + (step - sf(26.0)) * 0.5;
        let warm = crate::shell::widgets::TEMP.get();
        let name = if i == 0 && warm >= 0.0 { format!("{}  {:.0} \u{b0}C", crate::lang::tr(name), warm) } else { (*name).to_string() };
        text(&name, TF_XS.borrow().as_ref(), l + pad, y, r - pad - sf(36.0), y + sf(16.0), p.sub, 1.0);
        let val = if *v >= 0.0 { format!("{}%", (v + 0.5) as i32) } else { "\u{2014}".to_string() };
        nt_text_r(&val, TF_SS.borrow().as_ref(), r - pad, y, y + sf(16.0), p.text);
        let c = if i < 3 {
            nt_load_color(*v)
        } else if CHARGING.get() {
            rgba(52, 199, 89, 1.0)
        } else if *v <= 15.0 {
            rgba(232, 72, 85, 1.0)
        } else {
            p.accent
        };
        nt_bar(l + pad, y + sf(22.0), r - pad, sf(5.0), v / 100.0, c);
    }
}

// Timer tab: large ring on the left; length, start and stop on the right.
fn nt_timer_tab(l: f32, t: f32, r: f32, b: f32) {
    use crate::focus::show_length;
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(18.0);
    let rad = sf(84.0).min((b - t) * 0.5 - sf(24.0));
    let cx = l + sf(126.0);
    let cy = (t + b) * 0.5;
    let f = pm();
    let (st, left) = (pm_state(&f), pm_left_of(&f));
    nt_focus_ring(&f, cx, cy, rad, sf(9.0));
    wf_text_c(&nt_mmss(left), TF_HUGE.borrow().as_ref(), cx, cy - sf(32.0), cy + sf(16.0), &p.text);
    wf_text_c(if st == 2 { "Paused" } else { f.phase.label() }, TF_S.borrow().as_ref(), cx, cy + sf(18.0), cy + sf(36.0), &p.sub);
    let x0 = l + sf(252.0);
    let x1 = r - pad;
    let top = (t + b) * 0.5 - sf(114.0);
    text("Focus session", TF_MED.borrow().as_ref(), x0, top, x1, top + sf(24.0), p.text, 1.0);
    let info = if st == 1 {
        let now = nt_local_time();
        let end = (now.wHour as i32 * 60 + now.wMinute as i32 + (left + now.wSecond as i32) / 60) % (24 * 60);
        format!("Round {} of {} until {:02}:{:02}", f.round, f.rounds, end / 60, end % 60)
    } else {
        format!("Round {} of {}", f.round, f.rounds)
    };
    text(&info, TF_S.borrow().as_ref(), x0, top + sf(24.0), x1, top + sf(42.0), p.sub, 1.0);
    // The lengths: less, the value (click to type it), more.
    let (h, gap) = (sf(28.0), sf(6.0));
    let mut y = top + sf(50.0);
    let rows = [("Focus", show_length(f.work)), ("Rest", show_length(f.rest)), ("Long rest", show_length(f.long)), ("Rounds", f.rounds.to_string())];
    for (i, (label, value)) in rows.iter().enumerate() {
        let i = i as i32;
        let typed = i < 3 && NT_F_EDIT.get() == i;
        let (m0, m1) = (x1 - sf(34.0) - gap - sf(76.0), x1 - sf(34.0) - gap);
        text(label, TF_S.borrow().as_ref(), x0, y, m0 - sf(34.0) - gap - sf(4.0), y + h, p.text, 1.0);
        nt_chip(m0 - gap - sf(34.0), y, m0 - gap, y + h, "\u{2212}", NI_FDOWN + i, false);
        if typed {
            nt_chip(m0, y, m1, y + h, &format!("{}|", NT_F_BUF.borrow()), NI_FVAL + i, true);
        } else if i < 3 {
            nt_chip(m0, y, m1, y + h, value, NI_FVAL + i, false);
        } else {
            wf_text_c(value, TF_XS.borrow().as_ref(), (m0 + m1) * 0.5, y, y + h, &p.text);
        }
        nt_chip(x1 - sf(34.0), y, x1, y + h, "+", NI_FUP + i, false);
        y += h + gap;
    }
    let y = y + sf(6.0);
    let go = ["Start", "Pause", "Resume"][st as usize];
    let w = sf(44.0);
    let end = if st == 0 { x1 - w - gap } else { x1 - 2.0 * (w + gap) };
    nt_button(x0, y, end, y + sf(34.0), go, NI_PMGO, true);
    nt_sign(end + gap, y, end + gap + w, y + sf(34.0), 0xE893, NI_FSKIP);
    if st != 0 {
        nt_sign(x1 - w, y, x1, y + sf(34.0), 0xE71A, NI_PMSTOP);
    }
}

const NI_NOTECOPY: i32 = 850;
const NI_NOTEDEL: i32 = 860;
const NI_NOTECLEAR: i32 = 870;

// Notes tab: full CRUD — click a note to edit it in the input bar, Copy button, Delete (×) per note, Clear all, and Open in Notepad.
fn nt_notes_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(14.0);
    let n = NT_N_NOTES.get();
    text("Quick notes", TF_SS.borrow().as_ref(), l + pad, t + sf(10.0), r - sf(190.0), t + sf(30.0), p.sub, 1.0);
    let lw = measure_text("Open file", TF_XS.borrow().as_ref());
    let open_l = r - pad - lw - sf(12.0);
    nt_hover(open_l, t + sf(8.0), r - pad + sf(4.0), t + sf(30.0), sf(10.0), NI_NOTEFILE);
    nt_text_r("Open file", TF_XS.borrow().as_ref(), r - pad - sf(2.0), t + sf(8.0), t + sf(30.0), p.accent_ink);
    if n > 0 {
        let cw = measure_text("Clear all", TF_XS.borrow().as_ref());
        let clr_r = open_l - sf(8.0);
        let clr_l = clr_r - cw - sf(12.0);
        nt_hover(clr_l, t + sf(8.0), clr_r, t + sf(30.0), sf(10.0), NI_NOTECLEAR);
        nt_text_r("Clear all", TF_XS.borrow().as_ref(), clr_r - sf(4.0), t + sf(8.0), t + sf(30.0), p.sub);
    }
    if n == 0 {
        wf_text_c("No notes yet. Type below and press Enter.", TF_S.borrow().as_ref(), (l + r) * 0.5, (t + b) * 0.5, (t + b) * 0.5 + sf(20.0), &p.sub);
        return;
    }
    let copied = NT_COPIED.get() >= 0 && nt_tick64().wrapping_sub(NT_COPIED_T.get()) < 1600;
    let edit_idx = NT_NOTE_EDIT_IDX.get();
    for i in 0..n {
        let y0 = t + sf(36.0) + i as f32 * sf(24.0);
        let y1 = y0 + sf(23.0);
        let cy = (y0 + y1) * 0.5;
        let del_r = r - pad + sf(2.0);
        let del_l = del_r - sf(22.0);
        let cp_r = del_l - sf(4.0);
        let cp_l = cp_r - sf(22.0);
        let tm_r = cp_l - sf(6.0);
        // Click note text: load into input bar to edit & update.
        if edit_idx == i {
            fill_rr(l + sf(6.0), y0, tm_r, y1, sf(7.0), p.accent_soft, 0.9);
        }
        nt_hover(l + sf(6.0), y0, tm_r, y1, sf(7.0), NI_NOTEROW + i);
        let note = nt_wstr(&NT_NOTES.borrow()[i as usize]);
        text(&note, TF_S.borrow().as_ref(), l + pad, y0, tm_r - sf(48.0), y1, p.text, 1.0);
        if copied && NT_COPIED.get() == i {
            nt_text_r("Copied", TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.accent_ink);
        } else if edit_idx == i {
            nt_text_r("Editing", TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.accent_ink);
        } else {
            let tm = nt_wstr(&NT_NOTE_T.borrow()[i as usize]);
            nt_text_r(&tm, TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.sub);
        }
        // Per-note Copy button
        nt_hover(cp_l, y0 + sf(1.0), cp_r, y1 - sf(1.0), sf(6.0), NI_NOTECOPY + i);
        glyph(0xE8C8, TF_GLYPH_SM.borrow().as_ref(), (cp_l + cp_r) * 0.5, cy, sf(6.5), p.sub, 1.0);
        // Per-note Delete (×) button
        nt_hover(del_l, y0 + sf(1.0), del_r, y1 - sf(1.0), sf(6.0), NI_NOTEDEL + i);
        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (del_l + del_r) * 0.5, cy, sf(6.5), rgba(235, 92, 98, 0.95), 1.0);
    }
}

// Quick note row: the text being typed, caret, and Enter hint.
fn nt_note_row(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    bt_card(l, t, r, b, sf(12.0), &p.chip, &p.line, 1.0);
    nt_hit(l, t, r, b, NI_NOTE);
    let cy = (t + b) * 0.5;
    let x0 = l + sf(34.0);
    let x1 = r - sf(72.0);
    glyph(0xE70F, TF_GLYPH_SM.borrow().as_ref(), l + sf(18.0), cy, sf(8.0), p.sub, 1.0);
    let active = unsafe { GetForegroundWindow() } == NT_WND.get();
    let mut caret = x0;
    if NT_NOTE_LEN.get() != 0 {
        let note = nt_wstr(&NT_NOTE.borrow()[..]);
        let mw = measure_text(&note, TF_S.borrow().as_ref());
        let (at, sel) = crate::text_edit::view("note", &note);
        let w_of = |i: usize| measure_text(&note[..i], TF_S.borrow().as_ref());
        // Long text: keep the cursor in view, with its tail as far right as it goes.
        let tx = if mw > x1 - x0 - sf(4.0) { (x1 - sf(4.0) - mw).max(x0 - (w_of(at) - sf(12.0)).max(0.0)) } else { x0 };
        let clip = rf(x0, t, x1, b);
        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            }
        }
        if !sel.is_empty() && active {
            fill_rr(tx + w_of(sel.start), cy - sf(9.0), tx + w_of(sel.end), cy + sf(9.0), sf(3.0), p.accent, 0.4);
        }
        text(&note, TF_S.borrow().as_ref(), tx, t, tx + mw + sf(4.0), b, p.text, 1.0);
        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PopAxisAlignedClip() };
            }
        }
        caret = if sel.is_empty() { tx + w_of(at) + sf(1.0) } else { -1.0 };
    } else {
        let saved = nt_tick64().wrapping_sub(NT_SAVED.get()) < 1600;
        let (msg, mc) = if saved {
            ("Saved to notes.txt", p.accent_ink)
        } else {
            ("Quick note\u{2026}", p.sub2)
        };
        text(msg, TF_S.borrow().as_ref(), x0 + sf(3.0), t, x1, b, mc, 1.0);
    }
    if active && caret >= 0.0 {
        fill_rr(caret, cy - sf(8.0), caret + sf(1.5), cy + sf(8.0), 0.0, p.accent_ink, 1.0);
    }
    bt_card(r - sf(60.0), cy - sf(10.0), r - sf(12.0), cy + sf(10.0), sf(6.0), &p.chip, &p.line, 1.0);
    let enter_lbl = if NT_NOTE_EDIT_IDX.get() >= 0 { "Save" } else { "Enter" };
    wf_text_c(enter_lbl, TF_XS.borrow().as_ref(), r - sf(36.0), cy - sf(10.0), cy + sf(10.0), &p.sub);
}

// Open card: tab bar, clock/date, status cluster, tab content, then the note row
// ---------------------------------------------------------------- notch Settings
// Windows 11 Settings style: section navigation on the left, rows (title + description) with a toggle or segmented control
// on the right. The old ids (NI_SYS_*) are kept so System card click handling does not change.
const NI_ST_SEC: i32 = 100; // 100..103: section navigation
const NI_ST_HUD: i32 = 104; // notchhud: volume, brightness, battery, status messages
const NI_ST_NOTIF: i32 = 105; // notchnotif: app notifications through the notch
const NI_ST_ONLY: i32 = 106; // notchonly: hide Windows banners
const NI_ST_FSV: i32 = 110; // 110..112: notchfsvideo 0/1/2
const NI_ST_FSG: i32 = 113; // 113..115: notchfsgame 0/1/2
const NI_ST_STYLE: i32 = 116; // 116..120: notchstyle 0..4
const NI_ST_OP: i32 = 121; // 121..125: notchopacity 40/60/75/84/100
const NI_ST_COL: i32 = 126; // 126..130: notchcolor 5 presets
const NI_ST_HOLD: i32 = 135; // 135..138: notchhold
/// Rest time on the top edge in ms, in the order of the control; 0 = never.
const NOTCH_HOLD_VALS: [u32; 4] = [250, 500, 1000, 0];
const NOTCH_OP_VALS: [i32; 5] = [40, 60, 75, 84, 100];
const NOTCH_COL_VALS: [(&str, u32); 5] = [
    ("141828", 0x141828),
    ("080A10", 0x080A10),
    ("1E293B", 0x1E293B),
    ("1E1B4B", 0x1E1B4B),
    ("F4F6FC", 0xF4F6FC),
];
static NT_SET_SEC: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
// Cached notchnotif / notchonly (-1 = not read yet) so rendering does not read settings.ini every frame.
static NT_CFG_NOTIF: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static NT_CFG_ONLY: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

fn nt_ini_flag(c: &SyncCell<Cell<i32>>, key: &str) -> bool {
    if c.get() < 0 {
        c.set(if ini_int("shell", key, 1) != 0 { 1 } else { 0 });
    }
    c.get() != 0
}

fn nt_ini_toggle(c: &SyncCell<Cell<i32>>, key: &str) {
    let on = !nt_ini_flag(c, key);
    c.set(on as i32);
    let _ = ini_write("shell", key, if on { "1" } else { "0" });
    super::notif_worker::apply_settings();
}

/// Windows 11 toggle (40x20): on = accent fill + white knob on the right; off = outline + knob on the left.
fn nt_switch(r: f32, cy: f32, on: bool, id: i32) {
    let p = *PALETTE.borrow();
    let (w, h) = (sf(40.0), sf(20.0));
    let (l, t) = (r - w, cy - h * 0.5);
    nt_hit(l - sf(6.0), t - sf(6.0), r + sf(4.0), t + h + sf(6.0), id);
    let hov = !NT_NO_HIT.get() && NT_HOV.get() == id;
    let down = !NT_NO_HIT.get() && NT_DOWN.get() == id;
    let kr = if down { sf(7.0) } else if hov { sf(6.0) } else { sf(5.0) };
    if on {
        fill_rr(l, t, r, t + h, h * 0.5, p.accent, if hov { 0.9 } else { 1.0 });
        fill_rr(r - h * 0.5 - kr, cy - kr, r - h * 0.5 + kr, cy + kr, kr, rgba(255, 255, 255, 1.0), 1.0);
    } else {
        let fill = if hov { p.hover } else { p.chip };
        bt_card(l, t, r, t + h, h * 0.5, &fill, &p.sub, 1.0);
        fill_rr(l + h * 0.5 - kr, cy - kr, l + h * 0.5 + kr, cy + kr, kr, p.sub, 1.0);
    }
}

/// Segmented control (single choice); `sel` = selected index, id = id0 + index.
fn nt_segment(l: f32, t: f32, r: f32, b: f32, labels: &[&str], sel: usize, id0: i32) {
    let p = *PALETTE.borrow();
    let rad = sf(6.0);
    bt_card(l, t, r, b, rad, &p.chip_hover, &p.line, 1.0);
    let n = labels.len().max(1) as f32;
    let sw = (r - l) / n;
    for (i, s) in labels.iter().enumerate() {
        let sl = l + sw * i as f32;
        let id = id0 + i as i32;
        if i == sel {
            bt_card(sl + sf(2.0), t + sf(2.0), sl + sw - sf(2.0), b - sf(2.0), rad - sf(1.0), &p.chip, &p.line, 1.0);
            // small accent line under the selection, like the Windows 11 segmented picker
            let cx = sl + sw * 0.5;
            fill_rr(cx - sf(8.0), b - sf(5.0), cx + sf(8.0), b - sf(3.0), sf(1.0), p.accent, 1.0);
            nt_hit(sl, t, sl + sw, b, id);
        } else {
            nt_hover(sl + sf(2.0), t + sf(2.0), sl + sw - sf(2.0), b - sf(2.0), rad - sf(1.0), id);
        }
        let c = if i == sel { p.text } else { p.sub };
        wf_text_c(s, TF_XS.borrow().as_ref(), sl + sw * 0.5, t, b - sf(2.0), &c);
    }
}

/// One settings row: title + description on the left (up to `tr`), the caller draws the control on the right.
fn nt_set_row(l: f32, t: f32, tr: f32, h: f32, title: &str, desc: &str) {
    let p = *PALETTE.borrow();
    if desc.is_empty() {
        text(title, TF_SS.borrow().as_ref(), l, t, tr, t + h, p.text, 1.0);
    } else {
        let m = (h - sf(34.0)).max(0.0) * 0.5;
        text(title, TF_SS.borrow().as_ref(), l, t + m, tr, t + m + sf(18.0), p.text, 1.0);
        text(desc, TF_XS.borrow().as_ref(), l, t + m + sf(17.0), tr, t + m + sf(34.0), p.sub, 1.0);
    }
}

fn nt_settings_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    // section navigation (left)
    const SL: [&str; 4] = ["Appearance", "Media", "Notifications", "Full screen"];
    const SG: [u16; 4] = [0xE790, 0xE8D6, 0xEA8F, 0xE740];
    let sec = NT_SET_SEC.get().clamp(0, 3);
    let nl = l + sf(8.0);
    let nr = l + sf(148.0);
    let ih = sf(36.0);
    let mut y = t + sf(8.0);
    for i in 0..4usize {
        let on = sec == i as i32;
        let id = NI_ST_SEC + i as i32;
        if on {
            fill_rr(nl, y, nr, y + ih, sf(8.0), p.chip_hover, 1.0);
            // vertical accent indicator on the left, like Windows 11 Settings navigation
            fill_rr(nl, y + sf(10.0), nl + sf(3.0), y + ih - sf(10.0), sf(1.5), p.accent, 1.0);
            nt_hit(nl, y, nr, y + ih, id);
        } else {
            nt_hover(nl, y, nr, y + ih, sf(8.0), id);
        }
        let c = if on { p.text } else { p.sub };
        glyph(SG[i], TF_GLYPH_SM.borrow().as_ref(), nl + sf(20.0), y + ih * 0.5, sf(8.0), c, 1.0);
        let f = if on { TF_SS.borrow() } else { TF_S.borrow() };
        text(SL[i], f.as_ref(), nl + sf(36.0), y, nr - sf(4.0), y + ih, c, 1.0);
        y += ih + sf(4.0);
    }
    // Direct "Edit Notch" action at the bottom of the Settings sidebar (V17)
    let eb_b = b - sf(10.0);
    let eb_t = eb_b - sf(30.0);
    if eb_t > y + sf(4.0) {
        nt_button(nl, eb_t, nr, eb_b, "Edit Notch", NI_EDIT, true);
    }
    fill_rr(nr + sf(8.0), t + sf(12.0), nr + sf(9.0), b - sf(12.0), 0.0, p.line, 1.0);
    // section content (right)
    let cl = nr + sf(22.0);
    let cr = r - sf(16.0);
    text(SL[sec as usize], TF_S.borrow().as_ref(), cl, t + sf(8.0), cr, t + sf(32.0), p.text, 1.0);
    let rh = sf(46.0);
    let mut y = t + sf(36.0);
    let sw_r = cr; // toggle right-aligned
    let tr = cr - sf(56.0);
    let row_sep = |y: f32| fill_rr(cl, y, cr, y + sf(1.0), 0.0, p.line, 1.0);
    match sec {
        0 => {
            let rh0 = sf(34.0);
            nt_set_row(cl, y, tr, rh0, "Always show notch line", "");
            nt_switch(sw_r, y + rh0 * 0.5, NOTCH_ALWAYS.get(), NI_SYS_ALWAYS);
            y += rh0;
            row_sep(y);
            nt_set_row(cl, y, tr, rh0, "Volume, brightness, and battery", "");
            nt_switch(sw_r, y + rh0 * 0.5, NOTCH_HUD.get(), NI_ST_HUD);
            y += rh0;
            row_sep(y);
            const HOLD: [&str; 4] = ["Quick", "Normal", "Slow", "Never"];
            let hold = super::state::NOTCH_HOLD.get();
            let hs = NOTCH_HOLD_VALS.iter().position(|&v| v == hold).unwrap_or(1);
            nt_set_row(cl, y, cl + sf(120.0), rh0, "Open at top edge", "");
            nt_segment(cl + sf(124.0), y + sf(4.0), cr, y + rh0 - sf(4.0), &HOLD, hs, NI_ST_HOLD);
            y += rh0;
            row_sep(y);
            const STYLES: [&str; 5] = ["Default", "Transparent", "Solid", "Accent", "Custom"];
            let st_sel = super::state::NOTCH_STYLE.get().clamp(0, 4) as usize;
            nt_set_row(cl, y, cl + sf(92.0), rh0, "Surface", "");
            nt_segment(cl + sf(96.0), y + sf(4.0), cr, y + rh0 - sf(4.0), &STYLES, st_sel, NI_ST_STYLE);
            y += rh0;
            row_sep(y);
            const OPS: [&str; 5] = ["40%", "60%", "75%", "84%", "100%"];
            let cur_op = super::state::NOTCH_OPACITY.get();
            let op_sel = NOTCH_OP_VALS
                .iter()
                .enumerate()
                .min_by_key(|(_, &v)| (v - cur_op).abs())
                .map(|(i, _)| i)
                .unwrap_or(3);
            nt_set_row(cl, y, cl + sf(92.0), rh0, "Opacity", "");
            nt_segment(cl + sf(96.0), y + sf(4.0), cr, y + rh0 - sf(4.0), &OPS, op_sel, NI_ST_OP);
            if st_sel == 4 {
                y += rh0;
                row_sep(y);
                nt_set_row(cl, y, cl + sf(92.0), rh0, "Color", "");
                let cur_c = super::state::NOTCH_COLOR.get();
                let mut sx = cl + sf(96.0);
                for (i, (_, hex)) in NOTCH_COL_VALS.iter().enumerate() {
                    let sw = sf(22.0);
                    let sy = y + (rh0 - sw) * 0.5;
                    let col = rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, 1.0);
                    fill_rr(sx, sy, sx + sw, sy + sw, sw * 0.5, col, 1.0);
                    let border = if *hex == cur_c { p.accent } else { p.line };
                    bt_card(sx, sy, sx + sw, sy + sw, sw * 0.5, &rgba(0, 0, 0, 0.0), &border, if *hex == cur_c { 2.0 } else { 1.0 });
                    nt_hit(sx - sf(3.0), sy - sf(3.0), sx + sw + sf(3.0), sy + sw + sf(3.0), NI_ST_COL + i as i32);
                    sx += sw + sf(10.0);
                }
            }
        }
        1 => {
            nt_set_row(cl, y, tr, rh, "Show media by itself", "Off: music only appears when you open the notch");
            nt_switch(sw_r, y + rh * 0.5, NOTCH_LIVE.get(), NI_SYS_MEDIA);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, tr, rh, "Only for a moment", "Show media when the track changes, then hide it");
            nt_switch(sw_r, y + rh * 0.5, NOTCH_MEDIA_TEMP.get(), NI_SYS_MEDTEMP);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, tr, rh, "Song lyrics", "Synced lyric lines from LRCLIB");
            nt_switch(sw_r, y + rh * 0.5, NOTCH_LYRICS.get(), NI_SYS_LYR);
        }
        2 => {
            let on = nt_ini_flag(&NT_CFG_NOTIF, "notchnotif");
            nt_set_row(cl, y, tr, rh, "Notifications through the notch", "App notification cards appear in the island");
            nt_switch(sw_r, y + rh * 0.5, on, NI_ST_NOTIF);
            y += rh;
            row_sep(y);
            let only = on && nt_ini_flag(&NT_CFG_ONLY, "notchonly");
            nt_set_row(cl, y, tr, rh, "Hide Windows banners", "Alarms and calls still use banners");
            nt_switch(sw_r, y + rh * 0.5, only, NI_ST_ONLY);
            y += rh;
            row_sep(y);
            nt_set_row(cl, y, cr - sf(150.0), rh, "Per-app notifications", "Manage in Windows Settings");
            nt_button(cr - sf(140.0), y + rh * 0.5 - sf(13.0), cr, y + rh * 0.5 + sf(13.0), "Open Settings", NI_SET_NOTIF, false);
        }
        _ => {
            const OPT: [&str; 3] = ["Hide", "Notifications", "+ Media"];
            let segl = cr - sf(228.0);
            let tr = segl - sf(10.0);
            let fs_now = super::state::FS_KIND.get();
            let dv = if fs_now == 1 { "Browsers, YouTube, players \u{00B7} active" } else { "Browsers, YouTube, players" };
            nt_set_row(cl, y, tr, rh, "Full-screen video", dv);
            let sv = super::state::NOTCH_FS_VIDEO.get().min(2) as usize;
            nt_segment(segl, y + rh * 0.5 - sf(14.0), cr, y + rh * 0.5 + sf(14.0), &OPT, sv, NI_ST_FSV);
            y += rh;
            row_sep(y);
            let dg = if fs_now == 2 { "Games and other apps \u{00B7} active" } else { "Games and other apps" };
            nt_set_row(cl, y, tr, rh, "Full-screen games", dg);
            let sg = super::state::NOTCH_FS_GAME.get().min(2) as usize;
            nt_segment(segl, y + rh * 0.5 - sf(14.0), cr, y + rh * 0.5 + sf(14.0), &OPT, sg, NI_ST_FSG);
            y += rh;
            let note = "+ Media: also peek songs and open the notch from the top edge.";
            text(note, TF_XS.borrow().as_ref(), cl, y + sf(6.0), cr, b - sf(6.0), p.sub, 1.0);
        }
    }
}

/// The quick note field shows where notes belong, and anywhere else once something is typed.
fn nt_note_visible() -> bool {
    !NT_SET.get() && !NT_EDIT.get() && (NT_TAB.get() == NTT_HOME && super::state::NOTCH_NOTE_ROW.get() || NT_TAB.get() == NTT_NOTES) || NT_NOTE_LEN.get() > 0
}

/// Floating 4-tab Notch Edit Studio rendered cleanly below the live Notch (Part C).
fn nt_draw_edit_bar(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    // Floating frosted Studio container
    bt_card(l, t, r, b, sf(16.0), &p.panel, &p.accent_line, 1.2);
    let pad = sf(12.0);
    let ix0 = l + pad;
    let ix1 = r - pad;

    // Header row: "Notch Edit Studio" | 4 Tabs | "All Settings"
    let h0 = t + sf(10.0);
    let h1 = h0 + sf(28.0);
    text("Notch Edit Studio", TF_BS.borrow().as_ref(), ix0, h0, ix0 + sf(138.0), h1, p.text, 1.0);
    let all_w = sf(84.0);
    nt_button(ix1 - all_w, h0, ix1, h1, "All Settings", NI_EDIT_ALL_SET, false);

    const TABS: [&str; 4] = ["Layout & Cards", "Appearance", "Type & Motion", "Sound & Alerts"];
    let cur_tab = NT_EDIT_TAB.get().clamp(0, 3);
    let mut tx = ix0 + sf(142.0);
    let tab_max_r = ix1 - all_w - sf(10.0);
    for (ti, lbl) in TABS.iter().enumerate() {
        let tw = measure_text(lbl, TF_XS.borrow().as_ref()) + sf(18.0);
        if tx + tw > tab_max_r {
            break;
        }
        let on = cur_tab == ti as i32;
        nt_chip(tx, h0 + sf(2.0), tx + tw, h1 - sf(2.0), lbl, NI_EDIT_TAB + ti as i32, on);
        tx += tw + sf(6.0);
    }
    fill_rr(ix0, h1 + sf(6.0), ix1, h1 + sf(7.0), 0.0, p.line, 1.0);

    // Body area between header and footer
    let body_t = h1 + sf(12.0);
    let foot_t = b - sf(38.0);
    let r1_t = body_t;
    let r1_b = r1_t + sf(26.0);
    let r2_t = r1_b + sf(10.0);
    let r2_b = r2_t + sf(26.0);
    let r3_t = r2_b + sf(10.0);
    let r3_b = (r3_t + sf(26.0)).min(foot_t - sf(6.0));

    let step_pair = |x: &mut f32, y0: f32, y1: f32, lbl: &str, val: i32, id_dn: i32, id_up: i32| {
        let s_txt = format!("{lbl} {val}");
        let lw = measure_text(&s_txt, TF_XS.borrow().as_ref()) + sf(8.0);
        let bw = sf(22.0);
        nt_button(*x, y0, *x + bw, y1, "-", id_dn, false);
        *x += bw + sf(2.0);
        wf_text_c(&s_txt, TF_XS.borrow().as_ref(), *x + lw * 0.5, y0, y1, &p.text);
        *x += lw + sf(2.0);
        nt_button(*x, y0, *x + bw, y1, "+", id_up, false);
        *x += bw + sf(10.0);
    };

    match cur_tab {
        0 => {
            // Tab 0: Layout & Cards
            let mut x = ix0;
            const SHAPES: [&str; 3] = ["Floating", "Attached", "Flat"];
            let cur_sh = super::state::NOTCH_SHAPE.get().clamp(0, 2) as usize;
            nt_segment(x, r1_t, x + sf(186.0), r1_b, &SHAPES, cur_sh, NI_EDIT_SHAPE);
            x += sf(196.0);
            const AL: [&str; 3] = ["Left", "Center", "Right"];
            let cur_a = match super::state::NOTCH_ALIGN.get() {
                1 => 0,
                2 => 2,
                _ => 1,
            };
            nt_segment(x, r1_t, x + sf(156.0), r1_b, &AL, cur_a, NI_EDIT_ALIGN);
            x += sf(166.0);
            if x + sf(92.0) <= ix1 {
                step_pair(&mut x, r1_t, r1_b, "Size", super::state::NOTCH_SIZE.get(), NI_EDIT_SZ_DN, NI_EDIT_SZ_UP);
            }
            if x + sf(82.0) <= ix1 {
                step_pair(&mut x, r1_t, r1_b, "W", super::state::NOTCH_WIDTH.get(), NI_EDIT_W_DN, NI_EDIT_W_UP);
            }
            if x + sf(82.0) <= ix1 {
                step_pair(&mut x, r1_t, r1_b, "H", super::state::NOTCH_HEIGHT.get(), NI_EDIT_H_DN, NI_EDIT_H_UP);
            }

            // Row 2: Gap, Pad, Cards toggle pills
            let mut x2 = ix0;
            step_pair(&mut x2, r2_t, r2_b, "Gap", super::state::NOTCH_GAP.get(), NI_EDIT_GAP_DN, NI_EDIT_GAP_UP);
            step_pair(&mut x2, r2_t, r2_b, "Pad", super::state::NOTCH_PAD.get(), NI_EDIT_PAD_DN, NI_EDIT_PAD_UP);
            let shown_cards = if NT_TAB.get() == NTT_CUSTOM {
                super::state::NOTCH_CUSTOM_CARDS.borrow().clone()
            } else {
                nt_cards()
            };
            const CLBL: [&str; 4] = ["Clock", "Media", "Timer", "System"];
            for (ci, lbl) in CLBL.iter().enumerate() {
                let on = shown_cards.contains(&ci);
                let txt = if on { format!("\u{2713} {lbl}") } else { format!("+ {lbl}") };
                let cw = measure_text(&txt, TF_XS.borrow().as_ref()) + sf(16.0);
                if x2 + cw > ix1 {
                    break;
                }
                nt_button(x2, r2_t, x2 + cw, r2_b, &txt, NI_EDIT_CARD + ci as i32, on);
                x2 += cw + sf(5.0);
            }

            // Row 3: Pages enable/disable + inline Rename & Set Main
            if NT_RENAME_IDX.get() >= 0 {
                let buf = NT_RENAME_BUF.borrow().clone();
                let prompt = format!("Rename page: {}_", buf);
                bt_card(ix0, r3_t, ix1 - sf(136.0), r3_b, sf(8.0), &p.chip, &p.accent, 1.0);
                text(&prompt, TF_XS.borrow().as_ref(), ix0 + sf(8.0), r3_t, ix1 - sf(142.0), r3_b, p.text, 1.0);
                nt_button(ix1 - sf(130.0), r3_t, ix1 - sf(68.0), r3_b, "Save", NI_EDIT_RENAME, true);
                nt_button(ix1 - sf(64.0), r3_t, ix1, r3_b, "Cancel", NI_EDIT_MAIN, false);
            } else {
                let ren_w = sf(62.0);
                let main_w = sf(74.0);
                let cur_key = PAGES.iter().find(|(_, id)| *id == NT_TAB.get()).map(|(k, _)| *k).unwrap_or("home");
                let main_name = super::state::NOTCH_MAIN_PAGE.borrow().clone();
                let is_main = main_name.eq_ignore_ascii_case(cur_key) || (main_name.is_empty() && cur_key == "home");
                nt_button(ix1 - ren_w, r3_t, ix1, r3_b, "Rename", NI_EDIT_RENAME, false);
                nt_button(ix1 - ren_w - sf(6.0) - main_w, r3_t, ix1 - ren_w - sf(6.0), r3_b, if is_main { "Main \u{2605}" } else { "Set main" }, NI_EDIT_MAIN, is_main);
                let max_px = ix1 - ren_w - main_w - sf(14.0);
                let active_pages = super::state::NOTCH_PAGES.borrow().clone();
                let mut px = ix0;
                const PLBL: [&str; 8] = ["Home", "Dl", "Shelf", "Timer", "Notes", "Notif", "Cal", "+ Custom"];
                for (pi, lbl) in PLBL.iter().enumerate() {
                    let on = active_pages.contains(&pi);
                    let txt = if pi == 7 && on { "Custom \u{2713}" } else { lbl };
                    let pw = measure_text(txt, TF_XS.borrow().as_ref()) + sf(14.0);
                    if px + pw > max_px {
                        break;
                    }
                    let id = if pi == 7 { NI_EDIT_CUSTOM_ADD } else { NI_EDIT_PAGE + pi as i32 };
                    nt_button(px, r3_t, px + pw, r3_b, txt, id, on);
                    px += pw + sf(4.0);
                }
            }
        }
        1 => {
            // Tab 1: Appearance — 2-Column Visual Studio matching contoh edit notch.jpeg
            let col_gap = sf(18.0);
            let col_w = (ix1 - ix0 - col_gap) * 0.5;
            let l0 = ix0;
            let l1 = l0 + col_w;
            let r0 = l1 + col_gap;
            let r1 = ix1;
            let div_x = l1 + col_gap * 0.5;
            fill_rr(div_x, body_t, div_x + sf(1.0), foot_t - sf(8.0), 0.0, p.line, 0.85);

            // Helper: interactive slider row with circular thumb knob + live value readout
            let draw_nt_slider = |y: f32, lbl: &str, val_txt: &str, frac: f32, base_id: i32, steps: usize| {
                text(lbl, TF_XS.borrow().as_ref(), r0, y, r1 - sf(44.0), y + sf(15.0), p.sub, 1.0);
                wf_text_c(val_txt, TF_XS.borrow().as_ref(), r1 - sf(18.0), y, y + sf(15.0), &p.accent);
                let ty = y + sf(22.0);
                let tw = r1 - r0;
                fill_rr(r0, ty - sf(2.0), r1, ty + sf(2.0), sf(2.0), p.track, 1.0);
                let fw = (tw * frac.clamp(0.0, 1.0)).max(sf(6.0));
                fill_rr(r0, ty - sf(2.0), r0 + fw, ty + sf(2.0), sf(2.0), p.accent, 0.95);
                let kx = r0 + tw * frac.clamp(0.0, 1.0);
                fill_rr(kx - sf(6.0), ty - sf(6.0), kx + sf(6.0), ty + sf(6.0), sf(6.0), p.accent, 1.0);
                fill_rr(kx - sf(3.0), ty - sf(3.0), kx + sf(3.0), ty + sf(3.0), sf(3.0), rgba(255, 255, 255, 0.95), 1.0);
                let sw = tw / steps.max(1) as f32;
                for si in 0..steps {
                    nt_hit(r0 + si as f32 * sw, y + sf(12.0), r0 + (si + 1) as f32 * sw, y + sf(30.0), base_id + si as i32);
                }
            };

            // LEFT COLUMN: 1. Notch Shape (4 visual icon cards: Attached | Floating Pill | Wide Bar | Compact)
            let mut ly = body_t;
            text("Notch Shape", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(18.0);
            let cur_sh = super::state::NOTCH_SHAPE.get().clamp(0, 2);
            let cur_sz = super::state::NOTCH_SIZE.get();
            let sgap = sf(6.0);
            let sw = (col_w - 3.0 * sgap) / 4.0;
            let sh = sf(42.0);
            let shape_cards: [(&str, i32, bool); 4] = [
                ("Attached", NI_EDIT_SHAPE + 1, cur_sh == 1),
                ("Floating", NI_EDIT_SHAPE, cur_sh == 0 && cur_sz >= 95),
                ("Wide Bar", NI_EDIT_SHAPE + 2, cur_sh == 2),
                ("Compact", NI_EDIT_SZ_DN, cur_sh == 0 && cur_sz < 95),
            ];
            for (si, (lbl, hit_id, on)) in shape_cards.iter().enumerate() {
                let cx0 = l0 + si as f32 * (sw + sgap);
                let cx1 = cx0 + sw;
                bt_card(cx0, ly, cx1, ly + sh, sf(9.0), if *on { &p.accent_soft } else { &p.chip }, if *on { &p.accent } else { &p.line }, if *on { 1.4 } else { 1.0 });
                nt_hover(cx0, ly, cx1, ly + sh, sf(9.0), *hit_id);
                // Mini top-of-screen shape silhouette
                let mx = (cx0 + cx1) * 0.5;
                let my = ly + sf(7.0);
                let sc = if *on { p.accent } else { p.sub };
                match si {
                    0 => fill_rr(mx - sf(12.0), my, mx + sf(12.0), my + sf(8.0), sf(3.0), sc, 0.9),
                    1 => fill_rr(mx - sf(13.0), my + sf(3.0), mx + sf(13.0), my + sf(11.0), sf(4.0), sc, 0.9),
                    2 => fill_rr(mx - sf(18.0), my + sf(1.0), mx + sf(18.0), my + sf(7.0), sf(2.0), sc, 0.9),
                    _ => fill_rr(mx - sf(8.0), my + sf(3.0), mx + sf(8.0), my + sf(10.0), sf(3.5), sc, 0.9),
                }
                wf_text_c(lbl, TF_XS.borrow().as_ref(), mx, ly + sf(22.0), ly + sh - sf(3.0), if *on { &p.text } else { &p.sub });
            }
            ly += sh + sf(9.0);

            // LEFT COLUMN: 2. Background Style segmented pill
            text("Background Style", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(16.0);
            const STYLES: [&str; 5] = ["Default", "Glass", "Solid", "Accent", "Custom"];
            let st_sel = super::state::NOTCH_STYLE.get().clamp(0, 4) as usize;
            nt_segment(l0, ly, l1, ly + sf(25.0), &STYLES, st_sel, NI_ST_STYLE);
            ly += sf(33.0);

            // LEFT COLUMN: 3. Custom Background swatches + #RRGGBB hex box
            text("Custom Background", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(16.0);
            let mut sx = l0;
            let cur_c = super::state::NOTCH_COLOR.get();
            for (i, (_, hex)) in NOTCH_COL_VALS.iter().enumerate() {
                let sw_d = sf(20.0);
                if sx + sw_d > l1 - sf(74.0) {
                    break;
                }
                let col = rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, 1.0);
                fill_rr(sx, ly, sx + sw_d, ly + sw_d, sw_d * 0.5, col, 1.0);
                let border = if *hex == cur_c { p.accent } else { p.line };
                bt_card(sx, ly, sx + sw_d, ly + sw_d, sw_d * 0.5, &rgba(0, 0, 0, 0.0), &border, if *hex == cur_c { 2.0 } else { 1.0 });
                nt_hit(sx - sf(2.0), ly - sf(2.0), sx + sw_d + sf(2.0), ly + sw_d + sf(2.0), NI_ST_COL + i as i32);
                sx += sw_d + sf(7.0);
            }
            let hex_s = format!("#{:06X}", cur_c & 0x00FF_FFFF);
            bt_card(l1 - sf(68.0), ly, l1, ly + sf(20.0), sf(6.0), &p.chip, &p.line, 1.0);
            wf_text_c(&hex_s, TF_XS.borrow().as_ref(), l1 - sf(34.0), ly, ly + sf(20.0), &p.text);
            ly += sf(28.0);

            // LEFT COLUMN: 4. Custom Accent swatches
            text("Custom Accent", TF_XS.borrow().as_ref(), l0, ly, l1, ly + sf(15.0), p.sub, 1.0);
            ly += sf(16.0);
            let mut ax = l0;
            let cur_acc = super::state::NOTCH_ACCENT.get();
            let auto_w = sf(40.0);
            nt_button(ax, ly, ax + auto_w, ly + sf(20.0), "Auto", NI_EDIT_ACC_SL, cur_acc == u32::MAX);
            ax += auto_w + sf(7.0);
            const ACC_SWATCHES: [u32; 6] = [0x3B82F6, 0x8B5CF6, 0xEC4899, 0x10B981, 0xF59E0B, 0xEF4444];
            for (ai, hex) in ACC_SWATCHES.iter().enumerate() {
                let sw_d = sf(18.0);
                if ax + sw_d > l1 {
                    break;
                }
                let col = rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, 1.0);
                fill_rr(ax, ly + sf(1.0), ax + sw_d, ly + sf(1.0) + sw_d, sw_d * 0.5, col, 1.0);
                if cur_acc == *hex {
                    bt_card(ax - sf(1.5), ly - sf(0.5), ax + sw_d + sf(1.5), ly + sf(2.5) + sw_d, sw_d * 0.5 + sf(1.5), &rgba(0, 0, 0, 0.0), &p.text, 1.6);
                }
                nt_hit(ax - sf(2.0), ly - sf(2.0), ax + sw_d + sf(2.0), ly + sw_d + sf(2.0), NI_EDIT_ACC_SL + 1 + ai as i32);
                ax += sw_d + sf(7.0);
            }

            // RIGHT COLUMN: 5 Interactive Sliders + Border control
            let mut ry = body_t;
            let op = super::state::NOTCH_OPACITY.get();
            draw_nt_slider(ry, "Opacity", &format!("{op}%"), (op - 40) as f32 / 60.0, NI_ST_OP, 5);
            ry += sf(31.0);

            let rad = super::state::NOTCH_CORNERS.get();
            draw_nt_slider(ry, "Corner Radius", &format!("{rad}px"), (rad - 8) as f32 / 24.0, NI_EDIT_RAD_SL, 6);
            ry += sf(31.0);

            let pad_v = super::state::NOTCH_PAD.get();
            draw_nt_slider(ry, "Padding", &format!("{pad_v}px"), (pad_v - 8) as f32 / 14.0, NI_EDIT_PAD_SL, 5);
            ry += sf(31.0);

            let gap_v = super::state::NOTCH_GAP.get();
            draw_nt_slider(ry, "Card Spacing", &format!("{gap_v}px"), (gap_v - 6) as f32 / 14.0, NI_EDIT_GAP_SL, 5);
            ry += sf(31.0);

            let sh_v = super::state::NOTCH_SHADOW.get();
            draw_nt_slider(ry, "Shadow Strength", &format!("{sh_v}%"), sh_v as f32 / 100.0, NI_EDIT_SHAD_SL, 5);
            ry += sf(32.0);

            // Border selector cleanly at bottom-right
            const BORDS: [&str; 3] = ["No Border", "Subtle", "Accent"];
            let b_sel = super::state::NOTCH_BORDER.get().clamp(0, 2) as usize;
            if ry + sf(24.0) <= foot_t - sf(4.0) {
                nt_segment(r0, ry, r1, ry + sf(24.0), &BORDS, b_sel, NI_EDIT_BORDER);
            }
        }
        2 => {
            // Tab 2: Type & Motion (Animation, Hover Open Delay, Behavior Chips)
            const ANIMS: [&str; 4] = ["Spring", "Smooth", "Fast", "Off"];
            let a_sel = super::state::NOTCH_ANIM.get().clamp(0, 3) as usize;
            text("Animation", TF_XS.borrow().as_ref(), ix0, r1_t, ix0 + sf(76.0), r1_b, p.sub, 1.0);
            nt_segment(ix0 + sf(78.0), r1_t, ix0 + sf(330.0), r1_b, &ANIMS, a_sel, NI_EDIT_ANIM);

            const HOLD: [&str; 4] = ["Quick", "Normal", "Slow", "Never"];
            let hold = super::state::NOTCH_HOLD.get();
            let hs = NOTCH_HOLD_VALS.iter().position(|&v| v == hold).unwrap_or(1);
            text("Top edge", TF_XS.borrow().as_ref(), ix0, r2_t, ix0 + sf(76.0), r2_b, p.sub, 1.0);
            nt_segment(ix0 + sf(78.0), r2_t, ix0 + sf(330.0), r2_b, &HOLD, hs, NI_ST_HOLD);

            // Behavior toggles row
            let mut bx = ix0;
            for (lbl, id, on) in [
                ("Always show line", NI_SYS_ALWAYS, NOTCH_ALWAYS.get()),
                ("System HUD", NI_ST_HUD, NOTCH_HUD.get()),
                ("Auto Media", NI_SYS_MEDIA, NOTCH_LIVE.get()),
                ("Temp Media", NI_SYS_MEDTEMP, NOTCH_MEDIA_TEMP.get()),
                ("Lyrics", NI_SYS_LYR, NOTCH_LYRICS.get()),
            ] {
                let bw = measure_text(lbl, TF_XS.borrow().as_ref()) + sf(20.0);
                if bx + bw > ix1 {
                    break;
                }
                nt_button(bx, r3_t, bx + bw, r3_b, lbl, id, on);
                bx += bw + sf(6.0);
            }
        }
        _ => {
            // Tab 3: Sound & Alerts
            text(
                "Configure notification chimes, sound preview volume, and Focus / Do Not Disturb alerts.",
                TF_XS.borrow().as_ref(),
                ix0,
                r1_t,
                ix1,
                r1_b,
                p.sub,
                1.0,
            );
            let mut bx = ix0;
            for (lbl, id, acc) in [
                ("Play Test Chime", NI_EDIT_SOUND_TEST, false),
                ("Notification Sound Settings", NI_EDIT_SOUND_OPEN, true),
                ("Windows Notification Rules", NI_EDIT_NOTIF_OPEN, false),
            ] {
                let bw = measure_text(lbl, TF_XS.borrow().as_ref()) + sf(24.0);
                if bx + bw > ix1 {
                    break;
                }
                nt_button(bx, r2_t, bx + bw, r2_b, lbl, id, acc);
                bx += bw + sf(8.0);
            }
            text(
                "Tip: Hover or drag any tab or card inside the live Notch above to reorder without leaving Edit Mode.",
                TF_XS.borrow().as_ref(),
                ix0,
                r3_t,
                ix1,
                r3_b,
                p.sub,
                1.0,
            );
        }
    }

    // Footer bar: Reset | Hint | Done
    fill_rr(ix0, foot_t - sf(2.0), ix1, foot_t - sf(1.0), 0.0, p.line, 1.0);
    let fb_t = foot_t + sf(4.0);
    let fb_b = b - sf(8.0);
    let rst_w = sf(66.0);
    let done_w = sf(74.0);
    nt_button(ix0, fb_t, ix0 + rst_w, fb_b, "Reset", NI_EDIT_RESET, false);
    nt_button(ix1 - done_w, fb_t, ix1, fb_b, "Done", NI_EDIT_DONE, true);
    wf_text_c(
        "Drag tabs or Home cards above to reorder  \u{00B7}  Esc to exit",
        TF_XS.borrow().as_ref(),
        (ix0 + rst_w + ix1 - done_w) * 0.5,
        fb_t,
        fb_b,
        &p.sub,
    );
}

/// Custom Notch page rendering the user-selected cards (`[shell] notchcustom_cards`).
fn nt_custom_tab(w: f32, pad: f32, gap: f32, b0: f32, b1: f32) {
    let cards = super::state::NOTCH_CUSTOM_CARDS.borrow().clone();
    let cards = if cards.is_empty() { vec![0, 3] } else { cards };
    let cols = nt_columns(&cards, w, pad, gap);
    for (card, (l, r)) in cards.iter().zip(&cols) {
        match card {
            0 => nt_home_clock(*l, b0, *r, b1),
            1 => nt_home_media(*l, b0, *r, b1),
            2 => nt_home_timer(*l, b0, *r, b1),
            _ => nt_home_sys(*l, b0, *r, b1),
        }
    }
}

fn nt_draw_open(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let pad = sf(super::state::NOTCH_PAD.get().clamp(8, 24) as f32);
    let gap = sf(super::state::NOTCH_GAP.get().clamp(6, 20) as f32);
    let t0 = pad;
    let t1 = pad + sf(32.0);
    let cy = (t0 + t1) * 0.5;
    // the open tab shows its name; the others are icons
    const TABS: [(i32, u16, &str); 8] = [
        (NTT_HOME, 0xE80F, "Home"),
        (NTT_DOWN, 0xE896, "Downloads"),
        (NTT_SHELF, 0xE8B7, "Shelf"),
        (NTT_TIMER, 0xE916, "Timer"),
        (NTT_NOTES, 0xE70B, "Notes"),
        (NTT_NOTIF, 0xEA8F, "Notifications"),
        (NTT_CAL, 0xE787, "Calendar"),
        (NTT_CUSTOM, 0xE734, "Custom"),
    ];
    let tab = NT_TAB.get();
    let on_set = NT_SET.get();
    let on_edit = NT_EDIT.get();
    let shelf_n = NT_SHELF.borrow().len();
    // badge follows the worker history, so dismissed items stop counting
    let notif_n = super::notif_worker::history_len();
    let rad = sf(16.0);
    let mut x = pad;
    let mut tab_rects: Vec<(usize, (f32, f32))> = Vec::with_capacity(8);
    for (tid, g, default_name) in nt_pages().into_iter().filter_map(|n| TABS.iter().find(|t| t.0 == n).copied()) {
        let on = !on_set && tab == tid;
        let label = nt_page_label(tid, default_name);
        let badge = match tid {
            NTT_SHELF if shelf_n > 99 => "99+".to_string(),
            NTT_SHELF if shelf_n > 0 => shelf_n.to_string(),
            _ => String::new(),
        };
        let mut tw = sf(34.0);
        if on {
            tw += measure_text(&label, TF_SS.borrow().as_ref()) + sf(8.0);
        }
        if !badge.is_empty() {
            tw += measure_text(&badge, TF_XS.borrow().as_ref()) + sf(8.0);
        }
        if on {
            fill_rr(x, t0, x + tw, t1, rad, p.accent_soft, 1.0);
        } else if on_edit {
            bt_card(x, t0, x + tw, t1, rad, &rgba(0, 0, 0, 0.0), &p.accent_line, 1.0);
        }
        nt_hover(x, t0, x + tw, t1, rad, NI_TAB + tid);
        if let Some(pidx) = PAGES.iter().position(|(_, id)| *id == tid) {
            tab_rects.push((pidx, (x, x + tw)));
        }
        let c = if on { p.accent_ink } else { p.sub };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x + sf(17.0), cy, sf(9.0), c, 1.0);
        if on {
            text(&label, TF_SS.borrow().as_ref(), x + sf(31.0), t0, x + tw, t1, p.text, 1.0);
        }
        if !badge.is_empty() {
            nt_text_r(&badge, TF_XS.borrow().as_ref(), x + tw - sf(9.0), t0, t1, p.accent_ink);
        } else if tid == NTT_NOTIF && notif_n > 0 && !on {
            let dr = sf(3.0);
            let (dx, dy) = (x + sf(23.0), t0 + sf(6.0));
            fill_rr(dx, dy, dx + dr * 2.0, dy + dr * 2.0, dr, p.accent, 1.0);
        }
        x += tw + sf(4.0);
    }
    *NT_TAB_RECTS.borrow_mut() = tab_rects.clone();
    // Draw live drag drop-indicator on tabs during Edit Mode drag-and-drop
    if on_edit && NT_DRAG_ON.get() && NT_DRAG_KIND.get() == 1 {
        let cx = NT_DRAG_CX.get();
        let drop_x = tab_rects
            .iter()
            .find(|(_, (l, r))| cx < (*l + *r) * 0.5)
            .map(|(_, (l, _))| *l - sf(2.0))
            .or_else(|| tab_rects.last().map(|(_, (_, r))| *r + sf(2.0)))
            .unwrap_or(pad);
        fill_rr(drop_x - sf(1.5), t0 + sf(2.0), drop_x + sf(1.5), t1 - sf(2.0), sf(1.5), p.accent, 1.0);
    }
    // right side: status, time, date, edit pencil, then the gear
    let gs = sf(32.0);
    let gl = w - pad - gs;
    if on_set {
        fill_rr(gl, t0, gl + gs, t1, rad, p.accent_soft, 1.0);
    }
    nt_hover(gl, t0, gl + gs, t1, rad, NI_SET);
    glyph(0xE713, TF_GLYPH_MD.borrow().as_ref(), gl + gs * 0.5, cy, sf(9.0), if on_set { p.accent_ink } else { p.sub }, 1.0);
    let el = gl - sf(4.0) - gs;
    if on_edit {
        fill_rr(el, t0, el + gs, t1, rad, p.accent_soft, 1.0);
    }
    nt_hover(el, t0, el + gs, t1, rad, NI_EDIT);
    glyph(0xE70F, TF_GLYPH_MD.borrow().as_ref(), el + gs * 0.5, cy, sf(9.0), if on_edit { p.accent_ink } else { p.sub }, 1.0);
    let mut rx = el - sf(10.0);
    // the greeting on Home already shows the time and date
    let mut cards = nt_cards();
    if cards.len() == CARDS.len() && w < sf(NT_GREETS) {
        cards.retain(|c| *c != 0); // a narrow screen
    }
    let greets = cards.contains(&0);
    if on_set || tab != NTT_HOME || !greets {
        let ds = DATE_SHORT.borrow().clone();
        let tm = TIME.borrow().clone();
        let dw = measure_text(&ds, TF_S.borrow().as_ref());
        let tw = measure_text(&tm, TF_BS.borrow().as_ref());
        if rx - dw - tw - sf(18.0) > x {
            nt_text_r(&ds, TF_S.borrow().as_ref(), rx, t0, t1, p.sub);
            nt_text_r(&tm, TF_BS.borrow().as_ref(), rx - dw - sf(8.0), t0, t1, p.text);
            rx -= dw + tw + sf(24.0);
        }
    }
    if rx - sf(110.0) > x {
        // narrow screen: the status cluster is skipped
        nt_status(rx, cy, TF_XS.borrow().as_ref(), p.panel, true);
    }
    let b0 = t1 + sf(10.0);
    let note = nt_note_visible();
    let studio_total = if on_edit { sf(NT_EDIT_GAP + NT_EDIT_STUDIO_H) } else { 0.0 };
    let live_h = (h - studio_total).max(b0 + sf(80.0));
    let b1 = if on_edit {
        live_h - pad
    } else if note {
        h - pad - sf(34.0) - sf(10.0)
    } else {
        h - pad
    };
    if on_set {
        nt_settings_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_HOME {
        // While music has a card, a download or another activity takes the place of the idle timer.
        let act = nt_has_media() && pm_state(&pm()) == 0 && super::island_host::primary_activity().is_some();
        let cols = nt_columns(&cards, w, pad, gap);
        for (card, (l, r)) in cards.iter().zip(&cols) {
            match card {
                0 => nt_home_clock(*l, b0, *r, b1),
                1 => nt_home_media(*l, b0, *r, b1),
                2 => {
                    if act {
                        nt_card(*l, b0, *r, b1);
                    }
                    if !act || !nt_home_activity(*l, b0, *r, b1) {
                        nt_home_timer(*l, b0, *r, b1);
                    }
                }
                _ => nt_home_sys(*l, b0, *r, b1),
            }
            if on_edit {
                bt_card(*l, b0, *r, b1, sf(16.0), &rgba(0, 0, 0, 0.0), &p.accent_line, 1.5);
                // 6-dot drag handle top-left inside editable card (matching contoh edit notch.jpeg)
                for rd in 0..3 {
                    for cd in 0..2 {
                        let dx = *l + sf(9.0) + cd as f32 * sf(3.5);
                        let dy = b0 + sf(9.0) + rd as f32 * sf(3.5);
                        fill_rr(dx, dy, dx + sf(1.8), dy + sf(1.8), sf(0.9), p.sub, 0.85);
                    }
                }
                if cards.len() > 1 {
                    // Crisp top-right circular dark × badge strictly inside card padding
                    let xsz = sf(20.0);
                    let xr = *r - sf(8.0);
                    let xl = xr - xsz;
                    let xt = b0 + sf(8.0);
                    let xb = xt + xsz;
                    bt_card(xl, xt, xr, xb, xsz * 0.5, &p.panel, &p.line, 1.0);
                    nt_hover(xl, xt, xr, xb, xsz * 0.5, NI_EDIT_HIDE_CARD + *card as i32);
                    wf_text_c("\u{00D7}", TF_XS.borrow().as_ref(), (xl + xr) * 0.5, xt, xb, &p.text);
                }
            }
        }
        // Draw live drag drop-indicator between cards during Edit Mode drag-and-drop
        if on_edit && NT_DRAG_ON.get() && NT_DRAG_KIND.get() == 2 {
            let cx = NT_DRAG_CX.get();
            let drop_x = cols
                .iter()
                .find(|(l, r)| cx < (*l + *r) * 0.5)
                .map(|(l, _)| *l - gap * 0.5)
                .or_else(|| cols.last().map(|(_, r)| *r + sf(3.0)))
                .unwrap_or(pad);
            fill_rr(drop_x - sf(2.0), b0 + sf(6.0), drop_x + sf(2.0), b1 - sf(6.0), sf(2.0), p.accent, 1.0);
        }
        *NT_COLS.borrow_mut() = cards.into_iter().zip(cols).collect();
    } else if tab == NTT_CUSTOM {
        nt_custom_tab(w, pad, gap, b0, b1);
    } else if tab == NTT_DOWN {
        nt_down_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_SHELF {
        nt_shelf_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_TIMER {
        nt_timer_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_NOTIF {
        nt_notif_tab(pad, b0, w - pad, b1);
    } else if tab == NTT_CAL {
        nt_cal_tab(pad, b0, w - pad, b1);
    } else {
        nt_notes_tab(pad, b0, w - pad, b1);
    }
    if on_edit {
        let studio_t = (live_h + sf(NT_EDIT_GAP)).min(h - sf(140.0));
        nt_draw_edit_bar(0.0, studio_t, w, h);
    } else if note {
        nt_note_row(pad, h - pad - sf(34.0), w - pad, h - pad);
    }
}

/// The cards on the main page and where they stand, for the right mouse button.
static NT_COLS: SyncCell<RefCell<Vec<(usize, (f32, f32))>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Right mouse button on a page or a card: move it, or put it away. true = there was one.
fn nt_arrange_menu(hit: i32, x: i32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenu, MF_GRAYED, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON};
    if NT_STATE.get() != NT_OPEN || NT_SET.get() {
        return false;
    }
    let page = (NI_TAB..NI_TAB + 8).contains(&hit).then(|| PAGES.iter().position(|p| p.1 == hit - NI_TAB)).flatten();
    let lx = nt_local(x as f32);
    let card = || (NT_TAB.get() == NTT_HOME).then(|| NT_COLS.borrow().iter().find(|(_, (l, r))| lx >= *l && lx < *r).map(|c| c.0)).flatten();
    let (is_page, what) = match page {
        Some(p) => (true, p),
        None => match card() {
            Some(c) => (false, c),
            None => return false,
        },
    };
    let mut v = if is_page { super::state::NOTCH_PAGES.borrow().clone() } else { nt_cards() };
    let Some(at) = v.iter().position(|i| *i == what) else { return false };
    let mut pt = POINT::default();
    // SAFETY: a menu of our own that is taken away again; the notch stays the window in front.
    let cmd = unsafe {
        let _ = GetCursorPos(&mut pt);
        let Ok(m) = CreatePopupMenu() else { return false };
        crate::app_frame::menu_theme(!LIGHT.get());
        let add = |id: usize, t: &str, can: bool| {
            let w = crate::wide::to_wide_z(&crate::lang::tr(t));
            let _ = AppendMenuW(m, if can { MF_STRING } else { MF_STRING | MF_GRAYED }, id, windows::core::PCWSTR(w.as_ptr()));
        };
        add(1, "Move to the left", at > 0);
        add(2, "Move to the right", at + 1 < v.len());
        add(3, if is_page { "Hide this page" } else { "Hide this card" }, v.len() > 1);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
        add(5, "Edit Notch", true);
        add(4, "Choose what is shown", true);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), NT_WND.get(), None).0;
        let _ = DestroyMenu(m);
        cmd
    };
    let (order, first) = if is_page { ("notchpages", "npage_") } else { ("notchcards", "ncard_") };
    let name = |i: usize| if is_page { PAGES[i].0 } else { CARDS[i].0 };
    match cmd {
        1 | 2 => {
            v.swap(at, if cmd == 1 { at - 1 } else { at + 1 });
            let all: Vec<&str> = v.iter().map(|i| name(*i)).collect();
            let _ = ini_write("shell", order, &all.join(","));
        }
        3 => {
            let _ = ini_write("shell", &format!("{first}{}", name(what)), "0");
        }
        4 => {
            nt_close(false);
            super::core_c3b::open_aether_settings(Some("--page=notch"));
            return true;
        }
        5 => {
            NT_SET.set(false);
            NT_EDIT.set(true);
            nt_refit();
            nt_inval();
            return true;
        }
        _ => return true,
    }
    pages_load();
    let pages = nt_pages();
    if cmd == 3 && is_page && NT_TAB.get() == PAGES[what].1 {
        NT_TAB.set(pages[0]);
    }
    nt_refit();
    nt_inval();
    true
}

// Card content per state; NT_IDLE is not drawn (hidden).
fn nt_content(st: i32, w: f32, h: f32) {
    match st {
        NT_PEEK => nt_draw_peek(w, h),
        NT_HUD => nt_draw_hud(w, h),
        NT_OPEN => nt_draw_open(w, h),
        _ => {} // NT_IDLE: hidden, no content
    }
}

/// The shape of a notch that is part of the upper edge of the screen.
fn nt_hanging(rt: &ID2D1DCRenderTarget, w: f32, h: f32, rad: f32, ear: f32, fill: D2D1_COLOR_F, line: D2D1_COLOR_F) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_OPEN, D2D_SIZE_F};
    use windows::Win32::Graphics::Direct2D::{D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE};
    let rad = aether_core::corners::round(w, h, rad, sf(1.0));
    let v = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let arc = |x: f32, y: f32, r: f32, cw: bool| D2D1_ARC_SEGMENT {
        point: v(x, y),
        size: D2D_SIZE_F { width: r, height: r },
        rotationAngle: 0.0,
        sweepDirection: if cw { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    // SAFETY: objects of the target that is being drawn to; each lives until the end of the function.
    unsafe {
        let Ok(f) = rt.GetFactory() else { return };
        let Ok(path) = f.CreatePathGeometry() else { return };
        let Ok(sink) = path.Open() else { return };
        sink.BeginFigure(v(-ear, 0.0), D2D1_FIGURE_BEGIN_FILLED);
        if ear > 0.0 {
            sink.AddArc(&arc(0.0, ear, ear, true));
        }
        sink.AddLine(v(0.0, h - rad));
        if rad > 0.0 {
            sink.AddArc(&arc(rad, h, rad, false));
        }
        sink.AddLine(v(w - rad, h));
        if rad > 0.0 {
            sink.AddArc(&arc(w, h - rad, rad, false));
        }
        sink.AddLine(v(w, ear));
        if ear > 0.0 {
            sink.AddArc(&arc(w + ear, 0.0, ear, true));
        }
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        if sink.Close().is_err() {
            return;
        }
        if let Some(br) = BR.borrow().as_ref() {
            set_color(fill, 1.0);
            rt.FillGeometry(&path, br, None);
            set_color(line, 1.0);
            rt.DrawGeometry(&path, br, 1.0, None::<&ID2D1StrokeStyle>);
        }
    }
}

/// While the notch is drawn, the palette has the notch's own accent color, if one was chosen.
struct NotchAccent(Option<Palette>);

impl NotchAccent {
    fn begin() -> NotchAccent {
        let c = super::state::NOTCH_ACCENT.get();
        if c == u32::MAX {
            return NotchAccent(None);
        }
        let mut p = PALETTE.borrow_mut();
        let was = *p;
        accents_into(&mut p, rgba((c >> 16 & 0xFF) as i32, (c >> 8 & 0xFF) as i32, (c & 0xFF) as i32, 1.0), LIGHT.get());
        NotchAccent(Some(was))
    }
}

impl Drop for NotchAccent {
    fn drop(&mut self) {
        if let Some(was) = self.0 {
            *PALETTE.borrow_mut() = was;
        }
    }
}

// Draw the whole island: shadow, surface, then content (or a crossfade while animating).
fn notch_render() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    // SAFETY: h is not null; RemovePropW only removes a property marker owned by this window.
    let _ = unsafe { RemovePropW(h, w!("w12p")) };
    if !NT_SHOWN.get() {
        return;
    }
    if NT_STATE.get() == NT_IDLE && !nt_always() && NT_T.get() >= 1.0 {
        return; // hidden: clock/theme changes need no drawing
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else {
        return;
    };
    let _own = NotchAccent::begin();
    let p = *PALETTE.borrow();
    let g = nt_cur();
    // A notch that hangs from the edge of the screen: round only at the bottom, with a small curve where it begins.
    let hangs = super::state::NOTCH_SHAPE.get() != 0;
    let ear = if super::state::NOTCH_SHAPE.get() == 1 { sf(9.0).min(g.h * 0.5) } else { 0.0 };
    let m = (sf(NT_SHADOW) * g.e).max(ear); // shadow room, only while open
    let mon = super::monitors::target_monitor().monitor;
    let sw = (mon.right - mon.left).max(640);
    let align_margin = sf(16.0);
    let shape_x = match super::state::NOTCH_ALIGN.get() {
        1 => mon.left as f32 + align_margin,
        2 => (mon.right as f32 - g.w - align_margin).max(mon.left as f32 + align_margin),
        _ => mon.left as f32 + (sw as f32 - g.w) * 0.5,
    };
    let split = MODE.get() == super::state::MODE_SPLIT;
    let top_off = s(super::state::NOTCH_TOP_OFFSET.get().clamp(0, 24) as f32) as f32;
    // Below a taskbar at the top; the notch of "Top bar and dock" lies in that bar, as on a laptop.
    let shape_y = match (hangs, split) {
        (true, true) => mon.top as f32,
        (true, false) => (mon.top + super::core_c2::reserved().0) as f32,
        _ => (mon.top + super::core_c2::reserved().0) as f32 + top_off,
    };
    let x0 = (shape_x - m).floor() as i32;
    let y0 = (shape_y - m).floor() as i32;
    let sx = shape_x - x0 as f32;
    let sy = shape_y - y0 as f32;
    let ww = (sx + g.w + m).ceil() as i32 + 1;
    let wh = (sy + g.h + m).ceil() as i32 + 1;
    let wr = RECT { left: x0, top: y0, right: x0 + ww, bottom: y0 + wh };
    ensure_mem(ww, wh);
    let br = RECT { left: 0, top: 0, right: ww, bottom: wh };
    // SAFETY: MEMDC was created by ensure_mem; br lives for the BindDC call.
    let bind = unsafe { rt.BindDC(MEMDC.get(), &br) };
    if bind.is_err() {
        create_target();
        *NT_ROUND.borrow_mut() = None;
        let _ = w12_invalidate(h, None, false);
        return;
    }
    NT_N_HIT.set(0);
    NT_NO_HIT.set(false);
    NT_OX.set(sx);
    NT_OY.set(sy);
    let o = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: sx, M32: sy };
    let ident = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 };
    // SAFETY: rt is valid and bound to MEMDC; BeginDraw and EndDraw are paired below.
    unsafe {
        rt.BeginDraw();
        rt.Clear(Some(&rgba(0, 0, 0, 0.0)));
        rt.SetTransform(&o);
    }
    mica_begin(h, &wr);
    let shadow_k = (super::state::NOTCH_SHADOW.get().clamp(0, 100) as f32) / 100.0;
    let k = nt_k();
    let on_edit_open = NT_STATE.get() == NT_OPEN && NT_EDIT.get();
    // Draw live Notch shell ONLY for the upper live_h portion when Notch Edit Studio floats below it!
    let shell_h = if on_edit_open {
        (g.h - sf(NT_EDIT_GAP + NT_EDIT_STUDIO_H) * k).max(sf(160.0) * k)
    } else {
        g.h
    };
    if g.e > 0.01 && shadow_k > 0.01 {
        // Outer-only shadow matching the exact active shape so Notch / Rectangle / Dynamic NEVER show
        // a dark rounded Island capsule bleeding through behind a semi-transparent surface!
        let n: i32 = if NT_T.get() < 1.0 { 3 } else { 6 };
        if hangs {
            let hang_rad = if super::state::NOTCH_SHAPE.get() == 2 {
                sf(super::state::NOTCH_CORNERS.get() as f32)
            } else {
                g.rad.min(shell_h * 0.5)
            };
            let transparent = rgba(0, 0, 0, 0.0);
            for i in 1..=n {
                let sw = sf((i * 12 / n) as f32).max(1.5);
                let mut sc = p.shadow;
                sc.a *= (0.34 * shadow_k / n as f32 * g.e).clamp(0.0, 0.25);
                // Stroke-only outer halo along the exact hanging notch/rectangle contour (zero inner bleed).
                nt_hanging(&rt, g.w, shell_h + sf(1.0), hang_rad, ear, transparent, sc);
                let _ = sw;
            }
        } else {
            for i in 1..=n {
                let e = sf((i * 12 / n) as f32);
                let a = (0.38 * shadow_k / n as f32 * g.e).clamp(0.0, 0.28);
                stroke_rr(-e * 0.5, -e * 0.3 + sf(2.5), g.w + e * 0.5, shell_h + e * 0.6 + sf(2.5), g.rad + e * 0.5, p.shadow, a, e.max(1.5));
            }
        }
    }
    let style = super::state::NOTCH_STYLE.get();
    let op_f = (super::state::NOTCH_OPACITY.get() as f32 / 100.0).clamp(0.20, 1.0);
    let mut bg_col = match style {
        1 => {
            let mut c = mix_c(p.veil, p.panel, g.e);
            c.a = (op_f * 0.68).clamp(0.18, 0.85);
            c
        }
        2 => {
            let mut c = mix_c(p.veil, p.panel, g.e);
            c.a = 1.0;
            c
        }
        3 => {
            let mut c = mix_c(p.panel, p.accent, 0.30);
            c.a = op_f;
            c
        }
        4 => {
            let hex = super::state::NOTCH_COLOR.get();
            rgba(((hex >> 16) & 0xFF) as i32, ((hex >> 8) & 0xFF) as i32, (hex & 0xFF) as i32, op_f)
        }
        _ => {
            let mut c = mix_c(p.veil, p.panel, g.e);
            if op_f < 0.99 {
                c.a = (c.a * op_f / 0.84).clamp(0.25, 1.0);
            }
            c
        }
    };
    let border_col = match super::state::NOTCH_BORDER.get() {
        0 => rgba(0, 0, 0, 0.0),
        2 => p.accent_line,
        _ => p.line,
    };
    if hangs {
        nt_hanging(&rt, g.w, shell_h, if super::state::NOTCH_SHAPE.get() == 2 { sf(super::state::NOTCH_CORNERS.get() as f32) } else { g.rad.min(shell_h * 0.5) }, ear, bg_col, border_col);
    } else if style == 1 || style == 2 || style == 4 || super::wallapps::wallapps_live_here() {
        // Skip static wallpaper Mica so transparent/solid/custom/live-wallpaper notch looks crisp and true.
        fill_rr(0.0, 0.0, g.w, shell_h, g.rad, bg_col, 1.0);
        let rr = if g.rad > 0.5 { g.rad - 0.5 } else { 0.0 };
        bt_card(0.0, 0.0, g.w, shell_h, rr, &rgba(0, 0, 0, 0.0), &border_col, 1.0);
    } else {
        bg_col.a = bg_col.a.clamp(0.25, 1.0);
        surface(0.0, 0.0, g.w, shell_h, g.rad, bg_col);
        if super::state::NOTCH_BORDER.get() == 2 {
            let rr = if g.rad > 0.5 { g.rad - 0.5 } else { 0.0 };
            bt_card(0.0, 0.0, g.w, shell_h, rr, &rgba(0, 0, 0, 0.0), &border_col, 1.0);
        }
    }
    nt_hit(0.0, 0.0, g.w / k, g.h / k, NI_BODY);
    if NT_T.get() >= 1.0 {
        // SAFETY: the same target; set back right after.
        unsafe { rt.SetTransform(&Matrix3x2 { M11: k, M22: k, ..o }) };
        nt_content(NT_STATE.get(), g.w / k, g.h / k);
        unsafe { rt.SetTransform(&o) };
    } else {
        // Animation: old content fades out in the first 35%, new content appears after; both are clipped to the island shape.
        NT_NO_HIT.set(true);
        // Since Windows 8 PushLayer may be called without a layer object: D2D reuses its memory between frames. If rejected
        // (EndDraw fails), NT_LAYER_AUTO is turned off and a layer is created per frame as before.
        let ly: Option<ID2D1Layer> = if NT_LAYER_AUTO.get() {
            None
        } else {
            let made = unsafe { rt.CreateLayer(None) };
            made.ok()
        };
        let use_layer = NT_LAYER_AUTO.get() || ly.is_some();
        let t = NT_T.get();
        for pass in 0..2 {
            let old = pass == 0;
            if old && NT_PREV.get() == NT_STATE.get() {
                continue;
            }
            let st = if old { NT_PREV.get() } else { NT_STATE.get() };
            let mut op = if old {
                1.0 - t / 0.35
            } else if NT_PREV.get() == NT_STATE.get() {
                1.0
            } else {
                (t - 0.35) / 0.65
            };
            if op <= 0.01 {
                continue;
            }
            if op > 1.0 {
                op = 1.0;
            }
            let sz = if old { nt_target(st) } else { NT_TO.get() };
            if use_layer {
                let lp = D2D1_LAYER_PARAMETERS {
                    contentBounds: rf(0.0, 0.0, g.w, g.h),
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: ident,
                    opacity: op,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                // SAFETY: lp lives for the call; ly None means D2D uses an internal layer.
                unsafe { rt.PushLayer(&lp, ly.as_ref()) };
            }
            let rise = if old { 0.0 } else { -sf(8.0) * (1.0 - op) * (1.0 - op) };
            let oc = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: sx + (g.w - sz.w) * 0.5, M32: sy + rise };
            unsafe { rt.SetTransform(&oc) };
            nt_content(st, sz.w / k, sz.h / k);
            unsafe { rt.SetTransform(&o) };
            if use_layer {
                unsafe { rt.PopLayer() };
            }
        }
        NT_NO_HIT.set(false);
    }
    unsafe { rt.SetTransform(&ident) };
    let hr = unsafe { rt.EndDraw(None, None) };
    if let Err(e) = &hr {
        if e.code() == D2DERR_RECREATE_TARGET {
            create_target();
            *NT_ROUND.borrow_mut() = None;
            let _ = w12_invalidate(h, None, false);
            return;
        }
        if NT_T.get() < 1.0 && NT_LAYER_AUTO.get() {
            NT_LAYER_AUTO.set(false);
            let _ = w12_invalidate(h, None, false);
            return;
        }
    }
    let a = g.a.clamp(0.0, 1.0);
    layer_present(h, &wr, (255.0 * a + 0.5) as u8);
}

/// Pointer position relative to the top center of the notch monitor (`(x, y)`).
/// Never subtracts top bar height so touching the top screen edge still triggers with a top bar
/// or `"Top bar and dock"` active, and absorbs 1–2 px of DPI / touchpad bounce at row 0 without
/// reaching into maximized window title bars or negative coordinates on a monitor above.
pub fn edge_rel(px: i32, py: i32, mon_l: i32, mon_t: i32, mon_r: i32, dpi: i32) -> (i32, i32) {
    let x = px - (mon_l + (mon_r - mon_l) / 2);
    let raw_y = py - mon_t;
    let slop = if dpi >= 168 { 2 } else { 1 };
    let y = if raw_y >= 0 && raw_y <= slop { 0 } else { raw_y };
    (x, y)
}

// Pointer relative to the top center of the notch monitor.
fn nt_edge_pos(pt: POINT) -> (i32, i32) {
    let mon = super::monitors::target_monitor().monitor;
    edge_rel(pt.x, pt.y, mon.left, mon.top, mon.right, DPI.get())
}

// Cursor polling schedule (timer id 5), only when the period changes.
fn nt_poll_arm(ms: u32) {
    let h = NT_WND.get();
    if h.0.is_null() || !unsafe { IsWindow(Some(h)) }.as_bool() {
        NT_POLL_MS.set(0);
        return;
    }
    if ms == NT_POLL_MS.get() {
        return;
    }
    NT_POLL_MS.set(ms);
    // SAFETY: h is a live window; timer id 5 belongs to the notch window.
    unsafe {
        if ms != 0 {
            SetTimer(Some(h), 5, ms, None);
        } else {
            let _ = KillTimer(Some(h), 5);
        }
    }
}

// Peek trigger: the pointer rests on the top edge near center for the time set in Settings (EdgeHold).
fn nt_poll() {
    let h = NT_WND.get();
    if h.0.is_null() || !unsafe { IsWindow(Some(h)) }.as_bool() {
        NT_EDGE.set(EdgeHold::default());
        notch_ensure();
        return;
    }
    let mut pt = POINT::default();
    // SAFETY: GetCursorPos only writes to pt, which lives for the call.
    let got = unsafe { GetCursorPos(&mut pt) }.is_ok();
    if !NT_SHOWN.get() || !got {
        NT_EDGE.set(EdgeHold::default());
        return;
    }
    // Caps Lock: GetKeyState toggle bit. The message appears only when the state changes, not on the first read.
    // SAFETY: GetKeyState only reads the key toggle state.
    let caps = (unsafe { GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CAPITAL.0 as i32) } & 1) as i32;
    let caps_prev = NT_CAPS.get();
    NT_CAPS.set(caps);
    if caps_prev >= 0 && caps_prev != caps {
        super::hotkeys::hk_toast(if caps == 1 { "Caps Lock on" } else { "Caps Lock off" }, 0xE765);
    }
    let mon = super::monitors::target_monitor().monitor;
    let near_top = pt.x >= mon.left && pt.x < mon.right && pt.y >= mon.top && pt.y < mon.top + s(120.0);
    // Fast cadence near the top edge of the target monitor so quick touches never feel missed.
    nt_poll_arm(if near_top { 50 } else { 160 });
    let st = NT_STATE.get();
    let can_edge = st == NT_IDLE || (st == NT_PEEK && nt_compact());
    if !can_edge {
        NT_EDGE.set(EdgeHold::default());
        return;
    }
    // SAFETY: GetAsyncKeyState only reads key state.
    let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) | GetAsyncKeyState(VK_RBUTTON.0 as i32) };
    let (x, y) = nt_edge_pos(pt);
    let p = EdgeSample {
        now: nt_tick64(),
        x,
        y,
        half: s(150.0),
        drift: s(32.0),
        down: ((down as u16) & 0x8000) != 0,
        hold: super::state::NOTCH_HOLD.get(),
    };
    let mut drop = NT_DROP_HOLD.get();
    let want_drop = drop.step(p) && !nt_is_window_movesize();
    NT_DROP_HOLD.set(drop);
    if want_drop {
        NT_EDGE.set(EdgeHold::default());
        NT_DROP_PEEK.set(true);
        NT_HOVER_PEEK.set(false);
        nt_go(NT_PEEK);
        // SAFETY: h is the notch window already created (NT_SHOWN is true).
        unsafe { SetTimer(Some(h), 2, 1800, None) };
        return;
    }
    let mut edge = NT_EDGE.get();
    let open = edge.step(p);
    NT_EDGE.set(edge);
    if !open {
        return;
    }
    NT_HOVER_PEEK.set(true);
    nt_go(NT_PEEK);
    // leaves soon after the pointer does; timer 2 keeps extending while the pointer is on the notch
    // SAFETY: h is the notch window already created (NT_SHOWN is true).
    unsafe { SetTimer(Some(h), 2, 900, None) };
}

// Refresh the whole notch client (equivalent of InvalidateRect(g_nt, nullptr, FALSE)).
fn nt_inval() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    // h is not null; w12_invalidate posts WM_W12_RENDER for layered windows (notch_render).
    let _ = w12_invalidate(h, None, false);
}

// Click on a notch element: open, media, tab, timer, notes, network/battery, and more.
fn nt_act(id: i32) {
    if nt_down_act(id) {
        return;
    }
    let st = NT_STATE.get();
    focus_typed_done(); // a click elsewhere takes over what was typed
    if id == NI_ACT_OPEN {
        if let Some(act) = super::island_host::primary_activity() {
            if let Some(dl) = act.deep_link {
                if crate::shell_ipc::is_safe_action_uri(&dl) {
                    nt_close(false);
                    if let Some(alias) = dl.strip_prefix("app:") {
                        let exe_name = match alias {
                            "files" => "aetherfiles.exe",
                            "settings" => "aethersettings.exe",
                            "taskmgr" => "aethertaskmgr.exe",
                            "photos" => "aetherphotos.exe",
                            "media" => "aethermedia.exe",
                            "notepad" => "aethernotepad.exe",
                            "calc" => "aethercalc.exe",
                            "clock" => "aetherclock.exe",
                            "search" => "aethersearch.exe",
                            "cleanup" => "aethercleanup.exe",
                            _ => "",
                        };
                        if !exe_name.is_empty() {
                            let p = crate::log::exe_dir().join(exe_name);
                            if p.is_file() {
                                shell_open(&p.to_string_lossy());
                            }
                        }
                    } else {
                        shell_open(&dl);
                    }
                }
            }
        }
        return;
    }
    if id == NI_ACT_DISMISS {
        if let Some(act) = super::island_host::primary_activity() {
            super::island_host::dismiss_activity(&act.id);
        }
        nt_inval();
        return;
    }
    if (NI_ACT_BTN..NI_ACT_BTN + 3).contains(&id) {
        let idx = (id - NI_ACT_BTN) as usize;
        if let Some(act) = super::island_host::primary_activity() {
            if let Some(a) = act.actions.get(idx) {
                let _ = super::island_host::trigger_action(&act.id, &a.id);
            }
        }
        nt_inval();
        return;
    }
    if id == NI_NOTIF {
        let cur = NT_NOTIF_CUR.borrow().clone();
        NT_NOTIF_Q.borrow_mut().clear();
        if let Some(n) = cur {
            nt_open_notif_source(&n.app, &n.aumid, &n.source);
        }
        return;
    }
    if id == NI_NOTIF_HUD_X {
        *NT_NOTIF_CUR.borrow_mut() = None;
        if !nt_notif_next() {
            nt_close(false);
        }
        return;
    }
    if id == NI_NOTIF_CLEAR {
        super::notif_worker::clear_notifications();
        let was_exp = NT_NOTIF_EXPANDED.get() != 0;
        NT_NOTIF_EXPANDED.set(0);
        NT_NOTIF_SCROLL.set(0.0);
        if was_exp && NT_STATE.get() == NT_OPEN {
            nt_go(NT_OPEN);
        } else {
            nt_inval();
        }
        return;
    }
    if id == NI_NOTIF_CENTER {
        nt_close(false);
        let work = super::monitors::target_monitor().work;
        super::panel::panel_toggle(PN_CAL, work.right - s(170.0), work.bottom);
        return;
    }
    if (NI_NOTIF_ROW..NI_NOTIF_ROW + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_ROW) as usize;
        let nid = NT_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 {
            let now = nt_tick64();
            let dbl_ms = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }.max(350) as u64;
            let (prev_id, prev_t) = NT_NOTIF_LAST_CLICK.get();
            NT_NOTIF_LAST_CLICK.set((nid, now));
            if prev_id == nid && now.saturating_sub(prev_t) <= dbl_ms {
                NT_NOTIF_LAST_CLICK.set((0, 0));
                if let Some(n) = super::notif_worker::recent_notifications().into_iter().find(|r| r.id == nid) {
                    nt_open_notif_source(&n.app, &n.aumid, &n.source);
                    return;
                }
            } else {
                let next = if NT_NOTIF_EXPANDED.get() == nid { 0 } else { nid };
                NT_NOTIF_EXPANDED.set(next);
                if NT_STATE.get() == NT_OPEN {
                    nt_go(NT_OPEN);
                } else {
                    nt_inval();
                }
            }
        }
        return;
    }
    if (NI_NOTIF_SRC..NI_NOTIF_SRC + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_SRC) as usize;
        let nid = NT_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if let Some(n) = super::notif_worker::recent_notifications().into_iter().find(|r| r.id == nid) {
            nt_open_notif_source(&n.app, &n.aumid, &n.source);
        }
        return;
    }
    if (NI_NOTIF_OPEN..NI_NOTIF_OPEN + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_OPEN) as usize;
        let nid = NT_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if let Some(n) = super::notif_worker::recent_notifications().into_iter().find(|r| r.id == nid) {
            nt_open_notif_source(&n.app, &n.aumid, &n.source);
        }
        return;
    }
    if (NI_NOTIF_COPY..NI_NOTIF_COPY + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_COPY) as usize;
        let nid = NT_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 && super::notif_worker::copy_notification_text(nid) {
            NT_NOTIF_COPIED.set((nid, nt_tick64()));
            nt_inval();
        }
        return;
    }
    if (NI_NOTIF_DISMISS..NI_NOTIF_DISMISS + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_DISMISS) as usize;
        let nid = NT_NOTIF_VIS.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 {
            super::notif_worker::dismiss_notification(nid);
            if NT_NOTIF_EXPANDED.get() == nid {
                NT_NOTIF_EXPANDED.set(0);
                if NT_STATE.get() == NT_OPEN {
                    nt_go(NT_OPEN);
                    return;
                }
            }
        }
        nt_inval();
        return;
    }
    if id == NI_BODY || (id == NI_MEDIA && st != NT_OPEN) {
        if st != NT_OPEN {
            let target_tab = if st == NT_HUD && NT_HUD_KIND.get() == HUD_MSG {
                if NT_MSG_GLYPH.get() == 0xE787 { NTT_CAL } else { NTT_TIMER }
            } else {
                super::state::NOTCH_PAGES.borrow().first().map_or(NTT_HOME, |i| PAGES[*i].1)
            };
            nt_open(target_tab);
        }
        return;
    }
    if id == NI_MEDIA {
        nt_close(false);
        focus_media_source();
        return;
    }
    if (NI_PREV..=NI_NEXT).contains(&id) {
        media_cmd(id - NI_PREV, "notch");
        return;
    }
    if id == NI_SEEK {
        // the fraction is computed from the click position against the last drawn bar line (drawing space: NT_OX)
        let (bl, br, _) = NT_TL_BAR.get();
        if br > bl {
            media_seek((nt_local(NT_CLICK_X.get()) - bl) / (br - bl));
        }
        nt_inval();
        return;
    }
    if id == NI_SYS_MEDIA {
        // "Media" chip on the System card: turns the media island on or off, saved to the ini
        let on = !NOTCH_LIVE.get();
        NOTCH_LIVE.set(on);
        let _ = ini_write("shell", "notchlive", if on { "1" } else { "0" });
        nt_live_sync();
        nt_inval();
        return;
    }
    if id == NI_SYS_LYR {
        // "Lyrics" chip: saved to [shell] notchlyrics; when enabled, lyrics for the active song are requested
        let on = !NOTCH_LYRICS.get();
        NOTCH_LYRICS.set(on);
        let _ = ini_write("shell", "notchlyrics", if on { "1" } else { "0" });
        if on {
            nt_lyr_want();
        }
        nt_inval();
        return;
    }
    if id == NI_SYS_MEDTEMP {
        // "Keep"/"Temporary" chip: saved to [shell] notchmedtemp
        let on = !NOTCH_MEDIA_TEMP.get();
        NOTCH_MEDIA_TEMP.set(on);
        let _ = ini_write("shell", "notchmedtemp", if on { "1" } else { "0" });
        nt_live_sync();
        nt_inval();
        return;
    }
    if id == NI_SYS_ALWAYS {
        // "Auto-hide"/"Always show" chip: saved to [shell] notchalways
        let on = !NOTCH_ALWAYS.get();
        NOTCH_ALWAYS.set(on);
        let _ = ini_write("shell", "notchalways", if on { "1" } else { "0" });
        nt_idle_apply();
        nt_inval();
        return;
    }
    if id == NI_SET {
        NT_SET.set(!NT_SET.get());
        if NT_SET.get() {
            NT_EDIT.set(false);
        }
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT || id == NI_EDIT_DONE {
        let on = if id == NI_EDIT_DONE { false } else { !NT_EDIT.get() };
        NT_EDIT.set(on);
        if on {
            NT_SET.set(false);
        } else {
            NT_RENAME_IDX.set(-1);
            NT_DRAG_KIND.set(0);
            NT_DRAG_ON.set(false);
        }
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT_RESET {
        for (k, v) in [
            ("notchsize", "90"),
            ("notchwidth", "100"),
            ("notchheight", "100"),
            ("notchgap", "10"),
            ("notchpad", "12"),
            ("notchalign", "0"),
            ("notchmain", "home"),
            ("notchpages", "home,downloads,shelf,timer,notes,notifications,calendar"),
            ("notchcards", "clock,media,timer,system"),
            ("notchcustom_cards", "clock,system"),
            ("notchpage_names", ""),
            ("npage_home", "1"),
            ("npage_downloads", "1"),
            ("npage_shelf", "1"),
            ("npage_timer", "1"),
            ("npage_notes", "1"),
            ("npage_notifications", "1"),
            ("npage_calendar", "1"),
            ("npage_custom", "0"),
            ("ncard_clock", "1"),
            ("ncard_media", "1"),
            ("ncard_timer", "1"),
            ("ncard_system", "1"),
        ] {
            let _ = ini_write("shell", k, v);
        }
        super::state::NOTCH_SIZE.set(90);
        super::state::NOTCH_WIDTH.set(100);
        super::state::NOTCH_HEIGHT.set(100);
        super::state::NOTCH_GAP.set(10);
        super::state::NOTCH_PAD.set(12);
        super::state::NOTCH_ALIGN.set(0);
        *super::state::NOTCH_MAIN_PAGE.borrow_mut() = "home".into();
        super::state::NOTCH_PAGE_NAMES.borrow_mut().clear();
        pages_load();
        NT_TAB.set(NTT_HOME);
        NT_RENAME_IDX.set(-1);
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT_SZ_DN || id == NI_EDIT_SZ_UP {
        let v = (super::state::NOTCH_SIZE.get() + if id == NI_EDIT_SZ_UP { 5 } else { -5 }).clamp(70, 120);
        super::state::NOTCH_SIZE.set(v);
        let _ = ini_write("shell", "notchsize", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT_W_DN || id == NI_EDIT_W_UP {
        let v = (super::state::NOTCH_WIDTH.get() + if id == NI_EDIT_W_UP { 5 } else { -5 }).clamp(75, 125);
        super::state::NOTCH_WIDTH.set(v);
        let _ = ini_write("shell", "notchwidth", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT_H_DN || id == NI_EDIT_H_UP {
        let v = (super::state::NOTCH_HEIGHT.get() + if id == NI_EDIT_H_UP { 5 } else { -5 }).clamp(80, 130);
        super::state::NOTCH_HEIGHT.set(v);
        let _ = ini_write("shell", "notchheight", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if (NI_EDIT_TAB..NI_EDIT_TAB + 4).contains(&id) {
        NT_EDIT_TAB.set(id - NI_EDIT_TAB);
        nt_inval();
        return;
    }
    if id == NI_EDIT_ALL_SET {
        nt_close(false);
        super::core_c3b::open_aether_settings(Some("--page=notch"));
        return;
    }
    if (NI_EDIT_SHAPE..NI_EDIT_SHAPE + 3).contains(&id) {
        let sh = id - NI_EDIT_SHAPE;
        super::state::NOTCH_SHAPE.set(sh);
        let _ = ini_write("shell", "notchshape", &sh.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT_PAD_DN || id == NI_EDIT_PAD_UP {
        let v = (super::state::NOTCH_PAD.get() + if id == NI_EDIT_PAD_UP { 2 } else { -2 }).clamp(8, 24);
        super::state::NOTCH_PAD.set(v);
        let _ = ini_write("shell", "notchpad", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if id == NI_EDIT_RAD_DN || id == NI_EDIT_RAD_UP {
        let v = (super::state::NOTCH_CORNERS.get() + if id == NI_EDIT_RAD_UP { 2 } else { -2 }).clamp(4, 32);
        super::state::NOTCH_CORNERS.set(v);
        let _ = ini_write("shell", "notchcorners", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if (NI_EDIT_BORDER..NI_EDIT_BORDER + 3).contains(&id) {
        let v = id - NI_EDIT_BORDER;
        super::state::NOTCH_BORDER.set(v);
        let _ = ini_write("shell", "notchborder", &v.to_string());
        nt_inval();
        return;
    }
    if (NI_EDIT_RAD_SL..NI_EDIT_RAD_SL + 6).contains(&id) {
        let v = [8, 12, 16, 22, 28, 32][(id - NI_EDIT_RAD_SL) as usize];
        super::state::NOTCH_CORNERS.set(v);
        let _ = ini_write("shell", "notchcorners", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if (NI_EDIT_PAD_SL..NI_EDIT_PAD_SL + 5).contains(&id) {
        let v = [8, 12, 14, 18, 22][(id - NI_EDIT_PAD_SL) as usize];
        super::state::NOTCH_PAD.set(v);
        let _ = ini_write("shell", "notchpad", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if (NI_EDIT_GAP_SL..NI_EDIT_GAP_SL + 5).contains(&id) {
        let v = [6, 9, 12, 16, 20][(id - NI_EDIT_GAP_SL) as usize];
        super::state::NOTCH_GAP.set(v);
        let _ = ini_write("shell", "notchgap", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if (NI_EDIT_SHAD_SL..NI_EDIT_SHAD_SL + 5).contains(&id) {
        let v = [0, 25, 50, 75, 100][(id - NI_EDIT_SHAD_SL) as usize];
        super::state::NOTCH_SHADOW.set(v);
        let _ = ini_write("shell", "notchshadow", &v.to_string());
        nt_inval();
        return;
    }
    if (NI_EDIT_ACC_SL..NI_EDIT_ACC_SL + 7).contains(&id) {
        let idx = (id - NI_EDIT_ACC_SL) as usize;
        if idx == 0 {
            super::state::NOTCH_ACCENT.set(u32::MAX);
            let _ = ini_write("shell", "notchaccent", "");
        } else {
            const ACC_SWATCHES: [u32; 6] = [0x3B82F6, 0x8B5CF6, 0xEC4899, 0x10B981, 0xF59E0B, 0xEF4444];
            let rgb = ACC_SWATCHES[idx - 1];
            super::state::NOTCH_ACCENT.set(rgb);
            let _ = ini_write("shell", "notchaccent", &format!("{rgb:06X}"));
        }
        nt_inval();
        return;
    }
    if (NI_EDIT_SHADOW..NI_EDIT_SHADOW + 3).contains(&id) {
        let v = [0, 50, 100][(id - NI_EDIT_SHADOW) as usize];
        super::state::NOTCH_SHADOW.set(v);
        let _ = ini_write("shell", "notchshadow", &v.to_string());
        nt_inval();
        return;
    }
    if (NI_EDIT_ANIM..NI_EDIT_ANIM + 4).contains(&id) {
        let v = id - NI_EDIT_ANIM;
        super::state::NOTCH_ANIM.set(v);
        let _ = ini_write("shell", "noanim", if v == 3 { "1" } else { "0" });
        let _ = ini_write("shell", "notchanim", &v.to_string());
        nt_inval();
        return;
    }
    if id == NI_EDIT_SOUND_TEST {
        let _ = unsafe { MessageBeep(windows::Win32::UI::WindowsAndMessaging::MB_OK) };
        return;
    }
    if id == NI_EDIT_SOUND_OPEN {
        nt_close(false);
        super::core_c3b::open_aether_settings(Some("--page=notifications"));
        return;
    }
    if id == NI_EDIT_NOTIF_OPEN {
        nt_close(false);
        super::core_c3b::open_aether_settings(Some("--page=notifications"));
        return;
    }
    if id == NI_EDIT_GAP_DN || id == NI_EDIT_GAP_UP {
        let v = (super::state::NOTCH_GAP.get() + if id == NI_EDIT_GAP_UP { 2 } else { -2 }).clamp(6, 20);
        super::state::NOTCH_GAP.set(v);
        let _ = ini_write("shell", "notchgap", &v.to_string());
        nt_refit();
        nt_inval();
        return;
    }
    if (NI_EDIT_ALIGN..NI_EDIT_ALIGN + 3).contains(&id) {
        let a = match id - NI_EDIT_ALIGN {
            0 => 1, // Left
            2 => 2, // Right
            _ => 0, // Center
        };
        super::state::NOTCH_ALIGN.set(a);
        let _ = ini_write("shell", "notchalign", &a.to_string());
        nt_inval();
        return;
    }
    if id == NI_EDIT_MAIN {
        if NT_RENAME_IDX.get() >= 0 {
            NT_RENAME_IDX.set(-1);
            nt_inval();
            return;
        }
        if let Some((key, _)) = PAGES.iter().find(|(_, tid)| *tid == NT_TAB.get()) {
            *super::state::NOTCH_MAIN_PAGE.borrow_mut() = (*key).to_string();
            let _ = ini_write("shell", "notchmain", key);
        }
        nt_inval();
        return;
    }
    if id == NI_EDIT_RENAME {
        if NT_RENAME_IDX.get() >= 0 {
            let pidx = NT_RENAME_IDX.get() as usize;
            let txt = NT_RENAME_BUF.borrow().trim().replace(['|', '='], " ");
            if pidx < PAGES.len() {
                let key = PAGES[pidx].0.to_string();
                let mut names = super::state::NOTCH_PAGE_NAMES.borrow_mut();
                if txt.is_empty() {
                    names.remove(&key);
                } else {
                    names.insert(key, txt);
                }
                let ser = names.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("|");
                let _ = ini_write("shell", "notchpage_names", &ser);
            }
            NT_RENAME_IDX.set(-1);
        } else if let Some(pidx) = PAGES.iter().position(|(_, tid)| *tid == NT_TAB.get()) {
            let cur = super::state::NOTCH_PAGE_NAMES
                .borrow()
                .get(PAGES[pidx].0)
                .cloned()
                .unwrap_or_default();
            *NT_RENAME_BUF.borrow_mut() = cur;
            NT_RENAME_IDX.set(pidx as i32);
        }
        nt_inval();
        return;
    }
    if id == NI_EDIT_CUSTOM_ADD || (NI_EDIT_PAGE..NI_EDIT_PAGE + 8).contains(&id) {
        let pidx = if id == NI_EDIT_CUSTOM_ADD { 7 } else { (id - NI_EDIT_PAGE) as usize };
        if pidx < PAGES.len() {
            let active = super::state::NOTCH_PAGES.borrow().clone();
            let is_on = active.contains(&pidx);
            if !is_on || active.len() > 1 {
                let next_on = !is_on;
                let _ = ini_write("shell", &format!("npage_{}", PAGES[pidx].0), if next_on { "1" } else { "0" });
                pages_load();
                if next_on && pidx == 7 {
                    NT_TAB.set(NTT_CUSTOM);
                } else if !next_on && NT_TAB.get() == PAGES[pidx].1 {
                    NT_TAB.set(nt_main_tab());
                }
                nt_refit();
            }
        }
        nt_inval();
        return;
    }
    if (NI_EDIT_CARD..NI_EDIT_CARD + 4).contains(&id) || (NI_EDIT_HIDE_CARD..NI_EDIT_HIDE_CARD + 4).contains(&id) {
        let hide_only = id >= NI_EDIT_HIDE_CARD;
        let ci = (if hide_only { id - NI_EDIT_HIDE_CARD } else { id - NI_EDIT_CARD }) as usize;
        if ci < CARDS.len() {
            if NT_TAB.get() == NTT_CUSTOM && !hide_only {
                let mut cc = super::state::NOTCH_CUSTOM_CARDS.borrow().clone();
                if let Some(pos) = cc.iter().position(|&x| x == ci) {
                    if cc.len() > 1 {
                        cc.remove(pos);
                    }
                } else {
                    cc.push(ci);
                }
                let s = cc.iter().map(|&i| CARDS[i].0).collect::<Vec<_>>().join(",");
                let _ = ini_write("shell", "notchcustom_cards", &s);
                *super::state::NOTCH_CUSTOM_CARDS.borrow_mut() = cc;
            } else {
                let active = nt_cards();
                let is_on = active.contains(&ci);
                let next_on = if hide_only { false } else { !is_on };
                if next_on || active.len() > 1 {
                    let _ = ini_write("shell", &format!("ncard_{}", CARDS[ci].0), if next_on { "1" } else { "0" });
                    pages_load();
                }
            }
            nt_refit();
        }
        nt_inval();
        return;
    }
    if (NI_ST_HOLD..NI_ST_HOLD + 4).contains(&id) {
        let v = NOTCH_HOLD_VALS[(id - NI_ST_HOLD) as usize];
        super::state::NOTCH_HOLD.set(v);
        let _ = ini_write("shell", "notchhold", &v.to_string());
        nt_inval();
        return;
    }
    if (NI_ST_SEC..NI_ST_SEC + 4).contains(&id) {
        NT_SET_SEC.set(id - NI_ST_SEC);
        nt_inval();
        return;
    }
    if id == NI_ST_HUD {
        let on = !NOTCH_HUD.get();
        NOTCH_HUD.set(on);
        let _ = ini_write("shell", "notchhud", if on { "1" } else { "0" });
        nt_live_sync();
        nt_inval();
        return;
    }
    if id == NI_ST_NOTIF {
        nt_ini_toggle(&NT_CFG_NOTIF, "notchnotif");
        nt_inval();
        return;
    }
    if id == NI_ST_ONLY {
        if nt_ini_flag(&NT_CFG_NOTIF, "notchnotif") {
            nt_ini_toggle(&NT_CFG_ONLY, "notchonly");
        }
        nt_inval();
        return;
    }
    if (NI_ST_STYLE..NI_ST_STYLE + 5).contains(&id) {
        let v = id - NI_ST_STYLE;
        super::state::NOTCH_STYLE.set(v);
        let _ = ini_write("shell", "notchstyle", &v.to_string());
        nt_inval();
        return;
    }
    if (NI_ST_OP..NI_ST_OP + 5).contains(&id) {
        let v = NOTCH_OP_VALS[(id - NI_ST_OP) as usize];
        super::state::NOTCH_OPACITY.set(v);
        let _ = ini_write("shell", "notchopacity", &v.to_string());
        nt_inval();
        return;
    }
    if (NI_ST_COL..NI_ST_COL + 5).contains(&id) {
        let (hex_s, hex_v) = NOTCH_COL_VALS[(id - NI_ST_COL) as usize];
        super::state::NOTCH_COLOR.set(hex_v);
        let _ = ini_write("shell", "notchcolor", hex_s);
        nt_inval();
        return;
    }
    if (NI_ST_FSV..NI_ST_FSG + 3).contains(&id) {
        let video = id < NI_ST_FSG;
        let v = (id - if video { NI_ST_FSV } else { NI_ST_FSG }) as u8;
        let (cell, key) = if video {
            (&super::state::NOTCH_FS_VIDEO, "notchfsvideo")
        } else {
            (&super::state::NOTCH_FS_GAME, "notchfsgame")
        };
        cell.set(v);
        let _ = ini_write("shell", key, &v.to_string());
        nt_inval();
        return;
    }
    if id == NI_SET_NOTIF {
        nt_close(false);
        shell_open("ms-settings:notifications");
        return;
    }
    if id == NI_NET || id == NI_BAT {
        nt_close(false);
        shell_open(if id == NI_NET { "ms-settings:network-status" } else { "ms-settings:batterysaver" });
        return;
    }
    if id == NI_MUTE {
        qs_toggle_mute(); // the new value also arrives via WM_VOLCHG
    } else if (NI_TAB..NI_TAB + 8).contains(&id) {
        let was_exp = NT_NOTIF_EXPANDED.get() != 0;
        NT_TAB.set(id - NI_TAB);
        NT_SET.set(false);
        if NT_TAB.get() == NTT_DOWN {
            super::downloads::look_finished();
        }
        if NT_TAB.get() != NTT_NOTIF && was_exp {
            NT_NOTIF_EXPANDED.set(0);
            if NT_STATE.get() == NT_OPEN {
                nt_go(NT_OPEN);
            }
        }
        if NT_TAB.get() == NTT_NOTES {
            nt_notes_load();
        }
        nt_refit();
    } else if nt_shelf_act(id) {
        return;
    } else if id == NI_CAL_PREV {
        NT_CAL_OFFSET.set(NT_CAL_OFFSET.get() - 1);
    } else if id == NI_CAL_NEXT {
        NT_CAL_OFFSET.set(NT_CAL_OFFSET.get() + 1);
    } else if id == NI_CAL_TODAY {
        NT_CAL_OFFSET.set(0);
    } else if id == NI_CAL_SYNC {
        super::cal_sync::sync_async();
    } else if id == NI_CAL_FEEDS {
        let p = super::cal_sync::ensure_calendars_file();
        nt_close(false);
        shell_open(&p.to_string_lossy());
        return;
    } else if (NI_CAL_EV..NI_CAL_EV + 4).contains(&id) {
        let url = NT_CAL_URLS.borrow()[(id - NI_CAL_EV) as usize].clone();
        if !url.is_empty() {
            nt_close(false);
            shell_open(&url);
            return;
        }
    } else if id == NI_RING || id == NI_PMTOG || id == NI_PMGO {
        pm_toggle();
    } else if id == NI_PMSTOP {
        focus_act("stop");
    } else if id == NI_FSKIP {
        focus_act("skip");
    } else if (NI_FDOWN..NI_FDOWN + 4).contains(&id) {
        focus_step(id - NI_FDOWN, -1);
    } else if (NI_FUP..NI_FUP + 4).contains(&id) {
        focus_step(id - NI_FUP, 1);
    } else if (NI_FVAL..NI_FVAL + 3).contains(&id) {
        NT_F_BUF.borrow_mut().clear();
        NT_F_EDIT.set(id - NI_FVAL);
    } else if id == NI_NOTEFILE {
        let path = nt_note_path();
        if !path.exists() {
            // does not exist yet: create it empty (UTF-8 BOM) so it can be opened
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                let _ = f.write_all(&[0xEF, 0xBB, 0xBF]);
            }
        }
        nt_close(false);
        shell_open(&path.to_string_lossy());
        return;
    } else if id == NI_NOTECLEAR {
        NT_NOTE_EDIT_IDX.set(-1);
        let _ = note_clear_all(&nt_note_path());
        nt_notes_load();
    } else if (NI_NOTEDEL..NI_NOTEDEL + NT_N_NOTES.get()).contains(&id) {
        let i = (id - NI_NOTEDEL) as usize;
        if NT_NOTE_EDIT_IDX.get() == i as i32 {
            NT_NOTE_EDIT_IDX.set(-1);
            NT_NOTE.borrow_mut()[0] = 0;
            NT_NOTE_LEN.set(0);
        }
        let _ = note_delete_recent(&nt_note_path(), i);
        nt_notes_load();
    } else if (NI_NOTECOPY..NI_NOTECOPY + NT_N_NOTES.get()).contains(&id) {
        let i = (id - NI_NOTECOPY) as usize;
        let row = nt_wstr(&NT_NOTES.borrow()[i]);
        nt_copy(&row);
        NT_COPIED.set(i as i32);
        NT_COPIED_T.set(nt_tick64());
    } else if (NI_NOTEROW..NI_NOTEROW + NT_N_NOTES.get()).contains(&id) {
        // Clicking a note loads it into the input bar for live editing & updating.
        let i = (id - NI_NOTEROW) as usize;
        let row = nt_wstr(&NT_NOTES.borrow()[i]);
        let units: Vec<u16> = row.encode_utf16().take(299).collect();
        let mut buf = NT_NOTE.borrow_mut();
        buf[..units.len()].copy_from_slice(&units);
        buf[units.len()] = 0;
        drop(buf);
        NT_NOTE_LEN.set(units.len() as i32);
        NT_NOTE_EDIT_IDX.set(i as i32);
        let _ = unsafe { SetForegroundWindow(NT_WND.get()) };
    } else if id == NI_SYS {
        nt_close(false);
        shell_open("taskmgr.exe");
        return;
    }
    nt_inval();
}

// Keys while the notch is open: Esc, arrows (volume), Enter (save), Backspace, Tab (tabs).
fn nt_key(vk: VIRTUAL_KEY) {
    if NT_STATE.get() != NT_OPEN {
        return;
    }
    if NT_F_EDIT.get() >= 0 && matches!(vk, VK_ESCAPE | VK_RETURN | VK_TAB) {
        if vk == VK_ESCAPE {
            NT_F_EDIT.set(-1);
        }
        focus_typed_done();
        nt_inval();
        return;
    }
    if NT_RENAME_IDX.get() >= 0 {
        if vk == VK_ESCAPE {
            NT_RENAME_IDX.set(-1);
        } else if vk == VK_RETURN {
            nt_act(NI_EDIT_RENAME);
        } else if vk == VK_BACK {
            NT_RENAME_BUF.borrow_mut().pop();
        }
        nt_inval();
        return;
    }
    if vk == VK_ESCAPE {
        if NT_EDIT.get() {
            NT_EDIT.set(false);
            NT_DRAG_KIND.set(0);
            NT_DRAG_ON.set(false);
            nt_refit();
            nt_inval();
            return;
        }
        nt_close(true);
        return;
    }
    if vk == VK_UP || vk == VK_DOWN {
        if VOL.get() >= 0 {
            let step = if vk == VK_UP { 2 } else { -2 };
            nt_vol_set(VOL.get() + step);
        }
        return;
    }
    if vk == VK_RETURN {
        nt_note_save();
    } else if vk != VK_TAB && nt_note_edit(|n| crate::text_edit::key("note", n, vk.0, NOTE_MAX)) {
        // the text, the cursor or the selection changed
    } else if vk == VK_TAB {
        let order = nt_pages();
        let raw = unsafe { GetKeyState(VK_SHIFT.0 as i32) };
        let shift = ((raw as u16) & 0x8000) != 0;
        let cur = order.iter().position(|&t| t == NT_TAB.get()).unwrap_or(0);
        let next = if shift { (cur + order.len() - 1) % order.len() } else { (cur + 1) % order.len() };
        NT_TAB.set(order[next]);
        NT_SET.set(false);
        nt_refit();
        if NT_TAB.get() == NTT_NOTES {
            nt_notes_load();
        }
        if NT_TAB.get() == NTT_DOWN {
            super::downloads::look_finished();
        }
    } else {
        return;
    }
    nt_inval();
}

/// Longest quick note.
const NOTE_MAX: usize = 300;

/// Edit the quick note. True = the key was for the text.
fn nt_note_edit(edit: impl FnOnce(&mut String) -> bool) -> bool {
    let old = nt_wstr(&NT_NOTE.borrow()[..]);
    let mut t = old.clone();
    let used = edit(&mut t);
    if t != old {
        let mut note = NT_NOTE.borrow_mut();
        note.fill(0);
        let mut n = 0;
        for ch in t.chars() {
            let mut u = [0u16; 2];
            let u = ch.encode_utf16(&mut u);
            if n + u.len() > NOTE_MAX {
                break;
            }
            note[n..n + u.len()].copy_from_slice(u);
            n += u.len();
        }
        NT_NOTE_LEN.set(n as i32);
    }
    used
}

// Note text characters; the shortcuts, such as Ctrl+V, arrive in nt_key.
fn nt_char(c: u16) {
    if NT_STATE.get() == NT_OPEN && NT_RENAME_IDX.get() >= 0 {
        if c >= 0x20 && c != 0x7F {
            if let Some(ch) = char::from_u32(c as u32) {
                let mut buf = NT_RENAME_BUF.borrow_mut();
                if buf.chars().count() < 20 && ch != '|' && ch != '=' {
                    buf.push(ch);
                }
            }
            nt_inval();
        }
        return;
    }
    if NT_STATE.get() == NT_OPEN && focus_char(c) {
        nt_inval();
        return;
    }
    if NT_STATE.get() == NT_OPEN && nt_note_edit(|n| crate::text_edit::typed("note", n, c, NOTE_MAX)) {
        nt_inval();
    }
}

/// A part of the focus session is over: a message for 5 seconds.
fn nt_pm_done(f: &crate::focus::Focus) {
    if NT_WND.get().0.is_null() {
        return;
    }
    let text = &crate::focus::news(f);
    nt_set_msg(text);
    NT_HUD_KIND.set(HUD_MSG);
    NT_MSG_WARN.set(false);
    NT_MSG_GLYPH.set(0);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 5000);
    }
}

// State change marker for the timer 3 redraw trigger (equivalent of s_sig in NtTimer).
static NT_SIG_S: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));

// Dispatch timer notch.
// 1 = animation, 2 = peek/HUD ended, 3 = seconds while open, 4 = pomodoro, 5 = cursor polling.
fn nt_timer(id: usize) {
    let h = NT_WND.get();
    match id {
        1 => nt_tick(),
        2 => {
            // SAFETY: timer 2 is set on this notch window (h).
            let _ = unsafe { KillTimer(Some(h), 2) };
            let st = NT_STATE.get();
            if st != NT_PEEK && st != NT_HUD {
                return;
            }
            let mut pt = POINT::default();
            // SAFETY: GetCursorPos writes to pt, which lives for the call.
            let got = unsafe { GetCursorPos(&mut pt) }.is_ok();
            let mut wr = RECT::default();
            // SAFETY: GetWindowRect writes to wr, which lives for the call.
            let got_wr = unsafe { GetWindowRect(h, &mut wr) }.is_ok();
            // the gap between the screen edge and the island counts as part of it
            let top = wr.top.min(super::monitors::target_monitor().monitor.top);
            let in_win = got_wr && pt.x >= wr.left && pt.x < wr.right && pt.y >= top && pt.y < wr.bottom;
            if got && in_win {
                // SAFETY: h is the notch window already created.
                unsafe { SetTimer(Some(h), 2, 400, None) };
                return;
            }
            if st == NT_HUD && nt_notif_next() {
                return;
            }
            NT_HOVER_PEEK.set(false);
            NT_FULL.set(false);
            NT_DROP_PEEK.set(false);
            // a song that is still playing returns to the compact island; otherwise idle
            nt_go(if nt_live_on() && !NOTCH_MEDIA_TEMP.get() { NT_PEEK } else { NT_IDLE });
            nt_viz_sync();
        }
        5 => nt_poll(),
        6 => nt_viz_tick(),
        7 => {
            // Media pause limit (NT_PAUSE_MS) reached: one-shot timer, then sync the island.
            // SAFETY: KillTimer only uses the notch window handle and timer id.
            let _ = unsafe { KillTimer(Some(h), 7) };
            nt_live_sync();
        }
        3 => {
            if NT_STATE.get() != NT_OPEN {
                // SAFETY: timer 3 is set on this notch window (h).
                let _ = unsafe { KillTimer(Some(h), 3) };
                return;
            }
            NT_SEC.set(NT_SEC.get().wrapping_add(1));
            // Safety net: activation failed (Windows focus lock) or focus moved without WM_ACTIVATE.
            // Do not auto-close while an external OLE drag-over is hovering over the Shelf.
            // SAFETY: GetForegroundWindow takes no pointer.
            let fg = unsafe { GetForegroundWindow() };
            if fg != h && !NT_DROP_HOVER.get() {
                nt_close(false);
                return;
            }
            if !SYS_TIMER.get() && (NT_SEC.get() & 1) == 0 {
                sys_sample();
            }
            // Redraw only when something moves: Home, countdown, or the "Copied"/"Saved" marker.
            let sig = (BAT.get() & 0xFF)
                | (if CHARGING.get() { 0x100 } else { 0 })
                | (if HAS_BAT.get() { 0x200 } else { 0 })
                | (NET.get() << 10);
            let now = nt_tick64();
            let mut need = sig != NT_SIG_S.get() || (NT_TAB.get() != NTT_NOTES && pm_running());
            if NT_TAB.get() == NTT_HOME {
                need = need || (NT_SEC.get() & 1) == 0 || MEDIA.borrow().status == 4;
            } else if NT_TAB.get() == NTT_NOTES {
                need = need
                    || now.wrapping_sub(NT_COPIED_T.get()) < 2600
                    || now.wrapping_sub(NT_SAVED.get()) < 2600;
            }
            NT_SIG_S.set(sig);
            if need {
                nt_inval();
            }
        }
        4 => {
            // SAFETY: timer 4 is set on this notch window (h).
            let _ = unsafe { KillTimer(Some(h), 4) };
            focus_end_if_due();
            pm_sync();
            if NT_STATE.get() == NT_IDLE {
                notch_invalidate(); // timer dot gone: the island width changes
            }
        }
        _ => {}
    }
}

// Cursor coordinates from lParam (GET_X_LPARAM / GET_Y_LPARAM).
fn nt_lp_x(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as i16 as i32
}

fn nt_lp_y(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as i16 as i32
}

// Notch window procedure.
pub unsafe extern "system" fn notch_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_WINDOWPOSCHANGED {
        mica_moved(h, lp);
    }
    super::widgets::stage_watch(m, lp);
    if m >= 0xC000 && m == crate::focus::changed_msg() {
        pm_news();
        return LRESULT(0);
    }
    match m {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => {
            // idle/peek does not steal focus
            let ma = if NT_STATE.get() == NT_OPEN { MA_ACTIVATE } else { MA_NOACTIVATE };
            return LRESULT(ma as isize);
        }
        WM_NCACTIVATE => return DefWindowProcW(h, m, WPARAM(1), lp),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_W12_RENDER => {
            notch_render();
            return LRESULT(0);
        }
        WM_TIMER => {
            nt_timer(wp.0);
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            // click outside = close (except while an OLE drag-over is active on the Shelf)
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && NT_STATE.get() == NT_OPEN && !NT_DROP_HOVER.get() {
                nt_close(false);
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            nt_key(VIRTUAL_KEY(wp.0 as u16));
            return LRESULT(0);
        }
        WM_CHAR => {
            nt_char(wp.0 as u16);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            if NT_STATE.get() == NT_OPEN && !NT_SET.get() {
                if NT_TAB.get() == NTT_SHELF {
                    nt_shelf_wheel(delta);
                    return LRESULT(0);
                }
                if NT_TAB.get() == NTT_NOTIF {
                    nt_notif_wheel(delta);
                    return LRESULT(0);
                }
            }
            // volume 2% per notch over the visible island; peek/HUD turns into the volume HUD
            if NT_STATE.get() == NT_IDLE || EP_VOL.borrow().is_none() || VOL.get() < 0 {
                return LRESULT(0);
            }
            NT_WHEEL.set(NT_WHEEL.get() + delta);
            let step = (WHEEL_DELTA / 2) as i32;
            let d = NT_WHEEL.get() / step;
            NT_WHEEL.set(NT_WHEEL.get() - d * step);
            if d == 0 {
                return LRESULT(0);
            }
            nt_vol_set(VOL.get() + d);
            if NT_STATE.get() != NT_OPEN {
                NT_HUD_KIND.set(HUD_VOL);
                nt_show_temp(NT_HUD, 1500);
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            let down = NT_DOWN.get();
            if down == NI_VOLTRK || down == NI_SEEK {
                NT_DOWN.set(-1);
                NT_SCRUB_FRAC.set(-1.0);
                nt_inval();
            }
            NT_SHELF_PRESS.set((-1, 0, 0));
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mx = nt_lp_x(lp);
            let my = nt_lp_y(lp);
            // SAFETY: GetCapture only reads the current mouse capture window.
            let captured = unsafe { GetCapture() } == h;
            if NT_DOWN.get() == NI_VOLTRK && captured {
                nt_vol_drag(mx); // dragging volume
                return LRESULT(0);
            }
            if NT_DOWN.get() == NI_SEEK && captured {
                nt_seek_drag(mx, false); // drag-and-drop timeline scrubbing
                return LRESULT(0);
            }
            if NT_DRAG_KIND.get() != 0 && (wp.0 & 0x0001) != 0 {
                let lx = nt_local(mx as f32);
                NT_DRAG_CX.set(lx);
                if !NT_DRAG_ON.get() && (lx - NT_DRAG_X0.get()).abs() >= sf(6.0) {
                    NT_DRAG_ON.set(true);
                    NT_DOWN.set(-1);
                }
                if NT_DRAG_ON.get() {
                    // Throttle drag repaints to ~60-70Hz to eliminate high-DPI mouse-polling move lag (Part C).
                    let now = nt_tick64();
                    if now.saturating_sub(NT_DRAG_LAST_MS.get()) >= 14 {
                        NT_DRAG_LAST_MS.set(now);
                        nt_inval();
                    }
                    return LRESULT(0);
                }
            }
            let (sp_id, sp_x, sp_y) = NT_SHELF_PRESS.get();
            if sp_id >= 0 && (wp.0 & 0x0001) != 0 {
                if (mx - sp_x).abs() >= 5 || (my - sp_y).abs() >= 5 {
                    NT_SHELF_PRESS.set((-1, 0, 0));
                    NT_DOWN.set(-1);
                    nt_shelf_start_drag(h, sp_id);
                    return LRESULT(0);
                }
            }
            // TME_HOVER is re-armed on every move while idle: WM_MOUSEHOVER arrives after the cursor rests for 150 ms
            let can_hover = nt_can_hover();
            let hover = if can_hover { TME_HOVER.0 } else { 0 };
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TRACKMOUSEEVENT_FLAGS(TME_LEAVE.0 | hover),
                hwndTrack: h,
                dwHoverTime: 150,
            };
            if !NT_TRACK.get() || can_hover {
                // SAFETY: t lives for the call.
                let _ = unsafe { TrackMouseEvent(&mut t) };
                NT_TRACK.set(true);
            }
            if NT_STATE.get() == NT_PEEK || NT_STATE.get() == NT_HUD {
                // cursor over the island: do not hide
                let _ = unsafe { KillTimer(Some(h), 2) };
            }
            let hit = nt_hit_at(mx, my);
            if hit != NT_HOV.get() {
                NT_HOV.set(hit);
                nt_inval();
            }
            return LRESULT(0);
        }
        WM_MOUSEHOVER => {
            if nt_can_hover() && NT_T.get() >= 1.0 {
                NT_HOVER_PEEK.set(true);
                nt_go(NT_PEEK);
                let _ = unsafe { KillTimer(Some(h), 2) };
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            NT_TRACK.set(false);
            if NT_HOV.get() != -1 {
                NT_HOV.set(-1);
                nt_inval();
            }
            if NT_STATE.get() == NT_PEEK || NT_STATE.get() == NT_HUD {
                // cursor left: disappears ±1 second later
                let _ = unsafe { SetTimer(Some(h), 2, if NT_HOVER_PEEK.get() { 500 } else { 1200 }, None) };
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mx = nt_lp_x(lp);
            let my = nt_lp_y(lp);
            let hit = nt_hit_at(mx, my);
            NT_DOWN.set(hit);
            if hit < 0 && NT_STATE.get() == NT_OPEN {
                nt_close(true); // shadow outside the shape
                return LRESULT(0);
            }
            if hit == NI_VOLTRK {
                // click on the track = jump there
                // SAFETY: SetCapture only sets the mouse capture to this notch window.
                let _ = unsafe { SetCapture(h) };
                nt_vol_drag(mx);
                return LRESULT(0);
            }
            if hit == NI_SEEK {
                // press on timeline = start interactive scrub drag
                let _ = unsafe { SetCapture(h) };
                nt_seek_drag(mx, false);
                return LRESULT(0);
            }
            if NT_EDIT.get() && NT_STATE.get() == NT_OPEN && !NT_SET.get() {
                let lx = nt_local(mx as f32);
                if (NI_TAB..NI_TAB + 8).contains(&hit) {
                    if let Some(pidx) = PAGES.iter().position(|(_, id)| *id == hit - NI_TAB) {
                        NT_DRAG_KIND.set(1);
                        NT_DRAG_ITEM.set(pidx);
                        NT_DRAG_X0.set(lx);
                        NT_DRAG_CX.set(lx);
                        NT_DRAG_ON.set(false);
                    }
                } else if NT_TAB.get() == NTT_HOME && !(NI_EDIT..NI_EDIT_HIDE_CARD + 4).contains(&hit) {
                    if let Some((cidx, _)) = NT_COLS.borrow().iter().find(|(_, (l, r))| lx >= *l && lx < *r).copied() {
                        NT_DRAG_KIND.set(2);
                        NT_DRAG_ITEM.set(cidx);
                        NT_DRAG_X0.set(lx);
                        NT_DRAG_CX.set(lx);
                        NT_DRAG_ON.set(false);
                    }
                } else {
                    NT_DRAG_KIND.set(0);
                    NT_DRAG_ON.set(false);
                }
            } else {
                NT_DRAG_KIND.set(0);
                NT_DRAG_ON.set(false);
            }
            if hit == NI_SHELF_DRAG_ALL || (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&hit) {
                NT_SHELF_PRESS.set((hit, mx, my));
            } else {
                NT_SHELF_PRESS.set((-1, 0, 0));
            }
            nt_inval();
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let mx = nt_lp_x(lp);
            let my = nt_lp_y(lp);
            let hit = nt_hit_at(mx, my);
            let down = NT_DOWN.get();
            NT_DOWN.set(-1);
            NT_SHELF_PRESS.set((-1, 0, 0));
            if NT_DRAG_ON.get() {
                let kind = NT_DRAG_KIND.get();
                let item = NT_DRAG_ITEM.get();
                let cx = nt_local(mx as f32);
                NT_DRAG_KIND.set(0);
                NT_DRAG_ON.set(false);
                if kind == 1 {
                    let mut v = super::state::NOTCH_PAGES.borrow().clone();
                    if let Some(from) = v.iter().position(|&x| x == item) {
                        let rects = NT_TAB_RECTS.borrow();
                        let to = rects
                            .iter()
                            .position(|(_, (l, r))| cx < (*l + *r) * 0.5)
                            .unwrap_or(v.len().saturating_sub(1))
                            .min(v.len().saturating_sub(1));
                        if reorder_slot(&mut v, from, to) {
                            let all: Vec<&str> = v.iter().map(|&i| PAGES[i].0).collect();
                            let _ = ini_write("shell", "notchpages", &all.join(","));
                            pages_load();
                        }
                    }
                } else if kind == 2 {
                    let mut v = nt_cards();
                    if let Some(from) = v.iter().position(|&x| x == item) {
                        let cols = NT_COLS.borrow();
                        let to = cols
                            .iter()
                            .position(|(_, (l, r))| cx < (*l + *r) * 0.5)
                            .unwrap_or(v.len().saturating_sub(1))
                            .min(v.len().saturating_sub(1));
                        if reorder_slot(&mut v, from, to) {
                            let all: Vec<&str> = v.iter().map(|&i| CARDS[i].0).collect();
                            let _ = ini_write("shell", "notchcards", &all.join(","));
                            pages_load();
                        }
                    }
                }
                nt_refit();
                nt_inval();
                return LRESULT(0);
            }
            NT_DRAG_KIND.set(0);
            if down == NI_VOLTRK {
                // SAFETY: GetCapture and ReleaseCapture only manage the mouse capture.
                if unsafe { GetCapture() } == h {
                    let _ = unsafe { ReleaseCapture() };
                }
                nt_inval();
                return LRESULT(0);
            }
            if down == NI_SEEK {
                if unsafe { GetCapture() } == h {
                    let _ = unsafe { ReleaseCapture() };
                }
                nt_seek_drag(mx, true);
                NT_SCRUB_FRAC.set(-1.0);
                nt_inval();
                return LRESULT(0);
            }
            // the click position (window coordinates) is used by NI_SEEK in nt_act to compute the seek fraction
            NT_CLICK_X.set(mx as f32);
            if hit >= 0 && hit == down {
                nt_act(hit);
            }
            nt_inval();
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let hit = nt_hit_at(nt_lp_x(lp), nt_lp_y(lp));
            if (NI_SHELF_ITEM..NI_SHELF_ITEM + NT_SHELF_MAX as i32).contains(&hit) {
                nt_shelf_copy_one((hit - NI_SHELF_ITEM) as usize);
                nt_inval();
                return LRESULT(0);
            }
            if nt_arrange_menu(hit, nt_lp_x(lp)) {
                return LRESULT(0);
            }
        }
        WM_SETCURSOR => {
            if (lp.0 & 0xFFFF) as u32 == HTCLIENT
                && NT_HOV.get() >= 0
                && (NT_HOV.get() != NI_BODY || NT_STATE.get() != NT_OPEN)
            {
                let cur = if NT_HOV.get() == NI_NOTE { IDC_IBEAM } else { IDC_HAND };
                // SAFETY: LoadCursorW with a system cursor (hinstance None) does not read caller memory.
                if let Ok(c) = unsafe { LoadCursorW(None, cur) } {
                    // SAFETY: SetCursor takes the cursor handle just loaded.
                    let _ = unsafe { SetCursor(Some(c)) };
                }
                return LRESULT(1); // TRUE
            }
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

// GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS.
pub(crate) const NT_BRI_GUID: windows::core::GUID = windows::core::GUID::from_u128(0x8ffee2c6_2d01_46be_adb9_398addc5b4ff);

// Compare two UTF-16 titles up to the first NUL (equivalent of wcscmp).
fn nt_title_eq(a: &[u16], b: &[u16]) -> bool {
    let la = a.iter().position(|&c| c == 0).unwrap_or(a.len());
    let lb = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    a[..la] == b[..lb]
}

// True when the notch window exists and is still a live Win32 HWND.
fn nt_alive() -> bool {
    let h = NT_WND.get();
    !h.0.is_null() && unsafe { IsWindow(Some(h)) }.as_bool()
}

// Create the notch window once, when the feature is on (or recover if its HWND was lost).
pub fn notch_create() {
    if !NOTCH_ON.get() {
        return;
    }
    if nt_alive() {
        return;
    }
    if !NT_WND.get().0.is_null() {
        crate::log::log("notch: window was lost, recreating");
        NT_WND.set(HWND(std::ptr::null_mut()));
        NT_SHOWN.set(false);
        NT_POLL_MS.set(0);
    }
    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(notch_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSShellNotch");
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // Fails when the class is already registered by an earlier call: ignored (same as C).
    let _ = unsafe { RegisterClassExW(&wc) };
    let h = match unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("AetherRSShellNotch"),
            w!(""),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(HI.get()),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    NT_WND.set(h);
    // our own layered window (prop "w12l"): w12_invalidate sends WM_W12_RENDER, not a raw InvalidateRect.
    // SAFETY: h is the window just created; HANDLE(1) is only a property marker.
    let _ = unsafe { SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void))) };
    NT_START.set(nt_tick64());
    *NT_LAST_TITLE.borrow_mut() = MEDIA.borrow().title;
    // SAFETY: MSG is the main message window; id NT_HOTKEY is only used by the notch.
    let _ = unsafe {
        RegisterHotKey(
            Some(MSG.get()),
            NT_HOTKEY,
            HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0 | MOD_NOREPEAT.0),
            'N' as u32,
        )
    };
    // SAFETY: NT_BRI_GUID lives for the call; the main message window is the recipient.
    let reg = unsafe {
        RegisterPowerSettingNotification(HANDLE(MSG.get().0), &NT_BRI_GUID, DEVICE_NOTIFY_WINDOW_HANDLE)
    };
    NT_BRI_REG.set(reg.unwrap_or(HPOWERNOTIFY(0)));
    nt_shelf_register_drop(h);
    super::island_host::start();
    super::downloads::start();
    notch_sync();
    pm_sync();
    crate::clock::wake_for_alarms();
}

// Release the notch window and its system registrations.
pub fn notch_destroy() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    nt_shelf_unregister_drop(h);
    // SAFETY: the hotkey id and message window are the same as at registration.
    let _ = unsafe { UnregisterHotKey(Some(MSG.get()), NT_HOTKEY) };
    let reg = NT_BRI_REG.get();
    if reg.0 != 0 {
        // SAFETY: the handle comes from RegisterPowerSettingNotification.
        let _ = unsafe { UnregisterPowerSettingNotification(reg) };
        NT_BRI_REG.set(HPOWERNOTIFY(0));
    }
    NT_SHOWN.set(false);
    NT_POLL_MS.set(0);
    // SAFETY: h is the notch window created by notch_create.
    if unsafe { IsWindow(Some(h)) }.as_bool() {
        let _ = unsafe { DestroyWindow(h) };
    }
    NT_WND.set(HWND(std::ptr::null_mut()));
    *NT_ROUND.borrow_mut() = None;
}

/// Zero-cost periodic liveness check (every 10 s): only acts if the notch window was lost or polling stopped.
pub fn notch_watchdog() {
    if QUITTING.get() || !NOTCH_ON.get() {
        return;
    }
    if !nt_alive() {
        notch_create();
        return;
    }
    if NT_SHOWN.get() && NT_FS_MODE.get() != 1 && NT_POLL_MS.get() == 0 {
        nt_poll_arm(160);
    }
}

/// Self-healing sync after settings, theme, DPI, display, or sleep changes.
/// Recreates the notch if its window was lost, re-arms edge polling, and re-asserts position & Z-order.
pub fn notch_ensure() {
    if QUITTING.get() {
        return;
    }
    if !NOTCH_ON.get() {
        if !NT_WND.get().0.is_null() {
            notch_destroy();
        }
        return;
    }
    if !nt_alive() {
        notch_create();
        return;
    }
    notch_sync();
    if NT_SHOWN.get() {
        let h = NT_WND.get();
        if NT_STATE.get() == NT_IDLE {
            let vis = unsafe { IsWindowVisible(h) }.as_bool();
            let want_vis = nt_always();
            let t = nt_target(NT_IDLE);
            let to = NT_TO.get();
            if vis != want_vis || (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 {
                nt_idle_apply();
            } else if want_vis {
                unsafe {
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                notch_render();
            }
        } else {
            unsafe {
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
            notch_invalidate();
        }
        if NT_FS_MODE.get() != 1 && NT_POLL_MS.get() == 0 {
            nt_poll_arm(160);
        }
    }
}

/// Effective notch mode: 0 = normal, 1 = full screen (notifications & status only), 2 = full screen (media too).
static NT_FS_MODE: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

/// User setting for the kind of full screen in front (0 hide, 1 notifications, 2 notifications + media).
pub(crate) fn nt_fs_policy() -> u8 {
    match super::state::FS_KIND.get() {
        1 => super::state::NOTCH_FS_VIDEO.get(),
        _ => super::state::NOTCH_FS_GAME.get(),
    }
}

/// true = full screen in "notifications only" mode: no media peek, media island, or cursor zone.
fn nt_fs_quiet() -> bool {
    NT_FS_MODE.get() == 1
}

// Shown unless exiting or full screen with the "hide" setting.
// Called from ApplyPills when the focus/full-screen state changes.
pub fn notch_sync() {
    if NOTCH_ON.get() && !QUITTING.get() && !nt_alive() {
        notch_create();
        return;
    }
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    let fs = FULLSCREEN.get();
    let pol = if fs { nt_fs_policy() } else { 0 };
    let want = !QUITTING.get() && (!fs || pol > 0);
    let mode = if fs && want { pol } else { 0 };
    if want == NT_SHOWN.get() && mode == NT_FS_MODE.get() {
        if want {
            if mode != 1 && NT_POLL_MS.get() == 0 {
                nt_poll_arm(160);
            }
            if NT_STATE.get() == NT_IDLE && nt_always() && !unsafe { IsWindowVisible(h) }.as_bool() {
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                notch_render();
            }
        }
        return;
    }
    NT_FS_MODE.set(mode);
    if want && NT_SHOWN.get() {
        // may still show, only the mode changes (entering/leaving full screen): a HUD/notification that is
        // showing is left to finish on its own; other states return to idle.
        if NT_STATE.get() != NT_HUD {
            if NT_STATE.get() == NT_OPEN {
                nt_close(false);
            }
            nt_go(NT_IDLE);
        }
        nt_idle_apply();
        nt_poll_arm(if mode == 1 { 0 } else { 160 });
        if mode != 1 {
            nt_live_sync();
        }
        return;
    }
    if !want {
        if NT_STATE.get() == NT_OPEN {
            // SAFETY: the timers and window styles belong to this notch window.
            let _ = unsafe { KillTimer(Some(h), 3) };
            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
            unsafe { SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize) };
        }
        // SAFETY: removing timers and mouse capture on this notch window.
        aether_core::anim::beat_end(h, 1);
        nt_boost_set(false);
        let _ = unsafe { KillTimer(Some(h), 2) };
        let _ = unsafe { KillTimer(Some(h), 6) };
        if unsafe { GetCapture() } == h {
            let _ = unsafe { ReleaseCapture() };
        }
    }
    // "may show"; in the idle state the window stays hidden until the hot zone triggers
    NT_SHOWN.set(want);
    NT_STATE.set(NT_IDLE);
    super::media_worker::set_tl_hot(false);
    NT_PREV.set(NT_IDLE);
    NT_T.set(1.0);
    NT_HOV.set(-1);
    NT_DOWN.set(-1);
    NT_EDGE.set(EdgeHold::default());
    NT_TO.set(nt_target(NT_IDLE));
    // SAFETY: h is a valid notch window.
    if want && NOTCH_ALWAYS.get() && mode == 0 {
        // notchalways=1: the idle line stays visible at the top center edge (not over video/games)
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        notch_render();
    } else {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
    // hidden or "notifications only": no cursor zone polling at all
    nt_poll_arm(if want && mode != 1 { 160 } else { 0 });
    if want {
        nt_live_sync(); // back from full screen: the compact media island shows again right away when playing
        nt_notif_next(); // notifications queued before hiding
    }
}

// Notch shortcut: open or close the island.
/// Open the notch on its notification list.
pub fn notch_open_notifications() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if nt_alive() && NT_SHOWN.get() {
        nt_open(NTT_NOTIF);
    }
}

pub fn notch_hotkey() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NT_SHOWN.get() {
        return;
    }
    if NT_STATE.get() == NT_OPEN {
        nt_close(true);
    } else {
        nt_open(nt_main_tab());
    }
}

/// Open the Notch directly in inline Edit Mode (no desktop zoom-out; triggered from Settings or shortcut).
pub fn notch_enter_edit() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NT_SHOWN.get() {
        return;
    }
    NT_SET.set(false);
    NT_EDIT.set(true);
    nt_open(nt_main_tab());
    nt_refit();
    nt_inval();
}

// Media changed (MediaChanged): a new song that is playing triggers a 3-second peek.
pub fn notch_media() {
    if NT_WND.get().0.is_null() {
        return;
    }
    let (new_track, title, status) = {
        let m = MEDIA.borrow();
        let same = nt_title_eq(&m.title, &NT_LAST_TITLE.borrow()[..]);
        (m.title[0] != 0 && !same, m.title, m.status)
    };
    *NT_LAST_TITLE.borrow_mut() = title;
    // play/pause changes (4 <-> 5) also trigger a peek, like a new song
    if new_track && NOTCH_LYRICS.get() {
        nt_lyr_want(); // new song: search lyrics on a background thread (lyrics.rs); the result arrives via WM_W12_LYRIC
    }
    let prev = NT_PLAY_PREV.get();
    NT_PLAY_PREV.set(status);
    let toggled = (prev == 4 && status == 5) || (prev == 5 && status == 4);
    if status == 5 && prev != 5 {
        NT_PAUSE_T0.set(nt_tick64());
    }
    // only when media may show by itself (notchlive); otherwise it waits until the notch is opened
    if NOTCH_HUD.get()
        && NOTCH_LIVE.get()
        && !nt_fs_quiet()
        && ((new_track && status == 4) || toggled)
        && nt_tick64().wrapping_sub(NT_START.get()) > 8000
        && NT_STATE.get() != NT_OPEN
        && !(NT_STATE.get() == NT_PEEK && NT_HOVER_PEEK.get())
    {
        nt_show_temp(NT_PEEK, 3000);
    }
    nt_live_sync();
    notch_invalidate();
}

// Sync the persistent compact island with the media state. Playing: show compact. Stopped: back to idle,
// unless a peek, hover, or another state is running and will handle it itself.
fn nt_live_sync() {
    if NT_WND.get().0.is_null() || !NT_SHOWN.get() {
        return;
    }
    let st = NT_STATE.get();
    // notchmedtemp=1: the island is not forced to stay; only the 3-second peek (notch_media) shows it
    // full screen (mode 2): media only peeks, it does not stay over video/games
    if nt_live_on() && !NOTCH_MEDIA_TEMP.get() && NT_FS_MODE.get() == 0 {
        if st == NT_IDLE {
            nt_go(NT_PEEK);
        }
    } else if st == NT_PEEK && !NT_HOVER_PEEK.get() && !NT_FULL.get() {
        nt_go(NT_IDLE);
    }
    nt_viz_sync();
}

// Timer 6 (120 ms) is active only while media plays and the compact island shows; it animates the visualizer bars.
// Timer 7 (one-shot) closes the paused media island after NT_PAUSE_MS.
fn nt_viz_sync() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    let playing = MEDIA.borrow().status == 4;
    // timer 6 is also used to redraw changing lyric lines (full island)
    if (nt_compact() || nt_lyric_line().is_some()) && NT_STATE.get() == NT_PEEK && playing {
        // SAFETY: h is the notch window already created; timer 6 is only used here.
        unsafe { SetTimer(Some(h), 6, 55, None) };
    } else {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 6) };
    }
    if !playing && nt_live_on() {
        let left_ms = NT_PAUSE_MS.saturating_sub(nt_tick64().wrapping_sub(NT_PAUSE_T0.get()));
        // SAFETY: h is the notch window already created; timer 7 is only used here.
        unsafe { SetTimer(Some(h), 7, left_ms.max(1) as u32, None) };
    } else {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 7) };
    }
}

fn nt_viz_tick() {
    let h = NT_WND.get();
    if !NT_SHOWN.get() || !nt_live_on() || NT_STATE.get() != NT_PEEK || MEDIA.borrow().status != 4 {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 6) };
        return;
    }
    if nt_compact() || nt_lyric_line().is_some() {
        nt_inval();
    }
}

// Charger plugged/unplugged (called by battery_update, core_c1.rs): a short message in the island.
pub fn notch_plug(charging: bool, pct: i32) {
    let away = NT_WND.get().0.is_null();
    if !NOTCH_HUD.get() || !away && !NT_SHOWN.get() || pct < 0 {
        return;
    }
    let _ = nt_sound(if charging { "in" } else { "out" });
    let msg = if charging {
        format!("Charging \u{00B7} {}%", pct)
    } else {
        format!("Charger unplugged \u{00B7} {}%", pct)
    };
    if away {
        return super::popups::message(&msg, if charging { 0xE945 } else { 0xE83F }, false, 3000);
    }
    nt_set_msg(&msg);
    NT_MSG_WARN.set(false);
    NT_MSG_GLYPH.set(if charging { NT_GLYPH_CHG } else { 0 });
    NT_HUD_KIND.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 3000);
    }
}

// Volume changed (WM_VOLCHG). Not shown while Quick Settings is open.
pub fn notch_volume(prev_vol: i32, prev_mute: bool) {
    let st = NT_STATE.get();
    if NT_SHOWN.get() && (st == NT_OPEN || (st == NT_HUD && NT_HUD_KIND.get() == HUD_VOL)) {
        nt_inval();
    }
    let apart = super::popups::hud();
    if !NOTCH_HUD.get()
        || NT_WND.get().0.is_null() && !apart
        || prev_vol < 0
        || VOL.get() < 0
        || (prev_vol == VOL.get() && prev_mute == MUTE.get())
        || PANEL_OPEN.get() == PN_QS
    {
        return;
    }
    if apart {
        return super::popups::volume();
    }
    NT_HUD_KIND.set(HUD_VOL);
    nt_show_temp(NT_HUD, 1500);
}

// Brightness changed (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE). The first notification = initial value,
// not shown. lp is a POWERBROADCAST_SETTING.
pub fn notch_power(lp: LPARAM) {
    let apart = super::popups::hud();
    if NT_WND.get().0.is_null() && !apart || lp.0 == 0 {
        return;
    }
    // SAFETY: lp points to a POWERBROADCAST_SETTING that is valid during WM_POWERBROADCAST;
    // Data is read as u32 only when DataLength >= 4.
    let (guid, len, raw) = unsafe {
        let s = lp.0 as *const POWERBROADCAST_SETTING;
        let len = (*s).DataLength;
        let guid = (*s).PowerSetting;
        let raw = if len >= 4 {
            std::ptr::read_unaligned(std::ptr::addr_of!((*s).Data) as *const u32)
        } else {
            0
        };
        (guid, len, raw)
    };
    if guid != NT_BRI_GUID || len < 4 {
        return;
    }
    let v = raw as i32;
    if !NT_BRI_INIT.get() {
        NT_BRI_INIT.set(true);
        NT_BRI.set(v);
        return;
    }
    if v == NT_BRI.get() {
        return;
    }
    NT_BRI.set(v);
    // 2026-11-15: brightness HUD also in the default mode (user request: all alerts through the notch).
    if !NOTCH_HUD.get() || PANEL_OPEN.get() == PN_QS {
        return;
    }
    if apart {
        return super::popups::brightness(v);
    }
    NT_HUD_KIND.set(HUD_BRI);
    nt_show_temp(NT_HUD, 1500);
}

// Low battery warning: called by BatteryUpdate. false = cannot show yet; the caller defers the
// warning.
pub fn notch_battery_alert(pct: i32) -> bool {
    if NOTCH_HUD.get() && NT_WND.get().0.is_null() {
        let _ = nt_sound("low");
        super::popups::message(&format!("Battery {}% \u{2014} connect the charger", pct), 0xE850, pct <= 5, 6000);
        return true;
    }
    if !NOTCH_HUD.get() || NT_WND.get().0.is_null() || !NT_SHOWN.get() {
        return false;
    }
    let _ = nt_sound("low");
    nt_set_msg(&format!("Battery {}% \u{2014} connect the charger", pct));
    NT_MSG_WARN.set(pct <= 5);
    NT_MSG_GLYPH.set(0);
    NT_HUD_KIND.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 6000);
    }
    true
}

// Copy text into NT_MSG (String), cut at 95 characters (Copy(g_ntMsg, ..., 96) in C).
fn nt_set_msg(text: &str) {
    *NT_MSG.borrow_mut() = text.chars().take(95).collect();
    NT_ALERT_RED.set(false);
    *NT_MSG_APP.borrow_mut() = None;
}


