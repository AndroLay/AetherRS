//! The frame around every page: opening and closing, the header, scrolling, and which page gets a key, a click or a drag.
//! The pages themselves are in the files beside this one.
//!
//! Everything is done in the panel; Windows' own Settings are not opened. The one exception is connecting a wireless
//! display: Windows gives that list to nobody but itself.

use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use aether_shell_core::secret::Secret;
use aether_shell_rt::drawing::{RT, TF_BS, TF_GLYPH_SM, TF_SUB, fill_rr, glyph, rf, text};
use aether_shell_rt::prelude::*;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::panel_area;
use crate::features::panel_area::{Ask, pan_down, pan_hover};
use crate::features::panel_area::ids::PAN_HOV;
use crate::shell::qs_ops;
use super::{access, bluetooth, form, night, radio, repaint, screen, sound, switches, vpn, with};
use super::parts::*;
use super::state::{State, slide_ms};
use super::vpn::Login;

pub const SUB_NONE: i32 = 0;
pub const SUB_BT: i32 = 1;
pub const SUB_AUDIO: i32 = 2;
pub const SUB_VPN: i32 = 3;
pub const SUB_PROJECT: i32 = 4;
pub const SUB_DISPLAY: i32 = 5;
pub const SUB_NIGHT: i32 = 6;
pub const SUB_ACCESS: i32 = 7;
pub const SUB_NEARBY: i32 = 8;
pub const SUB_DEVICES: i32 = 9;
// The pages from here on are in `switches.rs`.
pub const SUB_DARK: i32 = 11;
pub const SUB_AIR: i32 = 12;
pub const SUB_HOTSPOT: i32 = 13;
pub const SUB_POWER: i32 = 14;
pub const SUB_PRIVACY: i32 = 15;

pub const SUB_ID_BACK: i32 = 700;
pub const SUB_ID_TOGGLE: i32 = 701;
pub const SUB_ID_SET: i32 = 702;
pub const SUB_ID_BT_SCAN: i32 = 703;
pub const SUB_ID_BT_AUTH_OK: i32 = 704;
pub const SUB_ID_BT_AUTH_CANCEL: i32 = 705;
pub const SUB_ID_NIGHT_SLIDER: i32 = 706;
pub const SUB_ID_CAST_CONNECT: i32 = 707;
pub const SUB_ID_VPN_LOGIN_OK: i32 = 708;
pub const SUB_ID_VPN_LOGIN_CANCEL: i32 = 709;

pub const SUB_ID_BT_BASE: i32 = 710; // 710..724 (15 devices)
pub const SUB_ID_BT_RM_BASE: i32 = 725; // 725..739 (unpair button)
pub const SUB_ID_AUD_DEV_BASE: i32 = 740; // 740..749
pub const SUB_ID_AUD_MUTE_BASE: i32 = 750; // 750..765
pub const SUB_ID_AUD_VOL_BASE: i32 = 770; // 770..785
pub const SUB_ID_VPN_BASE: i32 = 790; // 790..804
pub const SUB_ID_VPN_CRED_BASE: i32 = 805; // 805..819
pub const SUB_ID_PROJ_BASE: i32 = 820; // 820..823
pub const SUB_ID_DISP_HZ_BASE: i32 = 824; // 824..831
pub const SUB_ID_DISP_ORI_BASE: i32 = 832; // 832..835
pub const SUB_ID_ACC_BASE: i32 = 836; // 836..842
pub const SUB_ID_NEARBY_BASE: i32 = 843; // 843..845
pub const SUB_ID_VPN_USER_BOX: i32 = 846;
pub const SUB_ID_VPN_PASS_BOX: i32 = 847;

fn page() -> i32 {
    with(|s| s.page)
}

pub fn is_open() -> bool {
    page() != SUB_NONE
}

pub fn close() {
    with(State::close_page);
    with(|s| {
        s.pin = Secret::NEW;
        s.login = Login::NEW;
    });
    qs_ops::bt_cancel_auth();
    with(State::forget_typed);
}

pub fn open(sub: i32) {
    with(|s| s.open_page(sub, Instant::now()));
    with(|s| {
        s.pin = Secret::NEW;
        s.login.end();
    });
    switches::opened(sub);
    match sub {
        SUB_BT => bluetooth::opened(),
        SUB_AUDIO => sound::refresh(),
        SUB_VPN => qs_ops::vpn_refresh(),
        SUB_PROJECT => screen::read_projecting(),
        SUB_DISPLAY => screen::read(),
        SUB_DEVICES => {
            qs_ops::bt_refresh_fast();
            sound::refresh();
            access::read_printers();
        }
        _ => {}
    }
    panel_area::ask(Ask::Animate);
    repaint();
}

/// The page alone, without asking Windows for anything.
#[cfg(debug_assertions)]
pub fn sample_open(sub: i32) {
    with(|s| {
        s.close_page();
        s.page = sub;
        s.screen = Some(sample_screen());
    });
}

#[cfg(debug_assertions)]
fn sample_screen() -> qs_ops::DisplaySummary {
    qs_ops::DisplaySummary { width: 1920, height: 1200, hz: 144, orientation: 0, avail_hz: vec![60, 90, 120, 144] }
}

pub fn is_sub_id(id: i32) -> bool {
    (700..=899).contains(&id)
}

pub fn is_drag_id(id: i32) -> bool {
    id == SUB_ID_NIGHT_SLIDER || (SUB_ID_AUD_VOL_BASE..SUB_ID_AUD_VOL_BASE + 16).contains(&id)
}

pub fn on_wheel(delta: i32) -> bool {
    if !is_open() {
        return false;
    }
    let step = (delta as f32 / WHEEL_DELTA as f32 * sf(48.0)).round() as i32;
    with(|s| s.page_wheel(step, Instant::now()));
    panel_area::ask(Ask::Animate);
    PAN_HOV.set(-1);
    true
}

/// Handle keyboard input for inline Bluetooth PIN/Passkey & VPN Login fields.
/// These boxes show their cursor at the end only, so keys that would move it are left out.
pub(super) fn text_key(vk: u16) -> bool {
    !matches!(vk, 0x23..=0x27)
}

pub fn on_key(vk: u16) -> bool {
    if !is_open() {
        return false;
    }
    let sub = page();
    if form::key(sub, vk) || (sub == SUB_BT && bluetooth::key(vk)) || (sub == SUB_VPN && vpn::key(vk)) {
        return true;
    }
    if vk == VK_ESCAPE.0 {
        close();
        return true;
    }
    false
}

pub fn on_char(ch: u16) -> bool {
    if !is_open() || ch < 0x20 {
        return false;
    }
    let Some(c) = char::from_u32(ch as u32) else {
        return false;
    };
    if form::typed(ch) {
        return true;
    }
    match page() {
        SUB_BT => bluetooth::typed(ch, c),
        SUB_VPN => vpn::typed(ch),
        _ => false,
    }
}

fn clip_push(r: D2D_RECT_F) {
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }
}

fn clip_pop() {
    if let Some(rt) = RT.borrow().as_ref() {
        unsafe { rt.PopAxisAlignedClip() };
    }
}

// ---- Drawing

pub fn draw(w: f32, h: f32) {
    let sub = page();
    if sub == SUB_NONE {
        return;
    }
    let pal = *PALETTE.borrow();
    let slide_x = with(|s| s.slid(Instant::now(), slide_ms())).map_or(0.0, |p| {
        let e = if aether_core::anim::is_quality() {
            aether_core::anim::ease_out_back(p, 0.35)
        } else {
            aether_core::anim::ease_out_cubic(p)
        };
        (1.0 - e) * sf(26.0)
    });
    let lx = sf(16.0) + slide_x;
    let rx = w - sf(16.0) + slide_x;
    let mut y = sf(14.0);

    // ── Header ───────────────────────────────────────────────────────────────
    let hdr_h = sf(44.0);
    let hdr_cy = y + hdr_h * 0.5;
    pan_hover(lx - sf(4.0), hdr_cy - sf(16.0), lx + sf(28.0), hdr_cy + sf(16.0), sf(10.0), SUB_ID_BACK);
    glyph(0xE72B, TF_GLYPH_SM.borrow().as_ref(), lx + sf(12.0), hdr_cy, sf(9.0), pal.glyph, 1.0);

    let (title, subtitle, has_toggle, toggle_on): (&str, String, bool, bool) = match sub {
        SUB_BT => {
            let (st, on) = bluetooth::header();
            ("Bluetooth", st, true, on)
        }
        SUB_AUDIO => ("Sound & Volume Mixer", "Output devices & app volume".into(), false, false),
        SUB_VPN => {
            let st = qs_ops::vpn_status_text();
            let sub_s = if !st.is_empty() {
                st
            } else if qs_ops::vpn_is_any_connected() {
                "Connected".into()
            } else {
                "Not connected".into()
            };
            ("VPN", sub_s, false, false)
        }
        SUB_PROJECT => ("Project", "Which screens are used".into(), false, false),
        SUB_DISPLAY => ("Display", screen::header(), false, false),
        SUB_NIGHT => {
            let (st, on) = night::header();
            ("Night light", st, true, on)
        }
        SUB_ACCESS => ("Accessibility", "Seeing, hearing, and typing".into(), false, false),
        SUB_NEARBY => {
            let lvl = qs_ops::nearby_level();
            let s = match lvl {
                1 => "My devices only",
                2 => "Everyone nearby",
                _ => "Off",
            };
            ("Nearby sharing", s.into(), false, false)
        }
        SUB_DEVICES => ("Devices", "Audio, Bluetooth & printers".into(), false, false),
        _ => {
            let (t, s, on) = switches::header(sub);
            (t, s, on.is_some(), on.unwrap_or(false))
        }
    };

    // The gear opens the same things in AetherRS Settings, with more room and more to set.
    let gear_r = if sub == SUB_BT {
        rx - sf(86.0)
    } else if has_toggle {
        rx - sf(50.0)
    } else {
        rx
    };
    let title_r = gear_r - sf(36.0);
    pan_hover(gear_r - sf(32.0), hdr_cy - sf(15.0), gear_r, hdr_cy + sf(15.0), sf(10.0), SUB_ID_SET);
    glyph(0xE713, TF_GLYPH_SM.borrow().as_ref(), gear_r - sf(16.0), hdr_cy, sf(9.0), pal.glyph, 1.0);
    text(title, TF_BS.borrow().as_ref(), lx + sf(34.0), y + sf(2.0), title_r, y + sf(23.0), pal.text, 1.0);
    text(&subtitle, TF_SUB.borrow().as_ref(), lx + sf(34.0), y + sf(23.0), title_r, y + sf(42.0), pal.sub, 1.0);

    if sub == SUB_BT {
        // Scan/Discover button beside Bluetooth toggle
        let sx0 = rx - sf(84.0);
        let sx1 = rx - sf(52.0);
        pan_hover(sx0, hdr_cy - sf(15.0), sx1, hdr_cy + sf(15.0), sf(10.0), SUB_ID_BT_SCAN);
        glyph(
            0xE72C,
            TF_GLYPH_SM.borrow().as_ref(),
            (sx0 + sx1) * 0.5,
            hdr_cy,
            sf(9.0),
            if qs_ops::bt_is_scanning() { pal.accent_ink } else { pal.glyph },
            1.0,
        );
    }
    if has_toggle {
        draw_toggle(rx - sf(22.0), hdr_cy, toggle_on, SUB_ID_TOGGLE);
    }

    y += hdr_h + sf(8.0);
    fill_rr(lx, y, rx, y + 1.0, 0.0, pal.sep, 1.0);
    y += sf(12.0);

    let foot_h = sf(10.0);
    let body_top = y;
    let body_bot = h - foot_h;

    // ── Body (clipped & scrollable) ──────────────────────────────────────────
    clip_push(rf(0.0, body_top, w, body_bot));
    let at = with(|s| s.page_scroll.at);
    let mut cy_pos = body_top - at;

    match sub {
        SUB_BT => bluetooth::draw(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_AUDIO => sound::draw(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_VPN => vpn::draw(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_PROJECT => screen::draw_project(lx, rx, &mut cy_pos),
        SUB_DISPLAY => screen::draw_display(lx, rx, &mut cy_pos),
        SUB_NIGHT => night::draw(lx, rx, &mut cy_pos, body_top, body_bot),
        SUB_ACCESS => access::draw(lx, rx, &mut cy_pos),
        SUB_NEARBY => access::draw_nearby(lx, rx, &mut cy_pos),
        SUB_DEVICES => access::draw_devices(lx, rx, &mut cy_pos),
        _ => switches::draw(sub, lx, rx, &mut cy_pos, body_top, body_bot),
    }

    clip_pop();

    let most = (cy_pos + at - body_bot).max(0.0) as i32;
    let at = with(|s| {
        s.page_fits(most);
        s.page_scroll.at
    });
    if most > 0 {
        let (vh, total) = (body_bot - body_top, body_bot - body_top + most as f32);
        let th = (vh * vh / total).max(sf(28.0));
        let ty = body_top + (vh - th) * (at / most as f32).clamp(0.0, 1.0);
        fill_rr(w - sf(8.0), ty, w - sf(5.0), ty + th, sf(1.5), pal.sub2, 0.8);
    }
}

// ---- Activation & Slider Drag Handling

/// The page of AetherRS Settings that belongs to a page of Quick Settings.
fn settings_page(sub: i32) -> &'static str {
    match sub {
        SUB_AUDIO | SUB_PROJECT | SUB_DISPLAY | SUB_NIGHT => "display",
        SUB_ACCESS => "access",
        SUB_DARK => "appearance",
        SUB_POWER => "system",
        SUB_PRIVACY => "privacy",
        _ => "network",
    }
}

pub fn activate(id: i32) -> bool {
    if !is_open() || !is_sub_id(id) {
        return false;
    }
    let sub = page();
    match id {
        SUB_ID_BACK => {
            close();
            repaint();
            return true;
        }
        SUB_ID_SET => {
            let page = settings_page(sub);
            panel_area::close_then(move || crate::shell::open::open_aether_settings(Some(&format!("--page={page}"))));
        }
        SUB_ID_TOGGLE => {
            if sub == SUB_BT {
                radio::start(3, radio::bluetooth() != 1);
            } else if sub == SUB_NIGHT {
                let _ = crate::shell::nightlight::toggle();
            } else {
                switches::switch(sub);
            }
            repaint();
            return true;
        }
        SUB_ID_CAST_CONNECT => {
            close();
            panel_area::close_then(|| crate::shell::open::shell_open("ms-settings-connectabledevices:devicediscovery"));
            return true;
        }
        851..=899 => {
            switches::activate(sub, id);
            return true;
        }
        _ => {}
    }

    if bluetooth::activate(id) || sound::activate(id) || vpn::activate(id) {
        return true;
    }

    if !screen::activate(id) {
        access::activate(id);
    }
    true
}

pub fn drag(lx: f32) -> bool {
    if !is_open() {
        return false;
    }
    let down = pan_down();
    if down == SUB_ID_NIGHT_SLIDER {
        night::drag(lx);
        return true;
    }
    sound::drag(lx, down)
}
