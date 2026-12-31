//! Widgets on the taskbar: song, weather, next event, load of the PC.

use crate::widget_logic as wl;
use crate::bar::{
    FLY, ITEMS, IT_BIN, IT_DESKTOP, IT_EVENT, IT_MUSIC, IT_SPEED, IT_STAT, IT_TIMER, IT_WEATHER, NITEMS, PILLS, PN_CAL,
};
use crate::bar_fields::Look;
use crate::bar_plan::Part;
use crate::drawing::{TF_GLYPH, TF_GLYPH_SM, TF_SS, TF_TRAY, TF_XS, fill_rr, glyph, measure_number, measure_text, mix_c, text, text_number};
use crate::media::{MEDIA, draw_art, media_cmd, media_has_art, media_source_name};
use crate::prefs::{BAR_ON, ini_write, look, look_on};
use crate::prelude::*;
use crate::programs::APPS;
use crate::session::DESK;
use crate::sys_metrics::{CPU, RAM};
use crate::theme::PALETTE;
use crate::win::{sf, w12_invalidate};
use super::calls::{bar_on, relayout, side_of, tray_w};
use super::face_online::sky_icon;
use super::feeds::{Feed, Weather, extra, feed_want};
use super::kit::{ORANGE, TEAL, VIOLET, col, disc};
use super::moving::wg_is_edit_mode;
use super::online::weather_city;
use super::refresh::second_timer;
use super::samples::hist;
use super::ink::on_accent;

/// Faces (`Look::Face`) of the Adaptive Taskbar Smart Widget Slot (Smart Stack).
/// 0=Weather, 1=CPU/RAM, 2=Network Speed, 3=Next Event, 4=Focus Timer, 5=Now Playing.
/// Active-face-only efficiency: only the currently displayed face reads/fetches data (0% work for inactive faces).
const SMART_STACK_FACES: i32 = 6;

fn smart_stack_cycle(delta: i8) {
    let next = (look(Look::Face) + i32::from(delta)).rem_euclid(SMART_STACK_FACES);
    crate::prefs::look_set(Look::Face, next);
    ini_write("shell", "stackface", &next.to_string()); // it is still there tomorrow
    bar_widget_repaint(IT_WEATHER);
}

/// Repaint the part of the taskbar that holds this item.
pub(super) fn bar_widget_repaint(ty: i32) {
    let pill = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).find(|i| i.ty == ty).map(|i| i.pill);
    let h = pill.and_then(|p| PILLS.borrow().get(usize::try_from(p).ok()?).map(|p| p.h));
    if let Some(h) = h.filter(|h| !h.0.is_null()) {
        w12_invalidate(h, None, false);
    }
}

fn bar_weather() -> Option<Weather> {
    let city = weather_city()?;
    extra().weather.clone().filter(|w| w.city == city.name)
}

/// Title and artist of what is playing; empty when nothing is.
fn bar_song() -> (String, String) {
    let m = MEDIA.borrow();
    let s = |b: &[u16]| from_wide(&b[..b.iter().position(|&x| x == 0).unwrap_or(b.len())]);
    if m.has { (s(&m.title), s(&m.artist)) } else { Default::default() }
}

/// Title and "in 20 min" of the event that comes next, within three hours.
fn bar_event() -> Option<(String, String)> {
    crate::calendar_sync::next_imminent().map(|(e, min)| (e.title.clone(), crate::lang::tr(&wl::until_text(min)).into_owned()))
}

fn bar_title_w(t: &str) -> f32 {
    measure_text(t, TF_XS.borrow().as_ref()).min(sf(look(Look::EventLen) as f32)).ceil()
}

/// Live interpolated `(pos_s, dur_s, pos_ms_now, frac)` for the active GSMTC media session.
fn media_live_timing() -> (i32, i32, i64, f32) {
    let m = MEDIA.borrow();
    let span = m.tl_end - m.tl_start;
    let dur_s = if m.has && span > 10_000_000 { (span / 10_000_000) as i32 } else { 0 };
    let mut ps = (m.tl_pos - m.tl_start) as f64 / 1e7;
    if m.status == 4 && m.tl_upd > 0 {
        let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
        let now_ft = (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64;
        let el = (now_ft - m.tl_upd) as f64 / 1e7;
        if el > 0.0 && el < 6.0 * 3600.0 {
            ps += el;
        }
    }
    let clamped_s = if dur_s > 0 { ps.clamp(0.0, dur_s as f64) } else { ps.max(0.0) };
    let pos_ms_now = (clamped_s * 1000.0) as i64;
    let pos_s = clamped_s as i32;
    let frac = if dur_s > 0 { (clamped_s as f32 / dur_s as f32).clamp(0.0, 1.0) } else { 0.0 };
    (pos_s, dur_s, pos_ms_now, frac)
}

fn bar_fmt_dur(sec: i32) -> String {
    let s = sec.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Item and width of the parts that change by themselves. While the desktop is being arranged they are always there,
/// so they can be moved.
pub fn bar_live_part(p: Part) -> Option<(i32, f32)> {
    let editing = wg_is_edit_mode();
    let event = (p == Part::Event).then(bar_event).flatten(); // in the chosen language
    let _own = crate::lang::raw(); // titles are not translated
    match p {
        Part::Speed => Some((IT_SPEED, tray_w() * 0.7 + measure_number("888.8 MB/s", TF_XS.borrow().as_ref()) + sf(8.0))),
        Part::Timer => Some((IT_TIMER, tray_w() + measure_number("88:88", TF_TRAY.borrow().as_ref()) + sf(8.0))),
        Part::Music => {
            let (title, artist) = bar_song();
            if !editing && title.is_empty() {
                return None;
            }
            if title.is_empty() {
                return Some((IT_MUSIC, tray_w() + sf(64.0)));
            }
            let has_art = media_has_art() && look_on(Look::SongArt);
            let left_pad = if has_art { sf(38.0) } else { sf(10.0) };
            let most = sf(look(Look::SongLen) as f32);
            let (pos_s, dur_s, _, _) = media_live_timing();
            let title_w = measure_text(&title, TF_XS.borrow().as_ref()).min(most - sf(14.0)).ceil();
            let sub_s = if !look_on(Look::SongArtist) { String::new() } else if !artist.is_empty() { artist } else { media_source_name(24) };
            let sub_w = if sub_s.is_empty() {
                0.0
            } else {
                measure_text(&sub_s, TF_XS.borrow().as_ref()).min(sf(96.0)).ceil()
            };
            let timed = dur_s > 0 && look_on(Look::SongTime);
            let time_w = if timed {
                let ts = format!("{} / {}", bar_fmt_dur(pos_s), bar_fmt_dur(dur_s));
                measure_text(&ts, TF_XS.borrow().as_ref()).ceil() + if sub_w > 0.0 { sf(10.0) } else { 0.0 }
            } else {
                0.0
            };
            let row2_w = (sub_w + time_w).min(most - sf(4.0));
            let least = sf(if timed { 116.0 } else { 48.0 }).min(most);
            let body_w = title_w.max(row2_w).clamp(least, most);
            Some((IT_MUSIC, left_pad + body_w + sf(10.0) + song_keys_w()))
        }
        Part::Event => {
            if event.is_none() && !editing {
                return None;
            }
            let w = event.map_or(sf(56.0), |(t, when)| if look_on(Look::EventWhen) { bar_title_w(&t).max(bar_title_w(&when)) } else { bar_title_w(&t) });
            Some((IT_EVENT, tray_w() + w + sf(8.0)))
        }
        _ => None,
    }
}

/// One of the three buttons beside a song.
const SONG_KEY: f32 = 24.0;

/// Room for previous, play, and next at the right of the song.
fn song_keys_w() -> f32 {
    if look_on(Look::SongKeys) { sf(SONG_KEY * 3.0 + 4.0) } else { 0.0 }
}

/// Which button of the song is under the mouse: previous, play, next. `mid` = the middle of the part on the screen.
fn song_key_at(mid: i32) -> Option<i32> {
    if !look_on(Look::SongKeys) || bar_song().0.is_empty() {
        return None;
    }
    let w = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).find(|i| i.ty == IT_MUSIC && side_of(i.pill) == 0).map(|i| i.w)?;
    let mut c = POINT::default();
    // SAFETY: a local value.
    unsafe { GetCursorPos(&mut c) }.ok()?;
    let x = (c.x - mid) as f32 + w / 2.0 - (w - song_keys_w());
    (x >= 0.0).then(|| ((x / sf(SONG_KEY)) as i32).min(2))
}

/// Name of the app in front; on the empty desktop that is the desktop itself.
fn bar_app() -> String {
    static LAST: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
    let now = APPS.borrow().iter().find(|a| a.fg && !a.name.is_empty()).map(|a| a.name.clone());
    if let Some(n) = now {
        *LAST.borrow_mut() = n.clone();
        return n;
    }
    // Start, a panel, or the shelf is in front for a moment: the app is still the one that is meant.
    // SAFETY: a question without data.
    let fg = unsafe { GetForegroundWindow() };
    if !fg.0.is_null() && fg != DESK.get() && crate::window_identity::is_our_window(fg) && !LAST.borrow().is_empty() {
        return LAST.borrow().clone();
    }
    crate::lang::tr("Desktop").into_owned()
}

pub fn bar_app_w() -> f32 {
    let name = bar_app();
    let _own = crate::lang::raw();
    measure_text(&name, TF_SS.borrow().as_ref()).min(sf(look(Look::TitleLen) as f32)).ceil() + sf(22.0)
}

/// Another app is in front.
pub fn bar_app_tick() {
    static SHOWN: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
    if !bar_here() || !bar_on(Part::Title) {
        return;
    }
    let now = bar_app();
    if *SHOWN.borrow() != now {
        *SHOWN.borrow_mut() = now;
        relayout();
        bar_widget_repaint(crate::bar::IT_TITLE);
    }
}

pub fn bar_live(p: Part) -> bool {
    BAR_ON.get() & p.bit() != 0 && bar_here()
}

/// The standalone widget host has no taskbar.
pub(super) fn bar_here() -> bool {
    !FLY.get().0.is_null()
}

/// Once a minute: the next event comes closer, begins, or a new one takes its place.
pub(super) fn bar_event_tick() {
    static SHOWN: SyncCell<RefCell<Option<(String, String)>>> = SyncCell::new(RefCell::new(None));
    if !bar_live(Part::Event) {
        return;
    }
    let now = bar_event();
    let same = *SHOWN.borrow() == now;
    if !same {
        *SHOWN.borrow_mut() = now;
        relayout();
    }
}

/// Processor and memory, or only the chosen one: name, percent, and the top of its row. `d` = height of a row.
fn stat_rows(cy: f32, d: f32) -> Vec<(&'static str, f32, f32)> {
    let all = [("CPU", CPU.get()), ("RAM", RAM.get())];
    match look(Look::StatWhich) {
        n @ 1..=2 => vec![(all[n as usize - 1].0, all[n as usize - 1].1, cy - sf(d / 2.0))],
        _ => vec![(all[0].0, all[0].1, cy - sf(d)), (all[1].0, all[1].1, cy)],
    }
}

/// The same for down and up: which history, sign, color, and the top of its row.
fn speed_rows(cy: f32, d: f32) -> Vec<(usize, u16, u32, f32)> {
    let (down, up) = ((3, 0xE74B, TEAL), (4, 0xE74A, VIOLET));
    let one = |r: (usize, u16, u32), top: f32| (r.0, r.1, r.2, top);
    match look(Look::Speed) {
        1 => vec![one(down, cy - sf(d / 2.0))],
        2 => vec![one(up, cy - sf(d / 2.0))],
        _ => vec![one(down, cy - sf(d)), one(up, cy)],
    }
}

pub fn bar_widget_draw(ty: i32, x: f32, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let (music, clear) = (crate::lang::tr("Music"), crate::lang::tr("All clear"));
    let event = (ty == IT_EVENT).then(bar_event).flatten();
    let _own = crate::lang::raw(); // numbers, names, and titles
    let (ic, cy) = (tray_w(), (h / 2.0).round());
    let small = || TF_XS.borrow();
    let mark = |g: u16| glyph(g, TF_GLYPH.borrow().as_ref(), (x + ic / 2.0).round(), cy, sf(16.0), pal.glyph, 1.0);
    match ty {
        IT_STAT => {
            let (l, r) = (x + sf(8.0), x + w - sf(8.0));
            for (name, v, top) in stat_rows(cy, 14.0) {
                let hot = v >= 90.0;
                text(name, small().as_ref(), l, top, r, top + sf(14.0), pal.sub, 1.0);
                if look(Look::StatForm) == 1 {
                    let (from, y, d) = (l + measure_text("RAM", small().as_ref()) + sf(6.0), top + sf(8.0), sf(4.0));
                    fill_rr(from, y - d / 2.0, r, y + d / 2.0, d / 2.0, pal.track, 1.0);
                    let to = from + (r - from) * (v / 100.0).clamp(0.0, 1.0);
                    if to > from + 1.0 {
                        fill_rr(from, y - d / 2.0, to.max(from + d), y + d / 2.0, d / 2.0, if hot { col(ORANGE) } else { pal.accent }, 1.0);
                    }
                    continue;
                }
                let t = if v < 0.0 { "\u{2013}".to_string() } else { format!("{v:.0}%") };
                let tw = measure_number(&t, small().as_ref());
                text_number(&t, small().as_ref(), r - tw - 1.0, top, r + sf(2.0), top + sf(14.0), if hot { col(ORANGE) } else { pal.text });
            }
        }
        IT_SPEED => {
            let gx = x + ic * 0.35 + sf(2.0);
            for (n, g, tint, top) in speed_rows(cy, 14.0) {
                let t = hist(n).last().map_or("\u{2013}".to_string(), |b| wl::speed_text(*b));
                glyph(g, TF_GLYPH_SM.borrow().as_ref(), gx, top + sf(7.0), sf(6.0), col(tint), 1.0);
                text_number(&t, small().as_ref(), x + ic * 0.7 + sf(3.0), top, x + w, top + sf(14.0), pal.text);
            }
        }
        IT_TIMER => {
            let (st, left, _) = crate::hooks::focus_view();
            mark(if st == 1 { 0xE769 } else { 0xE916 });
            text_number(&format!("{}:{:02}", left / 60, left % 60), TF_TRAY.borrow().as_ref(), x + ic, 0.0, x + w, h, if st == 1 { pal.accent_ink } else { pal.text });
        }
        IT_MUSIC => {
            let (title, artist) = bar_song();
            let playing = MEDIA.borrow().status == 4;
            let (pos_s, dur_s, _, frac) = media_live_timing();
            if title.is_empty() {
                mark(0xE8D6);
                let (l, r) = (x + ic + sf(1.0), x + w - sf(4.0));
                text(&music, small().as_ref(), l, 0.0, r, h, pal.sub, 1.0);
            } else {
                let l = if media_has_art() && look_on(Look::SongArt) {
                    let art_s = (h - sf(14.0)).clamp(sf(22.0), sf(28.0));
                    let ax = x + sf(6.0);
                    let ay = (cy - art_s * 0.5).round();
                    draw_art(ax, ay, art_s);
                    ax + art_s + sf(8.0)
                } else {
                    x + sf(10.0)
                };
                let r = x + w - sf(10.0) - song_keys_w();
                if look_on(Look::SongKeys) {
                    for (i, g) in [0xE892u16, if playing { 0xE769 } else { 0xE768 }, 0xE893].into_iter().enumerate() {
                        let kx = x + w - song_keys_w() + sf(SONG_KEY) * (i as f32 + 0.5);
                        glyph(g, TF_GLYPH_SM.borrow().as_ref(), kx.round(), cy, sf(9.0), pal.glyph, 1.0);
                    }
                }
                let sub_s = if !look_on(Look::SongArtist) { String::new() } else if !artist.is_empty() { artist } else { media_source_name(28) };
                let line = dur_s > 0 && look_on(Look::SongLine);
                let has_dur = dur_s > 0 && look_on(Look::SongTime);
                let hairline = |bar_y: f32| {
                    let bar_h = sf(2.2);
                    fill_rr(l, bar_y, r, bar_y + bar_h, bar_h * 0.5, pal.track, 0.65);
                    let fw = ((r - l) * frac).clamp(0.0, r - l);
                    if fw > 1.0 {
                        fill_rr(l, bar_y, l + fw, bar_y + bar_h, bar_h * 0.5, pal.accent, if playing { 0.95 } else { 0.55 });
                    }
                };

                if has_dur || !sub_s.is_empty() {
                    // Clean, airy 2-row composition:
                    // Row 1: full-width Track Title (never clipped by duration text)
                    // Row 2: Artist/Source on left + "1:24 / 3:45" cleanly right-aligned
                    // Bottom edge: subtle 2.2px integrated hairline progress bar
                    let y_mid = if line { cy - sf(1.0) } else { cy };
                    text(&title, small().as_ref(), l, y_mid - sf(13.5), r, y_mid + sf(0.5), pal.text, 1.0);

                    let row2_t = y_mid + sf(0.5);
                    let row2_b = y_mid + sf(13.5);
                    if has_dur {
                        let time_s = format!("{} / {}", bar_fmt_dur(pos_s), bar_fmt_dur(dur_s));
                        let tw = measure_text(&time_s, small().as_ref()).ceil().min((r - l) * 0.55);
                        text(
                            &time_s,
                            small().as_ref(),
                            r - tw,
                            row2_t,
                            r,
                            row2_b,
                            if playing { pal.accent_ink } else { pal.sub },
                            0.90,
                        );
                        let sub_r = r - tw - sf(8.0);
                        if !sub_s.is_empty() && sub_r > l + sf(22.0) {
                            text(&sub_s, small().as_ref(), l, row2_t, sub_r, row2_b, pal.sub, 0.85);
                        }
                    } else {
                        text(&sub_s, small().as_ref(), l, row2_t, r, row2_b, pal.sub, 0.88);
                    }
                    if line {
                        hairline((h - sf(4.5)).max(row2_b + sf(0.5)));
                    }
                } else {
                    let up = if line { sf(3.0) } else { 0.0 };
                    text(&title, small().as_ref(), l, cy - sf(7.0) - up, r, cy + sf(7.0) - up, pal.text, 1.0);
                    if line {
                        hairline(cy + sf(8.0));
                    }
                }
            }
        }
        IT_EVENT => {
            mark(0xE787);
            let (l, r) = (x + ic + sf(1.0), x + w - sf(4.0));
            match event {
                Some((title, _)) if !look_on(Look::EventWhen) => text(&title, small().as_ref(), l, cy - sf(7.0), r, cy + sf(7.0), pal.text, 1.0),
                Some((title, when)) => {
                    text(&title, small().as_ref(), l, cy - sf(14.0), r, cy, pal.text, 1.0);
                    text(&when, small().as_ref(), l, cy, r, cy + sf(14.0), pal.accent_ink, 1.0);
                }
                None => text(&clear, small().as_ref(), l, cy - sf(7.0), r, cy + sf(7.0), pal.sub, 1.0),
            }
        }
        IT_BIN => {
            feed_want(Feed::Bin);
            mark(0xE74D);
            let n = extra().bin.map_or(0, |b| b.0);
            if n > 0 && look_on(Look::BinCount) {
                let t = if n > 99 { "99+".to_string() } else { n.to_string() };
                let tw = measure_text(&t, small().as_ref());
                let (l, half) = ((x + ic / 2.0).round() + sf(1.0), sf(6.5));
                let r = l + (tw + sf(7.0)).max(half * 2.0);
                fill_rr(l, cy + sf(1.0), r, cy + sf(1.0) + half * 2.0, half, pal.accent, 1.0);
                text(&t, small().as_ref(), (l + r - tw) / 2.0, cy + sf(0.5), r, cy + sf(1.0) + half * 2.0, on_accent(pal.accent), 1.0);
            } else if n > 0 {
                disc((x + ic / 2.0).round() + sf(7.0), cy + sf(6.0), sf(2.5), pal.accent);
            }
        }
        IT_DESKTOP if look(Look::Corner) == 1 => fill_rr((x + w / 2.0).round(), h * 0.24, (x + w / 2.0).round() + sf(1.5).max(1.0), h * 0.76, 0.0, pal.glyph, 0.55),
        IT_DESKTOP => mark(0xE7F4),
        crate::bar::IT_DESKS => super::bar_desks::bar_desks_draw(x, cy, false),
        crate::bar::IT_TITLE => {
            let name = bar_app();
            text(&name, TF_SS.borrow().as_ref(), x + sf(11.0), 0.0, x + w - sf(4.0), h, pal.text, 1.0);
        }
        IT_WEATHER => {
            // Adaptive Taskbar Smart Widget Slot (Smart Stack) — renders only the active face (0% idle work for others).
            let face = look(Look::Face);
            match face {
                0 => match bar_weather() {
                    // At the left end of the classic bar: two lines on a plate of their own.
                    Some(d) if w > sf(crate::bar::WEATHER_WORDS - 8.0) => {
                        fill_rr(x, sf(5.0), x + w, h - sf(5.0), sf(6.0), pal.text, 0.05);
                        sky_icon(x + sf(22.0), cy, sf(12.0), wl::sky(d.code), d.day);
                        text(&format!("{:.0}\u{B0}", d.temp), TF_SS.borrow().as_ref(), x + sf(42.0), cy - sf(16.0), x + w, cy, pal.text, 1.0);
                        return text(wl::sky_text(d.code), TF_XS.borrow().as_ref(), x + sf(42.0), cy, x + w - sf(6.0), cy + sf(16.0), pal.sub, 1.0);
                    }
                    Some(d) => {
                        sky_icon(x + ic / 2.0 + sf(2.0), h / 2.0, sf(9.0), wl::sky(d.code), d.day);
                        text(&format!("{:.0}\u{B0}", d.temp), TF_TRAY.borrow().as_ref(), x + ic + sf(4.0), 0.0, x + w, h, pal.text, 1.0);
                    }
                    None => {
                        feed_want(Feed::Weather);
                        sky_icon(x + ic / 2.0 + sf(2.0), h / 2.0, sf(9.0), wl::Sky::PartlyCloudy, true);
                    }
                },
                1 => {
                    glyph(0xE9D9, TF_GLYPH_SM.borrow().as_ref(), x + ic * 0.45, cy, sf(8.0), pal.accent_ink, 1.0);
                    let cpu = CPU.get().max(0.0);
                    text(&format!("{cpu:.0}%"), TF_TRAY.borrow().as_ref(), x + ic * 0.85, 0.0, x + w, h, pal.text, 1.0);
                }
                2 => {
                    glyph(0xE74B, TF_GLYPH_SM.borrow().as_ref(), x + ic * 0.45, cy, sf(8.0), col(TEAL), 1.0);
                    let spd = hist(3).last().map_or("\u{2013}".to_string(), |b| wl::speed_text(*b).replace(" MB/s", "M").replace(" KB/s", "K").replace(" B/s", "B"));
                    text(&spd, TF_XS.borrow().as_ref(), x + ic * 0.85, 0.0, x + w, h, pal.text, 1.0);
                }
                3 => {
                    glyph(0xE787, TF_GLYPH_SM.borrow().as_ref(), x + ic * 0.45, cy, sf(8.0), pal.accent_ink, 1.0);
                    let lbl = bar_event().map_or_else(|| "Clear".to_string(), |(_, when)| when);
                    text(&lbl, TF_XS.borrow().as_ref(), x + ic * 0.85, 0.0, x + w, h, pal.text, 1.0);
                }
                4 => {
                    let (st, left, _) = crate::hooks::focus_view();
                    glyph(if st == 1 { 0xE769 } else { 0xE916 }, TF_GLYPH_SM.borrow().as_ref(), x + ic * 0.45, cy, sf(8.0), pal.accent_ink, 1.0);
                    text(&format!("{}:{:02}", left / 60, left % 60), TF_XS.borrow().as_ref(), x + ic * 0.85, 0.0, x + w, h, pal.text, 1.0);
                }
                _ => {
                    let (title, _) = bar_song();
                    glyph(0xE8D6, TF_GLYPH_SM.borrow().as_ref(), x + ic * 0.45, cy, sf(8.0), pal.accent_ink, 1.0);
                    let lbl = if title.is_empty() { "Media".to_string() } else { title.chars().take(8).collect() };
                    text(&lbl, TF_XS.borrow().as_ref(), x + ic * 0.85, 0.0, x + w, h, pal.text, 1.0);
                }
            }
            if !look_on(Look::FaceDots) {
                return;
            }
            // Subtle stack position micro-dots along the bottom edge
            let dot_gap = sf(4.5);
            let total_dw = dot_gap * (SMART_STACK_FACES - 1) as f32;
            let dx0 = x + (w - total_dw) * 0.5;
            let dy = h - sf(4.0);
            for di in 0..SMART_STACK_FACES {
                let on = di == face;
                disc(dx0 + di as f32 * dot_gap, dy, if on { sf(1.7) } else { sf(1.1) }, if on { pal.accent } else { pal.sub });
            }
        }
        _ => {}
    }
}

/// The same in a taskbar that stands at the side: `w` is narrow, so there is a picture with one short line below it.
pub fn bar_widget_draw_standing(ty: i32, x: f32, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let _own = crate::lang::raw(); // numbers and short names
    let (cx, cy) = ((x + w / 2.0).round(), (h / 2.0).round());
    let line = |t: &str, top: f32, c: D2D1_COLOR_F| {
        let f = TF_XS.borrow();
        text(t, f.as_ref(), (cx - measure_text(t, f.as_ref()) / 2.0).max(x), top, x + w, top + sf(14.0), c, 1.0);
    };
    let mark = |g: u16, y: f32| glyph(g, TF_GLYPH.borrow().as_ref(), cx, y, sf(16.0), pal.glyph, 1.0);
    match ty {
        IT_STAT => {
            for (name, v, top) in stat_rows(cy, 28.0) {
                line(name, top, pal.sub);
                let t = if v < 0.0 { "\u{2013}".to_string() } else { format!("{v:.0}%") };
                line(&t, top + sf(13.0), if v >= 90.0 { col(ORANGE) } else { pal.text });
            }
        }
        IT_SPEED => {
            for (n, _, tint, top) in speed_rows(cy, 14.0) {
                // "1.2M": the unit without its end, the color says which way.
                let t = hist(n).last().map_or("\u{2013}".to_string(), |b| wl::speed_text(*b).replace(" MB/s", "M").replace(" KB/s", "K").replace(" B/s", ""));
                line(&t, top, mix_c(col(tint), pal.text, 0.35));
            }
        }
        IT_TIMER => {
            let (st, left, _) = crate::hooks::focus_view();
            mark(if st == 1 { 0xE769 } else { 0xE916 }, cy - sf(7.0));
            line(&format!("{}:{:02}", left / 60, left % 60), cy + sf(3.0), if st == 1 { pal.accent_ink } else { pal.text });
        }
        IT_WEATHER => {
            let d = bar_weather();
            if d.is_none() {
                feed_want(Feed::Weather);
            }
            sky_icon(cx, cy - sf(6.0), sf(9.0), d.as_ref().map_or(wl::Sky::PartlyCloudy, |d| wl::sky(d.code)), d.as_ref().is_none_or(|d| d.day));
            if let Some(d) = d {
                line(&format!("{:.0}\u{B0}", d.temp), cy + sf(4.0), pal.text);
            }
        }
        IT_MUSIC => {
            let none = bar_song().0.is_empty();
            mark(if none { 0xE8D6 } else if MEDIA.borrow().status == 4 { 0xE769 } else { 0xE768 }, cy);
        }
        IT_EVENT => mark(0xE787, cy),
        IT_DESKTOP => mark(0xE7F4, cy),
        crate::bar::IT_DESKS => super::bar_desks::bar_desks_draw(cy - super::bar_desks::bar_desks_len().unwrap_or(0.0) / 2.0, cx, true),
        IT_BIN => {
            feed_want(Feed::Bin);
            mark(0xE74D, cy);
            if extra().bin.is_some_and(|(n, _)| n > 0) {
                disc(cx + sf(7.0), cy + sf(6.0), sf(2.5), pal.accent);
            }
        }
        _ => {}
    }
}

pub fn bar_widget_tip(ty: i32) -> String {
    match ty {
        IT_STAT => format!("Processor {:.0}%, memory {:.0}%. Click for Task Manager", CPU.get().max(0.0), RAM.get().max(0.0)),
        IT_SPEED => "Download and upload right now. Click for network settings".into(),
        IT_TIMER => ["Start the focus timer", "Pause the focus timer", "Go on with the focus timer"][crate::hooks::focus_view().0.clamp(0, 2) as usize].into(),
        IT_MUSIC => {
            let (title, artist) = bar_song();
            let (pos_s, dur_s, _, _) = media_live_timing();
            let head = if artist.is_empty() { title } else { format!("{title} \u{2014} {artist}") };
            if dur_s > 0 && !head.is_empty() {
                format!("{head}\n{} / {} \u{00B7} Click to Play/Pause", bar_fmt_dur(pos_s), bar_fmt_dur(dur_s))
            } else {
                head
            }
        }
        IT_EVENT => bar_event().map_or(String::new(), |(t, when)| format!("{t}\n{when}")),
        IT_BIN => match extra().bin {
            Some((0, _)) => "The Recycle Bin is empty".into(),
            Some((1, b)) => format!("Recycle Bin: 1 item, {}", wl::size_text(b)),
            Some((n, b)) => format!("Recycle Bin: {n} items, {}", wl::size_text(b)),
            None => "Recycle Bin".into(),
        },
        IT_DESKTOP => "Show the desktop".into(),
        crate::bar::IT_DESKS => super::bar_desks::bar_desks_tip(),
        crate::bar::IT_TITLE => "Windows and commands of this app".into(),
        IT_WEATHER => {
            let face = look(Look::Face);
            let detail = match face {
                0 => match bar_weather() {
                    Some(w) => format!("{}: {:.0}\u{B0}, {}", w.city, w.temp, crate::lang::tr(wl::sky_text(w.code))),
                    None => "Weather".into(),
                },
                1 => format!("System: CPU {:.0}% · RAM {:.0}%", CPU.get().max(0.0), RAM.get().max(0.0)),
                2 => format!("Network: {}", hist(3).last().map_or("0 B/s".into(), |b| wl::speed_text(*b))),
                3 => bar_event().map_or_else(|| "Calendar: No upcoming events".into(), |(t, w)| format!("{t} ({w})")),
                4 => {
                    let (_, left, _) = crate::hooks::focus_view();
                    format!("Focus timer: {}:{:02}", left / 60, left % 60)
                }
                _ => {
                    let (t, _) = bar_song();
                    if t.is_empty() { "Now Playing: Idle".into() } else { format!("Playing: {t}") }
                }
            };
            format!("{detail}\nClick to cycle Smart Stack")
        }
        _ => String::new(),
    }
}

/// A widget on the taskbar was clicked; `ax`, `ay` = where a panel opens.
pub fn bar_widget_click(ty: i32, ax: i32, ay: i32) {
    match ty {
        IT_STAT => aether_shell_core::programs::apps::launch_taskmgr(None),
        IT_SPEED => crate::hooks::shell_open("ms-settings:network"),
        IT_TIMER => {
            crate::hooks::focus_toggle();
            second_timer();
            bar_widget_repaint(IT_TIMER);
        }
        IT_MUSIC => media_cmd(song_key_at(ax).unwrap_or(1), "taskbar"),
        IT_EVENT => crate::hooks::panel_toggle(PN_CAL, ax, ay),
        IT_BIN => crate::hooks::open_folder_window("shell:RecycleBinFolder"),
        IT_DESKTOP => crate::hooks::action_run("desktop"),
        crate::bar::IT_TITLE => {
            let app = APPS.borrow().iter().position(|a| a.fg);
            let h = PILLS.borrow().get(2).map(|p| p.h).unwrap_or_default();
            match app {
                Some(i) if !h.0.is_null() => crate::hooks::app_menu(h, POINT { x: ax, y: ay }, i as i32),
                _ => crate::hooks::winx_menu(None),
            }
        }
        IT_WEATHER => {
            // Left-click cycles through the Smart Widget Stack (Weather -> CPU -> Net -> Event -> Timer -> Media)
            smart_stack_cycle(1);
        }
        _ => {}
    }
}
