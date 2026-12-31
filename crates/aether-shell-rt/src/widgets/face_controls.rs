//! Things to press: search, programs, songs, sound, switches, messages.

use aether_widget_sdk::WidgetStyle;
use crate::drawing::{
    TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_MD, TF_GLYPH_SM, TF_SS, TF_SSC, TF_XS, TF_XSC, fill_rr, glyph, rf, rgba, text,
};
use crate::icons::icon_bitmap;
use crate::media::{MEDIA, draw_art, media_has_art, media_source_name};
use crate::network::{NET, NET_BOTH, NET_WIFI, SSID};
use crate::prefs::NOTCH_LYRICS;
use crate::prelude::*;
use crate::session::RAD_WIFI;
use crate::theme::LIGHT;
use crate::volume::{MUTE, VOL};
use crate::win::sf;
use super::act::ActionHit;
use super::backdrop::widget_accent_colors;
use super::face_files::cover_card;
use super::feeds::tick_now;
use super::history::wg_kind;
use super::ink::widget_palette;
use super::kit::{Al, BLUE, BOLD, Cx, GREEN, ORANGE, REG, SEMI, TEAL, VIOLET, col, disc, fade};
use super::moving::wg_is_edit_mode;
use super::state::WG;

/// Format seconds as `m:ss` or `h:mm:ss` for long videos/tracks.
pub(super) fn wg_fmt_dur(sec: i32) -> String {
    let s = sec.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// What plays, and how far it is now.
pub(super) struct Song {
    pub(super) title: String,
    pub(super) artist: String,
    /// 4 = it plays.
    pub(super) status: i32,
    pub(super) pos_ms: i64,
    /// Length in seconds; 0 = not known.
    pub(super) dur_s: i32,
}

pub(super) fn song_now() -> Song {
    let m = MEDIA.borrow();
    let words = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
    let span = m.tl_end - m.tl_start;
    let dur_s = if m.has && span > 10_000_000 { (span / 10_000_000) as i32 } else { 0 };
    let mut ps = (m.tl_pos - m.tl_start) as f64 / 1e7;
    if m.status == 4 && m.tl_upd > 0 {
        // SAFETY: only returns the time.
        let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
        let now_ft = (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64;
        let el = (now_ft - m.tl_upd) as f64 / 1e7;
        if el > 0.0 && el < 6.0 * 3600.0 {
            ps += el;
        }
    }
    let at = if dur_s > 0 { ps.clamp(0.0, dur_s as f64) } else { ps.max(0.0) };
    Song { title: words(&m.title), artist: words(&m.artist), status: m.status, pos_ms: (at * 1000.0) as i64, dur_s }
}

/// A slim player shows nothing at all: nothing plays, its owner wants it so, and the desktop isn't being arranged.
pub(super) fn slim_hidden(id: &str, st: WidgetStyle) -> bool {
    st.hide_idle && st.design != 0 && wg_kind(id) == "mini" && !wg_is_edit_mode() && MEDIA.borrow().title[0] == 0
}

/// What plays, or an example for the library.
pub(super) fn shown_song(c: &Cx) -> Song {
    if c.preview {
        Song { title: "Ambient-Chillout.mp3".into(), artist: "Ambient Chill".into(), status: 4, pos_ms: 134_000, dur_s: 285 }
    } else {
        song_now()
    }
}

/// Title, three buttons and a thin line for how far the song is. Fainter while nothing plays.
pub(super) fn x_mini_slim(c: &mut Cx) {
    let song = shown_song(c);
    let has = !song.title.is_empty();
    let dim = if has { 1.0 } else { 0.50 };
    let r = c.wd() - 14.0;
    let (ink, sub) = (fade(c.pal.text, dim), fade(c.pal.sub, dim));
    let left = r - 104.0;
    if has {
        let keep = crate::lang::keep;
        c.t(keep(&song.title), 13.5, SEMI, Al::L, [14.0, 8.0, left, 28.0], ink);
        c.t(keep(&song.artist), 11.0, REG, Al::L, [14.0, 27.0, left, 43.0], sub);
    } else {
        c.t("Not playing", 13.5, SEMI, Al::L, [14.0, 16.0, left, 36.0], ink);
    }
    let buttons = [(0xE892u16, "cmd:media_prev"), (if song.status == 4 { 0xE769 } else { 0xE768 }, "cmd:media_toggle"), (0xE893, "cmd:media_next")];
    for (i, (g, act)) in buttons.into_iter().enumerate() {
        let x = r - 84.0 + 38.0 * i as f32;
        glyph(g, TF_GLYPH.borrow().as_ref(), sf(x), sf(26.0), sf(if i == 1 { 13.0 } else { 10.0 }), ink, 1.0);
        if has {
            c.hit(rf(sf(x - 19.0), sf(4.0), sf(x + 19.0), sf(48.0)), act);
        }
    }
    let (l, rr, t) = (sf(14.0), sf(r), sf(50.0).round());
    let b = t + sf(2.0).round().max(2.0);
    fill_rr(l, t, rr, b, (b - t) / 2.0, fade(c.pal.text, 0.20 * dim), 1.0);
    if song.dur_s > 0 {
        let part = (song.pos_ms as f32 / 1000.0 / song.dur_s as f32).clamp(0.0, 1.0);
        fill_rr(l, t, l + (rr - l) * part, b, (b - t) / 2.0, c.custom_acc.unwrap_or(c.pal.text), 1.0);
    }
    c.bg = Some("app:media".into());
}

/// Draw the desktop "Now Playing" media/video widget (cover, title, artist/source or live lyrics, timeline, controls).
pub(super) fn draw_media_widget(slot: usize, style: WidgetStyle, w: f32, h: f32) {
    let (pal, _) = widget_palette(slot, style);
    let (acc, acc_ink) = widget_accent_colors(style, &pal);
    let pad = sf(14.0);
    let mut hits = Vec::new();

    let Song { title, artist, status, pos_ms: pos_ms_now, dur_s } = song_now();
    let pos_s = (pos_ms_now / 1000) as i32;

    if title.is_empty() {
        WG.background_acts.borrow_mut()[slot] = Some("app:media".into());
        let cx = w * 0.5;
        let cy = h * 0.5;
        fill_rr(cx - sf(20.0), cy - sf(32.0), cx + sf(20.0), cy + sf(8.0), sf(12.0), pal.accent_soft, 1.0);
        glyph(0xE8D6, TF_GLYPH_MD.borrow().as_ref(), cx, cy - sf(12.0), sf(12.0), acc, 1.0);
        text("Nothing playing", TF_SSC.borrow().as_ref(), pad, cy + sf(12.0), w - pad, cy + sf(30.0), pal.text, 1.0);
        text("Music & video will appear here", TF_XSC.borrow().as_ref(), pad, cy + sf(29.0), w - pad, cy + sf(45.0), pal.sub, 1.0);
        WG.hits.borrow_mut()[slot] = hits;
        return;
    }

    let art = sf(58.0);
    let has_art = media_has_art();
    let tx = if has_art {
        // Soft elevation behind real album art; leave completely clean when track has no thumbnail
        fill_rr(pad + sf(1.0), pad + sf(3.0), pad + art - sf(1.0), pad + art + sf(2.0), sf(10.0), rgba(0, 0, 0, if LIGHT.get() { 0.12 } else { 0.34 }), 1.0);
        draw_art(pad, pad, art);
        pad + art + sf(12.0)
    } else {
        pad
    };
    let tr = w - pad;
    let src = media_source_name(40);
    let sub_base = if !artist.is_empty() && !src.is_empty() {
        format!("{artist} \u{00B7} {src}")
    } else if !artist.is_empty() {
        artist.clone()
    } else if !src.is_empty() {
        src
    } else {
        "Now Playing".to_string()
    };

    // Show synced lyric line if active, otherwise status badge + artist & source app
    let lyr_key = crate::lyrics::key(&artist, &title);
    let lyr_line = if NOTCH_LYRICS.get() {
        crate::lyrics::line(&lyr_key, pos_ms_now).filter(|l| !l.trim().is_empty())
    } else {
        None
    };

    text(&title, TF_SS.borrow().as_ref(), tx, pad + sf(1.0), tr, pad + sf(21.0), pal.text, 1.0);
    // Live playing dot beside artist/source
    let dot_col = if status == 4 { acc } else { pal.sub };
    disc(tx + sf(3.5), pad + sf(30.0), sf(3.0), dot_col);
    text(&sub_base, TF_XS.borrow().as_ref(), tx + sf(11.0), pad + sf(22.0), tr, pad + sf(38.0), pal.sub, 1.0);
    if let Some(ll) = lyr_line {
        text(&ll, TF_XS.borrow().as_ref(), tx, pad + sf(40.0), tr, pad + sf(57.0), acc_ink, 1.0);
    }

    // Timeline bar + elapsed/total duration (1-second exact interpolation + glowing scrubber thumb)
    let py = pad + art + sf(16.0);
    if dur_s > 0 {
        let lw = sf(40.0);
        let a = wg_fmt_dur(pos_s);
        let z = wg_fmt_dur(dur_s);
        text(&a, TF_XS.borrow().as_ref(), pad, py - sf(8.0), pad + lw, py + sf(8.0), if status == 4 { pal.text } else { pal.sub }, 0.92);
        text(&z, TF_XS.borrow().as_ref(), w - pad - lw, py - sf(8.0), w - pad, py + sf(8.0), pal.sub, 1.0);
        let bl = pad + lw + sf(4.0);
        let br = w - pad - lw - sf(4.0);
        let frac = (pos_s as f32 / dur_s as f32).clamp(0.0, 1.0);
        fill_rr(bl, py - sf(2.2), br, py + sf(2.2), sf(2.2), pal.track, 1.0);
        let fx = bl + (br - bl) * frac;
        if frac > 0.004 {
            fill_rr(bl, py - sf(2.2), fx, py + sf(2.2), sf(2.2), acc, 1.0);
        }
        // Crisp scrubber knob at current playback position
        disc(fx, py, sf(5.2), D2D1_COLOR_F { a: 0.24, ..acc });
        disc(fx, py, sf(3.4), acc_ink);
        // 10 clickable seek segments along the timeline bar
        let segs = 10usize;
        let sw = (br - bl) / segs as f32;
        for i in 0..segs {
            let sl = bl + i as f32 * sw;
            let f = ((i as f32 + 0.5) / segs as f32).clamp(0.0, 1.0);
            hits.push(ActionHit {
                rect: rf(sl, py - sf(9.0), sl + sw, py + sf(9.0)),
                action_id: format!("cmd:media_seek:{f:.3}"),
            });
        }
    }

    // Transport controls: Prev, Play/Pause (with soft accent halo), Next
    let cy = h - pad - sf(18.0);
    let cx = w * 0.5;
    let acts = ["cmd:media_prev", "cmd:media_toggle", "cmd:media_next"];
    let gls = [0xE892u16, if status == 4 { 0xE769 } else { 0xE768 }, 0xE893];
    for i in 0..3usize {
        let bx = cx + (i as f32 - 1.0) * sf(50.0);
        let rad = if i == 1 { sf(17.5) } else { sf(14.5) };
        if i == 1 {
            disc(bx, cy, rad + sf(3.5), D2D1_COLOR_F { a: 0.20, ..acc });
        }
        let fill = if i == 1 { acc } else { pal.chip_hover };
        let fg = if i == 1 { rgba(255, 255, 255, 1.0) } else { pal.text };
        fill_rr(bx - rad, cy - rad, bx + rad, cy + rad, rad, fill, 0.96);
        glyph(gls[i], TF_GLYPH.borrow().as_ref(), bx, cy, sf(10.0), fg, 1.0);
        hits.push(ActionHit {
            rect: rf(bx - rad, cy - rad, bx + rad, cy + rad),
            action_id: acts[i].to_string(),
        });
    }

    WG.hits.borrow_mut()[slot] = hits;
}

/// Quick Search bar widget on the desktop (launches AetherRS Search on click).
pub(super) fn x_search(c: &mut Cx) {
    let wd = c.wd();
    let hd = c.h / sf(1.0);
    let acc = c.accent();
    let cy = hd * 0.5;
    disc(sf(28.0), sf(cy), sf(14.0), fade(acc, 0.18));
    glyph(0xE721, TF_GLYPH_SM.borrow().as_ref(), sf(28.0), sf(cy), sf(9.0), acc, 1.0);
    c.t("Search apps, files, settings...", 13.0, REG, Al::L, [50.0, 0.0, wd - 16.0, hd], c.pal.sub);
    c.bg = Some("app:search".into());
}

pub(super) fn x_launch(c: &mut Cx) {
    const A: [(&str, u16, u32, &str); 6] = [
        ("Files", 0xE8B7, BLUE, "app:files"),
        ("Search", 0xE721, TEAL, "app:search"),
        ("Tasks", 0xE9D9, GREEN, "app:taskmgr"),
        ("Settings", 0xE713, 0x8E8E93, "app:settings"),
        ("Snip", 0xE7C5, VIOLET, "app:snip"),
        ("Terminal", 0xE756, 0x48484A, "app:terminal"),
    ];
    let cw = (c.wd() - 20.0) / 3.0;
    for (i, (name, g, tint, act)) in A.iter().enumerate() {
        let cx = 10.0 + cw * ((i % 3) as f32 + 0.5);
        let y = 14.0 + (i / 3) as f32 * 66.0;
        fill_rr(sf(cx - 18.0), sf(y), sf(cx + 18.0), sf(y + 36.0), sf(10.0), col(*tint), 1.0);
        glyph(*g, TF_GLYPH.borrow().as_ref(), sf(cx), sf(y + 18.0), sf(11.0), col(0xFFFFFF), 1.0);
        c.t(name, 10.5, REG, Al::C, [cx - cw / 2.0, y + 38.0, cx + cw / 2.0, y + 54.0], c.pal.text);
        c.hit(rf(sf(cx - cw / 2.0), sf(y - 4.0), sf(cx + cw / 2.0), sf(y + 58.0)), *act);
    }
}

pub(super) fn x_mini(c: &mut Cx) {
    let (title, artist, playing) = {
        let m = MEDIA.borrow();
        let s = |b: &[u16]| from_wide(&b[..b.iter().position(|&x| x == 0).unwrap_or(b.len())]);
        (s(&m.title), s(&m.artist), m.status == 4)
    };
    let has = !title.is_empty();
    let art = if has { icon_bitmap(&mut MEDIA.borrow_mut().art) } else { None };
    match art {
        Some(b) => {
            cover_card(c, &b);
            c.flood(rgba(0, 0, 0, 0.10), rgba(0, 0, 0, 0.78));
        }
        None => c.flood(col(0xFC5C7D), col(0x6A5AE0)),
    }
    let r = c.wd() - 46.0;
    let ink = if c.clear { c.pal.text } else { col(0xFFFFFF) };
    if !has {
        glyph(0xE8D6, TF_GLYPH_LG.borrow().as_ref(), sf(36.0), sf(38.0), sf(26.0), ink, 1.0);
    }
    c.t(if has { &title } else { "Not playing" }, 12.5, SEMI, Al::L, [14.0, 104.0, r, 121.0], ink);
    c.t(if has { &artist } else { "Open Media Player" }, 11.0, REG, Al::L, [14.0, 120.0, r, 136.0], fade(ink, 0.8));
    if has {
        let (x, y) = (c.w - sf(27.0), c.h - sf(29.0));
        disc(x, y, sf(15.0), rgba(255, 255, 255, 0.92));
        glyph(if playing { 0xE769 } else { 0xE768 }, TF_GLYPH_SM.borrow().as_ref(), x, y, sf(9.0), col(0x1C1C1E), 1.0);
        c.hit(rf(x - sf(18.0), y - sf(18.0), c.w, c.h), "cmd:media_toggle");
    }
    c.bg = Some("app:media".into());
}

pub(super) fn x_sound(c: &mut Cx) {
    let v = VOL.get();
    let mute = MUTE.get() || v < 0;
    let r = c.wd() - 14.0;
    let k = if mute { col(0x8E8E93) } else { c.accent() };
    c.t("Sound", 12.0, SEMI, Al::L, [15.0, 12.0, r, 29.0], k);
    let shown = if v < 0 { "No device".to_string() } else if MUTE.get() { "Muted".into() } else { format!("{v}%") };
    c.t(&shown, if v < 0 { 19.0 } else { 30.0 }, SEMI, Al::L, [14.0, 30.0, r, 68.0], c.pal.text);
    let (l, rr, t) = (sf(15.0), c.w - sf(15.0), sf(78.0));
    fill_rr(l, t, rr, t + sf(6.0), sf(3.0), fade(c.pal.text, 0.12), 1.0);
    if v > 0 {
        fill_rr(l, t, l + ((rr - l) * v as f32 / 100.0).max(sf(6.0)), t + sf(6.0), sf(3.0), k, 1.0);
    }
    let gl = [(0xE738u16, "wx:vol:down"), (if mute { 0xE74F } else { 0xE767 }, "wx:mute"), (0xE710, "wx:vol:up")];
    for (i, (g, act)) in gl.into_iter().enumerate() {
        let x = c.w / 2.0 + (i as f32 - 1.0) * sf(40.0);
        let y = sf(118.0);
        disc(x, y, sf(15.0), fade(c.pal.text, 0.10));
        glyph(g, TF_GLYPH.borrow().as_ref(), x, y, sf(10.0), c.pal.text, 1.0);
        c.hit(rf(x - sf(19.0), y - sf(18.0), x + sf(19.0), y + sf(20.0)), act);
    }
    c.bg = Some("app:volmixer".into());
}

fn dark_now() -> bool {
    crate::reg::get_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(0)
}

/// Something that is on or off.
pub(super) struct Switch {
    pub(super) name: &'static str,
    pub(super) sign: u16,
    pub(super) on: bool,
    /// The name of the network, or "On" and "Off".
    pub(super) state: String,
    tint: u32,
    pub(super) act: &'static str,
}

fn switch(name: &'static str, sign: u16, on: bool, state: String, tint: u32, act: &'static str) -> Switch {
    let state = if on && !state.is_empty() { state } else { (if on { "On" } else { "Off" }).to_string() };
    Switch { name, sign, on, state, tint, act }
}

/// How much the PC may use, as Windows calls it.
fn power_mode() -> &'static str {
    let name = if crate::battery::CHARGING.get() { "ActiveOverlayAcPowerScheme" } else { "ActiveOverlayDcPowerScheme" };
    let mode = crate::reg::get_string_lm(r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes", name).unwrap_or_default();
    match mode.get(..8) {
        Some("961cc777") => "Efficient",
        Some("ded574b5") => "Fast",
        _ => "Balanced",
    }
}

/// What makes the desktop quieter.
pub(super) fn calm_switches(c: &Cx) -> [Switch; 4] {
    let night = c.preview || crate::nightlight::is_on();
    [
        switch("Night light", 0xE708, night, String::new(), ORANGE, "wx:tog:night"),
        Switch { name: "Power", sign: 0xE945, on: false, state: power_mode().into(), tint: BLUE, act: "open:ms-settings:powersleep" },
        switch("Do Not Disturb", 0xE7ED, !c.preview && crate::hooks::dnd_is_on(), String::new(), VIOLET, "wx:tog:dnd"),
        switch("Focus", 0xE823, !c.preview && crate::hooks::focus_view().0 == 1, String::new(), TEAL, "wx:pm"),
    ]
}

fn switches(c: &Cx) -> [Switch; 4] {
    let wifi = c.preview || RAD_WIFI.get() == 1 || (RAD_WIFI.get() < 0 && matches!(NET.get(), NET_WIFI | NET_BOTH));
    let ssid = if c.preview { String::new() } else { SSID.borrow().clone() };
    // The first look at the radios; the answer repaints the widget. Not again for a minute when there is none.
    static ASKED: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
    let now = tick_now();
    if !c.preview && crate::hooks::rad_bt_get() < 0 && now >= ASKED.get() {
        ASKED.set(now + 60_000);
        crate::hooks::rad_start(0, false);
    }
    [
        switch("Wi-Fi", 0xE701, wifi, ssid, BLUE, "wx:tog:wifi"),
        switch("Bluetooth", 0xE702, c.preview || crate::hooks::rad_bt_get() == 1, String::new(), BLUE, "wx:tog:bt"),
        switch("Night light", 0xE708, !c.preview && crate::nightlight::is_on(), String::new(), ORANGE, "wx:tog:night"),
        switch("Dark mode", 0xE793, dark_now(), String::new(), VIOLET, "wx:tog:dark"),
    ]
}

pub(super) fn x_toggles(c: &mut Cx) {
    let (tw, th) = ((c.wd() - 36.0) / 2.0, 57.0);
    for (i, Switch { name, sign, on, state, tint, act }) in switches(c).into_iter().enumerate() {
        let (l, t) = (13.0 + (i % 2) as f32 * (tw + 10.0), 13.0 + (i / 2) as f32 * (th + 10.0));
        let r = rf(sf(l), sf(t), sf(l + tw), sf(t + th));
        fill_rr(r.left, r.top, r.right, r.bottom, sf(14.0), fade(c.pal.text, 0.08), 1.0);
        let (x, y) = (sf(l + 26.0), sf(t + th / 2.0));
        disc(x, y, sf(16.0), if on { c.tint(tint) } else { fade(c.pal.text, 0.14) });
        glyph(sign, TF_GLYPH.borrow().as_ref(), x, y, sf(11.0), if on { col(0xFFFFFF) } else { c.pal.text }, 1.0);
        c.t(name, 12.0, SEMI, Al::L, [l + 50.0, t + 11.0, l + tw - 6.0, t + 29.0], c.pal.text);
        c.t(&state, 10.5, REG, Al::L, [l + 50.0, t + 28.0, l + tw - 6.0, t + 44.0], c.pal.sub);
        c.hit(r, act);
    }
}

pub(super) fn x_notifs(c: &mut Cx) {
    let max_rows = (((c.h / sf(1.0)) - 38.0) / 38.0).floor().max(1.0) as usize;
    let list: Vec<(String, String, String, usize)> = if c.preview {
        [
            ("WhatsApp", "3 messages · See you at 5!", "14:22", 3),
            ("Mail", "Design review moved to 14:00", "13:10", 1),
            ("Calendar", "Dentist appointment", "Tue, 29 Dec", 1),
        ]
        .map(|(a, b, w, cnt)| (a.to_string(), b.to_string(), w.to_string(), cnt))
        .to_vec()
    } else {
        // Group notifications by app on the desktop widget too, showing count + smart date (`Tue, 29 Dec`).
        let mut grps: Vec<(String, String, String, usize)> = Vec::new();
        for n in crate::notifications::recent_notifications().iter() {
            let key = crate::notifications::notif_group_key(n);
            if let Some(g) = grps.iter_mut().find(|g| g.0.eq_ignore_ascii_case(&key)) {
                g.3 += 1;
            } else {
                let preview = if !n.title.is_empty() { n.title.clone() } else { n.body.clone() };
                let when = crate::notifications::format_notif_when(&n.time, n.tick_ms);
                grps.push((key, preview, when, 1));
            }
        }
        grps.into_iter().take(max_rows).collect()
    };
    let r = c.wd() - 14.0;
    let acc = c.accent();
    c.t("Notifications", 12.0, SEMI, Al::L, [16.0, 10.0, r - 40.0, 27.0], c.pal.text);
    if !list.is_empty() {
        let total: usize = list.iter().map(|g| g.3).sum();
        c.t(&total.to_string(), 10.5, BOLD, Al::R, [r - 40.0, 10.0, r, 27.0], acc);
    }
    if list.is_empty() {
        c.t("You're all caught up", 12.0, REG, Al::L, [16.0, 62.0, r, 82.0], c.pal.sub);
    }
    for (i, (app, title, when, cnt)) in list.iter().enumerate() {
        let y = 33.0 + i as f32 * 38.0;
        fill_rr(sf(12.0), sf(y), c.w - sf(12.0), sf(y + 34.0), sf(9.0), fade(c.pal.text, 0.065), 1.0);
        fill_rr(sf(15.0), sf(y + 6.0), sf(17.5), sf(y + 28.0), sf(1.2), acc, 0.85);
        let head = if *cnt > 1 { format!("{app} ({cnt})") } else { app.clone() };
        c.t(&head, 10.0, SEMI, Al::L, [22.0, y + 2.0, r - 64.0, y + 16.0], acc);
        c.t(when, 9.5, REG, Al::R, [r - 66.0, y + 2.0, r - 6.0, y + 16.0], c.pal.sub);
        c.t(title, 11.5, SEMI, Al::L, [22.0, y + 15.0, r - 6.0, y + 32.0], c.pal.text);
    }
    c.bg = Some("wx:notifs".into());
}
