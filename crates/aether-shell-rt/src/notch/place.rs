//! How large the notch is and where: the target of each state, the movement to it, and the edge of the screen.

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::Graphics::Gdi::IntersectRect;
use crate::bar::PANEL_OPEN;
use crate::drawing::{BR, TF_S, measure_text, release_mem, set_color};
use crate::notch::state::{HUD_MSG, HUD_NOTIF, NTT_HOME, NT_ANIM_MS, NT_GROW_MS, NT_HUD, NT_IDLE, NT_OPEN, NT_PEEK};
use crate::prefs::MODE;
use crate::prelude::*;
use crate::win::{DPI, s, sf, trim_soon};
use aether_schema::notch_look as look;
use super::choices::is_on;
use super::edit::NT_EDIT_LANE;
use super::ids::NTT_NOTIF;
use super::messages::nt_msg_string;
use super::notes::nt_note_visible;
use super::open::notch_invalidate;
use super::pages::{CARDS, CARD_W, LEAST_W, nt_cards, nt_k};
use super::render::notch_render;
use super::shelf_drag::{DropHold, nt_is_window_movesize};
use super::song::{nt_always, nt_compact, nt_has_media};
use super::state::{NOTCH, NT_GEO_ZERO, NT_STATE, NT_WND, NtGeo, nt_tick64};
use super::window::notch_ensure;

/// Width of the open notch, and from which width on the greeting has a place of its own.
const NT_OPEN_W: f32 = 880.0;
/// Room between the bar and the open notch.
const BELOW_BAR: f32 = 7.0;
static NT_DROP_HOLD: SyncCell<Cell<DropHold>> = SyncCell::new(Cell::new(DropHold { dragging: false, since: None }));
static NT_FROM: SyncCell<Cell<NtGeo>> = SyncCell::new(Cell::new(NT_GEO_ZERO));
static NT_T0: SyncCell<Cell<i64>> = SyncCell::new(Cell::new(0));
static NT_GROW: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
// Last Caps Lock state (0 off, 1 on, -1 not read yet): message only on change.

/// `[shell] notchshape` for a notch in the upper bar.
const INLINE: i32 = 3;

/// The shape of a notch that is part of the upper edge of the screen. On its way down the curve where it begins turns
/// into round corners (`loose`, see `NtGeo`).
#[allow(clippy::too_many_arguments)]
pub(super) fn nt_hanging(rt: &ID2D1DCRenderTarget, w: f32, h: f32, rad: f32, ear: f32, loose: f32, fill: D2D1_COLOR_F, line: D2D1_COLOR_F) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D_SIZE_F};
    use windows::Win32::Graphics::Direct2D::{D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE};
    let rad = aether_core::corners::round(w, h, rad, sf(1.0));
    let top = rad * if ear > 0.0 { (loose * 2.0 - 1.0).max(0.0) } else { loose };
    let ear = ear * (1.0 - loose * 2.0).max(0.0);
    let v = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let arc = |x: f32, y: f32, r: f32, cw: bool| D2D1_ARC_SEGMENT {
        point: v(x, y),
        size: D2D_SIZE_F { width: r, height: r },
        rotationAngle: 0.0,
        sweepDirection: if cw { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
        arcSize: D2D1_ARC_SIZE_SMALL,
    };
    // SAFETY: objects of the target that is being drawn to; each lives until the end of the function.
    unsafe {
        let Ok(f) = rt.GetFactory() else { return };
        let Ok(path) = f.CreatePathGeometry() else { return };
        let Ok(sink) = path.Open() else { return };
        sink.BeginFigure(v(top - ear, 0.0), D2D1_FIGURE_BEGIN_FILLED);
        if ear > 0.0 {
            sink.AddArc(&arc(0.0, ear, ear, true));
        } else if top > 0.0 {
            sink.AddArc(&arc(0.0, top, top, false));
        }
        sink.AddLine(v(0.0, h - rad));
        if rad > 0.0 {
            sink.AddArc(&arc(rad, h, rad, false));
        }
        sink.AddLine(v(w - rad, h));
        if rad > 0.0 {
            sink.AddArc(&arc(w, h - rad, rad, false));
        }
        sink.AddLine(v(w, ear + top));
        if ear > 0.0 {
            sink.AddArc(&arc(w + ear, 0.0, ear, true));
        } else if top > 0.0 {
            sink.AddArc(&arc(w - top, 0.0, top, false));
        }
        sink.EndFigure(if loose > 0.0 { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
        if sink.Close().is_err() {
            return;
        }
        if let Some(br) = BR.borrow().as_ref() {
            set_color(fill, 1.0);
            rt.FillGeometry(&path, br, None);
            set_color(line, 1.0);
            rt.DrawGeometry(&path, br, 1.0, None::<&ID2D1StrokeStyle>);
        }
    }
}

/// The notch lies in the upper bar of "Top bar and dock".
pub fn in_bar() -> bool {
    crate::prefs::NOTCH_SHAPE.get() == INLINE && MODE.get() == crate::bar::MODE_SPLIT
}

/// Room (at 96 DPI) that a small notch takes beside the clock in the middle of the upper bar.
pub const BESIDE_CLOCK: f32 = 250.0;

/// Left edge of a notch `w` wide on a screen `sw` wide when the clock has the middle of the upper bar: on the chosen side
/// of it. Open (`e` = 1), it is below the bar and grows to both sides from there.
pub(super) fn beside_clock(w: f32, e: f32, sw: f32) -> Option<f32> {
    if !in_bar() {
        return None;
    }
    let n = crate::bar::NITEMS.get().max(0) as usize;
    let clock = crate::bar::ITEMS.borrow().iter().take(n).find(|i| i.group == crate::bar::G_MIDDLE).map(|i| i.w)?;
    let more = (w - sf(BESIDE_CLOCK)).max(0.0) * 0.5 * e;
    let (side, gap) = ((sw - clock) * 0.5, sf(8.0));
    Some(if crate::prefs::look(crate::bar_fields::Look::ClockMiddle) == 2 { side - gap - w + more } else { side + clock + gap - more })
}

/// The curves where a notch that hangs begins.
pub(super) fn nt_ear(h: f32) -> f32 {
    if crate::prefs::NOTCH_SHAPE.get() != 0 && is_on(&look::CURVE) { sf(9.0).min(h * 0.5) } else { 0.0 }
}

/// Where the notch begins: below a taskbar at the top; an inline one lies in the bar of "Top bar and dock", as on a laptop.
/// Open, it lies below the bar for every shape, so that the bar stays in reach. Gives `y` and `loose` of `NtGeo`.
fn nt_place(st: i32) -> (f32, f32) {
    let hangs = crate::prefs::NOTCH_SHAPE.get() != 0;
    let bar = crate::hooks::reserved().0;
    let gap = crate::prefs::look(crate::bar_fields::Look::TopGap);
    if in_bar() && gap > 0 && st != NT_OPEN {
        // The bar floats, so what lies in it is round on all sides: half of the 4 it is lower, above it.
        return (s(gap as f32 + 2.0) as f32, 1.0);
    }
    let y = if in_bar() {
        0
    } else {
        bar + if hangs { 0 } else { s(crate::prefs::NOTCH_TOP_OFFSET.get().clamp(0, 24) as f32) }
    };
    if st != NT_OPEN || bar <= 0 {
        return (y as f32, 0.0);
    }
    (y.max(bar + s(BELOW_BAR)) as f32, if hangs { 1.0 } else { 0.0 })
}

/// True when the notch belongs somewhere else than where it is going to or stands.
pub(super) fn nt_misplaced() -> bool {
    (nt_place(NT_STATE.get()).0 - NOTCH.target.get().y).abs() > 0.5
}

/// The taskbars were arranged: a notch that is on screen goes along. Its place is worked out only when it is drawn.
pub fn notch_follow_bars() {
    let h = NT_WND.get();
    let mut r = RECT::default();
    // SAFETY: questions about our own window.
    if h.0.is_null() || !unsafe { IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() } {
        return;
    }
    let top = crate::monitors::target_monitor().monitor.top as f32;
    if nt_misplaced() || (r.top as f32 + NOTCH.origin_y.get() - top - nt_cur().y).abs() > 0.5 {
        notch_invalidate();
    }
}

/// Pointer position relative to the top center of the notch monitor (`(x, y)`).
/// Never subtracts top bar height so touching the top screen edge still triggers with a top bar
/// or `"Top bar and dock"` active, and absorbs 1–2 px of DPI / touchpad bounce at row 0 without
/// reaching into maximized window title bars or negative coordinates on a monitor above.
pub fn edge_rel(px: i32, py: i32, mon_l: i32, mon_t: i32, mon_r: i32, dpi: i32) -> (i32, i32) {
    let x = px - (mon_l + (mon_r - mon_l) / 2);
    let raw_y = py - mon_t;
    let slop = if dpi >= 168 { 2 } else { 1 };
    let y = if raw_y >= 0 && raw_y <= slop { 0 } else { raw_y };
    (x, y)
}

// Pointer relative to the top center of the notch monitor.
fn nt_edge_pos(pt: POINT) -> (i32, i32) {
    let mon = crate::monitors::target_monitor().monitor;
    let sw = (mon.right - mon.left) as f32;
    let w = sf(120.0);
    // Its own middle, when it stands beside the clock.
    let aside = beside_clock(w, 0.0, sw).map_or(0, |x| (x + (w - sw) * 0.5) as i32);
    edge_rel(pt.x - aside, pt.y, mon.left, mon.top, mon.right, DPI.get())
}

/// Milliseconds between two checks while the pointer isn't near the edge.
pub(super) const POLL_FAR: u32 = 160;

// Cursor polling schedule (timer id 5), only when the period changes.
pub(super) fn nt_poll_arm(ms: u32) {
    let h = NT_WND.get();
    if h.0.is_null() || !unsafe { IsWindow(Some(h)) }.as_bool() {
        NOTCH.poll_ms.set(0);
        return;
    }
    if ms == NOTCH.poll_ms.get() {
        return;
    }
    NOTCH.poll_ms.set(ms);
    // SAFETY: h is a live window; timer id 5 belongs to the notch window.
    unsafe {
        if ms != 0 {
            SetTimer(Some(h), 5, ms, None);
        } else {
            let _ = KillTimer(Some(h), 5);
        }
    }
}

/// How long the pointer lies still before the checks stop: longer than any hold at the edge takes.
const STILL_MS: u64 = 5000;

/// True when this check can't find anything new, because the pointer lies where it was.
fn nt_rests(pt: POINT) -> bool {
    let now = nt_tick64();
    let (at, since) = NOTCH.still.get();
    if at != pt {
        NOTCH.still.set((pt, now));
        return false;
    }
    if now.saturating_sub(since) > STILL_MS && crate::mouse_rest::rest(crate::mouse_rest::NOTCH, true) {
        NOTCH.asleep.set(true);
        nt_poll_arm(0);
        return true;
    }
    NOTCH.poll_ms.get() == POLL_FAR // near the edge, the time it lies there counts
}

/// The mouse moved: check again.
pub fn notch_mouse_moved() {
    if NOTCH.asleep.replace(false) {
        crate::mouse_rest::rest(crate::mouse_rest::NOTCH, false);
        if NOTCH.shown.get() && NOTCH.full_screen.get() != 1 {
            nt_poll_arm(POLL_FAR);
        }
    }
}

/// For pointers that move without a mouse message (a pen, or a program with more rights in front).
pub fn notch_mouse_recheck() {
    let mut pt = POINT::default();
    // SAFETY: pt is an output parameter.
    if NOTCH.asleep.get() && unsafe { GetCursorPos(&mut pt) }.is_ok() && pt != NOTCH.still.get().0 {
        notch_mouse_moved();
    }
}

// Peek trigger: the pointer rests on the top edge near center for the time set in Settings (EdgeHold).
pub(super) fn nt_poll() {
    let h = NT_WND.get();
    if h.0.is_null() || !unsafe { IsWindow(Some(h)) }.as_bool() {
        NOTCH.edge.set(EdgeHold::default());
        notch_ensure();
        return;
    }
    let mut pt = POINT::default();
    // SAFETY: GetCursorPos only writes to pt, which lives for the call.
    let got = unsafe { GetCursorPos(&mut pt) }.is_ok();
    if !NOTCH.shown.get() || !got {
        NOTCH.edge.set(EdgeHold::default());
        return;
    }
    if nt_rests(pt) {
        return;
    }
    let mon = crate::monitors::target_monitor().monitor;
    let near_top = pt.x >= mon.left && pt.x < mon.right && pt.y >= mon.top && pt.y < mon.top + s(120.0);
    // Fast cadence near the top edge of the target monitor so quick touches never feel missed.
    nt_poll_arm(if near_top { 50 } else { POLL_FAR });
    let st = NT_STATE.get();
    let can_edge = st == NT_IDLE || (st == NT_PEEK && nt_compact());
    if !can_edge {
        NOTCH.edge.set(EdgeHold::default());
        return;
    }
    // SAFETY: GetAsyncKeyState only reads key state.
    let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) | GetAsyncKeyState(VK_RBUTTON.0 as i32) };
    let (x, y) = nt_edge_pos(pt);
    let p = EdgeSample {
        now: nt_tick64(),
        x,
        y,
        half: s(150.0),
        drift: s(32.0),
        down: ((down as u16) & 0x8000) != 0,
        hold: crate::prefs::NOTCH_HOLD.get(),
    };
    let mut drop = NT_DROP_HOLD.get();
    let want_drop = drop.step(p) && !nt_is_window_movesize();
    NT_DROP_HOLD.set(drop);
    if want_drop {
        NOTCH.edge.set(EdgeHold::default());
        NOTCH.drop.peek.set(true);
        NOTCH.hover_peek.set(false);
        nt_go(NT_PEEK);
        // SAFETY: h is the notch window already created (NOTCH.shown is true).
        unsafe { SetTimer(Some(h), 2, 1800, None) };
        return;
    }
    let mut edge = NOTCH.edge.get();
    let open = edge.step(p);
    NOTCH.edge.set(edge);
    if !open {
        return;
    }
    super::hint::found();
    NOTCH.hover_peek.set(true);
    nt_go(NT_PEEK);
    // leaves soon after the pointer does; timer 2 keeps extending while the pointer is on the notch
    // SAFETY: h is the notch window already created (NOTCH.shown is true).
    unsafe { SetTimer(Some(h), 2, 900, None) };
}

/// Decides when the hidden notch may open from the top edge, so passing or clicking there never triggers it.
/// The pointer must touch the very first pixel row near the center and stay there, almost still, for `hold` ms.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeHold {
    /// Tick and x where the pointer started resting on the edge; `None` while it is elsewhere.
    pub(super) since: Option<(u64, i32)>,
    /// A button was pressed on the edge (a click on a browser tab): wait until the pointer leaves it.
    pub(super) blocked: bool,
}

/// One pointer sample for [`EdgeHold`]. `x` and `y` are relative to the top center of the monitor.
#[derive(Clone, Copy, Debug)]
pub struct EdgeSample {
    pub now: u64,
    pub x: i32,
    pub y: i32,
    /// Half width of the zone, and how far the pointer may drift while resting.
    pub half: i32,
    pub drift: i32,
    /// A mouse button is held.
    pub down: bool,
    /// Rest time in ms; 0 = never open from the edge.
    pub hold: u32,
}

impl EdgeHold {
    /// Feed one sample; true = open now.
    pub fn step(&mut self, p: EdgeSample) -> bool {
        // `y < 0`: the pointer is on another monitor above this one
        if p.hold == 0 || p.y != 0 || p.x.abs() > p.half {
            *self = EdgeHold::default();
            return false;
        }
        if p.down || self.blocked {
            *self = EdgeHold { since: None, blocked: true };
            return false;
        }
        match self.since {
            Some((t, x0)) if (p.x - x0).abs() <= p.drift => {
                if p.now.saturating_sub(t) < p.hold as u64 {
                    return false;
                }
                *self = EdgeHold::default();
                true
            }
            _ => {
                self.since = Some((p.now, p.x));
                false
            }
        }
    }
}

pub(super) fn nt_target(st: i32) -> NtGeo {
    let (y, loose) = nt_place(st);
    let mut g = NtGeo { a: 1.0, y, loose, ..NT_GEO_ZERO };
    let thick = NOTCH.settings.thick.get() as f32;
    match st {
        NT_IDLE => {
            // hidden: a thin fading line; notchalways=1: the line stays visible
            g.w = sf(160.0);
            g.h = sf(10.0);
            g.rad = sf(5.0);
            let shape = crate::prefs::NOTCH_SHAPE.get();
            if in_bar() {
                // In the upper bar it is as high as the bar.
                g.h = crate::hooks::slim_h() as f32 - sf(4.0);
                g.rad = sf(9.0);
            } else if shape == INLINE {
                // No bar to lie in: only a thin line.
                (g.h, g.rad) = (sf(5.0), sf(2.5));
            } else {
                g.h += sf(4.0) * thick;
                g.rad = g.h * 0.5;
            }
            g.a = if nt_always() { 1.0 } else { 0.0 };
        }
        NT_PEEK => {
            if nt_compact() {
                // persistent compact: icon-only pill (cover + equalizer + optional shelf count)
                let shelf_extra = if NOTCH.shelf.items.borrow().is_empty() { 0.0 } else { sf(26.0) };
                g.w = sf(if crate::prefs::NOTCH_COMPACT.get() == 2 { 226.0 } else { 120.0 }) + shelf_extra;
                g.h = sf(30.0);
                g.rad = sf(15.0);
                if in_bar() && crate::prefs::look(crate::bar_fields::Look::TopGap) > 0 {
                    // In a bar that floats it lies in the middle, as high as the idle one.
                    g.h = crate::hooks::slim_h() as f32 - sf(4.0);
                    g.rad = g.rad.min(g.h * 0.5);
                }
            } else {
                if NOTCH.drop.hover.get() || NOTCH.drop.peek.get() {
                    g.w = sf(360.0);
                    g.h = sf(54.0);
                } else if nt_has_media() {
                    g.w = sf(430.0);
                    g.h = sf(62.0);
                } else {
                    g.w = sf(300.0);
                    g.h = sf(46.0);
                }
                g.rad = g.h * 0.5;
            }
        }
        NT_HUD => {
            g.h = sf(44.0);
            g.rad = sf(22.0);
            g.w = sf(270.0);
            if NOTCH.hud.kind.get() == HUD_NOTIF {
                g.w = sf(420.0);
                g.h = sf(74.0);
                g.rad = sf(24.0);
            } else if NOTCH.hud.kind.get() == HUD_MSG {
                let txt = nt_msg_string();
                let tf = TF_S.borrow();
                let f: Option<&IDWriteTextFormat> = tf.as_ref();
                let w = sf(64.0) + measure_text(&txt, f);
                let w = if w < sf(240.0) {
                    sf(240.0)
                } else if w > sf(480.0) {
                    sf(480.0)
                } else {
                    w
                };
                g.w = w.ceil();
            }
        }
        NT_OPEN => {
            // width follows narrow target monitors; smoothly widens & grows taller when a notification is expanded!
            let mon = crate::monitors::target_monitor().monitor;
            let cx = (mon.right - mon.left).max(640);
            let sw = cx as f32 - sf(32.0);
            let notif_exp = !NOTCH.settings_open.get() && NOTCH.tab.get() == NTT_NOTIF && NOTCH.msg.expanded.get() != 0;
            let cards = nt_cards();
            let pad = crate::prefs::NOTCH_PAD.get().clamp(8, 24) as f32;
            let gap = crate::prefs::NOTCH_GAP.get().clamp(6, 20) as f32;
            let w_scale = crate::prefs::NOTCH_WIDTH.get().clamp(75, 125) as f32 / 100.0;
            let h_scale = crate::prefs::NOTCH_HEIGHT.get().clamp(80, 130) as f32 / 100.0;
            let base_w = (2.0 * pad + gap * (cards.len() - 1) as f32 + CARD_W * cards.iter().map(|c| CARDS[*c].1).sum::<f32>()) * w_scale;
            let want_w = sf(base_w.clamp(LEAST_W * 0.80, NT_OPEN_W * 1.25));
            // Without the line for notes the main page is as much lower.
            let low = !NOTCH.settings_open.get() && NOTCH.tab.get() == NTT_HOME && !nt_note_visible() && !NOTCH.edit.on.get();
            let live_base_h = (if notif_exp { 392.0 } else if low { 276.0 } else { 320.0 }) * h_scale;
            let live_h = live_base_h.clamp(220.0, 440.0);
            let edit = NOTCH.edit.on.get();
            let lane = if edit && NOTCH.tab.get() == NTT_HOME { NT_EDIT_LANE } else { 0.0 };
            let mon_h = if edit {
                // The panel for arranging stands below it.
                ((mon.bottom - mon.top) as f32 - y - super::studio::room()) / sf(nt_k())
            } else {
                ((mon.bottom - mon.top).max(600) as f32 / sf(1.0).max(0.5)) - 48.0 - if loose > 0.0 { y / sf(1.0) } else { 0.0 }
            };
            let want_h = sf((live_h + lane).min(mon_h).max(220.0));
            let sw = sw / nt_k();
            g.w = if sw < want_w { sw.floor() } else { want_w };
            g.h = want_h;
            let custom_rad = crate::prefs::NOTCH_CORNERS.get();
            g.rad = if crate::prefs::NOTCH_SHAPE.get() != 0 && !is_on(&look::CURVE) {
                sf(custom_rad as f32)
            } else {
                sf((26.0 * (custom_rad.clamp(0, 32) as f32 / 16.0).clamp(0.35, 1.4)).clamp(6.0, 36.0))
            };
            g.e = 1.0;
        }
        _ => {}
    }
    if matches!(st, NT_PEEK | NT_HUD) && crate::prefs::NOTCH_SHAPE.get() != INLINE {
        // Half as high ends are round in every thickness.
        let round = g.rad >= g.h * 0.5 - 0.5;
        g.h += sf(6.0) * thick;
        g.rad = if round { g.h * 0.5 } else { g.rad };
    }
    if st != NT_IDLE {
        let k = nt_k();
        (g.w, g.h, g.rad) = ((g.w * k).round(), (g.h * k).round(), g.rad * k);
    }
    g
}

// Shrinking: quartic ease-out. Growing: "back" ease-out with c = 0.9 (overshoots ±3.7% around 2/3 of the time, then
// settles back), giving a spring feel without extra frames.
fn nt_ease(t: f32) -> f32 {
    let u = t - 1.0;
    let anim = crate::prefs::NOTCH_ANIM.get();
    if anim == 3 {
        return 1.0;
    }
    if NT_GROW.get() && anim == 0 {
        let c = 0.9f32;
        return 1.0 + (c + 1.0) * u * u * u + c * u * u;
    }
    1.0 - u * u * u * u
}

pub(super) fn nt_cur() -> NtGeo {
    if NOTCH.progress.get() >= 1.0 {
        return NOTCH.target.get();
    }
    let k = nt_ease(NOTCH.progress.get());
    let kc = if k > 1.0 { 1.0 } else { k }; // opacity and shadow do not overshoot the target
    let f = NT_FROM.get();
    let t = NOTCH.target.get();
    NtGeo {
        w: f.w + (t.w - f.w) * k,
        h: f.h + (t.h - f.h) * k,
        rad: f.rad + (t.rad - f.rad) * k,
        e: f.e + (t.e - f.e) * kc,
        a: f.a + (t.a - f.a) * kc,
        y: f.y + (t.y - f.y) * kc,
        loose: f.loose + (t.loose - f.loose) * kc,
    }
}

static NT_ANIM_BOOST: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

pub(super) fn nt_boost_set(on: bool) {
    let was = NT_ANIM_BOOST.get();
    if on && !was {
        NT_ANIM_BOOST.set(true);
        aether_core::anim::boost_begin();
    } else if !on && was {
        NT_ANIM_BOOST.set(false);
        aether_core::anim::boost_end();
    }
}

// Switch state (or new size in the same state) with animation.
pub(super) fn nt_go(st: i32) {
    NT_FROM.set(nt_cur());
    NOTCH.prev.set(NT_STATE.get());
    NT_STATE.set(st);
    // the progress bar and lyrics are only visible in peek/open: only then are timeline events processed right away
    crate::media_worker::set_tl_hot(st == NT_PEEK || st == NT_OPEN);
    let to = nt_target(st);
    NOTCH.target.set(to);
    let mut from = NT_FROM.get();
    if from.a <= 0.0 {
        // Nobody saw it where it was; the bars may have been arranged since.
        (from.y, from.loose) = nt_place(NT_IDLE);
        NT_FROM.set(from);
    }
    NT_GROW.set(to.w * to.h > from.w * from.h + 1.0);
    let wnd = NT_WND.get();
    // SAFETY: GetCapture and ReleaseCapture only read and release this thread's mouse capture.
    unsafe {
        if !wnd.0.is_null() && NOTCH.prev.get() != st && GetCapture() == wnd {
            let _ = ReleaseCapture(); // volume drag interrupted by the state change
        }
    }
    if st == NT_OPEN {
        crate::hooks::desk_menu_close();
    }
    NOTCH.hover.set(-1);
    NOTCH.down.set(-1);
    NOTCH.song.scrub.set(-1.0);
    NOTCH.shelf.press.set((-1, 0, 0));
    if wnd.0.is_null() || !NOTCH.shown.get() || !aether_core::anim::is_enabled() {
        NOTCH.progress.set(1.0);
        if !wnd.0.is_null() && NOTCH.shown.get() {
            notch_render();
            unsafe {
                if in_view(st) {
                    if !IsWindowVisible(wnd).as_bool() {
                        let _ = ShowWindow(wnd, SW_SHOWNOACTIVATE);
                    }
                    let _ = SetWindowPos(
                        wnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                } else {
                    let _ = ShowWindow(wnd, SW_HIDE);
                }
            }
        }
        return;
    }
    NOTCH.progress.set(0.0);
    // SAFETY: wnd is not null; the QPC pointer points to a valid local variable.
    unsafe {
        let mut t0: i64 = 0;
        let _ = QueryPerformanceCounter(&mut t0);
        NT_T0.set(t0);
        nt_boost_set(true);
        aether_core::anim::beat(wnd, 1);
    }
    notch_render();
    // SAFETY: wnd is not null. Leaving hidden or re-entering visible: always assert HWND_TOPMOST so
    // the notch never gets buried behind a top bar, taskbar, or another topmost popup.
    unsafe {
        if in_view(st) {
            if !IsWindowVisible(wnd).as_bool() {
                let _ = ShowWindow(wnd, SW_SHOWNOACTIVATE);
            }
            let _ = SetWindowPos(
                wnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
}

thread_local! {
    /// The bar with layouts for a dragged window is where the notch is.
    static ASIDE: Cell<bool> = const { Cell::new(false) };
}

/// Is there anything of the notch to see in this state?
fn in_view(st: i32) -> bool {
    !ASIDE.get() && (st != NT_IDLE || nt_always())
}

/// The notch makes room for something that is only there for a moment (`Some` = where), and comes back with `None`.
pub fn step_aside(for_what: Option<RECT>) {
    let h = NT_WND.get();
    let mut r = RECT::default();
    // SAFETY: the outputs are ours; without a window there is no rectangle.
    let meets = for_what.is_some_and(|w| unsafe { GetWindowRect(h, &mut r).is_ok() && IntersectRect(&mut RECT::default(), &r, &w).as_bool() });
    if ASIDE.replace(meets) == meets || h.0.is_null() || !NOTCH.shown.get() {
        return;
    }
    // SAFETY: our own window.
    unsafe {
        if meets {
            let _ = ShowWindow(h, SW_HIDE);
        } else if in_view(NT_STATE.get()) {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

// Apply notchalways to the idle state: show (animate to the visible line) or hide (fade, then nt_tick hides it).
// Other states (peek, HUD, open) already show the window and follow this rule when they return to idle.
pub(super) fn nt_idle_apply() {
    let h = NT_WND.get();
    if h.0.is_null() || !NOTCH.shown.get() || NT_STATE.get() != NT_IDLE {
        return;
    }
    if in_view(NT_IDLE) {
        // SAFETY: h is a valid notch window.
        unsafe {
            if !IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
    nt_go(NT_IDLE);
}

pub(super) fn nt_tick() {
    let mut now: i64 = 0;
    let mut fq: i64 = 0;
    // SAFETY: pointer to a valid local variable.
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut fq);
    }
    let anim = crate::prefs::NOTCH_ANIM.get();
    let base_dur = if anim == 3 {
        1.0
    } else if anim == 2 {
        (if NT_GROW.get() { NT_GROW_MS } else { NT_ANIM_MS }) as f32 * 0.55
    } else {
        (if NT_GROW.get() { NT_GROW_MS } else { NT_ANIM_MS }) as f32
    };
    let dur = aether_core::anim::scale_ms(base_dur).max(1.0) as f64;
    let t = ((now - NT_T0.get()) as f64 * 1000.0 / fq as f64 / dur) as f32;
    let done = t >= 1.0;
    NOTCH.progress.set(if done { 1.0 } else { t });
    let wnd = NT_WND.get();
    // SAFETY: KillTimer and ShowWindow only use the notch window handle.
    unsafe {
        if done {
            aether_core::anim::beat_end(wnd, 1);
            nt_boost_set(false);
        }
        if done && !in_view(NT_STATE.get()) {
            // fully hidden: no window, no drawing
            let _ = ShowWindow(wnd, SW_HIDE);
        } else {
            notch_render();
        }
    }
    // Leaving the open state: the shared DIB was as large as the panel; recreated small on the next render.
    if done && NOTCH.prev.get() == NT_OPEN && NT_STATE.get() != NT_OPEN && PANEL_OPEN.get() < 0 {
        release_mem();
        trim_soon();
    }
}
