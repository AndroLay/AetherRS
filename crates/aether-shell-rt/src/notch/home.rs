//! The cards of the Home page.

use crate::battery::{BAT, CHARGING, HAS_BAT};
use crate::clock::{DATE, TIME};
use crate::drawing::{
    TF_BIG, TF_BS, TF_GLYPH, TF_GLYPH_SM, TF_HUGE, TF_S, TF_SS, TF_TZ, TF_XS, fill_rr, glyph, rgba, text, wf_text_c,
};
use crate::media::{MEDIA, draw_art, media_has_art, media_source_name};
use crate::network::{NET, NET_NONE, NET_WIFI};
use crate::prelude::*;
use crate::sys_metrics::{CPU, GPU, RAM};
use crate::theme::{LIGHT, PALETTE};
use crate::win::sf;
use super::focus::{nt_focus_ring, pm, pm_left_of, pm_state};
use super::hud::nt_vol_row;
use super::ids::{NI_ACT_BTN, NI_ACT_DISMISS, NI_ACT_OPEN, NI_FSKIP, NI_MEDIA, NI_PMSTOP, NI_PMTOG, NI_SEEK, NI_SYS};
use super::parts::{
    nt_bar, nt_button, nt_card, nt_fit, nt_hit, nt_hover, nt_knob, nt_load_color, nt_round_btn, nt_sign, nt_text_r,
    nt_wstr,
};
use super::song::{nt_has_media, nt_lyric_line, nt_media_meta, nt_mmss, nt_timeline, nt_tint, nt_tone, nt_transport};
use super::state::{NOTCH, nt_local_time};

// Media card: cover, title, timeline and buttons in the cover's colour. Without media: a clock with the date.
pub(super) fn nt_home_media(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(14.0);
    let media = nt_has_media();
    let tone = nt_tone();
    if media {
        nt_tint(l, t, r, b, sf(16.0), tone, if LIGHT.get() { 0.26 } else { 0.34 }, 0.03);
    }
    nt_vol_row(l + pad - sf(5.0), r - pad, b - sf(24.0)); // volume is always there, also without media
    let b = b - sf(40.0); // rest of the card for the content
    if !media {
        if !nt_home_activity(l, t, r, b) {
            nt_home_silent(l, t, r, b);
        }
        return;
    }
    let art = sf(64.0);
    nt_hit(l + pad, t + pad, r - pad, t + pad + art, NI_MEDIA); // cover and title: open the source app
    let tx = if media_has_art() {
        draw_art(l + pad, t + pad, art);
        l + pad + art + sf(12.0)
    } else {
        l + pad
    };
    let max_tw = (r - pad - tx).max(sf(40.0));
    let raw_title = nt_wstr(&MEDIA.borrow().title);
    let artist = nt_wstr(&MEDIA.borrow().artist);
    let src = media_source_name(64);
    let playing = MEDIA.borrow().status == 4;
    let line = |s: &str, f: Option<&IDWriteTextFormat>, y: f32, h: f32, c: D2D1_COLOR_F| {
        text(&nt_fit(s, f, max_tw), f, tx, t + pad + y, r - pad, t + pad + y + h, c, 1.0);
    };
    let title = if raw_title.is_empty() { nt_media_meta() } else { raw_title };
    line(if src.is_empty() { if playing { "Playing" } else { "Paused" } } else { &src }, TF_XS.borrow().as_ref(), sf(3.0), sf(16.0), p.sub);
    line(&title, TF_TZ.borrow().as_ref(), sf(20.0), sf(22.0), p.text);
    line(&artist, TF_S.borrow().as_ref(), sf(42.0), sf(18.0), p.sub);

    // one synced lyric line, always inside the card
    let mut y = t + pad + art + sf(14.0);
    if let Some(lyr) = nt_lyric_line() {
        let y1 = y + sf(20.0);
        let fit = nt_fit(lyr.trim(), TF_SS.borrow().as_ref(), r - l - 2.0 * pad);
        text(&fit, TF_SS.borrow().as_ref(), l + pad, y - sf(4.0), r - pad, y1 - sf(4.0), tone, 1.0);
        y = y1 + sf(4.0);
    }

    // timeline across the whole card; the times sit under its ends, beside the buttons
    let (mut pos, mut dur) = (0i32, 0i32);
    let cy = (y + b) * 0.5 + sf(4.0);
    if nt_timeline(&mut pos, &mut dur) && dur > 0 {
        let scrub = NOTCH.song.scrub.get();
        let dragging = NOTCH.down.get() == NI_SEEK && scrub >= 0.0;
        let frac = if dragging { scrub.clamp(0.0, 1.0) } else { (pos as f32 / dur as f32).clamp(0.0, 1.0) };
        let show_pos = if dragging { (frac * dur as f32).round() as i32 } else { pos };
        let (bl, br) = (l + pad, r - pad);
        let hot = dragging || NOTCH.hover.get() == NI_SEEK;
        nt_bar(bl, y, br, if hot { sf(5.0) } else { sf(4.0) }, frac, tone);
        if hot {
            nt_knob((bl + frac * (br - bl)).round(), y, hot, dragging, tone);
        }
        NOTCH.song.bar.set((bl, br, y));
        nt_hit(bl - sf(6.0), y - sf(10.0), br + sf(6.0), y + sf(10.0), NI_SEEK);
        let fx = TF_XS.borrow();
        let ty = y + sf(8.0);
        text(&nt_mmss(show_pos), fx.as_ref(), bl, ty, bl + sf(60.0), ty + sf(16.0), if dragging { p.text } else { p.sub }, 1.0);
        nt_text_r(&nt_mmss(dur), fx.as_ref(), br, ty, ty + sf(16.0), p.sub);
    }
    nt_transport((l + r) * 0.5, cy + sf(6.0), sf(19.0), sf(15.0), sf(46.0), tone);
}

/// Greeting for the clock card.
pub fn greeting(hour: u16) -> &'static str {
    match hour {
        5..=10 => "Good morning",
        11..=16 => "Good afternoon",
        _ => "Good evening",
    }
}

// The greeting: the time, the date and the next calendar event. It is always there and has nothing to do with music.
pub(super) fn nt_home_clock(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    nt_tint(l, t, r, b, sf(16.0), p.accent, if LIGHT.get() { 0.16 } else { 0.26 }, 0.02);
    let pad = sf(16.0);
    let x = l + pad;
    let maxw = r - pad - x;
    text(greeting(nt_local_time().wHour), TF_SS.borrow().as_ref(), x, t + sf(16.0), r - pad, t + sf(34.0), p.accent_ink, 1.0);
    let time = nt_fit(&TIME.borrow(), TF_HUGE.borrow().as_ref(), maxw);
    text(&time, TF_HUGE.borrow().as_ref(), x, t + sf(34.0), r - pad + sf(6.0), t + sf(84.0), p.text, 1.0);
    let date = nt_fit(&DATE.borrow(), TF_S.borrow().as_ref(), maxw);
    text(&date, TF_S.borrow().as_ref(), x, t + sf(84.0), r - pad, t + sf(104.0), p.sub, 1.0);
    let y = b - sf(36.0);
    let (icon, line) = match crate::calendar_sync::next_imminent() {
        Some((ev, delta)) => (0xE787, format!("{} \u{00B7} {}", aether_ical::format_countdown(delta), ev.title)),
        None => (0xE787, crate::lang::tr("No events soon").into_owned()),
    };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), x + sf(7.0), y + sf(10.0), sf(8.0), p.sub, 1.0);
    let line = nt_fit(&line, TF_S.borrow().as_ref(), maxw - sf(22.0));
    text(&line, TF_S.borrow().as_ref(), x + sf(22.0), y, r - pad, y + sf(20.0), p.sub, 1.0);
}

// Activity sent by another app (Aether Island IPC). false = there is none.
pub(super) fn nt_home_activity(l: f32, t: f32, r: f32, b: f32) -> bool {
    let p = *PALETTE.borrow();
    let pad = sf(14.0);
    let Some(act) = crate::island_host::primary_activity() else { return false };
    let accent = act
        .accent_rgb
        .map(|(cr, cg, cb)| rgba(cr as i32, cg as i32, cb as i32, 1.0))
        .unwrap_or(p.accent);
    // Header: app badge + dismiss button
    let app_lbl = nt_fit(&act.app, TF_XS.borrow().as_ref(), (r - l - 2.0 * pad - sf(32.0)).max(sf(40.0)));
    text(&app_lbl, TF_XS.borrow().as_ref(), l + pad, t + pad, r - pad - sf(26.0), t + pad + sf(16.0), accent, 1.0);
    let dx = r - pad - sf(10.0);
    let dy = t + pad + sf(8.0);
    nt_round_btn(dx, dy, sf(10.0), NI_ACT_DISMISS, None);
    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), dx, dy, sf(7.0), p.sub, 1.0);

    // Clickable body for validated deep_link
    let title_y = t + pad + sf(20.0);
    if act.deep_link.is_some() {
        nt_hit(l + pad, title_y, r - pad, title_y + sf(42.0), NI_ACT_OPEN);
    }
    let title_show = nt_fit(&act.title, TF_SS.borrow().as_ref(), (r - l - 2.0 * pad).max(sf(40.0)));
    text(crate::lang::keep(&title_show), TF_SS.borrow().as_ref(), l + pad, title_y, r - pad, title_y + sf(22.0), p.text, 1.0);
    let sub_line = if !act.subtitle.is_empty() {
        act.subtitle.clone()
    } else if let Some(bd) = &act.badge {
        bd.clone()
    } else {
        String::new()
    };
    if !sub_line.is_empty() {
        let sub_show = nt_fit(&sub_line, TF_XS.borrow().as_ref(), (r - l - 2.0 * pad).max(sf(40.0)));
        text(&sub_show, TF_XS.borrow().as_ref(), l + pad, title_y + sf(22.0), r - pad, title_y + sf(38.0), p.sub, 1.0);
    }
    // Optional progress bar
    if let Some(pr) = act.progress {
        let py = title_y + sf(50.0);
        let pct = format!("{}%", (pr.clamp(0.0, 1.0) * 100.0).round() as i32);
        nt_text_r(&pct, TF_XS.borrow().as_ref(), r - pad, py - sf(8.0), py + sf(8.0), p.sub);
        nt_bar(l + pad, py, r - pad - sf(36.0), sf(4.0), pr.clamp(0.0, 1.0), accent);
    }
    // IPC v2 interactive action buttons (up to 3)
    if !act.actions.is_empty() {
        let n = act.actions.len().min(3);
        let gap = sf(6.0);
        let bw = ((r - l - 2.0 * pad - gap * (n as f32 - 1.0)) / n as f32).max(sf(44.0));
        let by0 = b - pad - sf(26.0);
        let by1 = b - pad;
        for (i, a) in act.actions.iter().take(n).enumerate() {
            let bx0 = l + pad + i as f32 * (bw + gap);
            let bx1 = bx0 + bw;
            let bid = NI_ACT_BTN + i as i32;
            let fill = if i == 0 { p.chip_hover } else { p.chip };
            fill_rr(bx0, by0, bx1, by1, sf(8.0), fill, 1.0);
            nt_hover(bx0, by0, bx1, by1, sf(8.0), bid);
            let lbl = nt_fit(&a.label, TF_XS.borrow().as_ref(), (bw - sf(10.0)).max(sf(20.0)));
            wf_text_c(&lbl, TF_XS.borrow().as_ref(), (bx0 + bx1) * 0.5, by0, by1, &p.text);
        }
    }
    true
}

// Focus card: ring with the remaining time, two common lengths, and Start/Pause.
pub(super) fn nt_home_timer(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let cx = (l + r) * 0.5;
    let f = pm();
    let st = pm_state(&f);
    text(f.phase.label(), TF_BS.borrow().as_ref(), l + pad + sf(2.0), t + sf(10.0), r - pad, t + sf(30.0), p.text, 1.0);
    let mode = if st == 2 { crate::lang::tr("Paused").into_owned() } else { format!("{}/{}", f.round, f.rounds) };
    let edit_rm = if NOTCH.edit.on.get() { sf(24.0) } else { 0.0 };
    nt_text_r(&mode, TF_XS.borrow().as_ref(), r - pad - sf(2.0) - edit_rm, t + sf(10.0), t + sf(30.0), p.accent_ink);
    let c1 = b - pad;
    let c0 = c1 - sf(28.0);
    let rad = sf(50.0).min((c0 - t - sf(48.0)) * 0.5);
    let cy = (t + sf(32.0) + c0) * 0.5;
    nt_focus_ring(&f, cx, cy, rad, sf(7.0));
    wf_text_c(&nt_mmss(pm_left_of(&f)), TF_BIG.borrow().as_ref(), cx, cy - sf(14.0), cy + sf(14.0), &p.text);
    let go = ["Start", "Pause", "Resume"][st as usize];
    // skip | stop | start: the last one is the main action and takes the width that is left
    let (cw, gap) = (sf(34.0), sf(6.0));
    let mut x = l + pad;
    nt_sign(x, c0, x + cw, c1, 0xE893, NI_FSKIP);
    x += cw + gap;
    if st != 0 {
        nt_sign(x, c0, x + cw, c1, 0xE71A, NI_PMSTOP);
        x += cw + gap;
    }
    nt_button(x, c0, r - pad, c1, go, NI_PMTOG, true);
}

// System card: processor, memory, graphics, and the battery when there is one. A click opens Task Manager.
pub(super) fn nt_home_sys(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    nt_hover(l, t, r, b, sf(16.0), NI_SYS);
    let pad = sf(14.0);
    text("System", TF_BS.borrow().as_ref(), l + pad, t + sf(10.0), l + pad + sf(68.0), t + sf(30.0), p.text, 1.0);
    let net = if NET.get() == NET_WIFI {
        "Wi-Fi"
    } else if NET.get() == NET_NONE {
        "Offline"
    } else {
        "Ethernet"
    };
    // the network label shares the header row with the title: shorten it instead of overlapping
    let edit_rm = if NOTCH.edit.on.get() { sf(24.0) } else { 0.0 };
    let net_max = (sys_net_label_max(l, r, pad, sf(68.0), sf(6.0)) - edit_rm).max(sf(24.0));
    let net = nt_fit(net, TF_XS.borrow().as_ref(), net_max);
    nt_text_r(&net, TF_XS.borrow().as_ref(), r - pad - edit_rm, t + sf(10.0), t + sf(30.0), p.sub);

    let bat = HAS_BAT.get() && BAT.get() >= 0;
    let mut rows = vec![("CPU", CPU.get()), ("Memory", RAM.get()), ("GPU", GPU.get())];
    if bat {
        rows.push((if CHARGING.get() { "Charging" } else { "Battery" }, BAT.get() as f32));
    }
    let y0 = t + sf(38.0);
    let step = (b - sf(8.0) - y0) / rows.len() as f32;
    for (i, (name, v)) in rows.iter().enumerate() {
        let y = y0 + i as f32 * step + (step - sf(26.0)) * 0.5;
        let warm = crate::hooks::widget_temp();
        let name = if i == 0 && warm >= 0.0 { format!("{}  {:.0} \u{b0}C", crate::lang::tr(name), warm) } else { (*name).to_string() };
        text(&name, TF_XS.borrow().as_ref(), l + pad, y, r - pad - sf(36.0), y + sf(16.0), p.sub, 1.0);
        let val = if *v >= 0.0 { format!("{}%", (v + 0.5) as i32) } else { "\u{2014}".to_string() };
        nt_text_r(&val, TF_SS.borrow().as_ref(), r - pad, y, y + sf(16.0), p.text);
        let c = if i < 3 {
            nt_load_color(*v)
        } else if CHARGING.get() {
            rgba(52, 199, 89, 1.0)
        } else if *v <= 15.0 {
            rgba(232, 72, 85, 1.0)
        } else {
            p.accent
        };
        nt_bar(l + pad, y + sf(22.0), r - pad, sf(5.0), v / 100.0, c);
    }
}

/// Max width for the network label on the System card header, right of the "System" title.
pub fn sys_net_label_max(l: f32, r: f32, pad: f32, title_w: f32, gap: f32) -> f32 {
    (r - l - 2.0 * pad - title_w - gap).max(0.0)
}

/// Nothing is playing: the place of the music says so, and nothing else.
fn nt_home_silent(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    let (cx, cy) = ((l + r) * 0.5, (t + b) * 0.5 + sf(4.0));
    fill_rr(cx - sf(26.0), cy - sf(48.0), cx + sf(26.0), cy + sf(4.0), sf(26.0), p.chip, 1.0);
    glyph(0xE8D6, TF_GLYPH.borrow().as_ref(), cx, cy - sf(22.0), sf(16.0), p.sub, 1.0);
    wf_text_c(&crate::lang::tr("Nothing playing"), TF_SS.borrow().as_ref(), cx, cy + sf(12.0), cy + sf(30.0), &p.text);
    wf_text_c(&crate::lang::tr("Music and videos show up here"), TF_XS.borrow().as_ref(), cx, cy + sf(30.0), cy + sf(46.0), &p.sub);
}
