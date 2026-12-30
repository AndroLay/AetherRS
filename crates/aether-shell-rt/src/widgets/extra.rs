// ============================================================================
// The extra widgets: compact cards in three sizes (small 150x150, medium 316x150, large 316x316 DIP).
// Every draw function works in base-size pixels (`sf`), so the gallery can draw the same card smaller.
// ============================================================================

use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT, DWRITE_TEXT_ALIGNMENT_TRAILING};

const THIN: i32 = 300;
const REG: i32 = 400;
const SEMI: i32 = 600;
const BOLD: i32 = 700;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Al {
    L,
    C,
    R,
}

/// Widget text formats by (size in 1/10 px, weight, alignment). Font sizes already include the display scale.
static WF: SyncCell<RefCell<Vec<((i32, i32, u8), IDWriteTextFormat)>>> = SyncCell::new(RefCell::new(Vec::new()));

fn wf(dip: f32, weight: i32, al: Al) -> Option<IDWriteTextFormat> {
    let px = sf(dip);
    let key = ((px * 10.0).round() as i32, weight, al as u8);
    if let Some(f) = WF.borrow().iter().find(|(k, _)| *k == key) {
        return Some(f.1.clone());
    }
    let family = if dip >= 20.0 { "Segoe UI Variable Display" } else { "Segoe UI Variable Text" };
    let f = make_format(family, px, DWRITE_FONT_WEIGHT(weight), al == Al::C)?;
    if al == Al::R {
        let _ = unsafe { f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING) };
    }
    let mut c = WF.borrow_mut();
    if c.len() > 80 {
        c.clear(); // the display scale changed a few times
    }
    c.push((key, f.clone()));
    Some(f)
}

/// What a widget needs while it draws, and what it leaves behind for clicks.
struct Cx {
    pal: Palette,
    acc: D2D1_COLOR_F,
    /// Explicitly chosen per-widget accent color (`None` = follows global accent / semantic color).
    custom_acc: Option<D2D1_COLOR_F>,
    style: WidgetStyle,
    fscale: f32,
    rad: f32,
    w: f32,
    h: f32,
    /// Drawn in the gallery: no network, nothing to click.
    preview: bool,
    clear: bool,
    hits: Vec<ActionHit>,
    bg: Option<String>,
}

impl Cx {
    /// Resolve a widget's primary accent color: per-widget override first, then global AetherRS accent.
    fn accent(&self) -> D2D1_COLOR_F {
        self.custom_acc.unwrap_or(self.acc)
    }

    /// Resolve a secondary/semantic tint: per-widget override when explicitly set, else the semantic color.
    fn tint(&self, default_hex: u32) -> D2D1_COLOR_F {
        self.custom_acc.unwrap_or_else(|| col(default_hex))
    }

    fn hit(&mut self, r: D2D_RECT_F, act: impl Into<String>) {
        self.hits.push(ActionHit { rect: r, action_id: act.into() });
    }

    fn t(&self, s: &str, dip: f32, wt: i32, al: Al, r: [f32; 4], c: D2D1_COLOR_F) {
        text(s, wf(dip * self.fscale, wt, al).as_ref(), sf(r[0]), sf(r[1]), sf(r[2]), sf(r[3]), c, 1.0);
    }

    /// Width in DIP.
    fn wd(&self) -> f32 {
        self.w / sf(1.0)
    }

    /// Fill the whole card with a vertical blend; skipped for the Transparent surface.
    fn flood(&self, top: D2D1_COLOR_F, bottom: D2D1_COLOR_F) {
        if self.clear {
            return;
        }
        let Some(rt) = RT.borrow().as_ref().cloned() else { return };
        let stops = [
            windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP { position: 0.0, color: top },
            windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP { position: 1.0, color: bottom },
        ];
        let p = windows::Win32::Graphics::Direct2D::D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: 0.0, Y: 0.0 },
            endPoint: Vector2 { X: 0.0, Y: self.h },
        };
        // SAFETY: a valid render target between BeginDraw and EndDraw.
        unsafe {
            let brush = rt
                .CreateGradientStopCollection(
                    &stops,
                    windows::Win32::Graphics::Direct2D::D2D1_GAMMA_2_2,
                    windows::Win32::Graphics::Direct2D::D2D1_EXTEND_MODE_CLAMP,
                )
                .and_then(|sc| rt.CreateLinearGradientBrush(&p, None, &sc));
            if let Ok(b) = brush {
                rt.FillRoundedRectangle(&wg_rrect(0.0, 0.0, self.w, self.h, self.rad), &b);
            }
        }
    }
}

pub(crate) fn col(hex: u32) -> D2D1_COLOR_F {
    rgb_to_d2d(hex, 1.0)
}

fn fade(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a: c.a * a, ..c }
}

const RED: u32 = 0xFF453A;
pub(crate) const ORANGE: u32 = 0xFF9F0A;
const GREEN: u32 = 0x30D158;
const BLUE: u32 = 0x0A84FF;
pub(crate) const TEAL: u32 = 0x40C8E0;
pub(crate) const VIOLET: u32 = 0xBF5AF2;

/// Rounded-cap stroke along `pts` (pixels); `close` fills the shape instead.
fn path(pts: &[(f32, f32)], thick: f32, c: D2D1_COLOR_F, close: bool) {
    if pts.len() < 2 {
        return;
    }
    let Some(f) = D2D.borrow().as_ref().cloned() else { return };
    // SAFETY: COM objects owned here; the sink is closed before the geometry is drawn.
    unsafe {
        let Ok(g) = f.CreatePathGeometry() else { return };
        let Ok(k) = g.Open() else { return };
        k.BeginFigure(
            Vector2 { X: pts[0].0, Y: pts[0].1 },
            if close { windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW },
        );
        for p in &pts[1..] {
            k.AddLine(Vector2 { X: p.0, Y: p.1 });
        }
        k.EndFigure(if close { windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
        let _ = k.Close();
        stroke_or_fill(&f, &g, thick, c, close);
    }
}

unsafe fn stroke_or_fill(f: &ID2D1Factory, g: &windows::Win32::Graphics::Direct2D::ID2D1PathGeometry, thick: f32, c: D2D1_COLOR_F, fill: bool) {
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    set_color(c, 1.0);
    let (rt, br) = (RT.borrow().as_ref().cloned(), BR.borrow().as_ref().cloned());
    if let (Some(rt), Some(br)) = (rt, br) {
        if fill {
            rt.FillGeometry(g, &br, None::<&ID2D1Brush>);
        } else if let Ok(ss) = f.CreateStrokeStyle(&props, None) {
            rt.DrawGeometry(g, &br, thick, &ss);
        }
    }
}

/// Arc in degrees, clockwise from 12 o'clock.
fn arc(cx: f32, cy: f32, r: f32, from: f32, sweep: f32, thick: f32, c: D2D1_COLOR_F) {
    let n = ((sweep.abs() / 5.0).ceil() as usize).max(2);
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let a = (from + sweep * i as f32 / n as f32 - 90.0).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    path(&pts, thick, c, false);
}

pub(crate) fn disc(cx: f32, cy: f32, r: f32, c: D2D1_COLOR_F) {
    fill_rr(cx - r, cy - r, cx + r, cy + r, r, c, 1.0);
}

/// Ring with a track and soft accent halo; `v` runs 0..1.
fn gauge(cx: f32, cy: f32, r: f32, v: f32, thick: f32, c: D2D1_COLOR_F) {
    arc(cx, cy, r, 0.0, 360.0, thick, fade(c, 0.16));
    if v > 0.004 {
        let sweep = 360.0 * v.min(1.0);
        arc(cx, cy, r, 0.0, sweep, thick + sf(2.5), fade(c, 0.16));
        arc(cx, cy, r, 0.0, sweep, thick, c);
    }
}

/// Filled line graph inside `r` (pixels) with subtle grid guides and live endpoint dot; `max` is the top of the scale.
fn graph(r: [f32; 4], v: &[f32], max: f32, c: D2D1_COLOR_F) {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    for frac in [0.25f32, 0.5, 0.75] {
        let gy = r[3] - h * frac;
        fill_rr(r[0], gy, r[2], gy + 1.0, 0.0, fade(c, 0.10), 1.0);
    }
    fill_rr(r[0], r[3] - 1.0, r[2], r[3], 0.0, fade(c, 0.25), 1.0);
    if v.len() < 2 {
        return;
    }
    let step = w / (HIST_LEN - 1) as f32;
    let x0 = r[2] - step * (v.len() - 1) as f32;
    let line: Vec<(f32, f32)> =
        v.iter().enumerate().map(|(i, y)| (x0 + step * i as f32, r[3] - h * (y / max.max(0.001)).clamp(0.0, 1.0))).collect();
    let mut area = line.clone();
    area.push((r[2], r[3]));
    area.push((x0, r[3]));
    path(&area, 0.0, fade(c, 0.24), true);
    path(&line, sf(2.0), c, false);
    if let Some(&(lx, ly)) = line.last() {
        disc(lx, ly, sf(4.2), fade(c, 0.26));
        disc(lx, ly, sf(2.4), c);
    }
}

fn wday(d: i32, long: bool) -> std::borrow::Cow<'static, str> {
    const S: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const L: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let i = d.rem_euclid(7) as usize;
    crate::lang::tr(if long { L[i] } else { S[i] })
}

/// One letter for the head of a calendar column.
fn wday_letter(d: i32) -> String {
    wday(d, false).chars().next().into_iter().collect()
}

fn month(m: i32) -> std::borrow::Cow<'static, str> {
    crate::lang::tr(MONTHS[(m as usize).clamp(1, 12) - 1])
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn clock_text(h: i32, m: i32) -> String {
    // 24-hour unless the user (or Windows) uses 12-hour time.
    let shown = TIME.borrow().to_ascii_uppercase();
    if shown.contains("AM") || shown.contains("PM") {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h:02}:{m:02}")
    }
}

/// Clock face with hands, subtle outer bezel, and depth shadow. `sec` < 0 leaves the second hand out.
fn clock_face(cx: f32, cy: f32, r: f32, h: i32, m: i32, sec: i32, night: bool) {
    let (face, ink) = if night { (col(0x1C1C1E), col(0xF2F2F7)) } else { (col(0xFFFFFF), col(0x1C1C1E)) };
    disc(cx, cy + sf(1.5), r + sf(1.0), rgba(0, 0, 0, if night { 0.28 } else { 0.12 }));
    disc(cx, cy, r, face);
    arc(cx, cy, r - sf(0.8), 0.0, 360.0, sf(1.2), fade(ink, if night { 0.16 } else { 0.10 }));
    let small = r < sf(40.0);
    for i in 0..if small { 12 } else { 60 } {
        let big = small || i % 5 == 0;
        let a = (i as f32 * if small { 30.0 } else { 6.0 } - 90.0).to_radians();
        let (r1, r2) = (r * 0.93, r * if big { 0.83 } else { 0.88 });
        let th = if big { r * 0.030 } else { r * 0.012 };
        path(&[(cx + r1 * a.cos(), cy + r1 * a.sin()), (cx + r2 * a.cos(), cy + r2 * a.sin())], th.max(1.0), fade(ink, if big { 0.85 } else { 0.35 }), false);
    }
    let hand = |deg: f32, len: f32, tail: f32, th: f32, c: D2D1_COLOR_F| {
        let a = (deg - 90.0).to_radians();
        path(&[(cx - tail * a.cos(), cy - tail * a.sin()), (cx + len * a.cos(), cy + len * a.sin())], th, c, false);
    };
    hand((h % 12) as f32 * 30.0 + m as f32 * 0.5, r * 0.50, 0.0, r * 0.075, ink);
    hand(m as f32 * 6.0 + sec.max(0) as f32 * 0.1, r * 0.76, 0.0, r * 0.060, ink);
    if sec >= 0 {
        hand(sec as f32 * 6.0, r * 0.82, r * 0.16, r * 0.022, col(ORANGE));
    }
    disc(cx, cy, r * 0.055, col(ORANGE));
    disc(cx, cy, r * 0.022, face);
}

/// Draw widget `id`; false when it isn't one of the extras.
fn draw_extra(id: &str, c: &mut Cx) -> bool {
    match id {
        "clock" => x_clock(c),
        "flipclock" => x_flipclock(c),
        "calendar" => x_month(c),
        "agenda" => x_agenda(c),
        "system" => x_system(c),
        "battery" => x_power(c),
        "notes" => x_notes(c),
        "shortcuts" => x_launch(c),
        "analog" => x_analog(c),
        "worldclock" => x_world(c),
        "timer" => x_timer(c),
        "today" => x_today(c),
        "week" => x_week(c),
        "nextup" => x_nextup(c),
        "year" => x_year(c),
        "cpu" => x_load(c, 0, "CPU", CPU.get(), BLUE),
        "memory" => x_load(c, 1, "Memory", RAM.get(), GREEN),
        "gpu" => x_load(c, 2, "GPU", GPU.get(), VIOLET),
        "network" => x_network(c),
        "storage" => x_storage(c),
        "pc" => x_pc(c),
        "devinfo" => x_devinfo(c),
        "batteryring" => x_battery(c),
        "todo" => x_todo(c),
        "search" => x_search(c),
        "sticky" => x_sticky(c),
        "folders" => x_folders(c),
        "recent" => x_recent(c),
        "bin" => x_bin(c),
        "photo" => x_photo(c),
        "mini" => x_mini(c),
        "sound" => x_sound(c),
        "toggles" => x_toggles(c),
        "weather" => x_weather(c),
        "news" => x_news(c),
        "stocks" => x_stocks(c),
        "sports" => x_sports(c),
        "moon" => x_moon(c),
        "quote" => x_quote(c),
        "notifs" => x_notifs(c),
        _ => return false,
    }
    true
}

fn x_clock(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.wd() - 18.0;
    c.t(&wday(t.wDayOfWeek as i32, true).to_uppercase(), 11.5, BOLD, Al::L, [18.0, 14.0, 200.0, 31.0], c.accent());
    c.t(&TZ.borrow().clone(), 11.0, SEMI, Al::R, [200.0, 14.0, r, 31.0], c.pal.sub);
    // Hours and minutes large, seconds and AM/PM small behind them.
    let shown = TIME.borrow().clone();
    let (main, tail) = match shown.split_once(' ') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (shown, String::new()),
    };
    let f = wf(54.0 * c.fscale, THIN, Al::L);
    text(&main, f.as_ref(), sf(15.0), sf(30.0), c.w - sf(40.0), sf(98.0), c.pal.text, 1.0);
    if !tail.is_empty() {
        let x = 15.0 + measure_text(&main, f.as_ref()) / sf(1.0) + 6.0;
        c.t(&tail, 16.0, REG, Al::L, [x, 66.0, r, 90.0], c.pal.sub);
    }
    c.t(&format!("{} {}, {}", &month(t.wMonth as i32), t.wDay, t.wYear), 13.0, REG, Al::L, [18.0, 104.0, r, 124.0], c.pal.sub);
    c.bg = Some("app:clock".into());
}

/// Self-terminating mechanical split-flap animation state (300ms burst on digit change -> 0% idle CPU between flips).
#[derive(Clone, Copy)]
struct FlipAnimState {
    inited: bool,
    prev: [i32; 3],
    curr: [i32; 3],
    t0: [u64; 3],
    timer_id: usize,
}

impl FlipAnimState {
    const fn new() -> Self {
        Self { inited: false, prev: [0; 3], curr: [0; 3], t0: [0; 3], timer_id: 0 }
    }
}

const FLIP_DUR_MS: f32 = 300.0;
static FLIP_ANIM: SyncCell<Cell<FlipAnimState>> = SyncCell::new(Cell::new(FlipAnimState::new()));

unsafe extern "system" fn flip_anim_tick(_: HWND, _: u32, id: usize, _: u32) {
    let now = windows::Win32::System::SystemInformation::GetTickCount64();
    let mut fa = FLIP_ANIM.get();
    let active = fa.t0.iter().any(|&t| t != 0 && now.saturating_sub(t) < FLIP_DUR_MS as u64 + 20);
    invalidate_widget_by_id("flipclock");
    if !active || QUITTING.get() {
        let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(None, id);
        fa.timer_id = 0;
        fa.t0 = [0; 3];
        FLIP_ANIM.set(fa);
    }
}

fn flip_kick_timer() {
    let mut fa = FLIP_ANIM.get();
    if fa.timer_id == 0 {
        let id = unsafe { windows::Win32::UI::WindowsAndMessaging::SetTimer(None, 0, 16, Some(flip_anim_tick)) };
        fa.timer_id = id;
        FLIP_ANIM.set(fa);
    }
}

/// Mechanical split-flap Flip Clock widget with smooth 300ms 3D fold animation on digit change (0% idle CPU between flips).
fn x_flipclock(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let st = c.style;
    let hd = c.h / sf(1.0);
    let wd = c.wd();
    let show_sec = st.flip_seconds;
    let show_date = st.flip_date;
    let (h_num, ampm) = if st.flip_24h {
        (t.wHour as i32, "")
    } else {
        let h12 = if t.wHour % 12 == 0 { 12 } else { (t.wHour % 12) as i32 };
        (h12, if t.wHour < 12 { "AM" } else { "PM" })
    };
    let nums = [h_num, t.wMinute as i32, t.wSecond as i32];
    let now_ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let mut anim_p = [1.0f32; 3];
    let mut old_nums = nums;

    if !c.preview {
        let mut fa = FLIP_ANIM.get();
        if !fa.inited {
            fa.inited = true;
            fa.prev = nums;
            fa.curr = nums;
            fa.t0 = [0; 3];
            FLIP_ANIM.set(fa);
        } else {
            let mut started = false;
            let lim = if show_sec { 3 } else { 2 };
            for i in 0..lim {
                if nums[i] != fa.curr[i] {
                    fa.prev[i] = fa.curr[i];
                    fa.curr[i] = nums[i];
                    fa.t0[i] = now_ms;
                    started = true;
                }
                if fa.t0[i] != 0 {
                    let el = now_ms.saturating_sub(fa.t0[i]) as f32;
                    if el < FLIP_DUR_MS {
                        let lin = (el / FLIP_DUR_MS).clamp(0.0, 1.0);
                        // Smooth ease-in-out cubic for crisp physical flap momentum
                        anim_p[i] = if lin < 0.5 { 4.0 * lin * lin * lin } else { 1.0 - (-2.0 * lin + 2.0).powi(3) * 0.5 };
                        old_nums[i] = fa.prev[i];
                    } else {
                        fa.t0[i] = 0;
                    }
                }
            }
            if started && aether_core::anim::is_enabled() {
                FLIP_ANIM.set(fa);
                flip_kick_timer();
            } else {
                FLIP_ANIM.set(fa);
            }
        }
    }

    let acc = c.accent();
    let (card_top, card_bot, digit_col, seam_col) = match st.flip_style {
        1 => (col(0xF6F7FB), col(0xE8EBF2), c.style.text_rgb.map(col).unwrap_or_else(|| col(0x181B24)), rgba(0, 0, 0, 0.16)),
        2 => (fade(acc, 0.88), fade(acc, 0.72), c.style.text_rgb.map(col).unwrap_or_else(|| col(0xFFFFFF)), rgba(0, 0, 0, 0.30)),
        _ => (col(0x252933), col(0x1B1E26), c.style.text_rgb.map(col).unwrap_or_else(|| col(0xF8FAFC)), rgba(0, 0, 0, 0.58)),
    };
    let n_cards: usize = if show_sec { 3 } else { 2 };
    let pad_x = 14.0;
    let gap = 10.0;
    let top_y = if show_date { 14.0 } else { 18.0 };
    let bot_reserve = if show_date { 30.0 } else { 16.0 };
    let ch = (hd - top_y - bot_reserve).max(68.0);
    let cw = (wd - pad_x * 2.0 - gap * (n_cards - 1) as f32) / n_cards as f32;
    let digit_dip = ((ch * 0.54).min(cw * 0.56)).clamp(24.0, 62.0);
    let fmt_d = |v: i32| format!("{v:02}");

    for i in 0..n_cards {
        let new_s = fmt_d(nums[i]);
        let old_s = fmt_d(old_nums[i]);
        let p = if aether_core::anim::is_enabled() { anim_p[i] } else { 1.0 };
        let x0 = pad_x + i as f32 * (cw + gap);
        let mid_y = top_y + ch * 0.5;
        let r_px = sf(10.0);
        let x0p = sf(x0);
        let x1p = sf(x0 + cw);
        let y0p = sf(top_y);
        let y1p = sf(top_y + ch);
        let myp = sf(mid_y);

        // Soft drop shadow directly behind each mechanical flip tile
        if st.shadow {
            fill_rr(x0p, sf(top_y + 3.0), x1p, sf(top_y + ch + 4.5), r_px, rgba(0, 0, 0, 0.36), 1.0);
        }
        // Static base halves: top always shows `new_s` (revealed as top flap folds), bottom shows `old_s` until p >= 0.5.
        fill_rr(x0p, y0p, x1p, y1p, r_px, card_bot, 1.0);
        fill_rr(x0p, y0p, x1p, myp, r_px, card_top, 1.0);
        fill_rr(x0p, sf(mid_y - 3.0), x1p, myp, 0.0, card_top, 1.0);
        // Subtle top bevel highlight rim
        fill_rr(x0p + sf(6.0), y0p + sf(1.0), x1p - sf(6.0), y0p + sf(2.0), sf(0.5), rgba(255, 255, 255, if st.flip_style == 1 { 0.85 } else { 0.12 }), 1.0);

        if p >= 0.999 {
            c.t(&new_s, digit_dip, BOLD, Al::C, [x0, top_y + 2.0, x0 + cw, top_y + ch - 2.0], digit_col);
        } else {
            // Static top half = new digit; static bottom half = old digit
            let draw_clipped = |clip_t: f32, clip_b: f32, txt: &str| {
                let rt_opt = RT.borrow().clone();
                if let Some(rt) = rt_opt {
                    unsafe { rt.PushAxisAlignedClip(&rf(x0p, clip_t, x1p, clip_b), D2D1_ANTIALIAS_MODE_ALIASED) };
                    c.t(txt, digit_dip, BOLD, Al::C, [x0, top_y + 2.0, x0 + cw, top_y + ch - 2.0], digit_col);
                    unsafe { rt.PopAxisAlignedClip() };
                }
            };
            draw_clipped(y0p, myp, &new_s);
            draw_clipped(myp, y1p, &old_s);

            // Dynamic folding flap via hardware Direct2D vertical scale transform anchored at `mid_y`
            let rt_opt = RT.borrow().clone();
            if let Some(rt) = rt_opt {
                let mut prev_xf = windows_numerics::Matrix3x2::identity();
                unsafe { rt.GetTransform(&mut prev_xf) };
                if p < 0.5 {
                    let sy = (1.0 - p * 2.0).max(0.04);
                    let m = windows_numerics::Matrix3x2 {
                        M11: 1.0, M12: 0.0,
                        M21: 0.0, M22: sy,
                        M31: 0.0, M32: myp * (1.0 - sy),
                    };
                    unsafe {
                        rt.SetTransform(&(m * prev_xf));
                        rt.PushAxisAlignedClip(&rf(x0p, y0p, x1p, myp), D2D1_ANTIALIAS_MODE_ALIASED);
                    }
                    fill_rr(x0p, y0p, x1p, myp, r_px, card_top, 1.0);
                    fill_rr(x0p, sf(mid_y - 3.0), x1p, myp, 0.0, card_top, 1.0);
                    c.t(&old_s, digit_dip, BOLD, Al::C, [x0, top_y + 2.0, x0 + cw, top_y + ch - 2.0], digit_col);
                    fill_rr(x0p, y0p, x1p, myp, r_px, rgba(0, 0, 0, p * 0.65), 1.0);
                    unsafe {
                        rt.PopAxisAlignedClip();
                        rt.SetTransform(&prev_xf);
                    }
                } else {
                    let sy = ((p - 0.5) * 2.0).max(0.04);
                    let m = windows_numerics::Matrix3x2 {
                        M11: 1.0, M12: 0.0,
                        M21: 0.0, M22: sy,
                        M31: 0.0, M32: myp * (1.0 - sy),
                    };
                    // Cast soft shadow onto lower static half as the new flap lands
                    fill_rr(x0p, myp, x1p, y1p, r_px, rgba(0, 0, 0, (1.0 - sy) * 0.28), 1.0);
                    unsafe {
                        rt.SetTransform(&(m * prev_xf));
                        rt.PushAxisAlignedClip(&rf(x0p, myp, x1p, y1p), D2D1_ANTIALIAS_MODE_ALIASED);
                    }
                    fill_rr(x0p, y0p, x1p, y1p, r_px, card_bot, 1.0);
                    c.t(&new_s, digit_dip, BOLD, Al::C, [x0, top_y + 2.0, x0 + cw, top_y + ch - 2.0], digit_col);
                    fill_rr(x0p, myp, x1p, y1p, r_px, rgba(255, 255, 255, (1.0 - sy) * 0.14), 1.0);
                    unsafe {
                        rt.PopAxisAlignedClip();
                        rt.SetTransform(&prev_xf);
                    }
                }
            }
        }

        // Recessed mechanical split seam + dual accent hinge pins
        fill_rr(x0p, sf(mid_y - 1.0), x1p, sf(mid_y + 1.0), 0.0, seam_col, 1.0);
        fill_rr(sf(x0 + 2.5), sf(mid_y - 4.5), sf(x0 + 5.5), sf(mid_y + 4.5), sf(1.2), acc, 0.90);
        fill_rr(sf(x0 + cw - 5.5), sf(mid_y - 4.5), sf(x0 + cw - 2.5), sf(mid_y + 4.5), sf(1.2), acc, 0.90);
        if i == 0 && !ampm.is_empty() {
            c.t(ampm, 9.5, BOLD, Al::L, [x0 + 7.0, top_y + 5.0, x0 + cw - 6.0, top_y + 18.0], acc);
        }
    }
    if show_date {
        let date_s = format!(
            "{} \u{00B7} {} {}, {}",
            wday(t.wDayOfWeek as i32, true),
            month(t.wMonth as i32),
            t.wDay,
            t.wYear
        );
        c.t(&date_s, 11.5, SEMI, Al::C, [12.0, hd - 24.0, wd - 12.0, hd - 6.0], c.pal.sub);
    }
    c.bg = Some("app:clock".into());
}

/// Quick Search bar widget on the desktop (launches AetherRS Search on click).
fn x_search(c: &mut Cx) {
    let wd = c.wd();
    let hd = c.h / sf(1.0);
    let acc = c.accent();
    let cy = hd * 0.5;
    disc(sf(28.0), sf(cy), sf(14.0), fade(acc, 0.18));
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), sf(28.0), sf(cy), sf(9.0), acc, 1.0);
    c.t("Search apps, files, settings...", 13.0, REG, Al::L, [50.0, 0.0, wd - 16.0, hd], c.pal.sub);
    c.bg = Some("app:search".into());
}

/// Developer Information widget (OS build, live CPU/RAM, uptime, quick developer tools).
fn x_devinfo(c: &mut Cx) {
    let wd = c.wd();
    let acc = c.accent();
    c.t("DEVELOPER", 11.0, BOLD, Al::L, [16.0, 12.0, wd - 90.0, 28.0], acc);
    c.t(crate::version::VERSION, 11.0, SEMI, Al::R, [wd - 90.0, 12.0, wd - 16.0, 28.0], c.pal.sub);
    let cpu = CPU.get().max(0.0);
    let ram = RAM.get().max(0.0);
    let mins = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 60_000;
    let up = format!("{}h {:02}m", mins / 60, mins % 60);
    let arch = std::env::consts::ARCH;
    c.t(&format!("CPU {:.0}%  \u{00B7}  RAM {:.0}%  \u{00B7}  {arch}", cpu, ram), 13.5, SEMI, Al::L, [16.0, 36.0, wd - 16.0, 58.0], c.pal.text);
    c.t(&format!("Uptime {up}  \u{00B7}  Build {}", crate::version::BUILD_NUM), 11.5, REG, Al::L, [16.0, 60.0, wd - 16.0, 80.0], c.pal.sub);
    let btns = [("Terminal", "app:terminal"), ("Task Mgr", "app:taskmgr"), ("Settings", "app:settings")];
    let bw = (wd - 32.0 - 12.0) / 3.0;
    for (i, (lbl, act)) in btns.iter().enumerate() {
        let x0 = 16.0 + i as f32 * (bw + 6.0);
        let r = rf(sf(x0), sf(94.0), sf(x0 + bw), sf(130.0));
        fill_rr(r.left, r.top, r.right, r.bottom, sf(9.0), fade(acc, 0.16), 1.0);
        c.t(lbl, 11.5, SEMI, Al::C, [x0, 94.0, x0 + bw, 130.0], c.pal.text);
        c.hit(r, *act);
    }
}

/// The month grid. Row height and header match `base_size_for_id`; arrows and title are clicked through `CAL_*`.
fn x_month(c: &mut Cx) {
    let (y, m) = cal_month();
    let r = c.wd() - 16.0;
    c.t(&month(m as i32), 15.0, BOLD, Al::L, [18.0, 11.0, 160.0, 35.0], c.accent());
    let mw = measure_text(&month(m as i32), wf(15.0, BOLD, Al::L).as_ref()) / sf(1.0);
    c.t(&y.to_string(), 15.0, REG, Al::L, [18.0 + mw + 6.0, 11.0, r - 64.0, 35.0], c.pal.sub);
    CAL_HEAD.set(rf(sf(16.0), sf(8.0), c.w - sf(80.0), sf(38.0)));
    for (cell, l, g) in [(&CAL_PREV, r - 54.0, 0xE76Bu16), (&CAL_NEXT, r - 24.0, 0xE76C)] {
        cell.set(rf(sf(l), sf(10.0), sf(l + 26.0), sf(36.0)));
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(l + 13.0), sf(23.0), sf(9.0), c.pal.sub, 1.0);
    }
    let cw = (c.wd() - 24.0) / 7.0;
    for i in 0..7 {
        let cx = 12.0 + cw * (i as f32 + 0.5);
        c.t(&wday_letter(i), 10.5, SEMI, Al::C, [cx - 16.0, 42.0, cx + 16.0, 60.0], c.pal.sub);
    }
    let now = unsafe { GetLocalTime() };
    let first = first_dow(y, m);
    for d in 1..=days_in(y, m) {
        let cell = first + d - 1;
        let (row, dow) = (cell / 7, cell % 7);
        let (cx, cy) = (12.0 + cw * (dow as f32 + 0.5), 64.0 + row as f32 * 26.0 + 13.0);
        let today = (now.wYear as i32, now.wMonth as i32, now.wDay as i32) == (y, m, d);
        if today {
            disc(sf(cx), sf(cy), sf(12.0), c.accent());
        } else if super::calendar_sync::has_events_on(y, m as u8, d as u8) {
            disc(sf(cx), sf(cy + 11.0), sf(1.7), c.tint(BLUE));
        }
        let ink = if today { col(0xFFFFFF) } else if dow == 0 || dow == 6 { c.pal.sub } else { c.pal.text };
        c.t(&d.to_string(), 12.0, if today { BOLD } else { REG }, Al::C, [cx - 16.0, cy - 11.0, cx + 16.0, cy + 11.0], ink);
    }
}

fn x_agenda(c: &mut Cx) {
    let feeds = super::calendar_sync::feed_count();
    let hh = c.h / sf(1.0);
    let small = c.wd() < 200.0;
    let r = c.wd() - 15.0;
    let rows = (((hh - 46.0) / 40.0).floor() as usize).max(1);
    let list = super::calendar_sync::upcoming_list(rows);
    c.t("Upcoming", 14.0, BOLD, Al::L, [16.0, 11.0, r - 30.0, 31.0], c.accent());
    if !small {
        glyph(0xE72C, TF_GLYPH_SM.borrow().as_ref(), sf(r - 9.0), sf(21.0), sf(9.0), c.pal.sub, 1.0);
        c.hit(rf(sf(r - 24.0), sf(6.0), c.w, sf(36.0)), "cmd:calendar_sync");
    }
    if list.is_empty() {
        let msg = if small { "Nothing planned" } else { "No upcoming events today or tomorrow" };
        c.t(msg, 12.5, REG, Al::L, [16.0, 42.0, r, 62.0], c.pal.sub);
        let b = rf(sf(16.0), sf(74.0), sf(if small { r } else { 156.0 }), sf(104.0));
        fill_rr(b.left, b.top, b.right, b.bottom, sf(15.0), c.pal.chip, 1.0);
        text("Calendar settings", wf(12.0, SEMI, Al::C).as_ref(), b.left, b.top, b.right, b.bottom, c.pal.text, 1.0);
        c.hit(b, "cmd:cal_feeds");
        return;
    }
    for (i, (e, today)) in list.iter().enumerate() {
        let y = 40.0 + i as f32 * 40.0;
        fill_rr(sf(16.0), sf(y), sf(19.0), sf(y + 33.0), sf(1.5), col(if *today { RED } else { BLUE }), 1.0);
        let join = e.meeting_url.is_some() && !small;
        let right = if join { r - 58.0 } else { r };
        c.t(crate::lang::keep(&e.title), 12.5, SEMI, Al::L, [26.0, y - 1.0, right, y + 17.0], c.pal.text);
        let when = if *today { e.time_label() } else { format!("Tomorrow, {}", e.time_label()) };
        c.t(&when, 11.0, REG, Al::L, [26.0, y + 16.0, right, y + 33.0], c.pal.sub);
        if let (true, Some(u)) = (join, &e.meeting_url) {
            let b = rf(sf(r - 52.0), sf(y + 4.0), sf(r), sf(y + 28.0));
            fill_rr(b.left, b.top, b.right, b.bottom, sf(12.0), col(GREEN), 1.0);
            text("Join", wf(11.5, SEMI, Al::C).as_ref(), b.left, b.top, b.right, b.bottom, col(0xFFFFFF), 1.0);
            c.hit(b, format!("open:{u}"));
        }
    }
    c.bg = Some("wx:calendar".into());
}

fn x_system(c: &mut Cx) {
    c.t("System", 12.0, SEMI, Al::L, [18.0, 11.0, 200.0, 28.0], c.pal.text);
    let cw = (c.wd() - 24.0) / 3.0;
    for (i, (name, v, k)) in [("CPU", CPU.get(), BLUE), ("Memory", RAM.get(), GREEN), ("GPU", GPU.get(), VIOLET)].into_iter().enumerate() {
        let cx = 12.0 + cw * (i as f32 + 0.5);
        gauge(sf(cx), sf(68.0), sf(28.0), v.max(0.0) / 100.0, sf(6.0), c.tint(k));
        let shown = if v < 0.0 { "…".into() } else { format!("{v:.0}%") };
        c.t(&shown, 14.0, SEMI, Al::C, [cx - 28.0, 57.0, cx + 28.0, 79.0], c.pal.text);
        c.t(name, 11.0, REG, Al::C, [cx - 40.0, 104.0, cx + 40.0, 121.0], c.pal.sub);
    }
}

fn x_power(c: &mut Cx) {
    let has = HAS_BAT.get() && BAT.get() >= 0;
    let pct = if has { BAT.get().clamp(0, 100) } else { 100 };
    let chg = CHARGING.get();
    let k = col(if !has || chg || pct > 20 { GREEN } else if pct > 10 { ORANGE } else { RED });
    let mid = c.h / sf(1.0) / 2.0;
    gauge(sf(62.0), sf(mid), sf(38.0), pct as f32 / 100.0, sf(8.0), k);
    glyph(if has { 0xE83F } else { 0xE7E8 }, TF_GLYPH_LG.borrow().as_ref(), sf(62.0), sf(mid), sf(26.0), c.pal.text, 1.0);
    let r = c.wd() - 14.0;
    let main = if has { format!("{pct}%") } else { "AC power".into() };
    c.t(&main, if has { 32.0 } else { 22.0 }, SEMI, Al::L, [122.0, mid - 36.0, r, mid + 4.0], c.pal.text);
    let sub = if !has { "No battery" } else if chg { "Charging" } else { "On battery" };
    c.t(sub, 12.5, REG, Al::L, [122.0, mid + 6.0, r, mid + 26.0], c.pal.sub);
    c.bg = Some("open:ms-settings:powersleep".into());
}

fn x_notes(c: &mut Cx) {
    let lines = read_notes_lines();
    let r = c.wd() - 16.0;
    c.t("Notes", 14.0, BOLD, Al::L, [16.0, 11.0, r, 31.0], c.accent());
    if lines.is_empty() {
        c.t("Click to write something down", 12.5, REG, Al::L, [16.0, 42.0, r, 62.0], c.pal.sub);
    }
    let rows = (((c.h / sf(1.0)) - 44.0) / 28.0).floor().max(1.0) as usize;
    for (i, l) in lines.iter().take(rows).enumerate() {
        let y = 38.0 + i as f32 * 28.0;
        c.t(l, 12.5, if i == 0 { SEMI } else { REG }, Al::L, [16.0, y, r, y + 26.0], c.pal.text);
        if i + 1 < lines.len().min(rows) {
            fill_rr(sf(16.0), sf(y + 27.0), c.w - sf(16.0), sf(y + 27.0) + 1.0, 0.0, fade(c.pal.text, 0.10), 1.0);
        }
    }
    c.bg = Some("cmd:edit_notes".into());
}

fn x_launch(c: &mut Cx) {
    const A: [(&str, u16, u32, &str); 6] = [
        ("Files", 0xE8B7, BLUE, "app:files"),
        ("Search", 0xE721, TEAL, "app:search"),
        ("Tasks", 0xE9D9, GREEN, "app:taskmgr"),
        ("Settings", 0xE713, 0x8E8E93, "app:settings"),
        ("Snip", 0xE7C5, VIOLET, "app:snip"),
        ("Terminal", 0xE756, 0x48484A, "app:terminal"),
    ];
    let cw = (c.wd() - 20.0) / 3.0;
    for (i, (name, g, tint, act)) in A.iter().enumerate() {
        let cx = 10.0 + cw * ((i % 3) as f32 + 0.5);
        let y = 14.0 + (i / 3) as f32 * 66.0;
        fill_rr(sf(cx - 18.0), sf(y), sf(cx + 18.0), sf(y + 36.0), sf(10.0), col(*tint), 1.0);
        glyph(*g, TF_GLYPH.borrow().as_ref(), sf(cx), sf(y + 18.0), sf(11.0), col(0xFFFFFF), 1.0);
        c.t(name, 10.5, REG, Al::C, [cx - cw / 2.0, y + 38.0, cx + cw / 2.0, y + 54.0], c.pal.text);
        c.hit(rf(sf(cx - cw / 2.0), sf(y - 4.0), sf(cx + cw / 2.0), sf(y + 58.0)), *act);
    }
}

fn x_analog(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.w.min(c.h) / 2.0 - sf(12.0);
    let sec = if c.preview { 36 } else { t.wSecond as i32 };
    clock_face(c.w / 2.0, c.h / 2.0, r, t.wHour as i32, t.wMinute as i32, sec, false);
    c.bg = Some("app:clock".into());
}

fn world_cities() -> Vec<crate::places::Place> {
    (0..4)
        .filter_map(|i| {
            let set = super::core_c1::ini_string("widgets", &format!("clock{}", i + 1), wl::WORLD_DEFAULT[i], 200);
            crate::places::resolve(&set).or_else(|| crate::places::resolve(wl::WORLD_DEFAULT[i]))
        })
        .collect()
}

fn x_world(c: &mut Cx) {
    let cw = c.w / 4.0;
    for (i, city) in world_cities().into_iter().enumerate() {
        let cx = cw * (i as f32 + 0.5);
        let Some((h, m, day)) = zone_time(&city.zone) else { continue };
        clock_face(cx, sf(54.0), sf(30.0), h, m, -1, !(6..18).contains(&h));
        let (l, r) = ((cx - cw / 2.0) / sf(1.0) + 2.0, (cx + cw / 2.0) / sf(1.0) - 2.0);
        c.t(crate::lang::keep(&city.name), 11.5, SEMI, Al::C, [l, 91.0, r, 107.0], c.pal.text);
        c.t(&clock_text(h, m), 11.0, REG, Al::C, [l, 106.0, r, 121.0], c.pal.text);
        let d = match day {
            0 => "Today",
            1.. => "Tomorrow",
            _ => "Yesterday",
        };
        c.t(d, 10.0, REG, Al::C, [l, 121.0, r, 136.0], c.pal.sub);
    }
    c.bg = Some("app:clock".into());
}

fn x_timer(c: &mut Cx) {
    let (st, left, total) = super::hooks::focus_view();
    let (cx, cy) = (c.w / 2.0, sf(64.0));
    let phase = super::hooks::focus_phase();
    let tint = c.tint(if phase == crate::focus::Phase::Work { ORANGE } else { TEAL });
    let part = if st == 0 { 1.0 } else { left as f32 / total as f32 };
    gauge(cx, cy, sf(43.0), part, sf(6.5), if st == 2 { fade(tint, 0.6) } else { tint });
    let mid = c.wd() / 2.0;
    c.t(&format!("{}:{:02}", left / 60, left % 60), 22.0, SEMI, Al::C, [mid - 40.0, 47.0, mid + 40.0, 75.0], c.pal.text);
    let state = if st == 2 { "Paused" } else { phase.label() };
    c.t(state, 10.0, REG, Al::C, [mid - 36.0, 73.0, mid + 36.0, 87.0], c.pal.sub);
    for (i, (g, act)) in [(if st == 1 { 0xE769u16 } else { 0xE768 }, "wx:pm"), (if st == 0 { 0xE916 } else { 0xE71A }, "wx:pmreset")].into_iter().enumerate() {
        let x = cx + if i == 0 { -sf(24.0) } else { sf(24.0) };
        let y = sf(129.0);
        disc(x, y, sf(13.0), if i == 0 { tint } else { fade(c.pal.text, 0.12) });
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(9.0), if i == 0 { col(0xFFFFFF) } else { c.pal.text }, 1.0);
        c.hit(rf(x - sf(18.0), y - sf(16.0), x + sf(18.0), y + sf(18.0)), act);
    }
}

/// Today's date and the first thing that is still ahead.
fn x_today(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.wd() - 14.0;
    c.t(&wday(t.wDayOfWeek as i32, true).to_uppercase(), 11.5, BOLD, Al::L, [15.0, 12.0, r, 28.0], c.accent());
    c.t(&t.wDay.to_string(), 46.0, THIN, Al::L, [13.0, 24.0, r, 82.0], c.pal.text);
    let next = super::calendar_sync::upcoming_list(1).into_iter().find(|(_, today)| *today).map(|(e, _)| e);
    match next {
        Some(e) => {
            fill_rr(sf(15.0), sf(93.0), sf(18.0), sf(131.0), sf(1.5), col(RED), 1.0);
            c.t(crate::lang::keep(&e.title), 12.0, SEMI, Al::L, [24.0, 92.0, r, 110.0], c.pal.text);
            c.t(&e.time_label(), 11.0, REG, Al::L, [24.0, 109.0, r, 127.0], c.pal.sub);
        }
        None => c.t("No events today", 11.5, REG, Al::L, [15.0, 110.0, r, 128.0], c.pal.sub),
    }
    c.bg = Some("wx:calendar".into());
}

fn x_week(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let today = wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    c.t(&month(t.wMonth as i32), 13.0, BOLD, Al::L, [16.0, 11.0, 200.0, 29.0], c.accent());
    let cw = (c.wd() - 24.0) / 7.0;
    for i in 0..7 {
        let (y, m, d) = civil_from_days(today + i);
        let cx = 12.0 + cw * (i as f32 + 0.5);
        let wd = (t.wDayOfWeek as i32 + i as i32).rem_euclid(7);
        let weekend = wd == 0 || wd == 6;
        c.t(&wday_letter(wd), 10.5, SEMI, Al::C, [cx - 18.0, 33.0, cx + 18.0, 47.0], c.pal.sub);
        if i == 0 {
            disc(sf(cx), sf(61.0), sf(13.0), c.accent());
        }
        let ink = if i == 0 { col(0xFFFFFF) } else if weekend { c.pal.sub } else { c.pal.text };
        c.t(&d.to_string(), 13.5, if i == 0 { BOLD } else { REG }, Al::C, [cx - 18.0, 50.0, cx + 18.0, 72.0], ink);
        if super::calendar_sync::has_events_on(y, m as u8, d as u8) {
            disc(sf(cx), sf(79.0), sf(1.9), c.pal.sub);
        }
    }
    let list = super::calendar_sync::upcoming_list(2);
    if list.is_empty() {
        c.t("Nothing planned for today or tomorrow", 11.5, REG, Al::L, [16.0, 100.0, c.wd() - 14.0, 120.0], c.pal.sub);
    }
    for (i, (e, is_today)) in list.iter().enumerate() {
        let y = 91.0 + i as f32 * 24.0;
        fill_rr(sf(16.0), sf(y + 2.0), sf(19.0), sf(y + 18.0), sf(1.5), col(if *is_today { RED } else { BLUE }), 1.0);
        c.t(crate::lang::keep(&e.title), 12.0, SEMI, Al::L, [25.0, y, c.wd() - 108.0, y + 20.0], c.pal.text);
        let when = if *is_today { e.time_label() } else { format!("Tomorrow {}", e.time_label()) };
        c.t(&when, 11.0, REG, Al::R, [c.wd() - 106.0, y, c.wd() - 14.0, y + 20.0], c.pal.sub);
    }
    c.bg = Some("wx:calendar".into());
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m, d)
}

fn x_nextup(c: &mut Cx) {
    let r = c.wd() - 14.0;
    c.t("UP NEXT", 11.0, BOLD, Al::L, [15.0, 12.0, r, 28.0], c.accent());
    match super::calendar_sync::next_imminent() {
        Some((e, min)) => {
            c.t(&wl::until_text(min), 19.0, SEMI, Al::L, [15.0, 32.0, r, 58.0], c.pal.text);
            text_wrap(crate::lang::keep(&e.title), wf(12.5, SEMI, Al::L).as_ref(), sf(15.0), sf(66.0), sf(r), sf(102.0), c.pal.text, 1.0);
            c.t(&e.time_label(), 11.0, REG, Al::L, [15.0, 112.0, r, 130.0], c.pal.sub);
            c.bg = Some(e.meeting_url.map_or("wx:calendar".into(), |u| format!("open:{u}")));
        }
        None => {
            glyph(0xE73E, TF_GLYPH_LG.borrow().as_ref(), sf(31.0), sf(58.0), sf(26.0), col(VIOLET), 1.0);
            c.t("All clear", 17.0, SEMI, Al::L, [15.0, 82.0, r, 106.0], c.pal.text);
            c.t("Next 3 hours", 11.0, REG, Al::L, [15.0, 106.0, r, 124.0], c.pal.sub);
            c.bg = Some("wx:calendar".into());
        }
    }
}

/// One dot per day of the year.
fn x_year(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let (day, all) = wl::year_progress(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    let r = c.wd() - 16.0;
    c.t(&t.wYear.to_string(), 14.0, BOLD, Al::L, [16.0, 11.0, 120.0, 31.0], c.pal.text);
    c.t(&format!("{}% · {} days left", (day * 100) / all, all - day), 11.5, REG, Al::R, [110.0, 11.0, r, 31.0], c.pal.sub);
    let cols = 37;
    let (gx, gy) = ((c.wd() - 32.0) / cols as f32, 10.0);
    for i in 0..all {
        let (x, y) = (16.0 + gx * ((i % cols) as f32 + 0.5), 42.0 + gy * ((i / cols) as f32 + 0.5));
        let (rr, k) = if i + 1 == day { (3.4, c.acc) } else if i + 1 < day { (2.5, fade(c.pal.text, 0.75)) } else { (2.5, fade(c.pal.text, 0.16)) };
        disc(sf(x), sf(y), sf(rr), k);
    }
}

fn x_load(c: &mut Cx, which: usize, name: &str, now: f32, tint: u32) {
    let k = c.tint(tint);
    let r = c.wd() - 14.0;
    c.t(name, 12.0, SEMI, Al::L, [15.0, 12.0, r, 29.0], k);
    let shown = if now < 0.0 { "…".to_string() } else { format!("{now:.0}%") };
    c.t(&shown, 32.0, SEMI, Al::L, [14.0, 27.0, r, 67.0], c.pal.text);
    let mut v = hist(which);
    if c.preview && v.len() < 8 {
        v = (0..HIST_LEN).map(|i| 34.0 + 22.0 * (i as f32 * 0.42).sin() + 9.0 * (i as f32 * 1.3).cos()).collect();
    }
    graph([sf(15.0), sf(76.0), c.w - sf(15.0), c.h - sf(15.0)], &v, 100.0, k);
    c.bg = Some("app:taskmgr".into());
}

/// Small network card: both speeds, one above the other.
fn x_network_small(c: &mut Cx) {
    let last = |v: Vec<f32>, demo: f32| v.last().copied().or(c.preview.then_some(demo)).map_or("…".to_string(), wl::speed_text);
    c.t("Network", 12.0, SEMI, Al::L, [15.0, 12.0, 136.0, 29.0], c.pal.text);
    for (i, (v, g, tint, lab)) in [(last(hist(3), 9.0e5), 0xE74Bu16, TEAL, "Download"), (last(hist(4), 2.0e5), 0xE74A, VIOLET, "Upload")].into_iter().enumerate() {
        let y = 40.0 + i as f32 * 48.0;
        disc(sf(28.0), sf(y + 18.0), sf(13.0), fade(col(tint), 0.22));
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(28.0), sf(y + 18.0), sf(8.0), col(tint), 1.0);
        c.t(&v, 14.0, SEMI, Al::L, [48.0, y + 1.0, 142.0, y + 20.0], c.pal.text);
        c.t(lab, 10.5, REG, Al::L, [48.0, y + 19.0, 142.0, y + 34.0], c.pal.sub);
    }
    c.bg = Some("open:ms-settings:network".into());
}

fn x_network(c: &mut Cx) {
    if c.wd() < 200.0 {
        return x_network_small(c);
    }
    let (mut rx, mut tx) = (hist(3), hist(4));
    if c.preview && rx.len() < 8 {
        rx = (0..HIST_LEN).map(|i| 9.0e5 + 6.0e5 * (i as f32 * 0.35).sin()).collect();
        tx = (0..HIST_LEN).map(|i| 2.2e5 + 1.2e5 * (i as f32 * 0.5).cos()).collect();
    }
    let r = c.wd() - 16.0;
    let mid = c.wd() / 2.0;
    c.t("Network", 12.0, SEMI, Al::L, [16.0, 11.0, r, 28.0], c.pal.text);
    let last = |v: &[f32]| v.last().map_or("…".to_string(), |b| wl::speed_text(*b));
    let ssid = SSID.borrow().clone();
    let via = match NET.get() {
        NET_WIFI | NET_BOTH if !ssid.is_empty() => ssid,
        NET_WIFI => "Wi-Fi".into(),
        NET_ETH | NET_BOTH => "Ethernet".into(),
        _ => "Offline".into(),
    };
    c.t(&via, 11.0, REG, Al::R, [110.0, 11.0, r, 28.0], c.pal.sub);
    for (i, (v, g, tint, lab)) in [(&rx, 0xE74Bu16, TEAL, "Download"), (&tx, 0xE74A, VIOLET, "Upload")].into_iter().enumerate() {
        let l = if i == 0 { 16.0 } else { mid + 8.0 };
        let k = c.tint(tint);
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(l + 6.0), sf(47.0), sf(9.0), k, 1.0);
        c.t(&last(v), 15.0, SEMI, Al::L, [l + 17.0, 36.0, l + mid - 26.0, 58.0], c.pal.text);
        c.t(lab, 10.0, REG, Al::L, [l, 57.0, l + mid - 26.0, 71.0], c.pal.sub);
        let max = v.iter().copied().fold(64.0 * 1024.0, f32::max) * 1.15;
        graph([sf(l), sf(76.0), sf(l + mid - 24.0), c.h - sf(15.0)], v, max, k);
    }
    c.bg = Some("open:ms-settings:network".into());
}

fn x_storage(c: &mut Cx) {
    feed_want(Feed::Drives);
    let drives = extra().drives.clone();
    let r = c.wd() - 16.0;
    c.t("Storage", 12.0, SEMI, Al::L, [16.0, 11.0, r, 28.0], c.pal.text);
    let n = drives.len().clamp(1, 3);
    let gap = if n == 1 { 0.0 } else { 34.0 };
    for (i, d) in drives.iter().take(3).enumerate() {
        let y = if n == 1 { 58.0 } else { 34.0 + i as f32 * gap + if n == 2 { 12.0 } else { 0.0 } };
        let used = 1.0 - d.free as f32 / d.total as f32;
        let k = col(if used > 0.92 { RED } else if used > 0.80 { ORANGE } else { BLUE });
        c.t(&format!("Disk {}", d.name), 11.5, SEMI, Al::L, [16.0, y, 130.0, y + 16.0], c.pal.text);
        c.t(&format!("{} free of {}", wl::size_text(d.free), wl::size_text(d.total)), 10.5, REG, Al::R, [100.0, y, r, y + 16.0], c.pal.sub);
        let (l, rr, t) = (sf(16.0), sf(r), sf(y + 19.0));
        fill_rr(l, t, rr, t + sf(6.0), sf(3.0), fade(c.pal.text, 0.12), 1.0);
        fill_rr(l, t, l + ((rr - l) * used).max(sf(6.0)), t + sf(6.0), sf(3.0), k, 1.0);
        c.hit(rf(l, sf(y - 2.0), rr, t + sf(10.0)), format!("wx:drive:{}", d.name));
    }
    c.bg = Some("app:cleanup".into());
}

fn x_pc(c: &mut Cx) {
    let r = c.wd() - 14.0;
    let up = tick_now() / 60_000;
    let (d, h, m) = (up / 1440, up / 60 % 24, up % 60);
    let main = if d > 0 { format!("{d}d {h}h") } else if h > 0 { format!("{h}h {m}m") } else { format!("{m} min") };
    disc(sf(29.0), sf(29.0), sf(14.0), c.accent());
    glyph(0xE977, TF_GLYPH.borrow().as_ref(), sf(29.0), sf(29.0), sf(10.0), col(0xFFFFFF), 1.0);
    c.t(&main, 21.0, SEMI, Al::L, [15.0, 54.0, r, 82.0], c.pal.text);
    c.t("since last restart", 11.0, REG, Al::L, [15.0, 81.0, r, 97.0], c.pal.sub);
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    c.t(&name, 11.5, SEMI, Al::L, [15.0, 114.0, r, 132.0], c.pal.sub);
    c.bg = Some("open:ms-settings:about".into());
}

fn x_battery(c: &mut Cx) {
    let mid = c.wd() / 2.0;
    let has = HAS_BAT.get() && BAT.get() >= 0;
    let pct = if has { BAT.get().clamp(0, 100) } else { 100 };
    let chg = CHARGING.get();
    let k = col(if !has || chg || pct > 20 { GREEN } else if pct > 10 { ORANGE } else { RED });
    gauge(c.w / 2.0, sf(62.0), sf(42.0), pct as f32 / 100.0, sf(8.0), k);
    glyph(if has { 0xE83F } else { 0xE7E8 }, TF_GLYPH_LG.borrow().as_ref(), c.w / 2.0, sf(62.0), sf(26.0), c.pal.text, 1.0);
    let main = if has { format!("{pct}%") } else { "AC power".into() };
    c.t(&main, 17.0, SEMI, Al::C, [mid - 60.0, 108.0, mid + 60.0, 128.0], c.pal.text);
    let sub = if !has { "No battery" } else if chg { "Charging" } else { "On battery" };
    c.t(sub, 10.5, REG, Al::C, [mid - 60.0, 126.0, mid + 60.0, 141.0], c.pal.sub);
    c.bg = Some("open:ms-settings:powersleep".into());
}

fn x_todo(c: &mut Cx) {
    let mut list = wl::todo_parse(&cached_text(&todo_path()));
    if c.preview && list.is_empty() {
        list = [("Water the plants", true), ("Call the bank", false), ("Pack for Saturday", false)]
            .iter()
            .enumerate()
            .map(|(line, (t, done))| wl::Todo { line, done: *done, text: t.to_string() })
            .collect();
    }
    let open = list.iter().filter(|t| !t.done).count();
    let r = c.wd() - 16.0;
    c.t("To Do", 14.0, BOLD, Al::L, [16.0, 12.0, r - 34.0, 32.0], c.accent());
    c.t(&open.to_string(), 20.0, SEMI, Al::R, [r - 40.0, 9.0, r, 35.0], c.pal.text);
    if list.is_empty() {
        c.t("Nothing here yet. Click to add a task.", 12.0, REG, Al::L, [16.0, 48.0, r, 70.0], c.pal.sub);
    }
    // Open tasks first, each part in the order of the file.
    list.sort_few_by_key(|t| t.done);
    let room = (c.h / sf(1.0)) - 46.0;
    let rows = if list.len() as f32 * 27.0 <= room { list.len().max(1) } else { ((room - 26.0) / 27.0).floor().max(1.0) as usize };
    for (i, t) in list.iter().take(rows).enumerate() {
        let y = 42.0 + i as f32 * 27.0;
        let (cx, cy) = (sf(25.0), sf(y + 12.0));
        if t.done {
            disc(cx, cy, sf(8.5), col(ORANGE));
            glyph(0xE73E, TF_GLYPH_SM.borrow().as_ref(), cx, cy, sf(8.0), col(0xFFFFFF), 1.0);
        } else {
            arc(cx, cy, sf(8.0), 0.0, 360.0, sf(1.5), fade(c.pal.text, 0.45));
        }
        c.t(&t.text, 12.5, REG, Al::L, [42.0, y, r, y + 24.0], if t.done { c.pal.sub } else { c.pal.text });
        c.hit(rf(sf(10.0), sf(y), sf(r), sf(y + 25.0)), format!("wx:todo:{}:{}", t.line, t.text));
    }
    if list.len() > rows {
        let foot = c.h / sf(1.0) - 28.0;
        c.t(&format!("{} more", list.len() - rows), 11.0, REG, Al::L, [42.0, foot, r, foot + 16.0], c.pal.sub);
    }
    c.bg = Some("wx:todo_edit".into());
}

fn sticky_path() -> String {
    format!("{}\\sticky.txt", DIR.borrow())
}

fn x_sticky(c: &mut Cx) {
    c.flood(col(0xFFE27A), col(0xFFD54A));
    let ink = if c.clear { c.pal.text } else { col(0x3A2E05) };
    let body = cached_text(&sticky_path());
    let body = body.trim();
    let shown = if body.is_empty() { "Click to write a note" } else { body };
    text_wrap(shown, wf(14.0, REG, Al::L).as_ref(), sf(15.0), sf(14.0), c.w - sf(14.0), c.h - sf(12.0), fade(ink, if body.is_empty() { 0.55 } else { 1.0 }), 1.0);
    c.bg = Some("wx:sticky_edit".into());
}

fn x_folders(c: &mut Cx) {
    const F: [(&str, u16, u32); 8] = [
        ("Downloads", 0xE896, GREEN),
        ("Documents", 0xE8A5, BLUE),
        ("Pictures", 0xE8B9, TEAL),
        ("Desktop", 0xE7F4, VIOLET),
        ("Music", 0xE8D6, RED),
        ("Videos", 0xE8B2, ORANGE),
        ("This PC", 0xE977, BLUE),
        ("Recycle Bin", 0xE74D, 0x8E8E93),
    ];
    let cw = (c.wd() - 20.0) / 4.0;
    for (i, (name, g, tint)) in F.iter().enumerate() {
        let cx = 10.0 + cw * ((i % 4) as f32 + 0.5);
        let y = 13.0 + (i / 4) as f32 * 66.0;
        let q = 18.0;
        fill_rr(sf(cx - q), sf(y), sf(cx + q), sf(y + q * 2.0), sf(10.0), col(*tint), 1.0);
        glyph(*g, TF_GLYPH.borrow().as_ref(), sf(cx), sf(y + q), sf(11.0), col(0xFFFFFF), 1.0);
        c.t(name, 10.0, REG, Al::C, [cx - cw / 2.0, y + 38.0, cx + cw / 2.0, y + 54.0], c.pal.text);
        c.hit(rf(sf(cx - cw / 2.0), sf(y - 3.0), sf(cx + cw / 2.0), sf(y + 56.0)), format!("wx:folder:{name}"));
    }
}

fn file_tint(name: &str) -> (u32, u16) {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" => (TEAL, 0xE8B9),
        "mp4" | "mkv" | "mov" | "avi" | "webm" => (VIOLET, 0xE8B2),
        "mp3" | "flac" | "wav" | "m4a" | "ogg" => (RED, 0xE8D6),
        "pdf" => (RED, 0xEA90),
        "xls" | "xlsx" | "csv" => (GREEN, 0xE80A),
        "ppt" | "pptx" => (ORANGE, 0xE786),
        "zip" | "rar" | "7z" => (0x8E8E93, 0xE7B8),
        _ => (BLUE, 0xE8A5),
    }
}

fn x_recent(c: &mut Cx) {
    feed_want(Feed::Recents);
    let list = if c.preview {
        ["Budget 2027.xlsx", "Harbour walk.jpg", "Meeting notes.docx", "Trip plan.pdf"].map(|s| (s.to_string(), String::new())).to_vec()
    } else {
        extra().recents.clone()
    };
    let rows = (((c.h / sf(1.0)) - 36.0) / 27.0).floor().max(1.0) as usize;
    let r = c.wd() - 14.0;
    c.t("Recent files", 12.0, SEMI, Al::L, [16.0, 10.0, r, 27.0], c.pal.text);
    if list.is_empty() {
        c.t("Files you open will show up here", 11.5, REG, Al::L, [16.0, 60.0, r, 80.0], c.pal.sub);
    }
    for (i, (name, _)) in list.iter().take(rows).enumerate() {
        let y = 32.0 + i as f32 * 27.0;
        let (tint, g) = file_tint(name);
        fill_rr(sf(16.0), sf(y + 1.0), sf(38.0), sf(y + 23.0), sf(6.0), col(tint), 1.0);
        glyph(g, TF_GLYPH_SM.borrow().as_ref(), sf(27.0), sf(y + 12.0), sf(9.0), col(0xFFFFFF), 1.0);
        c.t(name, 12.0, REG, Al::L, [46.0, y, r, y + 24.0], c.pal.text);
        c.hit(rf(sf(10.0), sf(y - 1.0), sf(r), sf(y + 25.0)), format!("wx:recent:{i}"));
    }
}

fn x_bin(c: &mut Cx) {
    feed_want(Feed::Bin);
    let bin = extra().bin;
    let r = c.wd() - 14.0;
    let (n, bytes) = bin.unwrap_or((0, 0));
    disc(sf(31.0), sf(31.0), sf(16.0), col(if n > 0 { ORANGE } else { 0x8E8E93 }));
    glyph(0xE74D, TF_GLYPH.borrow().as_ref(), sf(31.0), sf(31.0), sf(11.0), col(0xFFFFFF), 1.0);
    let main = if n == 0 { "Empty".to_string() } else { wl::size_text(bytes) };
    c.t(&main, 21.0, SEMI, Al::L, [15.0, 60.0, r, 88.0], c.pal.text);
    let sub = match n {
        0 => "Nothing to clean up".to_string(),
        1 => "1 item".into(),
        _ => format!("{n} items"),
    };
    c.t(&sub, 11.0, REG, Al::L, [15.0, 87.0, r, 103.0], c.pal.sub);
    c.t("Recycle Bin", 11.5, SEMI, Al::L, [15.0, 114.0, r, 132.0], c.pal.sub);
    c.bg = Some("wx:folder:Recycle Bin".into());
}

/// Fill the card with a picture, rounded like the card.
fn cover_card(c: &Cx, bmp: &ID2D1Bitmap) {
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    // SAFETY: drawing inside BeginDraw/EndDraw; the brush keeps the bitmap alive.
    unsafe {
        let sz = bmp.GetSize();
        let src = wl::cover(sz.width, sz.height, c.w, c.h);
        let k = c.w / (src[2] - src[0]).max(0.01);
        let m = windows_numerics::Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: -src[0] * k, M32: -src[1] * k };
        let Ok(br) = rt.CreateBitmapBrush(bmp, None, None) else { return };
        br.SetInterpolationMode(D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
        br.SetTransform(&m);
        rt.FillRoundedRectangle(&wg_rrect(0.0, 0.0, c.w, c.h, c.rad), &br);
    }
}

fn x_photo(c: &mut Cx) {
    feed_want(Feed::Photo);
    static BMP: SyncCell<RefCell<Option<(u32, i32, ID2D1Bitmap)>>> = SyncCell::new(RefCell::new(None));
    let gen = RT_GEN.get();
    let (serial, none, path) = {
        let e = extra();
        (e.photo.serial, e.photo_none, e.photo.path.clone())
    };
    let fresh = BMP.borrow().as_ref().is_some_and(|b| b.0 == serial && b.1 == gen);
    if serial > 0 && !fresh {
        let rt = RT.borrow().as_ref().cloned();
        let e = extra();
        let made = rt.and_then(|rt| d2d_bitmap_bgra(&rt, e.photo.w, e.photo.h, &e.photo.px, e.photo.w * 4));
        drop(e);
        *BMP.borrow_mut() = made.map(|b| (serial, gen, b));
    }
    let bmp = BMP.borrow().as_ref().map(|b| b.2.clone());
    match bmp {
        Some(b) => {
            cover_card(c, &b);
            // Next picture: a quiet button in the corner.
            let (x, y) = (c.w - sf(24.0), c.h - sf(24.0));
            disc(x, y, sf(12.0), rgba(0, 0, 0, 0.38));
            glyph(0xE72A, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(8.0), col(0xFFFFFF), 1.0);
            c.hit(rf(x - sf(18.0), y - sf(18.0), c.w, c.h), "wx:photo_next");
            c.bg = Some(format!("wx:open:{path}"));
        }
        None => {
            c.flood(col(0x5AC8FA), col(0x2C6BE0));
            glyph(0xE8B9, TF_GLYPH_LG.borrow().as_ref(), c.w / 2.0, c.h / 2.0 - sf(10.0), sf(26.0), col(0xFFFFFF), 1.0);
            let mid = c.wd() / 2.0;
            let y = c.h / sf(1.0) / 2.0 + 22.0;
            c.t(if none { "No pictures found" } else { "Photos" }, 12.0, SEMI, Al::C, [mid - 90.0, y, mid + 90.0, y + 20.0], col(0xFFFFFF));
            c.bg = Some("wx:folder:Pictures".into());
        }
    }
}

fn x_mini(c: &mut Cx) {
    let (title, artist, playing) = {
        let m = MEDIA.borrow();
        let s = |b: &[u16]| from_wide(&b[..b.iter().position(|&x| x == 0).unwrap_or(b.len())]);
        (s(&m.title), s(&m.artist), m.status == 4)
    };
    let has = !title.is_empty();
    let art = if has { icon_bitmap(&mut MEDIA.borrow_mut().art) } else { None };
    match art {
        Some(b) => {
            cover_card(c, &b);
            c.flood(rgba(0, 0, 0, 0.10), rgba(0, 0, 0, 0.78));
        }
        None => c.flood(col(0xFC5C7D), col(0x6A5AE0)),
    }
    let r = c.wd() - 46.0;
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    if !has {
        glyph(0xE8D6, TF_GLYPH_LG.borrow().as_ref(), sf(36.0), sf(38.0), sf(26.0), ink, 1.0);
    }
    c.t(if has { &title } else { "Not playing" }, 12.5, SEMI, Al::L, [14.0, 104.0, r, 121.0], ink);
    c.t(if has { &artist } else { "Open Media Player" }, 11.0, REG, Al::L, [14.0, 120.0, r, 136.0], fade(ink, 0.8));
    if has {
        let (x, y) = (c.w - sf(27.0), c.h - sf(29.0));
        disc(x, y, sf(15.0), rgba(255, 255, 255, 0.92));
        glyph(if playing { 0xE769 } else { 0xE768 }, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(9.0), col(0x1C1C1E), 1.0);
        c.hit(rf(x - sf(18.0), y - sf(18.0), c.w, c.h), "cmd:media_toggle");
    }
    c.bg = Some("app:media".into());
}

fn x_sound(c: &mut Cx) {
    let v = VOL.get();
    let mute = MUTE.get() || v < 0;
    let r = c.wd() - 14.0;
    let k = if mute { col(0x8E8E93) } else { c.accent() };
    c.t("Sound", 12.0, SEMI, Al::L, [15.0, 12.0, r, 29.0], k);
    let shown = if v < 0 { "No device".to_string() } else if MUTE.get() { "Muted".into() } else { format!("{v}%") };
    c.t(&shown, if v < 0 { 19.0 } else { 30.0 }, SEMI, Al::L, [14.0, 30.0, r, 68.0], c.pal.text);
    let (l, rr, t) = (sf(15.0), c.w - sf(15.0), sf(78.0));
    fill_rr(l, t, rr, t + sf(6.0), sf(3.0), fade(c.pal.text, 0.12), 1.0);
    if v > 0 {
        fill_rr(l, t, l + ((rr - l) * v as f32 / 100.0).max(sf(6.0)), t + sf(6.0), sf(3.0), k, 1.0);
    }
    let gl = [(0xE738u16, "wx:vol:down"), (if mute { 0xE74F } else { 0xE767 }, "wx:mute"), (0xE710, "wx:vol:up")];
    for (i, (g, act)) in gl.into_iter().enumerate() {
        let x = c.w / 2.0 + (i as f32 - 1.0) * sf(40.0);
        let y = sf(118.0);
        disc(x, y, sf(15.0), fade(c.pal.text, 0.10));
        glyph(g, TF_GLYPH.borrow().as_ref(), x, y, sf(10.0), c.pal.text, 1.0);
        c.hit(rf(x - sf(19.0), y - sf(18.0), x + sf(19.0), y + sf(20.0)), act);
    }
    c.bg = Some("app:volmixer".into());
}

fn dark_now() -> bool {
    crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0)
}

fn x_toggles(c: &mut Cx) {
    let wifi = RAD_WIFI.get() == 1 || (RAD_WIFI.get() < 0 && matches!(NET.get(), NET_WIFI | NET_BOTH));
    let ssid = SSID.borrow().clone();
    let onoff = |b: bool| if b { "On".to_string() } else { "Off".to_string() };
    let tiles: [(&str, u16, bool, String, u32, &str); 4] = [
        ("Wi-Fi", 0xE701, wifi, if wifi && !ssid.is_empty() { ssid } else { onoff(wifi) }, BLUE, "wx:tog:wifi"),
        ("Bluetooth", 0xE702, super::hooks::rad_bt_get() == 1, onoff(super::hooks::rad_bt_get() == 1), BLUE, "wx:tog:bt"),
        ("Night light", 0xE708, super::nightlight::is_on(), onoff(super::nightlight::is_on()), ORANGE, "wx:tog:night"),
        ("Dark mode", 0xE793, dark_now(), onoff(dark_now()), VIOLET, "wx:tog:dark"),
    ];
    // The first look at the radios; the answer repaints the widget. Not again for a minute when there is none.
    static ASKED: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
    let now = tick_now();
    if !c.preview && super::hooks::rad_bt_get() < 0 && now >= ASKED.get() {
        ASKED.set(now + 60_000);
        super::hooks::rad_start(0, false);
    }
    let (tw, th) = ((c.wd() - 36.0) / 2.0, 57.0);
    for (i, (name, g, on, sub, tint, act)) in tiles.into_iter().enumerate() {
        let (l, t) = (13.0 + (i % 2) as f32 * (tw + 10.0), 13.0 + (i / 2) as f32 * (th + 10.0));
        let r = rf(sf(l), sf(t), sf(l + tw), sf(t + th));
        fill_rr(r.left, r.top, r.right, r.bottom, sf(14.0), fade(c.pal.text, 0.08), 1.0);
        let (x, y) = (sf(l + 26.0), sf(t + th / 2.0));
        disc(x, y, sf(16.0), if on { c.tint(tint) } else { fade(c.pal.text, 0.14) });
        glyph(g, TF_GLYPH.borrow().as_ref(), x, y, sf(11.0), if on { col(0xFFFFFF) } else { c.pal.text }, 1.0);
        c.t(name, 12.0, SEMI, Al::L, [l + 50.0, t + 11.0, l + tw - 6.0, t + 29.0], c.pal.text);
        c.t(&sub, 10.5, REG, Al::L, [l + 50.0, t + 28.0, l + tw - 6.0, t + 44.0], c.pal.sub);
        c.hit(r, act);
    }
}

/// Weather picture centred on (cx, cy); `r` is about half its size (pixels).
pub(crate) fn sky_icon(cx: f32, cy: f32, r: f32, s: wl::Sky, day: bool) {
    let sun = |x: f32, y: f32, r: f32| {
        if day {
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                path(&[(x + r * 1.38 * a.cos(), y + r * 1.38 * a.sin()), (x + r * 1.72 * a.cos(), y + r * 1.72 * a.sin())], (r * 0.2).max(1.0), col(0xFFD60A), false);
            }
            disc(x, y, r, col(0xFFD60A));
        } else {
            moon_shape(x, y, r * 1.25, 0.16, col(0xF5E6B3), None);
        }
    };
    let cloud = |x: f32, y: f32, r: f32, c: D2D1_COLOR_F| {
        disc(x - r * 0.62, y + r * 0.10, r * 0.46, c);
        disc(x - r * 0.05, y - r * 0.22, r * 0.62, c);
        disc(x + r * 0.62, y + r * 0.06, r * 0.50, c);
        fill_rr(x - r * 1.06, y + r * 0.02, x + r * 1.10, y + r * 0.56, r * 0.27, c, 1.0);
    };
    let white = col(0xFFFFFF);
    let grey = col(0xD5DEEA);
    match s {
        wl::Sky::Clear => sun(cx, cy, r * 0.56),
        wl::Sky::PartlyCloudy => {
            sun(cx + r * 0.35, cy - r * 0.32, r * 0.42);
            cloud(cx - r * 0.10, cy + r * 0.22, r * 0.82, white);
        }
        wl::Sky::Cloudy => {
            cloud(cx + r * 0.25, cy - r * 0.18, r * 0.70, grey);
            cloud(cx - r * 0.08, cy + r * 0.16, r * 0.88, white);
        }
        wl::Sky::Fog => {
            for i in 0..4 {
                let y = cy - r * 0.5 + i as f32 * r * 0.34;
                let k = if i % 2 == 0 { 0.8 } else { 0.55 };
                path(&[(cx - r * k, y), (cx + r * k, y)], (r * 0.14).max(1.0), white, false);
            }
        }
        wl::Sky::Rain | wl::Sky::Storm | wl::Sky::Snow => {
            cloud(cx, cy - r * 0.22, r * 0.86, white);
            for i in 0..3 {
                let x = cx + (i as f32 - 1.0) * r * 0.46;
                if s == wl::Sky::Snow {
                    disc(x, cy + r * if i == 1 { 0.82 } else { 0.62 }, r * 0.11, white);
                } else if s == wl::Sky::Rain || i != 1 {
                    path(&[(x + r * 0.10, cy + r * 0.50), (x - r * 0.08, cy + r * 0.86)], (r * 0.14).max(1.0), col(0x9AD8FF), false);
                }
            }
            if s == wl::Sky::Storm {
                let b = [(0.10, 0.36), (-0.18, 0.74), (0.04, 0.74), (-0.10, 1.10), (0.26, 0.62), (0.04, 0.62), (0.22, 0.36)];
                path(&b.map(|(x, y)| (cx + x * r, cy + y * r)), 0.0, col(0xFFD60A), true);
            }
        }
    }
}

fn x_weather(c: &mut Cx) {
    let set = weather_city();
    let auto = weather_auto();
    let w = if c.preview {
        let days = [(1, 2, 24.0, 32.0), (2, 61, 24.0, 30.0), (3, 0, 25.0, 33.0), (4, 3, 24.0, 31.0), (5, 95, 23.0, 29.0)];
        Some(Weather { city: set.as_ref().map_or("Your city", |x| &x.name).into(), temp: 29.0, code: 2, day: true, days: days.to_vec() })
    } else {
        if set.is_some() || auto {
            feed_want(Feed::Weather);
        }
        extra().weather.clone().filter(|w| set.as_ref().is_some_and(|s| s.name == w.city))
    };
    let night = w.as_ref().is_some_and(|w| !w.day);
    let dull = w.as_ref().is_some_and(|w| !matches!(wl::sky(w.code), wl::Sky::Clear | wl::Sky::PartlyCloudy));
    let (a, b) = match (night, dull) {
        (true, _) => (0x101B3B, 0x35406E),
        (_, true) => (0x5B7189, 0x8FA3B5),
        _ => (0x2F80E4, 0x73B7F5),
    };
    c.flood(col(a), col(b));
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    let r = c.wd() - 16.0;
    let Some(w) = w else {
        let failed = extra().weather_failed;
        sky_icon(sf(44.0), sf(46.0), sf(24.0), wl::Sky::PartlyCloudy, true);
        let (head, sub) = match set {
            None if auto => ("Your city".to_string(), "Looking for where you are…"),
            None => ("Choose your city".to_string(), "Click to open Widgets in Settings"),
            Some(s) if failed => (s.name.to_string(), "No connection. Trying again soon."),
            Some(s) => (s.name.to_string(), "Getting the forecast…"),
        };
        c.t(&head, 16.0, SEMI, Al::L, [16.0, 84.0, r, 106.0], ink);
        c.t(sub, 11.5, REG, Al::L, [16.0, 106.0, r, 124.0], fade(ink, 0.85));
        c.bg = Some("wx:weather_city".into());
        return;
    };
    if c.wd() < 200.0 {
        // Small: city, temperature, sky.
        c.t(&w.city, 13.0, SEMI, Al::L, [15.0, 11.0, 138.0, 29.0], ink);
        c.t(&format!("{:.0}°", w.temp), 38.0, THIN, Al::L, [14.0, 28.0, 138.0, 76.0], ink);
        sky_icon(sf(30.0), sf(94.0), sf(13.0), wl::sky(w.code), w.day);
        c.t(wl::sky_text(w.code), 11.5, SEMI, Al::L, [15.0, 109.0, 138.0, 125.0], ink);
        if let Some(d) = w.days.first() {
            c.t(&format!("H:{:.0}° L:{:.0}°", d.3, d.2), 11.0, REG, Al::L, [15.0, 124.0, 84.0, 140.0], fade(ink, 0.85));
        }
        c.t("Open-Meteo", 8.0, REG, Al::R, [80.0, 128.0, 140.0, 140.0], fade(ink, 0.6));
        c.bg = Some("wx:weather_open".into());
        return;
    }
    c.t(&w.city, 14.0, SEMI, Al::L, [16.0, 10.0, 190.0, 30.0], ink);
    c.t(&format!("{:.0}°", w.temp), 36.0, THIN, Al::L, [15.0, 26.0, 130.0, 72.0], ink);
    sky_icon(sf(r - 18.0), sf(30.0), sf(19.0), wl::sky(w.code), w.day);
    c.t(wl::sky_text(w.code), 11.5, SEMI, Al::R, [130.0, 48.0, r, 64.0], ink);
    if let Some(d) = w.days.first() {
        c.t(&format!("H:{:.0}°  L:{:.0}°", d.3, d.2), 11.0, REG, Al::R, [130.0, 63.0, r, 78.0], fade(ink, 0.85));
    }
    let n = w.days.len().min(5);
    let cw = (c.wd() - 20.0) / n.max(1) as f32;
    for (i, (wd, code, _, hi)) in w.days.iter().take(5).enumerate() {
        let cx = 10.0 + cw * (i as f32 + 0.5);
        c.t(&if i == 0 { "Today".into() } else { wday(*wd, false) }, 10.5, SEMI, Al::C, [cx - 28.0, 82.0, cx + 28.0, 96.0], fade(ink, 0.85));
        sky_icon(sf(cx), sf(109.0), sf(11.0), wl::sky(*code), true);
        c.t(&format!("{hi:.0}°"), 11.5, SEMI, Al::C, [cx - 28.0, 121.0, cx + 28.0, 137.0], ink);
    }
    if c.h > sf(250.0) {
        // Large: the same days as rows with their whole range.
        fill_rr(sf(16.0), sf(146.0), sf(r), sf(146.0) + 1.0, 0.0, fade(ink, 0.25), 1.0);
        let lo = w.days.iter().map(|d| d.2).fold(f64::MAX, f64::min);
        let hi = w.days.iter().map(|d| d.3).fold(f64::MIN, f64::max).max(lo + 1.0);
        for (i, (wd, code, a, b)) in w.days.iter().take(5).enumerate() {
            let y = 152.0 + i as f32 * 30.0;
            c.t(&if i == 0 { "Today".into() } else { wday(*wd, true) }, 12.5, SEMI, Al::L, [16.0, y, 104.0, y + 28.0], ink);
            sky_icon(sf(118.0), sf(y + 14.0), sf(10.0), wl::sky(*code), true);
            c.t(&format!("{a:.0}°"), 12.0, REG, Al::R, [130.0, y, 166.0, y + 28.0], fade(ink, 0.8));
            let (x0, x1) = (174.0, r - 40.0);
            let at = |v: f64| x0 + (x1 - x0) * ((v - lo) / (hi - lo)) as f32;
            fill_rr(sf(x0), sf(y + 12.0), sf(x1), sf(y + 16.0), sf(2.0), fade(ink, 0.22), 1.0);
            fill_rr(sf(at(*a)), sf(y + 12.0), sf(at(*b).max(at(*a) + 4.0)), sf(y + 16.0), sf(2.0), col(0xFFD60A), 1.0);
            c.t(&format!("{b:.0}°"), 12.0, SEMI, Al::R, [r - 36.0, y, r, y + 28.0], ink);
        }
    }
    // Credit for the free forecast data, as its licence asks.
    let foot = c.h / sf(1.0) - 13.0;
    c.t("Open-Meteo", 8.0, REG, Al::R, [r - 80.0, foot, r + 8.0, foot + 11.0], fade(ink, 0.6));
    c.bg = Some("wx:weather_open".into());
}

/// The lit part of a moon at `phase` (0 = new, 0.5 = full), over an optional dark disc.
fn moon_shape(cx: f32, cy: f32, r: f32, phase: f32, lit: D2D1_COLOR_F, dark: Option<D2D1_COLOR_F>) {
    if let Some(d) = dark {
        disc(cx, cy, r, d);
    }
    // The bright limb is a half circle on one side; the terminator is half an ellipse.
    let waxing = phase < 0.5;
    let k = (phase * std::f32::consts::TAU).cos();
    let side = if waxing { 1.0 } else { -1.0 };
    let n = 36;
    let mut pts = Vec::with_capacity(2 * n + 2);
    for i in 0..=n {
        let a = std::f32::consts::PI * i as f32 / n as f32;
        pts.push((cx + side * r * a.sin(), cy - r * a.cos()));
    }
    for i in (0..=n).rev() {
        let a = std::f32::consts::PI * i as f32 / n as f32;
        pts.push((cx + side * k * r * a.sin(), cy - r * a.cos()));
    }
    path(&pts, 0.0, lit, true);
}

fn x_moon(c: &mut Cx) {
    c.flood(col(0x0B1026), col(0x232A52));
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    let phase = wl::moon_phase(unix_now());
    for (x, y, s) in [(22.0, 26.0, 1.1), (124.0, 20.0, 0.9), (132.0, 74.0, 1.2), (18.0, 78.0, 0.8), (112.0, 48.0, 0.7)] {
        disc(sf(x), sf(y), sf(s), fade(ink, 0.7));
    }
    moon_shape(c.w / 2.0, sf(54.0), sf(33.0), phase as f32, col(0xF3EBD3), Some(rgba(255, 255, 255, 0.10)));
    let mid = c.wd() / 2.0;
    c.t(wl::moon_name(phase), 12.5, SEMI, Al::C, [mid - 70.0, 97.0, mid + 70.0, 114.0], ink);
    let full = wl::days_to_full(phase);
    let sub = format!("{:.0}% lit · {}", wl::moon_lit(phase) * 100.0, if full == 0 { "full today".into() } else { format!("full in {full}d") });
    c.t(&sub, 10.5, REG, Al::C, [mid - 72.0, 115.0, mid + 72.0, 131.0], fade(ink, 0.75));
}

fn x_quote(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let days = wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    c.flood(col(0x3A3D98), col(0x8E54C9));
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    c.t("THOUGHT OF THE DAY", 10.5, BOLD, Al::L, [18.0, 14.0, 260.0, 30.0], fade(ink, 0.75));
    text_wrap(wl::thought(days), wf(18.0, SEMI, Al::L).as_ref(), sf(18.0), sf(42.0), c.w - sf(18.0), c.h - sf(12.0), ink, 1.0);
}

/// Header of an online widget, and its message while there is nothing to list. True = the caller draws the list.
fn online_head(c: &mut Cx, title: &str, credit: &str, chosen: bool, failed: bool, n: usize, none: &str) -> bool {
    let r = c.wd() - 16.0;
    c.t(title, 12.0, SEMI, Al::L, [16.0, 10.0, if credit.is_empty() { r } else { r - 84.0 }, 27.0], c.pal.text);
    if n > 0 {
        c.t(credit, 9.0, REG, Al::R, [r - 110.0, 12.0, r, 26.0], c.pal.sub);
        return true;
    }
    let (head, sub) = match (chosen, failed) {
        (false, _) => ("Choose what to show", "Click to open Widgets in Settings"),
        (_, true) => ("No connection", "Trying again soon"),
        _ => (none, ""),
    };
    let y = c.h / sf(1.0) / 2.0 - 12.0;
    c.t(head, 14.0, SEMI, Al::L, [16.0, y, r, y + 20.0], c.pal.text);
    c.t(sub, 11.0, REG, Al::L, [16.0, y + 20.0, r, y + 36.0], c.pal.sub);
    c.bg = Some(if chosen { "wx:online".into() } else { "wx:weather_city".into() });
    false
}

fn x_news(c: &mut Cx) {
    let id = online_source(Feed::News);
    let src = wl::NEWS.iter().find(|n| n.0 == id);
    let now = unix_now();
    let (list, failed) = if c.preview {
        let s = |t: &str, m: i64| wl::Story { title: t.into(), link: String::new(), at: now - m * 60 };
        (vec![s("City opens its new riverside park to the public", 8), s("Researchers map a coral reef in record detail", 42), s("Night train returns after eleven years", 130)], false)
    } else {
        if src.is_some() {
            feed_want(Feed::News);
        }
        let e = extra();
        (if e.news.of == id { e.news.list.clone() } else { Vec::new() }, e.news.failed)
    };
    let title = src.map_or("News", |s| s.1);
    if !online_head(c, title, "Click to read", src.is_some() || c.preview, failed, list.len(), "Getting the news\u{2026}") {
        return;
    }
    let r = c.wd() - 16.0;
    let rows = (((c.h / sf(1.0)) - 34.0) / 37.0).floor().max(1.0) as usize;
    for (i, s) in list.iter().take(rows).enumerate() {
        let y = 32.0 + i as f32 * 37.0;
        fill_rr(sf(16.0), sf(y + 3.0), sf(18.5), sf(y + 30.0), sf(1.2), col(RED), 1.0);
        text_wrap(&s.title, wf(11.5, SEMI, Al::L).as_ref(), sf(26.0), sf(y), sf(r - 42.0), sf(y + 33.0), c.pal.text, 1.0);
        if s.at > 0 {
            c.t(&wl::age_text(now - s.at), 10.0, REG, Al::R, [r - 40.0, y + 1.0, r, y + 15.0], c.pal.sub);
        }
        c.hit(rf(sf(10.0), sf(y - 1.0), sf(r + 6.0), sf(y + 34.0)), format!("wx:web:{}", s.link));
    }
}

fn x_stocks(c: &mut Cx) {
    let set = online_source(Feed::Stocks);
    let chosen = !wl::stock_list(&set).is_empty();
    let (list, failed) = if c.preview {
        let q = |n: &str, price: f64, pct: f64, l: [f32; 6]| Quote { sym: n.into(), name: n.into(), price, pct, line: l.to_vec() };
        (vec![q("Market index", 7412.35, 0.84, [1.0, 1.4, 1.2, 2.0, 2.4, 3.0]), q("Example Bank", 5975.0, -0.42, [3.0, 2.6, 2.8, 2.0, 1.6, 1.2]), q("Telecom", 3120.0, 1.3, [1.0, 1.1, 1.8, 1.6, 2.2, 2.9])], false)
    } else {
        if chosen {
            feed_want(Feed::Stocks);
        }
        let e = extra();
        (if e.stocks.of == set { e.stocks.list.clone() } else { Vec::new() }, e.stocks.failed)
    };
    let title = wl::MARKETS.iter().find(|m| m.0 == set).map_or("Markets", |m| m.1);
    let small = c.wd() < 200.0;
    if !online_head(c, title, if small { "" } else { "Yahoo Finance" }, chosen || c.preview, failed, list.len(), "Getting prices\u{2026}") {
        return;
    }
    let r = c.wd() - 16.0;
    let step = if small || c.h < sf(200.0) { 38.0 } else { 46.0 };
    let rows = (((c.h / sf(1.0)) - 32.0) / step).floor().max(1.0) as usize;
    for (i, q) in list.iter().take(rows).enumerate() {
        let y = 31.0 + i as f32 * step;
        let up = q.pct >= 0.0;
        let tint = col(match (up, dark_now()) {
            (true, true) => GREEN,
            (true, false) => 0x1E8E3E,
            (false, _) => 0xE5484D,
        });
        let sign = if up { "+" } else { "\u{2212}" };
        let change = format!("{sign}{:.2}%", q.pct.abs());
        c.t(&q.name, 12.0, SEMI, Al::L, [16.0, y, if small { r - 48.0 } else { r - 156.0 }, y + 17.0], c.pal.text);
        if small {
            c.t(&wl::price_text(q.price), 10.5, REG, Al::L, [16.0, y + 15.0, r, y + 30.0], c.pal.sub);
            c.t(&change, 10.5, SEMI, Al::R, [r - 56.0, y + 1.0, r, y + 16.0], tint);
            continue;
        }
        if q.name != q.sym {
            c.t(&q.sym, 10.0, REG, Al::L, [16.0, y + 15.0, r - 156.0, y + 30.0], c.pal.sub);
        }
        spark([sf(r - 148.0), sf(y + 5.0), sf(r - 82.0), sf(y + 27.0)], &q.line, tint);
        c.t(&wl::price_text(q.price), 12.0, SEMI, Al::R, [r - 78.0, y, r, y + 17.0], c.pal.text);
        c.t(&change, 10.5, SEMI, Al::R, [r - 78.0, y + 15.0, r, y + 30.0], tint);
        c.hit(rf(sf(10.0), sf(y - 2.0), sf(r + 6.0), sf(y + 32.0)), format!("wx:web:https://finance.yahoo.com/quote/{}", wl::symbol_url(&q.sym)));
    }
}

/// A line over its own range, filling the box.
fn spark(r: [f32; 4], v: &[f32], c: D2D1_COLOR_F) {
    if v.len() < 2 {
        return;
    }
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
    let span = (hi - lo).max(hi.abs() * 1e-6).max(f32::MIN_POSITIVE);
    let at = |i: usize, y: f32| (r[0] + (r[2] - r[0]) * i as f32 / (v.len() - 1) as f32, r[3] - (r[3] - r[1]) * (y - lo) / span);
    let line: Vec<(f32, f32)> = v.iter().enumerate().map(|(i, y)| at(i, *y)).collect();
    path(&line, sf(1.6), c, false);
}

fn x_sports(c: &mut Cx) {
    let id = online_source(Feed::Sports);
    let league = wl::LEAGUES.iter().find(|l| l.0 == id);
    let now = unix_now();
    let (list, failed) = if c.preview {
        let g = |a: &str, x: &str, b: &str, y: &str, state, note: &str| Game { side: [(a.into(), x.into()), (b.into(), y.into())], at: now + 7200, state, note: note.into() };
        (vec![g("Harbour", "2", "United", "1", 1, "63'"), g("Rovers", "", "City", "", 0, ""), g("Athletic", "0", "Lions", "3", 2, "FT")], false)
    } else {
        if league.is_some() {
            feed_want(Feed::Sports);
        }
        let e = extra();
        (if e.sports.of == id { e.sports.list.clone() } else { Vec::new() }, e.sports.failed)
    };
    let loaded = extra().sports.of == id;
    if !online_head(c, league.map_or("Sports", |l| l.1), "ESPN", league.is_some() || c.preview, failed, list.len(), if loaded { "No games right now" } else { "Getting scores\u{2026}" }) {
        return;
    }
    let r = c.wd() - 16.0;
    let rows = (((c.h / sf(1.0)) - 32.0) / 38.0).floor().max(1.0) as usize;
    for (i, g) in list.iter().take(rows).enumerate() {
        let y = 31.0 + i as f32 * 38.0;
        fill_rr(sf(12.0), sf(y), c.w - sf(12.0), sf(y + 34.0), sf(9.0), fade(c.pal.text, 0.06), 1.0);
        let mid = c.wd() / 2.0;
        c.t(&g.side[0].0, 12.0, SEMI, Al::R, [20.0, y + 8.0, mid - 38.0, y + 26.0], c.pal.text);
        c.t(&g.side[1].0, 12.0, SEMI, Al::L, [mid + 38.0, y + 8.0, r - 4.0, y + 26.0], c.pal.text);
        let (top, sub, tint) = match g.state {
            0 => {
                let (h, m, day) = local_time(g.at);
                (clock_text(h, m), day, c.pal.sub)
            }
            1 => (format!("{} \u{2013} {}", g.side[0].1, g.side[1].1), g.note.clone(), col(RED)),
            _ => (format!("{} \u{2013} {}", g.side[0].1, g.side[1].1), g.note.clone(), c.pal.sub),
        };
        c.t(&top, if g.state == 0 { 12.0 } else { 14.0 }, BOLD, Al::C, [mid - 38.0, y + 2.0, mid + 38.0, y + 20.0], c.pal.text);
        c.t(&sub, 9.5, SEMI, Al::C, [mid - 38.0, y + 18.0, mid + 38.0, y + 32.0], tint);
    }
    c.bg = Some("wx:online".into());
}

/// Local hour, minute, and "Today" / "Tomorrow" / "Fri 25" for a Unix time.
fn local_time(unix: i64) -> (i32, i32, String) {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = ((unix + 11_644_473_600) * 10_000_000) as u64;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: local structures.
    let now = unsafe {
        let _ = FileTimeToSystemTime(&ft, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut t);
        GetLocalTime()
    };
    let d = |t: &SYSTEMTIME| wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    let day = match d(&t) - d(&now) {
        0 => "Today".to_string(),
        1 => "Tomorrow".to_string(),
        _ => format!("{} {}", wday(t.wDayOfWeek as i32, false), t.wDay),
    };
    (t.wHour as i32, t.wMinute as i32, day)
}

fn x_notifs(c: &mut Cx) {
    let max_rows = (((c.h / sf(1.0)) - 38.0) / 38.0).floor().max(1.0) as usize;
    let list: Vec<(String, String, String, usize)> = if c.preview {
        [
            ("WhatsApp", "3 messages · See you at 5!", "14:22", 3),
            ("Mail", "Design review moved to 14:00", "13:10", 1),
            ("Calendar", "Dentist appointment", "Tue, 29 Dec", 1),
        ]
        .map(|(a, b, w, cnt)| (a.to_string(), b.to_string(), w.to_string(), cnt))
        .to_vec()
    } else {
        // Group notifications by app on the desktop widget too, showing count + smart date (`Tue, 29 Dec`).
        let mut grps: Vec<(String, String, String, usize)> = Vec::new();
        for n in super::notifications::recent_notifications().iter() {
            let key = super::notifications::notif_group_key(n);
            if let Some(g) = grps.iter_mut().find(|g| g.0.eq_ignore_ascii_case(&key)) {
                g.3 += 1;
            } else {
                let preview = if !n.title.is_empty() { n.title.clone() } else { n.body.clone() };
                let when = super::notifications::format_notif_when(&n.time, n.tick_ms);
                grps.push((key, preview, when, 1));
            }
        }
        grps.into_iter().take(max_rows).collect()
    };
    let r = c.wd() - 14.0;
    let acc = c.accent();
    c.t("Notifications", 12.0, SEMI, Al::L, [16.0, 10.0, r - 40.0, 27.0], c.pal.text);
    if !list.is_empty() {
        let total: usize = list.iter().map(|g| g.3).sum();
        c.t(&total.to_string(), 10.5, BOLD, Al::R, [r - 40.0, 10.0, r, 27.0], acc);
    }
    if list.is_empty() {
        c.t("You're all caught up", 12.0, REG, Al::L, [16.0, 62.0, r, 82.0], c.pal.sub);
    }
    for (i, (app, title, when, cnt)) in list.iter().enumerate() {
        let y = 33.0 + i as f32 * 38.0;
        fill_rr(sf(12.0), sf(y), c.w - sf(12.0), sf(y + 34.0), sf(9.0), fade(c.pal.text, 0.065), 1.0);
        fill_rr(sf(15.0), sf(y + 6.0), sf(17.5), sf(y + 28.0), sf(1.2), acc, 0.85);
        let head = if *cnt > 1 { format!("{app} ({cnt})") } else { app.clone() };
        c.t(&head, 10.0, SEMI, Al::L, [22.0, y + 2.0, r - 64.0, y + 16.0], acc);
        c.t(when, 9.5, REG, Al::R, [r - 66.0, y + 2.0, r - 6.0, y + 16.0], c.pal.sub);
        c.t(title, 11.5, SEMI, Al::L, [22.0, y + 15.0, r - 6.0, y + 32.0], c.pal.text);
    }
    c.bg = Some("wx:notifs".into());
}

// ============================================================================
// Actions
// ============================================================================

/// Open one of our apps from the install folder.
fn run_own(exe: &str, arg: Option<&str>) {
    let p = format!("{}\\{exe}", DIR.borrow());
    if std::path::Path::new(&p).is_file() {
        let mut c = std::process::Command::new(p);
        if let Some(a) = arg {
            c.arg(a);
        }
        let _ = c.spawn();
    }
}

/// Open a text file in Notepad, creating it with `first` when it isn't there.
fn edit_text(path: &str, first: &str) {
    if !std::path::Path::new(path).is_file() {
        let _ = std::fs::write(path, first);
    }
    if !crate::apps::edit_text(path) {
        super::hooks::shell_open(path);
    }
}

fn wx_action(a: &str) -> bool {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Videos};
    let (verb, rest) = a.split_once(':').unwrap_or((a, ""));
    match verb {
        "pm" => super::hooks::focus_toggle(),
        "pmreset" => super::hooks::focus_reset(),
        "vol" => {
            use windows::Win32::System::SystemServices::{APPCOMMAND_VOLUME_DOWN, APPCOMMAND_VOLUME_UP};
            let up = rest == "up";
            if FLY.get().0.is_null() {
                send_keys(if up { 0xAF } else { 0xAE }, 0, 0); // standalone host: no shell to ask
            } else {
                super::hooks::vol_key_post(if up { APPCOMMAND_VOLUME_UP.0 } else { APPCOMMAND_VOLUME_DOWN.0 });
            }
        }
        "mute" => super::hooks::toggle_mute(),
        "photo_next" => feed_refresh(Feed::Photo),
        "open" => super::hooks::shell_open(rest),
        "recent" => {
            let p = rest.parse::<usize>().ok().and_then(|i| extra().recents.get(i).cloned());
            if let Some((_, lnk)) = p {
                super::hooks::shell_open(&lnk);
            }
        }
        "drive" => super::hooks::open_folder_window(&format!("{rest}\\")),
        "folder" => match rest {
            "This PC" => super::hooks::open_folder_window("shell:MyComputerFolder"),
            "Recycle Bin" => super::hooks::open_folder_window("shell:RecycleBinFolder"),
            _ => {
                let id = match rest {
                    "Downloads" => &FOLDERID_Downloads,
                    "Documents" => &FOLDERID_Documents,
                    "Desktop" => &FOLDERID_Desktop,
                    "Music" => &FOLDERID_Music,
                    "Videos" => &FOLDERID_Videos,
                    _ => &windows::Win32::UI::Shell::FOLDERID_Pictures,
                };
                super::hooks::open_folder_window(&known_folder(id));
            }
        },
        "todo" => {
            let Some((line, item)) = rest.split_once(':') else { return false };
            let path = todo_path();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            // The file may have changed since it was drawn: only the very same task is ticked.
            if let Some(new) = line.parse().ok().and_then(|l| wl::todo_toggle(&text, l, item)) {
                let _ = write_atomic(&path, &new);
            }
        }
        "todo_edit" => edit_text(&todo_path(), "# One task per line. Click a task on the desktop to tick it off.\r\n- [ ] My first task\r\n"),
        "sticky_edit" => edit_text(&sticky_path(), ""),
        "calendar" => run_or_panel_calendar(),
        "notifs" => super::hooks::notch_open_notifications(),
        "weather_city" => super::hooks::open_aether_settings(Some("--page=widgets")),
        "weather_open" => feed_refresh(Feed::Weather),
        "online" => {
            for f in [Feed::News, Feed::Stocks, Feed::Sports] {
                if wg_visible(f.widget()) {
                    feed_refresh(f);
                }
            }
        }
        "web" => {
            if wl::web_link(rest) {
                super::hooks::shell_open(rest);
            }
        }
        "tog" => match rest {
            "wifi" => {
                super::hooks::rad_start(1, RAD_WIFI.get() != 1);
            }
            "bt" => {
                super::hooks::rad_start(3, super::hooks::rad_bt_get() != 1);
            }
            "night" => {
                super::nightlight::toggle();
            }
            "dark" => {
                super::hooks::toggle_dark();
            }
            _ => return false,
        },
        _ => return false,
    }
    true
}

fn run_or_panel_calendar() {
    // The calendar panel belongs to the shell; the standalone widget host has none.
    if !FLY.get().0.is_null() {
        let mon = super::monitors::target_monitor().monitor;
        super::hooks::panel_toggle(PN_CAL, mon.right - s(180.0), mon.bottom - super::hooks::bar_h() - s(MARGIN_B as f32));
    } else {
        run_own("aetherclock.exe", None);
    }
}
