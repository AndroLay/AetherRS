//! More pages inside Quick Settings, so nothing there has to open Windows' Settings: colors, airplane mode, hotspot, power,
//! microphone and location, the schedule of night light, and adding a VPN. Drawn like the pages in `pages.rs`.

use crate::shell::prelude::*;
use super::frame::{qs_consent_allowed, qs_toggle_consent, QS_LOC_SUB, QS_MIC_SUB};
use super::pages::*;
use super::frame;
use crate::shell::{nightlight, qs_link, qs_ops, theme_fade};
use crate::features::power;
use crate::sync::SyncCell;

// Ids of this file: 851..=899.
const ROW: i32 = 851; // switches, 851..=859
const PICK: i32 = 860; // one of several, 860..=865
const FIELD: i32 = 870; // text fields, 870..=874
const STEP: i32 = 876; // minus and plus of the hours, 876..=879
const MORE: i32 = 880;
const ADD: i32 = 881;
const SAVE: i32 = 882;
const CANCEL: i32 = 883;
const SHOW: i32 = 884;
const REMOVE: i32 = 885; // VPN rows, 885..=899

const TUNNELS: [(&str, &str); 4] = [("Automatic", "Automatic"), ("IKEv2", "Ikev2"), ("L2TP", "L2tp"), ("SSTP", "Sstp")];
const MOST: usize = 120;

/// Text that is being typed: VPN = name, server, user, password, key; hotspot = name, password.
static FORM: SyncCell<RefCell<Option<[String; 5]>>> = SyncCell::new(RefCell::new(None));
static AT: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
static TUNNEL: SyncCell<Cell<usize>> = SyncCell::new(Cell::new(0));
/// The VPN whose removal waits for a second click.
static SURE: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
/// The hotspot's password is readable.
static PLAIN: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
/// (power mode, plan of its own), read when the page opens.
static POWER: SyncCell<Cell<(i32, bool)>> = SyncCell::new(Cell::new((-1, false)));

pub fn opened(sub: i32) {
    closed();
    match sub {
        SUB_HOTSPOT => qs_link::hotspot_refresh(),
        SUB_POWER => POWER.set(power::mode()),
        _ => {}
    }
}

pub fn closed() {
    // Typed passwords don't stay in memory.
    if let Some(mut f) = FORM.borrow_mut().take() {
        f.iter_mut().for_each(wipe);
    }
    SURE.borrow_mut().clear();
    PLAIN.set(false);
}

fn wipe(s: &mut String) {
    // SAFETY: zeros are valid text, and the length stays the same.
    unsafe { s.as_bytes_mut() }.fill(0);
    std::hint::black_box(&s);
    s.clear();
}

fn repaint() {
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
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
            let on = frame::QS_AIRPLANE.get();
            ("Airplane mode", if on { "Wi-Fi and Bluetooth are off" } else { "Off" }.into(), Some(on))
        }
        SUB_HOTSPOT => {
            let h = qs_link::hotspot();
            let s = if qs_link::hotspot_busy() {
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
        SUB_DARK => frame::qs_toggle_dark(),
        SUB_AIR => frame::qs_toggle_airplane(),
        SUB_HOTSPOT => qs_link::hotspot_set(!qs_link::hotspot().on),
        _ => {}
    }
}

struct At {
    l: f32,
    r: f32,
    /// The part of the page that can be seen.
    t: f32,
    b: f32,
}

/// Clicks only count where the page can be seen.
fn hit(a: &At, x0: f32, y0: f32, x1: f32, y1: f32, id: i32) {
    let (t, b) = (y0.max(a.t), y1.min(a.b));
    if b > t {
        pan_hit(x0, t, x1, b, id);
    }
}

fn row(a: &At, y: &mut f32, g: u16, title: &str, sub: &str, on: bool, id: i32) {
    let pal = *PALETTE.borrow();
    let b = *y + sf(52.0);
    draw_card(a.l, *y, a.r, b, sf(11.0), pal.chip, pal.line);
    let cy = (*y + b) * 0.5;
    glyph(g, TF_GLYPH.borrow().as_ref(), a.l + sf(24.0), cy, sf(11.0), if on { pal.accent_ink } else { pal.glyph }, 1.0);
    if sub.is_empty() {
        text(title, TF_S.borrow().as_ref(), a.l + sf(46.0), *y, a.r - sf(64.0), b, pal.text, 1.0);
    } else {
        text(title, TF_S.borrow().as_ref(), a.l + sf(46.0), *y + sf(6.0), a.r - sf(64.0), *y + sf(27.0), pal.text, 1.0);
        text(sub, TF_SUB.borrow().as_ref(), a.l + sf(46.0), *y + sf(27.0), a.r - sf(64.0), b - sf(6.0), pal.sub, 1.0);
    }
    if b > a.t && *y < a.b {
        draw_toggle(a.r - sf(30.0), cy, on, id);
        hit(a, a.l, *y, a.r, b, id); // the whole row can be clicked
    }
    *y = b + sf(8.0);
}

fn label(a: &At, y: &mut f32, s: &str) {
    text(s, TF_SUB.borrow().as_ref(), a.l + sf(2.0), *y, a.r, *y + sf(16.0), PALETTE.borrow().sub, 1.0);
    *y += sf(20.0);
}

/// A few lines of explanation.
fn note(a: &At, y: &mut f32, s: &str) {
    let h = measure_text_wrap_h(s, TF_SUB.borrow().as_ref(), a.r - a.l - sf(4.0)).max(sf(16.0));
    text_wrap(s, TF_SUB.borrow().as_ref(), a.l + sf(2.0), *y, a.r - sf(2.0), *y + h + sf(2.0), PALETTE.borrow().sub, 1.0);
    *y += h + sf(10.0);
}

fn picks(a: &At, y: &mut f32, names: &[&str], cur: i32) {
    let pal = *PALETTE.borrow();
    let gap = sf(6.0);
    let w = (a.r - a.l - gap * (names.len() as f32 - 1.0)) / names.len() as f32;
    let b = *y + sf(34.0);
    for (i, n) in names.iter().enumerate() {
        let x = a.l + i as f32 * (w + gap);
        let on = i as i32 == cur;
        if on {
            fill_rr(x, *y, x + w, b, sf(9.0), pal.accent, 1.0);
        } else {
            draw_card(x, *y, x + w, b, sf(9.0), pal.chip, pal.line);
        }
        if PAN_HOV.get() == PICK + i as i32 {
            fill_rr(x, *y, x + w, b, sf(9.0), pal.hover, 1.0);
        }
        hit(a, x, *y, x + w, b, PICK + i as i32);
        text(n, TF_SC.borrow().as_ref(), x + sf(2.0), *y, x + w - sf(2.0), b, if on { QS_ON_INK } else { pal.text }, 1.0);
    }
    *y = b + sf(10.0);
}

fn field(a: &At, y: &mut f32, i: usize, hint: &str, secret: bool) {
    let pal = *PALETTE.borrow();
    let s = FORM.borrow().as_ref().map(|f| f[i].clone()).unwrap_or_default();
    let here = AT.get() == i;
    let b = *y + sf(30.0);
    draw_card(a.l, *y, a.r, b, sf(8.0), pal.track, if here { pal.accent } else { pal.line });
    hit(a, a.l, *y, a.r, b, FIELD + i as i32);
    let shown = if secret { "\u{2022}".repeat(s.chars().count()) } else { s.clone() };
    let line = if s.is_empty() && !here { hint.to_string() } else if here { format!("{shown}|") } else { shown };
    let r = if s.is_empty() || !here { a.r } else { a.r - sf(90.0) };
    let ink = if s.is_empty() && !here { pal.sub } else { pal.text };
    if s.is_empty() && !here {
        text(&line, TF_S.borrow().as_ref(), a.l + sf(10.0), *y, r - sf(10.0), b, ink, 1.0);
    } else {
        text(crate::lang::keep(&line), TF_S.borrow().as_ref(), a.l + sf(10.0), *y, r - sf(10.0), b, ink, 1.0);
    }
    *y = b + sf(7.0);
}

fn button(a: &At, x0: f32, x1: f32, y0: f32, s: &str, main: bool, id: i32) {
    let y1 = y0 + sf(32.0);
    if y1 > a.t && y0 < a.b {
        draw_pill_btn(x0, y0, x1, y1, s, main, id);
    }
}

fn two(a: &At, y: &mut f32, yes: &str) {
    let mid = (a.l + a.r) * 0.5;
    button(a, a.l, mid - sf(4.0), *y, yes, true, SAVE);
    button(a, mid + sf(4.0), a.r, *y, "Cancel", false, CANCEL);
    *y += sf(42.0);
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
            row(&a, y, 0xE702, "Bluetooth", "", frame::RAD_BT.get() == 1, ROW + 1);
            note(&a, y, "Both can be switched on again while airplane mode stays on.");
        }
        SUB_HOTSPOT => hotspot(&a, y),
        SUB_POWER => {
            row(&a, y, 0xE83F, "Battery saver", "Always while the PC runs on battery", qs_ops::battery_saver_on(), ROW);
            label(&a, y, "Power mode");
            let (mode, own) = POWER.get();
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
    if FORM.borrow().is_some() {
        label(a, y, "Name and password");
        field(a, y, 0, "Name", false);
        field(a, y, 1, "Password (8 characters or more)", false);
        *y += sf(4.0);
        return two(a, y, "Save");
    }
    let h = qs_link::hotspot();
    if !h.able {
        return note(a, y, "The hotspot shares this PC's connection. It needs an internet connection and Wi-Fi.");
    }
    let b = *y + sf(64.0);
    draw_card(a.l, *y, a.r, b, sf(11.0), pal.chip, pal.line);
    let pass = if PLAIN.get() { h.password.clone() } else { "\u{2022}".repeat(h.password.chars().count().min(20)) };
    for (i, (what, value)) in [("Name", h.name.as_str()), ("Password", pass.as_str())].into_iter().enumerate() {
        let t = *y + sf(8.0) + i as f32 * sf(24.0);
        text(what, TF_SUB.borrow().as_ref(), a.l + sf(14.0), t, a.l + sf(92.0), t + sf(22.0), pal.sub, 1.0);
        text(crate::lang::keep(value), TF_S.borrow().as_ref(), a.l + sf(96.0), t, a.r - sf(14.0), t + sf(22.0), pal.text, 1.0);
    }
    *y = b + sf(8.0);
    let mid = (a.l + a.r) * 0.5;
    button(a, a.l, mid - sf(4.0), *y, if PLAIN.get() { "Hide password" } else { "Show password" }, false, SHOW);
    button(a, mid + sf(4.0), a.r, *y, "Change", false, ADD);
    *y += sf(42.0);
}

/// Below the slider of the night light page.
pub fn night_schedule(l: f32, r: f32, y: &mut f32, t: f32, b: f32) {
    let a = At { l, r, t, b };
    let pal = *PALETTE.borrow();
    let (on, from, to) = nightlight::schedule();
    row(&a, y, 0xE823, "On a schedule", "Switches on and off by itself", on, ROW);
    if !on {
        return;
    }
    let mid = (l + r) * 0.5;
    for (i, (what, h)) in [("From", from), ("To", to)].into_iter().enumerate() {
        let (x0, x1) = if i == 0 { (l, mid - sf(4.0)) } else { (mid + sf(4.0), r) };
        let e = *y + sf(38.0);
        draw_card(x0, *y, x1, e, sf(10.0), pal.chip, pal.line);
        text(what, TF_SUB.borrow().as_ref(), x0 + sf(12.0), *y, x0 + sf(56.0), e, pal.sub, 1.0);
        let id = STEP + i as i32 * 2;
        for (k, (g, x)) in [(0xE738u16, x1 - sf(106.0)), (0xE710, x1 - sf(20.0))].into_iter().enumerate() {
            let me = id + k as i32;
            if PAN_HOV.get() == me {
                fill_rr(x - sf(14.0), *y + sf(5.0), x + sf(14.0), e - sf(5.0), sf(7.0), pal.hover, 1.0);
            }
            hit(&a, x - sf(16.0), *y, x + sf(16.0), e, me);
            glyph(g, TF_GLYPH_SM.borrow().as_ref(), x, (*y + e) * 0.5, sf(8.0), pal.glyph, 1.0);
        }
        text(&format!("{h:02}:00"), TF_SSC.borrow().as_ref(), x1 - sf(90.0), *y, x1 - sf(36.0), e, pal.text, 1.0);
    }
    *y += sf(48.0);
}

/// The form for a new VPN. `true` = it is open and covers the list.
pub fn vpn_form(l: f32, r: f32, y: &mut f32, t: f32, b: f32) -> bool {
    if FORM.borrow().is_none() {
        return false;
    }
    let a = At { l, r, t, b };
    field(&a, y, 0, "Name, for example Work", false);
    field(&a, y, 1, "Server address", false);
    label(&a, y, "Kind");
    picks(&a, y, &TUNNELS.map(|t| t.0), TUNNEL.get() as i32);
    if TUNNEL.get() == 2 {
        field(&a, y, 4, "Shared key (from your provider)", true);
    }
    field(&a, y, 2, "User name (optional)", false);
    field(&a, y, 3, "Password (optional)", true);
    *y += sf(4.0);
    two(&a, y, "Save");
    true
}

/// Below the list of VPNs.
pub fn vpn_add_button(l: f32, r: f32, y: &mut f32, t: f32, b: f32) {
    *y += sf(4.0);
    button(&At { l, r, t, b }, l, r, *y, "Add a VPN", false, ADD);
    *y += sf(42.0);
}

/// The bin beside a VPN. `true` = its removal waits for a second click.
pub fn vpn_bin(i: usize, name: &str, x0: f32, x1: f32, y0: f32, y1: f32) -> bool {
    let id = REMOVE + i as i32;
    let pal = *PALETTE.borrow();
    let sure = *SURE.borrow() == name;
    let cy = (y0 + y1) * 0.5;
    pan_hit(x0, y0, x1, y1, id);
    if sure || PAN_HOV.get() == id {
        fill_rr(x0 + sf(2.0), cy - sf(14.0), x1 - sf(2.0), cy + sf(14.0), sf(8.0), if sure { pal.accent } else { pal.hover }, 1.0);
    }
    glyph(0xE74D, TF_GLYPH_SM.borrow().as_ref(), (x0 + x1) * 0.5, cy, sf(8.5), if sure { QS_ON_INK } else { pal.sub }, 1.0);
    sure
}

fn save(sub: i32) {
    let Some(f) = FORM.borrow().clone() else { return };
    if sub == SUB_HOTSPOT {
        qs_link::hotspot_name(f[0].clone(), f[1].clone());
        return closed();
    }
    let (name, server) = (f[0].trim().to_string(), f[1].trim().to_string());
    if name.is_empty() || server.is_empty() {
        AT.set(usize::from(!name.is_empty()));
        return qs_ops::vpn_say("A name and a server address are needed");
    }
    if qs_ops::vpn_entries().iter().any(|v| v.name.eq_ignore_ascii_case(&name)) {
        AT.set(0);
        return qs_ops::vpn_say("There is already a VPN with this name");
    }
    qs_ops::vpn_add(qs_ops::VpnNew { name, server, kind: TUNNELS[TUNNEL.get()].1, user: f[2].trim().into(), password: f[3].clone(), key: f[4].clone() });
    closed();
}

/// A click on one of this file's ids.
pub fn activate(sub: i32, id: i32) {
    let nth = |from: i32| (id - from) as usize;
    if !(REMOVE..=REMOVE + 14).contains(&id) {
        SURE.borrow_mut().clear();
    }
    match (sub, id) {
        (SUB_DARK, _) => {
            let (apps, system) = theme_fade::dark_now();
            match id - ROW {
                0 => drop(theme_fade::set_dark(!apps, system)),
                1 => drop(theme_fade::set_dark(apps, !system)),
                2 => theme_fade::set_transparency(!theme_fade::transparency()),
                _ if id == MORE => {
                    panel_area::close_then(|| crate::shell::core_c3b::open_aether_settings(Some("--page=appearance")));
                }
                _ => {}
            }
        }
        (SUB_AIR, ROW) => drop(frame::rad_start(1, RAD_WIFI.get() != 1)),
        (SUB_AIR, _) => drop(frame::rad_start(3, frame::RAD_BT.get() != 1)),
        (SUB_POWER, ROW) => frame::qs_toggle_saver(),
        (SUB_POWER, PICK..=862) => {
            let _ = power::set_mode(id - PICK);
            POWER.set(power::mode());
        }
        (SUB_PRIVACY, ROW) => {
            qs_toggle_consent(QS_MIC_SUB);
            qs_ops::set_mic_endpoint_mute(!qs_consent_allowed(QS_MIC_SUB));
        }
        (SUB_PRIVACY, _) => qs_toggle_consent(QS_LOC_SUB),
        (SUB_NIGHT, ROW) => {
            let (on, a, b) = nightlight::schedule();
            nightlight::set_schedule(!on, a, b);
        }
        (SUB_NIGHT, STEP..=879) => {
            let (on, mut a, mut b) = nightlight::schedule();
            let by = if nth(STEP) % 2 == 0 { -1 } else { 1 };
            if nth(STEP) < 2 { a += by } else { b += by }
            nightlight::set_schedule(on, a, b);
        }
        (SUB_HOTSPOT, SHOW) => PLAIN.set(!PLAIN.get()),
        (SUB_HOTSPOT | SUB_VPN, ADD) => {
            let mut f: [String; 5] = Default::default();
            if sub == SUB_HOTSPOT {
                let h = qs_link::hotspot();
                (f[0], f[1]) = (h.name, h.password);
            }
            TUNNEL.set(0);
            AT.set(0);
            *FORM.borrow_mut() = Some(f);
            qs_sub_top();
        }
        (_, SAVE) => save(sub),
        (_, CANCEL) => closed(),
        (SUB_VPN, PICK..=863) => TUNNEL.set(nth(PICK).min(TUNNELS.len() - 1)),
        (_, FIELD..=874) => AT.set(nth(FIELD)),
        (SUB_VPN, REMOVE..=899) => {
            if let Some(v) = qs_ops::vpn_entries().get(nth(REMOVE)) {
                if *SURE.borrow() == v.name {
                    SURE.borrow_mut().clear();
                    qs_ops::vpn_remove(v);
                } else {
                    *SURE.borrow_mut() = v.name.clone();
                }
            }
        }
        _ => {}
    }
    repaint();
}

#[cfg(debug_assertions)]
pub fn sample_form() {
    TUNNEL.set(2);
    AT.set(1);
    *FORM.borrow_mut() = Some(["Work".into(), "vpn.example.com".into(), String::new(), "secret".into(), String::new()]);
}

/// The fields in the order they stand on the page.
fn order(sub: i32) -> &'static [usize] {
    match (sub, TUNNEL.get()) {
        (SUB_HOTSPOT, _) => &[0, 1],
        (_, 2) => &[0, 1, 4, 2, 3],
        _ => &[0, 1, 2, 3],
    }
}

const NAMES: [&str; 5] = ["qs-form-0", "qs-form-1", "qs-form-2", "qs-form-3", "qs-form-4"];

/// A key while a form is open. `true` = it was for the form.
pub fn on_key(sub: i32, vk: u16) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_TAB};
    if FORM.borrow().is_none() {
        return false;
    }
    let at = AT.get().min(4);
    if vk == VK_ESCAPE.0 {
        closed();
    } else if vk == VK_RETURN.0 {
        save(sub);
    } else if vk == VK_TAB.0 {
        let o = order(sub);
        let n = o.iter().position(|i| *i == at).map_or(0, |n| (n + 1) % o.len());
        AT.set(o[n]);
    } else {
        // The cursor is always at the end, so keys that would move it are left out.
        if matches!(vk, 0x23..=0x27) {
            return true;
        }
        let mut f = FORM.borrow_mut();
        let Some(s) = f.as_mut().map(|f| &mut f[at]) else { return false };
        let used = if at >= 3 { crate::text_edit::key_secret(NAMES[at], s, vk, MOST) } else { crate::text_edit::key(NAMES[at], s, vk, MOST) };
        drop(f);
        if used {
            repaint();
        }
        return used;
    }
    repaint();
    true
}

pub fn on_char(ch: u16) -> bool {
    let at = AT.get().min(4);
    let mut f = FORM.borrow_mut();
    let Some(s) = f.as_mut().map(|f| &mut f[at]) else { return false };
    if at >= 3 { crate::text_edit::typed_secret(NAMES[at], s, ch, MOST) } else { crate::text_edit::typed(NAMES[at], s, ch, MOST) };
    drop(f);
    repaint();
    true
}
