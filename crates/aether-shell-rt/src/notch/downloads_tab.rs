// ---------------------------------------------------------------- downloads
// Left: what is running, with its speed over the last minute. Right: the newest finished files and where they came from.

const NTT_DOWN: i32 = 6;
const NI_DL_OPEN: i32 = 430; // 430..437: a finished file
const NI_DL_SHOW: i32 = 440; // 440..447: its folder
const NI_DL_RUN: i32 = 450; // 450..453: what is running, where it lands
const NI_DL_FOLDER: i32 = 460;
const NI_DL_DISMISS: i32 = 461; // 461..468: dismiss a finished file from the list
const NI_DL_CLEAR: i32 = 469;

fn nt_down_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    let mid = l + (r - l) * 0.47;
    let gap = sf(10.0);
    let pad = sf(14.0);
    nt_card(l, t, mid - gap * 0.5, b);
    nt_card(mid + gap * 0.5, t, r, b);
    let (all, speeds) = super::shell_downloads::running();
    let (l0, r0) = (l + pad, mid - gap * 0.5 - pad);
    text("Now", TF_BS.borrow().as_ref(), l0, t + sf(9.0), r0, t + sf(29.0), p.text, 1.0);
    if all.is_empty() {
        let cy = (t + b) * 0.5;
        let cx = (l0 + r0) * 0.5;
        glyph(0xE896, TF_GLYPH.borrow().as_ref(), cx, cy - sf(16.0), sf(16.0), p.sub, 0.8);
        wf_text_c(&crate::lang::tr("Nothing is being downloaded"), TF_S.borrow().as_ref(), cx, cy + sf(4.0), cy + sf(26.0), &p.sub);
    } else {
        let total: f64 = all.iter().map(|d| d.speed).sum();
        if total >= 1024.0 {
            nt_text_r(&format!("{}/s", crate::downloads::amount(total)), TF_BS.borrow().as_ref(), r0, t + sf(9.0), t + sf(29.0), p.accent_ink);
        }
        // Speed of the last minute, behind the list.
        let (gt, gb) = (t + sf(36.0), t + sf(74.0));
        let most = speeds.iter().copied().fold(1.0f32, f32::max);
        let n = 60usize;
        let step = (r0 - l0) / n as f32;
        for (i, v) in speeds.iter().rev().take(n).enumerate() {
            let x1 = r0 - i as f32 * step;
            let h = (gb - gt) * (v / most).clamp(0.0, 1.0);
            fill_rr(x1 - step + sf(1.0), gb - h.max(sf(1.5)), x1, gb, sf(1.0), p.accent, if i == 0 { 0.95 } else { 0.55 });
        }
        fill_rr(l0, gb + sf(3.0), r0, gb + sf(4.0), 0.0, p.line, 1.0);
        let mut y = gb + sf(12.0);
        let rh = sf(50.0);
        for (i, d) in all.iter().enumerate() {
            if y + rh > b || i >= 4 {
                break;
            }
            nt_hover(l0 - sf(6.0), y - sf(3.0), r0 + sf(6.0), y + rh - sf(5.0), sf(8.0), NI_DL_RUN + i as i32);
            let pct = d.part.map(|v| format!("{:.0}%", v * 100.0)).unwrap_or_default();
            let pw = measure_text(&pct, TF_SS.borrow().as_ref());
            nt_text_r(&pct, TF_SS.borrow().as_ref(), r0, y, y + sf(18.0), p.accent_ink);
            let name = nt_fit(&d.name, TF_SS.borrow().as_ref(), r0 - l0 - pw - sf(10.0));
            text(crate::lang::keep(&name), TF_SS.borrow().as_ref(), l0, y, r0 - pw, y + sf(18.0), p.text, 1.0);
            let sub = if d.source.is_empty() { d.line.clone() } else { format!("{}  \u{00B7}  {}", d.source, d.line) };
            let sub = nt_fit(&sub, TF_XS.borrow().as_ref(), r0 - l0);
            text(crate::lang::keep(&sub), TF_XS.borrow().as_ref(), l0, y + sf(18.0), r0, y + sf(33.0), p.sub, 1.0);
            match d.part {
                Some(v) => nt_bar(l0, y + sf(39.0), r0, sf(4.0), v.clamp(0.0, 1.0), if d.paused { p.sub } else { p.accent }),
                None => fill_rr(l0, y + sf(37.0), r0, y + sf(41.0), sf(2.0), p.chip, 1.0),
            }
            y += rh;
        }
    }
    // Finished
    let (l1, r1) = (mid + gap * 0.5 + pad, r - pad);
    text("Finished", TF_BS.borrow().as_ref(), l1, t + sf(9.0), r1, t + sf(29.0), p.text, 1.0);
    let label = crate::lang::tr("Open the folder").into_owned();
    let bw = measure_text(&label, TF_XS.borrow().as_ref()) + sf(24.0);
    nt_button(r1 - bw, t + sf(8.0), r1, t + sf(32.0), &label, NI_DL_FOLDER, false);
    let done = super::shell_downloads::finished();
    if !done.is_empty() {
        let cl = crate::lang::tr("Clear").into_owned();
        let cw = measure_text(&cl, TF_XS.borrow().as_ref()) + sf(18.0);
        let cr = r1 - bw - sf(6.0);
        if cr - cw > l1 + sf(68.0) {
            nt_button(cr - cw, t + sf(8.0), cr, t + sf(32.0), &cl, NI_DL_CLEAR, false);
        }
    }
    if done.is_empty() {
        let cy = (t + b) * 0.5;
        wf_text_c(&crate::lang::tr("Finished downloads appear here"), TF_S.borrow().as_ref(), (l1 + r1) * 0.5, cy - sf(10.0), cy + sf(12.0), &p.sub);
        return;
    }
    let rh = sf(38.0);
    let mut y = t + sf(40.0);
    for (i, d) in done.iter().enumerate() {
        if y + rh > b - sf(4.0) || i >= 8 {
            break;
        }
        nt_hover(l1 - sf(6.0), y, r1 + sf(6.0), y + rh - sf(2.0), sf(8.0), NI_DL_OPEN + i as i32);
        let cy = y + rh * 0.5 - sf(1.0);
        glyph(0xE8A5, TF_GLYPH_MD.borrow().as_ref(), l1 + sf(9.0), cy, sf(9.0), p.accent_ink, 1.0);
        let dx = r1 - sf(12.0);
        nt_round_btn(dx, cy, sf(11.0), NI_DL_DISMISS + i as i32, None);
        glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), dx, cy, sf(6.5), p.sub, 1.0);
        let bx = dx - sf(26.0);
        nt_round_btn(bx, cy, sf(11.0), NI_DL_SHOW + i as i32, None);
        glyph(0xE838, TF_GLYPH_SM.borrow().as_ref(), bx, cy, sf(7.0), p.sub, 1.0);
        let (x, xr) = (l1 + sf(28.0), bx - sf(16.0));
        let name = nt_fit(&d.name, TF_S.borrow().as_ref(), xr - x);
        text(crate::lang::keep(&name), TF_S.borrow().as_ref(), x, y + sf(2.0), xr, y + sf(19.0), p.text, 1.0);
        let mut sub = crate::downloads::amount(d.size as f64);
        for part in [d.when.as_str(), d.source.as_str()].into_iter().filter(|s| !s.is_empty()) {
            sub = format!("{sub}  \u{00B7}  {part}");
        }
        let sub = nt_fit(&sub, TF_XS.borrow().as_ref(), xr - x);
        text(crate::lang::keep(&sub), TF_XS.borrow().as_ref(), x, y + sf(18.0), xr, y + sf(33.0), p.sub, 1.0);
        y += rh;
    }
}

/// A click on this page. False = the number belongs to something else.
fn nt_down_act(id: i32) -> bool {
    use super::shell_downloads as dl;
    match id {
        NI_DL_DISMISS..=468 => {
            dl::dismiss_finished((id - NI_DL_DISMISS) as usize);
            return true;
        }
        NI_DL_CLEAR => {
            dl::clear_finished();
            return true;
        }
        NI_DL_OPEN..=437 => dl::open_finished((id - NI_DL_OPEN) as usize, false),
        NI_DL_SHOW..=447 => dl::open_finished((id - NI_DL_SHOW) as usize, true),
        NI_DL_RUN..=453 => dl::show_running((id - NI_DL_RUN) as usize),
        NI_DL_FOLDER => dl::open_folder(),
        _ => return false,
    }
    nt_close(false);
    true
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
