// ---------------------------------------------------------------- drawing: open cards

// Media card: cover, title, timeline and buttons in the cover's colour. Without media: a clock with the date.
fn nt_home_media(l: f32, t: f32, r: f32, b: f32) {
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
        let scrub = NT_SCRUB_FRAC.get();
        let dragging = NT_DOWN.get() == NI_SEEK && scrub >= 0.0;
        let frac = if dragging { scrub.clamp(0.0, 1.0) } else { (pos as f32 / dur as f32).clamp(0.0, 1.0) };
        let show_pos = if dragging { (frac * dur as f32).round() as i32 } else { pos };
        let (bl, br) = (l + pad, r - pad);
        let hot = dragging || NT_HOV.get() == NI_SEEK;
        nt_bar(bl, y, br, if hot { sf(5.0) } else { sf(4.0) }, frac, tone);
        if hot {
            nt_knob((bl + frac * (br - bl)).round(), y, hot, dragging, tone);
        }
        NT_TL_BAR.set((bl, br, y));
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
fn nt_home_clock(l: f32, t: f32, r: f32, b: f32) {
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
    let (icon, line) = match super::calendar_sync::next_imminent() {
        Some((ev, delta)) => (0xE787, format!("{} \u{00B7} {}", aether_ical::format_countdown(delta), ev.title)),
        None => (0xE787, crate::lang::tr("No events soon").into_owned()),
    };
    glyph(icon, TF_GLYPH_SM.borrow().as_ref(), x + sf(7.0), y + sf(10.0), sf(8.0), p.sub, 1.0);
    let line = nt_fit(&line, TF_S.borrow().as_ref(), maxw - sf(22.0));
    text(&line, TF_S.borrow().as_ref(), x + sf(22.0), y, r - pad, y + sf(20.0), p.sub, 1.0);
}

// Activity sent by another app (Aether Island IPC). false = there is none.
fn nt_home_activity(l: f32, t: f32, r: f32, b: f32) -> bool {
    let p = *PALETTE.borrow();
    let pad = sf(14.0);
    let Some(act) = super::island_host::primary_activity() else { return false };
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
fn nt_home_timer(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let cx = (l + r) * 0.5;
    let f = pm();
    let st = pm_state(&f);
    text(f.phase.label(), TF_BS.borrow().as_ref(), l + pad + sf(2.0), t + sf(10.0), r - pad, t + sf(30.0), p.text, 1.0);
    let mode = if st == 2 { crate::lang::tr("Paused").into_owned() } else { format!("{}/{}", f.round, f.rounds) };
    let edit_rm = if NT_EDIT.get() { sf(24.0) } else { 0.0 };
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

/// The time left of a part as a ring; rests are green. A click starts or pauses.
fn nt_focus_ring(f: &crate::focus::Focus, cx: f32, cy: f32, rad: f32, sw: f32) {
    let p = *PALETTE.borrow();
    let st = pm_state(f);
    let frac = if st == 0 { 0.0 } else { pm_left_of(f) as f32 * 1000.0 / f.total_ms().max(1) as f32 };
    let tone = if f.phase == crate::focus::Phase::Work { p.accent } else { rgba(46, 196, 128, 1.0) };
    nt_ring(cx, cy, rad, sw, frac, if st == 2 { p.sub } else { tone });
    nt_hit(cx - rad, cy - rad, cx + rad, cy + rad, NI_RING);
}

/// A small button with a sign instead of words.
fn nt_sign(l: f32, t: f32, r: f32, b: f32, g: u16, id: i32) {
    let p = *PALETTE.borrow();
    let rad = (b - t) * 0.5;
    fill_rr(l, t, r, b, rad, p.chip_hover, 1.0);
    nt_hover(l, t, r, b, rad, id);
    glyph(g, TF_GLYPH_SM.borrow().as_ref(), (l + r) * 0.5, (t + b) * 0.5, sf(8.0), p.text, 1.0);
}

// System card: processor, memory, graphics, and the battery when there is one. A click opens Task Manager.
fn nt_home_sys(l: f32, t: f32, r: f32, b: f32) {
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
    let edit_rm = if NT_EDIT.get() { sf(24.0) } else { 0.0 };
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
        let warm = super::hooks::widget_temp();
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

// Timer tab: large ring on the left; length, start and stop on the right.
fn nt_timer_tab(l: f32, t: f32, r: f32, b: f32) {
    use crate::focus::show_length;
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(18.0);
    let rad = sf(84.0).min((b - t) * 0.5 - sf(24.0));
    let cx = l + sf(126.0);
    let cy = (t + b) * 0.5;
    let f = pm();
    let (st, left) = (pm_state(&f), pm_left_of(&f));
    nt_focus_ring(&f, cx, cy, rad, sf(9.0));
    wf_text_c(&nt_mmss(left), TF_HUGE.borrow().as_ref(), cx, cy - sf(32.0), cy + sf(16.0), &p.text);
    wf_text_c(if st == 2 { "Paused" } else { f.phase.label() }, TF_S.borrow().as_ref(), cx, cy + sf(18.0), cy + sf(36.0), &p.sub);
    let x0 = l + sf(252.0);
    let x1 = r - pad;
    let top = (t + b) * 0.5 - sf(114.0);
    text("Focus session", TF_MED.borrow().as_ref(), x0, top, x1, top + sf(24.0), p.text, 1.0);
    let info = if st == 1 {
        let now = nt_local_time();
        let end = (now.wHour as i32 * 60 + now.wMinute as i32 + (left + now.wSecond as i32) / 60) % (24 * 60);
        format!("Round {} of {} until {:02}:{:02}", f.round, f.rounds, end / 60, end % 60)
    } else {
        format!("Round {} of {}", f.round, f.rounds)
    };
    text(&info, TF_S.borrow().as_ref(), x0, top + sf(24.0), x1, top + sf(42.0), p.sub, 1.0);
    // The lengths: less, the value (click to type it), more.
    let (h, gap) = (sf(28.0), sf(6.0));
    let mut y = top + sf(50.0);
    let rows = [("Focus", show_length(f.work)), ("Rest", show_length(f.rest)), ("Long rest", show_length(f.long)), ("Rounds", f.rounds.to_string())];
    for (i, (label, value)) in rows.iter().enumerate() {
        let i = i as i32;
        let typed = i < 3 && NT_F_EDIT.get() == i;
        let (m0, m1) = (x1 - sf(34.0) - gap - sf(76.0), x1 - sf(34.0) - gap);
        text(label, TF_S.borrow().as_ref(), x0, y, m0 - sf(34.0) - gap - sf(4.0), y + h, p.text, 1.0);
        nt_chip(m0 - gap - sf(34.0), y, m0 - gap, y + h, "\u{2212}", NI_FDOWN + i, false);
        if typed {
            nt_chip(m0, y, m1, y + h, &format!("{}|", NT_F_BUF.borrow()), NI_FVAL + i, true);
        } else if i < 3 {
            nt_chip(m0, y, m1, y + h, value, NI_FVAL + i, false);
        } else {
            wf_text_c(value, TF_XS.borrow().as_ref(), (m0 + m1) * 0.5, y, y + h, &p.text);
        }
        nt_chip(x1 - sf(34.0), y, x1, y + h, "+", NI_FUP + i, false);
        y += h + gap;
    }
    let y = y + sf(6.0);
    let go = ["Start", "Pause", "Resume"][st as usize];
    let w = sf(44.0);
    let end = if st == 0 { x1 - w - gap } else { x1 - 2.0 * (w + gap) };
    nt_button(x0, y, end, y + sf(34.0), go, NI_PMGO, true);
    nt_sign(end + gap, y, end + gap + w, y + sf(34.0), 0xE893, NI_FSKIP);
    if st != 0 {
        nt_sign(x1 - w, y, x1, y + sf(34.0), 0xE71A, NI_PMSTOP);
    }
}

const NI_NOTECOPY: i32 = 850;
const NI_NOTEDEL: i32 = 860;
const NI_NOTECLEAR: i32 = 870;

// Notes tab: full CRUD — click a note to edit it in the input bar, Copy button, Delete (×) per note, Clear all, and Open in Notepad.
fn nt_notes_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(14.0);
    let n = NT_N_NOTES.get();
    text("Quick notes", TF_SS.borrow().as_ref(), l + pad, t + sf(10.0), r - sf(190.0), t + sf(30.0), p.sub, 1.0);
    let lw = measure_text("Open file", TF_XS.borrow().as_ref());
    let open_l = r - pad - lw - sf(12.0);
    nt_hover(open_l, t + sf(8.0), r - pad + sf(4.0), t + sf(30.0), sf(10.0), NI_NOTEFILE);
    nt_text_r("Open file", TF_XS.borrow().as_ref(), r - pad - sf(2.0), t + sf(8.0), t + sf(30.0), p.accent_ink);
    if n > 0 {
        let cw = measure_text("Clear all", TF_XS.borrow().as_ref());
        let clr_r = open_l - sf(8.0);
        let clr_l = clr_r - cw - sf(12.0);
        nt_hover(clr_l, t + sf(8.0), clr_r, t + sf(30.0), sf(10.0), NI_NOTECLEAR);
        nt_text_r("Clear all", TF_XS.borrow().as_ref(), clr_r - sf(4.0), t + sf(8.0), t + sf(30.0), p.sub);
    }
    if n == 0 {
        wf_text_c("No notes yet. Type below and press Enter.", TF_S.borrow().as_ref(), (l + r) * 0.5, (t + b) * 0.5, (t + b) * 0.5 + sf(20.0), &p.sub);
        return;
    }
    let copied = NT_COPIED.get() >= 0 && nt_tick64().wrapping_sub(NT_COPIED_T.get()) < 1600;
    let edit_idx = NT_NOTE_EDIT_IDX.get();
    for i in 0..n {
        let y0 = t + sf(36.0) + i as f32 * sf(24.0);
        let y1 = y0 + sf(23.0);
        let cy = (y0 + y1) * 0.5;
        let del_r = r - pad + sf(2.0);
        let del_l = del_r - sf(22.0);
        let cp_r = del_l - sf(4.0);
        let cp_l = cp_r - sf(22.0);
        let tm_r = cp_l - sf(6.0);
        // Click note text: load into input bar to edit & update.
        if edit_idx == i {
            fill_rr(l + sf(6.0), y0, tm_r, y1, sf(7.0), p.accent_soft, 0.9);
        }
        nt_hover(l + sf(6.0), y0, tm_r, y1, sf(7.0), NI_NOTEROW + i);
        let note = nt_wstr(&NT_NOTES.borrow()[i as usize]);
        text(&note, TF_S.borrow().as_ref(), l + pad, y0, tm_r - sf(48.0), y1, p.text, 1.0);
        if copied && NT_COPIED.get() == i {
            nt_text_r("Copied", TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.accent_ink);
        } else if edit_idx == i {
            nt_text_r("Editing", TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.accent_ink);
        } else {
            let tm = nt_wstr(&NT_NOTE_T.borrow()[i as usize]);
            nt_text_r(&tm, TF_XS.borrow().as_ref(), tm_r - sf(4.0), y0, y1, p.sub);
        }
        // Per-note Copy button
        nt_hover(cp_l, y0 + sf(1.0), cp_r, y1 - sf(1.0), sf(6.0), NI_NOTECOPY + i);
        glyph(0xE8C8, TF_GLYPH_SM.borrow().as_ref(), (cp_l + cp_r) * 0.5, cy, sf(6.5), p.sub, 1.0);
        // Per-note Delete (×) button
        nt_hover(del_l, y0 + sf(1.0), del_r, y1 - sf(1.0), sf(6.0), NI_NOTEDEL + i);
        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), (del_l + del_r) * 0.5, cy, sf(6.5), rgba(235, 92, 98, 0.95), 1.0);
    }
}

// Quick note row: the text being typed, caret, and Enter hint.
fn nt_note_row(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    bt_card(l, t, r, b, sf(12.0), &p.chip, &p.line, 1.0);
    nt_hit(l, t, r, b, NI_NOTE);
    let cy = (t + b) * 0.5;
    let x0 = l + sf(34.0);
    let x1 = r - sf(72.0);
    glyph(0xE70F, TF_GLYPH_SM.borrow().as_ref(), l + sf(18.0), cy, sf(8.0), p.sub, 1.0);
    let active = unsafe { GetForegroundWindow() } == NT_WND.get();
    let mut caret = x0;
    if NT_NOTE_LEN.get() != 0 {
        let note = nt_wstr(&NT_NOTE.borrow()[..]);
        let mw = measure_text(&note, TF_S.borrow().as_ref());
        let (at, sel) = crate::text_edit::view("note", &note);
        let w_of = |i: usize| measure_text(&note[..i], TF_S.borrow().as_ref());
        // Long text: keep the cursor in view, with its tail as far right as it goes.
        let tx = if mw > x1 - x0 - sf(4.0) { (x1 - sf(4.0) - mw).max(x0 - (w_of(at) - sf(12.0)).max(0.0)) } else { x0 };
        let clip = rf(x0, t, x1, b);
        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            }
        }
        if !sel.is_empty() && active {
            fill_rr(tx + w_of(sel.start), cy - sf(9.0), tx + w_of(sel.end), cy + sf(9.0), sf(3.0), p.accent, 0.4);
        }
        text(&note, TF_S.borrow().as_ref(), tx, t, tx + mw + sf(4.0), b, p.text, 1.0);
        {
            let rt_g = RT.borrow();
            if let Some(rt) = rt_g.as_ref() {
                unsafe { rt.PopAxisAlignedClip() };
            }
        }
        caret = if sel.is_empty() { tx + w_of(at) + sf(1.0) } else { -1.0 };
    } else {
        let saved = nt_tick64().wrapping_sub(NT_SAVED.get()) < 1600;
        let (msg, mc) = if saved {
            ("Saved to notes.txt", p.accent_ink)
        } else {
            ("Quick note\u{2026}", p.sub2)
        };
        text(msg, TF_S.borrow().as_ref(), x0 + sf(3.0), t, x1, b, mc, 1.0);
    }
    if active && caret >= 0.0 {
        fill_rr(caret, cy - sf(8.0), caret + sf(1.5), cy + sf(8.0), 0.0, p.accent_ink, 1.0);
    }
    bt_card(r - sf(60.0), cy - sf(10.0), r - sf(12.0), cy + sf(10.0), sf(6.0), &p.chip, &p.line, 1.0);
    let enter_lbl = if NT_NOTE_EDIT_IDX.get() >= 0 { "Save" } else { "Enter" };
    wf_text_c(enter_lbl, TF_XS.borrow().as_ref(), r - sf(36.0), cy - sf(10.0), cy + sf(10.0), &p.sub);
}

