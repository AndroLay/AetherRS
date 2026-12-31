//! The song that plays: where it is, its lyrics, its colour, and when it stays in the closed notch.

use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use crate::drawing::{RT, RT_GEN, TF_GLYPH_MD, glyph, mix_c, rf, rgba};
use crate::media::{MEDIA, media_seek, media_source_name};
use crate::notch::state::{NT_IDLE, NT_OPEN, NT_PEEK};
use crate::paths::copy_wide;
use crate::prefs::{NOTCH_ALWAYS, NOTCH_COMPACT, NOTCH_HUD, NOTCH_LIVE, NOTCH_LYRICS, NOTCH_MEDIA_TEMP};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use crate::win::sf;
use super::ids::NI_PREV;
use super::open::{notch_invalidate, nt_show_temp};
use super::parts::{nt_inval, nt_local, nt_on, nt_round_btn, nt_wstr};
use super::place::nt_go;
use super::state::{NOTCH, NT_STATE, NT_WND, nt_tick64};
use super::window::{nt_fs_quiet, nt_title_eq};

// previous media status (4 = playing, 5 = paused) to detect play/pause changes
static NT_PLAY_PREV: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// The song that plays.
pub(super) struct SongState {
    pub(super) last_title: RefCell<[u16; 200]>,
    /// Last drawn progress bar line: left, right, and center y (window pixels).
    pub(super) bar: Cell<(f32, f32, f32)>,
    /// Live drag-scrub state on the media timeline (-1.0 when idle, 0.0..=1.0 while dragging).
    pub(super) scrub: Cell<f32>,
}

impl SongState {
    pub(super) const fn new() -> Self {
        Self {
            last_title: RefCell::new([0; 200]),
            bar: Cell::new((0.0, 0.0, 0.0)),
            scrub: Cell::new(-1.0),
        }
    }
}

// Media paused: the island stays visible for at most NT_PAUSE_MS since the pause started (GetTickCount64).
static NT_PAUSE_T0: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));
const NT_PAUSE_MS: u64 = 5 * 60 * 1000;
static NT_SCRUB_LAST_MS: SyncCell<Cell<u64>> = SyncCell::new(Cell::new(0));

// ---------------------------------------------------------------- media: track position (GSMTC timeline)
// Replaces IMediaTimeline in the source: GSMTC gives a TimeSpan (Duration) and a DateTime (UniversalTime), both 100 ns.
fn nt_filetime_now() -> i64 {
    // SAFETY: GetSystemTimeAsFileTime has no arguments; it only reads the system clock.
    let ft = unsafe { GetSystemTimeAsFileTime() };
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64
}

// Position and duration in seconds; the position is extrapolated from the last update time while playing.
pub(super) fn nt_timeline(pos: &mut i32, dur: &mut i32) -> bool {
    *pos = 0;
    *dur = 0;
    // 2026-11-15: the timeline is sent by the GSMTC worker (media_worker.rs) into MEDIA; no WinRT calls on the UI thread.
    let (has, status, s0, e0, p0, u0) = {
        let m = MEDIA.borrow();
        (m.has, m.status, m.tl_start, m.tl_end, m.tl_pos, m.tl_upd)
    };
    if !has || e0 - s0 <= 10_000_000 {
        return false;
    }
    let mut ps = (p0 - s0) as f64 / 1e7;
    if status == 4 && u0 > 0 {
        let el = (nt_filetime_now() - u0) as f64 / 1e7;
        if el > 0.0 && el < 6.0 * 3600.0 {
            ps += el;
        }
    }
    *dur = ((e0 - s0) / 10_000_000) as i32;
    *pos = if ps < 0.0 {
        0
    } else if ps > *dur as f64 {
        *dur
    } else {
        ps as i32
    };
    true
}

pub(super) fn nt_has_media() -> bool {
    let m = MEDIA.borrow();
    m.has && (m.title[0] != 0 || m.artist[0] != 0)
}

// Playback position in ms, extrapolated like nt_timeline (used by lyrics).
fn nt_pos_ms() -> i64 {
    let (has, status, s0, p0, u0) = {
        let m = MEDIA.borrow();
        (m.has, m.status, m.tl_start, m.tl_pos, m.tl_upd)
    };
    if !has {
        return 0;
    }
    let mut ps = (p0 - s0) as f64 / 1e7;
    if status == 4 && u0 > 0 {
        let el = (nt_filetime_now() - u0) as f64 / 1e7;
        if el > 0.0 && el < 6.0 * 3600.0 {
            ps += el;
        }
    }
    (ps * 1000.0).max(0.0) as i64
}

// Lyrics for the current position (lyrics.rs). None when lyrics are off, there is no media, or not available yet.
pub(super) fn nt_lyric_line() -> Option<String> {
    if !NOTCH_LYRICS.get() || !nt_has_media() {
        return None;
    }
    let k = crate::lyrics::key(&nt_wstr(&MEDIA.borrow().artist), &nt_wstr(&MEDIA.borrow().title));
    crate::lyrics::line(&k, nt_pos_ms()).filter(|l| !l.trim().is_empty())
}

// Request lyrics for the song in MEDIA; non-blocking (search runs on a background thread, see lyrics.rs).
pub(super) fn nt_lyr_want() {
    let (a, t, d) = {
        let m = MEDIA.borrow();
        (nt_wstr(&m.artist), nt_wstr(&m.title), (m.tl_end - m.tl_start) / 10_000_000)
    };
    crate::lyrics::want(&a, &t, d as i32);
}

/// The idle line is always visible (notchalways=1), except over full-screen video/games.
pub(super) fn nt_always() -> bool {
    NOTCH_ALWAYS.get() && NOTCH.full_screen.get() == 0
}

// Media is playing (status 4), or paused (status 5) as long as NT_PAUSE_MS has not passed.
// "Notifications only" full screen: the media island does not appear at all.
pub(super) fn nt_live_on() -> bool {
    if nt_fs_quiet() || !(NOTCH_HUD.get() && NOTCH_LIVE.get() && nt_has_media()) {
        return false;
    }
    match MEDIA.borrow().status {
        4 => true,
        5 => nt_tick64().wrapping_sub(NT_PAUSE_T0.get()) < NT_PAUSE_MS,
        _ => false,
    }
}

// Persistent compact island (only when notchcompact=1): media playing and not expanded by hover or peek.
// Default: the full media island (title, artist, controls) whenever there is media, via the non-compact branch in nt_target.
pub(super) fn nt_compact() -> bool {
    NOTCH_COMPACT.get() != 0 && nt_live_on() && !NOTCH.hover_peek.get() && !NOTCH.full.get() && !NOTCH.drop.hover.get() && !NOTCH.drop.peek.get()
}

// States that may accept hover to expand the island. The idle line does not: only the screen edge or a click opens it.
pub(super) fn nt_can_hover() -> bool {
    NT_STATE.get() == NT_PEEK && !NOTCH.hover_peek.get()
}

/// Strongest colour of a picture (BGRA pixels): colourful pixels count more than grey ones. `None` for grey covers.
pub fn art_tone(px: &[u8]) -> Option<(f32, f32, f32)> {
    let (mut r, mut g, mut b, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for c in px.chunks_exact(4).step_by(7) {
        let (cb, cg, cr) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
        let hi = cr.max(cg).max(cb);
        let sat = hi - cr.min(cg).min(cb);
        let w = sat * sat;
        r += cr * w;
        g += cg * w;
        b += cb * w;
        n += w;
    }
    let count = (px.len() / 28).max(1) as f32;
    if n / count < 0.004 {
        return None;
    }
    let (r, g, b) = (r / n, g / n, b / n);
    let hi = r.max(g).max(b).max(0.001);
    Some((r / hi, g / hi, b / hi))
}

thread_local! {
    // Colour of the current cover: (cover number, colour). Computed once per cover.
    static NT_TONE: Cell<(u32, Option<(f32, f32, f32)>)> = const { Cell::new((0, None)) };
}

/// Accent for media: the cover's own colour, adjusted to stay readable on the current theme; else the accent.
pub(super) fn nt_tone() -> D2D1_COLOR_F {
    let accent = PALETTE.borrow().accent;
    let m = MEDIA.borrow();
    if !m.has || m.art_seq == 0 {
        return accent;
    }
    let mut c = NT_TONE.get();
    if c.0 != m.art_seq {
        c = (m.art_seq, None);
        if let Some(src) = m.art.src.as_ref() {
            let (mut w, mut h) = (0u32, 0u32);
            // SAFETY: both pointers live for the call; the buffer matches the stride and height passed.
            unsafe {
                if src.GetSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 && w <= 1024 && h <= 1024 {
                    let mut px = vec![0u8; (w * h * 4) as usize];
                    if src.CopyPixels(std::ptr::null(), w * 4, &mut px).is_ok() {
                        c.1 = art_tone(&px);
                    }
                }
            }
        }
        NT_TONE.set(c);
    }
    let Some((r, g, b)) = c.1 else { return accent };
    let col = D2D1_COLOR_F { r, g, b, a: 1.0 };
    let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if LIGHT.get() {
        // dark enough on a light card
        mix_c(col, rgba(0, 0, 0, 1.0), if lum > 0.5 { 0.52 } else { 0.22 })
    } else {
        mix_c(col, rgba(255, 255, 255, 1.0), if lum < 0.4 { 0.34 } else { 0.10 })
    }
}

/// Fill a rounded rectangle with `c`, fading from alpha `a0` at the top left to `a1` at the bottom right.
/// Reuses cached `ID2D1LinearGradientBrush` per `(RT_GEN, quantized color/alpha)` to avoid per-frame COM allocations.
pub(super) fn nt_tint(l: f32, t: f32, r: f32, b: f32, rad: f32, c: D2D1_COLOR_F, a0: f32, a1: f32) {
    use std::collections::HashMap;
    thread_local! {
        static NT_TINT_CACHE: RefCell<(i32, HashMap<[u8; 5], ID2D1LinearGradientBrush>)> =
            RefCell::new((0, HashMap::new()));
    }
    let Some(rt) = RT.borrow().as_ref().cloned() else { return };
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let key = [q(c.r), q(c.g), q(c.b), q(a0), q(a1)];
    let gen = RT_GEN.get();
    NT_TINT_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.0 != gen {
            guard.1.clear();
            guard.0 = gen;
        } else if guard.1.len() >= 32 && !guard.1.contains_key(&key) {
            guard.1.clear();
        }
        if !guard.1.contains_key(&key) {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { a: a0, ..c } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { a: a1, ..c } },
            ];
            let lp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default();
            // SAFETY: rt is valid; stops and lp live for the calls.
            let created = unsafe {
                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .and_then(|sc| rt.CreateLinearGradientBrush(&lp, None, &sc))
            };
            if let Ok(br) = created {
                guard.1.insert(key, br);
            } else {
                return;
            }
        }
        if let Some(br) = guard.1.get(&key) {
            // SAFETY: rt is valid and between BeginDraw and EndDraw; br belongs to current RT_GEN.
            unsafe {
                br.SetStartPoint(Vector2 { X: l, Y: t });
                br.SetEndPoint(Vector2 { X: r, Y: b });
                let rr = crate::drawing::shaped(D2D1_ROUNDED_RECT { rect: rf(l, t, r, b), radiusX: rad, radiusY: rad });
                rt.FillRoundedRectangle(&rr, br);
            }
        }
    });
}

/// Previous, play/pause and next around `cx`; `big` = radius of the filled play button, `gap` = distance between centers.
pub(super) fn nt_transport(cx: f32, cy: f32, big: f32, small: f32, gap: f32, tone: D2D1_COLOR_F) {
    let p = *PALETTE.borrow();
    for i in 0..3i32 {
        let x = cx + (i - 1) as f32 * gap;
        let mid = i == 1;
        nt_round_btn(x, cy, if mid { big } else { small }, NI_PREV + i, if mid { Some(tone) } else { None });
        let g: u16 = match i {
            0 => 0xF8AC,
            2 => 0xF8AD,
            _ if MEDIA.borrow().status == 4 => 0xF8AE,
            _ => 0xF5B0,
        };
        let c = if mid { nt_on(&tone) } else { p.glyph };
        glyph(g, TF_GLYPH_MD.borrow().as_ref(), x, cy, sf(11.0), c, 1.0);
    }
}

// NtMmss: "m:ss" or "h:mm:ss" from seconds (supports long videos/podcasts).
pub(super) fn nt_mmss(s: i32) -> String {
    let s = s.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

// Always returns full "artist · source" metadata (never replaced by lyrics).
pub(super) fn nt_media_meta() -> String {
    let artist = nt_wstr(&MEDIA.borrow().artist);
    let src = media_source_name(64);
    let s = if !artist.is_empty() && !src.is_empty() {
        format!("{} \u{00B7} {}", artist, src)
    } else if !artist.is_empty() {
        artist
    } else {
        src
    };
    copy_wide(&s, 300)
}

// Peek subtitle: synced lyric line when active (prefixed with a note symbol), otherwise artist/source + duration.
pub(super) fn nt_media_sub() -> String {
    if let Some(l) = nt_lyric_line() {
        return copy_wide(&format!("\u{266A} {}", l.trim()), 300);
    }
    let meta = nt_media_meta();
    let (mut pos, mut dur) = (0i32, 0i32);
    if nt_timeline(&mut pos, &mut dur) && dur > 0 {
        let tm = format!("{}/{}", nt_mmss(pos), nt_mmss(dur));
        if !meta.is_empty() {
            return copy_wide(&format!("{} \u{00B7} {}", meta, tm), 300);
        }
        return tm;
    }
    meta
}

// Interactive timeline scrub drag (client x coordinate); commit=true fires final seek immediately.
pub(super) fn nt_seek_drag(x: i32, commit: bool) {
    let (bl, br, _) = NOTCH.song.bar.get();
    if br <= bl {
        return;
    }
    let frac = ((nt_local(x as f32) - bl) / (br - bl)).clamp(0.0, 1.0);
    NOTCH.song.scrub.set(frac);
    let now = nt_tick64();
    if commit || now.wrapping_sub(NT_SCRUB_LAST_MS.get()) >= 120 {
        NT_SCRUB_LAST_MS.set(now);
        media_seek(frac);
    }
    nt_inval();
}

// Media changed (MediaChanged): a new song that is playing triggers a 3-second peek.
pub fn notch_media() {
    if NT_WND.get().0.is_null() {
        return;
    }
    let (new_track, title, status) = {
        let m = MEDIA.borrow();
        let same = nt_title_eq(&m.title, &NOTCH.song.last_title.borrow()[..]);
        (m.title[0] != 0 && !same, m.title, m.status)
    };
    *NOTCH.song.last_title.borrow_mut() = title;
    // play/pause changes (4 <-> 5) also trigger a peek, like a new song
    if new_track && NOTCH_LYRICS.get() {
        nt_lyr_want(); // new song: search lyrics on a background thread (lyrics.rs); the result arrives via WM_W12_LYRIC
    }
    let prev = NT_PLAY_PREV.get();
    NT_PLAY_PREV.set(status);
    let toggled = (prev == 4 && status == 5) || (prev == 5 && status == 4);
    if status == 5 && prev != 5 {
        NT_PAUSE_T0.set(nt_tick64());
    }
    // only when media may show by itself (notchlive); otherwise it waits until the notch is opened
    if NOTCH_HUD.get()
        && NOTCH_LIVE.get()
        && !nt_fs_quiet()
        && ((new_track && status == 4) || toggled)
        && nt_tick64().wrapping_sub(NOTCH.started_at.get()) > 8000
        && NT_STATE.get() != NT_OPEN
        && !(NT_STATE.get() == NT_PEEK && NOTCH.hover_peek.get())
    {
        nt_show_temp(NT_PEEK, 3000);
    }
    nt_live_sync();
    notch_invalidate();
}

// Sync the persistent compact island with the media state. Playing: show compact. Stopped: back to idle,
// unless a peek, hover, or another state is running and will handle it itself.
pub(super) fn nt_live_sync() {
    if NT_WND.get().0.is_null() || !NOTCH.shown.get() {
        return;
    }
    let st = NT_STATE.get();
    // notchmedtemp=1: the island is not forced to stay; only the 3-second peek (notch_media) shows it
    // full screen (mode 2): media only peeks, it does not stay over video/games
    if nt_live_on() && !NOTCH_MEDIA_TEMP.get() && NOTCH.full_screen.get() == 0 {
        if st == NT_IDLE {
            nt_go(NT_PEEK);
        }
    } else if st == NT_PEEK && !NOTCH.hover_peek.get() && !NOTCH.full.get() {
        nt_go(NT_IDLE);
    }
    nt_viz_sync();
}

// Timer 6 (55 ms) is active only while media plays and the compact island shows; it animates the visualizer bars.
// Timer 7 (one-shot) closes the paused media island after NT_PAUSE_MS.
pub(super) fn nt_viz_sync() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    let playing = MEDIA.borrow().status == 4;
    // timer 6 is also used to redraw changing lyric lines (full island)
    if !crate::away::now() && (nt_compact() || nt_lyric_line().is_some()) && NT_STATE.get() == NT_PEEK && playing {
        // SAFETY: h is the notch window already created; timer 6 is only used here.
        unsafe { SetTimer(Some(h), 6, 55, None) };
    } else {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 6) };
    }
    if !playing && nt_live_on() {
        let left_ms = NT_PAUSE_MS.saturating_sub(nt_tick64().wrapping_sub(NT_PAUSE_T0.get()));
        // SAFETY: h is the notch window already created; timer 7 is only used here.
        unsafe { SetTimer(Some(h), 7, left_ms.max(1) as u32, None) };
    } else {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 7) };
    }
}

pub(super) fn nt_viz_tick() {
    let h = NT_WND.get();
    if !NOTCH.shown.get() || !nt_live_on() || NT_STATE.get() != NT_PEEK || MEDIA.borrow().status != 4 {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 6) };
        return;
    }
    if nt_compact() || nt_lyric_line().is_some() {
        nt_inval();
    }
}
