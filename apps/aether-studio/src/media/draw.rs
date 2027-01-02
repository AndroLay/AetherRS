//! Media Player drawing: the video frame or album art, the control bar, the play queue, messages, and tooltips.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};

use aether_core::uia::{self, Item, Role, id_of};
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
    pill: D2D1_COLOR_F,
    line: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    panel: D2D1_COLOR_F,
    tile: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    float: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_hover: D2D1_COLOR_F,
    accent_soft: D2D1_COLOR_F,
    accent_ink: D2D1_COLOR_F,
}

fn pal(dark: bool) -> Pal {
    let th = aether_ui::ThemeTokens::for_mode(dark);
    Pal {
        bg: th.bg_bottom.to_d2d(),
        bar: th.sidebar_bg.to_d2d(),
        text: th.text_primary.to_d2d(),
        dim: th.text_secondary.to_d2d(),
        off: th.text_muted.to_d2d(),
        hover: th.card_hover.to_d2d(),
        press: th.pill_hover.to_d2d(),
        pill: th.pill_bg.to_d2d(),
        line: th.sidebar_border.to_d2d(),
        border: th.glass_border.to_d2d(),
        panel: th.card_bg.to_d2d(),
        tile: if dark { rgba(0.11, 0.12, 0.19, 1.0) } else { rgba(0.90, 0.92, 0.97, 1.0) },
        track: if dark { rgba(1.0, 1.0, 1.0, 0.24) } else { rgba(0.0, 0.0, 0.0, 0.22) },
        float: th.glass_bg.to_d2d(),
        accent: th.accent.to_d2d(),
        accent_hover: th.accent_hover.to_d2d(),
        accent_soft: th.accent_soft.to_d2d(),
        accent_ink: th.accent_ink.to_d2d(),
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

/// What can be used now, for screen readers and the Tab key.
fn places(p: &Player) -> Vec<Item> {
    let one = |&(r, hit): &(D2D_RECT_F, Hit)| {
        let mut at = [r.left, r.top, r.right, r.bottom];
        let mut slider = |track: D2D_RECT_F, value: f64, most: f64| {
            (at[0], at[2]) = (track.left, track.right);
            Role::Slider(value, 0.0, most)
        };
        let role = match hit {
            Hit::Content => return None,
            Hit::Seek => slider(p.seek_track, p.time().round(), p.duration().round()),
            Hit::Volume => slider(p.vol_track, (p.volume * 100.0).round(), 100.0),
            Hit::LibTab(t) => Role::Tab(p.lib_tab == t),
            _ => Role::Button,
        };
        let item = Item::new(id_of(&hit), role, at);
        Some(match hit {
            Hit::Seek => item.called("Position"),
            Hit::Volume => item.called("Volume"),
            Hit::QueueDel(_) => item.called("Remove from the queue"),
            Hit::LibRefresh => item.called("Refresh"),
            Hit::CapMin => item.called("Minimize"),
            Hit::CapMax => item.called("Maximize"),
            Hit::CapClose => item.called("Close"),
            _ => match tip_label(p, hit) {
                Some(tip) => item.called(&tip),
                None => item,
            },
        })
    };
    p.hits.iter().filter_map(one).collect()
}

fn button(p: &mut Player, pen: &Pen, pl: &Pal, r: D2D_RECT_F, hit: Hit, g: char, color: D2D1_COLOR_F, enabled: bool, active: bool) {
    let s = p.scale;
    let rad = 6.0 * s;
    let hot = enabled && p.hot == Some(hit);
    let pressed = hot && p.pressed == Some(hit);
    if active {
        pen.fill(r, rad, if pressed { pl.press } else { pl.accent_soft });
        pen.stroke(r, rad, pl.accent, 1.0 * s);
        pen.fill(rect(r.left + 11.0 * s, r.bottom - 2.5 * s, r.right - 11.0 * s, r.bottom), 1.25 * s, pl.accent);
    } else if pressed {
        pen.fill(r, rad, pl.press);
        pen.stroke(r, rad, pl.border, 1.0 * s);
    } else if hot {
        pen.fill(r, rad, pl.hover);
        pen.stroke(r, rad, pl.line, 1.0 * s);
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

/// A slider: track, filled part, and thumb with crisp hover expansion and layered contrast. Returns the track rectangle.
fn slider(p: &Player, pen: &Pen, pl: &Pal, l: f32, r: f32, cy: f32, frac: f64, hot: bool, enabled: bool) -> D2D_RECT_F {
    let s = p.scale;
    let half_h = if hot { 3.0 * s } else { 2.0 * s };
    let track = rect(l, cy - half_h, r.max(l + 1.0), cy + half_h);
    pen.fill(track, half_h, pl.track);
    let x = l + (track.right - l) * frac.clamp(0.0, 1.0) as f32;
    let fill_c = if !enabled {
        pl.off
    } else if hot {
        pl.accent_hover
    } else {
        pl.accent
    };
    if x > l + 0.5 {
        pen.fill(rect(l, track.top, x, track.bottom), half_h, fill_c);
    }
    if enabled {
        if hot {
            pen.circle(x, cy, 10.5 * s, rgba(pl.accent.r, pl.accent.g, pl.accent.b, 0.28));
        }
        let outer = if hot { 7.5 * s } else { 6.0 * s };
        let inner = if hot { 4.5 * s } else { 3.5 * s };
        pen.circle(x, cy, outer, pl.text);
        pen.circle_stroke(x, cy, outer, pl.border, 1.0 * s);
        pen.circle(x, cy, inner, fill_c);
    }
    track
}

fn bar(p: &mut Player, pen: &Pen, pl: &Pal, w: f32, h: f32, video: bool) {
    let s = p.scale;
    let top = h - BAR * s;
    if video {
        pen.vgrad(rect(0.0, top - 52.0 * s, w, h), rgba(0.0, 0.0, 0.0, 0.0), rgba(0.0, 0.0, 0.0, 0.84));
    } else {
        pen.fill(rect(0.0, top, w, h), 0.0, pl.bar);
        pen.fill(rect(0.0, top, w, top + 1.0), 0.0, pl.line);
    }
    let has = !p.queue.is_empty();
    let dur = p.duration();
    let t = match p.drag {
        Some((Hit::Seek, fr)) => fr * dur,
        _ => p.time(),
    };

    // Seek row: symmetric elapsed, slider, total duration.
    let sy = top + 25.0 * s;
    let (left_t, right_t) = (clock(t), if dur > 0.0 { clock(dur) } else { "0:00".into() });
    let lw = p.gpu.text_w(&left_t, &pen.f.small);
    let rw = p.gpu.text_w(&right_t, &pen.f.small);
    let side = (lw.max(rw).max(38.0 * s) + 14.0 * s).min((w * 0.25).max(48.0 * s));
    let track_l = 18.0 * s + side;
    let track_r = (w - 18.0 * s - side).max(track_l + 24.0 * s);
    pen.text(
        &left_t,
        &pen.f.small,
        rect((track_l - 12.0 * s - lw).max(8.0 * s), sy - 10.0 * s, track_l - 10.0 * s, sy + 10.0 * s),
        if dur > 0.0 { pl.text } else { pl.dim },
    );
    pen.text(
        &right_t,
        &pen.f.small,
        rect(track_r + 12.0 * s, sy - 10.0 * s, (w - 8.0 * s).max(track_r + 14.0 * s), sy + 10.0 * s),
        pl.dim,
    );
    let seek_hot = p.hot == Some(Hit::Seek) || matches!(p.drag, Some((Hit::Seek, _)));
    let frac = if dur > 0.0 { t / dur } else { 0.0 };
    p.seek_track = slider(p, pen, pl, track_l, track_r, sy, frac, seek_hot && dur > 0.0, dur > 0.0);
    if dur > 0.0 {
        let tr = p.seek_track;
        let tw = (tr.right - tr.left).max(1.0);
        let amber = rgba(0.96, 0.62, 0.04, 0.92);
        if let Some(a) = p.loop_a {
            let ax = tr.left + tw * (a / dur).clamp(0.0, 1.0) as f32;
            if let Some(b) = p.loop_b {
                let bx = tr.left + tw * (b / dur).clamp(0.0, 1.0) as f32;
                let (x0, x1) = (ax.min(bx), ax.max(bx));
                pen.fill(rect(x0, tr.top - 1.0 * s, x1, tr.bottom + 1.0 * s), 2.0 * s, rgba(0.96, 0.62, 0.04, 0.55));
                pen.fill(rect(bx - 1.5 * s, sy - 6.0 * s, bx + 1.5 * s, sy + 6.0 * s), 1.5 * s, amber);
            }
            pen.fill(rect(ax - 1.5 * s, sy - 6.0 * s, ax + 1.5 * s, sy + 6.0 * s), 1.5 * s, amber);
        }
        p.hits.push((rect(tr.left - 8.0 * s, sy - 13.0 * s, tr.right + 8.0 * s, sy + 13.0 * s), Hit::Seek));
    }

    // Transport buttons, centered.
    let cy = top + 69.0 * s;
    let (bw, pw, gap) = (38.0 * s, 46.0 * s, 8.0 * s);
    let total = 4.0 * bw + pw + 4.0 * gap;
    // Keep the centred group clear of the right-hand buttons (mute, queue, full screen, more) on narrow windows.
    let right_w = 38.0 * s + 4.0 * bw;
    let mut x = ((w - total) / 2.0).min(w - total - right_w - 8.0 * s).max(16.0 * s);
    let group_l = x;
    let sq = |x: f32, size: f32| rect(x, cy - size / 2.0, x + size, cy + size / 2.0);
    let shuffle_c = if p.shuffle { pl.accent } else { pl.text };
    button(p, pen, pl, sq(x, bw), Hit::Shuffle, '\u{E8B1}', shuffle_c, true, p.shuffle);
    x += bw + gap;
    button(p, pen, pl, sq(x, bw), Hit::Prev, '\u{E892}', pl.text, has, false);
    x += bw + gap;
    let pr = sq(x, pw);
    let hot = has && p.hot == Some(Hit::Play);
    let pressed = hot && p.pressed == Some(Hit::Play);
    let pcx = x + pw / 2.0;
    if hot {
        pen.circle(pcx, cy, pw / 2.0 + 3.5 * s, rgba(pl.accent.r, pl.accent.g, pl.accent.b, 0.24));
    }
    let play_bg = if !has {
        pl.off
    } else if pressed {
        rgba(pl.accent.r * 0.85, pl.accent.g * 0.85, pl.accent.b * 0.85, 1.0)
    } else if hot {
        pl.accent_hover
    } else {
        pl.accent
    };
    pen.circle(pcx, cy, pw / 2.0, play_bg);
    if has {
        pen.circle_stroke(pcx, cy, pw / 2.0, rgba(1.0, 1.0, 1.0, 0.18), 1.0 * s);
    }
    let glyph_r = if p.playing {
        pr
    } else {
        rect(pr.left + 1.5 * s, pr.top, pr.right + 1.5 * s, pr.bottom)
    };
    pen.glyph(if p.playing { '\u{E769}' } else { '\u{E768}' }, &pen.f.icon_big, glyph_r, pl.accent_ink);
    if has {
        p.hits.push((pr, Hit::Play));
    }
    x += pw + gap;
    button(p, pen, pl, sq(x, bw), Hit::Next, '\u{E893}', pl.text, has, false);
    x += bw + gap;
    let (rg, rc) = match p.repeat {
        Repeat::Off => ('\u{E8EE}', pl.text),
        Repeat::All => ('\u{E8EE}', pl.accent),
        Repeat::One => ('\u{E8ED}', pl.accent),
    };
    button(p, pen, pl, sq(x, bw), Hit::Repeat, rg, rc, true, p.repeat != Repeat::Off);
    let group_r = x + bw;

    // Right side: volume cluster | divider | queue, full screen, more.
    let mut rx = w - 16.0 * s - bw;
    button(p, pen, pl, sq(rx, bw), Hit::More, '\u{E712}', pl.text, true, false);
    rx -= bw + 4.0 * s;
    button(p, pen, pl, sq(rx, bw), Hit::Full, if p.full { '\u{E73F}' } else { '\u{E740}' }, if p.full { pl.accent } else { pl.text }, true, p.full);
    rx -= bw + 4.0 * s;
    button(p, pen, pl, sq(rx, bw), Hit::Queue, '\u{E8FD}', if p.queue_open { pl.accent } else { pl.text }, true, p.queue_open);

    // Clean vertical divider between utility controls and volume cluster.
    let div_x = rx - 8.0 * s;
    pen.fill(rect(div_x, cy - 12.0 * s, div_x + 1.0 * s, cy + 12.0 * s), 0.0, pl.line);
    rx = div_x - 8.0 * s;

    let vol_w = 92.0 * s;
    let room = rx - group_r;
    if room > vol_w + bw + 24.0 * s {
        let vr = rx - 4.0 * s;
        let vl = vr - vol_w;
        let vhot = p.hot == Some(Hit::Volume) || matches!(p.drag, Some((Hit::Volume, _)));
        let vf = match p.drag {
            Some((Hit::Volume, f)) => f,
            _ if p.muted => 0.0,
            _ => p.volume,
        };
        p.vol_track = slider(p, pen, pl, vl, vr, cy, vf, vhot, true);
        p.hits.push((rect(vl - 8.0 * s, cy - 14.0 * s, vr + 8.0 * s, cy + 14.0 * s), Hit::Volume));
        rx = vl - 10.0 * s - bw;
    } else {
        rx -= bw;
        p.vol_track = D2D_RECT_F::default();
    }
    let vg = volume_glyph(p);
    button(p, pen, pl, sq(rx, bw), Hit::Mute, vg, if p.muted { pl.accent } else { pl.text }, true, p.muted);

    // Left side: art and what is playing.
    let lx = 16.0 * s;
    let left_max = group_l - 24.0 * s;
    if has && left_max - lx > 140.0 * s {
        let a = rect(lx, cy - 23.0 * s, lx + 46.0 * s, cy + 23.0 * s);
        match &p.art {
            Some(b) => pen.image(b, a, true),
            None => {
                pen.fill(a, 6.0 * s, pl.tile);
                pen.glyph(if p.has_video { '\u{E714}' } else { '\u{E8D6}' }, &pen.f.icon, a, pl.dim);
            }
        }
        pen.stroke(a, 6.0 * s, pl.line, 1.0 * s);
        if let Some(path) = p.current().map(str::to_string) {
            let tags = p.tags.get(&path).clone();
            let tl = lx + 58.0 * s;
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

/// Photos-inspired Media Library Home screen:
/// Top action bar, scrollable left sidebar (All Media, Videos, Music, Recently Played, Folders),
/// and a visual 16:9 card grid with async video/audio thumbnails and folder location labels.
fn empty(p: &mut Player, pen: &Pen, pl: &Pal, area: D2D_RECT_F) {
    let s = p.scale;
    let acc = crate::canvas::accent(p.dark);
    let on_acc = if p.dark { gray(0.05) } else { gray(1.0) };
    let cw = area.right - area.left;
    let ch = area.bottom - area.top;
    let bar_h = 52.0 * s;

    // Top Header Bar
    pen.fill(rect(area.left, area.top, area.right, area.top + bar_h), 0.0, pl.bar);
    pen.fill(rect(area.left, area.top + bar_h - 1.0, area.right, area.top + bar_h), 0.0, pl.line);

    let items = p.filtered_gallery_media();
    let (hdr_title, hdr_sub) = match p.lib_tab {
        super::MediaTab::All => (format!("All Media  \u{00B7}  {}", items.len()), String::new()),
        super::MediaTab::Videos => (format!("Videos  \u{00B7}  {}", items.len()), String::new()),
        super::MediaTab::Music => (format!("Music  \u{00B7}  {}", items.len()), String::new()),
        super::MediaTab::Recent => (format!("Recently Played  \u{00B7}  {}", items.len()), String::new()),
        super::MediaTab::Folder(fi) => p
            .lib_folders
            .get(fi)
            .map(|(n, fp, c)| (format!("{n}  \u{00B7}  {c}"), fp.clone()))
            .unwrap_or_else(|| ("Folder".into(), String::new())),
    };
    if hdr_sub.is_empty() {
        pen.text(&hdr_title, &pen.f.title, rect(area.left + 16.0 * s, area.top + 8.0 * s, area.left + 320.0 * s, area.top + bar_h - 8.0 * s), pl.text);
    } else {
        pen.text(&hdr_title, &pen.f.title, rect(area.left + 16.0 * s, area.top + 6.0 * s, area.left + 340.0 * s, area.top + 28.0 * s), pl.text);
        pen.text(crate::lang::keep(&hdr_sub), &pen.f.small, rect(area.left + 16.0 * s, area.top + 27.0 * s, area.left + 440.0 * s, area.top + bar_h - 4.0 * s), pl.dim);
    }

    // Top-right action buttons (leave clean room on far right for borderless caption buttons ─ □ ×).
    let btn_t = area.top + 9.0 * s;
    let btn_b = area.top + bar_h - 9.0 * s;
    let cap_reserve = if p.full { 14.0 * s } else { 150.0 * s };
    let mut rx = area.right - cap_reserve;

    let ref_w = 34.0 * s;
    let ref_r = rect(rx - ref_w, btn_t, rx, btn_b);
    let ref_hot = p.hot == Some(Hit::LibRefresh);
    pen.fill(ref_r, 6.0 * s, if ref_hot { pl.hover } else { pl.pill });
    pen.stroke(ref_r, 6.0 * s, if ref_hot { pl.border } else { pl.line }, 1.0 * s);
    pen.glyph('\u{E72C}', &pen.f.icon, ref_r, pl.text);
    p.hits.push((ref_r, Hit::LibRefresh));
    rx = ref_r.left - 8.0 * s;

    let addf_w = 108.0 * s;
    let addf_r = rect(rx - addf_w, btn_t, rx, btn_b);
    let addf_hot = p.hot == Some(Hit::LibAddFolder);
    pen.fill(addf_r, 6.0 * s, if addf_hot { pl.hover } else { pl.pill });
    pen.stroke(addf_r, 6.0 * s, if addf_hot { pl.border } else { pl.line }, 1.0 * s);
    pen.text("+ Add folder", &pen.f.center, addf_r, pl.text);
    p.hits.push((addf_r, Hit::LibAddFolder));
    rx = addf_r.left - 8.0 * s;

    let open_w = 96.0 * s;
    let open_r = rect(rx - open_w, btn_t, rx, btn_b);
    pen.fill(open_r, 6.0 * s, if p.hot == Some(Hit::OpenFile) { pl.accent_hover } else { pl.accent });
    pen.text("Open file", &pen.f.center, open_r, pl.accent_ink);
    p.hits.push((open_r, Hit::OpenFile));
    rx = open_r.left - 8.0 * s;

    if super::win::has_saved_queue() && rx > area.left + 320.0 * s {
        let res_w = 100.0 * s;
        let res_r = rect(rx - res_w, btn_t, rx, btn_b);
        let res_hot = p.hot == Some(Hit::ResumeLast);
        pen.fill(res_r, 6.0 * s, if res_hot { pl.hover } else { pl.pill });
        pen.stroke(res_r, 6.0 * s, if res_hot { pl.border } else { pl.line }, 1.0 * s);
        pen.text("Resume last", &pen.f.center, res_r, pl.text);
        p.hits.push((res_r, Hit::ResumeLast));
    }

    // Left scrollable sidebar (matching Photos Gallery)
    let side_w = if cw >= 620.0 * s { 210.0 * s } else { 0.0 };
    if side_w > 0.0 {
        let side_vp = rect(area.left, area.top + bar_h, area.left + side_w - 1.0, area.bottom);
        pen.fill(rect(area.left, area.top + bar_h, area.left + side_w, area.bottom), 0.0, pl.bar);
        pen.fill(rect(area.left + side_w - 1.0, area.top + bar_h, area.left + side_w, area.bottom), 0.0, pl.line);

        let all_n = p.lib_items.len();
        let vid_n = p.lib_items.iter().filter(|x| meta::is_video_type(x)).count();
        let mus_n = all_n.saturating_sub(vid_n);
        let rec_n = p.recent.len();
        let row_h = 34.0 * s;
        let static_tabs = [
            (super::MediaTab::All, '\u{EA69}', "All media", all_n),
            (super::MediaTab::Videos, '\u{E714}', "Videos", vid_n),
            (super::MediaTab::Music, '\u{E8D6}', "Music", mus_n),
            (super::MediaTab::Recent, '\u{E823}', "Recent", rec_n),
        ];

        let mut total_side_h = 12.0 * s + static_tabs.len() as f32 * (row_h + 3.0 * s) + 16.0 * s;
        if !p.lib_folders.is_empty() {
            total_side_h += 38.0 * s + p.lib_folders.len() as f32 * (row_h + 2.0 * s);
        }
        let side_vp_h = (ch - bar_h).max(1.0);
        p.lib_side_max_scroll = (total_side_h - side_vp_h).max(0.0);
        p.lib_side_scroll = p.lib_side_scroll.clamp(0.0, p.lib_side_max_scroll);

        pen.clip(side_vp);
        let mut sy = area.top + bar_h + 12.0 * s - p.lib_side_scroll;
        for (tab, g, lbl, cnt) in static_tabs {
            let r = rect(area.left + 10.0 * s, sy, area.left + side_w - 12.0 * s, sy + row_h);
            if r.bottom > side_vp.top && r.top < side_vp.bottom {
                let active = p.lib_tab == tab;
                let hit = Hit::LibTab(tab);
                if active {
                    pen.fill(r, 7.0 * s, rgba(acc.r, acc.g, acc.b, 0.18));
                    pen.fill(rect(r.left, r.top + 7.0 * s, r.left + 3.0 * s, r.bottom - 7.0 * s), 1.5 * s, acc);
                } else if p.hot == Some(hit) {
                    pen.fill(r, 7.0 * s, pl.hover);
                }
                pen.glyph(g, &pen.f.icon, rect(r.left + 8.0 * s, r.top, r.left + 32.0 * s, r.bottom), if active { acc } else { pl.text });
                pen.text(lbl, &pen.f.text, rect(r.left + 36.0 * s, r.top, r.right - 36.0 * s, r.bottom), if active { acc } else { pl.text });
                let cs = cnt.to_string();
                pen.text(&cs, &pen.f.small, rect(r.right - 34.0 * s, r.top, r.right - 6.0 * s, r.bottom), pl.dim);
                let vr = rect(r.left, r.top.max(side_vp.top), r.right, r.bottom.min(side_vp.bottom));
                if vr.bottom > vr.top {
                    p.hits.push((vr, hit));
                }
            }
            sy += row_h + 3.0 * s;
        }

        if !p.lib_folders.is_empty() {
            sy += 6.0 * s;
            pen.fill(rect(area.left + 16.0 * s, sy, area.left + side_w - 16.0 * s, sy + 1.0), 0.0, pl.line);
            sy += 10.0 * s;
            pen.text("Folders", &pen.f.small, rect(area.left + 16.0 * s, sy, area.left + side_w - 12.0 * s, sy + 18.0 * s), pl.dim);
            sy += 22.0 * s;
            let folders = p.lib_folders.clone();
            for (fi, (fname, _, cnt)) in folders.iter().enumerate() {
                let r = rect(area.left + 10.0 * s, sy, area.left + side_w - 12.0 * s, sy + row_h);
                if r.bottom > side_vp.top && r.top < side_vp.bottom {
                    let tab = super::MediaTab::Folder(fi);
                    let hit = Hit::LibTab(tab);
                    let active = p.lib_tab == tab;
                    if active {
                        pen.fill(r, 7.0 * s, rgba(acc.r, acc.g, acc.b, 0.18));
                        pen.fill(rect(r.left, r.top + 7.0 * s, r.left + 3.0 * s, r.bottom - 7.0 * s), 1.5 * s, acc);
                    } else if p.hot == Some(hit) {
                        pen.fill(r, 7.0 * s, pl.hover);
                    }
                    pen.glyph('\u{E8B7}', &pen.f.icon, rect(r.left + 8.0 * s, r.top, r.left + 32.0 * s, r.bottom), if active { acc } else { pl.dim });
                    pen.text(crate::lang::keep(fname), &pen.f.text, rect(r.left + 36.0 * s, r.top, r.right - 36.0 * s, r.bottom), if active { acc } else { pl.text });
                    let cs = cnt.to_string();
                    pen.text(&cs, &pen.f.small, rect(r.right - 34.0 * s, r.top, r.right - 6.0 * s, r.bottom), pl.dim);
                    let vr = rect(r.left, r.top.max(side_vp.top), r.right, r.bottom.min(side_vp.bottom));
                    if vr.bottom > vr.top {
                        p.hits.push((vr, hit));
                    }
                }
                sy += row_h + 2.0 * s;
            }
        }
        pen.unclip();

        if p.lib_side_max_scroll > 1.0 && side_vp_h > 16.0 * s {
            let track_h = (side_vp_h - 12.0 * s).max(1.0);
            let min_thumb = (24.0 * s).min(track_h);
            let thumb_h = (track_h * side_vp_h / total_side_h.max(side_vp_h)).clamp(min_thumb, track_h);
            let thumb_y = side_vp.top + 6.0 * s + (track_h - thumb_h) * (p.lib_side_scroll / p.lib_side_max_scroll);
            pen.fill(rect(side_vp.right - 5.0 * s, thumb_y, side_vp.right - 1.0 * s, thumb_y + thumb_h), 2.0 * s, pl.dim);
        }
    }

    // Main Visual Card Grid (with 16:9 Thumbnails & Folder Location)
    let vp = rect(area.left + side_w, area.top + bar_h, area.right, area.bottom);
    p.lib_rect = vp;
    let pad = 18.0 * s;
    let grid_w = (vp.right - vp.left - pad * 2.0 - 10.0 * s).max(180.0 * s);

    if items.is_empty() {
        let mx = (vp.left + vp.right) * 0.5;
        let cy = (vp.top + vp.bottom) * 0.5;
        let card_w = (470.0 * s).min((vp.right - vp.left - 32.0 * s).max(240.0 * s));
        let card_h = 228.0 * s;
        let card = rect(mx - card_w * 0.5, cy - card_h * 0.5, mx + card_w * 0.5, cy + card_h * 0.5);
        pen.fill(card, 12.0 * s, pl.panel);
        pen.stroke(card, 12.0 * s, pl.border, 1.0 * s);

        let badge = rect(mx - 28.0 * s, card.top + 22.0 * s, mx + 28.0 * s, card.top + 78.0 * s);
        pen.fill(badge, 14.0 * s, pl.accent_soft);
        pen.glyph(
            if p.lib_tab == super::MediaTab::Music { '\u{E8D6}' } else { '\u{E714}' },
            &pen.f.icon_big,
            badge,
            pl.accent,
        );

        let msg = if p.lib_tab == super::MediaTab::Recent {
            "No recently played files yet."
        } else {
            "Drop a video or audio file here, or add a media folder."
        };
        pen.text(msg, &pen.f.center, rect(card.left + 20.0 * s, card.top + 88.0 * s, card.right - 20.0 * s, card.top + 114.0 * s), pl.text);

        let b1 = rect(mx - 118.0 * s, card.top + 126.0 * s, mx - 6.0 * s, card.top + 160.0 * s);
        pen.fill(b1, 6.0 * s, if p.hot == Some(Hit::OpenFile) { pl.accent_hover } else { pl.accent });
        pen.text("Open file", &pen.f.center, b1, pl.accent_ink);
        p.hits.push((b1, Hit::OpenFile));

        let b2 = rect(mx + 6.0 * s, card.top + 126.0 * s, mx + 118.0 * s, card.top + 160.0 * s);
        let b2_hot = p.hot == Some(Hit::LibAddFolder);
        pen.fill(b2, 6.0 * s, if b2_hot { pl.hover } else { pl.pill });
        pen.stroke(b2, 6.0 * s, if b2_hot { pl.border } else { pl.line }, 1.0 * s);
        pen.text("+ Add folder", &pen.f.center, b2, pl.text);
        p.hits.push((b2, Hit::LibAddFolder));

        pen.fill(rect(card.left + 24.0 * s, card.bottom - 44.0 * s, card.right - 24.0 * s, card.bottom - 43.0 * s), 0.0, pl.line);
        pen.text(
            "Ctrl+O Open  \u{00B7}  Space Play/Pause  \u{00B7}  M Mute  \u{00B7}  F11 Full screen",
            &pen.f.center,
            rect(card.left + 16.0 * s, card.bottom - 38.0 * s, card.right - 16.0 * s, card.bottom - 12.0 * s),
            pl.dim,
        );
        p.lib_grid_max_scroll = 0.0;
        return;
    }

    // Music & Audio tab: compact 46 DIP track rows with album art, folder subtitle, duration & + Queue.
    if p.lib_tab == super::MediaTab::Music {
        let row_h = 46.0 * s;
        let gap_r = 4.0 * s;
        let total_h = pad * 2.0 + items.len() as f32 * (row_h + gap_r);
        let vp_h = (vp.bottom - vp.top).max(1.0);
        p.lib_grid_max_scroll = (total_h - vp_h).max(0.0);
        p.lib_scroll = p.lib_scroll.clamp(0.0, p.lib_grid_max_scroll);

        let mut need_thumbs: Vec<String> = Vec::new();
        let (mx, my) = p.mouse;
        pen.clip(vp);
        for (slot, (opt_li, path)) in items.iter().enumerate() {
            let ry = vp.top + pad + slot as f32 * (row_h + gap_r) - p.lib_scroll;
            let row_r = rect(vp.left + pad, ry, vp.right - pad - 10.0 * s, ry + row_h);
            let in_prefetch = row_r.bottom >= vp.top - row_h * 4.0 && row_r.top <= vp.bottom + row_h * 4.0;
            if in_prefetch && need_thumbs.len() < 24 {
                if !p.lib_thumbs.contains_key(path)
                    && !p.lib_thumbs_requested.contains(path)
                    && !p.lib_thumbs_failed.contains(path)
                {
                    p.lib_thumbs_requested.insert(path.clone());
                    need_thumbs.push(path.clone());
                }
            }
            if row_r.bottom < vp.top || row_r.top > vp.bottom {
                continue;
            }
            let hovered = mx >= row_r.left && mx < row_r.right && my >= row_r.top.max(vp.top) && my < row_r.bottom.min(vp.bottom);
            let hit = if let Some(li) = opt_li { Hit::LibRow(*li) } else { Hit::Recent(slot) };
            pen.fill(row_r, 7.0 * s, if hovered { pl.hover } else { pl.panel });

            let art_s = 34.0 * s;
            let art_r = rect(row_r.left + 8.0 * s, row_r.top + (row_h - art_s) * 0.5, row_r.left + 8.0 * s + art_s, row_r.top + (row_h + art_s) * 0.5);
            pen.fill(art_r, 5.0 * s, pl.tile);
            if let Some(tb) = p.lib_thumbs.get(path) {
                pen.image(tb, art_r, true);
            } else {
                pen.glyph('\u{E8D6}', &pen.f.icon, art_r, acc);
            }

            let right_lim = row_r.right - 134.0 * s;
            let name = meta::name_of(path).to_string();
            let folder = std::path::Path::new(path)
                .parent()
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let tags = p.tags.get(path).clone();
            let sub = if !tags.artist.is_empty() {
                tags.artist.clone()
            } else if !folder.is_empty() {
                folder
            } else {
                "Audio".into()
            };
            pen.text(crate::lang::keep(&name), &pen.f.text, rect(art_r.right + 12.0 * s, row_r.top + 5.0 * s, right_lim, row_r.top + 24.0 * s), pl.text);
            pen.text(crate::lang::keep(&sub), &pen.f.small, rect(art_r.right + 12.0 * s, row_r.top + 23.0 * s, right_lim, row_r.bottom - 4.0 * s), pl.dim);

            if tags.duration > 0.5 {
                let ds = clock(tags.duration);
                pen.text(&ds, &pen.f.small, rect(right_lim + 6.0 * s, row_r.top, row_r.right - 78.0 * s, row_r.bottom), pl.dim);
            }

            let vis_row = rect(row_r.left, row_r.top.max(vp.top), row_r.right, row_r.bottom.min(vp.bottom));
            if vis_row.bottom > vis_row.top {
                p.hits.push((vis_row, hit));
            }
            if let Some(li) = opt_li {
                let add_r = rect(row_r.right - 72.0 * s, row_r.top + 10.0 * s, row_r.right - 8.0 * s, row_r.bottom - 10.0 * s);
                let add_hot = p.hot == Some(Hit::LibAdd(*li));
                pen.fill(add_r, 6.0 * s, if add_hot { acc } else if hovered { pl.bg } else { pl.tile });
                pen.text("+ Queue", &pen.f.center, add_r, if add_hot { on_acc } else { pl.text });
                let vis_add = rect(add_r.left, add_r.top.max(vp.top), add_r.right, add_r.bottom.min(vp.bottom));
                if vis_add.bottom > vis_add.top {
                    p.hits.push((vis_add, Hit::LibAdd(*li)));
                }
            }
        }
        pen.unclip();

        if p.lib_grid_max_scroll > 1.0 && vp_h > 16.0 * s {
            let track_h = (vp_h - 12.0 * s).max(1.0);
            let min_thumb = (28.0 * s).min(track_h);
            let thumb_h_s = (track_h * vp_h / total_h.max(vp_h)).clamp(min_thumb, track_h);
            let thumb_y = vp.top + 6.0 * s + (track_h - thumb_h_s) * (p.lib_scroll / p.lib_grid_max_scroll);
            pen.fill(rect(vp.right - 8.0 * s, thumb_y, vp.right - 3.0 * s, thumb_y + thumb_h_s), 2.5 * s, pl.dim);
        }
        if !need_thumbs.is_empty() {
            super::extras::enqueue_thumbs(p.hwnd, need_thumbs);
        }
        return;
    }

    let gap = 14.0 * s;
    let cols = ((grid_w + gap) / (228.0 * s)).floor().clamp(2.0, 6.0) as usize;
    let card_w = ((grid_w - gap * (cols - 1) as f32) / cols as f32).floor().max(150.0 * s);
    let thumb_h = (card_w * 9.0 / 16.0).round();
    let meta_h = 52.0 * s;
    let card_h = thumb_h + meta_h;
    let rows = (items.len() + cols - 1) / cols;
    let total_h = pad * 2.0 + rows as f32 * (card_h + gap);
    let vp_h = (vp.bottom - vp.top).max(1.0);
    p.lib_grid_max_scroll = (total_h - vp_h).max(0.0);
    p.lib_scroll = p.lib_scroll.clamp(0.0, p.lib_grid_max_scroll);

    let mut need_thumbs: Vec<String> = Vec::new();
    let (mx, my) = p.mouse;

    pen.clip(vp);
    for (slot, (opt_li, path)) in items.iter().enumerate() {
        let r_idx = slot / cols;
        let c_idx = slot % cols;
        let cx = vp.left + pad + c_idx as f32 * (card_w + gap);
        let cy = vp.top + pad + r_idx as f32 * (card_h + gap) - p.lib_scroll;
        let card_r = rect(cx, cy, cx + card_w, cy + card_h);

        let in_prefetch = card_r.bottom >= vp.top - card_h * 1.5 && card_r.top <= vp.bottom + card_h * 1.5;
        if in_prefetch && need_thumbs.len() < 24 {
            if !p.lib_thumbs.contains_key(path)
                && !p.lib_thumbs_requested.contains(path)
                && !p.lib_thumbs_failed.contains(path)
            {
                p.lib_thumbs_requested.insert(path.clone());
                need_thumbs.push(path.clone());
            }
        }
        if card_r.bottom < vp.top || card_r.top > vp.bottom {
            continue;
        }

        let is_vid = meta::is_video_type(path);
        let hovered = mx >= card_r.left && mx < card_r.right && my >= card_r.top.max(vp.top) && my < card_r.bottom.min(vp.bottom);
        let hit = if let Some(li) = opt_li {
            Hit::LibRow(*li)
        } else {
            Hit::Recent(slot)
        };

        // Card background
        pen.fill(card_r, 8.0 * s, if hovered { pl.hover } else { pl.panel });

        // 16:9 Thumbnail box
        let thumb_r = rect(card_r.left + 1.0, card_r.top + 1.0, card_r.right - 1.0, card_r.top + thumb_h);
        pen.fill(thumb_r, 7.0 * s, pl.tile);
        if let Some(tb) = p.lib_thumbs.get(path) {
            pen.image(tb, thumb_r, true);
        } else {
            pen.glyph(if is_vid { '\u{E714}' } else { '\u{E8D6}' }, &pen.f.icon_huge, thumb_r, if is_vid { acc } else { pl.dim });
        }

        // Format pill badge (top-left) + Duration pill badge (bottom-right)
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_uppercase())
            .unwrap_or_else(|| if is_vid { "VID".into() } else { "AUD".into() });
        let badge_w = (p.gpu.text_w(&ext, &pen.f.small) + 14.0 * s).clamp(36.0 * s, 68.0 * s);
        let badge_r = rect(thumb_r.left + 8.0 * s, thumb_r.top + 8.0 * s, thumb_r.left + 8.0 * s + badge_w, thumb_r.top + 28.0 * s);
        pen.fill(badge_r, 5.0 * s, rgba(0.0, 0.0, 0.0, 0.65));
        pen.text(&ext, &pen.f.center, badge_r, gray(1.0));

        let dur_sec = p.tags.get(path).duration;
        if dur_sec > 0.5 {
            let ds = clock(dur_sec);
            let dw = (p.gpu.text_w(&ds, &pen.f.small) + 14.0 * s).clamp(38.0 * s, 72.0 * s);
            let dr = rect(thumb_r.right - dw - 8.0 * s, thumb_r.bottom - 26.0 * s, thumb_r.right - 8.0 * s, thumb_r.bottom - 8.0 * s);
            pen.fill(dr, 5.0 * s, rgba(0.0, 0.0, 0.0, 0.72));
            pen.text(&ds, &pen.f.center, dr, gray(1.0));
        }

        // Hover Play center overlay
        if hovered {
            let pcx = (thumb_r.left + thumb_r.right) * 0.5;
            let pcy = (thumb_r.top + thumb_r.bottom) * 0.5;
            pen.circle(pcx, pcy, 20.0 * s, rgba(0.0, 0.0, 0.0, 0.68));
            pen.glyph('\u{E768}', &pen.f.icon_big, rect(pcx - 16.0 * s, pcy - 16.0 * s, pcx + 18.0 * s, pcy + 16.0 * s), gray(1.0));
        }

        // Metadata footer: Title + Source Folder Location
        let name = meta::name_of(path).to_string();
        let folder = std::path::Path::new(path)
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let meta_top = card_r.top + thumb_h + 6.0 * s;
        pen.text(
            crate::lang::keep(&name),
            &pen.f.text,
            rect(card_r.left + 10.0 * s, meta_top, card_r.right - 10.0 * s, meta_top + 20.0 * s),
            pl.text,
        );
        let sub = if folder.is_empty() {
            if is_vid { "Video".to_string() } else { "Audio".to_string() }
        } else {
            format!("{} \u{00B7} {folder}", if is_vid { "Video" } else { "Audio" })
        };
        pen.text(
            crate::lang::keep(&sub),
            &pen.f.small,
            rect(card_r.left + 10.0 * s, meta_top + 21.0 * s, card_r.right - 10.0 * s, card_r.bottom - 4.0 * s),
            pl.dim,
        );

        let vis_card = rect(card_r.left, card_r.top.max(vp.top), card_r.right, card_r.bottom.min(vp.bottom));
        if vis_card.bottom > vis_card.top {
            p.hits.push((vis_card, hit));
        }

        // Quick + Queue button on hover (top-right of thumbnail)
        if let Some(li) = opt_li {
            if hovered {
                let add_r = rect(thumb_r.right - 74.0 * s, thumb_r.top + 8.0 * s, thumb_r.right - 8.0 * s, thumb_r.top + 30.0 * s);
                let add_hot = p.hot == Some(Hit::LibAdd(*li));
                pen.fill(add_r, 5.0 * s, if add_hot { acc } else { rgba(0.0, 0.0, 0.0, 0.70) });
                pen.text("+ Queue", &pen.f.center, add_r, if add_hot { on_acc } else { gray(1.0) });
                let vis_add = rect(add_r.left, add_r.top.max(vp.top), add_r.right, add_r.bottom.min(vp.bottom));
                if vis_add.bottom > vis_add.top {
                    p.hits.push((vis_add, Hit::LibAdd(*li)));
                }
            }
        }
    }
    pen.unclip();

    if p.lib_grid_max_scroll > 1.0 && vp_h > 16.0 * s {
        let track_h = (vp_h - 12.0 * s).max(1.0);
        let min_thumb = (28.0 * s).min(track_h);
        let thumb_h_s = (track_h * vp_h / total_h.max(vp_h)).clamp(min_thumb, track_h);
        let thumb_y = vp.top + 6.0 * s + (track_h - thumb_h_s) * (p.lib_scroll / p.lib_grid_max_scroll);
        pen.fill(rect(vp.right - 8.0 * s, thumb_y, vp.right - 3.0 * s, thumb_y + thumb_h_s), 2.5 * s, pl.dim);
    }

    if !need_thumbs.is_empty() {
        super::extras::enqueue_thumbs(p.hwnd, need_thumbs);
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
            pen.fill(a, 10.0 * s, pl.tile);
            pen.glyph('\u{E8D6}', &pen.f.icon_huge, a, pl.dim);
        }
    }
    pen.stroke(a, 10.0 * s, pl.border, 1.0 * s);
    let ty = a.bottom + 24.0 * s;
    pen.text(crate::lang::keep(&tags.title), &pen.f.big_title, rect(area.left + 24.0 * s, ty, area.right - 24.0 * s, ty + 40.0 * s), pl.text);
    pen.text(crate::lang::keep(&tags.line2()), &pen.f.center, rect(area.left + 24.0 * s, ty + 40.0 * s, area.right - 24.0 * s, ty + 64.0 * s), pl.dim);
    if area.bottom - (ty + 68.0 * s) >= 34.0 * s {
        pen.text(
            "Space Play/Pause  \u{00B7}  Left/Right Seek  \u{00B7}  M Mute  \u{00B7}  Ctrl+Q Queue",
            &pen.f.center,
            rect(area.left + 24.0 * s, area.bottom - 30.0 * s, area.right - 24.0 * s, area.bottom - 10.0 * s),
            pl.off,
        );
    }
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
    let acc = crate::canvas::accent(dark);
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
    let acc = crate::canvas::accent(dark);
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
    pen.fill(r, 6.0 * s, pl.float);
    pen.stroke(r, 6.0 * s, pl.border, 1.0 * s);
    pen.text(text, &pen.f.small, rect(r.left + 10.0 * s, r.top, r.right, r.bottom), pl.text);
}

pub fn paint(p: &mut Player) {
    let s = p.scale;
    p.gpu.ensure_fmts(s);
    if p.gpu.begin().is_none() {
        p.gpu.check();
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
    uia::begin();
    let qw = if p.queue_open || p.lib_open { QUEUE_W * s } else { 0.0 };
    let content_w = (w - qw).max(1.0);
    if video {
        // Whatever the window is drawn for, it shows the newest picture: moving the mouse never holds the video up.
        if p.playing {
            p.take_frame();
        }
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
        if !p.mini {
            let back_r = rect(14.0 * s, 12.0 * s, 108.0 * s, 44.0 * s);
            pen.fill(back_r, 6.0 * s, if p.hot == Some(Hit::BackToLibrary) { pl.hover } else { pl.panel });
            pen.glyph('\u{E72B}', &pen.f.icon, rect(back_r.left + 6.0 * s, back_r.top, back_r.left + 28.0 * s, back_r.bottom), pl.text);
            pen.text("Library", &pen.f.text, rect(back_r.left + 30.0 * s, back_r.top, back_r.right - 6.0 * s, back_r.bottom), pl.text);
            p.hits.push((back_r, Hit::BackToLibrary));
        }
    } else if bar_on {
        if let Some(path) = p.current().map(str::to_string) {
            let title = p.tags.get(&path).title.clone();
            pen.vgrad(rect(0.0, 0.0, w, 72.0 * s), rgba(0.0, 0.0, 0.0, 0.52), rgba(0.0, 0.0, 0.0, 0.0));
            let back_r = rect(14.0 * s, 12.0 * s, 112.0 * s, 44.0 * s);
            pen.fill(
                back_r,
                8.0 * s,
                if p.hot == Some(Hit::BackToLibrary) {
                    rgba(0.14, 0.16, 0.24, 0.84)
                } else {
                    rgba(0.08, 0.10, 0.16, 0.62)
                },
            );
            pen.glyph('\u{E72B}', &pen.f.icon, rect(back_r.left + 8.0 * s, back_r.top, back_r.left + 30.0 * s, back_r.bottom), gray(1.0));
            pen.text("Library", &pen.f.text, rect(back_r.left + 32.0 * s, back_r.top, back_r.right - 8.0 * s, back_r.bottom), gray(1.0));
            p.hits.push((back_r, Hit::BackToLibrary));
            pen.text(crate::lang::keep(&title), &f.title, rect(126.0 * s, 14.0 * s, (area.right - 154.0 * s).max(160.0 * s), 42.0 * s), pl.text);
        }
    }
    if p.subs_on && !p.subs.is_empty() && !p.queue.is_empty() && !p.mini {
        if let Some(sub) = super::extras::active_subtitles_joined(&p.subs, (p.time() + p.sub_offset).max(0.0)) {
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
        bar(p, &pen, &pl, w, h, video);
    }
    // Unified AetherRS Settings-style vector caption buttons (─ □ ×) from `aether-ui`:
    // always drawn on top of Library/Audio/Video HUD (hidden 100% when video HUD fades).
    if !p.full && (!video || bar_on || p.lib_open || p.queue_open) {
        use aether_ui::caption::{
            draw_caption_buttons_d2d, CaptionButton, CaptionRects, D2DCaptionStyle, CAPTION_TITLE_H,
        };
        use aether_ui::Color as UiColor;
        use windows::core::Interface;
        use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;

        let cap_rects = CaptionRects::top_right(w, 0.0, CAPTION_TITLE_H * s, s);
        let is_max = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(p.hwnd) }.as_bool();
        let over_video = video && !p.lib_open && !p.queue_open;
        let hot = match p.hot {
            Some(Hit::CapMin) => Some(CaptionButton::Min),
            Some(Hit::CapMax) => Some(CaptionButton::Max),
            Some(Hit::CapClose) => Some(CaptionButton::Close),
            _ => None,
        };
        let fg = if over_video {
            UiColor::rgb(255, 255, 255)
        } else {
            UiColor::new(pl.text.r, pl.text.g, pl.text.b, pl.text.a)
        };
        let hover_bg = if over_video {
            UiColor::new(1.0, 1.0, 1.0, 0.14)
        } else {
            UiColor::new(pl.hover.r, pl.hover.g, pl.hover.b, pl.hover.a)
        };
        if let Ok(rt) = pen.dc.cast::<ID2D1RenderTarget>() {
            draw_caption_buttons_d2d(
                &rt,
                pen.br,
                cap_rects,
                D2DCaptionStyle {
                    scale: s,
                    maximized: is_max,
                    hot,
                    active: true,
                    opacity: 1.0,
                    hover_bg,
                    fg,
                    fg_inactive: fg.with_alpha(0.6),
                },
            );
        }
        let to_d2d = |r: aether_ui::Rect| rect(r.x, r.y, r.right(), r.bottom());
        p.hits.push((to_d2d(cap_rects.min), Hit::CapMin));
        p.hits.push((to_d2d(cap_rects.max), Hit::CapMax));
        p.hits.push((to_d2d(cap_rects.close), Hit::CapClose));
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
        pen.fill(r, 8.0 * s, pl.float);
        pen.stroke(r, 8.0 * s, pl.border, 1.0 * s);
        pen.text(&t, &f.center, r, pl.text);
    }
    if let Some(at) = uia::offer(p.hwnd, 0.0, 1.0, || places(p)) {
        aether_ui::focus::draw_focus_frame_d2d(&dc, &br, at, s);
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
