//! Messages in the notch: showing one, its sound, and the page with all of them.

use crate::bar::PN_CAL;
use crate::drawing::{
    RT, TF_BS, TF_GLYPH, TF_GLYPH_LG, TF_GLYPH_SM, TF_S, TF_SS, TF_XS, bt_card, fill_rr, glyph, measure_text, rf,
    rgba, text, wf_text_c,
};
use crate::icons::{Icon, draw_icon_at, icon_free, icon_from_exe_file, icon_from_parsing_name};
use crate::notch::state::{HUD_MSG, HUD_NOTIF, NT_HUD, NT_OPEN};
use crate::notifications::{NotifGroup, NotifRecord, NtNotif};
use crate::prefs::{NOTCH_HUD, NOTCH_ON};
use crate::prelude::*;
use crate::theme::{LIGHT, PALETTE};
use crate::win::{s, sf};
use super::ids::{
    NI_NOTIF, NI_NOTIF_CENTER, NI_NOTIF_CLEAR, NI_NOTIF_COPY, NI_NOTIF_DISMISS, NI_NOTIF_GROUP, NI_NOTIF_GROUP_X,
    NI_NOTIF_HUD_X, NI_NOTIF_OPEN, NI_NOTIF_ROW, NI_NOTIF_SRC,
};
use super::open::{nt_close, nt_show_temp};
use super::parts::{nt_button, nt_card, nt_hit, nt_inval, nt_text_r};
use super::place::nt_go;
use super::state::{NOTCH, NT_STATE, NT_WND, nt_tick64};

pub(super) const NT_NOTIF_VIS_MAX: usize = 12;
/// Messages.
pub(super) struct MessageState {
    /// HUD_MSG message glyph in red (network warnings, etc.). Reset on every nt_set_msg.
    pub(super) red: Cell<bool>,
    pub(super) current: RefCell<Option<NtNotif>>,
    pub(super) queue: RefCell<std::collections::VecDeque<NtNotif>>,
    pub(super) scroll: Cell<f32>,
    pub(super) expanded: Cell<u64>,
    pub(super) copied: Cell<(u64, u64)>,
    pub(super) visible: RefCell<Vec<u64>>,
    /// The program whose messages are unfolded, and the programs with a line of their own on the screen.
    pub(super) open_group: RefCell<String>,
    pub(super) groups: RefCell<Vec<String>>,
    /// The icon of the program a message is about.
    pub(super) app_icon: RefCell<Option<Icon>>,
    pub(super) text: RefCell<String>,
    pub(super) warn: Cell<bool>,
    pub(super) glyph: Cell<u16>,
}

impl MessageState {
    pub(super) const fn new() -> Self {
        Self {
            red: Cell::new(false),
            current: RefCell::new(None),
            queue: RefCell::new(std::collections::VecDeque::new()),
            scroll: Cell::new(0.0),
            expanded: Cell::new(0),
            copied: Cell::new((0, 0)),
            visible: RefCell::new(Vec::new()),
            open_group: RefCell::new(String::new()),
            groups: RefCell::new(Vec::new()),
            app_icon: RefCell::new(None),
            text: RefCell::new(String::new()),
            warn: Cell::new(false),
            glyph: Cell::new(0),
        }
    }
}

static NT_NOTIF_MAX_SCROLL: SyncCell<Cell<f32>> = SyncCell::new(Cell::new(0.0));
const NT_NOTIF_MS: u32 = 5500;

pub(super) fn nt_notif_wheel(delta: i32) {
    let max_sc = NT_NOTIF_MAX_SCROLL.get();
    if max_sc <= 0.5 {
        return;
    }
    let step = -(delta as f32 / 120.0) * sf(48.0);
    NOTCH.msg.scroll.set((NOTCH.msg.scroll.get() + step).clamp(0.0, max_sc));
    nt_inval();
}

/// One-line message in the island: `glyph` 0 = info icon, `red` = red glyph (warning).
/// Does not override a notification that is showing; not shown in full screen (NOTCH.shown false).
pub fn notch_alert(text: &str, glyph: u16, red: bool, ms: u32) {
    if NOTCH_HUD.get() && NT_WND.get().0.is_null() {
        return crate::popups::message(text, glyph, red, ms);
    }
    if !NOTCH_HUD.get() || NT_WND.get().0.is_null() || !NOTCH.shown.get() {
        return;
    }
    if NT_STATE.get() == NT_HUD && NOTCH.hud.kind.get() == HUD_NOTIF {
        return;
    }
    nt_set_msg(text);
    *NOTCH.msg.app_icon.borrow_mut() = crate::starting::program_of(text).and_then(|p| icon_from_exe_file(&p, 64)).map(|src| {
        let mut i = Icon::new();
        i.src = Some(src);
        i
    });
    NOTCH.msg.red.set(red);
    NOTCH.msg.warn.set(false);
    NOTCH.msg.glyph.set(glyph);
    NOTCH.hud.kind.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, ms);
    }
}

/// A sound of the chosen theme (`[shell] sounds`). true = it was played, or there shall be none.
pub(super) fn nt_sound(what: &str) -> bool {
    use crate::prefs::{ini_int, ini_string};
    use std::sync::atomic::{AtomicU64, Ordering};
    let theme = ini_string("shell", "sounds", "windows", 16);
    if theme == "none" || theme == "windows" {
        return true;
    }
    // Debounce charger/battery status chimes so smart-charging fluctuation never loops tones.
    static LAST_SYS_TONE: AtomicU64 = AtomicU64::new(0);
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let prev = LAST_SYS_TONE.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 4000 {
        return true;
    }
    LAST_SYS_TONE.store(now, Ordering::Relaxed);
    !crate::hooks::dnd_is_on() && aether_shell_core::media::tones::desktop(&theme, what, ini_int("shell", "soundvol", 60).clamp(0, 100) as u32)
}

/// `own`: it does not come from Windows, so nothing has made a sound for it yet.
fn play_notif_sound(app: &str, title: &str, own: bool) {
    use crate::prefs::ini_int;
    use std::sync::atomic::{AtomicU64, Ordering};
    if ini_int("shell", "notifsound", 1) == 0 || crate::hooks::dnd_is_on() {
        return;
    }
    // Never chime during the first 5 seconds after shell startup/restart.
    static START_TICK: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let started = *START_TICK.get_or_init(|| now);
    if now.saturating_sub(started) < 5000 {
        return;
    }
    // Respect fullscreen games / presentation / busy Focus Assist state.
    if let Ok(q) = unsafe { windows::Win32::UI::Shell::SHQueryUserNotificationState() } {
        use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP};
        if q != QUNS_ACCEPTS_NOTIFICATIONS && q != QUNS_APP {
            return;
        }
    }
    static LAST_CHIME: AtomicU64 = AtomicU64::new(0);
    let prev = LAST_CHIME.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 1500 {
        return;
    }
    LAST_CHIME.store(now, Ordering::Relaxed);
    chime(app, title, own);
}

/// The sound a notification of this app makes, as chosen in Settings.
pub(super) fn chime(app: &str, title: &str, own: bool) {
    use crate::prefs::{ini_int, ini_string};
    let cat = aether_shell_core::media::tones::classify_notif_category(app, title);
    let key = match cat {
        "msg" => "notifsound_msg",
        "mail" => "notifsound_mail",
        "alert" => "notifsound_alert",
        _ => "notifsound_general",
    };
    let theme = ini_string("shell", "sounds", "windows", 16);
    let choice = ini_string("shell", key, "default", 32);
    // When using the native Windows sound scheme with default notification sound, let Windows play
    // each notification's own sound (or remain silent for silent toasts) without a duplicate synthetic chime.
    if (choice == "default" || choice == "windows") && theme == "windows" {
        if own {
            aether_shell_core::media::tones::windows_reminder();
        }
        return;
    }
    let custom = ini_string("shell", "notifsound_custom", "", 520);
    let vol = ini_int("shell", "soundvol", 60).clamp(0, 100) as u32;
    let _ = aether_shell_core::media::tones::play_notification(&choice, &custom, &theme, cat, vol, false);
}

fn nt_notif_show(n: NtNotif) {
    *NOTCH.msg.current.borrow_mut() = Some(n);
    NOTCH.hud.kind.set(HUD_NOTIF);
    nt_show_temp(NT_HUD, NT_NOTIF_MS);
}

/// New Windows notification. Goes into history; plays notification chime; shown as a card in the island.
pub fn notch_notify(n: NtNotif) {
    match &n.reminder {
        Some(_) => play_notif_sound("calendar", "", true),
        None => play_notif_sound(&n.app, &n.title, false),
    }
    notch_show_notif(n);
}

/// Shows a notification card without the chime, for in-island messages such as a missing app.
fn notch_show_notif(n: NtNotif) {
    // A reminder has buttons, and only a card has room for them.
    if n.reminder.is_some() || crate::popups::cards() || !NOTCH_ON.get() || NT_WND.get().0.is_null() || !NOTCH.shown.get() {
        return crate::popups::card(n);
    }
    let st = NT_STATE.get();
    if st == NT_OPEN {
        nt_inval();
        return;
    }
    if st == NT_HUD && NOTCH.hud.kind.get() == HUD_NOTIF {
        let mut q = NOTCH.msg.queue.borrow_mut();
        if q.len() < 6 {
            q.push_back(n);
        }
        return;
    }
    nt_notif_show(n);
}

/// Called when the HUD ends: show the next notification if any. true = something was shown.
pub(super) fn nt_notif_next() -> bool {
    let next = NOTCH.msg.queue.borrow_mut().pop_front();
    match next {
        Some(n) => {
            nt_notif_show(n);
            true
        }
        None => false,
    }
}

/// Icons of the apps that sent notifications, by AUMID. An empty icon = there is none; it is not looked up again.
static NT_APP_ICONS: SyncCell<RefCell<Vec<(String, Icon)>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Draw the icon of `aumid` in a square at (x, y). False when the app has none.
pub(crate) fn nt_app_icon(aumid: &str, x: f32, y: f32, size: f32) -> bool {
    if aumid.is_empty() || crate::hooks::is_balloon_aumid(aumid) {
        return false;
    }
    let at = NT_APP_ICONS.borrow().iter().position(|i| i.0 == aumid);
    let at = at.unwrap_or_else(|| {
        let mut ic = Icon::new();
        // No borrow held: reading an icon can deliver messages.
        ic.src = icon_from_parsing_name(&format!("shell:AppsFolder\\{aumid}"), s(40.0));
        let mut v = NT_APP_ICONS.borrow_mut();
        if v.len() >= 40 {
            let mut old = v.remove(0).1;
            icon_free(&mut old);
        }
        v.push((aumid.to_string(), ic));
        v.len() - 1
    });
    let mut v = NT_APP_ICONS.borrow_mut();
    let ic = &mut v[at].1;
    if ic.src.is_none() {
        return false;
    }
    draw_icon_at(ic, x, y, size, 1.0);
    true
}

/// Notification card: icon circle, app name, timestamp, title, body, and interactive dismiss `×`.
pub(super) fn nt_draw_notif(w: f32, h: f32) {
    let p = *PALETTE.borrow();
    let cur = NOTCH.msg.current.borrow().clone();
    let Some(n) = cur else {
        return;
    };
    let cx = sf(34.0);
    let cy = h * 0.5;
    let x_sz = sf(22.0);
    let xl = w - sf(12.0) - x_sz;
    let xt = (h - x_sz) * 0.5;
    nt_hit(0.0, 0.0, xl - sf(4.0), h, NI_NOTIF);
    nt_hit(xl, xt, xl + x_sz, xt + x_sz, NI_NOTIF_HUD_X);

    if !nt_app_icon(&n.aumid, cx - sf(17.0), cy - sf(17.0), sf(34.0)) {
        fill_rr(cx - sf(18.0), cy - sf(18.0), cx + sf(18.0), cy + sf(18.0), sf(12.0), p.accent_soft, 1.0);
        glyph(0xEA8F, TF_GLYPH.borrow().as_ref(), cx, cy, sf(10.0), p.accent_ink, 1.0);
    }
    let tx = sf(62.0);
    let r = xl - sf(8.0);
    let src = crate::notifications::clean_source_label(&n.app, &n.aumid, &n.source);
    let app = if !n.app.is_empty() && !src.eq_ignore_ascii_case(&n.app) {
        format!("{} \u{00B7} {}", n.app, src)
    } else if !n.app.is_empty() {
        n.app.clone()
    } else {
        src
    };
    let when = crate::notifications::format_notif_when(&n.time, n.t);
    let aw = measure_text(&when, TF_XS.borrow().as_ref());
    text(&app, TF_XS.borrow().as_ref(), tx, sf(10.0), r - aw - sf(8.0), sf(27.0), p.sub, 1.0);
    nt_text_r(&when, TF_XS.borrow().as_ref(), r, sf(10.0), sf(27.0), p.sub);
    let title = if n.title.is_empty() { app.clone() } else { n.title.clone() };
    text(crate::lang::keep(&title), TF_BS.borrow().as_ref(), tx, sf(26.0), r, sf(46.0), p.text, 1.0);
    if !n.body.is_empty() {
        text(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), tx, sf(45.0), r, sf(63.0), p.sub, 1.0);
    }
    let hot_x = NOTCH.hover.get() == NI_NOTIF_HUD_X;
    if hot_x {
        fill_rr(xl, xt, xl + x_sz, xt + x_sz, sf(11.0), p.hover, 1.0);
    }
    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), xl + x_sz * 0.5, xt + x_sz * 0.5, sf(7.0), if hot_x { p.text } else { p.sub }, 1.0);
}

fn nt_notif_row_h(n: &NotifRecord, expanded: bool, text_w: f32) -> f32 {
    if !expanded {
        return sf(34.0);
    }
    let title_h = if n.title.is_empty() {
        0.0
    } else {
        crate::drawing::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), text_w).clamp(sf(16.0), sf(40.0))
    };
    let body_h = if n.body.is_empty() {
        0.0
    } else {
        crate::drawing::measure_text_wrap_h(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), text_w).clamp(sf(15.0), sf(76.0))
    };
    (sf(30.0) + title_h + if body_h > 0.0 { body_h + sf(4.0) } else { 0.0 } + sf(32.0)).clamp(sf(98.0), sf(186.0))
}

/// A line of the list: all messages of a program (unfolded or not), or one message (inside its group or alone).
enum Line<'a> {
    Head(NotifGroup<'a>, bool),
    One(&'a NotifRecord, bool),
}

/// Two or more messages of a program share a line, like in the calendar panel. The one that is unfolded shows them below it.
fn nt_notif_lines(list: &[NotifRecord]) -> Vec<Line<'_>> {
    let unfolded = NOTCH.msg.open_group.borrow().clone();
    let mut lines = Vec::new();
    for g in crate::notifications::notif_groups(list) {
        if let [one] = g.items[..] {
            lines.push(Line::One(one, false));
            continue;
        }
        let open = g.key.eq_ignore_ascii_case(&unfolded);
        let inside = if open { g.items.clone() } else { Vec::new() };
        lines.push(Line::Head(g, open));
        lines.extend(inside.into_iter().map(|n| Line::One(n, true)));
    }
    lines
}

/// The line of a program: its icon, how many there are, and what the newest one says. `clip` = top and bottom of the list.
fn nt_notif_head(g: &NotifGroup, open: bool, (l, y, r, b): (f32, f32, f32, f32), clip: (f32, f32)) {
    let slot = {
        let mut shown = NOTCH.msg.groups.borrow_mut();
        if shown.len() >= NT_NOTIF_VIS_MAX {
            return;
        }
        shown.push(g.key.clone());
        shown.len() as i32 - 1
    };
    let p = *PALETTE.borrow();
    let (id, x_id) = (NI_NOTIF_GROUP + slot, NI_NOTIF_GROUP_X + slot);
    let hov = NOTCH.hover.get();
    let col = if g.nl_source { rgba(56, 189, 248, 1.0) } else { p.accent };
    let tint = |a: f32| D2D1_COLOR_F { a, ..col };
    let newest = g.items[0];
    let small = TF_XS.borrow();
    let small = small.as_ref();
    if open {
        fill_rr(l - sf(2.0), y, r + sf(2.0), b, sf(7.0), tint(0.14), 1.0);
    } else {
        // The edge of a second card behind it: there is more.
        fill_rr(l + sf(8.0), b - sf(3.0), r - sf(8.0), b, sf(3.0), p.line, 0.6);
        let bg = if hov == id || hov == x_id { p.hover } else { p.chip };
        bt_card(l - sf(2.0), y, r + sf(2.0), b - sf(2.0), sf(7.0), &bg, &p.line, 1.0);
    }
    let seen = |top: f32, bottom: f32| Some((top.max(clip.0), bottom.min(clip.1))).filter(|(t, b)| b > t);
    if let Some((t, b)) = seen(y, b) {
        nt_hit(l - sf(2.0), t, r + sf(2.0), b, id);
    }
    let mid = (y + b) * 0.5;
    let x = l + if nt_app_icon(&newest.aumid, l + sf(10.0), mid - sf(9.0), sf(18.0)) { sf(34.0) } else { sf(10.0) };

    let x_l = r - sf(20.0);
    if hov == x_id {
        fill_rr(x_l, mid - sf(10.0), r, mid + sf(10.0), sf(6.0), rgba(239, 68, 68, 0.24), 1.0);
    }
    let x_col = if hov == x_id { rgba(248, 113, 113, 1.0) } else { p.sub };
    glyph(0xE711, TF_GLYPH_SM.borrow().as_ref(), x_l + sf(10.0), mid, sf(6.5), x_col, 0.9);
    if let Some((t, b)) = seen(mid - sf(10.0), mid + sf(10.0)) {
        nt_hit(x_l, t, r + sf(2.0), b, x_id);
    }
    let chevron = x_l - sf(12.0);
    glyph(if open { 0xE70E } else { 0xE70D }, TF_GLYPH_SM.borrow().as_ref(), chevron, mid, sf(6.5), p.sub, 0.9);
    let when = crate::notifications::format_notif_when(&newest.time, newest.tick_ms);
    let when_r = chevron - sf(10.0);
    let when_l = when_r - measure_text(&when, small).min(sf(96.0));
    nt_text_r(&when, small, when_r, y, b, p.sub);

    let many = g.items.len().to_string();
    let many_w = (measure_text(&many, small) + sf(12.0)).max(sf(20.0));
    let name_w = measure_text(&g.key, small).min((when_l - x - many_w - sf(20.0)).clamp(sf(48.0), sf(160.0)));
    text(crate::lang::keep(&g.key), small, x, y, x + name_w + sf(2.0), b, col, 1.0);
    let c = x + name_w + sf(6.0);
    fill_rr(c, mid - sf(8.0), c + many_w, mid + sf(8.0), sf(8.0), col, 0.92);
    wf_text_c(&many, small, c + many_w * 0.5, mid - sf(9.0), mid + sf(9.0), &rgba(255, 255, 255, 1.0));
    let text_l = c + many_w + sf(8.0);
    if !open && when_l - text_l > sf(40.0) {
        let says = [newest.title.as_str(), newest.body.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{2014} ");
        text(crate::lang::keep(&says), small, text_l, y, when_l - sf(8.0), b, p.text, 1.0);
    }
}

/// Scrollable interactive notification list in the open notch:
/// single-click expands wider/taller with full message + Open/Copy/Delete pills,
/// double-click opens the app immediately, clickable App·Source badge opens source directly!
fn nt_notif_list(l: f32, t: f32, r: f32, b: f32) -> bool {
    let p = *PALETTE.borrow();
    let list = crate::notifications::recent_notifications();
    NOTCH.msg.visible.borrow_mut().clear();
    NOTCH.msg.groups.borrow_mut().clear();
    if list.is_empty() {
        NOTCH.msg.scroll.set(0.0);
        NT_NOTIF_MAX_SCROLL.set(0.0);
        NOTCH.msg.open_group.borrow_mut().clear();
        return false;
    }
    let exp_id = NOTCH.msg.expanded.get();
    let vp_h = (b - t).max(sf(32.0));
    let gap = sf(4.0);
    let text_w = (r - l - sf(28.0)).max(sf(160.0));
    let lines = nt_notif_lines(&list);
    let inset = sf(12.0);
    let heights: Vec<f32> = lines
        .iter()
        .map(|line| match line {
            Line::Head(..) => sf(34.0),
            Line::One(n, inside) => nt_notif_row_h(n, exp_id != 0 && n.id == exp_id, text_w - if *inside { inset } else { 0.0 }),
        })
        .collect();
    let total_h: f32 = heights.iter().sum::<f32>() + gap * heights.len().saturating_sub(1) as f32;
    let max_scroll = (total_h - vp_h).max(0.0);
    NT_NOTIF_MAX_SCROLL.set(max_scroll);
    let scroll = NOTCH.msg.scroll.get().clamp(0.0, max_scroll);
    NOTCH.msg.scroll.set(scroll);
    let has_sb = max_scroll > 1.0;
    let cr = if has_sb { r - sf(9.0) } else { r };

    {
        let rt_g = RT.borrow();
        if let Some(rt) = rt_g.as_ref() {
            unsafe {
                rt.PushAxisAlignedClip(
                    &rf(l - sf(4.0), t, r + sf(4.0), b),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
            }
        }
    }

    let hov = NOTCH.hover.get();
    let now_ms = nt_tick64();
    let (copied_id, copied_t) = NOTCH.msg.copied.get();
    let nl_accent = rgba(56, 189, 248, 1.0);
    let del_red = rgba(248, 113, 113, 1.0);
    let white = rgba(255, 255, 255, 1.0);
    let mut cur_y = t - scroll;
    let mut vis: Vec<u64> = Vec::new();

    let left = l;
    for (line, &rh) in lines.iter().zip(&heights) {
        let y = cur_y;
        let row_b = y + rh;
        cur_y = row_b + gap;
        if row_b <= t || y >= b {
            continue;
        }
        let (n, inside) = match line {
            Line::Head(g, open) => {
                nt_notif_head(g, *open, (left, y, cr, row_b), (t, b));
                continue;
            }
            Line::One(n, inside) => (*n, *inside),
        };
        if vis.len() >= NT_NOTIF_VIS_MAX {
            break;
        }
        let l = if inside { left + inset } else { left };
        let slot = vis.len() as i32;
        vis.push(n.id);

        let exp = exp_id != 0 && n.id == exp_id;
        let row_id = NI_NOTIF_ROW + slot;
        let src_id = NI_NOTIF_SRC + slot;
        let open_id = NI_NOTIF_OPEN + slot;
        let copy_id = NI_NOTIF_COPY + slot;
        let del_id = NI_NOTIF_DISMISS + slot;
        let is_hot = hov == row_id || hov == src_id || hov == open_id || hov == copy_id || hov == del_id;
        let bar_col = if n.nl_source { nl_accent } else { p.accent };

        let hit_t = y.max(t);
        let hit_b = row_b.min(b);
        if exp {
            let bg = if LIGHT.get() { rgba(0, 0, 0, 0.05) } else { rgba(255, 255, 255, 0.07) };
            bt_card(l - sf(2.0), y, cr + sf(2.0), row_b, sf(9.0), &bg, &bar_col, 1.0);
        } else if is_hot {
            fill_rr(l - sf(2.0), y, cr + sf(2.0), row_b, sf(7.0), p.hover, 1.0);
        }
        fill_rr(l + sf(2.0), y + sf(6.0), l + sf(5.0), row_b - sf(6.0), sf(1.5), bar_col, 1.0);
        if hit_b > hit_t {
            nt_hit(l - sf(2.0), hit_t, cr + sf(2.0), hit_b, row_id);
        }

        let src_label = crate::notifications::clean_source_label(&n.app, &n.aumid, &n.source);
        let app_src = if !n.app.is_empty() && !src_label.eq_ignore_ascii_case(&n.app) {
            format!("{} \u{00B7} {}", n.app, src_label)
        } else if !n.app.is_empty() {
            n.app.clone()
        } else {
            src_label.clone()
        };
        let when = crate::notifications::format_notif_when(&n.time, n.tick_ms);
        let tw = measure_text(&when, TF_XS.borrow().as_ref()).min(sf(96.0));
        let x_sz = sf(20.0);
        let x_l = cr - x_sz;
        let time_r = if exp { cr - sf(6.0) } else { x_l - sf(6.0) };

        let icon_y = if exp { y + sf(5.0) } else { y + (rh - sf(18.0)) * 0.5 };
        // In a group its line already names the program; only another source is worth a badge.
        let bare = inside && !exp && src_label.eq_ignore_ascii_case(&crate::notifications::notif_group_key(n));
        let has_icon = !bare && nt_app_icon(&n.aumid, l + sf(10.0), icon_y, sf(18.0));
        let badge_l = l + if has_icon { sf(34.0) } else { sf(10.0) };
        let badge_txt = format!("{app_src} \u{2197}");
        let badge_max_w = ((time_r - tw - badge_l - sf(8.0)).max(sf(56.0))).min(if exp { sf(260.0) } else { sf(160.0) });
        let bw = if bare { -sf(6.0) } else { (measure_text(&badge_txt, TF_XS.borrow().as_ref()) + sf(10.0)).min(badge_max_w).max(sf(44.0)) };
        let badge_t = if exp { y + sf(5.0) } else { y + (rh - sf(18.0)) * 0.5 };
        let badge_b = badge_t + sf(18.0);
        let badge_bg = D2D1_COLOR_F {
            r: bar_col.r,
            g: bar_col.g,
            b: bar_col.b,
            a: if hov == src_id { 0.30 } else { 0.17 },
        };
        if !bare {
            fill_rr(badge_l, badge_t, badge_l + bw, badge_b, sf(6.0), badge_bg, 1.0);
            if badge_b > t && badge_t < b {
                nt_hit(badge_l, badge_t.max(t), badge_l + bw, badge_b.min(b), src_id);
            }
            text(&badge_txt, TF_XS.borrow().as_ref(), badge_l + sf(5.0), badge_t, badge_l + bw - sf(3.0), badge_b, bar_col, 1.0);
        }

        if !exp {
            let line = if n.body.is_empty() {
                n.title.clone()
            } else if n.title.is_empty() {
                n.body.clone()
            } else {
                format!("{} \u{2014} {}", n.title, n.body)
            };
            let text_r = time_r - tw - sf(8.0);
            text(crate::lang::keep(&line), TF_XS.borrow().as_ref(), badge_l + bw + sf(8.0), y, text_r, row_b, p.text, 1.0);
            nt_text_r(&when, TF_XS.borrow().as_ref(), time_r, y, row_b, p.sub);
            let x_t = y + (rh - x_sz) * 0.5;
            if hov == del_id {
                fill_rr(x_l, x_t, cr, x_t + x_sz, sf(6.0), rgba(239, 68, 68, 0.24), 1.0);
            }
            glyph(
                0xE711,
                TF_GLYPH_SM.borrow().as_ref(),
                x_l + x_sz * 0.5,
                y + rh * 0.5,
                sf(6.5),
                if hov == del_id { del_red } else { p.sub },
                if is_hot { 1.0 } else { 0.65 },
            );
            if x_t + x_sz > t && x_t < b {
                nt_hit(x_l, x_t.max(t), cr + sf(2.0), (x_t + x_sz).min(b), del_id);
            }
        } else {
            nt_text_r(&when, TF_XS.borrow().as_ref(), time_r, badge_t, badge_b, p.sub);
            let mut ty = badge_b + sf(5.0);
            let tr = cr - sf(8.0);
            if !n.title.is_empty() {
                let th = crate::drawing::measure_text_wrap_h(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), tr - badge_l).clamp(sf(16.0), sf(40.0));
                crate::drawing::text_wrap(crate::lang::keep(&n.title), TF_SS.borrow().as_ref(), badge_l, ty, tr, ty + th, p.text, 1.0);
                ty += th + sf(3.0);
            }
            if !n.body.is_empty() {
                let bh = (row_b - sf(32.0) - ty).max(sf(15.0));
                crate::drawing::text_wrap(crate::lang::keep(&n.body), TF_XS.borrow().as_ref(), badge_l, ty, tr, ty + bh, p.sub, 1.0);
            }
            // Expanded inline action bar: Open | Copy | Double-click hint | Delete
            let ab_b = row_b - sf(6.0);
            let ab_t = ab_b - sf(22.0);
            let mut ax = badge_l;
            let open_w = sf(62.0);
            fill_rr(ax, ab_t, ax + open_w, ab_b, sf(7.0), bar_col, if hov == open_id { 1.0 } else { 0.90 });
            if ab_b > t && ab_t < b {
                nt_hit(ax, ab_t.max(t), ax + open_w, ab_b.min(b), open_id);
            }
            wf_text_c("Open", TF_XS.borrow().as_ref(), ax + open_w * 0.5, ab_t, ab_b, &white);
            ax += open_w + sf(6.0);

            let is_copied = copied_id == n.id && now_ms.saturating_sub(copied_t) < 1600;
            let copy_w = sf(60.0);
            let copy_bg = if hov == copy_id { p.hover } else { p.chip };
            bt_card(ax, ab_t, ax + copy_w, ab_b, sf(7.0), &copy_bg, &p.line, 1.0);
            if ab_b > t && ab_t < b {
                nt_hit(ax, ab_t.max(t), ax + copy_w, ab_b.min(b), copy_id);
            }
            wf_text_c(if is_copied { "Copied" } else { "Copy" }, TF_XS.borrow().as_ref(), ax + copy_w * 0.5, ab_t, ab_b, if is_copied { &bar_col } else { &p.text });

            let del_w = sf(64.0);
            let del_l = tr - del_w;
            let del_bg = rgba(239, 68, 68, if hov == del_id { 0.32 } else { 0.18 });
            fill_rr(del_l, ab_t, tr, ab_b, sf(7.0), del_bg, 1.0);
            if ab_b > t && ab_t < b {
                nt_hit(del_l, ab_t.max(t), tr, ab_b.min(b), del_id);
            }
            wf_text_c("Delete", TF_XS.borrow().as_ref(), del_l + del_w * 0.5, ab_t, ab_b, &del_red);
        }
    }
    *NOTCH.msg.visible.borrow_mut() = vis;

    {
        let rt_g = RT.borrow();
        if let Some(rt) = rt_g.as_ref() {
            unsafe { rt.PopAxisAlignedClip() };
        }
    }

    if has_sb {
        let sb_l = r - sf(4.5);
        let sb_r = r - sf(1.5);
        let max_th = (vp_h - sf(6.0)).max(sf(12.0));
        let min_th = sf(20.0).min(max_th);
        let thumb_h = ((vp_h / total_h) * vp_h).clamp(min_th, max_th);
        let frac = (scroll / max_scroll).clamp(0.0, 1.0);
        let thumb_t = t + frac * (vp_h - thumb_h);
        fill_rr(sb_l, t, sb_r, b, sf(1.5), p.line, 0.45);
        fill_rr(sb_l, thumb_t, sb_r, thumb_t + thumb_h, sf(1.5), p.sub, 0.72);
    }
    true
}

pub(super) fn nt_notif_tab(l: f32, t: f32, r: f32, b: f32) {
    let p = *PALETTE.borrow();
    nt_card(l, t, r, b);
    let pad = sf(12.0);
    let cnt = crate::notifications::history_len();
    let hdr = if cnt > 0 { format!("Notifications ({cnt})") } else { "Notifications".to_string() };
    text(&hdr, TF_SS.borrow().as_ref(), l + pad, t + pad, r - pad - sf(156.0), t + pad + sf(18.0), p.text, 1.0);
    nt_button(r - pad - sf(150.0), t + sf(8.0), r - pad - sf(78.0), t + sf(32.0), "Clear", NI_NOTIF_CLEAR, false);
    nt_button(r - pad - sf(72.0), t + sf(8.0), r - pad, t + sf(32.0), "Open", NI_NOTIF_CENTER, false);
    let top = t + sf(40.0);
    let bot = b - sf(8.0);
    if !nt_notif_list(l + pad, top, r - pad, bot) {
        let cy = (top + b) * 0.5;
        glyph(0xEA8F, TF_GLYPH_LG.borrow().as_ref(), (l + r) * 0.5, cy - sf(14.0), sf(14.0), p.sub, 1.0);
        wf_text_c("No notifications yet", TF_S.borrow().as_ref(), (l + r) * 0.5, cy + sf(6.0), cy + sf(24.0), &p.sub);
    }
}

pub(super) fn nt_open_notif_source(app: &str, aumid: &str, source: &str) {
    nt_close(false);
    if !crate::notifications::open_notification_source(app, aumid, source) {
        notch_missing_app(app);
    }
}

/// Silent in-island message shown when a notification's source app cannot be found.
pub fn notch_missing_app(app: &str) {
    notch_show_notif(NtNotif {
        app: app.trim().to_string(),
        title: "This app is no longer installed".to_string(),
        ..Default::default()
    });
}

// Copy text into NOTCH.msg.text (String), cut at 95 characters (Copy(g_ntMsg, ..., 96) in C).
pub(super) fn nt_set_msg(text: &str) {
    *NOTCH.msg.text.borrow_mut() = text.chars().take(95).collect();
    NOTCH.msg.red.set(false);
    *NOTCH.msg.app_icon.borrow_mut() = None;
}

pub(super) fn nt_msg_string() -> String {
    // NOTCH.msg.text is a String (state.rs), also used by `shell/toast.rs`.
    NOTCH.msg.text.borrow().clone()
}

/// No message is unfolded any more; the notch takes its usual size again.
fn nt_notif_fold() {
    if NOTCH.msg.expanded.replace(0) != 0 && NT_STATE.get() == NT_OPEN {
        nt_go(NT_OPEN);
    } else {
        nt_inval();
    }
}

// Which message was clicked last and when: a second click opens it.
static NT_NOTIF_LAST_CLICK: SyncCell<Cell<(u64, u64)>> = SyncCell::new(Cell::new((0, 0)));

/// A click on a message. False: it was something else.
pub(super) fn act(id: i32) -> bool {
    if id == NI_NOTIF {
        let cur = NOTCH.msg.current.borrow().clone();
        NOTCH.msg.queue.borrow_mut().clear();
        if let Some(n) = cur {
            nt_open_notif_source(&n.app, &n.aumid, &n.source);
        }
        return true;
    }
    if id == NI_NOTIF_HUD_X {
        *NOTCH.msg.current.borrow_mut() = None;
        if !nt_notif_next() {
            nt_close(false);
        }
        return true;
    }
    if id == NI_NOTIF_CLEAR {
        crate::notifications::clear_notifications();
        let was_exp = NOTCH.msg.expanded.get() != 0;
        NOTCH.msg.expanded.set(0);
        NOTCH.msg.scroll.set(0.0);
        if was_exp && NT_STATE.get() == NT_OPEN {
            nt_go(NT_OPEN);
        } else {
            nt_inval();
        }
        return true;
    }
    if id == NI_NOTIF_CENTER {
        nt_close(false);
        let work = crate::monitors::target_monitor().work;
        crate::hooks::panel_toggle(PN_CAL, work.right - s(170.0), work.bottom);
        return true;
    }
    let group = |first: i32| usize::try_from(id - first).ok().and_then(|n| NOTCH.msg.groups.borrow().get(n).cloned());
    if (NI_NOTIF_GROUP..NI_NOTIF_GROUP + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        if let Some(key) = group(NI_NOTIF_GROUP) {
            let was = NOTCH.msg.open_group.borrow().eq_ignore_ascii_case(&key);
            *NOTCH.msg.open_group.borrow_mut() = if was { String::new() } else { key };
            nt_notif_fold();
        }
        return true;
    }
    if (NI_NOTIF_GROUP_X..NI_NOTIF_GROUP_X + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        if let Some(key) = group(NI_NOTIF_GROUP_X) {
            crate::notifications::dismiss_notification_group(&key);
            nt_notif_fold();
        }
        return true;
    }
    if (NI_NOTIF_ROW..NI_NOTIF_ROW + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_ROW) as usize;
        let nid = NOTCH.msg.visible.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 {
            let now = nt_tick64();
            let dbl_ms = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }.max(350) as u64;
            let (prev_id, prev_t) = NT_NOTIF_LAST_CLICK.get();
            NT_NOTIF_LAST_CLICK.set((nid, now));
            if prev_id == nid && now.saturating_sub(prev_t) <= dbl_ms {
                NT_NOTIF_LAST_CLICK.set((0, 0));
                if let Some(n) = crate::notifications::find_notification(nid) {
                    nt_open_notif_source(&n.app, &n.aumid, &n.source);
                    return true;
                }
            } else {
                let next = if NOTCH.msg.expanded.get() == nid { 0 } else { nid };
                NOTCH.msg.expanded.set(next);
                if NT_STATE.get() == NT_OPEN {
                    nt_go(NT_OPEN);
                } else {
                    nt_inval();
                }
            }
        }
        return true;
    }
    if (NI_NOTIF_SRC..NI_NOTIF_SRC + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_SRC) as usize;
        let nid = NOTCH.msg.visible.borrow().get(slot).copied().unwrap_or(0);
        if let Some(n) = crate::notifications::find_notification(nid) {
            nt_open_notif_source(&n.app, &n.aumid, &n.source);
        }
        return true;
    }
    if (NI_NOTIF_OPEN..NI_NOTIF_OPEN + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_OPEN) as usize;
        let nid = NOTCH.msg.visible.borrow().get(slot).copied().unwrap_or(0);
        if let Some(n) = crate::notifications::find_notification(nid) {
            nt_open_notif_source(&n.app, &n.aumid, &n.source);
        }
        return true;
    }
    if (NI_NOTIF_COPY..NI_NOTIF_COPY + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_COPY) as usize;
        let nid = NOTCH.msg.visible.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 && crate::notifications::copy_notification_text(nid) {
            NOTCH.msg.copied.set((nid, nt_tick64()));
            nt_inval();
        }
        return true;
    }
    if (NI_NOTIF_DISMISS..NI_NOTIF_DISMISS + NT_NOTIF_VIS_MAX as i32).contains(&id) {
        let slot = (id - NI_NOTIF_DISMISS) as usize;
        let nid = NOTCH.msg.visible.borrow().get(slot).copied().unwrap_or(0);
        if nid != 0 {
            crate::notifications::dismiss_notification(nid);
            if NOTCH.msg.expanded.get() == nid {
                NOTCH.msg.expanded.set(0);
                if NT_STATE.get() == NT_OPEN {
                    nt_go(NT_OPEN);
                    return true;
                }
            }
        }
        nt_inval();
        return true;
    }
    false
}
