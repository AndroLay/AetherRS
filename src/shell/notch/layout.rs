// ---------------------------------------------------------------- geometry and animation
/// Home tab columns (media, timer, system) as [left, right) pairs inside a panel `w` wide.
/// Pure so the layout can be unit-tested; render.rs uses the same split.
pub fn home_columns(w: f32, pad: f32, gap: f32) -> [(f32, f32); 3] {
    let avail = w - 2.0 * pad - 2.0 * gap;
    let w1 = avail * 1.42 / 3.42;
    let w2 = avail / 3.42;
    let r0 = pad + w1;
    let l1 = r0 + gap;
    let r1 = l1 + w2;
    [(pad, r0), (l1, r1), (r1 + gap, w - pad)]
}

/// The same with the greeting in front, when there is room for it.
pub fn home_columns4(w: f32, pad: f32, gap: f32) -> [(f32, f32); 4] {
    let parts = [1.05f32, 1.42, 0.95, 0.95];
    let one = (w - 2.0 * pad - 3.0 * gap) / parts.iter().sum::<f32>();
    let mut x = pad;
    parts.map(|p| {
        let c = (x, x + p * one);
        x = c.1 + gap;
        c
    })
}

/// Pages of the open notch: name in settings.ini (`[shell] npage_<name>`, order in `notchpages`) and page number.
pub const PAGES: [(&str, i32); 8] = [
    ("home", 0),
    ("downloads", NTT_DOWN),
    ("shelf", NTT_SHELF),
    ("timer", NTT_TIMER),
    ("notes", NTT_NOTES),
    ("notifications", NTT_NOTIF),
    ("calendar", NTT_CAL),
    ("custom", NTT_CUSTOM),
];
/// Cards of the main page (`[shell] ncard_<name>`, order in `notchcards`), and how wide they are compared to each other.
pub const CARDS: [(&str, f32); 4] = [("clock", 1.05), ("media", 1.42), ("timer", 0.95), ("system", 0.95)];
/// Width of a card of width 1.
const CARD_W: f32 = 189.0;
/// The other pages and the row of icons need this much.
const LEAST_W: f32 = 620.0;

/// The chosen order without what is switched off. Names that are not known are left out, new ones come at the end.
pub fn chosen(order: &str, names: &[&str], on: impl Fn(&str) -> bool) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    for n in order.split(',').map(str::trim) {
        if let Some(i) = names.iter().position(|x| *x == n).filter(|i| !v.contains(i)) {
            v.push(i);
        }
    }
    v.extend((0..names.len()).filter(|i| !v.contains(i)).collect::<Vec<_>>());
    v.retain(|i| on(names[*i]));
    if v.is_empty() {
        v.push(0); // an empty notch could not be opened to put something back
    }
    v
}

pub fn pages_load() {
    use super::core_c1::{ini_int, ini_string};
    let names_p = PAGES.map(|p| p.0);
    let names_c = CARDS.map(|c| c.0);
    // Custom page defaults to off (0) for a clean beginner layout until the user adds it.
    *super::state::NOTCH_PAGES.borrow_mut() = chosen(&ini_string("shell", "notchpages", "", 200), &names_p, |n| {
        let def = if n == "custom" { 0 } else { 1 };
        ini_int("shell", &format!("npage_{n}"), def) != 0
    });
    *super::state::NOTCH_CARDS.borrow_mut() = chosen(&ini_string("shell", "notchcards", "", 200), &names_c, |n| {
        ini_int("shell", &format!("ncard_{n}"), 1) != 0
    });
    let raw_cc = ini_string("shell", "notchcustom_cards", "clock,system", 120);
    let mut cc: Vec<usize> = raw_cc
        .split(',')
        .filter_map(|s| {
            let t = s.trim();
            names_c.iter().position(|&c| c == t)
        })
        .collect();
    if cc.is_empty() {
        cc = vec![0, 3];
    }
    *super::state::NOTCH_CUSTOM_CARDS.borrow_mut() = cc;
}

/// Resolve which page opens first when the user opens the Notch (honors `[shell] notchmain`).
pub fn nt_main_tab() -> i32 {
    let want = super::state::NOTCH_MAIN_PAGE.borrow().clone();
    let pages = super::state::NOTCH_PAGES.borrow();
    if !want.is_empty() {
        if let Some(idx) = PAGES.iter().position(|(name, _)| *name == want) {
            if pages.contains(&idx) {
                return PAGES[idx].1;
            }
        }
    }
    pages.first().map_or(NTT_HOME, |i| PAGES[*i].1)
}

/// Human label for a page tab, honoring custom renamed labels in `[shell] notchpage_names`.
pub fn nt_page_label(tid: i32, default_label: &str) -> String {
    if let Some((key, _)) = PAGES.iter().find(|(_, id)| *id == tid) {
        if let Some(custom) = super::state::NOTCH_PAGE_NAMES.borrow().get(*key) {
            if !custom.trim().is_empty() {
                return custom.clone();
            }
        }
    }
    crate::lang::tr(default_label).into_owned()
}

/// Move an item inside `list` from `from_pos` to `to_pos` (used by Notch Edit Mode drag-and-drop).
pub fn reorder_slot(list: &mut Vec<usize>, from_pos: usize, to_pos: usize) -> bool {
    if from_pos >= list.len() || to_pos >= list.len() || from_pos == to_pos {
        return false;
    }
    let item = list.remove(from_pos);
    list.insert(to_pos, item);
    true
}

/// Page numbers in their order. A hidden page that was opened by something else (a click on a notification) is there as
/// long as it is open.
fn nt_pages() -> Vec<i32> {
    let mut v: Vec<i32> = super::state::NOTCH_PAGES.borrow().iter().map(|i| PAGES[*i].1).collect();
    if v.is_empty() {
        v = PAGES.map(|p| p.1).to_vec();
    }
    let now = NT_TAB.get();
    if !v.contains(&now) {
        v.push(now);
    }
    v
}

fn nt_cards() -> Vec<usize> {
    let v = super::state::NOTCH_CARDS.borrow().clone();
    if v.is_empty() { (0..CARDS.len()).collect() } else { v }
}

/// How large everything in the notch is drawn; 1 = as designed.
fn nt_k() -> f32 {
    super::state::NOTCH_SIZE.get() as f32 / 100.0
}

/// Cards side by side inside a panel `w` wide.
fn nt_columns(cards: &[usize], w: f32, pad: f32, gap: f32) -> Vec<(f32, f32)> {
    let all: f32 = cards.iter().map(|c| CARDS[*c].1).sum();
    let one = (w - 2.0 * pad - gap * cards.len().saturating_sub(1) as f32) / all.max(0.1);
    let mut x = pad;
    cards
        .iter()
        .map(|c| {
            let r = (x, x + CARDS[*c].1 * one);
            x = r.1 + gap;
            r
        })
        .collect()
}

/// The page was changed: another one may need another size.
fn nt_refit() {
    if NT_STATE.get() == NT_OPEN {
        let (a, b) = (nt_target(NT_OPEN), NT_TO.get());
        if (a.h - b.h).abs() > 0.5 || (a.w - b.w).abs() > 0.5 {
            nt_go(NT_OPEN);
        }
    }
}

/// Max width for the network label on the System card header, right of the "System" title.
pub fn sys_net_label_max(l: f32, r: f32, pad: f32, title_w: f32, gap: f32) -> f32 {
    (r - l - 2.0 * pad - title_w - gap).max(0.0)
}

/// Decides when the hidden notch may open from the top edge, so passing or clicking there never triggers it.
/// The pointer must touch the very first pixel row near the center and stay there, almost still, for `hold` ms.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeHold {
    /// Tick and x where the pointer started resting on the edge; `None` while it is elsewhere.
    since: Option<(u64, i32)>,
    /// A button was pressed on the edge (a click on a browser tab): wait until the pointer leaves it.
    blocked: bool,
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

/// Files dragged to the top edge open the drop area: the drag must have started elsewhere and rest on the first row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DropHold {
    /// The button went down away from the edge, so this is a drag and not a click there.
    dragging: bool,
    since: Option<u64>,
}

impl DropHold {
    pub fn step(&mut self, p: EdgeSample) -> bool {
        if !p.down {
            *self = DropHold::default();
            return false;
        }
        if p.y != 0 || p.x.abs() > p.half {
            *self = DropHold { dragging: true, since: None };
            return false;
        }
        if !self.dragging {
            return false;
        }
        let t = *self.since.get_or_insert(p.now);
        if p.now.saturating_sub(t) < 300 {
            return false;
        }
        *self = DropHold::default();
        true
    }
}

fn nt_msg_string() -> String {
    // NT_MSG is a String (state.rs), also used by hotkeys.rs and usb.rs.
    NT_MSG.borrow().clone()
}

fn nt_target(st: i32) -> NtGeo {
    let mut g = NtGeo { w: 0.0, h: 0.0, rad: 0.0, e: 0.0, a: 1.0 };
    match st {
        NT_IDLE => {
            // hidden: a thin fading line; notchalways=1: the line stays visible
            g.w = sf(160.0);
            g.h = sf(10.0);
            g.rad = sf(5.0);
            if super::state::NOTCH_SHAPE.get() != 0 && MODE.get() == super::state::MODE_SPLIT {
                // In the upper bar it is as high as the bar.
                g.h = super::core_c2::slim_h() as f32 - sf(4.0);
                g.rad = sf(9.0);
            }
            g.a = if nt_always() { 1.0 } else { 0.0 };
        }
        NT_PEEK => {
            if nt_compact() {
                // persistent compact: icon-only pill (cover + equalizer + optional shelf count)
                let shelf_extra = if NT_SHELF.borrow().is_empty() { 0.0 } else { sf(26.0) };
                g.w = sf(120.0) + shelf_extra;
                g.h = sf(30.0);
                g.rad = sf(15.0);
            } else {
                if NT_DROP_HOVER.get() || NT_DROP_PEEK.get() {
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
            if NT_HUD_KIND.get() == HUD_NOTIF {
                g.w = sf(420.0);
                g.h = sf(74.0);
                g.rad = sf(24.0);
            } else if NT_HUD_KIND.get() == HUD_MSG {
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
            let mon = super::monitors::target_monitor().monitor;
            let cx = (mon.right - mon.left).max(640);
            let sw = cx as f32 - sf(32.0);
            let notif_exp = !NT_SET.get() && NT_TAB.get() == NTT_NOTIF && NT_NOTIF_EXPANDED.get() != 0;
            let cards = nt_cards();
            let pad = super::state::NOTCH_PAD.get().clamp(8, 24) as f32;
            let gap = super::state::NOTCH_GAP.get().clamp(6, 20) as f32;
            let w_scale = super::state::NOTCH_WIDTH.get().clamp(75, 125) as f32 / 100.0;
            let h_scale = super::state::NOTCH_HEIGHT.get().clamp(80, 130) as f32 / 100.0;
            let base_w = (2.0 * pad + gap * (cards.len() - 1) as f32 + CARD_W * cards.iter().map(|c| CARDS[*c].1).sum::<f32>()) * w_scale;
            let want_w = sf(base_w.clamp(LEAST_W * 0.80, NT_OPEN_W * 1.25));
            // Without the line for notes the main page is as much lower; floating Notch Edit Studio sits cleanly below live Notch.
            let low = !NT_SET.get() && NT_TAB.get() == NTT_HOME && !nt_note_visible();
            let live_base_h = (if notif_exp { 392.0 } else if low { 276.0 } else { 320.0 }) * h_scale;
            let live_h = live_base_h.clamp(220.0, 440.0);
            let edit_extra = if NT_EDIT.get() { NT_EDIT_GAP + NT_EDIT_STUDIO_H } else { 0.0 };
            let mon_h = ((mon.bottom - mon.top).max(600) as f32 / sf(1.0).max(0.5)) - 48.0;
            let want_h = sf((live_h + edit_extra).min(mon_h).max(220.0));
            let sw = sw / nt_k();
            g.w = if sw < want_w { sw.floor() } else { want_w };
            g.h = want_h;
            let custom_rad = super::state::NOTCH_CORNERS.get();
            g.rad = if super::state::NOTCH_SHAPE.get() == 2 {
                sf(custom_rad as f32)
            } else {
                sf((26.0 * (custom_rad.clamp(0, 32) as f32 / 16.0).clamp(0.35, 1.4)).clamp(6.0, 36.0))
            };
            g.e = 1.0;
        }
        _ => {}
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
    let anim = super::state::NOTCH_ANIM.get();
    if anim == 3 {
        return 1.0;
    }
    if NT_GROW.get() && anim == 0 {
        let c = 0.9f32;
        return 1.0 + (c + 1.0) * u * u * u + c * u * u;
    }
    1.0 - u * u * u * u
}

fn nt_cur() -> NtGeo {
    if NT_T.get() >= 1.0 {
        return NT_TO.get();
    }
    let k = nt_ease(NT_T.get());
    let kc = if k > 1.0 { 1.0 } else { k }; // opacity and shadow do not overshoot the target
    let f = NT_FROM.get();
    let t = NT_TO.get();
    NtGeo {
        w: f.w + (t.w - f.w) * k,
        h: f.h + (t.h - f.h) * k,
        rad: f.rad + (t.rad - f.rad) * k,
        e: f.e + (t.e - f.e) * kc,
        a: f.a + (t.a - f.a) * kc,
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
fn nt_go(st: i32) {
    NT_FROM.set(nt_cur());
    NT_PREV.set(NT_STATE.get());
    NT_STATE.set(st);
    // the progress bar and lyrics are only visible in peek/open: only then are timeline events processed right away
    super::media_worker::set_tl_hot(st == NT_PEEK || st == NT_OPEN);
    let to = nt_target(st);
    NT_TO.set(to);
    let from = NT_FROM.get();
    NT_GROW.set(to.w * to.h > from.w * from.h + 1.0);
    let wnd = NT_WND.get();
    // SAFETY: GetCapture and ReleaseCapture only read and release this thread's mouse capture.
    unsafe {
        if !wnd.0.is_null() && GetCapture() == wnd {
            let _ = ReleaseCapture(); // volume drag interrupted by the state change
        }
    }
    if st == NT_OPEN {
        crate::shell::desk_menu_ui::desk_menu_close();
    }
    NT_HOV.set(-1);
    NT_DOWN.set(-1);
    NT_SCRUB_FRAC.set(-1.0);
    NT_SHELF_PRESS.set((-1, 0, 0));
    if wnd.0.is_null() || !NT_SHOWN.get() || !aether_core::anim::is_enabled() {
        NT_T.set(1.0);
        if !wnd.0.is_null() && NT_SHOWN.get() {
            notch_render();
            unsafe {
                if st != NT_IDLE || nt_always() {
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
    NT_T.set(0.0);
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
        if st != NT_IDLE || nt_always() {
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

// Apply notchalways to the idle state: show (animate to the visible line) or hide (fade, then nt_tick hides it).
// Other states (peek, HUD, open) already show the window and follow this rule when they return to idle.
fn nt_idle_apply() {
    let h = NT_WND.get();
    if h.0.is_null() || !NT_SHOWN.get() || NT_STATE.get() != NT_IDLE {
        return;
    }
    if nt_always() {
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

fn nt_tick() {
    let mut now: i64 = 0;
    let mut fq: i64 = 0;
    // SAFETY: pointer to a valid local variable.
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut fq);
    }
    let anim = super::state::NOTCH_ANIM.get();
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
    NT_T.set(if done { 1.0 } else { t });
    let wnd = NT_WND.get();
    // SAFETY: KillTimer and ShowWindow only use the notch window handle.
    unsafe {
        if done {
            aether_core::anim::beat_end(wnd, 1);
            nt_boost_set(false);
        }
        if done && NT_STATE.get() == NT_IDLE && !nt_always() {
            // fully hidden: no window, no drawing
            let _ = ShowWindow(wnd, SW_HIDE);
        } else {
            notch_render();
        }
    }
    // Leaving the open state: the shared DIB was as large as the panel; recreated small on the next render.
    if done && NT_PREV.get() == NT_OPEN && NT_STATE.get() != NT_OPEN && PANEL_OPEN.get() < 0 {
        release_mem();
        trim_soon();
    }
}

/// Forget the cached notchnotif/notchonly so they are re-read from settings.ini (AetherRS Settings).
pub fn notch_cfg_reset() {
    NT_CFG_NOTIF.set(-1);
    NT_CFG_ONLY.set(-1);
}

// Redraw; when the content size changes (e.g. the equalizer appears), the island animates to the new size.
pub fn notch_invalidate() {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NT_SHOWN.get() {
        return;
    }
    if NT_T.get() >= 1.0 {
        let t = nt_target(NT_STATE.get());
        let to = NT_TO.get();
        if (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 {
            nt_go(NT_STATE.get());
            return;
        }
    }
    // wnd is not null; w12_invalidate posts WM_W12_RENDER for layered windows.
    let _ = w12_invalidate(wnd, None, false);
}

// Temporary peek/HUD; never overrides the open state.
pub fn nt_show_temp(st: i32, ms: u32) {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NT_SHOWN.get() || NT_STATE.get() == NT_OPEN {
        return;
    }
    NT_HOVER_PEEK.set(false);
    NT_FULL.set(st == NT_PEEK); // song peek uses the full view
    let t = nt_target(st);
    let to = NT_TO.get();
    if NT_STATE.get() != st || (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 {
        nt_go(st);
    } else {
        let _ = w12_invalidate(wnd, None, false);
    }
    unsafe { SetTimer(Some(wnd), 2, ms, None) };
}

// Open the notch to Shelf during an OLE drag-over WITHOUT stealing foreground focus from the drag source.
fn nt_open_for_drop() {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NT_SHOWN.get() {
        return;
    }
    NT_TAB.set(NTT_SHELF);
    NT_SET.set(false);
    NT_DROP_PEEK.set(false);
    let _ = unsafe { KillTimer(Some(wnd), 2) };
    if NT_STATE.get() != NT_OPEN {
        nt_go(NT_OPEN);
    } else {
        let _ = w12_invalidate(wnd, None, false);
    }
}

// Open the panel (NTT_* tab), activate the window so typing goes in, then start per-second updates.
fn nt_open(tab: i32) {
    let wnd = NT_WND.get();
    if wnd.0.is_null() || !NT_SHOWN.get() {
        return;
    }
    if NT_STATE.get() != NT_OPEN {
        let fg = unsafe { GetForegroundWindow() };
        NT_PREV_FG.set(if fg != wnd { fg } else { HWND(std::ptr::null_mut()) });
    }
    NT_TAB.set(tab);
    if tab == NTT_NOTES {
        nt_notes_load();
    }
    let _ = unsafe { KillTimer(Some(wnd), 2) };
    let ex = unsafe { GetWindowLongPtrW(wnd, GWL_EXSTYLE) };
    unsafe { SetWindowLongPtrW(wnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE.0 as isize)) };
    if !SYS_TIMER.get() {
        sys_sample(); // the System widget is not sampling: start our own while open
    }
    if NT_STATE.get() != NT_OPEN {
        nt_go(NT_OPEN);
    } else {
        let _ = w12_invalidate(wnd, None, false);
    }
    let _ = unsafe {SetForegroundWindow(wnd) }; // active: typing goes to the notes; clicking outside closes (WM_ACTIVATE)
    let fg_now = unsafe { GetForegroundWindow() };
    if fg_now != wnd {
        let fg = unsafe { GetForegroundWindow() };
        let ft = if fg.0.is_null() { 0 } else { unsafe { GetWindowThreadProcessId(fg, None) } };
        let me = unsafe { GetCurrentThreadId() };
        let attached = ft != 0 && ft != me && unsafe { AttachThreadInput(me, ft, true) }.as_bool();
        if attached {
            let _ = unsafe {SetForegroundWindow(wnd) };
            let _ = unsafe {AttachThreadInput(me, ft, false) };
        }
    }
    NT_SEC.set(0);
    unsafe { SetTimer(Some(wnd), 3, 1000, None) };
}

// Close the open panel; return focus to the previous window when requested.
fn nt_close(restore_focus: bool) {
    let wnd = NT_WND.get();
    if wnd.0.is_null() {
        return;
    }
    if NT_STATE.get() == NT_OPEN {
        NT_EDIT.set(false);
        NT_DRAG_KIND.set(0);
        NT_DRAG_ON.set(false);
        NT_RENAME_IDX.set(-1);
        NT_NOTIF_EXPANDED.set(0);
        NT_NOTIF_SCROLL.set(0.0);
        let _ = unsafe { KillTimer(Some(wnd), 3) };
        let ex = unsafe { GetWindowLongPtrW(wnd, GWL_EXSTYLE) };
        unsafe { SetWindowLongPtrW(wnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize) };
        if !SYS_TIMER.get() {
            sys_release(); // the PDH query is closed again when the System widget does not use it either
        }
        let back = NT_PREV_FG.get();
        NT_PREV_FG.set(HWND(std::ptr::null_mut()));
        nt_go(if nt_live_on() { NT_PEEK } else { NT_IDLE });
        nt_viz_sync();
        let fg_now = unsafe { GetForegroundWindow() };
        let back_ok = !back.0.is_null() && unsafe { IsWindow(Some(back)) }.as_bool();
        if restore_focus && back_ok && fg_now == wnd {
            let _ = unsafe {SetForegroundWindow(back) };
        }
        return;
    }
    if NT_STATE.get() != NT_IDLE {
        nt_go(if nt_live_on() { NT_PEEK } else { NT_IDLE });
        nt_viz_sync();
    }
}


