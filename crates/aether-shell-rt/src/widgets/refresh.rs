//! When a widget is drawn again: a second, a minute, new values. Nothing runs for a widget that nobody sees.

use crate::bar::{IT_MUSIC, IT_SPEED, IT_TIMER, PILLS};
use crate::bar_fields::Look;
use crate::ids::T_WGSEC;
use crate::media::MEDIA;
use crate::prefs::look_on;
use crate::prelude::*;
use crate::sys_metrics::{CPU, GPU, RAM, TEMP, sys_sample};
use crate::win::{kill_timer, set_timer, w12_invalidate};
use super::bar::{bar_event_tick, bar_widget_repaint};
use super::board::{ensure_slot_vecs, wg_slot_to_pill};
use super::busy::busy_sample;
use super::cover::{widget_covered, widgets_cover};
use super::feeds::{Feed, feed_want};
use super::history::wg_kind;
use super::place::{wg_visible, widgets_visibility};
use super::samples::{SAMPLED, hist_push, net_sample};
use super::stage::stage_watch;
use super::state::WG;

/// True when at least one visible Flip Clock widget explicitly enabled live seconds.
fn flip_seconds_active() -> bool {
    if !wg_visible("flipclock") {
        return false;
    }
    let board = WG.board.borrow();
    board.items.iter().any(|p| p.enabled && wg_kind(&p.id) == "flipclock" && p.style.flip_seconds)
}

/// The widgets on screen that show the song; `moving` = only those with something that moves with it.
fn players_seen(moving: bool) -> impl Iterator<Item = &'static str> {
    let with_song = |p: &aether_widget_sdk::WidgetPlacement| match (wg_kind(&p.id), p.style.design) {
        ("mini", d) => Some("mini").filter(|_| !moving || matches!(d, 1 | 2)),
        ("network", 2) => Some("network"),
        ("timer", 1) => Some("timer"),
        _ => None,
    };
    let mut out = [None; 3];
    WG.board.borrow().items.iter().filter(|p| p.enabled).filter_map(with_song).for_each(|id| {
        out[match id { "mini" => 0, "network" => 1, _ => 2 }] = Some(id);
    });
    out.into_iter().flatten().filter(|id| wg_visible(id))
}

/// The calls of `crate::hooks` that the widgets answer. `aetherisland.exe` never names this, so the linker leaves all
/// widgets out of it.
pub const WIDGET_CALLS: crate::hooks::WidgetCalls = crate::hooks::WidgetCalls {
    widgets_on_second: widgets_on_second,
    widgets_second_timer: second_timer,
    widgets_stage_watch: stage_watch,
    widget_temp: || TEMP.get(),
    widgets_visibility: widgets_visibility,
};

/// Tick once a second only while something on screen moves every second (0% idle CPU when paused/idle).
pub(super) fn second_timer() {
    static ON: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
    let media_playing = MEDIA.borrow().status == 4;
    let want = !crate::away::now() && (wg_visible("analog")
        || flip_seconds_active()
        || (media_playing && (wg_visible("media") || players_seen(true).next().is_some() || crate::hooks::bar_live(crate::bar_plan::Part::Music)))
        || (crate::hooks::focus_view().0 == 1 && (wg_visible("timer") || crate::hooks::bar_live(crate::bar_plan::Part::Timer))));
    if want != ON.replace(want) {
        if want {
            set_timer(T_WGSEC, 1000);
        } else {
            kill_timer(T_WGSEC);
        }
    }
}

pub(super) fn invalidate_widget_by_id(target_id: &str) {
    ensure_slot_vecs();
    let ids = WG.ids.borrow();
    let pills = PILLS.borrow();
    for (slot, maybe_id) in ids.iter().enumerate() {
        // All copies of a kind show the same data; a copy by its own name only itself.
        if maybe_id.as_deref().is_some_and(|id| id == target_id || wg_kind(id) == target_id) {
            let pi = wg_slot_to_pill(slot) as usize;
            if let Some(p) = pills.get(pi) {
                if !p.h.0.is_null() && p.shown && !widget_covered(p) {
                    w12_invalidate(p.h, None, false);
                }
            }
        }
    }
}

/// Repaint clock/calendar/agenda widgets only if enabled, shown, and uncovered.
pub fn widgets_on_clock_tick() {
    widgets_cover();
    for id in ["clock", "flipclock", "agenda", "worldclock", "today", "week", "nextup", "year", "moon", "quote", "pc", "devinfo"] {
        invalidate_widget_by_id(id);
    }
    // SAFETY: only returns the time.
    let day = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wDay;
    if WG.month.day.replace(day) != day {
        invalidate_widget_by_id("calendar");
    }
    bar_event_tick();
}

/// Repaint battery and notes widgets on slow 10s status ticks when visible and uncovered.
pub fn widgets_on_status_tick() {
    for id in ["battery", "batteryring", "notes", "todo", "sticky", "notifs", "toggles", "timer"] {
        invalidate_widget_by_id(id);
    }
    for f in [Feed::Drives, Feed::Bin, Feed::Recents, Feed::Photo, Feed::Weather] {
        if wg_visible(f.widget()) || matches!(f, Feed::Weather) && crate::prefs::BAR_WEATHER.get() || f == Feed::Bin && crate::hooks::bar_live(crate::bar_plan::Part::Bin) {
            feed_want(f);
        }
    }
    second_timer();
}

/// Wi-Fi or Bluetooth was switched, or its state was read.
pub fn widgets_on_radio() {
    invalidate_widget_by_id("toggles");
}

/// Repaint calendar and agenda widgets immediately when iCal feeds finish syncing.
pub fn widgets_on_calsync() {
    for id in ["calendar", "agenda", "today", "week", "nextup", "todo"] {
        invalidate_widget_by_id(id);
    }
    bar_event_tick();
}

/// `T_SYSW`: one sample for every system widget on screen.
pub fn widgets_on_sample() {
    sys_sample();
    hist_push(0, CPU.get().max(0.0));
    hist_push(1, RAM.get().max(0.0));
    hist_push(2, GPU.get().max(0.0));
    if wg_visible("network") || crate::hooks::bar_live(crate::bar_plan::Part::Speed) {
        net_sample();
    }
    if wg_visible("topapps") {
        busy_sample(&WG.busy);
    }
    super::face_cores::cores_sample();
    for id in SAMPLED {
        if id == "system" && super::samples::system_same() {
            continue;
        }
        invalidate_widget_by_id(id);
    }
    if crate::prefs::BAR_STAT.get() {
        bar_widget_repaint(crate::bar::IT_STAT);
    }
    if crate::hooks::bar_live(crate::bar_plan::Part::Speed) {
        bar_widget_repaint(IT_SPEED);
    }
}

/// `T_WGSEC`: widgets with a moving second hand, active media playback timeline, or focus countdown.
pub fn widgets_on_second() {
    crate::hooks::focus_end_if_due(); // only matters where there is no notch
    invalidate_widget_by_id("analog");
    if flip_seconds_active() {
        invalidate_widget_by_id("flipclock");
    }
    if MEDIA.borrow().status == 4 {
        invalidate_widget_by_id("media");
        players_seen(true).for_each(invalidate_widget_by_id);
        // Without time and line nothing on it moves.
        if crate::hooks::bar_live(crate::bar_plan::Part::Music) && (look_on(Look::SongTime) || look_on(Look::SongLine)) {
            bar_widget_repaint(IT_MUSIC);
        }
    }
    invalidate_widget_by_id("timer");
    if crate::hooks::bar_live(crate::bar_plan::Part::Timer) {
        bar_widget_repaint(IT_TIMER);
    }
}

/// Another song, or it stopped or went on. In the shell the taskbar draws all cards again.
pub(crate) fn widgets_on_media() {
    invalidate_widget_by_id("media");
    players_seen(false).for_each(invalidate_widget_by_id);
}

/// The volume changed.
pub fn widgets_on_volume() {
    invalidate_widget_by_id("sound");
    invalidate_widget_by_id("toggles");
}
