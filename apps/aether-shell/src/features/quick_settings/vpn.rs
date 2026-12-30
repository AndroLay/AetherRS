//! The VPN page: the connections, signing in to one, adding one, and removing one.

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_TAB};
use aether_shell_core::secret::Secret;
use aether_shell_rt::drawing::{TF_BS, TF_GLYPH, TF_GLYPH_SM, TF_S, TF_SUB, fill_rr, glyph, text};
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area::pan_hit;
use crate::features::panel_area::ids::{PAN_HOV, QS_ON_INK};
use crate::shell::qs_ops;
use super::{repaint, with};
use super::form::{self, Text, field, two};
use super::pages::*;
use super::parts::*;

pub const REMOVE: i32 = 885; // VPN rows, 885..=899
const TUNNELS: [(&str, &str); 4] = [("Automatic", "Automatic"), ("IKEv2", "Ikev2"), ("L2TP", "L2tp"), ("SSTP", "Sstp")];
/// The kind that has a shared key.
pub const L2TP: usize = 2;
/// The longest user name or password.
const MOST: usize = 64;

/// Name and password for a connection that asks for them.
pub struct Login {
    /// The connection; `None` = nothing is asked for. The name stays, for a second try.
    pub target: Option<String>,
    user: String,
    pass: Secret,
    in_pass: bool,
}

impl Login {
    pub const NEW: Login = Login { target: None, user: String::new(), pass: Secret::NEW, in_pass: false };

    /// Nothing is asked for any more: the password goes, the name stays.
    pub fn end(&mut self) {
        self.target = None;
        self.pass = Secret::NEW;
    }
}

pub fn draw(lx: f32, rx: f32, y: &mut f32, vt: f32, vb: f32) {
    let pal = *PALETTE.borrow();

    // Optional inline Username / Password login card
    let login = with(|s| s.login.target.clone().map(|t| (t, s.login.user.clone(), s.login.pass.dots(), s.login.in_pass)));
    if let Some((target, u_txt, dots, focus_pass)) = login {
        let ch = sf(154.0);
        let c1 = *y + ch;
        draw_card(lx, *y, rx, c1, sf(12.0), pal.chip, pal.accent);
        text(&format!("Sign in to {target}"), TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(10.0), rx - sf(14.0), *y + sf(30.0), pal.text, 1.0);

        let bx0 = lx + sf(14.0);
        let bx1 = rx - sf(14.0);
        let u0 = *y + sf(34.0);
        let u1 = u0 + sf(28.0);
        draw_card(bx0, u0, bx1, u1, sf(8.0), pal.track, if !focus_pass { pal.accent } else { pal.line });
        pan_hit(bx0, u0, bx1, u1, SUB_ID_VPN_USER_BOX);
        let u_show = if u_txt.is_empty() { "Username".to_string() } else if !focus_pass { format!("{u_txt}|") } else { u_txt.clone() };
        text(&u_show, TF_S.borrow().as_ref(), bx0 + sf(10.0), u0, bx1 - sf(10.0), u1, if u_txt.is_empty() { pal.sub } else { pal.text }, 1.0);

        let p0 = u1 + sf(8.0);
        let p1 = p0 + sf(28.0);
        draw_card(bx0, p0, bx1, p1, sf(8.0), pal.track, if focus_pass { pal.accent } else { pal.line });
        pan_hit(bx0, p0, bx1, p1, SUB_ID_VPN_PASS_BOX);
        let p_show = if dots.is_empty() {
            "Password".to_string()
        } else if focus_pass {
            format!("{dots}|")
        } else {
            dots.clone()
        };
        text(&p_show, TF_S.borrow().as_ref(), bx0 + sf(10.0), p0, bx1 - sf(10.0), p1, if dots.is_empty() { pal.sub } else { pal.text }, 1.0);

        let by0 = c1 - sf(38.0);
        let by1 = c1 - sf(10.0);
        let mid = (lx + rx) * 0.5;
        draw_pill_btn(lx + sf(14.0), by0, mid - sf(4.0), by1, "Connect", true, SUB_ID_VPN_LOGIN_OK);
        draw_pill_btn(mid + sf(4.0), by0, rx - sf(14.0), by1, "Cancel", false, SUB_ID_VPN_LOGIN_CANCEL);
        *y = c1 + sf(12.0);
    }

    if add_form(lx, rx, y, vt, vb) {
        return;
    }
    let list = qs_ops::vpn_entries();
    if list.is_empty() {
        draw_card(lx, *y, rx, *y + sf(66.0), sf(12.0), pal.chip, pal.line);
        text("No VPN yet", TF_BS.borrow().as_ref(), lx + sf(14.0), *y + sf(12.0), rx - sf(14.0), *y + sf(32.0), pal.text, 1.0);
        text("Add the one from your work, school, or provider", TF_SUB.borrow().as_ref(), lx + sf(14.0), *y + sf(34.0), rx - sf(14.0), *y + sf(54.0), pal.sub, 1.0);
        *y += sf(72.0);
    }

    for (i, v) in list.iter().take(15).enumerate() {
        let id = SUB_ID_VPN_BASE + i as i32;
        let cred_id = SUB_ID_VPN_CRED_BASE + i as i32;
        let row_h = sf(56.0);
        let r1 = *y + row_h - sf(6.0);
        let cy = (*y + r1) * 0.5;
        let main_r = if !v.connected { rx - sf(76.0) } else { rx };
        if r1 > vt && *y < vb {
            if v.connected {
                draw_card(lx, *y, rx, r1, sf(12.0), pal.chip, pal.line);
            }
            let ct = (*y).max(vt);
            let cb = r1.min(vb);
            if cb > ct {
                pan_hit(lx, ct, main_r, cb, id);
                if PAN_HOV.get() == id {
                    fill_rr(lx, *y, main_r, r1, sf(11.0), pal.hover, 1.0);
                }
            }
            glyph(0xE705, TF_GLYPH.borrow().as_ref(), lx + sf(24.0), cy, sf(12.0), if v.connected { pal.accent_ink } else { pal.glyph }, 1.0);
            let fmt = if v.connected { TF_BS.borrow() } else { TF_S.borrow() };
            text(crate::lang::keep(&v.name), fmt.as_ref(), lx + sf(48.0), *y + sf(6.0), main_r - sf(10.0), *y + sf(26.0), pal.text, 1.0);
            text(
                if v.connected { "Connected · Click to disconnect" } else { "Not connected · Click to connect" },
                TF_SUB.borrow().as_ref(),
                lx + sf(48.0),
                *y + sf(26.0),
                main_r - sf(10.0),
                r1 - sf(4.0),
                if v.connected { pal.accent_ink } else { pal.sub },
                1.0,
            );
            if !v.connected && cb > ct {
                let mid = main_r + sf(38.0);
                pan_hit(main_r, ct, mid, cb, cred_id);
                if PAN_HOV.get() == cred_id {
                    fill_rr(main_r + sf(2.0), cy - sf(14.0), mid - sf(2.0), cy + sf(14.0), sf(8.0), pal.hover, 1.0);
                }
                glyph(0xE8D7, TF_GLYPH_SM.borrow().as_ref(), (main_r + mid) * 0.5, cy, sf(9.0), pal.sub, 1.0);
                if bin(i, &v.name, mid, rx, ct, cb) {
                    text("Click again to remove", TF_SUB.borrow().as_ref(), lx + sf(48.0), *y + sf(38.0), main_r, r1 + sf(4.0), pal.accent_ink, 1.0);
                }
            }
        }
        *y += row_h;
    }
    add_button(lx, rx, y, vt, vb);
}

/// The form for a new VPN. `true` = it is open and covers the list.
fn add_form(l: f32, r: f32, y: &mut f32, t: f32, b: f32) -> bool {
    if !form::is_open() {
        return false;
    }
    let a = At { l, r, t, b };
    let kind = with(|s| s.form.tunnel);
    field(&a, y, 0, "Name, for example Work", false);
    field(&a, y, 1, "Server address", false);
    label(&a, y, "Kind");
    picks(&a, y, &TUNNELS.map(|t| t.0), kind as i32);
    if kind == L2TP {
        field(&a, y, 4, "Shared key (from your provider)", true);
    }
    field(&a, y, 2, "User name (optional)", false);
    field(&a, y, 3, "Password (optional)", true);
    *y += sf(4.0);
    two(&a, y, "Save");
    true
}

/// Below the list of VPNs.
fn add_button(l: f32, r: f32, y: &mut f32, t: f32, b: f32) {
    *y += sf(4.0);
    button(&At { l, r, t, b }, l, r, *y, "Add a VPN", false, ADD);
    *y += sf(42.0);
}

/// The bin beside a VPN. `true` = its removal waits for a second click.
fn bin(i: usize, name: &str, x0: f32, x1: f32, y0: f32, y1: f32) -> bool {
    let id = REMOVE + i as i32;
    let pal = *PALETTE.borrow();
    let sure = with(|s| s.sure == name);
    let cy = (y0 + y1) * 0.5;
    pan_hit(x0, y0, x1, y1, id);
    if sure || PAN_HOV.get() == id {
        fill_rr(x0 + sf(2.0), cy - sf(14.0), x1 - sf(2.0), cy + sf(14.0), sf(8.0), if sure { pal.accent } else { pal.hover }, 1.0);
    }
    glyph(0xE74D, TF_GLYPH_SM.borrow().as_ref(), (x0 + x1) * 0.5, cy, sf(8.5), if sure { QS_ON_INK } else { pal.sub }, 1.0);
    sure
}

/// Adds the connection. `false` = something is missing, and the form stays open.
pub fn save(f: &Text) -> bool {
    let (name, server) = (f[0].trim().to_string(), f[1].trim().to_string());
    if name.is_empty() || server.is_empty() {
        with(|s| s.form.at = usize::from(!name.is_empty()));
        qs_ops::vpn_say("A name and a server address are needed");
        return false;
    }
    if qs_ops::vpn_entries().iter().any(|v| v.name.eq_ignore_ascii_case(&name)) {
        with(|s| s.form.at = 0);
        qs_ops::vpn_say("There is already a VPN with this name");
        return false;
    }
    qs_ops::vpn_add(qs_ops::VpnNew { name, server, kind: TUNNELS[with(|s| s.form.tunnel)].1, user: f[2].trim().into(), password: f[3].clone().into(), key: f[4].clone().into() });
    true
}

/// Changes the name or the password outside of the state: a paste asks the clipboard, and that can send messages.
fn edit(f: impl FnOnce(bool, &mut String) -> bool) -> bool {
    let (open, secret) = with(|s| (s.login.target.is_some(), s.login.in_pass));
    if !open {
        return false;
    }
    if secret {
        let mut pass = with(|s| std::mem::take(&mut s.login.pass));
        let used = f(true, pass.edit());
        with(|s| s.login.pass = pass);
        return used;
    }
    let mut user = with(|s| std::mem::take(&mut s.login.user));
    let used = f(false, &mut user);
    with(|s| s.login.user = user);
    used
}

fn connect() {
    let l = with(|s| (s.login.target.take(), s.login.user.clone(), std::mem::take(&mut s.login.pass)));
    if let (Some(target), user, pass) = l {
        qs_ops::vpn_toggle(target, false, Some(user), Some(pass));
    }
}

/// A key while the page is open. `true` = it was for signing in.
pub fn key(vk: u16) -> bool {
    if with(|s| s.login.target.is_none()) {
        return false;
    }
    if vk == VK_ESCAPE.0 {
        with(|s| s.login.end());
    } else if vk == VK_TAB.0 {
        with(|s| s.login.in_pass = !s.login.in_pass);
    } else if vk == VK_RETURN.0 {
        connect();
    } else {
        return text_key(vk)
            && edit(|secret, s| {
                if secret { crate::text_edit::key_secret("vpn-pass", s, vk, MOST) } else { crate::text_edit::key("vpn-user", s, vk, MOST) }
            });
    }
    true
}

/// A typed character. `true` = it was for signing in.
pub fn typed(ch: u16) -> bool {
    edit(|secret, s| {
        if secret { crate::text_edit::typed_secret("vpn-pass", s, ch, MOST) } else { crate::text_edit::typed("vpn-user", s, ch, MOST) };
        true
    })
}

/// A click on something of this page.
pub fn activate(id: i32) -> bool {
    let entry = |from: i32| qs_ops::vpn_entries().get((id - from) as usize).cloned();
    let go = |pass: bool| with(|s| s.login.in_pass = pass);
    match id {
        SUB_ID_VPN_USER_BOX => go(false),
        SUB_ID_VPN_PASS_BOX => go(true),
        SUB_ID_VPN_LOGIN_OK => connect(),
        SUB_ID_VPN_LOGIN_CANCEL => with(|s| s.login.end()),
        _ if (SUB_ID_VPN_BASE..SUB_ID_VPN_BASE + 15).contains(&id) => {
            if let Some(v) = entry(SUB_ID_VPN_BASE) {
                qs_ops::vpn_toggle(v.name, v.connected, None, None);
            }
        }
        _ if (SUB_ID_VPN_CRED_BASE..SUB_ID_VPN_CRED_BASE + 15).contains(&id) => {
            if let Some(v) = entry(SUB_ID_VPN_CRED_BASE) {
                with(|s| (s.login.target, s.login.in_pass, s.login.pass) = (Some(v.name), false, Secret::with_room(4 * MOST)));
            }
        }
        ADD => {
            form::open(Text::default());
            repaint();
        }
        PICK..=863 => {
            with(|s| s.form.tunnel = ((id - PICK) as usize).min(TUNNELS.len() - 1));
            repaint();
        }
        REMOVE..=899 => {
            if let Some(v) = entry(REMOVE) {
                // The first click asks, the second removes.
                if with(|s| std::mem::replace(&mut s.sure, v.name.clone())) == v.name {
                    with(|s| s.sure.clear());
                    qs_ops::vpn_remove(&v);
                }
            }
            repaint();
        }
        _ => return false,
    }
    true
}

#[cfg(debug_assertions)]
pub fn sample_form() {
    form::open(["Work".into(), "vpn.example.com".into(), String::new(), "secret".into(), String::new()]);
    with(|s| (s.form.tunnel, s.form.at) = (L2TP, 1));
}
