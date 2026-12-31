//! The pages that are mostly switches: colours, airplane mode, hotspot, power, microphone and location.

use aether_shell_rt::battery::{BAT, HAS_BAT};
use aether_shell_rt::drawing::{TF_S, TF_SUB, text};
use aether_shell_rt::prefs::THEME_PREF;
use aether_shell_rt::session::RAD_WIFI;
use aether_shell_rt::theme::PALETTE;
use aether_shell_rt::win::sf;
use crate::features::{panel_area, power};
use crate::shell::theme_fade;
use super::{night, radio, repaint, vpn, with};
use super::form::{self, field, two};
use super::pages::*;
use super::parts::*;
use super::state::State;
use super::tiles::*;
use aether_shell_core::quick::hotspot::{hotspot_busy, hotspot_name, hotspot_refresh, hotspot_set};
use aether_shell_core::media::qr;
use aether_shell_core::quick::switches::battery_saver_on;

// Ids of this file; the others of 851..=899 are in `parts.rs`, `form.rs` and `vpn.rs`.
const MORE: i32 = 880;
const SHOW: i32 = 884;

pub fn opened(sub: i32) {
    with(State::forget_typed);
    match sub {
        SUB_HOTSPOT => hotspot_refresh(),
        SUB_POWER => read_power(),
        _ => {}
    }
}

/// Not while the state is borrowed: Windows is asked.
fn read_power() {
    let now = power::mode();
    with(|s| s.power = now);
}

/// Title, line below it, and the switch in the header if there is one.
pub fn header(sub: i32) -> (&'static str, String, Option<bool>) {
    match sub {
        SUB_DARK => {
            let (apps, system) = theme_fade::dark_now();
            let s = match (apps, system) {
                (true, true) => "On",
                (false, false) => "Off",
                _ => "Apps and Windows differ",
            };
            ("Dark mode", s.into(), Some(apps && system))
        }
        SUB_AIR => {
            let on = with(|s| s.airplane);
            ("Airplane mode", if on { "Wi-Fi and Bluetooth are off" } else { "Off" }.into(), Some(on))
        }
        SUB_HOTSPOT => {
            let h = aether_shell_core::quick::hotspot::hotspot();
            let s = if hotspot_busy() {
                "One moment...".to_string()
            } else if !h.said.is_empty() {
                h.said.clone()
            } else if !h.able {
                "Connect to the internet first".into()
            } else if h.on {
                match h.guests {
                    0 => "On, nobody is connected".into(),
                    1 => "On, 1 device is connected".into(),
                    n => format!("On, {n} devices are connected"),
                }
            } else {
                "Off".into()
            };
            ("Mobile hotspot", s, Some(h.on))
        }
        SUB_POWER => ("Battery and power", if HAS_BAT.get() { format!("Battery {}%", BAT.get()) } else { "This PC has no battery".into() }, None),
        SUB_PRIVACY => ("Microphone and location", "What apps may use".into(), None),
        _ => ("Quick Settings", String::new(), None),
    }
}

/// The switch in the header.
pub fn switch(sub: i32) {
    match sub {
        SUB_DARK => qs_toggle_dark(),
        SUB_AIR => qs_toggle_airplane(),
        SUB_HOTSPOT => hotspot_set(!aether_shell_core::quick::hotspot::hotspot().on),
        _ => {}
    }
}

pub fn draw(sub: i32, l: f32, r: f32, y: &mut f32, t: f32, b: f32) {
    let a = At { l, r, t, b };
    match sub {
        SUB_DARK => {
            let (apps, system) = theme_fade::dark_now();
            row(&a, y, 0xE8FD, "Apps", "Windows and other programs", apps, ROW);
            row(&a, y, 0xE7F4, "Taskbar, Start, and panels", "", system, ROW + 1);
            row(&a, y, 0xE81E, "Transparency effects", "", theme_fade::transparency(), ROW + 2);
            if THEME_PREF.get() != 0 {
                note(&a, y, "AetherRS itself keeps the theme that is chosen in its settings.");
            }
            button(&a, l, r, *y, "Colors and looks of AetherRS", false, MORE);
            *y += sf(42.0);
        }
        SUB_AIR => {
            row(&a, y, 0xE701, "Wi-Fi", "", RAD_WIFI.get() == 1, ROW);
            row(&a, y, 0xE702, "Bluetooth", "", radio::bluetooth() == 1, ROW + 1);
            note(&a, y, "Both can be switched on again while airplane mode stays on.");
        }
        SUB_HOTSPOT => hotspot(&a, y),
        SUB_POWER => {
            row(&a, y, 0xE83F, "Battery saver", "Always while the PC runs on battery", battery_saver_on(), ROW);
            label(&a, y, "Power mode");
            let (mode, own) = with(|s| s.power);
            if own || mode < 0 {
                note(&a, y, "A power plan of its own is active. It has no modes to choose from.");
            } else {
                picks(&a, y, &["Efficient", "Balanced", "Fast"], mode);
            }
        }
        SUB_PRIVACY => {
            row(&a, y, 0xE720, "Microphone", "Off: muted and blocked for apps", qs_consent_allowed(QS_MIC_SUB), ROW);
            row(&a, y, 0xE81D, "Location", "Apps may ask where this PC is", qs_consent_allowed(QS_LOC_SUB), ROW + 1);
        }
        _ => {}
    }
}

fn hotspot(a: &At, y: &mut f32) {
    let pal = *PALETTE.borrow();
    if form::is_open() {
        label(a, y, "Name and password");
        field(a, y, 0, "Name", false);
        field(a, y, 1, "Password (8 characters or more)", false);
        *y += sf(4.0);
        return two(a, y, "Save");
    }
    let h = aether_shell_core::quick::hotspot::hotspot();
    if !h.able {
        return note(a, y, "The hotspot shares this PC's connection. It needs an internet connection and Wi-Fi.");
    }
    let b = *y + sf(64.0);
    draw_card(a.l, *y, a.r, b, sf(11.0), pal.chip, pal.line);
    let plain = with(|s| s.plain);
    let pass = if plain { h.password.clone() } else { "\u{2022}".repeat(h.password.chars().count().min(20)) };
    for (i, (what, value)) in [("Name", h.name.as_str()), ("Password", pass.as_str())].into_iter().enumerate() {
        let t = *y + sf(8.0) + i as f32 * sf(24.0);
        text(what, TF_SUB.borrow().as_ref(), a.l + sf(14.0), t, a.l + sf(92.0), t + sf(22.0), pal.sub, 1.0);
        text(crate::lang::keep(value), TF_S.borrow().as_ref(), a.l + sf(96.0), t, a.r - sf(14.0), t + sf(22.0), pal.text, 1.0);
    }
    *y = b + sf(8.0);
    let mid = (a.l + a.r) * 0.5;
    button(a, a.l, mid - sf(4.0), *y, if plain { "Hide password" } else { "Show password" }, false, SHOW);
    button(a, mid + sf(4.0), a.r, *y, "Change", false, ADD);
    *y += sf(42.0);
    if plain && !h.name.is_empty() {
        code(a, y, qr::wifi_payload(&h.name, &h.password, false));
    }
}

/// The QR code that connects a phone. It holds the password, so it is only there while that is readable.
fn code(a: &At, y: &mut f32, holds: String) {
    with(|s| {
        if s.code.as_ref().is_none_or(|(of, _)| *of != holds) {
            s.code = qr::encode_qr(&holds).ok().map(|made| (holds, made));
        }
        let Some((_, made)) = &s.code else { return };
        draw_code(made, (a.l + a.r) * 0.5, *y, sf(168.0));
        *y += sf(176.0);
    });
    note(a, y, "Scan this with a phone to connect it.");
}

/// Saves name and password of the hotspot.
pub fn hotspot_save([name, password, ..]: &form::Text) -> bool {
    hotspot_name(name.clone(), password.clone());
    true
}

/// A click on one of this file's ids.
pub fn activate(sub: i32, id: i32) {
    if !(vpn::REMOVE..=vpn::REMOVE + 14).contains(&id) {
        with(|s| s.sure.clear());
    }
    if form::activate(sub, id) || (sub == SUB_VPN && vpn::activate(id)) {
        return repaint();
    }
    match (sub, id) {
        (SUB_DARK, _) => {
            let (apps, system) = theme_fade::dark_now();
            match id - ROW {
                0 => drop(theme_fade::set_dark(!apps, system)),
                1 => drop(theme_fade::set_dark(apps, !system)),
                2 => theme_fade::set_transparency(!theme_fade::transparency()),
                _ if id == MORE => {
                    panel_area::close_then(|| crate::shell::open::open_aether_settings(Some("--page=appearance")));
                }
                _ => {}
            }
        }
        (SUB_AIR, ROW) => drop(radio::start(1, RAD_WIFI.get() != 1)),
        (SUB_AIR, _) => drop(radio::start(3, radio::bluetooth() != 1)),
        (SUB_POWER, ROW) => qs_toggle_saver(),
        (SUB_POWER, PICK..=862) => {
            let _ = power::set_mode(id - PICK);
            read_power();
        }
        (SUB_PRIVACY, ROW) => {
            qs_toggle_consent(QS_MIC_SUB);
            aether_shell_core::devices::audio_devices::mute_mic(!qs_consent_allowed(QS_MIC_SUB));
        }
        (SUB_PRIVACY, _) => qs_toggle_consent(QS_LOC_SUB),
        (SUB_NIGHT, _) => night::activate(id),
        (SUB_HOTSPOT, SHOW) => with(|s| s.plain = !s.plain),
        (SUB_HOTSPOT, ADD) => {
            let h = aether_shell_core::quick::hotspot::hotspot();
            form::open([h.name, h.password, String::new(), String::new(), String::new()]);
        }
        _ => {}
    }
    repaint();
}
