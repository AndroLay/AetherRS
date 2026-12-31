//! What stands on the taskbar: the list of its items, from the settings and the programs that run.

use aether_shell_rt::bar::{
    G_COUNT, G_LEFT, G_MIDDLE, G_NOTE, G_TITLE, G_TRAY, ITEMS, IT_APP, IT_BAT, IT_BELL, IT_CHEV, IT_CLOCK, IT_MEDIA_MAIN, IT_MEDIA_NEXT,
    IT_MEDIA_PLAY, IT_MEDIA_PREV, IT_NET, IT_SEARCH, IT_START, IT_TASKVIEW, IT_TCLOCK, IT_USB, IT_VOL, Item, MAXITEMS,
    MODE_SEGMENTED, NITEMS, PILLS, P_CLOCK, P_MEDIA, items_ensure,
};
use aether_shell_rt::battery::HAS_BAT;
use aether_shell_rt::clock::{DATE_SHORT, TIME_TZ};
use aether_shell_rt::prefs::own_group;
use aether_shell_rt::drawing::{TF_SS, TF_TRAY, TF_XS, measure_number, measure_text};
use aether_shell_rt::media::MEDIA;
use aether_shell_rt::prefs::{MODE, SMALL, TRAY_CLOCK, look, look_on};
use aether_shell_rt::programs::APPS;
use aether_shell_rt::session::USB_COUNT;
use aether_shell_rt::win::sf;
use crate::bar_fields::Look;
use crate::bar_plan::Part;

/// Does this program have the focus? An index outside the list doesn't.
fn app_fg(i: i32) -> bool {
    let apps = APPS.borrow();
    usize::try_from(i).ok().and_then(|k| apps.get(k)).map_or(false, |a| a.fg)
}

/// Pin (`-1` none, `0` left, `1` right) and number of windows of one program. `APPS` is no longer borrowed when this
/// returns. An index outside the list gives `(-1, 0)`, so it isn't shown.
fn app_pin_nw(i: i32) -> (i32, i32) {
    let apps = APPS.borrow();
    match usize::try_from(i).ok().and_then(|k| apps.get(k)) {
        Some(a) => (a.pin, a.wins.len() as i32),
        None => (-1, 0),
    }
}

/// Adds an item to `ITEMS`; ignored when it is full (`MAXITEMS`).
fn add_item(ty: i32, app: i32, group: i32, w: f32) {
    items_ensure();
    let n = NITEMS.get();
    if n >= MAXITEMS {
        return;
    }
    let w = if matches!(ty, aether_shell_rt::bar::IT_GAP | aether_shell_rt::bar::IT_LINE) { w } else { w + sf(aether_shell_rt::prefs::BAR_SPACE.get() as f32) };
    // the mark matches the focus at once; a new layout doesn't start its animation from zero
    let act = if ty == IT_APP && app >= 0 && app < apps_count() && app_fg(app) { 1.0 } else { 0.0 };
    ITEMS.borrow_mut()[n as usize] = Item { ty, app, group, pill: -1, x: 0.0, w, hov: 0.0, dx: 0.0, act };
    NITEMS.set(n + 1);
}

/// More apps than the screen has room for: they move closer together, down to half their width.
pub(crate) fn squeeze_apps(room: f32) {
    let n = NITEMS.get().max(0) as usize;
    let mut items = ITEMS.borrow_mut();
    let (mut apps, mut rest) = (0.0f32, 0.0f32);
    for it in items.iter().take(n).filter(|i| (0..G_COUNT).contains(&i.group)) {
        *(if it.ty == IT_APP { &mut apps } else { &mut rest }) += it.w;
    }
    if apps + rest <= room || apps <= 0.0 {
        return;
    }
    let k = ((room - rest) / apps).clamp(0.5, 1.0);
    for it in items.iter_mut().take(n).filter(|i| i.ty == IT_APP) {
        it.w = (it.w * k).floor();
    }
}

/// Name to show next to the icon of app `i`: only when names are on and the app is running.
pub fn app_label(i: i32) -> Option<String> {
    if !look_on(Look::Labels) || crate::features::bar_place::bar_side() != 0 {
        return None;
    }
    APPS.borrow().get(i as usize).filter(|a| !a.wins.is_empty() && !a.name.is_empty()).map(|a| a.name.clone())
}

/// Width of an app on the taskbar: the icon, and its name when that is shown.
pub(crate) fn app_w(i: i32, slot: f32) -> f32 {
    app_label(i).map_or(slot, |n| {
        let _own = crate::lang::raw(); // names of programs are not translated
        (slot + measure_text(&n, TF_TRAY.borrow().as_ref()).min(sf(look(Look::LabelLen) as f32)) + sf(8.0)).ceil()
    })
}

/// The apps: pinned ones, then those that only run (a group of their own when that is chosen).
fn build_apps(slot: f32) {
    let split = match MODE.get() {
        MODE_SEGMENTED => aether_shell_rt::prefs::ini_int("shell", "segrun", 1) != 0,
        _ => crate::features::bar_place::dock_look() && aether_shell_rt::prefs::ini_int("shell", "dockrun", 1) != 0,
    };
    let napps = apps_count();
    let resting = look(Look::Pinned) == 0; // pinned apps that are not open
    for i in 0..napps {
        let (pin, nw) = app_pin_nw(i);
        if pin >= 0 && (resting || nw > 0) || (nw > 0 && !split) {
            add_item(IT_APP, i, G_LEFT, app_w(i, slot));
        }
    }
    if split {
        for i in 0..napps {
            let (pin, nw) = app_pin_nw(i);
            if pin < 0 && nw > 0 {
                add_item(IT_APP, i, aether_shell_rt::bar::G_RUN, app_w(i, slot));
            }
        }
    }
}

/// Item type and width of one part. `None` = nothing to show right now (no battery, nothing playing).
/// Widths do not depend on changing numbers, so nothing moves when one changes.
pub fn bar_part(p: Part, stands: bool) -> Option<(i32, f32)> {
    let (ty, w) = bar_part_lying(p)?;
    if !stands {
        return Some((ty, w));
    }
    // Standing, `w` is how tall it is: a picture with one line below it, or a few short lines.
    let one = crate::features::bar_place::tray_w().max(sf(26.0));
    let two = |only: bool| if only { sf(26.0) } else { sf(40.0) };
    Some((ty, match p {
        Part::Search => crate::features::bar_place::slot_w(),
        Part::Sound => two(!look_on(Look::VolPercent)).max(one),
        Part::Battery => two(look(Look::Battery) != 0),
        Part::Clock => two(!look_on(Look::ClockDay)),
        Part::Stat if look(Look::StatWhich) != 0 => sf(34.0),
        Part::Speed => two(look(Look::Speed) != 0),
        Part::Weather | Part::Timer => sf(40.0),
        Part::Stat => sf(58.0),
        Part::Music | Part::Event => one,
        Part::Hidden => sf(26.0),
        _ => w,
    }))
}

fn bar_part_lying(p: Part) -> Option<(i32, f32)> {
    let slot = crate::features::bar_place::slot_w();
    let small = |t: &str| measure_text(t, TF_XS.borrow().as_ref());
    Some(match p {
        Part::Apps | Part::Second => return None,
        Part::Start => (IT_START, slot),
        Part::Search if search_field() => (IT_SEARCH, sf(look(Look::SearchLen) as f32)),
        Part::Search => (IT_SEARCH, slot),
        Part::Tasks => (IT_TASKVIEW, slot),
        Part::Gap => (aether_shell_rt::bar::IT_GAP, sf(look(Look::GapLen) as f32)),
        Part::Line => (aether_shell_rt::bar::IT_LINE, sf(13.0)),
        Part::Stat => (aether_shell_rt::bar::IT_STAT, if look(Look::StatForm) == 1 { small("RAM") + sf(58.0) } else { measure_number("100%", TF_XS.borrow().as_ref()) + small("RAM") + sf(24.0) }),
        Part::Weather if own_group(p) != 0 => (aether_shell_rt::bar::IT_WEATHER, sf(aether_shell_rt::bar::WEATHER_WORDS)),
        Part::Weather => (aether_shell_rt::bar::IT_WEATHER, crate::features::bar_place::tray_w() + measure_text("-38\u{B0}", TF_TRAY.borrow().as_ref()) + sf(8.0)),
        Part::Hidden => (IT_CHEV, sf(if SMALL.get() { 24.0 } else { 28.0 })),
        Part::Keyboard => {
            if !crate::features::kbd::shown() {
                return None;
            }
            (aether_shell_rt::bar::IT_KBD, measure_text("WWW", TF_XS.borrow().as_ref()) + sf(12.0))
        }
        Part::Net => (IT_NET, crate::features::bar_place::net_slot_w()),
        Part::Sound if look_on(Look::VolPercent) => (IT_VOL, crate::features::bar_place::tray_w() + measure_number("100%", TF_TRAY.borrow().as_ref()) + sf(4.0)),
        Part::Sound => (IT_VOL, crate::features::bar_place::tray_w()),
        Part::Battery => {
            if !HAS_BAT.get() {
                return None;
            }
            let w = match look(Look::Battery) {
                1 => sf(38.0), // Number inside capsule
                2 => crate::features::bar_place::tray_w(), // Icon only
                3 => measure_number("100%", TF_TRAY.borrow().as_ref()) + sf(14.0), // Percent only
                _ => crate::features::bar_place::tray_w() + measure_number("100%", TF_TRAY.borrow().as_ref()) + sf(6.0), // Classic + %
            };
            (IT_BAT, w)
        }
        Part::Usb => {
            if USB_COUNT.get() <= 0 {
                return None;
            }
            (IT_USB, crate::features::bar_place::tray_w())
        }
        Part::Printer => {
            if !crate::features::printers::should_show_icon() {
                return None;
            }
            (aether_shell_rt::bar::IT_PRINTER, crate::features::bar_place::tray_w() + sf(4.0))
        }
        Part::Bell => (IT_BELL, crate::features::bar_place::tray_w() + sf(2.0)),
        Part::Clock => {
            // Two lines: "21.41 WIB" / "Thu, 5 Nov"
            let tw = measure_number(TIME_TZ.borrow().as_str(), TF_SS.borrow().as_ref());
            let dw = if look_on(Look::ClockDay) { measure_text(DATE_SHORT.borrow().as_str(), TF_XS.borrow().as_ref()) } else { 0.0 };
            (IT_TCLOCK, tw.max(dw) + sf(20.0))
        }
        Part::Bin => (aether_shell_rt::bar::IT_BIN, crate::features::bar_place::tray_w() + sf(2.0)),
        Part::Desktop => (aether_shell_rt::bar::IT_DESKTOP, if look(Look::Corner) == 1 { sf(14.0) } else { crate::features::bar_place::tray_w() }),
        Part::Desks => (aether_shell_rt::bar::IT_DESKS, crate::shell::widgets::bar_desks_len()?),
        Part::Title => (aether_shell_rt::bar::IT_TITLE, crate::shell::widgets::bar_app_w()),
        Part::Music | Part::Event | Part::Timer | Part::Speed => return crate::shell::widgets::bar_live_part(p),
    })
}

/// Is search a field to type in and not only its sign? A taskbar that stands has no room for it.
pub fn search_field() -> bool {
    look(Look::Search) == 1 && crate::features::bar_place::bar_side() == 0 && !SMALL.get()
}

/// Day and time on one line, as the upper bar of "Top bar and dock" shows them.
pub fn slim_clock() -> String {
    if !look_on(Look::ClockDay) {
        return TIME_TZ.borrow().clone();
    }
    format!("{}   {}", DATE_SHORT.borrow(), TIME_TZ.borrow())
}

fn slim_clock_w() -> f32 {
    let _own = crate::lang::raw();
    measure_number(&slim_clock(), TF_SS.borrow().as_ref()) + sf(20.0)
}

/// The items of the taskbar, in the chosen order: parts before the apps form the left group, the others stand next to
/// the tray.
pub fn build_bottom() {
    let order = aether_shell_rt::prefs::BAR_ORDER.borrow().clone();
    let order = if order.is_empty() { crate::bar_plan::default_order() } else { order };
    let mut group = G_NOTE;
    for (n, p) in order.into_iter().enumerate() {
        if p == Part::Apps {
            build_apps(crate::features::bar_place::slot_w());
            group = G_TRAY;
        } else if p == Part::Second {
            // Switched off, its things stand next to the tray instead of getting lost.
            if crate::features::bar_place::second_edge().is_some() {
                group = aether_shell_rt::bar::G_SECOND;
            }
        } else if crate::features::bar_place::bar_on(p) {
            let split = crate::features::bar_place::split();
            let own = own_group(p);
            let group = if own != 0 && (p == Part::Title || group != aether_shell_rt::bar::G_SECOND) { own } else { group };
            let on = match group {
                aether_shell_rt::bar::G_SECOND => aether_shell_rt::bar::P_SECOND,
                G_TRAY | G_TITLE | G_MIDDLE if split => 2,
                _ => 0,
            };
            let stands = crate::features::bar_place::side_of(on) != 0;
            if let Some((ty, mut w)) = bar_part(p, stands) {
                if on == 2 && p == Part::Clock {
                    w = slim_clock_w();
                }
                if on == 2 && p == Part::Start {
                    w = crate::features::bar_place::tray_w() + sf(6.0);
                }
                add_item(ty, if p.spacer() { n as i32 } else { -1 }, group, w);
            }
        }
    }
}

/// The top pills: the clock, then the media controls when there is a title or artist.
pub fn build_top() {
    if TRAY_CLOCK.get() {
        return; // the taskbar has the clock; without a notch the top of the screen stays free
    }
    // They were not made at the start when the notch was on then.
    for i in [P_CLOCK, P_MEDIA] {
        if PILLS.borrow()[i as usize].h.0.is_null() {
            let h = super::pills::create_pill(i);
            PILLS.borrow_mut()[i as usize].h = h;
        }
    }
    add_item(IT_CLOCK, -1, -1, 0.0);
    let show = {
        let m = MEDIA.borrow();
        m.has && (m.title[0] != 0 || m.artist[0] != 0)
    };
    if show {
        add_item(IT_MEDIA_MAIN, -1, -1, 0.0);
        add_item(IT_MEDIA_PREV, -1, -1, sf(34.0));
        add_item(IT_MEDIA_PLAY, -1, -1, sf(42.0));
        add_item(IT_MEDIA_NEXT, -1, -1, sf(34.0));
    }
}

/// The number of programs, always from `APPS.len()`.
pub fn apps_count() -> i32 {
    APPS.borrow().len() as i32
}
