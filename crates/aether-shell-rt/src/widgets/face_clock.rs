//! Clocks: digital, with flaps, with hands, of the world, and the timer.

use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::widget_logic as wl;
use crate::clock::{TIME, TZ};
use crate::drawing::{RT, TF_GLYPH_SM, fill_rr, glyph, measure_number, rf, rgba, text_number};
use crate::prelude::*;
use crate::session::QUITTING;
use crate::win::sf;
use super::kit::{Al, BOLD, Cx, ORANGE, REG, SEMI, TEAL, THIN, arc, col, disc, fade, gauge, hue, path, wf};
use super::refresh::invalidate_widget_by_id;

/// Local time in a Windows time zone: (hour, minute, day difference to here).
pub(super) fn zone_time(key: &str) -> Option<(i32, i32, i32)> {
    use windows::Win32::System::SystemInformation::GetSystemTime;
    use windows::Win32::System::Time::{EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION};
    static ZONES: SyncCell<RefCell<Vec<(String, DYNAMIC_TIME_ZONE_INFORMATION)>>> = SyncCell::new(RefCell::new(Vec::new()));
    if ZONES.borrow().is_empty() {
        let mut v = Vec::new();
        for i in 0..400 {
            let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
            // SAFETY: output structure owned here.
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
                break;
            }
            let name = from_wide(&z.TimeZoneKeyName);
            v.push((name, z));
        }
        *ZONES.borrow_mut() = v;
    }
    let z = ZONES.borrow().iter().find(|(n, _)| n == key).map(|(_, z)| *z)?;
    let (utc, here) = unsafe { (GetSystemTime(), GetLocalTime()) };
    let mut out = SYSTEMTIME::default();
    // SAFETY: all structures are owned here.
    unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&z), &utc, &mut out) }.ok()?;
    let day = |t: &SYSTEMTIME| wl::days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32);
    Some((out.wHour as i32, out.wMinute as i32, (day(&out) - day(&here)) as i32))
}

pub(super) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub(super) fn wday(d: i32, long: bool) -> std::borrow::Cow<'static, str> {
    const S: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const L: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let i = d.rem_euclid(7) as usize;
    crate::lang::tr(if long { L[i] } else { S[i] })
}

/// One letter for the head of a calendar column.
pub(super) fn wday_letter(d: i32) -> String {
    wday(d, false).chars().next().into_iter().collect()
}

pub(super) fn month(m: i32) -> std::borrow::Cow<'static, str> {
    crate::lang::tr(MONTHS[(m as usize).clamp(1, 12) - 1])
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub(super) fn clock_text(h: i32, m: i32) -> String {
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
        hand(sec as f32 * 6.0, r * 0.82, r * 0.16, r * 0.022, hue(ORANGE));
    }
    disc(cx, cy, r * 0.055, hue(ORANGE));
    disc(cx, cy, r * 0.022, face);
}

/// The time now: hours and minutes to show large, seconds and AM/PM to show small behind them.
pub(super) fn time_parts() -> (String, String) {
    let shown = TIME.borrow().clone();
    match shown.split_once(' ') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (shown, String::new()),
    }
}

pub(super) fn x_clock(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.wd() - 18.0;
    c.t(&wday(t.wDayOfWeek as i32, true).to_uppercase(), 11.5, BOLD, Al::L, [18.0, 14.0, 200.0, 31.0], c.accent());
    c.t(&TZ.borrow().clone(), 11.0, SEMI, Al::R, [200.0, 14.0, r, 31.0], c.pal.sub);
    let (main, tail) = time_parts();
    let f = wf(54.0 * c.fscale, THIN, Al::L);
    text_number(&main, f.as_ref(), sf(15.0), sf(30.0), c.w - sf(40.0), sf(98.0), c.pal.text);
    if !tail.is_empty() {
        let x = 15.0 + measure_number(&main, f.as_ref()) / sf(1.0) + 6.0;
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
    pub(super) const fn new() -> Self {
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
pub(super) fn x_flipclock(c: &mut Cx) {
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

pub(super) fn x_analog(c: &mut Cx) {
    let t = unsafe { GetLocalTime() };
    let r = c.w.min(c.h) / 2.0 - sf(12.0);
    let sec = if c.preview { 36 } else { t.wSecond as i32 };
    clock_face(c.w / 2.0, c.h / 2.0, r, t.wHour as i32, t.wMinute as i32, sec, false);
    c.bg = Some("app:clock".into());
}

fn world_cities() -> Vec<aether_shell_core::places::Place> {
    (0..4)
        .filter_map(|i| {
            let set = crate::prefs::ini_string("widgets", &format!("clock{}", i + 1), wl::WORLD_DEFAULT[i], 200);
            aether_shell_core::places::resolve(&set).or_else(|| aether_shell_core::places::resolve(wl::WORLD_DEFAULT[i]))
        })
        .collect()
}

pub(super) fn x_world(c: &mut Cx) {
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

pub(super) fn x_timer(c: &mut Cx) {
    let (st, left, total) = crate::hooks::focus_view();
    let (cx, cy) = (c.w / 2.0, sf(64.0));
    let phase = crate::hooks::focus_phase();
    let tint = c.tint(if phase == aether_shell_core::focus::Phase::Work { ORANGE } else { TEAL });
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

/// Local hour, minute, and "Today" / "Tomorrow" / "Fri 25" for a Unix time.
pub(super) fn local_time(unix: i64) -> (i32, i32, String) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_resolve() {
        for c in wl::CITIES {
            assert!(zone_time(c.zone).is_some(), "{}: {}", c.name, c.zone);
        }
        let (jkt, tokyo) = (zone_time("SE Asia Standard Time").unwrap(), zone_time("Tokyo Standard Time").unwrap());
        assert_eq!((tokyo.0 - jkt.0).rem_euclid(24), 2);
    }
}
