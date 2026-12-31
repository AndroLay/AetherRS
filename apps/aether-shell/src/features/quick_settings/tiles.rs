//! The tiles: which there are, which are shown, whether they are on, and what they switch.

use std::sync::atomic::Ordering;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
    QueryDisplayConfig,
};
use aether_shell_rt::bar::{PAN, PN_WIFI};
use aether_shell_rt::network::{NET, NET_WIFI};
use aether_shell_rt::prefs::{ini_delete, ini_string, ini_write};
use aether_shell_rt::prelude::*;
use aether_shell_rt::session::{RAD_BUSY, RAD_PEND_KIND, RAD_PEND_ON, RAD_WIFI};
use aether_shell_rt::win::w12_invalidate;
use crate::features::panel_area;
use crate::features::panel_area::Ask;
use crate::features::panel_area::ids::PAN_ID_QS_TILE;
use super::{radio, say, with};
use super::layout::*;
use super::pages::{
    self, SUB_ACCESS, SUB_AIR, SUB_BT, SUB_DARK, SUB_DEVICES, SUB_DISPLAY, SUB_HOTSPOT, SUB_NEARBY, SUB_NIGHT, SUB_NONE,
    SUB_POWER, SUB_PRIVACY, SUB_PROJECT, SUB_VPN,
};
use aether_shell_core::quick::hotspot::hotspot_set;
use aether_shell_core::quick::switches::{
    apply_battery_saver, battery_saver_on, dnd_is_on, dnd_set,
};
use aether_shell_core::quick::vpn::vpn_is_any_connected;

pub const QS_NTILE: usize = 16;

// What a tile does.
const QK_DARK: i32 = 2;
const QK_RADIO: i32 = 3;
const QK_AIRPLANE: i32 = 4;
const QK_HOTSPOT: i32 = 5;
const QK_NIGHT: i32 = 6;
const QK_DND: i32 = 7;
const QK_NEARBY: i32 = 8;
const QK_SAVER: i32 = 9;
const QK_MIC: i32 = 10;
const QK_LOC: i32 = 11;
/// Opens its page; there is nothing to switch.
const QK_SUB: i32 = 12;

// Where a tile's on/off state comes from.
const QST_NONE: i32 = 0;
pub const QST_WIFI: i32 = 1;
const QST_DARK: i32 = 2;
const QST_SAVER: i32 = 3;
pub const QST_BT: i32 = 4;
const QST_AIRPLANE: i32 = 5;
const QST_HOTSPOT: i32 = 6;
const QST_NIGHT: i32 = 7;
const QST_DND: i32 = 8;
const QST_NEARBY: i32 = 9;
const QST_MIC: i32 = 10;
const QST_LOC: i32 = 11;
const QST_CAST: i32 = 12;
const QST_VPN: i32 = 13;

/// Wi-Fi has a panel of its own.
const PAGE_WIFI: i32 = -1;

/// One tile.
pub struct QsTileDef {
    pub label: &'static str,
    pub glyph: u16,
    kind: i32,
    pub st: i32,
    /// What opens when the tile is held or clicked with the right button; `SUB_NONE` = it has no page and is switched.
    page: i32,
    /// The kind of radio: 1 = Wi-Fi, 3 = Bluetooth.
    radio: i32,
}

const fn tile(label: &'static str, glyph: u16, kind: i32, st: i32, page: i32, radio: i32) -> QsTileDef {
    QsTileDef { label, glyph, kind, st, page, radio }
}

/// Everything here is set in this panel. Windows' own Settings are not opened from it.
pub static G_QS_TILES: [QsTileDef; QS_NTILE] = [
    tile("Wi-Fi", 0xE701, QK_RADIO, QST_WIFI, PAGE_WIFI, 1),
    tile("Bluetooth", 0xE702, QK_RADIO, QST_BT, SUB_BT, 3),
    tile("Airplane mode", 0xE709, QK_AIRPLANE, QST_AIRPLANE, SUB_AIR, 0),
    tile("Mobile hotspot", 0xE704, QK_HOTSPOT, QST_HOTSPOT, SUB_HOTSPOT, 0),
    tile("VPN", 0xE705, QK_SUB, QST_VPN, SUB_VPN, 0),
    tile("Dark mode", 0xE793, QK_DARK, QST_DARK, SUB_DARK, 0),
    tile("Night light", 0xE708, QK_NIGHT, QST_NIGHT, SUB_NIGHT, 0),
    tile("Display", 0xE7F4, QK_SUB, QST_NONE, SUB_DISPLAY, 0),
    tile("Do not disturb", 0xE7ED, QK_DND, QST_DND, SUB_NONE, 0),
    tile("Project", 0xE7F8, QK_SUB, QST_CAST, SUB_PROJECT, 0),
    tile("Energy saver", 0x0000, QK_SAVER, QST_SAVER, SUB_POWER, 0),
    tile("Accessibility", 0xE776, QK_SUB, QST_NONE, SUB_ACCESS, 0),
    tile("Microphone", 0xE720, QK_MIC, QST_MIC, SUB_PRIVACY, 0),
    tile("Location", 0xE81D, QK_LOC, QST_LOC, SUB_PRIVACY, 0),
    tile("Nearby sharing", 0xE72D, QK_NEARBY, QST_NEARBY, SUB_NEARBY, 0),
    tile("Devices", 0xE770, QK_SUB, QST_NONE, SUB_DEVICES, 0),
];

// ---------------------------------------------------------------- which tiles are shown

pub fn qs_vp_top() -> i32 {
    sd(QS_PAD) + sd(QS_HEADH) + sd(QS_VGAP)
}

fn qs_vp_h() -> i32 {
    let v = with(|s| s.viewport);
    if v > 0 { v } else { sd(QS_VPH) }
}

pub fn qs_vp_bot() -> i32 {
    qs_vp_top() + qs_vp_h()
}

fn qs_hidden_labels() -> Vec<String> {
    let hidden = ini_string("qs", "hidden", "", 256);
    hidden
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn qs_is_hidden(i: usize) -> bool {
    let lbl = G_QS_TILES[i].label;
    qs_hidden_labels().iter().any(|b| b.eq_ignore_ascii_case(lbl))
}

pub fn qs_toggle_hidden(i: usize) {
    let lbl = G_QS_TILES[i].label;
    let mut blocked = qs_hidden_labels();
    if let Some(pos) = blocked.iter().position(|b| b.eq_ignore_ascii_case(lbl)) {
        blocked.remove(pos);
    } else {
        let vis_count = (0..QS_NTILE)
            .filter(|&k| !blocked.iter().any(|b| G_QS_TILES[k].label.eq_ignore_ascii_case(b)))
            .count();
        if vis_count <= 1 {
            say("Keep at least one Quick Settings tile visible");
            return;
        }
        blocked.push(lbl.to_string());
    }
    if blocked.is_empty() {
        let _ = ini_delete("qs", "hidden");
    } else {
        let _ = ini_write("qs", "hidden", &blocked.join(","));
    }
    qs_clamp_scroll();
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

pub fn qs_reset_hidden() {
    let _ = ini_delete("qs", "hidden");
    qs_clamp_scroll();
    say("All Quick Settings tiles restored");
    if !PAN.get().0.is_null() {
        w12_invalidate(PAN.get(), None, false);
    }
}

/// Return indices of Quick Settings tiles visible according to `[qs] hidden` in `settings.ini` (`71-23`).
pub fn qs_visible_tiles() -> Vec<usize> {
    let blocked = qs_hidden_labels();
    if blocked.is_empty() {
        return (0..QS_NTILE).collect();
    }
    let vis: Vec<usize> = (0..QS_NTILE)
        .filter(|&i| !blocked.iter().any(|b| G_QS_TILES[i].label.eq_ignore_ascii_case(b)))
        .collect();
    if vis.is_empty() { (0..QS_NTILE).collect() } else { vis }
}

pub fn qs_content_h() -> i32 {
    if with(|s| s.editing) {
        let pinned = (0..QS_NTILE).filter(|&i| !qs_is_hidden(i)).count() as i32;
        let hidden = (QS_NTILE as i32) - pinned;
        let p_rows = ((pinned + QS_TCOLS - 1) / QS_TCOLS).max(1);
        let h_rows = if hidden > 0 { ((hidden + QS_TCOLS - 1) / QS_TCOLS).max(1) } else { 0 };
        let mut h = sd(24) + p_rows * sd(QS_TILEH) + (p_rows - 1).max(0) * sd(QS_TGAP);
        h += sd(14) + sd(24);
        if h_rows > 0 {
            h += h_rows * sd(QS_TILEH) + (h_rows - 1).max(0) * sd(QS_TGAP);
        } else {
            h += sd(32);
        }
        return h + sd(6);
    }
    let items = qs_visible_tiles();
    let has_hero = items.contains(&0) && items.contains(&1);
    if has_hero {
        let rest = items.iter().filter(|&&i| i != 0 && i != 1).count() as i32;
        let rest_rows = ((rest + QS_TCOLS - 1) / QS_TCOLS).max(1);
        let rows = 1 + rest_rows;
        return rows * sd(QS_TILEH) + (rows - 1) * sd(QS_TGAP);
    }
    let n = items.len() as i32;
    let rows = ((n + QS_TCOLS - 1) / QS_TCOLS).max(1);
    rows * sd(QS_TILEH) + (rows - 1) * sd(QS_TGAP)
}

pub fn qs_max_scroll() -> i32 {
    (qs_content_h() - qs_vp_h()).max(0)
}

pub fn qs_clamp_scroll() {
    let most = qs_max_scroll();
    with(|s| s.tiles.fit(most));
}

// ---------------------------------------------------------------- what tiles switch

pub const QS_MIC_SUB: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
pub const QS_LOC_SUB: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location";
const QS_CDP_SUB: &str = r"Software\Microsoft\Windows\CurrentVersion\CDP";

/// Permission to use a device: `Deny` means blocked; without a key or value it is allowed.
pub fn qs_consent_allowed(sub: &str) -> bool {
    match reg::get_string(sub, "Value") {
        Some(v) => !v.trim_end_matches('\0').eq_ignore_ascii_case("Deny"),
        None => true,
    }
}

/// Changes a permission: writes `Deny` when it is allowed and `Allow` when it is blocked.
pub fn qs_toggle_consent(sub: &str) {
    let val = if qs_consent_allowed(sub) { "Deny" } else { "Allow" };
    reg::set_string(sub, "Value", val);
}

/// Nearby sharing is on when the DWORD `NearShareChannelUserAuthzPolicy` isn't zero.
fn qs_is_nearby_on() -> bool {
    reg::get_dword(QS_CDP_SUB, "NearShareChannelUserAuthzPolicy").is_some_and(|v| v != 0)
}

fn qs_toggle_nearby() {
    let nv: u32 = if qs_is_nearby_on() { 0 } else { 1 };
    reg::set_dword(QS_CDP_SUB, "NearShareChannelUserAuthzPolicy", nv);
}

/// The screen is being cast (technology 15/17), or this is a remote session.
fn qs_is_casting_active() -> bool {
    if unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0 {
        return true;
    }
    let mut path_count: u32 = 0;
    let mut mode_count: u32 = 0;
    let rc = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) };
    if rc != ERROR_SUCCESS || path_count == 0 {
        return false;
    }
    // Zeroed buffers with the sizes from GetDisplayConfigBufferSizes.
    let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = (0..path_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = (0..mode_count).map(|_| unsafe { std::mem::zeroed() }).collect();
    let rc = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return false;
    }
    paths
        .iter()
        .take(path_count as usize)
        .any(|p| matches!(p.targetInfo.outputTechnology.0, 15 | 17))
}

pub fn qs_toggle_airplane() {
    let on = !with(|s| s.airplane);
    with(|s| s.airplane = on);
    // kind == 99 switches both Wi-Fi and Bluetooth radios together in one worker pass
    radio::start(99, !on);
    say(if on { "Airplane mode: On" } else { "Airplane mode: Off" });
}

fn qs_toggle_hotspot() {
    let on = !aether_shell_core::quick::hotspot::hotspot().on;
    hotspot_set(on);
    say(if on { "Mobile hotspot: Turning on..." } else { "Mobile hotspot: Turning off..." });
}

fn qs_toggle_dnd() {
    let on = !dnd_is_on();
    dnd_set(on);
    say(if on { "Do not disturb: On" } else { "Do not disturb: Off" });
}

pub fn qs_toggle_saver() {
    let on = !battery_saver_on();
    if !apply_battery_saver(on) {
        return say("Battery saver could not be changed");
    }
    with(|s| s.saver = on);
    say(if on { "Battery saver: On" } else { "Battery saver: Off" });
}

/// Dark or light, for programs and for Windows itself.
pub fn qs_toggle_dark() {
    let dark = !with(|s| s.dark);
    if crate::shell::theme_fade::set_dark(dark, dark) {
        with(|s| s.dark = dark);
    }
}

/// A tap on a tile.
pub fn qs_tile_act(d: &QsTileDef) {
    match d.kind {
        QK_DARK => {
            qs_toggle_dark();
            say(if with(|s| s.dark) { "Dark mode: On" } else { "Dark mode: Off" });
        }
        QK_AIRPLANE => qs_toggle_airplane(),
        QK_HOTSPOT => qs_toggle_hotspot(),
        QK_NIGHT => {
            let on = crate::shell::nightlight::toggle();
            if on {
                say(&format!("Night light: On ({}K)", crate::shell::nightlight::current_kelvin()));
            } else {
                say("Night light: Off");
            }
        }
        QK_DND => qs_toggle_dnd(),
        QK_NEARBY => {
            qs_toggle_nearby();
            say(if qs_is_nearby_on() { "Nearby sharing: On" } else { "Nearby sharing: Off" });
        }
        QK_SAVER => qs_toggle_saver(),
        QK_MIC => {
            qs_toggle_consent(QS_MIC_SUB);
            let allowed = qs_consent_allowed(QS_MIC_SUB);
            aether_shell_core::devices::audio_devices::mute_mic(!allowed);
            say(if allowed { "Microphone: Active" } else { "Microphone: Muted & blocked" });
        }
        QK_LOC => {
            qs_toggle_consent(QS_LOC_SUB);
            say(if qs_consent_allowed(QS_LOC_SUB) { "Location access: Allowed" } else { "Location access: Blocked" });
        }
        QK_SUB => {
            pages::open(d.page);
        }
        QK_RADIO => {
            let known = if d.radio == 1 { RAD_WIFI.get() } else { radio::bluetooth() };
            if known < 0 && RAD_BUSY.load(Ordering::SeqCst) == 0 {
                return say(if d.radio == 1 { "This PC has no Wi-Fi that can be switched" } else { "This PC has no Bluetooth that can be switched" });
            }
            let will_be_on = !qs_on(d);
            if radio::start(d.radio, will_be_on) {
                if d.radio == 1 {
                    say(if will_be_on { "Wi-Fi: On" } else { "Wi-Fi: Off" });
                } else if d.radio == 3 {
                    say(if will_be_on { "Bluetooth: On" } else { "Bluetooth: Off" });
                }
                w12_invalidate(PAN.get(), None, false);
            }
        }
        _ => {}
    }
}

/// Is `id` a Quick Settings tile?
pub fn qs_is_tile(id: i32) -> bool {
    id >= PAN_ID_QS_TILE && (id - PAN_ID_QS_TILE) < QS_NTILE as i32
}

/// Holding a tile: its page opens in this panel.
pub fn qs_tile_hold(id: i32) {
    if with(|s| s.editing) || !qs_is_tile(id) {
        return;
    }
    let d = &G_QS_TILES[(id - PAN_ID_QS_TILE) as usize];
    match d.page {
        PAGE_WIFI => panel_area::ask(Ask::Open(PN_WIFI, None)),
        SUB_NONE => qs_tile_act(d),
        page => pages::open(page),
    }
}

/// Is a tile on? The radio tiles use the worker's expected result while it runs.
pub fn qs_on(d: &QsTileDef) -> bool {
    match d.st {
        QST_WIFI => {
            if RAD_PEND_KIND.get() == 1 {
                return RAD_PEND_ON.get() != 0;
            }
            let w = RAD_WIFI.get();
            if w >= 0 {
                w == 1
            } else {
                NET.get() == NET_WIFI
            }
        }
        QST_BT => {
            if RAD_PEND_KIND.get() == 3 {
                return RAD_PEND_ON.get() != 0;
            }
            radio::bluetooth() == 1
        }
        QST_DARK => with(|s| s.dark),
        QST_SAVER => with(|s| s.saver),
        QST_AIRPLANE => with(|s| s.airplane),
        QST_HOTSPOT => aether_shell_core::quick::hotspot::hotspot().on,
        QST_NIGHT => crate::shell::nightlight::is_on(),
        QST_DND => dnd_is_on(),
        QST_NEARBY => qs_is_nearby_on(),
        QST_MIC => qs_consent_allowed(QS_MIC_SUB),
        QST_LOC => qs_consent_allowed(QS_LOC_SUB),
        QST_CAST => qs_is_casting_active(),
        QST_VPN => vpn_is_any_connected(),
        _ => false,
    }
}
