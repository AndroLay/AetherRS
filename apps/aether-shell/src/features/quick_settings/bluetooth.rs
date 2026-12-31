//! The Bluetooth page: devices, pairing with a PIN or a code, and looking for new ones.

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use aether_shell_rt::drawing::{
    TF_BS, TF_GLYPH, TF_GLYPH_SM, TF_S, TF_SUB, TF_T2, TF_XS, TF_XSC, fill_rr, glyph, rgba, stroke_rr, text,
};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::{pan_down, pan_hit, pan_hover};
use crate::features::panel_area::ids::PAN_HOV;
use aether_shell_core::quick::bt_ask::BtAuthKind;
use super::{radio, with};
use super::pages::*;
use super::parts::*;
use aether_shell_core::quick::bluetooth::{bt_devices, bt_refresh_fast, bt_start_scan, bt_toggle_or_pair, bt_unpair};
use aether_shell_core::quick::bt_ask::{bt_auth_prompt, bt_cancel_auth, bt_is_scanning, bt_status_text, bt_submit_auth};

/// The longest PIN.
const MOST: usize = 16;

/// The page opens.
pub fn opened() {
    bt_refresh_fast();
    // Whoever opens this page looks for a device. But searching makes the sound of a connected headset stutter, so
    // then it waits for the button.
    if radio::bluetooth() == 1 && !bt_devices().iter().any(|d| d.connected) {
        bt_start_scan();
    }
}

/// The line below the title, and whether Bluetooth is on.
pub fn header() -> (String, bool) {
    let bt_on = radio::bluetooth() == 1;
    let said = if bt_is_scanning() {
        "Looking for devices nearby...".into()
    } else if !bt_on {
        "Bluetooth is turned off".into()
    } else {
        let s = bt_status_text();
        if !s.is_empty() {
            s
        } else {
            let c = bt_devices().iter().filter(|d| d.connected).count();
            if c > 0 { format!("{c} connected") } else { "No device is connected".into() }
        }
    };
    (said, bt_on)
}

/// Live label for the main Bluetooth Quick Settings tile.
pub fn tile_label(bt_on: bool) -> String {
    if !bt_on {
        return "Bluetooth".into();
    }
    let devs = bt_devices();
    let conn: Vec<_> = devs.iter().filter(|d| d.connected).collect();
    match conn.len() {
        0 => "Not connected".into(),
        1 => conn[0].name.clone(),
        n => format!("{n} connected"),
    }
}

pub fn draw(lx: f32, rx: f32, y: &mut f32, vt: f32, vb: f32) {
    let pal = *PALETTE.borrow();
    let bt_on = radio::bluetooth() == 1;

    // Inline Pairing / Auth Card (PIN / Passkey / Numeric Comparison)
    if let Some(prompt) = bt_auth_prompt() {
        let needs_input = matches!(prompt.kind, BtAuthKind::LegacyPin | BtAuthKind::PasskeyInput);
        let ch = if needs_input { sf(128.0) } else { sf(116.0) };
        let c1 = *y + ch;
        draw_card(lx, *y, rx, c1, sf(12.0), pal.chip, pal.accent);
        text(
            &format!("Pair {}", prompt.device_name),
            TF_BS.borrow().as_ref(),
            lx + sf(14.0),
            *y + sf(10.0),
            rx - sf(14.0),
            *y + sf(30.0),
            pal.text,
            1.0,
        );

        let desc = match prompt.kind {
            BtAuthKind::LegacyPin => "Enter PIN / password for this device:",
            BtAuthKind::PasskeyInput => "Enter numeric passkey for this device:",
            BtAuthKind::NumericCompare => "Confirm this code matches on the device:",
            BtAuthKind::PasskeyDisplay => "Type this passkey on the device:",
        };
        text(desc, TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(30.0), rx - sf(14.0), *y + sf(48.0), pal.sub, 1.0);

        if needs_input {
            let bx0 = lx + sf(14.0);
            let bx1 = rx - sf(14.0);
            let by0 = *y + sf(52.0);
            let by1 = by0 + sf(30.0);
            draw_card(bx0, by0, bx1, by1, sf(8.0), pal.track, pal.accent);
            let pin = with(|s| String::from(&*s.pin));
            let shown = if pin.is_empty() { "Type PIN and press Enter...".to_string() } else { format!("{pin}|") };
            text(
                &shown,
                TF_S.borrow().as_ref(),
                bx0 + sf(10.0),
                by0,
                bx1 - sf(10.0),
                by1,
                if pin.is_empty() { pal.sub } else { pal.text },
                1.0,
            );
        } else if let Some(code) = &prompt.code {
            text(
                code,
                TF_T2.borrow().as_ref(),
                lx + sf(14.0),
                *y + sf(50.0),
                rx - sf(14.0),
                *y + sf(78.0),
                pal.accent_ink,
                1.0,
            );
        }

        let btn_y0 = c1 - sf(38.0);
        let btn_y1 = c1 - sf(10.0);
        let mid = (lx + rx) * 0.5;
        if prompt.kind != BtAuthKind::PasskeyDisplay {
            draw_pill_btn(lx + sf(14.0), btn_y0, mid - sf(4.0), btn_y1, "Pair", true, SUB_ID_BT_AUTH_OK);
            draw_pill_btn(mid + sf(4.0), btn_y0, rx - sf(14.0), btn_y1, "Cancel", false, SUB_ID_BT_AUTH_CANCEL);
        } else {
            draw_pill_btn(lx + sf(14.0), btn_y0, rx - sf(14.0), btn_y1, "Cancel", false, SUB_ID_BT_AUTH_CANCEL);
        }
        *y = c1 + sf(12.0);
    }

    if !bt_on {
        draw_card(lx, *y, rx, *y + sf(64.0), sf(12.0), pal.chip, pal.line);
        glyph(0xE702, TF_GLYPH.borrow().as_ref(), lx + sf(26.0), *y + sf(32.0), sf(13.0), pal.sub, 1.0);
        text("Bluetooth is off", TF_BS.borrow().as_ref(), lx + sf(50.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.text, 1.0);
        text("Turn on Bluetooth to connect or pair devices", TF_SUB.borrow().as_ref(), lx + sf(50.0), *y + sf(32.0), rx - sf(14.0), *y + sf(52.0), pal.sub, 1.0);
        return;
    }

    let devs = bt_devices();
    if devs.is_empty() {
        draw_card(lx, *y, rx, *y + sf(66.0), sf(12.0), pal.chip, pal.line);
        text(if bt_is_scanning() { "Looking for devices..." } else { "No Bluetooth devices found" }, TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.text, 1.0);
        text("Put the device in pairing mode. The arrow above looks again", TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(33.0), rx - sf(14.0), *y + sf(54.0), pal.sub, 1.0);
        return;
    }

    let mut group = usize::MAX;
    for (i, d) in devs.iter().take(15).enumerate() {
        let g = if d.connected { 0 } else if d.remembered { 1 } else { 2 };
        if g != group {
            if group != usize::MAX {
                *y += sf(6.0);
            }
            group = g;
            let name = ["Connected", "Paired devices", "New devices nearby"][g];
            text(name, TF_SUB.borrow().as_ref(), lx + sf(2.0), *y, rx, *y + sf(16.0), pal.sub, 1.0);
            *y += sf(20.0);
        }
        let id = SUB_ID_BT_BASE + i as i32;
        let rm_id = SUB_ID_BT_RM_BASE + i as i32;
        let row_h = if d.connected { sf(64.0) } else { sf(54.0) };
        let r1 = *y + row_h - sf(6.0);
        let cy = (*y + r1) * 0.5;
        let disc_w = sf(80.0);
        let main_r = if d.connected {
            rx - disc_w - sf(10.0)
        } else if d.remembered {
            rx - sf(34.0)
        } else {
            rx
        };

        if r1 > vt && *y < vb {
            if d.connected {
                draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, pal.accent);
            } else if d.remembered {
                draw_card(lx, *y, rx, r1, sf(11.0), pal.chip, pal.sep);
            } else {
                glyph(0xE710, TF_GLYPH_SM.borrow().as_ref(), rx - sf(18.0), cy, sf(8.5), pal.accent_ink, 1.0);
            }
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct && !d.connected {
                pan_hit(lx, ct, main_r, cb, id);
                if pan_down() == id {
                    fill_rr(lx, *y, main_r, r1, sf(11.0), pal.press, 1.0);
                } else if PAN_HOV.get() == id {
                    fill_rr(lx, *y, main_r, r1, sf(11.0), pal.hover, 1.0);
                }
            }

            glyph(
                d.glyph,
                TF_GLYPH.borrow().as_ref(),
                lx + sf(24.0),
                cy,
                sf(12.0),
                if d.connected { pal.accent_ink } else { pal.glyph },
                1.0,
            );
            let name_top = if d.connected { *y + sf(10.0) } else { *y + sf(6.0) };
            let fmt = if d.connected { TF_BS.borrow() } else { TF_S.borrow() };
            text(crate::lang::keep(&d.name), fmt.as_ref(), lx + sf(48.0), name_top, main_r - sf(6.0), name_top + sf(20.0), pal.text, 1.0);

            if d.connected {
                let green = rgba(52, 211, 153, 1.0);
                fill_rr(lx + sf(48.0), name_top + sf(24.0), lx + sf(54.0), name_top + sf(30.0), sf(3.0), green, 1.0);
                text("Connected", TF_XS.borrow().as_ref(), lx + sf(60.0), name_top + sf(19.0), main_r - sf(6.0), r1 - sf(4.0), green, 1.0);
                // Explicit right-side Disconnect pill button (matching conoth bagian quick settings.jpeg)
                if cb > ct {
                    let dx0 = rx - disc_w - sf(8.0);
                    let dx1 = rx - sf(8.0);
                    let dy0 = cy - sf(14.0);
                    let dy1 = cy + sf(14.0);
                    fill_rr(dx0, dy0, dx1, dy1, sf(8.0), pal.chip_hover, 1.0);
                    stroke_rr(dx0, dy0, dx1, dy1, sf(8.0), pal.sep, 0.9, sf(1.0));
                    pan_hover(dx0, dy0.max(vt), dx1, dy1.min(vb), sf(8.0), id);
                    text("Disconnect", TF_XSC.borrow().as_ref(), dx0, dy0, dx1, dy1, pal.text, 1.0);
                }
            } else {
                let st_s = match (d.remembered, d.le.is_empty()) {
                    (true, true) => "Not connected \u{00B7} Click to connect",
                    (true, false) => "Not connected \u{00B7} Auto-connects when nearby",
                    _ => "Click to pair",
                };
                text(
                    st_s,
                    TF_SUB.borrow().as_ref(),
                    lx + sf(48.0),
                    name_top + sf(19.0),
                    main_r - sf(8.0),
                    r1 - sf(4.0),
                    pal.sub,
                    1.0,
                );
                if d.remembered && cb > ct {
                    pan_hit(main_r, ct, rx, cb, rm_id);
                    if PAN_HOV.get() == rm_id || pan_down() == rm_id {
                        fill_rr(main_r + sf(2.0), cy - sf(14.0), rx - sf(6.0), cy + sf(14.0), sf(8.0), pal.hover, 1.0);
                    }
                    glyph(
                        0xE712, // More / Remove device
                        TF_GLYPH_SM.borrow().as_ref(),
                        (main_r + rx - sf(4.0)) * 0.5,
                        cy,
                        sf(8.5),
                        pal.sub,
                        1.0,
                    );
                }
            }
        }
        *y += row_h;
    }
}

/// Changes the PIN outside of the state: a paste asks the clipboard, and that can send messages.
fn edit(f: impl FnOnce(&mut String)) {
    let mut pin = with(|s| std::mem::take(&mut s.pin));
    f(pin.edit());
    with(|s| s.pin = pin);
}

fn give_up() {
    drop(with(|s| std::mem::take(&mut s.pin)));
    bt_cancel_auth();
}

fn submit() {
    bt_submit_auth(with(|s| std::mem::take(&mut s.pin)));
}

/// The kind of pairing that waits for something to be typed.
fn asks() -> Option<BtAuthKind> {
    bt_auth_prompt().map(|p| p.kind).filter(|k| matches!(k, BtAuthKind::LegacyPin | BtAuthKind::PasskeyInput))
}

/// A key while the page is open. `true` = it was for the pairing.
pub fn key(vk: u16) -> bool {
    if bt_auth_prompt().is_none() {
        return false;
    }
    if vk == VK_ESCAPE.0 {
        give_up();
        return true;
    }
    if vk == VK_RETURN.0 {
        submit();
        return true;
    }
    let Some(kind) = asks().filter(|_| text_key(vk)) else { return false };
    let mut used = false;
    edit(|pin| {
        used = crate::text_edit::key_secret("bt-pin", pin, vk, MOST);
        if used && kind == BtAuthKind::PasskeyInput {
            pin.retain(|c| c.is_ascii_digit());
        }
    });
    used
}

/// A typed character. A passkey has digits only.
pub fn typed(ch: u16, c: char) -> bool {
    let Some(kind) = asks() else { return false };
    if kind != BtAuthKind::PasskeyInput || c.is_ascii_digit() {
        edit(|pin| {
            crate::text_edit::typed_secret("bt-pin", pin, ch, MOST);
        });
    }
    true
}

/// A click on something of this page.
pub fn activate(id: i32) -> bool {
    let device = |from: i32| bt_devices().get((id - from) as usize).cloned();
    match id {
        SUB_ID_BT_SCAN => bt_start_scan(),
        SUB_ID_BT_AUTH_OK => submit(),
        SUB_ID_BT_AUTH_CANCEL => give_up(),
        _ if (SUB_ID_BT_BASE..SUB_ID_BT_BASE + 15).contains(&id) => {
            if let Some(d) = device(SUB_ID_BT_BASE) {
                bt_toggle_or_pair(d);
            }
        }
        _ if (SUB_ID_BT_RM_BASE..SUB_ID_BT_RM_BASE + 15).contains(&id) => {
            if let Some(d) = device(SUB_ID_BT_RM_BASE) {
                bt_unpair(d);
            }
        }
        _ => return false,
    }
    true
}
