//! Draws the Wi-Fi panel.

use aether_shell_rt::drawing::{
    RT, TF_B, TF_BS, TF_GLYPH, TF_S, TF_SUB, bt_card, fill_rr, glyph, measure_text, rf, rgba, text, wf_text_c,
};
use aether_shell_rt::network::{ETH_DESC, ETH_IP, ETH_NAME, ETH_SPEED, NET, NET_ETH_OK, NET_WIFI};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{RAD_PEND_KIND, RAD_PEND_ON};
use aether_shell_rt::theme::{LIGHT, PALETTE};
use aether_shell_rt::win::sf;
use crate::features::panel_area;
use crate::features::panel_area::{pan_down, pan_hit, pan_hover};
use crate::features::panel_area::ids::{PAN_HOV, QS_ON_INK};
use super::{
    ID_DISC, ID_ETH_ROW, ID_LOGIN, ID_MORE, ID_NET, ID_PERM, ID_ROW, ID_SCAN, ID_SET, ID_TOG, ROW, radio, with, worker,
};
use super::state::{Cmd, Found};

/// Wi-Fi signal icon: dim full arcs, and arcs for the strength.
fn bars(cx: f32, cy: f32, sig: i32, c: D2D1_COLOR_F) {
    let lv: [u16; 4] = [0xE872, 0xE873, 0xE874, 0xE701];
    let k: usize = if sig >= 75 {
        3
    } else if sig >= 50 {
        2
    } else if sig >= 25 {
        1
    } else {
        0
    };
    let gf = TF_GLYPH.borrow();
    if k < 3 {
        glyph(0xE701, gf.as_ref(), cx, cy, sf(10.0), c, 0.28);
    }
    glyph(lv[k], gf.as_ref(), cx, cy, sf(10.0), c, 1.0);
}

/// A 40x22 switch that ends at rx.
fn toggle(rx: f32, cy: f32, on: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let tx = rx - sf(40.0);
    let ty = cy - sf(11.0);
    pan_hit(tx - sf(6.0), ty - sf(6.0), rx + sf(4.0), ty + sf(28.0), id);
    fill_rr(tx, ty, rx, ty + sf(22.0), sf(11.0), if on { pal.accent } else { pal.track }, 1.0);
    if pan_down() == id {
        fill_rr(tx, ty, rx, ty + sf(22.0), sf(11.0), pal.press, 1.0);
    } else if PAN_HOV.get() == id {
        fill_rr(tx, ty, rx, ty + sf(22.0), sf(11.0), pal.hover, 1.0);
    }
    let kx = if on { tx + sf(29.0) } else { tx + sf(11.0) };
    let knob = if on {
        QS_ON_INK
    } else if LIGHT.get() {
        rgba(90, 84, 120, 1.0)
    } else {
        rgba(205, 208, 224, 1.0)
    };
    fill_rr(kx - sf(7.0), cy - sf(7.0), kx + sf(7.0), cy + sf(7.0), sf(7.0), knob, 1.0);
}

/// Capsule button: accent or plain card; the text is always TF_S.
fn button(l: f32, t: f32, r: f32, b: f32, s: &str, id: i32, accent: bool) {
    let pal = *PALETTE.borrow();
    let rad = (b - t) * 0.5;
    if accent {
        fill_rr(l, t, r, b, rad, pal.accent, 1.0);
    } else {
        bt_card(l, t, r, b, rad, &pal.chip, &pal.line, 1.0);
    }
    pan_hover(l, t, r, b, rad, id);
    let ink = if accent { QS_ON_INK } else { pal.text };
    wf_text_c(s, TF_S.borrow().as_ref(), (l + r) * 0.5, t, b, &ink);
}

/// Draws the panel.
pub fn draw(w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let lx = sf(16.0);
    let rx = w - sf(16.0);
    let rs = radio();
    let off = rs == 0;
    let eth = NET_ETH_OK.get();
    let on = rs == 1 || (rs < 0 && NET.get() == NET_WIFI);
    let busy = worker::busy();
    let (run, found, joining, failed, scroll) = with(|s| (s.running, s.found.clone(), s.joining.clone(), s.failed.clone(), s.scroll));
    let scanning = busy && run == Some(Cmd::Scan);
    let r: Option<&Found> = found.as_deref();
    let con = !off && r.is_some_and(|x| x.con);
    let need_login = con && r.is_some_and(|x| x.need_login || !x.con_sec);

    // header: title, status, rescan, toggle
    let hy = sf(34.0);
    let title = if eth { "Ethernet & Wi-Fi" } else { "Wi-Fi" };
    text(title, TF_BS.borrow().as_ref(), lx, sf(14.0), rx - sf(110.0), sf(34.0), pal.text, 1.0);
    let st: &str = if eth && con {
        "Both connected"
    } else if eth {
        if con {
            "LAN & Wi-Fi connected"
        } else if on {
            "LAN connected"
        } else {
            "LAN connected \u{00B7} Wi-Fi off"
        }
    } else if RAD_PEND_KIND.get() == 1 {
        if RAD_PEND_ON.get() != 0 {
            "Turning on\u{2026}"
        } else {
            "Turning off\u{2026}"
        }
    } else if off {
        "Off"
    } else if con || NET.get() == NET_WIFI {
        "Connected"
    } else {
        "Not connected"
    };
    text(st, TF_S.borrow().as_ref(), lx, sf(34.0), rx - sf(110.0), sf(52.0), pal.sub, 1.0);
    toggle(rx, hy, on, ID_TOG);
    if !off {
        let bx = rx - sf(40.0) - sf(14.0) - sf(32.0);
        pan_hover(bx, hy - sf(16.0), bx + sf(32.0), hy + sf(16.0), sf(10.0), ID_SCAN);
        let mul = if scanning { 0.4 } else { 1.0 };
        glyph(0xE72C, TF_GLYPH.borrow().as_ref(), bx + sf(16.0), hy, sf(10.0), pal.glyph, mul);
    }

    let mut y = sf(66.0);

    // Ethernet / LAN connection card (when connected)
    if eth {
        let e0 = y;
        let e1 = y + sf(62.0);
        let ecy = (e0 + e1) * 0.5;
        bt_card(lx, e0, rx, e1, sf(12.0), &pal.chip, &pal.line, 1.0);
        pan_hover(lx, e0, rx, e1, sf(12.0), ID_ETH_ROW);
        glyph(0xE839, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), ecy, sf(12.0), pal.accent_ink, 1.0);
        let name = ETH_NAME.borrow().clone();
        let name_s = if name.is_empty() { "Ethernet".to_string() } else { name };
        text(crate::lang::keep(&name_s), TF_BS.borrow().as_ref(), lx + sf(48.0), e0 + sf(8.0), rx - sf(14.0), e0 + sf(28.0), pal.text, 1.0);
        text("Connected", TF_S.borrow().as_ref(), lx + sf(48.0), e0 + sf(27.0), rx - sf(14.0), e0 + sf(44.0), pal.accent_ink, 1.0);
        let mut parts: Vec<String> = Vec::new();
        let speed = ETH_SPEED.get();
        if speed > 0 {
            parts.push(format!("{} Mbps", speed));
        }
        let ip = ETH_IP.borrow().clone();
        if !ip.is_empty() {
            parts.push(ip);
        }
        let mut edet = parts.join(" \u{00B7} ");
        if edet.is_empty() {
            edet = ETH_DESC.borrow().clone();
        }
        if !edet.is_empty() {
            text(&edet, TF_SUB.borrow().as_ref(), lx + sf(48.0), e0 + sf(44.0), rx - sf(14.0), e0 + sf(59.0), pal.sub, 1.0);
        }
        y = e1 + sf(10.0);
    }

    // Wi-Fi connection card: SSID, security, band, speed, IP, disconnect button
    if let (true, Some(rv)) = (con, r) {
        let c0 = y;
        let c1 = y + sf(72.0);
        let cy = (c0 + c1) * 0.5;
        bt_card(lx, c0, rx, c1, sf(12.0), &pal.chip, &pal.line, 1.0);
        pan_hover(lx, c0, rx, c1, sf(12.0), ID_ROW);
        bars(lx + sf(24.0), cy, rv.con_sig, pal.accent_ink);
        let br = rx - sf(12.0);
        let bl = br - measure_text("Disconnect", TF_S.borrow().as_ref()) - sf(28.0);
        let tr = bl - sf(8.0);
        let ssid: &str = if rv.con_ssid.is_empty() { "Wi-Fi" } else { rv.con_ssid.as_str() };
        text(crate::lang::keep(ssid), TF_BS.borrow().as_ref(), lx + sf(48.0), c0 + sf(9.0), tr, c0 + sf(29.0), pal.text, 1.0);
        let disc = busy && run == Some(Cmd::Disconnect);
        let stc: &str = if disc {
            "Disconnecting\u{2026}"
        } else if rv.con_sec {
            "Connected, secured"
        } else {
            "Connected, open"
        };
        text(stc, TF_S.borrow().as_ref(), lx + sf(48.0), c0 + sf(29.0), tr, c0 + sf(46.0), pal.accent_ink, 1.0);
        let mut parts: Vec<String> = Vec::new();
        if rv.con_band == 24 {
            parts.push("2.4 GHz".to_string());
        } else if rv.con_band != 0 {
            parts.push(format!("{} GHz", rv.con_band));
        }
        if rv.con_mbps > 0 {
            parts.push(format!("{} Mbps", rv.con_mbps));
        }
        if !rv.ip.is_empty() {
            parts.push(rv.ip.clone());
        }
        let det = if parts.is_empty() {
            format!("Signal {}%", rv.con_sig)
        } else {
            parts.join(" \u{00B7} ")
        };
        text(&det, TF_SUB.borrow().as_ref(), lx + sf(48.0), c0 + sf(46.0), tr, c0 + sf(63.0), pal.sub, 1.0);
        button(bl, cy - sf(14.0), br, cy + sf(14.0), "Disconnect", ID_DISC, false);
        y = c1 + sf(10.0);
        if need_login {
            let l0 = y;
            let l1 = y + sf(38.0);
            let lcy = (l0 + l1) * 0.5;
            bt_card(lx, l0, rx, l1, sf(10.0), &pal.accent, &pal.accent, 1.0);
            pan_hover(lx, l0, rx, l1, sf(10.0), ID_LOGIN);
            glyph(0xE774, TF_GLYPH.borrow().as_ref(), lx + sf(20.0), lcy, sf(9.0), QS_ON_INK, 1.0);
            text(
                "Action needed \u{00B7} Sign in to network",
                TF_S.borrow().as_ref(),
                lx + sf(36.0),
                l0,
                rx - sf(72.0),
                l1,
                QS_ON_INK,
                1.0,
            );
            button(rx - sf(68.0), lcy - sf(13.0), rx - sf(8.0), lcy + sf(13.0), "Sign in", ID_LOGIN, false);
            y = l1 + sf(10.0);
        }
    }

    // detected networks list
    let fy0 = h - sf(56.0);
    let fy1 = h - sf(16.0);
    if !off {
        text("Available networks", TF_B.borrow().as_ref(), lx, y, rx - sf(100.0), y + sf(20.0), pal.sub, 1.0);
        if scanning {
            panel_area::text_right("Scanning\u{2026}", TF_S.borrow().as_ref(), rx, y, y + sf(20.0), pal.sub);
        }
    }
    let vt = y + sf(26.0);
    let vb = fy0 - sf(10.0);
    let vcx = w * 0.5;
    let vcy = (vt + vb) * 0.5;
    with(|s| s.scroll_max = 0);
    if off {
        glyph(0xE701, TF_GLYPH.borrow().as_ref(), vcx, vcy - sf(34.0), sf(10.0), pal.glyph, 0.45);
        wf_text_c("Wi-Fi is off", TF_BS.borrow().as_ref(), vcx, vcy - sf(14.0), vcy + sf(6.0), &pal.text);
        wf_text_c(
            "Turn on to see nearby networks",
            TF_S.borrow().as_ref(),
            vcx,
            vcy + sf(8.0),
            vcy + sf(26.0),
            &pal.sub,
        );
    } else if r.is_some_and(|x| x.err == ERROR_ACCESS_DENIED) {
        wf_text_c("Allow location access", TF_BS.borrow().as_ref(), vcx, vcy - sf(56.0), vcy - sf(36.0), &pal.text);
        wf_text_c(
            "Windows only provides nearby network lists",
            TF_S.borrow().as_ref(),
            vcx,
            vcy - sf(30.0),
            vcy - sf(12.0),
            &pal.sub,
        );
        wf_text_c(
            "to apps allowed to access location.",
            TF_S.borrow().as_ref(),
            vcx,
            vcy - sf(12.0),
            vcy + sf(6.0),
            &pal.sub,
        );
        button(lx + sf(8.0), vcy + sf(20.0), vcx - sf(5.0), vcy + sf(52.0), "Open location settings", ID_PERM, true);
        button(vcx + sf(5.0), vcy + sf(20.0), rx - sf(8.0), vcy + sf(52.0), "Windows list", ID_MORE, false);
    } else if let Some(rv) = r.filter(|x| x.err != ERROR_SUCCESS) {
        let no_ad = rv.err == ERROR_NOT_FOUND || rv.err == ERROR_SERVICE_NOT_ACTIVE;
        let (t1, t2) = if no_ad {
            ("Wi-Fi adapter not found", "Check driver or WLAN AutoConfig service")
        } else {
            ("Network list unavailable", "Try rescanning or open Windows list")
        };
        wf_text_c(t1, TF_BS.borrow().as_ref(), vcx, vcy - sf(34.0), vcy - sf(14.0), &pal.text);
        wf_text_c(t2, TF_S.borrow().as_ref(), vcx, vcy - sf(12.0), vcy + sf(6.0), &pal.sub);
        button(vcx - sf(80.0), vcy + sf(20.0), vcx + sf(80.0), vcy + sf(52.0), "Windows list", ID_MORE, false);
    } else if r.map_or(true, |x| x.net.is_empty()) {
        let msg = if r.is_none() || busy {
            "Scanning for networks\u{2026}"
        } else if con {
            "No other networks detected"
        } else {
            "No networks detected"
        };
        wf_text_c(msg, TF_S.borrow().as_ref(), vcx, vcy - sf(10.0), vcy + sf(10.0), &pal.sub);
    } else if let Some(rv) = r {
        let row = sf(ROW as f32);
        let total = row * rv.net.len() as f32;
        let view = vb - vt;
        let smax = if total > view { (total - view + 0.5) as i32 } else { 0 };
        let scroll = scroll.min(smax);
        with(|s| (s.scroll, s.scroll_max) = (scroll, smax));
        let clip = rf(0.0, vt, w, vb);
        if let Some(rt) = RT.borrow().as_ref() {
            unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        }
        for (i, n) in rv.net.iter().enumerate() {
            let t = vt + row * i as f32 - scroll as f32;
            let b = t + row;
            if b <= vt || t >= vb {
                continue;
            }
            let id = ID_NET + i as i32;
            pan_hit(lx, t.max(vt), rx, b.min(vb), id);
            if pan_down() == id {
                fill_rr(lx, t + sf(2.0), rx, b - sf(2.0), sf(10.0), pal.press, 1.0);
            } else if PAN_HOV.get() == id {
                fill_rr(lx, t + sf(2.0), rx, b - sf(2.0), sf(10.0), pal.hover, 1.0);
            }
            let cy = (t + b) * 0.5;
            bars(lx + sf(24.0), cy, n.sig, pal.glyph);
            let is_join = !joining.is_empty() && joining == n.ssid;
            let is_fail = !is_join && !failed.is_empty() && failed == n.ssid;
            let saved_s = if n.saved { " \u{00B7} saved" } else { "" };
            let sub = if is_join {
                "Connecting\u{2026}".to_string()
            } else if is_fail {
                "Unable to connect".to_string()
            } else if !n.sec {
                format!("Open \u{00B7} Web sign-in required{}", saved_s)
            } else {
                format!("Secured{}", saved_s)
            };
            text(crate::lang::keep(&n.ssid), TF_BS.borrow().as_ref(), lx + sf(48.0), t + sf(6.0), rx - sf(14.0), t + sf(26.0), pal.text, 1.0);
            let sc = if is_join { pal.accent_ink } else { pal.sub };
            text(&sub, TF_S.borrow().as_ref(), lx + sf(48.0), t + sf(25.0), rx - sf(14.0), t + sf(42.0), sc, 1.0);
        }
        if let Some(rt) = RT.borrow().as_ref() {
            unsafe { rt.PopAxisAlignedClip() };
        }
        if smax > 0 {
            // thin scroll bar
            let th = view * view / total;
            let ty = vt + (view - th) * scroll as f32 / smax as f32;
            fill_rr(w - sf(8.0), ty, w - sf(5.0), ty + th, sf(1.5), pal.sub, 0.5);
        }
    }

    // bottom: network settings
    fill_rr(lx, fy0, rx, fy1, sf(12.0), pal.chip, 1.0);
    pan_hover(lx, fy0, rx, fy1, sf(12.0), ID_SET);
    glyph(0xE713, TF_GLYPH.borrow().as_ref(), lx + sf(22.0), (fy0 + fy1) * 0.5, sf(10.0), pal.glyph, 1.0);
    text("Network & internet settings", TF_S.borrow().as_ref(), lx + sf(44.0), fy0, rx - sf(12.0), fy1, pal.text, 1.0);
}
