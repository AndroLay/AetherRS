//! What the closed notch shows: a song, the state of the PC, volume, brightness, the charger.

use windows::Win32::System::Power::POWERBROADCAST_SETTING;
use crate::bar::{IT_BAT, IT_NET, PANEL_OPEN, PN_QS, seen_on_top};
use crate::battery::{BAT, CHARGING, HAS_BAT, draw_battery};
use crate::clock::{DATE_SHORT, TIME};
use crate::drawing::{
    TF_BS, TF_GLYPH, TF_GLYPH_MD, TF_GLYPH_SM, TF_MED, TF_S, TF_SS, TF_XS, bt_card, fill_rr, glyph, measure_text, rgba,
    text, wf_text_c,
};
use crate::icons::draw_icon_at;
use crate::media::{MEDIA, draw_art, media_has_art};
use crate::network::{NET, NET_NONE, NET_WIFI};
use crate::notch::state::{HUD_BRI, HUD_MSG, HUD_NOTIF, HUD_VOL, NT_HUD, NT_OPEN};
use crate::prefs::NOTCH_HUD;
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use crate::volume::{EP_VOL, MUTE, VOL, vol_glyph};
use crate::win::{sf, w12_invalidate};
use super::ids::{NI_BAT, NI_MEDIA, NI_MUTE, NI_NET, NI_VOLTRK};
use super::messages::{nt_draw_notif, nt_msg_string, nt_set_msg, nt_sound};
use super::open::nt_show_temp;
use super::parts::{nt_bar, nt_fit, nt_hit, nt_hover, nt_inval, nt_knob, nt_local, nt_ring, nt_text_r, nt_wstr};
use super::song::{
    nt_has_media, nt_lyric_line, nt_media_meta, nt_media_sub, nt_timeline, nt_tint, nt_tone, nt_transport,
};
use super::state::{NOTCH, NT_STATE, NT_WND, nt_tick64};

/// The closed notch.
pub(super) struct HudState {
    pub(super) kind: Cell<i32>,
    pub(super) brightness: Cell<i32>,
}

impl HudState {
    pub(super) const fn new() -> Self {
        Self {
            kind: Cell::new(HUD_VOL),
            brightness: Cell::new(-1),
        }
    }
}

static NT_BRI_INIT: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
static NT_VOL_L: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
static NT_VOL_R: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));

// Network glyph; NET_BOTH is shown as wired.
fn nt_net_glyph() -> u16 {
    if NET.get() == NET_WIFI {
        0xE701
    } else if NET.get() == NET_NONE {
        0xEB55
    } else {
        0xE839
    }
}

// Event-driven Privacy HUD indicator dots (green = Camera, amber = Microphone), right-aligned at rx.
fn nt_draw_privacy_dots(mut rx: f32, cy: f32) -> f32 {
    let (cam, mic) = crate::island_host::privacy_active();
    if !cam && !mic {
        return rx;
    }
    let r = sf(3.5);
    if mic {
        let amber = rgba(255, 159, 10, 1.0);
        fill_rr(rx - r * 2.0, cy - r, rx, cy + r, r, amber, 1.0);
        rx -= r * 2.0 + sf(6.0);
    }
    if cam {
        let green = rgba(52, 199, 89, 1.0);
        fill_rr(rx - r * 2.0, cy - r, rx, cy + r, r, green, 1.0);
        rx -= r * 2.0 + sf(6.0);
    }
    rx - sf(4.0)
}

/// Network and battery status right-aligned at rx; returns the cluster's left x. With a screen it can be clicked, and
/// leaves out what a bar at the top of that screen shows already.
pub(super) fn nt_status(rx: f32, cy: f32, tf: Option<&IDWriteTextFormat>, bg: D2D1_COLOR_F, open_on: Option<&RECT>) -> f32 {
    let hit = open_on.is_some();
    let there = |ty: i32| open_on.is_some_and(|mon| seen_on_top(mon, &[ty]));
    let p = *PALETTE.borrow();
    let mut rx = rx;
    if HAS_BAT.get() && BAT.get() >= 0 && !there(IT_BAT) {
        let b = format!("{}%", BAT.get());
        let tw = measure_text(&b, tf);
        let l = rx - tw - sf(30.0);
        let low = !CHARGING.get() && BAT.get() <= 15;
        if hit {
            nt_hover(l - sf(6.0), cy - sf(13.0), rx + sf(6.0), cy + sf(13.0), sf(13.0), NI_BAT);
        }
        let c = if low { rgba(232, 72, 85, 1.0) } else { p.sub };
        nt_text_r(&b, tf, rx, cy - sf(10.0), cy + sf(10.0), c);
        draw_battery(rx - tw - sf(15.0), cy, sf(17.0), p.glyph, bg);
        rx = l - sf(10.0);
    }
    if there(IT_NET) {
        return nt_draw_privacy_dots(rx, cy);
    }
    if hit {
        nt_hover(rx - sf(26.0), cy - sf(13.0), rx, cy + sf(13.0), sf(13.0), NI_NET);
    }
    let gc = if NET.get() == NET_NONE { p.sub } else { p.glyph };
    glyph(nt_net_glyph(), TF_GLYPH_SM.borrow().as_ref(), rx - sf(13.0), cy, sf(8.0), gc, 1.0);
    nt_draw_privacy_dots(rx - sf(28.0), cy)
}

// Volume from the island, same as Quick Settings; raising from 0 unmutes.
pub(super) fn nt_vol_set(v: i32) {
    // A COM copy is held so the EP_VOL borrow does not span the call that triggers the callback.
    let ep = EP_VOL.borrow().clone();
    if let Some(ep) = ep {
        let v = v.clamp(0, 100);
        let _ = unsafe { ep.SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null()) };
        VOL.set(v);
        if MUTE.get() && v > 0 {
            let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
            MUTE.set(false);
        }
        let _ = w12_invalidate(NT_WND.get(), None, false);
    }
}

// Volume slider drag; x = client coordinate of the island window.
pub(super) fn nt_vol_drag(x: i32) {
    let (l, r) = (NT_VOL_L.get(), NT_VOL_R.get());
    if r <= l {
        return;
    }
    let f = (nt_local(x as f32) - l) / (r - l);
    let f = f.clamp(0.0, 1.0);
    nt_vol_set((f * 100.0).round() as i32);
}

// Volume row: mute button, slider (thumb grows when hovered or dragged), percentage.
pub(super) fn nt_vol_row(l: f32, r: f32, cy: f32) {
    let p = *PALETTE.borrow();
    let br = sf(13.0);
    nt_hover(l, cy - br, l + 2.0 * br, cy + br, br, NI_MUTE);
    let mute = MUTE.get();
    let mc = if mute { p.sub } else { p.glyph };
    glyph(vol_glyph(), TF_GLYPH_SM.borrow().as_ref(), l + br, cy, sf(8.0), mc, 1.0);
    let tl = l + 2.0 * br + sf(8.0);
    let tr = r - sf(38.0);
    NT_VOL_L.set(tl);
    NT_VOL_R.set(tr);
    let vol = VOL.get();
    let live = EP_VOL.borrow().is_some() && vol >= 0;
    if live {
        nt_hit(tl - sf(8.0), cy - sf(12.0), tr + sf(8.0), cy + sf(12.0), NI_VOLTRK);
    }
    let frac = if live && !mute { vol as f32 / 100.0 } else { 0.0 };
    let down = NOTCH.down.get() == NI_VOLTRK;
    let hot = down || NOTCH.hover.get() == NI_VOLTRK;
    nt_bar(tl, cy, tr, sf(5.0), frac, if mute { p.sub } else { p.accent });
    if live && hot {
        nt_knob((tl + frac * (tr - tl)).round(), cy, hot, down, p.accent);
    }
    let pct = if live { format!("{}%", if mute { 0 } else { vol }) } else { "--".to_string() };
    nt_text_r(&pct, TF_XS.borrow().as_ref(), r, cy - sf(9.0), cy + sf(9.0), if down { p.text } else { p.sub });
}

// ---------------------------------------------------------------- drawing: small states and HUD
// Compact island while media plays: small cover on the left, four visualizer bars on the right.
// The animation is fake (not an audio spectrum). Content is picked from the currently shown width for smooth transitions.
fn nt_draw_live(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let cy = h * 0.5;
    let art = sf(20.0);
    draw_art(sf(5.0), cy - art * 0.5, art);
    let bw = sf(3.0);
    let gap = sf(2.5);
    let mut x_end = w - sf(10.0);
    let shelf_n = NOTCH.shelf.items.borrow().len();
    if shelf_n > 0 {
        let badge = if shelf_n > 9 { "9+".to_string() } else { shelf_n.to_string() };
        let pw = sf(22.0);
        let px0 = x_end - pw;
        fill_rr(px0, cy - sf(8.0), x_end, cy + sf(8.0), sf(8.0), p.accent_soft, 1.0);
        wf_text_c(&badge, TF_XS.borrow().as_ref(), (px0 + x_end) * 0.5, cy - sf(8.0), cy + sf(8.0), &p.accent_ink);
        x_end = px0 - sf(6.0);
    }
    let t = nt_tick64() as f32 / 1000.0;
    let playing = MEDIA.borrow().status == 4;
    let tone = nt_tone();
    for i in 0..4 {
        let k = i as f32;
        let amp = if playing { ((t * (4.0 + k * 1.3)) + k * 1.7).sin().abs() } else { 0.0 };
        let bh = sf(4.0) + amp * sf(11.0);
        let x = x_end - bw - (3.0 - k) * (bw + gap);
        fill_rr(x, cy - bh * 0.5, x + bw, cy + bh * 0.5, bw * 0.5, tone, 1.0);
    }
    // Live privacy dots inside compact pill if camera/mic is active.
    let _ = nt_draw_privacy_dots(x_end - 4.0 * (bw + gap) - sf(4.0), cy);
}

pub(super) fn nt_draw_peek(w: f32, h: f32) {
    if NOTCH.drop.hover.get() || NOTCH.drop.peek.get() {
        let p = *PALETTE.borrow();
        let cy = h * 0.5;
        let pad = sf(6.0);
        bt_card(pad, pad, w - pad, h - pad, sf(16.0), &p.accent_soft, &p.accent_line, 1.0);
        glyph(0xE8B7, TF_GLYPH_MD.borrow().as_ref(), sf(30.0), cy, sf(11.0), p.accent, 1.0);
        let msg = nt_fit(
            "Drop files, folders, or apps into Shelf",
            TF_SS.borrow().as_ref(),
            (w - sf(64.0)).max(sf(60.0)),
        );
        text(&msg, TF_SS.borrow().as_ref(), sf(50.0), 0.0, w - sf(14.0), h, p.text, 1.0);
        return;
    }
    if nt_has_media() && w < sf(250.0) {
        nt_draw_live(w, h);
        return;
    }
    let p = *PALETTE.borrow();
    let cy = h * 0.5;
    if !nt_has_media() {
        // no media: clock, active external Aether Island activity OR upcoming synced calendar event OR date, status
        let mut x = sf(20.0);
        let tz = TIME.borrow().clone();
        let tw = measure_text(&tz, TF_MED.borrow().as_ref());
        text(&tz, TF_MED.borrow().as_ref(), x, 0.0, x + tw + sf(2.0), h, p.text, 1.0);
        x += tw + sf(12.0);
        let right_lim = w - sf(108.0);
        if let Some(act) = crate::island_host::primary_activity() {
            let dot_c = if let Some((r, g, b)) = act.accent_rgb {
                rgba(r as i32, g as i32, b as i32, 1.0)
            } else {
                p.accent
            };
            if let Some(pr) = act.progress {
                let r = sf(7.0);
                nt_ring(x + r, cy, r, sf(2.4), pr.clamp(0.0, 1.0), dot_c);
                x += r * 2.0 + sf(8.0);
            } else {
                let dr = sf(3.2);
                fill_rr(x, cy - dr, x + dr * 2.0, cy + dr, dr, dot_c, 1.0);
                x += sf(10.0);
            }
            let line = if let Some(b) = &act.badge {
                format!("{} \u{00B7} {}", act.title, b)
            } else if let Some(pr) = act.progress {
                format!("{}% \u{00B7} {}", (pr.clamp(0.0, 1.0) * 100.0).round() as i32, act.title)
            } else {
                act.title.clone()
            };
            let fitted = nt_fit(&line, TF_S.borrow().as_ref(), (right_lim - x).max(sf(24.0)));
            text(crate::lang::keep(&fitted), TF_S.borrow().as_ref(), x, 0.0, right_lim, h, p.text, 1.0);
            nt_status(w - sf(18.0), cy, TF_S.borrow().as_ref(), p.veil, None);
            return;
        }
        if crate::calendar_sync::notch_alerts_enabled() {
            if let Some((ev, delta)) = crate::calendar_sync::next_imminent() {
                let dr = sf(3.0);
                fill_rr(x, cy - dr, x + dr * 2.0, cy + dr, dr, p.accent, 1.0);
                x += sf(10.0);
                let line = format!("{} \u{00B7} {}", aether_ical::format_countdown(delta), ev.title);
                let fitted = nt_fit(&line, TF_S.borrow().as_ref(), (right_lim - x).max(sf(24.0)));
                text(crate::lang::keep(&fitted), TF_S.borrow().as_ref(), x, 0.0, right_lim, h, p.text, 1.0);
                nt_status(w - sf(18.0), cy, TF_S.borrow().as_ref(), p.veil, None);
                return;
            }
        }
        let ds = DATE_SHORT.borrow().clone();
        text(&ds, TF_S.borrow().as_ref(), x, 0.0, right_lim, h, p.sub, 1.0);
        nt_status(w - sf(18.0), cy, TF_S.borrow().as_ref(), p.veil, None);
        return;
    }
    let tone = nt_tone();
    nt_tint(0.0, 0.0, w, h, h * 0.5, tone, if LIGHT.get() { 0.24 } else { 0.32 }, 0.0);
    // Music keeps the view; a running download is a thin line below it.
    if let Some(pr) = crate::island_host::primary_activity().and_then(|a| a.progress) {
        nt_bar(h * 0.5, h - sf(4.0), w - h * 0.5, sf(2.0), pr.clamp(0.0, 1.0), p.accent);
    }
    let art = sf(44.0);
    let ax = sf(10.0);
    let has_art = media_has_art();
    if has_art {
        draw_art(ax, cy - art / 2.0, art);
    }
    let (big, gap) = (sf(17.0), sf(38.0));
    let bx = w - sf(20.0) - 2.0 * gap - 2.0 * sf(14.0);
    let tx = if has_art { ax + art + sf(12.0) } else { ax + sf(4.0) };
    let tr = bx - sf(10.0);
    nt_hit(ax, cy - art / 2.0, tr, cy + art / 2.0, NI_MEDIA);
    let max_tw = (tr - tx).max(sf(40.0));
    let lyr_on = nt_lyric_line().is_some();
    let raw_title = nt_wstr(&MEDIA.borrow().title);
    let title = if raw_title.is_empty() { nt_media_meta() } else { raw_title };
    let title = nt_fit(crate::lang::keep(&title), TF_BS.borrow().as_ref(), max_tw);
    let sub = nt_fit(&nt_media_sub(), TF_XS.borrow().as_ref(), max_tw);
    text(crate::lang::keep(&title), TF_BS.borrow().as_ref(), tx, sf(8.0), tr, sf(27.0), p.text, 1.0);
    text(&sub, TF_XS.borrow().as_ref(), tx, sf(26.0), tr, sf(43.0), if lyr_on { tone } else { p.sub }, 1.0);
    let (mut pos, mut dur) = (0i32, 0i32);
    if nt_timeline(&mut pos, &mut dur) && dur > 0 {
        nt_bar(tx, h - sf(12.0), tr, sf(3.0), (pos as f32 / dur as f32).clamp(0.0, 1.0), tone);
    }
    nt_transport(bx + sf(14.0) + gap, cy, big, sf(14.0), gap, tone);
}

// NOTCH.msg.glyph value for the charger connected message (not a real glyph code).
const NT_GLYPH_CHG: u16 = 0xFFFF;

pub(super) fn nt_draw_hud(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let cy = h * 0.5;
    let hud = NOTCH.hud.kind.get();
    if hud == HUD_NOTIF {
        nt_draw_notif(w, h);
        return;
    }
    if hud == HUD_MSG {
        let msg = nt_msg_string();
        if NOTCH.msg.warn.get() {
            // battery warning: the battery icon is drawn by hand (font glyphs render as blocks on this Windows)
            let warn = rgba(232, 72, 85, 1.0);
            draw_battery(sf(26.0), cy, sf(17.0), warn, p.veil);
            text(&msg, TF_S.borrow().as_ref(), sf(46.0), 0.0, w - sf(16.0), h, warn, 1.0);
            return;
        }
        if NOTCH.msg.glyph.get() == NT_GLYPH_CHG {
            // charger connected: accent battery icon (font glyphs render as blocks on this Windows)
            draw_battery(sf(26.0), cy, sf(17.0), p.accent, p.veil);
            text(&msg, TF_S.borrow().as_ref(), sf(46.0), 0.0, w - sf(16.0), h, p.text, 1.0);
            return;
        }
        let gl = NOTCH.msg.glyph.get();
        let g = if gl != 0 { gl } else { 0xE916 };
        let gc = if NOTCH.msg.red.get() { rgba(232, 72, 85, 1.0) } else { p.accent_ink };
        match NOTCH.msg.app_icon.borrow_mut().as_mut() {
            Some(i) => draw_icon_at(i, sf(15.0), cy - sf(11.0), sf(22.0), 1.0),
            None => glyph(g, TF_GLYPH.borrow().as_ref(), sf(26.0), cy, sf(10.0), gc, 1.0),
        }
        text(&msg, TF_S.borrow().as_ref(), sf(46.0), 0.0, w - sf(16.0), h, p.text, 1.0);
        return;
    }
    let vol = hud == HUD_VOL;
    let raw = if vol { if MUTE.get() { 0 } else { VOL.get() } } else { NOTCH.hud.brightness.get() };
    let v = raw.max(0);
    let g: u16 = if vol { vol_glyph() } else { 0xE706 };
    let off = vol && MUTE.get();
    glyph(g, TF_GLYPH.borrow().as_ref(), sf(26.0), cy, sf(10.0), if off { p.sub } else { p.glyph }, 1.0);
    let label = if off { "Muted".to_string() } else { v.to_string() };
    nt_text_r(&label, TF_BS.borrow().as_ref(), w - sf(20.0), 0.0, h, if off { p.sub } else { p.text });
    nt_bar(sf(48.0), cy, w - sf(66.0), sf(8.0), v as f32 / 100.0, if off { p.sub } else { p.accent });
}

// GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS.
pub(crate) const NT_BRI_GUID: windows::core::GUID = windows::core::GUID::from_u128(0x8ffee2c6_2d01_46be_adb9_398addc5b4ff);

// Charger plugged/unplugged (called by `battery::battery_update`): a short message in the island.
pub fn notch_plug(charging: bool, pct: i32) {
    let away = NT_WND.get().0.is_null();
    if !NOTCH_HUD.get() || !away && !NOTCH.shown.get() || pct < 0 {
        return;
    }
    let _ = nt_sound(if charging { "in" } else { "out" });
    let msg = if charging {
        format!("Charging \u{00B7} {}%", pct)
    } else {
        format!("Charger unplugged \u{00B7} {}%", pct)
    };
    if away {
        return crate::popups::message(&msg, if charging { 0xE945 } else { 0xE83F }, false, 3000);
    }
    nt_set_msg(&msg);
    NOTCH.msg.warn.set(false);
    NOTCH.msg.glyph.set(if charging { NT_GLYPH_CHG } else { 0 });
    NOTCH.hud.kind.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 3000);
    }
}

// Volume changed (WM_VOLCHG). Not shown while Quick Settings is open.
pub fn notch_volume(prev_vol: i32, prev_mute: bool) {
    let st = NT_STATE.get();
    if NOTCH.shown.get() && (st == NT_OPEN || (st == NT_HUD && NOTCH.hud.kind.get() == HUD_VOL)) {
        nt_inval();
    }
    let apart = crate::popups::hud();
    if !NOTCH_HUD.get()
        || NT_WND.get().0.is_null() && !apart
        || prev_vol < 0
        || VOL.get() < 0
        || (prev_vol == VOL.get() && prev_mute == MUTE.get())
        || PANEL_OPEN.get() == PN_QS
    {
        return;
    }
    if apart {
        return crate::popups::volume();
    }
    NOTCH.hud.kind.set(HUD_VOL);
    nt_show_temp(NT_HUD, 1500);
}

// Brightness changed (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE). The first notification = initial value,
// not shown. lp is a POWERBROADCAST_SETTING.
pub fn notch_power(lp: LPARAM) {
    let apart = crate::popups::hud();
    if NT_WND.get().0.is_null() && !apart || lp.0 == 0 {
        return;
    }
    // SAFETY: lp points to a POWERBROADCAST_SETTING that is valid during WM_POWERBROADCAST;
    // Data is read as u32 only when DataLength >= 4.
    let (guid, len, raw) = unsafe {
        let s = lp.0 as *const POWERBROADCAST_SETTING;
        let len = (*s).DataLength;
        let guid = (*s).PowerSetting;
        let raw = if len >= 4 {
            std::ptr::read_unaligned(std::ptr::addr_of!((*s).Data) as *const u32)
        } else {
            0
        };
        (guid, len, raw)
    };
    if guid != NT_BRI_GUID || len < 4 {
        return;
    }
    let v = raw as i32;
    if !NT_BRI_INIT.get() {
        NT_BRI_INIT.set(true);
        NOTCH.hud.brightness.set(v);
        return;
    }
    if v == NOTCH.hud.brightness.get() {
        return;
    }
    NOTCH.hud.brightness.set(v);
    // 2026-11-15: brightness HUD also in the default mode (user request: all alerts through the notch).
    if !NOTCH_HUD.get() || PANEL_OPEN.get() == PN_QS {
        return;
    }
    if apart {
        return crate::popups::brightness(v);
    }
    NOTCH.hud.kind.set(HUD_BRI);
    nt_show_temp(NT_HUD, 1500);
}

// Low battery warning: called by BatteryUpdate. false = cannot show yet; the caller defers the
// warning.
pub fn notch_battery_alert(pct: i32) -> bool {
    if NOTCH_HUD.get() && NT_WND.get().0.is_null() {
        let _ = nt_sound("low");
        crate::popups::message(&format!("Battery {}% \u{2014} connect the charger", pct), 0xE850, pct <= 5, 6000);
        return true;
    }
    if !NOTCH_HUD.get() || NT_WND.get().0.is_null() || !NOTCH.shown.get() {
        return false;
    }
    let _ = nt_sound("low");
    nt_set_msg(&format!("Battery {}% \u{2014} connect the charger", pct));
    NOTCH.msg.warn.set(pct <= 5);
    NOTCH.msg.glyph.set(0);
    NOTCH.hud.kind.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 6000);
    }
    true
}

/// A short text in the notch, at most 95 characters: drawn again when it is open, otherwise shown for `ms`.
/// `glyph` 0 = none. The notch must exist.
pub fn notch_text(text: &str, glyph: u16, warn: bool, ms: u32) {
    *NOTCH.msg.text.borrow_mut() = text.chars().take(95).collect();
    NOTCH.msg.warn.set(warn);
    NOTCH.msg.glyph.set(glyph);
    NOTCH.hud.kind.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, ms);
    }
}
