//! Media Player drawing: the video frame or album art, the control bar, the play queue, messages, and tooltips.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};

use super::meta::{self, clock};
use super::render::{rect, rgba, Pen};
use super::{Aspect, Hit, Player, Repeat, BAR, QUEUE_W, ROW};

const D2DERR_RECREATE_TARGET: i32 = 0x8899_000Cu32 as i32;

fn gray(v: f32) -> D2D1_COLOR_F {
    rgba(v, v, v, 1.0)
}

struct Pal {
    bg: D2D1_COLOR_F,
    bar: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    dim: D2D1_COLOR_F,
    off: D2D1_COLOR_F,
    hover: D2D1_COLOR_F,
    press: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    panel: D2D1_COLOR_F,
    tile: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    ring: D2D1_COLOR_F,
    float: D2D1_COLOR_F,
}

fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            bg: gray(0.125),
            bar: gray(0.16),
            text: gray(1.0),
            dim: gray(0.72),
            off: gray(0.42),
            hover: rgba(1.0, 1.0, 1.0, 0.08),
            press: rgba(1.0, 1.0, 1.0, 0.05),
            line: rgba(1.0, 1.0, 1.0, 0.08),
            panel: gray(0.17),
            tile: gray(0.2),
            track: rgba(1.0, 1.0, 1.0, 0.32),
            ring: gray(0.27),
            float: rgba(0.17, 0.17, 0.17, 0.95),
        }
    } else {
        Pal {
            bg: gray(0.953),
            bar: gray(0.985),
            text: gray(0.1),
            dim: gray(0.38),
            off: gray(0.65),
            hover: rgba(0.0, 0.0, 0.0, 0.06),
            press: rgba(0.0, 0.0, 0.0, 0.04),
            line: rgba(0.0, 0.0, 0.0, 0.08),
            panel: gray(0.975),
            tile: gray(0.9),
            track: rgba(0.0, 0.0, 0.0, 0.3),
            ring: gray(1.0),
            float: rgba(0.99, 0.99, 0.99, 0.96),
        }
    }
}

/// Video destination rectangle inside the available content area respecting `aspect`.
fn video_rect(v: (u32, u32), w: f32, h: f32, aspect: Aspect) -> RECT {
    let w = w.max(1.0);
    let h = h.max(1.0);
    if v.0 == 0 || v.1 == 0 {
        return RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
    }
    let (vw, vh) = match aspect {
        Aspect::Fit => {
            let k = (w / v.0 as f32).min(h / v.1 as f32);
            (v.0 as f32 * k, v.1 as f32 * k)
        }
        Aspect::Fill => {
            let k = (w / v.0 as f32).max(h / v.1 as f32);
            (v.0 as f32 * k, v.1 as f32 * k)
        }
        Aspect::Wide16x9 => {
            let target = 16.0 / 9.0;
            if w / h > target { (h * target, h) } else { (w, w / target) }
        }
        Aspect::Std4x3 => {
            let target = 4.0 / 3.0;
            if w / h > target { (h * target, h) } else { (w, w / target) }
        }
    };
    let l = ((w - vw) / 2.0).round();
    let t = ((h - vh) / 2.0).round();
    RECT { left: l as i32, top: t as i32, right: (l + vw.round()) as i32, bottom: (t + vh.round()) as i32 }
}

pub fn tip_label(p: &Player, h: Hit) -> Option<String> {
    Some(match h {
        Hit::Shuffle => format!("Shuffle: {} (Ctrl+H)", if p.shuffle { "on" } else { "off" }),
        Hit::Prev => "Previous (Ctrl+B)".into(),
        Hit::Play => if p.playing { "Pause (Ctrl+P)".into() } else { "Play (Ctrl+P)".into() },
        Hit::Next => "Next (Ctrl+F)".into(),
        Hit::Repeat => match p.repeat {
            Repeat::Off => "Repeat: off (Ctrl+T)".into(),
            Repeat::All => "Repeat: all (Ctrl+T)".into(),
            Repeat::One => "Repeat: one (Ctrl+T)".into(),
        },
        Hit::Mute => if p.muted { "Unmute (M)".into() } else { "Mute (M)".into() },
        Hit::Volume => format!("Volume {}", (p.volume * 100.0).round()),
        Hit::Queue => "Play queue (Ctrl+Q)".into(),
        Hit::Full => if p.full { "Exit full screen (F11)".into() } else { "Full screen (F11)".into() },
        Hit::More => "More options".into(),
        _ => return None,
    })
}

fn button(p: &mut Player, pen: &Pen, pl: &Pal, r: D2D_RECT_F, hit: Hit, g: char, color: D2D1_COLOR_F, enabled: bool) {
    let s = p.scale;
    if enabled && p.hot == Some(hit) {
        pen.fill(r, 4.0 * s, if p.pressed == Some(hit) { pl.press } else { pl.hover });
    }
    pen.glyph(g, &pen.f.icon, r, if enabled { color } else { pl.off });
    if enabled {
        p.hits.push((r, hit));
    }
}

fn volume_glyph(p: &Player) -> char {
    if p.muted {
        '\u{E74F}'
    } else if p.volume <= 0.0 {
        '\u{E992}'
    } else if p.volume < 0.34 {
        '\u{E993}'
    } else if p.volume < 0.67 {
        '\u{E994}'
    } else {
        '\u{E995}'
    }
}

/// A slider: track, filled part, and thumb. Returns the track rectangle.
fn slider(p: &Player, pen: &Pen, pl: &Pal, l: f32, r: f32, cy: f32, frac: f64, hot: bool, acc: D2D1_COLOR_F) -> D2D_RECT_F {
    let s = p.scale;
    let track = rect(l, cy - 2.0 * s, r.max(l + 1.0), cy + 2.0 * s);
    pen.fill(track, 2.0 * s, pl.track);
    let x = l + (track.right - l) * frac.clamp(0.0, 1.0) as f32;
    pen.fill(rect(l, track.top, x, track.bottom), 2.0 * s, acc);
    pen.circle(x, cy, 9.0 * s, pl.ring);
    pen.circle(x, cy, if hot { 6.0 * s } else { 5.0 * s }, acc);
    track
}

fn bar(p: &mut Player, pen: &Pen, pl: &Pal, w: f32, h: f32, video: bool, dark: bool) {
    let s = p.scale;
    let top = h - BAR * s;
    if video {
        pen.vgrad(rect(0.0, top - 48.0 * s, w, h), rgba(0.0, 0.0, 0.0, 0.0), rgba(0.0, 0.0, 0.0, 0.78));
    } else {
        pen.fill(rect(0.0, top, w, h), 0.0, pl.bar);
        pen.fill(rect(0.0, top, w, top + 1.0), 0.0, pl.line);
    }
    let acc = crate::aether_settings::ui::accent(dark);
    let on_acc = if dark { gray(0.0) } else { gray(1.0) };
    let has = !p.queue.is_empty();
    let dur = p.duration();
    let t = match p.drag {
        Some((Hit::Seek, fr)) => fr * dur,
        _ => p.time(),
    };

    // Seek row: elapsed, slider, length.
    let sy = top + 26.0 * s;
    let tw = 64.0 * s;
    let (left_t, right_t) = (clock(t), if dur > 0.0 { clock(dur) } else { "0:00".into() });
    pen.text(&left_t, &pen.f.small, rect(20.0 * s, sy - 10.0 * s, 20.0 * s + tw, sy + 10.0 * s), pl.dim);
    let rw = p.gpu.text_w(&right_t, &pen.f.small);
    pen.text(&right_t, &pen.f.small, rect(w - 20.0 * s - rw, sy - 10.0 * s, w - 20.0 * s + 2.0, sy + 10.0 * s), pl.dim);
    let seek_hot = p.hot == Some(Hit::Seek) || matches!(p.drag, Some((Hit::Seek, _)));
    let frac = if dur > 0.0 { t / dur } else { 0.0 };
    p.seek_track = slider(p, pen, pl, 20.0 * s + tw, w - 20.0 * s - tw, sy, frac, seek_hot && dur > 0.0, acc);
    if dur > 0.0 {
        let tr = p.seek_track;
        p.hits.push((rect(tr.left - 8.0 * s, sy - 12.0 * s, tr.right + 8.0 * s, sy + 12.0 * s), Hit::Seek));
    }

    // Transport buttons, centered.
    let cy = top + 70.0 * s;
    let (bw, pw, gap) = (40.0 * s, 44.0 * s, 8.0 * s);
    let total = 4.0 * bw + pw + 4.0 * gap;
    // Keep the centred group clear of the right-hand buttons (mute, queue, full screen, more) on narrow windows.
    let right_w = 28.0 * s + 4.0 * bw;
    let mut x = ((w - total) / 2.0).min(w - total - right_w - 8.0 * s).max(16.0 * s);
    let group_l = x;
    let sq = |x: f32, size: f32| rect(x, cy - size / 2.0, x + size, cy + size / 2.0);
    let shuffle_c = if p.shuffle { acc } else { pl.text };
    button(p, pen, pl, sq(x, bw), Hit::Shuffle, '\u{E8B1}', shuffle_c, true);
    if p.shuffle {
        pen.circle(x + bw / 2.0, cy + 15.0 * s, 2.0 * s, acc);
    }
    x += bw + gap;
    button(p, pen, pl, sq(x, bw), Hit::Prev, '\u{E892}', pl.text, has);
    x += bw + gap;
    let pr = sq(x, pw);
    let hot = p.hot == Some(Hit::Play);
    let k = if hot { 0.9 } else { 1.0 };
    pen.circle(x + pw / 2.0, cy, pw / 2.0, if has { rgba(acc.r * k, acc.g * k, acc.b * k, 1.0) } else { pl.off });
    pen.glyph(if p.playing { '\u{E769}' } else { '\u{E768}' }, &pen.f.icon_big, pr, on_acc);
    if has {
        p.hits.push((pr, Hit::Play));
    }
    x += pw + gap;
    button(p, pen, pl, sq(x, bw), Hit::Next, '\u{E893}', pl.text, has);
    x += bw + gap;
    let (rg, rc) = match p.repeat {
        Repeat::Off => ('\u{E8EE}', pl.text),
        Repeat::All => ('\u{E8EE}', acc),
        Repeat::One => ('\u{E8ED}', acc),
    };
    button(p, pen, pl, sq(x, bw), Hit::Repeat, rg, rc, true);
    if p.repeat != Repeat::Off {
        pen.circle(x + bw / 2.0, cy + 15.0 * s, 2.0 * s, acc);
    }
    let group_r = x + bw;

    // Right side: volume, queue, full screen, more.
    let mut rx = w - 16.0 * s - bw;
    button(p, pen, pl, sq(rx, bw), Hit::More, '\u{E712}', pl.text, true);
    rx -= bw + 4.0 * s;
    button(p, pen, pl, sq(rx, bw), Hit::Full, if p.full { '\u{E73F}' } else { '\u{E740}' }, pl.text, true);
    rx -= bw + 4.0 * s;
    if p.queue_open {
        pen.fill(sq(rx, bw), 4.0 * s, pl.hover);
    }
    button(p, pen, pl, sq(rx, bw), Hit::Queue, '\u{E8FD}', if p.queue_open { acc } else { pl.text }, true);
    let vol_w = 96.0 * s;
    let room = rx - group_r;
    if room > vol_w + bw + 40.0 * s {
        let vr = rx - 12.0 * s;
        let vl = vr - vol_w;
        let vhot = p.hot == Some(Hit::Volume) || matches!(p.drag, Some((Hit::Volume, _)));
        let vf = match p.drag {
            Some((Hit::Volume, f)) => f,
            _ if p.muted => 0.0,
            _ => p.volume,
        };
        p.vol_track = slider(p, pen, pl, vl, vr, cy, vf, vhot, acc);
        p.hits.push((rect(vl - 8.0 * s, cy - 14.0 * s, vr + 8.0 * s, cy + 14.0 * s), Hit::Volume));
        rx = vl - 12.0 * s - bw;
    } else {
        rx -= bw + 4.0 * s;
        p.vol_track = D2D_RECT_F::default();
    }
    let vg = volume_glyph(p);
    button(p, pen, pl, sq(rx, bw), Hit::Mute, vg, pl.text, true);

    // Left side: art and what is playing.
    let lx = 16.0 * s;
    let left_max = group_l - 24.0 * s;
    if has && left_max - lx > 140.0 * s {
        let a = rect(lx, cy - 24.0 * s, lx + 48.0 * s, cy + 24.0 * s);
        match &p.art {
            Some(b) => pen.image(b, a, true),
            None => {
                pen.fill(a, 4.0 * s, pl.tile);
                pen.glyph(if p.has_video { '\u{E714}' } else { '\u{E8D6}' }, &pen.f.icon, a, pl.dim);
            }
        }
        if let Some(path) = p.current().map(str::to_string) {
            let tags = p.tags.get(&path).clone();
            let tl = lx + 60.0 * s;
            let line2 = tags.line2();
            if line2.is_empty() {
                pen.text(crate::lang::keep(&tags.title), &pen.f.title, rect(tl, cy - 12.0 * s, left_max, cy + 12.0 * s), pl.text);
            } else {
                pen.text(crate::lang::keep(&tags.title), &pen.f.title, rect(tl, cy - 21.0 * s, left_max, cy + 1.0 * s), pl.text);
                pen.text(crate::lang::keep(&line2), &pen.f.small, rect(tl, cy + 1.0 * s, left_max, cy + 20.0 * s), pl.dim);
            }
        }
    }
}

/// Home Library screen when nothing is playing: Open File / Open Folder / Resume, Recent files (with Clear),
/// and auto-scanned Music & Videos library with Audio/Video filter and one-click Play or + Queue.
fn empty(p: &mut Player, pen: &Pen, pl: &Pal, area: D2D_RECT_F) {
    let s = p.scale;
    let acc = crate::aether_settings::ui::accent(p.dark);
    let on_acc = if p.dark { gray(0.0) } else { gray(1.0) };
    let pad = 28.0 * s;
    let l = area.left + pad;
    let r = (area.right - pad).max(l + 200.0 * s);
    let mut y = area.top + 24.0 * s;

    // Header + action pills (left-aligned to match library header cleanly)
    pen.text("Media Player", &pen.f.title, rect(l, y + 4.0 * s, l + 240.0 * s, y + 36.0 * s), pl.text);
    let mut rx = r;
    let btn_h = 34.0 * s;
    let open_f_w = 112.0 * s;
    let r_fold = rect(rx - open_f_w, y + 2.0 * s, rx, y + 2.0 * s + btn_h);
    pen.fill(r_fold, 6.0 * s, if p.hot == Some(Hit::OpenFolder) { pl.hover } else { pl.panel });
    pen.text("Open folder", &pen.f.center, r_fold, pl.text);
    p.hits.push((r_fold, Hit::OpenFolder));
    rx = r_fold.left - 8.0 * s;

    let open_w = 104.0 * s;
    let r_open = rect(rx - open_w, y + 2.0 * s, rx, y + 2.0 * s + btn_h);
    pen.fill(
        r_open,
        6.0 * s,
        if p.hot == Some(Hit::OpenFile) { rgba(acc.r * 0.9, acc.g * 0.9, acc.b * 0.9, 1.0) } else { acc },
    );
    pen.text("Open file", &pen.f.center, r_open, on_acc);
    p.hits.push((r_open, Hit::OpenFile));
    rx = r_open.left - 8.0 * s;

    if super::win::has_saved_queue() && rx - l > 360.0 * s {
        let rw = 104.0 * s;
        let r_res = rect(rx - rw, y + 2.0 * s, rx, y + 2.0 * s + btn_h);
        pen.fill(r_res, 6.0 * s, if p.hot == Some(Hit::ResumeLast) { pl.hover } else { pl.panel });
        pen.text("Resume last", &pen.f.center, r_res, pl.text);
        p.hits.push((r_res, Hit::ResumeLast));
    }
    y += 50.0 * s;

    // Recently played section (compact horizontal chips + Clear)
    if !p.recent.is_empty() {
        pen.text("Recently played", &pen.f.title, rect(l, y, r - 90.0 * s, y + 24.0 * s), pl.text);
        let clr_r = rect(r - 82.0 * s, y, r, y + 24.0 * s);
        if p.hot == Some(Hit::ClearRecent) {
            pen.fill(clr_r, 5.0 * s, pl.hover);
        }
        pen.text("Clear", &pen.f.center, clr_r, pl.dim);
        p.hits.push((clr_r, Hit::ClearRecent));
        y += 30.0 * s;

        let mut cx = l;
        let chip_h = 34.0 * s;
        let recent = p.recent.clone();
        for (i, path) in recent.iter().take(6).enumerate() {
            let name = meta::name_of(path);
            let cw = (p.gpu.text_w(name, &pen.f.small) + 34.0 * s).clamp(90.0 * s, 210.0 * s);
            if cx + cw > r && cx > l {
                break;
            }
            let cr = rect(cx, y, cx + cw, y + chip_h);
            pen.fill(cr, 7.0 * s, if p.hot == Some(Hit::Recent(i)) { pl.hover } else { pl.panel });
            let g = if meta::is_video_type(path) { '\u{E714}' } else { '\u{E8D6}' };
            pen.glyph(g, &pen.f.small, rect(cr.left + 8.0 * s, cr.top, cr.left + 26.0 * s, cr.bottom), pl.dim);
            pen.text(crate::lang::keep(name), &pen.f.small, rect(cr.left + 26.0 * s, cr.top, cr.right - 8.0 * s, cr.bottom), pl.text);
            p.hits.push((cr, Hit::Recent(i)));
            cx += cw + 8.0 * s;
        }
        y += chip_h + 18.0 * s;
    }

    // Music & Videos Library section + filter tabs
    let filtered: Vec<usize> = p
        .lib_items
        .iter()
        .enumerate()
        .filter(|(_, path)| match p.lib_filter {
            1 => !meta::is_video_type(path),
            2 => meta::is_video_type(path),
            _ => true,
        })
        .map(|(i, _)| i)
        .collect();

    let hdr_lbl = format!("Music & Videos Library ({})", filtered.len());
    pen.text(&hdr_lbl, &pen.f.title, rect(l, y, r - 210.0 * s, y + 28.0 * s), pl.text);
    let mut fx = r - 196.0 * s;
    for (idx, lbl) in [(0u8, "All"), (1, "Audio"), (2, "Video")] {
        let fr = rect(fx, y, fx + 62.0 * s, y + 26.0 * s);
        let active = p.lib_filter == idx;
        pen.fill(
            fr,
            6.0 * s,
            if active { acc } else if p.hot == Some(Hit::LibFilter(idx)) { pl.hover } else { pl.panel },
        );
        pen.text(lbl, &pen.f.center, fr, if active { on_acc } else { pl.text });
        p.hits.push((fr, Hit::LibFilter(idx)));
        fx += 66.0 * s;
    }
    y += 36.0 * s;

    let list_r = rect(l, y, r, (area.bottom - 16.0 * s).max(y + 40.0 * s));
    p.lib_rect = list_r;
    if filtered.is_empty() {
        let cy = (list_r.top + list_r.bottom) * 0.5;
        pen.glyph('\u{E8D6}', &pen.f.icon_huge, rect(list_r.left, cy - 72.0 * s, list_r.right, cy - 12.0 * s), pl.dim);
        pen.text("Drop a media file here, or click Open file to start playing", &pen.f.center, rect(list_r.left, cy - 6.0 * s, list_r.right, cy + 22.0 * s), pl.dim);
        return;
    }

    let rh = 48.0 * s;
    let total_h = filtered.len() as f32 * rh;
    let max_s = (total_h - (list_r.bottom - list_r.top)).max(0.0);
    p.lib_scroll = p.lib_scroll.clamp(0.0, max_s);
    let first = ((p.lib_scroll / rh).floor() as usize).min(filtered.len());
    let visible = ((list_r.bottom - list_r.top) / rh).ceil() as usize + 1;

    pen.clip(list_r);
    for slot in first..(first + visible).min(filtered.len()) {
        let i = filtered[slot];
        let ry = list_r.top + slot as f32 * rh - p.lib_scroll;
        let row_r = rect(list_r.left, ry + 2.0 * s, list_r.right - 10.0 * s, ry + rh - 2.0 * s);
        let path = p.lib_items[i].clone();
        let hot = p.hot == Some(Hit::LibRow(i)) || p.hot == Some(Hit::LibAdd(i));
        pen.fill(row_r, 6.0 * s, if hot { pl.hover } else { pl.panel });
        let is_vid = meta::is_video_type(&path);
        pen.glyph(
            if is_vid { '\u{E714}' } else { '\u{E8D6}' },
            &pen.f.icon,
            rect(row_r.left + 8.0 * s, row_r.top, row_r.left + 42.0 * s, row_r.bottom),
            if is_vid { acc } else { pl.dim },
        );
        let name = meta::name_of(&path).to_string();
        let parent = std::path::Path::new(&path)
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sub = if parent.is_empty() {
            if is_vid { "Video".to_string() } else { "Audio".to_string() }
        } else {
            format!("{} \u{00B7} {parent}", if is_vid { "Video" } else { "Audio" })
        };
        let add_r = rect(row_r.right - 78.0 * s, row_r.top + 8.0 * s, row_r.right - 8.0 * s, row_r.bottom - 8.0 * s);
        pen.text(crate::lang::keep(&name), &pen.f.text, rect(row_r.left + 46.0 * s, row_r.top + 4.0 * s, add_r.left - 10.0 * s, row_r.top + 24.0 * s), pl.text);
        pen.text(crate::lang::keep(&sub), &pen.f.small, rect(row_r.left + 46.0 * s, row_r.top + 23.0 * s, add_r.left - 10.0 * s, row_r.bottom - 3.0 * s), pl.dim);

        let vis_row = rect(row_r.left, row_r.top.max(list_r.top), add_r.left - 4.0 * s, row_r.bottom.min(list_r.bottom));
        if vis_row.bottom > vis_row.top {
            p.hits.push((vis_row, Hit::LibRow(i)));
        }
        pen.fill(add_r, 5.0 * s, if p.hot == Some(Hit::LibAdd(i)) { acc } else { pl.tile });
        pen.text("+ Queue", &pen.f.small, rect(add_r.left + 10.0 * s, add_r.top, add_r.right - 4.0 * s, add_r.bottom), if p.hot == Some(Hit::LibAdd(i)) { on_acc } else { pl.text });
        let vis_add = rect(add_r.left, add_r.top.max(list_r.top), add_r.right, add_r.bottom.min(list_r.bottom));
        if vis_add.bottom > vis_add.top {
            p.hits.push((vis_add, Hit::LibAdd(i)));
        }
    }
    pen.unclip();

    if max_s > 1.0 {
        let vh = list_r.bottom - list_r.top;
        let th = (vh * vh / total_h.max(vh)).clamp(24.0 * s, vh);
        let ty = list_r.top + (vh - th) * (p.lib_scroll / max_s);
        pen.fill(rect(list_r.right - 5.0 * s, ty, list_r.right - 1.0 * s, ty + th), 2.0 * s, pl.dim);
    }
}

fn now_playing(p: &mut Player, pen: &Pen, pl: &Pal, area: D2D_RECT_F) {
    let s = p.scale;
    let Some(path) = p.current().map(str::to_string) else { return };
    let tags = p.tags.get(&path).clone();
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    let side = (aw * 0.6).min(ah - 150.0 * s).min(320.0 * s);
    let cx = (area.left + area.right) / 2.0;
    if side < 80.0 * s {
        let cy = (area.top + area.bottom) / 2.0;
        pen.text(crate::lang::keep(&tags.title), &pen.f.big_title, rect(area.left + 24.0 * s, cy - 30.0 * s, area.right - 24.0 * s, cy + 10.0 * s), pl.text);
        pen.text(crate::lang::keep(&tags.line2()), &pen.f.center, rect(area.left + 24.0 * s, cy + 10.0 * s, area.right - 24.0 * s, cy + 34.0 * s), pl.dim);
        return;
    }
    let total = side + 24.0 * s + 40.0 * s + 26.0 * s;
    let top = area.top + (ah - total) / 2.0;
    let a = rect(cx - side / 2.0, top, cx + side / 2.0, top + side);
    match &p.art {
        Some(b) => pen.image(b, a, true),
        None => {
            pen.fill(a, 8.0 * s, pl.tile);
            pen.glyph('\u{E8D6}', &pen.f.icon_huge, a, pl.dim);
        }
    }
    let ty = a.bottom + 24.0 * s;
    pen.text(crate::lang::keep(&tags.title), &pen.f.big_title, rect(area.left + 24.0 * s, ty, area.right - 24.0 * s, ty + 40.0 * s), pl.text);
    pen.text(crate::lang::keep(&tags.line2()), &pen.f.center, rect(area.left + 24.0 * s, ty + 40.0 * s, area.right - 24.0 * s, ty + 64.0 * s), pl.dim);
}

fn error(p: &mut Player, pen: &Pen, pl: &Pal, area: D2D_RECT_F, msg: &str) {
    let s = p.scale;
    let cy = (area.top + area.bottom) / 2.0;
    let name = p.current().map(meta::name_of).unwrap_or("").to_string();
    pen.glyph('\u{E783}', &pen.f.icon_huge, rect(area.left, cy - 150.0 * s, area.right, cy - 40.0 * s), pl.off);
    pen.text(crate::lang::keep(&name), &pen.f.big_title, rect(area.left + 24.0 * s, cy - 36.0 * s, area.right - 24.0 * s, cy + 4.0 * s), pl.text);
    let w = (area.right - area.left - 48.0 * s).min(520.0 * s);
    let mx = (area.left + area.right) / 2.0;
    pen.text(msg, &pen.f.wrap, rect(mx - w / 2.0, cy + 12.0 * s, mx + w / 2.0, cy + 90.0 * s), pl.dim);
}

fn queue_panel(p: &mut Player, pen: &Pen, pl: &Pal, w: f32, bottom: f32, dark: bool) {
    let s = p.scale;
    let qx = w - QUEUE_W * s;
    let qr = rect(qx, 0.0, w, bottom);
    p.queue_rect = qr;
    pen.fill(qr, 0.0, pl.panel);
    pen.fill(rect(qx, 0.0, qx + 1.0, bottom), 0.0, pl.line);
    pen.text("Play queue", &pen.f.title, rect(qx + 20.0 * s, 14.0 * s, w - 90.0 * s, 36.0 * s), pl.text);
    let n = p.queue.len();
    let count = if n == 1 { "1 item".to_string() } else { format!("{n} items") };
    pen.text(&count, &pen.f.small, rect(qx + 20.0 * s, 34.0 * s, w - 90.0 * s, 52.0 * s), pl.dim);
    if n > 0 {
        let cb = rect(w - 16.0 * s - 64.0 * s, 16.0 * s, w - 16.0 * s, 48.0 * s);
        if p.hot == Some(Hit::QueueClear) {
            pen.fill(cb, 4.0 * s, pl.hover);
        }
        pen.text("Clear", &pen.f.center, cb, pl.text);
        p.hits.push((cb, Hit::QueueClear));
    }
    let list = rect(qx, 64.0 * s, w, bottom);
    p.hits.push((qr, Hit::Content));
    if n == 0 {
        pen.text("The queue is empty.", &pen.f.center, rect(qx, list.top + 20.0 * s, w, list.top + 44.0 * s), pl.dim);
        return;
    }
    let acc = crate::aether_settings::ui::accent(dark);
    let rh = ROW * s;
    let first = ((p.queue_scroll / rh).floor() as usize).min(n);
    let visible = ((list.bottom - list.top) / rh).ceil() as usize + 1;
    pen.clip(list);
    for i in first..(first + visible).min(n) {
        let y = list.top + i as f32 * rh - p.queue_scroll;
        let r = rect(qx + 8.0 * s, y + 2.0 * s, w - 8.0 * s, y + rh - 2.0 * s);
        let cur = i == p.pos;
        let row_hot = p.hot == Some(Hit::Row(i)) || p.hot == Some(Hit::QueueDel(i));
        if cur {
            pen.fill(r, 4.0 * s, rgba(acc.r, acc.g, acc.b, 0.16));
            pen.fill(rect(r.left, r.top + 16.0 * s, r.left + 3.0 * s, r.bottom - 16.0 * s), 1.5 * s, acc);
        } else if row_hot {
            pen.fill(r, 4.0 * s, pl.hover);
        }
        let path = p.queue[i].clone();
        let tags = p.tags.get(&path).clone();
        let dur = if tags.duration > 0.0 { clock(tags.duration) } else { String::new() };
        let dw = p.gpu.text_w(&dur, &pen.f.small);
        let del_w = 28.0 * s;
        let del_r = rect(r.right - del_w - 4.0 * s, y + 14.0 * s, r.right - 4.0 * s, y + rh - 14.0 * s);
        let tr = del_r.left - 8.0 * s - dw - 8.0 * s;
        let line2 = tags.line2();
        let color = if cur { acc } else { pl.text };
        if line2.is_empty() {
            pen.text(crate::lang::keep(&tags.title), &pen.f.text, rect(r.left + 14.0 * s, y, tr, y + rh), color);
        } else {
            pen.text(crate::lang::keep(&tags.title), &pen.f.text, rect(r.left + 14.0 * s, y + 8.0 * s, tr, y + 30.0 * s), color);
            pen.text(crate::lang::keep(&line2), &pen.f.small, rect(r.left + 14.0 * s, y + 29.0 * s, tr, y + 48.0 * s), pl.dim);
        }
        pen.text(&dur, &pen.f.small, rect(del_r.left - 8.0 * s - dw, y, del_r.left - 4.0 * s, y + rh), pl.dim);
        let vis = rect(r.left, r.top.max(list.top), del_r.left - 2.0 * s, r.bottom.min(list.bottom));
        if vis.bottom > vis.top {
            p.hits.push((vis, Hit::Row(i)));
        }
        if row_hot || cur {
            if p.hot == Some(Hit::QueueDel(i)) {
                pen.fill(del_r, 4.0 * s, rgba(0.85, 0.22, 0.26, 0.85));
            }
            pen.glyph('\u{E711}', &pen.f.small, del_r, if p.hot == Some(Hit::QueueDel(i)) { gray(1.0) } else { pl.dim });
        }
        let vis_del = rect(del_r.left, del_r.top.max(list.top), del_r.right, del_r.bottom.min(list.bottom));
        if vis_del.bottom > vis_del.top {
            p.hits.push((vis_del, Hit::QueueDel(i)));
        }
    }
    pen.unclip();
}

fn library_panel(p: &mut Player, pen: &Pen, pl: &Pal, w: f32, bottom: f32, dark: bool) {
    let s = p.scale;
    let qx = w - QUEUE_W * s;
    let lr = rect(qx, 0.0, w, bottom);
    p.lib_rect = lr;
    pen.fill(lr, 0.0, pl.panel);
    pen.fill(rect(qx, 0.0, qx + 1.0, bottom), 0.0, pl.line);
    pen.text("Library", &pen.f.title, rect(qx + 20.0 * s, 14.0 * s, w - 20.0 * s, 36.0 * s), pl.text);
    let n = p.lib_items.len();
    let count = format!("{n} files in Music & Videos");
    pen.text(&count, &pen.f.small, rect(qx + 20.0 * s, 34.0 * s, w - 20.0 * s, 52.0 * s), pl.dim);
    let list = rect(qx, 64.0 * s, w, bottom);
    p.hits.push((lr, Hit::Content));
    if n == 0 {
        pen.text("No media found in Music or Videos.", &pen.f.center, rect(qx, list.top + 20.0 * s, w, list.top + 44.0 * s), pl.dim);
        return;
    }
    let acc = crate::aether_settings::ui::accent(dark);
    let rh = ROW * s;
    let first = ((p.lib_scroll / rh).floor() as usize).min(n);
    let visible = ((list.bottom - list.top) / rh).ceil() as usize + 1;
    let cur_path = p.current().map(str::to_string);
    pen.clip(list);
    for i in first..(first + visible).min(n) {
        let y = list.top + i as f32 * rh - p.lib_scroll;
        let r = rect(qx + 8.0 * s, y + 2.0 * s, w - 8.0 * s, y + rh - 2.0 * s);
        let path = p.lib_items[i].clone();
        let cur = cur_path.as_deref() == Some(path.as_str());
        if cur {
            pen.fill(r, 4.0 * s, rgba(acc.r, acc.g, acc.b, 0.16));
        } else if p.hot == Some(Hit::LibRow(i)) {
            pen.fill(r, 4.0 * s, pl.hover);
        }
        let name = meta::name_of(&path).to_string();
        let kind = if meta::is_video_type(&path) { "Video" } else { "Audio" };
        pen.text(crate::lang::keep(&name), &pen.f.text, rect(r.left + 14.0 * s, y + 8.0 * s, r.right - 14.0 * s, y + 30.0 * s), if cur { acc } else { pl.text });
        pen.text(kind, &pen.f.small, rect(r.left + 14.0 * s, y + 29.0 * s, r.right - 14.0 * s, y + 48.0 * s), pl.dim);
        let vis = rect(r.left, r.top.max(list.top), r.right, r.bottom.min(list.bottom));
        if vis.bottom > vis.top {
            p.hits.push((vis, Hit::LibRow(i)));
        }
    }
    pen.unclip();
}

fn float_label(p: &Player, pen: &Pen, pl: &Pal, text: &str, cx: f32, bottom: f32, w: f32) {
    let s = p.scale;
    let tw = p.gpu.text_w(text, &pen.f.small) + 20.0 * s;
    let l = (cx - tw / 2.0).clamp(4.0 * s, (w - tw - 4.0 * s).max(4.0 * s));
    let r = rect(l, bottom - 28.0 * s, l + tw, bottom);
    pen.fill(r, 4.0 * s, pl.float);
    pen.text(text, &pen.f.small, rect(r.left + 10.0 * s, r.top, r.right, r.bottom), pl.text);
}

pub fn paint(p: &mut Player) {
    let s = p.scale;
    p.gpu.ensure_fmts(s);
    if p.gpu.begin().is_none() {
        return;
    }
    let (Some(f), Some(br)) = (p.gpu.fmts.clone(), p.gpu.brush.clone()) else { return };
    let dc = p.gpu.dc.clone();
    let (w, h) = p.client();
    let video = p.video_mode();
    let blank = p.queue.is_empty();
    let dark = p.dark || video;
    let pl = pal(dark);
    p.hits.clear();
    let qw = if p.queue_open || p.lib_open { QUEUE_W * s } else { 0.0 };
    let content_w = (w - qw).max(1.0);
    if video {
        if std::mem::take(&mut p.fresh) {
            let size = p.vsize;
            if let (Some(t), Some(e)) = (p.gpu.frame_target(size), &p.eng) {
                p.gpu.framed |= e.transfer(&t, RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 });
            }
        }
    }
    // SAFETY: drawing on the back buffer of this frame.
    unsafe {
        dc.BeginDraw();
        dc.Clear(Some(&if video { gray(0.0) } else { pl.bg }));
    }
    if video {
        p.gpu.draw_frame(video_rect(p.vsize, content_w, h, p.aspect));
    }
    let pen = Pen { dc: &dc, br: &br, f: &f };
    let bar_on = p.bar_visible();
    let bar_top = (h - BAR * s).max(0.0);
    let area = rect(0.0, 0.0, (w - qw).max(0.0), if video || blank { h } else { bar_top });
    p.hits.push((area, Hit::Content));
    if p.queue.is_empty() {
        empty(p, &pen, &pl, area);
    } else if let Some(msg) = p.err.clone() {
        error(p, &pen, &pl, area, &msg);
    } else if !video {
        now_playing(p, &pen, &pl, area);
    } else if bar_on {
        if let Some(path) = p.current().map(str::to_string) {
            let title = p.tags.get(&path).title.clone();
            pen.vgrad(rect(0.0, 0.0, w, 72.0 * s), rgba(0.0, 0.0, 0.0, 0.6), rgba(0.0, 0.0, 0.0, 0.0));
            pen.text(crate::lang::keep(&title), &f.title, rect(20.0 * s, 12.0 * s, area.right - 20.0 * s, 40.0 * s), pl.text);
        }
    }
    if p.subs_on && !p.subs.is_empty() && !p.queue.is_empty() && !p.mini {
        if let Some(sub) = super::extras::active_subtitles_joined(&p.subs, p.time()) {
            let max_w = (area.right - 48.0 * s).max(140.0 * s);
            let (tw, th) = p.gpu.text_size(&sub, &f.sub, max_w - 28.0 * s);
            let bw = (tw + 28.0 * s).min(max_w);
            let bh = th.max(24.0 * s) + 14.0 * s;
            let cx = area.right * 0.5;
            let bot = (if bar_on { bar_top } else { h }) - 18.0 * s;
            let sr = rect(cx - bw * 0.5, (bot - bh).max(8.0 * s), cx + bw * 0.5, bot);
            pen.fill(sr, 6.0 * s, rgba(0.0, 0.0, 0.0, 0.78));
            pen.text(&sub, &f.sub, rect(sr.left + 12.0 * s, sr.top + 4.0 * s, sr.right - 12.0 * s, sr.bottom - 4.0 * s), gray(1.0));
        }
    }
    if p.queue_open {
        queue_panel(p, &pen, &pl, w, if video && !bar_on { h } else { bar_top }, dark);
    } else if p.lib_open {
        library_panel(p, &pen, &pl, w, if video && !bar_on { h } else { bar_top }, dark);
    }
    if bar_on {
        bar(p, &pen, &pl, w, h, video, dark);
    }
    if let (Some(Hit::Seek), None) = (p.hot, p.drag) {
        let d = p.duration();
        let tr = p.seek_track;
        if d > 0.0 {
            let t = Player::frac(&tr, p.mouse.0) * d;
            float_label(p, &pen, &pl, &clock(t), p.mouse.0, tr.top - 12.0 * s, w);
        }
    } else if let Some(hit) = p.tip.filter(|t| Some(*t) == p.hot && p.drag.is_none()) {
        if let (Some(label), Some(r)) = (tip_label(p, hit), p.hits.iter().rev().find(|(_, x)| *x == hit).map(|(r, _)| *r)) {
            float_label(p, &pen, &pl, &label, (r.left + r.right) / 2.0, r.top - 8.0 * s, w);
        }
    }
    if let Some(t) = p.toast.clone() {
        let tw = p.gpu.text_w(&t, &f.text) + 32.0 * s;
        let cx = area.right / 2.0;
        let r = rect(cx - tw / 2.0, 24.0 * s, cx + tw / 2.0, 64.0 * s);
        pen.fill(r, 6.0 * s, pl.float);
        pen.text(&t, &f.center, r, pl.text);
    }
    // SAFETY: ends the frame begun above.
    let done = unsafe { dc.EndDraw(None, None) };
    if let Err(e) = done {
        if e.code().0 == D2DERR_RECREATE_TARGET {
            p.gpu.lost();
            p.redraw();
            return;
        }
    }
    p.gpu.present();
}
