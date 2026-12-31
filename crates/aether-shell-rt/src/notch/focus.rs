//! The focus timer, and the Timer page. The rules are in `aether_shell_core::focus`.

use crate::drawing::{TF_HUGE, TF_MED, TF_S, TF_XS, rgba, text, wf_text_c};
use crate::notch::state::{HUD_MSG, NT_HUD, NT_OPEN};
use crate::prelude::*;
use crate::theme::PALETTE;
use crate::ids::T_FOCUS;
use crate::win::{kill_timer, set_timer, sf};
use super::ids::{NI_FDOWN, NI_FSKIP, NI_FUP, NI_FVAL, NI_PMGO, NI_PMSTOP, NI_RING};
use super::messages::nt_set_msg;
use super::open::{notch_invalidate, nt_show_temp};
use super::parts::{nt_button, nt_card, nt_chip, nt_hit, nt_inval, nt_ring, nt_sign};
use super::song::nt_mmss;
use super::state::{NOTCH, NT_STATE, NT_WND, nt_local_time};

/// The Timer page.
pub(super) struct FocusState {
    /// Pomodoro: 0 none, 1 running, 2 paused.
    /// Focus session shown instead of the real one, for pictures.
    pub(super) shown: RefCell<Option<aether_shell_core::focus::Focus>>,
    /// The row of the focus tab that is typed into (-1 = none), and what was typed.
    pub(super) editing: Cell<i32>,
    pub(super) typed: RefCell<String>,
}

impl FocusState {
    pub(super) const fn new() -> Self {
        Self {
            shown: RefCell::new(None),
            editing: Cell::new(-1),
            typed: RefCell::new(String::new()),
        }
    }
}

// ---------------------------------------------------------------- focus session (aether_shell_core::focus)
/// The line of the focus session among the live infos.
pub const FOCUS_ID: &str = "aether.focus";

pub(super) fn pm() -> aether_shell_core::focus::Focus {
    NOTCH.focus.shown.borrow().clone().unwrap_or_else(aether_shell_core::focus::current)
}

/// 0 = idle, 1 = running, 2 = paused
pub(super) fn pm_state(f: &aether_shell_core::focus::Focus) -> i32 {
    match f.run {
        aether_shell_core::focus::Run::Idle => 0,
        aether_shell_core::focus::Run::Until(_) => 1,
        aether_shell_core::focus::Run::Paused(_) => 2,
    }
}

pub(super) fn pm_left_of(f: &aether_shell_core::focus::Focus) -> i32 {
    f.left_ms(aether_shell_core::focus::now_ms()).div_ceil(1000) as i32
}

pub(super) fn pm_running() -> bool {
    pm().running()
}

/// Shows the session as a live info and waits for the next moment at which it looks different: the next minute, in the
/// last minute the next second, and the end. Nothing ticks while the session is idle or paused. Without a notch it waits
/// for the end only.
pub(super) fn pm_sync() {
    let wnd = NT_WND.get();
    let f = pm();
    let left = f.left_ms(aether_shell_core::focus::now_ms());
    if wnd.0.is_null() {
        if f.running() {
            set_timer(T_FOCUS, left as u32 + 20); // at most twelve hours
        } else {
            kill_timer(T_FOCUS);
        }
        return;
    }
    if pm_state(&f) == 0 {
        crate::island_host::retract(FOCUS_ID);
    } else {
        use aether_island_sdk::{Activity, ActivityCategory, ActivityPriority, ActivityState};
        let says = if left > 60_000 { format!("{} min", left.div_ceil(60_000)) } else { format!("{} s", left.div_ceil(1000)) };
        let part = 1.0 - (left as f32 / f.total_ms().max(1) as f32).clamp(0.0, 1.0);
        let tr = |s: &str| crate::lang::tr(s).into_owned();
        let round = tr(&format!("Round {} of {}", f.round, f.rounds));
        let a = Activity::new(FOCUS_ID, "Clock", tr(f.phase.label()))
            .category(ActivityCategory::Timer)
            .priority(ActivityPriority::High)
            .state(if f.running() { ActivityState::Running } else { ActivityState::Paused })
            .subtitle(if f.running() { format!("{says} \u{00B7} {round}") } else { format!("{} \u{00B7} {says}", tr("Paused")) })
            .badge(says)
            .progress(part)
            .deep_link("app:clock")
            .action("toggle", if f.running() { "Pause" } else { "Resume" })
            .action("skip", "Skip")
            .action("stop", "Stop");
        crate::island_host::publish(Some(a), None);
    }
    // SAFETY: a timer of the notch window, which exists (checked above).
    unsafe {
        if f.running() {
            let step = if left > 60_000 { 60_000 } else { 1000 };
            let wait = left.saturating_sub(1) % step + 20;
            SetTimer(Some(wnd), 4, wait as u32, None);
        } else {
            let _ = KillTimer(Some(wnd), 4);
        }
    }
}

fn pm_change(f: impl FnOnce(&mut aether_shell_core::focus::Focus)) {
    aether_shell_core::focus::change(f);
    pm_sync();
}

pub(super) fn pm_toggle() {
    pm_change(|f| f.toggle(aether_shell_core::focus::now_ms()));
}

/// A button of the live info.
pub fn focus_act(what: &str) {
    match what {
        "toggle" => pm_toggle(),
        "skip" => pm_change(|f| f.skip(aether_shell_core::focus::now_ms())),
        "stop" => pm_change(|f| f.stop()),
        _ => return,
    }
    notch_invalidate();
}

/// The session was changed by Clock or another part of the desktop.
pub(super) fn pm_news() {
    aether_shell_core::focus::forget();
    pm_sync();
    crate::hooks::widgets_on_second();
    crate::hooks::widgets_second_timer();
    notch_invalidate();
}

/// End the part that is over, ring, and say what comes now.
pub fn focus_end_if_due() {
    if aether_shell_core::focus::current().due(aether_shell_core::focus::now_ms()) {
        if let Some(f) = aether_shell_core::focus::finish_if_due() {
            aether_shell_core::media::tones::once();
            nt_pm_done(&f);
        }
    }
}

/// The end of a part may have come: at the start, and when the timer of a desktop without a notch fires.
pub fn focus_beat() {
    kill_timer(T_FOCUS);
    focus_end_if_due();
    pm_sync();
}

/// Without a notch the shell itself hears that another program changed the session.
pub fn focus_heard(m: u32) -> bool {
    if m < 0xC000 || !NT_WND.get().0.is_null() || m != aether_shell_core::focus::changed_msg() {
        return false;
    }
    pm_news();
    true
}

/// The session for the desktop widget: state (0 = idle, 1 = running, 2 = paused), seconds left, length of this part.
pub fn focus_view() -> (i32, i32, i32) {
    let f = pm();
    (pm_state(&f), pm_left_of(&f), (f.total_ms() / 1000).max(1) as i32)
}

pub fn focus_phase() -> aether_shell_core::focus::Phase {
    pm().phase
}

pub fn focus_toggle() {
    pm_toggle();
    notch_invalidate();
}

/// Stop, or pick the next length while idle.
pub fn focus_reset() {
    pm_change(|f| {
        if f.run == aether_shell_core::focus::Run::Idle {
            const LENGTHS: [u32; 5] = [15, 25, 45, 60, 90];
            let now = f.work / 60;
            f.work = LENGTHS.iter().copied().find(|&m| m > now).unwrap_or(LENGTHS[0]) * 60;
        } else {
            f.stop();
        }
    });
    notch_invalidate();
}

/// The rows of the focus tab: less, more, or a typed length. Row 3 = rounds.
pub(super) fn focus_step(row: i32, by: i32) {
    use aether_shell_core::focus::Phase;
    pm_change(|f| {
        let (p, unit) = match row {
            0 => (Phase::Work, 300),
            1 => (Phase::Rest, 60),
            2 => (Phase::Long, 300),
            _ => {
                f.rounds = f.rounds.saturating_add_signed(by).clamp(1, 12);
                f.round = f.round.min(f.rounds);
                return;
            }
        };
        // From a typed 23 minutes on to 25, not to 28.
        let now = f.length(p);
        let to = if by > 0 { (now / unit + 1) * unit } else { now.saturating_sub(1) / unit * unit };
        f.set_length(p, to.max(60));
    });
}

/// Take over what was typed, when it is a length.
pub(super) fn focus_typed_done() {
    use aether_shell_core::focus::Phase;
    let row = NOTCH.focus.editing.replace(-1);
    let text = std::mem::take(&mut *NOTCH.focus.typed.borrow_mut());
    if let (0..=2, Some(secs)) = (row, aether_shell_core::focus::read_length(&text)) {
        pm_change(|f| f.set_length([Phase::Work, Phase::Rest, Phase::Long][row as usize], secs));
    }
}

/// A character for the length being typed. True = it was for us.
pub(super) fn focus_char(c: u16) -> bool {
    if NOTCH.focus.editing.get() < 0 {
        return false;
    }
    let mut b = NOTCH.focus.typed.borrow_mut();
    match char::from_u32(u32::from(c)) {
        Some('\u{8}') => drop(b.pop()),
        Some(k) if (k.is_ascii_digit() || k == ':') && b.len() < 8 => b.push(k),
        _ => {}
    }
    true
}

/// The time left of a part as a ring; rests are green. A click starts or pauses.
pub(super) fn nt_focus_ring(f: &aether_shell_core::focus::Focus, cx: f32, cy: f32, rad: f32, sw: f32) {
    let p = *PALETTE.borrow();
    let st = pm_state(f);
    let frac = if st == 0 { 0.0 } else { pm_left_of(f) as f32 * 1000.0 / f.total_ms().max(1) as f32 };
    let tone = if f.phase == aether_shell_core::focus::Phase::Work { p.accent } else { rgba(46, 196, 128, 1.0) };
    nt_ring(cx, cy, rad, sw, frac, if st == 2 { p.sub } else { tone });
    nt_hit(cx - rad, cy - rad, cx + rad, cy + rad, NI_RING);
}

// Timer tab: large ring on the left; length, start and stop on the right.
/// The lengths that can be set on the page of the timer.
pub(super) const ROWS: [&str; 4] = ["Focus", "Rest", "Long rest", "Rounds"];

pub(super) fn nt_timer_tab(l: f32, t: f32, r: f32, b: f32) {
    use aether_shell_core::focus::show_length;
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
    let values = [show_length(f.work), show_length(f.rest), show_length(f.long), f.rounds.to_string()];
    for (i, (label, value)) in ROWS.iter().zip(&values).enumerate() {
        let i = i as i32;
        let typed = i < 3 && NOTCH.focus.editing.get() == i;
        let (m0, m1) = (x1 - sf(34.0) - gap - sf(76.0), x1 - sf(34.0) - gap);
        text(label, TF_S.borrow().as_ref(), x0, y, m0 - sf(34.0) - gap - sf(4.0), y + h, p.text, 1.0);
        nt_chip(m0 - gap - sf(34.0), y, m0 - gap, y + h, "\u{2212}", NI_FDOWN + i, false);
        if typed {
            nt_chip(m0, y, m1, y + h, &format!("{}|", NOTCH.focus.typed.borrow()), NI_FVAL + i, true);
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

/// A part of the focus session is over: a message for 5 seconds.
fn nt_pm_done(f: &aether_shell_core::focus::Focus) {
    let text = &aether_shell_core::focus::news(f);
    if NT_WND.get().0.is_null() {
        return crate::popups::message(text, 0xE916, false, 5000);
    }
    nt_set_msg(text);
    NOTCH.hud.kind.set(HUD_MSG);
    NOTCH.msg.warn.set(false);
    NOTCH.msg.glyph.set(0);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 5000);
    }
}
