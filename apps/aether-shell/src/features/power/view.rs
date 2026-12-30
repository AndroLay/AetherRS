//! Draws the battery panel.

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use aether_shell_rt::battery::{BAT, HAS_BAT};
use aether_shell_rt::drawing::{
    TF_B, TF_BS, TF_HUGE, TF_SC, TF_SSC, TF_XS, TF_XSC, bt_card, fill_rr, measure_text, rgba, stroke_rr, text,
    wf_text_c,
};
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::sf;
use crate::features::panel_area;
use crate::features::panel_area::{pan_hit, pan_hover};
use crate::features::panel_area::ids::{PAN_HOV, QS_ON_INK};
use super::{ID_HOUR, ID_MODE, ID_MORE, ID_SAVER, ID_SET, ID_THRESH, hour_now, icons, plan, with};
use super::state::History;

/// Draws the Battery flyout.
pub fn draw(w: f32, h: f32) {
    let _ = h;
    let (modes, history) = with(|s| (s.modes, s.history));
    let mut sps = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut sps) };
    let saver = (sps.SystemStatusFlag & 1) != 0;
    let chg = (sps.BatteryFlag & 8) != 0;
    let ac = sps.ACLineStatus == 1;
    let pal = *PALETTE.borrow();
    let light = LIGHT.get();
    let bat = BAT.get();
    let has_bat = HAS_BAT.get();
    let lx = sf(18.0);
    let rx = w - sf(18.0);

    // top: large icon, percentage, state, more menu
    icons::battery(lx, sf(44.0), sf(62.0), sf(34.0), chg);
    let pct = if has_bat && bat >= 0 {
        format!("{}%", bat)
    } else {
        "--".to_string()
    };
    text(&pct, TF_HUGE.borrow().as_ref(), lx + sf(80.0), sf(12.0), rx - sf(92.0), sf(56.0), pal.text, 1.0);
    // Conditional hardware wattage pill (only rendered when hardware reports valid non-zero mW)
    if let Some(wb) = plan::watts() {
        let bw_w = measure_text(&wb, TF_XS.borrow().as_ref()) + sf(14.0);
        let br = rx - sf(36.0);
        let bl = br - bw_w;
        let pill_c = if chg { rgba(34, 197, 94, 0.22) } else { pal.chip };
        let ink_c = if chg { rgba(34, 197, 94, 1.0) } else { pal.sub };
        fill_rr(bl, sf(24.0), br, sf(44.0), sf(10.0), pill_c, 1.0);
        wf_text_c(&wb, TF_XS.borrow().as_ref(), (bl + br) * 0.5, sf(24.0), sf(44.0), &ink_c);
    }
    let st = if !has_bat {
        "No battery \u{00B7} AC power connected"
    } else if chg {
        "Charging \u{00B7} plugged in"
    } else if ac {
        if bat >= 99 {
            "Fully charged \u{00B7} plugged in"
        } else {
            "Not charging \u{00B7} plugged in"
        }
    } else if saver {
        "On battery \u{00B7} battery saver on"
    } else {
        "On battery"
    };
    let mut sx = lx + sf(82.0);
    if chg {
        icons::bolt(sx + sf(4.0), sf(62.0), sf(12.0), pal.accent_ink);
        sx += sf(14.0);
    }
    text(st, TF_B.borrow().as_ref(), sx, sf(52.0), rx, sf(72.0), pal.sub, 1.0);
    pan_hover(rx - sf(30.0), sf(20.0), rx + sf(2.0), sf(52.0), sf(10.0), ID_MORE);
    icons::dots(rx - sf(14.0), sf(36.0), pal.glyph);

    // estimated time left or until full
    let mut to_full = false;
    let est = plan::estimate(&mut to_full);
    let ket = if to_full || chg {
        "Estimated time until full"
    } else {
        "Estimated time remaining"
    };
    text(ket, TF_B.borrow().as_ref(), lx, sf(86.0), rx - sf(120.0), sf(108.0), pal.sub, 1.0);
    let ev = if est > 0 && est < 60 {
        format!("\u{00B1} {est} min")
    } else if est >= 60 {
        format!("\u{00B1} {} h {} m", est / 60, est % 60)
    } else if ac && !chg {
        "Full".to_string()
    } else {
        "\u{2014}".to_string()
    };
    panel_area::text_right(&ev, TF_BS.borrow().as_ref(), rx, sf(86.0), sf(108.0), pal.text);

    // battery saver card: inline clickable threshold dropdown pill + toggle switch
    let c0 = sf(121.0);
    let c1 = sf(180.0);
    let cy = (c0 + c1) * 0.5;
    bt_card(lx, c0, rx, c1, sf(12.0), &pal.chip, &pal.line, 1.0);
    pan_hover(lx, c0, rx, c1, sf(12.0), ID_SAVER);
    icons::icon(0, lx + sf(24.0), cy, sf(8.0), pal.glyph);
    text(
        "Battery saver",
        TF_BS.borrow().as_ref(),
        lx + sf(49.0),
        c0 + sf(9.0),
        rx - sf(70.0),
        c0 + sf(29.0),
        pal.text,
        1.0,
    );
    let thresh = modes.saver_from;
    let (prefix, pill_lbl) = if saver {
        ("Active now \u{00B7} Auto at", if thresh >= 100 { "Always".to_string() } else if thresh <= 0 { "Off".to_string() } else { format!("{thresh}%") })
    } else if thresh > 0 && thresh < 100 {
        ("Turns on automatically at", format!("{thresh}%"))
    } else if thresh >= 100 {
        ("Turns on automatically", "Always".to_string())
    } else {
        ("Auto trigger", "Off".to_string())
    };
    let pref_w = measure_text(prefix, TF_XS.borrow().as_ref());
    let sub_x = lx + sf(49.0);
    let sub_y0 = c0 + sf(30.0);
    let sub_y1 = c0 + sf(50.0);
    text(prefix, TF_XS.borrow().as_ref(), sub_x, sub_y0, sub_x + pref_w + sf(4.0), sub_y1, pal.sub, 1.0);
    // Inline clickable threshold dropdown pill (20% ▾ / 30% ▾ / 50% ▾ / Always)
    let px0 = sub_x + pref_w + sf(6.0);
    let pill_txt = format!("{pill_lbl} \u{25BE}");
    let pw = (measure_text(&pill_txt, TF_XS.borrow().as_ref()) + sf(14.0)).min((rx - sf(68.0) - px0).max(sf(42.0)));
    let px1 = px0 + pw;
    if px1 <= rx - sf(64.0) {
        fill_rr(px0, sub_y0 + sf(1.0), px1, sub_y1 - sf(1.0), sf(8.0), pal.chip_hover, 1.0);
        stroke_rr(px0, sub_y0 + sf(1.0), px1, sub_y1 - sf(1.0), sf(8.0), pal.sep, 0.9, sf(1.0));
        pan_hover(px0, sub_y0 + sf(1.0), px1, sub_y1 - sf(1.0), sf(8.0), ID_THRESH);
        text(&pill_txt, TF_XSC.borrow().as_ref(), px0, sub_y0 + sf(1.0), px1, sub_y1 - sf(1.0), pal.text, 1.0);
    }
    let tx = rx - sf(16.0) - sf(40.0);
    let ty = cy - sf(11.0);
    fill_rr(
        tx,
        ty,
        tx + sf(40.0),
        ty + sf(22.0),
        sf(11.0),
        if saver { pal.accent } else { pal.track },
        1.0,
    );
    let kx = if saver { tx + sf(29.0) } else { tx + sf(11.0) };
    let knob = if saver {
        QS_ON_INK
    } else if light {
        rgba(90, 84, 120, 1.0)
    } else {
        rgba(205, 208, 224, 1.0)
    };
    fill_rr(kx - sf(7.0), cy - sf(7.0), kx + sf(7.0), cy + sf(7.0), sf(7.0), knob, 1.0);

    // power mode: three buttons for the built-in plan
    text("Power mode", TF_BS.borrow().as_ref(), lx, sf(194.0), rx - sf(150.0), sf(216.0), pal.text, 1.0);
    let custom = modes.custom;
    if custom {
        let sw_lbl = "Custom plan \u{00B7} Switch \u{2197}";
        let sw_w = measure_text(sw_lbl, TF_XS.borrow().as_ref()) + sf(14.0);
        let sx0 = rx - sw_w;
        fill_rr(sx0, sf(195.0), rx, sf(215.0), sf(9.0), pal.accent_soft, 1.0);
        pan_hover(sx0, sf(195.0), rx, sf(215.0), sf(9.0), ID_SET);
        text(sw_lbl, TF_XSC.borrow().as_ref(), sx0, sf(195.0), rx, sf(215.0), pal.accent_ink, 1.0);
    }
    let ml = ["Efficiency", "Balanced", "Performance"];
    let bw = (rx - lx - 2.0 * sf(8.0)) / 3.0;
    let b0 = sf(221.0);
    let b1 = sf(285.0);
    let mode = modes.mode;
    for i in 0..3usize {
        let x0 = lx + i as f32 * (bw + sf(8.0));
        let x1 = x0 + bw;
        let sel = !custom && mode == i as i32;
        let fill = if sel { pal.accent_soft } else { pal.chip };
        let line = if sel { pal.accent_line } else { pal.line };
        bt_card(x0, b0, x1, b1, sf(12.0), &fill, &line, if sel { sf(1.2) } else { 1.0 });
        pan_hover(x0, b0, x1, b1, sf(12.0), ID_MODE + i as i32);
        let mul = if custom { 0.55 } else { 1.0 };
        let mut ic = if sel { pal.accent_ink } else { pal.glyph };
        ic.a *= mul;
        icons::icon(i as i32, (x0 + x1) * 0.5, b0 + sf(21.0), sf(8.0), ic);
        let tf = if sel { TF_SSC.borrow() } else { TF_SC.borrow() };
        text(ml[i], tf.as_ref(), x0, b0 + sf(35.0), x1, b0 + sf(55.0), pal.text, mul);
    }

    // 24-hour history: green = charging, blue = on battery; legend on header + floating pill above hovered bar.
    text("Battery history", TF_BS.borrow().as_ref(), lx, sf(299.0), rx - sf(195.0), sf(321.0), pal.text, 1.0);
    // Compact right legend: ● Charging  ● On battery
    let lg_bat_w = measure_text("On battery", TF_XS.borrow().as_ref());
    let lg_bat_x = rx - lg_bat_w;
    fill_rr(lg_bat_x - sf(10.0), sf(307.0), lg_bat_x - sf(4.0), sf(313.0), sf(3.0), rgba(59, 130, 246, 0.9), 1.0);
    text("On battery", TF_XS.borrow().as_ref(), lg_bat_x, sf(299.0), rx, sf(321.0), pal.sub, 1.0);
    let lg_chg_w = measure_text("Charging", TF_XS.borrow().as_ref());
    let lg_chg_x = lg_bat_x - sf(18.0) - lg_chg_w;
    fill_rr(lg_chg_x - sf(10.0), sf(307.0), lg_chg_x - sf(4.0), sf(313.0), sf(3.0), rgba(34, 197, 94, 0.95), 1.0);
    text("Charging", TF_XS.borrow().as_ref(), lg_chg_x, sf(299.0), lg_chg_x + lg_chg_w + sf(2.0), sf(321.0), pal.sub, 1.0);

    let gl = lx + sf(36.0);
    let gb = sf(395.0);
    let gh = sf(64.0);
    let pitch = (rx - gl) / 24.0;
    let bar_w = pitch - sf(3.5);
    for (i, &label) in ["100", "50", "0"].iter().enumerate() {
        let y = gb - gh * (1.0 - i as f32 * 0.5);
        panel_area::text_right(label, TF_XS.borrow().as_ref(), gl - sf(6.0), y - sf(8.0), y + sf(8.0), pal.sub);
    }
    let now = hour_now();
    let hist = history.unwrap_or(History::EMPTY);
    let lt = unsafe { GetLocalTime() };
    let mut hov_tip: Option<(f32, f32, String)> = None;
    let hov_id = PAN_HOV.get();
    for i in 0..24u32 {
        let k = now.wrapping_sub(23).wrapping_add(i);
        let hs = (k % 24) as usize;
        let x0 = gl + i as f32 * pitch + sf(1.75);
        let x1 = x0 + bar_w;
        let bar_id = ID_HOUR + i as i32;
        pan_hit(x0, gb - gh, x1, gb, bar_id);
        let is_hov = hov_id == bar_id;
        if history.is_some() && hist.key[hs] == k {
            let mut top = gb - gh * (f32::from(hist.pct[hs]) / 100.0);
            if top > gb - sf(2.0) {
                top = gb - sf(2.0);
            }
            let c = if hist.chg[hs] != 0 {
                rgba(34, 197, 94, if is_hov { 1.0 } else { 0.88 })
            } else {
                rgba(59, 130, 246, if is_hov { 1.0 } else { 0.82 })
            };
            fill_rr(x0, top, x1, gb, sf(2.0), c, 1.0);
            if is_hov {
                stroke_rr(x0 - sf(0.5), top - sf(0.5), x1 + sf(0.5), gb, sf(2.5), pal.text, 0.75, sf(1.0));
                let hr = (lt.wHour as i32 - (23 - i as i32) + 48) % 24;
                let state_s = if hist.chg[hs] != 0 { "Charging" } else { "On battery" };
                hov_tip = Some(((x0 + x1) * 0.5, top, format!("{hr:02}:00 \u{00B7} {}% \u{00B7} {state_s}", hist.pct[hs])));
            }
        } else {
            fill_rr(x0, gb - sf(2.0), x1, gb, sf(1.0), pal.track, 1.0);
        }
    }
    for i in (0..=24usize).step_by(6) {
        let bi = if i < 24 { i } else { 23 };
        let hr = (lt.wHour as i32 - (23 - bi as i32) + 48) % 24;
        let hl = format!("{:02}.00", hr);
        let cx = gl + bi as f32 * pitch + pitch * 0.5;
        if i < 24 {
            text(&hl, TF_XSC.borrow().as_ref(), cx - sf(22.0), sf(400.0), cx + sf(22.0), sf(416.0), pal.sub, 1.0);
        } else {
            panel_area::text_right(&hl, TF_XS.borrow().as_ref(), rx, sf(400.0), sf(416.0), pal.sub);
        }
    }
    // Floating dark rounded tooltip pill positioned directly above the hovered 24h bar
    if let Some((bx, bar_top, tip_txt)) = hov_tip {
        let tw = measure_text(&tip_txt, TF_XS.borrow().as_ref()) + sf(16.0);
        let th = sf(22.0);
        let tx0 = (bx - tw * 0.5).clamp(lx, rx - tw);
        let ty1 = (bar_top - sf(5.0)).max(sf(324.0) + th);
        let ty0 = ty1 - th;
        let tip_bg = if light { rgba(24, 28, 42, 0.94) } else { rgba(14, 18, 30, 0.96) };
        fill_rr(tx0 - sf(1.0), ty0 + sf(1.0), tx0 + tw + sf(1.0), ty1 + sf(2.0), sf(8.0), pal.shadow, 0.35);
        fill_rr(tx0, ty0, tx0 + tw, ty1, sf(7.0), tip_bg, 1.0);
        stroke_rr(tx0, ty0, tx0 + tw, ty1, sf(7.0), pal.accent, 0.65, sf(1.0));
        text(&tip_txt, TF_XSC.borrow().as_ref(), tx0, ty0, tx0 + tw, ty1, rgba(245, 248, 255, 1.0), 1.0);
    }
}
