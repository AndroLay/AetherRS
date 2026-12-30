//! The battery, and saving energy when it runs low.

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_numerics::Vector2;
use crate::drawing::{BR, D2D, RT, fill_rr, rf, rgba, set_color};
use crate::hooks::bat_hist_note;
use crate::ids::T_FGPOLL;
use crate::prelude::*;
use crate::ui_logic::w12_battery_alert;
use crate::win::{MSG, set_timer_loose, sf};

/// The last battery warning level that was used (100 at first). Set by `w12_battery_alert`.
pub static BAT_ARMED: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(100));

/// Compute laptop power-saving tier:
/// - `0`: AC power or desktop without battery (full user preset + normal polling)
/// - `1`: running on battery (softens `Quality` -> `Performance`, relaxes background polling)
/// - `2`: Windows Battery Saver (`SystemStatusFlag == 1`) or battery <= 20% (disables shell animations + relaxes polling)
pub fn compute_power_saver_tier(has_battery: bool, charging: bool, battery_pct: i32, win_battery_saver: bool) -> u8 {
    if !has_battery || charging {
        return 0;
    }
    if win_battery_saver || (0..=20).contains(&battery_pct) {
        2
    } else {
        1
    }
}

/// Apply effective animation preset and background polling cadence without mutating `settings.ini`.
pub fn apply_effective_power_policy() {
    let tier = if crate::battery::AUTO_POWER_SAVER.get() {
        crate::battery::POWER_SAVER_TIER.get()
    } else {
        0
    };
    let user_ap = crate::prefs::USER_ANIM_PRESET.borrow().clone();
    let user_ap_str = if user_ap.is_empty() { "performance" } else { user_ap.as_str() };
    match tier {
        0 => {
            aether_core::anim::set_preset_str(user_ap_str);
            crate::hooks::power_saver_set(false);
            if !MSG.get().0.is_null() {
                set_timer_loose(T_FGPOLL, 2000, 500);
            }
        }
        1 => {
            if user_ap_str.eq_ignore_ascii_case("off") || user_ap_str == "0" {
                aether_core::anim::set_preset(aether_core::anim::AnimPreset::Off);
            } else {
                aether_core::anim::set_preset(aether_core::anim::AnimPreset::Performance);
            }
            crate::hooks::power_saver_set(true);
            if !MSG.get().0.is_null() {
                set_timer_loose(T_FGPOLL, 4000, 1000);
            }
        }
        _ => {
            aether_core::anim::set_preset(aether_core::anim::AnimPreset::Off);
            crate::hooks::power_saver_set(true);
            if !MSG.get().0.is_null() {
                set_timer_loose(T_FGPOLL, 6000, 1500);
            }
        }
    }
}

/// Reads the power state. True when something changed.
pub fn battery_update() -> bool {
    let mut ps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut ps) }.is_err() {
        return false;
    }
    let has = (ps.BatteryFlag & 128) == 0 && ps.BatteryFlag != 255;
    let lvl: i32 = if ps.BatteryLifePercent == 255 { -1 } else { ps.BatteryLifePercent as i32 };
    let ch = ps.ACLineStatus == 1;
    let win_saver = (ps.SystemStatusFlag & 1) != 0;
    let new_tier = compute_power_saver_tier(has, ch, lvl, win_saver);
    let prev_tier = crate::battery::POWER_SAVER_TIER.get();
    if has && lvl >= 0 {
        bat_hist_note(lvl, (ps.BatteryFlag & 8) != 0);
    }
    // The level only counts as used when the notch really appears; otherwise it is put back for later.
    let armed_before = BAT_ARMED.get();
    let mut armed = armed_before;
    let fired = w12_battery_alert(if has { lvl } else { -1 }, ch, Some(&mut armed)) != 0;
    if fired && !crate::hooks::notch_battery_alert(lvl) {
        armed = armed_before;
    }
    BAT_ARMED.set(armed);
    let changed = has != HAS_BAT.get() || lvl != BAT.get() || ch != CHARGING.get() || new_tier != prev_tier;
    // the charger was plugged in or out (not on the first reading): the notch shows a short message
    let plug = has && HAS_BAT.get() && ch != CHARGING.get();
    HAS_BAT.set(has);
    BAT.set(lvl);
    CHARGING.set(ch);
    crate::battery::POWER_SAVER_TIER.set(new_tier);
    if new_tier != prev_tier {
        apply_effective_power_policy();
        log(&format!("power: laptop-aware tier {} -> {} (bat={lvl}%, ac={ch}, saver={win_saver})", prev_tier, new_tier));
    }
    if plug {
        crate::hooks::notch_plug(ch, lvl);
    }
    changed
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

pub static BAT: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static CHARGING: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
pub static HAS_BAT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// Active laptop power-saving tier: 0 = AC / desktop, 1 = on battery, 2 = Windows Battery Saver or battery <= 20%.
pub static POWER_SAVER_TIER: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));
/// `[shell] autopowersaver`: automatically soften animations & background polling on battery/Battery Saver (default on).
pub static AUTO_POWER_SAVER: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(true));
